//! Keep brush and graphite paint in small transparent images at the saved
//! page scale. Preview and replay share the same finished paint. Temporary
//! replay fragments have a separate budget so they cannot displace later ink.

use super::{StrokeDispatch, StrokeRequest};
use crate::ink::{
    brushpen,
    pencil2::{self, device_raster},
};
use crate::render::RenderTheme;
use crate::render::vector::{Group, Image, ReplayPart, Scene, Styled};
use crate::{Color, PreparedStroke};
use std::cell::Cell;
use std::ops::Range;

const MAX_PAGE_WORK: usize = 16 * 1024 * 1024;
const MAX_STROKE_WORK: usize = 4 * 1024 * 1024;
const MAX_REPLAY_FRAGMENTS: usize = 256;
// Account for PNG headers, base64 and SVG nodes even on very small replay dabs.
const IMAGE_COST: usize = 512;

pub(super) struct Budget {
    paint: Cell<usize>,
    replay: Cell<usize>,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            paint: Cell::new(MAX_PAGE_WORK),
            replay: Cell::new(MAX_PAGE_WORK),
        }
    }
}

/// Work already spent on sampling or painting stays charged even if a
/// later tile fails and the stroke falls back to a cheaper representation.
struct WorkBudget<'a> {
    page: &'a Cell<usize>,
    remaining: usize,
}

impl<'a> WorkBudget<'a> {
    fn new(page: &'a Cell<usize>) -> Self {
        Self {
            page,
            remaining: page.get().min(MAX_STROKE_WORK),
        }
    }

    fn try_charge(&mut self, work: usize) -> Option<()> {
        self.remaining = self.remaining.checked_sub(work)?;
        self.page.set(self.page.get() - work);
        Some(())
    }
}

struct Tile {
    x: f32,
    y: f32,
    width: u32,
    height: u32,
    png: Vec<u8>,
    visible: bool,
    part: Option<ReplayPart>,
}

impl Tile {
    fn draw(self, svg: &mut Scene) {
        svg.push(
            Image::embedded(&self.png, "image/png")
                .x(self.x)
                .y(self.y)
                .width(self.width)
                .height(self.height)
                .stretched()
                .pixelated()
                .replay_part(self.part),
        );
    }
}

struct StrokeTiles {
    finished: Tile,
    fragments: Vec<Tile>,
}

impl StrokeTiles {
    fn draw(self, svg: &mut Scene) {
        if let Some(part) = self.finished.part
            && !self.fragments.is_empty()
        {
            svg.scope(Group::new().replay_until(part), |svg| {
                for fragment in self.fragments {
                    fragment.draw(svg);
                }
            });
        }
        self.finished.draw(svg);
    }
}

#[derive(Clone, Copy)]
enum Stamps<'a> {
    Pencil(&'a [[f32; 14]]),
    Brush(&'a [[f32; 11]]),
}

impl Stamps<'_> {
    fn slice(self, range: Range<usize>) -> Self {
        match self {
            Self::Pencil(r) => Self::Pencil(&r[range]),
            Self::Brush(r) => Self::Brush(&r[range]),
        }
    }

    fn crop(self) -> [i32; 4] {
        let mut rect = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        let mut include = |x: f32, y: f32, rx: f32, ry: f32| {
            rect[0] = rect[0].min((x - rx).floor() as i32);
            rect[1] = rect[1].min((y - ry).floor() as i32);
            rect[2] = rect[2].max((x + rx).ceil() as i32);
            rect[3] = rect[3].max((y + ry).ceil() as i32);
        };
        match self {
            Self::Pencil(records) => {
                for r in records {
                    include(r[0], r[1], r[2], r[3]);
                }
            }
            Self::Brush(records) => {
                for r in records {
                    include(r[0], r[1], r[2], r[2]);
                }
                // BrushPen derivatives sample neighboring 2x2 pixel groups.
                rect[0] &= !1;
                rect[1] &= !1;
                rect[2] = rect[2].saturating_add(1) & !1;
                rect[3] = rect[3].saturating_add(1) & !1;
            }
        }
        rect
    }
}

fn tile(
    stamps: Stamps<'_>,
    origin: [f32; 2],
    color: Color,
    part: Option<ReplayPart>,
    budget: &mut WorkBudget<'_>,
) -> Option<Tile> {
    let crop @ [left, top, right, bottom] = stamps.crop();
    let [x, y] = [left as f32, top as f32];
    let width = u32::try_from(right.checked_sub(left)?).ok()?;
    let height = u32::try_from(bottom.checked_sub(top)?).ok()?;
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return None;
    }
    budget.try_charge(IMAGE_COST)?;
    let mut pixels = match stamps {
        Stamps::Pencil(records) => {
            // Both offsets are in bottom-left framebuffer space. The grain
            // repeats every 75 page units from the stroke's first point.
            let context = device_raster::Context {
                frame: [width, height],
                scale: 1.,
                translation: [-x, y],
                grain_offset: [origin[0] - x, height as f32 + y - origin[1]],
                y_up: false,
            };
            let plan =
                device_raster::prepare_with_work_limit(records, context, budget.remaining).ok()?;
            budget.try_charge(plan.work())?;
            plan.render(None)?
        }
        Stamps::Brush(records) => {
            budget.try_charge(width as usize * height as usize)?;
            for r in records {
                // Charge the full stamp rectangle, including the pixel fringe.
                let side = (2. * r[2]).ceil() as usize;
                let side = side.checked_add(2)?;
                budget.try_charge(side.checked_mul(side)?)?;
            }
            brushpen::paint::paint_page(records, origin, crop)?
        }
    };
    // Reuse only coverage. PNG stores straight color, while the raster uses
    // premultiplied bytes. All stamps in this profile have the same RGB.
    let mut visible = false;
    for pixel in &mut pixels {
        visible |= pixel[3] != 0;
        pixel[..3].copy_from_slice(&[color.r, color.g, color.b]);
    }
    let png = crate::ink_raster::encode_rgba8_png(width, height, pixels.as_flattened()).ok()?;
    Some(Tile {
        x,
        y,
        width,
        height,
        png,
        visible,
        part,
    })
}

struct Texture<'a> {
    stamps: Stamps<'a>,
    sample_ends: &'a [usize],
    origin: [f32; 2],
    color: Color,
}

impl Texture<'_> {
    fn stage(
        &self,
        paint: &mut WorkBudget<'_>,
        replay: Option<&Cell<usize>>,
    ) -> Option<StrokeTiles> {
        let mut finished = tile(self.stamps, self.origin, self.color, None, paint)?;
        if !finished.visible {
            return None;
        }

        let mut fragments = Vec::new();
        if let Some(page) = replay {
            // A trailing gap does not postpone the last visible mark.
            let total = *self.sample_ends.last()?;
            let last = self.sample_ends.partition_point(|&end| end < total);
            finished.part = Some(ReplayPart(last + 1));

            // Discard incomplete sequences. The finished image is still
            // revealed on the last contributing sample.
            let mut budget = WorkBudget::new(page);
            fragments = replay_frames(&self.sample_ends[..last])
                .map(|(part, stamps)| {
                    tile(
                        self.stamps.slice(stamps),
                        self.origin,
                        self.color,
                        Some(part),
                        &mut budget,
                    )
                })
                .collect::<Option<_>>()
                .unwrap_or_default();
        }
        Some(StrokeTiles {
            finished,
            fragments,
        })
    }
}

/// Group long sequences at saved sample boundaries. If a group ends in a
/// gap, reveal its stamps at the last sample that actually added ink.
fn replay_frames(events: &[usize]) -> impl Iterator<Item = (ReplayPart, Range<usize>)> {
    let stride = events.len().div_ceil(MAX_REPLAY_FRAGMENTS).max(1);
    let mut start = 0;
    events
        .chunks(stride)
        .enumerate()
        .filter_map(move |(frame, chunk)| {
            let end = *chunk.last()?;
            if end == start {
                return None;
            }
            let sample = frame * stride + chunk.partition_point(|&n| n < end) + 1;
            let stamps = start..end;
            start = end;
            Some((ReplayPart(sample), stamps))
        })
}

pub(super) enum TexturePlan<'a> {
    Pencil(pencil2::PagePlan<'a>),
    Brush(brushpen::PagePlan<'a>),
}

impl<'a> TexturePlan<'a> {
    fn stage(self, request: StrokeRequest<'_>) -> Option<StrokeTiles> {
        let page = &request.page.budgets.textures;
        let mut paint = WorkBudget::new(&page.paint);
        if paint.remaining < IMAGE_COST {
            return None;
        }
        let theme = request.page.theme;
        let replay = request.replay_index.map(|_| &page.replay);
        match self {
            Self::Pencil(plan) => {
                paint.try_charge(plan.sampling_work)?;
                let ink = plan.sample()?;
                Texture {
                    stamps: Stamps::Pencil(&ink.records),
                    sample_ends: &ink.sample_ends,
                    origin: ink.origin,
                    color: theme.foreground_color(ink.color),
                }
                .stage(&mut paint, replay)
            }
            Self::Brush(plan) => {
                paint.try_charge(plan.sampling_work)?;
                let color = theme.foreground_color(plan.color);
                let first = plan.stroke.points[0];
                let ink = plan.sample()?;
                Texture {
                    stamps: Stamps::Brush(&ink.records),
                    sample_ends: &ink.sample_ends,
                    origin: [first.x as f32, first.y as f32],
                    color,
                }
                .stage(&mut paint, replay)
            }
        }
    }

    pub(super) fn render(self, svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
        let Some(tiles) = self.stage(request) else {
            return StrokeDispatch::Fallback;
        };
        svg.with_replay_stroke(request.replay_index, |svg, _| tiles.draw(svg));
        StrokeDispatch::Handled
    }

    pub(super) fn replay(&self, theme: RenderTheme) -> PreparedStroke<'a> {
        let (stroke, color, bounds) = match self {
            Self::Pencil(plan) => (plan.stroke, plan.color(), plan.bounds),
            Self::Brush(plan) => (plan.stroke, plan.color, plan.bounds),
        };
        PreparedStroke::saved_polyline(stroke, theme.foreground(Some(color)), bounds)
    }
}

#[cfg(test)]
mod tests {
    use super::super::handwriting::HandwritingPlan;
    use super::*;
    use crate::Stroke;
    use crate::ink::test_strokes::{saved_brush, saved_pen};
    use crate::render::tests::render_objects;

    fn pencil_plan(stroke: &Stroke) -> Option<pencil2::PagePlan<'_>> {
        let HandwritingPlan::Textured(TexturePlan::Pencil(plan)) =
            HandwritingPlan::prepare(stroke, RenderTheme::for_canvas(false))?
        else {
            return None;
        };
        Some(plan)
    }

    fn pencil(line: u16) -> Stroke {
        let mut stroke = saved_pen(line);
        let saved = stroke.rendering.as_mut().unwrap();
        saved.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Pencil2".into());
        saved.advanced_settings = Some("15;".into());
        saved.style.color_argb = Some(0xff25_2525);
        saved.properties.fixed_opacity = line != 0;
        saved.properties.fixed_width = false;
        stroke
    }

    fn pixels(stroke: &Stroke) -> Vec<u8> {
        let ink = pencil_plan(stroke).unwrap().sample().unwrap();
        let page = Budget::default();
        let tile = tile(
            Stamps::Pencil(&ink.records),
            ink.origin,
            ink.color,
            None,
            &mut WorkBudget::new(&page.paint),
        )
        .unwrap();
        let mut reader = png::Decoder::new(std::io::Cursor::new(tile.png))
            .read_info()
            .unwrap();
        let mut rgba = vec![0; reader.output_buffer_size().unwrap()];
        reader.next_frame(&mut rgba).unwrap();
        let (pixels, tail) = rgba.as_chunks::<4>();
        assert!(tail.is_empty());
        assert!(pixels.iter().all(|p| p[..3] == [37; 3]));
        pixels.iter().map(|p| p[3]).collect()
    }

    #[test]
    fn long_replays_group_complete_samples_without_delaying_dashes_through_gaps() {
        let ends: Vec<_> = (1..=MAX_REPLAY_FRAGMENTS)
            .flat_map(|i| [3 * i, 3 * i])
            .collect();
        let frames = replay_frames(&ends).collect::<Vec<_>>();
        assert_eq!(frames.len(), MAX_REPLAY_FRAGMENTS);
        for (i, (part, stamps)) in frames.into_iter().enumerate() {
            assert_eq!(part.0, 2 * i + 1);
            assert_eq!(stamps, 3 * i..3 * (i + 1));
        }
    }

    #[test]
    fn revealing_a_texture_cannot_spend_the_next_strokes_paint_budget() {
        use super::super::StrokeRenderer;
        use crate::render::tests::rasterize_svg;
        use crate::render::vector::Svg;

        let options = crate::RenderOptions::default();
        let page = StrokeRenderer::new(RenderTheme::for_canvas(false), [100, 100], None, &options);
        let brush = saved_brush();
        let render = |count: usize, replay: bool| {
            let mut scene = Scene::new(Svg::new().width(100).height(100));
            for index in 0..count {
                let request = StrokeRequest {
                    page: &page,
                    stroke: &brush,
                    replay_index: replay.then_some(index),
                };
                assert!(
                    super::super::handwriting::try_render(&mut scene, request)
                        == StrokeDispatch::Handled
                );
            }
            scene.finish()
        };
        let budget = &page.budgets.textures.paint;
        let before = budget.get();
        render(1, false);
        let two_strokes = 2 * (before - budget.get());
        budget.set(two_strokes);
        let preview = render(2, false);
        budget.set(two_strokes);
        let replay = render(2, true);
        assert_eq!(budget.get(), 0);
        assert!(replay.contains("data-replay-until"));
        assert_eq!(
            rasterize_svg(&preview).data(),
            rasterize_svg(&replay).data()
        );

        budget.set(two_strokes);
        page.budgets.textures.replay.set(0);
        let constrained = render(2, true);
        assert!(!constrained.contains("data-replay-until"));
        assert_eq!(constrained.matches("data-replay-part").count(), 2);
        assert_eq!(
            rasterize_svg(&preview).data(),
            rasterize_svg(&constrained).data()
        );
    }

    #[test]
    fn a_different_brush_version_cannot_use_the_calibrated_texture() {
        let mut stroke = saved_brush();
        stroke.rendering.as_mut().unwrap().advanced_settings = Some("11;".into());
        assert!(HandwritingPlan::prepare(&stroke, RenderTheme::for_canvas(false)).is_none());
        for replay in [false, true] {
            assert!(!render_objects(vec![stroke.clone().into()], replay).contains("image/png"));
        }
    }

    #[test]
    fn brush_preview_and_completed_replay_use_native_coverage_and_saved_rgb() {
        use crate::ink::test_strokes::{BRUSH_PAYLOAD, serialized_brush};
        use crate::render::tests::{document, page_with_uncolored_stroke, rasterize_svg};
        use crate::{
            RenderOptions, layout_document, render_layout_page_replay_svg, render_layout_page_svg,
        };
        use flate2::read::ZlibDecoder;
        use std::io::Read;

        // Native GL readback of this serialized stroke. Its row order already
        // matches the page. Use only alpha so the same capture checks RGB ink.
        let reference =
            include_bytes!("../../../tests/fixtures/native/ink_brush/brushpen-v10-frame.rgba.zlib");
        let mut frame = Vec::new();
        ZlibDecoder::new(&reference[..])
            .read_to_end(&mut frame)
            .unwrap();
        let mut page = page_with_uncolored_stroke();
        page.width = 321;
        page.height = 228;
        page.background_color = Some(Color {
            r: 255,
            g: 255,
            b: 255,
        });
        assert_eq!(frame.len(), (page.width * page.height * 4) as usize);

        for rgb @ [red, green, blue] in [[0; 3], [35, 121, 209]] {
            let argb = u32::from_be_bytes([255, red, green, blue]);
            let mut stroke = serialized_brush(BRUSH_PAYLOAD);
            stroke.color = None;
            stroke.rendering.as_mut().unwrap().style.color_argb = Some(argb);
            let paint = crate::prepare_stroke_for_page(&stroke, false);
            assert_eq!(paint.width, f64::from(stroke.pen_width));
            assert!(paint.segment_widths.is_none());

            page.objects = vec![stroke.into()];
            let doc = document(page.clone());
            let layout = layout_document(&doc);
            for render in [render_layout_page_svg, render_layout_page_replay_svg] {
                let svg = render(&doc, &layout, 0, &RenderOptions::default())
                    .unwrap()
                    .svg;
                let pixels = rasterize_svg(&svg);
                assert_eq!(pixels.data().len(), frame.len());
                let error: usize = pixels
                    .pixels()
                    .iter()
                    .zip(frame.chunks_exact(4))
                    .map(|(pixel, rgba)| {
                        let expected = rgb.map(|channel| {
                            let ink = u16::from(255 - channel) * u16::from(rgba[3]);
                            255 - ((ink + 127) / 255) as u8
                        });
                        [pixel.red(), pixel.green(), pixel.blue()]
                            .into_iter()
                            .zip(expected)
                            .map(|(actual, expected)| usize::from(actual.abs_diff(expected)))
                            .sum::<usize>()
                    })
                    .sum();
                // Allow one byte of rounding in each channel on up to four
                // pixels across the entire cropped and composited mask.
                assert!(error <= 12, "ink {argb:#x} total RGB error {error}");
            }
        }
    }

    #[test]
    fn grain_tracks_the_first_point_and_fixed_opacity_ignores_pressure() {
        let mut stroke = pencil(0);
        stroke.pressures.fill(0.);
        let light = pixels(&stroke);
        let area = |image: &[u8]| image.iter().map(|&a| u64::from(a)).sum::<u64>();
        assert!(area(&light) > 0);
        assert!(
            light
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                > 32
        );
        stroke.pressures.fill(1.);
        let dark = pixels(&stroke);
        assert!(area(&dark) > area(&light));
        stroke.pressures.fill(0.);
        stroke.rendering.as_mut().unwrap().properties.fixed_opacity = true;
        assert_eq!(pixels(&stroke), dark);
        for p in &mut stroke.points {
            p.x += 11.;
            p.y -= 7.;
        }
        assert_eq!(pixels(&stroke), dark);
    }

    #[test]
    fn tiny_motion_and_excessive_excursions_do_not_emit_empty_images() {
        let mut stroke = pencil(0);
        stroke.points[1] = stroke.points[0];
        assert!(pixels(&stroke).iter().any(|a| *a != 0));
        for x in [10.125, 1_000_000.] {
            stroke.points[1].x = x;
            assert!(pencil_plan(&stroke).is_none());
            let svg = render_objects(vec![stroke.clone().into()], false);
            assert!(!svg.contains("image/png"));
        }
    }

    #[test]
    fn patterns_keep_gaps_and_the_source_timeline() {
        for line in 0..=2 {
            let mut stroke = pencil(line);
            stroke.points = (0..=8)
                .map(|i| crate::Point {
                    x: 10. + 10. * i as f64,
                    y: 20.,
                })
                .collect();
            stroke.timestamps = (0..=8).collect();
            stroke.pressures = vec![0.3; 9];
            stroke.tilts = vec![0.; 9];
            stroke.orientations = vec![0.; 9];
            let ink = pencil_plan(&stroke).unwrap().sample().unwrap();
            assert_eq!(ink.sample_ends.last(), Some(&ink.records.len()));
            assert!(ink.sample_ends.is_sorted());
            let gaps = ink
                .records
                .windows(2)
                .filter(|pair| pair[1][0] - pair[0][0] > 1.)
                .count();
            assert_eq!(gaps, [0, 3, 9][line as usize]);
            let svg = render_objects(vec![stroke.clone().into()], true);
            let tree = roxmltree::Document::parse(&svg).unwrap();
            let parts: Vec<_> = tree
                .descendants()
                .filter(|n| n.has_tag_name("image"))
                .map(|n| {
                    n.attribute("data-replay-part")
                        .unwrap()
                        .parse::<usize>()
                        .unwrap()
                })
                .collect();
            let expected: Vec<_> = ink
                .sample_ends
                .windows(2)
                .enumerate()
                .filter_map(|(i, p)| (p[0] < p[1]).then_some(i + 2))
                .collect();
            assert_eq!(parts, expected);
            assert_eq!(crate::prepare_stroke_for_page(&stroke, false).width, 4.);
            let page = Cell::new(IMAGE_COST);
            let texture = Texture {
                stamps: Stamps::Pencil(&ink.records),
                sample_ends: &ink.sample_ends,
                origin: ink.origin,
                color: ink.color,
            };
            assert!(texture.stage(&mut WorkBudget::new(&page), None).is_none());
            assert_eq!(page.get(), 0);
        }
    }

    #[test]
    fn v15_does_not_change_v14_admission_or_accept_incomplete_strokes() {
        let mut stroke = pencil(0);
        assert!(crate::ink::pencil2::prepare_stroke(&stroke, 1.).is_err());
        assert!(render_objects(vec![stroke.clone().into()], false).contains("image/png"));
        let changes: &[fn(&mut crate::StrokeRendering)] = &[
            |s| s.advanced_settings = Some("14;".into()),
            |s| s.properties.eraser = true,
            |s| s.style.line_type_raw = Some(3),
            |s| s.style.color_argb = Some(0x8025_2525),
            |s| s.style.pattern_index = Some(1),
            |s| s.metadata = None,
        ];
        for edit in changes {
            let mut other = stroke.clone();
            edit(other.rendering.as_mut().unwrap());
            assert!(pencil_plan(&other).is_none());
        }
        stroke.tilts.pop();
        assert!(pencil_plan(&stroke).is_none());
    }
}

//! Keep brush and graphite paint in small transparent images at the saved
//! page scale. Only replay needs a separate crop per contributing event.

use super::{StrokeDispatch, StrokeRequest};
use crate::ink::brushpen;
use crate::ink::pencil2::{device_raster, plan_page};
use crate::render::RenderTheme;
use crate::render::vector::{Image, ReplayPart, Scene, Styled};
use crate::{Color, PreparedStroke, Stroke};
use std::ops::Range;

pub(super) const MAX_PAGE_WORK: usize = 16 * 1024 * 1024;
const MAX_STROKE_WORK: usize = 4 * 1024 * 1024;
// Account for PNG headers, base64 and SVG nodes even on very small replay dabs.
const IMAGE_COST: usize = 512;

struct Tile {
    x: f32,
    y: f32,
    width: u32,
    height: u32,
    png: Vec<u8>,
    visible: bool,
    part: Option<ReplayPart>,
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
    remaining: &mut usize,
) -> Option<Tile> {
    let crop @ [left, top, right, bottom] = stamps.crop();
    let [x, y] = [left as f32, top as f32];
    let width = u32::try_from(right.checked_sub(left)?).ok()?;
    let height = u32::try_from(bottom.checked_sub(top)?).ok()?;
    if !(1..=8192).contains(&width) || !(1..=8192).contains(&height) {
        return None;
    }
    *remaining = remaining.checked_sub(IMAGE_COST)?;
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
            let plan = device_raster::prepare_with_work_limit(records, context, *remaining).ok()?;
            *remaining -= plan.work();
            plan.render(None)?
        }
        Stamps::Brush(records) => {
            *remaining = remaining.checked_sub(width as usize * height as usize)?;
            for r in records {
                // Charge the full stamp rectangle, including the pixel fringe.
                let side = (2. * r[2]).ceil() as usize;
                let side = side.checked_add(2)?;
                *remaining = remaining.checked_sub(side.checked_mul(side)?)?;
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

fn tiles(
    stamps: Stamps<'_>,
    ends: &[usize],
    origin: [f32; 2],
    color: Color,
    replay: bool,
    remaining: &mut usize,
) -> Option<Vec<Tile>> {
    if !replay {
        return Some(vec![tile(stamps, origin, color, None, remaining)?]);
    }
    let mut tiles = Vec::new();
    let mut start = 0;
    for (i, &end) in ends.iter().enumerate() {
        if end > start {
            tiles.push(tile(
                stamps.slice(start..end),
                origin,
                color,
                Some(ReplayPart(i + 1)),
                remaining,
            )?);
            start = end;
        }
    }
    Some(tiles)
}

fn prepare(request: StrokeRequest<'_>, remaining: &mut usize) -> Option<Vec<Tile>> {
    let stroke = request.stroke;
    let theme = request.page.theme;
    let replay = request.replay_index.is_some();
    // Charge sampling before any curve expansion, even on a later fallback.
    if let Some(plan) = plan_page(stroke) {
        *remaining = remaining.checked_sub(plan.sampling_work)?;
        let ink = plan.sample()?;
        tiles(
            Stamps::Pencil(&ink.records),
            &ink.sample_ends,
            ink.origin,
            theme.foreground_color(ink.color),
            replay,
            remaining,
        )
    } else {
        let plan = brushpen::plan_page(stroke)?;
        *remaining = remaining.checked_sub(plan.sampling_work)?;
        let color = theme.foreground_color(plan.color);
        let origin = [stroke.points[0].x as f32, stroke.points[0].y as f32];
        let ink = plan.sample()?;
        tiles(
            Stamps::Brush(&ink.records),
            &ink.sample_ends,
            origin,
            color,
            replay,
            remaining,
        )
    }
}

pub(super) fn try_render(svg: &mut Scene, request: StrokeRequest<'_>) -> StrokeDispatch {
    let budget = &request.page.budgets.texture_remaining_work;
    let limit = budget.get().min(MAX_STROKE_WORK);
    if limit < IMAGE_COST {
        return StrokeDispatch::Fallback;
    }
    let mut remaining = limit;
    let prepared = prepare(request, &mut remaining);
    budget.set(budget.get() - (limit - remaining));
    // Stage the whole stroke first. Any failed tile leaves no partial paint.
    let Some(prepared) = prepared.filter(|tiles| tiles.iter().any(|tile| tile.visible)) else {
        return StrokeDispatch::Fallback;
    };
    svg.with_replay_stroke(request.replay_index, |svg, _| {
        for tile in prepared {
            svg.push(
                Image::embedded(&tile.png, "image/png")
                    .x(tile.x)
                    .y(tile.y)
                    .width(tile.width)
                    .height(tile.height)
                    .stretched()
                    .pixelated()
                    .replay_part(tile.part),
            );
        }
    });
    StrokeDispatch::Handled
}

pub(super) fn prepare_replay(stroke: &Stroke, theme: RenderTheme) -> Option<PreparedStroke<'_>> {
    let (color, bounds) = if let Some(plan) = plan_page(stroke) {
        (plan.color(), plan.bounds)
    } else {
        let plan = brushpen::plan_page(stroke)?;
        (plan.color, plan.bounds)
    };
    let mut paint = super::prepare_context_stroke_with_theme(stroke, theme);
    paint.width = f64::from(stroke.pen_width);
    paint.color = theme.foreground(Some(color));
    paint.segment_widths = None;
    paint.bounds = Some(bounds);
    Some(paint)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::tests::render_objects;

    fn pencil(line: u16) -> Stroke {
        let mut stroke = super::super::saved_pen(line);
        let saved = stroke.rendering.as_mut().unwrap();
        saved.pen_name = Some("com.samsung.android.sdk.pen.pen.preload.Pencil2".into());
        saved.advanced_settings = Some("15;".into());
        saved.style.color_argb = Some(0xff25_2525);
        saved.properties.fixed_opacity = line != 0;
        saved.properties.fixed_width = false;
        stroke
    }

    fn pixels(stroke: &Stroke) -> Vec<u8> {
        let ink = plan_page(stroke).unwrap().sample().unwrap();
        let mut remaining = MAX_STROKE_WORK;
        let tile = tiles(
            Stamps::Pencil(&ink.records),
            &ink.sample_ends,
            ink.origin,
            ink.color,
            false,
            &mut remaining,
        )
        .unwrap()
        .pop()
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
    fn brush_texture_survives_page_rendering_and_completed_replay() {
        let stroke = brushpen::test_page_stroke();
        let paint = crate::prepare_stroke_for_page(&stroke, false);
        assert_eq!(paint.width, f64::from(stroke.pen_width));
        assert!(paint.segment_widths.is_none());

        // Compare the rendered black ink with the uncropped brush mask. The
        // page uses one crop and replay composites the contributing samples.
        let plan = brushpen::plan_page(&stroke).unwrap();
        let color = plan.color;
        let records = plan.sample().unwrap().records;
        let origin = [stroke.points[0].x as f32, stroke.points[0].y as f32];
        let theme = RenderTheme::for_canvas(false);
        for replay in [false, true] {
            let svg = render_objects(vec![stroke.clone().into()], replay);
            let tree = resvg::usvg::Tree::from_str(&svg, &Default::default()).unwrap();
            let size = tree.size().to_int_size();
            let mut pixels = resvg::tiny_skia::Pixmap::new(size.width(), size.height()).unwrap();
            resvg::render(&tree, Default::default(), &mut pixels.as_mut());
            let bounds = [0, 0, size.width() as i32, size.height() as i32];
            let mask = brushpen::paint::paint_page(&records, origin, bounds).unwrap();
            let painted = mask.iter().filter(|p| p[3] > 0).count();
            assert!(painted > 0);
            let error: usize = pixels
                .pixels()
                .iter()
                .zip(&mask)
                .map(|(pixel, rgba)| {
                    let expected = theme
                        .on_surface(color, f64::from(rgba[3]) / 255.)
                        .background();
                    usize::from(pixel.red().abs_diff(expected.r))
                })
                .sum();
            // Allow a byte of rounding per painted pixel when compositing.
            assert!(
                error <= painted,
                "replay={replay}, error={error}, painted={painted}"
            );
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
            assert!(plan_page(&stroke).is_none());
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
            let ink = plan_page(&stroke).unwrap().sample().unwrap();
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
            let mut limit = IMAGE_COST;
            assert!(
                tiles(
                    Stamps::Pencil(&ink.records),
                    &ink.sample_ends,
                    ink.origin,
                    ink.color,
                    true,
                    &mut limit
                )
                .is_none()
            );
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
            assert!(plan_page(&other).is_none());
        }
        stroke.tilts.pop();
        assert!(plan_page(&stroke).is_none());
    }
}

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

fn pencil_swipe(line: u16) -> Stroke {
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
fn running_out_of_replay_work_mid_stroke_discards_only_the_partial_sequence() {
    let stroke = pencil_swipe(0);
    let ink = pencil_plan(&stroke).unwrap().sample().unwrap();
    let texture = Texture {
        stamps: Stamps::Pencil(&ink.records),
        sample_ends: &ink.sample_ends,
        origin: ink.origin,
        color: ink.color,
    };
    let stage = |work| {
        let page = Budget::default();
        page.replay.set(work);
        let tiles = texture
            .stage(&mut WorkBudget::new(&page.paint), Some(&page.replay))
            .unwrap();
        (tiles, work - page.replay.get())
    };
    let (complete, required) = stage(MAX_STROKE_WORK);
    assert!(complete.fragments.len() > 1);

    // Fail only on the last fragment, after earlier frames have been paid for.
    let (limited, spent) = stage(required - 1);
    assert!(spent >= IMAGE_COST);
    assert!(limited.fragments.is_empty());
    assert_eq!(limited.finished.part.unwrap().0, stroke.points.len());
    assert_eq!(limited.finished.png, complete.finished.png);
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
    use crate::ink::test_strokes::{BRUSH_FRAME_ZLIB, BRUSH_PAYLOAD, serialized_brush};
    use crate::render::tests::{document, page_with_uncolored_stroke, rasterize_svg};
    use crate::{
        RenderOptions, layout_document, render_layout_page_replay_svg, render_layout_page_svg,
    };
    use flate2::read::ZlibDecoder;
    use std::io::Read;

    // Native GL readback of this serialized stroke. Its row order already
    // matches the page. Use only alpha so the same capture checks RGB ink.
    let mut frame = Vec::new();
    ZlibDecoder::new(BRUSH_FRAME_ZLIB)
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
                .zip(frame.as_chunks::<4>().0)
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
    let fixed = pixels(&stroke);
    assert!(area(&fixed) > area(&light));
    stroke.pressures.fill(1.);
    assert_eq!(pixels(&stroke), fixed);
    for p in &mut stroke.points {
        p.x += 11.;
        p.y -= 7.;
    }
    assert_eq!(pixels(&stroke), fixed);
}

#[test]
fn motion_below_tolerance_stamps_the_first_point_and_excessive_excursions_fall_back() {
    let mut stroke = pencil(0);
    stroke.points[1] = stroke.points[0];
    let tap = pixels(&stroke);
    assert!(tap.iter().any(|a| *a != 0));
    stroke.points[1].x += 0.125;
    assert_eq!(pixels(&stroke), tap);
    let ink = pencil_plan(&stroke).unwrap().sample().unwrap();
    assert_eq!(ink.sample_ends, [0, 1]);
    assert_eq!(ink.records[0][..2], [10., 20.]);

    stroke.points[1].x = 1_000_000.;
    assert!(pencil_plan(&stroke).is_none());
    let svg = render_objects(vec![stroke.into()], false);
    assert!(!svg.contains("image/png"));
}

#[test]
fn patterns_keep_gaps_and_the_source_timeline() {
    for line in 0..=2 {
        let stroke = pencil_swipe(line);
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

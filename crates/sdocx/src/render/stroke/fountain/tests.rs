use super::*;
#[cfg(feature = "pdf")]
use crate::render::vector::FinishedRetainedScene;
use crate::render::vector::{Svg, ViewBox};
use crate::{BoundingBox, Point};
use std::borrow::Cow;

fn shaded_stamp(direction: Point, count: usize) -> String {
    shaded_stamp_with_color(direction, count, "#000000", false)
}

fn shaded_stamp_with_color(direction: Point, count: usize, color: &str, replay: bool) -> String {
    let stroke = test_stroke();
    let mut paint = crate::prepare_stroke(&stroke, false);
    paint.points = Cow::Owned(vec![Point { x: 32., y: 32. }; count]);
    paint.dot_radii = Some(vec![20.; count]);
    paint.dot_directions = Some(vec![direction; count]);
    paint.bounds = Some(BoundingBox {
        x_min: 12.,
        y_min: 12.,
        x_max: 52.,
        y_max: 52.,
    });
    paint.color = color.into();
    paint.opacity = 0.6;
    let mut svg = Scene::new(Svg::new().width(64).height(64));
    assert!(render(&mut svg, &paint, replay, None));
    svg.finish()
}

fn preview(svg: &str) -> resvg::tiny_skia::Pixmap {
    let tree = resvg::usvg::Tree::from_str(svg, &resvg::usvg::Options::default()).unwrap();
    let mut pixmap = resvg::tiny_skia::Pixmap::new(64, 64).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut pixmap.as_mut(),
    );
    pixmap
}

#[derive(Default, Debug)]
struct V14AlphaComparison {
    pixels: usize,
    union_pixels: usize,
    native_support: usize,
    rendered_support: usize,
    absolute_error_sum: u64,
}

impl V14AlphaComparison {
    fn add_tile(&mut self, native: &[u8], rendered: &[u8]) {
        assert_eq!(native.len(), 64 * 64);
        assert_eq!(rendered.len(), native.len());
        self.pixels += native.len();
        for (&native, &rendered) in native.iter().zip(rendered) {
            let native_covered = native != 0;
            let rendered_covered = rendered != 0;
            self.native_support += native_covered as usize;
            self.rendered_support += rendered_covered as usize;
            self.union_pixels += (native_covered || rendered_covered) as usize;
            let error = native.abs_diff(rendered);
            self.absolute_error_sum += u64::from(error);
        }
    }

    fn mae_over_union(&self) -> f64 {
        self.absolute_error_sum as f64 / self.union_pixels.max(1) as f64
    }
}

fn v14_raster_tile(
    fixture_stroke: &Stroke,
    point: Point,
    radius: f64,
    direction: Point,
    output_scale: Option<f32>,
    raster_scale: f32,
) -> Vec<u8> {
    v14_raster_stamps(
        fixture_stroke,
        &[(point, radius, direction)],
        output_scale,
        raster_scale,
    )
}

fn v14_raster_stamps(
    fixture_stroke: &Stroke,
    stamps: &[(Point, f64, Point)],
    output_scale: Option<f32>,
    raster_scale: f32,
) -> Vec<u8> {
    let mut paint = crate::prepare_stroke(fixture_stroke, false);
    paint.profile = Some("FountainPen");
    paint.points = Cow::Owned(stamps.iter().map(|stamp| stamp.0).collect());
    paint.dot_radii = Some(stamps.iter().map(|stamp| stamp.1).collect());
    paint.dot_directions = Some(stamps.iter().map(|stamp| stamp.2).collect());
    paint.bounds = Some(BoundingBox {
        x_min: 0.0,
        y_min: 0.0,
        x_max: 64.0,
        y_max: 64.0,
    });
    paint.color = "#000000".into();
    paint.opacity = 1.0;
    paint.fountain_output_scale = output_scale;
    let mut svg = Scene::new(Svg::new().width(64).height(64));
    assert!(render(&mut svg, &paint, false, None));
    let tree = resvg::usvg::Tree::from_str(&svg.finish(), &resvg::usvg::Options::default())
        .expect("V14 scaled SVG parses for raster comparison");
    let mut pixmap = resvg::tiny_skia::Pixmap::new(64, 64).expect("64x64 target");
    // The capture projects around (32, 32), then flips glReadPixels rows
    // into top-to-bottom PNG order. Those two Y reversals cancel, so both
    // SVG axes scale positively around the same anchor in atlas space.
    let transform = resvg::tiny_skia::Transform::from_row(
        raster_scale,
        0.0,
        0.0,
        raster_scale,
        32.0 - 32.0 * raster_scale,
        32.0 - 32.0 * raster_scale,
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());
    pixmap
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|pixel| pixel[3])
        .collect()
}

fn v16_scene(stamps: &[(f64, f64, f64)], opacity: f64, replay: bool) -> String {
    v16_scene_with_output_scale(stamps, opacity, replay, None)
}

fn v16_scene_with_output_scale(
    stamps: &[(f64, f64, f64)],
    opacity: f64,
    replay: bool,
    output_scale: Option<f32>,
) -> String {
    let stroke = test_stroke();
    let mut paint = crate::prepare_stroke(&stroke, false);
    paint.profile = Some("FountainPen");
    paint.points = Cow::Owned(
        stamps
            .iter()
            .map(|(x, y, _)| Point { x: *x, y: *y })
            .collect(),
    );
    paint.dot_radii = Some(stamps.iter().map(|(_, _, r)| *r).collect());
    paint.dot_directions = None;
    paint.bounds = Some(BoundingBox {
        x_min: 0.,
        y_min: 0.,
        x_max: 64.,
        y_max: 64.,
    });
    paint.color = "#1a1a1a".into();
    paint.opacity = opacity;
    paint.fountain_output_scale = output_scale;
    let mut svg = Scene::new(Svg::new().width(64).height(64));
    assert!(render(&mut svg, &paint, replay, None));
    svg.finish()
}

#[test]
fn explicit_output_scale_uses_native_f32_device_geometry_and_keeps_pdf_radius() {
    let make_plan = |scale, radius| {
        let stroke = test_stroke();
        let mut paint = crate::prepare_stroke(&stroke, false);
        paint.profile = Some("FountainPen");
        paint.points = Cow::Owned(vec![Point { x: 32.25, y: 31.75 }]);
        paint.dot_radii = Some(vec![radius]);
        paint.dot_directions = None;
        paint.bounds = Some(BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: 64.0,
            y_max: 64.0,
        });
        paint.fountain_v17_rgb = Some(vec![[0.2, 0.4, 0.6]]);
        paint.fountain_output_scale = scale;
        V16Plan::prepare(&paint).unwrap()
    };
    for (scale, inverse_expected, extent_expected, inner_expected) in [
        (1.0_f32, 1.0_f32, 2.5_f32, 0.3_f32),
        (2.0_f32, 0.5_f32, 2.25_f32, 0.388_888_9_f32),
        (4.0_f32, 0.25_f32, 2.125_f32, 0.441_176_47_f32),
    ] {
        let plan = make_plan(Some(scale), 2.0);
        assert_eq!((1.0_f32 / scale).to_bits(), inverse_expected.to_bits());
        let stamp = plan.stamps[0];
        assert_eq!(stamp.extent_x.to_bits(), extent_expected.to_bits());
        assert_eq!(stamp.extent_y.to_bits(), extent_expected.to_bits());
        assert_eq!(
            stamp.gradient_key.inner,
            inner_expected.to_bits(),
            "device-space inner stop at {scale} px/page-unit"
        );
        #[cfg(feature = "pdf")]
        {
            let record = plan.radial_circle_records().unwrap()[0];
            assert_eq!(record[2].to_bits(), 2.0_f32.to_bits());
            assert_eq!(record[3].to_bits(), 2.0_f32.to_bits());
        }
    }
    let canonical = make_plan(None, 2.0);
    let explicit_one = make_plan(Some(1.0), 2.0);
    assert_eq!(
        canonical.stamps[0].x.to_bits(),
        explicit_one.stamps[0].x.to_bits()
    );
    assert_eq!(
        canonical.stamps[0].extent_x.to_bits(),
        explicit_one.stamps[0].extent_x.to_bits()
    );
    assert_eq!(
        canonical.stamps[0].gradient_key,
        explicit_one.stamps[0].gradient_key
    );
    assert_eq!(
        v16_scene_with_output_scale(&[(32.25, 31.75, 2.0)], 1.0, false, None),
        v16_scene_with_output_scale(&[(32.25, 31.75, 2.0)], 1.0, false, Some(1.0))
    );
    #[cfg(feature = "pdf")]
    {
        let thin_high_zoom = make_plan(Some(4.0), 0.25);
        let thin_record = thin_high_zoom.radial_circle_records().unwrap()[0];
        assert_eq!(thin_record[2].to_bits(), 0.25_f32.to_bits());
        assert_eq!(thin_record[3].to_bits(), 0.25_f32.to_bits());
    }
}

#[test]
fn invalid_output_scale_or_derived_geometry_rejects_the_whole_plan() {
    let stroke = test_stroke();
    let mut paint = crate::prepare_stroke(&stroke, false);
    paint.profile = Some("FountainPen");
    paint.points = Cow::Owned(vec![Point { x: 32.0, y: 32.0 }]);
    paint.dot_radii = Some(vec![2.0]);
    paint.dot_directions = None;
    paint.bounds = Some(BoundingBox {
        x_min: 0.0,
        y_min: 0.0,
        x_max: 64.0,
        y_max: 64.0,
    });
    paint.fountain_v17_rgb = Some(vec![[0.2, 0.4, 0.6]]);
    for scale in [f32::NAN, f32::INFINITY, 0.0, -1.0, f32::from_bits(1)] {
        paint.fountain_output_scale = Some(scale);
        assert!(V16Plan::prepare(&paint).is_none(), "accepted scale {scale}");
    }
    paint.fountain_output_scale = Some(f32::MAX);
    paint.dot_radii = Some(vec![f64::from(f32::MAX)]);
    assert!(
        V16Plan::prepare(&paint).is_none(),
        "accepted overflowed extents"
    );
}

fn atlas_inputs() -> Vec<(Point, f64, Point)> {
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    let mut cases = Vec::new();
    for radius in [0.1, 0.499, 0.5, 0.501, 0.75] {
        for (dx, dy) in [(1.0, 0.0), (0.0, 1.0), (diagonal, diagonal)] {
            for (x, y) in [(32.0, 32.0), (32.125, 32.25), (32.5, 32.5), (32.875, 32.75)] {
                cases.push((Point { x, y }, radius, Point { x: dx, y: dy }));
            }
        }
    }
    cases
}

#[test]
fn v14_scaled_addpoint_records_match_native_bytes() {
    use sha2::{Digest, Sha256};
    let mut records = Sha256::new();
    for (point, radius, direction) in atlas_inputs() {
        for scale in [1.0, 2.0, 4.0] {
            for lane in v14_native_addpoint_record(point, radius, direction, scale).unwrap() {
                records.update(lane.to_le_bytes());
            }
        }
    }
    assert_eq!(
        format!("{:x}", records.finalize()),
        "e11b04a1a807163f50bccde36e577cc591f56e0e546a1888af1b91273da2173f"
    );
}

#[test]
fn v14_scaled_svg_raster_metrics_against_archived_native_atlas() {
    let stroke = test_stroke();
    let decoder = png::Decoder::new(std::io::Cursor::new(include_bytes!(
        "../../../../tests/fixtures/native/render_brush/fountain-v14-fringe-atlas.png"
    )));
    let mut reader = decoder.read_info().unwrap();
    let mut atlas = vec![0; reader.output_buffer_size().unwrap()];
    let info = reader.next_frame(&mut atlas).unwrap();
    assert_eq!((info.width, info.height), (11520, 64));
    assert_eq!(info.color_type, png::ColorType::Grayscale);
    for (scale_index, scale) in [1.0, 2.0, 4.0].into_iter().enumerate() {
        let mut scaled = V14AlphaComparison::default();
        let mut canonical = V14AlphaComparison::default();
        for (index, (point, radius, direction)) in atlas_inputs().into_iter().enumerate() {
            let x = (index * 3 + scale_index) * 64;
            let native: Vec<_> = atlas
                .chunks_exact(info.width as usize)
                .flat_map(|row| row[x..x + 64].iter().copied())
                .collect();
            scaled.add_tile(
                &native,
                &v14_raster_tile(&stroke, point, radius, direction, Some(scale), scale),
            );
            canonical.add_tile(
                &native,
                &v14_raster_tile(&stroke, point, radius, direction, None, scale),
            );
        }
        assert_eq!(scaled.pixels, 60 * 64 * 64);
        assert!(scaled.native_support > 0 && scaled.rendered_support > 0);
        assert!(
            scaled.mae_over_union() < canonical.mae_over_union(),
            "output scale {scale}: scaled={scaled:?}, canonical={canonical:?}"
        );
    }
}

#[test]
fn v14_scaled_overlaps_combine_by_maximum_coverage() {
    let stroke = test_stroke();
    let scale = 2.;
    let direction = Point { x: 1., y: 0. };
    let center = Point { x: 32., y: 32. };
    let thin = (center, 0.1, direction);
    let wide = (center, 0.75, direction);
    let draw =
        |stamps: &[(Point, f64, Point)]| v14_raster_stamps(&stroke, stamps, Some(scale), scale);
    let once = draw(&[thin]);
    assert!(once.iter().any(|&alpha| alpha != 0));
    assert_eq!(draw(&[thin, thin]), once);
    let max: Vec<_> = once
        .into_iter()
        .zip(draw(&[wide]))
        .map(|(a, b)| a.max(b))
        .collect();
    assert_eq!(draw(&[thin, wide]), max);
}

#[test]
fn v14_scaled_route_is_vector_only_and_invalid_scale_keeps_canonical_svg() {
    let stroke = test_stroke();
    let mut paint = crate::prepare_stroke(&stroke, false);
    paint.points = Cow::Owned(vec![Point { x: 32.25, y: 31.75 }]);
    paint.dot_radii = Some(vec![0.1]);
    paint.dot_directions = Some(vec![Point { x: 1., y: 0. }]);
    paint.bounds = Some(BoundingBox {
        x_min: 0.,
        y_min: 0.,
        x_max: 64.,
        y_max: 64.,
    });
    let render_svg = |paint: &PreparedStroke<'_>| {
        let mut svg = Scene::new(Svg::new().width(64).height(64));
        assert!(render(&mut svg, paint, false, None));
        svg.finish()
    };
    let canonical = render_svg(&paint);
    for invalid in [f32::NAN, 0.0, -1.0, 1_000_001.0] {
        paint.fountain_output_scale = Some(invalid);
        assert_eq!(render_svg(&paint), canonical);
    }
    paint.fountain_output_scale = Some(4.0);
    let scaled = render_svg(&paint);
    assert!(scaled.contains("<mask"));
    assert!(scaled.contains("radialGradient"));
    let width_alpha = v14_native_addpoint_record(
        Point { x: 32.25, y: 31.75 },
        0.1,
        Point { x: 1.0, y: 0.0 },
        4.0,
    )
    .unwrap()[8];
    let serialized_opacities = scaled
        .match_indices("opacity=\"")
        .filter_map(|(start, _)| {
            scaled[start + 9..]
                .split('\"')
                .next()
                .and_then(|value| value.parse::<f32>().ok())
        })
        .collect::<Vec<_>>();
    assert!(
        serialized_opacities
            .iter()
            .any(|value| (*value - width_alpha).abs() < 1e-6)
    );
    assert!(!scaled.contains("<image"));
    assert!(resvg::usvg::Tree::from_str(&scaled, &resvg::usvg::Options::default()).is_ok());
}

#[cfg(feature = "pdf")]
#[test]
fn v16_slice_bounds_include_shader_fringe_and_touching_edges() {
    use crate::{LayoutPage, Page};

    let stroke = test_stroke();
    let mut paint = crate::prepare_stroke(&stroke, false);
    paint.profile = Some("FountainPen");
    paint.points = Cow::Owned(vec![Point { x: 10.0, y: 10.0 }]);
    paint.dot_radii = Some(vec![0.25]);
    paint.dot_directions = None;
    paint.bounds = Some(BoundingBox {
        x_min: 0.0,
        y_min: 0.0,
        x_max: 20.0,
        y_max: 20.0,
    });
    let page = LayoutPage {
        page: Page {
            uuid: "slice-test".to_owned(),
            width: 100,
            height: 100,
            content_bbox: BoundingBox::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: Vec::new(),
        },
        source_page_index: 0,
        body_text: None,
    };
    let touching = crate::render::PageSlice::new_for_page(&page, 11, 10, false).unwrap();
    let separated = crate::render::PageSlice::new_for_page(&page, 12, 10, false).unwrap();
    let plan = PaintPlan::prepare(&paint, true).unwrap();
    assert!(!plan.outside(touching), "the V16 +0.5 extent touches y=11");
    assert!(plan.outside(separated), "the V16 fringe ends before y=12");

    // Compare identical viewports with culling on/off, including a visible
    // fringe and the adjacent empty slice. This is transport equivalence,
    // not a native pixel oracle.
    for y in [10, 11, 12] {
        let request = crate::render::PageSceneRequest::sliced(&page, y, 10, false).unwrap();
        let images = [request, request.with_fountain_paint_culling(false)].map(|request| {
            let mut scene =
                Scene::new(Svg::new().width(64).height(10).view_box(ViewBox::unrounded(
                    0.,
                    f64::from(y),
                    64.,
                    10.,
                )));
            assert!(render(&mut scene, &paint, false, request.slice()));
            preview(&scene.finish())
        });
        assert!(images[0].data() == images[1].data(), "slice y={y}");
        if y == 10 {
            assert!(images[0].pixels().iter().any(|pixel| pixel.alpha() > 0));
        }
    }
}

#[test]
fn fountain_gradient_follows_tangent_and_applies_opacity_once() {
    let horizontal = shaded_stamp(Point { x: 1., y: 0. }, 1);
    let image = preview(&horizontal);
    // At pixel center x=48.5, normalized tangent distance is 0.825.
    let expected = 255. * 0.6 * (1. - 1.86 * (0.825 - 0.5));
    assert!((image.pixel(48, 32).unwrap().alpha() as f64 - expected).abs() < 2.);
    assert!((image.pixel(32, 48).unwrap().alpha() as i32 - 153).abs() <= 1);
    let repeated = preview(&shaded_stamp(Point { x: 1., y: 0. }, 2));
    // Check the filled interior; edge antialiasing belongs to the Svg
    // consumer and can differ when coincident boundaries are drawn twice.
    for y in 14..50 {
        for x in 14..50 {
            if (x as f64 + 0.5 - 32.).hypot(y as f64 + 0.5 - 32.) < 18. {
                assert_eq!(
                    image.pixel(x, y),
                    repeated.pixel(x, y),
                    "overlap at {x},{y}"
                );
            }
        }
    }
    let vertical = preview(&shaded_stamp(Point { x: 0., y: 1. }, 1));
    assert_eq!(image.pixel(48, 32), vertical.pixel(32, 48));
    assert!(!horizontal.contains("<image"));
    assert_eq!(horizontal.matches("<filter ").count(), 1);
    assert_eq!(horizontal.matches("<feColorMatrix").count(), 1);
}

#[test]
fn v14_colorizer_keeps_tint_opacity_and_replay_parts() {
    let svg = shaded_stamp_with_color(Point { x: 1., y: 0. }, 2, "#336699", false);
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let filter = xml
        .descendants()
        .find(|node| node.has_tag_name("filter"))
        .unwrap();
    assert_eq!(filter.attribute("filterUnits"), Some("userSpaceOnUse"));
    assert_eq!(
        filter.attribute("color-interpolation-filters"),
        Some("sRGB")
    );
    let matrix = xml
        .descendants()
        .find(|node| node.has_tag_name("feColorMatrix"))
        .unwrap();
    let values = svgtypes::NumberListParser::from(matrix.attribute("values").unwrap())
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    assert_eq!(values.len(), 20);
    assert_eq!(values[4], 0x33 as f64 / 255.);
    assert_eq!(values[9], 0x66 as f64 / 255.);
    assert_eq!(values[14], 0x99 as f64 / 255.);
    assert_eq!(&values[15..], &[1., 0., 0., 0., 0.]);
    assert_eq!(
        xml.descendants()
            .filter(|node| node.attribute("filter").is_some())
            .count(),
        1
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.attribute("opacity").is_some())
            .count(),
        1,
        "saved opacity is applied once on the filtered source"
    );
    let tinted = preview(&svg);
    let pixel = tinted.pixel(48, 32).unwrap();
    let expected_alpha = 255. * 0.6 * (1. - 1.86 * (0.825 - 0.5));
    assert!((pixel.alpha() as f64 - expected_alpha).abs() <= 2.);
    let expected_channel = |channel: u8| (channel as f64 * expected_alpha / 255.).round() as u8;
    for (actual, expected) in [
        (pixel.red(), expected_channel(0x33)),
        (pixel.green(), expected_channel(0x66)),
        (pixel.blue(), expected_channel(0x99)),
    ] {
        assert!((actual as i16 - expected as i16).abs() <= 1);
    }
    assert!(!svg.contains("<image"));
    assert!(!svg.contains("<feImage"));

    let replay = shaded_stamp_with_color(Point { x: 1., y: 0. }, 2, "#336699", true);
    let replay_xml = roxmltree::Document::parse(&replay).unwrap();
    let parts = replay_xml
        .descendants()
        .filter_map(|node| node.attribute("data-replay-part"))
        .collect::<Vec<_>>();
    assert_eq!(parts, ["1", "2"]);
}

#[test]
fn v16_svg_fields_match_native_unit_scale_records() {
    for (radius, extent_bits, inner_bits, alpha_bits) in [
        (0.1, 0x3f800000, 0x00000000, 0x3e4ccccd),
        (0.499, 0x3f800000, 0x00000000, 0x3f7f7ced),
        (0.5, 0x3f800000, 0x00000000, 0x3f800000),
        (0.501, 0x3f8020c4, 0x3a02ee7c, 0x3f800000),
        (1.0, 0x3fc00000, 0x3e2aaaab, 0x3f800000),
        (2.0, 0x40200000, 0x3e99999a, 0x3f800000),
    ] {
        let extent = f32::from_bits(extent_bits);
        let inner = f32::from_bits(inner_bits);
        let alpha = f32::from_bits(alpha_bits);
        let svg = v16_scene(&[(32.25, 32.25, radius)], 1., false);
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let transform = xml
            .descendants()
            .filter_map(|node| node.attribute("transform"))
            .find(|value| value.starts_with("matrix("))
            .unwrap();
        let matrix: Vec<f32> = transform
            .strip_prefix("matrix(")
            .unwrap()
            .strip_suffix(')')
            .unwrap()
            .split(|c: char| c == ',' || c.is_ascii_whitespace())
            .filter(|part| !part.is_empty())
            .map(|part| part.parse().unwrap())
            .collect();
        assert_eq!(matrix, [extent, 0., 0., extent, 32.25, 32.25]);
        let stops: Vec<(f32, f32)> = xml
            .descendants()
            .filter(|node| node.has_tag_name("stop"))
            .map(|node| {
                (
                    node.attribute("offset").unwrap().parse().unwrap(),
                    node.attribute("stop-opacity").unwrap().parse().unwrap(),
                )
            })
            .collect();
        let mut expected = vec![(0., alpha)];
        if inner > 0. {
            expected.push((inner + inner, alpha));
        }
        expected.push((1., 0.));
        assert_eq!(stops, expected, "radius {radius}");
    }
}

#[test]
fn v16_unit_scale_radial_stops_match_rtv5_numeric_witnesses() {
    // Independent RTV5 AddPoint + fragment-shader witnesses at sx=sy=1:
    // r=.1 => extent 1, A=.2, inner=0; center=.2, u=.5 => .1.
    // r=.5 => extent 1, A=1, inner=0.
    // r=2 => extent 2.5, A=1, inner=.3 (u plateau ends at .6).
    let svg = v16_scene(
        &[
            (12.5, 12.5, 0.1),
            (24.5, 24.5, 0.499),
            (36.5, 36.5, 0.5),
            (48.5, 48.5, 0.501),
            (55.5, 55.5, 2.0),
        ],
        1.,
        false,
    );
    let xml = roxmltree::Document::parse(&svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("rect"))
            .count(),
        5,
        "unit-scale thin and full-width stamps share the native quad"
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("circle"))
            .count(),
        0
    );
    let gradients = xml
        .descendants()
        .filter(|node| node.has_tag_name("radialGradient"))
        .collect::<Vec<_>>();
    // .1 and .499 have the same inner stop but distinct width alpha.
    // .5 and .501 are distinct at float32, while repeat parameters share.
    assert_eq!(gradients.len(), 5);
    let stops = |gradient: roxmltree::Node<'_, '_>| {
        gradient
            .children()
            .filter(|node| node.has_tag_name("stop"))
            .map(|node| {
                (
                    node.attribute("offset").unwrap().parse::<f32>().unwrap(),
                    node.attribute("stop-opacity")
                        .unwrap()
                        .parse::<f32>()
                        .unwrap(),
                )
            })
            .collect::<Vec<_>>()
    };
    let tiny = gradients
        .iter()
        .find(|gradient| (stops(**gradient)[0].1 - 0.2).abs() < 1e-6)
        .unwrap();
    let tiny_stops = stops(*tiny);
    assert_eq!(tiny_stops, [(0., 0.2), (1., 0.)]);
    assert!((0.2_f32 * (1.0_f32 - 0.5_f32) - 0.1_f32).abs() < f32::EPSILON);
    let large = gradients
        .iter()
        .find(|gradient| {
            let values = stops(**gradient);
            values.len() == 3 && values[1].0 > 0.5
        })
        .unwrap();
    let large_stops = stops(*large);
    assert_eq!(large_stops[0], (0., 1.));
    assert!((large_stops[1].0 - 0.6).abs() < 1e-6);
    assert_eq!(large_stops[1].1, 1.);
    assert_eq!(large_stops[2], (1., 0.));
    assert!(!svg.contains("<image"));
    assert!(!svg.contains("<filter "));
    assert!(!svg.contains("<feColorMatrix"));
}

#[test]
fn v16_production_plan_matches_captured_rtv5_upload_records() {
    let source = test_stroke();
    let mut paint = crate::prepare_stroke(&source, false);
    paint.profile = Some("FountainPen");
    paint.dot_directions = None;
    paint.bounds = Some(BoundingBox {
        x_min: 0.,
        y_min: 0.,
        x_max: 2048.,
        y_max: 2048.,
    });
    paint.color = "#000000".into();
    paint.opacity = 1.;
    for (x, y, radius, extent, inner) in [
        (0x44666bd4, 0x44b39310, 0x3f7d5d6b, 0x3fbeaeb6, 0x3e284ee6),
        (0x44671f90, 0x44b46194, 0x3f845a7e, 0x3fc45a7e, 0x3e323c0f),
        (0x4467b9d4, 0x44b37f10, 0x3f7ebc79, 0x3fbf5e3c, 0x3e298a22),
    ] {
        paint.points = Cow::Owned(vec![Point {
            x: f32::from_bits(x).into(),
            y: f32::from_bits(y).into(),
        }]);
        paint.dot_radii = Some(vec![f32::from_bits(radius).into()]);
        let plan = V16Plan::prepare(&paint).unwrap();
        let [stamp] = plan.stamps.as_slice() else {
            panic!("expected one native stamp")
        };
        assert_eq!(
            [
                stamp.x.to_bits(),
                stamp.y.to_bits(),
                stamp.extent_x.to_bits(),
                stamp.extent_y.to_bits(),
                stamp.gradient_key.inner,
                stamp.gradient_key.alpha
            ],
            [x, y, extent, extent, inner, 1.0f32.to_bits()]
        );
    }
}

#[test]
fn v16_instances_source_over_with_argb_alpha_per_stamp() {
    let one_svg = v16_scene(&[(32.5, 32.5, 0.1)], 1., false);
    let xml = roxmltree::Document::parse(&one_svg).unwrap();
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("rect"))
            .count(),
        1,
        "partial alphaByWidth uses the quad and its existing radial field"
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.has_tag_name("filter"))
            .count(),
        0
    );
    assert_eq!(
        xml.descendants()
            .filter(|node| node.attribute("opacity").is_some())
            .count(),
        0,
        "native ARGB alpha belongs to each V16 instance"
    );
    assert!(
        !xml.descendants()
            .any(|node| node.has_tag_name("rect") && node.attribute("fill") == Some("#000000"))
    );
    let gradient = xml
        .descendants()
        .find(|node| node.has_tag_name("radialGradient"))
        .unwrap();
    assert_eq!(
        gradient
            .children()
            .find(|node| node.has_tag_name("stop"))
            .unwrap()
            .attribute("stop-color"),
        Some("#1a1a1a")
    );
    assert!(!one_svg.contains("<image"));
    let one = preview(&one_svg);
    // Pixel center coincides with the stamp center: native shader A=.2.
    assert!(
        (one.pixel(32, 32).unwrap().alpha() as i32 - 51).abs() <= 1,
        "one center alpha {}",
        one.pixel(32, 32).unwrap().alpha()
    );
    let alpha = preview(&v16_scene(&[(32.5, 32.5, 0.1)], 0.5, false));
    // One instance has shader coverage .2 and source ARGB alpha .5.
    assert!((alpha.pixel(32, 32).unwrap().alpha() as i32 - 26).abs() <= 1);

    let overlap = preview(&v16_scene(
        &[(32.5, 32.5, 0.1), (32.75, 32.5, 0.15)],
        1.,
        false,
    ));
    // At the first center, the instance alphas are .2 and .225. V16 draws
    // with source-over, so .2 + .225 * (1-.2) = .38.
    assert!(
        (overlap.pixel(32, 32).unwrap().alpha() as i32 - 97).abs() <= 1,
        "overlap alpha was {}",
        overlap.pixel(32, 32).unwrap().alpha()
    );
    let partial_overlap = preview(&v16_scene(
        &[(32.5, 32.5, 0.1), (32.75, 32.5, 0.15)],
        0.5,
        false,
    ));
    // The source alpha multiplies each instance before blending: .1 +
    // .1125 * (1-.1) = .20125 (51/255 after rasterization).
    assert!(
        (partial_overlap.pixel(32, 32).unwrap().alpha() as i32 - 51).abs() <= 1,
        "partial-alpha overlap was {}",
        partial_overlap.pixel(32, 32).unwrap().alpha()
    );
    let replay = v16_scene(&[(32.5, 32.5, 0.1), (32.75, 32.5, 0.15)], 1., true);
    let xml = roxmltree::Document::parse(&replay).unwrap();
    assert!(
        xml.descendants()
            .any(|node| { node.attribute("transform") == Some("matrix(1,0,0,1,32.5,32.5)") }),
        "native fractional stamp centers must survive transform serialization"
    );
    let parts = xml
        .descendants()
        .filter_map(|node| node.attribute("data-replay-part"))
        .collect::<Vec<_>>();
    assert_eq!(parts, ["1", "2"]);
    assert!(!replay.contains("<image"));
    assert!(!replay.contains("<filter "));
    assert!(!replay.contains("mix-blend-mode:lighten"));
}

#[cfg(feature = "pdf")]
#[test]
fn fountain_pdf_retains_vector_shading_and_blending() {
    let page = crate::RenderedPage {
        text_diagnostics: Vec::new(),
        object_diagnostics: Vec::new(),
        geometry_diagnostics: Vec::new(),
        paint_diagnostics: Vec::new(),
        background_diagnostics: Vec::new(),
        source_page_index: 0,
        width: 64,
        height: 64,
        svg: shaded_stamp(Point { x: 1., y: 0. }, 2),
    };
    let bytes = crate::render_svg_pages_pdf(&[page], &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let mut shading = false;
    let mut lighten = false;
    for object in pdf.objects.values() {
        let dict = match object {
            lopdf::Object::Dictionary(dict) => dict,
            lopdf::Object::Stream(stream) => &stream.dict,
            _ => continue,
        };
        assert_ne!(
            dict.get(b"Subtype").and_then(lopdf::Object::as_name).ok(),
            Some(b"Image".as_slice())
        );
        shading |= dict.has(b"ShadingType");
        lighten |=
            dict.get(b"BM").and_then(lopdf::Object::as_name).ok() == Some(b"Lighten".as_slice());
    }
    assert!(shading, "gradient must remain a PDF shading");
    assert!(
        lighten,
        "maximum coverage must retain its vector blend mode"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn v16_pdf_retains_radial_opacity_shading_and_source_over_without_images() {
    let page = crate::RenderedPage {
        text_diagnostics: Vec::new(),
        object_diagnostics: Vec::new(),
        geometry_diagnostics: Vec::new(),
        paint_diagnostics: Vec::new(),
        background_diagnostics: Vec::new(),
        source_page_index: 0,
        width: 64,
        height: 64,
        svg: v16_scene(&[(32.5, 32.5, 2.)], 0.5, false),
    };
    let bytes = crate::render_svg_pages_pdf(&[page], &crate::PdfOptions::default()).unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let mut radial_shading = false;
    let mut non_normal_blend = false;
    for object in pdf.objects.values() {
        let dict = match object {
            lopdf::Object::Dictionary(dict) => dict,
            lopdf::Object::Stream(stream) => &stream.dict,
            _ => continue,
        };
        assert_ne!(
            dict.get(b"Subtype").and_then(lopdf::Object::as_name).ok(),
            Some(b"Image".as_slice())
        );
        if dict.has(b"ShadingType") {
            radial_shading |= dict
                .get(b"ShadingType")
                .and_then(lopdf::Object::as_i64)
                .is_ok_and(|kind| kind == 3);
        }
        non_normal_blend |=
            dict.get(b"BM").and_then(lopdf::Object::as_name).ok() == Some(b"Lighten".as_slice());
    }
    assert!(
        radial_shading,
        "V16 radial opacity must remain a PDF shading"
    );
    assert!(
        !non_normal_blend,
        "V16 instances use source-over compositing"
    );
}

#[cfg(feature = "pdf")]
#[test]
fn v16_uniform_stamps_admit_native_quads_and_bounded_partial_alpha_pdf() {
    let stroke = test_stroke();
    let make_paint = |opacity, output_scale| {
        let mut paint = crate::prepare_stroke(&stroke, false);
        paint.profile = Some("FountainPen");
        paint.points = Cow::Owned(vec![Point { x: 32.25, y: 31.75 }; 2]);
        paint.dot_radii = Some(vec![1.5; 2]);
        paint.dot_directions = None;
        paint.bounds = Some(BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: 64.0,
            y_max: 64.0,
        });
        paint.color = "#336699".into();
        paint.opacity = opacity;
        paint.fountain_v17_rgb = None;
        paint.fountain_output_scale = output_scale;
        paint
    };
    let render_retained = |paint: &PreparedStroke<'_>| {
        let mut scene = Scene::new(Svg::new().width(64).height(64));
        scene.retain_native_paint();
        assert!(render(&mut scene, paint, false, None));
        let FinishedRetainedScene { svg, text, ink, .. } = scene.finish_retained();
        (svg, ink, text)
    };

    let mut ordinary = Scene::new(Svg::new().width(64).height(64));
    assert!(render(&mut ordinary, &make_paint(0.5, None), false, None));
    let ordinary = ordinary.finish();
    let ordinary_document = roxmltree::Document::parse(&ordinary).unwrap();
    let quads = ordinary_document
        .descendants()
        .filter(|node| node.has_tag_name("rect"))
        .collect::<Vec<_>>();
    assert_eq!(quads.len(), 2);
    assert!(
        quads
            .iter()
            .all(|quad| quad.attribute("shape-rendering") == Some("crispEdges"))
    );

    let (svg, ink, text) = render_retained(&make_paint(1.0, None));
    assert!(
        !svg.contains("shape-rendering"),
        "retained PDF paint keeps its existing sampling path"
    );
    assert!(
        svg.contains("<rect"),
        "opaque canonical V16 uses native quad bounds"
    );
    let document = roxmltree::Document::parse(&svg).unwrap();
    let quad = document
        .descendants()
        .find(|node| node.has_tag_name("rect"))
        .unwrap();
    for (name, expected) in [("x", -1.0), ("y", -1.0), ("width", 2.0), ("height", 2.0)] {
        assert_eq!(
            quad.attribute(name).unwrap().parse::<f64>().unwrap(),
            expected
        );
    }
    assert!(!svg.contains("<circle"));
    let entries = ink.iter().collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    let crate::render::native_ink::NativeInkPayload::RadialCircles {
        records,
        saved_alpha,
    } = &entries[0].1.payload
    else {
        panic!("expected ordinary V16 native radial-circle payload");
    };
    assert_eq!(
        &records[0][6..9],
        &[
            0x33 as f32 / 255.0,
            0x66 as f32 / 255.0,
            0x99 as f32 / 255.0,
        ]
    );
    assert_eq!(records.len(), 2);
    assert_eq!(*saved_alpha, 1.0);
    assert!(
        svg.contains("fill=\""),
        "ordinary V16 SVG geometry remains emitted"
    );

    let scene = crate::render::RenderedScene {
        page: crate::RenderedPage::new(0, 64, 64, svg),
        text,
        ink,
        text_error: None,
    };
    let bytes = crate::pdf::render_native_scene_pdf_for_test(&scene, &crate::PdfOptions::default())
        .unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let mut circle_form = false;
    for object in pdf.objects.values() {
        let lopdf::Object::Stream(stream) = object else {
            continue;
        };
        let subtype = stream
            .dict
            .get(b"Subtype")
            .and_then(lopdf::Object::as_name)
            .ok();
        assert_ne!(subtype, Some(b"Image".as_slice()));
        if subtype != Some(b"Form".as_slice()) {
            continue;
        }
        let content = stream.decompressed_content().unwrap_or_default();
        let operators = lopdf::content::Content::decode(&content).unwrap();
        let Some(fill) = operators
            .operations
            .iter()
            .find(|operation| operation.operator == "rg")
        else {
            continue;
        };
        if !operators
            .operations
            .iter()
            .any(|operation| operation.operator == "c")
        {
            continue;
        }
        let rgb = fill
            .operands
            .iter()
            .map(|operand| f64::from(operand.as_float().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(rgb.len(), 3);
        for (actual, expected) in rgb.iter().zip([51.0 / 255.0, 102.0 / 255.0, 153.0 / 255.0]) {
            assert!((actual - expected).abs() < 1e-6, "PDF fill color {rgb:?}");
        }
        let ext_gstate = stream
            .dict
            .get(b"Resources")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"ExtGState")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"GS0")
            .unwrap()
            .as_reference()
            .unwrap();
        let state = pdf.objects.get(&ext_gstate).unwrap().as_dict().unwrap();
        assert_eq!(state.get(b"ca").unwrap().as_float().unwrap(), 1.0);
        assert_eq!(
            operators
                .operations
                .iter()
                .filter(|operation| operation.operator == "gs")
                .count(),
            2,
            "opaque alpha state is invoked per circle"
        );
        circle_form = true;
    }
    assert!(circle_form, "opaque uniform V16 emits a vector circle Form");

    let (partial_svg, partial_alpha_ink, partial_text) = render_retained(&make_paint(0.5, None));
    assert!(
        partial_svg.contains("<rect"),
        "partial-opacity canonical V16 uses the native quad"
    );
    assert!(
        partial_alpha_ink.iter().count() == 1,
        "canonical partial opacity is admitted to the bounded PDF circle route"
    );
    let partial_entries = partial_alpha_ink.iter().collect::<Vec<_>>();
    let crate::render::native_ink::NativeInkPayload::RadialCircles {
        records: partial_records,
        saved_alpha: partial_saved_alpha,
    } = &partial_entries[0].1.payload
    else {
        panic!("expected ordinary V16 partial-alpha circle payload");
    };
    assert_eq!(partial_records.len(), 2);
    assert_eq!(*partial_saved_alpha, 0.5);
    assert_eq!(partial_entries[0].1.opacity, 1.0);

    let partial_scene = crate::render::RenderedScene {
        page: crate::RenderedPage::new(0, 64, 64, partial_svg),
        text: partial_text,
        ink: partial_alpha_ink,
        text_error: None,
    };
    let partial_pdf_bytes =
        crate::pdf::render_native_scene_pdf_for_test(&partial_scene, &crate::PdfOptions::default())
            .unwrap();
    let partial_pdf = lopdf::Document::load_mem(&partial_pdf_bytes).unwrap();
    let mut partial_circle_form = false;
    for object in partial_pdf.objects.values() {
        let lopdf::Object::Stream(stream) = object else {
            continue;
        };
        let subtype = stream
            .dict
            .get(b"Subtype")
            .and_then(lopdf::Object::as_name)
            .ok();
        assert_ne!(subtype, Some(b"Image".as_slice()));
        if subtype != Some(b"Form".as_slice()) {
            continue;
        }
        let content = stream.decompressed_content().unwrap_or_default();
        let operators = lopdf::content::Content::decode(&content).unwrap();
        if !operators
            .operations
            .iter()
            .any(|operation| operation.operator == "c")
        {
            continue;
        }
        let gs_calls = operators
            .operations
            .iter()
            .filter(|operation| operation.operator == "gs")
            .collect::<Vec<_>>();
        assert_eq!(gs_calls.len(), 2, "one ExtGState invocation per stamp");
        assert!(gs_calls.iter().all(|call| {
            call.operands.len() == 1 && call.operands[0].as_name().ok() == Some(b"GS0".as_slice())
        }));
        let ext_gstate = stream
            .dict
            .get(b"Resources")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"ExtGState")
            .unwrap()
            .as_dict()
            .unwrap()
            .get(b"GS0")
            .unwrap()
            .as_reference()
            .unwrap();
        let state = partial_pdf
            .objects
            .get(&ext_gstate)
            .unwrap()
            .as_dict()
            .unwrap();
        assert_eq!(state.get(b"ca").unwrap().as_float().unwrap(), 0.5);
        let group = stream.dict.get(b"Group").unwrap().as_dict().unwrap();
        assert!(matches!(group.get(b"I"), Ok(lopdf::Object::Boolean(true))));
        assert!(matches!(group.get(b"K"), Ok(lopdf::Object::Boolean(false))));
        partial_circle_form = true;
    }
    assert!(
        partial_circle_form,
        "partial-alpha ordinary V16 PDF remains vector-only"
    );
    let mut thin = make_paint(1.0, None);
    thin.dot_radii = Some(vec![0.1; 2]);
    let mut public_svg_scene = Scene::new(Svg::new().width(64).height(64));
    assert!(render(&mut public_svg_scene, &thin, false, None));
    let public_svg = public_svg_scene.finish();
    assert!(
        public_svg.contains("<rect") && !public_svg.contains("<circle"),
        "public unit-scale thin SVG uses native quad geometry"
    );
    let (thin_svg, thin_ink, thin_text) = render_retained(&thin);
    assert!(
        thin_svg.contains("<circle"),
        "retained-PDF partial width coverage keeps legacy circle geometry"
    );
    assert!(!thin_svg.contains("<rect"));
    assert!(
        thin_ink.is_empty(),
        "partial width coverage stays outside the full-coverage circle sidecar"
    );
    let thin_scene = crate::render::RenderedScene {
        page: crate::RenderedPage::new(0, 64, 64, thin_svg),
        text: thin_text,
        ink: thin_ink,
        text_error: None,
    };
    let thin_pdf_bytes =
        crate::pdf::render_native_scene_pdf_for_test(&thin_scene, &crate::PdfOptions::default())
            .unwrap();
    let thin_pdf = lopdf::Document::load_mem(&thin_pdf_bytes).unwrap();
    let mut radial_shading = false;
    for object in thin_pdf.objects.values() {
        let dict = match object {
            lopdf::Object::Dictionary(dict) => dict,
            lopdf::Object::Stream(stream) => &stream.dict,
            _ => continue,
        };
        assert_ne!(
            dict.get(b"Subtype").and_then(lopdf::Object::as_name).ok(),
            Some(b"Image".as_slice()),
            "thin V16 PDF remains vector-only"
        );
        radial_shading |= dict
            .get(b"ShadingType")
            .and_then(lopdf::Object::as_i64)
            .is_ok_and(|kind| kind == 3);
    }
    assert!(
        radial_shading,
        "partial width coverage uses the retained radial-shading PDF path"
    );
    for scale in [0.5, 2.0] {
        let scaled = make_paint(0.5, Some(scale));
        let mut svg_scene = Scene::new(Svg::new().width(64).height(64));
        assert!(render(&mut svg_scene, &scaled, false, None));
        let svg = svg_scene.finish();
        assert!(svg.contains("<rect") && !svg.contains("<circle"));
        let (retained_svg, retained_ink, _) = render_retained(&scaled);
        assert!(retained_svg.contains("<circle") && !retained_svg.contains("<rect"));
        assert!(retained_ink.is_empty());
    }
    let (scaled_svg, scaled_opaque_ink, _) = render_retained(&make_paint(1.0, Some(2.0)));
    assert!(
        scaled_svg.contains("<circle"),
        "noncanonical scale keeps legacy geometry"
    );
    assert!(!scaled_svg.contains("<rect"));
    assert_eq!(scaled_opaque_ink.iter().count(), 1);
    let (_, scaled_partial_ink, _) = render_retained(&make_paint(0.5, Some(2.0)));
    assert!(
        scaled_partial_ink.is_empty(),
        "partial opacity outside unit scale retains the shading fallback"
    );

    let invalid = make_paint(1.01, None);
    let mut invalid_scene = Scene::new(Svg::new().width(64).height(64));
    invalid_scene.retain_native_paint();
    assert!(!render(&mut invalid_scene, &invalid, false, None));
    assert!(invalid_scene.native_ink().is_empty());
}

#[cfg(feature = "pdf")]
#[test]
fn v17_rainbow_pdf_uses_bounded_circles_and_falls_back_atomically() {
    let render_one = |radius: f64, retained: bool, count: usize| {
        let stroke = test_stroke();
        let mut paint = crate::prepare_stroke(&stroke, false);
        paint.profile = Some("FountainPen");
        paint.points = Cow::Owned(vec![Point { x: 32.25, y: 31.75 }; count]);
        paint.dot_radii = Some(vec![radius; count]);
        paint.dot_directions = None;
        paint.bounds = Some(BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: 64.0,
            y_max: 64.0,
        });
        paint.color = "#000000".into();
        paint.opacity = 0.5;
        paint.fountain_v17_rgb = Some(vec![[0.25, 0.5, 0.75]; count]);
        let mut scene = Scene::new(Svg::new().width(64).height(64));
        if retained {
            scene.retain_native_paint();
        }
        assert!(render(&mut scene, &paint, false, None));
        if retained {
            let FinishedRetainedScene { svg, text, ink, .. } = scene.finish_retained();
            return (svg, ink, text);
        }
        (
            scene.finish(),
            crate::render::native_ink::NativeInkRegistry::default(),
            crate::render::text::native::NativeTextRegistry::default(),
        )
    };

    let (_, wide_ink, _) = render_one(20.0, true, 1);
    assert_eq!(
        wide_ink.iter().count(),
        1,
        "wide full-coverage circles are supported"
    );
    let (fallback_svg, fallback_ink, _) = render_one(1.5, true, 4097);
    let (canonical_fallback_svg, _, _) = render_one(1.5, false, 4097);
    assert_eq!(fallback_svg, canonical_fallback_svg);
    assert!(fallback_ink.is_empty());
    let (_, thin_fallback_ink, _) = render_one(0.25, true, 1);
    assert!(
        thin_fallback_ink.is_empty(),
        "partial-coverage thin stamps retain the original SVG field"
    );

    let (svg, ink, text) = render_one(1.5, true, 1);
    assert!(
        svg.contains("<circle"),
        "V17 per-stamp RGB keeps legacy geometry"
    );
    assert!(!svg.contains("<rect"));
    let entries = ink.iter().collect::<Vec<_>>();
    assert_eq!(entries.len(), 1);
    assert_eq!(
        entries[0].1.opacity, 1.0,
        "saved opacity lives in the Form once"
    );
    let crate::render::native_ink::NativeInkPayload::RadialCircles {
        records,
        saved_alpha,
    } = &entries[0].1.payload
    else {
        panic!("expected Fountain V17 radial-circle payload");
    };
    assert_eq!(
        records[0][2], 1.5,
        "native radius is expanded extent minus the half-unit fringe"
    );
    assert_eq!(records[0][4], 0.0);
    assert_eq!(records[0][5], 1.0);
    assert_eq!(records[0][6..9], [0.25, 0.5, 0.75]);
    assert_eq!(*saved_alpha, 0.5);
    assert!(svg.contains("id=\"sdocx-native-ink-0\""));
    assert!(!svg.contains("<image"));

    let page = crate::RenderedPage {
        text_diagnostics: Vec::new(),
        object_diagnostics: Vec::new(),
        geometry_diagnostics: Vec::new(),
        paint_diagnostics: Vec::new(),
        background_diagnostics: Vec::new(),
        source_page_index: 0,
        width: 64,
        height: 64,
        svg,
    };
    let scene = crate::render::RenderedScene {
        page,
        text,
        ink,
        text_error: None,
    };
    let bytes = crate::pdf::render_scenes_pdf_with_progress(
        &[scene],
        &crate::PdfOptions::default(),
        &mut |_| {},
    )
    .unwrap();
    let pdf = lopdf::Document::load_mem(&bytes).unwrap();
    let mut circle_form = false;
    for object in pdf.objects.values() {
        let lopdf::Object::Stream(stream) = object else {
            continue;
        };
        assert_ne!(
            stream
                .dict
                .get(b"Subtype")
                .and_then(lopdf::Object::as_name)
                .ok(),
            Some(b"Image".as_slice()),
            "retained Fountain V17 remains vector-only"
        );
        if stream
            .dict
            .get(b"Subtype")
            .and_then(lopdf::Object::as_name)
            .ok()
            != Some(b"Form".as_slice())
        {
            continue;
        }
        let content = stream.decompressed_content().unwrap_or_default();
        let operators = lopdf::content::Content::decode(&content).unwrap();
        if operators
            .operations
            .iter()
            .any(|operation| operation.operator == "rg")
            && operators
                .operations
                .iter()
                .any(|operation| operation.operator == "c")
        {
            let group = stream.dict.get(b"Group").unwrap().as_dict().unwrap();
            assert!(matches!(group.get(b"I"), Ok(lopdf::Object::Boolean(true))));
            assert!(matches!(group.get(b"K"), Ok(lopdf::Object::Boolean(false))));
            assert!(
                !operators
                    .operations
                    .iter()
                    .any(|operation| operation.operator == "re")
            );
            circle_form = true;
        }
    }
    assert!(
        circle_form,
        "PDF marker is replaced with the radial-circle form"
    );
}

#[test]
fn saved_v16_argb_opacity_matches_native_draw_uniform() {
    let mut stroke = test_stroke();
    stroke.points = vec![
        Point { x: 20.0, y: 20.0 },
        Point { x: 35.0, y: 20.0 },
        Point { x: 50.0, y: 20.0 },
    ];
    stroke.pressures = vec![0.7; 3];
    stroke.timestamps = vec![0, 10, 20];
    stroke.rendering.as_mut().unwrap().advanced_settings = Some("18;0;100;".into());
    for (argb, uniform_bits) in [(0x8000_0000, 0x3f00_8081), (0xff00_0000, 0x3f80_0000)] {
        stroke.rendering.as_mut().unwrap().style.color_argb = Some(argb);
        let paint = crate::prepare_stroke(&stroke, false);
        assert_eq!(paint.profile, Some("FountainPen"));
        assert!(
            paint.dot_radii.is_some(),
            "native Fountain preparation must be admitted"
        );
        assert_eq!((paint.opacity as f32).to_bits(), uniform_bits);
    }
}

#[test]
fn v16_crisp_quad_matches_captured_radial_shader_pixels() {
    // Host Mesa direct shader replay, not native Drawing; replay-pair.json
    // SHA-256 7ddcd6f56d925aeaf7312ca435f52fcd5c89d3b8474d7e8a60508bb3d4764170.
    // Samples are top-down after the captured GL readback row flip.
    let stroke = test_stroke();
    let center = Point {
        x: f64::from(f32::from_bits(0x4304_d2ef)),
        y: f64::from(f32::from_bits(0x4353_619f)),
    };
    let cases = [
        (
            1.0_f32,
            128_u8,
            [1.0000000521540642, 0., 0., -0.9999999823048711, 0., 1080.],
            [
                0x4304_d2ef,
                0x4353_619f,
                0x3f80_0000,
                0x3f80_0000,
                0x3f80_0000,
                0,
                0x3e4c_cccd,
            ],
            [(132, 869, 2), (132, 868, 17), (133, 868, 8)],
        ),
        (
            2.0_f32,
            255_u8,
            [
                2.0000001043081284,
                0.,
                0.,
                -1.9999999646097422,
                -124.1989517211912,
                1297.3813676834106,
            ],
            [
                0x4304_d2ef,
                0x4353_619f,
                0x3f00_0000,
                0x3f00_0000,
                0x3f80_0000,
                0,
                0x3ecc_cccd,
            ],
            [(141, 875, 12), (140, 874, 4), (141, 874, 89)],
        ),
    ];

    for (q, alpha, matrix, native_record, pixels) in cases {
        let mut paint = crate::prepare_stroke(&stroke, false);
        paint.profile = Some("FountainPen");
        paint.points = Cow::Owned(vec![center]);
        paint.dot_radii = Some(vec![f64::from(0.1_f32)]);
        paint.dot_directions = None;
        paint.bounds = Some(BoundingBox {
            x_min: 0.,
            y_min: 0.,
            x_max: 1920.,
            y_max: 1080.,
        });
        paint.color = "#000000".into();
        paint.opacity = f64::from(alpha as f32 / 255.0);
        paint.fountain_v17_rgb = None;
        paint.fountain_output_scale = Some(q);
        let stamp = V16Plan::prepare(&paint).unwrap().stamps[0];
        assert_eq!(
            [
                stamp.x.to_bits(),
                stamp.y.to_bits(),
                stamp.extent_x.to_bits(),
                stamp.extent_y.to_bits(),
                1.0_f32.to_bits(),
                stamp.gradient_key.inner,
                stamp.gradient_key.alpha,
            ],
            native_record,
            "native seven-float record at q={q}, alpha={alpha}"
        );

        let mut scene = Scene::new(
            Svg::new()
                .width(1920)
                .height(1080)
                .view_box(ViewBox::new(0., 0., 1920., 1080., 1)),
        );
        scene.scope(
            Group::new().transformed(Transform::matrix_unrounded(matrix)),
            |svg| assert!(render(svg, &paint, false, None)),
        );
        let tree =
            resvg::usvg::Tree::from_str(&scene.finish(), &resvg::usvg::Options::default()).unwrap();
        let mut pixmap = resvg::tiny_skia::Pixmap::new(1920, 1080).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut pixmap.as_mut(),
        );
        for (x, y, expected) in pixels {
            let actual = pixmap.pixel(x, y).unwrap().alpha();
            assert!(
                actual.abs_diff(expected) <= 1,
                "q={q}, alpha={alpha}, ({x},{y}): SVG {actual}, captured {expected}"
            );
        }
    }
}

#[test]
fn saved_fountain_argb_alpha_matches_each_renderer_path() {
    let mut stroke = test_stroke();
    stroke.points = vec![
        Point { x: 20., y: 20. },
        Point { x: 35., y: 20. },
        Point { x: 50., y: 20. },
    ];
    stroke.pressures = vec![0.7; 3];
    stroke.timestamps = vec![0, 10, 20];
    let render_stroke = |stroke: &Stroke, expect_filter: bool| {
        let mut svg = Scene::new(Svg::new().width(64).height(64));
        let mut calligraphy_session = crate::ink::calligraphy::CalligraphySession::new();
        let options = crate::render::RenderOptions::default();
        let renderer = super::super::StrokeRenderer::new(
            crate::RenderTheme::for_canvas(false),
            [64, 64],
            None,
            &options,
        );
        renderer.render(
            &mut svg,
            stroke,
            super::super::ObjectPlacement::Native,
            None,
            &mut calligraphy_session,
        );
        let svg = svg.finish();
        assert!(!svg.contains("<image"));
        if expect_filter {
            assert_eq!(svg.matches("<filter ").count(), 1);
        } else {
            assert!(!svg.contains("<filter"));
        }
        preview(&svg)
    };
    for settings in ["14;", "18;0;100;"] {
        let v16 = settings == "18;0;100;";
        stroke.rendering.as_mut().unwrap().advanced_settings = Some(settings.into());
        stroke.rendering.as_mut().unwrap().style.color_argb = Some(0xff000000);
        let opaque = render_stroke(&stroke, !v16);
        assert!(opaque.pixels().iter().any(|p| p.alpha() == 255));
        for alpha in [0, 1, 64, 128, 254, 255] {
            stroke.rendering.as_mut().unwrap().style.color_argb = Some(alpha << 24);
            let paint = crate::prepare_stroke(&stroke, false);
            assert!(paint.dot_radii.is_some());
            assert_eq!(paint.opacity, (alpha as f32 / 255.) as f64);
            let image = render_stroke(&stroke, !v16);
            for (actual, full) in image.pixels().iter().zip(opaque.pixels()) {
                if v16 {
                    // V16 multiplies the source alpha into every instance,
                    // then blends those instances source-over. This is
                    // intentionally nonlinear where stamps overlap.
                    if alpha == 0 {
                        assert_eq!(actual.alpha(), 0, "V16 alpha-zero source");
                    } else {
                        assert!(actual.alpha() <= full.alpha());
                        if alpha == 255 {
                            assert_eq!(actual.alpha(), full.alpha());
                        }
                    }
                } else {
                    let expected = full.alpha() as f64 * paint.opacity;
                    assert!(
                        (actual.alpha() as f64 - expected).abs() <= 2.,
                        "{settings}, alpha {alpha}"
                    );
                }
            }
        }
    }
}

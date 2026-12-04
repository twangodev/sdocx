use super::{manual_native_caller_stroke, sha256, source_textures};
use crate::Stroke;
use crate::ink::brushpen::paint::{Context, Rgba8, paint};
use crate::ink::brushpen::{
    SAVED_GLV10_CONSTRUCTOR_PROFILE, SavedBrushPenNativeContext, sample_native_stroke_with_size,
};
#[cfg(feature = "render")]
use crate::{
    BrushPenPaintContext, BrushPenTexture, InkRasterCanvas, InkRasterContext, InkRasterOrigin,
};
use flate2::read::ZlibDecoder;
use serde_json::Value;
use std::io::Read;

const WIDTH: usize = 321;
const HEIGHT: usize = 228;
const TRANSPARENT: [u8; 4] = [0; 4];
#[cfg(feature = "render")]
const NONWHITE: [u8; 4] = [32, 160, 96, 255];
const LANDSCAPE: SavedBrushPenNativeContext = SavedBrushPenNativeContext {
    gl_version: 10,
    screen_resolution: [1920, 1080],
    constructor_profile: SAVED_GLV10_CONSTRUCTOR_PROFILE,
    fixed_width: 0.0,
    fixed_width_enabled: false,
    fixed_opacity_enabled: false,
};

#[derive(Clone, Copy)]
struct CapturedTextures<'a> {
    atlas: Rgba8<'a>,
    grain: Rgba8<'a>,
}

impl<'a> CapturedTextures<'a> {
    fn render_frame(self, records: &[[f32; 11]], context: Context, clear: [u8; 4]) -> Vec<u8> {
        let mut pixels = clear.repeat(context.width * context.height);
        paint(records, self.atlas, self.grain, context, &mut pixels).unwrap();
        pixels
    }

    #[cfg(feature = "render")]
    fn canvas_context(self, context: Context) -> BrushPenPaintContext<'a> {
        fn texture(source: Rgba8<'_>) -> BrushPenTexture<'_> {
            BrushPenTexture {
                width: source.width,
                height: source.height,
                rgba: source.bytes,
            }
        }
        let [screen_width, screen_height] = LANDSCAPE.screen_resolution;
        BrushPenPaintContext {
            screen_width,
            screen_height,
            projection: context.projection,
            rgb: context.rgb,
            grain_period: context.grain_period,
            grain_offset: context.grain_offset,
            num_tiles: context.num_tiles,
            atlas: texture(self.atlas),
            grain: texture(self.grain),
        }
    }
}

fn records(stroke: &Stroke, context: SavedBrushPenNativeContext) -> Vec<[f32; 11]> {
    sample_native_stroke_with_size(stroke, context, 7.0_f32.to_bits(), 0x806e_42d1)
        .unwrap()
        .output
        .instances
        .iter()
        .map(|instance| instance.values)
        .collect()
}

fn record_bytes(records: &[[f32; 11]]) -> Vec<u8> {
    records
        .iter()
        .flatten()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn captured_floats<const N: usize>(values: &Value) -> [f32; N] {
    let values = values.as_array().expect("captured uniform array");
    assert_eq!(values.len(), N, "captured uniform length");
    std::array::from_fn(|index| values[index].as_f64().expect("numeric uniform") as f32)
}

fn imported_uniform<const N: usize>(imports: &Value, key: &str, location: u64) -> [f32; N] {
    let import = imports
        .as_array()
        .expect("draw-time imports")
        .iter()
        .find(|row| row[key] == location)
        .unwrap_or_else(|| panic!("missing import {key} at location {location}"));
    captured_floats(&import["values"])
}

fn imported_context(imports: &Value, width: usize, height: usize, rgb: [f32; 3]) -> Context {
    Context {
        width,
        height,
        projection: imported_uniform(imports, "location", 0),
        rgb,
        grain_period: imported_uniform(imports, "uniform2fv_location", 5),
        grain_offset: imported_uniform(imports, "uniform2fv_location", 6),
        num_tiles: 3.0,
    }
}

fn decoded_frame(compressed: &[u8]) -> Vec<u8> {
    let mut frame = Vec::new();
    ZlibDecoder::new(compressed)
        .read_to_end(&mut frame)
        .unwrap();
    frame
}

fn assert_frame_error(actual: &[u8], reference: &[u8], max_l1: u64, case: &str) {
    assert_eq!(actual.len(), reference.len(), "{case} frame length");
    let l1: u64 = actual
        .iter()
        .zip(reference)
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    assert!(l1 <= max_l1, "{case}: {l1}");
}

pub(super) fn assert_geometry_and_paint() {
    let receipt: Value = serde_json::from_str(include_str!(
        "../../../../../../../conformance/brushpen-second-native/receipt.json"
    ))
    .unwrap();
    let stroke = manual_native_caller_stroke(&receipt);
    let landscape = records(&stroke, LANDSCAPE);
    assert_geometry_dispatch(&stroke, &landscape, &receipt["geometry"]["sha256"]);

    let imports = &receipt["paint"]["draw_time_uniform_imports"]["imports"];
    let [r, g, b, _] = imported_uniform(imports, "uniform4fv_location", 4);
    let context = imported_context(imports, WIDTH, HEIGHT, [r, g, b]);
    let (atlas, grain) = source_textures();
    let textures = CapturedTextures {
        atlas: Rgba8 {
            width: 144,
            height: 144,
            bytes: &atlas,
        },
        grain: Rgba8 {
            width: WIDTH,
            height: HEIGHT,
            bytes: &grain,
        },
    };
    let native = decoded_frame(include_bytes!(
        "../../../../../../../conformance/brushpen-second-native/frame-rgba8.zlib"
    ));
    assert_eq!(sha256(&native), receipt["paint"]["full_rgba_sha256"]);
    assert_eq!(
        textures.render_frame(&landscape, context, TRANSPARENT),
        native
    );

    #[cfg(feature = "render")]
    {
        assert_nonwhite_canvas(textures, context, &stroke, &landscape);
        assert_overlapping_canvases(textures, context, &stroke);
    }

    assert_target_sizes(textures, context.rgb, &stroke, &landscape);
    assert_transformed_frames(textures, context, &landscape);
    assert_version_paint_pair(textures, context, &stroke, &native);
}

fn assert_geometry_dispatch(stroke: &Stroke, landscape: &[[f32; 11]], geometry_sha: &Value) {
    let native = include_bytes!(
        "../../../../../../../conformance/brushpen-second-native/geometry-221x44.bin"
    );
    assert_eq!(record_bytes(landscape), native);

    let literal_receipt: Value = serde_json::from_str(include_str!(
        "../../../../../../../conformance/brushpen-literal-setting-native.json"
    ))
    .unwrap();
    assert_eq!(literal_receipt["selected_version"], 10);
    assert_eq!(literal_receipt["input"]["advanced_setting_ascii"], "10;");
    assert_eq!(&literal_receipt["buffer_sha256"], geometry_sha);
    let mut literal_stroke = stroke.clone();
    literal_stroke.rendering.as_mut().unwrap().advanced_settings = Some("10;".into());
    assert_eq!(record_bytes(&records(&literal_stroke, LANDSCAPE)), native);

    let dispatch: Value = serde_json::from_str(include_str!(
        "../../../../../../../conformance/brushpen-version-dispatch-native.json"
    ))
    .unwrap();
    for (index, setting) in ["10;", "11;"].iter().enumerate() {
        assert_eq!(dispatch["cases"][index]["setting"], *setting);
        assert_eq!(
            dispatch["cases"][index]["redraw_symbols"][0],
            "non-virtual thunk to SPen::BrushPenStrokeDrawableGLV10::RedrawPen(SPen::ObjectStroke const*, SPen::RectF*)"
        );
    }
    assert_eq!(dispatch["cases"][1]["version"], 11);
    assert_eq!(&dispatch["cases"][1]["buffer_sha256"], geometry_sha);
    literal_stroke.rendering.as_mut().unwrap().advanced_settings = Some("11;".into());
    assert_eq!(record_bytes(&records(&literal_stroke, LANDSCAPE)), native);

    let portrait: Value = serde_json::from_str(include_str!(
        "../../../../../../../conformance/brushpen-portrait-geometry-native.json"
    ))
    .unwrap();
    let portrait_context = SavedBrushPenNativeContext {
        screen_resolution: [1080, 1920],
        ..LANDSCAPE
    };
    let portrait_geometry = record_bytes(&records(stroke, portrait_context));
    assert_eq!(
        sha256(&portrait_geometry),
        portrait["producer"]["buffer_sha256"]
    );
    assert_eq!(portrait_geometry, native);
}

#[cfg(feature = "render")]
fn new_canvas(context: Context, clear: [u8; 4]) -> InkRasterCanvas {
    InkRasterCanvas::new(
        InkRasterContext {
            width: context.width as u32,
            height: context.height as u32,
            pixels_per_unit: 1,
            origin: InkRasterOrigin::TopLeft,
        },
        clear,
    )
    .unwrap()
}

#[cfg(feature = "render")]
fn bottom_origin_pixels(canvas: &InkRasterCanvas) -> Vec<u8> {
    canvas
        .pixels()
        .chunks_exact(canvas.context().width as usize)
        .rev()
        .flatten()
        .flatten()
        .copied()
        .collect()
}

#[cfg(feature = "render")]
fn assert_svg_raster(canvas: &InkRasterCanvas, page: &crate::RenderedPage, case: &str) {
    let tree = resvg::usvg::Tree::from_str(&page.svg, &Default::default()).unwrap();
    let context = canvas.context();
    let mut image = resvg::tiny_skia::Pixmap::new(context.width, context.height).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut image.as_mut(),
    );
    assert_eq!(
        image.data(),
        canvas.pixels().as_flattened(),
        "{case} SVG raster"
    );
}

#[cfg(feature = "render")]
fn assert_nonwhite_canvas(
    textures: CapturedTextures<'_>,
    context: Context,
    stroke: &Stroke,
    records: &[[f32; 11]],
) {
    let reference = decoded_frame(include_bytes!(
        "../../../../../../../conformance/brushpen-second-native/nonwhite-frame.rgba.zlib"
    ));
    assert_eq!(
        sha256(&reference),
        "061b7b9e2124f690c14ee2067f04b607c4f0f09578249c47c8e8cc3b714e8f70"
    );
    let actual = textures.render_frame(records, context, NONWHITE);
    assert_eq!(actual.len(), reference.len());
    assert_eq!(actual, reference);

    let mut canvas = new_canvas(context, NONWHITE);
    let uniforms = textures.canvas_context(context);
    canvas.paint_brushpen_glv10_host(stroke, uniforms).unwrap();
    assert_eq!(bottom_origin_pixels(&canvas), reference);
    let prior = canvas.pixels().to_vec();
    let invalid_uniforms = BrushPenPaintContext {
        grain_period: [0.0; 2],
        ..uniforms
    };
    assert!(matches!(
        canvas.paint_brushpen_glv10_host(stroke, invalid_uniforms),
        Err(crate::InkRasterError::InvalidContext)
    ));
    assert_eq!(canvas.pixels(), prior);
    let png = canvas.to_png().unwrap();
    let image = resvg::tiny_skia::Pixmap::decode_png(&png).unwrap();
    assert_eq!(image.data(), prior.as_flattened());

    let page = canvas.rendered_page(0).unwrap();
    #[cfg(feature = "pdf")]
    {
        let mut options = crate::PdfOptions::default();
        options.dpi = 72.0;
        canvas.to_pdf(&options).unwrap();
        crate::render_svg_pages_pdf(std::slice::from_ref(&page), &options).unwrap();
    }
    assert_svg_raster(&canvas, &page, "nonwhite");
}

#[cfg(feature = "render")]
fn overlap_canvas(
    textures: CapturedTextures<'_>,
    context: Context,
    clear: [u8; 4],
    layers: [(&Stroke, [f32; 2], [f32; 3]); 2],
    compressed: &[u8],
    case: &str,
) -> InkRasterCanvas {
    let mut canvas = new_canvas(context, clear);
    for (stroke, grain_offset, rgb) in layers {
        canvas
            .paint_brushpen_glv10_host(
                stroke,
                textures.canvas_context(Context {
                    grain_offset,
                    rgb,
                    ..context
                }),
            )
            .unwrap();
    }
    assert_eq!(
        bottom_origin_pixels(&canvas),
        decoded_frame(compressed),
        "{case}"
    );
    canvas
}

#[cfg(feature = "render")]
fn assert_overlapping_canvases(textures: CapturedTextures<'_>, context: Context, stroke: &Stroke) {
    let context = Context {
        grain_period: [321.0, 228.0],
        ..context
    };
    let mut shifted = stroke.clone();
    for point in &mut shifted.points {
        point.x += 5.0;
        point.y += 3.0;
    }
    let overlap = overlap_canvas(
        textures,
        context,
        TRANSPARENT,
        [
            (stroke, [125.0, 30.0], context.rgb),
            (&shifted, [130.0, 33.0], context.rgb),
        ],
        include_bytes!("../../../../../tests/assets/brushpen-overlap/overlap.rgba.zlib"),
        "overlap",
    );
    shifted.pressures = vec![0.8, 0.7, 0.6, 0.5, 0.4, 0.3, 0.2, 0.1];
    let pressure = overlap_canvas(
        textures,
        context,
        TRANSPARENT,
        [
            (stroke, [125.0, 30.0], context.rgb),
            (&shifted, [130.0, 33.0], context.rgb),
        ],
        include_bytes!("../../../../../tests/assets/brushpen-overlap/pressure-overlap.rgba.zlib"),
        "pressure",
    );
    shifted.pressures = stroke.pressures.clone();
    let color = overlap_canvas(
        textures,
        context,
        NONWHITE,
        [
            (
                stroke,
                [124.999_99, 30.000_002],
                [0.815_686_3, 0.250_980_4, 0.125_490_2],
            ),
            (
                &shifted,
                [130.0, 32.999_996],
                [0.125_490_2, 0.501_960_8, 0.878_431_4],
            ),
        ],
        include_bytes!("../../../../../tests/assets/brushpen-overlap/color-overlap.rgba.zlib"),
        "color",
    );
    for (case, canvas) in [
        ("overlap", overlap),
        ("pressure", pressure),
        ("color", color),
    ] {
        assert_svg_raster(&canvas, &canvas.rendered_page(0).unwrap(), case);
    }
}

fn assert_target_sizes(
    textures: CapturedTextures<'_>,
    rgb: [f32; 3],
    #[cfg_attr(not(feature = "render"), allow(unused_variables))] stroke: &Stroke,
    records: &[[f32; 11]],
) {
    for (expected_size, is_half, receipt, compressed) in [
        (
            (256, 192),
            false,
            include_str!(
                "../../../../../tests/fixtures/brushpen-target-sizes/256x192-identity.json"
            ),
            &include_bytes!(
                "../../../../../tests/fixtures/brushpen-target-sizes/256x192-identity.rgba.zlib"
            )[..],
        ),
        (
            (256, 192),
            true,
            include_str!("../../../../../tests/fixtures/brushpen-target-sizes/256x192-half.json"),
            &include_bytes!(
                "../../../../../tests/fixtures/brushpen-target-sizes/256x192-half.rgba.zlib"
            )[..],
        ),
        (
            (400, 300),
            false,
            include_str!(
                "../../../../../tests/fixtures/brushpen-target-sizes/400x300-identity.json"
            ),
            &include_bytes!(
                "../../../../../tests/fixtures/brushpen-target-sizes/400x300-identity.rgba.zlib"
            )[..],
        ),
        (
            (400, 300),
            true,
            include_str!("../../../../../tests/fixtures/brushpen-target-sizes/400x300-half.json"),
            &include_bytes!(
                "../../../../../tests/fixtures/brushpen-target-sizes/400x300-half.rgba.zlib"
            )[..],
        ),
    ] {
        let receipt: Value = serde_json::from_str(receipt).unwrap();
        let width = receipt["dimensions"][0].as_u64().unwrap() as usize;
        let height = receipt["dimensions"][1].as_u64().unwrap() as usize;
        assert_eq!((width, height), expected_size);
        let context = imported_context(&receipt["uniforms"], width, height, rgb);
        assert_target_uniforms(&receipt, context, is_half);

        let reference = decoded_frame(compressed);
        assert_eq!(reference.len(), width * height * 4);
        assert_eq!(sha256(&reference), receipt["frame_sha256"]);
        assert_eq!(
            receipt["target_debug"]["native_canvas_target_after_task2"]["sha256"],
            receipt["frame_sha256"]
        );
        assert_eq!(receipt["gl_error_after_readback"], 0);
        assert_eq!(receipt["feedback_alias_with_pattern_or_grain"], false);
        assert_eq!(receipt["repeat_full_rgba_and_uniforms_equal"], true);

        let actual = textures.render_frame(records, context, TRANSPARENT);
        assert_frame_error(&actual, &reference, 4, &format!("{width}x{height}"));

        #[cfg(feature = "render")]
        {
            let mut canvas = new_canvas(context, TRANSPARENT);
            canvas
                .paint_brushpen_glv10_host(stroke, textures.canvas_context(context))
                .unwrap();
            assert_eq!(
                bottom_origin_pixels(&canvas),
                actual,
                "public canvas {width}x{height} half={is_half}"
            );
            #[cfg(feature = "pdf")]
            {
                let page = canvas.rendered_page(0).unwrap();
                let mut options = crate::PdfOptions::default();
                options.dpi = 72.0;
                let direct = canvas.to_pdf(&options).unwrap();
                let svg_pdf = crate::pdf::render_svg_pages_pdf(&[page], &options).unwrap();
                assert!(direct.starts_with(b"%PDF"));
                assert!(svg_pdf.starts_with(b"%PDF"));
            }
        }
    }
}

fn assert_target_uniforms(receipt: &Value, context: Context, is_half: bool) {
    let (matrix, expected_period, expected_offset, scale, tx, ty) = if is_half {
        (
            "0.5,0,0,0,0.5,0,25,20,1",
            [160.5, 114.0],
            [87.5, 35.0],
            0.5,
            25.0,
            20.0,
        )
    } else {
        (
            "1,0,0,0,1,0,0,0,1",
            [321.0, 228.0],
            [125.0, 30.0],
            1.0,
            0.0,
            0.0,
        )
    };
    assert_eq!(receipt["matrix"], matrix);
    for (actual, expected) in context
        .grain_period
        .into_iter()
        .zip(expected_period)
        .chain(context.grain_offset.into_iter().zip(expected_offset))
    {
        assert!((actual - expected).abs() < 0.0001);
    }
    let width = context.width as f32;
    let height = context.height as f32;
    let expected_projection = [
        2.0 * scale / width,
        0.0,
        0.0,
        0.0,
        0.0,
        2.0 * scale / height,
        0.0,
        0.0,
        0.0,
        0.0,
        -1.0 / 32767.0,
        0.0,
        -1.0 + 2.0 * tx / width,
        -1.0 + 2.0 * ty / height,
        0.0,
        1.0,
    ];
    for (actual, expected) in context.projection.into_iter().zip(expected_projection) {
        assert!((actual - expected).abs() < 0.000001);
    }
}

fn assert_capture(
    textures: CapturedTextures<'_>,
    context: Context,
    records: &[[f32; 11]],
    compressed: &[u8],
    expected_sha: &Value,
    max_l1: u64,
    case: &str,
) {
    let reference = decoded_frame(compressed);
    assert_eq!(sha256(&reference), *expected_sha, "{case} frame hash");
    let actual = textures.render_frame(records, context, TRANSPARENT);
    assert_frame_error(&actual, &reference, max_l1, case);
}

fn assert_transformed_frames(
    textures: CapturedTextures<'_>,
    native: Context,
    records: &[[f32; 11]],
) {
    let comparison: Value = serde_json::from_str(include_str!(
        "../../../../../../../conformance/brushpen-second-native/comparison.json"
    ))
    .unwrap();
    for (case, max_l1, compressed) in [
        (
            "matrix",
            0,
            &include_bytes!(
                "../../../../../../../conformance/brushpen-second-native/matrix-frame.rgba.zlib"
            )[..],
        ),
        (
            "scale",
            4,
            &include_bytes!(
                "../../../../../../../conformance/brushpen-second-native/scale-frame.rgba.zlib"
            )[..],
        ),
    ] {
        let capture = &comparison[case];
        let context = Context {
            projection: captured_floats(&capture["matrix_uniform"]),
            grain_period: captured_floats(&capture["grain_period"]),
            grain_offset: captured_floats(&capture["grain_offset"]),
            ..native
        };
        assert_capture(
            textures,
            context,
            records,
            compressed,
            &capture["native_sha256"],
            max_l1,
            case,
        );
    }

    for (case, receipt, compressed) in [
        (
            "half-scale",
            include_str!(
                "../../../../../tests/fixtures/brushpen-target-sizes/half-scale-receipt.json"
            ),
            &include_bytes!(
                "../../../../../tests/fixtures/brushpen-target-sizes/half-scale-frame.rgba.zlib"
            )[..],
        ),
        (
            "double",
            include_str!("../../../../../tests/fixtures/brushpen-target-sizes/double-receipt.json"),
            &include_bytes!(
                "../../../../../tests/fixtures/brushpen-target-sizes/double-frame.rgba.zlib"
            )[..],
        ),
    ] {
        let capture: Value = serde_json::from_str(receipt).unwrap();
        let context = imported_context(
            &capture["draw_time_uniform_imports"],
            native.width,
            native.height,
            native.rgb,
        );
        assert_capture(
            textures,
            context,
            records,
            compressed,
            &capture["frame_sha256"],
            4,
            case,
        );
    }

    let affine: Value = serde_json::from_str(include_str!(
        "../../../../../../../conformance/brushpen-second-native/affine-uniforms.json"
    ))
    .unwrap();
    for (case, compressed) in [
        (
            "nonuniform",
            &include_bytes!(
                "../../../../../../../conformance/brushpen-second-native/nonuniform-frame.rgba.zlib"
            )[..],
        ),
        (
            "shear",
            &include_bytes!(
                "../../../../../../../conformance/brushpen-second-native/shear-frame.rgba.zlib"
            )[..],
        ),
        (
            "rotate-visible",
            &include_bytes!(
                "../../../../../../../conformance/brushpen-second-native/rotate-visible-frame.rgba.zlib"
            )[..],
        ),
        (
            "flip-visible",
            &include_bytes!(
                "../../../../../../../conformance/brushpen-second-native/flip-visible-frame.rgba.zlib"
            )[..],
        ),
    ] {
        let capture = &affine["cases"][case];
        let context = Context {
            projection: captured_floats(&capture["projection_matrix"]),
            grain_period: captured_floats(&capture["grain"]),
            grain_offset: captured_floats(&capture["grain_offset"]),
            ..native
        };
        assert_capture(
            textures,
            context,
            records,
            compressed,
            &capture["frame_sha256"],
            4,
            case,
        );
    }
}

fn assert_version_paint_pair(
    textures: CapturedTextures<'_>,
    context: Context,
    stroke: &Stroke,
    native: &[u8],
) {
    let pair: Value = serde_json::from_str(include_str!(
        "../../../../../../../conformance/brushpen-version-paint-pair.json"
    ))
    .unwrap();
    let mut literal_stroke = stroke.clone();
    for setting in ["10", "11"] {
        literal_stroke.rendering.as_mut().unwrap().advanced_settings = Some(format!("{setting};"));
        let records = records(&literal_stroke, LANDSCAPE);
        assert_eq!(
            sha256(&record_bytes(&records)),
            pair["results"][setting]["geometry_sha256"]
        );
        let actual = textures.render_frame(&records, context, TRANSPARENT);
        assert_eq!(sha256(&actual), pair["results"][setting]["frame_sha256"]);
        assert_eq!(actual, native);
    }
}

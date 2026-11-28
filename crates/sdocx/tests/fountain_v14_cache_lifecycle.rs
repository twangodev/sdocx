#![cfg(feature = "render")]

use sdocx::{FountainV14Scene, InkRasterCanvas, InkRasterContext, InkRasterOrigin};
use sha2::{Digest, Sha256};

fn clear_canvas(scale: u32) -> InkRasterCanvas {
    InkRasterCanvas::new(
        InkRasterContext {
            width: 128,
            height: 256,
            pixels_per_unit: scale,
            origin: InkRasterOrigin::TopLeft,
        },
        [0; 4],
    )
    .unwrap()
}

enum ReplaceBeforeSecondStroke {
    Drawing,
    Canvas,
}

fn assert_scene(
    sequence: &[usize],
    replace: Option<ReplaceBeforeSecondStroke>,
    native_frames: &[&str],
) {
    let doc = sdocx::parse_bytes(include_bytes!(
        "fixtures/native/itest_pens/fountain-v14.sdocx"
    ))
    .unwrap();
    let page = &doc.pages[0];
    let mut canvas = clear_canvas(1);
    let mut scene = FountainV14Scene::default();
    assert_eq!(sequence.len(), native_frames.len());
    for (step, (&index, &expected)) in sequence.iter().zip(native_frames).enumerate() {
        if step == 1 {
            match replace {
                Some(ReplaceBeforeSecondStroke::Drawing) => scene.reset(),
                Some(ReplaceBeforeSecondStroke::Canvas) => {
                    canvas =
                        InkRasterCanvas::from_pixels(canvas.context(), canvas.pixels().to_vec())
                            .unwrap();
                }
                None => {}
            }
        }
        let argb = if index == 0 { 0xfff7ba00 } else { 0xff000000 };
        canvas
            .paint_fountain_v14_page_stroke(
                &mut scene,
                page,
                index,
                index as u64,
                0,
                [80, 72],
                argb,
            )
            .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(canvas.pixels().as_flattened())),
            expected,
            "step {step}, stroke {index}"
        );
    }
}

#[test]
fn prepared_cache_reuse_preserves_direction_for_next_native_source() {
    assert_scene(
        &[1, 0, 1, 2],
        None,
        &[
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
            "e0b679d284468c258b0f6f9363e157420d892759d545e7a56211439d26740a9f",
            "4e9fcdc4e22e84ce1d0aa22a15068d55c7609c3f1660262b941d5b6df45e6038",
            "47d4250164725c2b84b624349d16f3717df707c84f14c05889e4c2d8065eca25",
        ],
    );
    assert_scene(
        &[1, 0, 2],
        None,
        &[
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
            "e0b679d284468c258b0f6f9363e157420d892759d545e7a56211439d26740a9f",
            "6ee9fa386a471d4674d0adefca88c720df029142ad1259ae7ff195db32bf1f19",
        ],
    );
    assert_scene(
        &[1, 2, 2],
        Some(ReplaceBeforeSecondStroke::Drawing),
        &[
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
            "f3ca611fb772688b27ecfa1cb37edbb580f18be6b48b3bd66613d22e29174b09",
            "2902067be672c53e2ec4fd65c3bc60001316cc474ee252060b470fe43b343746",
        ],
    );
}

#[test]
fn fresh_pen_canvas_retains_drawing_direction_and_reuses_geometry() {
    assert_scene(
        &[1, 2, 2],
        Some(ReplaceBeforeSecondStroke::Canvas),
        &[
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
            "2ace6224ca5b39c1ee30bb69e53e2de5cc07ce56dfabeb4493afd7ca722b0242",
            "5383d97f264b56faea26755af4a92759b08f5f65ea0aa9c77faf9792581559b3",
        ],
    );
}

#[test]
fn scene_rebuilds_snapshots_as_object_identity_and_output_scale_change() {
    let doc = sdocx::parse_bytes(include_bytes!(
        "fixtures/native/itest_pens/fountain-v14.sdocx"
    ))
    .unwrap();
    let stroke = doc.pages[0].strokes().nth(1).unwrap();
    let mut scene = FountainV14Scene::default();
    let mut canvas = clear_canvas(1);
    for (object, scale, expected) in [
        (
            29,
            1,
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
        ),
        (
            129,
            1,
            "8adb0478b395402ce7c8e5545456d659f4249706dea54b11b0181fb7b8e91575",
        ),
        (
            29,
            2,
            "8adb0478b395402ce7c8e5545456d659f4249706dea54b11b0181fb7b8e91575",
        ),
        (
            29,
            2,
            "8adb0478b395402ce7c8e5545456d659f4249706dea54b11b0181fb7b8e91575",
        ),
        (
            29,
            1,
            "bf1550c6677b86db987c04c4758f0f2eb7b35885829b62462473c01ddec386bf",
        ),
    ] {
        if canvas.context().pixels_per_unit != scale {
            let context = InkRasterContext {
                pixels_per_unit: scale,
                ..canvas.context()
            };
            canvas = InkRasterCanvas::from_pixels(context, canvas.pixels().to_vec()).unwrap();
        }
        canvas
            .paint_fountain_v14_stroke(&mut scene, stroke, object, 0, [80, 72], 0xff000000)
            .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(canvas.pixels().as_flattened())),
            expected
        );
    }
}

use super::{SavedFountainStroke, addpoint_record};
use crate::{
    FountainV14Prepared, FountainV14Scene, InkRasterCanvas, InkRasterContext, InkRasterOrigin,
    Point,
};
use sha2::{Digest, Sha256};

fn context() -> InkRasterContext {
    InkRasterContext {
        width: 128,
        height: 256,
        pixels_per_unit: 1,
        origin: InkRasterOrigin::TopLeft,
    }
}

fn assert_native_frame(canvas: &InkRasterCanvas, expected: &str) {
    assert_eq!(
        format!("{:x}", Sha256::digest(canvas.pixels().as_flattened())),
        expected
    );
}

#[test]
fn saved_scene_paints_at_both_origins_and_scales() {
    let stroke = SavedFountainStroke::SceneStart.load();
    for (origin, pixels_per_unit, prior, crop, expected) in [
        (
            InkRasterOrigin::TopLeft,
            1,
            [0; 4],
            [80, 72],
            "1911e5ec54282a518e43570297e7ef1a046a01d00a338eada32aa3da07e14db3",
        ),
        (
            InkRasterOrigin::BottomLeft,
            1,
            [255; 4],
            [80, 72],
            "d47cb6cfb5bd495fb9ed5b7727d8982f59f0bf04a03ed1a09f5beaaee1246602",
        ),
        (
            InkRasterOrigin::TopLeft,
            2,
            [255; 4],
            [104, 168],
            "b5a41c3758763bbec72769fab4a2533bf2db0b6312d93d25a695f9e4b9e02260",
        ),
        (
            InkRasterOrigin::BottomLeft,
            2,
            [0; 4],
            [104, 168],
            "fa43239bcee7b97ca62f007cc68487560a39e19f74f3dde7486db3f98df8e471",
        ),
    ] {
        let mut canvas = InkRasterCanvas::new(
            InkRasterContext {
                origin,
                pixels_per_unit,
                ..context()
            },
            prior,
        )
        .unwrap();
        canvas
            .paint_fountain_v14_stroke(
                &mut FountainV14Scene::default(),
                &stroke,
                3,
                0,
                crop,
                0xfff7ba00,
            )
            .unwrap();
        assert_native_frame(&canvas, expected);
    }
}

#[test]
fn scene_cache_reuses_invalidates_and_resets_snapshots() {
    let stroke = SavedFountainStroke::SceneMutation.load();
    let context = context();
    let mut scene = FountainV14Scene::default();
    let first = scene.prepare(29, 0, &stroke, context).unwrap() as *const _;
    assert_eq!(
        first,
        scene.prepare(29, 0, &stroke, context).unwrap() as *const _
    );
    let mut invalid = stroke.clone();
    invalid.points.clear();
    assert!(scene.prepare(29, 1, &invalid, context).is_err());
    assert_eq!(
        first,
        scene.prepare(29, 0, &stroke, context).unwrap() as *const _
    );
    assert!(scene.prepare(29, 1, &stroke, context).is_ok());
    scene.reset();
    let fresh = scene
        .prepare(29, 0, &stroke, context)
        .unwrap()
        .outgoing_direction();
    let independent = FountainV14Prepared::new(&stroke, context, Point { x: 0., y: 1. }).unwrap();
    assert_eq!(fresh, independent.outgoing_direction());
}

#[test]
fn scene_cache_capacity_and_failed_generation_preserve_direction() {
    let stroke = SavedFountainStroke::SceneMutation.load();
    let short = SavedFountainStroke::SingleStamp.load();
    let context = context();
    let mut scene = FountainV14Scene::default();
    let mut control = FountainV14Scene::default();
    scene.prepare(29, 0, &stroke, context).unwrap();
    control.prepare(29, 0, &stroke, context).unwrap();
    let mut invalid = stroke.clone();
    invalid.points.clear();
    assert!(scene.prepare(29, 1, &invalid, context).is_err());
    assert_eq!(
        scene
            .prepare(30, 0, &short, context)
            .unwrap()
            .outgoing_direction(),
        control
            .prepare(30, 0, &short, context)
            .unwrap()
            .outgoing_direction(),
    );

    let mut full = FountainV14Scene::default();
    for id in 0..256 {
        full.prepare(id, 0, &stroke, context).unwrap();
    }
    assert!(matches!(
        full.prepare(256, 0, &stroke, context),
        Err(crate::InkRasterError::WorkLimit)
    ));
    assert!(full.prepare(0, 1, &stroke, context).is_ok());
    full.reset();
    assert!(full.prepare(256, 0, &stroke, context).is_ok());
}

#[test]
fn prepared_snapshot_owns_source_and_rejects_other_scale_atomically() {
    let mut stroke = SavedFountainStroke::SceneStart.load();
    let context = context();
    let single = SavedFountainStroke::SingleStamp.load();
    let direction = Point { x: 1., y: 0. };
    let single_snapshot = FountainV14Prepared::new(&single, context, direction).unwrap();
    assert_eq!(single_snapshot.outgoing_direction(), direction);
    let snapshot = FountainV14Prepared::new(&stroke, context, Point { x: 0., y: 1. }).unwrap();
    assert!(FountainV14Prepared::new(&stroke, context, Point { x: f64::NAN, y: 0. }).is_err());
    stroke.points.clear();
    assert!(FountainV14Prepared::new(&stroke, context, Point { x: 0., y: 1. }).is_err());
    let mut canvas = InkRasterCanvas::new(context, [0; 4]).unwrap();
    canvas
        .paint_fountain_v14_prepared(&snapshot, [80, 72], 0xff000000)
        .unwrap();
    let other = InkRasterContext {
        pixels_per_unit: 2,
        ..context
    };
    let mut mismatched = InkRasterCanvas::new(other, [0; 4]).unwrap();
    let before = mismatched.pixels().to_vec();
    assert!(
        mismatched
            .paint_fountain_v14_prepared(&snapshot, [80, 72], 0xff000000)
            .is_err()
    );
    assert_eq!(mismatched.pixels(), before);

    let tiny = InkRasterContext {
        width: 1,
        height: 1,
        ..context
    };
    let mut bounded = InkRasterCanvas::new(tiny, [0; 4]).unwrap();
    for _ in 0..256 {
        bounded
            .paint_fountain_v14_prepared(&snapshot, [0, 0], 0xff000000)
            .unwrap();
    }
    let before = bounded.pixels().to_vec();
    assert!(
        bounded
            .paint_fountain_v14_prepared(&snapshot, [0, 0], 0xff000000)
            .is_err()
    );
    assert_eq!(bounded.pixels(), before);
}

#[test]
fn saved_addpoint_records_include_native_directions_and_sample_boundaries() {
    let stroke = SavedFountainStroke::LongCurve.load();
    let dots = super::super::fountain::prepare(&stroke, super::super::fountain::Preparation::Saved)
        .unwrap();
    let mut boundaries = Sha256::new();
    for end in &dots.sample_ends {
        boundaries.update((*end as u32).to_le_bytes());
    }
    assert_eq!(
        format!("{:x}", boundaries.finalize()),
        "3b3ef1d555a422922b90b6bcddd34e38a56e88e9cee30c405ff97b468b4ff356"
    );
    let directions = dots.directions.unwrap();
    for (scale, expected) in [
        (
            1.,
            "34ef9ea3f37588604cc448594b38d204107e5a7b6d8d5724ee5540ae76db0072",
        ),
        (
            2.,
            "fb69a811ae405ec4f7d0a4d2f8f58d2b65e352ba9778af4f78b030a8c27af33e",
        ),
    ] {
        let mut records = Sha256::new();
        for ((&point, &radius), &direction) in dots.points.iter().zip(&dots.radii).zip(&directions)
        {
            for word in addpoint_record(point, radius, direction, scale).unwrap() {
                records.update(word.to_le_bytes());
            }
        }
        assert_eq!(
            format!("{:x}", records.finalize()),
            expected,
            "scale {scale}"
        );
    }
}
#[test]
fn saved_output_scale_controls_sampling_and_public_preparation() {
    let stroke = SavedFountainStroke::LongCurve.load();
    for (scale, count, expected) in [
        (
            1.0,
            24,
            "a5f81b582e8e432fc664e821576126311d484117fdea84186ee2c2eebf4e6c3b",
        ),
        (
            0.5,
            12,
            "738b96d2e25732b80cf5e0581dc255fcc71582f106cb115cf3852767c20b7141",
        ),
        (
            4.0,
            96,
            "5397f90de05a013017fbc51db9b4e5bf0be103e625cca2bce7925876648bc84a",
        ),
        (
            2.0,
            49,
            "3fa723d2381a6a8d204186a5aeca289d14e8ff6a879be9155405aacec429d005",
        ),
    ] {
        let dots = super::super::fountain::prepare_v14_with_output_scale(&stroke, scale).unwrap();
        assert_eq!(dots.points.len(), count);
        let mut records = Sha256::new();
        for ((p, r), d) in dots
            .points
            .iter()
            .zip(&dots.radii)
            .zip(dots.directions.as_ref().unwrap())
        {
            for word in [
                p.x as f32, p.y as f32, *r as f32, d.x as f32, d.y as f32, 1.,
            ] {
                records.update(word.to_le_bytes());
            }
        }
        assert_eq!(
            format!("{:x}", records.finalize()),
            expected,
            "scale {scale}"
        );
        let mut prepared = crate::prepare_stroke(&stroke, false);
        assert!(crate::ink::apply_fountain_v14_output_scale(
            &mut prepared,
            &stroke,
            scale
        ));
        assert_eq!(prepared.points.as_ref(), dots.points.as_slice());
        assert_eq!(prepared.dot_radii.as_ref().unwrap(), &dots.radii);
        assert_eq!(prepared.dot_directions, dots.directions);
    }
    for scale in [0., f32::NAN, f32::INFINITY, 1e20] {
        assert!(super::super::fountain::prepare_v14_with_output_scale(&stroke, scale).is_none());
    }
}

#[test]
fn changing_color_and_reusing_its_revision_matches_native_frames() {
    let stroke = SavedFountainStroke::SceneMutation.load();
    let mut canvas = InkRasterCanvas::new(context(), [0; 4]).unwrap();
    let mut scene = FountainV14Scene::default();
    for (revision, color, expected) in [
        (
            0,
            0xff000000,
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
        ),
        (
            1,
            0xffd42818,
            "76960d99211407345cad0e45c74d5e79aac2ed1093bf5871683b6da3ac65b3b1",
        ),
        (
            1,
            0xffd42818,
            "864f5698fc8a69273adb3cd3a7585be2ae5b9a49d739f6914e7df69ead27e650",
        ),
        (
            2,
            0xff000000,
            "3c9b4315a140fe07e4a3d35aba6df6977381abd33472f555db95acef11b90282",
        ),
        (
            2,
            0xff000000,
            "5c9120843cea6e463503ecb2b1c9f9bda81749af989a4db6edb16ee1ad882f13",
        ),
    ] {
        canvas
            .paint_fountain_v14_stroke(&mut scene, &stroke, 29, revision, [80, 72], color)
            .unwrap();
        assert_native_frame(&canvas, expected);
    }
}

#[test]
fn resizing_and_translating_a_saved_stroke_matches_native_frames() {
    let mut stroke = SavedFountainStroke::SceneMutation.load();
    let original_size = stroke.pen_width;
    let mut canvas = InkRasterCanvas::new(context(), [0; 4]).unwrap();
    let mut scene = FountainV14Scene::default();
    for (revision, size, crop, expected) in [
        (
            0,
            original_size,
            [80, 72],
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
        ),
        (
            1,
            8.,
            [80, 72],
            "1a8906526236b21f9b7c3423f719aadbe0342a3306beb51daad1dbeefd83b710",
        ),
        (
            1,
            8.,
            [80, 72],
            "8a2a5304e83c05e86359f675e16edd21aba610af5259bf8a1b36dc8215b55a71",
        ),
        (
            2,
            original_size,
            [80, 72],
            "864d97f74c9bf73fb417aa81ce66c50d6a6ff8d4bead59eba3b0d9393c4456c8",
        ),
        (
            2,
            original_size,
            [72, 72],
            "06455f4273ec84d26769a1f06c1d5cc43371bd0185c577ed724e3b806bd499d3",
        ),
    ] {
        stroke.pen_width = size;
        stroke.rendering.as_mut().unwrap().style.pen_size = Some(size);
        canvas
            .paint_fountain_v14_stroke(&mut scene, &stroke, 29, revision, crop, 0xff000000)
            .unwrap();
        assert_native_frame(&canvas, expected);
    }
}

#[test]
fn fresh_and_cached_snapshots_accumulate_native_coverage() {
    let stroke = SavedFountainStroke::SceneMutation.load();
    let mut canvas = InkRasterCanvas::new(context(), [0; 4]).unwrap();
    let mut scene = FountainV14Scene::default();
    for (revision, expected) in [
        (
            0,
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
        ),
        (
            1,
            "8adb0478b395402ce7c8e5545456d659f4249706dea54b11b0181fb7b8e91575",
        ),
        (
            1,
            "bf1550c6677b86db987c04c4758f0f2eb7b35885829b62462473c01ddec386bf",
        ),
        (
            2,
            "ddcbc9012632adddb03fdef35d722102e3d6f3c5f019ee43ca2da86baa6d5f72",
        ),
        (
            2,
            "22fb5aa894f4dfa1eb0d58519ed82f895765fe9f49262076050f26e1780ee7fc",
        ),
    ] {
        canvas
            .paint_fountain_v14_stroke(&mut scene, &stroke, 29, revision, [80, 72], 0xff000000)
            .unwrap();
        assert_native_frame(&canvas, expected);
    }
}

#[test]
fn changing_scale_preserves_prior_ink_and_matches_native_frames() {
    let stroke = SavedFountainStroke::SceneMutation.load();
    let mut canvas = InkRasterCanvas::new(context(), [0; 4]).unwrap();
    let mut scene = FountainV14Scene::default();
    for (revision, scale, crop, expected) in [
        (
            0,
            1,
            [80, 72],
            "081e9d90e1f78b1fbbb104de498a9043d6d7de75c4a57116d69149697afd6265",
        ),
        (
            1,
            2,
            [104, 168],
            "761c2d69f62c7601e2167c2dd1b7e0b57711bb009f9a50c2b244f015bc8f5606",
        ),
        (
            1,
            2,
            [104, 168],
            "1b47779348cb0b465c92c85d4766b92ddbec3ae37a3b2df56d1c86b003291c18",
        ),
        (
            2,
            1,
            [80, 72],
            "c49bbeab35e63c0df67a1729ef8f0d958ac8c35a3b1d9f949c1d8a30f970e678",
        ),
        (
            2,
            1,
            [80, 72],
            "da2af6399a123c8a406257edaf86ee5fed81915d61f4334fdd7e342d63f70f9e",
        ),
    ] {
        canvas.set_pixels_per_unit(scale).unwrap();
        canvas
            .paint_fountain_v14_stroke(&mut scene, &stroke, 29, revision, crop, 0xff000000)
            .unwrap();
        assert_native_frame(&canvas, expected);
        let page = canvas.rendered_page(0).unwrap();
        let tree =
            resvg::usvg::Tree::from_str(&page.svg, &resvg::usvg::Options::default()).unwrap();
        let mut image = resvg::tiny_skia::Pixmap::new(128, 256).unwrap();
        resvg::render(
            &tree,
            resvg::tiny_skia::Transform::identity(),
            &mut image.as_mut(),
        );
        assert_eq!(image.data(), canvas.pixels().as_flattened());
    }
    let before = canvas.pixels().to_vec();
    assert!(canvas.set_pixels_per_unit(3).is_err());
    assert_eq!(canvas.context().pixels_per_unit, 1);
    assert_eq!(canvas.pixels(), before);
}

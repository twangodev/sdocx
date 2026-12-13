#[path = "legacy_marker_frame.rs"]
mod frame;

pub fn white_rgb_error(svg: &str, native_png: &[u8]) -> u64 {
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
    let mut image = resvg::tiny_skia::Pixmap::new(1920, 1080).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut image.as_mut(),
    );
    let native = frame::native_rgba(native_png, 1920, 1080);
    let over_white = |pixel: &[u8; 4]| -> [u8; 3] {
        std::array::from_fn(|i| pixel[i].saturating_add(255 - pixel[3]))
    };
    image
        .data()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(native.as_chunks::<4>().0)
        .map(|(actual, native)| {
            if actual[3] == 0 && native[3] == 0 {
                return 0;
            }
            let actual = over_white(actual);
            let native = over_white(native);
            if actual.iter().chain(&native).any(|&c| c < 250) {
                actual
                    .into_iter()
                    .zip(native)
                    .map(|(a, b)| u64::from(a.abs_diff(b)))
                    .sum::<u64>()
            } else {
                0
            }
        })
        .sum()
}

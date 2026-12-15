#[path = "legacy_marker_frame.rs"]
mod frame;

const WIDTH: usize = 1920;
const HEIGHT: usize = 1080;
const ROW_BYTES: usize = WIDTH * 4;

pub fn white_rgb_errors<const N: usize>(svgs: [&str; N], native_png: &[u8]) -> [u64; N] {
    let native = frame::native_rgba(native_png, WIDTH, HEIGHT);
    svgs.map(|svg| white_rgb_error_against_frame(svg, &native))
}

fn white_rgb_error_against_frame(svg: &str, native: &[u8]) -> u64 {
    let tree = resvg::usvg::Tree::from_str(svg, &Default::default()).unwrap();
    let mut image = resvg::tiny_skia::Pixmap::new(WIDTH as u32, HEIGHT as u32).unwrap();
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::identity(),
        &mut image.as_mut(),
    );
    let rows: Vec<_> = image
        .data()
        .as_chunks::<ROW_BYTES>()
        .0
        .iter()
        .zip(native.as_chunks::<ROW_BYTES>().0)
        .collect();
    rows.chunk_by(|a, b| a == b)
        .map(|run| {
            let (actual, expected) = run[0];
            run.len() as u64 * row_rgb_error(actual, expected)
        })
        .sum()
}

fn row_rgb_error(actual: &[u8], native: &[u8]) -> u64 {
    let over_white = |pixel: &[u8; 4]| -> [u8; 3] {
        std::array::from_fn(|i| pixel[i].saturating_add(255 - pixel[3]))
    };
    actual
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

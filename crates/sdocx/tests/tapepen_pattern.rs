use std::fmt::Write;

use sdocx::tapepen_pattern::{AssetError, rasterize};
use sha2::{Digest, Sha256};

fn synthetic_source(paths: &[(&str, &str, &str)]) -> String {
    let mut svg = String::from(
        r##"<svg width="120" height="120" viewBox="0 0 120 120" fill="none" xmlns="http://www.w3.org/2000/svg">
<g clip-path="url(#clip0_17692_100364)">
<rect width="120" height="120" fill="#FFFFFF"/>
<g clip-path="url(#clip1_17692_100364)">
<rect width="120" height="120" fill="#FFFFFF"/>
"##,
    );
    let inactive = ("M1 1V2", "#000000", "0");
    for (path, color, width) in paths
        .iter()
        .copied()
        .chain(std::iter::repeat(inactive))
        .take(136)
    {
        writeln!(
            svg,
            r#"<path d="{path}" stroke="{color}" stroke-width="{width}" stroke-linecap="round"/>"#
        )
        .unwrap();
    }
    svg.push_str(
        r##"</g>
</g>
<defs>
<clipPath id="clip0_17692_100364">
<rect width="120" height="120" fill="white"/>
</clipPath>
<clipPath id="clip1_17692_100364">
<rect width="120" height="120" fill="white"/>
</clipPath>
</defs>
</svg>
"##,
    );
    svg
}

#[test]
fn colored_and_overlapping_round_capped_strokes_match_reference_pixels() {
    let svg = synthetic_source(&[
        ("M9.25 11.5V108", "#3B6681", "2.5"),
        ("M2.75 86L109.75 14.125", "#C42858", "4.5"),
        ("M91.5 88.25L19 18", "#718424", "1.7"),
    ]);
    for (size, expected) in [
        (
            64,
            "2e73fa4ed09e962f37085809ea9bd73fa7bc68222d94ecba77457b62ca197b5d",
        ),
        (
            128,
            "0c18dfd1d6c38a4404a7b2b8494844056eba0b8f9dee644d10b94430f9b3ad4d",
        ),
        (
            256,
            "33c00b74d75721f7ede575a41ef605d8769f849a5dc546c021ddd39c03680c06",
        ),
    ] {
        let rgba = rasterize(&svg, size).unwrap();
        assert_eq!(format!("{:x}", Sha256::digest(&rgba)), expected, "{size}px");
    }
}

#[test]
fn zero_and_thin_strokes_respect_the_scaled_width_cutoff() {
    let exact_cutoff_at_64 = "0.01874999888241291";
    for width in ["0", "0.015", exact_cutoff_at_64] {
        let svg = synthetic_source(&[("M10 10V110", "#315C6E", width)]);
        assert_eq!(
            rasterize(&svg, 64).unwrap(),
            vec![255; 64 * 64 * 4],
            "{width}"
        );
    }
    let svg = synthetic_source(&[("M10 10V110", "#315C6E", exact_cutoff_at_64)]);
    let visible_at_128 = rasterize(&svg, 128).unwrap();
    assert_eq!(
        format!("{:x}", Sha256::digest(&visible_at_128)),
        "acc9b5328ffce8aa15735a4f95e4322718bc6d5f26383d044bd9bf6321a08a5a"
    );
}

#[test]
fn rejects_invalid_geometry_and_colors_even_on_invisible_strokes() {
    let svg = synthetic_source(&[("M10 10V110", "#000000", "2")]);
    for broken in [
        svg.replace("M10 10V110", "MNaN 10V110"),
        svg.replace("#000000", "#XXXXXX"),
        svg.replace("M10 10V110", "M10 10V10"),
        svg.replace("stroke-width=\"2\"", "stroke-width=\"-1\""),
        svg.replace("M10 10V110", "M10 10V1e30"),
        svg.replace("#000000", "#00000"),
        svg.replace("stroke-width=\"2\"", "stroke-width=\"NaN\""),
        svg.trim_end_matches("</svg>\n").to_owned(),
        format!("{svg}extra\n"),
    ] {
        for size in [64, 256] {
            assert!(rasterize(&broken, size).is_err());
        }
    }
    let skipped = svg.replace("stroke-width=\"2\"", "stroke-width=\"0\"");
    assert!(rasterize(&skipped.replace("#000000", "#XXXXXX"), 64).is_err());
    assert!(rasterize(&skipped.replace("M10 10V110", "MNaN 10V110"), 64).is_err());
    assert!(
        rasterize(
            &svg.replace("stroke-width=\"2\"", "stroke-width=\"1e30\""),
            64
        )
        .is_err()
    );
}

#[test]
fn rejects_invalid_inputs_without_panicking() {
    assert_eq!(rasterize("", 64), Err(AssetError::UnsupportedDocument));
    assert_eq!(rasterize("", 63), Err(AssetError::UnsupportedSize));
    assert_eq!(rasterize("", 257), Err(AssetError::UnsupportedSize));
    assert_eq!(
        rasterize(&"a".repeat(100_001), 64),
        Err(AssetError::UnsupportedDocument)
    );
}

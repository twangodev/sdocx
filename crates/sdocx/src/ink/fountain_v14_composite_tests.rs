use crate::ink::host_rgba8::{over, quantize, sample_unorm8_half_rtz};

#[test]
fn translucent_fountain_mask_blends_at_native_half_precision_boundaries() {
    let [red, green, blue, opacity] = [0x44u8, 0xaa, 0xee, 0x80].map(|c| f32::from(c) / 255.0);
    for (coverage, prior, expected) in [
        (142, [0, 0, 0, 0], [19, 48, 66, 71]),
        (142, [220, 190, 160, 255], [178, 185, 181, 255]),
        (238, [64, 32, 96, 128], [66, 97, 162, 187]),
        (238, [255, 255, 255, 255], [168, 216, 247, 255]),
    ] {
        let alpha = sample_unorm8_half_rtz(coverage) * opacity;
        let source = [red * alpha, green * alpha, blue * alpha, alpha].map(quantize);
        assert_eq!(over(prior, source), expected, "coverage {coverage}");
    }
}

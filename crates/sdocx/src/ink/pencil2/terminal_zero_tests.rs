use super::prepare_stroke;
use super::test_stroke::{record_bytes, stroke};
use crate::Point;

#[test]
fn terminal_variants_match_native_geometry() {
    let cases: [([f64; 8], &[u8]); 4] = [
        (
            [80., 90., 100., 110., 120., 130., 140., 140.3],
            include_bytes!("assets/terminal-zero.vbo"),
        ),
        (
            [80.0, 90.0, 100.0, 110.0, 120.0, 130.0, 140.0, 140.1],
            include_bytes!("assets/terminal-short.vbo"),
        ),
        (
            [80.0, 90.0, 100.0, 110.0, 120.0, 130.0, 140.0, 145.0],
            include_bytes!("assets/terminal-long.vbo"),
        ),
        (
            [140.0, 130.0, 120.0, 110.0, 100.0, 90.0, 80.0, 79.7],
            include_bytes!("assets/terminal-reverse.vbo"),
        ),
    ];
    for (xs, expected) in cases {
        let mut stroke = stroke(f32::from_bits(0x4111de6a), 0xfff7ba00);
        stroke.points = xs.map(|x| Point { x, y: 100. }).to_vec();
        stroke.pressures = vec![0.8; 8];
        stroke.pressures[7] = 0.;
        stroke.timestamps = vec![0, 0, 2, 4, 6, 8, 10, 12];
        stroke.tilts = vec![f64::from(f32::from_bits(0x3f0ff8e5)); 8];
        stroke.orientations = vec![f64::from(f32::from_bits(0xbfb84f2a)); 8];
        let records = prepare_stroke(&stroke, 1.).unwrap();
        assert_eq!(record_bytes(&records), expected);
    }
}

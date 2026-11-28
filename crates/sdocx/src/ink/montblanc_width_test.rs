use super::width_state;

#[test]
fn native_width_state_receipts() {
    for (start, end, pen_size, pressure, previous, widths) in [
        (
            [10.0, 0.0],
            [14.19, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3f800000, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [14.2, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3f800000, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [14.21, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3f7fce8a, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [19.49, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3f19cb10, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [19.5, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3f19999a, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [19.51, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3f198cc0, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [44.99, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3dcd3395, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [45.0, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3dcccccd, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [45.01, 0.0],
            10.0,
            0.5,
            10.0,
            [0x40e2aaaa, 0x3dcccccd, 0x41100000, 0x41100000],
        ),
        (
            [10.0, 0.0],
            [11.0, 0.0],
            40.0,
            0.45,
            40.0,
            [0x41d6aaaa, 0x3f800000, 0x421c0000, 0x421c0000],
        ),
        (
            [10.0, 0.0],
            [11.0, 0.0],
            40.0,
            0.51,
            40.0,
            [0x41e51110, 0x3f800000, 0x421c0000, 0x421c0000],
        ),
        (
            [10.0, 0.0],
            [11.0, 0.0],
            40.0,
            1.0,
            40.0,
            [0x422d5555, 0x3f800000, 0x42240000, 0x42200000],
        ),
    ] {
        let (intermediate, factor, target, bounded) =
            width_state(start, end, pen_size, pressure, previous);
        assert_eq!(
            [intermediate, factor, target, bounded].map(f32::to_bits),
            widths
        );
    }
}

#[test]
fn native_narrow_size_selection_matches_sampler() {
    let points = [
        [0., 0.],
        [7., 3.],
        [14., -2.],
        [21., 4.],
        [28., -1.],
        [35., 3.],
    ];
    let pressure = [0., 1., 0.1, 0.9, 0.2, 1.];
    let run = |pen_size| {
        super::many_point::many_point(super::Input {
            points: &points,
            pressure: &pressure,
            pen_size,
        })
        .unwrap()
    };
    let a = run(0.25);
    let b = run(0.4);
    assert!(!a.is_empty());
    assert_eq!(a.len(), b.len());
    for (a, b) in a.iter().zip(b) {
        assert_eq!(a.call, b.call);
        assert_eq!(a.lanes.map(f32::to_bits), b.lanes.map(f32::to_bits));
    }
}

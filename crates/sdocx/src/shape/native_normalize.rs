use super::NativePathCommand::{Close, Move, Quadratic};
use super::native_path::{SavedModelPath, normalize_model_path};

const BOUNDS: [f64; 4] = [0.0, 0.0, 300.0, 200.0];

fn saved_path(segments: &[(u8, &[f64])]) -> SavedModelPath {
    let mut bytes = (segments.len() as u32).to_le_bytes().to_vec();
    for &(verb, coordinates) in segments {
        bytes.push(verb);
        for value in coordinates {
            bytes.extend(value.to_le_bytes());
        }
    }
    SavedModelPath::read(&bytes).unwrap()
}

#[test]
fn full_sweep_closes_while_nearly_full_sweep_stays_open() {
    for (sweep, expected_length, closed) in [(360.0, 10, true), (f64::from(359.99_f32), 9, false)] {
        let source = saved_path(&[(5, &[10., 20., 200., 100., 0., sweep])]);
        let normalized = normalize_model_path(&source, BOUNDS, 0., false, false, false).unwrap();
        assert_eq!(normalized.commands.len(), expected_length);
        assert_eq!(normalized.commands.first(), Some(&Move([210., 70.])));
        assert!(
            normalized.commands[1..9]
                .iter()
                .all(|cmd| matches!(cmd, Quadratic(_)))
        );
        assert_eq!(normalized.commands.last() == Some(&Close), closed);
    }
}

#[test]
fn quadratic_endpoint_links_only_at_the_exact_captured_arc_start() {
    let next_x = f64::from(f32::from_bits(205.0_f32.to_bits() + 1));
    for (x, expected_length) in [(205.0, 3), (next_x, 4)] {
        let source = saved_path(&[(3, &[1., 2., x, 60.]), (5, &[5., 10., 200., 100., 0., 90.])]);
        let normalized = normalize_model_path(&source, BOUNDS, 0., false, false, false).unwrap();
        assert_eq!(normalized.commands.len(), expected_length);
        assert_eq!(normalized.commands[0], Quadratic([[1., 2.], [x, 60.]]));
        if x == next_x {
            assert_eq!(normalized.commands[1], Move([205., 60.]));
        }
        assert!(
            normalized.commands[expected_length - 2..]
                .iter()
                .all(|cmd| matches!(cmd, Quadratic(_)))
        );
    }
}

#[test]
fn reversed_bounds_toggle_saved_orientation() {
    let source = saved_path(&[(5, &[5., 10., 200., 100., 0., 90.])]);
    let normalized =
        normalize_model_path(&source, [300., 200., 0., 0.], 0., false, true, false).unwrap();
    assert!(normalized.horizontal_flip);
    assert!(!normalized.vertical_flip);
    assert_eq!(normalized.commands[0], Move([205., 60.]));
}

#[test]
fn rotated_input_frame_matches_native_display_path() {
    let source = saved_path(&[(5, &[5., 10., 200., 100., 37., 123.])]);
    let normalized = normalize_model_path(&source, BOUNDS, 15., false, false, true).unwrap();
    let [Move(start), Quadratic(first), Quadratic(last)] = normalized.commands.as_slice() else {
        panic!("expected move followed by two quadratic segments");
    };
    let bits = [*start, first[0], first[1], last[0], last[1]]
        .map(|point| point.map(|coordinate| (coordinate as f32).to_bits()));
    assert_eq!(
        bits,
        [
            [0x432049dc, 0x42cb5364],
            [0x42fb8c36, 0x42e23a1e],
            [0x42aa596f, 0x42da03e0],
            [0x423ae018, 0x42d23c99],
            [0x41c13778, 0x42b2da3c]
        ]
    );
}

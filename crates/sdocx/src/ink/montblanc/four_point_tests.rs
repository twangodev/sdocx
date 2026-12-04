use super::{Error, Input, four_point::four_point};

#[test]
fn four_point_matches_complete_native_streams() {
    super::tests::assert_native_stream(
        &four_point(Input {
            points: &[[0.0, 0.0], [10.0, 0.0], [20.0, 2.0], [30.0, 0.0]],
            pressure: &[0.3, 0.6, 1.0, 0.7],
            pen_size: 2.0,
        })
        .unwrap(),
        "9592a2dd7d46e3d0b6040b82c116feebd98ad0a949962805191e3f48dec0f620",
        "four_points",
    );
    super::tests::assert_native_stream(
        &four_point(Input {
            points: &[[0.0, 0.0], [10.0, 10.0], [20.0, 2.0], [30.0, 0.0]],
            pressure: &[0.3, 0.6, 1.0, 0.7],
            pen_size: 2.0,
        })
        .unwrap(),
        "15cfd30ad8a69b1ed22f239143ecf70987ca0fd5d324bfee72dfc65fbf871df7",
        "four_second_y_10",
    );
    super::tests::assert_native_stream(
        &four_point(Input {
            points: &[[1.0, 3.0], [10.0, 10.0], [20.0, 2.0], [30.0, 0.0]],
            pressure: &[0.3, 0.6, 1.0, 0.7],
            pen_size: 2.0,
        })
        .unwrap(),
        "e3ff3589de7b340f0c95ec7797ebd0eac4e6400a851a8ace1be6c9e243c7dcb1",
        "curved",
    );
}

#[test]
fn unsupported_four_point_state_is_rejected() {
    let points = [[0.0, 0.0], [10.0, 0.0], [25.0, 0.0], [30.0, 0.0]];
    let pressure = [0.3, 0.6, 1.0, 0.7];
    assert!(matches!(
        four_point(Input {
            points: &points,
            pressure: &pressure,
            pen_size: 2.0
        }),
        Err(Error::InvalidInput)
    ));
    assert!(matches!(
        four_point(Input {
            points: &points,
            pressure: &pressure,
            pen_size: 3.0
        }),
        Err(Error::UnsupportedWidthBranch)
    ));
}

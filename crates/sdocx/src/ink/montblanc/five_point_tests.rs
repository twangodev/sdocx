use super::{Input, five_point::five_point};

#[test]
fn five_point_matches_complete_native_streams() {
    super::tests::assert_native_stream(
        &five_point(Input {
            points: &[
                [0.0, 0.0],
                [5.0, 8.0],
                [11.0, -1.0],
                [15.0, 6.0],
                [22.0, -3.0],
            ],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5],
            pen_size: 2.0,
        })
        .unwrap(),
        "7b0082a26b65e0797da2db3d8394d5bbd00efd370c8bd4842a11e1f4953fb32c",
        "bent",
    );
    super::tests::assert_native_stream(
        &five_point(Input {
            points: &[
                [35.0, 3.0],
                [28.0, -2.0],
                [22.0, 7.0],
                [16.0, 2.0],
                [8.0, 6.0],
            ],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5],
            pen_size: 2.0,
        })
        .unwrap(),
        "1ca68b401538b3282be16c372d975c67d3e7374d5889c44af036dc53aa73083d",
        "reverse",
    );
    super::tests::assert_native_stream(
        &five_point(Input {
            points: &[[0.0, 0.0], [2.0, 1.0], [9.0, 4.0], [18.0, 0.0], [40.0, 6.0]],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5],
            pen_size: 2.0,
        })
        .unwrap(),
        "4410c03f822c9af9dece9bb7379416ecb130de3b22f354a3b6a4963ae6e95e40",
        "uneven",
    );
    super::tests::assert_native_stream(
        &five_point(Input {
            points: &[
                [0.0, 0.0],
                [4.9, 0.0],
                [14.9, 0.0],
                [24.9, 0.0],
                [40.0, 6.0],
            ],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5],
            pen_size: 2.0,
        })
        .unwrap(),
        "dc173fb9ccb8b5b3d1cc8469cc0fa6619c7f2d7263218d95121d62ea0b30d8a5",
        "0:4.9",
    );
    super::tests::assert_native_stream(
        &five_point(Input {
            points: &[
                [0.0, 0.0],
                [5.0, 0.0],
                [15.0, 0.0],
                [25.0, 0.0],
                [40.0, 6.0],
            ],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5],
            pen_size: 2.0,
        })
        .unwrap(),
        "28f1c2f9350eceac2e00ab7838a8e3ee1a7613b2dfefc7deed13332815bb3332",
        "0:5.0",
    );
    super::tests::assert_native_stream(
        &five_point(Input {
            points: &[
                [0.0, 0.0],
                [5.1, 0.0],
                [15.1, 0.0],
                [25.1, 0.0],
                [40.0, 6.0],
            ],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5],
            pen_size: 2.0,
        })
        .unwrap(),
        "79518eb6dc77bd72d683d4b13d4f608e6d7ad348626b18bd52fd8d9f9910dbf4",
        "0:5.1",
    );
    super::tests::assert_native_stream(
        &five_point(Input {
            points: &[
                [0.0, 0.0],
                [4.0, 4.0],
                [-4.0, -4.0],
                [10.0, 0.0],
                [20.0, 6.0],
            ],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5],
            pen_size: 2.0,
        })
        .unwrap(),
        "7054f1229f1f1ad9d19109ef3debf173187d9eaf2b8524167661df3f444c4673",
        "multiple_rejected",
    );
    super::tests::assert_native_stream(
        &five_point(Input {
            points: &[
                [0.0, 0.0],
                [4.0, -5.0],
                [14.0, -5.0],
                [24.0, -5.0],
                [34.0, 1.0],
            ],
            pressure: &[0.3, 0.6, 1.0, 0.7, 0.5],
            pen_size: 2.0,
        })
        .unwrap(),
        "a6c6e98df99f7141419872e0fc7bc6a11819043b9bbca24b19bccd6a09b15a2e",
        "negative_y_boundary",
    );
}

#[test]
fn rejected_admission_and_nonfinite_intermediates_are_guarded() {
    let pressure = [0.3, 0.6, 1.0, 0.7, 0.5];
    for points in [
        [
            [0.0, 0.0],
            [5.0, 0.0],
            [5.0, 1.0],
            [5.0, 2.0],
            [f32::MAX, 0.0],
        ],
        [
            [f32::MAX, 0.0],
            [-f32::MAX, 0.0],
            [0.0, 0.0],
            [10.0, 0.0],
            [20.0, 0.0],
        ],
    ] {
        assert!(
            five_point(Input {
                points: &points,
                pressure: &pressure,
                pen_size: 2.0
            })
            .is_err()
        );
    }
}

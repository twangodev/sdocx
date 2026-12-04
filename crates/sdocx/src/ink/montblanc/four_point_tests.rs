use super::{Error, Input, RtCall, four_point::four_point};

#[test]
fn four_point_matches_complete_native_streams() {
    let extended: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/montblanc-extended-native-streams.json"
    ))
    .unwrap();
    let curved: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/montblanc-curved-four-native.json"
    ))
    .unwrap();
    for (name, input, stream) in [
        (
            "four_points",
            &extended["cases"]["four_points"]["input"],
            &extended["cases"]["four_points"]["result"]["stream"],
        ),
        (
            "four_second_y_10",
            &extended["cases"]["four_second_y_10"]["input"],
            &extended["cases"]["four_second_y_10"]["result"]["stream"],
        ),
        ("curved", &curved["input"], &curved["stream"]["stream"]),
    ] {
        let number = |x: &serde_json::Value| x.as_f64().unwrap() as f32;
        let points: Vec<[f32; 2]> = input["points"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| [number(&p[0]), number(&p[1])])
            .collect();
        let pressure: Vec<f32> = input["pressure"]
            .as_array()
            .unwrap()
            .iter()
            .map(number)
            .collect();
        let actual = four_point(Input {
            points: &points,
            pressure: &pressure,
            pen_size: number(&input["pen_size"]),
        })
        .unwrap();
        let expected = stream.as_array().unwrap();
        assert_eq!(actual.len(), expected.len(), "{name}");
        for (i, (a, e)) in actual.iter().zip(expected).enumerate() {
            let symbol = e[0].as_str().unwrap();
            let call = if symbol.contains("AddStartPoint") {
                RtCall::Start
            } else if symbol.contains("AddEndPoint") {
                RtCall::End
            } else if symbol.contains("::AddPoint(") {
                RtCall::Point
            } else {
                panic!("unexpected native call {symbol}");
            };
            assert_eq!(a.call, call, "{name} {i}");
            let words = e[1].as_array().unwrap();
            assert_eq!(words.len(), 6, "{name} {i}");
            for (lane, word) in words.iter().enumerate() {
                let s = word.as_str().unwrap();
                let bits = u32::from_le_bytes(std::array::from_fn(|j| {
                    u8::from_str_radix(&s[j * 2..j * 2 + 2], 16).unwrap()
                }));
                assert_eq!(a.lanes[lane].to_bits(), bits, "{name} {i} lane {lane}");
            }
        }
    }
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

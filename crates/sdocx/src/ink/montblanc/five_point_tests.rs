use super::{Input, RtCall, five_point::five_point};
use sha2::{Digest, Sha256};

#[test]
fn five_point_matches_complete_native_streams() {
    let extended: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/montblanc-extended-native-streams.json"
    ))
    .unwrap();
    let midpoint: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/montblanc-midpoint-native.json"
    ))
    .unwrap();
    let shapes: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/montblanc-five-point-shapes-native.json"
    ))
    .unwrap();
    let admission: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/montblanc-five-point-admission-trace.json"
    ))
    .unwrap();
    let admission_cases = admission["cases"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, case)| (name.as_str(), &case["input"], &case["result"]["stream"]));
    for (name, input, stream) in [
        (
            "uneven",
            &shapes["cases"]["uneven"]["input"],
            &shapes["cases"]["uneven"]["result"]["stream"],
        ),
        (
            "bent",
            &shapes["cases"]["bent"]["input"],
            &shapes["cases"]["bent"]["result"]["stream"],
        ),
        (
            "reverse",
            &shapes["cases"]["reverse"]["input"],
            &shapes["cases"]["reverse"]["result"]["stream"],
        ),
        (
            "five_points",
            &extended["cases"]["five_points"]["input"],
            &extended["cases"]["five_points"]["result"]["stream"],
        ),
        (
            "midpoint",
            &midpoint["input"],
            &midpoint["stream"]["stream"],
        ),
    ]
    .into_iter()
    .chain(admission_cases)
    {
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
        let result = five_point(Input {
            points: &points,
            pressure: &pressure,
            pen_size: number(&input["pen_size"]),
        });
        let actual = result.unwrap_or_else(|error| panic!("{name}: {error}"));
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
fn five_point_pressure_sweep_matches_native_stream_digests() {
    let receipt: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../conformance/montblanc-five-point-pressure-sweep.json"
    ))
    .unwrap();
    for (name, case) in receipt["cases"].as_object().unwrap() {
        let input = &case["input"];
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
        let actual = five_point(Input {
            points: &points,
            pressure: &pressure,
            pen_size: number(&input["pen_size"]),
        })
        .unwrap();
        let stream: Vec<_> = actual.iter().map(|r| {
            let method = match r.call { RtCall::Start => "AddStartPoint", RtCall::Point => "AddPoint", RtCall::End => "AddEndPoint" };
            let symbol = format!("SPen::MontblancFountainPenStrokeDrawableRTV1::{method}(SPen::Vector3<float>, SPen::Vector2<float>, float)");
            let lanes: Vec<_> = r.lanes.iter().map(|x| x.to_le_bytes().iter().map(|b| format!("{b:02x}")).collect::<String>()).collect();
            serde_json::json!([symbol, lanes])
        }).collect();
        assert_eq!(
            actual.len(),
            case["count"].as_u64().unwrap() as usize,
            "{name}"
        );
        let bytes = serde_json::to_vec(&stream).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(bytes)),
            case["stream_sha256"].as_str().unwrap(),
            "{name}"
        );
    }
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

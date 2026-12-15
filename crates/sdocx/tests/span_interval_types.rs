mod support;

use sdocx::{PageElement, RichTextSpan, RichTextSpanType, SpanIntervalType};
use support::binary_records::{frame_with_masks, sized};

const NATIVE_INTERVALS: [(u32, SpanIntervalType); 7] = [
    (0, SpanIntervalType::ClosedOpen),
    (1, SpanIntervalType::ClosedClosed),
    (2, SpanIntervalType::OpenOpen),
    (3, SpanIntervalType::OpenClosed),
    (4, SpanIntervalType::Other(4)),
    (0x8000_0000, SpanIntervalType::Other(0x8000_0000)),
    (u32::MAX, SpanIntervalType::Other(u32::MAX)),
];

fn span(interval_type: SpanIntervalType, start: u32, end: u32) -> RichTextSpan {
    RichTextSpan {
        kind: RichTextSpanType::FontSize,
        start_utf16: start,
        end_utf16: end,
        interval_type,
        payload: 17.0_f32.to_le_bytes().to_vec(),
    }
}

fn text_object(raw_intervals: &[u32]) -> Vec<u8> {
    let mut base = 5500_u32.to_le_bytes().to_vec();
    base.extend(2_u16.to_le_bytes());
    base.extend(b"tx");
    base.extend(0_i64.to_le_bytes());
    for endpoint in [0.0_f64, 0.0, 100.0, 100.0] {
        base.extend(endpoint.to_le_bytes());
    }
    base.extend([0; 5]);
    let mut common = 3_u32.to_le_bytes().to_vec();
    for unit in "ABC".encode_utf16() {
        common.extend(unit.to_le_bytes());
    }
    common.extend((raw_intervals.len() as u32).to_le_bytes());
    for &raw in raw_intervals {
        common.extend(20_u16.to_le_bytes());
        // WDoc GetBinary 0x40d040–50 stores interval type at span-header offset 12.
        for value in [3_u32, 1, 2, raw] {
            common.extend(value.to_le_bytes());
        }
        common.extend(17.0_f32.to_le_bytes());
    }
    common.extend(0_u32.to_le_bytes());
    common.extend([0; 16]);
    common.push(0);
    common.extend(0_u16.to_le_bytes());
    common.extend([0; 8]);
    let mut bytes = frame_with_masks(0, &[1 << 3], &[], &base, &[]);
    bytes.extend(frame_with_masks(6, &[0], &[], &[], &[]));
    bytes.extend(frame_with_masks(7, &[0], &[1], &[], &sized(&common)));
    bytes.extend(frame_with_masks(2, &[0], &[], &[], &[]));
    bytes
}

#[test]
fn parser_retains_all_native_interval_values_without_boolean_normalization() {
    let raw = NATIVE_INTERVALS.map(|(raw, _)| raw);
    let page = support::page(&[vec![support::object(2, &text_object(&raw), &[])]], 0, &[]);
    let parsed = sdocx::parse_bytes_detailed(&support::archive(&page)).unwrap();
    let PageElement::TextBox(text) = parsed.document.pages[0].elements().next().unwrap() else {
        panic!("expected text box");
    };
    assert_eq!(text.text, "ABC");
    assert_eq!(text.spans.len(), raw.len());
    for (decoded, (raw, policy)) in text.spans.iter().zip(NATIVE_INTERVALS) {
        assert_eq!(decoded.kind, RichTextSpanType::FontSize);
        assert_eq!(decoded.interval_type, policy);
        assert_eq!(decoded.interval_type.raw(), raw);
        assert_eq!(decoded.font_size_value(), Some(17.0));
        assert_eq!((decoded.start_utf16, decoded.end_utf16), (1, 2));
    }
}

#[test]
fn native_caret_endpoint_policies_include_the_zero_length_exceptions() {
    // Text GetFontSize 0x62104 distinguishes these four policies, with default = 3.
    for (raw, inclusive_start, inclusive_end, empty, reversed) in [
        (0, true, false, true, [false, false, true]),
        (1, true, true, true, [false, false, false]),
        (2, false, false, false, [false, false, false]),
        (3, false, true, true, [true, false, false]),
        (u32::MAX, false, true, true, [true, false, false]),
    ] {
        let contains = |start, end| {
            let interval = span(SpanIntervalType::from(raw), start, end);
            move |caret| interval.contains_caret(caret)
        };
        assert_eq!(
            [9, 10, 11, 12, 13].map(contains(10, 12)),
            [false, inclusive_start, true, inclusive_end, false],
            "raw {raw}"
        );
        assert_eq!(
            [9, 10, 11].map(contains(10, 10)),
            [false, empty, false],
            "empty raw {raw}"
        );
        assert_eq!([10, 11, 12].map(contains(12, 10)), reversed, "raw {raw}");
        assert_eq!(contains(u32::MAX, u32::MAX)(u32::MAX), empty);
    }
}

#[cfg(feature = "serde")]
#[test]
fn json_preserves_raw_intervals_and_migrates_legacy_expand_without_a_second_field() {
    for (raw, policy) in NATIVE_INTERVALS {
        let span = span(policy, 1, 2);
        let value = serde_json::to_value(&span).unwrap();
        assert_eq!(value["interval_type"], raw);
        assert!(value.get("expand").is_none());
        assert_eq!(serde_json::from_value::<RichTextSpan>(value).unwrap(), span);
    }
    for expand in [false, true] {
        let mut value = serde_json::to_value(span(SpanIntervalType::ClosedOpen, 1, 2)).unwrap();
        value.as_object_mut().unwrap().remove("interval_type");
        value["expand"] = expand.into();
        let migrated: RichTextSpan = serde_json::from_value(value.clone()).unwrap();
        assert_eq!(migrated.interval_type.raw(), u32::from(expand));
        let canonical = serde_json::to_value(migrated).unwrap();
        assert_eq!(canonical["interval_type"], u32::from(expand));
        assert!(canonical.get("expand").is_none());
        value["interval_type"] = 2.into();
        assert!(serde_json::from_value::<RichTextSpan>(value).is_err());
    }
    for invalid in ["-1", "4294967296", "1.5", "\"1\"", "null"] {
        assert!(
            serde_json::from_str::<SpanIntervalType>(invalid).is_err(),
            "{invalid}"
        );
    }
}

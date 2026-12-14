use super::Color;

/// Native endpoint policy for caret lookup in a rich-text span.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpanIntervalType {
    /// Includes the start and excludes the end; an empty interval includes its start.
    #[default]
    ClosedOpen,
    /// Includes both endpoints.
    ClosedClosed,
    /// Excludes both endpoints.
    OpenOpen,
    /// Excludes the start and includes the end; an empty interval includes its end.
    OpenClosed,
    /// Unrecognized native value, using the native open/closed fallback policy.
    Other(u32),
}

impl SpanIntervalType {
    /// Return the unchanged native interval value.
    pub const fn raw(self) -> u32 {
        match self {
            Self::ClosedOpen => 0,
            Self::ClosedClosed => 1,
            Self::OpenOpen => 2,
            Self::OpenClosed => 3,
            Self::Other(raw) => raw,
        }
    }

    /// Apply native caret lookup semantics to UTF-16 offsets.
    pub const fn contains_caret(self, start: u32, end: u32, index: u32) -> bool {
        match self {
            Self::ClosedOpen => index == start || start < index && index < end,
            Self::ClosedClosed => start <= index && index <= end,
            Self::OpenOpen => start < index && index < end,
            Self::OpenClosed | Self::Other(_) => index == end || start < index && index < end,
        }
    }
}

impl From<u32> for SpanIntervalType {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::ClosedOpen,
            1 => Self::ClosedClosed,
            2 => Self::OpenOpen,
            3 => Self::OpenClosed,
            raw => Self::Other(raw),
        }
    }
}

#[cfg(feature = "serde")]
impl serde::Serialize for SpanIntervalType {
    fn serialize<S: serde::Serializer>(
        &self,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_u32(self.raw())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::Deserialize<'de> for SpanIntervalType {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Value {
            Raw(u32),
            Legacy(bool),
        }
        Ok(Self::from(match Value::deserialize(deserializer)? {
            Value::Raw(raw) => raw,
            Value::Legacy(expand) => u32::from(expand),
        }))
    }
}

/// A style span from Samsung's rich-text model.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextSpan {
    /// Span attribute kind.
    pub kind: RichTextSpanType,
    /// Start offset in UTF-16 code units.
    pub start_utf16: u32,
    /// End offset in UTF-16 code units.
    pub end_utf16: u32,
    /// Native endpoint policy, retaining unknown values.
    #[cfg_attr(feature = "serde", serde(alias = "expand"))]
    pub interval_type: SpanIntervalType,
    /// Type-specific payload retained for forward compatibility.
    pub payload: Vec<u8>,
}

impl RichTextSpan {
    /// Whether native caret lookup includes this UTF-16 position.
    pub const fn contains_caret(&self, index_utf16: u32) -> bool {
        self.interval_type
            .contains_caret(self.start_utf16, self.end_utf16, index_utf16)
    }

    /// Decode the on/off value used by boolean style spans.
    pub fn boolean_value(&self) -> Option<bool> {
        self.payload
            .get(..2)
            .map(|bytes| u16::from_le_bytes([bytes[0], bytes[1]]) == 1)
    }

    /// Decode a color span's BGRA payload while retaining alpha.
    pub fn argb_value(&self) -> Option<u32> {
        Some(u32::from_le_bytes(self.payload.get(..4)?.try_into().ok()?))
    }

    /// Decode a color span's RGB channels.
    pub fn color_value(&self) -> Option<Color> {
        let argb = self.argb_value()?;
        Some(Color {
            r: (argb >> 16) as u8,
            g: (argb >> 8) as u8,
            b: argb as u8,
        })
    }

    /// Decode a composing or composing-tag flag from its modern eight-byte payload.
    pub fn composition_value(&self) -> Option<bool> {
        if !matches!(
            self.kind,
            RichTextSpanType::Composing | RichTextSpanType::ComposingTag
        ) {
            return None;
        }
        Some(self.payload.get(..8)?[0] != 0)
    }

    /// Decode composing-background ARGB from its modern eight-byte payload.
    pub fn composing_background_value(&self) -> Option<u32> {
        if self.kind != RichTextSpanType::ComposingBackgroundColor {
            return None;
        }
        payload_u32(self.payload.get(..8)?, 0)
    }

    /// Decode suggestion metadata, retaining raw identifiers and omitting empty entries.
    /// Malformed UTF-16 or a truncated declared list has no decoded value.
    pub fn suggestion_value(&self) -> Option<RichTextSuggestion> {
        if self.kind != RichTextSpanType::Suggestion {
            return None;
        }
        let mut reader = crate::decode::Reader::new(&self.payload, "suggestion span");
        let suggestion_type = reader.read_u32("suggestion type").ok()?;
        let underline_argb = reader.read_u32("underline ARGB").ok()?;
        let count = reader.read_i32("suggestion count").ok()?;
        let count = usize::try_from(count).unwrap_or(0);
        if count > reader.remaining() / 2 {
            return None;
        }
        let mut strings = Vec::new();
        for _ in 0..count {
            let text = reader
                .read_utf16_u16_without_null_sentinel("suggestion", usize::MAX)
                .ok()?;
            if !text.is_empty() {
                strings.push(text);
            }
        }
        Some(RichTextSuggestion {
            suggestion_type,
            underline_argb,
            strings,
        })
    }

    /// Decode a font-size span's floating-point payload.
    pub fn font_size_value(&self) -> Option<f32> {
        let bytes = self.payload.get(..4)?.try_into().ok()?;
        Some(f32::from_le_bytes(bytes))
    }

    /// Decode a font-name span's length-prefixed, NUL-terminated UTF-8 name.
    pub fn font_name_value(&self) -> Option<&str> {
        std::str::from_utf8(self.font_name_bytes()?).ok()
    }

    /// Decode a native UTF-8 or CESU-8 font name, borrowing when no conversion is needed.
    pub fn decoded_font_name_value(&self) -> Option<std::borrow::Cow<'_, str>> {
        cesu8::from_cesu8(self.font_name_bytes()?).ok()
    }

    fn font_name_bytes(&self) -> Option<&[u8]> {
        if self.kind != RichTextSpanType::FontName {
            return None;
        }
        let length = usize::from(u16::from_le_bytes(
            self.payload.get(8..10)?.try_into().ok()?,
        ));
        let name = self.payload.get(10..10 + length)?.strip_suffix(&[0])?;
        if name.contains(&0) {
            return None;
        }
        Some(name)
    }

    /// Decode the type and optional target stored by a hyperlink span.
    pub fn hyperlink_value(&self) -> Option<RichTextHyperlink> {
        if self.kind != RichTextSpanType::Hyperlink {
            return None;
        }
        let kind = HyperlinkType::from(payload_u32(&self.payload, 0)?);
        let date_time_type = payload_u32(&self.payload, 4)?;
        let length = usize::try_from(payload_u32(&self.payload, 8)?).ok()?;
        let byte_length = length.checked_mul(2)?;
        let bytes = self.payload.get(12..12_usize.checked_add(byte_length)?)?;
        let custom_data = (!bytes.is_empty())
            .then(|| {
                crate::decode::Reader::new(bytes, "hyperlink span").read_utf16_units(
                    length,
                    "target",
                    usize::MAX,
                )
            })
            .transpose()
            .ok()?;
        Some(RichTextHyperlink {
            kind,
            date_time_type,
            custom_data,
        })
    }
}

/// Decoded suggestion metadata from a rich-text span.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextSuggestion {
    /// Native suggestion category or flags, preserved without interpretation.
    pub suggestion_type: u32,
    /// Underline ARGB, before theme conversion.
    pub underline_argb: u32,
    /// Nonempty suggestions decoded from the stored UTF-16 list.
    pub strings: Vec<String>,
}

/// Decoded hyperlink metadata from a rich-text span.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextHyperlink {
    /// Kind of action Samsung associates with the text.
    pub kind: HyperlinkType,
    /// Samsung date/time subtype, meaningful for [`HyperlinkType::DateTime`].
    pub date_time_type: u32,
    /// Explicit target for custom links, if one was stored.
    pub custom_data: Option<String>,
}

/// Samsung hyperlink action identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum HyperlinkType {
    Unknown,
    Email,
    Telephone,
    Url,
    Date,
    Address,
    DateTime,
    Formula,
    File,
    Custom,
    Other(u32),
}

#[cfg(feature = "render")]
impl HyperlinkType {
    pub(crate) const fn is_hypertext(self) -> bool {
        !matches!(self, Self::Unknown | Self::Other(_))
    }
}

impl From<u32> for HyperlinkType {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::Unknown,
            1 => Self::Email,
            2 => Self::Telephone,
            3 => Self::Url,
            4 => Self::Date,
            5 => Self::Address,
            6 => Self::DateTime,
            7 => Self::Formula,
            8 => Self::File,
            9 => Self::Custom,
            raw => Self::Other(raw),
        }
    }
}

fn payload_u32(payload: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        payload
            .get(offset..offset.checked_add(4)?)?
            .try_into()
            .ok()?,
    ))
}

/// Samsung rich-text span identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum RichTextSpanType {
    /// No style (`0`).
    None,
    /// Foreground color (`1`).
    ForegroundColor,
    /// Font size (`3`).
    FontSize,
    /// Font family name (`4`).
    FontName,
    /// Bold (`5`).
    Bold,
    /// Italic (`6`).
    Italic,
    /// Underline (`7`).
    Underline,
    /// Hyperlink (`9`).
    Hyperlink,
    /// Composition background color (`15`).
    ComposingBackgroundColor,
    /// Composition marker (`16`).
    Composing,
    /// Background/highlight color (`17`).
    BackgroundColor,
    /// Composition tag (`18`).
    ComposingTag,
    /// Timestamp (`19`).
    Timestamp,
    /// Strikethrough (`20`).
    Strikethrough,
    /// Suggestion (`21`).
    Suggestion,
    /// Spell-correction marker (`22`).
    SpellCorrection,
    /// Formula span (`23`).
    Formula,
    /// Identifier not known to this library version.
    Other(u32),
}

impl From<u32> for RichTextSpanType {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::None,
            1 => Self::ForegroundColor,
            3 => Self::FontSize,
            4 => Self::FontName,
            5 => Self::Bold,
            6 => Self::Italic,
            7 => Self::Underline,
            9 => Self::Hyperlink,
            15 => Self::ComposingBackgroundColor,
            16 => Self::Composing,
            17 => Self::BackgroundColor,
            18 => Self::ComposingTag,
            19 => Self::Timestamp,
            20 => Self::Strikethrough,
            21 => Self::Suggestion,
            22 => Self::SpellCorrection,
            23 => Self::Formula,
            raw => Self::Other(raw),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HyperlinkType, RichTextSpan, RichTextSpanType};

    #[test]
    fn color_span_argb_retains_alpha_and_rejects_truncated_payloads() {
        let mut span = RichTextSpan {
            kind: RichTextSpanType::BackgroundColor,
            start_utf16: 0,
            end_utf16: 1,
            interval_type: crate::SpanIntervalType::from(0),
            payload: Vec::new(),
        };
        for argb in [0x00345678_u32, 0x80345678, 0xff345678] {
            span.payload = argb.to_le_bytes().to_vec();
            assert_eq!(span.argb_value(), Some(argb));
            assert_eq!(
                span.color_value(),
                Some(super::Color {
                    r: 0x34,
                    g: 0x56,
                    b: 0x78
                })
            );
            span.payload.push(0xff);
            assert_eq!(span.argb_value(), Some(argb));
        }
        for length in 0..4 {
            span.payload = vec![0; length];
            assert_eq!(span.argb_value(), None);
            assert_eq!(span.color_value(), None);
        }
    }

    fn span_payload(kind: RichTextSpanType, payload: &[u8]) -> RichTextSpan {
        RichTextSpan {
            kind,
            start_utf16: 0,
            end_utf16: 1,
            interval_type: crate::SpanIntervalType::from(0),
            payload: payload.to_vec(),
        }
    }

    #[test]
    fn native_composition_color_and_suggestion_payloads_preserve_argb_and_utf16() {
        let background = span_payload(
            RichTextSpanType::ComposingBackgroundColor,
            &[0x21, 0x43, 0x65, 0x80, 0xef, 0xbe, 0xad, 0xde],
        );
        assert_eq!(background.composing_background_value(), Some(0x80654321));
        let suggestion = span_payload(
            RichTextSpanType::Suggestion,
            &[
                0, 32, 0, 0, 86, 52, 18, 128, 2, 0, 0, 0, 4, 0, 119, 0, 111, 0, 114, 0, 100, 0, 4,
                0, 87, 91, 83, 79, 52, 216, 30, 221,
            ],
        );
        assert_eq!(
            suggestion.suggestion_value(),
            Some(super::RichTextSuggestion {
                suggestion_type: 0x2000,
                underline_argb: 0x80123456,
                strings: vec!["word".into(), "字体𝄞".into()],
            })
        );
    }

    #[test]
    fn composition_requires_complete_modern_frames_and_matching_kinds() {
        for kind in [RichTextSpanType::Composing, RichTextSpanType::ComposingTag] {
            for length in 0..8 {
                assert_eq!(
                    span_payload(kind, &vec![0xff; length]).composition_value(),
                    None
                );
            }
            for value in [0, 1, 2, 0xff] {
                let mut payload = vec![0x7b; 12];
                payload[0] = value;
                assert_eq!(
                    span_payload(kind, &payload).composition_value(),
                    Some(value != 0)
                );
            }
        }
        for length in 0..8 {
            assert_eq!(
                span_payload(
                    RichTextSpanType::ComposingBackgroundColor,
                    &vec![0xff; length]
                )
                .composing_background_value(),
                None
            );
        }
        let unrelated = span_payload(RichTextSpanType::SpellCorrection, &[0; 16]);
        assert_eq!(unrelated.composition_value(), None);
        assert_eq!(unrelated.composing_background_value(), None);
        assert_eq!(unrelated.suggestion_value(), None);
    }

    #[test]
    fn suggestions_bound_declared_lists_and_reject_malformed_utf16() {
        let mut payload = vec![0; 12];
        for length in 0..12 {
            assert_eq!(
                span_payload(RichTextSpanType::Suggestion, &payload[..length]).suggestion_value(),
                None
            );
        }
        payload[8..12].copy_from_slice(&i32::MAX.to_le_bytes());
        assert_eq!(
            span_payload(RichTextSpanType::Suggestion, &payload).suggestion_value(),
            None
        );
        payload[8..12].copy_from_slice(&1_u32.to_le_bytes());
        payload.extend_from_slice(&u16::MAX.to_le_bytes());
        assert_eq!(
            span_payload(RichTextSpanType::Suggestion, &payload).suggestion_value(),
            None
        );
        payload[12..14].copy_from_slice(&1_u16.to_le_bytes());
        payload.extend_from_slice(&0xd800_u16.to_le_bytes());
        assert_eq!(
            span_payload(RichTextSpanType::Suggestion, &payload).suggestion_value(),
            None
        );
        for count in [i32::MIN, -1, 0] {
            payload[8..12].copy_from_slice(&count.to_le_bytes());
            assert_eq!(
                span_payload(RichTextSpanType::Suggestion, &payload)
                    .suggestion_value()
                    .unwrap()
                    .strings,
                Vec::<String>::new()
            );
        }
    }

    fn font_name_span(payload: &[u8]) -> RichTextSpan {
        RichTextSpan {
            kind: RichTextSpanType::FontName,
            start_utf16: 0,
            end_utf16: 1,
            interval_type: crate::SpanIntervalType::from(0),
            payload: payload.to_vec(),
        }
    }

    fn font_name_payload(encoded: &[u8]) -> Option<Vec<u8>> {
        let mut payload = vec![0; 8];
        payload.extend_from_slice(&u16::try_from(encoded.len() + 1).ok()?.to_le_bytes());
        payload.extend_from_slice(encoded);
        payload.push(0);
        Some(payload)
    }

    proptest::proptest! {
        #[test]
        fn font_names_decode_from_utf8_and_cesu8(name in "[^\u{0}]{0,24}") {
            for encoded in [name.as_bytes().to_vec(), cesu8::to_cesu8(&name).into_owned()] {
                let span = font_name_span(&font_name_payload(&encoded).unwrap());
                let decoded = span.decoded_font_name_value();
                proptest::prop_assert_eq!(decoded.as_deref(), Some(name.as_str()));
            }
        }

        #[test]
        fn font_name_decoding_accepts_any_payload(payload in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..40)) {
            let span = font_name_span(&payload);
            if let Some(name) = span.decoded_font_name_value() {
                proptest::prop_assert!(!name.contains('\0'));
            }
        }
    }

    #[test]
    fn font_names_use_native_byte_count_and_preserve_names_and_payloads() {
        let regular = font_name_span(&[
            0xde, 0xad, 0xbe, 0xef, 0x12, 0x34, 0x56, 0x78, 7, 0, b'R', b'o', b'b', b'o', b't',
            b'o', 0,
        ]);
        assert_eq!(regular.font_name_value(), Some("Roboto"));
        assert!(matches!(
            regular.decoded_font_name_value(),
            Some(std::borrow::Cow::Borrowed("Roboto"))
        ));

        let quoted_unicode = font_name_span(&[
            0xde, 0xad, 0xbe, 0xef, 0x12, 0x34, 0x56, 0x78, 8, 0, b' ', b'"', 0xe7, 0xad, 0x86,
            b'"', b' ', 0,
        ]);
        let original = quoted_unicode.payload.clone();
        assert_eq!(quoted_unicode.font_name_value(), Some(" \"筆\" "));
        assert_eq!(quoted_unicode.payload, original);
        let name = quoted_unicode.font_name_value().unwrap();
        assert_eq!(name.as_ptr(), quoted_unicode.payload[10..].as_ptr());

        let empty = font_name_span(&[0xde, 0xad, 0xbe, 0xef, 0x12, 0x34, 0x56, 0x78, 1, 0, 0]);
        assert_eq!(empty.font_name_value(), Some(""));
        assert_eq!(empty.decoded_font_name_value().as_deref(), Some(""));
    }

    #[test]
    fn font_names_decode_native_cesu8_surrogate_pairs_without_losing_payloads() {
        let span = font_name_span(&[
            0, 0, 0, 0, 0, 0, 0, 0, 13, 0, 0xe5, 0xad, 0x97, 0xe4, 0xbd, 0x93, 0xed, 0xa0, 0xb4,
            0xed, 0xb4, 0x9e, 0,
        ]);
        let original = span.payload.clone();
        assert_eq!(span.font_name_value(), None);
        assert!(
            matches!(span.decoded_font_name_value(), Some(std::borrow::Cow::Owned(ref name)) if name == "字体𝄞")
        );
        assert_eq!(span.payload, original);

        let mut utf8 = vec![0; 8];
        utf8.extend_from_slice(&11_u16.to_le_bytes());
        utf8.extend_from_slice("字体𝄞".as_bytes());
        utf8.push(0);
        let span = font_name_span(&utf8);
        assert!(matches!(
            span.decoded_font_name_value(),
            Some(std::borrow::Cow::Borrowed("字体𝄞"))
        ));
    }

    #[test]
    fn font_names_reject_truncated_and_malformed_native_payloads() {
        let valid = [
            0xde, 0xad, 0xbe, 0xef, 0x12, 0x34, 0x56, 0x78, 7, 0, b'R', b'o', b'b', b'o', b't',
            b'o', 0,
        ];
        for end in 0..valid.len() {
            assert_eq!(font_name_span(&valid[..end]).font_name_value(), None);
            assert_eq!(
                font_name_span(&valid[..end]).decoded_font_name_value(),
                None
            );
        }
        let mut wrong_kind = font_name_span(&valid);
        wrong_kind.kind = RichTextSpanType::ForegroundColor;
        assert_eq!(wrong_kind.font_name_value(), None);
        assert_eq!(wrong_kind.decoded_font_name_value(), None);

        let malformed: &[&[u8]] = &[
            &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
            &[0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0],
            &[0, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0xff, 0],
            &[0, 0, 0, 0, 0, 0, 0, 0, 2, 0, b'A', b'B'],
            &[0, 0, 0, 0, 0, 0, 0, 0, 3, 0, b'A', 0, 0],
            &[0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0xe7, 0xad, 0],
            &[0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0xed, 0xa0, 0xb4, 0],
            &[0, 0, 0, 0, 0, 0, 0, 0, 4, 0, 0xed, 0xb4, 0x9e, 0],
            &[
                0, 0, 0, 0, 0, 0, 0, 0, 6, 0, 0xed, 0xa0, 0xb4, 0xed, 0xb4, 0,
            ],
            &[0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 0xc0, 0x80, 0],
        ];
        for payload in malformed {
            assert_eq!(font_name_span(payload).font_name_value(), None);
            assert_eq!(font_name_span(payload).decoded_font_name_value(), None);
        }
    }

    #[test]
    fn font_names_match_native_binary_writer_outputs() {
        for (expected, payload) in [
            ("", &[0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0][..]),
            (
                "Roboto",
                &[0, 0, 0, 0, 0, 0, 0, 0, 7, 0, 82, 111, 98, 111, 116, 111, 0][..],
            ),
            (
                "字体𝄞",
                &[
                    0, 0, 0, 0, 0, 0, 0, 0, 13, 0, 229, 173, 151, 228, 189, 147, 237, 160, 180,
                    237, 180, 158, 0,
                ][..],
            ),
            ("Ro", &[0, 0, 0, 0, 0, 0, 0, 0, 3, 0, 82, 111, 0][..]),
        ] {
            assert_eq!(
                font_name_span(payload).decoded_font_name_value().as_deref(),
                Some(expected)
            );
            for end in 0..payload.len() {
                assert_eq!(
                    font_name_span(&payload[..end]).decoded_font_name_value(),
                    None
                );
            }
        }
    }

    #[test]
    fn decodes_apk_hyperlink_payload() {
        let target = "https://example.com/markdown-test";
        let mut payload = Vec::new();
        payload.extend_from_slice(&3_u32.to_le_bytes());
        payload.extend_from_slice(&0_u32.to_le_bytes());
        payload.extend_from_slice(&(target.encode_utf16().count() as u32).to_le_bytes());
        payload.extend(target.encode_utf16().flat_map(|unit| unit.to_le_bytes()));
        let span = RichTextSpan {
            kind: RichTextSpanType::Hyperlink,
            start_utf16: 0,
            end_utf16: 12,
            interval_type: crate::SpanIntervalType::from(0),
            payload,
        };

        let hyperlink = span.hyperlink_value().unwrap();
        assert_eq!(hyperlink.kind, HyperlinkType::Url);
        assert_eq!(hyperlink.date_time_type, 0);
        assert_eq!(hyperlink.custom_data.as_deref(), Some(target));
    }

    #[test]
    fn hyperlink_targets_preserve_empty_unicode_and_declared_bounds() {
        let span = |units: &[u16], declared_length: u32, trailing: &[u8]| {
            let mut payload = 3_u32.to_le_bytes().to_vec();
            payload.extend(7_u32.to_le_bytes());
            payload.extend(declared_length.to_le_bytes());
            payload.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
            payload.extend(trailing);
            RichTextSpan {
                kind: RichTextSpanType::Hyperlink,
                start_utf16: 0,
                end_utf16: 1,
                interval_type: crate::SpanIntervalType::from(0),
                payload,
            }
        };
        let empty = span(&[], 0, &[0, 0xd8]).hyperlink_value().unwrap();
        assert_eq!(empty.custom_data, None);
        assert_eq!(empty.date_time_type, 7);
        let target = "A😀答\0";
        let units: Vec<_> = target.encode_utf16().collect();
        let decoded = span(&units, units.len() as u32, &[0, 0xd8])
            .hyperlink_value()
            .unwrap();
        assert_eq!(decoded.kind, HyperlinkType::Url);
        assert_eq!(decoded.custom_data.as_deref(), Some(target));
        assert_eq!(decoded.date_time_type, 7);
        for units in [&[0xd800][..], &[0xdc00], &[0xd800, 0x0041]] {
            assert!(
                span(units, units.len() as u32, &[])
                    .hyperlink_value()
                    .is_none()
            );
        }
        assert!(span(&[0x0041], 2, &[]).hyperlink_value().is_none());
        assert!(span(&[], u32::MAX, &[]).hyperlink_value().is_none());
    }
}

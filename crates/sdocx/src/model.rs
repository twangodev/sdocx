mod document;
mod page;
mod stroke;

pub use document::{
    BodyFontSizeAdjustment, Document, DocumentMetadata, DocumentOrientation, FormatVersion,
    MediaAsset, PageMode,
};
pub use page::{
    ObjectType, Page, PageBackground, PageElement, PageTemplate, PageTemplateSource,
    PdfPaperRecord, PdfPaperRectangle, PlacedImage,
};
pub use stroke::{BoundingBox, Color, Point, Stroke};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum TextAreaType {
    Margin,
    Free,
    Path,
    Other(u8),
}

impl From<u8> for TextAreaType {
    fn from(raw: u8) -> Self {
        match raw {
            0 => Self::Margin,
            1 => Self::Free,
            2 => Self::Path,
            raw => Self::Other(raw),
        }
    }
}

impl TextAreaType {
    pub const fn raw(self) -> u8 {
        match self {
            Self::Margin => 0,
            Self::Free => 1,
            Self::Path => 2,
            Self::Other(raw) => raw,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextBox {
    pub text_area_type: Option<TextAreaType>,
    /// Placement box in page coordinates.
    pub bbox: BoundingBox,
    /// Clockwise rotation in degrees, if present.
    pub rotation_degrees: Option<f64>,
    /// Full text content.
    pub text: String,
    /// Whole-text foreground color; partial colors remain in `spans`.
    pub color: Option<Color>,
    /// Whole-text highlight/fill color; partial highlights remain in `spans`.
    pub highlight_color: Option<Color>,
    /// Whole-text underline default, overridden by range-specific `spans`.
    pub underline: bool,
    /// Whole-text font size in Samsung Notes logical units, when present.
    pub font_size: Option<f32>,
    /// Style runs using character indexes into `text`.
    pub runs: Vec<RichTextRun>,
    /// Original Samsung style span records.
    pub spans: Vec<RichTextSpan>,
    /// Original Samsung paragraph records.
    pub paragraphs: Vec<RichTextParagraph>,
    /// Embedded objects anchored to U+FFFC replacement characters.
    pub object_spans: Vec<RichTextObjectSpan>,
    /// Per-page UTF-16 text ranges stored by Samsung Notes.
    pub text_sections: Vec<RichTextSection>,
    /// Text margins in left, top, right, bottom order.
    pub margins: Option<[f32; 4]>,
    /// Raw vertical text gravity: 0 top, 1 center, 2 bottom.
    pub gravity: Option<u8>,
}

impl RichTextBox {
    pub(crate) fn paragraph_attributes(
        &self,
        ordinal: u32,
    ) -> impl DoubleEndedIterator<Item = &RichTextParagraph> {
        self.paragraphs.iter().filter(move |attribute| {
            (attribute.start_paragraph..attribute.end_paragraph).contains(&ordinal)
        })
    }

    pub(crate) fn has_supported_bullet(&self, ordinal: u32) -> bool {
        self.paragraph_attributes(ordinal)
            .rfind(|attribute| attribute.kind == RichTextParagraphType::Bullet)
            .and_then(RichTextParagraph::bullet)
            .is_some_and(|bullet| !matches!(bullet.kind, BulletType::None | BulletType::Other(_)))
    }
}

/// An object embedded into flowing text at a UTF-16 text index.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextObjectSpan {
    /// Object kind encoded before the object binary.
    pub object_type: ObjectType,
    /// Object's WDoc binary record, retained for type-specific decoding.
    pub object_data: Vec<u8>,
    /// Parsed contents for supported embedded text-object kinds.
    pub content: Option<RichTextObjectContent>,
    /// UTF-16 index of the U+FFFC replacement character.
    pub text_index_utf16: i32,
    /// Inline/block placement behavior.
    pub layout_option: ObjectSpanLayoutOption,
    /// Cross-page placement behavior.
    pub layout_constraint: ObjectSpanLayoutConstraint,
}

impl RichTextObjectSpan {
    /// Decode the common metadata from the retained WDoc object record.
    pub fn object_metadata(&self) -> crate::Result<Option<crate::ObjectMetadata>> {
        if self.object_data.is_empty() {
            return Ok(None);
        }
        let mut reader = crate::binary::Reader::new(&self.object_data, "rich-text object metadata");
        crate::ObjectMetadata::read(&mut reader).map(Some)
    }
}

/// Parsed contents of an object embedded into flowing text.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum RichTextObjectContent {
    Image(Box<PlacedImage>),
    /// A Samsung Notes table.
    Table(Box<RichTextTable>),
    /// A Samsung Notes fenced code block.
    CodeBlock(Box<RichTextCodeBlock>),
}

/// A table embedded in flowing note text.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextTable {
    pub style: crate::TableStyle,
    /// Object placement box stored by the S Pen model.
    pub bbox: BoundingBox,
    /// Clockwise object rotation in degrees, if present.
    pub rotation_degrees: Option<f64>,
    /// Width of each table column in Samsung Notes coordinates.
    pub column_widths: Vec<f32>,
    /// Rows in stored order.
    pub rows: Vec<RichTextTableRow>,
}

/// One row in an embedded table.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextTableRow {
    pub max_height: Option<f32>,
    pub min_height: Option<f32>,
    pub metadata: crate::TableRecordMetadata,
    /// Stored row index.
    pub index: u32,
    /// Row height in Samsung Notes coordinates.
    pub height: f32,
    /// Cells in stored order.
    pub cells: Vec<RichTextTableCell>,
}

/// One cell in an embedded table.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextTableCell {
    pub border: Option<crate::TableBorder>,
    pub metadata: crate::TableRecordMetadata,
    /// Stored zero-based column index.
    pub column_index: u32,
    /// Number of rows covered by the cell.
    pub row_span: u32,
    /// Number of columns covered by the cell.
    pub column_span: u32,
    /// Raw Samsung cell background color value.
    pub background_color: u32,
    /// Whether the background color is owned by this cell rather than inherited.
    pub has_own_background_color: bool,
    /// Cell placement box stored by the table model.
    pub bbox: BoundingBox,
    /// Whether the cell contents can be edited.
    pub editable: bool,
    /// Rich-text contents of the cell.
    pub content: RichTextBox,
}

/// A fenced code block embedded in flowing note text.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextCodeBlock {
    /// Object placement box stored by the S Pen model.
    pub bbox: BoundingBox,
    /// Clockwise object rotation in degrees, if present.
    pub rotation_degrees: Option<f64>,
    /// Code-block title or language label.
    pub title: Option<RichTextBox>,
    /// Code-block source text.
    pub body: Option<RichTextBox>,
}

/// Placement option for an object embedded into text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ObjectSpanLayoutOption {
    Block,
    Inline,
    BlockWithSmallMargin,
    BlockWithMediumMargin,
    Other(u32),
}

impl From<u32> for ObjectSpanLayoutOption {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::Block,
            1 => Self::Inline,
            2 => Self::BlockWithSmallMargin,
            3 => Self::BlockWithMediumMargin,
            raw => Self::Other(raw),
        }
    }
}

/// Cross-page constraint for an object embedded into text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ObjectSpanLayoutConstraint {
    Normal,
    OverPagesOverlapPadding,
    OverPages,
    Other(u32),
}

#[cfg(feature = "render")]
impl ObjectSpanLayoutConstraint {
    pub(crate) const fn allows_page_spanning(self) -> bool {
        matches!(self, Self::OverPages | Self::OverPagesOverlapPadding)
    }
}

impl From<u32> for ObjectSpanLayoutConstraint {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::Normal,
            1 => Self::OverPagesOverlapPadding,
            2 => Self::OverPages,
            raw => Self::Other(raw),
        }
    }
}

/// A page's slice of a document-level flowing text object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextSection {
    /// Start offset in UTF-16 code units, or `-1` for an empty section.
    pub start_utf16: i32,
    /// Number of UTF-16 code units in the section.
    pub length_utf16: i32,
}

/// A rich text style run.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextRun {
    /// Start character index, inclusive.
    pub start: usize,
    /// End character index, exclusive.
    pub end: usize,
    /// Whether the run is bold.
    pub bold: bool,
    /// Whether the run is italic.
    pub italic: bool,
}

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
        let mut reader = crate::binary::Reader::new(&self.payload, "suggestion span");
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
                crate::binary::Reader::new(bytes, "hyperlink span").read_utf16_units(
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

/// A paragraph attribute record from Samsung's rich-text model.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct RichTextParagraph {
    /// Paragraph attribute kind.
    pub kind: RichTextParagraphType,
    /// Start paragraph ordinal, inclusive.
    pub start_paragraph: u32,
    /// End paragraph ordinal, exclusive.
    pub end_paragraph: u32,
    /// Type-specific payload retained for forward compatibility.
    pub payload: Vec<u8>,
}

impl RichTextParagraph {
    /// Decode an alignment paragraph's value.
    pub fn alignment(&self) -> Option<ParagraphAlignment> {
        if self.kind != RichTextParagraphType::Alignment {
            return None;
        }
        Some(ParagraphAlignment::from(self.payload_u32(0)?))
    }

    /// Decode an indentation paragraph's level and writing direction.
    pub fn indent(&self) -> Option<ParagraphIndent> {
        if self.kind != RichTextParagraphType::IndentLevel {
            return None;
        }
        Some(ParagraphIndent {
            level: self.payload_u32(0)?,
            direction: ParagraphDirection::from(self.payload_u32(4)?),
        })
    }

    /// Decode a line-spacing paragraph's unit and value.
    pub fn line_spacing(&self) -> Option<ParagraphLineSpacing> {
        if self.kind != RichTextParagraphType::LineSpacing {
            return None;
        }
        Some(ParagraphLineSpacing {
            kind: LineSpacingType::from(self.payload_u32(0)?),
            value: self.payload_f32(4)?,
        })
    }

    /// Decode a bullet, numbered-list, or checkbox paragraph.
    pub fn bullet(&self) -> Option<ParagraphBullet> {
        if self.kind != RichTextParagraphType::Bullet {
            return None;
        }
        Some(ParagraphBullet {
            kind: BulletType::from(self.payload_u32(0)?),
            number: self.payload_u32(4)?,
            checked: self.payload_u32(8)? != 0,
            initial_number: self.payload_u32(12)?,
        })
    }

    /// Decode spacing before or after a paragraph, in logical pixels.
    pub fn spacing(&self) -> Option<f32> {
        matches!(
            self.kind,
            RichTextParagraphType::SpacingBefore | RichTextParagraphType::SpacingAfter
        )
        .then(|| self.payload_f32(0))?
    }

    /// Decode a predefined heading/body style and the style for the next paragraph.
    pub fn predefined_style(&self) -> Option<ParagraphPredefinedStyle> {
        if self.kind != RichTextParagraphType::PredefinedStyle {
            return None;
        }
        Some(ParagraphPredefinedStyle {
            style: PredefinedTextStyle::from(self.payload_u32(0)?),
            following_style: PredefinedTextStyle::from(self.payload_u32(4)?),
        })
    }

    /// Decode whether Samsung's Markdown parser has processed this paragraph.
    pub fn is_parsed(&self) -> Option<bool> {
        (self.kind == RichTextParagraphType::ParsingState)
            .then(|| self.payload_u32(0).map(|value| value != 0))?
    }

    fn payload_u32(&self, offset: usize) -> Option<u32> {
        let bytes = self.payload.get(offset..offset.checked_add(4)?)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    }

    fn payload_f32(&self, offset: usize) -> Option<f32> {
        let bytes = self.payload.get(offset..offset.checked_add(4)?)?;
        Some(f32::from_le_bytes(bytes.try_into().ok()?))
    }
}

/// Samsung paragraph attribute identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum RichTextParagraphType {
    /// No paragraph attribute (`0`).
    None,
    /// Legacy paragraph attribute (`1`).
    Legacy,
    /// Indentation level (`2`).
    IndentLevel,
    /// Text alignment (`3`).
    Alignment,
    /// Line spacing (`4`).
    LineSpacing,
    /// Bullet, numbered-list, or checkbox state (`5`).
    Bullet,
    /// Markdown/parsing state (`6`).
    ParsingState,
    /// Spacing before the paragraph (`8`).
    SpacingBefore,
    /// Spacing after the paragraph (`9`).
    SpacingAfter,
    /// Predefined heading/body style (`10`).
    PredefinedStyle,
    /// Identifier not known to this library version.
    Other(u32),
}

impl From<u32> for RichTextParagraphType {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::None,
            1 => Self::Legacy,
            2 => Self::IndentLevel,
            3 => Self::Alignment,
            4 => Self::LineSpacing,
            5 => Self::Bullet,
            6 => Self::ParsingState,
            8 => Self::SpacingBefore,
            9 => Self::SpacingAfter,
            10 => Self::PredefinedStyle,
            raw => Self::Other(raw),
        }
    }
}

/// Horizontal paragraph alignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ParagraphAlignment {
    Left,
    Right,
    Center,
    Both,
    Other(u32),
}

impl From<u32> for ParagraphAlignment {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::Left,
            1 => Self::Right,
            2 => Self::Center,
            3 => Self::Both,
            raw => Self::Other(raw),
        }
    }
}

/// Writing direction attached to an indentation paragraph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ParagraphDirection {
    None,
    LeftToRight,
    RightToLeft,
    Other(u32),
}

impl From<u32> for ParagraphDirection {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::None,
            1 => Self::LeftToRight,
            2 => Self::RightToLeft,
            raw => Self::Other(raw),
        }
    }
}

/// Decoded indentation paragraph value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParagraphIndent {
    /// Zero-based nesting level.
    pub level: u32,
    /// Writing direction for the paragraph.
    pub direction: ParagraphDirection,
}

/// Unit used by Samsung's line-spacing paragraph value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum LineSpacingType {
    Pixels,
    Percent,
    Other(u32),
}

impl From<u32> for LineSpacingType {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::Pixels,
            1 => Self::Percent,
            raw => Self::Other(raw),
        }
    }
}

/// Decoded line-spacing paragraph value.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParagraphLineSpacing {
    /// Whether `value` is expressed in pixels or as a multiplier.
    pub kind: LineSpacingType,
    /// Pixel distance or proportional multiplier.
    pub value: f32,
}

/// Samsung Notes list marker type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum BulletType {
    None,
    Arrow,
    Checker,
    Diamond,
    Digit,
    CircledDigit,
    Alphabet,
    RomanNumeral,
    SolidCircle,
    WhiteCircle,
    UppercaseAlphabet,
    BlackSquare,
    WhiteSquare,
    Other(u32),
}

impl From<u32> for BulletType {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::None,
            1 => Self::Arrow,
            2 => Self::Checker,
            3 => Self::Diamond,
            4 => Self::Digit,
            5 => Self::CircledDigit,
            6 => Self::Alphabet,
            7 => Self::RomanNumeral,
            8 => Self::SolidCircle,
            9 => Self::WhiteCircle,
            10 => Self::UppercaseAlphabet,
            11 => Self::BlackSquare,
            12 => Self::WhiteSquare,
            raw => Self::Other(raw),
        }
    }
}

/// Decoded bullet, numbered-list, or checkbox paragraph value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParagraphBullet {
    /// List marker kind.
    pub kind: BulletType,
    /// Current sequence number for numbered markers.
    pub number: u32,
    /// Checkbox state when the marker is a task item.
    pub checked: bool,
    /// Initial sequence number for numbered markers.
    pub initial_number: u32,
}

/// Samsung Notes predefined heading/body style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum PredefinedTextStyle {
    Heading1,
    Heading2,
    Heading3,
    Body1,
    Other(u32),
}

impl From<u32> for PredefinedTextStyle {
    fn from(raw: u32) -> Self {
        match raw {
            0 => Self::Heading1,
            1 => Self::Heading2,
            2 => Self::Heading3,
            3 => Self::Body1,
            raw => Self::Other(raw),
        }
    }
}

/// Decoded predefined style and the style Samsung applies after Enter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParagraphPredefinedStyle {
    /// Style applied to this paragraph.
    pub style: PredefinedTextStyle,
    /// Style Samsung applies to the next paragraph after Enter.
    pub following_style: PredefinedTextStyle,
}

#[cfg(test)]
mod tests {
    use super::*;
    fn paragraph(kind: RichTextParagraphType, values: &[u32]) -> RichTextParagraph {
        RichTextParagraph {
            kind,
            start_paragraph: 0,
            end_paragraph: 1,
            payload: values
                .iter()
                .flat_map(|value| value.to_le_bytes())
                .collect(),
        }
    }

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

    #[test]
    fn decodes_apk_paragraph_payloads() {
        assert_eq!(
            paragraph(RichTextParagraphType::Alignment, &[2]).alignment(),
            Some(ParagraphAlignment::Center)
        );

        let indent = paragraph(RichTextParagraphType::IndentLevel, &[3, 2])
            .indent()
            .unwrap();
        assert_eq!(indent.level, 3);
        assert_eq!(indent.direction, ParagraphDirection::RightToLeft);

        let line_spacing = paragraph(RichTextParagraphType::LineSpacing, &[1, 1.6_f32.to_bits()])
            .line_spacing()
            .unwrap();
        assert_eq!(line_spacing.kind, LineSpacingType::Percent);
        assert_eq!(line_spacing.value, 1.6);

        let bullet = paragraph(RichTextParagraphType::Bullet, &[4, 2, 1, 1])
            .bullet()
            .unwrap();
        assert_eq!(bullet.kind, BulletType::Digit);
        assert_eq!(bullet.number, 2);
        assert!(bullet.checked);
        assert_eq!(bullet.initial_number, 1);

        assert_eq!(
            paragraph(RichTextParagraphType::SpacingBefore, &[20.0_f32.to_bits()]).spacing(),
            Some(20.0)
        );

        let style = paragraph(RichTextParagraphType::PredefinedStyle, &[0, 3])
            .predefined_style()
            .unwrap();
        assert_eq!(style.style, PredefinedTextStyle::Heading1);
        assert_eq!(style.following_style, PredefinedTextStyle::Body1);

        assert_eq!(
            paragraph(RichTextParagraphType::ParsingState, &[1]).is_parsed(),
            Some(true)
        );
    }
}

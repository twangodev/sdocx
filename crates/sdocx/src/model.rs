#[cfg(feature = "render")]
pub(crate) mod composition;
mod document;
mod page;
pub(crate) mod page_background;
mod page_objects;
mod paragraph;
mod spans;
mod stroke;
mod text;
pub(crate) mod text_index;

pub use document::{
    BodyFontSizeAdjustment, Document, DocumentMetadata, DocumentOrientation, FormatVersion,
    MediaAsset, PageMode,
};
pub use page::{
    ObjectType, Page, PageBackground, PageElement, PageTemplate, PageTemplateSource,
    PdfPaperRecord, PdfPaperRectangle, PlacedImage,
};
#[cfg(feature = "render")]
pub(crate) use page_objects::ObjectPlacement;
pub use page_objects::{PageObject, PageObjectContent};
pub use paragraph::{
    BulletType, LineSpacingType, ParagraphAlignment, ParagraphBullet, ParagraphDirection,
    ParagraphIndent, ParagraphLineSpacing, ParagraphPredefinedStyle, PredefinedTextStyle,
    RichTextParagraph, RichTextParagraphType,
};
pub use spans::{
    HyperlinkType, RichTextHyperlink, RichTextSpan, RichTextSpanType, RichTextSuggestion,
    SpanIntervalType,
};
pub use stroke::{BoundingBox, Color, Point, Stroke};
pub use text::{
    ObjectSpanLayoutConstraint, ObjectSpanLayoutOption, RichTextBox, RichTextCodeBlock,
    RichTextObjectContent, RichTextObjectSpan, RichTextRun, RichTextSection, RichTextTable,
    RichTextTableCell, RichTextTableRow, TextAreaType,
};

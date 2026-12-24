//! Binary records and their conversion into the document model.

mod binary;
mod formula;
mod frame;
mod image;
mod layer;
mod math;
mod note;
mod note_metadata;
mod object;
mod object_flexible;
mod page;
pub(crate) mod shape;
mod shape_paint_source;
mod storage;
mod stroke;
mod stroke_metadata;
mod table;

pub(crate) use binary::Reader;
pub(crate) use formula::FormulaResources;
#[cfg(feature = "pdf")]
pub(crate) use formula::bounds::stroke_drawn_rect;
pub(crate) use image::decode_text_images;
pub(crate) use page::parse_page;
#[cfg(all(test, feature = "render"))]
pub(crate) use stroke::decode_stroke;

pub use formula::{
    FormulaLabel, FormulaLabelGraph, FormulaLabelRelation, FormulaLabelRelationKind,
    FormulaMetadata, FormulaStroke,
};
pub use layer::LayerMetadata;
pub use math::{MathAngleType, MathMargins, MathMetadata, PlotGraph, PlotMetadata};
pub use note::{StoredNote, StoredNoteHeader, parse_note_bytes, parse_note_bytes_with_limits};
pub use note_metadata::{
    NoteApplicationVersion, NoteAttachment, NoteAuthor, NoteLocation, NoteMetadata, NotePageEdit,
    NotePenExtension, NotePenSettings, NoteStringId, NoteStringTable, NoteVoice, NoteVoiceEvent,
};
pub use object::{ObjectMetadata, ObjectResizeMode};
pub use object_flexible::{
    ObjectBundle, ObjectBundleEntry, ObjectBundleValue, ObjectFlexibleMetadata, ObjectLayoutType,
    ObjectPageSize, ObjectRenderLayer, ObjectSize, ObjectSpanSnapshot,
};
pub use shape::{
    LineLegacyPenSource, NativeLine, NativeShape, ShapeBaseSource, ShapePaint, ShapeStyle,
};
pub use shape_paint_source::{
    ColorPaintSource, GradientStopSource, ImagePaintSource, NinePatchSource, PaintFloat32,
    PatternPaintSource, ShapePaintSource,
};
pub use storage::{
    PageManifest, PageManifestEntry, ParsedDocument, StoredArchivePage, StoredLayer, StoredObject,
    StoredPage, StoredPageHeader, StoredPageLayers, parse_page_manifest_bytes,
    parse_page_manifest_bytes_with_limits, parse_stored_page_bytes,
    parse_stored_page_bytes_with_limits,
};
pub use stroke_metadata::{
    StrokeMetadata, StrokeProperties, StrokeRendering, StrokeResources, StrokeStyle,
};
pub use table::{TableAutoFit, TableBorder, TableEdgeStyle, TableRecordMetadata, TableStyle};

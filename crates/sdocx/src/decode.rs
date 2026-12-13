//! Binary records and their conversion into the document model.

pub(crate) mod binary;
pub(crate) mod formula;
pub(crate) mod frame;
pub(crate) mod layer;
pub(crate) mod math;
pub(crate) mod note;
pub(crate) mod note_metadata;
pub(crate) mod object;
pub(crate) mod object_flexible;
pub(crate) mod shape;
pub(crate) mod shape_paint_source;
pub(crate) mod storage;
pub(crate) mod stroke;
pub(crate) mod stroke_metadata;
pub(crate) mod table;

pub(crate) use binary::Reader;
pub(crate) use stroke::{decode_stroke, decode_stroke_after_base};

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

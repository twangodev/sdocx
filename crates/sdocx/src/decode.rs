//! Binary records and their conversion into the document model.

pub(crate) mod binary;
pub(crate) mod frame;
pub(crate) mod object;
pub(crate) mod object_flexible;
pub(crate) mod stroke;
pub(crate) mod stroke_metadata;

pub(crate) use binary::Reader;
pub(crate) use stroke::{decode_stroke, decode_stroke_after_base, validate_stroke_after_base};

pub use object::{ObjectMetadata, ObjectResizeMode};
pub use object_flexible::{
    ObjectBundle, ObjectBundleEntry, ObjectBundleValue, ObjectFlexibleMetadata, ObjectLayoutType,
    ObjectPageSize, ObjectRenderLayer, ObjectSize, ObjectSpanSnapshot,
};
pub use stroke_metadata::{
    StrokeMetadata, StrokeProperties, StrokeRendering, StrokeResources, StrokeStyle,
};

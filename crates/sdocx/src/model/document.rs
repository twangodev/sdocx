use super::{Color, Page, RichTextBox};

/// A parsed `.sdocx` document containing pages and metadata.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Document {
    /// The pages in the document.
    pub pages: Vec<Page>,
    /// Document-level metadata.
    pub metadata: DocumentMetadata,
}

/// Document-level metadata extracted from the `.sdocx` archive.
#[derive(Debug, Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DocumentMetadata {
    /// Samsung Notes binary format version recorded by the archive.
    pub format_version: Option<FormatVersion>,
    /// Creation timestamp in milliseconds since the Unix epoch.
    pub created_ms: Option<i64>,
    /// Last modification timestamp in milliseconds since the Unix epoch.
    pub modified_ms: Option<i64>,
    /// Background color of the document.
    pub background_color: Option<Color>,
    /// Whether Samsung Notes dark-mode compatibility is enabled.
    pub dark_mode_compatibility: Option<bool>,
    /// Default page dimensions as `(width, height)` in pixels.
    pub page_dimensions: Option<(u32, u32)>,
    /// Native default page size stored after the note body (not the flow canvas).
    #[cfg_attr(feature = "serde", serde(default))]
    pub default_page_dimensions: Option<(u32, u32)>,
    /// Raw native page mode: 0 is a page list, 1 is a continuous canvas.
    #[cfg_attr(feature = "serde", serde(default))]
    pub page_mode: Option<u16>,
    /// Raw document orientation: 0 portrait, 1 landscape.
    #[cfg_attr(feature = "serde", serde(default))]
    pub orientation: Option<i32>,
    /// Native body font-size adjustment; `i32::MIN` requests the device default.
    #[cfg_attr(feature = "serde", serde(default))]
    pub body_font_size_delta: Option<i32>,
    /// Dimensions of the document-level flowing text canvas.
    pub flow_dimensions: Option<(u32, u32)>,
    /// Horizontal and vertical padding used by the flowing text canvas.
    pub flow_page_padding: Option<(u32, u32)>,
    /// Ordered list of page UUIDs.
    pub page_ids: Vec<String>,
    /// Embedded raster image assets from the archive.
    pub media_assets: Vec<MediaAsset>,
    /// Authoritative media bindings, including entries whose files are missing or unsupported.
    #[cfg_attr(feature = "serde", serde(default))]
    pub media_manifest: Option<crate::MediaManifest>,
    /// Retained `media/` source files; opaque resources are not image render inputs.
    #[cfg_attr(feature = "serde", serde(default))]
    pub archive_resources: Vec<crate::ArchiveResource>,
    /// Top-level typed note text from `note.note`, if present.
    pub note_text: Option<RichTextBox>,
    /// Top-level note title from `note.note`, if present.
    pub note_title: Option<RichTextBox>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageMode {
    PageList,
    ContinuousCanvas,
    Unknown(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocumentOrientation {
    Portrait,
    Landscape,
    Unknown(i32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyFontSizeAdjustment {
    DeviceDefault,
    Delta(i32),
}

impl DocumentMetadata {
    pub fn page_mode(&self) -> Option<PageMode> {
        self.page_mode.map(|raw| match raw {
            0 => PageMode::PageList,
            1 => PageMode::ContinuousCanvas,
            other => PageMode::Unknown(other),
        })
    }

    pub fn orientation(&self) -> Option<DocumentOrientation> {
        self.orientation.map(|raw| match raw {
            0 => DocumentOrientation::Portrait,
            1 => DocumentOrientation::Landscape,
            other => DocumentOrientation::Unknown(other),
        })
    }

    pub fn body_font_size_adjustment(&self) -> Option<BodyFontSizeAdjustment> {
        self.body_font_size_delta.map(|raw| match raw {
            i32::MIN => BodyFontSizeAdjustment::DeviceDefault,
            delta => BodyFontSizeAdjustment::Delta(delta),
        })
    }

    pub(crate) fn density_axis(&self) -> Option<i32> {
        let (width, height) = self.default_page_dimensions?;
        let axis = match self.orientation() {
            None | Some(DocumentOrientation::Portrait) => width,
            Some(DocumentOrientation::Landscape | DocumentOrientation::Unknown(_)) => height,
        };
        i32::try_from(axis).ok().filter(|&axis| axis > 0)
    }

    /// Scale logical text units from the oriented native default page size.
    pub fn document_density(&self) -> f32 {
        self.density_axis().map_or(1.0, |axis| axis as f32 / 360.0)
    }
}

/// Samsung Notes binary format version.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FormatVersion(pub u16);

impl FormatVersion {
    /// Earliest version recognized by the current S Pen SDK.
    pub const INITIAL: Self = Self(2034);
    /// Minimum version accepted by current Samsung Notes builds.
    pub const MINIMUM_SUPPORTED: Self = Self(4000);
    /// Version that introduced math objects.
    pub const MATH_OBJECTS: Self = Self(5200);
    /// Version that introduced table and code-block objects.
    pub const TABLE_AND_CODE_BLOCK_OBJECTS: Self = Self(5400);
    /// Current format version exposed by the analyzed SDK.
    pub const CURRENT: Self = Self(5500);

    /// Return the raw numeric format version.
    pub const fn raw(self) -> u16 {
        self.0
    }

    /// Whether this version can contain math objects.
    pub const fn supports_math_objects(self) -> bool {
        self.0 >= Self::MATH_OBJECTS.0
    }

    /// Whether this version can contain table and code-block objects.
    pub const fn supports_table_and_code_block_objects(self) -> bool {
        self.0 >= Self::TABLE_AND_CODE_BLOCK_OBJECTS.0
    }
}

/// An embedded media asset.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct MediaAsset {
    /// Archive path.
    pub name: String,
    /// Numeric archive resource ID from the filename prefix, when present.
    pub archive_id: Option<u32>,
    /// MIME type, when recognized.
    pub mime_type: String,
    /// Raw media bytes.
    pub data: Vec<u8>,
}

#[cfg(test)]
mod tests {
    use super::{BodyFontSizeAdjustment, DocumentMetadata, DocumentOrientation, PageMode};

    #[test]
    fn metadata_semantic_views_preserve_absence_unknowns_and_font_sentinel() {
        let mut metadata = DocumentMetadata::default();
        assert_eq!(metadata.page_mode(), None);
        assert_eq!(metadata.orientation(), None);
        assert_eq!(metadata.body_font_size_adjustment(), None);
        metadata.page_mode = Some(0);
        metadata.orientation = Some(0);
        metadata.body_font_size_delta = Some(i32::MIN);
        assert_eq!(metadata.page_mode(), Some(PageMode::PageList));
        assert_eq!(metadata.orientation(), Some(DocumentOrientation::Portrait));
        assert_eq!(
            metadata.body_font_size_adjustment(),
            Some(BodyFontSizeAdjustment::DeviceDefault)
        );
        metadata.page_mode = Some(1);
        metadata.orientation = Some(1);
        metadata.body_font_size_delta = Some(-2);
        assert_eq!(metadata.page_mode(), Some(PageMode::ContinuousCanvas));
        assert_eq!(metadata.orientation(), Some(DocumentOrientation::Landscape));
        assert_eq!(
            metadata.body_font_size_adjustment(),
            Some(BodyFontSizeAdjustment::Delta(-2))
        );
        metadata.page_mode = Some(u16::MAX);
        metadata.orientation = Some(-1);
        assert_eq!(metadata.page_mode(), Some(PageMode::Unknown(u16::MAX)));
        assert_eq!(
            metadata.orientation(),
            Some(DocumentOrientation::Unknown(-1))
        );
        assert_eq!(metadata.page_mode, Some(u16::MAX));
        assert_eq!(metadata.orientation, Some(-1));
    }

    #[test]
    fn document_density_uses_native_default_dimensions_and_orientation() {
        let mut metadata = DocumentMetadata {
            default_page_dimensions: Some((1080, 1440)),
            page_dimensions: Some((360, 360)),
            flow_dimensions: Some((720, 720)),
            ..Default::default()
        };
        assert_eq!(metadata.document_density(), 3.0);
        metadata.orientation = Some(0);
        assert_eq!(metadata.document_density(), 3.0);
        for orientation in [1, 2, -1, i32::MIN] {
            metadata.orientation = Some(orientation);
            assert_eq!(metadata.document_density(), 4.0);
        }
        metadata.default_page_dimensions = Some((180, 720));
        metadata.orientation = Some(0);
        assert_eq!(metadata.document_density(), 0.5);
    }

    #[test]
    fn document_density_falls_back_for_absent_or_invalid_signed_axes() {
        let mut metadata = DocumentMetadata {
            page_dimensions: Some((1080, 1440)),
            flow_dimensions: Some((1080, 1440)),
            ..Default::default()
        };
        assert_eq!(metadata.document_density(), 1.0);
        for dimensions in [(0, 720), (u32::MAX, 720), (0x8000_0000, 720)] {
            metadata.default_page_dimensions = Some(dimensions);
            metadata.orientation = Some(0);
            assert_eq!(metadata.document_density(), 1.0);
            metadata.orientation = Some(1);
            assert_eq!(metadata.document_density(), 2.0);
        }
        for dimensions in [(720, 0), (720, u32::MAX), (720, 0x8000_0000)] {
            metadata.default_page_dimensions = Some(dimensions);
            metadata.orientation = Some(1);
            assert_eq!(metadata.document_density(), 1.0);
            metadata.orientation = Some(0);
            assert_eq!(metadata.document_density(), 2.0);
        }
    }
}

use serde::Serialize;
use sha2::{Digest, Sha256};

pub(crate) enum AssetDigests {
    Include,
    Omit,
}

#[derive(Serialize)]
pub(crate) struct DocumentMetadataSummary<'a> {
    format_version: Option<sdocx::FormatVersion>,
    created_ms: Option<i64>,
    modified_ms: Option<i64>,
    background_color: Option<sdocx::Color>,
    dark_mode_compatibility: Option<bool>,
    page_dimensions: Option<(u32, u32)>,
    default_page_dimensions: Option<(u32, u32)>,
    page_mode: Option<u16>,
    orientation: Option<i32>,
    flow_dimensions: Option<(u32, u32)>,
    flow_page_padding: Option<(u32, u32)>,
    page_ids: &'a [String],
    media_assets: Vec<MediaAssetSummary<'a>>,
    media_manifest: Option<MediaManifestSummary<'a>>,
    archive_resources: Vec<ArchiveResourceSummary<'a>>,
    note_text: &'a Option<sdocx::RichTextBox>,
    note_title: &'a Option<sdocx::RichTextBox>,
}

#[derive(Serialize)]
struct MediaAssetSummary<'a> {
    name: &'a str,
    archive_id: Option<u32>,
    mime_type: &'a str,
    byte_length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    sha256: Option<String>,
}

impl<'a> DocumentMetadataSummary<'a> {
    pub(crate) fn new(metadata: &'a sdocx::DocumentMetadata, digests: AssetDigests) -> Self {
        Self {
            format_version: metadata.format_version,
            created_ms: metadata.created_ms,
            modified_ms: metadata.modified_ms,
            background_color: metadata.background_color,
            dark_mode_compatibility: metadata.dark_mode_compatibility,
            page_dimensions: metadata.page_dimensions,
            default_page_dimensions: metadata.default_page_dimensions,
            page_mode: metadata.page_mode,
            orientation: metadata.orientation,
            flow_dimensions: metadata.flow_dimensions,
            flow_page_padding: metadata.flow_page_padding,
            page_ids: &metadata.page_ids,
            media_assets: metadata
                .media_assets
                .iter()
                .map(|asset| MediaAssetSummary {
                    name: &asset.name,
                    archive_id: asset.archive_id,
                    mime_type: &asset.mime_type,
                    byte_length: asset.data.len(),
                    sha256: match digests {
                        AssetDigests::Include => Some(format!("{:x}", Sha256::digest(&asset.data))),
                        AssetDigests::Omit => None,
                    },
                })
                .collect(),
            media_manifest: metadata.media_manifest.as_ref().map(Into::into),
            archive_resources: archive_resources(metadata),
            note_text: &metadata.note_text,
            note_title: &metadata.note_title,
        }
    }
}

#[derive(Serialize)]
pub(crate) struct MediaManifestSummary<'a> {
    format_version: u32,
    entries: Vec<MediaManifestEntrySummary<'a>>,
    trailing_byte_length: usize,
}

#[derive(Serialize)]
struct MediaManifestEntrySummary<'a> {
    bind_id: u32,
    file_name: &'a str,
    /// The native record's digest; source content is not verified here.
    sha256: Option<&'a str>,
    reference_count: u16,
    modified_time_raw: String,
    is_attached: bool,
    trailing_byte_length: usize,
}

impl<'a> From<&'a sdocx::MediaManifest> for MediaManifestSummary<'a> {
    fn from(manifest: &'a sdocx::MediaManifest) -> Self {
        Self {
            format_version: manifest.format_version,
            entries: manifest
                .entries
                .iter()
                .map(|entry| MediaManifestEntrySummary {
                    bind_id: entry.bind_id,
                    file_name: &entry.file_name,
                    sha256: entry.sha256.as_deref(),
                    reference_count: entry.reference_count,
                    modified_time_raw: entry.modified_time_raw.to_string(),
                    is_attached: entry.is_attached,
                    trailing_byte_length: entry.trailing_data.len(),
                })
                .collect(),
            trailing_byte_length: manifest.trailing_data.len(),
        }
    }
}

#[derive(Serialize)]
struct ArchiveResourceSummary<'a> {
    resource_index: usize,
    name: &'a str,
    archive_id: Option<u32>,
    kind: ResourceKind,
    media_index: Option<usize>,
    data_available: bool,
    byte_length: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum ResourceKind {
    MediaAsset,
    Opaque,
}

fn archive_resources(metadata: &sdocx::DocumentMetadata) -> Vec<ArchiveResourceSummary<'_>> {
    metadata
        .archive_resources
        .iter()
        .enumerate()
        .map(|(resource_index, resource)| {
            let (kind, media_index) = match &resource.content {
                sdocx::ArchiveResourceContent::MediaAsset { media_index } => {
                    (ResourceKind::MediaAsset, Some(*media_index))
                }
                sdocx::ArchiveResourceContent::Opaque { .. } => (ResourceKind::Opaque, None),
            };
            let data = resource.data(&metadata.media_assets);
            ArchiveResourceSummary {
                resource_index,
                name: &resource.name,
                archive_id: resource.archive_id,
                kind,
                media_index,
                data_available: data.is_some(),
                byte_length: data.map(<[u8]>::len),
            }
        })
        .collect()
}

#[derive(Serialize)]
pub(crate) struct PageManifestSummary<'a> {
    integrity_header: &'a [u8],
    entries: &'a [sdocx::PageManifestEntry],
    trailing_byte_length: usize,
}

impl<'a> From<&'a sdocx::PageManifest> for PageManifestSummary<'a> {
    fn from(manifest: &'a sdocx::PageManifest) -> Self {
        Self {
            integrity_header: &manifest.integrity_header,
            entries: &manifest.entries,
            trailing_byte_length: manifest.trailing_data.len(),
        }
    }
}

#[cfg(test)]
#[path = "source_summary_tests.rs"]
mod tests;

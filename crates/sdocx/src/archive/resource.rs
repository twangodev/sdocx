use std::collections::{HashMap, HashSet};
use std::io::{Read, Seek};

use super::media::{
    MediaBindings, MediaResolver, index_unique_values, parse_media_manifest_bytes_with_limits,
};
use super::read_zip_entry;
use crate::{
    ArchiveError, DocumentMetadata, Error, MediaAsset, ParseLimits, Progress, ProgressStage,
};

/// A retained file from the archive's `media/` directory, independent of rendering support.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ArchiveResource {
    /// ZIP entry path, including the `media/` prefix.
    pub name: String,
    /// Numeric filename prefix, when present; this is not the authoritative bind ID.
    pub archive_id: Option<u32>,
    /// The single owner of this resource's source bytes.
    pub content: ArchiveResourceContent,
}

/// Source-byte ownership for one retained archive resource.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum ArchiveResourceContent {
    /// Bytes owned by `DocumentMetadata::media_assets`, admitted by the image extraction path.
    MediaAsset { media_index: usize },
    /// Bytes retained without interpreting their format or admitting them to image rendering.
    Opaque { data: Vec<u8> },
}

impl ArchiveResource {
    /// Return source bytes, rejecting a stale image index after caller mutation.
    pub fn data<'a>(&'a self, media_assets: &'a [MediaAsset]) -> Option<&'a [u8]> {
        match &self.content {
            ArchiveResourceContent::MediaAsset { media_index } => media_assets
                .get(*media_index)
                .filter(|asset| asset.name == self.name)
                .map(|asset| asset.data.as_slice()),
            ArchiveResourceContent::Opaque { data } => Some(data),
        }
    }
}

/// A source binding whose bytes are retained; this does not certify a supported format.
#[derive(Debug)]
pub struct ResolvedArchiveResource<'a> {
    pub resource: &'a ArchiveResource,
    pub data: &'a [u8],
    /// The archive lacked a manifest, so the binding came from a numeric filename prefix.
    pub inferred: bool,
}

/// Failure to resolve a source reference, independent of native decoding or drawing.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ArchiveResourceError {
    #[error("media ID {id} has no binding")]
    UnboundId { id: u32 },
    #[error("media ID {id} has ambiguous bindings")]
    AmbiguousBinding { id: u32 },
    #[error("media ID {id} names missing archive entry {name}")]
    MissingEntry { id: u32, name: String },
    #[error("archive entry {name} has ambiguous source files")]
    AmbiguousEntry { name: String },
    #[error("source bytes for archive entry {name} are unavailable")]
    DataUnavailable { name: String },
}

/// Borrowed source lookup prepared once for a document's media bindings.
pub struct ArchiveResourceResolver<'a> {
    metadata: &'a DocumentMetadata,
    bindings: MediaBindings,
    resources: HashMap<&'a str, Option<&'a ArchiveResource>>,
}

impl<'a> ArchiveResourceResolver<'a> {
    pub(crate) fn new(metadata: &'a DocumentMetadata) -> Self {
        let resources = index_unique_values(
            metadata
                .archive_resources
                .iter()
                .map(|resource| (resource.name.as_str(), resource)),
        );
        Self {
            metadata,
            bindings: MediaBindings::new(
                metadata.media_manifest.as_ref(),
                resources.keys().copied(),
            ),
            resources,
        }
    }

    /// Resolve a raw archive bind ID. Callers must validate signed object references
    /// and sentinel meanings before requesting source lookup.
    pub fn resolve(&self, id: u32) -> Result<ResolvedArchiveResource<'a>, ArchiveResourceError> {
        let (name, inferred) = self.bound_name(id)?;
        let resource = self.resource_for_name(id, name)?;
        let data = resource.data(&self.metadata.media_assets).ok_or_else(|| {
            ArchiveResourceError::DataUnavailable {
                name: name.to_owned(),
            }
        })?;
        Ok(ResolvedArchiveResource {
            resource,
            data,
            inferred,
        })
    }

    pub(crate) fn bound_name(&self, id: u32) -> Result<(&str, bool), ArchiveResourceError> {
        self.bindings.bound_name(id)
    }

    pub(crate) fn resource_for_name(
        &self,
        id: u32,
        name: &str,
    ) -> Result<&'a ArchiveResource, ArchiveResourceError> {
        match self.resources.get(name).copied() {
            Some(Some(resource)) => Ok(resource),
            Some(None) => Err(ArchiveResourceError::AmbiguousEntry {
                name: name.to_owned(),
            }),
            None => Err(ArchiveResourceError::MissingEntry {
                id,
                name: name.to_owned(),
            }),
        }
    }
}

impl DocumentMetadata {
    /// Prepare authoritative source lookup without adding image rendering support.
    pub fn archive_resource_resolver(&self) -> ArchiveResourceResolver<'_> {
        ArchiveResourceResolver::new(self)
    }

    /// Resolve one source binding, preserving missing and ambiguous references.
    pub fn resolve_archive_resource(
        &self,
        id: u32,
    ) -> Result<ResolvedArchiveResource<'_>, ArchiveResourceError> {
        self.archive_resource_resolver().resolve(id)
    }
}

pub(super) struct MediaArchiveEntry {
    pub(super) name: String,
    pub(super) zip_index: usize,
    pub(super) archive_id: Option<u32>,
}

pub(super) fn read_media_resources<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    entries: Vec<MediaArchiveEntry>,
    limits: &ParseLimits,
    metadata: &mut DocumentMetadata,
    observer: &mut dyn FnMut(Progress),
) -> crate::Result<MediaResolver> {
    (metadata.media_assets, metadata.archive_resources) =
        parse_media_resources(archive, entries, limits, observer)?;
    metadata.media_manifest = metadata
        .archive_resources
        .iter()
        .find(|resource| resource.name == "media/mediaInfo.dat")
        .and_then(|resource| resource.data(&metadata.media_assets))
        .map(|bytes| parse_media_manifest_bytes_with_limits(bytes, limits))
        .transpose()?;
    // zip 9 indexes raw bytes. Reuse the decoded media paths, including legacy
    // names that cannot be looked up by their UTF-8 spelling.
    let media_names: HashSet<_> = metadata
        .archive_resources
        .iter()
        .map(|resource| resource.name.as_str())
        .collect();
    if media_names.len() != metadata.archive_resources.len() {
        return Err(Error::Format("ambiguous ZIP media name".into()));
    }
    Ok(MediaResolver::new(
        MediaBindings::new(
            metadata.media_manifest.as_ref(),
            media_names.iter().copied(),
        ),
        &metadata.media_assets,
        move |name| media_names.contains(name),
    ))
}

fn parse_media_resources<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    mut entries: Vec<MediaArchiveEntry>,
    limits: &ParseLimits,
    observer: &mut dyn FnMut(Progress),
) -> crate::Result<(Vec<MediaAsset>, Vec<ArchiveResource>)> {
    entries.sort_by(|left, right| {
        left.archive_id
            .map_or(u64::MAX, u64::from)
            .cmp(&right.archive_id.map_or(u64::MAX, u64::from))
            .then_with(|| left.name.cmp(&right.name))
    });

    let mut assets = Vec::new();
    let mut resources = Vec::with_capacity(entries.len());
    let mut progress =
        crate::progress::WorkProgress::new(observer, ProgressStage::Resources, entries.len());
    for MediaArchiveEntry {
        name,
        zip_index,
        archive_id,
    } in entries
    {
        let entry = archive.by_index(zip_index).map_err(ArchiveError)?;
        let data = read_zip_entry(entry, limits)?;
        let lower = name.to_ascii_lowercase();
        let mime_type = image_mime_type(&lower);
        let content = if let Some(mime_type) = mime_type {
            let media_index = assets.len();
            assets.push(MediaAsset {
                archive_id,
                name: name.clone(),
                mime_type: mime_type.to_owned(),
                data,
            });
            ArchiveResourceContent::MediaAsset { media_index }
        } else {
            ArchiveResourceContent::Opaque { data }
        };
        resources.push(ArchiveResource {
            name,
            archive_id,
            content,
        });
        progress.advance(1);
    }
    Ok((assets, resources))
}

fn image_mime_type(lower: &str) -> Option<&'static str> {
    if lower.ends_with(".png") {
        Some("image/png")
    } else if lower.ends_with(".webp") {
        Some("image/webp")
    } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        Some("image/jpeg")
    } else {
        None
    }
}

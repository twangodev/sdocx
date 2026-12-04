use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};

pub(crate) const MANIFEST: &str = include_str!("../../../../conformance/corpus.json");

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Manifest<Expectations> {
    version: u32,
    pub(crate) fixtures: Vec<Fixture<Expectations>>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fixture<Expectations> {
    pub(crate) id: String,
    pub(crate) sdocx: Asset,
    pub(crate) reference_pdf: Asset,
    pub(crate) expected: Expectations,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Asset {
    pub(crate) path: PathBuf,
    pub(crate) sha256: String,
}

pub(crate) fn parse_manifest<Expectations: DeserializeOwned>(
    json: &str,
) -> Result<Manifest<Expectations>, String> {
    let manifest: Manifest<Expectations> =
        serde_json::from_str(json).map_err(|error| error.to_string())?;
    if manifest.version != 1 || manifest.fixtures.is_empty() {
        return Err("manifest must use version 1 and contain fixtures".into());
    }
    Ok(manifest)
}

pub(crate) fn corpus_root() -> std::io::Result<PathBuf> {
    std::env::var_os("SDOCX_CORPUS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../hf"))
        .canonicalize()
}

impl Asset {
    /// Resolve within a canonical corpus root and return the exact bytes hashed.
    pub(crate) fn read_verified(&self, root: &Path) -> Result<(PathBuf, Vec<u8>), String> {
        let path = root
            .join(&self.path)
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if !path.starts_with(root) {
            return Err(format!("{} is outside the corpus", self.path.display()));
        }
        let bytes = fs::read(&path).map_err(|error| error.to_string())?;
        let actual = format!("{:x}", Sha256::digest(&bytes));
        if actual != self.sha256 {
            return Err(format!("{}: SHA-256 mismatch", self.path.display()));
        }
        Ok((path, bytes))
    }
}

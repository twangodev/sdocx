use std::io;

/// A failure reported by the archive reader.
///
/// Use [`Self::kind`] for programmatic handling. The original reader error
/// is available through [`std::error::Error::source`] for diagnostics.
///
/// ```
/// use sdocx::{ArchiveErrorKind, Error};
///
/// let error = sdocx::parse_bytes(b"invalid archive").unwrap_err();
/// assert!(matches!(error, Error::Zip(e) if e.kind() == ArchiveErrorKind::InvalidArchive));
/// ```
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct ArchiveError(#[source] pub(crate) zip::result::ZipError);

/// Categories of [`ArchiveError`] that callers can handle independently of the reader.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ArchiveErrorKind {
    /// The archive reader encountered an I/O error.
    Io,
    /// The ZIP structure is malformed.
    InvalidArchive,
    /// The archive uses a feature the reader cannot decode.
    UnsupportedArchive,
    /// An entry uses an unsupported ZIP compression method.
    UnsupportedCompression(u16),
    /// The requested entry does not exist.
    MissingEntry,
    /// A ZIP entry password was rejected.
    InvalidPassword,
    /// The reader reported another failure.
    Other,
}

impl ArchiveError {
    /// Classify the failure without parsing its display message.
    pub fn kind(&self) -> ArchiveErrorKind {
        use zip::result::ZipError;

        match &self.0 {
            ZipError::Io(_) => ArchiveErrorKind::Io,
            ZipError::InvalidArchive(_) => ArchiveErrorKind::InvalidArchive,
            ZipError::UnsupportedArchive(_) => ArchiveErrorKind::UnsupportedArchive,
            ZipError::CompressionMethodNotSupported(id) => {
                ArchiveErrorKind::UnsupportedCompression(*id)
            }
            ZipError::FileNotFound => ArchiveErrorKind::MissingEntry,
            ZipError::InvalidPassword => ArchiveErrorKind::InvalidPassword,
            _ => ArchiveErrorKind::Other,
        }
    }
}

/// Errors that can occur when parsing an `.sdocx` file.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// An I/O error occurred while reading the file.
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),

    /// Opening the ZIP archive or one of its entries failed.
    #[error("ZIP error: {0}")]
    Zip(#[from] ArchiveError),

    /// The file contents do not match the expected `.sdocx` format.
    #[error("format error: {0}")]
    Format(String),

    /// The file uses Samsung Notes document protection and must be unlocked first.
    #[error("protected Samsung Notes document; unlock or export it before parsing")]
    ProtectedDocument,

    /// A configurable parser resource limit was exceeded.
    #[error("{resource} limit exceeded: {actual} > {limit}")]
    LimitExceeded {
        /// Resource whose limit was exceeded.
        resource: &'static str,
        /// Configured maximum.
        limit: u64,
        /// Value found in the input.
        actual: u64,
    },
}

/// A specialized `Result` type for sdocx operations.
pub type Result<T> = std::result::Result<T, Error>;

pub(crate) fn check_limit<T>(resource: &'static str, limit: T, actual: T) -> Result<()>
where
    T: Ord + TryInto<u64>,
{
    if actual > limit {
        Err(Error::LimitExceeded {
            resource,
            limit: limit.try_into().unwrap_or(u64::MAX),
            actual: actual.try_into().unwrap_or(u64::MAX),
        })
    } else {
        Ok(())
    }
}

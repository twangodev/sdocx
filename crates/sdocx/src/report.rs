/// Non-fatal findings produced while interpreting an `.sdocx` archive.
#[derive(Debug, Clone, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParseReport {
    /// Findings in deterministic archive/page order.
    pub diagnostics: Vec<ParseDiagnostic>,
}

impl ParseReport {
    /// Whether the parser found anything callers should surface or inspect.
    pub fn has_warnings(&self) -> bool {
        !self.diagnostics.is_empty()
    }
}

#[derive(Default)]
pub(crate) struct ParseWarnings(Option<ParseReport>);

impl ParseWarnings {
    pub(crate) fn new(retain: bool) -> Self {
        Self(retain.then(ParseReport::default))
    }

    pub(crate) fn is_enabled(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn into_report(self) -> ParseReport {
        self.0.unwrap_or_default()
    }

    pub(crate) fn warning<T: Into<String>>(
        &mut self,
        code: DiagnosticCode,
        archive_entry: Option<&str>,
        message: impl FnOnce() -> T,
    ) {
        if let Some(report) = &mut self.0 {
            report.diagnostics.push(ParseDiagnostic {
                severity: DiagnosticSeverity::Warning,
                code,
                archive_entry: archive_entry.map(str::to_owned),
                message: message().into(),
            });
        }
    }
}

/// One non-fatal parser finding.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParseDiagnostic {
    /// Finding severity.
    pub severity: DiagnosticSeverity,
    /// Stable machine-readable category.
    pub code: DiagnosticCode,
    /// Related ZIP entry, when the finding belongs to one entry.
    pub archive_entry: Option<String>,
    /// Human-readable detail.
    pub message: String,
}

/// Severity of a parser diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DiagnosticSeverity {
    /// Content was retained or skipped safely, but deserves inspection.
    Warning,
}

/// Stable category for a parser diagnostic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum DiagnosticCode {
    IntegrityMismatch,
    IntegrityUnavailable,
    InvalidEndTag,
    /// `pageIdInfo.dat` is absent, so filename order is used.
    MissingPageManifest,
    /// A manifest page identifier has no matching `.page` entry.
    MissingPageEntry,
    /// A `.page` entry is not listed in the page manifest.
    UnlistedPageEntry,
    /// The archive filename and embedded page UUID disagree.
    PageIdentifierMismatch,
    /// An object identifier is newer than the currently known SDK mapping.
    UnknownObjectType,
    UnsupportedObjectType,
    UnsupportedContainerFeature,
    UnresolvedObjectRenderLayer,
    /// A text box contains optional fields or records without full semantic support.
    UnsupportedTextBoxFeature,
    /// Image data is retained but includes features not fully interpreted or rendered.
    UnsupportedImageFeature,
    /// Page template or background settings have no verified renderer.
    UnsupportedPageTemplate,
    /// The main image asset is absent, unsupported, or ambiguous.
    UnresolvedImageMedia,
    /// Without a media manifest, a unique numeric filename prefix was used.
    InferredImageMediaReference,
    /// Shape or line data is retained but not fully interpreted or rendered.
    UnsupportedShapeFeature,
}

use serde::Deserialize;

pub(super) const TEXT_LIBRARY_SHA256: &str =
    "5483711673a499743625eb3275e34b37a006919af346212b46b8d8857834308b";

#[derive(Deserialize)]
pub(super) struct CaptureProvenance {
    apk_version: String,
    allocation_fills: Vec<u8>,
    apk_sha256: String,
    model_library_sha256: String,
    drawing_library_sha256: String,
    base_library_sha256: String,
    widget_library_sha256: String,
}

impl CaptureProvenance {
    pub(super) fn assert_matches(&self) {
        assert_eq!(self.apk_version, "4.4.45.37");
        assert_eq!(self.allocation_fills, [0, 165, 255]);
        assert_eq!(
            self.apk_sha256,
            "daed1eff8c8ee9dfb8afe2771e39e893a8808f3230d6d522a8aa647db09b8667",
        );
        assert_eq!(
            self.model_library_sha256,
            "4fbcf6d4213e929f1535d32abb487743643fd5d0dfc366e50dfeb2e7d8015b7a",
        );
        assert_eq!(
            self.drawing_library_sha256,
            "788bf413ddeb0b9d352062c5f1b7b8ed11babca911df72691da58ff1a0a5a4bd",
        );
        assert_eq!(
            self.base_library_sha256,
            "e10da0116946691cf68302437ef261282e1dfe0eec15bf2dfa66093286985deb",
        );
        assert_eq!(
            self.widget_library_sha256,
            "cfaaccbfd62763f0e514271cc372c0de7b6df41f0d2f991887b8b9584abd1ec9",
        );
    }
}

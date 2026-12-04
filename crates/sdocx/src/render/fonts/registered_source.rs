use std::sync::Arc;

use super::{FontBook, ResolvedFace};

#[derive(Debug)]
pub(super) struct RegisteredFontRegistry;

#[derive(Debug, Clone)]
pub(crate) struct RegisteredFontSource {
    registry: Arc<RegisteredFontRegistry>,
}

impl PartialEq for RegisteredFontSource {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.registry, &other.registry)
    }
}

impl Eq for RegisteredFontSource {}

impl RegisteredFontSource {
    pub(crate) fn language(&self) -> &str {
        ""
    }

    pub(crate) fn bitmap(&self) -> bool {
        false
    }
}

impl FontBook {
    pub(crate) fn native_registry_identity(&self) -> Option<RegisteredFontSource> {
        self.native_registry
            .as_ref()
            .map(|registry| RegisteredFontSource {
                registry: registry.clone(),
            })
    }

    pub(crate) fn registered_source(&self, face: &ResolvedFace) -> Option<RegisteredFontSource> {
        let registry = self.native_registry.as_ref()?;
        let regular = self.resolve("Roboto", false, false).ok()?;
        (face.id == regular.id && face.index == 0 && face.font_digest() == regular.font_digest())
            .then(|| RegisteredFontSource {
                registry: registry.clone(),
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_retain_source_instances_but_database_and_config_rebuilds_do_not() {
        let fonts = FontBook::default();
        let face = fonts.resolve("Roboto", false, false).unwrap();
        let source = fonts.registered_source(&face).unwrap();
        assert_eq!(source.language(), "");
        assert!(!source.bitmap());
        assert_eq!(source, fonts.clone().registered_source(&face).unwrap());
        assert!(
            fonts
                .registered_source(&fonts.resolve("Roboto", true, false).unwrap())
                .is_none()
        );
        let configuration = fonts.native_name_config().unwrap().clone();
        assert!(
            fonts
                .clone()
                .with_native_name_config(configuration.clone())
                .registered_source(&face)
                .is_none()
        );
        assert!(
            FontBook::new(fonts.database())
                .with_native_name_config(configuration)
                .registered_source(&face)
                .is_none()
        );
    }
}

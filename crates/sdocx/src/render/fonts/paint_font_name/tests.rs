use super::*;
use crate::render::fonts::fontdb::{Database, Style};

#[test]
fn native_font_selection_distinguishes_empty_and_absent_names() {
    use PaintShapeDirection::{LeftToRight, RightToLeft};
    let book = FontBook::default();
    for (span, default, direction, family, weight, italic) in [
        (
            None,
            Some("Roboto-Bold"),
            LeftToRight,
            "sans-serif",
            700,
            false,
        ),
        (
            Some(""),
            Some("Roboto-Bold"),
            LeftToRight,
            "sans-serif",
            400,
            false,
        ),
        (Some(""), Some("Roboto-Bold"), RightToLeft, "", 400, false),
        (
            Some("Roboto Bold"),
            None,
            LeftToRight,
            "sans-serif",
            400,
            false,
        ),
        (
            Some("Roboto-BoldItalic"),
            None,
            RightToLeft,
            "sans-serif",
            700,
            true,
        ),
    ] {
        let request = NativeFontNameRequest::new(span, default, direction).unwrap();
        let selection = book.resolve_native_name(&request).unwrap();
        let face = selection.face();
        assert_eq!(selection.family(), family);
        assert_eq!(selection.typeface_style().weight(), weight);
        assert_eq!(selection.typeface_style().italic(), italic);
        assert_eq!(face.weight.0, weight);
        assert_eq!(face.style != Style::Normal, italic);
    }
}

#[test]
fn native_style_parser_uses_priority_positive_positions_and_substrings() {
    for (pattern, weight, italic) in [
        ("-Regular", 400, false),
        ("-Italic", 400, true),
        ("-BoldItalic", 700, true),
        ("-Bold", 700, false),
        ("-ThinItalic", 100, true),
        ("-Thin", 100, false),
        ("-LightItalic", 300, true),
        ("-Light", 300, false),
        ("-MediumItalic", 500, true),
        ("-Medium", 500, false),
        ("-BlackItalic", 900, true),
        ("-Black", 900, false),
    ] {
        let name = format!("Family{pattern}Extra");
        let request =
            NativeFontNameRequest::new(Some(&name), None, PaintShapeDirection::LeftToRight)
                .unwrap();
        assert_eq!(
            request.style_override(),
            Some(NativeFontStyle { weight, italic })
        );
        let at_zero =
            NativeFontNameRequest::new(Some(pattern), None, PaintShapeDirection::LeftToRight)
                .unwrap();
        assert_eq!(at_zero.style_override(), None);
    }
    for (name, expected) in [
        ("Family-Regular-Italic", REGULAR),
        (
            "Family-BoldItalic-Italic",
            NativeFontStyle {
                weight: 400,
                italic: true,
            },
        ),
        (
            "-Bold-Bold",
            NativeFontStyle {
                weight: 700,
                italic: false,
            },
        ),
        (
            "族-BoldExtra",
            NativeFontStyle {
                weight: 700,
                italic: false,
            },
        ),
    ] {
        assert_eq!(
            NativeFontNameRequest::new(Some(name), None, PaintShapeDirection::LeftToRight)
                .unwrap()
                .style_override(),
            Some(expected)
        );
    }
    for name in ["family-bold", "Family Bold", "", "-Bold"] {
        assert_eq!(
            NativeFontNameRequest::new(Some(name), None, PaintShapeDirection::LeftToRight)
                .unwrap()
                .style_override(),
            None
        );
    }
}

#[test]
fn caller_configuration_uses_exact_registered_names_and_preserves_native_family_metadata() {
    let config = NativeFontNameConfig::new("default-native")
        .unwrap()
        .with_family_alias("default-native", "Roboto")
        .unwrap()
        .with_family_alias("registered-native", "Roboto Mono")
        .unwrap()
        .with_font_file("Some-Family-Bold.ttf", "registered-native")
        .unwrap();
    let book = FontBook::default().with_native_name_config(config);
    for name in ["Some-Family-Bold", "Some-Family"] {
        let request =
            NativeFontNameRequest::new(Some(name), None, PaintShapeDirection::LeftToRight).unwrap();
        let resolved = book.resolve_native_name(&request).unwrap();
        assert_eq!(resolved.family(), "registered-native");
        assert_eq!(resolved.face().family, "Roboto Mono");
        assert!(!resolved.used_default_family());
    }
    for name in ["Some", "Some-Family-Bold-Other", "unknown"] {
        let request =
            NativeFontNameRequest::new(Some(name), None, PaintShapeDirection::LeftToRight).unwrap();
        let resolved = book.resolve_native_name(&request).unwrap();
        assert_eq!(resolved.family(), "default-native");
        assert_eq!(resolved.face().family, "Roboto");
        assert!(resolved.used_default_family());
    }
    for name in [None, Some("")] {
        let request =
            NativeFontNameRequest::new(name, None, PaintShapeDirection::RightToLeft).unwrap();
        let resolved = book.resolve_native_name(&request).unwrap();
        assert_eq!(resolved.family(), "");
        assert_eq!(resolved.face().family, "Roboto");
    }
}

#[test]
fn malformed_names_missing_configuration_and_unavailable_aliases_fail_explicitly() {
    let direction = PaintShapeDirection::LeftToRight;
    assert!(matches!(
        NativeFontNameRequest::new(Some("Roboto\0-Bold"), None, direction),
        Err(NativeFontNameError::EmbeddedNul)
    ));
    assert!(matches!(
        NativeFontNameRequest::new(Some(&"a".repeat(MAX_NAME_BYTES + 1)), None, direction),
        Err(NativeFontNameError::InputBudget)
    ));
    assert!(matches!(
        NativeFontNameConfig::new(""),
        Err(NativeFontNameError::EmptyFamily)
    ));
    assert!(matches!(
        NativeFontNameConfig::new("native")
            .unwrap()
            .with_font_file("Shared-Regular.ttf", "first")
            .unwrap()
            .with_font_file("Shared-Bold.ttf", "second"),
        Err(NativeFontNameError::ConflictingRegistration)
    ));
    let request = NativeFontNameRequest::new(None, Some("Roboto"), direction).unwrap();
    let book = FontBook::new(Arc::new(Database::new()));
    assert!(matches!(
        book.resolve_native_name(&request),
        Err(NativeFontNameError::UnsupportedConfiguration)
    ));
    let missing_alias =
        FontBook::default().with_native_name_config(NativeFontNameConfig::new("native").unwrap());
    assert!(matches!(
        missing_alias.resolve_native_name(&request),
        Err(NativeFontNameError::UnsupportedConfiguration)
    ));
    let unavailable = FontBook::default().with_native_name_config(
        NativeFontNameConfig::new("native")
            .unwrap()
            .with_family_alias("native", "Missing Family")
            .unwrap(),
    );
    assert!(matches!(
        unavailable.resolve_native_name(&request),
        Err(NativeFontNameError::Font(FontError::MissingFont { .. }))
    ));
}

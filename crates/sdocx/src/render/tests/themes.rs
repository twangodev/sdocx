use super::{document, page_with_uncolored_stroke, theme_test_text};
use crate::render::{self, RenderColorMode, RenderOptions, render_document_svg};
use crate::{BoundingBox, Color, DocumentMetadata, PageElement, RichTextBox};

#[test]
fn explicit_color_modes_select_matching_ink_and_canvas() {
    let doc = document(page_with_uncolored_stroke());
    let light = render_document_svg(
        &doc,
        &RenderOptions {
            color_mode: RenderColorMode::Light,
            ..Default::default()
        },
    );
    let dark = render_document_svg(
        &doc,
        &RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        },
    );

    assert!(light[0].svg.contains(r##"fill="#fcfcfc""##));
    assert!(light[0].svg.contains(r##"stroke="#1a1a1a""##));
    assert!(dark[0].svg.contains(r##"fill="#252525""##));
    assert!(dark[0].svg.contains(r##"stroke="#ffffff""##));
}

#[test]
fn stored_backgrounds_and_foregrounds_resolve_together() {
    let gray = |v| Color { r: v, g: v, b: v };
    for (page_background, document_background, compatibility, mode, expected_bg, expected_ink) in [
        (
            Some(gray(252)),
            Some(gray(252)),
            Some(true),
            RenderColorMode::Dark,
            "#252525",
            "#ffffff",
        ),
        (
            Some(gray(37)),
            Some(gray(37)),
            Some(true),
            RenderColorMode::Light,
            "#fcfcfc",
            "#1a1a1a",
        ),
        (
            Some(gray(0)),
            Some(gray(255)),
            Some(true),
            RenderColorMode::Auto,
            "#000000",
            "#ffffff",
        ),
        (
            Some(gray(255)),
            Some(gray(0)),
            Some(true),
            RenderColorMode::Auto,
            "#ffffff",
            "#1a1a1a",
        ),
        (
            None,
            Some(gray(37)),
            None,
            RenderColorMode::Auto,
            "#252525",
            "#ffffff",
        ),
        (
            Some(gray(252)),
            None,
            Some(false),
            RenderColorMode::Dark,
            "#fcfcfc",
            "#1a1a1a",
        ),
        (
            Some(gray(37)),
            None,
            Some(false),
            RenderColorMode::Light,
            "#252525",
            "#ffffff",
        ),
        (
            Some(Color {
                r: 203,
                g: 218,
                b: 221,
            }),
            None,
            Some(true),
            RenderColorMode::Dark,
            "#cbdadd",
            "#1a1a1a",
        ),
    ] {
        let mut page = page_with_uncolored_stroke();
        page.background_color = page_background;
        let mut doc = document(page);
        doc.metadata.background_color = document_background;
        doc.metadata.dark_mode_compatibility = compatibility;
        let svg = render_document_svg(
            &doc,
            &RenderOptions {
                color_mode: mode,
                ..Default::default()
            },
        )
        .remove(0)
        .svg;
        let xml = roxmltree::Document::parse(&svg).unwrap();
        let background = xml
            .root_element()
            .children()
            .find(|n| n.has_tag_name("rect"))
            .unwrap();
        assert_eq!(background.attribute("fill"), Some(expected_bg));
        assert!(
            xml.descendants()
                .any(|n| n.attribute("stroke") == Some(expected_ink))
        );
    }
}

#[test]
fn explicit_ink_and_text_adapt_together_and_honor_compatibility() {
    for (compatible, background, foreground) in
        [(true, "#252525", "#ffffff"), (false, "#fcfcfc", "#000000")]
    {
        let mut page = page_with_uncolored_stroke();
        page.background_color = Some(Color {
            r: 252,
            g: 252,
            b: 252,
        });
        page.strokes_mut().next().unwrap().color = Some(Color { r: 0, g: 0, b: 0 });
        page.objects
            .push(PageElement::TextBox(theme_test_text()).into());
        let mut doc = document(page);
        doc.metadata.dark_mode_compatibility = Some(compatible);
        let options = RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        };
        let svg = render_document_svg(&doc, &options).remove(0).svg;
        let xml = roxmltree::Document::parse(&svg).unwrap();
        assert!(
            xml.descendants()
                .any(|n| n.has_tag_name("rect") && n.attribute("fill") == Some(background))
        );
        assert!(
            xml.descendants()
                .any(|n| n.attribute("stroke") == Some(foreground))
        );
        assert!(
            xml.descendants()
                .any(|n| n.has_tag_name("tspan") && n.attribute("fill") == Some(foreground))
        );
        let theme = render::RenderTheme::resolve(&doc.pages[0], &doc.metadata, options.color_mode);
        assert_eq!(
            render::shape_paint(&crate::ShapePaint::Solid(0x80000000), theme),
            (foreground.into(), 128. / 255.)
        );
    }
}

#[test]
fn dark_mode_keeps_black_text_on_a_white_highlight() {
    let mut page = page_with_uncolored_stroke();
    let mut text = theme_test_text();
    text.highlight_color = Some(Color {
        r: 255,
        g: 255,
        b: 255,
    });
    page.objects.push(PageElement::TextBox(text).into());
    let svg = render_document_svg(
        &document(page),
        &RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        },
    )
    .remove(0)
    .svg;
    let xml = roxmltree::Document::parse(&svg).unwrap();
    assert!(
        xml.descendants()
            .any(|n| n.has_tag_name("tspan") && n.attribute("fill") == Some("#000000"))
    );
    assert!(
        xml.descendants()
            .any(|n| n.has_tag_name("rect") && n.attribute("fill") == Some("#ffffff"))
    );
}

#[test]
fn light_mode_adapts_white_ink_when_dark_paper_changes_to_light() {
    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(Color {
        r: 37,
        g: 37,
        b: 37,
    });
    page.strokes_mut().next().unwrap().color = Some(Color {
        r: 255,
        g: 255,
        b: 255,
    });
    let mut text = theme_test_text();
    text.color = page.strokes().next().unwrap().color;
    page.objects.push(PageElement::TextBox(text).into());
    let doc = document(page);
    for (mode, ink) in [
        (RenderColorMode::Auto, "#ffffff"),
        (RenderColorMode::Light, "#000000"),
    ] {
        let svg = render_document_svg(
            &doc,
            &RenderOptions {
                color_mode: mode,
                ..Default::default()
            },
        )
        .remove(0)
        .svg;
        let xml = roxmltree::Document::parse(&svg).unwrap();
        assert!(
            xml.descendants()
                .any(|n| n.attribute("stroke") == Some(ink))
        );
        assert!(
            xml.descendants()
                .any(|n| n.has_tag_name("tspan") && n.attribute("fill") == Some(ink))
        );
    }
}

#[test]
fn light_page_text_adapts_to_a_dark_local_highlight() {
    let mut page = page_with_uncolored_stroke();
    let mut text = theme_test_text();
    text.highlight_color = Some(Color { r: 0, g: 0, b: 0 });
    page.objects.push(PageElement::TextBox(text).into());
    let svg = render_document_svg(&document(page), &RenderOptions::default())
        .remove(0)
        .svg;
    let xml = roxmltree::Document::parse(&svg).unwrap();
    assert!(
        xml.descendants()
            .any(|n| n.has_tag_name("tspan") && n.attribute("fill") == Some("#ffffff"))
    );
}

#[test]
fn cell_text_uses_its_own_surface_and_inherited_paper_stays_custom() {
    let mut page = page_with_uncolored_stroke();
    page.background_color = Some(Color {
        r: 20,
        g: 30,
        b: 40,
    });
    let theme =
        render::RenderTheme::resolve(&page, &DocumentMetadata::default(), RenderColorMode::Auto);
    let mut cell = crate::RichTextTableCell {
        border: None,
        metadata: Default::default(),
        column_index: 0,
        row_span: 1,
        column_span: 1,
        background_color: 0xff000000,
        has_own_background_color: true,
        bbox: BoundingBox::default(),
        editable: false,
        content: theme_test_text(),
    };
    let table = render::table::tests::grid(&[10.0], &[20.0]);
    let fill = render::table::CellFill::resolve(&table.style, 0, &cell, theme);
    assert_eq!(
        render::StyledText::new(
            &cell.content,
            render::TextContext::Flow,
            render::TextSettings::from_document(&DocumentMetadata::default())
        )
        .style_at(0, fill.theme(theme), None)
        .color,
        "#000000"
    );
    cell.has_own_background_color = false;
    assert_eq!(
        render::table::CellFill::resolve(&table.style, 0, &cell, theme)
            .theme(theme)
            .background(),
        page.background_color.unwrap()
    );
    assert_eq!(
        render::StyledText::new(
            &cell.content,
            render::TextContext::Flow,
            render::TextSettings::from_document(&DocumentMetadata::default())
        )
        .style_at(0, theme, None)
        .color,
        "#ffffff"
    );
}

#[test]
fn dark_mode_makes_compatibility_text_visible() {
    let mut page = page_with_uncolored_stroke();
    page.clear_strokes();
    page.objects.push(
        PageElement::TextBox(RichTextBox {
            text_area_type: None,
            bbox: BoundingBox::default(),
            rotation_degrees: None,
            text: "visible body text".into(),
            color: Some(Color {
                r: 0x25,
                g: 0x25,
                b: 0x25,
            }),
            highlight_color: None,
            underline: false,
            font_size: None,
            runs: Vec::new(),
            spans: Vec::new(),
            paragraphs: Vec::new(),
            object_spans: Vec::new(),
            text_sections: Vec::new(),
            margins: None,
            gravity: None,
        })
        .into(),
    );
    let pages = render_document_svg(
        &document(page),
        &RenderOptions {
            color_mode: RenderColorMode::Dark,
            ..Default::default()
        },
    );

    let xml = roxmltree::Document::parse(&pages[0].svg).unwrap();
    assert!(xml.descendants().any(|node| node.has_tag_name("text")
        && node.attribute("x") == Some("48.00")
        && node.attribute("y") == Some("51.00")));
    assert!(pages[0].svg.contains(r##"<tspan fill="#dadada""##));
    assert!(!pages[0].svg.contains(r##"<tspan fill="#252525""##));
}

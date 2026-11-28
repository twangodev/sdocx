use super::*;
use crate::fonts::FontBook;
use crate::{Color, RichTextBox};

pub(super) fn source(text: &str, font_size: Option<f32>) -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: BoundingBox::default(),
        rotation_degrees: None,
        text: text.into(),
        color: Some(Color { r: 0, g: 0, b: 0 }),
        highlight_color: None,
        underline: false,
        font_size,
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: Vec::new(),
        object_spans: Vec::new(),
        text_sections: Vec::new(),
        margins: None,
        gravity: Some(0),
    }
}

pub(super) fn frame(width: f64) -> TextFrame<'static> {
    TextFrame {
        bbox: BoundingBox {
            x_min: 0.0,
            y_min: 0.0,
            x_max: width,
            y_max: 0.0,
        },
        gravity: None,
        exclusions: &[],
    }
}

#[test]
#[cfg(feature = "pdf")]
fn scale_three_explicit_font_lines_match_native_bands_and_visibility() {
    let fonts = FontBook::default();
    let settings = super::super::super::TextSettings {
        scale: 3.0,
        ..Default::default()
    };
    let renderer = TextRenderer::new(settings, &fonts);
    let mut content = source("AV\n\nTo", Some(50.0));
    content.spans.push(crate::RichTextSpan {
        kind: crate::RichTextSpanType::FontSize,
        start_utf16: 0,
        end_utf16: 6,
        interval_type: crate::SpanIntervalType::ClosedClosed,
        payload: [50.0_f32.to_le_bytes(), [0; 4]].concat(),
    });
    let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
    let (_, native) = layout_native_paper_text(
        &styled,
        frame(300.0),
        RenderTheme::for_canvas(false),
        &renderer,
    );
    let native = native.unwrap();
    let expected = [
        ([0, 1], [0.0, 0.0, 186.91406, 202.5].map(f32::to_bits)),
        ([2, 2], [0.0, 202.5, 0.0, 405.0].map(f32::to_bits)),
        ([3, 5], [0.0, 405.0, 167.79785, 607.5].map(f32::to_bits)),
    ];
    assert_eq!(native.lines.len(), expected.len());
    for (line, (owner, rect)) in native.lines.iter().zip(expected) {
        assert_eq!(line.source_inclusive_utf16, owner);
        assert_eq!(line.background.map(f32::to_bits), rect);
    }
    let query =
        crate::render::body_query::ContinuousBodyQuerySnapshot::from_native_text(&content, &native)
            .unwrap();
    assert!(query.query([0.0, 201.5, 300.0, 202.5]).visible);
    assert!(!query.query([0.0, 202.5, 300.0, 203.5]).visible);
}

#[test]
fn parsed_font_span_certificate_rejects_unobserved_encodings_and_ranges() {
    let settings = super::super::super::TextSettings {
        scale: 3.0,
        ..Default::default()
    };
    let mut content = source("AV\n\nTo", Some(50.0));
    let span = crate::RichTextSpan {
        kind: crate::RichTextSpanType::FontSize,
        start_utf16: 0,
        end_utf16: 6,
        interval_type: crate::SpanIntervalType::ClosedClosed,
        payload: [50.0_f32.to_le_bytes(), [0; 4]].concat(),
    };
    content.spans.push(span.clone());
    let check = |text: &RichTextBox| {
        let styled = StyledText::new(text, super::super::super::TextContext::Flow, settings);
        NativePageLayout::checked_source_length(&styled, 300, true).is_ok()
    };
    assert!(check(&content));
    content.spans[0].payload.truncate(4);
    assert!(!check(&content));
    content.spans[0] = span.clone();
    content.spans[0].interval_type = crate::SpanIntervalType::ClosedOpen;
    assert!(!check(&content));
    content.spans[0] = span.clone();
    content.spans[0].end_utf16 -= 1;
    assert!(!check(&content));
    content.spans[0] = span.clone();
    content.spans.push(span);
    assert!(!check(&content));
}

#[test]
fn scale_three_paper_rejects_empty_paragraphs_and_unsupported_sources() {
    let settings = super::super::super::TextSettings {
        scale: 3.0,
        ..Default::default()
    };
    for text in ["", "\nA", "A\n", "A\n\nB", "A\tB", "λ"] {
        let content = source(text, Some(17.0));
        let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
        assert!(
            NativePageLayout::checked_source_length(&styled, 270, true).is_err(),
            "{text:?}"
        );
    }
    let mut content = source("A", Some(17.0));
    content.paragraphs.push(crate::RichTextParagraph {
        kind: crate::RichTextParagraphType::ParsingState,
        start_paragraph: 0,
        end_paragraph: 1,
        payload: 1_u32.to_le_bytes().to_vec(),
    });
    let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
    assert!(NativePageLayout::checked_source_length(&styled, 270, true).is_err());
}

#[test]
fn body_measurement_preserves_native_bands_without_admitting_cached_paint() {
    let fonts = FontBook::default();
    let content = source("AV abc", Some(17.0));
    for settings in [
        super::super::super::TextSettings::default(),
        super::super::super::TextSettings::resolved(),
    ] {
        let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
        let renderer = TextRenderer::new(settings, &fonts);
        for width in [90.0, 240.0] {
            let (layout, native) = layout_native_page_text(
                &styled,
                frame(width),
                RenderTheme::for_canvas(false),
                &renderer,
            );
            assert!(layout.native_frame.is_none());
            let native = native.unwrap();
            let [line] = native.lines.as_slice() else {
                panic!("expected one line")
            };
            assert_eq!(native.text_length_utf16, 6);
            assert_eq!(line.source_inclusive_utf16, [0, 5]);
            assert_eq!(
                line.background.map(f32::to_bits),
                [0.0, 0.0, 53.087814, 22.95].map(f32::to_bits)
            );
            assert!(matches!(super::super::super::native_paint_plan::native_paint_plan(&styled,&layout,RenderTheme::for_canvas(false)), Err(super::super::super::native_paint_plan::NativePaintPlanUnavailable::OutsideCertificate("layout"))));
        }
    }
}

#[test]
#[cfg(feature = "pdf")]
fn certified_ascii_body_query_matches_native_boundary_visibility() {
    let fonts = FontBook::default();
    let content = source("AV abc", Some(17.0));
    let settings = super::super::super::TextSettings::resolved();
    let renderer = TextRenderer::new(settings, &fonts);
    let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
    let (_, native) = layout_native_page_text(
        &styled,
        frame(90.0),
        RenderTheme::for_canvas(false),
        &renderer,
    );
    let query = crate::render::body_query::ContinuousBodyQuerySnapshot::from_native_text(
        &content,
        &native.unwrap(),
    )
    .unwrap();
    for (top, bottom, visible) in [
        (-1.0, 0.0, false),
        (0.0, 1.0, true),
        (21.95, 22.95, true),
        (22.95, 23.95, false),
    ] {
        assert_eq!(query.query([0.0, top, 90.0, bottom]).visible, visible);
    }
}

fn line_fields(layout: &TextLayout) -> Vec<(std::ops::Range<usize>, [u64; 5])> {
    layout
        .lines
        .iter()
        .map(|line| {
            (
                line.line.source.clone(),
                [
                    line.x,
                    line.width,
                    line.baseline,
                    line.background_top,
                    line.bottom,
                ]
                .map(f64::to_bits),
            )
        })
        .collect()
}

#[test]
fn unsupported_body_profiles_use_the_existing_capture_layout() {
    let fonts = FontBook::default();
    let settings = super::super::super::TextSettings::default();
    let renderer = TextRenderer::new(settings, &fonts);
    for unsupported in 0..4 {
        let mut content = source("AV abc", Some(17.0));
        let mut bbox = frame(90.0).bbox;
        match unsupported {
            0 => {
                bbox.x_min = 48.0;
                bbox.x_max = 138.0;
            }
            1 => content.font_size = Some(24.0),
            2 => content.margins = Some([1.25, 2.5, 3.75, 4.5]),
            3 => content.text = "AV\tbc".into(),
            _ => unreachable!(),
        }
        let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
        let make_frame = || TextFrame {
            bbox,
            gravity: None,
            exclusions: &[],
        };
        let existing = layout_capture_text(
            &styled,
            make_frame(),
            RenderTheme::for_canvas(false),
            &renderer,
        );
        let (actual, pages) = layout_native_page_text(
            &styled,
            make_frame(),
            RenderTheme::for_canvas(false),
            &renderer,
        );
        assert!(matches!(
            pages,
            Err(NativePageIndexUnavailable::OutsideCertificate)
        ));
        assert_eq!(
            line_fields(&actual),
            line_fields(&existing),
            "unsupported {unsupported}"
        );
        assert!(actual.native_frame.is_none());
    }
}

#[test]
#[cfg(feature = "pdf")]
fn parsed_implicit_default_empty_lines_match_native_paper_profile() {
    use super::super::super::native_page_index::{NativePageRecord, NativePageSections};
    let fonts = FontBook::default();
    let settings = super::super::super::TextSettings {
        scale: 3.0,
        ..Default::default()
    };
    let renderer = TextRenderer::new(settings, &fonts);
    let content = source("\nAV", None);
    let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
    let (_, native) = layout_native_paper_text(
        &styled,
        frame(270.0),
        RenderTheme::for_canvas(false),
        &renderer,
    );
    let native = native.unwrap();
    let [empty, text] = native.lines.as_slice() else {
        panic!("expected two lines")
    };
    assert_eq!(empty.source_inclusive_utf16, [-1, -1]);
    assert_eq!(
        empty.background.map(f32::to_bits),
        [0.0, 0.0, 0.0, 22.95].map(f32::to_bits)
    );
    assert_eq!(text.source_inclusive_utf16, [0, 2]);
    assert_eq!(
        text.background.map(f32::to_bits),
        [0.0, 22.95, 63.550743, 91.8].map(f32::to_bits)
    );
    let pages = [0, 60, 120, 180, 240, 300].map(|cumulative_y| NativePageRecord {
        cumulative_y,
        local_bounds: [0, 0, 270, 60],
    });
    let mut sections = NativePageSections::default();
    native
        .update_sections(Some(&pages), 0, &mut sections)
        .unwrap();
    assert_eq!([sections[0].lines.start, sections[0].lines.count], [0, 2]);
    assert_eq!([sections[1].lines.start, sections[1].lines.count], [1, 1]);
    assert_eq!([sections[1].text.start, sections[1].text.count], [0, 3]);
    assert!(native.is_down_line(Some(pages[0]), 0));
    assert!(!native.is_down_line(Some(pages[1]), 0));
}

#[test]
#[cfg(feature = "pdf")]
fn rejected_paper_implicit_default_uses_original_fallback() {
    let content = source("AV\n\n", None);
    let settings = super::super::super::TextSettings {
        scale: 3.0,
        ..Default::default()
    };
    let fonts = FontBook::default();
    let renderer = TextRenderer::new(settings, &fonts);
    let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
    let (paper, result) = layout_native_paper_text(
        &styled,
        frame(270.0),
        RenderTheme::for_canvas(false),
        &renderer,
    );
    assert!(result.is_err());
    let (fallback, _) = layout_native_page_text(
        &styled,
        frame(270.0),
        RenderTheme::for_canvas(false),
        &renderer,
    );
    assert_eq!(paper.lines.len(), fallback.lines.len());
    for (left, right) in paper.lines.iter().zip(&fallback.lines) {
        assert_eq!(
            left.native_bands.map(|b| [b.top, b.bottom]),
            right.native_bands.map(|b| [b.top, b.bottom])
        );
    }
}

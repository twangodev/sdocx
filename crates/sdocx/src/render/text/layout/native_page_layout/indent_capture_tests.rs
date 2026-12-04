use super::tests::{frame, source};
use super::*;
use crate::fonts::FontBook;
use crate::{RichTextParagraph, RichTextParagraphType};

#[test]
fn parsed_native_indent_paper_certificate_matches_density_three_control() {
    use super::super::super::native_page_index::{NativePageRecord, NativePageSections};
    let fonts = FontBook::default();
    let settings = super::super::super::TextSettings {
        scale: 3.0,
        ..Default::default()
    };
    let renderer = TextRenderer::new(settings, &fonts);
    let mut content = source("AV abc AV abc AV abc", None);
    content.color = None;
    content.gravity = None;
    content.paragraphs.push(RichTextParagraph {
        kind: RichTextParagraphType::IndentLevel,
        start_paragraph: 0,
        end_paragraph: 1,
        payload: [1_u32.to_le_bytes(), 1_u32.to_le_bytes()].concat(),
    });
    let styled = StyledText::new(&content, super::super::super::TextContext::Flow, settings);
    let width = 120;
    assert!(NativePageLayout::checked_source_length(&styled, width, false).is_err());
    let (layout, native) = layout_native_paper_text(
        &styled,
        frame(f64::from(width)),
        RenderTheme::for_canvas(false),
        &renderer,
    );
    let native = native.unwrap();
    assert_eq!(layout.lines[0].x, 48.0);
    assert_eq!(native.lines[0].source_inclusive_utf16, [0, 1]);
    assert_eq!(
        native.lines[0].background.map(f32::to_bits),
        [48.0, 0.0, 111.55075, 68.85].map(f32::to_bits)
    );
    let pages = [0, 60, 120, 180, 240, 300].map(|cumulative_y| NativePageRecord {
        cumulative_y,
        local_bounds: [0, 0, 120, 60],
    });
    let mut sections = NativePageSections::default();
    native
        .update_sections(Some(&pages), 0, &mut sections)
        .unwrap();
    let lines: Vec<_> = sections
        .iter()
        .map(|page| [page.lines.start, page.lines.count])
        .collect();
    let text: Vec<_> = sections
        .iter()
        .map(|page| [page.text.start, page.text.count])
        .collect();
    assert_eq!(lines, [[0, 1], [1, 1], [1, 2], [2, 2], [3, 2], [4, 2]]);
    assert_eq!(text, [[0, 2], [2, 1], [2, 3], [3, 4], [5, 4], [7, 3]]);
    let mut variants = Vec::new();
    let mut other = content.clone();
    other.paragraphs[0].end_paragraph = 2;
    variants.push(other);
    let mut other = content.clone();
    other.paragraphs[0].payload[0] = 2;
    variants.push(other);
    let mut other = content.clone();
    other.paragraphs.push(other.paragraphs[0].clone());
    variants.push(other);
    let mut other = content.clone();
    let mut parsing_state = other.paragraphs[0].clone();
    parsing_state.kind = RichTextParagraphType::ParsingState;
    other.paragraphs.push(parsing_state);
    variants.push(other);
    let mut other = content.clone();
    other.font_size = Some(17.0);
    variants.push(other);
    for other in &variants {
        let rejected = StyledText::new(other, super::super::super::TextContext::Flow, settings);
        assert!(NativePageLayout::checked_source_length(&rejected, width, true).is_err());
    }
}

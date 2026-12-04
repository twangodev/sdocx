use super::*;
use crate::fonts::FontBook;
use crate::render::RenderTheme;
use crate::render::text::{
    NativeCellTextConstraints, TextContext, TextFrame, TextRenderer, TextSettings,
    layout_table_cell_text,
};
use crate::{BoundingBox, Color, RichTextBox};

fn content(text: &str) -> RichTextBox {
    RichTextBox {
        text_area_type: None,
        bbox: BoundingBox::default(),
        rotation_degrees: None,
        text: text.into(),
        color: Some(Color { r: 0, g: 0, b: 0 }),
        highlight_color: None,
        underline: false,
        font_size: Some(17.0),
        runs: Vec::new(),
        spans: Vec::new(),
        paragraphs: Vec::new(),
        object_spans: Vec::new(),
        text_sections: Vec::new(),
        margins: None,
        gravity: Some(0),
    }
}

fn measure(text: &str, width: i32, fonts: &FontBook) -> NativePageLayout {
    let content = content(text);
    let settings = TextSettings::resolved();
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let renderer = TextRenderer::new(settings, fonts);
    let height = 1000.0;
    let layout = layout_table_cell_text(
        &styled,
        TextFrame {
            bbox: BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: f64::from(width),
                y_max: f64::from(height),
            },
            gravity: Some(0),
            exclusions: &[],
        },
        NativeCellTextConstraints {
            width,
            height_limit: height,
        },
        RenderTheme::for_canvas(false),
        &renderer,
    )
    .unwrap();
    NativePageLayout::from_measured(&styled, &layout, width).unwrap()
}

#[test]
fn narrow_text_produces_native_line_bounds_and_source_owners() {
    let actual = measure("AV abc", 20, &FontBook::default());
    assert_eq!(actual.text_length_utf16, 6);
    assert_eq!(actual.first_empty, [0.0; 4]);
    assert_eq!(
        actual.default_cursor.map(f32::to_bits),
        [0, 3241148416, 0, 1094660916]
    );
    let expected = [
        ([0, 0], 0, 1093001871, 1102551450),
        ([1, 2], 1102551450, 1097890529, 1110940058),
        ([3, 4], 1110940058, 1100370412, 1116320564),
        ([5, 5], 1116320564, 1091462758, 1119328666),
    ];
    assert_eq!(actual.lines.len(), expected.len());
    for (line, (source, top, right, bottom)) in actual.lines.iter().zip(expected) {
        assert_eq!(line.source_inclusive_utf16, source);
        assert_eq!(line.top.to_bits(), top);
        assert_eq!(line.background.map(f32::to_bits), [0, top, right, bottom]);
    }
}

fn section_values(sections: impl Iterator<Item = NativePageSection>) -> Vec<[i32; 2]> {
    sections
        .map(|section| [section.start, section.count])
        .collect()
}

#[test]
fn hard_newline_page_sections_survive_partial_rescan() {
    let layout = measure("AV\nTo\nlast", 90, &FontBook::default());
    let pages = (0..6)
        .map(|page| NativePageRecord {
            cumulative_y: page * 20,
            local_bounds: [0, 0, 90, 20],
        })
        .collect::<Vec<_>>();
    let mut sections = NativePageSections::default();
    for first in [0, 0, 1] {
        layout
            .update_sections(Some(&pages), first, &mut sections)
            .unwrap();
        assert_eq!(
            section_values(sections.iter().map(|p| p.lines)),
            [[0, 1], [1, 1], [1, 2], [2, 1], [3, 0], [-1, 0]]
        );
        assert_eq!(
            section_values(sections.iter().map(|p| p.text)),
            [[0, 2], [2, 3], [2, 8], [5, 5], [10, 0], [-1, 0]]
        );
    }
}

fn section_inputs(lines: &[[i32; 2]], text: &[[i32; 2]]) -> NativePageSections {
    assert_eq!(lines.len(), text.len(), "captured page section lengths");
    lines
        .iter()
        .zip(text)
        .map(
            |(&[line_start, line_count], &[text_start, text_count])| NativePageContentSection {
                lines: NativePageSection {
                    start: line_start,
                    count: line_count,
                },
                text: NativePageSection {
                    start: text_start,
                    count: text_count,
                },
            },
        )
        .collect()
}

fn bounded_layout() -> NativePageLayout {
    NativePageLayout {
        text_length_utf16: 3,
        lines: vec![
            NativePageLine {
                background: [0.0, 1.0, 10.0, 10.0],
                top: 1.0,
                source_inclusive_utf16: [0, 0],
            },
            NativePageLine {
                background: [0.0, 10.0, 10.0, 19.0],
                top: 10.0,
                source_inclusive_utf16: [1, 2],
            },
        ],
        first_empty: [0.0; 4],
        default_cursor: [0.0; 4],
        invalid_background: [0.0; 4],
    }
}

#[test]
fn page_boundary_is_sensitive_to_one_float_step() {
    let mut layout = bounded_layout();
    let page = Some(NativePageRecord {
        cumulative_y: 20,
        local_bounds: [0, 0, 90, 20],
    });
    for (bottom, down) in [(20.0_f32.next_down(), false), (20.0_f32.next_up(), true)] {
        layout.lines[0].background[3] = bottom;
        assert_eq!(layout.is_down_line(page, 0), down);
        assert!(layout.is_up_line(page, 0));
    }
}

fn retained_sections() -> NativePageSections {
    section_inputs(&[[0, 2], [1, 1], [2, 0]], &[[0, 3], [1, 2], [3, 0]])
}

#[test]
fn unsupported_page_and_owner_inputs_leave_retained_sections_unchanged() {
    let page = NativePageRecord {
        cumulative_y: 0,
        local_bounds: [0, 0, 90, 20],
    };
    for invalid in 0..8 {
        let mut layout = bounded_layout();
        let mut page = page;
        let mut first_page = 0;
        let mut sections = retained_sections();
        match invalid {
            0 => page.cumulative_y = -1,
            1 => first_page = 2,
            2 => layout.lines[1].source_inclusive_utf16 = [1, 3],
            3 => {
                layout.lines[0].source_inclusive_utf16 = [2, 2];
                layout.lines[1].source_inclusive_utf16 = [0, 0];
            }
            4 => layout.lines[0].background[1] = f32::NAN,
            5 => {
                first_page = 1;
                sections[0].lines = NativePageSection { start: 5, count: 5 };
            }
            6 => {
                first_page = 1;
                sections[0].lines = NativePageSection {
                    start: i32::MAX,
                    count: i32::MAX,
                };
            }
            7 => layout.invalid_background[3] = 1.0,
            _ => unreachable!(),
        }
        let before = sections.clone();
        assert!(
            layout
                .update_sections(Some(&[page]), first_page, &mut sections)
                .is_err(),
            "invalid {invalid}"
        );
        assert_eq!(sections, before, "invalid {invalid}");
    }
}

#[test]
fn producer_certificate_rejects_unsupported_source_without_mutating_it() {
    let text = "AV abc";
    let fonts = FontBook::default();
    let baseline = content(text);
    let settings = TextSettings::resolved();
    let styled = StyledText::new(&baseline, TextContext::Flow, settings);
    let renderer = TextRenderer::new(settings, &fonts);
    let layout = layout_table_cell_text(
        &styled,
        TextFrame {
            bbox: BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: 90.0,
                y_max: 1000.0,
            },
            gravity: Some(0),
            exclusions: &[],
        },
        NativeCellTextConstraints {
            width: 90,
            height_limit: 1000.0,
        },
        RenderTheme::for_canvas(false),
        &renderer,
    )
    .unwrap();
    assert!(NativePageLayout::from_measured(&styled, &layout, 90).is_ok());
    for invalid in 0..6 {
        let mut content = content(text);
        match invalid {
            0 => content.text = "AV\tbc".into(),
            1 => content.text = "AV😀".into(),
            2 => content.text = "AV\0".into(),
            3 => content.font_size = Some(24.0),
            4 => content.margins = Some([0.0, f32::INFINITY, 0.0, 0.0]),
            5 => content.rotation_degrees = Some(90.0),
            _ => unreachable!(),
        }
        let before = serde_json::to_value(&content).unwrap();
        let settings = TextSettings::resolved();
        let styled = StyledText::new(&content, TextContext::Flow, settings);
        assert!(matches!(
            NativePageLayout::from_measured(&styled, &layout, 90),
            Err(NativePageIndexUnavailable::OutsideCertificate)
        ));
        assert_eq!(serde_json::to_value(&content).unwrap(), before);
    }
    let placed = StyledText::new(&baseline, TextContext::Placed, settings);
    assert!(matches!(
        NativePageLayout::from_measured(&placed, &layout, 90),
        Err(NativePageIndexUnavailable::OutsideCertificate)
    ));
    assert!(matches!(
        NativePageLayout::from_measured(&styled, &layout, 20),
        Err(NativePageIndexUnavailable::OutsideCertificate)
    ));
}

#[test]
fn measured_line_selection_preserves_absent_and_exhausted_sections() {
    let absent = NativePageLineRange::new(NativePageSection::ABSENT, 3).unwrap();
    let exhausted = NativePageLineRange::new(NativePageSection { start: 3, count: 0 }, 3).unwrap();
    let overlapping =
        NativePageLineRange::new(NativePageSection { start: 1, count: 2 }, 3).unwrap();
    for line in 0..4 {
        assert!(!absent.contains(line));
        assert!(!exhausted.contains(line));
        assert_eq!(overlapping.contains(line), (1..3).contains(&line));
    }
    for invalid in [
        [-2, 0],
        [-1, 1],
        [0, -1],
        [2, 2],
        [4, 0],
        [i32::MAX, i32::MAX],
    ] {
        assert_eq!(
            NativePageLineRange::new(
                NativePageSection {
                    start: invalid[0],
                    count: invalid[1]
                },
                3
            ),
            Err(NativePageIndexUnavailable::InvalidLines)
        );
    }
    assert_eq!(
        NativePageLineRange::new(NativePageSection { start: 0, count: 1 }, 0),
        Err(NativePageIndexUnavailable::InvalidLines)
    );
    assert!(!NativePageLineRange::EMPTY.contains(0));
}

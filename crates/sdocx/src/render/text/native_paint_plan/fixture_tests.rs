use super::test_support::cell_text;
use super::*;
use crate::fonts::FontBook;
use crate::render::text::{
    NativeCellTextConstraints, TextContext, TextFrame, TextRenderer, TextSettings,
    layout_table_cell_text,
};
use crate::{BoundingBox, RichTextBox, RichTextParagraph, RichTextParagraphType};

fn prepare_content(
    content: &RichTextBox,
    width: i32,
    fonts: &FontBook,
) -> Result<NativePaintPlan, NativePaintPlanUnavailable> {
    let settings = TextSettings::resolved();
    let styled = StyledText::new(content, TextContext::Flow, settings);
    let renderer = TextRenderer::new(settings, fonts);
    let theme = RenderTheme::for_canvas(false);
    let layout = layout_table_cell_text(
        &styled,
        TextFrame {
            bbox: BoundingBox {
                x_min: 0.0,
                y_min: 0.0,
                x_max: f64::from(width),
                y_max: 1000.0,
            },
            gravity: Some(0),
            exclusions: &[],
        },
        NativeCellTextConstraints {
            width,
            height_limit: 1000.0,
        },
        theme,
        &renderer,
    )
    .expect("supported cell layout");
    native_paint_plan(&styled, &layout, theme)
}

#[test]
fn combining_marks_preserve_native_geometry_and_source_ownership() {
    let source = cell_text("ÁB", 17.0);
    let plan = prepare_content(&source, 0, &FontBook::default()).unwrap();
    assert_eq!(plan.source.as_ref(), "ÁB");
    assert_eq!(plan.translation, [0.; 2]);
    assert_eq!(plan.paragraphs.len(), 1);
    assert_eq!(plan.paragraphs[0].inverse_logical_map_utf16, [0, 1, 2]);
    let [run] = plan.runs.as_slice() else {
        panic!("expected one native run")
    };
    assert_eq!(run.source.utf16(), &(0..3));
    assert_eq!(
        run.glyphs.iter().map(|g| g.glyph_id).collect::<Vec<_>>(),
        [2282, 39]
    );
    assert_eq!(run.glyphs[0].source.utf16(), &(0..2));
    assert_eq!(run.glyphs[1].source.utf16(), &(2..3));
    assert_eq!(run.origin.map(f32::to_bits), [1042871808, 1099431936]);
    assert_eq!(
        run.glyphs[1].origin.map(f32::to_bits),
        [1093932156, 1099431936]
    );
    assert_eq!(
        run.ink.0.map(f32::to_bits),
        [1053441423, 1071057472, 1101468796, 1099431936]
    );
    assert_eq!(
        run.layout.0.map(f32::to_bits),
        [1042871808, 0, 1101966869, 1102551450]
    );
    assert_eq!(
        (run.foreground, run.style_bits, run.background),
        (0xff252525, 0, 0)
    );
}

#[test]
fn newline_only_produces_two_source_maps_without_paint() {
    let plan = prepare_content(&cell_text("\n", 17.), 80, &FontBook::default()).unwrap();
    assert!(plan.runs.is_empty());
    assert_eq!(plan.paragraphs.len(), 2);
    assert_eq!(plan.paragraphs[0].source.utf16(), &(0..0));
    assert!(plan.paragraphs[0].inverse_logical_map_utf16.is_empty());
    assert_eq!(plan.paragraphs[1].source.utf16(), &(0..1));
    assert_eq!(plan.paragraphs[1].inverse_logical_map_utf16, [0]);
}

#[test]
fn uncertified_runs_report_the_native_fallback_reason() {
    let fonts = FontBook::default();
    for (text, width, reason) in [
        ("", 0, "empty source"),
        ("A😀éB", 25, "layout"),
        ("AV\tabc\nTo", 60, "layout"),
        ("AV אב", 90, "layout"),
        ("AV بَ A̧B", 25, "layout"),
    ] {
        assert!(
            matches!(prepare_content(&cell_text(text,17.),width,&fonts),Err(NativePaintPlanUnavailable::OutsideCertificate(actual)) if actual==reason),
            "{text:?}"
        );
    }
}

#[test]
fn checked_none_bullet_requires_compatibility_paint_without_invalidating_layout() {
    let fonts = FontBook::default();
    let mut content = cell_text("AV", 17.);
    content.paragraphs.push(RichTextParagraph {
        kind: RichTextParagraphType::Bullet,
        start_paragraph: 0,
        end_paragraph: 1,
        payload: [0_u32.to_le_bytes(); 4].concat(),
    });
    let plan = prepare_content(&content, 0, &fonts).unwrap();
    assert_eq!(plan.runs.len(), 1);
    assert_eq!(plan.runs[0].glyphs.len(), 2);
    content.paragraphs.last_mut().unwrap().payload[8..12].copy_from_slice(&1_u32.to_le_bytes());
    assert!(matches!(
        prepare_content(&content, 0, &fonts),
        Err(NativePaintPlanUnavailable::OutsideCertificate("layout"))
    ));
}

use super::*;
use crate::fonts::FontBook;
use crate::render::text::{TextContext, TextSettings};

#[test]
fn automatic_cell_measurement_reuses_native_advances_and_margins() {
    let fonts = FontBook::default();
    let settings = TextSettings::resolved();
    let mut content = super::super::tests::text("AV abc");
    content.font_size = Some(17.0);
    content.margins = Some([1.25, 2.5, 3.75, 4.5]);
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let renderer = TextRenderer::new(settings, &fonts);
    let wrapper = ParagraphWrapper::new(
        &styled,
        0..6,
        ParagraphMeasurementWidth::Automatic {
            insets: [1.25, 3.75],
        },
        RenderTheme::for_canvas(false),
        None,
        &renderer,
        ObjectMeasurementContext::Frame,
    )
    .unwrap();
    assert_eq!(wrapper.measurement_width(), 54.0);
    let slots = wrapper.native_slots.as_ref().unwrap();
    assert_eq!(
        slots
            .entries
            .iter()
            .map(|slot| slot.advance.to_bits())
            .collect::<Vec<_>>(),
        [
            1_093_001_871,
            1_093_476_024,
            1_082_570_834,
            1_091_829_760,
            1_092_133_847,
            1_091_462_758
        ]
    );
}

#[test]
fn table_layout_retains_captured_combining_alignment_before_world_translation() {
    use super::super::super::layout::{
        NativeCellTextConstraints, TextFrame, layout_flow_text, layout_table_cell_text,
    };
    let x_positions = [1_042_871_808_u32, 1_093_932_156, 1_093_932_156].map(f32::from_bits);
    let fonts = FontBook::default();
    let settings = TextSettings::resolved();
    let mut content = super::super::tests::text("A\u{301}B");
    content.font_size = Some(17.0);
    content.paragraphs.push(crate::RichTextParagraph {
        kind: crate::RichTextParagraphType::Alignment,
        start_paragraph: 0,
        end_paragraph: 1,
        payload: 2_u32.to_le_bytes().to_vec(),
    });
    let before = content.clone();
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let renderer = TextRenderer::new(settings, &fonts);
    let layout = layout_table_cell_text(
        &styled,
        TextFrame {
            bbox: crate::BoundingBox {
                x_max: 100.0,
                y_max: 100.0,
                ..Default::default()
            },
            gravity: None,
            exclusions: &[],
        },
        NativeCellTextConstraints {
            width: 0,
            height_limit: f32::MAX,
        },
        RenderTheme::for_canvas(false),
        &renderer,
    )
    .unwrap();
    assert_eq!(layout.lines.len(), 1);
    let line = &layout.lines[0];
    assert_eq!(line.x, f64::from(x_positions[0]));
    assert_eq!(line.alignment, None);
    for (index, placement) in line.line.placements.iter().enumerate() {
        let owner = styled
            .index
            .char_to_utf16(placement.cluster.source.start)
            .unwrap() as usize;
        let expected = f64::from(x_positions[owner]);
        assert_eq!(line.x + placement.x, expected);
        assert_eq!(
            line.x + line.line.text_position(index, true).unwrap().x,
            expected
        );
    }
    let generic = layout_flow_text(
        &styled,
        TextFrame {
            bbox: crate::BoundingBox {
                x_max: 22.0,
                y_max: 100.0,
                ..Default::default()
            },
            gravity: None,
            exclusions: &[],
        },
        RenderTheme::for_canvas(false),
        &renderer,
    );
    let generic = &generic.lines[0];
    assert_eq!(generic.alignment, Some(crate::ParagraphAlignment::Center));
    assert_eq!(generic.line.placements[0].x, 0.0);
    assert_eq!(
        super::super::super::line_alignment_offset(
            generic.line.advance,
            generic.width,
            generic.alignment
        ),
        f64::from(f32::from_bits(1_042_871_744))
    );
    assert_eq!(content, before);
}

#[test]
fn constrained_zero_width_keeps_emergency_wrapping_separate_from_automatic_measurement() {
    let fonts = FontBook::default();
    let settings = TextSettings::resolved();
    let mut content = super::super::tests::text("AV");
    content.font_size = Some(17.0);
    let styled = StyledText::new(&content, TextContext::Flow, settings);
    let renderer = TextRenderer::new(settings, &fonts);
    let mut wrapper = ParagraphWrapper::new(
        &styled,
        0..2,
        ParagraphMeasurementWidth::Constrained(0.0),
        RenderTheme::for_canvas(false),
        None,
        &renderer,
        ObjectMeasurementContext::Frame,
    )
    .unwrap();
    assert_eq!(wrapper.measurement_width(), 0.0);
    assert_eq!(
        wrapper.candidate(0.0, |_| {}).unwrap().unwrap().source,
        0..1
    );
    wrapper.commit(1);
    assert_eq!(
        wrapper.candidate(0.0, |_| {}).unwrap().unwrap().source,
        1..2
    );
}

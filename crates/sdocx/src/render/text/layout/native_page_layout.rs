use super::super::native_page_index::{NativePageIndexUnavailable, NativePageLayout};
use super::*;

pub(in crate::render) fn layout_native_page_text(
    styled: &StyledText<'_>,
    frame: TextFrame<'_>,
    theme: RenderTheme,
    renderer: &TextRenderer<'_>,
) -> (
    TextLayout,
    Result<NativePageLayout, NativePageIndexUnavailable>,
) {
    layout_native_page_text_profile(styled, frame, theme, renderer, false)
}

pub(in crate::render) fn layout_native_paper_text(
    styled: &StyledText<'_>,
    frame: TextFrame<'_>,
    theme: RenderTheme,
    renderer: &TextRenderer<'_>,
) -> (
    TextLayout,
    Result<NativePageLayout, NativePageIndexUnavailable>,
) {
    let settings = super::super::super::TextSettings {
        paper_indent_placement: true,
        unscaled_implicit_caret: styled.settings.scale == 3.0
            && styled.text_box.font_size.is_none()
            && styled.text_box.spans.is_empty()
            && !matches!(styled.text_box.paragraphs.as_slice(), [p]
                if p.kind == crate::RichTextParagraphType::IndentLevel
                    && p.start_paragraph == 0 && p.end_paragraph == 1
                    && p.payload == [1, 0, 0, 0, 1, 0, 0, 0]),
        ..styled.settings
    };
    let paper_styled = StyledText::new(styled.text_box, styled.context(), settings);
    if checked_width(&paper_styled, &frame, true).is_err() {
        return layout_native_page_text_profile(styled, frame, theme, renderer, true);
    }
    let result =
        layout_native_page_text_profile(&paper_styled, frame.clone(), theme, renderer, true);
    if result.1.is_err() {
        return layout_native_page_text_profile(styled, frame, theme, renderer, true);
    }
    result
}

fn layout_native_page_text_profile(
    styled: &StyledText<'_>,
    frame: TextFrame<'_>,
    theme: RenderTheme,
    renderer: &TextRenderer<'_>,
    paper: bool,
) -> (
    TextLayout,
    Result<NativePageLayout, NativePageIndexUnavailable>,
) {
    let width = checked_width(styled, &frame, paper);
    let width = match width {
        Ok(width) => width,
        Err(error) => {
            return (
                layout_capture_text(styled, frame, theme, renderer),
                Err(error),
            );
        }
    };
    let Ok(mut layout) = try_layout_text_with_context(
        styled,
        frame.clone(),
        theme,
        renderer,
        LayoutContext::Capture,
        None,
        Some(NativeCellMeasurement {
            width: NativeCellMeasurementWidth::Fixed(width),
            height_limit: f32::INFINITY,
        }),
    ) else {
        return (
            layout_capture_text(styled, frame, theme, renderer),
            Err(NativePageIndexUnavailable::OutsideCertificate),
        );
    };
    let page_layout = if paper {
        NativePageLayout::from_measured_profile(styled, &layout, width, true)
    } else {
        NativePageLayout::from_measured(styled, &layout, width)
    };
    layout.native_frame = None;
    (layout, page_layout)
}

fn checked_width(
    styled: &StyledText<'_>,
    frame: &TextFrame<'_>,
    paper: bool,
) -> Result<i32, NativePageIndexUnavailable> {
    use NativePageIndexUnavailable as Error;
    if frame.bbox.x_min != 0.0
        || frame.bbox.y_min != 0.0
        || frame.bbox.y_max != 0.0
        || frame.gravity.is_some_and(|gravity| gravity != 0)
        || !frame.exclusions.is_empty()
        || !frame.bbox.x_max.is_finite()
        || frame.bbox.x_max <= 0.0
        || frame.bbox.x_max >= f64::from(i32::MAX)
        || frame.bbox.x_max.fract() != 0.0
        || styled
            .text_box
            .margins
            .is_some_and(|margins| margins != [0.0; 4])
    {
        return Err(Error::OutsideCertificate);
    }
    let width = frame.bbox.x_max as i32;
    NativePageLayout::checked_source_length(styled, width, paper)?;
    Ok(width)
}

#[cfg(all(test, feature = "serde"))]
mod tests;

#[cfg(all(test, feature = "serde", feature = "pdf"))]
mod indent_capture_tests;

#![allow(
    dead_code,
    reason = "Integration targets use different rendering helpers."
)]

use sdocx::{Document, LayoutDocument, RenderOptions, RenderedPage, fonts::FontBook};

pub fn render(
    doc: &Document,
    layout: &LayoutDocument,
    page_index: usize,
    replay: bool,
    fonts: &FontBook,
) -> RenderedPage {
    let options = RenderOptions::default();
    let page = if replay {
        sdocx::render_layout_page_replay_svg_with_fonts(doc, layout, page_index, &options, fonts)
    } else {
        sdocx::render_layout_page_svg_with_fonts(doc, layout, page_index, &options, fonts)
    };
    page.unwrap()
}

pub fn preview_and_replay(doc: &Document) -> [RenderedPage; 2] {
    let layout = sdocx::layout_document(doc);
    let options = RenderOptions::default();
    [
        sdocx::render_layout_page_svg(doc, &layout, 0, &options).unwrap(),
        sdocx::render_layout_page_replay_svg(doc, &layout, 0, &options).unwrap(),
    ]
}

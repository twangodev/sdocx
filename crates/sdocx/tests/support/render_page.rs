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

use resvg::usvg;
use sdocx::fonts::{FontBook, fontdb};

#[cfg(feature = "pdf")]
fn font_resolver(database: &fontdb::Database) -> usvg::FontResolver<'static> {
    sdocx::fonts::svg_font_resolver(database)
}

#[cfg(not(feature = "pdf"))]
fn font_resolver(database: &fontdb::Database) -> usvg::FontResolver<'static> {
    let families = sdocx::fonts::SvgFontFamilies::new(database);
    let default_selector = usvg::FontResolver::default_font_selector();
    usvg::FontResolver {
        select_font: Box::new(move |font, database| {
            if let Some(usvg::FontFamily::Named(family)) = font.families().first()
                && let Some(id) = families.resolve(family)
            {
                return Some(id);
            }
            default_selector(font, database)
        }),
        ..Default::default()
    }
}

pub fn for_each_glyph(
    svg: &str,
    fonts: &FontBook,
    mut visit: impl FnMut(&usvg::Text, &usvg::layout::PositionedGlyph),
) {
    let database = fonts.database();
    let options = usvg::Options {
        font_resolver: font_resolver(&database),
        fontdb: database,
        ..Default::default()
    };
    let tree = usvg::Tree::from_str(svg, &options).unwrap();
    visit_group(tree.root(), &mut visit);
}

fn visit_group(
    group: &usvg::Group,
    visit: &mut impl FnMut(&usvg::Text, &usvg::layout::PositionedGlyph),
) {
    for node in group.children() {
        match node {
            usvg::Node::Group(group) => visit_group(group, visit),
            usvg::Node::Text(text) => {
                for span in text.layouted() {
                    for glyph in &span.positioned_glyphs {
                        visit(text, glyph);
                    }
                }
            }
            _ => {}
        }
    }
}

#![cfg(feature = "render")]

#[path = "support/list_marker.rs"]
mod list_marker;

use sdocx::Document;

fn document(default_width: u32, left: u32, marker: u32, indent: u32) -> Document {
    list_marker::document(
        "flow-marker",
        default_width,
        left,
        [marker, 1, 0, 1],
        Some(indent),
    )
}

fn assert_item_position(doc: &Document, expected: f64) {
    let layout = sdocx::layout_document(doc);
    for page in [
        sdocx::render_layout_page_svg(doc, &layout, 0, &Default::default()).unwrap(),
        sdocx::render_layout_page_replay_svg(doc, &layout, 0, &Default::default()).unwrap(),
    ] {
        let xml = roxmltree::Document::parse(&page.svg).unwrap();
        let spans = xml
            .descendants()
            .filter(|node| node.has_tag_name("tspan") && node.text() == Some("item"))
            .collect::<Vec<_>>();
        assert_eq!(spans.len(), 1);
        let item = spans[0];
        assert_eq!(item.text(), Some("item"));
        let x = item
            .attribute("x")
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert_eq!(x, expected);
        assert!(page.object_diagnostics.is_empty());
    }
}

#[test]
fn all_four_point_markers_reserve_the_native_density_scaled_button_and_gap() {
    // Native point marker constants: logical button20 and right gap6.
    for marker in [8, 9, 11, 12] {
        for (default_width, expected) in [(360, 36.0), (720, 62.0), (1080, 88.0)] {
            assert_item_position(&document(default_width, 10, marker, 0), expected);
        }
    }
}

#[test]
fn odd_and_even_indents_keep_the_same_point_marker_reservation() {
    for marker in [8, 9, 11, 12] {
        for (default_width, odd, even) in
            [(360, 52.0, 68.0), (720, 94.0, 126.0), (1080, 136.0, 184.0)]
        {
            assert_item_position(&document(default_width, 10, marker, 1), odd);
            assert_item_position(&document(default_width, 10, marker, 2), even);
        }
    }
}

#[test]
fn native_density_three_body_padding_places_point_list_text_at_126() {
    assert_item_position(&document(1080, 48, 8, 0), 126.0);
}

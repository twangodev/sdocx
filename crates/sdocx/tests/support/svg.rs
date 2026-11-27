#[allow(dead_code)]
pub fn assert_svg_element(svg: &str, tag: &str, attributes: &[(&str, &str)]) {
    let document = roxmltree::Document::parse(svg).unwrap();
    assert!(
        document.descendants().any(|node| node.has_tag_name(tag)
            && attributes
                .iter()
                .all(|(name, value)| node.attribute(*name) == Some(*value))),
        "missing {tag} with {attributes:?} in {svg}"
    );
}

#[allow(dead_code)]
pub fn svg_path_commands(svg: &str, attribute: &str, value: &str) -> Vec<svgtypes::PathSegment> {
    let document = roxmltree::Document::parse(svg).unwrap();
    let node = document
        .descendants()
        .find(|node| node.has_tag_name("path") && node.attribute(attribute) == Some(value))
        .unwrap();
    svgtypes::PathParser::from(node.attribute("d").unwrap())
        .map(Result::unwrap)
        .collect()
}

/// Read the first x and y values with immediate-parent fallback per axis,
/// then apply transform attributes from the node outward.
#[allow(dead_code)]
pub fn svg_position(node: roxmltree::Node<'_, '_>) -> (f64, f64) {
    let coordinate = |attribute| {
        node.attribute(attribute)
            .or_else(|| node.parent().unwrap().attribute(attribute))
            .unwrap()
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap()
    };
    let mut point = (coordinate("x"), coordinate("y"));
    for ancestor in node.ancestors() {
        if let Some(transform) = ancestor.attribute("transform") {
            let transform: svgtypes::Transform = transform.parse().unwrap();
            point = (
                transform.a * point.0 + transform.c * point.1 + transform.e,
                transform.b * point.0 + transform.d * point.1 + transform.f,
            );
        }
    }
    point
}

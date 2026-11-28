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

fn first_number(value: &str) -> f64 {
    value.split_whitespace().next().unwrap().parse().unwrap()
}

pub fn node_or_parent_number(node: roxmltree::Node<'_, '_>, name: &str) -> f64 {
    first_number(
        node.attribute(name)
            .or_else(|| node.parent().unwrap().attribute(name))
            .unwrap(),
    )
}

pub fn inherited_number(node: roxmltree::Node<'_, '_>, name: &str) -> f64 {
    first_number(
        node.ancestors()
            .find_map(|ancestor| ancestor.attribute(name))
            .unwrap(),
    )
}

#[allow(dead_code)]
pub fn svg_position(node: roxmltree::Node<'_, '_>) -> (f64, f64) {
    transformed_point(
        node,
        (
            node_or_parent_number(node, "x"),
            node_or_parent_number(node, "y"),
        ),
    )
}

#[allow(dead_code)]
pub fn inherited_position(node: roxmltree::Node<'_, '_>) -> (f64, f64) {
    transformed_point(
        node,
        (inherited_number(node, "x"), inherited_number(node, "y")),
    )
}

pub fn transformed_point(node: roxmltree::Node<'_, '_>, mut point: (f64, f64)) -> (f64, f64) {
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

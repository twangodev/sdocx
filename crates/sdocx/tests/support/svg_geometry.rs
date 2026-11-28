#![allow(dead_code)] // Each integration test uses a subset of the coordinate probes.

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

pub fn svg_position(node: roxmltree::Node<'_, '_>) -> (f64, f64) {
    transformed_point(
        node,
        (
            node_or_parent_number(node, "x"),
            node_or_parent_number(node, "y"),
        ),
    )
}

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

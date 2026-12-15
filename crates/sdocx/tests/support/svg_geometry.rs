#![allow(dead_code, reason = "Integration targets use different SVG probes.")]

pub fn svg_text(svg: &str) -> String {
    tspan_text(&roxmltree::Document::parse(svg).unwrap())
}

pub fn tspan_text(xml: &roxmltree::Document<'_>) -> String {
    xml.descendants()
        .filter(|node| node.has_tag_name("tspan"))
        .filter_map(|node| node.text())
        .collect()
}

fn first_number(value: &str) -> f64 {
    svgtypes::NumberListParser::from(value)
        .next()
        .unwrap()
        .unwrap()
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

fn ancestor_transforms(node: roxmltree::Node<'_, '_>) -> impl Iterator<Item = svgtypes::Transform> {
    node.ancestors()
        .filter_map(|ancestor| ancestor.attribute("transform"))
        .map(|transform| transform.parse().unwrap())
}

pub fn transformed_point(node: roxmltree::Node<'_, '_>, mut point: (f64, f64)) -> (f64, f64) {
    for transform in ancestor_transforms(node) {
        point = (
            transform.a * point.0 + transform.c * point.1 + transform.e,
            transform.b * point.0 + transform.d * point.1 + transform.f,
        );
    }
    point
}

#[derive(Debug)]
pub struct SvgTextLine {
    pub source: String,
    // Per-glyph positions can override the line anchor on the <text> element.
    pub local_anchor_x: f64,
    pub local_baseline: (f64, f64),
    pub transformed_baseline: (f64, f64),
    pub baseline_direction: (f64, f64),
    pub local_font_size: Option<f64>,
}

pub fn read_text_lines(svg: &str) -> Vec<SvgTextLine> {
    let xml = roxmltree::Document::parse(svg).unwrap();
    xml.descendants()
        .filter(|node| node.has_tag_name("text"))
        .map(|line| {
            let mut text = line.descendants().filter(roxmltree::Node::is_text);
            let first = text.next();
            let text_element = first.and_then(|node| node.parent()).unwrap_or(line);
            let coordinate = |name| {
                text_element
                    .ancestors()
                    .take_while(|ancestor| *ancestor != line)
                    .find_map(|ancestor| ancestor.attribute(name))
                    .or_else(|| line.attribute(name))
                    .map_or(0.0, first_number)
            };
            let local_baseline = (coordinate("x"), coordinate("y"));
            let transformed_baseline = transformed_point(text_element, local_baseline);
            let baseline_direction =
                ancestor_transforms(text_element).fold((1.0, 0.0), |(x, y), transform| {
                    (
                        transform.a * x + transform.c * y,
                        transform.b * x + transform.d * y,
                    )
                });
            SvgTextLine {
                source: first
                    .into_iter()
                    .chain(text)
                    .map(|node| node.text().unwrap())
                    .collect(),
                local_anchor_x: line.attribute("x").map_or(0.0, first_number),
                local_baseline,
                transformed_baseline,
                baseline_direction,
                local_font_size: text_element
                    .ancestors()
                    .find_map(|ancestor| ancestor.attribute("font-size"))
                    .map(first_number),
            }
        })
        .collect()
}

impl SvgTextLine {
    pub fn assert_rotated_baseline(
        &self,
        local_baseline: (f64, f64),
        degrees: f64,
        pivot: (f64, f64),
    ) {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (x, y) = (local_baseline.0 - pivot.0, local_baseline.1 - pivot.1);
        let rotated_baseline = (pivot.0 + cos * x - sin * y, pivot.1 + sin * x + cos * y);
        for (label, actual, expected) in [
            ("local baseline", self.local_baseline, local_baseline),
            (
                "transformed baseline",
                self.transformed_baseline,
                rotated_baseline,
            ),
            ("baseline direction", self.baseline_direction, (cos, sin)),
        ] {
            assert!(
                (actual.0 - expected.0).abs() <= 1e-4 && (actual.1 - expected.1).abs() <= 1e-4,
                "{:?}: expected {label} {expected:?}, got {actual:?}",
                self.source
            );
        }
    }
}

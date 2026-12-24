use super::{Node, Path, Polyline, decimal};

#[derive(Clone)]
pub struct Data {
    inner: svg::node::element::path::Data,
    valid: bool,
}
impl Default for Data {
    fn default() -> Self {
        Self::new()
    }
}
impl Data {
    pub fn new() -> Self {
        Self {
            inner: Default::default(),
            valid: true,
        }
    }
    fn parameters<const N: usize>(&mut self, values: [f64; N]) -> Vec<f32> {
        let values: Vec<_> = values.into_iter().map(|value| value as f32).collect();
        self.valid &= values.iter().all(|value| value.is_finite());
        values
    }
    pub fn move_to(mut self, point: (impl Into<f64>, impl Into<f64>)) -> Self {
        let values = self.parameters([point.0.into(), point.1.into()]);
        self.inner = self.inner.move_to(values);
        self
    }
    pub fn line_to(mut self, point: (impl Into<f64>, impl Into<f64>)) -> Self {
        let values = self.parameters([point.0.into(), point.1.into()]);
        self.inner = self.inner.line_to(values);
        self
    }
    pub fn horizontal_line_to(mut self, x: impl Into<f64>) -> Self {
        let values = self.parameters([x.into()]);
        self.inner = self.inner.horizontal_line_to(values);
        self
    }
    pub fn horizontal_line_by(mut self, x: impl Into<f64>) -> Self {
        let values = self.parameters([x.into()]);
        self.inner = self.inner.horizontal_line_by(values);
        self
    }
    pub fn vertical_line_by(mut self, y: impl Into<f64>) -> Self {
        let values = self.parameters([y.into()]);
        self.inner = self.inner.vertical_line_by(values);
        self
    }
    pub fn quadratic_curve_to(mut self, p: (f32, f32, f32, f32)) -> Self {
        let values = self.parameters([p.0.into(), p.1.into(), p.2.into(), p.3.into()]);
        self.inner = self.inner.quadratic_curve_to(values);
        self
    }
    pub fn quadratic_curve_by(mut self, p: (f32, f32, f32, f32)) -> Self {
        let values = self.parameters([p.0.into(), p.1.into(), p.2.into(), p.3.into()]);
        self.inner = self.inner.quadratic_curve_by(values);
        self
    }
    pub fn cubic_curve_to(mut self, p: (f32, f32, f32, f32, f32, f32)) -> Self {
        let values = self.parameters([
            p.0.into(),
            p.1.into(),
            p.2.into(),
            p.3.into(),
            p.4.into(),
            p.5.into(),
        ]);
        self.inner = self.inner.cubic_curve_to(values);
        self
    }
    pub fn elliptical_arc_by(mut self, p: (f32, f32, f32, bool, bool, f32, f32)) -> Self {
        self.valid &= p.0 >= 0. && p.1 >= 0.;
        let values = self.parameters([
            p.0.into(),
            p.1.into(),
            p.2.into(),
            u8::from(p.3).into(),
            u8::from(p.4).into(),
            p.5.into(),
            p.6.into(),
        ]);
        self.inner = self.inner.elliptical_arc_by(values);
        self
    }
    pub fn close(mut self) -> Self {
        self.inner = self.inner.close();
        self
    }
    fn text(self) -> Option<String> {
        self.valid
            .then(|| svg::node::Value::from(self.inner).into())
    }
}
impl Path {
    pub fn data(mut self, data: Data) -> Self {
        self.0.optional("d", data.text());
        self
    }
}

pub struct ReplayPath {
    data: String,
    lengths: Vec<usize>,
    valid: bool,
}
impl Default for ReplayPath {
    fn default() -> Self {
        Self {
            data: String::new(),
            lengths: Vec::new(),
            valid: true,
        }
    }
}
impl ReplayPath {
    pub fn is_empty(&self) -> bool {
        self.data.is_empty()
    }

    pub fn push(&mut self, part: Data, replay: bool) {
        if let Some(part) = part.text() {
            self.data.push_str(&part);
        } else {
            self.valid = false;
        }
        if replay {
            self.lengths.push(self.data.len());
        }
    }

    pub(in crate::render) fn bounded_contours(&mut self, replay: bool) -> BoundedContours<'_> {
        BoundedContours {
            bytes: self.data.len(),
            output: Some((self, replay)),
        }
    }
    pub fn finish(self) -> Path {
        let mut path = Path::new();
        path.0.valid = self.valid;
        path.0.attr("d", self.data);
        replay_lengths(&mut path.0, &self.lengths);
        path
    }
}

pub(in crate::render) struct BoundedContours<'a> {
    bytes: usize,
    output: Option<(&'a mut ReplayPath, bool)>,
}

impl BoundedContours<'_> {
    pub(in crate::render) fn measure() -> Self {
        Self {
            bytes: 0,
            output: None,
        }
    }

    pub(in crate::render) fn append(&mut self, contour: &str) -> Option<()> {
        const MAX_PATH_BYTES: usize = 8 * 1024 * 1024;
        let end = self.bytes.checked_add(contour.len())?;
        if end > MAX_PATH_BYTES
            || contour.is_empty()
            || !contour
                .bytes()
                .all(|byte| byte.is_ascii_digit() || b"MLZmlz.,-+ eE".contains(&byte))
        {
            return None;
        }
        self.bytes = end;
        if let Some((path, replay)) = &mut self.output {
            path.data.push_str(contour);
            if *replay {
                path.lengths.push(end);
            }
        }
        Some(())
    }

    #[cfg(test)]
    pub(in crate::render) fn serialized_len(&self) -> usize {
        self.bytes
    }
}

const POLYLINE_DECIMALS: usize = 2;

/// A closed loop still has extent. Only a path whose entire centerline
/// rounds to one SVG coordinate needs an explicit tap.
pub fn polyline_is_point(bounds: crate::BoundingBox) -> bool {
    let coincident = |min: f64, max: f64| {
        min == max || coordinate(min, POLYLINE_DECIMALS) == coordinate(max, POLYLINE_DECIMALS)
    };
    coincident(bounds.x_min, bounds.x_max) && coincident(bounds.y_min, bounds.y_max)
}

pub fn polyline(points: &[crate::Point], replay: bool) -> Polyline {
    let mut node = Polyline::new();
    let mut value = String::new();
    let mut offsets = Vec::new();
    for point in points {
        if !value.is_empty() {
            value.push(' ');
        }
        let (Some(x), Some(y)) = (
            decimal(point.x, POLYLINE_DECIMALS),
            decimal(point.y, POLYLINE_DECIMALS),
        ) else {
            node.0.valid = false;
            break;
        };
        value.push_str(&svg::node::Value::from((x.text(), y.text())));
        if replay {
            offsets.push(value.len());
        }
    }
    node.0.attr("points", value);
    replay_lengths(&mut node.0, &offsets);
    node
}
fn replay_lengths(node: &mut Node, lengths: &[usize]) {
    if !lengths.is_empty() {
        node.attr(
            "data-replay-lengths",
            lengths
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(","),
        );
    }
}

pub fn coordinate(value: f64, places: usize) -> f32 {
    decimal(value, places)
        .and_then(|value| value.text().parse().ok())
        .unwrap_or(f32::NAN)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn measured_and_emitted_contours_share_the_exact_eight_mib_limit() {
        const LIMIT: usize = 8 * 1024 * 1024;
        let almost_full = format!("M0,0{}", " ".repeat(LIMIT - 5));
        let check = |mut contours: BoundedContours<'_>| {
            assert!(contours.append("").is_none());
            assert!(contours.append("Mnan,0").is_none());
            assert!(contours.append(&almost_full).is_some());
            assert_eq!(contours.bytes, LIMIT - 1);
            assert!(contours.append("Z").is_some());
            assert!(contours.append("Z").is_none());
            assert_eq!(contours.bytes, LIMIT);
        };
        check(BoundedContours::measure());
        for replay in [false, true] {
            let mut path = ReplayPath::default();
            check(path.bounded_contours(replay));
            assert_eq!(path.data.len(), LIMIT);
            assert!(path.data.starts_with(&almost_full));
            assert!(path.data.ends_with('Z'));
            if replay {
                assert_eq!(path.lengths, [LIMIT - 1, LIMIT]);
            } else {
                assert!(path.lengths.is_empty());
            }
        }
    }
}

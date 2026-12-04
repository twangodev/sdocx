use crate::BoundingBox;

impl BoundingBox {
    pub(crate) fn union(self, other: Self) -> Self {
        Self {
            x_min: self.x_min.min(other.x_min),
            y_min: self.y_min.min(other.y_min),
            x_max: self.x_max.max(other.x_max),
            y_max: self.y_max.max(other.y_max),
        }
    }

    pub(crate) fn f32_edges(self) -> [f32; 4] {
        [self.x_min, self.y_min, self.x_max, self.y_max].map(|edge| edge as f32)
    }

    pub(super) fn from_f32_edges([x_min, y_min, x_max, y_max]: [f32; 4]) -> Self {
        Self {
            x_min: f64::from(x_min),
            y_min: f64::from(y_min),
            x_max: f64::from(x_max),
            y_max: f64::from(y_max),
        }
    }

    pub(super) fn is_finite_nonempty(self) -> bool {
        [self.x_min, self.y_min, self.x_max, self.y_max]
            .into_iter()
            .all(f64::is_finite)
            && self.x_min < self.x_max
            && self.y_min < self.y_max
    }

    pub(super) fn is_nonempty_in_f64_and_finite_in_f32(self) -> bool {
        self.x_min < self.x_max
            && self.y_min < self.y_max
            && [
                self.x_min,
                self.y_min,
                self.x_max,
                self.y_max,
                self.x_max - self.x_min,
                self.y_max - self.y_min,
            ]
            .into_iter()
            .all(|value| (value as f32).is_finite())
    }
}

/// Why shape or line geometry was not emitted during an admitted render attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum GeometryDiagnosticKind {
    InvalidPath,
    UnsupportedPath,
    UnrepresentablePath,
    InvalidGeometry,
    UnsupportedShapeTemplate,
    UnsupportedLineType,
    MissingLinePath,
}

/// A rejected shape or line, identified within its rendered backing page.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GeometryDiagnostic {
    /// Payload offset in the original page bytes; absent for constructed objects.
    pub source_offset: Option<usize>,
    pub object_uuid: String,
    pub kind: GeometryDiagnosticKind,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn positive_source_extents_can_have_coincident_f32_edges() {
        let bounds = BoundingBox {
            x_min: 16_777_216.0,
            x_max: 16_777_217.0,
            y_min: 0.0,
            y_max: f64::from_bits(1),
        };
        assert_eq!(bounds.f32_edges(), [16_777_216.0, 0.0, 16_777_216.0, 0.0]);
        assert!(bounds.is_nonempty_in_f64_and_finite_in_f32());
    }
}

//! Scalable vector contours for MagicPen GLV1 stamps.
//!
//! The polygon is a source-derived approximation of native radial coverage:
//! at canonical 1 px/source-unit scale, its area on each ray equals the
//! integral of the native linear radial field. It is not pointwise exact and
//! does not follow the native shader's scale-dependent finite 2x2 `fwidth`.

const CONTOUR_VERTICES: usize = 192;
const MAX_RECORDS: usize = 65_536;
const MAX_PATH_BYTES: usize = 8 * 1024 * 1024;

pub(crate) fn write_source_contour_path(
    records: &[[u32; 3]],
    scale: u32,
    path: &mut String,
) -> Option<()> {
    if !matches!(scale, 1 | 2 | 4) {
        return None;
    }
    if records.is_empty() || records.len() > MAX_RECORDS {
        return None;
    }

    path.clear();
    for &[x_bits, y_bits, radius_bits] in records {
        let x = f32::from_bits(x_bits) as f64;
        let y = f32::from_bits(y_bits) as f64;
        let radius = f32::from_bits(radius_bits) as f64;
        if !x.is_finite() || !y.is_finite() || !radius.is_finite() || radius < 0.0 {
            return None;
        }

        for vertex in 0..CONTOUR_VERTICES {
            let angle = 2.0 * std::f64::consts::PI * vertex as f64 / CONTOUR_VERTICES as f64;
            let (sin, cos) = angle.sin_cos();
            // Preserve the radial integral of the canonical linear coverage
            // ramp. This retains small stamps whose half-coverage contour
            // has zero area, without fitting a captured pixel boundary.
            let edge = (cos.abs() + sin.abs()) / f64::from(scale);
            let rho2 = if radius >= edge {
                radius * radius - radius * edge + edge * edge / 3.0
            } else {
                radius * radius * radius / (3.0 * edge)
            };
            let contour_radius = rho2.max(0.0).sqrt();
            let px = x + contour_radius * cos;
            let py = y + contour_radius * sin;
            if !px.is_finite() || !py.is_finite() {
                return None;
            }
            if vertex == 0 {
                use std::fmt::Write as _;
                write!(path, "M{px:.8},{py:.8}").ok()?;
            } else {
                use std::fmt::Write as _;
                write!(path, " L{px:.8},{py:.8}").ok()?;
            }
            if path.len() > MAX_PATH_BYTES {
                return None;
            }
        }
        path.push_str(" Z");
        if path.len() > MAX_PATH_BYTES {
            return None;
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_radial_sample_has_a_closed_contour_at_its_own_center() {
        let records = [[10.0, 20.0, 0.0], [3.0, 4.0, 1.0]].map(|row| row.map(f32::to_bits));
        let mut path = String::new();
        write_source_contour_path(&records, 1, &mut path).unwrap();
        let contours: Vec<_> = path.split_terminator(" Z").collect();
        assert_eq!(contours.len(), 2);
        assert!(contours[0].starts_with("M10.00000000,20.00000000 "));
        assert!(contours[1].starts_with("M3.57735027,4.00000000 "));

        write_source_contour_path(&records, 2, &mut path).unwrap();
        assert!(path.contains("M3.76376262,4.00000000 "));
    }

    #[test]
    fn invalid_records_and_unsupported_scales_reject_the_contour() {
        let mut path = String::new();
        assert!(write_source_contour_path(&[], 1, &mut path).is_none());
        for radius in [f32::NAN, -1.0] {
            assert!(write_source_contour_path(&[[0, 0, radius.to_bits()]], 1, &mut path).is_none());
        }
        assert!(write_source_contour_path(&[[0, 0, 0]], 3, &mut path).is_none());
    }
}

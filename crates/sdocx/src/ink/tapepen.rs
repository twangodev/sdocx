use super::handwriting::REFERENCE_SHORT_SIDE;
use super::path::{P, Quad};
use crate::Point;

pub(crate) const PATTERN_SIDE: usize = ((REFERENCE_SHORT_SIDE + 2) / 4) as usize;

pub(crate) fn aa_width(size: f32) -> f32 {
    let min = 6. * REFERENCE_SHORT_SIDE as f32 / 360.;
    let max = 30. * REFERENCE_SHORT_SIDE as f32 / 360.;
    let level = ((size - min) / (max - min) * 100.).round();
    if level < 2. {
        0.2
    } else if level > 99. {
        0.02
    } else {
        (level - 1.).mul_add(-0.18 / 99., 0.2)
    }
}

pub(crate) struct Stamps {
    pub(crate) centers: Vec<[f32; 2]>,
    pub(crate) sample_ends: Vec<usize>,
}

pub(crate) fn sample(points: &[Point], tolerance: f32, limit: usize) -> Option<Stamps> {
    let mut sample_ends = Vec::with_capacity(points.len());
    let centers = sample_centers(points, tolerance, limit, |end| sample_ends.push(end))?;
    Some(Stamps {
        centers,
        sample_ends,
    })
}

pub(crate) fn only_terminal_stamp(points: &[Point], tolerance: f32) -> bool {
    points.len() == 2 || sample_centers(points, tolerance, 1, |_| {}).is_some()
}

fn sample_centers(
    points: &[Point],
    tolerance: f32,
    limit: usize,
    mut end_sample: impl FnMut(usize),
) -> Option<Vec<[f32; 2]>> {
    const SPACING: f32 = 0.5;
    let (&last, moves) = points.split_last()?;
    let mut previous = P::from(*moves.first()?);
    let mut start = previous;
    let mut next = SPACING;
    let mut centers = Vec::new();
    let max_before_lift = limit.checked_sub(1)?;
    for &point in moves {
        let point = P::from(point);
        if point.sub(previous).len() >= tolerance {
            let end = previous.mid(point);
            let curve = Quad::new(start, previous, end);
            if curve.length != next {
                while next <= curve.length {
                    if centers.len() == max_before_lift {
                        return None;
                    }
                    let p = curve.at(next);
                    centers.push([p.x, p.y]);
                    next += SPACING;
                }
                next -= curve.length;
            }
            previous = point;
            start = end;
        }
        end_sample(centers.len());
    }

    let end = P::from(last);
    let length = end.sub(start).len();
    if !centers.is_empty() && length != next {
        let scale = 32767. * f32::from_bits(0x3800_00fd);
        while next <= length {
            if centers.len() == max_before_lift {
                return None;
            }
            let p = start.lerp(end, next * scale / length);
            centers.push([p.x, p.y]);
            next += SPACING;
        }
    }
    centers.push([end.x, end.y]);
    end_sample(centers.len());
    Some(centers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn antialias_width_uses_the_exact_endpoint_levels() {
        assert_eq!(aa_width(18.), 0.2);
        assert_eq!(aa_width(54.), 0.110_909_09);
        assert_eq!(aa_width(90.), 0.02);
        assert_eq!(aa_width(800.), 0.02);
    }

    #[test]
    fn saved_curve_and_terminal_line_match_native_stamp_positions() {
        let points = [(32., 32.), (42., 32.), (42., 42.), (52., 42.), (62., 32.)]
            .map(|(x, y)| Point { x, y });
        let ink = sample(&points, 0., 78).unwrap();
        assert_eq!(ink.sample_ends, [0, 10, 25, 41, 78]);
        assert_eq!(
            crate::ink::float_stream_sha256(ink.centers.into_iter().flatten()),
            "08ca1b592a32cf215078489f9319bc55313da65d508f01e8d1efcfd26e413732"
        );
        assert!(sample(&points, 0., 77).is_none());
    }

    #[test]
    fn a_terminal_event_only_connects_after_the_first_mark() {
        let p = |x| Point { x, y: 20. };
        for middle in [10., 11., 11.99] {
            let ink = sample(&[p(10.), p(middle), p(90.)], 2., 1).unwrap();
            assert_eq!(ink.centers, [[90., 20.]]);
            assert_eq!(ink.sample_ends, [0, 0, 1]);
        }
        let ink = sample(&[p(10.), p(12.), p(90.)], 2., 161).unwrap();
        assert_eq!(ink.sample_ends, [0, 2, 161]);
        assert_eq!(
            crate::ink::float_stream_sha256(ink.centers.into_iter().flatten()),
            "b7f9bc1b0ea898887f1b0a271dfc0b1b0f1ed2ddb0339fdb8b8855d1cf928bd3"
        );
    }
}

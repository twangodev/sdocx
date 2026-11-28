//! Saved-stroke sampling and Pencil3 V3 particle generation.

/// A Pencil3 V3 particle. V3 has the same packed lane count as V1, but it uses
/// a private 64-bit LCG rather than the process bionic RNG modeled below.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct V3Particle {
    pub attributes: [f32; 5],
}

/// Source-derived input shared by Pencil3 versions before their distinct
/// particle kernels consume random state or pack RTV records.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct SavedSample {
    pub(super) point: [f32; 2],
    pub(super) size: f32,
    pub(super) alpha: f32,
}

/// Per-Redraw private Pencil3 V3 random state. Native RedrawPen resets the
/// state at every draw, so this generator is deliberately independent from
/// the TYPE_3 stream and has an explicit reset operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct V3PrivateRandom {
    state: u64,
}

impl V3PrivateRandom {
    const INITIAL_STATE: u64 = 1;
    const MULTIPLIER: u64 = 0x343fd;
    const INCREMENT: u64 = 0x269ec3;

    pub(super) fn new() -> Self {
        Self {
            state: Self::INITIAL_STATE,
        }
    }

    pub(super) fn reset(&mut self) {
        self.state = Self::INITIAL_STATE;
    }

    fn advance(&mut self) -> u64 {
        self.state = self
            .state
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::INCREMENT);
        self.state
    }

    /// Build one V3 particle from actual drawPoint arguments. Native order is
    /// three LCG advances (x, y, texture row), then an RTV1 AddPoint record.
    pub(super) fn particle(&mut self, point: [f32; 2], size: f32, alpha: f32) -> V3Particle {
        let size1 = size + 1.0;
        let range = size1.mul_add(size1.min(5.0), 30.0);
        let divisor = range as u32;
        let centering = divisor as f32 / 40.0;
        let x_state = self.advance();
        let x_random = ((x_state >> 16) & 0x7fff_ffff) as u32;
        let y_state = self.advance();
        let y_random = ((y_state >> 16) & 0x7fff_ffff) as u32;
        let row_state = self.advance();
        let x = point[0] + (x_random % divisor) as f32 / 20.0 - centering;
        let y = point[1] + (y_random % divisor) as f32 / 20.0 - centering;
        let row = ((row_state >> 16) & 0xf) as f32;
        V3Particle {
            attributes: [x, y, size1 * 0.5, row, alpha],
        }
    }
}

/// Saved ObjectStroke channels. `None` is kept distinct from a present array
/// of zeroes because the native adapter passes a null getter result only for
/// an absent channel.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct SavedStroke {
    pub points: Vec<[f32; 2]>,
    pub pressures: Vec<f32>,
    pub timestamps: Vec<i32>,
    pub tilts: Option<Vec<f32>>,
    pub orientations: Option<Vec<f32>>,
    pub tool_type: i32,
    pub size: f32,
}

impl SavedStroke {
    pub(super) fn validate(&self) -> Result<(), &'static str> {
        let n = self.points.len();
        if n == 0 || self.pressures.len() != n || self.timestamps.len() != n {
            return Err("saved point, pressure and timestamp channels must be aligned");
        }
        if self.tilts.as_ref().is_some_and(|v| v.len() != n)
            || self.orientations.as_ref().is_some_and(|v| v.len() != n)
        {
            return Err("present optional channel must align with saved points");
        }
        Ok(())
    }

    fn tilt_at(&self, index: usize) -> f32 {
        self.tilts.as_ref().map_or(0.0, |v| v[index])
    }
}

// A rejected emission stops before the next RNG advance or allocation.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_sample_line_with_phase(
    start: [f32; 2],
    control: [f32; 2],
    end: [f32; 2],
    point_size: f32,
    alpha: f32,
    spacing: f32,
    initial_distance: f32,
    mut emit: impl FnMut(SavedSample) -> bool,
) -> Option<f32> {
    use super::path::{P, Quad};
    let path = Quad::new(
        P {
            x: start[0],
            y: start[1],
        },
        P {
            x: control[0],
            y: control[1],
        },
        P {
            x: end[0],
            y: end[1],
        },
    );
    if !path.length.is_finite() || !spacing.is_finite() || spacing <= 0.0 {
        return None;
    }
    let mut distance = initial_distance;
    while distance <= path.length {
        let point = path.at(distance);
        if !emit(SavedSample {
            point: [point.x, point.y],
            size: point_size,
            alpha,
        }) {
            return None;
        }
        let next = distance + spacing;
        if next <= distance {
            return None;
        }
        distance = next;
    }
    Some(distance - path.length)
}

/// Run the saved-source sampler while preserving the index of the source
/// point whose event processing emits each sample. The ordinary sampler
/// delegates here and discards the index, so particle generation stays on
/// the same arithmetic and emission path.
pub(super) fn try_sample_saved_redraw_with_source_index(
    stroke: &SavedStroke,
    mut emit: impl FnMut(usize, SavedSample) -> bool,
) -> bool {
    if stroke.points.len() < 2 {
        return true;
    }
    let pressure_for_move = |pressure: f32| {
        if pressure.is_finite() {
            pressure.min(1.0)
        } else {
            0.5
        }
    };
    let initial_pressure = if matches!(stroke.tool_type, 1 | 3) {
        0.5
    } else {
        pressure_for_move(stroke.pressures[0])
    };
    let initial_alpha = initial_pressure.clamp(0.1, 0.6) / 1.5;
    let mut point_size = stroke.size.mul_add(initial_pressure, stroke.size) * 0.5;
    let step = stroke.size * 0.08;
    let mut distance_phase = step;
    for _ in 0..7 {
        if !emit(
            0,
            SavedSample {
                point: stroke.points[0],
                size: stroke.size,
                alpha: initial_alpha,
            },
        ) {
            return false;
        }
    }

    let mut raw = stroke.points[0];
    let mut midpoint = raw;
    let mut short_segment_flag = true;
    let initial_tilt = if stroke.tilt_at(0).is_finite() {
        stroke.tilt_at(0).min(0.79)
    } else {
        0.0
    };
    let mut tilt_ring = [initial_tilt; 50];
    let mut tilt_index = 0usize;
    for index in 1..stroke.points.len() - 1 {
        let current = stroke.points[index];
        let dx = current[0] - raw[0];
        let dy = current[1] - raw[1];
        let length = dx.mul_add(dx, dy * dy).sqrt();
        // drawLine first rejects movement below member[104] * member[108]
        // (member[104] is 0.01 * base-size and member[108] is 4), then applies
        // its 50 * member[108] short-movement window. At 0x10851c the
        // integer literal 0x42480000 is loaded; 0x108520 moves it to s2 as
        // 50.0f, then 0x108524 multiplies by member[108].
        if length < step * 0.5 {
            continue;
        }
        let short = length < 4.0 * 50.0;
        if matches!(stroke.tool_type, 1 | 3) && short {
            let was_set = short_segment_flag;
            short_segment_flag = !short_segment_flag;
            if was_set {
                continue;
            }
        } else if matches!(stroke.tool_type, 1 | 3) {
            short_segment_flag = true;
        }

        let pressure = if matches!(stroke.tool_type, 1 | 3) {
            0.5
        } else {
            pressure_for_move(stroke.pressures[index])
        };
        let alpha = pressure.clamp(0.1, 0.6) / 1.5;
        distance_phase = match try_sample_line_with_phase(
            midpoint,
            raw,
            [(raw[0] + current[0]) * 0.5, (raw[1] + current[1]) * 0.5],
            point_size,
            alpha,
            step,
            distance_phase,
            |sample| emit(index, sample),
        ) {
            Some(phase) => phase,
            None => return false,
        };
        midpoint = [(raw[0] + current[0]) * 0.5, (raw[1] + current[1]) * 0.5];
        raw = current;

        let source_tilt = stroke.tilt_at(index);
        let tilt = if source_tilt.is_finite() {
            source_tilt.min(0.79)
        } else {
            0.0
        };
        tilt_ring[tilt_index] = tilt;
        tilt_index = (tilt_index + 1) % tilt_ring.len();
        let average = tilt_ring.iter().copied().sum::<f32>() / 50.0;
        let tilt_scale = if average >= 0.55 {
            // Pinned rodata 0x12b50 is one ULP above the literal 0.48f32.
            (average - 0.55) / f32::from_bits(0x3ef5_c290)
        } else {
            0.0
        };
        // Matches getPointSize(base, adjustedTilt): base * (1 + tiltScale).
        let width_bias = (-2.0f32).mul_add(tilt_scale, 1.0);
        let width_modulation = stroke.size * 3.0 * tilt_scale;
        point_size = stroke.size.mul_add(width_bias, width_modulation);
    }

    let terminal_pressure = if matches!(stroke.tool_type, 1 | 3) {
        0.5
    } else if stroke.pressures.last().copied().unwrap_or(0.5).is_finite() {
        stroke.pressures.last().copied().unwrap_or(0.5).min(1.0)
    } else {
        0.5
    };
    let terminal_alpha = terminal_pressure.clamp(0.1, 0.6) / 1.5;
    let terminal = *stroke.points.last().unwrap();
    try_sample_line_with_phase(
        midpoint,
        raw,
        terminal,
        point_size,
        terminal_alpha,
        step,
        distance_phase,
        |sample| emit(stroke.points.len() - 1, sample),
    )
    .is_some()
}

/// Compose the shared saved-source sampler with V3's private particle kernel.
/// Channel validation happens before sampling so malformed arrays cannot
/// trigger partial output or an out-of-range getter read.
pub(super) fn saved_redraw_v3_particles_with_source_ends_bounded(
    stroke: &SavedStroke,
    rng: &mut V3PrivateRandom,
    max_particles: usize,
) -> Result<(Vec<V3Particle>, Vec<usize>), &'static str> {
    saved_redraw_v3_bounded_inner(stroke, rng, max_particles, true)
        .map(|(particles, source_ends)| (particles, source_ends.expect("requested source ends")))
}

fn saved_redraw_v3_bounded_inner(
    stroke: &SavedStroke,
    rng: &mut V3PrivateRandom,
    max_particles: usize,
    retain_source_ends: bool,
) -> Result<(Vec<V3Particle>, Option<Vec<usize>>), &'static str> {
    stroke.validate()?;
    let spacing = stroke.size * 0.08;
    if !stroke.size.is_finite() || stroke.size <= 0.0 || !spacing.is_finite() || spacing <= 0.0 {
        return Err("saved pen size must produce a finite positive spacing");
    }
    if stroke.points.iter().flatten().any(|v| !v.is_finite()) {
        return Err("saved coordinates must be finite");
    }
    // Native V3 resets on every redraw. Commit that state only on success;
    // a resource rejection is an adapter failure, not a native partial redraw.
    let mut next_rng = *rng;
    next_rng.reset();
    let mut particles = Vec::new();
    let mut source_ends = retain_source_ends.then(|| vec![0; stroke.points.len()]);
    let mut next_source_end = 0;
    if !try_sample_saved_redraw_with_source_index(stroke, |source_index, sample| {
        if particles.len() == max_particles {
            return false;
        }
        if let Some(ends) = &mut source_ends {
            ends[next_source_end..source_index].fill(particles.len());
            next_source_end = source_index;
        }
        particles.push(next_rng.particle(sample.point, sample.size, sample.alpha));
        true
    }) {
        return Err("saved particle budget or finite sampling path exceeded");
    }
    if let Some(ends) = &mut source_ends {
        ends[next_source_end..].fill(particles.len());
    }
    *rng = next_rng;
    Ok((particles, source_ends))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_v1_motion_and_tilt_thresholds_bound_saved_samples() {
        for (positions, tilt, expected_count, last_half_size) in [
            (&[0., 199., 199.][..], 0., 628, None),
            (&[0., 200., 200.][..], 0., 632, None),
            (&[0., 201., 201.][..], 0., 635, None),
            (&[0., 0., 0.15, 50., 50.5][..], 0., 164, Some(2.)),
            (&[0., 0., 0.16, 50., 50.5][..], 0., 164, Some(2.5)),
            (
                &[0., 250., 500., 600.][..],
                0.79,
                1881,
                Some(f32::from_bits(0x4060_0009)),
            ),
            (&[0., 250., 500., 600.][..], 0.55, 1881, Some(2.5)),
            (
                &[0., 250., 500., 600.][..],
                0.56,
                1881,
                Some(f32::from_bits(0x4022aaa8)),
            ),
        ] {
            let stroke = SavedStroke {
                points: positions.iter().map(|&x| [x, 0.]).collect(),
                pressures: vec![0.5; positions.len()],
                timestamps: (0..positions.len() as i32).collect(),
                tilts: Some(vec![tilt; positions.len()]),
                orientations: None,
                tool_type: 1,
                size: 4.,
            };
            let mut samples = Vec::new();
            assert!(try_sample_saved_redraw_with_source_index(
                &stroke,
                |_, sample| {
                    samples.push(sample);
                    true
                }
            ));
            assert_eq!(samples.len(), expected_count);
            if let Some(native_half_size) = last_half_size {
                assert_eq!((samples.last().unwrap().size + 1.) * 0.5, native_half_size);
            }
        }
    }
    #[test]
    fn v3_sampling_commits_random_state_only_after_a_complete_redraw() {
        let mut stroke = SavedStroke {
            points: vec![[0., 0.], [10., 0.], [20., 0.], [30., 10.]],
            pressures: vec![0.25, 0.5, 0.75, 1.],
            timestamps: vec![10, 20, 30, 40],
            tilts: Some(vec![0.; 4]),
            orientations: Some(vec![0.; 4]),
            tool_type: 2,
            size: 10.,
        };
        let mut rng = V3PrivateRandom { state: 0x1234 };
        for budget in [0, 1, 6, 7, 47] {
            assert!(
                saved_redraw_v3_particles_with_source_ends_bounded(&stroke, &mut rng, budget)
                    .is_err()
            );
            assert_eq!(rng.state, 0x1234);
        }
        let first =
            saved_redraw_v3_particles_with_source_ends_bounded(&stroke, &mut rng, 48).unwrap();
        assert_eq!(first.1, [7, 13, 25, 48]);
        let final_state = rng;
        assert_eq!(
            first,
            saved_redraw_v3_particles_with_source_ends_bounded(&stroke, &mut rng, 48).unwrap()
        );
        assert_eq!(rng, final_state);
        stroke.size = 0.0001;
        stroke.points[3] = [1_000_000.; 2];
        assert!(saved_redraw_v3_particles_with_source_ends_bounded(&stroke, &mut rng, 8).is_err());
        stroke.points[0][0] = f32::NAN;
        assert_eq!(
            saved_redraw_v3_particles_with_source_ends_bounded(&stroke, &mut rng, 8),
            Err("saved coordinates must be finite")
        );
        assert_eq!(rng, final_state);
    }

    #[test]
    fn v3_particle_size_controls_match_native_addpoint_arguments() {
        for (size, expected) in [
            (
                0.0,
                [0x413d999a, 0xc0eb3333, 0x41600000, 0x3f800000, 0x3ebd70a4],
            ),
            (
                0.1,
                [0x413d999a, 0xc0eb3333, 0x41600000, 0x3f8ccccd, 0x3ebd70a4],
            ),
            (
                0.4,
                [0x413d999a, 0xc0eb3333, 0x41600000, 0x3fb33333, 0x3ebd70a4],
            ),
            (
                1.0,
                [0x413a0000, 0xc0d59999, 0x41600000, 0x40000000, 0x3ebd70a4],
            ),
            (
                3.999,
                [0x414d3333, 0xc0f26666, 0x41600000, 0x409ff7cf, 0x3ebd70a4],
            ),
            (
                4.0,
                [0x414ccccd, 0xc1033333, 0x41600000, 0x40a00000, 0x3ebd70a4],
            ),
            (
                4.001,
                [0x414ccccd, 0xc1033333, 0x41600000, 0x40a00831, 0x3ebd70a4],
            ),
            (
                10.0,
                [0x4140cccd, 0xc0fe6666, 0x41600000, 0x41300000, 0x3ebd70a4],
            ),
            (
                36.2,
                [0x410c6666, 0xc0c73333, 0x41600000, 0x4214cccd, 0x3ebd70a4],
            ),
            (
                799.0,
                [0xc2ad2666, 0xc2164ccc, 0x41600000, 0x44480000, 0x3ebd70a4],
            ),
            (
                800.0,
                [0xc2ad6666, 0x4138ccd0, 0x41600000, 0x44484000, 0x3ebd70a4],
            ),
        ] {
            let mut rng = V3PrivateRandom::new();
            let [x, y, half_size, row, alpha] =
                rng.particle([12.125, -7.375], size, 0.37).attributes;
            assert_eq!(
                [x, y, row, half_size * 2., alpha].map(f32::to_bits),
                expected,
                "size {size}"
            );
        }
    }
}

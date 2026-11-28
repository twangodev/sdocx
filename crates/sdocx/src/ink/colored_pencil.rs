//! Explicit ColoredPencil GLV4 host sampler and RTV1 raster profile.
//!
//! This reconstructs the native saved-stroke route only for the explicit
//! host profiles. The path measurement
//! uses the production SmPath `Quad`; the random sequence is the observed
//! glibc TYPE_3 host profile and does not claim Android bionic parity. Native
//! pre-jitter points and path outputs are test assertions, never sampler input.

use super::{
    path::{P, Quad},
    type3_random::Type3Random,
};

const MAX_INPUT_POINTS: usize = 4_096;
const MAX_OUTPUT_SAMPLES: usize = 65_536;

#[derive(Clone, Debug)]
struct StrokeInput {
    points: Vec<P>,
    tilts: Vec<f32>,
    orientations: Vec<f32>,
    size: f32,
    curve_enabled: bool,
    tool_type: i32,
}

#[derive(Clone, Copy, Debug)]
struct PenData {
    size: f32,
    width: i32,
    height: i32,
    spacing_extra: i32,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug)]
struct PathSample {
    distance: f32,
    point: P,
    tangent: P,
}

#[derive(Clone, Copy, Debug)]
struct DabInput {
    point: P,
    size: f32,
    angle: f32,
}

#[derive(Debug)]
struct AcceptedDab {
    row: f32,
    center: P,
}

#[derive(Debug)]
struct Dab {
    #[cfg(test)]
    seed: u32,
    #[cfg(test)]
    input: DabInput,
    accepted: Option<AcceptedDab>,
}

#[derive(Debug)]
struct Sampled {
    #[cfg(test)]
    paths: Vec<PathSample>,
    #[cfg(test)]
    dabs: Vec<Dab>,
    #[cfg(test)]
    stream: Vec<u8>,
    records: Vec<[f32; 5]>,
}

fn spacing(size: f32, pen: PenData) -> f32 {
    let minimum = pen.width.min(pen.height);
    let density = if minimum == 0 {
        1.0
    } else {
        minimum as f32 / 360.0
    };
    let time = 30.0 / ((pen.spacing_extra as f32 + 45.0) * 1.3);
    let density_factor = 60.0 / density;
    let repeat = time * density_factor;
    (size * 0.08) * repeat
}

// drawLine explicitly selects zero when tilt <= its 0.65 threshold (AArch64
// fcsel at RVA 0x2ae38); it loads selected pen size into S4 afterward. The
// fixture checks both the exact 0.65 threshold and the higher 0.79 branch.
fn line_size(size: f32, tilt: f32) -> f32 {
    let adjustment = if tilt > 0.65 { tilt - 0.65 } else { 0.0 };
    let base = adjustment.mul_add(85.5, size);
    (size * 17.0).mul_add(adjustment, base)
}

fn rotate(candidate: P, center: P, angle: f32) -> P {
    let angle = angle as f64;
    // The exact native-stream tests check this portable pinned libm profile.
    // Do not substitute fitted ULP adjustments if another angle differs.
    let sin = libm::sin(angle);
    let cos = libm::cos(angle);
    let dx = (candidate.x - center.x) as f64;
    let dy = (candidate.y - center.y) as f64;
    let x_delta = dx.mul_add(cos, -(sin * dy)) as f32;
    let y_delta = dx.mul_add(sin, cos * dy) as f32;
    P {
        x: center.x + x_delta,
        y: center.y + y_delta,
    }
}

fn draw_point(input: DabInput, _seed: u32, rng: &mut Type3Random) -> Dab {
    let dab_size = input.size.max(2.0);
    let r0 = rng.next();
    let r1 = rng.next();
    let r2 = rng.next();
    let sign_bits = r0 & 0x8000_0001;
    let mut x_magnitude = r1 & 1;
    if (r1 as i32) < 0 {
        x_magnitude = x_magnitude.wrapping_neg();
    }
    let x_delta = if sign_bits == 1 {
        x_magnitude as f32
    } else {
        -(x_magnitude as f32)
    };
    let half = dab_size * 0.5;
    let y_divisor = (dab_size - half + 1.0) as u32;
    assert_ne!(y_divisor, 0);
    let candidate = P {
        x: input.point.x + x_delta,
        y: input.point.y + (r2 % y_divisor) as f32,
    };
    let dx = input.point.x - candidate.x;
    let dy = input.point.y - candidate.y;
    let radius = dx.mul_add(dx, dy * dy).sqrt();
    if radius > half {
        return Dab {
            #[cfg(test)]
            seed: _seed,
            #[cfg(test)]
            input,
            accepted: None,
        };
    }
    let row = (rng.next() % 3) as f32;
    let center = rotate(candidate, input.point, input.angle);
    Dab {
        #[cfg(test)]
        seed: _seed,
        #[cfg(test)]
        input,
        accepted: Some(AcceptedDab { row, center }),
    }
}

fn next_seed(seed: u32) -> u32 {
    if (seed as i32) >= 10_000_000 {
        0
    } else {
        seed.wrapping_add(1)
    }
}

#[derive(Clone, Copy, Debug)]
enum SampleError {
    ChannelAlignment,
    InputProfile,
    InvalidSize,
    NonfiniteChannel,
    PenDataProfile,
    DabLimit,
    NonfiniteDabSize,
    InvalidSpacing,
    NonfiniteCurve,
    PathLimit,
    SpacingNoProgress,
}

impl SampleError {
    fn message(self) -> &'static str {
        match self {
            Self::ChannelAlignment => {
                "point, tilt, and orientation channels must align within the input limit"
            }
            Self::InputProfile => "sampler is scoped to curve-enabled tool-type-2 strokes",
            Self::InvalidSize => {
                "style and selected PenData sizes must be finite; selected size must be positive"
            }
            Self::NonfiniteChannel => "point, tilt, and orientation channels must be finite",
            Self::PenDataProfile => "PenData profile is outside the bounded captured range",
            Self::DabLimit => "Colored Pencil output sample limit exceeded",
            Self::NonfiniteDabSize => "nonfinite ColoredPencil derived dab size",
            Self::InvalidSpacing => "Colored Pencil spacing step must be finite and positive",
            Self::NonfiniteCurve => "Colored Pencil curve length must be finite",
            Self::PathLimit => "Colored Pencil path sample limit exceeded",
            Self::SpacingNoProgress => "Colored Pencil spacing step does not make finite progress",
        }
    }
}

fn sample(input: &StrokeInput, pen: PenData) -> Result<Sampled, SampleError> {
    let n = input.points.len();
    if !(2..=MAX_INPUT_POINTS).contains(&n)
        || input.tilts.len() != n
        || input.orientations.len() != n
    {
        return Err(SampleError::ChannelAlignment);
    }
    if !input.curve_enabled || input.tool_type != 2 {
        return Err(SampleError::InputProfile);
    }
    if !input.size.is_finite() || !pen.size.is_finite() || pen.size <= 0.0 {
        return Err(SampleError::InvalidSize);
    }
    if input
        .points
        .iter()
        .any(|point| !point.x.is_finite() || !point.y.is_finite())
        || input.tilts.iter().any(|value| !value.is_finite())
        || input.orientations.iter().any(|value| !value.is_finite())
    {
        return Err(SampleError::NonfiniteChannel);
    }
    if !(1..=65_535).contains(&pen.width)
        || !(1..=65_535).contains(&pen.height)
        || !(-44..=1_000_000).contains(&pen.spacing_extra)
    {
        return Err(SampleError::PenDataProfile);
    }
    let mut seed = input.points[0].x.trunc() as i32 as u32;
    let mut path_count = 0;
    let mut dab_count = 0;
    #[cfg(test)]
    let mut paths = Vec::new();
    #[cfg(test)]
    let mut dabs = Vec::new();
    let mut records = Vec::<[f32; 5]>::new();
    let mut emit = |point: P, dab_size: f32, angle: f32| -> Result<(), SampleError> {
        if dab_count >= MAX_OUTPUT_SAMPLES {
            return Err(SampleError::DabLimit);
        }
        if !dab_size.is_finite() {
            return Err(SampleError::NonfiniteDabSize);
        }
        let current_seed = seed;
        let mut rng = Type3Random::from_glibc_seed(current_seed);
        let dab = draw_point(
            DabInput {
                point,
                size: dab_size,
                angle,
            },
            current_seed,
            &mut rng,
        );
        if let Some(AcceptedDab { center, row }) = &dab.accepted {
            let half_size = pen.size.max(1.5) * 2.35 * 0.7 * 0.5;
            records.push([center.x, center.y, half_size, *row, 0.3]);
        }
        dab_count += 1;
        #[cfg(test)]
        dabs.push(dab);
        seed = next_seed(current_seed);
        Ok(())
    };

    emit(
        input.points[0],
        pen.size,
        *input.orientations.last().unwrap(),
    )?;
    let mut last_actual = input.points[0];
    let mut path_start = input.points[0];
    let width_scale = pen.size * 0.08;
    let mut carry = width_scale;
    let step = spacing(pen.size, pen);
    let mut terminal_size = pen.size;
    if !step.is_finite() || step <= 0.0 {
        return Err(SampleError::InvalidSpacing);
    }
    for i in 1..(n - 1) {
        let current = input.points[i];
        // GLV4 drawLine (0x2acc4..0x2ad6c) leaves all path and endpoint
        // state untouched when displacement is below the display-scaled gate.
        let dx = last_actual.x - current.x;
        let dy = last_actual.y - current.y;
        let density = pen.width.min(pen.height) as f32 / 360.;
        if dx.mul_add(dx, dy * dy).sqrt() < (pen.size * 0.01) * density {
            continue;
        }
        let midpoint = last_actual.mid(current);
        let curve = Quad::new(path_start, last_actual, midpoint);
        if !curve.length.is_finite() {
            return Err(SampleError::NonfiniteCurve);
        }
        let dab_size = line_size(pen.size, input.tilts[i]);
        // endPen reads the drawable's latched drawPoint size; the V4 caller
        // leaves that value from its last drawLine size calculation.
        terminal_size = dab_size;
        let mut distance = carry;
        while distance <= curve.length {
            if path_count >= MAX_OUTPUT_SAMPLES {
                return Err(SampleError::PathLimit);
            }
            let point = curve.at(distance);
            path_count += 1;
            #[cfg(test)]
            paths.push(PathSample {
                distance,
                point,
                tangent: curve.normalized_tangent(distance),
            });
            emit(point, dab_size, input.orientations[i])?;
            let next_distance = distance + step;
            if !next_distance.is_finite() || next_distance <= distance {
                return Err(SampleError::SpacingNoProgress);
            }
            distance = next_distance;
        }
        carry = distance - curve.length;
        last_actual = current;
        path_start = midpoint;
    }
    emit(
        last_actual,
        terminal_size,
        *input.orientations.last().unwrap(),
    )?;

    #[cfg(test)]
    let stream = records
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect();
    Ok(Sampled {
        #[cfg(test)]
        paths,
        #[cfg(test)]
        dabs,
        #[cfg(test)]
        stream,
        records,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn saved_stroke(size: f32) -> StrokeInput {
        StrokeInput {
            points: [[0., 0.], [10., 0.], [20., 5.], [30., 5.]]
                .map(|[x, y]| P { x, y })
                .into(),
            tilts: vec![0., 0.2, 0.4, 0.6],
            orientations: vec![0., 0.25, 0.5, 0.75],
            size,
            curve_enabled: true,
            tool_type: 2,
        }
    }

    pub(super) fn saved_records() -> Vec<[f32; 5]> {
        let input = saved_stroke(8.);
        sample(
            &input,
            PenData {
                size: 8.,
                width: 1920,
                height: 1080,
                spacing_extra: 0,
            },
        )
        .unwrap()
        .records
    }

    #[test]
    fn saved_glv4_geometry_matches_native_stream_and_path_samples() {
        let varied_tilt = [0., 0.2, 0.4, 0.6];
        for (size, x_offset, tilts, expected_stream, expected_path_and_dabs) in [
            (
                8.0,
                0.0,
                varied_tilt,
                "aef7fc5d9a90b21cebfcbf8280d997ec4771dc0eab19dd69745b1f8c89f0e47c",
                "3ce48f8e19558753f05a454d45f095d48aa1646e585f118911de3abca7b517ab",
            ),
            (
                16.0,
                0.0,
                varied_tilt,
                "060629f92bb1ebcbfe17d4497162e6a5585f19adacef40b90b7b223648f05733",
                "e31e621265032efcd536c12bb4eda16bc7d76222df0cccdb52bf68ad6947c3ee",
            ),
            (
                8.0,
                -2.0,
                varied_tilt,
                "07fd25efcdd4814c771fb3f86eff0622c17e785e7190fa52760221418ef1bd55",
                "1216dc4bcb4fef9e02328d84f14c355363dc80fefcbda6fb3b2565ceffc660c2",
            ),
            (
                8.0,
                0.0,
                [0.79; 4],
                "cd89afec127ad14b3377dfb88a2960523a478ab7df8966007f6aa8c2bc9ed666",
                "87fc2db57f831b6093f33f5786ae5dfed689e15e3b3a5880274a90110b0ad7f8",
            ),
            (
                8.0,
                0.0,
                [0.65; 4],
                "aef7fc5d9a90b21cebfcbf8280d997ec4771dc0eab19dd69745b1f8c89f0e47c",
                "3ce48f8e19558753f05a454d45f095d48aa1646e585f118911de3abca7b517ab",
            ),
        ] {
            let mut input = saved_stroke(size);
            for point in &mut input.points {
                point.x += x_offset;
            }
            input.tilts = tilts.into();
            let output = sample(
                &input,
                PenData {
                    size,
                    width: 1920,
                    height: 1080,
                    spacing_extra: 0,
                },
            )
            .unwrap();
            assert_eq!(
                format!("{:x}", Sha256::digest(&output.stream)),
                expected_stream
            );

            let mut observed = Sha256::new();
            for path in output.paths {
                for component in [
                    path.distance,
                    path.point.x,
                    path.point.y,
                    path.tangent.x,
                    path.tangent.y,
                ] {
                    observed.update(component.to_le_bytes());
                }
            }
            for dab in output.dabs {
                for component in [dab.input.point.x, dab.input.point.y, dab.input.size] {
                    observed.update(component.to_le_bytes());
                }
                observed.update(dab.seed.to_le_bytes());
            }
            assert_eq!(format!("{:x}", observed.finalize()), expected_path_and_dabs);
        }
    }

    #[test]
    fn source_display_sizes_and_bent_paths_match_native_context_controls() {
        for (size, width, height, path_count, records_sha) in [
            (
                0.0,
                1920,
                1080,
                47,
                "55e6f9cf184e64096c72a6cbfbc1e0d5ca0aecbd0df634371077a5273c97438d",
            ),
            (
                0.4,
                1920,
                1080,
                47,
                "55e6f9cf184e64096c72a6cbfbc1e0d5ca0aecbd0df634371077a5273c97438d",
            ),
            (
                8.0,
                1920,
                1080,
                3,
                "aef7fc5d9a90b21cebfcbf8280d997ec4771dc0eab19dd69745b1f8c89f0e47c",
            ),
            (
                8e+02,
                1920,
                1080,
                0,
                "43b151d6945f0ee33ac9a562e9ee1e183ca13c23276c164412d71742dac15851",
            ),
            (
                1024.0,
                1920,
                1080,
                0,
                "43b151d6945f0ee33ac9a562e9ee1e183ca13c23276c164412d71742dac15851",
            ),
            (
                8.0,
                1,
                16384,
                1,
                "1821baf7a4cdc726142fe379ff9fab4d56196876a883fd20390fddd915cc6f88",
            ),
            (
                8.0,
                16384,
                16384,
                35,
                "2dc4549014e5a78f3c3659962407606254e471df399d35aa9884bed9813f31d7",
            ),
            (
                8.0,
                640,
                480,
                1,
                "1821baf7a4cdc726142fe379ff9fab4d56196876a883fd20390fddd915cc6f88",
            ),
        ] {
            let input = saved_stroke(size);
            let pen = PenData {
                size: size.clamp(0.4, 800.),
                width,
                height,
                spacing_extra: 0,
            };
            let result = sample(&input, pen).unwrap();
            assert_eq!(result.paths.len(), path_count);
            assert_eq!(format!("{:x}", Sha256::digest(result.stream)), records_sha);
        }

        let mut bent = saved_stroke(4.);
        bent.points = [
            [2., 3.],
            [7., 1.],
            [12., 6.],
            [19., 10.],
            [23., -2.],
            [35., 8.],
        ]
        .map(|[x, y]| P { x, y })
        .into();
        bent.tilts = vec![0., 0.79, 0.65, 0.1, 1.1, 0.3];
        bent.orientations = vec![-0.25, 1.25, 3.5, -2.75, 0.125, 1.];
        let result = sample(
            &bent,
            PenData {
                size: 4.,
                width: 800,
                height: 600,
                spacing_extra: 0,
            },
        )
        .unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(result.stream)),
            "105b6718e50f7dd2329c94ac293c1e619e3317481e3c555abfed220ac0f358d7"
        );
    }

    #[test]
    fn spacing_gate_matches_native_on_both_sides_of_the_threshold() {
        for (midpoint, expected) in [
            (
                23.999,
                "43b151d6945f0ee33ac9a562e9ee1e183ca13c23276c164412d71742dac15851",
            ),
            (
                24.0,
                "c247b6c6a95f8a8359b73580421aad455d395a0b74da74df47942b09e011c9ec",
            ),
            (
                24.001,
                "4a97d2383c9fadbd366746f273b00ca72de64b035398c336b3fde0e22519ce0a",
            ),
        ] {
            let input = StrokeInput {
                points: [0., midpoint, 40.].map(|x| P { x, y: 0. }).into(),
                tilts: vec![0.2; 3],
                orientations: vec![0.75; 3],
                ..saved_stroke(800.)
            };
            let result = sample(
                &input,
                PenData {
                    size: 800.,
                    width: 1920,
                    height: 1080,
                    spacing_extra: 0,
                },
            )
            .unwrap();
            assert_eq!(format!("{:x}", Sha256::digest(result.stream)), expected);
        }
    }

    #[test]
    fn glibc_type3_matches_pinned_host_cpu_controls() {
        for (seed, expected) in [
            (0, [1804289383, 846930886, 1681692777, 1714636915]),
            (1, [1804289383, 846930886, 1681692777, 1714636915]),
            (10000000, [202734752, 1503051508, 541512278, 860229141]),
            (2147483646, [1320593690, 1199968952, 1432693999, 317934276]),
            (2147483647, [1065668062, 2142264300, 1066566375, 1064012770]),
            (2147483648, [1336741213, 1210407648, 1447044896, 337392383]),
            (4294967294, [553879721, 313352468, 1857133612, 707683845]),
            (4294967295, [254925627, 1205188300, 366127624, 1401405153]),
        ] {
            let mut rng = Type3Random::from_glibc_seed(seed);
            assert_eq!(std::array::from_fn(|_| rng.next()), expected);
        }
    }
    #[test]
    fn seed_counter_matches_signed_native_compare_and_wrap() {
        for (before, after) in [
            (0xffff_fffe, 0xffff_ffff),
            (0xffff_ffff, 0),
            (0x8000_0000, 0x8000_0001),
            (9_999_999, 10_000_000),
            (10_000_000, 0),
            (10_000_001, 0),
        ] {
            assert_eq!(next_seed(before), after, "counter {before:#010x}");
        }
    }
}

pub(crate) mod raster;
mod source;
pub(crate) use source::prepare_stroke;

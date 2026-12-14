use super::binary::Reader;
use super::frame::Frame;
use super::object_flexible::ObjectFlexibleSource;
use crate::{Color, Error, ObjectMetadata, ParseLimits, Point, Result, Stroke, StrokeStyle};

const COORDINATE_DELTA_DIVISOR: f64 = 32.0;
const SCALAR_DELTA_DIVISOR: f64 = 4096.0;

/// Decode a type-1 outer object's base/stroke frame chain. The caller supplies
/// only its payload, excluding the object hash and recursive child records.
pub(crate) fn decode_stroke(data: &[u8], limits: &ParseLimits) -> Result<Stroke> {
    let mut frames = Reader::new(data, "stroke object");
    let base = ObjectMetadata::read(&mut frames)?;
    decode_stroke_after_base(base, frames, limits)
}

pub(crate) fn decode_stroke_after_base(
    base: ObjectMetadata,
    frames: Reader<'_>,
    limits: &ParseLimits,
) -> Result<Stroke> {
    let decoded = read_stroke_parts::<true>(base.flexible_source(), frames, limits)?;
    let style = decoded.style;
    Ok(Stroke {
        bbox: base.bbox,
        points: decoded.points,
        pressures: decoded.pressures,
        timestamps: decoded.timestamps,
        tilts: decoded.tilts,
        orientations: decoded.orientations,
        color: style.color_argb.map(|argb| Color {
            r: (argb >> 16) as u8,
            g: (argb >> 8) as u8,
            b: argb as u8,
        }),
        pen_width: style.pen_size.unwrap_or(0.8),
        rendering: Some(crate::StrokeRendering {
            metadata: Some(Box::new(base)),
            pen_name: None,
            advanced_settings: None,
            tool_type_raw: decoded.tool_type_raw,
            properties: decoded.properties,
            style,
        }),
    })
}

/// Check the same frames, samples and style as the ordinary stroke decoder
/// without materializing the channel arrays or retained style bytes.
pub(crate) fn validate_stroke_after_base(
    base: ObjectFlexibleSource<'_>,
    frames: Reader<'_>,
    limits: &ParseLimits,
) -> Result<()> {
    read_stroke_parts::<false>(base, frames, limits)?;
    Ok(())
}

struct StrokeParts {
    points: Vec<Point>,
    pressures: Vec<f64>,
    timestamps: Vec<i64>,
    tilts: Vec<f64>,
    orientations: Vec<f64>,
    style: StrokeStyle,
    tool_type_raw: u16,
    properties: crate::StrokeProperties,
}

fn read_stroke_parts<const RETAIN: bool>(
    base: ObjectFlexibleSource<'_>,
    mut frames: Reader<'_>,
    limits: &ParseLimits,
) -> Result<StrokeParts> {
    let frame = Frame::read(&mut frames)?;
    frame.expect_kind(1)?;
    let channels = StrokeChannels::read(&frame, limits)?;
    let count = usize::from(channels.point_count);
    let encoding = channels.encoding;
    let mut fixed = Reader::new(channels.data, "stroke channels");
    let capacity = if RETAIN { count } else { 0 };

    let mut points = Vec::with_capacity(capacity);
    let mut finite = true;
    let mut record = |point: Point| {
        finite &= point.x.is_finite() && point.y.is_finite();
        if RETAIN {
            points.push(point);
        }
    };
    if count != 0 && encoding == StrokeEncoding::DeltaCompressed {
        // NewApplyBinary stores the initial doubles in native float points,
        // then rounds each compressed delta addition at float precision.
        let mut x = fixed.read_f64("first x")? as f32;
        let mut y = fixed.read_f64("first y")? as f32;
        record(Point {
            x: f64::from(x),
            y: f64::from(y),
        });
        for _ in 1..count {
            x += signed_delta(fixed.read_u16("x delta")?, COORDINATE_DELTA_DIVISOR) as f32;
            y += signed_delta(fixed.read_u16("y delta")?, COORDINATE_DELTA_DIVISOR) as f32;
            record(Point {
                x: f64::from(x),
                y: f64::from(y),
            });
        }
    } else {
        for _ in 0..count {
            record(Point {
                x: fixed.read_f64("x")?,
                y: fixed.read_f64("y")?,
            });
        }
    }
    if !finite {
        return Err(Error::Format(
            "stroke contains non-finite coordinates".into(),
        ));
    }
    // Both native representations store complete arrays by channel, including
    // the uncompressed form (they are not interleaved point structs).
    let pressures = float_channel::<RETAIN>(&mut fixed, count, encoding)?;
    let mut timestamps = Vec::with_capacity(capacity);
    if count != 0 {
        let mut timestamp = i64::from(fixed.read_i32("first timestamp")?);
        if RETAIN {
            timestamps.push(timestamp);
        }
        for _ in 1..count {
            timestamp = match encoding {
                StrokeEncoding::DeltaCompressed => {
                    timestamp + i64::from(fixed.read_u16("timestamp delta")?)
                }
                StrokeEncoding::AbsoluteSamples => i64::from(fixed.read_i32("timestamp")?),
            };
            if RETAIN {
                timestamps.push(timestamp);
            }
        }
    }
    let (tilts, orientations) = if channels.stylus {
        (
            float_channel::<RETAIN>(&mut fixed, count, encoding)?,
            float_channel::<RETAIN>(&mut fixed, count, encoding)?,
        )
    } else {
        (Vec::new(), Vec::new())
    };
    let style = StrokeStyle::read_with_retention::<RETAIN>(&frame, base, limits)?;
    Frame::skip_extensions(&mut frames)?;
    Ok(StrokeParts {
        points,
        pressures,
        timestamps,
        tilts,
        orientations,
        style,
        tool_type_raw: channels.tool_type_raw,
        properties: crate::StrokeProperties::read(frame.properties),
    })
}

fn signed_delta(raw: u16, divisor: f64) -> f64 {
    let magnitude = f64::from(raw & 0x7fff) / divisor;
    if raw & 0x8000 == 0 {
        magnitude
    } else {
        -magnitude
    }
}

fn float_channel<const RETAIN: bool>(
    reader: &mut Reader<'_>,
    count: usize,
    encoding: StrokeEncoding,
) -> Result<Vec<f64>> {
    let mut values = Vec::with_capacity(if RETAIN { count } else { 0 });
    let mut finite = true;
    let mut record = |value: f32| {
        finite &= value.is_finite();
        if RETAIN {
            values.push(f64::from(value));
        }
    };
    if count != 0 {
        let mut value = reader.read_f32("first channel value")?;
        record(value);
        for _ in 1..count {
            value = match encoding {
                StrokeEncoding::DeltaCompressed => {
                    // Native NewApplyBinary rounds each channel addition to f32.
                    value
                        + signed_delta(reader.read_u16("channel delta")?, SCALAR_DELTA_DIVISOR)
                            as f32
                }
                StrokeEncoding::AbsoluteSamples => reader.read_f32("channel value")?,
            };
            record(value);
        }
    }
    if !finite {
        return Err(Error::Format(
            "stroke contains non-finite channel values".into(),
        ));
    }
    Ok(values)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StrokeEncoding {
    DeltaCompressed,
    AbsoluteSamples,
}

impl StrokeEncoding {
    fn channel_data_size(self, point_count: usize, stylus: bool) -> usize {
        if point_count == 0 {
            return 0;
        }
        // Pressure and timestamp channels are always present; tilt and orientation
        // add two scalar channels when the stylus property is set.
        let scalar_channel_count = 2 + usize::from(stylus) * 2;
        match self {
            Self::DeltaCompressed => {
                let coordinate_bytes = 16 + (point_count - 1) * 4;
                let scalar_channel_bytes = 4 + (point_count - 1) * 2;
                coordinate_bytes + scalar_channel_count * scalar_channel_bytes
            }
            Self::AbsoluteSamples => {
                let coordinate_bytes = point_count * 16;
                let scalar_channel_bytes = point_count * 4;
                coordinate_bytes + scalar_channel_count * scalar_channel_bytes
            }
        }
    }
}

pub(crate) struct StrokeChannels<'a> {
    pub(crate) point_count: u16,
    encoding: StrokeEncoding,
    pub(crate) stylus: bool,
    pub(crate) tool_type_raw: u16,
    pub(crate) data: &'a [u8],
}

impl<'a> StrokeChannels<'a> {
    pub(crate) fn read(frame: &Frame<'a>, limits: &ParseLimits) -> Result<Self> {
        let mut fixed = Reader::new(frame.fixed, "stroke channels");
        let point_count = fixed.read_u16("point count")?;
        let count = usize::from(point_count);
        if count > limits.max_points_per_stroke {
            return Err(Error::LimitExceeded {
                resource: "points per stroke",
                limit: limits.max_points_per_stroke as u64,
                actual: count as u64,
            });
        }
        let encoding = if frame.properties.contains(0) {
            StrokeEncoding::DeltaCompressed
        } else {
            StrokeEncoding::AbsoluteSamples
        };
        let stylus = frame.properties.contains(2);
        let channel_bytes = encoding.channel_data_size(count, stylus);
        if fixed.remaining() != channel_bytes + 2 {
            return Err(Error::Format(format!(
                "stroke channels: {count} points require {} fixed bytes, found {}",
                channel_bytes + 2,
                fixed.remaining()
            )));
        }
        let data = fixed.read_bytes(channel_bytes, "point channels")?;
        let tool_type_raw = fixed.read_u16("tool/input type")?;
        Ok(Self {
            point_count,
            encoding,
            stylus,
            tool_type_raw,
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use sha2::{Digest, Sha256};

    const BRUSHPEN_PAYLOAD: &[u8] =
        include_bytes!("../../tests/fixtures/native/ink_brush/brushpen-v10.bin");
    const POINT_COUNT: usize = 204;
    const POINT_DATA_OFFSET: usize = 157;

    fn digest(bytes: impl IntoIterator<Item = u8>) -> String {
        format!(
            "{:x}",
            Sha256::digest(bytes.into_iter().collect::<Vec<_>>())
        )
    }

    fn float_digest(values: &[f64]) -> String {
        digest(
            values
                .iter()
                .flat_map(|value| (*value as f32).to_le_bytes()),
        )
    }

    #[test]
    fn saved_channels_match_native_real_frame_and_float_delta_controls() {
        let stroke = decode_stroke(BRUSHPEN_PAYLOAD, &ParseLimits::default()).unwrap();
        assert_eq!(stroke.points.len(), POINT_COUNT);
        assert_eq!(
            digest(
                stroke
                    .points
                    .iter()
                    .flat_map(|point| [point.x as f32, point.y as f32])
                    .flat_map(f32::to_le_bytes)
            ),
            "45bce4b3399b64a0eaa121214fda0ed6aa4dbb8e8db888b1fc0d1f1a768fa5f4"
        );
        assert_eq!(
            digest(
                stroke
                    .timestamps
                    .iter()
                    .flat_map(|time| i32::try_from(*time).unwrap().to_le_bytes())
            ),
            "c3a666ad17fb6230076b651dd27ebe61d321f97c9a337a9f4a769ca98401829a"
        );
        for (values, expected) in [
            (
                &stroke.pressures,
                "4039d46b4f7c86035b24b07d2bfe7bb11aa853009bdd18e2a7872ef5a9ad37f9",
            ),
            (
                &stroke.tilts,
                "e56bb1cbfb7892cb63900be7f13027444ce6bf72801106d3ac805647315a18c6",
            ),
            (
                &stroke.orientations,
                "751141dbf512853aa7662510b8b5f4b9cbd53213b91eead31529113a0248ba0b",
            ),
        ] {
            assert_eq!(float_digest(values), expected);
        }
        for (delta_pattern, expected) in [
            (
                [1u16, 1],
                "55a0b72be846ac8e9493c29845d784b7e6c9ed78e3c5236f08063c5cc29b82fc",
            ),
            (
                [0x8001, 0x8001],
                "78d2c8f809bc9124db5a6d050a860caa910576124bfbfba9318419290edf3a9a",
            ),
            (
                [1, 0x8001],
                "f14da420a26026e71d0dd5e6dbe700146efd7440fe19cda69d78d43d7b959005",
            ),
        ] {
            let mut encoded = 0.0001_f32.to_le_bytes().to_vec();
            encoded.extend(
                delta_pattern
                    .into_iter()
                    .cycle()
                    .take(POINT_COUNT - 1)
                    .flat_map(u16::to_le_bytes),
            );
            let decoded = float_channel::<true>(
                &mut Reader::new(&encoded, "pressure deltas"),
                POINT_COUNT,
                StrokeEncoding::DeltaCompressed,
            )
            .unwrap();
            assert_eq!(float_digest(&decoded), expected);
        }
    }

    #[test]
    fn q12_native_reducer_restore_pressure_matches_emitted_words_exactly() {
        let pressure_offset = POINT_DATA_OFFSET + 16 + 4 * (POINT_COUNT - 1);
        let pressure_size = 4 + 2 * (POINT_COUNT - 1);
        let mut encoded =
            BRUSHPEN_PAYLOAD[pressure_offset..pressure_offset + pressure_size].to_vec();
        // The native reducer changes only the sixth delta, from 0x51 to 0x50.
        assert_eq!(&encoded[14..16], &0x51u16.to_le_bytes());
        encoded[14] = 0x50;
        let restored = float_channel::<true>(
            &mut Reader::new(&encoded, "re-encoded pressure"),
            POINT_COUNT,
            StrokeEncoding::DeltaCompressed,
        )
        .unwrap();
        assert_eq!(
            float_digest(&restored),
            "cff618eccd2b5b09cad1b0888b299a1a879273a972f656837e61c3404cc87987"
        );
        let original = decode_stroke(BRUSHPEN_PAYLOAD, &ParseLimits::default())
            .unwrap()
            .pressures;
        assert_eq!(original[0], restored[0]);
        assert_eq!(
            original
                .iter()
                .zip(&restored)
                .filter(|(a, b)| a != b)
                .count(),
            198
        );
        assert!(
            original
                .iter()
                .zip(&restored)
                .all(|(a, b)| (a - b).abs() <= 1.0 / 4096.0)
        );
    }

    #[test]
    fn compressed_coordinates_match_native_float_steps_on_both_axes() {
        for (x, y, dx, dy, reverse_middle, expected) in [
            (
                1048576.0_f64,
                0.0_f64,
                1u16,
                0u16,
                false,
                "5a3cfc40a969d99dd9dfeea4726cae580f00dbd2114aa8016a092f31aa7d818f",
            ),
            (
                1048576.0,
                0.0,
                0x8001,
                0,
                false,
                "5a3cfc40a969d99dd9dfeea4726cae580f00dbd2114aa8016a092f31aa7d818f",
            ),
            (
                1048576.0,
                0.0,
                1,
                0,
                true,
                "5a3cfc40a969d99dd9dfeea4726cae580f00dbd2114aa8016a092f31aa7d818f",
            ),
            (
                1048576.03125,
                0.0,
                1,
                0,
                false,
                "5a3cfc40a969d99dd9dfeea4726cae580f00dbd2114aa8016a092f31aa7d818f",
            ),
            (
                1024.0,
                0.0,
                1,
                0,
                false,
                "63f43f4857fc91ad2f54beb47316c48ff411cf7ca03f8b00e570b7415e7ffb2f",
            ),
            (
                1024.0,
                1048576.0,
                0,
                0x8001,
                false,
                "b2f788c760b97b1f049640750a6feb44bff2311f582c3c93dac7d0578c24b7d4",
            ),
        ] {
            let mut payload = BRUSHPEN_PAYLOAD.to_vec();
            let mut coords = &mut payload[POINT_DATA_OFFSET..];
            use std::io::Write;
            coords.write_all(&x.to_le_bytes()).unwrap();
            coords.write_all(&y.to_le_bytes()).unwrap();
            for i in 0..POINT_COUNT - 1 {
                let delta_x = if reverse_middle && (100..200).contains(&i) {
                    0x8001
                } else {
                    dx
                };
                coords.write_all(&delta_x.to_le_bytes()).unwrap();
                coords.write_all(&dy.to_le_bytes()).unwrap();
            }
            let stroke = decode_stroke(&payload, &ParseLimits::default()).unwrap();
            assert_eq!(
                digest(
                    stroke
                        .points
                        .iter()
                        .flat_map(|point| [point.x, point.y])
                        .flat_map(f64::to_le_bytes)
                ),
                expected
            );
        }
    }
    #[test]
    fn packed_deltas_preserve_sign_and_high_magnitude_bits() {
        assert_eq!(signed_delta(0x2590, 32.0), 300.5);
        assert_eq!(signed_delta(0x8048, 32.0), -2.25);
        assert_eq!(signed_delta(0x8200, 4096.0), -0.125);
    }

    #[test]
    fn native_rotated_stroke_roundtrips_keep_serialized_samples() {
        for (payload, rotation, expected_points) in [
            (
                include_bytes!("../../tests/fixtures/native/core_sdk/stroke-rotated-0.bin")
                    .as_slice(),
                0x00000000,
                [
                    0x40000000, 0x40400000, 0x40e00000, 0x41100000, 0x41100000, 0x40800000,
                ],
            ),
            (
                include_bytes!("../../tests/fixtures/native/core_sdk/stroke-rotated-90.bin")
                    .as_slice(),
                0x42b40000,
                [
                    0x41000000, 0x40000000, 0x40000000, 0x40e00000, 0x40e00000, 0x41100000,
                ],
            ),
            (
                include_bytes!("../../tests/fixtures/native/core_sdk/stroke-rotated-30.bin")
                    .as_slice(),
                0x41f00000,
                [
                    0x406e02a4, 0x3fcadf32, 0x40a20152, 0x41145be6, 0x411480a9, 0x40beb7cc,
                ],
            ),
            (
                include_bytes!("../../tests/fixtures/native/core_sdk/stroke-rotated-minus30.bin")
                    .as_slice(),
                0xc1f00000,
                [
                    0x3f9c0548, 0x40a2b7cd, 0x410900a9, 0x40f8b7cd, 0x40f90152, 0x401d6f9a,
                ],
            ),
        ] {
            let stroke = decode_stroke(payload, &ParseLimits::default()).unwrap();
            let metadata = stroke
                .rendering
                .as_ref()
                .unwrap()
                .metadata
                .as_ref()
                .unwrap();
            assert_eq!(
                (metadata.rotation_degrees.unwrap_or_default() as f32).to_bits(),
                rotation
            );
            let points: Vec<_> = stroke
                .points
                .iter()
                .flat_map(|p| [p.x, p.y])
                .map(|n| (n as f32).to_bits())
                .collect();
            assert_eq!(points.as_slice(), &expected_points);
            assert_eq!(
                [
                    stroke.bbox.x_min,
                    stroke.bbox.y_min,
                    stroke.bbox.x_max,
                    stroke.bbox.y_max
                ],
                [1., 2., 10., 9.]
            );
        }
    }
}

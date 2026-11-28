use crate::binary::Reader;
use crate::decode::StrokeChannels;
use crate::frame::{Frame, Mask};
use crate::object_flexible::ObjectFlexibleSource;
use crate::{Error, ObjectMetadata, ObjectType, ParseLimits, Result, StoredObject};

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct StrokeMetadata {
    pub base: ObjectMetadata,
    pub properties: StrokeProperties,
    pub point_count: u16,
    pub tool_type_raw: u16,
    pub style: StrokeStyle,
    pub property_mask: Vec<u8>,
    pub field_mask: Vec<u8>,
    pub trailing_data: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct StrokeProperties {
    /// Saved property bit 0; also exposed by native ObjectStroke::IsCurveEnabled.
    pub compressed: bool,
    pub replay_only: bool,
    pub stylus_channels: bool,
    pub eraser: bool,
    pub fixed_width: bool,
    pub millisecond_timestamps: bool,
    pub top_layer_pen: bool,
    pub alpha_lock: bool,
    pub binary_added: bool,
    pub generated: bool,
    pub fixed_opacity: bool,
    pub rainbow_effect: bool,
    pub straighten: bool,
    pub reveal_mode: bool,
}

impl StrokeProperties {
    #[cfg(feature = "render")]
    pub(crate) fn matches_stylus_curve_source(self) -> bool {
        matches!(
            self,
            Self {
                compressed: true,
                replay_only: false,
                stylus_channels: true,
                eraser: false,
                fixed_width: false,
                millisecond_timestamps: false,
                top_layer_pen: false,
                alpha_lock: false,
                binary_added: false,
                generated: false,
                fixed_opacity: false,
                rainbow_effect: false,
                straighten: false,
                reveal_mode: false,
            }
        )
    }

    pub(crate) fn read(mask: Mask<'_>) -> Self {
        Self {
            compressed: mask.contains(0),
            replay_only: mask.contains(1),
            stylus_channels: mask.contains(2),
            eraser: mask.contains(3),
            fixed_width: mask.contains(4),
            millisecond_timestamps: mask.contains(5),
            top_layer_pen: mask.contains(6),
            alpha_lock: mask.contains(7),
            binary_added: !mask.contains(8),
            generated: !mask.contains(10),
            fixed_opacity: mask.contains(11),
            rainbow_effect: mask.contains(12),
            straighten: mask.contains(13),
            reveal_mode: mask.contains(14),
        }
    }
}

#[cfg(test)]
mod native_property_tests {
    use super::*;

    #[test]
    fn saved_curve_flag_matches_native_property_reader_and_writer() {
        for (word, compressed) in [(0u32, false), (1, true), (0x80, false), (0x81, true)] {
            let mut encoded_mask = vec![4];
            encoded_mask.extend_from_slice(&word.to_le_bytes());
            let mut reader = Reader::new(&encoded_mask, "native property control");
            let mask = Mask::read(&mut reader).unwrap();
            let properties = StrokeProperties::read(mask);
            assert_eq!(
                properties.compressed, compressed,
                "native property word {word:#x}"
            );
            assert_eq!(mask.low_u32(), word);
        }
    }

    #[test]
    fn saved_property_flags_match_native_getters_and_channel_control() {
        let zero_word = StrokeProperties {
            compressed: false,
            replay_only: false,
            stylus_channels: false,
            eraser: false,
            fixed_width: false,
            millisecond_timestamps: false,
            top_layer_pen: false,
            alpha_lock: false,
            binary_added: true,
            generated: true,
            fixed_opacity: false,
            rainbow_effect: false,
            straighten: false,
            reveal_mode: false,
        };
        for (word, expected) in [
            (0u32, zero_word),
            (
                0x0001,
                StrokeProperties {
                    compressed: true,
                    ..zero_word
                },
            ),
            (
                0x0002,
                StrokeProperties {
                    replay_only: true,
                    ..zero_word
                },
            ),
            (
                0x0004,
                StrokeProperties {
                    stylus_channels: true,
                    ..zero_word
                },
            ),
            (
                0x0008,
                StrokeProperties {
                    eraser: true,
                    ..zero_word
                },
            ),
            (
                0x0010,
                StrokeProperties {
                    fixed_width: true,
                    ..zero_word
                },
            ),
            (
                0x0020,
                StrokeProperties {
                    millisecond_timestamps: true,
                    ..zero_word
                },
            ),
            (
                0x0040,
                StrokeProperties {
                    top_layer_pen: true,
                    ..zero_word
                },
            ),
            (
                0x0080,
                StrokeProperties {
                    alpha_lock: true,
                    ..zero_word
                },
            ),
            (
                0x0100,
                StrokeProperties {
                    binary_added: false,
                    ..zero_word
                },
            ),
            (0x0200, zero_word),
            (
                0x0400,
                StrokeProperties {
                    generated: false,
                    ..zero_word
                },
            ),
            (
                0x0800,
                StrokeProperties {
                    fixed_opacity: true,
                    ..zero_word
                },
            ),
            (
                0x1000,
                StrokeProperties {
                    rainbow_effect: true,
                    ..zero_word
                },
            ),
            (
                0x2000,
                StrokeProperties {
                    straighten: true,
                    ..zero_word
                },
            ),
            (
                0x4000,
                StrokeProperties {
                    reveal_mode: true,
                    ..zero_word
                },
            ),
            (0xffff8000, zero_word),
        ] {
            let mut encoded_mask = vec![4];
            encoded_mask.extend_from_slice(&word.to_le_bytes());
            let mut reader = Reader::new(&encoded_mask, "stroke property flags");
            assert_eq!(
                StrokeProperties::read(Mask::read(&mut reader).unwrap()),
                expected,
                "{word:#x}"
            );
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct StrokeStyle {
    pub legacy_pen_name_id: Option<i32>,
    pub advanced_pen_setting_id: Option<i32>,
    pub color_argb: Option<u32>,
    pub pen_size: Option<f32>,
    pub field_4_raw: Option<u8>,
    pub legacy_partial_rectangle_data: Option<Vec<[u8; 4]>>,
    pub pen_name_id: Option<i32>,
    pub fixed_width: Option<f32>,
    pub size_level: Option<i32>,
    pub particle_density: Option<i32>,
    pub rendering_level: Option<i32>,
    pub original_width: Option<i32>,
    pub initial_tolerance: Option<f32>,
    pub line_type_raw: Option<u16>,
    pub dash_offset: Option<f32>,
    pub stroke_type_raw: Option<u16>,
    pub pen_repeat_distance: Option<f32>,
    pub particle_size: Option<f32>,
    pub pattern_index: Option<i32>,
    pub pattern_scale: Option<f32>,
    pub particle_level: Option<i32>,
    pub rainbow_distance: Option<i32>,
    pub rainbow_offset: Option<f32>,
    pub gradient_colors_argb: Option<Vec<u32>>,
    pub color_type_raw: Option<u16>,
    pub first_unparsed_field: Option<usize>,
    pub trailing_data: Vec<u8>,
}

impl StoredObject {
    pub fn stroke_metadata(&self, page_bytes: &[u8]) -> Result<StrokeMetadata> {
        self.stroke_metadata_with_limits(page_bytes, &ParseLimits::default())
    }

    pub fn stroke_metadata_with_limits(
        &self,
        page_bytes: &[u8],
        limits: &ParseLimits,
    ) -> Result<StrokeMetadata> {
        if self.object_type != ObjectType::Stroke {
            return Err(Error::Format(format!(
                "expected a Stroke object, found {:?}",
                self.object_type
            )));
        }
        let payload = self
            .payload(page_bytes)
            .ok_or_else(|| Error::Format("stroke payload is outside its page".into()))?;
        if payload.len() as u64 > limits.max_entry_size {
            return Err(Error::LimitExceeded {
                resource: "stroke payload size",
                limit: limits.max_entry_size,
                actual: payload.len() as u64,
            });
        }
        let mut reader = Reader::new(payload, "stroke object");
        let base = ObjectMetadata::read(&mut reader)?;
        let frame = Frame::read(&mut reader)?;
        frame.expect_kind(1)?;
        let channels = StrokeChannels::read(&frame, limits)?;
        let style =
            StrokeStyle::read_with_retention::<true>(&frame, base.flexible_source(), limits)?;
        Ok(StrokeMetadata {
            base,
            properties: StrokeProperties::read(frame.properties),
            point_count: channels.point_count,
            tool_type_raw: channels.tool_type_raw,
            style,
            property_mask: frame.properties.bytes().to_vec(),
            field_mask: frame.fields.bytes().to_vec(),
            trailing_data: reader.remaining_bytes().to_vec(),
        })
    }
}

impl StrokeStyle {
    #[cfg(feature = "render")]
    pub(crate) fn has_default_source_modes(&self) -> bool {
        self.size_level.unwrap_or(0) == 0
            && self.stroke_type_raw.unwrap_or(0) == 0
            && self.color_type_raw.unwrap_or(0) == 0
            && self.line_type_raw.unwrap_or(0) == 0
    }

    #[cfg(feature = "render")]
    pub(crate) fn has_only_basic_source_fields(&self) -> bool {
        let basic_fields = Self {
            legacy_pen_name_id: self.legacy_pen_name_id,
            advanced_pen_setting_id: self.advanced_pen_setting_id,
            pen_name_id: self.pen_name_id,
            color_argb: self.color_argb,
            pen_size: self.pen_size,
            size_level: self.size_level,
            stroke_type_raw: self.stroke_type_raw,
            color_type_raw: self.color_type_raw,
            line_type_raw: self.line_type_raw,
            ..Self::default()
        };
        *self == basic_fields
    }

    pub(crate) fn read_prefix<'a>(frame: &Frame<'a>) -> Result<(Self, Reader<'a>)> {
        let mut reader = Reader::new(frame.flexible, "stroke style");
        let mut style = Self::default();
        if frame.fields.contains(0) {
            style.legacy_pen_name_id = Some(reader.read_i32("legacy pen name ID")?);
        }
        if frame.fields.contains(1) {
            style.advanced_pen_setting_id = Some(reader.read_i32("pen settings ID")?);
        }
        if frame.fields.contains(2) {
            style.color_argb = Some(reader.read_u32("ARGB color")?);
        }
        if frame.fields.contains(3) {
            let size = reader.read_f32("pen size")?;
            if !size.is_finite() || size < 0.0 {
                return Err(Error::Format("invalid stroke pen size".into()));
            }
            style.pen_size = Some(size);
        }
        Ok((style, reader))
    }

    pub(crate) fn read_with_retention<const RETAIN: bool>(
        frame: &Frame<'_>,
        base: ObjectFlexibleSource<'_>,
        limits: &ParseLimits,
    ) -> Result<Self> {
        let (mut style, mut reader) = Self::read_prefix(frame)?;
        let mut entries = 0;
        for bit in 4..usize::from(frame.fields.byte_count()) * 8 {
            if !frame.fields.contains(bit) {
                continue;
            }
            match bit {
                4 => style.field_4_raw = Some(reader.read_u8("field 4")?),
                5 => {
                    let count = partial_rectangle_count(&base)?;
                    reserve_entries(&reader, count, &mut entries, limits)?;
                    let bytes = reader.read_bytes(count * 4, "legacy partial rectangle data")?;
                    if RETAIN {
                        style.legacy_partial_rectangle_data =
                            Some(bytes.as_chunks::<4>().0.to_vec());
                    }
                }
                7 => style.pen_name_id = Some(reader.read_i32("pen name ID")?),
                8 => style.fixed_width = Some(finite_float(&mut reader, "fixed width")?),
                9 => style.size_level = Some(reader.read_i32("size level")?),
                10 => style.particle_density = Some(reader.read_i32("particle density")?),
                11 => style.rendering_level = Some(reader.read_i32("rendering level")?),
                12 => style.original_width = Some(reader.read_i32("original width")?),
                13 => {
                    style.initial_tolerance = Some(finite_float(&mut reader, "initial tolerance")?)
                }
                14 => style.line_type_raw = Some(reader.read_u16("line type")?),
                15 => style.dash_offset = Some(finite_float(&mut reader, "dash offset")?),
                16 => style.stroke_type_raw = Some(reader.read_u16("stroke type")?),
                17 => {
                    style.pen_repeat_distance =
                        Some(finite_float(&mut reader, "pen repeat distance")?)
                }
                18 => style.particle_size = Some(finite_float(&mut reader, "particle size")?),
                19 => style.pattern_index = Some(reader.read_i32("pattern index")?),
                20 => style.pattern_scale = Some(finite_float(&mut reader, "pattern scale")?),
                21 => style.particle_level = Some(reader.read_i32("particle level")?),
                22 => style.rainbow_distance = Some(reader.read_i32("rainbow distance")?),
                23 => style.rainbow_offset = Some(finite_float(&mut reader, "rainbow offset")?),
                24 => {
                    let count = usize::from(reader.read_u16("gradient color count")?);
                    reserve_entries(&reader, count, &mut entries, limits)?;
                    let bytes = reader.read_bytes(count * 4, "gradient colors")?;
                    if RETAIN {
                        style.gradient_colors_argb = Some(
                            bytes
                                .as_chunks::<4>()
                                .0
                                .iter()
                                .copied()
                                .map(u32::from_le_bytes)
                                .collect(),
                        );
                    }
                }
                25 => style.color_type_raw = Some(reader.read_u16("color type")?),
                _ => {
                    style.first_unparsed_field = Some(bit);
                    break;
                }
            }
        }
        if RETAIN {
            style.trailing_data = reader.remaining_bytes().to_vec();
        }
        Ok(style)
    }
}

fn partial_rectangle_count(base: &ObjectFlexibleSource<'_>) -> Result<usize> {
    if !base.field_mask.first().is_some_and(|mask| mask & 2 != 0) {
        return Ok(0);
    }
    let mut reader = Reader::new(base.trailing_data, "stroke base partial rectangles");
    let count = usize::from(reader.read_u16("partial rectangle count")?);
    reader.skip(count * 16, "partial rectangles")?;
    Ok(count)
}

fn finite_float(reader: &mut Reader<'_>, field: &'static str) -> Result<f32> {
    reader.read_finite_f32(field, || format!("non-finite stroke {field}"))
}

fn reserve_entries(
    reader: &Reader<'_>,
    count: usize,
    entries: &mut usize,
    limits: &ParseLimits,
) -> Result<()> {
    *entries = entries.checked_add(count).ok_or(Error::LimitExceeded {
        resource: "stroke metadata entries",
        limit: limits.max_object_metadata_entries as u64,
        actual: u64::MAX,
    })?;
    if *entries > limits.max_object_metadata_entries {
        return Err(Error::LimitExceeded {
            resource: "stroke metadata entries",
            limit: limits.max_object_metadata_entries as u64,
            actual: *entries as u64,
        });
    }
    if count > reader.remaining() / 4 {
        return Err(Error::Format(
            "stroke metadata records exceed their frame".into(),
        ));
    }
    Ok(())
}

/// Rendering inputs retained from a saved stroke. Missing references remain unresolved.
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub struct StrokeRendering {
    /// Common saved identity, flags and source extensions; absent on generated strokes.
    #[cfg_attr(feature = "serde", serde(default))]
    pub metadata: Option<Box<ObjectMetadata>>,
    pub pen_name: Option<String>,
    pub advanced_settings: Option<String>,
    pub tool_type_raw: u16,
    pub properties: StrokeProperties,
    pub style: StrokeStyle,
}

/// Resolve saved IDs once per document; use the same resolver for debugger strokes.
#[derive(Debug, Clone)]
pub struct StrokeResources {
    names: std::collections::BTreeMap<u32, String>,
    complete: bool,
}

impl Default for StrokeResources {
    fn default() -> Self {
        Self {
            names: std::collections::BTreeMap::new(),
            complete: true,
        }
    }
}

impl StrokeResources {
    pub fn new(table: &crate::NoteStringTable) -> Self {
        Self {
            names: table
                .entries
                .iter()
                .map(|entry| (entry.id, entry.text.clone()))
                .collect(),
            complete: true,
        }
    }

    pub(crate) fn from_owned_table(table: crate::NoteStringTable) -> Self {
        Self {
            names: table
                .entries
                .into_iter()
                .map(|entry| (entry.id, entry.text))
                .collect(),
            complete: true,
        }
    }

    pub(crate) fn unresolved() -> Self {
        Self {
            names: std::collections::BTreeMap::new(),
            complete: false,
        }
    }

    pub(crate) fn is_complete(&self) -> bool {
        self.complete
    }

    pub fn resolve(&self, stroke: &mut crate::Stroke) {
        let Some(rendering) = &mut stroke.rendering else {
            return;
        };
        let lookup = |id: Option<i32>| {
            id.and_then(|id| u32::try_from(id).ok())
                .and_then(|id| self.names.get(&id))
                .cloned()
        };
        let modern = rendering.style.pen_name_id.filter(|id| *id != -1);
        rendering.pen_name = lookup(modern.or(rendering.style.legacy_pen_name_id));
        rendering.advanced_settings = lookup(rendering.style.advanced_pen_setting_id);
    }

    pub(crate) fn resolve_formula(&self, formula: &mut crate::FormulaMetadata) {
        for child in formula
            .strokes
            .iter_mut()
            .chain(&mut formula.answer_strokes)
        {
            self.resolve(&mut child.stroke);
        }
    }
}

#[cfg(test)]
mod resource_tests {
    use super::StrokeResources;
    use crate::{NoteStringId, NoteStringTable};

    #[test]
    fn borrowed_and_owned_tables_preserve_last_duplicate_id_and_completeness() {
        let table = NoteStringTable {
            entries: vec![
                NoteStringId {
                    id: 7,
                    text: "replaced".into(),
                },
                NoteStringId {
                    id: 2,
                    text: "other".into(),
                },
                NoteStringId {
                    id: 7,
                    text: "last".into(),
                },
            ],
            trailing_data: vec![0xab],
        };
        let borrowed = StrokeResources::new(&table);
        let owned = StrokeResources::from_owned_table(table);
        assert_eq!(borrowed.names, owned.names);
        assert_eq!(owned.names.len(), 2);
        assert_eq!(owned.names.get(&7).map(String::as_str), Some("last"));
        assert_eq!(owned.names.get(&2).map(String::as_str), Some("other"));
        assert!(borrowed.is_complete());
        assert!(owned.is_complete());
        assert!(!StrokeResources::unresolved().is_complete());
    }
}

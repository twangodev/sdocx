use super::super::native_entry::NativeEntryKind;
#[cfg(test)]
use super::super::native_wrap::select_native_block;
use super::super::native_wrap::{
    NativeBlock, NativeEntryCursor, NativeEntryPosition, NativeHorizontalAlignment,
    NativeWrapEntries, NativeWrapEntry, NativeWrapKind, NativeWrapMetrics, NativeWrapWidths,
};
use super::*;
use crate::text_index::{TextIndex, TextSource};

pub(in crate::render) enum ParagraphMeasurementWidth {
    Constrained(f64),
    ConstrainedWithObjects {
        wrap_width: f64,
        object_width: NativeObjectMeasurementWidth,
    },
    Automatic {
        insets: [f32; 2],
    },
}

pub(in crate::render) struct NativeObjectMeasurementWidth {
    pub layout_width: f32,
    pub margins: [f32; 2],
}

impl NativeObjectMeasurementWidth {
    pub fn advance(&self) -> Result<f64, MeasurementError> {
        let advance = (self.layout_width - self.margins[0]) - self.margins[1];
        if advance.is_finite() && advance >= 0.0 {
            Ok(f64::from(advance))
        } else {
            Err(MeasurementError::InvalidCluster)
        }
    }
}

impl From<f64> for ParagraphMeasurementWidth {
    fn from(width: f64) -> Self {
        Self::Constrained(width)
    }
}

pub(super) struct NativeParagraphSlots {
    entries: NativeWrapEntries,
    origin_utf16: u32,
}

pub(super) struct NativeLineSlots {
    entries: Vec<NativeWrapEntry>,
    visual_to_logical: Vec<usize>,
    cluster_slots: Vec<Range<usize>>,
    cluster_ranks: Vec<usize>,
    block: NativeBlock,
}

pub(in crate::render::text) struct NativePlacedLine {
    pub positions: Vec<NativeEntryPosition>,
    pub visual_to_logical: Vec<usize>,
    pub justified: bool,
}

pub(super) struct NativeAlignedLine {
    pub origin: f32,
    pub positions: Vec<LinePosition>,
    pub end: f64,
    pub dense: NativePlacedLine,
}

fn width(value: f64) -> Result<f32, MeasurementError> {
    if value == f64::INFINITY {
        Ok(f32::MAX)
    } else {
        native_geometry(value)
    }
}

pub(super) fn append_cluster_entries(
    index: &TextIndex<'_>,
    cluster: &MeasuredCluster,
    origin_utf16: u32,
    entries: &mut Vec<NativeWrapEntry>,
) -> Result<(), MeasurementError> {
    let native = cluster
        .run
        .native_entries
        .as_ref()
        .ok_or(MeasurementError::InvalidCluster)?;
    let text = index
        .slice(cluster.source.clone())
        .ok_or(MeasurementError::InvalidRange)?;
    let start = index
        .char_to_utf16(cluster.source.start)
        .ok_or(MeasurementError::InvalidRange)?;
    let slot_start = start
        .checked_sub(origin_utf16)
        .ok_or(MeasurementError::InvalidRange)?;
    if slot_start as usize != entries.len() {
        return Err(MeasurementError::InvalidCluster);
    }
    let mut run_offset_utf16 = start
        .checked_sub(native.source().utf16().start)
        .ok_or(MeasurementError::InvalidRange)?;
    let size = native_geometry(cluster.run.style.font_size)?;
    for scalar in text.chars() {
        for unit in 0..scalar.len_utf16() {
            let entry = native
                .geometry()
                .entry_at_utf16(run_offset_utf16)
                .ok_or(MeasurementError::InvalidCluster)?;
            let facts = native.entry_facts_at_utf16(run_offset_utf16);
            entries.push(NativeWrapEntry {
                advance: entry.advance(),
                kind: match facts.map(|facts| facts.kind) {
                    Some(NativeEntryKind::Space) => NativeWrapKind::Space,
                    Some(NativeEntryKind::Tab) => NativeWrapKind::Tab,
                    Some(_) => NativeWrapKind::Ordinary,
                    None => match (scalar, unit) {
                        (' ', 0) => NativeWrapKind::Space,
                        ('\t', 0) => NativeWrapKind::Tab,
                        _ => NativeWrapKind::Ordinary,
                    },
                },
                break_end_utf16: None,
                metrics: facts.map_or(
                    NativeWrapMetrics {
                        font_size: size,
                        height: size,
                    },
                    |facts| NativeWrapMetrics {
                        font_size: facts.font_size,
                        height: facts.height,
                    },
                ),
            });
            run_offset_utf16 += 1;
        }
    }
    Ok(())
}

pub(super) fn assign_break_ends(
    index: &TextIndex<'_>,
    source: &TextSource,
    allowed_scalar_breaks: &[bool],
    entries: &mut [NativeWrapEntry],
) -> Result<(), MeasurementError> {
    let origin_utf16 = source.utf16().start;
    if entries.len() != (source.utf16().end - origin_utf16) as usize {
        return Err(MeasurementError::InvalidCluster);
    }
    let mut previous_end = 0;
    for (scalar_end, _) in allowed_scalar_breaks
        .iter()
        .enumerate()
        .filter(|(_, allowed)| **allowed)
    {
        let break_end = index
            .char_to_utf16(source.characters().start + scalar_end)
            .and_then(|end| end.checked_sub(origin_utf16))
            .ok_or(MeasurementError::InvalidRange)? as usize;
        for entry in entries
            .get_mut(previous_end..break_end)
            .ok_or(MeasurementError::InvalidCluster)?
        {
            entry.break_end_utf16 = Some(break_end);
        }
        previous_end = break_end;
    }
    Ok(())
}

impl NativeParagraphSlots {
    pub fn automatic_width(&self, insets: [f32; 2]) -> Result<f64, MeasurementError> {
        let outer = self
            .entries
            .iter()
            .fold(insets[0] + insets[1], |width, entry| width + entry.advance);
        let rounded = (outer + 0.001_f32).ceil();
        if !rounded.is_finite() || rounded < 0.0 || rounded >= i32::MAX as f32 {
            return Err(MeasurementError::InvalidCluster);
        }
        let available = (rounded - insets[0]) - insets[1];
        if !available.is_finite() || available < 0.0 {
            return Err(MeasurementError::InvalidCluster);
        }
        Ok(f64::from(available))
    }

    pub fn new(
        styled: &StyledText<'_>,
        source: Range<usize>,
        items: &[MeasuredItem],
        allowed: &[bool],
    ) -> Result<Option<Self>, MeasurementError> {
        if items.iter().any(|item| !matches!(item, MeasuredItem::TextCluster(cluster) if cluster.run.native_entries.is_some())) {
            return Ok(None);
        }
        let source = styled
            .index
            .source(source)
            .ok_or(MeasurementError::InvalidRange)?;
        let origin_utf16 = source.utf16().start;
        let mut entries = Vec::with_capacity((source.utf16().end - origin_utf16) as usize);
        for item in items {
            let MeasuredItem::TextCluster(cluster) = item else {
                unreachable!()
            };
            append_cluster_entries(&styled.index, cluster, origin_utf16, &mut entries)?;
        }
        assign_break_ends(&styled.index, &source, allowed, &mut entries)?;
        Ok(Some(Self {
            entries: NativeWrapEntries::new(entries, None)
                .map_err(|_| MeasurementError::InvalidCluster)?,
            origin_utf16,
        }))
    }

    fn range(
        &self,
        styled: &StyledText<'_>,
        source: Range<usize>,
    ) -> Result<Range<usize>, MeasurementError> {
        let range = styled
            .index
            .source(source)
            .ok_or(MeasurementError::InvalidRange)?;
        let start = range
            .utf16()
            .start
            .checked_sub(self.origin_utf16)
            .ok_or(MeasurementError::InvalidRange)? as usize;
        let end = range
            .utf16()
            .end
            .checked_sub(self.origin_utf16)
            .ok_or(MeasurementError::InvalidRange)? as usize;
        Ok(start..end)
    }

    pub fn select(
        &self,
        styled: &StyledText<'_>,
        source: Range<usize>,
        available: f64,
        full: f64,
    ) -> Result<Option<usize>, MeasurementError> {
        let range = self.range(styled, source)?;
        let block = self
            .entries
            .select(
                range,
                NativeWrapWidths {
                    available: width(available)?,
                    full: width(full)?,
                },
            )
            .map_err(|_| MeasurementError::InvalidCluster)?;
        block
            .map(|block| {
                let end = u32::try_from(*block.range_utf16_inclusive.end() + 1)
                    .ok()
                    .and_then(|end| end.checked_add(self.origin_utf16))
                    .ok_or(MeasurementError::InvalidRange)?;
                styled
                    .index
                    .utf16_to_char(end)
                    .ok_or(MeasurementError::InvalidCluster)
            })
            .transpose()
    }

    pub fn line(
        &self,
        styled: &StyledText<'_>,
        source: Range<usize>,
        clusters: &[PositionedCluster],
        visual_clusters: &[LineEntry],
        visual_scalars: &[usize],
    ) -> Result<NativeLineSlots, MeasurementError> {
        let range = self.range(styled, source.clone())?;
        let block = self
            .entries
            .select(
                range.clone(),
                NativeWrapWidths {
                    available: f32::MAX,
                    full: f32::MAX,
                },
            )
            .map_err(|_| MeasurementError::InvalidCluster)?
            .ok_or(MeasurementError::InvalidCluster)?;
        let entries = self.entries[range.clone()].to_vec();
        let cluster_slots = clusters
            .iter()
            .map(|cluster| {
                self.range(styled, cluster.cluster.source.clone())
                    .map(|slots| slots.start - range.start..slots.end - range.start)
            })
            .collect::<Result<Vec<_>, _>>()?;
        let mut visual_to_logical = Vec::with_capacity(entries.len());
        for &scalar in visual_scalars {
            let slots = self.range(styled, source.start + scalar..source.start + scalar + 1)?;
            visual_to_logical.extend(slots.map(|slot| slot - range.start));
        }
        if visual_to_logical.len() != entries.len() {
            return Err(MeasurementError::InvalidCluster);
        }
        let mut cluster_ranks = vec![0; clusters.len()];
        for (rank, entry) in visual_clusters.iter().enumerate() {
            let LineEntry::Text(index) = *entry else {
                return Err(MeasurementError::InvalidCluster);
            };
            cluster_ranks[index] = rank;
        }
        Ok(NativeLineSlots {
            entries,
            visual_to_logical,
            cluster_slots,
            cluster_ranks,
            block,
        })
    }
}

impl NativeLineSlots {
    pub fn block_width(&self) -> f64 {
        f64::from(self.block.width)
    }

    pub fn justification_share(&self, width: f64) -> Result<f32, MeasurementError> {
        if self.block.space_weight == 0 {
            return Ok(0.0);
        }
        self.block
            .justification_share(native_geometry(width)?)
            .map_err(|_| MeasurementError::InvalidCluster)
    }

    pub fn positions(&self, share: f32) -> Result<(Vec<LinePosition>, f64), MeasurementError> {
        self.positions_at(0.0, share)
            .map(|(text, end, _)| (text, end))
    }

    pub fn aligned_positions(
        &self,
        left: f32,
        width: f32,
        alignment: Option<crate::ParagraphAlignment>,
    ) -> Result<NativeAlignedLine, MeasurementError> {
        let native_alignment = match alignment {
            Some(crate::ParagraphAlignment::Right) => NativeHorizontalAlignment::Right,
            Some(crate::ParagraphAlignment::Center) => NativeHorizontalAlignment::Center,
            _ => NativeHorizontalAlignment::Start,
        };
        let origin = self
            .block
            .aligned_origin(left, width, native_alignment)
            .map_err(|_| MeasurementError::InvalidCluster)?;
        let share = if alignment == Some(crate::ParagraphAlignment::Both) {
            self.justification_share(f64::from(width))?
        } else {
            0.0
        };
        let (positions, end, mut dense) = self.positions_at(origin, share)?;
        dense.justified = alignment == Some(crate::ParagraphAlignment::Both);
        Ok(NativeAlignedLine {
            origin,
            positions,
            end,
            dense,
        })
    }

    fn positions_at(
        &self,
        origin: f32,
        share: f32,
    ) -> Result<(Vec<LinePosition>, f64, NativePlacedLine), MeasurementError> {
        let mut slots = vec![None; self.entries.len()];
        let mut cursor =
            NativeEntryCursor::new(origin).map_err(|_| MeasurementError::InvalidCluster)?;
        let mut advance = 0.0;
        for &logical in &self.visual_to_logical {
            let entry = self
                .entries
                .get(logical)
                .ok_or(MeasurementError::InvalidCluster)?;
            let placed = (if share == 0.0 {
                cursor.advance(entry.advance)
            } else {
                cursor.advance_justified(entry.advance, entry.kind, share)
            })
            .map_err(|_| MeasurementError::InvalidCluster)?;
            slots[logical] = Some(placed);
            advance = placed.right;
        }
        let text = self
            .cluster_slots
            .iter()
            .enumerate()
            .map(|(index, range)| {
                let owner = slots[range.start].ok_or(MeasurementError::InvalidCluster)?;
                let mut extra = 0.0_f32;
                for slot in range.clone() {
                    let entry = self.entries[slot];
                    let placed = slots[slot].ok_or(MeasurementError::InvalidCluster)?;
                    extra += placed.right - (placed.left + entry.advance);
                }
                if !extra.is_finite() {
                    return Err(MeasurementError::InvalidCluster);
                }
                Ok(LinePosition {
                    x: f64::from(owner.left),
                    glyph_offset_x: 0.0,
                    extra_advance: f64::from(extra),
                    visual_rank: self.cluster_ranks[index],
                })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let dense = NativePlacedLine {
            positions: slots
                .into_iter()
                .collect::<Option<Vec<_>>>()
                .ok_or(MeasurementError::InvalidCluster)?,
            visual_to_logical: self.visual_to_logical.clone(),
            justified: share != 0.0,
        };
        Ok((text, f64::from(advance), dense))
    }
}

#[cfg(all(test, feature = "serde"))]
mod measurement_width_tests;
#[cfg(test)]
mod tests;

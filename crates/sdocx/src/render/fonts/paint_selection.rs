use std::ops::Range;

use super::PaintSourceInfo;
use crate::model::text_index::{TextIndex, TextSource};

pub(super) const MAX_SOURCE_BYTES: usize = 262_144;
pub(super) const MAX_SOURCE_UTF16: usize = 65_536;
pub(super) const MAX_SELECTED_SCALARS: usize = 16_384;

pub(super) enum SelectionError {
    InputBudget,
    InvalidRange,
}

pub(super) fn index_selection<'a>(
    source: &'a str,
    selected_utf16: &Range<u32>,
) -> Result<(TextIndex<'a>, TextSource), SelectionError> {
    if source.len() > MAX_SOURCE_BYTES {
        return Err(SelectionError::InputBudget);
    }
    let mut source_utf16 = 0_u32;
    let mut selected_scalars = 0;
    for info in PaintSourceInfo::for_text(source, 0) {
        selected_scalars += usize::from(selected_utf16.contains(&info.owner_utf16));
        source_utf16 = info.end_utf16();
        if source_utf16 as usize > MAX_SOURCE_UTF16 {
            return Err(SelectionError::InputBudget);
        }
    }
    if selected_utf16.start > selected_utf16.end || selected_utf16.end > source_utf16 {
        return Err(SelectionError::InvalidRange);
    }
    if selected_scalars > MAX_SELECTED_SCALARS {
        return Err(SelectionError::InputBudget);
    }
    let index = TextIndex::new(source);
    let selected = source_for_utf16(&index, selected_utf16).ok_or(SelectionError::InvalidRange)?;
    Ok((index, selected))
}

pub(super) fn source_for_utf16(index: &TextIndex, range: &Range<u32>) -> Option<TextSource> {
    index.source(index.utf16_to_char(range.start)?..index.utf16_to_char(range.end)?)
}

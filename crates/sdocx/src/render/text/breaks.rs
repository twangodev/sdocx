use unicode_linebreak::{BreakOpportunity, linebreaks};
use unicode_segmentation::UnicodeSegmentation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) enum BreakKind {
    Allowed,
    Mandatory,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::render) struct BreakCandidate {
    /// Scalar offset immediately after the source text retained on the line.
    pub end: usize,
    pub kind: BreakKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::render) struct ParagraphBreaks {
    pub candidates: Vec<BreakCandidate>,
    /// Grapheme ends for overflow fallback, independent of normal line-breaking rules.
    pub emergency: Vec<usize>,
}

pub(in crate::render) fn break_candidates(text: &str) -> ParagraphBreaks {
    let scalar_boundaries = text
        .char_indices()
        .map(|(byte, _)| byte)
        .chain(std::iter::once(text.len()))
        .collect::<Vec<_>>();
    let emergency = text
        .grapheme_indices(true)
        .filter_map(|(byte, grapheme)| {
            let end = byte.checked_add(grapheme.len())?;
            scalar_boundaries.binary_search(&end).ok()
        })
        .collect::<Vec<_>>();
    let candidates = linebreaks(text)
        .filter_map(|(byte, opportunity)| {
            let end = scalar_boundaries.binary_search(&byte).ok()?;
            emergency.binary_search(&end).ok()?;
            Some(BreakCandidate {
                end,
                kind: match opportunity {
                    BreakOpportunity::Allowed => BreakKind::Allowed,
                    BreakOpportunity::Mandatory => BreakKind::Mandatory,
                },
            })
        })
        .collect();
    ParagraphBreaks {
        candidates,
        emergency,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BreakKind::{Allowed, Mandatory};

    fn assert_breaks(source: &str, normal: &[(usize, BreakKind)], emergency: &[usize]) {
        let breaks = break_candidates(source);
        let actual = breaks
            .candidates
            .iter()
            .map(|c| (c.end, c.kind))
            .collect::<Vec<_>>();
        assert_eq!(actual, normal, "normal breaks in {source:?}");
        assert_eq!(breaks.emergency, emergency, "graphemes in {source:?}");
    }

    #[test]
    fn scalar_offsets_keep_graphemes_intact() {
        assert_breaks(
            "中文测试",
            &[(1, Allowed), (2, Allowed), (3, Allowed), (4, Mandatory)],
            &[1, 2, 3, 4],
        );
        assert_breaks("e\u{301}x", &[(3, Mandatory)], &[2, 3]);
        assert_breaks(
            "A👩‍👩‍👧‍👦B",
            &[(1, Allowed), (8, Allowed), (9, Mandatory)],
            &[1, 8, 9],
        );
        assert_breaks("a\r\nb", &[(3, Mandatory), (4, Mandatory)], &[1, 3, 4]);
    }

    #[test]
    fn nonbreaking_space_and_word_joiner_suppress_normal_breaks() {
        for text in ["ab\u{a0}cd ef", "ab\u{2060}cd ef"] {
            assert_breaks(
                text,
                &[(6, Allowed), (8, Mandatory)],
                &[1, 2, 3, 4, 5, 6, 7, 8],
            );
        }
    }

    #[test]
    fn break_offsets_include_leading_repeated_and_trailing_spaces() {
        assert_breaks("", &[], &[]);
        assert_breaks("   ", &[(3, Mandatory)], &[1, 2, 3]);
        assert_breaks(
            " a  b   ",
            &[(1, Allowed), (4, Allowed), (8, Mandatory)],
            &[1, 2, 3, 4, 5, 6, 7, 8],
        );
    }
}

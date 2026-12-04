use super::*;
use crate::render::fonts::{PaintGlyphMetrics, PaintInkBounds};

fn default_paint() -> PaintLayoutPaint {
    PaintLayoutPaint {
        size: 1700.0,
        scale_x: 1.0,
        skew_x: 0.0,
        letter_spacing: 0.0,
        word_spacing: 0.0,
    }
}

fn glyph(id: u32, owner_utf16: u32) -> PaintShapedGlyph {
    PaintShapedGlyph {
        id,
        owner_utf16,
        x_advance: 256,
        y_advance: 0,
        x_offset: 0,
        y_offset: 0,
        unsafe_to_break: false,
        backend: PaintGlyphMetrics {
            advance: 1.0,
            ink: PaintInkBounds::default(),
        },
    }
}

fn layout_chunk(glyphs: &[PaintShapedGlyph]) -> PaintLayoutChunk<'_> {
    PaintLayoutChunk {
        source: Arc::from("AV"),
        source_utf16_length: 2,
        range_utf16: 0..2,
        direction: 4,
        script: u32::from_be_bytes(*b"Latn"),
        font_slot: 0,
        font_fakery: 0,
        glyphs,
    }
}

#[test]
fn unsupported_profiles_and_invalid_geometry_are_explicit() {
    let glyphs = [glyph(38, 0), glyph(59, 1)];
    fn expect(paint: PaintLayoutPaint, chunk: PaintLayoutChunk<'_>, error: PaintLayoutError) {
        assert_eq!(paint_layout(paint, &[chunk]).unwrap_err(), error);
    }
    let mut paint = default_paint();
    paint.word_spacing = 1.0;
    expect(
        paint,
        layout_chunk(&glyphs),
        PaintLayoutError::UnsupportedPaint,
    );
    paint = default_paint();
    paint.skew_x = f32::NAN;
    expect(
        paint,
        layout_chunk(&glyphs),
        PaintLayoutError::NonFinitePaint,
    );
    let mut chunk = layout_chunk(&glyphs);
    chunk.script = u32::from_be_bytes(*b"Arab");
    expect(default_paint(), chunk, PaintLayoutError::UnsupportedScript);
    let mut chunk = layout_chunk(&glyphs);
    chunk.direction = 6;
    expect(
        default_paint(),
        chunk,
        PaintLayoutError::UnsupportedDirection,
    );
    let mut chunk = layout_chunk(&glyphs);
    chunk.font_slot = 1;
    expect(
        default_paint(),
        chunk,
        PaintLayoutError::UnsupportedFontSlot,
    );
    let mut chunk = layout_chunk(&glyphs);
    chunk.font_fakery = 1;
    expect(
        default_paint(),
        chunk,
        PaintLayoutError::UnsupportedFontFakery,
    );
    let mut chunk = layout_chunk(&glyphs);
    chunk.source_utf16_length = 1;
    expect(
        default_paint(),
        chunk,
        PaintLayoutError::SourceRangeOutOfBounds,
    );
    let mut chunk = layout_chunk(&glyphs);
    chunk.range_utf16 = Range { start: 2, end: 1 };
    expect(default_paint(), chunk, PaintLayoutError::InvalidRange);
    let mut chunk = layout_chunk(&glyphs);
    chunk.range_utf16 = 0..MAX_UTF16_ENTRIES as u32 + 1;
    expect(default_paint(), chunk, PaintLayoutError::LimitExceeded);
    let mut invalid = glyphs.clone();
    invalid[0].owner_utf16 = 2;
    expect(
        default_paint(),
        layout_chunk(&invalid),
        PaintLayoutError::OwnerOutOfRange,
    );
    invalid = glyphs.clone();
    invalid[0].y_advance = 1;
    expect(
        default_paint(),
        layout_chunk(&invalid),
        PaintLayoutError::UnsupportedVerticalAdvance,
    );
    invalid = glyphs.clone();
    invalid[0].backend.ink.left = f32::INFINITY;
    expect(
        default_paint(),
        layout_chunk(&invalid),
        PaintLayoutError::NonFiniteInk,
    );
    invalid = glyphs.clone();
    invalid.reverse();
    expect(
        default_paint(),
        layout_chunk(&invalid),
        PaintLayoutError::NonMonotoneOwners,
    );
    assert_eq!(
        paint_layout(
            default_paint(),
            &[layout_chunk(&glyphs), layout_chunk(&glyphs)]
        )
        .unwrap_err(),
        PaintLayoutError::UnsupportedChunks
    );
    for raw in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 8_388_608.0] {
        assert_eq!(
            super::super::paint_shaping::paint_advance(raw, false).ok(),
            None
        );
    }
    assert_eq!(
        super::super::paint_shaping::paint_advance(-8_388_608.0, false).ok(),
        Some(i32::MIN)
    );
}

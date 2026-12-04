use super::FontBook;
use crate::render::harfrust;
use harfrust::font::{BuiltinFontFuncs, FontFuncs};
use harfrust::{
    Direction, FontRef, GlyphId, IntegerScalingRounding, ShapeOptions, ShaperData, UnicodeBuffer,
};

struct AvAdvances {
    a: i32,
    v: i32,
}

impl FontFuncs for AvAdvances {
    fn advance_width(&mut self, _: &BuiltinFontFuncs, glyph: GlyphId) -> i32 {
        match glyph.to_u32() {
            38 => self.a,
            59 => self.v,
            id => panic!("unexpected glyph {id} in AV"),
        }
    }

    fn advance_height(&mut self, _: &BuiltinFontFuncs, _: GlyphId) -> i32 {
        unreachable!("horizontal AV text")
    }

    fn vertical_origin(&mut self, _: &BuiltinFontFuncs, _: GlyphId) -> (i32, i32) {
        unreachable!("horizontal AV text")
    }

    fn extents(&mut self, _: &BuiltinFontFuncs, _: GlyphId) -> Option<harfrust::GlyphExtents> {
        unreachable!("AV has no fallback marks")
    }
}

#[test]
fn signed_gpos_pair_uses_native_floor_only_when_requested() {
    let face = FontBook::default().resolve("Roboto", false, false).unwrap();
    let font = FontRef::from_index(face.bytes(), face.index).unwrap();
    let data = ShaperData::new(&font);
    let shaper = data.shaper(&font).build();
    for (scale, a, v, rounding, expected_first) in [
        (435200, 283904, 276992, None, 265417),
        (
            435200,
            283904,
            276992,
            Some(IntegerScalingRounding::Nearest),
            265417,
        ),
        (
            435200,
            283904,
            276992,
            Some(IntegerScalingRounding::Floor),
            265416,
        ),
        (
            25603200,
            16702088,
            16289536,
            Some(IntegerScalingRounding::Floor),
            15614452,
        ),
    ] {
        let mut buffer = UnicodeBuffer::new();
        buffer.add('A', 0);
        buffer.add('V', 1);
        buffer.set_script(harfrust::script::LATIN);
        buffer.set_direction(Direction::LeftToRight);
        let mut advances = AvAdvances { a, v };
        let mut options = ShapeOptions::new()
            .scale_separate(Some((scale, scale)))
            .font_funcs(Some(&mut advances));
        if let Some(rounding) = rounding {
            options = options.integer_scaling_rounding(rounding);
        }
        let run = shaper.shape(buffer, options);
        let advances: Vec<_> = run.glyph_positions().iter().map(|p| p.x_advance).collect();
        assert_eq!(advances, [expected_first, v]);
    }
}

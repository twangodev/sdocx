use alloc::boxed::Box;
use core::any::Any;

use super::aat::map::*;
use super::ot_map::*;
use super::ot_shape::*;
use super::ot_shaper::*;
use super::{Direction, Feature, Language, Script, hb_font_t, hb_mask_t};

/// A reusable plan for shaping a text buffer.
pub struct hb_ot_shape_plan_t {
    pub(crate) direction: Direction,
    pub(crate) script: Option<Script>,
    pub(crate) language: Option<Language>,
    pub(crate) shaper: &'static hb_ot_shaper_t,
    pub(crate) ot_map: hb_ot_map_t,
    pub(crate) aat_map: AatMap,
    pub(crate) data: Option<Box<dyn Any + Send + Sync>>,

    pub(crate) frac_mask: hb_mask_t,
    pub(crate) numr_mask: hb_mask_t,
    pub(crate) dnom_mask: hb_mask_t,
    pub(crate) rtlm_mask: hb_mask_t,
    pub(crate) kern_mask: hb_mask_t,

    pub(crate) requested_kerning: bool,
    pub(crate) has_frac: bool,
    pub(crate) has_vert: bool,
    pub(crate) has_gpos_mark: bool,
    pub(crate) zero_marks: bool,
    pub(crate) fallback_glyph_classes: bool,
    pub(crate) fallback_mark_positioning: bool,
    pub(crate) adjust_mark_positioning_when_zeroing: bool,

    pub(crate) apply_gpos: bool,
    pub(crate) apply_fallback_kern: bool,
    pub(crate) apply_kern: bool,
    pub(crate) apply_kerx: bool,
    pub(crate) apply_morx: bool,
    pub(crate) apply_trak: bool,
}

pub trait AnyFont {
    fn with_font<F, R>(&self, f: F) -> R
    where
        F: FnOnce(Option<&hb_font_t>) -> R;
}

impl AnyFont for hb_font_t<'_> {
    fn with_font<F, R>(&self, f: F) -> R
    where
        F: FnOnce(Option<&hb_font_t>) -> R,
    {
        f(Some(self))
    }
}

impl AnyFont for crate::render::harfrust::font::FontInstance {
    fn with_font<F, R>(&self, f: F) -> R
    where
        F: FnOnce(Option<&hb_font_t>) -> R,
    {
        let hb_font = hb_font_t::from_font(self);
        f(hb_font.as_ref())
    }
}

impl hb_ot_shape_plan_t {
    /// Returns a plan that can be used for shaping any buffer with the
    /// provided properties.
    pub fn new(
        font: &impl AnyFont,
        direction: Direction,
        script: Option<Script>,
        language: Option<&Language>,
        user_features: &[Feature],
    ) -> Self {
        assert_ne!(
            direction,
            Direction::Invalid,
            "Direction must not be Invalid"
        );
        font.with_font(|font| {
            let font = font.expect("font should be available for shaping");
            let mut planner = hb_ot_shape_planner_t::new(font, direction, script, language);
            planner.collect_features(user_features);
            planner.compile(user_features)
        })
    }

    pub(crate) fn data<T: 'static>(&self) -> &T {
        self.data.as_ref().unwrap().downcast_ref().unwrap()
    }
}

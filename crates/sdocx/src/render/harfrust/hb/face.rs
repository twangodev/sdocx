use alloc::boxed::Box;
use read_fonts::types::F2Dot14;
use read_fonts::{FontRef, TableProvider};
use smallvec::SmallVec;

// libm used for f32::floor() and f32::ceil()
#[cfg(not(feature = "render"))]
#[allow(unused_imports)]
use core_maths::CoreFloat as _;

use super::aat::AatTables;
use super::buffer::hb_buffer_t;
use super::charmap::{Charmap, cache_t as cmap_cache_t};
use super::font_funcs::FontFuncsDispatch;
use super::glyph_metrics::GlyphMetrics;
use super::ot::{LayoutTable, OtCache, OtTables};
use super::ot_layout::TableIndex;
use super::ot_shape::OtShapeContext;
use crate::render::harfrust::hb::aat::AatCache;
use crate::render::harfrust::hb::tables::TableRanges;
use crate::render::harfrust::{Feature, GlyphBuffer, ShapePlan, UnicodeBuffer, script};

pub use super::font_funcs::{AdvanceWidthBatch, BuiltinFontFuncs, FontFuncs};

/// Data required for shaping with a single font.
pub struct ShaperData {
    table_ranges: TableRanges,
    ot_cache: OtCache,
    aat_cache: AatCache,
    cmap_cache: cmap_cache_t,
    // True if a font has both trak and STAT tables.
    apply_trak: bool,
}

impl ShaperData {
    /// Creates new cached shaper data for the given font.
    pub fn new(font: &FontRef) -> Self {
        let ot_cache = OtCache::new(font);
        let aat_cache = AatCache::new(font, &ot_cache);
        let table_ranges = TableRanges::new(font);
        let cmap_cache = cmap_cache_t::new();
        let apply_trak = font.trak().is_ok() && font.stat().is_ok();
        Self {
            table_ranges,
            ot_cache,
            aat_cache,
            cmap_cache,
            apply_trak,
        }
    }

    fn from_font(font: &crate::render::harfrust::font::Font) -> Self {
        let tables = font.tables();
        let ot_cache = OtCache::new(&tables);
        let aat_cache = AatCache::new(&tables, &ot_cache);
        let table_ranges = TableRanges::from_tables(&tables);
        let cmap_cache = cmap_cache_t::new();
        let apply_trak = tables.trak_data().is_some() && tables.stat_data().is_some();
        Self {
            table_ranges,
            ot_cache,
            aat_cache,
            cmap_cache,
            apply_trak,
        }
    }

    /// Returns a builder for constructing a new shaper with the given
    /// font.
    pub fn shaper<'a>(&'a self, font: &FontRef<'a>) -> ShaperBuilder<'a> {
        ShaperBuilder {
            data: self,
            font: font.clone(),
            instance: None,
        }
    }
}

// Maximum number of coordinates to store inline before spilling to the
// heap.
//
// Any value between 5 and 11 yields a SmallVec footprint of 32 bytes.
const MAX_INLINE_COORDS: usize = 11;

/// An instance of a variable font.
#[derive(Clone, Default, Debug)]
pub struct ShaperInstance {
    coords: SmallVec<[F2Dot14; MAX_INLINE_COORDS]>,
    pub(crate) feature_variations: [Option<u32>; 2],
    // TODO: this is a good place to hang variation specific caches
}

impl ShaperInstance {
    /// Returns the underlying set of normalized coordinates.
    pub fn coords(&self) -> &[F2Dot14] {
        &self.coords
    }
}

/// Builder type for constructing a [`Shaper`](crate::render::harfrust::Shaper).
pub struct ShaperBuilder<'a> {
    data: &'a ShaperData,
    font: FontRef<'a>,
    instance: Option<&'a ShaperInstance>,
}

impl<'a> ShaperBuilder<'a> {
    /// Builds the shaper with the current configuration.
    pub fn build(self) -> crate::render::harfrust::Shaper<'a> {
        let font = self.font;
        let units_per_em = self.data.table_ranges.units_per_em;
        let charmap = Charmap::new(&font, &self.data.table_ranges);
        let glyph_metrics = GlyphMetrics::new(&font, &self.data.table_ranges);
        let (coords, feature_variations) = self
            .instance
            .map(|instance| (instance.coords(), instance.feature_variations))
            .unwrap_or_default();
        let ot_tables = OtTables::new(
            &font,
            &self.data.ot_cache,
            &self.data.table_ranges,
            coords,
            feature_variations,
        );
        let aat_tables = AatTables::new(&font, &self.data.aat_cache, &self.data.table_ranges);
        let font = FontKind::FontRef(FontRefData {
            glyph_metrics,
            charmap,
        });
        hb_font_t {
            font,
            units_per_em,
            cmap_cache: &self.data.cmap_cache,
            ot_tables,
            aat_tables,
            apply_trak: self.data.apply_trak,
        }
    }
}

/// Rounding used when integer font coordinates are scaled during shaping.
#[derive(Clone, Copy, Debug, Default)]
pub enum IntegerScalingRounding {
    /// Round to nearest, with halfway values rounded toward positive infinity.
    #[default]
    Nearest,
    /// Round toward negative infinity, matching legacy integer HarfBuzz scaling.
    Floor,
}
impl IntegerScalingRounding {
    fn bias(self) -> i64 {
        match self {
            Self::Nearest => 32768,
            Self::Floor => 0,
        }
    }
}

/// Options which can be used to configure shaping.
#[derive(Default)]
pub struct ShapeOptions<'a> {
    plan: Option<&'a ShapePlan>,
    scale: Option<(i32, i32)>,
    integer_scaling_rounding: IntegerScalingRounding,
    point_size: Option<f32>,
    features: &'a [Feature],
    font_funcs: Option<&'a mut (dyn FontFuncs + 'a)>,
}

impl<'a> ShapeOptions<'a> {
    /// Creates a default set of shape options ready for configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets separate x- and y-scale factors to use during shaping.
    ///
    /// Each axis uses the same semantics as [`scale`](Self::scale).
    pub fn scale_separate(mut self, scale: Option<(i32, i32)>) -> Self {
        self.scale = scale;
        self
    }

    /// Sets rounding for integer font coordinates; fractional deltas and extents retain their rules.
    pub fn integer_scaling_rounding(mut self, rounding: IntegerScalingRounding) -> Self {
        self.integer_scaling_rounding = rounding;
        self
    }

    /// Sets the features to apply during shaping.
    pub fn features(mut self, features: &'a [Feature]) -> Self {
        self.features = features;
        self
    }

    /// Sets optional font functions used for shaping.
    pub fn font_funcs(mut self, funcs: Option<&'a mut (dyn FontFuncs + 'a)>) -> Self {
        self.font_funcs = funcs;
        self
    }
}

#[derive(Copy, Clone)]
pub(crate) struct Scale {
    x_mult: i64,
    y_mult: i64,
    x_multf: f32,
    y_multf: f32,
    rounding_bias: i64,
}

impl Default for Scale {
    fn default() -> Self {
        Self {
            x_mult: 1 << 16,
            y_mult: 1 << 16,
            x_multf: 1.0,
            y_multf: 1.0,
            rounding_bias: 32768,
        }
    }
}

// Various conversions between f32 and i32
#[allow(clippy::cast_precision_loss)]
impl Scale {
    pub(crate) fn new(scale: Option<(i32, i32)>, upem: i32) -> Self {
        let (Some((x_scale, y_scale)), true) = (scale, upem != 0) else {
            // When scale is not configured, or upem is zero, return results
            // in font units.
            return Self::default();
        };
        let [x_mult, y_mult] = [x_scale, y_scale].map(|s| Self::mult_from_scale(s, upem));
        let upem = upem as f32;
        Self {
            x_mult,
            y_mult,
            x_multf: x_scale as f32 / upem,
            y_multf: y_scale as f32 / upem,
            rounding_bias: 32768,
        }
    }

    fn with_integer_rounding(mut self, rounding: IntegerScalingRounding) -> Self {
        self.rounding_bias = rounding.bias();
        self
    }

    #[inline(always)]
    pub(crate) fn scale_x(&self, x: i32) -> i32 {
        self.scale_by_mult(x, self.x_mult)
    }

    #[inline(always)]
    pub(crate) fn scale_y(&self, y: i32) -> i32 {
        self.scale_by_mult(y, self.y_mult)
    }

    /// Scales a fractional (font-unit) value, matching HarfBuzz's `em_scalef`
    /// (`roundf(v * scale / upem)`).
    #[inline(always)]
    pub(crate) fn scale_x_f(&self, x: f32) -> i32 {
        (x * self.x_multf).round() as i32
    }

    #[inline(always)]
    pub(crate) fn scale_y_f(&self, y: f32) -> i32 {
        (y * self.y_multf).round() as i32
    }

    /// Scales glyph extents using HarfBuzz's corner-based float arithmetic:
    /// floor the origin corners and ceil the far corners before deriving the
    /// final width/height.
    /// hb_font_t::scale_glyph_extents: <https://github.com/harfbuzz/harfbuzz/blob/88adc6437ef561486a5adf1822410297ef4a852b/src/hb-font.hh#L201>'
    pub(crate) fn scale_extents(&self, mut extents: GlyphExtents) -> GlyphExtents {
        let x1 = extents.x_bearing as f32 * self.x_multf;
        let y1 = extents.y_bearing as f32 * self.y_multf;
        let x2 = (i64::from(extents.x_bearing) + i64::from(extents.width)) as f32 * self.x_multf;
        let y2 = (i64::from(extents.y_bearing) + i64::from(extents.height)) as f32 * self.y_multf;
        let rx1 = x1.floor();
        let ry1 = y1.floor();
        let rx2 = x2.ceil();
        let ry2 = y2.ceil();
        extents.x_bearing = rx1 as i32;
        extents.y_bearing = ry1 as i32;
        extents.width = (f64::from(rx2) - f64::from(rx1)) as i32;
        extents.height = (f64::from(ry2) - f64::from(ry1)) as i32;
        extents
    }

    #[inline(always)]
    fn mult_from_scale(scale: i32, upem: i32) -> i64 {
        if scale < 0 {
            -((-(scale as i64)) << 16) / upem as i64
        } else {
            ((scale as i64) << 16) / upem as i64
        }
    }

    #[inline(always)]
    fn scale_by_mult(&self, value: i32, mult: i64) -> i32 {
        ((i64::from(value) * mult + self.rounding_bias) >> 16) as i32
    }
}

/// Shapes the buffer content using provided options.
///
/// Consumes the buffer. You can then run [`GlyphBuffer::clear`] to get the [`UnicodeBuffer`] back
/// without allocating a new one.
///
/// If a plan is provided, it is up to the caller to ensure that the shape plan matches the
/// properties of the provided buffer, otherwise the shaping result will likely be incorrect.
///
/// # Panics
///
/// Will panic when debugging assertions are enabled if the buffer and plan have mismatched
/// properties.
#[cfg(feature = "experimental_font_api")]
pub fn shape(
    font: &crate::render::harfrust::font::FontInstance,
    buffer: UnicodeBuffer,
    mut options: ShapeOptions<'_>,
) -> GlyphBuffer {
    let hb_font = hb_font_t::from_font(font);
    let Some(hb_font) = hb_font.as_ref() else {
        let mut buffer = buffer;
        buffer.clear();
        return GlyphBuffer(buffer.0);
    };
    // If the user didn't request an explicit scale but the font instance
    // has a size, set the scale to that size with 16 fractional bits.
    if options.scale.is_none() {
        if let Some(ppem) = font.size() {
            options = options.scale(Some((ppem * 65536.0) as i32));
        }
    }
    let mut buffer = buffer.0;
    hb_font.shape_buffer(&mut buffer, options);
    GlyphBuffer(buffer)
}

// This will go away completely when we drop the old API.
#[allow(clippy::large_enum_variant)]
#[derive(Clone)]
pub enum FontKind<'a> {
    FontRef(FontRefData<'a>),
    FontInstance(
        &'a crate::render::harfrust::font::FontInstance,
        BasicFontMetrics,
    ),
}

#[derive(Clone)]
pub struct FontRefData<'a> {
    pub(crate) glyph_metrics: GlyphMetrics<'a>,
    pub(crate) charmap: Charmap<'a>,
}

#[derive(Copy, Clone, Debug)]
pub struct BasicFontMetrics {
    pub units_per_em: u16,
    pub num_glyphs: u32,
    pub ascent: i16,
    pub descent: i16,
}

/// A configured shaper.
#[derive(Clone)]
pub struct hb_font_t<'a> {
    pub(crate) font: FontKind<'a>,
    pub(crate) units_per_em: u16,
    pub(crate) cmap_cache: &'a cmap_cache_t,
    pub(crate) ot_tables: OtTables<'a>,
    pub(crate) aat_tables: AatTables<'a>,
    pub(crate) apply_trak: bool,
}

impl<'a> crate::render::harfrust::Shaper<'a> {
    pub(crate) fn from_font(font: &'a crate::render::harfrust::font::FontInstance) -> Option<Self> {
        let data =
            crate::render::harfrust::font::_font_interop::_get_or_init_shaping_data(font, || {
                Box::new(ShaperData::from_font(font))
            })
            .downcast_ref::<ShaperData>()?;
        let metrics = BasicFontMetrics {
            units_per_em: data.table_ranges.units_per_em,
            num_glyphs: data.table_ranges.num_glyphs,
            ascent: data.table_ranges.ascent,
            descent: data.table_ranges.descent,
        };
        let coords = font.normalized_coords();
        let feature_variations = if coords.is_empty() {
            [None; 2]
        } else {
            let feature_variations = font.feature_variations();
            [feature_variations.gsub(), feature_variations.gpos()]
        };
        let tables = font.tables();
        let ot_tables = OtTables::from_tables(&tables, &data.ot_cache, coords, feature_variations);
        let aat_tables = AatTables::from_tables(&tables, &data.aat_cache);
        Some(Self {
            font: FontKind::FontInstance(font, metrics),
            units_per_em: data.table_ranges.units_per_em,
            cmap_cache: &data.cmap_cache,
            ot_tables,
            aat_tables,
            apply_trak: data.apply_trak,
        })
    }

    /// Shapes the buffer content using provided options.
    ///
    /// Consumes the buffer. You can then run [`GlyphBuffer::clear`] to get the [`UnicodeBuffer`] back
    /// without allocating a new one.
    ///
    /// If a plan is provided, it is up to the caller to ensure that the shape plan matches the
    /// properties of the provided buffer, otherwise the shaping result will likely be incorrect.
    ///
    /// # Panics
    ///
    /// Will panic when debugging assertions are enabled if the buffer and plan have mismatched
    /// properties.
    pub fn shape(&self, buffer: UnicodeBuffer, options: ShapeOptions<'_>) -> GlyphBuffer {
        let mut buffer = buffer.0;
        self.shape_buffer(&mut buffer, options);
        GlyphBuffer(buffer)
    }

    fn shape_buffer(&self, buffer: &mut hb_buffer_t, options: ShapeOptions<'_>) {
        if let Some(plan) = options.plan {
            self.shape_with_plan(plan, buffer, options);
        } else {
            let plan = ShapePlan::new(
                self,
                buffer.direction,
                buffer.script,
                buffer.language.as_ref(),
                options.features,
            );
            self.shape_with_plan(&plan, buffer, options);
        }
    }

    fn shape_with_plan(
        &self,
        plan: &ShapePlan,
        buffer: &mut hb_buffer_t,
        options: ShapeOptions<'_>,
    ) {
        buffer.enter();

        assert_eq!(
            buffer.direction, plan.direction,
            "Buffer direction does not match plan direction: {:?} != {:?}",
            buffer.direction, plan.direction
        );
        assert_eq!(
            buffer.script.unwrap_or(script::UNKNOWN),
            plan.script.unwrap_or(script::UNKNOWN),
            "Buffer script does not match plan script: {:?} != {:?}",
            buffer.script.unwrap_or(script::UNKNOWN),
            plan.script.unwrap_or(script::UNKNOWN)
        );

        if buffer.len > 0 {
            // Save the original direction, we use it later.
            let target_direction = buffer.direction;
            let scale = Scale::new(options.scale, self.units_per_em as i32)
                .with_integer_rounding(options.integer_scaling_rounding);
            let mut font_funcs = FontFuncsDispatch::new(self, scale, options.font_funcs);
            OtShapeContext {
                plan,
                face: self,
                buffer,
                target_direction,
                features: options.features,
                point_size: options.point_size,
                font_funcs: &mut font_funcs,
            }
            .shape_internal();
        }

        buffer.leave();
    }

    pub(crate) fn layout_table(&self, table_index: TableIndex) -> Option<LayoutTable<'a>> {
        match table_index {
            TableIndex::GSUB => self
                .ot_tables
                .gsub
                .as_ref()
                .map(|table| LayoutTable::Gsub(table.table.clone())),
            TableIndex::GPOS => self
                .ot_tables
                .gpos
                .as_ref()
                .map(|table| LayoutTable::Gpos(table.table.clone())),
        }
    }

    pub(crate) fn layout_tables(&self) -> impl Iterator<Item = (TableIndex, LayoutTable<'a>)> + '_ {
        TableIndex::iter().filter_map(move |idx| self.layout_table(idx).map(|table| (idx, table)))
    }
}

/// Glyph ink extents in font units.
///
/// This matches HarfBuzz's glyph extents layout and semantics.
#[derive(Clone, Copy, Default, bytemuck::Pod, bytemuck::Zeroable)]
#[repr(C)]
pub struct GlyphExtents {
    /// Horizontal bearing from glyph origin to the left side of the ink box.
    pub x_bearing: i32,
    /// Vertical bearing from glyph origin to the top of the ink box.
    pub y_bearing: i32,
    /// Width of the glyph ink box.
    pub width: i32,
    /// Height of the glyph ink box.
    pub height: i32,
}

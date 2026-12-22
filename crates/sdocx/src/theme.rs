//! Canvas color selection shared by stroke preparation and page rendering.

use crate::{Color, DocumentMetadata, Page, Stroke};

/// Color treatment to use while rendering a document.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum RenderColorMode {
    /// Infer the color treatment from the page or document background.
    #[default]
    Auto,
    /// Use light-canvas defaults.
    Light,
    /// Use dark-canvas defaults.
    Dark,
}

// Default ink for uncolored strokes, by canvas: light on dark, dark on light.
const DEFAULT_INK_DARK_MODE: &str = "#ffffff";
const DEFAULT_INK_LIGHT_MODE: &str = "#1a1a1a";

/// Resolved paper and foreground defaults shared by rendering and inspection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderTheme {
    background: Color,
    adapt_colors: bool,
    compatible: bool,
    dark_span_colors: bool,
    preserve_chroma: bool,
}

impl RenderTheme {
    pub(crate) fn for_canvas(dark: bool) -> Self {
        let value = if dark { 37 } else { 252 };
        Self {
            background: Color {
                r: value,
                g: value,
                b: value,
            },
            adapt_colors: dark,
            compatible: true,
            dark_span_colors: dark,
            preserve_chroma: false,
        }
    }

    /// Apply the viewer's paper treatment only when a PDF background could be drawn.
    pub fn for_rendered_page(
        page: &Page,
        metadata: &DocumentMetadata,
        options: &crate::RenderOptions,
        diagnostics: &[crate::BackgroundDiagnostic],
    ) -> Self {
        let missing = crate::BackgroundDiagnostic::omitted_pdf_records(diagnostics);
        let has_pdf_paper = page
            .background
            .pdf_paper
            .as_ref()
            .is_some_and(|records| records.len() > missing);
        match (has_pdf_paper, options.invert_pdf_paper) {
            (true, true) => Self::for_inverted_pdf(),
            (true, false) => Self::resolve(page, metadata, RenderColorMode::Light),
            (false, _) => Self::resolve(page, metadata, options.color_mode),
        }
    }

    fn for_inverted_pdf() -> Self {
        Self {
            preserve_chroma: true,
            ..Self::for_canvas(true)
        }
    }

    pub fn resolve(page: &Page, metadata: &DocumentMetadata, mode: RenderColorMode) -> Self {
        let light = Color {
            r: 252,
            g: 252,
            b: 252,
        };
        let dark = Color {
            r: 37,
            g: 37,
            b: 37,
        };
        let stored = page.background_color.or(metadata.background_color);
        let background = stored.map_or_else(
            || {
                if mode == RenderColorMode::Dark {
                    dark
                } else {
                    light
                }
            },
            |color| {
                if metadata.dark_mode_compatibility == Some(false) {
                    return color;
                }
                match mode {
                    RenderColorMode::Dark
                        if color.r == color.g
                            && color.g == color.b
                            && matches!(color.r, 252 | 255) =>
                    {
                        dark
                    }
                    RenderColorMode::Light
                        if color.r == color.g
                            && color.g == color.b
                            && matches!(color.r, 0 | 1 | 37) =>
                    {
                        light
                    }
                    _ => color,
                }
            },
        );
        Self {
            background,
            preserve_chroma: false,
            compatible: metadata.dark_mode_compatibility != Some(false),
            dark_span_colors: metadata.dark_mode_compatibility != Some(false)
                && is_dark_background(background),
            adapt_colors: metadata.dark_mode_compatibility != Some(false)
                && (is_dark_background(background)
                    || (mode == RenderColorMode::Light && stored.is_some_and(is_dark_background))),
        }
    }

    pub(crate) fn on_background(self, background: Color) -> Self {
        Self {
            background,
            adapt_colors: self.compatible,
            ..self
        }
    }

    pub(crate) fn foreground_color(self, color: Color) -> Color {
        if self.preserve_chroma && (color.r != color.g || color.g != color.b) {
            return color;
        }
        let reversed = reverse_color(color);
        if self.adapt_colors
            && contrast(reversed, self.background) > contrast(color, self.background)
        {
            reversed
        } else {
            color
        }
    }

    pub(crate) fn span_color(self, color: Color) -> Color {
        if self.preserve_chroma {
            self.foreground_color(color)
        } else if self.dark_span_colors {
            reverse_color(color)
        } else {
            color
        }
    }

    pub(crate) fn stroke_foreground(self, stroke: &Stroke, saved_argb: u32) -> String {
        let color = stroke.color.unwrap_or_else(|| argb_rgb(saved_argb));
        self.foreground(Some(color))
    }

    pub(crate) fn foreground(self, color: Option<Color>) -> String {
        color.map_or_else(
            || self.default_ink().into(),
            |color| color_hex(&self.foreground_color(color)),
        )
    }

    pub(crate) fn on_surface(self, color: Color, opacity: f64) -> Self {
        let blend =
            |fg, bg| (f64::from(fg) * opacity + f64::from(bg) * (1.0 - opacity)).round() as u8;
        self.on_background(Color {
            r: blend(color.r, self.background.r),
            g: blend(color.g, self.background.g),
            b: blend(color.b, self.background.b),
        })
    }

    pub fn background(self) -> Color {
        self.background
    }

    pub fn is_dark(self) -> bool {
        is_dark_background(self.background)
    }

    pub fn default_ink(self) -> &'static str {
        if self.is_dark() {
            DEFAULT_INK_DARK_MODE
        } else {
            DEFAULT_INK_LIGHT_MODE
        }
    }
}

pub(crate) fn argb_rgb(argb: u32) -> Color {
    Color {
        r: (argb >> 16) as u8,
        g: (argb >> 8) as u8,
        b: argb as u8,
    }
}

pub(crate) fn color_hex(color: &Color) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

fn is_dark_background(color: Color) -> bool {
    299 * u32::from(color.r) + 587 * u32::from(color.g) + 114 * u32::from(color.b) < 128_000
}

fn contrast(a: Color, b: Color) -> f64 {
    let luminance = |color: Color| {
        let linear = |v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(color.r) + 0.7152 * linear(color.g) + 0.0722 * linear(color.b)
    };
    let a = luminance(a);
    let b = luminance(b);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn reverse_color(color: Color) -> Color {
    let min = color.r.min(color.g).min(color.b);
    let max = color.r.max(color.g).max(color.b);
    let lightness = (f32::from(max) / 255.0 + f32::from(min) / 255.0) * 0.5;
    if (0.4..=0.6).contains(&lightness) {
        return color;
    }
    // Reversing HSL lightness preserves chroma and shifts each RGB channel equally.
    let offset = 255 - i16::from(min) - i16::from(max);
    let channel = |value| (i16::from(value) + offset) as u8;
    Color {
        r: channel(color.r),
        g: channel(color.g),
        b: channel(color.b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inverted_paper_only_adjusts_neutral_ink_for_contrast() {
        let theme = RenderTheme::for_inverted_pdf();
        let black = Color { r: 0, g: 0, b: 0 };
        let white = Color {
            r: 255,
            g: 255,
            b: 255,
        };
        let navy = Color { r: 4, g: 16, b: 47 };
        for (saved, expected) in [(black, white), (white, white), (navy, navy)] {
            assert_eq!(theme.foreground_color(saved), expected);
            assert_eq!(theme.span_color(saved), expected);
        }
    }

    #[test]
    fn detects_the_active_theme_from_canvas_color() {
        for (intensity, dark) in [(0x25, true), (127, true), (128, false), (0xfc, false)] {
            let color = Color {
                r: intensity,
                g: intensity,
                b: intensity,
            };
            assert_eq!(is_dark_background(color), dark);
        }
    }

    #[test]
    fn page_resolution_selects_background_span_reversal_with_compatibility() {
        let page = Page {
            uuid: String::new(),
            width: 100,
            height: 100,
            content_bbox: Default::default(),
            background_color: None,
            template: None,
            background: Default::default(),
            objects: Vec::new(),
        };
        let color = Color {
            r: 244,
            g: 244,
            b: 244,
        };
        for (mode, compatible, reversed) in [
            (RenderColorMode::Light, true, false),
            (RenderColorMode::Dark, true, true),
            (RenderColorMode::Dark, false, false),
        ] {
            let metadata = DocumentMetadata {
                dark_mode_compatibility: Some(compatible),
                ..Default::default()
            };
            let theme = RenderTheme::resolve(&page, &metadata, mode);
            assert_eq!(
                theme.span_color(color),
                if reversed {
                    reverse_color(color)
                } else {
                    color
                }
            );
        }
    }

    #[test]
    fn background_spans_keep_the_selected_page_theme_across_local_surfaces() {
        let dark = RenderTheme::for_canvas(true);
        let incompatible = RenderTheme {
            compatible: false,
            dark_span_colors: false,
            ..dark
        };
        let light = RenderTheme {
            adapt_colors: true,
            ..RenderTheme::for_canvas(false)
        };
        for color in [
            Color {
                r: 244,
                g: 244,
                b: 244,
            },
            Color {
                r: 18,
                g: 52,
                b: 86,
            },
            Color { r: 255, g: 0, b: 0 },
        ] {
            assert_eq!(dark.span_color(color), reverse_color(color));
            assert_eq!(light.span_color(color), color);
            assert_eq!(incompatible.span_color(color), color);
            assert_eq!(
                dark.on_background(Color {
                    r: 255,
                    g: 255,
                    b: 255
                })
                .span_color(color),
                reverse_color(color)
            );
            assert_eq!(
                light
                    .on_background(Color { r: 0, g: 0, b: 0 })
                    .span_color(color),
                color
            );
            assert_eq!(
                dark.on_surface(
                    Color {
                        r: 255,
                        g: 255,
                        b: 255
                    },
                    1.0
                )
                .span_color(color),
                reverse_color(color)
            );
            assert_eq!(
                light
                    .on_surface(Color { r: 0, g: 0, b: 0 }, 1.0)
                    .span_color(color),
                color
            );
            assert_eq!(
                incompatible
                    .on_background(Color { r: 0, g: 0, b: 0 })
                    .span_color(color),
                color
            );
        }
    }

    #[test]
    fn colors_match_native_dark_theme() {
        for (input, expected) in [
            (0x000000, 0xffffff),
            (0xffffff, 0x000000),
            (0x1a1a1a, 0xe5e5e5),
            (0x555555, 0xaaaaaa),
            (0x808080, 0x808080),
            (0x205018, 0xb7e7af),
            (0x3e1a75, 0xae8ae5),
            (0x53f153, 0x0eac0e),
        ] {
            let color = reverse_color(Color {
                r: (input >> 16) as u8,
                g: (input >> 8) as u8,
                b: input as u8,
            });
            let actual = u32::from(color.r) << 16 | u32::from(color.g) << 8 | u32::from(color.b);
            assert_eq!(actual, expected, "input {input:08x}");
        }
    }
}

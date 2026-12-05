use std::fs::File;
use std::io::{BufReader, BufWriter};
use std::path::Path;

use crate::Result;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RgbImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 3]>,
}

impl RgbImage {
    pub fn blank(width: u32, height: u32, color: [u8; 3]) -> Self {
        Self {
            width,
            height,
            pixels: vec![color; (width as usize).saturating_mul(height as usize)],
        }
    }

    pub fn from_png(path: impl AsRef<Path>) -> Result<Self> {
        let mut decoder = png::Decoder::new(BufReader::new(File::open(path)?));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder.read_info()?;
        let mut data = vec![
            0;
            reader
                .output_buffer_size()
                .ok_or("PNG output buffer size overflow")?
        ];
        let info = reader.next_frame(&mut data)?;
        let bytes = data
            .get(..info.buffer_size())
            .ok_or("PNG frame exceeds its buffer")?;
        let mut image = Self::blank(info.width, info.height, [255; 3]);
        let channels = match info.color_type {
            png::ColorType::Grayscale => 1,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Rgb => 3,
            png::ColorType::Rgba => 4,
            png::ColorType::Indexed => return Err("indexed PNG was not expanded by decoder".into()),
        };
        for (pixel, chunk) in image.pixels.iter_mut().zip(bytes.chunks_exact(channels)) {
            let (rgb, alpha) = match *chunk {
                [gray] => ([gray; 3], 255),
                [gray, alpha] => ([gray; 3], alpha),
                [red, green, blue] => ([red, green, blue], 255),
                [red, green, blue, alpha] => ([red, green, blue], alpha),
                _ => ([255; 3], 0),
            };
            *pixel = composite_white(rgb, alpha);
        }
        Ok(image)
    }

    pub fn to_png(&self, path: impl AsRef<Path>) -> Result<()> {
        let file = BufWriter::new(File::create(path)?);
        let mut encoder = png::Encoder::new(file, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header()?;
        let bytes: Vec<u8> = self
            .pixels
            .iter()
            .flat_map(|pixel| pixel.iter().copied())
            .collect();
        writer.write_image_data(&bytes)?;
        Ok(())
    }

    /// Rows of `width` pixels, top to bottom.
    pub fn rows(&self) -> std::slice::ChunksExact<'_, [u8; 3]> {
        self.pixels.chunks_exact(self.width.max(1) as usize)
    }
    pub fn rows_mut(&mut self) -> std::slice::ChunksExactMut<'_, [u8; 3]> {
        self.pixels.chunks_exact_mut(self.width.max(1) as usize)
    }
    #[cfg(test)]
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 3] {
        self.pixels[(y * self.width + x) as usize]
    }
    #[cfg(test)]
    pub fn set_pixel(&mut self, x: u32, y: u32, rgb: [u8; 3]) {
        self.pixels[(y * self.width + x) as usize] = rgb;
    }
}

/// The darkest channel of a pixel.
pub fn darkest([red, green, blue]: [u8; 3]) -> u8 {
    red.min(green).min(blue)
}

/// The spread between a pixel's brightest and darkest channels.
pub fn chroma([red, green, blue]: [u8; 3]) -> u8 {
    red.max(green).max(blue).abs_diff(red.min(green).min(blue))
}

/// Whether a pixel is darker than `threshold` below white.
pub fn is_ink(pixel: [u8; 3], threshold: u8) -> bool {
    darkest(pixel).saturating_add(threshold) < 255
}

#[expect(
    clippy::arithmetic_side_effects,
    reason = "rgb * alpha + 255 * (255 - alpha) + 127 peaks at 65,152, inside u16"
)]
pub fn composite_white(rgb: [u8; 3], alpha: u8) -> [u8; 3] {
    let alpha = u16::from(alpha);
    rgb.map(|channel| ((u16::from(channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8)
}

#[derive(Clone, Copy, Debug)]
pub struct MetricsOptions {
    pub channel_threshold: u8,
    pub ink_threshold: u8,
    pub tolerance: u8,
}

impl Default for MetricsOptions {
    fn default() -> Self {
        Self {
            channel_threshold: 16,
            ink_threshold: 32,
            tolerance: 1,
        }
    }
}

#[derive(Clone, Debug, serde::Serialize, PartialEq)]
pub struct PixelMetrics {
    pub mean_absolute_rgb_error: f64,
    pub changed_pixel_fraction: f64,
    pub reference_ink_pixels: usize,
    pub sdk_ink_pixels: usize,
    pub missing_ink_fraction: f64,
    pub extra_ink_fraction: f64,
}

pub fn measure(
    reference: &RgbImage,
    candidate: &RgbImage,
    options: MetricsOptions,
) -> Result<(PixelMetrics, RgbImage)> {
    validate_matching_dimensions(reference, candidate)?;
    let mut difference = RgbImage::blank(reference.width, reference.height, [0; 3]);
    let metrics = measure_pixels(reference, candidate, options, Some(&mut difference));
    Ok((metrics, difference))
}

pub(crate) fn measure_metrics(
    reference: &RgbImage,
    candidate: &RgbImage,
    options: MetricsOptions,
) -> Result<PixelMetrics> {
    validate_matching_dimensions(reference, candidate)?;
    Ok(measure_pixels(reference, candidate, options, None))
}

fn validate_matching_dimensions(reference: &RgbImage, candidate: &RgbImage) -> Result<()> {
    if (reference.width, reference.height) != (candidate.width, candidate.height) {
        return Err("pixel comparison requires matching dimensions".into());
    }
    Ok(())
}

fn measure_pixels(
    reference: &RgbImage,
    candidate: &RgbImage,
    options: MetricsOptions,
    difference: Option<&mut RgbImage>,
) -> PixelMetrics {
    let mut sum = 0u64;
    let mut changed = 0usize;
    let mut differences = difference.map(|image| image.pixels.iter_mut());
    for (reference_pixel, candidate_pixel) in reference.pixels.iter().zip(&candidate.pixels) {
        let channels = channel_differences(*reference_pixel, *candidate_pixel);
        sum = sum.saturating_add(channels.iter().map(|&d| u64::from(d)).sum::<u64>());
        changed = changed.saturating_add(usize::from(
            channels.iter().any(|&d| d > options.channel_threshold),
        ));
        if let Some(pixel) = differences.as_mut().and_then(Iterator::next) {
            *pixel = channels.map(|d| d.saturating_mul(4));
        }
    }
    let ref_ink: Vec<bool> = reference
        .pixels
        .iter()
        .map(|&p| is_ink(p, options.ink_threshold))
        .collect();
    let sdk_ink: Vec<bool> = candidate
        .pixels
        .iter()
        .map(|&p| is_ink(p, options.ink_threshold))
        .collect();
    let ref_count = ref_ink.iter().filter(|&&v| v).count();
    let sdk_count = sdk_ink.iter().filter(|&&v| v).count();
    let width = reference.width as usize;
    let radius = usize::from(options.tolerance);
    let (mut missing, mut extra) = (0usize, 0usize);
    let rows = ref_ink
        .chunks_exact(width.max(1))
        .zip(sdk_ink.chunks_exact(width.max(1)));
    for (y, (reference_row, candidate_row)) in rows.enumerate() {
        for (x, (&reference_cell, &candidate_cell)) in
            reference_row.iter().zip(candidate_row).enumerate()
        {
            if reference_cell && !dilated_contains(&sdk_ink, width, (x, y), radius) {
                missing = missing.saturating_add(1);
            }
            if candidate_cell && !dilated_contains(&ref_ink, width, (x, y), radius) {
                extra = extra.saturating_add(1);
            }
        }
    }
    let n = reference.pixels.len().max(1) as f64;
    PixelMetrics {
        mean_absolute_rgb_error: sum as f64 / (3.0 * n) / 255.0,
        changed_pixel_fraction: changed as f64 / n,
        reference_ink_pixels: ref_count,
        sdk_ink_pixels: sdk_count,
        missing_ink_fraction: if ref_count == 0 {
            0.0
        } else {
            missing as f64 / ref_count as f64
        },
        extra_ink_fraction: if sdk_count == 0 {
            0.0
        } else {
            extra as f64 / sdk_count as f64
        },
    }
}

fn channel_differences([ar, ag, ab]: [u8; 3], [br, bg, bb]: [u8; 3]) -> [u8; 3] {
    [ar.abs_diff(br), ag.abs_diff(bg), ab.abs_diff(bb)]
}

/// Whether a row-major mask sets any cell within `radius` of `(x, y)` on both axes.
fn dilated_contains(mask: &[bool], width: usize, (x, y): (usize, usize), radius: usize) -> bool {
    let reach = radius.saturating_add(1);
    let columns = x.saturating_sub(radius)..x.saturating_add(reach);
    mask.chunks_exact(width.max(1))
        .skip(y.saturating_sub(radius))
        .take(y.min(radius).saturating_add(reach))
        .any(|row| {
            row.get(columns.start..columns.end.min(row.len()))
                .is_some_and(|cells| cells.contains(&true))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    #[test]
    fn mean_rgb_error_preserves_reference_workflow_rounding() {
        let reference = RgbImage::blank(3, 1, [0; 3]);
        let mut candidate = reference.clone();
        candidate.set_pixel(0, 0, [17, 0, 0]);
        let (metrics, _) = measure(&reference, &candidate, MetricsOptions::default()).unwrap();
        // The previous NumPy runner averages RGB before normalizing by 255.
        assert_eq!(metrics.mean_absolute_rgb_error, 0.007407407407407407);
    }

    #[test]
    fn blank_alpha_composites_over_white() {
        let image = RgbImage::blank(1, 1, composite_white([0, 0, 0], 0));
        assert_eq!(image.pixel(0, 0), [255; 3]);
    }
    #[test]
    fn png_rgba_input_composites_over_white_like_the_reference_workflow() {
        let path = std::env::temp_dir().join(format!(
            "sdocx-rgba-{}-{}.png",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let file = File::create(&path).unwrap();
        let mut encoder = png::Encoder::new(file, 2, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[0, 0, 0, 0, 0, 0, 0, 128])
            .unwrap();
        drop(writer);
        let image = RgbImage::from_png(&path).unwrap();
        assert_eq!(image.pixel(0, 0), [255; 3]);
        assert_eq!(image.pixel(1, 0), [127; 3]);
        let _ = std::fs::remove_file(path);
    }
    #[test]
    fn tolerance_changes_ink_only_not_rgb_difference() {
        let mut a = RgbImage::blank(5, 5, [255; 3]);
        a.set_pixel(1, 2, [0; 3]);
        let mut b = RgbImage::blank(5, 5, [255; 3]);
        b.set_pixel(2, 2, [0; 3]);
        let (exact, _) = measure(
            &a,
            &b,
            MetricsOptions {
                tolerance: 0,
                ..Default::default()
            },
        )
        .unwrap();
        let (near, _) = measure(
            &a,
            &b,
            MetricsOptions {
                tolerance: 1,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(exact.missing_ink_fraction > 0.0);
        assert_eq!(near.missing_ink_fraction, 0.0);
        assert_eq!(exact.changed_pixel_fraction, near.changed_pixel_fraction);
    }
}

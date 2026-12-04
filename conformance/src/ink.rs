//! Compare rendered ink inside selected prepared-stroke bounds.
//!
//! Images must use the same dimensions and one pixel per geometry unit. Three
//! pixels of padding retain antialias coverage. Profile/settings filters select
//! regions, not individual overlapping objects; a region mask cannot undo
//! compositing where strokes overlap.

use std::io::{Error, ErrorKind};

use serde_json::{Value, json};

use crate::Result;
use crate::image::{MetricsOptions, RgbImage, ink_coverage};

const PADDING: i64 = 3;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InkOptions {
    pub profile: Option<String>,
    pub settings: Option<String>,
    pub region: Option<[i64; 4]>,
    pub chroma_threshold: Option<u8>,
}

/// Build the union mask for selected geometry records and return their count.
pub fn stroke_regions(
    rows: &[Value],
    size: (u32, u32),
    options: &InkOptions,
) -> Result<(Vec<bool>, usize)> {
    let (width, height) = (i64::from(size.0), i64::from(size.1));
    if let Some([x0, y0, x1, y1]) = options.region
        && (x0 < 0 || y0 < 0 || x0 >= x1 || y0 >= y1 || x1 > width || y1 > height)
    {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "region must be a nonempty rectangle inside the image",
        )
        .into());
    }

    let mut mask = vec![false; size.0 as usize * size.1 as usize];
    let mut count = 0;
    for item in rows {
        let geometry = item.get("geometry").ok_or_else(|| {
            Error::new(ErrorKind::InvalidData, "geometry row has no geometry field")
        })?;
        if options.profile.as_ref().is_some_and(|profile| {
            geometry.get("profile").and_then(Value::as_str) != Some(profile.as_str())
        }) {
            continue;
        }
        if let Some(settings) = options.settings.as_ref() {
            let advanced = item
                .get("stroke")
                .and_then(|stroke| stroke.get("rendering"))
                .and_then(|rendering| rendering.get("advanced_settings"))
                .and_then(Value::as_str);
            if advanced != Some(settings.as_str()) {
                continue;
            }
        }

        let bounds = geometry.get("bounds").ok_or_else(|| {
            Error::new(ErrorKind::InvalidData, "geometry row has no bounds field")
        })?;
        if bounds.is_null() {
            continue;
        }
        let coordinate = |name: &str| -> Result<f64> {
            bounds.get(name).and_then(Value::as_f64).ok_or_else(|| {
                Error::new(
                    ErrorKind::InvalidData,
                    format!("stroke bounds have no numeric {name}"),
                )
                .into()
            })
        };
        let (x_min, y_min, x_max, y_max) = (
            coordinate("x_min")?,
            coordinate("y_min")?,
            coordinate("x_max")?,
            coordinate("y_max")?,
        );
        if ![x_min, y_min, x_max, y_max].into_iter().all(f64::is_finite) {
            return Err(Error::new(ErrorKind::InvalidData, "non-finite stroke bounds").into());
        }
        if x_min > x_max || y_min > y_max {
            return Err(Error::new(ErrorKind::InvalidData, "inverted stroke bounds").into());
        }
        let mut x0 = (x_min.floor() as i64).saturating_sub(PADDING);
        let mut y0 = (y_min.floor() as i64).saturating_sub(PADDING);
        let mut x1 = (x_max.ceil() as i64).saturating_add(PADDING);
        let mut y1 = (y_max.ceil() as i64).saturating_add(PADDING);

        if let Some([region_x0, region_y0, region_x1, region_y1]) = options.region {
            x0 = x0.max(region_x0);
            y0 = y0.max(region_y0);
            x1 = x1.min(region_x1);
            y1 = y1.min(region_y1);
            if x0 >= x1 || y0 >= y1 {
                continue;
            }
        }
        if x1 < 0 || y1 < 0 || x0 >= width || y0 >= height {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "stroke bounds outside image; check page and coordinate scale",
            )
            .into());
        }

        let left = x0.max(0) as usize;
        let right = x1.min(width) as usize;
        for y in y0.max(0)..y1.min(height) {
            let row_start = y as usize * size.0 as usize;
            mask[row_start + left..row_start + right].fill(true);
        }
        count += 1;
    }

    if count == 0 {
        return Err(Error::new(ErrorKind::InvalidInput, "no selected stroke regions").into());
    }
    Ok((mask, count))
}

/// Apply the stroke mask and optional chroma filter, replacing excluded pixels
/// with white so the shared comparison metrics only see selected ink.
pub fn masked_ink(
    image: &RgbImage,
    mask: &[bool],
    chroma_threshold: Option<u8>,
) -> Result<RgbImage> {
    Ok(RgbImage {
        width: image.width,
        height: image.height,
        pixels: selected_pixels(image, mask, chroma_threshold)?.collect(),
    })
}

fn selected_pixels<'a>(
    image: &'a RgbImage,
    mask: &'a [bool],
    chroma_threshold: Option<u8>,
) -> Result<impl ExactSizeIterator<Item = [u8; 3]> + 'a> {
    if mask.len() != image.pixels.len() {
        return Err(
            Error::new(ErrorKind::InvalidInput, "mask dimensions differ from image").into(),
        );
    }
    validate_chroma_threshold(chroma_threshold)?;
    Ok(image
        .pixels
        .iter()
        .zip(mask)
        .map(move |(&pixel, &selected)| {
            if selected && chroma_threshold.is_none_or(|threshold| chroma(pixel) > threshold) {
                pixel
            } else {
                [255; 3]
            }
        }))
}

fn chroma([red, green, blue]: [u8; 3]) -> u8 {
    red.max(green).max(blue) - red.min(green).min(blue)
}

fn validate_chroma_threshold(threshold: Option<u8>) -> Result<()> {
    if threshold == Some(255) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "chroma threshold must be in 0..254",
        )
        .into());
    }
    Ok(())
}

/// Measure masked rendered ink and return the Python tool's JSON fields.
pub fn compare(
    rows: &[Value],
    reference: &RgbImage,
    candidate: &RgbImage,
    options: &InkOptions,
) -> Result<Value> {
    if (reference.width, reference.height) != (candidate.width, candidate.height) {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "images must have matching dimensions",
        )
        .into());
    }
    validate_chroma_threshold(options.chroma_threshold)?;
    let (mask, stroke_count) = stroke_regions(rows, (reference.width, reference.height), options)?;
    let reference_pixels = selected_pixels(reference, &mask, options.chroma_threshold)?;
    let candidate_pixels = selected_pixels(candidate, &mask, options.chroma_threshold)?;
    let metrics_options = MetricsOptions::default();
    let mut common = 0usize;
    let mut common_channel_error = 0u64;
    let mut ref_ink = vec![false; mask.len()];
    let mut sdk_ink = vec![false; mask.len()];
    for (index, (reference_pixel, candidate_pixel)) in
        reference_pixels.zip(candidate_pixels).enumerate()
    {
        ref_ink[index] = metrics_options.is_ink(reference_pixel);
        sdk_ink[index] = metrics_options.is_ink(candidate_pixel);
        if ref_ink[index] && sdk_ink[index] {
            common += 1;
            common_channel_error += reference_pixel
                .into_iter()
                .zip(candidate_pixel)
                .map(|(left, right)| u64::from(left.abs_diff(right)))
                .sum::<u64>();
        }
    }
    let (reference_coverage, candidate_coverage) = ink_coverage(
        &ref_ink,
        &sdk_ink,
        (reference.width, reference.height),
        metrics_options.tolerance,
    );
    let union = (reference_coverage.pixels - common) + candidate_coverage.pixels;
    Ok(json!({
        "reference_ink_pixels": reference_coverage.pixels,
        "sdk_ink_pixels": candidate_coverage.pixels,
        "missing_ink_fraction": reference_coverage.unmatched_fraction,
        "extra_ink_fraction": candidate_coverage.unmatched_fraction,
        "stroke_regions": stroke_count,
        "padding": PADDING,
        "tolerance": metrics_options.tolerance,
        "ink_threshold": metrics_options.ink_threshold,
        "profile": options.profile.as_deref(),
        "settings": options.settings.as_deref(),
        "region": options.region,
        "chroma_threshold": options.chroma_threshold,
        "ink_intersection_over_union": if union == 0 { None } else { Some(common as f64 / union as f64) },
        "shared_ink_mean_rgb_error": if common == 0 { None } else { Some(common_channel_error as f64 / (3.0 * common as f64)) },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stroke(profile: &str, settings: &str, x: f64, y: f64) -> Value {
        json!({
            "stroke": {"rendering": {"advanced_settings": settings}},
            "geometry": {"profile": profile, "bounds": {
                "x_min": x, "y_min": y, "x_max": x + 2.0, "y_max": y + 2.0
            }}
        })
    }

    #[test]
    fn comparison_preserves_exact_output_fields_and_empty_ink_values() {
        let rows = [stroke("Marker4", "7;", 1.0, 1.0)];
        let reference = RgbImage::blank(8, 8, [255; 3]);
        let mut candidate = reference.clone();
        candidate.set_pixel(1, 1, [0; 3]);
        let expected = json!({
            "stroke_regions": 1, "padding": 3, "tolerance": 1, "ink_threshold": 32,
            "profile": null, "settings": null, "region": null, "chroma_threshold": null,
            "reference_ink_pixels": 0, "sdk_ink_pixels": 1,
            "missing_ink_fraction": 0.0, "extra_ink_fraction": 1.0,
            "ink_intersection_over_union": 0.0, "shared_ink_mean_rgb_error": null,
        });
        assert_eq!(
            compare(&rows, &reference, &candidate, &InkOptions::default()).unwrap(),
            expected
        );
        let mut empty_expected = expected;
        empty_expected["sdk_ink_pixels"] = 0.into();
        empty_expected["extra_ink_fraction"] = json!(0.0);
        empty_expected["ink_intersection_over_union"] = Value::Null;
        assert_eq!(
            compare(&rows, &reference, &reference, &InkOptions::default()).unwrap(),
            empty_expected
        );
    }

    #[test]
    fn ink_overlap_uses_selected_pixels_and_unscaled_channel_errors() {
        let reference = RgbImage {
            width: 4,
            height: 1,
            pixels: vec![[100, 80, 60], [100, 132, 100], [100, 133, 100], [0, 255, 0]],
        };
        let candidate = RgbImage {
            pixels: vec![[20, 100, 90], [100, 133, 100], [100, 132, 100], [255, 0, 0]],
            ..reference.clone()
        };
        let options = InkOptions {
            region: Some([0, 0, 3, 1]),
            chroma_threshold: Some(32),
            ..Default::default()
        };
        let metrics = compare(
            &[stroke("Marker4", "7;", 0.0, 0.0)],
            &reference,
            &candidate,
            &options,
        )
        .unwrap();
        assert_eq!(metrics["reference_ink_pixels"], 2);
        assert_eq!(metrics["sdk_ink_pixels"], 2);
        assert_eq!(metrics["ink_intersection_over_union"], 1.0 / 3.0);
        assert_eq!(metrics["shared_ink_mean_rgb_error"], 130.0 / 3.0);
    }

    #[test]
    fn json_bounds_preserve_the_padded_mask_at_integer_boundaries() {
        let row: Value = serde_json::from_str(
            r#"{"geometry":{"bounds":{"x_min":90.99999999999999,"y_min":8.0,"x_max":99.0,"y_max":12.0}}}"#,
        )
        .unwrap();
        let options = InkOptions {
            region: Some([0, 8, 107, 9]),
            ..InkOptions::default()
        };
        let (mask, count) = stroke_regions(&[row], (107, 20), &options).unwrap();
        assert_eq!(count, 1);
        assert!(!mask[8 * 107 + 86]);
        assert!(
            mask[8 * 107 + 87],
            "rounding the bound to 91.0 drops this pixel"
        );
        assert!(mask[8 * 107 + 101]);
        assert!(!mask[8 * 107 + 102]);
        assert_eq!(mask.iter().filter(|&&selected| selected).count(), 15);
    }

    #[test]
    fn profile_settings_and_region_select_only_requested_strokes() {
        let rows = [
            stroke("Marker4", "7;", 10.0, 10.0),
            stroke("Marker4", "8;", 30.0, 10.0),
            stroke("FountainPen", "14;", 10.0, 30.0),
            stroke("Marker4", "7;", 10.0, 100.0),
        ];
        let options = InkOptions {
            profile: Some("Marker4".into()),
            settings: Some("7;".into()),
            region: Some([0, 0, 50, 20]),
            chroma_threshold: None,
        };
        let (mask, count) = stroke_regions(&rows, (50, 50), &options).unwrap();
        assert_eq!(count, 1);
        assert!(mask[10 * 50 + 10]);
        assert!(!mask[10 * 50 + 30]);
        assert!(!mask[30 * 50 + 10]);
        assert!(
            stroke_regions(&rows, (50, 50), &InkOptions::default())
                .unwrap_err()
                .to_string()
                .contains("outside image")
        );
        let missing = InkOptions {
            profile: Some("InkPen2".into()),
            ..InkOptions::default()
        };
        assert!(
            stroke_regions(&rows, (50, 50), &missing)
                .unwrap_err()
                .to_string()
                .contains("no selected")
        );
    }

    #[test]
    fn invalid_regions_are_rejected_before_selecting_rows() {
        for region in [[0, 0, 0, 10], [-1, 0, 20, 20], [0, 0, 51, 50]] {
            let options = InkOptions {
                region: Some(region),
                ..InkOptions::default()
            };
            assert!(
                stroke_regions(&[], (50, 50), &options)
                    .unwrap_err()
                    .to_string()
                    .contains("region")
            );
        }
    }

    #[test]
    fn inverted_bounds_are_rejected_before_padding_but_zero_extent_is_allowed() {
        let inverted = [
            (12.0, 10.0, 11.0, 12.0),
            (10.0, 12.0, 12.0, 11.0),
            (100.0, 10.0, -100.0, 12.0),
            (10.0, 100.0, 12.0, -100.0),
        ];
        for (x_min, y_min, x_max, y_max) in inverted {
            let row = json!({
                "geometry": {"profile": "Marker4", "bounds": {
                    "x_min": x_min, "y_min": y_min,
                    "x_max": x_max, "y_max": y_max
                }}
            });
            assert!(
                stroke_regions(&[row], (50, 50), &InkOptions::default())
                    .unwrap_err()
                    .to_string()
                    .contains("inverted")
            );
        }

        let zero_width = json!({
            "geometry": {"profile": "Marker4", "bounds": {
                "x_min": 12.0, "y_min": 10.0,
                "x_max": 12.0, "y_max": 12.0
            }}
        });
        let (mask, count) =
            stroke_regions(&[zero_width], (50, 50), &InkOptions::default()).unwrap();
        assert_eq!(count, 1);
        assert!(mask[10 * 50 + 12]);
    }

    #[test]
    fn chroma_filter_removes_monochrome_and_alpha_is_composited_before_filtering() {
        let image = RgbImage {
            width: 3,
            height: 1,
            pixels: [
                [0, 0, 0],
                crate::image::composite_white([50, 150, 255], 255),
                crate::image::composite_white([50, 150, 255], 0),
            ]
            .into(),
        };
        let mask = [true, true, true];
        let filtered = masked_ink(&image, &mask, Some(35)).unwrap();
        assert_eq!(filtered.pixels, [[255; 3], [50, 150, 255], [255; 3]]);
        let mut excluded = mask;
        excluded[1] = false;
        assert_eq!(
            masked_ink(&image, &excluded, Some(35)).unwrap().pixels,
            [[255; 3]; 3]
        );
        assert!(
            masked_ink(&image, &mask, Some(255))
                .unwrap_err()
                .to_string()
                .contains("chroma")
        );
        assert_eq!(crate::image::composite_white([0, 0, 0], 0), [255; 3]);
    }
}

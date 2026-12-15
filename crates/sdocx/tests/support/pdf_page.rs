use proptest::{prop_assert_eq, test_runner::TestCaseError};

pub fn read_single_page_at_96_dpi(
    bytes: &[u8],
    (width, height): (u32, u32),
) -> Result<lopdf::Document, TestCaseError> {
    let pdf = lopdf::Document::load_mem(bytes)?;
    let pages = pdf.get_pages();
    prop_assert_eq!(pages.len(), 1);
    let bounds = pdf
        .get_dictionary(pages[&1])?
        .get(b"MediaBox")?
        .as_array()?
        .iter()
        .map(lopdf::Object::as_float)
        .collect::<Result<Vec<_>, _>>()?;
    let points_per_pixel_at_96_dpi = 72.0 / 96.0;
    prop_assert_eq!(
        bounds,
        [
            0.0,
            0.0,
            width as f32 * points_per_pixel_at_96_dpi,
            height as f32 * points_per_pixel_at_96_dpi,
        ]
    );
    Ok(pdf)
}

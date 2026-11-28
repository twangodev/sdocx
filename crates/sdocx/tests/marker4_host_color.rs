#![cfg(feature = "render")]

use sdocx::{InkRasterCanvas, InkRasterContext, InkRasterOrigin};
use std::io::Cursor;

#[test]
fn captured_colors_survive_straight_rgba8_encoding() {
    let native = include_bytes!("assets/marker4-independent-colors.rgba");
    let pixels: Vec<[u8; 4]> = native
        .as_chunks::<24>()
        .0
        .iter()
        .flat_map(|record| record[..8].as_chunks::<4>().0.iter().copied())
        .collect();
    let canvas = InkRasterCanvas::from_pixels(
        InkRasterContext {
            width: 2,
            height: u32::try_from(pixels.len() / 2).unwrap(),
            pixels_per_unit: 1,
            origin: InkRasterOrigin::TopLeft,
        },
        pixels.clone(),
    )
    .unwrap();
    let mut reader = png::Decoder::new(Cursor::new(canvas.to_png().unwrap()))
        .read_info()
        .unwrap();
    let mut bytes = vec![0; reader.output_buffer_size().unwrap()];
    let frame = reader.next_frame(&mut bytes).unwrap();
    assert_eq!((frame.width, frame.height), (2, 282));
    assert_eq!(frame.color_type, png::ColorType::Rgba);

    for (straight, premultiplied) in bytes.as_chunks::<4>().0.iter().zip(pixels) {
        assert_eq!(straight[3], premultiplied[3]);
        for channel in 0..3 {
            let restored = (u32::from(straight[channel]) * u32::from(straight[3]) + 127) / 255;
            assert_eq!(restored, u32::from(premultiplied[channel]));
        }
    }
}

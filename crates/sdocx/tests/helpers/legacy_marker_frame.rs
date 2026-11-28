use std::io::Cursor;

pub fn native_rgba(png: &[u8], width: usize, height: usize) -> Vec<u8> {
    let mut reader = png::Decoder::new(Cursor::new(png)).read_info().unwrap();
    let mut crop = vec![0; reader.output_buffer_size().unwrap()];
    let image = reader.next_frame(&mut crop).unwrap();
    assert_eq!(image.color_type, png::ColorType::Rgba);
    assert_eq!(image.bit_depth, png::BitDepth::Eight);
    assert!(image.width as usize <= width && image.height as usize <= height);

    let mut frame = vec![0; width * height * 4];
    for (row, pixels) in crop[..image.buffer_size()]
        .chunks_exact(image.line_size)
        .enumerate()
    {
        let start = row * width * 4;
        frame[start..start + pixels.len()].copy_from_slice(pixels);
    }
    frame
}

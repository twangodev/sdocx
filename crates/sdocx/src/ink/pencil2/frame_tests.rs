use sha2::{Digest, Sha256};
use std::io::Read;

pub(super) fn native_pixels(compressed_gl_frame: &[u8]) -> Vec<[u8; 4]> {
    let mut bytes = Vec::new();
    flate2::read::ZlibDecoder::new(compressed_gl_frame)
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes.len(), 192 * 192 * 4);
    bytes
        .as_chunks::<768>()
        .0
        .iter()
        .rev()
        .flat_map(|row| row.as_chunks::<4>().0.iter().copied())
        .collect()
}

pub(super) fn native_frame_hash(pixels: &[[u8; 4]]) -> String {
    assert_eq!(pixels.len(), 192 * 192);
    let mut hash = Sha256::new();
    for row in pixels.as_chunks::<192>().0.iter().rev() {
        hash.update(row.as_flattened());
    }
    format!("{:x}", hash.finalize())
}

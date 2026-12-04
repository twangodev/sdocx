use base64::Engine;
use flate2::read::ZlibDecoder;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::io::Read;

pub(super) fn top_down_pixels(frame: &Value, [width, height]: [usize; 2]) -> Vec<[u8; 4]> {
    let compressed = base64::engine::general_purpose::STANDARD
        .decode(frame["rgba_zlib_base64"].as_str().unwrap())
        .unwrap();
    let frame_bytes = width * height * 4;
    let mut bytes = Vec::new();
    ZlibDecoder::new(compressed.as_slice())
        .take(frame_bytes as u64 + 1)
        .read_to_end(&mut bytes)
        .unwrap();
    assert_eq!(bytes.len(), frame_bytes);
    assert_eq!(
        format!("{:x}", Sha256::digest(&bytes)),
        frame["sha256"].as_str().unwrap()
    );
    bytes
        .as_chunks::<4>()
        .0
        .chunks_exact(width)
        .rev()
        .flatten()
        .copied()
        .collect()
}

//! Files that claim to be larger than any that decodes.

/// A PNG of one bit per pixel whose header says it has `width` x `height` pixels, without any of them.
pub fn claiming(width: u32, height: u32) -> Vec<u8> {
    claiming_depth(width, height, [1, 0])
}

/// [`claiming`] with the bits per channel and the color type `depth`.
pub fn claiming_depth(width: u32, height: u32, depth: [u8; 2]) -> Vec<u8> {
    let mut file = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut header = b"IHDR".to_vec();
    header.extend(width.to_be_bytes());
    header.extend(height.to_be_bytes());
    header.extend(depth);
    header.extend([0, 0, 0]);
    for (chunk, length) in [(&header[..], 13_u32), (b"IDAT", 0)] {
        file.extend(length.to_be_bytes());
        file.extend(chunk);
        file.extend(crc(chunk).to_be_bytes());
    }
    file
}

fn crc(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte), |crc, _| {
            (crc >> 1) ^ if crc & 1 == 1 { 0xedb8_8320 } else { 0 }
        })
    })
}

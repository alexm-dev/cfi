//! Kitty graphics protocol encoder

use std::io::{self, Write};
use std::sync::atomic::{AtomicU32, Ordering};

use crate::base64;
use crate::encode::{EscapePayload, ImageId};
use crate::image::PixelFormat;

const KITTY_RAW_CHUNK_BYTES: usize = 3072;
const KITTY_CHUNK_HEADER_OVERHEAD: usize = 64;
const KITTY_FORMAT_RGB: u8 = 24;
const KITTY_FORMAT_RGBA: u8 = 32;
const KITTY_QUIET_ALL: u8 = 2;
const KITTY_DELETE_PREFIX: &[u8] = b"\x1b_Ga=d,d=I,i=";
const KITTY_APC_END: &[u8] = b"\x1b\\";
const KITTY_MORE_YES: u8 = 1;
const KITTY_MORE_NO: u8 = 0;
const KITTY_CURSOR_STATIC: &str = ",C=1";

static NEXT_IMAGE_ID: AtomicU32 = AtomicU32::new(1);

fn next_image_id() -> ImageId {
    loop {
        let id = NEXT_IMAGE_ID.fetch_add(1, Ordering::Relaxed);
        if id != 0 {
            return ImageId::new(id);
        }
    }
}

/// Encodes an RGB or RGBA pixel buffer as a chunked Kitty graphics escape payload.
pub(crate) fn encode(
    pixels: &[u8],
    pixel_format: PixelFormat,
    width: u32,
    height: u32,
    cols: u16,
    rows: u16,
    quiet_cursor: bool,
) -> EscapePayload {
    let id = next_image_id();
    let format_code = match pixel_format {
        PixelFormat::Rgb => KITTY_FORMAT_RGB,
        PixelFormat::Rgba => KITTY_FORMAT_RGBA,
    };
    let total_chunks = pixels.len().div_ceil(KITTY_RAW_CHUNK_BYTES).max(1);
    let capacity = base64::encoded_len(pixels.len()) + total_chunks * KITTY_CHUNK_HEADER_OVERHEAD;
    let mut out = Vec::with_capacity(capacity);

    for (idx, chunk) in pixels.chunks(KITTY_RAW_CHUNK_BYTES).enumerate() {
        let more = if idx + 1 < total_chunks {
            KITTY_MORE_YES
        } else {
            KITTY_MORE_NO
        };

        if idx == 0 {
            let cursor_param = if quiet_cursor {
                KITTY_CURSOR_STATIC
            } else {
                ""
            };
            let _ = write!(
                out,
                "\x1b_Ga=T,f={format_code},s={width},v={height},c={cols},r={rows},i={},q={KITTY_QUIET_ALL}{cursor_param},m={more};",
                id.get(),
            );
        } else {
            let _ = write!(out, "\x1b_Gm={more};");
        }

        base64::encode_into(chunk, &mut out);
        out.extend_from_slice(KITTY_APC_END);
    }

    EscapePayload::new(cols, rows, Some(id), out)
}

/// Writes the Kitty graphics escape sequence that deletes `id`.
pub(crate) fn clear(id: ImageId, out: &mut impl Write) -> io::Result<()> {
    out.write_all(KITTY_DELETE_PREFIX)?;
    write!(out, "{}", id.get())?;
    out.write_all(KITTY_APC_END)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_single_chunk_with_id_and_quiet_flags() {
        let rgba = [255u8, 0, 0, 255];
        let payload = encode(&rgba, PixelFormat::Rgba, 1, 1, 1, 1, true);

        let id = payload.id().expect("kitty payload should have an id");
        let text = std::str::from_utf8(payload.as_bytes()).unwrap();

        assert!(text.starts_with(&format!(
            "\x1b_Ga=T,f=32,s=1,v=1,c=1,r=1,i={},q=2,C=1,m=0;",
            id.get()
        )));
        assert!(text.ends_with("/wAA/w==\x1b\\"));
    }

    #[test]
    fn splits_large_payload_into_multiple_chunks() {
        let rgb = vec![0xABu8; KITTY_RAW_CHUNK_BYTES * 2 + 12];
        let payload = encode(&rgb, PixelFormat::Rgb, 32, 48, 10, 10, false);
        let text = std::str::from_utf8(payload.as_bytes()).unwrap();

        let chunks: Vec<&str> = text.split("\x1b\\").filter(|s| !s.is_empty()).collect();
        assert_eq!(chunks.len(), 3);
        assert!(chunks[0].contains(",f=24,"));
        assert!(chunks[0].contains(",m=1;"));
        assert!(!chunks[0].contains(",C=1"));
        assert!(chunks[1].starts_with("\x1b_Gm=1;"));
        assert!(chunks[2].starts_with("\x1b_Gm=0;"));
    }
}

//! Kitty graphics protocol encoder

use std::borrow::Cow;
use std::io::{self, Write};
use std::process;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::base64;
use crate::encode::{EncodedImage, ImageId};
use crate::image::PixelFormat;

const KITTY_RAW_CHUNK_BYTES: usize = 3072;
const KITTY_CHUNK_HEADER_OVERHEAD: usize = 72;
const KITTY_ZLIB_PARAM: &str = ",o=z";

#[cfg(feature = "kitty-zlib")]
const KITTY_COMPRESS_THRESHOLD: usize = 4096;
#[cfg(feature = "kitty-zlib")]
const ZLIB_CAPACITY_DIVISOR: usize = 2;

const KITTY_FORMAT_RGB: u8 = 24;
const KITTY_FORMAT_RGBA: u8 = 32;
const KITTY_QUIET_ALL: u8 = 2;
const KITTY_APC_END: &[u8] = b"\x1b\\";
const KITTY_MORE_YES: u8 = 1;
const KITTY_MORE_NO: u8 = 0;
const KITTY_CONT_MORE: &[u8] = b"\x1b_Gm=1;";
const KITTY_CONT_LAST: &[u8] = b"\x1b_Gm=0;";
const KITTY_CURSOR_STATIC: &str = ",C=1";
const KITTY_DELETE_PLACEMENT: &[u8] = b"\x1b_Ga=d,d=i,q=2,i=";
const KITTY_DELETE_DATA: &[u8] = b"\x1b_Ga=d,d=I,q=2,i=";
const KITTY_AUTO_ID_MASK: u32 = i32::MAX as u32;
const KITTY_FIRST_AUTO_ID: u32 = 1;
const NANOS_HIGH_SHIFT: u32 = 32;
const SEED_SHIFT_A: u32 = 16;
const SEED_SHIFT_B: u32 = 13;
const SEED_MIX_MUL_A: u32 = 0x85EB_CA6B;
const SEED_MIX_MUL_B: u32 = 0xC2B2_AE35;

static NEXT_IMAGE_ID: OnceLock<AtomicU32> = OnceLock::new();

// Seed per-process auto IDs from PID and time so consecutive CLI runs do not collide in scrollback.
fn seed_image_id() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let mut h = process::id() ^ (nanos as u32) ^ ((nanos >> NANOS_HIGH_SHIFT) as u32);
    h ^= h >> SEED_SHIFT_A;
    h = h.wrapping_mul(SEED_MIX_MUL_A);
    h ^= h >> SEED_SHIFT_B;
    h = h.wrapping_mul(SEED_MIX_MUL_B);
    h ^= h >> SEED_SHIFT_A;
    let id = h & KITTY_AUTO_ID_MASK;
    if id == 0 { KITTY_FIRST_AUTO_ID } else { id }
}

fn next_image_id() -> ImageId {
    let counter = NEXT_IMAGE_ID.get_or_init(|| AtomicU32::new(seed_image_id()));
    loop {
        let id = counter.fetch_add(1, Ordering::Relaxed) & KITTY_AUTO_ID_MASK;
        if id != 0 {
            return ImageId::new(id);
        }
    }
}

/// Geometry and encoding parameters for Kitty graphics output.
#[derive(Debug, Clone, Copy)]
pub(crate) struct KittyParams {
    pub(crate) pixel_format: PixelFormat,
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) cols: u16,
    pub(crate) rows: u16,
    pub(crate) emit_cell_size: bool,
    pub(crate) quiet_cursor: bool,
    pub(crate) explicit_id: Option<u32>,
    pub(crate) compress: bool,
}

/// Encodes an RGB or RGBA pixel buffer as a chunked Kitty graphics escape payload.
pub(crate) fn encode(pixels: &[u8], params: KittyParams) -> EncodedImage {
    let id = params
        .explicit_id
        .filter(|&n| n != 0)
        .map_or_else(next_image_id, ImageId::new);
    let format_code = match params.pixel_format {
        PixelFormat::Rgb => KITTY_FORMAT_RGB,
        PixelFormat::Rgba => KITTY_FORMAT_RGBA,
    };
    let (data, compressed) = if params.compress {
        maybe_compress(pixels)
    } else {
        (Cow::Borrowed(pixels), false)
    };
    let total_chunks = data.len().div_ceil(KITTY_RAW_CHUNK_BYTES).max(1);
    let capacity = base64::encoded_len(data.len()) + total_chunks * KITTY_CHUNK_HEADER_OVERHEAD;
    let mut out = Vec::with_capacity(capacity);

    for (idx, chunk) in data.chunks(KITTY_RAW_CHUNK_BYTES).enumerate() {
        let has_more = idx + 1 < total_chunks;

        if idx == 0 {
            let more = if has_more {
                KITTY_MORE_YES
            } else {
                KITTY_MORE_NO
            };
            let cursor_param = if params.quiet_cursor {
                KITTY_CURSOR_STATIC
            } else {
                ""
            };
            let comp_param = if compressed { KITTY_ZLIB_PARAM } else { "" };
            let _ = write!(
                out,
                "\x1b_Ga=T,f={format_code},s={},v={}",
                params.width, params.height,
            );
            if params.emit_cell_size {
                let _ = write!(out, ",c={},r={}", params.cols, params.rows);
            }
            let _ = write!(
                out,
                ",i={},q={KITTY_QUIET_ALL}{cursor_param}{comp_param},m={more};",
                id.get(),
            );
        } else {
            out.extend_from_slice(if has_more {
                KITTY_CONT_MORE
            } else {
                KITTY_CONT_LAST
            });
        }

        base64::encode_into(chunk, &mut out);
        out.extend_from_slice(KITTY_APC_END);
    }

    EncodedImage::new(params.cols, params.rows, Some(id), out)
}

#[cfg(feature = "kitty-zlib")]
fn maybe_compress(pixels: &[u8]) -> (Cow<'_, [u8]>, bool) {
    if pixels.len() < KITTY_COMPRESS_THRESHOLD {
        return (Cow::Borrowed(pixels), false);
    }

    let mut encoder = flate2::write::ZlibEncoder::new(
        Vec::with_capacity(pixels.len() / ZLIB_CAPACITY_DIVISOR),
        flate2::Compression::fast(),
    );

    if encoder.write_all(pixels).is_ok()
        && let Ok(compressed) = encoder.finish()
        && compressed.len() < pixels.len()
    {
        return (Cow::Owned(compressed), true);
    }

    (Cow::Borrowed(pixels), false)
}

#[cfg(not(feature = "kitty-zlib"))]
fn maybe_compress(pixels: &[u8]) -> (Cow<'_, [u8]>, bool) {
    (Cow::Borrowed(pixels), false)
}

/// Writes the Kitty graphics escape sequence that deletes `id`.
pub(crate) fn clear(id: ImageId, out: &mut impl Write) -> io::Result<()> {
    let raw = id.get();
    out.write_all(KITTY_DELETE_PLACEMENT)?;
    write!(out, "{raw}")?;
    out.write_all(KITTY_APC_END)?;
    out.write_all(KITTY_DELETE_DATA)?;
    write!(out, "{raw}")?;
    out.write_all(KITTY_APC_END)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_single_chunk_with_id_and_quiet_flags() {
        let rgba = [255u8, 0, 0, 255];
        let payload = encode(
            &rgba,
            KittyParams {
                pixel_format: PixelFormat::Rgba,
                width: 1,
                height: 1,
                cols: 1,
                rows: 1,
                emit_cell_size: true,
                quiet_cursor: true,
                explicit_id: None,
                compress: true,
            },
        );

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
        // Pseudo-random incompressible bytes ensure chunk splitting runs even with kitty-zlib enabled.
        let mut state: u32 = 0x1234_5678;
        let rgb: Vec<u8> = (0..(KITTY_RAW_CHUNK_BYTES * 2 + 12))
            .map(|_| {
                state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (state >> 24) as u8
            })
            .collect();
        let payload = encode(
            &rgb,
            KittyParams {
                pixel_format: PixelFormat::Rgb,
                width: 32,
                height: 48,
                cols: 10,
                rows: 10,
                emit_cell_size: true,
                quiet_cursor: false,
                explicit_id: None,
                compress: true,
            },
        );
        let text = std::str::from_utf8(payload.as_bytes()).unwrap();

        let chunks: Vec<&str> = text.split("\x1b\\").filter(|s| !s.is_empty()).collect();
        assert_eq!(chunks.len(), 3);
        assert!(chunks[0].contains(",f=24,"));
        assert!(chunks[0].contains(",m=1;"));
        assert!(!chunks[0].contains(",C=1"));
        assert!(chunks[1].starts_with("\x1b_Gm=1;"));
        assert!(chunks[2].starts_with("\x1b_Gm=0;"));
    }

    #[cfg(feature = "kitty-zlib")]
    #[test]
    fn compresses_large_repetitive_payload_with_zlib() {
        let rgb = vec![0x42u8; KITTY_RAW_CHUNK_BYTES * 4];
        let payload = encode(
            &rgb,
            KittyParams {
                pixel_format: PixelFormat::Rgb,
                width: 64,
                height: 64,
                cols: 8,
                rows: 4,
                emit_cell_size: true,
                quiet_cursor: false,
                explicit_id: None,
                compress: true,
            },
        );
        let text = std::str::from_utf8(payload.as_bytes()).unwrap();

        assert!(text.contains(",f=24,"));
        assert!(text.contains(",o=z,"));
        assert!(payload.as_bytes().len() < rgb.len());
    }

    #[test]
    fn honors_explicit_id_and_disabled_compression() {
        let rgb = vec![0x42u8; KITTY_RAW_CHUNK_BYTES * 2];
        let payload = encode(
            &rgb,
            KittyParams {
                pixel_format: PixelFormat::Rgb,
                width: 64,
                height: 32,
                cols: 8,
                rows: 4,
                emit_cell_size: true,
                quiet_cursor: true,
                explicit_id: Some(7),
                compress: false,
            },
        );
        let text = std::str::from_utf8(payload.as_bytes()).unwrap();

        assert_eq!(payload.id(), Some(ImageId::new(7)));
        assert!(text.contains(",i=7,"));
        assert!(!text.contains(",o=z,"));
    }

    #[test]
    fn omits_cell_size_for_native_pixel_rendering() {
        let rgb = [10u8, 20, 30];
        let payload = encode(
            &rgb,
            KittyParams {
                pixel_format: PixelFormat::Rgb,
                width: 1,
                height: 1,
                cols: 1,
                rows: 1,
                emit_cell_size: false,
                quiet_cursor: true,
                explicit_id: Some(3),
                compress: false,
            },
        );
        let text = std::str::from_utf8(payload.as_bytes()).unwrap();

        assert_eq!((payload.cols(), payload.rows()), (1, 1));
        assert!(text.starts_with("\x1b_Ga=T,f=24,s=1,v=1,i=3,q=2,C=1,m=0;"));
        assert!(!text.contains(",c="));
        assert!(!text.contains(",r="));
    }

    #[test]
    fn auto_ids_are_nonzero_distinct_and_within_signed_range() {
        let first = next_image_id().get();
        let second = next_image_id().get();
        assert_ne!(first, 0);
        assert_ne!(second, 0);
        assert_ne!(first, second);
        assert!(first <= KITTY_AUTO_ID_MASK);
        assert!(second <= KITTY_AUTO_ID_MASK);
    }
}

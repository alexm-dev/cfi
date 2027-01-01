//! iTerm2 image protocol encoder.

use std::io::Write;

use crate::base64;
use crate::encode::EncodedImage;
use crate::error::Result;
use crate::image::PixelFormat;
use crate::options::FitMode;

const ITERM2_INLINE: u8 = 1;
const ITERM2_KEEP_ASPECT: u8 = 1;
const ITERM2_STRETCH: u8 = 0;
const ITERM2_HEADER_OVERHEAD: usize = 96;
const ITERM2_OSC_END: u8 = 0x07;
#[cfg(feature = "png")]
const PNG_CAPACITY_DIVISOR: usize = 2;

pub(crate) fn encode(
    pixels: &[u8],
    pixel_format: PixelFormat,
    width: u32,
    height: u32,
    cols: u16,
    rows: u16,
    fit: FitMode,
) -> Result<EncodedImage> {
    let png = encode_png(pixels, pixel_format, width, height)?;
    let aspect = match fit {
        FitMode::Contain => ITERM2_KEEP_ASPECT,
        FitMode::Exact => ITERM2_STRETCH,
    };

    let capacity = base64::encoded_len(png.len()) + ITERM2_HEADER_OVERHEAD;
    let mut out = Vec::with_capacity(capacity);

    let _ = write!(
        out,
        "\x1b]1337;File=inline={ITERM2_INLINE};size={};width={cols};height={rows};preserveAspectRatio={aspect}:",
        png.len(),
    );

    base64::encode_into(&png, &mut out);
    out.push(ITERM2_OSC_END);

    Ok(EncodedImage::new(cols, rows, None, out))
}

#[cfg(feature = "png")]
fn encode_png(
    pixels: &[u8],
    pixel_format: PixelFormat,
    width: u32,
    height: u32,
) -> Result<Vec<u8>> {
    use image::codecs::png::{CompressionType, FilterType, PngEncoder};
    use image::{ExtendedColorType, ImageEncoder};

    let color = match pixel_format {
        PixelFormat::Rgb => ExtendedColorType::Rgb8,
        PixelFormat::Rgba => ExtendedColorType::Rgba8,
    };

    let mut buf = Vec::with_capacity(pixels.len() / PNG_CAPACITY_DIVISOR);
    let encoder = PngEncoder::new_with_quality(&mut buf, CompressionType::Fast, FilterType::Sub);
    encoder.write_image(pixels, width, height, color)?;

    Ok(buf)
}

#[cfg(not(feature = "png"))]
fn encode_png(
    _pixels: &[u8],
    _pixel_format: PixelFormat,
    _width: u32,
    _height: u32,
) -> Result<Vec<u8>> {
    Err(crate::error::Error::UnsupportedFormat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "png")]
    #[test]
    fn encodes_osc_1337_payload_with_aspect_flags() {
        let rgb = [255u8, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
        let contain = encode(&rgb, PixelFormat::Rgb, 2, 2, 4, 2, FitMode::Contain).unwrap();
        let text = std::str::from_utf8(contain.as_bytes()).unwrap();

        assert!(contain.id().is_none());
        assert_eq!((contain.cols(), contain.rows()), (4, 2));
        assert!(text.starts_with("\x1b]1337;File=inline=1;size="));
        assert!(text.contains(";width=4;height=2;preserveAspectRatio=1:"));
        assert!(text.ends_with('\x07'));

        let exact = encode(&rgb, PixelFormat::Rgb, 2, 2, 4, 2, FitMode::Exact).unwrap();
        let exact_text = std::str::from_utf8(exact.as_bytes()).unwrap();
        assert!(exact_text.contains(";preserveAspectRatio=0:"));
    }

    #[cfg(not(feature = "png"))]
    #[test]
    fn returns_unsupported_format_without_png_feature() {
        let rgb = [255u8, 0, 0];
        let err = encode(&rgb, PixelFormat::Rgb, 1, 1, 1, 1, FitMode::Contain).unwrap_err();
        assert!(matches!(err, crate::error::Error::UnsupportedFormat));
    }
}

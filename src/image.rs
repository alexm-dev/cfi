//! Decoded image buffer, aspect-ratio fitting, and protocol encoding.

use std::borrow::Cow;
use std::fs;
use std::io::Write;
use std::path::Path;

use image::imageops::FilterType;
use image::{ImageBuffer, Rgb, Rgba};

use crate::encode::{EncodedImage, ImageId};
use crate::error::{Error, Result};
use crate::format::Format;
use crate::options::{Filter, FitMode, Options};
use crate::protocol::{self, halfblock::PIXELS_PER_CELL_ROW};
use crate::resize;
use crate::terminal::{MIN_DIMENSION, Protocol, Terminal};

pub(crate) const RGBA_CHANNELS: usize = 4;
pub(crate) const RGB_CHANNELS: usize = 3;

const MIN_PIXEL_DIM: u32 = 1;
const NO_UPSCALE_LIMIT: f64 = 1.0;

struct TargetSize {
    px_w: u32,
    px_h: u32,
    cols: u16,
    rows: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PixelFormat {
    Rgb,
    Rgba,
}

impl PixelFormat {
    pub(crate) const fn channels(self) -> usize {
        match self {
            Self::Rgb => RGB_CHANNELS,
            Self::Rgba => RGBA_CHANNELS,
        }
    }
}

/// Decoded 8-bit RGB or RGBA image ready to be encoded for a terminal.
#[derive(Debug, Clone)]
pub struct Image {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    pixel_format: PixelFormat,
    format: Option<Format>,
}

impl Image {
    /// Opens and decodes an image file from disk.
    ///
    /// # Errors
    /// Returns [`Error::Io`] if reading fails, [`Error::UnsupportedFormat`] if the format
    /// is disabled or unrecognized, or [`Error::Decode`] if the image data is invalid.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let bytes = fs::read(path)?;
        Self::from_bytes(&bytes)
    }

    /// Decodes an image from an in-memory byte slice.
    ///
    /// # Errors
    /// Returns [`Error::UnsupportedFormat`] if the format is disabled or unrecognized,
    /// [`Error::Decode`] if decoding fails, or [`Error::InvalidDimensions`] if empty.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> {
        let format = Format::from_bytes(bytes);
        if let Some(fmt) = format
            && !fmt.is_supported()
        {
            return Err(Error::UnsupportedFormat);
        }

        let decoded = image::load_from_memory(bytes)?;
        let (width, height, pixels, pixel_format) = if decoded.color().has_alpha() {
            let rgba = decoded.into_rgba8();
            let (w, h) = rgba.dimensions();
            (w, h, rgba.into_raw(), PixelFormat::Rgba)
        } else {
            let rgb = decoded.into_rgb8();
            let (w, h) = rgb.dimensions();
            (w, h, rgb.into_raw(), PixelFormat::Rgb)
        };

        if width == 0 || height == 0 {
            return Err(Error::InvalidDimensions { width, height });
        }

        Ok(Self {
            width,
            height,
            pixels,
            pixel_format,
            format,
        })
    }

    /// Creates an image from raw 8-bit RGB pixels in row-major order.
    ///
    /// # Errors
    /// Returns [`Error::InvalidDimensions`] if `width` or `height` is zero, or
    /// [`Error::InvalidBufferLen`] if `rgb.len() != width * height * 3`.
    pub fn from_rgb(width: u32, height: u32, rgb: Vec<u8>) -> Result<Self> {
        Self::from_raw(width, height, rgb, PixelFormat::Rgb)
    }

    /// Creates an image from raw 8-bit RGBA pixels in row-major order.
    ///
    /// # Errors
    /// Returns [`Error::InvalidDimensions`] if `width` or `height` is zero, or
    /// [`Error::InvalidBufferLen`] if `rgba.len() != width * height * 4`.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        Self::from_raw(width, height, rgba, PixelFormat::Rgba)
    }

    fn from_raw(
        width: u32,
        height: u32,
        pixels: Vec<u8>,
        pixel_format: PixelFormat,
    ) -> Result<Self> {
        if width == 0 || height == 0 {
            return Err(Error::InvalidDimensions { width, height });
        }

        let expected = usize::try_from(width)
            .ok()
            .and_then(|w| usize::try_from(height).ok()?.checked_mul(w))
            .and_then(|px| px.checked_mul(pixel_format.channels()))
            .ok_or(Error::InvalidDimensions { width, height })?;

        if pixels.len() != expected {
            return Err(Error::InvalidBufferLen {
                expected,
                actual: pixels.len(),
            });
        }

        Ok(Self {
            width,
            height,
            pixels,
            pixel_format,
            format: None,
        })
    }

    pub const fn width(&self) -> u32 {
        self.width
    }

    pub const fn height(&self) -> u32 {
        self.height
    }

    pub const fn format(&self) -> Option<Format> {
        self.format
    }

    /// Returns `true` if the stored pixel buffer includes an alpha channel.
    pub const fn has_alpha(&self) -> bool {
        matches!(self.pixel_format, PixelFormat::Rgba)
    }

    /// Returns the raw 8-bit RGB or RGBA pixels in row-major order.
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// Resizes and encodes the image for `term` according to `opts`.
    ///
    /// # Errors
    /// Returns [`Error::InvalidDimensions`] if the target cell area is empty.
    pub fn encode(&self, term: &Terminal, opts: &Options) -> Result<EncodedImage> {
        let (max_cols, max_rows) = resolve_bounds(term, opts)?;
        let target = compute_target(
            self.width,
            self.height,
            max_cols,
            max_rows,
            term.cell_px(),
            term.protocol(),
            opts.fit(),
        );

        let pixels = self.resized_pixels(target.px_w, target.px_h, opts.filter());

        match term.protocol() {
            Protocol::Kitty => {
                let quiet_cursor = opts.area().is_some();
                let payload = protocol::kitty::encode(
                    &pixels,
                    self.pixel_format,
                    target.px_w,
                    target.px_h,
                    target.cols,
                    target.rows,
                    quiet_cursor,
                );
                Ok(EncodedImage::Escape(payload))
            }
            Protocol::Halfblock => {
                let grid = protocol::halfblock::encode(
                    &pixels,
                    self.pixel_format,
                    target.px_w,
                    target.px_h,
                    opts.bg(),
                    term.color_depth(),
                );
                Ok(EncodedImage::Cells(grid))
            }
        }
    }

    /// Encodes and writes the image to `out`, returning its [`ImageId`] if applicable.
    ///
    /// # Errors
    /// Returns [`Error::InvalidDimensions`] if the target area is empty or [`Error::Io`] on write failure.
    pub fn draw(
        &self,
        term: &Terminal,
        opts: &Options,
        out: &mut impl Write,
    ) -> Result<Option<ImageId>> {
        let encoded = self.encode(term, opts)?;
        match opts.area() {
            Some(rect) => encoded.write_at(rect.x, rect.y, out)?,
            None => encoded.write_to(out)?,
        }
        Ok(encoded.id())
    }

    fn resized_pixels(&self, target_w: u32, target_h: u32, filter: Filter) -> Cow<'_, [u8]> {
        if target_w == self.width && target_h == self.height {
            return Cow::Borrowed(&self.pixels);
        }

        let resized = match (filter, self.pixel_format) {
            (Filter::Fast, PixelFormat::Rgb) => resize::resize::<RGB_CHANNELS>(
                &self.pixels,
                self.width,
                self.height,
                target_w,
                target_h,
            ),
            (Filter::Fast, PixelFormat::Rgba) => resize::resize::<RGBA_CHANNELS>(
                &self.pixels,
                self.width,
                self.height,
                target_w,
                target_h,
            ),
            (Filter::Quality, PixelFormat::Rgb) => {
                let src =
                    ImageBuffer::<Rgb<u8>, &[u8]>::from_raw(self.width, self.height, &self.pixels)
                        .expect("valid RGB buffer length");
                image::imageops::resize(&src, target_w, target_h, FilterType::Lanczos3).into_raw()
            }
            (Filter::Quality, PixelFormat::Rgba) => {
                let src =
                    ImageBuffer::<Rgba<u8>, &[u8]>::from_raw(self.width, self.height, &self.pixels)
                        .expect("valid RGBA buffer length");
                image::imageops::resize(&src, target_w, target_h, FilterType::Lanczos3).into_raw()
            }
        };

        Cow::Owned(resized)
    }
}

fn resolve_bounds(term: &Terminal, opts: &Options) -> Result<(u16, u16)> {
    let (cols, rows) = if let Some(rect) = opts.area() {
        (rect.cols, rect.rows)
    } else if let Some((cols, rows)) = opts.max_cells() {
        (cols, rows)
    } else {
        term.size_cells()
    };

    if cols == 0 || rows == 0 {
        return Err(Error::InvalidDimensions {
            width: u32::from(cols),
            height: u32::from(rows),
        });
    }

    Ok((cols, rows))
}

fn compute_target(
    img_w: u32,
    img_h: u32,
    max_cols: u16,
    max_rows: u16,
    cell_px: (u16, u16),
    protocol: Protocol,
    fit: FitMode,
) -> TargetSize {
    let cell_w = u32::from(cell_px.0.max(MIN_DIMENSION));
    let cell_h = u32::from(cell_px.1.max(MIN_DIMENSION));
    let box_px_w = u32::from(max_cols) * cell_w;
    let box_px_h = u32::from(max_rows) * cell_h;
    let px_per_row = PIXELS_PER_CELL_ROW as u32;

    match (protocol, fit) {
        (Protocol::Kitty, FitMode::Exact) => TargetSize {
            px_w: box_px_w,
            px_h: box_px_h,
            cols: max_cols,
            rows: max_rows,
        },
        (Protocol::Kitty, FitMode::Contain) => {
            let scale = (f64::from(box_px_w) / f64::from(img_w))
                .min(f64::from(box_px_h) / f64::from(img_h))
                .min(NO_UPSCALE_LIMIT);
            let px_w = (f64::from(img_w) * scale)
                .round()
                .max(f64::from(MIN_PIXEL_DIM)) as u32;
            let px_h = (f64::from(img_h) * scale)
                .round()
                .max(f64::from(MIN_PIXEL_DIM)) as u32;
            let cols = px_w.div_ceil(cell_w).min(u32::from(max_cols)) as u16;
            let rows = px_h.div_ceil(cell_h).min(u32::from(max_rows)) as u16;
            TargetSize {
                px_w,
                px_h,
                cols: cols.max(MIN_DIMENSION),
                rows: rows.max(MIN_DIMENSION),
            }
        }
        (Protocol::Halfblock, FitMode::Exact) => TargetSize {
            px_w: u32::from(max_cols),
            px_h: u32::from(max_rows) * px_per_row,
            cols: max_cols,
            rows: max_rows,
        },
        (Protocol::Halfblock, FitMode::Contain) => {
            let max_hb_w = u32::from(max_cols);
            let max_hb_h = u32::from(max_rows) * px_per_row;
            let phys_scale = (f64::from(box_px_w) / f64::from(img_w))
                .min(f64::from(box_px_h) / f64::from(img_h));

            let mut hb_w = (f64::from(img_w) * phys_scale / f64::from(cell_w))
                .round()
                .clamp(f64::from(MIN_PIXEL_DIM), f64::from(max_hb_w))
                as u32;
            let mut hb_h = (f64::from(img_h) * phys_scale * f64::from(px_per_row)
                / f64::from(cell_h))
            .round()
            .clamp(f64::from(MIN_PIXEL_DIM), f64::from(max_hb_h)) as u32;

            // Avoid upscaling tiny images beyond their native pixel dimensions.
            if hb_w > img_w || hb_h > img_h {
                let down =
                    (f64::from(img_w) / f64::from(hb_w)).min(f64::from(img_h) / f64::from(hb_h));
                hb_w = (f64::from(hb_w) * down)
                    .round()
                    .max(f64::from(MIN_PIXEL_DIM)) as u32;
                hb_h = (f64::from(hb_h) * down)
                    .round()
                    .max(f64::from(MIN_PIXEL_DIM)) as u32;
            }

            let cols = hb_w as u16;
            let rows = hb_h.div_ceil(px_per_row) as u16;
            TargetSize {
                px_w: hb_w,
                px_h: hb_h,
                cols: cols.max(MIN_DIMENSION),
                rows: rows.max(MIN_DIMENSION),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::options::Rect;

    #[test]
    fn validates_from_rgba_inputs() {
        assert!(matches!(
            Image::from_rgba(0, 10, vec![]),
            Err(Error::InvalidDimensions {
                width: 0,
                height: 10
            })
        ));
        assert!(matches!(
            Image::from_rgba(2, 2, vec![0; 12]),
            Err(Error::InvalidBufferLen {
                expected: 16,
                actual: 12
            })
        ));

        let img = Image::from_rgba(2, 2, vec![255; 16]).unwrap();
        assert_eq!(img.width(), 2);
        assert_eq!(img.height(), 2);
        assert_eq!(img.format(), None);
    }

    #[test]
    fn fits_aspect_ratio_without_upscaling() {
        let kitty_landscape = compute_target(
            1200,
            600,
            80,
            24,
            (8, 16),
            Protocol::Kitty,
            FitMode::Contain,
        );
        assert_eq!((kitty_landscape.px_w, kitty_landscape.px_h), (640, 320));
        assert_eq!((kitty_landscape.cols, kitty_landscape.rows), (80, 20));

        let kitty_icon = compute_target(64, 64, 80, 24, (8, 16), Protocol::Kitty, FitMode::Contain);
        assert_eq!((kitty_icon.px_w, kitty_icon.px_h), (64, 64));
        assert_eq!((kitty_icon.cols, kitty_icon.rows), (8, 4));

        let hb_portrait = compute_target(
            500,
            1000,
            80,
            24,
            (8, 16),
            Protocol::Halfblock,
            FitMode::Contain,
        );
        assert_eq!((hb_portrait.px_w, hb_portrait.px_h), (24, 48));
        assert_eq!((hb_portrait.cols, hb_portrait.rows), (24, 24));
    }

    #[test]
    fn encodes_both_protocols_and_rejects_empty_rect() {
        let img = Image::from_rgba(4, 4, vec![200; 4 * 4 * 4]).unwrap();

        let empty_opts = Options::new().with_area(Rect::new(0, 0, 0, 10));
        let term_hb = Terminal::from_env()
            .with_protocol(Protocol::Halfblock)
            .with_cell_px(8, 16);
        assert!(matches!(
            img.encode(&term_hb, &empty_opts),
            Err(Error::InvalidDimensions { .. })
        ));

        let opts = Options::new().with_area(Rect::new(2, 3, 20, 10));
        let encoded_hb = img.encode(&term_hb, &opts).unwrap();
        assert!(matches!(encoded_hb, EncodedImage::Cells(_)));
        assert_eq!((encoded_hb.cols(), encoded_hb.rows()), (4, 2));

        let term_kitty = term_hb.with_protocol(Protocol::Kitty);
        let encoded_kitty = img.encode(&term_kitty, &opts).unwrap();
        assert!(matches!(encoded_kitty, EncodedImage::Escape(_)));
        assert!(encoded_kitty.id().is_some());
    }
}

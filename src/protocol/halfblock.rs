//! Unicode halfblock cell encoder.
//! Used as a fallback for other protocols and for custom rendering with other outputs.

use crate::encode::{Cell, CellGrid};
use crate::image::{PixelFormat, RGB_CHANNELS, RGBA_CHANNELS};
use crate::options::Rgb;
use crate::terminal::ColorDepth;

const UPPER_HALF_BLOCK: char = '▀';
const LOWER_HALF_BLOCK: char = '▄';
const EMPTY_CELL: char = ' ';

pub(crate) const PIXELS_PER_CELL_ROW: usize = 2;
const ALPHA_TRANSPARENT: u8 = 0;
const ALPHA_OPAQUE: u8 = 255;
const ALPHA_DIVISOR: u16 = 255;
const DEFAULT_BLEND_BG: Rgb = Rgb::new(0, 0, 0);

pub(crate) fn encode(
    pixels: &[u8],
    pixel_format: PixelFormat,
    width: u32,
    height: u32,
    bg: Option<Rgb>,
    color_depth: ColorDepth,
) -> CellGrid {
    match pixel_format {
        PixelFormat::Rgb => encode_rgb(pixels, width, height, color_depth),
        PixelFormat::Rgba => encode_rgba(pixels, width, height, bg, color_depth),
    }
}

fn encode_rgb(rgb: &[u8], width: u32, height: u32, color_depth: ColorDepth) -> CellGrid {
    let w = width as usize;
    let h = height as usize;
    let cols = width as u16;
    let rows = height.div_ceil(PIXELS_PER_CELL_ROW as u32) as u16;
    let row_stride = w * RGB_CHANNELS;

    debug_assert_eq!(rgb.len(), row_stride * h);

    let mut cells = Vec::with_capacity(w * usize::from(rows));

    for cell_row in 0..usize::from(rows) {
        let top_y = cell_row * PIXELS_PER_CELL_ROW;
        let bot_y = top_y + 1;

        let (top_pixels, _) =
            rgb[top_y * row_stride..(top_y + 1) * row_stride].as_chunks::<RGB_CHANNELS>();

        let bot_pixels = if bot_y < h {
            Some(
                rgb[bot_y * row_stride..(bot_y + 1) * row_stride]
                    .as_chunks::<RGB_CHANNELS>()
                    .0,
            )
        } else {
            None
        };

        for (x, &[tr, tg, tb]) in top_pixels.iter().enumerate() {
            let top = Some(Rgb::new(tr, tg, tb));
            let bot = bot_pixels.map(|row| {
                let [br, bg, bb] = row[x];
                Rgb::new(br, bg, bb)
            });
            cells.push(Cell::new(UPPER_HALF_BLOCK, top, bot));
        }
    }

    CellGrid::new(cols, rows, color_depth, cells)
}

fn encode_rgba(
    rgba: &[u8],
    width: u32,
    height: u32,
    bg: Option<Rgb>,
    color_depth: ColorDepth,
) -> CellGrid {
    let w = width as usize;
    let h = height as usize;
    let cols = width as u16;
    let rows = height.div_ceil(PIXELS_PER_CELL_ROW as u32) as u16;
    let row_stride = w * RGBA_CHANNELS;

    debug_assert_eq!(rgba.len(), row_stride * h);

    let mut cells = Vec::with_capacity(w * usize::from(rows));

    for cell_row in 0..usize::from(rows) {
        let top_y = cell_row * PIXELS_PER_CELL_ROW;
        let bot_y = top_y + 1;

        let (top_pixels, _) =
            rgba[top_y * row_stride..(top_y + 1) * row_stride].as_chunks::<RGBA_CHANNELS>();

        let bot_pixels = if bot_y < h {
            Some(
                rgba[bot_y * row_stride..(bot_y + 1) * row_stride]
                    .as_chunks::<RGBA_CHANNELS>()
                    .0,
            )
        } else {
            None
        };

        for (x, &top_px) in top_pixels.iter().enumerate() {
            let top = resolve_pixel(top_px, bg);
            let bot = bot_pixels.and_then(|row| resolve_pixel(row[x], bg));

            let cell = match (top, bot) {
                (None, None) => Cell::new(EMPTY_CELL, None, None),
                (None, Some(b)) => Cell::new(LOWER_HALF_BLOCK, Some(b), None),
                (t, b) => Cell::new(UPPER_HALF_BLOCK, t, b),
            };
            cells.push(cell);
        }
    }

    CellGrid::new(cols, rows, color_depth, cells)
}

fn resolve_pixel(px: [u8; RGBA_CHANNELS], bg: Option<Rgb>) -> Option<Rgb> {
    let [r, g, b, a] = px;

    match (a, bg) {
        (ALPHA_OPAQUE, _) => Some(Rgb::new(r, g, b)),
        (ALPHA_TRANSPARENT, Some(bg)) => Some(bg),
        (ALPHA_TRANSPARENT, None) => None,
        (alpha, bg) => Some(blend(r, g, b, alpha, bg.unwrap_or(DEFAULT_BLEND_BG))),
    }
}

fn blend(r: u8, g: u8, b: u8, alpha: u8, bg: Rgb) -> Rgb {
    let a = u16::from(alpha);

    let inv = ALPHA_DIVISOR - a;

    Rgb::new(
        ((u16::from(r) * a + u16::from(bg.r) * inv) / ALPHA_DIVISOR) as u8,
        ((u16::from(g) * a + u16::from(bg.g) * inv) / ALPHA_DIVISOR) as u8,
        ((u16::from(b) * a + u16::from(bg.b) * inv) / ALPHA_DIVISOR) as u8,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_even_and_odd_heights() {
        let red = [255, 0, 0, 255];
        let green = [0, 255, 0, 255];
        let blue = [0, 0, 255, 255];
        let rgba: Vec<u8> = [red, green, blue].into_iter().flatten().collect();

        let grid = encode(&rgba, PixelFormat::Rgba, 1, 3, None, ColorDepth::TrueColor);
        assert_eq!(grid.cols(), 1);
        assert_eq!(grid.rows(), 2);
        assert_eq!(
            grid.get(0, 0),
            Some(Cell::new(
                '▀',
                Some(Rgb::new(255, 0, 0)),
                Some(Rgb::new(0, 255, 0))
            ))
        );
        assert_eq!(
            grid.get(0, 1),
            Some(Cell::new('▀', Some(Rgb::new(0, 0, 255)), None))
        );
    }

    #[test]
    fn preserves_transparency_and_composites_bg() {
        let clear = [0, 0, 0, 0];
        let white = [255, 255, 255, 255];
        let rgba: Vec<u8> = [clear, white].into_iter().flatten().collect();

        let transparent = encode(&rgba, PixelFormat::Rgba, 1, 2, None, ColorDepth::TrueColor);
        assert_eq!(
            transparent.get(0, 0),
            Some(Cell::new('▄', Some(Rgb::new(255, 255, 255)), None))
        );

        let bg = Rgb::new(10, 20, 30);
        let composited = encode(&rgba, PixelFormat::Rgba, 1, 2, Some(bg), ColorDepth::TrueColor);
        assert_eq!(
            composited.get(0, 0),
            Some(Cell::new('▀', Some(bg), Some(Rgb::new(255, 255, 255))))
        );
    }
}

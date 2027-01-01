//! Sixel graphics protocol encoder (quantizer, dithering, and RLE).

use std::borrow::Cow;
use std::io::Write;

use crate::encode::EncodedImage;
use crate::image::{PixelFormat, RGB_CHANNELS, RGBA_CHANNELS};
use crate::options::{Filter, Rgb};

const MAX_COLORS: usize = 256;
const HIST_BITS: u32 = 5;
const HIST_LEVELS: usize = 1 << HIST_BITS;
const HIST_SHIFT: u8 = 8 - HIST_BITS as u8;
const HIST_FILL_SHIFT: u8 = HIST_BITS as u8 - HIST_SHIFT;
const HIST_SIZE: usize = HIST_LEVELS * HIST_LEVELS * HIST_LEVELS;
const LUT_UNMAPPED: u16 = u16::MAX;

const ALPHA_MAX: u16 = 255;
const ALPHA_HALF: u16 = 127;

const CHANNEL_R: usize = 0;
const CHANNEL_G: usize = 1;
const CHANNEL_B: usize = 2;
const CHANNEL_MIN: i16 = 0;
const CHANNEL_MAX: i16 = 255;

const HALF_DIVISOR: u64 = 2;
const MIN_SPLIT_BINS: usize = 2;

// Floyd-Steinberg diffusion kernel (divisor = 16).
const FS_SHIFT: i32 = 4;
const FS_WEIGHT_RIGHT: i32 = 7;
const FS_WEIGHT_DOWN_LEFT: i32 = 3;
const FS_WEIGHT_DOWN: i32 = 5;
const FS_WEIGHT_DOWN_RIGHT: i32 = 1;
const ERR_ROW_PADDING: usize = 2;

const SIXEL_BAND_HEIGHT: usize = 6;
const SIXEL_CHAR_OFFSET: u8 = 63;
const SIXEL_RLE_MIN_RUN: usize = 4;
const SIXEL_PCT_MAX: u16 = 100;
const SIXEL_DCS_PREFIX: &[u8] = b"\x1bP0;1q\"1;1;";
const SIXEL_ST_END: &[u8] = b"\x1b\\";
const SIXEL_RLE_MARKER: u8 = b'!';
const SIXEL_COLOR_PREFIX: u8 = b'#';
const SIXEL_CARRIAGE_RETURN: u8 = b'$';
const SIXEL_NEW_LINE: u8 = b'-';
const SIXEL_HEADER_OVERHEAD: usize = 32;
const SIXEL_PALETTE_ENTRY_OVERHEAD: usize = 18;
const DEFAULT_BG: Rgb = Rgb::new(0, 0, 0);

#[derive(Clone, Copy)]
struct ColorBin {
    idx: u16,
    rgb: [u8; RGB_CHANNELS],
    count: u32,
}

#[derive(Clone, Copy)]
struct ColorBox {
    start: usize,
    end: usize,
}

struct Quantized {
    palette: Vec<[u8; RGB_CHANNELS]>,
    lut: Vec<u16>,
}

/// Encodes an RGB or RGBA pixel buffer as a Sixel DCS escape payload.
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode(
    pixels: &[u8],
    pixel_format: PixelFormat,
    width: u32,
    height: u32,
    cols: u16,
    rows: u16,
    bg: Option<Rgb>,
    filter: Filter,
) -> EncodedImage {
    let w = width as usize;
    let h = height as usize;
    let rgb = flatten_rgb(pixels, pixel_format, bg.unwrap_or(DEFAULT_BG));
    let quant = quantize(&rgb);
    let indexed = index_pixels(&rgb, w, h, &quant, filter);
    let bytes = emit_sixel(&indexed, w, h, &quant.palette);

    EncodedImage::new(cols, rows, None, bytes)
}

fn flatten_rgb(pixels: &[u8], pixel_format: PixelFormat, bg: Rgb) -> Cow<'_, [u8]> {
    if pixel_format == PixelFormat::Rgb {
        return Cow::Borrowed(pixels);
    }

    let (chunks, _) = pixels.as_chunks::<RGBA_CHANNELS>();
    let mut rgb = Vec::with_capacity(chunks.len() * RGB_CHANNELS);
    for &[r, g, b, a] in chunks {
        let alpha = u16::from(a);
        let inv = ALPHA_MAX - alpha;
        rgb.push(((u16::from(r) * alpha + u16::from(bg.r) * inv + ALPHA_HALF) / ALPHA_MAX) as u8);
        rgb.push(((u16::from(g) * alpha + u16::from(bg.g) * inv + ALPHA_HALF) / ALPHA_MAX) as u8);
        rgb.push(((u16::from(b) * alpha + u16::from(bg.b) * inv + ALPHA_HALF) / ALPHA_MAX) as u8);
    }
    Cow::Owned(rgb)
}

#[inline]
fn hist_index(r: u8, g: u8, b: u8) -> usize {
    let r5 = usize::from(r >> HIST_SHIFT);
    let g5 = usize::from(g >> HIST_SHIFT);
    let b5 = usize::from(b >> HIST_SHIFT);
    (r5 << (HIST_BITS * 2)) | (g5 << HIST_BITS) | b5
}

#[inline]
fn expand_5bit(v: usize) -> u8 {
    let v = v as u8;
    (v << HIST_SHIFT) | (v >> HIST_FILL_SHIFT)
}

fn quantize(rgb: &[u8]) -> Quantized {
    let mut counts = vec![0u32; HIST_SIZE];
    let (pixels, _) = rgb.as_chunks::<RGB_CHANNELS>();
    for &[r, g, b] in pixels {
        counts[hist_index(r, g, b)] += 1;
    }

    let mut bins = Vec::new();
    for (idx, &count) in counts.iter().enumerate() {
        if count == 0 {
            continue;
        }
        let r5 = idx >> (HIST_BITS * 2);
        let g5 = (idx >> HIST_BITS) & (HIST_LEVELS - 1);
        let b5 = idx & (HIST_LEVELS - 1);
        bins.push(ColorBin {
            idx: idx as u16,
            rgb: [expand_5bit(r5), expand_5bit(g5), expand_5bit(b5)],
            count,
        });
    }

    if bins.is_empty() {
        return Quantized {
            palette: vec![[0, 0, 0]],
            lut: vec![0; HIST_SIZE],
        };
    }

    let mut boxes = Vec::with_capacity(MAX_COLORS);
    boxes.push(ColorBox {
        start: 0,
        end: bins.len(),
    });

    while boxes.len() < MAX_COLORS {
        let Some((split_idx, axis)) = select_box_to_split(&boxes, &bins) else {
            break;
        };
        let b = boxes[split_idx];
        let slice = &mut bins[b.start..b.end];
        slice.sort_unstable_by_key(|bin| bin.rgb[axis]);

        let total: u64 = slice.iter().map(|bin| u64::from(bin.count)).sum();
        let half = total / HALF_DIVISOR;
        let mut acc = 0u64;
        let mut mid = b.start + 1;
        for (offset, bin) in slice.iter().enumerate() {
            acc += u64::from(bin.count);
            if acc >= half {
                mid = (b.start + offset + 1).min(b.end - 1);
                break;
            }
        }

        boxes[split_idx] = ColorBox {
            start: b.start,
            end: mid,
        };
        boxes.push(ColorBox {
            start: mid,
            end: b.end,
        });
    }

    let mut palette = Vec::with_capacity(boxes.len());
    let mut lut = vec![LUT_UNMAPPED; HIST_SIZE];

    for (pal_idx, b) in boxes.iter().enumerate() {
        let mut r_sum = 0u64;
        let mut g_sum = 0u64;
        let mut b_sum = 0u64;
        let mut total = 0u64;

        for bin in &bins[b.start..b.end] {
            let w = u64::from(bin.count);
            r_sum += u64::from(bin.rgb[CHANNEL_R]) * w;
            g_sum += u64::from(bin.rgb[CHANNEL_G]) * w;
            b_sum += u64::from(bin.rgb[CHANNEL_B]) * w;
            total += w;
            lut[usize::from(bin.idx)] = pal_idx as u16;
        }

        let half = total / HALF_DIVISOR;
        palette.push([
            ((r_sum + half) / total) as u8,
            ((g_sum + half) / total) as u8,
            ((b_sum + half) / total) as u8,
        ]);
    }

    Quantized { palette, lut }
}

fn select_box_to_split(boxes: &[ColorBox], bins: &[ColorBin]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, u64)> = None;

    for (idx, b) in boxes.iter().enumerate() {
        if b.end - b.start < MIN_SPLIT_BINS {
            continue;
        }
        let mut min = [u8::MAX; RGB_CHANNELS];
        let mut max = [0u8; RGB_CHANNELS];
        let mut total = 0u64;

        for bin in &bins[b.start..b.end] {
            for c in 0..RGB_CHANNELS {
                min[c] = min[c].min(bin.rgb[c]);
                max[c] = max[c].max(bin.rgb[c]);
            }
            total += u64::from(bin.count);
        }

        let mut axis = CHANNEL_R;
        let mut span = max[CHANNEL_R] - min[CHANNEL_R];
        for c in 1..RGB_CHANNELS {
            let s = max[c] - min[c];
            if s > span {
                span = s;
                axis = c;
            }
        }

        // Prioritize widest color spread weighted by pixel count.
        let score = u64::from(span).max(1) * total;
        if best.is_none_or(|(_, _, best_score)| score > best_score) {
            best = Some((idx, axis, score));
        }
    }

    best.map(|(idx, axis, _)| (idx, axis))
}

fn index_pixels(
    rgb: &[u8],
    width: usize,
    height: usize,
    quant: &Quantized,
    filter: Filter,
) -> Vec<u8> {
    let (pixels, _) = rgb.as_chunks::<RGB_CHANNELS>();
    match filter {
        Filter::Fast => pixels
            .iter()
            .map(|&[r, g, b]| quant.lut[hist_index(r, g, b)] as u8)
            .collect(),
        Filter::Quality => dither_floyd_steinberg(pixels, width, height, &quant.palette),
    }
}

fn dither_floyd_steinberg(
    pixels: &[[u8; RGB_CHANNELS]],
    width: usize,
    height: usize,
    palette: &[[u8; RGB_CHANNELS]],
) -> Vec<u8> {
    let mut out = Vec::with_capacity(width * height);
    let mut cache = vec![LUT_UNMAPPED; HIST_SIZE];
    let row_len = (width + ERR_ROW_PADDING) * RGB_CHANNELS;
    let mut curr_err = vec![0i16; row_len];
    let mut next_err = vec![0i16; row_len];

    for y in 0..height {
        let row = &pixels[y * width..(y + 1) * width];
        for (x, &[sr, sg, sb]) in row.iter().enumerate() {
            let e_idx = (x + 1) * RGB_CHANNELS;
            let r =
                (i16::from(sr) + curr_err[e_idx + CHANNEL_R]).clamp(CHANNEL_MIN, CHANNEL_MAX) as u8;
            let g =
                (i16::from(sg) + curr_err[e_idx + CHANNEL_G]).clamp(CHANNEL_MIN, CHANNEL_MAX) as u8;
            let b =
                (i16::from(sb) + curr_err[e_idx + CHANNEL_B]).clamp(CHANNEL_MIN, CHANNEL_MAX) as u8;

            let idx = nearest_palette_color(r, g, b, palette, &mut cache);
            out.push(idx);

            let chosen = palette[usize::from(idx)];
            let err = [
                i32::from(r) - i32::from(chosen[CHANNEL_R]),
                i32::from(g) - i32::from(chosen[CHANNEL_G]),
                i32::from(b) - i32::from(chosen[CHANNEL_B]),
            ];

            for (c, &e) in err.iter().enumerate() {
                curr_err[e_idx + RGB_CHANNELS + c] = curr_err[e_idx + RGB_CHANNELS + c]
                    .saturating_add(((e * FS_WEIGHT_RIGHT) >> FS_SHIFT) as i16);
                next_err[e_idx - RGB_CHANNELS + c] = next_err[e_idx - RGB_CHANNELS + c]
                    .saturating_add(((e * FS_WEIGHT_DOWN_LEFT) >> FS_SHIFT) as i16);
                next_err[e_idx + c] =
                    next_err[e_idx + c].saturating_add(((e * FS_WEIGHT_DOWN) >> FS_SHIFT) as i16);
                next_err[e_idx + RGB_CHANNELS + c] = next_err[e_idx + RGB_CHANNELS + c]
                    .saturating_add(((e * FS_WEIGHT_DOWN_RIGHT) >> FS_SHIFT) as i16);
            }
        }

        std::mem::swap(&mut curr_err, &mut next_err);
        next_err.fill(0);
    }

    out
}

fn nearest_palette_color(
    r: u8,
    g: u8,
    b: u8,
    palette: &[[u8; RGB_CHANNELS]],
    cache: &mut [u16],
) -> u8 {
    let h = hist_index(r, g, b);
    let cached = cache[h];
    if cached != LUT_UNMAPPED {
        return cached as u8;
    }

    let mut best_idx = 0usize;
    let mut best_dist = u32::MAX;
    for (i, &[pr, pg, pb]) in palette.iter().enumerate() {
        let dr = i32::from(r) - i32::from(pr);
        let dg = i32::from(g) - i32::from(pg);
        let db = i32::from(b) - i32::from(pb);
        let dist = (dr * dr + dg * dg + db * db) as u32;
        if dist < best_dist {
            best_dist = dist;
            best_idx = i;
            if dist == 0 {
                break;
            }
        }
    }

    cache[h] = best_idx as u16;
    best_idx as u8
}

#[inline]
fn channel_to_sixel_pct(v: u8) -> u16 {
    (u16::from(v) * SIXEL_PCT_MAX + ALPHA_HALF) / ALPHA_MAX
}

fn emit_sixel(
    indexed: &[u8],
    width: usize,
    height: usize,
    palette: &[[u8; RGB_CHANNELS]],
) -> Vec<u8> {
    let mut used = [false; MAX_COLORS];
    for &idx in indexed {
        used[usize::from(idx)] = true;
    }

    let capacity = SIXEL_HEADER_OVERHEAD
        + palette.len() * SIXEL_PALETTE_ENTRY_OVERHEAD
        + indexed.len() / SIXEL_BAND_HEIGHT;
    let mut out = Vec::with_capacity(capacity);

    out.extend_from_slice(SIXEL_DCS_PREFIX);
    let _ = write!(out, "{width};{height}");

    for (idx, &[r, g, b]) in palette.iter().enumerate() {
        if !used[idx] {
            continue;
        }
        let rp = channel_to_sixel_pct(r);
        let gp = channel_to_sixel_pct(g);
        let bp = channel_to_sixel_pct(b);
        let _ = write!(out, "#{idx};2;{rp};{gp};{bp}");
    }

    let mut max_col_end = [0usize; MAX_COLORS];
    let mut active_colors = Vec::with_capacity(MAX_COLORS);
    let total_bands = height.div_ceil(SIXEL_BAND_HEIGHT);

    for band in 0..total_bands {
        let band_y = band * SIXEL_BAND_HEIGHT;
        let band_rows = (height - band_y).min(SIXEL_BAND_HEIGHT);
        active_colors.clear();

        for dy in 0..band_rows {
            let row = &indexed[(band_y + dy) * width..(band_y + dy + 1) * width];
            for (x, &color) in row.iter().enumerate() {
                let slot = &mut max_col_end[usize::from(color)];
                if *slot == 0 {
                    active_colors.push(color);
                }
                let end = x + 1;
                if end > *slot {
                    *slot = end;
                }
            }
        }

        for (color_pos, &color) in active_colors.iter().enumerate() {
            if color_pos > 0 {
                out.push(SIXEL_CARRIAGE_RETURN);
            }
            out.push(SIXEL_COLOR_PREFIX);
            let _ = write!(out, "{color}");

            let col_end = max_col_end[usize::from(color)];
            max_col_end[usize::from(color)] = 0;

            let mut run_char = 0u8;
            let mut run_len = 0usize;

            for x in 0..col_end {
                let mut bits = 0u8;
                for dy in 0..band_rows {
                    if indexed[(band_y + dy) * width + x] == color {
                        bits |= 1u8 << dy;
                    }
                }
                let ch = SIXEL_CHAR_OFFSET + bits;
                if ch == run_char {
                    run_len += 1;
                } else {
                    flush_rle(run_char, run_len, &mut out);
                    run_char = ch;
                    run_len = 1;
                }
            }
            flush_rle(run_char, run_len, &mut out);
        }

        if band + 1 < total_bands {
            out.push(SIXEL_NEW_LINE);
        }
    }

    out.extend_from_slice(SIXEL_ST_END);
    out
}

#[inline]
fn flush_rle(ch: u8, len: usize, out: &mut Vec<u8>) {
    if len == 0 {
        return;
    }
    if len >= SIXEL_RLE_MIN_RUN {
        out.push(SIXEL_RLE_MARKER);
        let _ = write!(out, "{len}");
        out.push(ch);
    } else {
        for _ in 0..len {
            out.push(ch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_solid_color_with_rle_and_valid_framing() {
        let width = 10;
        let height = 6;
        let mut rgb = Vec::with_capacity(width * height * RGB_CHANNELS);
        for _ in 0..(width * height) {
            rgb.extend_from_slice(&[255, 0, 0]);
        }

        let encoded = encode(
            &rgb,
            PixelFormat::Rgb,
            width as u32,
            height as u32,
            2,
            1,
            None,
            Filter::Fast,
        );
        let text = std::str::from_utf8(encoded.as_bytes()).unwrap();

        assert!(encoded.id().is_none());
        assert_eq!((encoded.cols(), encoded.rows()), (2, 1));
        assert!(text.starts_with("\x1bP0;1q\"1;1;10;6#0;2;100;0;0"));
        assert!(text.contains("#0!10~"));
        assert!(text.ends_with("\x1b\\"));
    }

    #[test]
    fn separates_multiple_bands_and_composites_alpha_over_bg() {
        // 4x8 transparent pixels over solid white background -> two 6-row bands.
        let rgba = vec![0u8; 4 * 8 * RGBA_CHANNELS];
        let encoded = encode(
            &rgba,
            PixelFormat::Rgba,
            4,
            8,
            1,
            1,
            Some(Rgb::new(255, 255, 255)),
            Filter::Quality,
        );
        let text = std::str::from_utf8(encoded.as_bytes()).unwrap();

        assert!(text.contains("#0;2;100;100;100"));
        // Band 0 has 6 rows (all 6 bits set = '~'), band 1 has 2 rows (bits 0..2 = 3 -> 66 = 'B').
        assert!(text.contains("#0!4~-#0!4B"));
        assert!(text.ends_with("\x1b\\"));
    }

    #[test]
    fn quantizes_many_colors_within_sixel_palette_limit() {
        let width = 32;
        let height = 32;
        let mut rgb = Vec::with_capacity(width * height * RGB_CHANNELS);
        for y in 0..height {
            for x in 0..width {
                rgb.push((x * 8) as u8);
                rgb.push((y * 8) as u8);
                rgb.push(((x + y) * 4) as u8);
            }
        }

        let quant = quantize(&rgb);
        assert!(!quant.palette.is_empty());
        assert!(quant.palette.len() <= MAX_COLORS);

        let encoded = encode(
            &rgb,
            PixelFormat::Rgb,
            width as u32,
            height as u32,
            4,
            2,
            None,
            Filter::Quality,
        );
        let text = std::str::from_utf8(encoded.as_bytes()).unwrap();
        assert!(text.starts_with("\x1bP0;1q\"1;1;32;32"));
        assert!(text.ends_with("\x1b\\"));
    }
}

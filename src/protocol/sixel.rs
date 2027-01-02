//! Sixel graphics protocol encoder (quantizer, dithering, and RLE).

use std::borrow::Cow;

use crate::encode::EncodedImage;
use crate::image::{PixelFormat, RGB_CHANNELS, RGBA_CHANNELS};
use crate::options::Rgb;

const MAX_COLORS: usize = 256;
const HIST_BITS: u32 = 5;
const HIST_LEVELS: usize = 1 << HIST_BITS;
const HIST_SHIFT: u8 = 8 - HIST_BITS as u8;
const HIST_SIZE: usize = HIST_LEVELS * HIST_LEVELS * HIST_LEVELS;

const CACHE_BITS: u32 = 6;
const CACHE_LEVELS: usize = 1 << CACHE_BITS;
const CACHE_SHIFT: u8 = 8 - CACHE_BITS as u8;
const CACHE_SIZE: usize = CACHE_LEVELS * CACHE_LEVELS * CACHE_LEVELS;
const CACHE_CENTER_MASK: u8 = !((1u8 << CACHE_SHIFT) - 1);
const CACHE_CENTER_OFFSET: u8 = 1u8 << (CACHE_SHIFT - 1);
const CACHE_UNMAPPED: u16 = u16::MAX;
const SLOT_UNMAPPED: u16 = u16::MAX;

// Perceptual RGB weights
const WEIGHT_R: i32 = 2;
const WEIGHT_G: i32 = 4;
const WEIGHT_B: i32 = 3;
const WEIGHT_SUM: i32 = WEIGHT_R + WEIGHT_G + WEIGHT_B;
const CHANNEL_WEIGHTS: [u64; RGB_CHANNELS] = [WEIGHT_R as u64, WEIGHT_G as u64, WEIGHT_B as u64];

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
const SIXEL_PCT_MAX: usize = 100;
const SIXEL_DCS_PREFIX: &[u8] = b"\x1bP0;1q\"1;1;";
const SIXEL_PALETTE_MODE: &[u8] = b";2;";
const SIXEL_SEP: u8 = b';';
const SIXEL_ST_END: &[u8] = b"\x1b\\";
const SIXEL_RLE_MARKER: u8 = b'!';
const SIXEL_COLOR_PREFIX: u8 = b'#';
const SIXEL_CARRIAGE_RETURN: u8 = b'$';
const SIXEL_NEW_LINE: u8 = b'-';
const SIXEL_HEADER_OVERHEAD: usize = 32;
const SIXEL_PALETTE_ENTRY_OVERHEAD: usize = 18;
const DECIMAL_BUF_LEN: usize = 20;
const DECIMAL_RADIX: usize = 10;
const ASCII_ZERO: u8 = b'0';
const DEFAULT_BG: Rgb = Rgb::new(0, 0, 0);

#[derive(Clone, Copy, Default)]
struct HistCell {
    count: u64,
    sum: [u64; RGB_CHANNELS],
}

#[derive(Clone, Copy)]
struct ColorBin {
    rgb: [u8; RGB_CHANNELS],
    count: u32,
}

#[derive(Clone, Copy)]
struct ColorBox {
    start: usize,
    end: usize,
}

struct Palette {
    colors: Vec<[u8; RGB_CHANNELS]>,
    luma: Vec<i32>,
}

/// Encodes an RGB or RGBA pixel buffer as a Sixel DCS escape payload.
pub(crate) fn encode(
    pixels: &[u8],
    pixel_format: PixelFormat,
    width: u32,
    height: u32,
    cols: u16,
    rows: u16,
    bg: Option<Rgb>,
) -> EncodedImage {
    let w = width as usize;
    let h = height as usize;
    let rgb = flatten_rgb(pixels, pixel_format, bg.unwrap_or(DEFAULT_BG));
    let palette = quantize(&rgb);
    let indexed = dither_floyd_steinberg(&rgb, w, h, &palette);
    let bytes = emit_sixel(&indexed, w, h, &palette.colors);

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
fn cache_index(r: u8, g: u8, b: u8) -> usize {
    let r6 = usize::from(r >> CACHE_SHIFT);
    let g6 = usize::from(g >> CACHE_SHIFT);
    let b6 = usize::from(b >> CACHE_SHIFT);
    (r6 << (CACHE_BITS * 2)) | (g6 << CACHE_BITS) | b6
}

#[inline]
fn weighted_luma(r: u8, g: u8, b: u8) -> i32 {
    WEIGHT_R * i32::from(r) + WEIGHT_G * i32::from(g) + WEIGHT_B * i32::from(b)
}

#[inline]
fn weighted_dist_sq(r: u8, g: u8, b: u8, p: [u8; RGB_CHANNELS]) -> i32 {
    let dr = i32::from(r) - i32::from(p[CHANNEL_R]);
    let dg = i32::from(g) - i32::from(p[CHANNEL_G]);
    let db = i32::from(b) - i32::from(p[CHANNEL_B]);
    WEIGHT_R * dr * dr + WEIGHT_G * dg * dg + WEIGHT_B * db * db
}

fn quantize(rgb: &[u8]) -> Palette {
    let mut cells = vec![HistCell::default(); HIST_SIZE];
    let (pixels, _) = rgb.as_chunks::<RGB_CHANNELS>();
    for &[r, g, b] in pixels {
        let cell = &mut cells[hist_index(r, g, b)];
        cell.count += 1;
        cell.sum[CHANNEL_R] += u64::from(r);
        cell.sum[CHANNEL_G] += u64::from(g);
        cell.sum[CHANNEL_B] += u64::from(b);
    }

    let mut bins = Vec::new();
    for cell in &cells {
        if cell.count == 0 {
            continue;
        }
        // Use the true mean of the pixels in the bin, not the 5-bit bin color.
        let n = cell.count;
        let half = n / HALF_DIVISOR;
        bins.push(ColorBin {
            rgb: cell.sum.map(|sum| ((sum + half) / n) as u8),
            count: n as u32,
        });
    }

    if bins.is_empty() {
        return Palette {
            colors: vec![[0, 0, 0]],
            luma: vec![0],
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

    let mut colors = Vec::with_capacity(boxes.len());
    for b in &boxes {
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
        }

        let half = total / HALF_DIVISOR;
        colors.push([
            ((r_sum + half) / total) as u8,
            ((g_sum + half) / total) as u8,
            ((b_sum + half) / total) as u8,
        ]);
    }

    // Sort by weighted luma so nearest-color lookup can prune via Cauchy-Schwarz.
    colors.sort_unstable_by_key(|&[r, g, b]| weighted_luma(r, g, b));
    let luma = colors
        .iter()
        .map(|&[r, g, b]| weighted_luma(r, g, b))
        .collect();

    Palette { colors, luma }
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
        let mut span = u64::from(max[CHANNEL_R] - min[CHANNEL_R]) * CHANNEL_WEIGHTS[CHANNEL_R];
        for c in 1..RGB_CHANNELS {
            let s = u64::from(max[c] - min[c]) * CHANNEL_WEIGHTS[c];
            if s > span {
                span = s;
                axis = c;
            }
        }

        // Prioritize widest perceptual color spread weighted by pixel count.
        let score = span.max(1) * total;
        if best.is_none_or(|(_, _, best_score)| score > best_score) {
            best = Some((idx, axis, score));
        }
    }

    best.map(|(idx, axis, _)| (idx, axis))
}

fn dither_floyd_steinberg(rgb: &[u8], width: usize, height: usize, palette: &Palette) -> Vec<u8> {
    let (pixels, _) = rgb.as_chunks::<RGB_CHANNELS>();
    let mut out = vec![0u8; width * height];
    let mut cache = vec![CACHE_UNMAPPED; CACHE_SIZE];
    let row_len = (width + ERR_ROW_PADDING) * RGB_CHANNELS;
    let mut curr_err = vec![0i16; row_len];
    let mut next_err = vec![0i16; row_len];

    for y in 0..height {
        let row_off = y * width;
        let row = &pixels[row_off..row_off + width];
        let reverse = (y & 1) == 1;

        if !reverse {
            for (x, &src) in row.iter().enumerate() {
                out[row_off + x] = dither_pixel(
                    src,
                    x,
                    false,
                    palette,
                    &mut cache,
                    &mut curr_err,
                    &mut next_err,
                );
            }
        } else {
            for (x, &src) in row.iter().enumerate().rev() {
                out[row_off + x] = dither_pixel(
                    src,
                    x,
                    true,
                    palette,
                    &mut cache,
                    &mut curr_err,
                    &mut next_err,
                );
            }
        }

        std::mem::swap(&mut curr_err, &mut next_err);
        next_err.fill(0);
    }

    out
}

#[inline]
fn dither_pixel(
    src: [u8; RGB_CHANNELS],
    x: usize,
    reverse: bool,
    palette: &Palette,
    cache: &mut [u16],
    curr_err: &mut [i16],
    next_err: &mut [i16],
) -> u8 {
    let e_idx = (x + 1) * RGB_CHANNELS;
    let r = (i16::from(src[CHANNEL_R]) + curr_err[e_idx + CHANNEL_R])
        .clamp(CHANNEL_MIN, CHANNEL_MAX) as u8;
    let g = (i16::from(src[CHANNEL_G]) + curr_err[e_idx + CHANNEL_G])
        .clamp(CHANNEL_MIN, CHANNEL_MAX) as u8;
    let b = (i16::from(src[CHANNEL_B]) + curr_err[e_idx + CHANNEL_B])
        .clamp(CHANNEL_MIN, CHANNEL_MAX) as u8;

    let idx = nearest_palette_color(r, g, b, palette, cache);
    let chosen = palette.colors[usize::from(idx)];
    let err = [
        i32::from(r) - i32::from(chosen[CHANNEL_R]),
        i32::from(g) - i32::from(chosen[CHANNEL_G]),
        i32::from(b) - i32::from(chosen[CHANNEL_B]),
    ];

    let (fwd, back) = if reverse {
        (e_idx - RGB_CHANNELS, e_idx + RGB_CHANNELS)
    } else {
        (e_idx + RGB_CHANNELS, e_idx - RGB_CHANNELS)
    };

    for (c, &e) in err.iter().enumerate() {
        curr_err[fwd + c] =
            curr_err[fwd + c].saturating_add(((e * FS_WEIGHT_RIGHT) >> FS_SHIFT) as i16);
        next_err[back + c] =
            next_err[back + c].saturating_add(((e * FS_WEIGHT_DOWN_LEFT) >> FS_SHIFT) as i16);
        next_err[e_idx + c] =
            next_err[e_idx + c].saturating_add(((e * FS_WEIGHT_DOWN) >> FS_SHIFT) as i16);
        next_err[fwd + c] =
            next_err[fwd + c].saturating_add(((e * FS_WEIGHT_DOWN_RIGHT) >> FS_SHIFT) as i16);
    }

    idx
}

#[inline]
fn nearest_palette_color(r: u8, g: u8, b: u8, palette: &Palette, cache: &mut [u16]) -> u8 {
    let key = cache_index(r, g, b);
    let cached = cache[key];
    if cached != CACHE_UNMAPPED {
        return cached as u8;
    }

    // Evaluate at the 6-bit bucket center to eliminate first-pixel bias.
    let cr = (r & CACHE_CENTER_MASK) | CACHE_CENTER_OFFSET;
    let cg = (g & CACHE_CENTER_MASK) | CACHE_CENTER_OFFSET;
    let cb = (b & CACHE_CENTER_MASK) | CACHE_CENTER_OFFSET;
    let idx = nearest_luma_sorted(cr, cg, cb, palette);

    cache[key] = u16::from(idx);
    idx
}

fn nearest_luma_sorted(r: u8, g: u8, b: u8, palette: &Palette) -> u8 {
    let ql = weighted_luma(r, g, b);
    let pos = palette.luma.partition_point(|&l| l < ql);
    let start = pos.min(palette.colors.len() - 1);

    let mut best_idx = start;
    let mut best_dist = weighted_dist_sq(r, g, b, palette.colors[start]);
    // By Cauchy-Schwarz: (dl)^2 <= WEIGHT_SUM * weighted_dist_sq.
    let mut luma_limit = best_dist * WEIGHT_SUM;

    let mut hi = start + 1;
    while hi < palette.colors.len() {
        let dl = palette.luma[hi] - ql;
        if dl * dl >= luma_limit {
            break;
        }
        let d = weighted_dist_sq(r, g, b, palette.colors[hi]);
        if d < best_dist {
            best_dist = d;
            best_idx = hi;
            luma_limit = best_dist * WEIGHT_SUM;
        }
        hi += 1;
    }

    let mut lo = start;
    while lo > 0 {
        lo -= 1;
        let dl = ql - palette.luma[lo];
        if dl * dl >= luma_limit {
            break;
        }
        let d = weighted_dist_sq(r, g, b, palette.colors[lo]);
        if d < best_dist {
            best_dist = d;
            best_idx = lo;
            luma_limit = best_dist * WEIGHT_SUM;
        }
    }

    best_idx as u8
}

#[inline]
fn channel_to_sixel_pct(v: u8) -> usize {
    (usize::from(v) * SIXEL_PCT_MAX + usize::from(ALPHA_HALF)) / usize::from(ALPHA_MAX)
}

#[inline]
fn push_decimal(out: &mut Vec<u8>, mut n: usize) {
    let mut buf = [0u8; DECIMAL_BUF_LEN];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = ASCII_ZERO + (n % DECIMAL_RADIX) as u8;
        n /= DECIMAL_RADIX;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&buf[i..]);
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
    push_decimal(&mut out, width);
    out.push(SIXEL_SEP);
    push_decimal(&mut out, height);

    for (idx, &[r, g, b]) in palette.iter().enumerate() {
        if !used[idx] {
            continue;
        }
        out.push(SIXEL_COLOR_PREFIX);
        push_decimal(&mut out, idx);
        out.extend_from_slice(SIXEL_PALETTE_MODE);
        push_decimal(&mut out, channel_to_sixel_pct(r));
        out.push(SIXEL_SEP);
        push_decimal(&mut out, channel_to_sixel_pct(g));
        out.push(SIXEL_SEP);
        push_decimal(&mut out, channel_to_sixel_pct(b));
    }

    let mut color_slots = [SLOT_UNMAPPED; MAX_COLORS];
    let mut active_colors: Vec<u8> = Vec::with_capacity(MAX_COLORS);
    let mut active_max_x: Vec<usize> = Vec::with_capacity(MAX_COLORS);
    let mut masks: Vec<u8> = Vec::new();
    let total_bands = height.div_ceil(SIXEL_BAND_HEIGHT);

    for band in 0..total_bands {
        let band_y = band * SIXEL_BAND_HEIGHT;
        let band_rows = (height - band_y).min(SIXEL_BAND_HEIGHT);

        for &color in &active_colors {
            color_slots[usize::from(color)] = SLOT_UNMAPPED;
        }
        active_colors.clear();
        active_max_x.clear();

        // Build per-color 6-row bitmasks in a single pass over the band.
        for dy in 0..band_rows {
            let bit = 1u8 << dy;
            let row = &indexed[(band_y + dy) * width..(band_y + dy + 1) * width];
            for (x, &color) in row.iter().enumerate() {
                let ci = usize::from(color);
                let slot = if color_slots[ci] == SLOT_UNMAPPED {
                    let s = active_colors.len();
                    color_slots[ci] = s as u16;
                    active_colors.push(color);
                    active_max_x.push(x + 1);
                    let needed = (s + 1) * width;
                    if masks.len() < needed {
                        masks.resize(needed, 0);
                    } else {
                        masks[s * width..needed].fill(0);
                    }
                    s
                } else {
                    let s = usize::from(color_slots[ci]);
                    if x + 1 > active_max_x[s] {
                        active_max_x[s] = x + 1;
                    }
                    s
                };
                masks[slot * width + x] |= bit;
            }
        }

        for (slot, &color) in active_colors.iter().enumerate() {
            if slot > 0 {
                out.push(SIXEL_CARRIAGE_RETURN);
            }
            out.push(SIXEL_COLOR_PREFIX);
            push_decimal(&mut out, usize::from(color));

            let row_masks = &masks[slot * width..slot * width + active_max_x[slot]];
            let mut x = 0;
            while x < row_masks.len() {
                let mask = row_masks[x];
                let start = x;
                x += 1;
                while x < row_masks.len() && row_masks[x] == mask {
                    x += 1;
                }
                let run = x - start;
                let ch = SIXEL_CHAR_OFFSET + mask;
                if run >= SIXEL_RLE_MIN_RUN {
                    out.push(SIXEL_RLE_MARKER);
                    push_decimal(&mut out, run);
                    out.push(ch);
                } else {
                    out.extend(std::iter::repeat_n(ch, run));
                }
            }
        }

        if band + 1 < total_bands {
            out.push(SIXEL_NEW_LINE);
        }
    }

    out.extend_from_slice(SIXEL_ST_END);
    out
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

        let palette = quantize(&rgb);
        assert!(!palette.colors.is_empty());
        assert!(palette.colors.len() <= MAX_COLORS);

        let encoded = encode(
            &rgb,
            PixelFormat::Rgb,
            width as u32,
            height as u32,
            4,
            2,
            None,
        );
        let text = std::str::from_utf8(encoded.as_bytes()).unwrap();
        assert!(text.starts_with("\x1bP0;1q\"1;1;32;32"));
        assert!(text.ends_with("\x1b\\"));
    }

    #[test]
    fn preserves_sub_5bit_bin_mean_and_exact_luma_nearest() {
        let rgb = [13u8, 14, 15].repeat(16);
        let palette = quantize(&rgb);
        assert_eq!(palette.colors, vec![[13, 14, 15]]);

        let mut grad = Vec::with_capacity(32 * 32 * RGB_CHANNELS);
        for y in 0..32u8 {
            for x in 0..32u8 {
                grad.extend_from_slice(&[x * 7, y * 7, (x + y) * 3]);
            }
        }
        let pal = quantize(&grad);
        for &(r, g, b) in &[(0, 0, 0), (255, 255, 255), (123, 45, 210), (14, 15, 16)] {
            let got = nearest_luma_sorted(r, g, b, &pal);
            let got_dist = weighted_dist_sq(r, g, b, pal.colors[usize::from(got)]);
            let min_dist = pal
                .colors
                .iter()
                .map(|&p| weighted_dist_sq(r, g, b, p))
                .min()
                .unwrap();
            assert_eq!(got_dist, min_dist);
        }
    }
}

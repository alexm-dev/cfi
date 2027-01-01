//! Fast fixed-point image resizer (area downscale + bilinear upscale).

const FIXED_SHIFT: u32 = 8;
const FIXED_SCALE: u64 = 1 << FIXED_SHIFT;
const FIXED_MASK: u64 = FIXED_SCALE - 1;
const BILINEAR_ROUND: u64 = FIXED_SCALE / 2;
const AREA_ROUND_DIV: u64 = 2;

enum Resample {
    Identity,
    Downscale(Vec<AreaSpan>),
    Upscale(Vec<BilinearTap>),
}

impl Resample {
    fn for_axis(src_len: usize, dst_len: usize) -> Self {
        if src_len == dst_len {
            return Self::Identity;
        }

        if dst_len < src_len {
            let mut spans = Vec::with_capacity(dst_len);
            let src_scaled = (src_len as u64) * FIXED_SCALE;
            let dst_u64 = dst_len as u64;

            for d in 0..dst_len {
                let x0 = (d as u64 * src_scaled) / dst_u64;
                let x1 = ((d + 1) as u64 * src_scaled) / dst_u64;
                let first = (x0 >> FIXED_SHIFT) as usize;
                let last = (x1 >> FIXED_SHIFT) as usize;
                let total_w = (x1 - x0).max(1);

                let (w_first, w_last) = if first == last {
                    (total_w, 0)
                } else {
                    (FIXED_SCALE - (x0 & FIXED_MASK), x1 & FIXED_MASK)
                };

                spans.push(AreaSpan {
                    first,
                    last: last.min(src_len),
                    w_first,
                    w_last,
                    total_w,
                });
            }
            Self::Downscale(spans)
        } else {
            let mut taps = Vec::with_capacity(dst_len);
            let max_src = src_len - 1;

            if max_src == 0 {
                taps.resize(
                    dst_len,
                    BilinearTap {
                        i0: 0,
                        i1: 0,
                        w0: FIXED_SCALE,
                        w1: 0,
                    },
                );
                return Self::Upscale(taps);
            }

            let max_dst = (dst_len - 1) as u64;
            for d in 0..dst_len {
                let pos = (d as u64 * max_src as u64 * FIXED_SCALE) / max_dst;
                let i0 = (pos >> FIXED_SHIFT) as usize;
                let i1 = (i0 + 1).min(max_src);
                let w1 = pos & FIXED_MASK;
                let w0 = FIXED_SCALE - w1;
                taps.push(BilinearTap { i0, i1, w0, w1 });
            }
            Self::Upscale(taps)
        }
    }
}

#[derive(Clone, Copy)]
struct AreaSpan {
    first: usize,
    last: usize,
    w_first: u64,
    w_last: u64,
    total_w: u64,
}

#[derive(Clone, Copy)]
struct BilinearTap {
    i0: usize,
    i1: usize,
    w0: u64,
    w1: u64,
}

/// Resizes a packed `C`-channel 8-bit image from `src_w × src_h` to `dst_w × dst_h`.
pub(crate) fn resize<const C: usize>(
    src: &[u8],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> Vec<u8> {
    let sw = src_w as usize;
    let sh = src_h as usize;
    let dw = dst_w as usize;
    let dh = dst_h as usize;

    debug_assert_eq!(src.len(), sw * sh * C);

    if sw == dw && sh == dh {
        return src.to_vec();
    }

    let x_axis = Resample::for_axis(sw, dw);
    let y_axis = Resample::for_axis(sh, dh);

    match (&x_axis, &y_axis) {
        (Resample::Identity, _) => resize_vertical::<C>(src, sw, &y_axis, dh),
        (_, Resample::Identity) => resize_horizontal::<C>(src, sw, sh, &x_axis, dw),
        _ => {
            let horiz = resize_horizontal::<C>(src, sw, sh, &x_axis, dw);
            resize_vertical::<C>(&horiz, dw, &y_axis, dh)
        }
    }
}

fn resize_horizontal<const C: usize>(
    src: &[u8],
    src_w: usize,
    height: usize,
    axis: &Resample,
    dst_w: usize,
) -> Vec<u8> {
    let mut dst = vec![0u8; dst_w * height * C];
    let src_stride = src_w * C;
    let dst_stride = dst_w * C;

    for y in 0..height {
        let src_row = &src[y * src_stride..(y + 1) * src_stride];
        let dst_row = &mut dst[y * dst_stride..(y + 1) * dst_stride];

        match axis {
            Resample::Identity => dst_row.copy_from_slice(src_row),
            Resample::Downscale(spans) => {
                for (dx, span) in spans.iter().enumerate() {
                    let mut acc = [0u64; C];
                    accumulate_pixel::<C>(&mut acc, src_row, span.first, span.w_first);
                    for sx in (span.first + 1)..span.last {
                        accumulate_pixel::<C>(&mut acc, src_row, sx, FIXED_SCALE);
                    }
                    if span.w_last > 0 && span.last < src_w {
                        accumulate_pixel::<C>(&mut acc, src_row, span.last, span.w_last);
                    }

                    let half = span.total_w / AREA_ROUND_DIV;
                    let base = dx * C;
                    for c in 0..C {
                        dst_row[base + c] = ((acc[c] + half) / span.total_w) as u8;
                    }
                }
            }
            Resample::Upscale(taps) => {
                for (dx, tap) in taps.iter().enumerate() {
                    let p0 = tap.i0 * C;
                    let p1 = tap.i1 * C;
                    let base = dx * C;
                    for c in 0..C {
                        let v = u64::from(src_row[p0 + c]) * tap.w0
                            + u64::from(src_row[p1 + c]) * tap.w1;
                        dst_row[base + c] = ((v + BILINEAR_ROUND) >> FIXED_SHIFT) as u8;
                    }
                }
            }
        }
    }

    dst
}

fn resize_vertical<const C: usize>(
    src: &[u8],
    width: usize,
    axis: &Resample,
    dst_h: usize,
) -> Vec<u8> {
    let row_bytes = width * C;
    let src_h = src.len() / row_bytes;
    let mut dst = vec![0u8; row_bytes * dst_h];

    match axis {
        Resample::Identity => dst.copy_from_slice(src),
        Resample::Downscale(spans) => {
            let mut acc = vec![0u64; row_bytes];
            for (dy, span) in spans.iter().enumerate() {
                acc.fill(0);
                accumulate_row(
                    &mut acc,
                    &src[span.first * row_bytes..(span.first + 1) * row_bytes],
                    span.w_first,
                );
                for sy in (span.first + 1)..span.last {
                    accumulate_row(
                        &mut acc,
                        &src[sy * row_bytes..(sy + 1) * row_bytes],
                        FIXED_SCALE,
                    );
                }
                if span.w_last > 0 && span.last < src_h {
                    accumulate_row(
                        &mut acc,
                        &src[span.last * row_bytes..(span.last + 1) * row_bytes],
                        span.w_last,
                    );
                }

                let half = span.total_w / AREA_ROUND_DIV;
                let dst_row = &mut dst[dy * row_bytes..(dy + 1) * row_bytes];
                for (out, &sum) in dst_row.iter_mut().zip(&acc) {
                    *out = ((sum + half) / span.total_w) as u8;
                }
            }
        }
        Resample::Upscale(taps) => {
            for (dy, tap) in taps.iter().enumerate() {
                let row0 = &src[tap.i0 * row_bytes..(tap.i0 + 1) * row_bytes];
                let row1 = &src[tap.i1 * row_bytes..(tap.i1 + 1) * row_bytes];
                let dst_row = &mut dst[dy * row_bytes..(dy + 1) * row_bytes];

                for ((out, &a), &b) in dst_row.iter_mut().zip(row0).zip(row1) {
                    let v = u64::from(a) * tap.w0 + u64::from(b) * tap.w1;
                    *out = ((v + BILINEAR_ROUND) >> FIXED_SHIFT) as u8;
                }
            }
        }
    }

    dst
}

#[inline]
fn accumulate_pixel<const C: usize>(acc: &mut [u64; C], row: &[u8], x: usize, weight: u64) {
    let base = x * C;
    for c in 0..C {
        acc[c] += u64::from(row[base + c]) * weight;
    }
}

#[inline]
fn accumulate_row(acc: &mut [u64], row: &[u8], weight: u64) {
    for (sum, &val) in acc.iter_mut().zip(row) {
        *sum += u64::from(val) * weight;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_solid_color_on_downscale_and_upscale() {
        let rgb = [10u8, 120, 240];
        let src: Vec<u8> = rgb.into_iter().cycle().take(16 * 12 * 3).collect();

        let down = resize::<3>(&src, 16, 12, 5, 4);
        assert_eq!(down.len(), 5 * 4 * 3);
        for &px in down.as_chunks::<3>().0 {
            assert_eq!(px, rgb);
        }

        let up = resize::<3>(&down, 5, 4, 13, 9);
        assert_eq!(up.len(), 13 * 9 * 3);
        for &px in up.as_chunks::<3>().0 {
            assert_eq!(px, rgb);
        }
    }

    #[test]
    fn averages_exact_2x2_block_downscale() {
        let src = vec![
            0, 0, 0, 255, 255, 255, 255, 255, // row 0
            255, 255, 255, 255, 0, 0, 0, 255, // row 1
        ];
        let out = resize::<4>(&src, 2, 2, 1, 1);
        assert_eq!(out, vec![128, 128, 128, 255]);
    }
}

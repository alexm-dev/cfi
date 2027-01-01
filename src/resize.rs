//! Fast fixed-point image resizer (area downscale + bilinear upscale).

const FIXED_SHIFT: u32 = 8;
const FIXED_SCALE: u32 = 1 << FIXED_SHIFT;
const FIXED_MASK: u32 = FIXED_SCALE - 1;
const BILINEAR_ROUND: u32 = FIXED_SCALE / 2;
const RECIP_SHIFT: u32 = 32;
const RECIP_ONE: u64 = 1 << RECIP_SHIFT;
const RECIP_ROUND: u64 = 1 << (RECIP_SHIFT - 1);
const AREA_ROUND_DIV: u64 = 2;
const MAX_CHANNEL: u64 = u8::MAX as u64;

// 256 full-weight interior samples fit in u16 without overflow (255 * 256 = 65_280).
const MAX_U16_INTERIOR: usize = 256;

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
            let src_scaled = (src_len as u64) * u64::from(FIXED_SCALE);
            let dst_u64 = dst_len as u64;

            for d in 0..dst_len {
                let x0 = (d as u64 * src_scaled) / dst_u64;
                let x1 = ((d + 1) as u64 * src_scaled) / dst_u64;
                let first = (x0 >> FIXED_SHIFT) as usize;
                let last = (x1 >> FIXED_SHIFT) as usize;
                let total_w = (x1 - x0).max(1);

                let (w_first, w_last) = if first == last {
                    (total_w as u32, 0)
                } else {
                    (
                        FIXED_SCALE - (x0 as u32 & FIXED_MASK),
                        x1 as u32 & FIXED_MASK,
                    )
                };

                let recip = (RECIP_ONE + total_w / AREA_ROUND_DIV) / total_w;
                spans.push(AreaSpan {
                    first,
                    last: last.min(src_len),
                    w_first,
                    w_last,
                    total_w,
                    recip,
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
                let pos = (d as u64 * max_src as u64 * u64::from(FIXED_SCALE)) / max_dst;
                let i0 = (pos >> FIXED_SHIFT) as usize;
                let i1 = (i0 + 1).min(max_src);
                let w1 = pos as u32 & FIXED_MASK;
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
    w_first: u32,
    w_last: u32,
    total_w: u64,
    recip: u64,
}

#[derive(Clone, Copy)]
struct BilinearTap {
    i0: usize,
    i1: usize,
    w0: u32,
    w1: u32,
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
        (Resample::Downscale(x_spans), Resample::Downscale(y_spans)) => {
            resize_downscale_both::<C>(src, sw, sh, dw, dh, x_spans, y_spans)
        }
        (Resample::Identity, _) => resize_vertical::<C>(src, sw, &y_axis, dh),
        (_, Resample::Identity) => resize_horizontal::<C>(src, sw, sh, &x_axis, dw),
        _ => {
            let horiz = resize_horizontal::<C>(src, sw, sh, &x_axis, dw);
            resize_vertical::<C>(&horiz, dw, &y_axis, dh)
        }
    }
}

fn resize_downscale_both<const C: usize>(
    src: &[u8],
    src_w: usize,
    src_h: usize,
    dst_w: usize,
    dst_h: usize,
    x_spans: &[AreaSpan],
    y_spans: &[AreaSpan],
) -> Vec<u8> {
    let src_stride = src_w * C;
    let dst_stride = dst_w * C;
    let mut row_mid = vec![0u16; src_stride];
    let mut row_u64 = Vec::new();
    let mut row_tmp = vec![0u8; src_stride];
    let mut dst = vec![0u8; dst_stride * dst_h];

    for (dy, yspan) in y_spans.iter().enumerate() {
        downsample_vertical_row(
            src,
            src_stride,
            src_h,
            *yspan,
            &mut row_mid,
            &mut row_u64,
            &mut row_tmp,
        );
        let dst_row = &mut dst[dy * dst_stride..(dy + 1) * dst_stride];
        downsample_horizontal_row::<C>(&row_tmp, src_w, x_spans, dst_row);
    }

    dst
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
                downsample_horizontal_row::<C>(src_row, src_w, spans, dst_row);
            }
            Resample::Upscale(taps) => {
                let src_px = src_row.as_chunks::<C>().0;
                let dst_px = dst_row.as_chunks_mut::<C>().0;
                for (out_px, tap) in dst_px.iter_mut().zip(taps) {
                    let p0 = &src_px[tap.i0];
                    let p1 = &src_px[tap.i1];
                    for c in 0..C {
                        let v = u32::from(p0[c]) * tap.w0 + u32::from(p1[c]) * tap.w1;
                        out_px[c] = ((v + BILINEAR_ROUND) >> FIXED_SHIFT) as u8;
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
            let mut row_mid = vec![0u16; row_bytes];
            let mut row_u64 = Vec::new();
            for (dy, span) in spans.iter().enumerate() {
                let dst_row = &mut dst[dy * row_bytes..(dy + 1) * row_bytes];
                downsample_vertical_row(
                    src,
                    row_bytes,
                    src_h,
                    *span,
                    &mut row_mid,
                    &mut row_u64,
                    dst_row,
                );
            }
        }
        Resample::Upscale(taps) => {
            for (dy, tap) in taps.iter().enumerate() {
                let row0 = &src[tap.i0 * row_bytes..(tap.i0 + 1) * row_bytes];
                let row1 = &src[tap.i1 * row_bytes..(tap.i1 + 1) * row_bytes];
                let dst_row = &mut dst[dy * row_bytes..(dy + 1) * row_bytes];

                for ((out, &a), &b) in dst_row.iter_mut().zip(row0).zip(row1) {
                    let v = u32::from(a) * tap.w0 + u32::from(b) * tap.w1;
                    *out = ((v + BILINEAR_ROUND) >> FIXED_SHIFT) as u8;
                }
            }
        }
    }

    dst
}

#[inline]
fn div_recip(sum: u32, recip: u64) -> u8 {
    ((u64::from(sum) * recip + RECIP_ROUND) >> RECIP_SHIFT).min(MAX_CHANNEL) as u8
}

fn downsample_vertical_row(
    src: &[u8],
    row_bytes: usize,
    src_h: usize,
    span: AreaSpan,
    row_mid: &mut [u16],
    row_u64: &mut Vec<u64>,
    dst_row: &mut [u8],
) {
    let r0 = &src[span.first * row_bytes..(span.first + 1) * row_bytes];
    let interior = span.last.saturating_sub(span.first + 1);
    let has_last = span.w_last > 0 && span.last < src_h;

    if interior == 0 {
        if has_last {
            let rl = &src[span.last * row_bytes..(span.last + 1) * row_bytes];
            for ((out, &a0), &al) in dst_row.iter_mut().zip(r0).zip(rl) {
                let sum = u32::from(a0) * span.w_first + u32::from(al) * span.w_last;
                *out = div_recip(sum, span.recip);
            }
        } else {
            dst_row.copy_from_slice(r0);
        }
        return;
    }

    if interior <= MAX_U16_INTERIOR {
        let r1 = &src[(span.first + 1) * row_bytes..(span.first + 2) * row_bytes];
        for (m, &v) in row_mid.iter_mut().zip(r1) {
            *m = u16::from(v);
        }
        for sy in (span.first + 2)..span.last {
            let row = &src[sy * row_bytes..(sy + 1) * row_bytes];
            for (m, &v) in row_mid.iter_mut().zip(row) {
                *m += u16::from(v);
            }
        }

        if has_last {
            let rl = &src[span.last * row_bytes..(span.last + 1) * row_bytes];
            for (((out, &a0), &m), &al) in dst_row.iter_mut().zip(r0).zip(&*row_mid).zip(rl) {
                let sum = u32::from(a0) * span.w_first
                    + (u32::from(m) << FIXED_SHIFT)
                    + u32::from(al) * span.w_last;
                *out = div_recip(sum, span.recip);
            }
        } else {
            for ((out, &a0), &m) in dst_row.iter_mut().zip(r0).zip(&*row_mid) {
                let sum = u32::from(a0) * span.w_first + (u32::from(m) << FIXED_SHIFT);
                *out = div_recip(sum, span.recip);
            }
        }
        return;
    }

    row_u64.resize(row_bytes, 0);
    let wf = u64::from(span.w_first);
    for (a, &v) in row_u64.iter_mut().zip(r0) {
        *a = u64::from(v) * wf;
    }
    for sy in (span.first + 1)..span.last {
        let row = &src[sy * row_bytes..(sy + 1) * row_bytes];
        for (a, &v) in row_u64.iter_mut().zip(row) {
            *a += u64::from(v) << FIXED_SHIFT;
        }
    }
    if has_last {
        let rl = &src[span.last * row_bytes..(span.last + 1) * row_bytes];
        let wl = u64::from(span.w_last);
        for (a, &v) in row_u64.iter_mut().zip(rl) {
            *a += u64::from(v) * wl;
        }
    }

    let half = span.total_w / AREA_ROUND_DIV;
    for (out, &sum) in dst_row.iter_mut().zip(&*row_u64) {
        *out = ((sum + half) / span.total_w) as u8;
    }
}

fn downsample_horizontal_row<const C: usize>(
    src_row: &[u8],
    src_w: usize,
    spans: &[AreaSpan],
    dst_row: &mut [u8],
) {
    let src_px = src_row.as_chunks::<C>().0;
    let dst_px = dst_row.as_chunks_mut::<C>().0;

    for (out_px, span) in dst_px.iter_mut().zip(spans) {
        let interior = span.last.saturating_sub(span.first + 1);
        let has_last = span.w_last > 0 && span.last < src_w;

        if interior <= MAX_U16_INTERIOR {
            let p0 = &src_px[span.first];
            let mut acc = [0u32; C];
            for c in 0..C {
                acc[c] = u32::from(p0[c]) * span.w_first;
            }
            if interior > 0 {
                let mut mid = [0u32; C];
                for p in &src_px[(span.first + 1)..span.last] {
                    for c in 0..C {
                        mid[c] += u32::from(p[c]);
                    }
                }
                for c in 0..C {
                    acc[c] += mid[c] << FIXED_SHIFT;
                }
            }
            if has_last {
                let pl = &src_px[span.last];
                for c in 0..C {
                    acc[c] += u32::from(pl[c]) * span.w_last;
                }
            }
            for c in 0..C {
                out_px[c] = div_recip(acc[c], span.recip);
            }
        } else {
            let p0 = &src_px[span.first];
            let wf = u64::from(span.w_first);
            let mut acc = [0u64; C];
            for c in 0..C {
                acc[c] = u64::from(p0[c]) * wf;
            }
            for p in &src_px[(span.first + 1)..span.last] {
                for c in 0..C {
                    acc[c] += u64::from(p[c]) << FIXED_SHIFT;
                }
            }
            if has_last {
                let pl = &src_px[span.last];
                let wl = u64::from(span.w_last);
                for c in 0..C {
                    acc[c] += u64::from(pl[c]) * wl;
                }
            }
            let half = span.total_w / AREA_ROUND_DIV;
            for c in 0..C {
                out_px[c] = ((acc[c] + half) / span.total_w) as u8;
            }
        }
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

    #[test]
    fn handles_single_axis_and_mixed_resizes() {
        let rgb = [33u8, 144, 211];
        let src: Vec<u8> = rgb.into_iter().cycle().take(12 * 10 * 3).collect();

        for (dw, dh) in [(4, 10), (12, 3), (20, 4), (4, 18), (12, 10)] {
            let out = resize::<3>(&src, 12, 10, dw, dh);
            assert_eq!(out.len(), (dw * dh * 3) as usize);
            for &px in out.as_chunks::<3>().0 {
                assert_eq!(px, rgb);
            }
        }
    }
}

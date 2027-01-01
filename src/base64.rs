//! Standard base64 encoder.

const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
const PAD: u8 = b'=';

const INPUT_GROUP: usize = 3;
const OUTPUT_GROUP: usize = 4;

const SEXTET_MASK: u32 = 0x3F;
const SHIFT_BYTE_0: u32 = 16;
const SHIFT_BYTE_1: u32 = 8;
const SHIFT_SEXTET_0: u32 = 18;
const SHIFT_SEXTET_1: u32 = 12;
const SHIFT_SEXTET_2: u32 = 6;

/// Returns the base64 byte length for an input.
pub(crate) const fn encoded_len(input_len: usize) -> usize {
    input_len.div_ceil(INPUT_GROUP) * OUTPUT_GROUP
}

/// Appends the base64 encoding of `input` into `out`.
pub(crate) fn encode_into(input: &[u8], out: &mut Vec<u8>) {
    out.reserve(encoded_len(input.len()));

    let (chunks, remainder) = input.as_chunks::<INPUT_GROUP>();

    for chunk in chunks {
        let n = (u32::from(chunk[0]) << SHIFT_BYTE_0)
            | (u32::from(chunk[1]) << SHIFT_BYTE_1)
            | u32::from(chunk[2]);

        out.extend_from_slice(&[
            TABLE[((n >> SHIFT_SEXTET_0) & SEXTET_MASK) as usize],
            TABLE[((n >> SHIFT_SEXTET_1) & SEXTET_MASK) as usize],
            TABLE[((n >> SHIFT_SEXTET_2) & SEXTET_MASK) as usize],
            TABLE[(n & SEXTET_MASK) as usize],
        ]);
    }

    match remainder {
        [b0] => {
            let n = u32::from(*b0) << SHIFT_BYTE_0;
            out.extend_from_slice(&[
                TABLE[((n >> SHIFT_SEXTET_0) & SEXTET_MASK) as usize],
                TABLE[((n >> SHIFT_SEXTET_1) & SEXTET_MASK) as usize],
                PAD,
                PAD,
            ]);
        }
        [b0, b1] => {
            let n = (u32::from(*b0) << SHIFT_BYTE_0) | (u32::from(*b1) << SHIFT_BYTE_1);
            out.extend_from_slice(&[
                TABLE[((n >> SHIFT_SEXTET_0) & SEXTET_MASK) as usize],
                TABLE[((n >> SHIFT_SEXTET_1) & SEXTET_MASK) as usize],
                TABLE[((n >> SHIFT_SEXTET_2) & SEXTET_MASK) as usize],
                PAD,
            ]);
        }
        _ => {}
    }
}

#[cfg(test)]
pub(crate) fn encode(input: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(encoded_len(input.len()));
    encode_into(input, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rfc4648_vectors() {
        let cases: &[(&[u8], &[u8])] = &[
            (b"", b""),
            (b"f", b"Zg=="),
            (b"fo", b"Zm8="),
            (b"foo", b"Zm9v"),
            (b"foob", b"Zm9vYg=="),
            (b"fooba", b"Zm9vYmE="),
            (b"foobar", b"Zm9vYmFy"),
            (&[0x00, 0xFF, 0x80], b"AP+A"),
        ];

        for &(input, expected) in cases {
            assert_eq!(encode(input), expected);
            assert_eq!(encoded_len(input.len()), expected.len());
        }
    }
}

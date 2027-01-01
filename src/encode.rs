//! Encoded pixel-protocol image output and terminal writing helpers.

use std::io::{self, Write};

const ANSI_CSI: &[u8] = b"\x1b[";
const ANSI_SEP: u8 = b';';
const ANSI_CUP_END: u8 = b'H';
const ANSI_CURSOR_OFFSET: u16 = 1;
const CURSOR_PREFIX_CAPACITY: usize = 16;

/// Identifier for a transmitted pixel-protocol image, used to clear it later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageId(u32);

impl ImageId {
    pub(crate) const fn new(id: u32) -> Self {
        Self(id)
    }

    /// Returns the raw numeric image identifier.
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Writes the terminal escape sequence that deletes this image.
    ///
    /// # Errors
    /// Returns [`io::Error`] if writing to `out` fails.
    pub fn clear(self, out: &mut impl Write) -> io::Result<()> {
        crate::protocol::kitty::clear(self, out)
    }
}

/// Protocol-encoded image escape payload ready for direct terminal writing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedImage {
    cols: u16,
    rows: u16,
    id: Option<ImageId>,
    bytes: Vec<u8>,
}

impl EncodedImage {
    pub(crate) fn new(cols: u16, rows: u16, id: Option<ImageId>, bytes: Vec<u8>) -> Self {
        Self {
            cols,
            rows,
            id,
            bytes,
        }
    }

    /// Returns the rendered width in terminal cells.
    pub const fn cols(&self) -> u16 {
        self.cols
    }

    /// Returns the rendered height in terminal cells.
    pub const fn rows(&self) -> u16 {
        self.rows
    }

    /// Returns the protocl image ID.
    pub const fn id(&self) -> Option<ImageId> {
        self.id
    }

    /// Returns the raw protocol escape bytes without cursor positioning.
    pub fn as_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Writes the raw payload bytes at the current cursor position.
    ///
    /// # Errors
    /// Returns [`io::Error`] if writing to `out` fails.
    pub fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        out.write_all(&self.bytes)
    }

    /// Moves the cursor to 0-based `(x, y)` and writes the payload bytes.
    ///
    /// # Errors
    /// Returns [`io::Error`] if writing to `out` fails.
    pub fn write_at(&self, x: u16, y: u16, out: &mut impl Write) -> io::Result<()> {
        let mut prefix = Vec::with_capacity(CURSOR_PREFIX_CAPACITY);
        let row = y.saturating_add(ANSI_CURSOR_OFFSET);
        let col = x.saturating_add(ANSI_CURSOR_OFFSET);
        prefix.extend_from_slice(ANSI_CSI);
        let _ = write!(prefix, "{row}");
        prefix.push(ANSI_SEP);
        let _ = write!(prefix, "{col}");
        prefix.push(ANSI_CUP_END);

        out.write_all(&prefix)?;
        out.write_all(&self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_at_prefixes_one_based_cursor_position() {
        let encoded = EncodedImage::new(2, 1, Some(ImageId::new(7)), b"PAYLOAD".to_vec());
        let mut out = Vec::new();
        encoded.write_at(4, 9, &mut out).unwrap();

        assert_eq!(out, b"\x1b[10;5HPAYLOAD");
    }

    #[test]
    fn clears_kitty_image_by_id() {
        let mut out = Vec::new();
        ImageId::new(42).clear(&mut out).unwrap();
        assert_eq!(
            out,
            b"\x1b_Ga=d,d=i,q=2,i=42\x1b\\\x1b_Ga=d,d=I,q=2,i=42\x1b\\"
        );
    }
}

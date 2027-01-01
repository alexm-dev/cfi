//! Format decoder module
//! Holds the entire formatting reading and detection for an image.
//! [`Format`] as the central enum and its implementation to read the image header either through
//! image bytes, path or from file directly.

use std::fmt;
use std::fs::File;
use std::io::{self, ErrorKind, Read};
use std::path::Path;

const HEADER_BYTES: usize = 12;
const RIFF_HEADER: &[u8] = b"RIFF";
const WEBP_HEADER: &[u8] = b"WEBP";
const WEBP_TAG_OFFSET: usize = 8;
const WEBP_HEADER_LEN: usize = WEBP_TAG_OFFSET + WEBP_HEADER.len();

/// Image formats recognized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(missing_docs)]
#[non_exhaustive]
pub enum Format {
    Png,
    Jpeg,
    WebP,
    Gif,
    Bmp,
    Ico,
    Tiff,
    Qoi,
}

const HEADERS: &[(&[u8], Format)] = &[
    (b"\x89PNG\r\n\x1A\n", Format::Png),
    (&[0xFF, 0xD8, 0xFF], Format::Jpeg),
    (b"GIF87a", Format::Gif),
    (b"GIF89a", Format::Gif),
    (b"BM", Format::Bmp),
    (&[0x00, 0x00, 0x01, 0x00], Format::Ico),
    (b"II\x2A\x00", Format::Tiff),
    (b"MM\x00\x2A", Format::Tiff),
    (b"qoif", Format::Qoi),
];

const EXTENSIONS: &[(&str, Format)] = &[
    ("png", Format::Png),
    ("jpg", Format::Jpeg),
    ("jpeg", Format::Jpeg),
    ("webp", Format::WebP),
    ("gif", Format::Gif),
    ("bmp", Format::Bmp),
    ("ico", Format::Ico),
    ("tif", Format::Tiff),
    ("tiff", Format::Tiff),
    ("qoi", Format::Qoi),
];

impl Format {
    /// Detects an image format from header bytes
    pub fn from_bytes(header: &[u8]) -> Option<Self> {
        if header.starts_with(RIFF_HEADER)
            && header.get(WEBP_TAG_OFFSET..WEBP_HEADER_LEN) == Some(WEBP_HEADER)
        {
            return Some(Self::WebP);
        }

        HEADERS
            .iter()
            .find(|&&(head, _)| header.starts_with(head))
            .map(|&(_, fmt)| fmt)
    }

    /// Guess an image format from a file path extension
    pub fn from_path(path: impl AsRef<Path>) -> Option<Self> {
        let ext = path.as_ref().extension()?.to_str()?;
        EXTENSIONS
            .iter()
            .find(|&&(e, _)| ext.eq_ignore_ascii_case(e))
            .map(|&(_, fmt)| fmt)
    }

    /// Opens `path` and reads it leading header bytes to detect its format.
    ///
    /// # Errors
    /// Returns [`io::Error`] if opening or reading the file fails.
    pub fn from_file(path: impl AsRef<Path>) -> io::Result<Option<Self>> {
        let mut file = File::open(path)?;
        let mut buf = [0u8; HEADER_BYTES];
        let mut n = 0;

        while n < buf.len() {
            match file.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(read) => n += read,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }

        Ok(Self::from_bytes(&buf[..n]))
    }

    /// Feature gating format checker.
    /// Returns `true` if decodoing this format is enabled for the build.
    pub const fn is_supported(self) -> bool {
        match self {
            Self::Png => cfg!(feature = "png"),
            Self::Jpeg => cfg!(feature = "jpeg"),
            Self::WebP => cfg!(feature = "webp"),
            Self::Gif => cfg!(feature = "gif"),
            Self::Bmp => cfg!(feature = "bmp"),
            Self::Ico => cfg!(feature = "ico"),
            Self::Tiff => cfg!(feature = "tiff"),
            Self::Qoi => cfg!(feature = "qoi"),
        }
    }

    /// Returns the display name of the format
    pub const fn name(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::Jpeg => "JPEG",
            Self::WebP => "WebP",
            Self::Gif => "GIF",
            Self::Bmp => "BMP",
            Self::Ico => "ICO",
            Self::Tiff => "TIFF",
            Self::Qoi => "QOI",
        }
    }
}

impl fmt::Display for Format {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

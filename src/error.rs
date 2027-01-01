//! Error types return by cfi

use std::{fmt, io};

/// Convenience result alias
pub type Result<T> = std::result::Result<T, Error>;

/// Error types that can error while rendering, decoing an image.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    /// Underlying I/O error
    Io(io::Error),
    /// Image data could not be decoded
    Decode(String),
    /// Image format is unsupported/unrecognized or is disabled by cargo features.
    UnsupportedFormat,
    /// Active used terminal does not support the supported pixel protocols.
    UnsupportedTerminal,
    /// Target cell dimensions were 0 or overflowed.
    InvalidDimensions {
        /// Invalid width
        width: u32,
        /// Invalid height.
        height: u32,
    },
    /// Raw pixel bufffer length doesnt match the dimensions
    InvalidBufferLen {
        /// expected byte length
        expected: usize,
        /// Actual byte length provided.
        actual: usize,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "I/O error: {e}"),
            Self::Decode(msg) => write!(f, "decode error: {msg}"),
            Self::UnsupportedFormat => f.write_str("unsupported image format"),
            Self::UnsupportedTerminal => {
                f.write_str("terminal does not support any pixel graphics protocol")
            }
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid image dimensions: {width}x{height}")
            }
            Self::InvalidBufferLen { expected, actual } => {
                write!(
                    f,
                    "invalid pixel buffer length: expected {expected} bytes, got {actual}"
                )
            }
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

impl From<io::Error> for Error {
    fn from(err: io::Error) -> Self {
        Self::Io(err)
    }
}

impl From<image::ImageError> for Error {
    fn from(err: image::ImageError) -> Self {
        match err {
            image::ImageError::IoError(e) => Self::Io(e),
            image::ImageError::Unsupported(_) => Self::UnsupportedFormat,
            other => Self::Decode(other.to_string()),
        }
    }
}

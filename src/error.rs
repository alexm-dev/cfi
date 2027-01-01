//! Error types return by cfi

use std::{fmt, io};

/// Convenience result alias
pub type Result<T> = std::result::Result<T, Error>;

// Error types that can error while rendering, decoing an image.
#[derive(Debug)]
#[non_exhaustive]
pub enum Error {
    Io(io::Error),
    Decode(String),
    UnsupportedFormat,
    UnsupportedTerminal,
    InvalidDimensions { width: u32, height: u32 },
    InvalidBufferLen { expected: usize, actual: usize },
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

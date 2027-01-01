//! `cfi` — `cat-for-images`
//!
//! `cfi` is an efficient utility and library for drawing images to the terminal.
//! It is stateless, doesn't create any caches, requires no configuration, and is designed for a
//! low footprint with minimal dependencies.
//! It draws native pixels directly to the terminal without any compositor subprocesses.
//!
//! Supported protocols:
//! * Kitty
//! * Sixel
//! * iTerm2
//!
//! `cfi` can be used as a binary utility and/or as a Rust library to tie image drawing into TUIs.
//!
//! CPU work ([`Image::open`], [`Image::encode`]) is synchronous and `Send + Sync`, producing a
//! raw [`EncodedImage`].
//!
//! # Example: Simple inline draw
//!
//! ```no_run
//! use std::io;
//! use cfi::{Image, Options, Terminal};
//!
//! let term = Terminal::from_env();
//! let img = Image::open("photo.jpg")?;
//! img.draw(&term, &Options::new(), &mut io::stdout().lock())?;
//! # Ok::<(), cfi::Error>(())
//! ```
//!
//! # Cargo features
//! - `formats-common` *(default)*: `png`, `jpeg`, `webp`, `gif`, `bmp`, `ico`.
//! - `formats-all`: `formats-common` plus `tiff` and `qoi`.
//! - `winsize` *(default)*: OS terminal size detection.
//! - `kitty-zlib` *(default)*: fast zlib compression for Kitty protocol.

#![warn(missing_docs)]
#![deny(unsafe_code)]

mod base64;
mod encode;
mod error;
mod format;
mod image;
mod options;
mod protocol;
mod resize;
mod terminal;

pub use encode::{EncodedImage, ImageId};
pub use error::{Error, Result};
pub use format::Format;
pub use image::Image;
pub use options::{Filter, FitMode, Options, Rect, Rgb};
pub use terminal::{Multiplexer, Protocol, Terminal};

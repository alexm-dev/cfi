# Changelog

All the changes made to cfi are documented here

## [0.1.5] - 2027-01-02

#### Multi-image concatenation and stdin piping

### Added
- Support concatenating multiple images (`cfi a.png b.jpg`).
- Support reading image bytes from stdin via `-` or piped input.
- Support `--` end-of-options separator and non-UTF-8 file paths.


---


## [0.1.4] - 2027-01-02

#### Sharper and faster Sixel output

### Fixed
- Fixed consecutive `cfi` runs overwriting previous image output in Kitty.
- Prevented slight image stretching on Kitty when the terminal reports cells size, keeping the image sharp.

### Changed
- Improved sixel color accuracy and enabled dithering in `--fast` mode.
- Sped up Sixel encoding in `--fast` with single band emission and palette lookup.


---


## [0.1.3] - 2027-01-02

#### TUI CLI flags and piped window-size detection

### Added
- Added `--area`, `--cell-px`, `--id`, `--no-compress` and `--detect` CLI flags for positioning TUI rendering.
- Added `Options::with_id` and `Options::with_compression` to the library API.

### Changed
- Window size detection now falls back to `stderr` when `stdout` is piped.
- CLI now checks terminal protocol support before decoding the image.


---


## [0.1.2] - 2027-01-02

#### Faster image resizing

### Changed
- Improved `Filter::Fast` downscaling speed (~1.6-2.2x faster encoding) and reduced peak memory usage by removing the full intermediate buffer.


---


## [0.1.1] - 2027-01-01

#### Kitty protocol image deletion fix

### Fixed
- Kitty `ImageId::clear` now emits `d=i` and `d=I` with `q=2` which now correctly clears the image output.

### Changed
- Release archives now include the version number (`cfi-<version>-<platform>`).


---


## [0.1.0] - 2027-01-01

#### Initial release of `cfi` (cat-for-images), a stateless CLI and Rust library for drawing native pixel images in the terminal.

### Added
- Kitty graphics protocol encoder (RGB `f=24` and RGBA `f=32`, optional `kitty-zlib` compression, quiet mode, image IDs and clearing)
- iTerm2 inline image protocol encoder.
- Sixel encoder in pure `std`
- Format detection from header bytes and file extensions with feature gated decoders (`png`, `jpeg`, `webp`, `gif`, `bmp`, `ico`, `tiff`, `qoi`)
- RGB/RGBA preservation to avoid redundant work on opaque images
- Fixed-point area/bilinear fast resizer (`Filter::Fast`) alongside Lanczos3 (`Filter::Quality`)
- Non-intrusive terminal and multiplexer detection using environment variables and OS window-size queries, with no escape-sequence probing.
- Stateless, `Send + Sync` library API (`Image::encode` -> `EncodedImage` for TUIs, `Image::draw` for inline output)
- Standalone `cfi` CLI.


---

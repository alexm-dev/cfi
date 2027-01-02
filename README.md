# cfi - cat-for-images

<div align="center">

[![Build](https://img.shields.io/github/actions/workflow/status/alexm-dev/cfi/rust.yml?style=flat-square&logo=github&label=Build)](https://github.com/alexm-dev/cfi/actions/workflows/rust.yml)
[![Latest Release](https://img.shields.io/github/v/release/alexm-dev/cfi?style=flat-square&color=8839ef&label=Release)](https://github.com/alexm-dev/cfi/releases)
[![Crates.io](https://img.shields.io/crates/v/cfi?style=flat-square&color=e67e22&logo=rust)](https://crates.io/crates/cfi)
[![Language](https://img.shields.io/github/languages/top/alexm-dev/cfi?style=flat-square&logo=rust&color=%23e67e22&label=Rust)](https://github.com/alexm-dev/cfi)
[![License](https://img.shields.io/badge/License-MIT%20or%20Apache%202.0-blue?style=flat-square)](#license)

</div>
<div align="center">

**A stateless utility and Rust library for drawing images directly in the terminal.**

</div>

`cfi` writes **no** temp files, keeps no cache, requires no configuration and spawns **no** external helper binaries or overlay windows.

## Protocols

| Protocol | Auto-detected terminals                                                                |
|----------|----------------------------------------------------------------------------------------|
| Kitty    | Kitty, Ghostty, WezTerm, Konsole                                                       |
| Sixel    | foot, mlterm, Contour, BlackBox, yaft *(for xterm / Windows Terminal use `-p sixel`)* |
| iTerm2   | iTerm2, mintty, Rio                                                                    |


Unsupported terminals return `Error::UnsupportedTerminal` instead of a blurry fallback.

## Installation

### Cargo

```sh
cargo install cfi
```

### Pre-built binaries

Download the archive for your platform from the [Releases](https://github.com/alexm-dev/cfi/releases) page, verify against `SHA256SUMS.txt`, and place `cfi` (`cfi.exe` on Windows) on your `PATH`.

### From source

```sh
git clone https://github.com/alexm-dev/cfi
cd cfi
cargo build --release
cargo install --path .
```

## CLI

```sh
cfi photo.jpg                               # draw a single image
cfi a.png b.jpg                             # concatenate multiple images
cat photo.png | cfi                         # pipe from stdin (or: cfi < photo.png)
cfi photo.jpg > photo.esc && cat photo.esc  # save terminal output and replay with cat
cfi -p sixel --fast -c 80 -r 24 photo.jpg   # override protocol, filter and size
cfi --fit exact -c 60 -r 20 banner.webp     # fill exact cell dimensions
```

Options:
- `-p, --protocol <kitty|iterm2|sixel>` - override detected protocol
- `-c, --cols <N>` / `-r, --rows <N>` - max dimensions in terminal cells
- `-a, --area <X,Y,COLS,ROWS>` - position inside a 0-based cell rectangle (no trailing newline)
- `--cell-px <WxH>` - override terminal cell size in pixels
- `--id <N>` - explicit non-zero protocol image ID
- `--fit <contain|exact>` - scaling mode (default: `contain`)
- `--fast` - fast area/bilinear resizer
- `--no-compress` - disable protocol payload compression
- `--detect` - print detected protocol and exit

## Library

Simple inline draw:

```rust
use std::io;
use cfi::{Image, Options, Terminal};

let term = Terminal::from_env();
let img = Image::open("photo.jpg")?;

img.draw(&term, &Options::new(), &mut io::stdout().lock())?;
```

Off-thread TUI rendering (`Image::open` and `Image::encode` are synchronous and `Send + Sync`):

```rust
use std::io;
use cfi::{Image, Options, Rect, Terminal};

let term = Terminal::from_env();
let area = Rect::new(2, 1, 60, 20);
let opts = Options::new().with_area(area);

// Worker thread: decode, resize, and encode without terminal I/O.
let encoded = Image::open("photo.jpg")?.encode(&term, &opts)?;

// Render thread: flush after drawing the TUI frame.
let mut out = io::stdout().lock();
encoded.write_at(area.x, area.y, &mut out)?;

// Delete a Kitty image when closing.
// Not needed for Sixel/iTerm2
if let Some(id) = encoded.id() {
    id.clear(&mut out)?;
}
```

## Cargo Features

| Feature | Default | Description |
|---------|---------|-------------|
| `formats-common` | yes | `png`, `jpeg`, `webp`, `gif`, `bmp`, `ico` |
| `formats-all` | no | `formats-common` + `tiff`, `qoi` |
| `winsize` | yes | OS terminal size detection (`rustix` on Unix, `windows-sys` on Windows) |
| `kitty-zlib` | yes | Fast zlib compression (`o=z`) for Kitty payloads (`flate2`) |

Individual format features (`png`, `jpeg`, `webp`, `gif`, `bmp`, `ico`, `tiff`, `qoi`) can be enabled selectively with `default-features = false`.

## License

Dual-licensed under MIT or Apache-2.0.

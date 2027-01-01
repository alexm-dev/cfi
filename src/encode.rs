use std::io::{self, Write};

use crate::options::Rgb;
use crate::terminal::ColorDepth;

const ANSI_RESET: &[u8] = b"\x1b[0m";
const ANSI_FG_DEFAULT: &[u8] = b"\x1b[39m";
const ANSI_BG_DEFAULT: &[u8] = b"\x1b[49m";
const ANSI_FG_RGB_PREFIX: &[u8] = b"\x1b[38;2;";
const ANSI_BG_RGB_PREFIX: &[u8] = b"\x1b[48;2;";
const ANSI_FG_IDX_PREFIX: &[u8] = b"\x1b[38;5;";
const ANSI_BG_IDX_PREFIX: &[u8] = b"\x1b[48;5;";
const ANSI_CSI: &[u8] = b"\x1b[";
const ANSI_SGR_END: u8 = b'm';
const ANSI_CUP_END: u8 = b'H';
const ANSI_SEP: u8 = b';';
const ANSI_NEWLINE: u8 = b'\n';
const ANSI_CURSOR_OFFSET: u16 = 1;

const ESTIMATED_BYTES_PER_CELL: usize = 24;
const ESTIMATED_ROW_OVERHEAD: usize = 16;
const UTF8_CHAR_BUF_LEN: usize = 4;

const ASCII_ZERO: u8 = b'0';
const HUNDREDS: u8 = 100;
const TENS: u8 = 10;

const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
const CUBE_OFFSET: u8 = 16;
const CUBE_R_STRIDE: u8 = 36;
const CUBE_G_STRIDE: u8 = 6;
const CUBE_FIRST_MIDPOINT: u8 = 48;
const CUBE_SECOND_MIDPOINT: u8 = 115;
const CUBE_STEP_BASE: u8 = 35;
const CUBE_STEP: u8 = 40;
const GRAY_OFFSET: u8 = 232;
const GRAY_MIN: u8 = 8;
const GRAY_STEP: u8 = 10;
const GRAY_HALF_STEP: u8 = 5;
const GRAY_MAX_IDX: u8 = 23;
const RGB_CHANNELS: u16 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ImageId(u32);

impl ImageId {
    pub(crate) const fn new(id: u32) -> Self {
        Self(id)
    }

    /// Returns the raw numeric image identifier
    pub const fn get(self) -> u32 {
        self.0
    }

    /// Writes the terminal escape sequence that deletes the image.
    ///
    /// # Errors
    /// Returns [`io::Error`] if writing to `out` fails.
    pub fn clear(self, out: &mut impl Write) -> io::Result<()> {
        crate::protocol::kitty::clear(self, out)
    }
}

/// Terminal character cell produced by cell-based protocol
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cell {
    pub ch: char,
    pub fg: Option<Rgb>,
    pub bg: Option<Rgb>,
}

impl Cell {
    pub const fn new(ch: char, fg: Option<Rgb>, bg: Option<Rgb>) -> Self {
        Self { ch, fg, bg }
    }
}

/// Grid of terminal cells for TUI rendering or ANSI serialization
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellGrid {
    cols: u16,
    rows: u16,
    color_depth: ColorDepth,
    cells: Vec<Cell>,
}

impl CellGrid {
    pub(crate) fn new(cols: u16, rows: u16, color_depth: ColorDepth, cells: Vec<Cell>) -> Self {
        debug_assert_eq!(cells.len(), usize::from(cols) * usize::from(rows));

        Self {
            cols,
            rows,
            color_depth,
            cells,
        }
    }

    pub const fn cols(&self) -> u16 {
        self.cols
    }

    pub const fn rows(&self) -> u16 {
        self.rows
    }

    pub const fn color_depth(&self) -> ColorDepth {
        self.color_depth
    }

    /// Returns all cells in row order
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    /// Returns the cell at 0-based `(col, row)`, if within bounds.
    pub fn get(&self, col: u16, row: u16) -> Option<Cell> {
        if col < self.cols && row < self.rows {
            Some(self.cells[usize::from(row) * usize::from(self.cols) + usize::from(col)])
        } else {
            None
        }
    }

    /// Returns a slice of cells for 0-based `row`, if within bounds.
    pub fn row(&self, row: u16) -> Option<&[Cell]> {
        if row < self.rows {
            let start = usize::from(row) * usize::from(self.cols);
            Some(&self.cells[start..start + usize::from(self.cols)])
        } else {
            None
        }
    }

    /// Writes the grid inline as ANSI-styled rows terminated by newlines.
    ///
    /// # Errors
    /// Returns [`io::Error`] if writing to `out` fails.
    pub fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        let buf = self.serialize(None);
        out.write_all(&buf)
    }

    /// Writes the grid positioned at 0-based terminal coordinates `(x, y)`.
    ///
    /// # Errors
    /// Returns [`io::Error`] if writing to `out` fails.
    pub fn write_at(&self, x: u16, y: u16, out: &mut impl Write) -> io::Result<()> {
        let buf = self.serialize(Some((x, y)));
        out.write_all(&buf)
    }

    fn serialize(&self, origin: Option<(u16, u16)>) -> Vec<u8> {
        let cols = usize::from(self.cols);
        let rows = usize::from(self.rows);
        let capacity = rows * (cols * ESTIMATED_BYTES_PER_CELL + ESTIMATED_ROW_OVERHEAD);
        let mut buf = Vec::with_capacity(capacity);
        let mut ch_buf = [0u8; UTF8_CHAR_BUF_LEN];

        for row_idx in 0..self.rows {
            if let Some((x, y)) = origin {
                push_cursor_pos(&mut buf, x, y.saturating_add(row_idx));
            }

            let mut cur_fg: Option<SgrColor> = None;
            let mut cur_bg: Option<SgrColor> = None;

            if let Some(row) = self.row(row_idx) {
                for cell in row {
                    let fg = cell.fg.map(|rgb| SgrColor::from_rgb(rgb, self.color_depth));
                    let bg = cell.bg.map(|rgb| SgrColor::from_rgb(rgb, self.color_depth));

                    if fg != cur_fg {
                        push_color(&mut buf, fg, true);
                        cur_fg = fg;
                    }
                    if bg != cur_bg {
                        push_color(&mut buf, bg, false);
                        cur_bg = bg;
                    }

                    buf.extend_from_slice(cell.ch.encode_utf8(&mut ch_buf).as_bytes());
                }
            }

            buf.extend_from_slice(ANSI_RESET);
            if origin.is_none() {
                buf.push(ANSI_NEWLINE);
            }
        }

        buf
    }
}

/// Raw escape-sequence payload produced by a pixel-based protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EscapePayload {
    cols: u16,
    rows: u16,
    id: Option<ImageId>,
    bytes: Vec<u8>,
}

impl EscapePayload {
    pub(crate) fn new(cols: u16, rows: u16, id: Option<ImageId>, bytes: Vec<u8>) -> Self {
        Self {
            cols,
            rows,
            id,
            bytes,
        }
    }

    pub const fn cols(&self) -> u16 {
        self.cols
    }

    pub const fn rows(&self) -> u16 {
        self.rows
    }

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
        let mut prefix = Vec::with_capacity(ESTIMATED_ROW_OVERHEAD);
        push_cursor_pos(&mut prefix, x, y);
        out.write_all(&prefix)?;
        out.write_all(&self.bytes)
    }
}

/// Protocol-encoded image ready to render into a TUI buffer or terminal writer.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum EncodedImage {
    /// Cell-based output (`Halfblock`, future `Quadrant`/`Sextant`).
    Cells(CellGrid),
    /// Pixel-protocol escape sequence (`Kitty`, future `Sixel`/`ITerm2`).
    Escape(EscapePayload),
}

impl EncodedImage {
    pub const fn cols(&self) -> u16 {
        match self {
            Self::Cells(grid) => grid.cols(),
            Self::Escape(payload) => payload.cols(),
        }
    }

    pub const fn rows(&self) -> u16 {
        match self {
            Self::Cells(grid) => grid.rows(),
            Self::Escape(payload) => payload.rows(),
        }
    }

    pub const fn id(&self) -> Option<ImageId> {
        match self {
            Self::Cells(_) => None,
            Self::Escape(payload) => payload.id(),
        }
    }

    /// Writes the encoded image inline at the current cursor position.
    ///
    /// # Errors
    /// Returns [`io::Error`] if writing to `out` fails.
    pub fn write_to(&self, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Cells(grid) => grid.write_to(out),
            Self::Escape(payload) => payload.write_to(out),
        }
    }

    /// Writes the encoded image at 0-based terminal coordinates `(x, y)`.
    ///
    /// # Errors
    /// Returns [`io::Error`] if writing to `out` fails.
    pub fn write_at(&self, x: u16, y: u16, out: &mut impl Write) -> io::Result<()> {
        match self {
            Self::Cells(grid) => grid.write_at(x, y, out),
            Self::Escape(payload) => payload.write_at(x, y, out),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SgrColor {
    Rgb(Rgb),
    Indexed(u8),
}

impl SgrColor {
    fn from_rgb(rgb: Rgb, depth: ColorDepth) -> Self {
        match depth {
            ColorDepth::TrueColor => Self::Rgb(rgb),
            ColorDepth::Ansi256 => Self::Indexed(rgb_to_ansi256(rgb)),
        }
    }
}

fn push_color(buf: &mut Vec<u8>, color: Option<SgrColor>, is_fg: bool) {
    match color {
        None => buf.extend_from_slice(if is_fg {
            ANSI_FG_DEFAULT
        } else {
            ANSI_BG_DEFAULT
        }),
        Some(SgrColor::Rgb(rgb)) => {
            buf.extend_from_slice(if is_fg {
                ANSI_FG_RGB_PREFIX
            } else {
                ANSI_BG_RGB_PREFIX
            });
            push_u8(buf, rgb.r);
            buf.push(ANSI_SEP);
            push_u8(buf, rgb.g);
            buf.push(ANSI_SEP);
            push_u8(buf, rgb.b);
            buf.push(ANSI_SGR_END);
        }
        Some(SgrColor::Indexed(idx)) => {
            buf.extend_from_slice(if is_fg {
                ANSI_FG_IDX_PREFIX
            } else {
                ANSI_BG_IDX_PREFIX
            });
            push_u8(buf, idx);
            buf.push(ANSI_SGR_END);
        }
    }
}

fn push_cursor_pos(buf: &mut Vec<u8>, x: u16, y: u16) {
    let row = y.saturating_add(ANSI_CURSOR_OFFSET);
    let col = x.saturating_add(ANSI_CURSOR_OFFSET);
    buf.extend_from_slice(ANSI_CSI);
    let _ = write!(buf, "{row}");
    buf.push(ANSI_SEP);
    let _ = write!(buf, "{col}");
    buf.push(ANSI_CUP_END);
}

fn push_u8(buf: &mut Vec<u8>, n: u8) {
    if n >= HUNDREDS {
        buf.push(ASCII_ZERO + n / HUNDREDS);
        buf.push(ASCII_ZERO + (n / TENS) % TENS);
        buf.push(ASCII_ZERO + n % TENS);
    } else if n >= TENS {
        buf.push(ASCII_ZERO + n / TENS);
        buf.push(ASCII_ZERO + n % TENS);
    } else {
        buf.push(ASCII_ZERO + n);
    }
}

fn nearest_cube_idx(v: u8) -> u8 {
    if v < CUBE_FIRST_MIDPOINT {
        0
    } else if v < CUBE_SECOND_MIDPOINT {
        1
    } else {
        (v - CUBE_STEP_BASE) / CUBE_STEP
    }
}

fn rgb_dist_sq(a: Rgb, b: Rgb) -> i32 {
    let dr = i32::from(a.r) - i32::from(b.r);
    let dg = i32::from(a.g) - i32::from(b.g);
    let db = i32::from(a.b) - i32::from(b.b);
    dr * dr + dg * dg + db * db
}

fn rgb_to_ansi256(rgb: Rgb) -> u8 {
    let ri = nearest_cube_idx(rgb.r);
    let gi = nearest_cube_idx(rgb.g);
    let bi = nearest_cube_idx(rgb.b);
    let cube_rgb = Rgb::new(
        CUBE_LEVELS[usize::from(ri)],
        CUBE_LEVELS[usize::from(gi)],
        CUBE_LEVELS[usize::from(bi)],
    );
    let cube_idx = CUBE_OFFSET + CUBE_R_STRIDE * ri + CUBE_G_STRIDE * gi + bi;

    let avg = ((u16::from(rgb.r) + u16::from(rgb.g) + u16::from(rgb.b)) / RGB_CHANNELS) as u8;
    let gray_step_idx = (avg.saturating_sub(GRAY_MIN).saturating_add(GRAY_HALF_STEP) / GRAY_STEP)
        .min(GRAY_MAX_IDX);
    let gray_val = GRAY_MIN + gray_step_idx * GRAY_STEP;
    let gray_rgb = Rgb::new(gray_val, gray_val, gray_val);

    if rgb_dist_sq(rgb, gray_rgb) < rgb_dist_sq(rgb, cube_rgb) {
        GRAY_OFFSET + gray_step_idx
    } else {
        cube_idx
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_identical_adjacent_sgr() {
        let red = Rgb::new(255, 0, 0);
        let blue = Rgb::new(0, 0, 255);
        let grid = CellGrid::new(
            3,
            1,
            ColorDepth::TrueColor,
            vec![
                Cell::new('▀', Some(red), Some(blue)),
                Cell::new('▀', Some(red), Some(blue)),
                Cell::new('▀', Some(red), None),
            ],
        );

        let mut out = Vec::new();
        grid.write_to(&mut out).unwrap();

        let expected = "\x1b[38;2;255;0;0m\x1b[48;2;0;0;255m▀▀\x1b[49m▀\x1b[0m\n";
        assert_eq!(String::from_utf8(out).unwrap(), expected);
    }

    #[test]
    fn write_at_uses_one_based_cursor_without_newline() {
        let green = Rgb::new(0, 255, 0);
        let grid = CellGrid::new(
            1,
            2,
            ColorDepth::TrueColor,
            vec![
                Cell::new('▀', Some(green), None),
                Cell::new('▀', Some(green), None),
            ],
        );

        let mut out = Vec::new();
        grid.write_at(4, 9, &mut out).unwrap();

        let expected = "\x1b[10;5H\x1b[38;2;0;255;0m▀\x1b[0m\x1b[11;5H\x1b[38;2;0;255;0m▀\x1b[0m";
        assert_eq!(String::from_utf8(out).unwrap(), expected);
    }

    #[test]
    fn maps_rgb_to_ansi256_accurately() {
        assert_eq!(rgb_to_ansi256(Rgb::new(0, 0, 0)), 16);
        assert_eq!(rgb_to_ansi256(Rgb::new(255, 255, 255)), 231);
        assert_eq!(rgb_to_ansi256(Rgb::new(255, 0, 0)), 196);
        assert_eq!(rgb_to_ansi256(Rgb::new(128, 128, 128)), 244);
    }

    #[test]
    fn clears_kitty_image_by_id() {
        let mut out = Vec::new();
        ImageId::new(42).clear(&mut out).unwrap();
        assert_eq!(out, b"\x1b_Ga=d,d=I,i=42\x1b\\");
    }
}

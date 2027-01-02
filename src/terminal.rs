//! Terminal capability and geometry detection from environment variables and OS window size.

use std::{env, fmt};

const DEFAULT_CELL_WIDTH_PX: u16 = 8;
const DEFAULT_CELL_HEIGHT_PX: u16 = 16;
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;
pub(crate) const MIN_DIMENSION: u16 = 1;
// Konsole added Kitty graphics protocol support in 22.04.
const KONSOLE_KITTY_MIN_VERSION: u32 = 220_400;

const ENV_KONSOLE_VERSION: &str = "KONSOLE_VERSION";
const ENV_TERM_PROGRAM: &str = "TERM_PROGRAM";
const ENV_TERM: &str = "TERM";
const ENV_LC_TERMINAL: &str = "LC_TERMINAL";

const MUX_RULES: &[(Multiplexer, &[&str])] = &[
    (Multiplexer::Tmux, &["TMUX"]),
    (Multiplexer::Zellij, &["ZELLIJ", "ZELLIJ_SESSION_NAME"]),
    (Multiplexer::Screen, &["STY"]),
];

const KITTY_ENV_VARS: &[&str] = &[
    "KITTY_WINDOW_ID",
    "GHOSTTY_RESOURCES_DIR",
    "WEZTERM_EXECUTABLE",
];
const KITTY_TERM_PROGRAMS: &[&str] = &["WezTerm", "ghostty"];
const KITTY_TERM_SUBSTRINGS: &[&str] = &["kitty", "ghostty"];

const ITERM2_ENV_VARS: &[&str] = &["ITERM_SESSION_ID"];
const ITERM2_LC_TERMINALS: &[&str] = &["iTerm2"];
const ITERM2_TERM_PROGRAMS: &[&str] = &["iTerm.app", "mintty", "rio"];

const SIXEL_ENV_VARS: &[&str] = &["MLTERM", "CONTOUR_PROFILE"];
const SIXEL_TERM_PROGRAMS: &[&str] = &["contour", "BlackBox"];
const SIXEL_TERM_SUBSTRINGS: &[&str] = &["foot", "mlterm", "yaft"];

const PROTOCOL_NAME_KITTY: &str = "kitty";
const PROTOCOL_NAME_ITERM2: &str = "iterm2";
const PROTOCOL_NAME_SIXEL: &str = "sixel";

const MUX_NAME_TMUX: &str = "tmux";
const MUX_NAME_ZELLIJ: &str = "zellij";
const MUX_NAME_SCREEN: &str = "screen";

/// Native pixel graphics protocol supported by a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Protocol {
    /// Kitty graphics protocol.
    Kitty,
    /// iTerm2 inline image protocol (OSC 1337).
    ITerm2,
    /// Sixel graphics protocol (DCS).
    Sixel,
}

impl Protocol {
    /// Parses a protocol name case-insensitively (`kitty`, `iterm2`, `sixel`).
    pub fn from_name(name: &str) -> Option<Self> {
        if name.eq_ignore_ascii_case(PROTOCOL_NAME_KITTY) {
            Some(Self::Kitty)
        } else if name.eq_ignore_ascii_case(PROTOCOL_NAME_ITERM2) {
            Some(Self::ITerm2)
        } else if name.eq_ignore_ascii_case(PROTOCOL_NAME_SIXEL) {
            Some(Self::Sixel)
        } else {
            None
        }
    }

    /// Returns the lowercase protocol name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Kitty => PROTOCOL_NAME_KITTY,
            Self::ITerm2 => PROTOCOL_NAME_ITERM2,
            Self::Sixel => PROTOCOL_NAME_SIXEL,
        }
    }
}

impl fmt::Display for Protocol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Terminal multiplexer detected from the environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Multiplexer {
    /// tmux terminal multiplexer.
    Tmux,
    /// Zellij terminal workspace.
    Zellij,
    /// GNU Screen multiplexer.
    Screen,
}

impl Multiplexer {
    /// Returns the lowercase multiplexer name.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Tmux => MUX_NAME_TMUX,
            Self::Zellij => MUX_NAME_ZELLIJ,
            Self::Screen => MUX_NAME_SCREEN,
        }
    }
}

impl fmt::Display for Multiplexer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Detected terminal capabilities and cell geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terminal {
    protocol: Option<Protocol>,
    mux: Option<Multiplexer>,
    size_cells: (u16, u16),
    cell_px: (u16, u16),
    cell_px_known: bool,
}

impl Terminal {
    /// Detects terminal capabilities from environment variables and OS window size.
    pub fn from_env() -> Self {
        let mut term = Self::detect_from_lookup(|key| env::var(key).ok());
        term.refresh_size();
        term
    }

    /// Re-queries terminal cell count and pixel dimensions from the OS
    /// (`TIOCGWINSZ` on Unix, Win32 Console API on Windows).
    pub fn refresh_size(&mut self) {
        if let Some(ws) = query_winsize() {
            self.size_cells = (ws.cols, ws.rows);
            if let Some(px) = ws.cell_px {
                self.cell_px = px;
                self.cell_px_known = true;
            }
        }
    }

    /// Overrides the active rendering protocol.
    pub const fn with_protocol(mut self, protocol: Protocol) -> Self {
        self.protocol = Some(protocol);
        self
    }

    /// Overrides cell pixel dimensions `(width, height)`, clamped to at least 1×1.
    pub const fn with_cell_px(mut self, width: u16, height: u16) -> Self {
        let w = if width < MIN_DIMENSION {
            MIN_DIMENSION
        } else {
            width
        };
        let h = if height < MIN_DIMENSION {
            MIN_DIMENSION
        } else {
            height
        };
        self.cell_px = (w, h);
        self.cell_px_known = true;
        self
    }

    /// Overrides terminal dimensions in cells `(cols, rows)`, clamped to at least 1×1.
    pub const fn with_size_cells(mut self, cols: u16, rows: u16) -> Self {
        let c = if cols < MIN_DIMENSION {
            MIN_DIMENSION
        } else {
            cols
        };
        let r = if rows < MIN_DIMENSION {
            MIN_DIMENSION
        } else {
            rows
        };
        self.size_cells = (c, r);
        self
    }

    /// Returns the detected or overridden pixel graphics protocol, if any.
    pub const fn protocol(&self) -> Option<Protocol> {
        self.protocol
    }

    /// Returns `true` if a native pixel graphics protocol is available.
    pub const fn is_supported(&self) -> bool {
        self.protocol.is_some()
    }

    /// Returns the detected terminal multiplexer, if any.
    pub const fn multiplexer(&self) -> Option<Multiplexer> {
        self.mux
    }

    /// Returns the estimated cell dimensions `(width, height)` in pixels.
    pub const fn cell_px(&self) -> (u16, u16) {
        self.cell_px
    }

    pub(crate) const fn cell_px_known(&self) -> bool {
        self.cell_px_known
    }

    /// Returns the terminal dimensions `(cols, rows)` in character cells.
    pub const fn size_cells(&self) -> (u16, u16) {
        self.size_cells
    }

    fn detect_from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let mux = detect_mux(&get);
        let protocol = match mux {
            None => detect_protocol(&get),
            Some(_) => None,
        };

        Self {
            protocol,
            mux,
            size_cells: (DEFAULT_COLS, DEFAULT_ROWS),
            cell_px: (DEFAULT_CELL_WIDTH_PX, DEFAULT_CELL_HEIGHT_PX),
            cell_px_known: false,
        }
    }
}

fn detect_protocol(get: &impl Fn(&str) -> Option<String>) -> Option<Protocol> {
    if supports_kitty(get) {
        return Some(Protocol::Kitty);
    }
    if supports_iterm2(get) {
        return Some(Protocol::ITerm2);
    }
    if supports_sixel(get) {
        return Some(Protocol::Sixel);
    }
    None
}

fn detect_mux(get: &impl Fn(&str) -> Option<String>) -> Option<Multiplexer> {
    MUX_RULES
        .iter()
        .find(|&&(_, keys)| any_env_set(get, keys))
        .map(|&(mux, _)| mux)
}

fn any_env_set(get: &impl Fn(&str) -> Option<String>, keys: &[&str]) -> bool {
    keys.iter().any(|k| get(k).is_some())
}

fn env_in(get: &impl Fn(&str) -> Option<String>, key: &str, values: &[&str]) -> bool {
    get(key).is_some_and(|v| values.iter().any(|&want| v == want))
}

fn env_contains(get: &impl Fn(&str) -> Option<String>, key: &str, needles: &[&str]) -> bool {
    get(key).is_some_and(|v| needles.iter().any(|&n| v.contains(n)))
}

fn konsole_supports_kitty(get: &impl Fn(&str) -> Option<String>) -> bool {
    get(ENV_KONSOLE_VERSION).is_some_and(|ver| {
        ver.parse::<u32>()
            .is_ok_and(|v| v >= KONSOLE_KITTY_MIN_VERSION)
    })
}

fn supports_kitty(get: &impl Fn(&str) -> Option<String>) -> bool {
    any_env_set(get, KITTY_ENV_VARS)
        || env_in(get, ENV_TERM_PROGRAM, KITTY_TERM_PROGRAMS)
        || env_contains(get, ENV_TERM, KITTY_TERM_SUBSTRINGS)
        || konsole_supports_kitty(get)
}

fn supports_iterm2(get: &impl Fn(&str) -> Option<String>) -> bool {
    any_env_set(get, ITERM2_ENV_VARS)
        || env_in(get, ENV_LC_TERMINAL, ITERM2_LC_TERMINALS)
        || env_in(get, ENV_TERM_PROGRAM, ITERM2_TERM_PROGRAMS)
}

fn supports_sixel(get: &impl Fn(&str) -> Option<String>) -> bool {
    any_env_set(get, SIXEL_ENV_VARS)
        || env_in(get, ENV_TERM_PROGRAM, SIXEL_TERM_PROGRAMS)
        || env_contains(get, ENV_TERM, SIXEL_TERM_SUBSTRINGS)
}

#[derive(Debug, PartialEq, Eq)]
struct WinSize {
    cols: u16,
    rows: u16,
    cell_px: Option<(u16, u16)>,
}

#[cfg(any(test, all(unix, feature = "winsize")))]
fn winsize_from_unix(cols: u16, rows: u16, xpixel: u16, ypixel: u16) -> Option<WinSize> {
    if cols == 0 || rows == 0 {
        return None;
    }

    let cell_px = if xpixel > 0 && ypixel > 0 {
        let w = (xpixel / cols).max(MIN_DIMENSION);
        let h = (ypixel / rows).max(MIN_DIMENSION);
        Some((w, h))
    } else {
        None
    };

    Some(WinSize {
        cols,
        rows,
        cell_px,
    })
}

#[cfg(any(test, all(windows, feature = "winsize")))]
fn winsize_from_win32(
    left: i16,
    top: i16,
    right: i16,
    bottom: i16,
    font_x: i16,
    font_y: i16,
) -> Option<WinSize> {
    const INCLUSIVE_SPAN: i32 = 1;

    let cols = u16::try_from(i32::from(right) - i32::from(left) + INCLUSIVE_SPAN).ok()?;
    let rows = u16::try_from(i32::from(bottom) - i32::from(top) + INCLUSIVE_SPAN).ok()?;
    if cols == 0 || rows == 0 {
        return None;
    }

    let cell_px = if font_x > 0 && font_y > 0 {
        Some((font_x as u16, font_y as u16))
    } else {
        None
    };

    Some(WinSize {
        cols,
        rows,
        cell_px,
    })
}

#[cfg(all(unix, feature = "winsize"))]
fn query_winsize() -> Option<WinSize> {
    let ws = rustix::termios::tcgetwinsize(std::io::stdout())
        .ok()
        .or_else(|| rustix::termios::tcgetwinsize(std::io::stderr()).ok())?;
    winsize_from_unix(ws.ws_col, ws.ws_row, ws.ws_xpixel, ws.ws_ypixel)
}

#[allow(unsafe_code)]
#[cfg(all(windows, feature = "winsize"))]
fn query_winsize() -> Option<WinSize> {
    use std::mem::zeroed;

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{
        CONSOLE_FONT_INFOEX, CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo,
        GetCurrentConsoleFontEx, GetStdHandle, STD_ERROR_HANDLE, STD_OUTPUT_HANDLE,
    };

    const WIN32_FALSE: i32 = 0;

    let (handle, info) = [STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
        .into_iter()
        .find_map(|std_id| {
            // SAFETY: GetStdHandle is a read-only lookup of a standard handle.
            let handle = unsafe { GetStdHandle(std_id) };
            if handle.is_null() || handle == INVALID_HANDLE_VALUE {
                return None;
            }
            // SAFETY: CONSOLE_SCREEN_BUFFER_INFO is a plain C struct filled by the OS.
            let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { zeroed() };
            (unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } != WIN32_FALSE)
                .then_some((handle, info))
        })?;

    // SAFETY: CONSOLE_FONT_INFOEX is a plain C struct with cbSize set to its byte size.
    let mut font: CONSOLE_FONT_INFOEX = unsafe { zeroed() };
    font.cbSize = u32::try_from(size_of::<CONSOLE_FONT_INFOEX>()).ok()?;
    let (font_x, font_y) =
        if unsafe { GetCurrentConsoleFontEx(handle, WIN32_FALSE, &mut font) } != WIN32_FALSE {
            (font.dwFontSize.X, font.dwFontSize.Y)
        } else {
            (0, 0)
        };

    let win = info.srWindow;
    winsize_from_win32(win.Left, win.Top, win.Right, win.Bottom, font_x, font_y)
}

#[cfg(not(all(any(unix, windows), feature = "winsize")))]
fn query_winsize() -> Option<WinSize> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn detect(vars: &[(&str, &str)]) -> Terminal {
        Terminal::detect_from_lookup(|key| {
            vars.iter()
                .find(|&&(k, _)| k == key)
                .map(|&(_, v)| v.to_owned())
        })
    }

    #[test]
    fn detects_kitty_terminals_and_konsole_threshold() {
        assert_eq!(
            detect(&[("KITTY_WINDOW_ID", "1")]).protocol(),
            Some(Protocol::Kitty)
        );
        assert_eq!(
            detect(&[("TERM", "xterm-ghostty")]).protocol(),
            Some(Protocol::Kitty)
        );
        assert_eq!(
            detect(&[("TERM_PROGRAM", "WezTerm")]).protocol(),
            Some(Protocol::Kitty)
        );
        assert_eq!(
            detect(&[("KONSOLE_VERSION", "240802")]).protocol(),
            Some(Protocol::Kitty)
        );
        assert_eq!(detect(&[("KONSOLE_VERSION", "211203")]).protocol(), None);
    }

    #[test]
    fn detects_iterm2_and_prefers_kitty_for_wezterm() {
        assert_eq!(
            detect(&[("ITERM_SESSION_ID", "w0t0p0:1234")]).protocol(),
            Some(Protocol::ITerm2)
        );
        assert_eq!(
            detect(&[("LC_TERMINAL", "iTerm2")]).protocol(),
            Some(Protocol::ITerm2)
        );
        assert_eq!(
            detect(&[("TERM_PROGRAM", "mintty")]).protocol(),
            Some(Protocol::ITerm2)
        );
        assert_eq!(
            detect(&[("TERM_PROGRAM", "rio")]).protocol(),
            Some(Protocol::ITerm2)
        );
        assert_eq!(
            detect(&[("TERM_PROGRAM", "WezTerm"), ("LC_TERMINAL", "iTerm2")]).protocol(),
            Some(Protocol::Kitty)
        );
    }

    #[test]
    fn detects_sixel_terminals() {
        assert_eq!(
            detect(&[("TERM", "foot")]).protocol(),
            Some(Protocol::Sixel)
        );
        assert_eq!(
            detect(&[("TERM", "foot-extra")]).protocol(),
            Some(Protocol::Sixel)
        );
        assert_eq!(
            detect(&[("MLTERM", "3.9.3")]).protocol(),
            Some(Protocol::Sixel)
        );
        assert_eq!(
            detect(&[("TERM_PROGRAM", "contour")]).protocol(),
            Some(Protocol::Sixel)
        );
        assert_eq!(
            detect(&[("TERM_PROGRAM", "BlackBox")]).protocol(),
            Some(Protocol::Sixel)
        );
    }

    #[test]
    fn multiplexer_overrides_inherited_terminal_vars() {
        let term = detect(&[("KITTY_WINDOW_ID", "1"), ("TMUX", "/tmp/tmux-1000/default")]);
        assert_eq!(term.multiplexer(), Some(Multiplexer::Tmux));
        assert_eq!(term.protocol(), None);
        assert!(!term.is_supported());

        let alacritty = detect(&[("TERM", "alacritty")]);
        assert_eq!(alacritty.multiplexer(), None);
        assert_eq!(alacritty.protocol(), None);
    }

    #[test]
    fn protocol_name_roundtrip() {
        for proto in [Protocol::Kitty, Protocol::ITerm2, Protocol::Sixel] {
            assert_eq!(Protocol::from_name(proto.name()), Some(proto));
            assert_eq!(
                Protocol::from_name(&proto.to_string().to_uppercase()),
                Some(proto)
            );
        }
        assert_eq!(Protocol::from_name("unknown"), None);
    }

    #[test]
    fn unix_winsize_conversion() {
        assert_eq!(
            winsize_from_unix(120, 40, 960, 640),
            Some(WinSize {
                cols: 120,
                rows: 40,
                cell_px: Some((8, 16)),
            })
        );
        assert_eq!(
            winsize_from_unix(80, 24, 0, 0),
            Some(WinSize {
                cols: 80,
                rows: 24,
                cell_px: None,
            })
        );
        assert_eq!(
            winsize_from_unix(100, 50, 10, 10),
            Some(WinSize {
                cols: 100,
                rows: 50,
                cell_px: Some((MIN_DIMENSION, MIN_DIMENSION)),
            })
        );
        assert_eq!(winsize_from_unix(0, 24, 800, 600), None);
        assert_eq!(winsize_from_unix(80, 0, 800, 600), None);
    }

    #[test]
    fn windows_winsize_conversion() {
        assert_eq!(
            winsize_from_win32(0, 0, 119, 39, 9, 18),
            Some(WinSize {
                cols: 120,
                rows: 40,
                cell_px: Some((9, 18)),
            })
        );
        assert_eq!(
            winsize_from_win32(0, 50, 79, 73, 0, 0),
            Some(WinSize {
                cols: 80,
                rows: 24,
                cell_px: None,
            })
        );
        assert_eq!(winsize_from_win32(10, 0, 5, 20, 8, 16), None);
        assert_eq!(winsize_from_win32(0, 20, 79, 10, 8, 16), None);
    }

    #[cfg(all(unix, feature = "winsize"))]
    #[test]
    fn unix_query_winsize_returns_valid_bounds_or_none() {
        if let Some(ws) = query_winsize() {
            assert!(ws.cols >= MIN_DIMENSION);
            assert!(ws.rows >= MIN_DIMENSION);
            if let Some((w, h)) = ws.cell_px {
                assert!(w >= MIN_DIMENSION);
                assert!(h >= MIN_DIMENSION);
            }
        }

        let term = Terminal::from_env();
        assert!(term.size_cells().0 >= MIN_DIMENSION);
        assert!(term.size_cells().1 >= MIN_DIMENSION);
    }

    #[cfg(all(windows, feature = "winsize"))]
    #[test]
    fn windows_query_winsize_returns_valid_bounds_or_none() {
        if let Some(ws) = query_winsize() {
            assert!(ws.cols >= MIN_DIMENSION);
            assert!(ws.rows >= MIN_DIMENSION);
            if let Some((w, h)) = ws.cell_px {
                assert!(w >= MIN_DIMENSION);
                assert!(h >= MIN_DIMENSION);
            }
        }

        let term = Terminal::from_env();
        assert!(term.size_cells().0 >= MIN_DIMENSION);
        assert!(term.size_cells().1 >= MIN_DIMENSION);
    }
}

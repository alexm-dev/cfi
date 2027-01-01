//! Terminal capability and geometry detection from environment variables and OS window size.

use std::env;

const DEFAULT_CELL_WIDTH_PX: u16 = 8;
const DEFAULT_CELL_HEIGHT_PX: u16 = 16;
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;
pub(crate) const MIN_DIMENSION: u16 = 1;
// Konsole added Kitty graphics protocol support in 22.04.
const KONSOLE_KITTY_MIN_VERSION: u32 = 220_400;

const ENV_TMUX: &str = "TMUX";
const ENV_ZELLIJ: &str = "ZELLIJ";
const ENV_ZELLIJ_SESSION: &str = "ZELLIJ_SESSION_NAME";
const ENV_STY: &str = "STY";
const ENV_KITTY_WINDOW_ID: &str = "KITTY_WINDOW_ID";
const ENV_GHOSTTY_RESOURCES: &str = "GHOSTTY_RESOURCES_DIR";
const ENV_WEZTERM_EXEC: &str = "WEZTERM_EXECUTABLE";
const ENV_KONSOLE_VERSION: &str = "KONSOLE_VERSION";
const ENV_TERM_PROGRAM: &str = "TERM_PROGRAM";
const ENV_TERM: &str = "TERM";

const KITTY_TERM_PROGRAMS: &[&str] = &["WezTerm", "ghostty"];
const KITTY_TERM_SUBSTRINGS: &[&str] = &["kitty", "ghostty"];

/// Native pixel graphics protocol supported by a terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Protocol {
    /// Kitty graphics protocol.
    Kitty,
}

/// Terminal multiplexer detected from the environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Multiplexer {
    None,
    Tmux,
    Zellij,
    Screen,
}

/// Detected terminal capabilities and cell geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terminal {
    protocol: Option<Protocol>,
    mux: Multiplexer,
    size_cells: (u16, u16),
    cell_px: (u16, u16),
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

    pub const fn multiplexer(&self) -> Multiplexer {
        self.mux
    }

    pub const fn cell_px(&self) -> (u16, u16) {
        self.cell_px
    }

    pub const fn size_cells(&self) -> (u16, u16) {
        self.size_cells
    }

    fn detect_from_lookup(get: impl Fn(&str) -> Option<String>) -> Self {
        let mux = detect_mux(&get);
        let protocol = if mux == Multiplexer::None && supports_kitty(&get) {
            Some(Protocol::Kitty)
        } else {
            None
        };

        Self {
            protocol,
            mux,
            size_cells: (DEFAULT_COLS, DEFAULT_ROWS),
            cell_px: (DEFAULT_CELL_WIDTH_PX, DEFAULT_CELL_HEIGHT_PX),
        }
    }
}

fn detect_mux(get: &impl Fn(&str) -> Option<String>) -> Multiplexer {
    if get(ENV_TMUX).is_some() {
        Multiplexer::Tmux
    } else if get(ENV_ZELLIJ).is_some() || get(ENV_ZELLIJ_SESSION).is_some() {
        Multiplexer::Zellij
    } else if get(ENV_STY).is_some() {
        Multiplexer::Screen
    } else {
        Multiplexer::None
    }
}

fn supports_kitty(get: &impl Fn(&str) -> Option<String>) -> bool {
    if get(ENV_KITTY_WINDOW_ID).is_some()
        || get(ENV_GHOSTTY_RESOURCES).is_some()
        || get(ENV_WEZTERM_EXEC).is_some()
    {
        return true;
    }

    if let Some(ver) = get(ENV_KONSOLE_VERSION)
        && ver
            .parse::<u32>()
            .is_ok_and(|v| v >= KONSOLE_KITTY_MIN_VERSION)
    {
        return true;
    }

    if let Some(prog) = get(ENV_TERM_PROGRAM)
        && KITTY_TERM_PROGRAMS.iter().any(|&p| prog == p)
    {
        return true;
    }

    if let Some(term) = get(ENV_TERM)
        && KITTY_TERM_SUBSTRINGS.iter().any(|&s| term.contains(s))
    {
        return true;
    }

    false
}

struct WinSize {
    cols: u16,
    rows: u16,
    cell_px: Option<(u16, u16)>,
}

#[cfg(all(unix, feature = "winsize"))]
fn query_winsize() -> Option<WinSize> {
    let ws = rustix::termios::tcgetwinsize(std::io::stdout()).ok()?;
    if ws.ws_col == 0 || ws.ws_row == 0 {
        return None;
    }

    let cell_px = if ws.ws_xpixel > 0 && ws.ws_ypixel > 0 {
        let w = (ws.ws_xpixel / ws.ws_col).max(MIN_DIMENSION);
        let h = (ws.ws_ypixel / ws.ws_row).max(MIN_DIMENSION);
        Some((w, h))
    } else {
        None
    };

    Some(WinSize {
        cols: ws.ws_col,
        rows: ws.ws_row,
        cell_px,
    })
}

#[allow(unsafe_code)]
#[cfg(all(windows, feature = "winsize"))]
fn query_winsize() -> Option<WinSize> {
    use std::mem::zeroed;

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Console::{
        CONSOLE_FONT_INFOEX, CONSOLE_SCREEN_BUFFER_INFO, GetConsoleScreenBufferInfo,
        GetCurrentConsoleFontEx, GetStdHandle, STD_OUTPUT_HANDLE,
    };

    const WIN32_FALSE: i32 = 0;
    const INCLUSIVE_SPAN: i32 = 1;

    // SAFETY: GetStdHandle is read-only lookup of a process stdout handle
    let handle = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return None;
    }

    // SAFETY: CONSOLE_SCREEN_BUFFER_INFO is plain C struct filled by the OS sys call.
    let mut info: CONSOLE_SCREEN_BUFFER_INFO = unsafe { zeroed() };
    if unsafe { GetConsoleScreenBufferInfo(handle, &mut info) } == WIN32_FALSE {
        return None;
    }

    let win = info.srWindow;
    let cols = u16::try_from(i32::from(win.Right) - i32::from(win.Left) + INCLUSIVE_SPAN).ok()?;
    let rows = u16::try_from(i32::from(win.Bottom) - i32::from(win.Top) + INCLUSIVE_SPAN).ok()?;
    if cols == 0 || rows == 0 {
        return None;
    }

    // SAFETY: CONSOLE_FONT_INFOEX is a plain C struct with cbSize set to its byte size.
    let mut font: CONSOLE_FONT_INFOEX = unsafe { zeroed() };
    font.cbSize = u32::try_from(size_of::<CONSOLE_FONT_INFOEX>()).ok()?;
    let cell_px = if unsafe { GetCurrentConsoleFontEx(handle, WIN32_FALSE, &mut font) }
        != WIN32_FALSE
        && font.dwFontSize.X > 0
        && font.dwFontSize.Y > 0
    {
        Some((font.dwFontSize.X as u16, font.dwFontSize.Y as u16))
    } else {
        None
    };

    Some(WinSize {
        cols,
        rows,
        cell_px,
    })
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
    fn multiplexer_overrides_inherited_terminal_vars() {
        let term = detect(&[("KITTY_WINDOW_ID", "1"), ("TMUX", "/tmp/tmux-1000/default")]);
        assert_eq!(term.multiplexer(), Multiplexer::Tmux);
        assert_eq!(term.protocol(), None);
        assert!(!term.is_supported());

        let alacritty = detect(&[("TERM", "alacritty")]);
        assert_eq!(alacritty.multiplexer(), Multiplexer::None);
        assert_eq!(alacritty.protocol(), None);
    }
}

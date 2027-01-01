//! Terminal capability and geometry detection

use std::env;

const DEFAULT_CELL_WIDTH_PX: u16 = 8;
const DEFAULT_CELL_HEIGHT_PX: u16 = 16;
const DEFAULT_COLS: u16 = 80;
const DEFAULT_ROWS: u16 = 24;
pub(crate) const MIN_DIMENSION: u16 = 1;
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
const ENV_COLORTERM: &str = "COLORTERM";
const ENV_WT_SESSION: &str = "WT_SESSION";

const TRUECOLOR_VALUES: &[&str] = &["truecolor", "24bit"];
const KITTY_TERM_PROGRAMS: &[&str] = &["WezTerm", "ghostty"];
const KITTY_TERM_SUBSTRINGS: &[&str] = &["kitty", "ghostty"];
const TRUECOLOR_TERM_PROGRAMS: &[&str] = &[
    "WezTerm",
    "ghostty",
    "iTerm.app",
    "vscode",
    "Alacritty",
    "contour",
];

const TRUECOLOR_TERM_SUBSTRINGS: &[&str] =
    &["kitty", "ghostty", "alacritty", "foot", "wezterm", "direct"];

/// Terminal graphics protol used for rendering
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Kitty,
    /// Unicode half-block characters with ANSI foreground/background colors.
    Halfblock,
}

/// Color capability used by cell-based protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ColorDepth {
    /// 24-bit RGB SGR sequences.
    TrueColor,
    /// 256-color indexed SGR sequences.
    Ansi256,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terminal {
    protocol: Protocol,
    color_depth: ColorDepth,
    mux: Multiplexer,
    size_cells: (u16, u16),
    cell_px: (u16, u16),
}

impl Terminal {
    pub fn from_env() -> Self {
        let mut term = Self::detect_from_lookup(|key| env::var(key).ok());
        term.refresh_size();
        term
    }

    pub fn refresh_size(&mut self) {
        if let Some(ws) = query_winsize() {
            self.size_cells = (ws.cols, ws.rows);

            if let Some(px) = ws.cell_px {
                self.cell_px = px;
            }
        }
    }

    pub const fn with_protocol(mut self, protocol: Protocol) -> Self {
        self.protocol = protocol;
        self
    }

    pub const fn with_color_depth(mut self, color_depth: ColorDepth) -> Self {
        self.color_depth = color_depth;
        self
    }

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

    pub const fn protocol(&self) -> Protocol {
        self.protocol
    }

    pub const fn color_depth(&self) -> ColorDepth {
        self.color_depth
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
            Protocol::Kitty
        } else {
            Protocol::Halfblock
        };

        let color_depth = detect_color_depth(&get, protocol);

        Self {
            protocol,
            color_depth,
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

fn detect_color_depth(get: &impl Fn(&str) -> Option<String>, protocol: Protocol) -> ColorDepth {
    if protocol == Protocol::Kitty || get(ENV_WT_SESSION).is_some() {
        return ColorDepth::TrueColor;
    }

    if let Some(ct) = get(ENV_COLORTERM)
        && TRUECOLOR_VALUES.iter().any(|&v| ct.eq_ignore_ascii_case(v))
    {
        return ColorDepth::TrueColor;
    }

    if let Some(prog) = get(ENV_TERM_PROGRAM)
        && TRUECOLOR_TERM_PROGRAMS.iter().any(|&p| prog == p)
    {
        return ColorDepth::TrueColor;
    }

    if let Some(term) = get(ENV_TERM)
        && TRUECOLOR_TERM_SUBSTRINGS.iter().any(|&s| term.contains(s))
    {
        return ColorDepth::TrueColor;
    }

    ColorDepth::Ansi256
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

#[cfg(not(all(unix, feature = "winsize")))]
fn query_winsize() -> Option<WinSize> {
    None
}

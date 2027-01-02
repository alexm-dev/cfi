//! Rendering options and layout

/// 8-bit RGB color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red channel (`0..=255`)
    pub r: u8,
    /// Green chanel (`0..=255`)
    pub g: u8,
    /// Blue channel (`0..=255`)
    pub b: u8,
}

impl Rgb {
    /// Creates an RGB color.
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Terminal cell rectangle using 0-based `(x, y)` coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rect {
    /// 0-based column offset from the left side.
    pub x: u16,
    /// 0-based row offster from the top side.
    pub y: u16,
    /// Width in terminal cells.
    pub cols: u16,
    /// Height in terminal cells.
    pub rows: u16,
}

impl Rect {
    /// Creates a cell rectangle at `(x, y)` with size `cols` × `rows`.
    pub const fn new(x: u16, y: u16, cols: u16, rows: u16) -> Self {
        Self { x, y, cols, rows }
    }

    /// Returns `true` if `cols` or `rows` is zero.
    pub const fn is_empty(self) -> bool {
        self.cols == 0 || self.rows == 0
    }
}

/// How an image scales into its target bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum FitMode {
    /// Preserves aspect ratio and fits inside the target bounds.
    #[default]
    Contain,
    /// Stretches to fill the exact target bounds.
    Exact,
}

/// Resampling quality used when resizing or encoding an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum Filter {
    /// Fast area/bilinear resizing and undithered quantization
    #[default]
    Fast,
    /// Lanczos3 resizing and Floyd-Steinberg Sixel dithering.
    Quality,
}

/// Configuration for encoding and placing an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Options {
    area: Option<Rect>,
    max_cells: Option<(u16, u16)>,
    bg: Option<Rgb>,
    fit: FitMode,
    filter: Filter,
    id: Option<u32>,
    compress: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self::new()
    }
}

impl Options {
    /// Creates default rendering options with `FitMode::Contain`, `Filter::Fast`, and compression enabled.
    pub const fn new() -> Self {
        Self {
            area: None,
            max_cells: None,
            bg: None,
            fit: FitMode::Contain,
            filter: Filter::Fast,
            id: None,
            compress: true,
        }
    }

    /// Positions the image inside a terminal cell rectangle, clearing any `max_cells` limit.
    pub const fn with_area(mut self, area: Rect) -> Self {
        self.area = Some(area);
        self.max_cells = None;
        self
    }

    /// Caps inline output to at most `cols` × `rows` cells, clearing any positioned `area`.
    pub const fn with_max_cells(mut self, cols: u16, rows: u16) -> Self {
        self.max_cells = Some((cols, rows));
        self.area = None;
        self
    }

    /// Sets the background color
    pub const fn with_bg(mut self, bg: Rgb) -> Self {
        self.bg = Some(bg);
        self
    }

    /// Sets the image scale into its target bound
    pub const fn with_fit(mut self, fit: FitMode) -> Self {
        self.fit = fit;
        self
    }

    /// Sets the resampling filter used for resizing the image
    pub const fn with_filter(mut self, filter: Filter) -> Self {
        self.filter = filter;
        self
    }

    /// Sets an explicit non-zero protocol image ID (ignored when `0`).
    pub const fn with_id(mut self, id: u32) -> Self {
        self.id = if id == 0 { None } else { Some(id) };
        self
    }

    /// Enables or disables protocol payload compression (enabled by default).
    pub const fn with_compression(mut self, compress: bool) -> Self {
        self.compress = compress;
        self
    }

    /// Returns the positioned terminal rectangle, if set.
    pub const fn area(&self) -> Option<Rect> {
        self.area
    }

    /// Returns the inline `(cols, rows)` cell limit, if set.
    pub const fn max_cells(&self) -> Option<(u16, u16)> {
        self.max_cells
    }

    /// Returns the background color used.
    pub const fn bg(&self) -> Option<Rgb> {
        self.bg
    }

    /// Returns the active scaling mode.
    pub const fn fit(&self) -> FitMode {
        self.fit
    }

    /// Returns the active resamling and encoding quality filter.
    pub const fn filter(&self) -> Filter {
        self.filter
    }

    /// Returns the explicit protocol image ID, if set.
    pub const fn id(&self) -> Option<u32> {
        self.id
    }

    /// Returns `true` if protocol payload compression is enabled.
    pub const fn compression(&self) -> bool {
        self.compress
    }
}

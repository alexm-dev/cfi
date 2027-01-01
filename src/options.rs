//! Rendering options and layout

/// 8bit RGB color
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    /// Creates an RGB color
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

/// Terminal cell rectangle using `(x, y)` coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub cols: u16,
    pub rows: u16,
}

impl Rect {
    /// Creates a cell rectanlge at `(x, y)` with size `cols` * `rows`
    pub const fn new(x: u16, y: u16, cols: u16, rows: u16) -> Self {
        Self { x, y, cols, rows }
    }

    pub const fn is_empty(self) -> bool {
        self.cols == 0 || self.rows == 0
    }
}

/// How an image scales into its bounds
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum FitMode {
    /// Preserves aspect ratio and fits inside the target bound
    #[default]
    Contain,
    /// Strechtes to fill the exact target bounds
    Exact,
}

/// Sampling quality used for resizing an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Filter {
    #[default]
    Fast,
    Quality,
}

/// Configuration for encoding and placing an image
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Options {
    area: Option<Rect>,
    max_cells: Option<(u16, u16)>,
    bg: Option<Rgb>,
    fit: FitMode,
    filter: Filter,
}

impl Options {
    pub const fn new() -> Self {
        Self {
            area: None,
            max_cells: None,
            bg: None,
            fit: FitMode::Contain,
            filter: Filter::Fast,
        }
    }

    /// Positions the image in a terminal based rectangle
    pub const fn with_area(mut self, area: Rect) -> Self {
        self.area = Some(area);
        self
    }

    /// Sets the max inline output to at most `cols` x `rows` cells when `area` is unsed.
    pub const fn with_max_cells(mut self, cols: u16, rows: u16) -> Self {
        self.max_cells = Some((cols, rows));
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

    pub const fn area(&self) -> Option<Rect> {
        self.area
    }

    pub const fn max_cells(&self) -> Option<(u16, u16)> {
        self.max_cells
    }

    pub const fn bg(&self) -> Option<Rgb> {
        self.bg
    }

    pub const fn fit(&self) -> FitMode {
        self.fit
    }

    pub const fn filter(&self) -> Filter {
        self.filter
    }
}

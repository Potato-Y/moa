//! The data the engine, the renderer, and the app shell share.
//!
//! The engine fills a [`Frame`], the renderer only reads it, and neither knows about the other.
//! Pixels are physical pixels. Cell positions count from the top left of the visible grid.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// `0xRRGGBB`
    pub const fn hex(value: u32) -> Self {
        Self::new((value >> 16) as u8, (value >> 8) as u8, value as u8)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Theme {
    pub name: String,
    pub palette: [Rgb; 16],
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    /// Text under a block cursor.
    pub cursor_text: Rgb,
    pub selection_background: Rgb,
    pub selection_foreground: Rgb,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    pub cell_width: u32,
    pub cell_height: u32,
}

/// Everything needed to draw the visible part of one terminal.
#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub cols: u16,
    pub rows: u16,
    pub background: Rgb,
    pub foreground: Rgb,
    /// One entry per visible row.
    pub lines: Vec<Line>,
    pub cursor: Cursor,
    /// In drawing order.
    pub images: Vec<Placement>,
}

#[derive(Clone, Debug, Default)]
pub struct Line {
    /// Changed since the previous frame.
    pub dirty: bool,
    /// One entry per column.
    pub cells: Vec<Cell>,
    /// First and last selected column.
    pub selection: Option<(u16, u16)>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cell {
    pub text: CellText,
    pub width: CellWidth,
    /// Final color: palette, inverse, faint, and invisible are already applied.
    pub fg: Rgb,
    /// `None` shows the frame background.
    pub bg: Option<Rgb>,
    pub bold: bool,
    pub italic: bool,
    pub strikethrough: bool,
    pub overline: bool,
    pub underline: Underline,
    /// `None` uses `fg`.
    pub underline_color: Option<Rgb>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum CellText {
    #[default]
    Empty,
    Char(char),
    /// A character followed by combining marks, joiners, or variation selectors.
    Cluster(Box<str>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CellWidth {
    #[default]
    Narrow,
    /// Covers this column and the next one.
    Wide,
    /// The second column of a wide cell. Draw nothing but the background.
    Spacer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Underline {
    #[default]
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum CursorShape {
    #[default]
    Block,
    HollowBlock,
    Bar,
    Underline,
}

/// The position stays valid while the cursor is hidden. Full-screen programs often hide the
/// cursor, draw their own, and still keep the real one where text goes in, so text input is
/// anchored here either way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub col: u16,
    pub row: u16,
    /// Sits on a wide character.
    pub wide: bool,
    /// The program wants the cursor drawn.
    pub visible: bool,
    /// False when the view is scrolled away from it. `col` and `row` mean nothing then.
    pub in_view: bool,
    pub blinking: bool,
    pub shape: CursorShape,
    /// Set by the program. `None` uses the theme.
    pub color: Option<Rgb>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ImageKey {
    pub id: u32,
    /// Changes whenever the pixels change, so a key always means the same pixels.
    pub generation: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageLayer {
    BelowBackground,
    BelowText,
    AboveText,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub image: ImageKey,
    pub layer: ImageLayer,
    /// Cell of the top left corner. Negative when scrolled partly out of view.
    pub col: i32,
    pub row: i32,
    /// Pixels from the top left of that cell.
    pub offset_x: u32,
    pub offset_y: u32,
    /// Size on screen in pixels.
    pub width: u32,
    pub height: u32,
    /// The part of the image to show, in image pixels.
    pub source: PixelRect,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
}

/// Decoded image, 4 bytes per pixel in RGBA order, alpha not premultiplied.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImagePixels {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Rows of history and screen, and the part of them in view.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrollbar {
    pub total: u64,
    pub offset: u64,
    pub len: u64,
}

/// Text an input method is still composing. It is drawn at the cursor and never sent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Preedit {
    pub text: String,
    /// Caret position in `char`s.
    pub caret: usize,
}

/// Bit values match `GHOSTTY_MODS_*`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods(pub u16);

impl Mods {
    pub const SHIFT: u16 = 1 << 0;
    pub const CTRL: u16 = 1 << 1;
    pub const ALT: u16 = 1 << 2;
    pub const SUPER: u16 = 1 << 3;
    pub const CAPS_LOCK: u16 = 1 << 4;
    pub const NUM_LOCK: u16 = 1 << 5;
    /// The right-hand key is the one held.
    pub const RIGHT_SHIFT: u16 = 1 << 6;
    pub const RIGHT_CTRL: u16 = 1 << 7;
    pub const RIGHT_ALT: u16 = 1 << 8;
    pub const RIGHT_SUPER: u16 = 1 << 9;

    pub const fn has(self, bits: u16) -> bool {
        self.0 & bits == bits
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyAction {
    Press,
    Repeat,
    Release,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyInput {
    pub action: KeyAction,
    pub virtual_key: u16,
    pub scan_code: u16,
    pub extended: bool,
    pub mods: Mods,
    /// What the keyboard layout produced for this press, control characters included.
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    Back,
    Forward,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MouseInput {
    pub action: MouseAction,
    pub button: Option<MouseButton>,
    /// Pixels from the top left of the grid.
    pub x: f32,
    pub y: f32,
    pub mods: Mods,
}

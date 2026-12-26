//! The part of the libghostty-vt 1.1 C API moa uses.
//!
//! `LAYOUTS` and `CONSTANTS` list everything declared here, so a test can hold it against the
//! description the library gives of itself.

#![allow(non_upper_case_globals)]

use std::ffi::{c_char, c_int, c_void};

pub struct Layout {
    pub name: &'static str,
    pub size: usize,
    pub align: usize,
    pub fields: &'static [(&'static str, usize)],
}

macro_rules! structs {
    ($($name:ident { $($field:ident: $type:ty),* $(,)? })*) => {
        $(
            #[repr(C)]
            #[derive(Clone, Copy)]
            pub struct $name { $(pub $field: $type),* }
        )*
        pub const LAYOUTS: &[Layout] = &[$(Layout {
            name: stringify!($name),
            size: size_of::<$name>(),
            align: align_of::<$name>(),
            fields: &[$((stringify!($field), std::mem::offset_of!($name, $field))),*],
        }),*];
    };
}

macro_rules! constants {
    ($($enum:ident { $($name:ident = $value:literal),* $(,)? })*) => {
        $(
            #[allow(non_snake_case)]
            pub mod $enum { $(pub const $name: i32 = $value;)* }
        )*
        /// Enum, name, value.
        pub const CONSTANTS: &[(&str, &str, i32)] =
            &[$($((stringify!($enum), stringify!($name), $value)),*),*];
    };
}

macro_rules! handles {
    ($($name:ident)*) => {
        $(#[repr(C)] pub struct $name { _opaque: [u8; 0] })*
    };
}

handles! {
    Allocator Terminal RenderState RowIterator RowCells ImageIterator KittyGraphics KittyImage
    KeyEncoder KeyEvent MouseEncoder MouseEvent Gesture GestureEvent Formatter
}

structs! {
    GhosttyString { ptr: *const u8, len: usize }
    GhosttyBuffer { ptr: *mut u8, cap: usize, len: usize }
    GhosttyColorRgb { r: u8, g: u8, b: u8 }
    // The value is a union of a palette index and a GhosttyColorRgb, both byte-aligned.
    GhosttyStyleColor { tag: u8, value: [u8; 3] }
    GhosttyStyle {
        fg_color: GhosttyStyleColor,
        bg_color: GhosttyStyleColor,
        underline_color: GhosttyStyleColor,
        flags: u16,
        reserved: u16,
    }
    GhosttyGridRef { node: *mut c_void, x: u16, y: u16 }
    GhosttySelection { start: GhosttyGridRef, end: GhosttyGridRef, rectangle: bool }
    GhosttyPointCoordinate { x: u16, y: u32 }
    GhosttyPointValue { coordinate: GhosttyPointCoordinate, _padding: u64 }
    GhosttyPoint { tag: c_int, value: GhosttyPointValue }
    GhosttySurfacePosition { x: f64, y: f64 }
    GhosttySelectionGestureGeometry {
        columns: u32,
        cell_width: u32,
        padding_left: u32,
        screen_height: u32,
    }
    GhosttyTerminalScrollbar { total: u64, offset: u64, len: u64 }
    GhosttyTerminalScrollViewportValue { delta: isize, _padding: u64 }
    GhosttyTerminalScrollViewport { tag: c_int, value: GhosttyTerminalScrollViewportValue }
    GhosttyTerminalModeConfig { mode: u16, value: bool }
    GhosttySizeReportSize { rows: u16, columns: u16, cell_width: u32, cell_height: u32 }
    GhosttyClipboardContent { mime: GhosttyString, data: GhosttyString }
    GhosttyClipboardWriteReply { size: usize, result: c_int, remember: bool }
    GhosttyClipboardWrite {
        location: c_int,
        contents: *const GhosttyClipboardContent,
        contents_len: usize,
        name: GhosttyString,
        granted: bool,
        can_remember: bool,
        ctx: *const c_void,
        reply: extern "C" fn(*const GhosttyClipboardWrite, *const GhosttyClipboardWriteReply),
    }
    GhosttyWriter {
        write: extern "C" fn(*mut c_void, *const u8, usize) -> bool,
        userdata: *mut c_void,
    }
    GhosttyMimeReader {
        read: extern "C" fn(*mut c_void, GhosttyString, GhosttyWriter) -> bool,
        userdata: *mut c_void,
    }
    GhosttyPaste {
        size: usize,
        location: c_int,
        source: c_int,
        mimes: *const GhosttyString,
        mimes_len: usize,
        reader: GhosttyMimeReader,
        allow_unsafe: bool,
    }
    GhosttyKeyEventWin32 {
        virtual_key: u16,
        scan_code: u16,
        extended: bool,
        has_unicode_char: bool,
        unicode_char: u16,
    }
    GhosttyMousePosition { x: f32, y: f32 }
    GhosttyMouseEncoderSize {
        size: usize,
        screen_width: u32,
        screen_height: u32,
        cell_width: u32,
        cell_height: u32,
        padding_top: u32,
        padding_bottom: u32,
        padding_right: u32,
        padding_left: u32,
    }
    GhosttyRenderStateRowSelection { size: usize, start_x: u16, end_x: u16 }
    GhosttyRenderStateCursor {
        size: usize,
        viewport_has_value: bool,
        viewport_x: u16,
        viewport_y: u16,
        wide_tail: bool,
        visible: bool,
        blinking: bool,
        password_input: bool,
        visual_style: c_int,
    }
    GhosttyRenderStateColors {
        size: usize,
        background: GhosttyColorRgb,
        foreground: GhosttyColorRgb,
        cursor: GhosttyColorRgb,
        cursor_has_value: bool,
        palette: [GhosttyColorRgb; 256],
    }
    GhosttySysImage { width: u32, height: u32, data: *mut u8, data_len: usize }
}

constants! {
    GhosttyResult { SUCCESS = 0, OUT_OF_SPACE = -3, NO_VALUE = -4, REJECTED = -7 }
    GhosttySysOption { DECODE_PNG = 2 }
    GhosttyTerminalOption {
        USERDATA = 1,
        WRITE_PTY = 2,
        BELL = 3,
        XTVERSION = 5,
        TITLE_CHANGED = 6,
        SIZE = 7,
        COLOR_SCHEME = 8,
        COLOR_FOREGROUND = 12,
        COLOR_BACKGROUND = 13,
        COLOR_CURSOR = 14,
        COLOR_PALETTE = 15,
        KITTY_IMAGE_STORAGE_LIMIT = 16,
        KITTY_IMAGE_MEDIUM_FILE = 17,
        KITTY_IMAGE_MEDIUM_TEMP_FILE = 18,
        SELECTION = 22,
        DEFAULT_CURSOR_STYLE = 23,
        DEFAULT_CURSOR_BLINK = 24,
        CLIPBOARD_WRITE = 27,
        SCROLLBACK_MAX_BYTES = 28,
        SCROLLBACK_MAX_LINES = 29,
        DESKTOP_NOTIFICATION = 30,
        MODE_DEFAULT = 34,
        MODE = 35,
        RESIZE_PULL_SCROLLBACK = 41,
        RENDER_HOLD = 42,
    }
    GhosttyTerminalData {
        COLS = 1,
        ACTIVE_SCREEN = 6,
        SCROLLBAR = 9,
        MOUSE_TRACKING = 11,
        TITLE = 12,
        KITTY_GRAPHICS = 30,
        SELECTION = 31,
        MODE = 37,
        MOUSE_SHIFT_CAPTURE = 43,
        MODIFY_OTHER_KEYS_STATE_2 = 44,
    }
    GhosttyTerminalScreen { ALTERNATE = 1 }
    GhosttyTerminalScrollViewportTag { BOTTOM = 1, DELTA = 2, ROW = 3 }
    GhosttyPointTag { VIEWPORT = 1 }
    GhosttyColorScheme { LIGHT = 0, DARK = 1 }
    GhosttyClipboardWriteResult { SUCCESS = 0, UNSUPPORTED = 2 }
    GhosttyPasteSource { CLIPBOARD = 0 }
    GhosttyFocusEvent { GAINED = 0, LOST = 1 }
    GhosttyRenderStateData {
        COLS = 1,
        ROWS = 2,
        DIRTY = 3,
        ROW_ITERATOR = 4,
        CURSOR = 18,
        COLORS = 19,
        IMAGE_ITERATOR = 22,
        IMAGE_PLACEMENTS_GENERATION = 23,
    }
    GhosttyRenderStateDirty { FULL = 2 }
    GhosttyRenderStateRowData { DIRTY = 1, CELLS = 3, SELECTION = 4 }
    GhosttyRenderStateRowCellsData { RAW = 1, STYLE = 2, BG_COLOR = 5, GRAPHEMES_UTF8 = 9 }
    GhosttyRenderStateImageData {
        PROTOCOL = 1,
        IMAGE_ID = 2,
        IMAGE_GENERATION = 3,
        LAYER = 4,
        Z = 5,
        VIEWPORT_COL = 6,
        VIEWPORT_ROW = 7,
        CELL_OFFSET_X = 10,
        CELL_OFFSET_Y = 11,
        PIXEL_WIDTH = 12,
        PIXEL_HEIGHT = 13,
        SOURCE_X = 14,
        SOURCE_Y = 15,
        SOURCE_WIDTH = 16,
        SOURCE_HEIGHT = 17,
    }
    GhosttyImageProtocol { KITTY = 0 }
    GhosttyImageLayer { BELOW_BACKGROUND = 0, BELOW_TEXT = 1, ABOVE_TEXT = 2 }
    GhosttyCursorStyle { BAR = 0, BLOCK = 1, UNDERLINE = 2, BLOCK_HOLLOW = 3 }
    GhosttyCellData { CODEPOINT = 1, CONTENT_TAG = 2, WIDE = 3, HAS_STYLING = 5 }
    GhosttyCellContentTag { CODEPOINT = 0, CODEPOINT_GRAPHEME = 1 }
    GhosttyCellWide { WIDE = 1, SPACER_TAIL = 2 }
    GhosttyStyleColorTag { PALETTE = 1, RGB = 2 }
    GhosttyKittyGraphicsImageData {
        WIDTH = 3,
        HEIGHT = 4,
        FORMAT = 5,
        PIXELS = 7,
        GENERATION = 9,
    }
    GhosttyKittyImageFormat { RGB = 0, RGBA = 1, GRAY_ALPHA = 3, GRAY = 4 }
    GhosttyKeyEncoderOption { WIN32_INPUT = 9 }
    GhosttyKeyAction { RELEASE = 0, PRESS = 1, REPEAT = 2 }
    GhosttyMouseEncoderOption { SIZE = 3, ANY_BUTTON_PRESSED = 4, TRACK_LAST_CELL = 5 }
    GhosttyMouseAction { PRESS = 0, RELEASE = 1, MOTION = 2 }
    GhosttyMouseButton {
        LEFT = 1,
        RIGHT = 2,
        MIDDLE = 3,
        FOUR = 4,
        FIVE = 5,
        SIX = 6,
        SEVEN = 7,
        EIGHT = 8,
        NINE = 9,
    }
    GhosttySelectionGestureEventType { PRESS = 0, RELEASE = 1, DRAG = 2, AUTOSCROLL_TICK = 3 }
    GhosttySelectionGestureEventOption {
        REF = 1,
        POSITION = 2,
        REPEAT_DISTANCE = 3,
        TIME_NS = 4,
        REPEAT_INTERVAL_NS = 5,
        RECTANGLE = 8,
        GEOMETRY = 9,
        VIEWPORT = 10,
    }
    GhosttySelectionGestureData { AUTOSCROLL = 3 }
    GhosttySelectionGestureAutoscroll { NONE = 0 }
    GhosttyFormatterOption { UNWRAP = 2, SELECTION = 4 }
    GhosttyKey {
        UNIDENTIFIED = 0,
        BACKQUOTE = 1,
        BACKSLASH = 2,
        BRACKET_LEFT = 3,
        BRACKET_RIGHT = 4,
        COMMA = 5,
        DIGIT_0 = 6,
        DIGIT_1 = 7,
        EQUAL = 16,
        INTL_BACKSLASH = 17,
        INTL_RO = 18,
        INTL_YEN = 19,
        A = 20,
        MINUS = 46,
        PERIOD = 47,
        QUOTE = 48,
        SEMICOLON = 49,
        SLASH = 50,
        ALT_LEFT = 51,
        ALT_RIGHT = 52,
        BACKSPACE = 53,
        CAPS_LOCK = 54,
        CONTEXT_MENU = 55,
        CONTROL_LEFT = 56,
        CONTROL_RIGHT = 57,
        ENTER = 58,
        META_LEFT = 59,
        META_RIGHT = 60,
        SHIFT_LEFT = 61,
        SHIFT_RIGHT = 62,
        SPACE = 63,
        TAB = 64,
        CONVERT = 65,
        KANA_MODE = 66,
        NON_CONVERT = 67,
        DELETE = 68,
        END = 69,
        HOME = 71,
        INSERT = 72,
        PAGE_DOWN = 73,
        PAGE_UP = 74,
        ARROW_DOWN = 75,
        ARROW_LEFT = 76,
        ARROW_RIGHT = 77,
        ARROW_UP = 78,
        NUM_LOCK = 79,
        NUMPAD_0 = 80,
        NUMPAD_ADD = 90,
        NUMPAD_DECIMAL = 95,
        NUMPAD_DIVIDE = 96,
        NUMPAD_ENTER = 97,
        NUMPAD_MULTIPLY = 104,
        NUMPAD_SUBTRACT = 107,
        NUMPAD_UP = 109,
        NUMPAD_DOWN = 110,
        NUMPAD_RIGHT = 111,
        NUMPAD_LEFT = 112,
        NUMPAD_BEGIN = 113,
        NUMPAD_HOME = 114,
        NUMPAD_END = 115,
        NUMPAD_INSERT = 116,
        NUMPAD_DELETE = 117,
        NUMPAD_PAGE_UP = 118,
        NUMPAD_PAGE_DOWN = 119,
        ESCAPE = 120,
        F1 = 121,
        F11 = 131,
        F12 = 132,
        F13 = 133,
        F24 = 144,
        PRINT_SCREEN = 148,
        SCROLL_LOCK = 149,
        PAUSE = 150,
    }
}

/// `GHOSTTY_STYLE_FLAG_*`
pub mod style_flag {
    pub const BOLD: u16 = 1 << 0;
    pub const ITALIC: u16 = 1 << 1;
    pub const FAINT: u16 = 1 << 2;
    pub const INVERSE: u16 = 1 << 4;
    pub const INVISIBLE: u16 = 1 << 5;
    pub const STRIKETHROUGH: u16 = 1 << 6;
    pub const OVERLINE: u16 = 1 << 7;
    pub const UNDERLINE_SHIFT: u16 = 8;
    pub const UNDERLINE_MASK: u16 = 0x7;
}

/// DEC private mode numbers.
pub mod mode {
    pub const FOCUS_EVENT: u16 = 1004;
    pub const ALTERNATE_SCROLL: u16 = 1007;
    pub const SYNCHRONIZED_OUTPUT: u16 = 2026;
    pub const GRAPHEME_CLUSTER: u16 = 2027;
    pub const REPORT_COLOR_SCHEME: u16 = 2031;
    pub const WIN32_INPUT: u16 = 9001;
}

pub type EventCallback = extern "C" fn(*mut Terminal, *mut c_void);
/// The last argument has the title and the text, which moa does not read.
pub type DesktopNotificationCallback = extern "C" fn(*mut Terminal, *mut c_void, *const c_void);
pub type WritePtyCallback = extern "C" fn(*mut Terminal, *mut c_void, *const u8, usize);
pub type XtversionCallback = extern "C" fn(*mut Terminal, *mut c_void) -> GhosttyString;
pub type SizeCallback =
    extern "C" fn(*mut Terminal, *mut c_void, *mut GhosttySizeReportSize) -> bool;
pub type ColorSchemeCallback = extern "C" fn(*mut Terminal, *mut c_void, *mut c_int) -> bool;
pub type ClipboardWriteCallback =
    extern "C" fn(*mut Terminal, *mut c_void, *const GhosttyClipboardWrite);
pub type RenderHoldCallback = extern "C" fn(*mut Terminal, *mut c_void, bool);
pub type DecodePngCallback =
    extern "C" fn(*mut c_void, *const Allocator, *const u8, usize, *mut GhosttySysImage) -> bool;

unsafe extern "C" {
    pub fn ghostty_type_json() -> *const c_char;
    pub fn ghostty_sys_set(option: c_int, value: *const c_void) -> c_int;
    pub fn ghostty_alloc(allocator: *const Allocator, len: usize) -> *mut u8;
    pub fn ghostty_free(allocator: *const Allocator, ptr: *mut u8, len: usize);

    pub fn ghostty_terminal_new(
        allocator: *const Allocator,
        out: *mut *mut Terminal,
        cols: u16,
        rows: u16,
    ) -> c_int;
    pub fn ghostty_terminal_free(terminal: *mut Terminal);
    pub fn ghostty_terminal_resize(
        terminal: *mut Terminal,
        cols: u16,
        rows: u16,
        cell_width: u32,
        cell_height: u32,
    ) -> c_int;
    pub fn ghostty_terminal_set(
        terminal: *mut Terminal,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub fn ghostty_terminal_get(terminal: *mut Terminal, data: c_int, out: *mut c_void) -> c_int;
    pub fn ghostty_terminal_vt_write(terminal: *mut Terminal, data: *const u8, len: usize);
    pub fn ghostty_terminal_scroll_viewport(
        terminal: *mut Terminal,
        behavior: GhosttyTerminalScrollViewport,
    ) -> c_int;
    pub fn ghostty_terminal_grid_ref(
        terminal: *mut Terminal,
        point: GhosttyPoint,
        out: *mut GhosttyGridRef,
    ) -> c_int;
    pub fn ghostty_terminal_paste(
        terminal: *mut Terminal,
        paste: *const GhosttyPaste,
        out_pasted: *mut bool,
    ) -> c_int;
    pub fn ghostty_terminal_select_all(
        terminal: *mut Terminal,
        out: *mut GhosttySelection,
    ) -> c_int;

    pub fn ghostty_color_palette_default(out: *mut GhosttyColorRgb);
    pub fn ghostty_color_perceived_luminance(color: *const GhosttyColorRgb) -> f64;
    pub fn ghostty_color_scheme_report_encode(
        scheme: c_int,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> c_int;
    pub fn ghostty_focus_encode(
        event: c_int,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> c_int;

    pub fn ghostty_render_state_new(
        allocator: *const Allocator,
        out: *mut *mut RenderState,
    ) -> c_int;
    pub fn ghostty_render_state_free(state: *mut RenderState);
    pub fn ghostty_render_state_update(state: *mut RenderState, terminal: *mut Terminal) -> c_int;
    pub fn ghostty_render_state_clean(state: *mut RenderState) -> c_int;
    pub fn ghostty_render_state_get(
        state: *mut RenderState,
        data: c_int,
        out: *mut c_void,
    ) -> c_int;
    pub fn ghostty_render_state_row_iterator_new(
        allocator: *const Allocator,
        out: *mut *mut RowIterator,
    ) -> c_int;
    pub fn ghostty_render_state_row_iterator_free(iterator: *mut RowIterator);
    pub fn ghostty_render_state_row_iterator_next(iterator: *mut RowIterator) -> bool;
    pub fn ghostty_render_state_row_get(
        iterator: *mut RowIterator,
        data: c_int,
        out: *mut c_void,
    ) -> c_int;
    pub fn ghostty_render_state_row_cells_new(
        allocator: *const Allocator,
        out: *mut *mut RowCells,
    ) -> c_int;
    pub fn ghostty_render_state_row_cells_free(cells: *mut RowCells);
    pub fn ghostty_render_state_row_cells_next(cells: *mut RowCells) -> bool;
    pub fn ghostty_render_state_row_cells_get(
        cells: *mut RowCells,
        data: c_int,
        out: *mut c_void,
    ) -> c_int;
    pub fn ghostty_render_state_image_iterator_new(
        allocator: *const Allocator,
        out: *mut *mut ImageIterator,
    ) -> c_int;
    pub fn ghostty_render_state_image_iterator_free(iterator: *mut ImageIterator);
    pub fn ghostty_render_state_image_iterator_next(iterator: *mut ImageIterator) -> bool;
    pub fn ghostty_render_state_image_get(
        iterator: *mut ImageIterator,
        data: c_int,
        out: *mut c_void,
    ) -> c_int;
    pub fn ghostty_cell_get(cell: u64, data: c_int, out: *mut c_void) -> c_int;

    pub fn ghostty_kitty_graphics_image(graphics: *mut KittyGraphics, id: u32)
    -> *const KittyImage;
    pub fn ghostty_kitty_graphics_image_get(
        image: *const KittyImage,
        data: c_int,
        out: *mut c_void,
    ) -> c_int;
    pub fn ghostty_kitty_graphics_animation_tick(
        graphics: *mut KittyGraphics,
        now_ms: u64,
        next_ms: *mut u64,
    ) -> c_int;

    pub fn ghostty_key_encoder_new(allocator: *const Allocator, out: *mut *mut KeyEncoder)
    -> c_int;
    pub fn ghostty_key_encoder_free(encoder: *mut KeyEncoder);
    pub fn ghostty_key_encoder_set(
        encoder: *mut KeyEncoder,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub fn ghostty_key_encoder_set_from_terminal(
        encoder: *mut KeyEncoder,
        terminal: *mut Terminal,
    ) -> c_int;
    pub fn ghostty_key_encoder_encode(
        encoder: *mut KeyEncoder,
        event: *mut KeyEvent,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> c_int;
    pub fn ghostty_key_event_new(allocator: *const Allocator, out: *mut *mut KeyEvent) -> c_int;
    pub fn ghostty_key_event_free(event: *mut KeyEvent);
    pub fn ghostty_key_event_set_action(event: *mut KeyEvent, action: c_int) -> c_int;
    pub fn ghostty_key_event_set_key(event: *mut KeyEvent, key: c_int) -> c_int;
    pub fn ghostty_key_event_set_mods(event: *mut KeyEvent, mods: u16) -> c_int;
    pub fn ghostty_key_event_set_consumed_mods(event: *mut KeyEvent, mods: u16) -> c_int;
    pub fn ghostty_key_event_set_utf8(event: *mut KeyEvent, utf8: GhosttyString) -> c_int;
    pub fn ghostty_key_event_set_unshifted_codepoint(event: *mut KeyEvent, codepoint: u32)
    -> c_int;
    pub fn ghostty_key_event_set_win32(event: *mut KeyEvent, win32: GhosttyKeyEventWin32) -> c_int;

    pub fn ghostty_mouse_encoder_new(
        allocator: *const Allocator,
        out: *mut *mut MouseEncoder,
    ) -> c_int;
    pub fn ghostty_mouse_encoder_free(encoder: *mut MouseEncoder);
    pub fn ghostty_mouse_encoder_set(
        encoder: *mut MouseEncoder,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub fn ghostty_mouse_encoder_set_from_terminal(
        encoder: *mut MouseEncoder,
        terminal: *mut Terminal,
    ) -> c_int;
    pub fn ghostty_mouse_encoder_encode(
        encoder: *mut MouseEncoder,
        event: *mut MouseEvent,
        buf: *mut u8,
        buf_len: usize,
        out_written: *mut usize,
    ) -> c_int;
    pub fn ghostty_mouse_event_new(allocator: *const Allocator, out: *mut *mut MouseEvent)
    -> c_int;
    pub fn ghostty_mouse_event_free(event: *mut MouseEvent);
    pub fn ghostty_mouse_event_set_action(event: *mut MouseEvent, action: c_int) -> c_int;
    pub fn ghostty_mouse_event_set_button(event: *mut MouseEvent, button: c_int) -> c_int;
    pub fn ghostty_mouse_event_clear_button(event: *mut MouseEvent) -> c_int;
    pub fn ghostty_mouse_event_set_mods(event: *mut MouseEvent, mods: u16) -> c_int;
    pub fn ghostty_mouse_event_set_position(
        event: *mut MouseEvent,
        position: GhosttyMousePosition,
    ) -> c_int;

    pub fn ghostty_selection_gesture_new(
        allocator: *const Allocator,
        out: *mut *mut Gesture,
    ) -> c_int;
    pub fn ghostty_selection_gesture_free(gesture: *mut Gesture, terminal: *mut Terminal);
    pub fn ghostty_selection_gesture_event_new(
        allocator: *const Allocator,
        out: *mut *mut GestureEvent,
        kind: c_int,
    ) -> c_int;
    pub fn ghostty_selection_gesture_event_free(event: *mut GestureEvent);
    pub fn ghostty_selection_gesture_event_set(
        event: *mut GestureEvent,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub fn ghostty_selection_gesture_event(
        gesture: *mut Gesture,
        terminal: *mut Terminal,
        event: *mut GestureEvent,
        out: *mut GhosttySelection,
    ) -> c_int;
    pub fn ghostty_selection_gesture_get(
        gesture: *mut Gesture,
        terminal: *mut Terminal,
        data: c_int,
        out: *mut c_void,
    ) -> c_int;

    pub fn ghostty_formatter_terminal_new(
        allocator: *const Allocator,
        out: *mut *mut Formatter,
        terminal: *mut Terminal,
    ) -> c_int;
    pub fn ghostty_formatter_free(formatter: *mut Formatter);
    pub fn ghostty_formatter_set(
        formatter: *mut Formatter,
        option: c_int,
        value: *const c_void,
    ) -> c_int;
    pub fn ghostty_formatter_format_alloc(
        formatter: *mut Formatter,
        allocator: *const Allocator,
        out_ptr: *mut *mut u8,
        out_len: *mut usize,
    ) -> c_int;
}

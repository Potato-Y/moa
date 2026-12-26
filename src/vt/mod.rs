//! One terminal: libghostty-vt behind a safe interface.
//!
//! Everything the terminal wants to say to the program, from a key press to the answer to a query,
//! leaves through one channel. Each message is a complete input, so nothing can land inside it.

pub mod ffi;
mod frame;
mod image;
mod input;
mod select;
#[cfg(test)]
mod tests;

use crate::model::{CursorShape, Frame, GridSize, Rgb, Scrollbar, Theme};
use ffi::*;
use std::{
    ffi::{c_int, c_void},
    ptr,
    sync::{LazyLock, Once, mpsc::Sender},
    time::{Duration, Instant},
};

pub use input::Paste;

/// What moa calls itself to programs, because they draw pictures only in terminals whose name they
/// know, and the engine is Ghostty's. The version is the Ghostty release that the engine contains,
/// so it changes together with the engine in `scripts/setup.ps1`.
pub(crate) const TERM_PROGRAM: &str = "ghostty";
pub(crate) const TERM_PROGRAM_VERSION: &str = "1.4.0";

const IMAGE_STORAGE_BYTES: u64 = 256 * 1024 * 1024;

/// What a program asked for that only the app can do.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Requests {
    pub title_changed: bool,
    /// The program rang the bell or sent a desktop notification.
    pub bell: bool,
    /// The latest text a program copied. Empty text clears the clipboard.
    pub clipboard: Option<String>,
}

pub struct Terminal {
    raw: *mut ffi::Terminal,
    host: *mut Host,
    output: Sender<Vec<u8>>,
    size: GridSize,
    theme_cursor: Rgb,
    created: Instant,
    frame: Frame,
    images_generation: u64,
    rows: *mut RowIterator,
    cells: *mut RowCells,
    images: *mut ImageIterator,
    key_encoder: *mut KeyEncoder,
    key_event: *mut KeyEvent,
    mouse_encoder: *mut MouseEncoder,
    mouse_event: *mut MouseEvent,
    last_mouse_report: Vec<u8>,
    gesture: select::Gesture,
}

/// What the library's callbacks work on. They run inside library calls that `Terminal` makes, so
/// this lives apart from it and is only touched while no such call is running.
struct Host {
    render: *mut RenderState,
    /// Bytes for the program, collected during one library call.
    outgoing: Vec<u8>,
    requests: Requests,
    size: GridSize,
    dark: bool,
    hold_started: Option<Instant>,
}

impl GridSize {
    /// The library rejects a grid without cells, and a cell without pixels hides every image.
    pub(crate) fn usable(self) -> Self {
        Self {
            // A pseudoconsole takes signed 16-bit sizes.
            cols: self.cols.clamp(1, i16::MAX as u16),
            rows: self.rows.clamp(1, i16::MAX as u16),
            cell_width: self.cell_width.max(1),
            cell_height: self.cell_height.max(1),
        }
    }
}

impl Terminal {
    pub fn new(size: GridSize, theme: &Theme, scrollback: u32, output: Sender<Vec<u8>>) -> Self {
        static PNG_DECODER: Once = Once::new();
        PNG_DECODER.call_once(|| {
            let decode: DecodePngCallback = image::decode_png;
            check(unsafe { ghostty_sys_set(GhosttySysOption::DECODE_PNG, decode as _) });
        });

        let size = size.usable();
        let raw =
            create(|out| unsafe { ghostty_terminal_new(ptr::null(), out, size.cols, size.rows) });
        let host = Box::into_raw(Box::new(Host {
            render: create(|out| unsafe { ghostty_render_state_new(ptr::null(), out) }),
            outgoing: Vec::new(),
            requests: Requests::default(),
            size,
            dark: true,
            hold_started: None,
        }));
        let mut terminal = Self {
            raw,
            host,
            output,
            size,
            theme_cursor: theme.cursor,
            created: Instant::now(),
            frame: Frame::default(),
            images_generation: 0,
            rows: create(|out| unsafe { ghostty_render_state_row_iterator_new(ptr::null(), out) }),
            cells: create(|out| unsafe { ghostty_render_state_row_cells_new(ptr::null(), out) }),
            images: create(|out| unsafe {
                ghostty_render_state_image_iterator_new(ptr::null(), out)
            }),
            key_encoder: create(|out| unsafe { ghostty_key_encoder_new(ptr::null(), out) }),
            key_event: create(|out| unsafe { ghostty_key_event_new(ptr::null(), out) }),
            mouse_encoder: create(|out| unsafe { ghostty_mouse_encoder_new(ptr::null(), out) }),
            mouse_event: create(|out| unsafe { ghostty_mouse_event_new(ptr::null(), out) }),
            last_mouse_report: Vec::new(),
            gesture: select::Gesture::new(),
        };

        terminal.set_pointer(GhosttyTerminalOption::USERDATA, host as _);
        terminal.set_pointer(
            GhosttyTerminalOption::WRITE_PTY,
            on_write_pty as WritePtyCallback as _,
        );
        terminal.set_pointer(GhosttyTerminalOption::BELL, on_bell as EventCallback as _);
        terminal.set_pointer(
            GhosttyTerminalOption::DESKTOP_NOTIFICATION,
            on_desktop_notification as DesktopNotificationCallback as _,
        );
        terminal.set_pointer(
            GhosttyTerminalOption::TITLE_CHANGED,
            on_title_changed as EventCallback as _,
        );
        terminal.set_pointer(
            GhosttyTerminalOption::XTVERSION,
            on_xtversion as XtversionCallback as _,
        );
        terminal.set_pointer(GhosttyTerminalOption::SIZE, on_size as SizeCallback as _);
        terminal.set_pointer(
            GhosttyTerminalOption::COLOR_SCHEME,
            on_color_scheme as ColorSchemeCallback as _,
        );
        terminal.set_pointer(
            GhosttyTerminalOption::CLIPBOARD_WRITE,
            on_clipboard_write as ClipboardWriteCallback as _,
        );
        terminal.set_pointer(
            GhosttyTerminalOption::RENDER_HOLD,
            on_render_hold as RenderHoldCallback as _,
        );

        // ConPTY keeps its own screen without scrollback, and cannot pull lines back either.
        terminal.set(GhosttyTerminalOption::RESIZE_PULL_SCROLLBACK, &false);
        // ConPTY measures text by grapheme cluster, and both sides have to agree on widths.
        terminal.set(
            GhosttyTerminalOption::MODE_DEFAULT,
            &GhosttyTerminalModeConfig {
                mode: mode::GRAPHEME_CLUSTER,
                value: true,
            },
        );
        terminal.set(
            GhosttyTerminalOption::KITTY_IMAGE_STORAGE_LIMIT,
            &IMAGE_STORAGE_BYTES,
        );
        terminal.set(GhosttyTerminalOption::KITTY_IMAGE_MEDIUM_FILE, &true);
        if let Some(folder) = std::env::temp_dir().to_str() {
            terminal.set(
                GhosttyTerminalOption::KITTY_IMAGE_MEDIUM_TEMP_FILE,
                &GhosttyString::from(folder),
            );
        }
        check(unsafe {
            ghostty_mouse_encoder_set(
                terminal.mouse_encoder,
                GhosttyMouseEncoderOption::TRACK_LAST_CELL,
                address(&true),
            )
        });
        terminal.set_scrollback(scrollback);
        terminal.apply_theme(theme);
        terminal.resize(size);
        terminal
    }

    /// Feeds program output, then sends the answers it called for.
    pub(crate) fn write(&mut self, data: &[u8]) {
        unsafe { ghostty_terminal_vt_write(self.raw, data.as_ptr(), data.len()) };
        // Programs can ask for 80 or 132 columns. The window decides, and everything here counts on
        // the grid having its size.
        if self.get(GhosttyTerminalData::COLS) != Some(self.size.cols) {
            self.resize(self.size);
        }
        self.send_outgoing();
    }

    pub(crate) fn resize(&mut self, size: GridSize) {
        self.size = size.usable();
        self.host().size = self.size;
        check(unsafe {
            ghostty_terminal_resize(
                self.raw,
                self.size.cols,
                self.size.rows,
                self.size.cell_width,
                self.size.cell_height,
            )
        });
        self.send_outgoing();
    }

    /// Changes the default colors, and tells the program if it asked to hear about that.
    pub fn set_theme(&mut self, theme: &Theme) {
        self.apply_theme(theme);
        if self.mode(mode::REPORT_COLOR_SCHEME) {
            let scheme = color_scheme(self.host().dark);
            self.send_encoded(|buf, len, written| unsafe {
                ghostty_color_scheme_report_encode(scheme, buf, len, written)
            });
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        let mut palette = [GhosttyColorRgb::from(Rgb::default()); 256];
        unsafe { ghostty_color_palette_default(palette.as_mut_ptr()) };
        for (entry, color) in palette.iter_mut().zip(theme.palette) {
            *entry = color.into();
        }
        let background = GhosttyColorRgb::from(theme.background);
        self.set(GhosttyTerminalOption::COLOR_PALETTE, &palette);
        self.set(GhosttyTerminalOption::COLOR_BACKGROUND, &background);
        self.set(
            GhosttyTerminalOption::COLOR_FOREGROUND,
            &GhosttyColorRgb::from(theme.foreground),
        );
        self.set(
            GhosttyTerminalOption::COLOR_CURSOR,
            &GhosttyColorRgb::from(theme.cursor),
        );
        self.theme_cursor = theme.cursor;
        self.host().dark = unsafe { ghostty_color_perceived_luminance(&background) } <= 0.5;
    }

    /// The library keeps whole pages, so slightly more than `lines` stay available.
    pub fn set_scrollback(&mut self, lines: u32) {
        let max_bytes = if lines == 0 { 0 } else { usize::MAX };
        self.set(
            GhosttyTerminalOption::SCROLLBACK_MAX_LINES,
            &(lines as usize),
        );
        self.set(GhosttyTerminalOption::SCROLLBACK_MAX_BYTES, &max_bytes);
    }

    /// The cursor until the program asks for another one.
    pub fn set_cursor(&mut self, shape: CursorShape, blink: bool) {
        let style = match shape {
            CursorShape::Block => GhosttyCursorStyle::BLOCK,
            CursorShape::HollowBlock => GhosttyCursorStyle::BLOCK_HOLLOW,
            CursorShape::Bar => GhosttyCursorStyle::BAR,
            CursorShape::Underline => GhosttyCursorStyle::UNDERLINE,
        };
        self.set(GhosttyTerminalOption::DEFAULT_CURSOR_STYLE, &style);
        self.set(GhosttyTerminalOption::DEFAULT_CURSOR_BLINK, &blink);
    }

    pub fn title(&self) -> &str {
        let title: GhosttyString = self
            .get(GhosttyTerminalData::TITLE)
            .unwrap_or(GhosttyString::from(""));
        str::from_utf8(unsafe { title.bytes() }).unwrap_or_default()
    }

    pub(crate) fn take_requests(&mut self) -> Requests {
        std::mem::take(&mut self.host().requests)
    }

    /// Negative scrolls up, into history.
    pub fn scroll_lines(&mut self, lines: isize) {
        self.scroll(GhosttyTerminalScrollViewportTag::DELTA, lines);
    }

    pub fn scroll_to_bottom(&mut self) {
        self.scroll(GhosttyTerminalScrollViewportTag::BOTTOM, 0);
    }

    /// Takes the same row numbers as [`Scrollbar::offset`].
    pub fn scroll_to_offset(&mut self, offset: u64) {
        // The row shares its place in the union with the delta.
        self.scroll(GhosttyTerminalScrollViewportTag::ROW, offset as isize);
    }

    fn scroll(&mut self, tag: c_int, delta: isize) {
        let value = GhosttyTerminalScrollViewportValue { delta, _padding: 0 };
        check(unsafe {
            ghostty_terminal_scroll_viewport(self.raw, GhosttyTerminalScrollViewport { tag, value })
        });
    }

    pub fn scrollbar(&self) -> Scrollbar {
        let bar: GhosttyTerminalScrollbar = self
            .get(GhosttyTerminalData::SCROLLBAR)
            .expect("a terminal always has a scrollbar");
        Scrollbar {
            total: bar.total,
            offset: bar.offset,
            len: bar.len,
        }
    }

    fn mode(&self, mode: u16) -> bool {
        let mut config = GhosttyTerminalModeConfig { mode, value: false };
        let out = &raw mut config;
        check(unsafe { ghostty_terminal_get(self.raw, GhosttyTerminalData::MODE, out.cast()) });
        config.value
    }

    fn set<T>(&mut self, option: c_int, value: &T) {
        self.set_pointer(option, address(value));
    }

    fn set_pointer(&mut self, option: c_int, value: *const c_void) {
        check(unsafe { ghostty_terminal_set(self.raw, option, value) });
    }

    /// `T` has to be the output type the header names for `data`.
    fn get<T>(&self, data: c_int) -> Option<T> {
        read(|out| unsafe { ghostty_terminal_get(self.raw, data, out) })
    }

    fn host(&mut self) -> &mut Host {
        unsafe { &mut *self.host }
    }

    fn send(&self, message: Vec<u8>) {
        // Only fails once the program is gone, and then nobody is left to read it.
        let _ = self.output.send(message);
    }

    fn send_outgoing(&mut self) {
        let message = std::mem::take(&mut self.host().outgoing);
        if !message.is_empty() {
            self.send(message);
        }
    }

    /// Sends what one of the library's encoders produces. False if that is nothing.
    fn send_encoded(&self, encode: impl Fn(*mut u8, usize, *mut usize) -> c_int) -> bool {
        let message = encoded(encode);
        let any = !message.is_empty();
        if any {
            self.send(message);
        }
        any
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        unsafe {
            self.gesture.free(self.raw);
            ghostty_mouse_event_free(self.mouse_event);
            ghostty_mouse_encoder_free(self.mouse_encoder);
            ghostty_key_event_free(self.key_event);
            ghostty_key_encoder_free(self.key_encoder);
            ghostty_render_state_image_iterator_free(self.images);
            ghostty_render_state_row_cells_free(self.cells);
            ghostty_render_state_row_iterator_free(self.rows);
            ghostty_terminal_free(self.raw);
            let host = Box::from_raw(self.host);
            ghostty_render_state_free(host.render);
        }
    }
}

extern "C" fn on_write_pty(_: *mut ffi::Terminal, host: *mut c_void, data: *const u8, len: usize) {
    let bytes = GhosttyString { ptr: data, len };
    unsafe {
        let host = &mut *host.cast::<Host>();
        host.outgoing.extend_from_slice(bytes.bytes());
    }
}

extern "C" fn on_bell(_: *mut ffi::Terminal, host: *mut c_void) {
    unsafe { (*host.cast::<Host>()).requests.bell = true };
}

/// Agents notify a terminal they know by name where they ring the bell of others.
extern "C" fn on_desktop_notification(
    terminal: *mut ffi::Terminal,
    host: *mut c_void,
    _: *const c_void,
) {
    on_bell(terminal, host);
}

extern "C" fn on_title_changed(_: *mut ffi::Terminal, host: *mut c_void) {
    unsafe { (*host.cast::<Host>()).requests.title_changed = true };
}

extern "C" fn on_xtversion(_: *mut ffi::Terminal, _: *mut c_void) -> GhosttyString {
    static ANSWER: LazyLock<String> =
        LazyLock::new(|| format!("{TERM_PROGRAM} {TERM_PROGRAM_VERSION}"));
    ANSWER.as_str().into()
}

extern "C" fn on_size(
    _: *mut ffi::Terminal,
    host: *mut c_void,
    out: *mut GhosttySizeReportSize,
) -> bool {
    unsafe {
        let size = (*host.cast::<Host>()).size;
        *out = GhosttySizeReportSize {
            rows: size.rows,
            columns: size.cols,
            cell_width: size.cell_width,
            cell_height: size.cell_height,
        };
    }
    true
}

extern "C" fn on_color_scheme(_: *mut ffi::Terminal, host: *mut c_void, out: *mut c_int) -> bool {
    unsafe { *out = color_scheme((*host.cast::<Host>()).dark) };
    true
}

extern "C" fn on_clipboard_write(
    _: *mut ffi::Terminal,
    host: *mut c_void,
    write: *const GhosttyClipboardWrite,
) {
    unsafe {
        let contents = match (*write).contents_len {
            0 => &[],
            len => std::slice::from_raw_parts((*write).contents, len),
        };
        let text = contents
            .iter()
            .find(|content| content.mime.bytes().starts_with(b"text/plain"))
            .map(|content| String::from_utf8_lossy(content.data.bytes()).into_owned())
            .or(contents.is_empty().then(String::new));
        let result = if text.is_some() {
            GhosttyClipboardWriteResult::SUCCESS
        } else {
            GhosttyClipboardWriteResult::UNSUPPORTED
        };
        if text.is_some() {
            (*host.cast::<Host>()).requests.clipboard = text;
        }
        let reply = GhosttyClipboardWriteReply {
            size: size_of::<GhosttyClipboardWriteReply>(),
            result,
            remember: false,
        };
        ((*write).reply)(write, &reply);
    }
}

/// The screen is complete at the moment a program starts a hold, so that is the picture to keep.
/// Capturing it here also keeps a program that draws without pause on screen, because `frame` might
/// never run between two holds.
extern "C" fn on_render_hold(terminal: *mut ffi::Terminal, host: *mut c_void, held: bool) {
    unsafe {
        let host = &mut *host.cast::<Host>();
        host.hold_started = held.then(Instant::now);
        if held {
            check(ghostty_render_state_update(host.render, terminal));
        }
    }
}

fn color_scheme(dark: bool) -> c_int {
    if dark {
        GhosttyColorScheme::DARK
    } else {
        GhosttyColorScheme::LIGHT
    }
}

fn address<T>(value: &T) -> *const c_void {
    ptr::from_ref(value).cast()
}

/// Every call that goes through here can only fail when memory runs out or moa misuses the library.
#[track_caller]
fn check(result: c_int) {
    assert_eq!(result, GhosttyResult::SUCCESS, "libghostty-vt call failed");
}

#[track_caller]
fn create<T>(new: impl FnOnce(*mut *mut T) -> c_int) -> *mut T {
    let mut handle = ptr::null_mut();
    check(new(&mut handle));
    handle
}

/// Reads one plain value. `T` has to be the output type of the data that `get` asks for.
fn read<T>(get: impl FnOnce(*mut c_void) -> c_int) -> Option<T> {
    let mut value = std::mem::MaybeUninit::<T>::zeroed();
    let result = get(value.as_mut_ptr().cast());
    (result == GhosttyResult::SUCCESS).then(|| unsafe { value.assume_init() })
}

fn encoded(encode: impl Fn(*mut u8, usize, *mut usize) -> c_int) -> Vec<u8> {
    let mut buffer = vec![0; 64];
    let mut written = 0;
    let mut result = encode(buffer.as_mut_ptr(), buffer.len(), &mut written);
    if result == GhosttyResult::OUT_OF_SPACE {
        buffer.resize(written, 0);
        result = encode(buffer.as_mut_ptr(), buffer.len(), &mut written);
    }
    check(result);
    buffer.truncate(written);
    buffer
}

impl From<Rgb> for GhosttyColorRgb {
    fn from(color: Rgb) -> Self {
        Self {
            r: color.r,
            g: color.g,
            b: color.b,
        }
    }
}

impl From<GhosttyColorRgb> for Rgb {
    fn from(color: GhosttyColorRgb) -> Self {
        Self::new(color.r, color.g, color.b)
    }
}

impl From<&str> for GhosttyString {
    fn from(text: &str) -> Self {
        Self {
            ptr: text.as_ptr(),
            len: text.len(),
        }
    }
}

impl GhosttyString {
    /// # Safety
    /// The memory behind the string has to be valid for as long as the caller keeps the slice.
    unsafe fn bytes<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            return &[];
        }
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

/// A program that starts a hold and never ends it gets its screen back after this long.
const HOLD_LIMIT: Duration = Duration::from_millis(500);

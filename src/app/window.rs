//! The native window: its frame, its place on the screen, and the messages it gets.

use super::{
    App,
    drop::DropTarget,
    input::{is_modifier, modifiers},
    posted,
};
use crate::{
    model::{KeyAction, KeyInput, MouseButton, PixelRect},
    settings::{Settings, WindowPlacement},
    ui::{PointerShape, SizeF, WindowState},
};
use std::{ffi::c_void, rc::Rc};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{
                DWMWA_BORDER_COLOR, DWMWA_CAPTION_BUTTON_BOUNDS, DWMWA_CAPTION_COLOR,
                DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_USE_IMMERSIVE_DARK_MODE,
                DWMWINDOWATTRIBUTE, DwmDefWindowProc, DwmExtendFrameIntoClientArea,
                DwmGetWindowAttribute, DwmSetWindowAttribute,
            },
            Gdi::{
                GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
                MonitorFromWindow, ScreenToClient, ValidateRect,
            },
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Ole::{IDropTarget, RegisterDragDrop, RevokeDragDrop},
            Threading::{GetStartupInfoW, STARTF_USESHOWWINDOW, STARTUPINFOW},
        },
        UI::{
            Controls::{MARGINS, WM_MOUSELEAVE},
            HiDpi::{GetDpiForSystem, GetDpiForWindow, GetSystemMetricsForDpi},
            Input::{
                Ime::{
                    CANDIDATEFORM, CFS_EXCLUDE, CFS_POINT, COMPOSITIONFORM, CPS_CANCEL,
                    CPS_COMPLETE, GCS_COMPSTR, GCS_CURSORPOS, GCS_RESULTSTR, HIMC, IACE_DEFAULT,
                    IME_COMPOSITION_STRING, IMECHARPOSITION, IMR_QUERYCHARPOSITION,
                    ISC_SHOWUICOMPOSITIONWINDOW, ImmAssociateContextEx, ImmGetCompositionStringW,
                    ImmGetContext, ImmNotifyIME, ImmReleaseContext, ImmSetCandidateWindow,
                    ImmSetCompositionWindow, NI_COMPOSITIONSTR,
                },
                KeyboardAndMouse::{
                    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
                    VIRTUAL_KEY, VK_F4, VK_HANGUL, VK_HANJA, VK_PACKET, VK_PROCESSKEY, VK_SPACE,
                },
            },
            Shell::{
                ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_GETAUTOHIDEBAREX, APPBARDATA,
                SHAppBarMessage,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, Result, w},
};

const CLASS: windows::core::PCWSTR = w!("moa");
/// Ticks while Windows runs a message loop of its own.
const NESTED_TIMER: usize = 1;
const NESTED_TICK_MS: u32 = 15;
/// In DIP.
const DEFAULT_SIZE: (i32, i32) = (1040, 660);
const MIN_SIZE: (i32, i32) = (320, 200);
/// A second window at the same place moves by this much.
const CASCADE: i32 = 32;
/// An automatically hidden taskbar comes back only if a maximized window leaves a part of the
/// screen free.
const TASKBAR_EDGE: i32 = 2;

pub fn create(placement: Option<WindowPlacement>) -> Result<HWND> {
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        // The icon in moa.exe has this number. Other programs that open the window have none.
        #[expect(
            clippy::manual_dangling_ptr,
            reason = "a resource number, not a pointer"
        )]
        let icon = LoadIconW(Some(instance), windows::core::PCWSTR(1 as *const u16));
        let class = WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hIcon: icon.unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        // Fails the second time, when the class is already there.
        RegisterClassW(&class);
        let area = starting_area(placement);
        CreateWindowExW(
            // Translucent pixels show what is behind the window.
            WS_EX_NOREDIRECTIONBITMAP,
            CLASS,
            w!("moa"),
            WS_OVERLAPPEDWINDOW,
            area.left,
            area.top,
            width(&area),
            height(&area),
            None,
            None,
            Some(instance),
            None,
        )
    }
}

/// Connects the window to its app. Until then it only has default behavior.
pub fn attach(app: &Rc<App>) -> Result<()> {
    unsafe {
        let pointer = Rc::into_raw(app.clone());
        SetWindowLongPtrW(app.window, GWLP_USERDATA, pointer as isize);
        RegisterDragDrop(app.window, &IDropTarget::from(DropTarget::new(app.window)))?;
        // Asks for the client area again, which now reaches over the title bar.
        let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
        SetWindowPos(app.window, None, 0, 0, 0, 0, flags)
    }
}

/// How the program that started moa wants the window to appear.
pub fn start_mode() -> SHOW_WINDOW_CMD {
    let mut info = STARTUPINFOW::default();
    unsafe { GetStartupInfoW(&mut info) };
    if info.dwFlags.contains(STARTF_USESHOWWINDOW) {
        SHOW_WINDOW_CMD(info.wShowWindow.into())
    } else {
        SW_SHOWNORMAL
    }
}

pub fn show(window: HWND, mode: SHOW_WINDOW_CMD, maximized: bool) {
    let mode = if maximized && mode == SW_SHOWNORMAL {
        SW_SHOWMAXIMIZED
    } else {
        mode
    };
    let _ = unsafe { ShowWindow(window, mode) };
}

pub fn scale(window: HWND) -> f32 {
    unsafe { GetDpiForWindow(window) as f32 / 96.0 }
}

/// Where the window opens: where it was, but always on a screen.
fn starting_area(placement: Option<WindowPlacement>) -> RECT {
    let mut area = match placement {
        Some(WindowPlacement {
            x,
            y,
            width,
            height,
            ..
        }) => rectangle(x, y, width, height),
        None => {
            let mut mouse = POINT::default();
            let _ = unsafe { GetCursorPos(&mut mouse) };
            let work = work_area(&rectangle(mouse.x, mouse.y, 1, 1));
            let dpi = unsafe { GetDpiForSystem() } as i32;
            let size = (DEFAULT_SIZE.0 * dpi / 96, DEFAULT_SIZE.1 * dpi / 96);
            rectangle(
                work.left + (width(&work) - size.0) / 2,
                work.top + (height(&work) - size.1) / 2,
                size.0,
                size.1,
            )
        }
    };
    while is_taken(&area) {
        area = rectangle(
            area.left + CASCADE,
            area.top + CASCADE,
            width(&area),
            height(&area),
        );
    }
    fit(area, work_area(&area))
}

fn is_taken(area: &RECT) -> bool {
    let mut window = None;
    while let Ok(next) = unsafe { FindWindowExW(None, window, CLASS, None) } {
        let mut other = RECT::default();
        if unsafe { GetWindowRect(next, &mut other) }.is_ok()
            && (other.left, other.top) == (area.left, area.top)
        {
            return true;
        }
        window = Some(next);
    }
    false
}

/// The nearest area of the same size inside `limits`, or a smaller one.
fn fit(area: RECT, limits: RECT) -> RECT {
    let (width, height) = (
        width(&area).min(width(&limits)),
        height(&area).min(height(&limits)),
    );
    let x = area.left.clamp(limits.left, limits.right - width);
    let y = area.top.clamp(limits.top, limits.bottom - height);
    rectangle(x, y, width, height)
}

fn work_area(near: &RECT) -> RECT {
    monitor(|| unsafe { MonitorFromRect(near, MONITOR_DEFAULTTONEAREST) }).rcWork
}

fn monitor(find: impl FnOnce() -> windows::Win32::Graphics::Gdi::HMONITOR) -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetMonitorInfoW(find(), &mut info) };
    info
}

fn rectangle(x: i32, y: i32, width: i32, height: i32) -> RECT {
    RECT {
        left: x,
        top: y,
        right: x + width,
        bottom: y + height,
    }
}

fn width(area: &RECT) -> i32 {
    area.right - area.left
}

fn height(area: &RECT) -> i32 {
    area.bottom - area.top
}

/// Height of the invisible border people resize a window by.
fn border(window: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(window);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Sizes in pixels, `None` if Windows does not know the attribute.
fn attribute<T: Default>(window: HWND, which: DWMWINDOWATTRIBUTE) -> Option<T> {
    let mut value = T::default();
    let out = std::ptr::from_mut(&mut value).cast::<c_void>();
    unsafe { DwmGetWindowAttribute(window, which, out, size_of::<T>() as u32) }.ok()?;
    Some(value)
}

/// False when people cannot see any of it: minimized, on another desktop, or behind a window that
/// covers it completely.
pub fn is_visible(window: HWND) -> bool {
    let cloaked =
        |window| attribute::<u32>(window, DWMWA_CLOAKED).is_some_and(|cloaked| cloaked != 0);
    let bounds = |window| attribute::<RECT>(window, DWMWA_EXTENDED_FRAME_BOUNDS);
    unsafe {
        if IsIconic(window).as_bool() || cloaked(window) {
            return false;
        }
        let Some(own) = bounds(window) else {
            return true;
        };
        let mut above = GetWindow(window, GW_HWNDPREV);
        while let Ok(other) = above {
            // These can be translucent.
            let see_through = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOREDIRECTIONBITMAP;
            let style = WINDOW_EX_STYLE(GetWindowLongPtrW(other, GWL_EXSTYLE) as u32);
            if IsWindowVisible(other).as_bool()
                && !IsIconic(other).as_bool()
                && (style & see_through).0 == 0
                && bounds(other).is_some_and(|other| {
                    other.left <= own.left
                        && other.top <= own.top
                        && other.right >= own.right
                        && other.bottom >= own.bottom
                })
                && !cloaked(other)
            {
                return false;
            }
            above = GetWindow(other, GW_HWNDPREV);
        }
    }
    true
}

extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        let mut result = LRESULT(0);
        // The caption buttons are drawn and handled by the window manager.
        if DwmDefWindowProc(window, message, wparam, lparam, &mut result).as_bool() {
            return result;
        }
        if let Some(app) = App::of(window) {
            if message == WM_NCDESTROY {
                let app = SetWindowLongPtrW(window, GWLP_USERDATA, 0) as *const App;
                drop(Rc::from_raw(app));
            } else if let Some(result) = app.handle(message, wparam, lparam) {
                return LRESULT(result);
            }
        }
        DefWindowProcW(window, message, wparam, lparam)
    }
}

impl App {
    /// The app behind a window of this thread. Keeps it alive in case the window goes meanwhile.
    pub(super) fn of(window: HWND) -> Option<Rc<Self>> {
        unsafe {
            let app = GetWindowLongPtrW(window, GWLP_USERDATA) as *const Self;
            (!app.is_null()).then(|| {
                Rc::increment_strong_count(app);
                Rc::from_raw(app)
            })
        }
    }

    /// `None` leaves the message to Windows.
    fn handle(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
        if self.state.try_borrow_mut().is_err() {
            // State promises to call nothing that leads here.
            debug_assert!(false, "message {message:#x} while the state is borrowed");
            return None;
        }
        match message {
            WM_NCCALCSIZE if wparam.0 != 0 => {
                return Some(self.client_area(wparam, lparam));
            }
            WM_NCHITTEST => return self.hit_test(point(lparam)),
            WM_GETMINMAXINFO => {
                let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
                let scale = scale(self.window);
                info.ptMinTrackSize = POINT {
                    x: (MIN_SIZE.0 as f32 * scale) as i32,
                    y: (MIN_SIZE.1 as f32 * scale) as i32,
                };
            }
            WM_ERASEBKGND => return Some(1),
            WM_PAINT => {
                let _ = unsafe { ValidateRect(Some(self.window), None) };
                self.state.borrow_mut().redraw();
            }
            WM_SIZE => self.on_size(wparam.0 as u32),
            WM_DPICHANGED => {
                let area = unsafe { &*(lparam.0 as *const RECT) };
                let flags = SWP_NOZORDER | SWP_NOACTIVATE;
                let dpi = wparam.0 as u16;
                let scale = f32::from(dpi) / 96.0;
                {
                    let mut state = self.state.borrow_mut();
                    // No WM_SIZE follows when the new size is the old one.
                    state.scene.window.overhang = self.overhang(state.scene.window, scale);
                    state.rescale(scale);
                }
                let _ = unsafe {
                    SetWindowPos(
                        self.window,
                        None,
                        area.left,
                        area.top,
                        width(area),
                        height(area),
                        flags,
                    )
                };
                self.update_frame();
            }
            WM_ACTIVATE => {
                let active = wparam.0 as u16 != 0;
                if !active {
                    self.finish_composition();
                }
                {
                    let mut state = self.state.borrow_mut();
                    if state.scene.window.active != active {
                        state.scene.window.active = active;
                        state.focus(active);
                        state.touch();
                    }
                }
                // The default gives the window the keyboard focus.
                return None;
            }
            WM_KILLFOCUS => {
                self.finish_composition();
                let mut state = self.state.borrow_mut();
                state.sent_keys.clear();
                state.high_surrogate = None;
            }
            WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => self.start_timer(),
            WM_EXITSIZEMOVE | WM_EXITMENULOOP => self.stop_timer(),
            WM_TIMER if wparam.0 == NESTED_TIMER => {
                self.tick();
            }
            WM_SETTINGCHANGE | WM_THEMECHANGED | WM_SYSCOLORCHANGE => {
                self.state.borrow_mut().read_system();
                self.settle();
                return None;
            }
            WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP => {
                let handled = self.on_key(message, wparam, lparam);
                self.settle();
                return handled.then_some(0);
            }
            WM_SYSCHAR => {
                // Opens the system menu on Alt+Space.
                return (wparam.0 != usize::from(VK_SPACE.0)).then_some(0);
            }
            WM_CHAR => {
                self.finish_composition();
                self.type_units(&[wparam.0 as u16]);
            }
            WM_IME_SETCONTEXT => {
                // moa draws the composition itself.
                let shown = lparam.0 & !(ISC_SHOWUICOMPOSITIONWINDOW as isize);
                let result = unsafe { DefWindowProcW(self.window, message, wparam, LPARAM(shown)) };
                return Some(result.0);
            }
            WM_IME_STARTCOMPOSITION => {
                self.candidates.set(None);
                self.move_candidates();
            }
            WM_IME_COMPOSITION => {
                self.on_composition(lparam.0 as u32);
                self.settle();
            }
            WM_IME_ENDCOMPOSITION => self.state.borrow_mut().compose(Default::default()),
            WM_IME_REQUEST if wparam.0 == IMR_QUERYCHARPOSITION as usize => {
                return self.tell_position(unsafe { &mut *(lparam.0 as *mut IMECHARPOSITION) });
            }
            WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN | WM_NCMBUTTONDOWN => {
                self.finish_composition();
                return None;
            }
            WM_MOUSEMOVE => {
                self.watch_pointer();
                let before = self.state.borrow().pointer.shape;
                self.state.borrow_mut().pointer_move(client_point(lparam));
                self.settle();
                if self.state.borrow().pointer.shape != before {
                    self.set_pointer_shape();
                }
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN => {
                // The syllable belongs to where it was typed, and the click can go elsewhere.
                self.finish_composition();
                unsafe { SetCapture(self.window) };
                let button = button(message, wparam);
                self.state
                    .borrow_mut()
                    .pointer_down(button, client_point(lparam));
                self.settle();
                return Some((message == WM_XBUTTONDOWN).into());
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP | WM_XBUTTONUP => {
                let button = button(message, wparam);
                self.state
                    .borrow_mut()
                    .pointer_up(button, client_point(lparam));
                if !self.state.borrow().pointer.holds_any() {
                    let _ = unsafe { ReleaseCapture() };
                }
                self.settle();
                return Some((message == WM_XBUTTONUP).into());
            }
            WM_CAPTURECHANGED => {
                if self.state.borrow().pointer.holds_any() {
                    self.state.borrow_mut().pointer_leave();
                    self.settle();
                }
            }
            WM_MOUSELEAVE => {
                self.state.borrow_mut().pointer_leave();
                self.settle();
            }
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                let notches = f32::from((wparam.0 >> 16) as i16) / WHEEL_DELTA as f32;
                let mut at = point(lparam);
                let _ = unsafe { ScreenToClient(self.window, &mut at) };
                let notches = match message {
                    WM_MOUSEWHEEL => (0.0, notches),
                    _ => (notches, 0.0),
                };
                self.state
                    .borrow_mut()
                    .wheel(notches, (at.x as f32, at.y as f32));
                self.settle();
            }
            WM_SETCURSOR if lparam.0 as u16 == HTCLIENT as u16 => {
                self.set_pointer_shape();
                return Some(1);
            }
            WM_CLOSE => self.close_window(),
            WM_ENDSESSION if wparam.0 != 0 => self.remember(),
            WM_DESTROY => {
                self.remember();
                self.state.borrow_mut().end();
                let _ = unsafe { RevokeDragDrop(self.window) };
                unsafe { PostQuitMessage(0) };
            }
            _ => return None,
        }
        Some(0)
    }
}

/// Position and frame.
impl App {
    /// The client area takes the place of the title bar. The other borders stay outside of it, so
    /// that people can grab them.
    fn client_area(&self, wparam: WPARAM, lparam: LPARAM) -> isize {
        if self.before_full_screen.get().is_some() {
            return 0;
        }
        // Windows writes here too, so no reference may live across the call.
        let shared = lparam.0 as *mut RECT;
        let top = unsafe { (*shared).top };
        let result = unsafe { DefWindowProcW(self.window, WM_NCCALCSIZE, wparam, lparam) };
        let mut area = unsafe { *shared };
        area.top = top;
        if unsafe { IsZoomed(self.window) }.as_bool() {
            // The top stays above the screen, and a taskbar there takes its edge from the bottom.
            // The window manager does not find its caption buttons when anything but client area
            // lies above them.
            let screen =
                monitor(|| unsafe { MonitorFromWindow(self.window, MONITOR_DEFAULTTONEAREST) })
                    .rcMonitor;
            let hides = |edge| {
                let mut bar = APPBARDATA {
                    cbSize: size_of::<APPBARDATA>() as u32,
                    uEdge: edge,
                    rc: screen,
                    ..Default::default()
                };
                unsafe { SHAppBarMessage(ABM_GETAUTOHIDEBAREX, &mut bar) != 0 }
            };
            if hides(ABE_TOP) || hides(ABE_BOTTOM) {
                area.bottom -= TASKBAR_EDGE;
            }
            if hides(ABE_LEFT) {
                area.left += TASKBAR_EDGE;
            }
            if hides(ABE_RIGHT) {
                area.right -= TASKBAR_EDGE;
            }
        }
        unsafe { *shared = area };
        result.0
    }

    /// A maximized window reaches past the screen by its border.
    fn overhang(&self, window: WindowState, scale: f32) -> f32 {
        if window.maximized && !window.full_screen {
            border(self.window) as f32 / scale
        } else {
            0.0
        }
    }

    fn hit_test(&self, at: POINT) -> Option<isize> {
        let mut area = RECT::default();
        let mut client = at;
        unsafe {
            GetWindowRect(self.window, &mut area).ok()?;
            let _ = ScreenToClient(self.window, &mut client);
        }
        let state = self.state.borrow();
        let window = state.scene.window;
        let border = border(self.window);
        if !window.maximized && !window.full_screen && at.y < area.top + border {
            // The top border lies inside the client area.
            let hit = match at.x {
                x if x < area.left + 2 * border => HTTOPLEFT,
                x if x >= area.right - 2 * border => HTTOPRIGHT,
                _ => HTTOP,
            };
            return Some(hit as isize);
        }
        let (x, y) = (client.x as f32 / state.scale, client.y as f32 / state.scale);
        let caption = state.ui.caption_at(x, y, &state.scene.model());
        caption.then_some(HTCAPTION as isize)
    }

    fn on_size(&self, kind: u32) {
        if kind == SIZE_MINIMIZED {
            return;
        }
        let mut client = RECT::default();
        let _ = unsafe { GetClientRect(self.window, &mut client) };
        {
            let mut state = self.state.borrow_mut();
            state.scene.window.maximized = kind == SIZE_MAXIMIZED;
            state.scene.window.overhang = self.overhang(state.scene.window, state.scale);
            state.resize((client.right as u32, client.bottom as u32));
        }
        self.update_frame();
        // Windows waits for this, so the content keeps up with the border.
        self.tick();
    }

    /// Makes the parts that Windows draws match the interface.
    pub(super) fn update_frame(&self) {
        let window = self.window;
        self.measure_buttons();
        let (title, color, dark, bar) = {
            let state = self.state.borrow();
            let color = state.bar_color();
            (
                state.title().to_owned(),
                color,
                color.is_dark(),
                state.bar_height(),
            )
        };
        let margins = MARGINS {
            cyTopHeight: bar,
            ..Default::default()
        };
        let color = COLORREF(u32::from_le_bytes([color.r, color.g, color.b, 0]));
        let set = |which, value: *const c_void, size: usize| {
            // Windows 10 does not know the colors and keeps its own.
            let _ = unsafe { DwmSetWindowAttribute(window, which, value, size as u32) };
        };
        let dark = BOOL::from(dark);
        set(
            DWMWA_USE_IMMERSIVE_DARK_MODE,
            (&raw const dark).cast(),
            size_of::<BOOL>(),
        );
        for which in [DWMWA_CAPTION_COLOR, DWMWA_BORDER_COLOR] {
            set(which, (&raw const color).cast(), size_of::<COLORREF>());
        }
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(window, &margins);
            let _ = SetWindowTextW(window, &windows::core::HSTRING::from(title));
        }
    }

    /// Asks where Windows draws the caption buttons, so that the interface leaves room.
    fn measure_buttons(&self) {
        let Some(buttons) = attribute::<RECT>(self.window, DWMWA_CAPTION_BUTTON_BOUNDS) else {
            return;
        };
        let (mut area, mut corner, mut client) = <(RECT, POINT, RECT)>::default();
        unsafe {
            let _ = GetWindowRect(self.window, &mut area);
            let _ = GetClientRect(self.window, &mut client);
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.window, &mut corner);
        }
        let mut state = self.state.borrow_mut();
        // The buttons are measured from the corner of the window, not of the client area.
        let left = buttons.left - (corner.x - area.left);
        let bottom = buttons.bottom - (corner.y - area.top);
        let size = SizeF {
            width: (client.right - left).max(0) as f32 / state.scale,
            height: bottom.max(0) as f32 / state.scale,
        };
        if width(&buttons) > 0 && state.scene.window.caption_buttons != size {
            state.scene.window.caption_buttons = size;
            state.layout();
        }
    }

    pub(super) fn toggle_full_screen(&self) {
        let window = self.window;
        unsafe {
            let style = WINDOW_STYLE(GetWindowLongPtrW(window, GWL_STYLE) as u32);
            let flags = SWP_FRAMECHANGED | SWP_NOOWNERZORDER | SWP_NOZORDER | SWP_NOACTIVATE;
            if let Some(placement) = self.before_full_screen.take() {
                self.state.borrow_mut().scene.window.full_screen = false;
                let style = style | WS_OVERLAPPEDWINDOW;
                SetWindowLongPtrW(window, GWL_STYLE, style.0 as isize);
                let _ = SetWindowPlacement(window, &placement);
                let _ = SetWindowPos(window, None, 0, 0, 0, 0, flags | SWP_NOMOVE | SWP_NOSIZE);
            } else {
                self.before_full_screen.set(Some(self.placement()));
                self.state.borrow_mut().scene.window.full_screen = true;
                let style = WINDOW_STYLE(style.0 & !WS_OVERLAPPEDWINDOW.0);
                SetWindowLongPtrW(window, GWL_STYLE, style.0 as isize);
                let screen =
                    monitor(|| MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST)).rcMonitor;
                let (width, height) = (width(&screen), height(&screen));
                let _ = SetWindowPos(window, None, screen.left, screen.top, width, height, flags);
            }
        }
        self.state.borrow_mut().layout();
        self.update_frame();
    }

    fn placement(&self) -> WINDOWPLACEMENT {
        let mut placement = WINDOWPLACEMENT {
            length: size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let _ = unsafe { GetWindowPlacement(self.window, &mut placement) };
        placement
    }

    /// Saves the settings and where the window is.
    fn remember(&self) {
        let full_screen = self.before_full_screen.get();
        let placement = full_screen.unwrap_or_else(|| self.placement());
        let mut state = self.state.borrow_mut();
        state.save();
        // Another window may have changed the settings since this one read them.
        let mut settings = Settings::load(&state.config_dir);
        if settings.restore_window {
            let area = placement.rcNormalPosition;
            let minimized = placement.showCmd == SW_SHOWMINIMIZED.0 as u32;
            // Windows counts this position from the corner of the work area.
            let screen = monitor(|| unsafe { MonitorFromRect(&area, MONITOR_DEFAULTTONEAREST) });
            settings.window = Some(WindowPlacement {
                x: area.left + screen.rcWork.left - screen.rcMonitor.left,
                y: area.top + screen.rcWork.top - screen.rcMonitor.top,
                width: width(&area),
                height: height(&area),
                maximized: placement.showCmd == SW_SHOWMAXIMIZED.0 as u32
                    || minimized && placement.flags.contains(WPF_RESTORETOMAXIMIZED),
            });
            // The window is closing, so there is no place left to report a failure.
            let _ = settings.save(&state.config_dir);
        }
    }

    fn start_timer(&self) {
        unsafe { SetTimer(Some(self.window), NESTED_TIMER, NESTED_TICK_MS, None) };
    }

    fn stop_timer(&self) {
        let _ = unsafe { KillTimer(Some(self.window), NESTED_TIMER) };
    }

    /// Keeps terminals alive behind a dialog.
    pub(super) fn keep_ticking(&self) -> impl Drop {
        struct Ticking<'a>(&'a App);
        impl Drop for Ticking<'_> {
            fn drop(&mut self) {
                self.0.stop_timer();
            }
        }
        self.start_timer();
        Ticking(self)
    }
}

/// Keys and the pointer.
impl App {
    fn on_key(&self, message: u32, wparam: WPARAM, lparam: LPARAM) -> bool {
        let key = VIRTUAL_KEY(wparam.0 as u16);
        // These are for the input method, and none of them means anything to a program.
        if [VK_PROCESSKEY, VK_HANGUL, VK_HANJA].contains(&key) {
            return false;
        }
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        // Shift is part of typing a syllable, as in a double consonant.
        if !up && !is_modifier(key.0) {
            self.finish_composition();
        }
        let info = lparam.0 as u32;
        let mut input = KeyInput {
            action: match (up, info & 1 << 30 != 0) {
                (true, _) => KeyAction::Release,
                (false, true) => KeyAction::Repeat,
                (false, false) => KeyAction::Press,
            },
            virtual_key: key.0,
            scan_code: (info >> 16 & 0xff) as u16,
            extended: info & 1 << 24 != 0,
            mods: modifiers(),
            text: String::new(),
        };
        if up {
            self.state.borrow_mut().key(&input, false);
            // Letting go of Alt would open the system menu.
            return message == WM_SYSKEYUP;
        }
        let system = message == WM_SYSKEYDOWN && (key == VK_SPACE || key == VK_F4);
        let bound = self
            .state
            .borrow()
            .scene
            .settings
            .keys
            .action_for(input.mods, key.0);
        if system && bound.is_none() {
            return false;
        }

        let typed = self.typed_with(info);
        if key == VK_PACKET {
            self.type_units(&typed.units);
            return true;
        }
        input.text = String::from_utf16_lossy(&typed.units);
        // Windows adds up repeats that nobody picked up in time.
        let mut handled = true;
        for _ in 0..(info & 0xffff).max(1) {
            handled = self.state.borrow_mut().key(&input, typed.dead);
            input.action = KeyAction::Repeat;
        }
        handled
    }

    /// The characters `TranslateMessage` queued for a key press.
    fn typed_with(&self, key_info: u32) -> Typed {
        let mut typed = Typed::default();
        while let Some(message) = posted() {
            match message.message {
                WM_DEADCHAR | WM_SYSDEADCHAR => typed.dead = true,
                WM_CHAR | WM_SYSCHAR if message.lParam.0 as u32 == key_info => {
                    typed.units.push(message.wParam.0 as u16);
                }
                // Another program posted it, after this key.
                _ => self.later.borrow_mut().push_back(message),
            }
        }
        typed
    }

    fn type_units(&self, units: &[u16]) {
        let mut state = self.state.borrow_mut();
        let text = state.text_units(units);
        if !text.is_empty() {
            state.text(&text);
        }
    }

    /// Windows says when the pointer is gone, but only if asked each time.
    fn watch_pointer(&self) {
        let mut watch = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: self.window,
            dwHoverTime: 0,
        };
        let _ = unsafe { TrackMouseEvent(&mut watch) };
    }

    fn set_pointer_shape(&self) {
        let name = {
            let mut state = self.state.borrow_mut();
            let shape = state.pointer.shape;
            let mut captured = || {
                state
                    .active_tab()
                    .is_some_and(|tab| tab.session.mouse_captured())
            };
            match shape {
                Some(PointerShape::Hand) => IDC_HAND,
                Some(PointerShape::Arrow) => IDC_ARROW,
                None if captured() => IDC_ARROW,
                None => IDC_IBEAM,
            }
        };
        unsafe { SetCursor(LoadCursorW(None, name).ok()) };
    }
}

#[derive(Default)]
struct Typed {
    units: Vec<u16>,
    dead: bool,
}

fn point(lparam: LPARAM) -> POINT {
    // Signed, because screens can lie left of and above the main one.
    POINT {
        x: (lparam.0 as i16).into(),
        y: ((lparam.0 >> 16) as i16).into(),
    }
}

fn client_point(lparam: LPARAM) -> (f32, f32) {
    let at = point(lparam);
    (at.x as f32, at.y as f32)
}

fn button(message: u32, wparam: WPARAM) -> MouseButton {
    match message {
        WM_LBUTTONDOWN | WM_LBUTTONUP => MouseButton::Left,
        WM_RBUTTONDOWN | WM_RBUTTONUP => MouseButton::Right,
        WM_MBUTTONDOWN | WM_MBUTTONUP => MouseButton::Middle,
        _ if (wparam.0 >> 16) as u16 == XBUTTON1 => MouseButton::Back,
        _ => MouseButton::Forward,
    }
}

/// The input method.
impl App {
    fn with_context<T>(&self, work: impl FnOnce(HIMC) -> T) -> Option<T> {
        unsafe {
            let context = ImmGetContext(self.window);
            if context.is_invalid() {
                return None;
            }
            let result = work(context);
            let _ = ImmReleaseContext(self.window, context);
            Some(result)
        }
    }

    /// Ends an open composition, so that its text arrives before whatever comes next.
    pub(super) fn finish_composition(&self) {
        let open = || {
            let state = self.state.borrow();
            state.composition.as_ref().is_some_and(|it| it.is_open())
        };
        if !open() {
            return;
        }
        // The input method answers before this returns.
        self.with_context(|context| unsafe {
            let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_COMPLETE, 0);
        });
        if open() {
            // It did not. The text people see must still arrive, and only once.
            self.state.borrow_mut().commit_open();
            self.with_context(|context| unsafe {
                let _ = ImmNotifyIME(context, NI_COMPOSITIONSTR, CPS_CANCEL, 0);
            });
        }
    }

    fn on_composition(&self, changed: u32) {
        let text = |context, which: IME_COMPOSITION_STRING| {
            let units = (changed & which.0 != 0).then(|| composition_string(context, which));
            units.unwrap_or_default()
        };
        let Some((result, composing, caret)) = self.with_context(|context| {
            let caret = unsafe { ImmGetCompositionStringW(context, GCS_CURSORPOS, None, 0) };
            (
                text(context, GCS_RESULTSTR),
                text(context, GCS_COMPSTR),
                caret,
            )
        }) else {
            return;
        };
        {
            let mut state = self.state.borrow_mut();
            if !result.is_empty() {
                state.commit(&String::from_utf16_lossy(&result));
            }
            let before_caret = &composing[..(caret as usize & 0xffff).min(composing.len())];
            state.compose(crate::model::Preedit {
                caret: String::from_utf16_lossy(before_caret).chars().count(),
                text: String::from_utf16_lossy(&composing),
            });
        }
        self.move_candidates();
    }

    /// Keeps the list of candidates next to the composition without covering it.
    pub(super) fn move_candidates(&self) {
        // Before the first letter this is the cursor.
        let area = self.state.borrow_mut().composition_area();
        let Some(area) = area.filter(|area| self.candidates.get() != Some(*area)) else {
            return;
        };
        self.candidates.set(Some(area));
        let (at, exclude) = (corner(&area), cover(&area));
        self.with_context(|context| unsafe {
            let candidates = CANDIDATEFORM {
                dwIndex: 0,
                dwStyle: CFS_EXCLUDE,
                ptCurrentPos: at,
                rcArea: exclude,
            };
            let composition = COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: at,
                rcArea: exclude,
            };
            let _ = ImmSetCandidateWindow(context, &candidates);
            let _ = ImmSetCompositionWindow(context, &composition);
        });
    }

    /// Input methods that ask for the position directly get it from here.
    fn tell_position(&self, position: &mut IMECHARPOSITION) -> Option<isize> {
        let area = self.state.borrow_mut().composition_area()?;
        let mut at = corner(&area);
        let mut document = RECT::default();
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(self.window, &mut at);
            let _ = GetWindowRect(self.window, &mut document);
        }
        position.pt = at;
        position.cLineHeight = area.height;
        position.rcDocument = document;
        Some(1)
    }

    /// The panel takes keys, not text.
    pub(super) fn follow_panel(&self) {
        let off = self.state.borrow().ui.panel_has_keys();
        if self.input_method_off.replace(off) != off {
            if off {
                self.finish_composition();
            }
            let flags = if off { 0 } else { IACE_DEFAULT };
            let _ = unsafe { ImmAssociateContextEx(self.window, HIMC::default(), flags) };
        }
    }
}

fn composition_string(context: HIMC, which: IME_COMPOSITION_STRING) -> Vec<u16> {
    unsafe {
        let bytes = ImmGetCompositionStringW(context, which, None, 0).max(0);
        let mut units = vec![0u16; bytes as usize / 2];
        let out = Some(units.as_mut_ptr().cast());
        ImmGetCompositionStringW(context, which, out, bytes as u32);
        units
    }
}

fn corner(area: &PixelRect) -> POINT {
    POINT {
        x: area.x as i32,
        y: area.y as i32,
    }
}

fn cover(area: &PixelRect) -> RECT {
    rectangle(
        area.x as i32,
        area.y as i32,
        area.width as i32,
        area.height as i32,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_remembered_window_is_always_on_a_screen() {
        let screen = rectangle(0, 0, 1920, 1040);
        let kept = rectangle(100, 50, 800, 600);
        assert_eq!(fit(kept, screen), kept);
        for (area, expected) in [
            (rectangle(-900, -80, 800, 600), rectangle(0, 0, 800, 600)),
            (
                rectangle(5000, 900, 800, 600),
                rectangle(1120, 440, 800, 600),
            ),
            (rectangle(10, 10, 4000, 3000), screen),
        ] {
            assert_eq!(fit(area, screen), expected);
        }
        let left = rectangle(-1280, 200, 1280, 700);
        let on_left = rectangle(-1200, 250, 900, 500);
        assert_eq!(fit(on_left, left), on_left);
    }
}

//! Selecting text with the pointer. The library decides what a click, a double click and a drag
//! select. This feeds it positions and installs what it answers.

use super::{
    Terminal, address, check, create,
    ffi::{self, *},
    read,
};
use std::{ffi::c_void, ptr, time::Duration};
use windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime;

pub(super) struct Gesture {
    raw: *mut ffi::Gesture,
    press: *mut GestureEvent,
    drag: *mut GestureEvent,
    tick: *mut GestureEvent,
    release: *mut GestureEvent,
}

impl Gesture {
    pub fn new() -> Self {
        let event = |kind| {
            create(|out| unsafe { ghostty_selection_gesture_event_new(ptr::null(), out, kind) })
        };
        Self {
            raw: create(|out| unsafe { ghostty_selection_gesture_new(ptr::null(), out) }),
            press: event(GhosttySelectionGestureEventType::PRESS),
            drag: event(GhosttySelectionGestureEventType::DRAG),
            tick: event(GhosttySelectionGestureEventType::AUTOSCROLL_TICK),
            release: event(GhosttySelectionGestureEventType::RELEASE),
        }
    }

    /// # Safety
    /// `terminal` must be the one this gesture worked on, and nothing may use the gesture after.
    pub unsafe fn free(&mut self, terminal: *mut ffi::Terminal) {
        unsafe {
            for event in [self.press, self.drag, self.tick, self.release] {
                ghostty_selection_gesture_event_free(event);
            }
            ghostty_selection_gesture_free(self.raw, terminal);
        }
    }
}

impl Terminal {
    /// Starts a selection. Positions are pixels from the top left of the grid, and `time` comes
    /// from any clock that only runs forward.
    pub fn select_press(&mut self, x: f32, y: f32, time: Duration) {
        use GhosttySelectionGestureEventOption as Opt;
        let press = self.gesture.press;
        let interval = Duration::from_millis(unsafe { GetDoubleClickTime() }.into());
        set(press, Opt::REF, &self.grid_ref(self.cell_at(x, y)));
        set(press, Opt::POSITION, &position(x, y));
        set(press, Opt::TIME_NS, &(time.as_nanos() as u64));
        set(
            press,
            Opt::REPEAT_INTERVAL_NS,
            &(interval.as_nanos() as u64),
        );
        set(
            press,
            Opt::REPEAT_DISTANCE,
            &f64::from(self.size.cell_width),
        );
        self.select_with(press);
    }

    /// Extends the selection. True while the pointer is above or below the grid: call this again
    /// on a timer, because each call then scrolls by one line.
    pub fn select_drag(&mut self, x: f32, y: f32, block: bool) -> bool {
        use GhosttySelectionGestureEventOption as Opt;
        let geometry = GhosttySelectionGestureGeometry {
            columns: self.size.cols.into(),
            cell_width: self.size.cell_width,
            padding_left: 0,
            screen_height: u32::from(self.size.rows) * self.size.cell_height,
        };
        let cell = self.cell_at(x, y);
        let (drag, tick) = (self.gesture.drag, self.gesture.tick);
        for event in [drag, tick] {
            set(event, Opt::POSITION, &position(x, y));
            set(event, Opt::RECTANGLE, &block);
            set(event, Opt::GEOMETRY, &geometry);
        }
        set(drag, Opt::REF, &self.grid_ref(cell));
        set(tick, Opt::VIEWPORT, &cell);

        self.select_with(drag);
        if self.autoscrolls() {
            self.select_with(tick);
        }
        self.autoscrolls()
    }

    pub fn select_release(&mut self) {
        // The selection stays as the last drag left it.
        unsafe {
            ghostty_selection_gesture_event(
                self.gesture.raw,
                self.raw,
                self.gesture.release,
                ptr::null_mut(),
            )
        };
    }

    pub fn select_all(&mut self) {
        let all = read(|out| unsafe { ghostty_terminal_select_all(self.raw, out.cast()) });
        self.install(all);
    }

    pub fn clear_selection(&mut self) {
        self.install(None);
    }

    /// The selected text as the program wrote it, without the breaks the screen width added.
    pub fn selection_text(&self) -> Option<String> {
        let selection: GhosttySelection = self.get(GhosttyTerminalData::SELECTION)?;
        let formatter =
            create(|out| unsafe { ghostty_formatter_terminal_new(ptr::null(), out, self.raw) });
        let mut data = ptr::null_mut();
        let mut len = 0;
        let text = unsafe {
            check(ghostty_formatter_set(
                formatter,
                GhosttyFormatterOption::UNWRAP,
                address(&true),
            ));
            check(ghostty_formatter_set(
                formatter,
                GhosttyFormatterOption::SELECTION,
                address(&selection),
            ));
            check(ghostty_formatter_format_alloc(
                formatter,
                ptr::null(),
                &mut data,
                &mut len,
            ));
            let bytes = GhosttyString { ptr: data, len }.bytes();
            let text = String::from_utf8_lossy(bytes).into_owned();
            ghostty_free(ptr::null(), data, len);
            ghostty_formatter_free(formatter);
            text
        };
        (!text.is_empty()).then_some(text)
    }

    fn select_with(&mut self, event: *mut GestureEvent) {
        let selection = read(|out| unsafe {
            ghostty_selection_gesture_event(self.gesture.raw, self.raw, event, out.cast())
        });
        self.install(selection);
    }

    fn install(&mut self, selection: Option<GhosttySelection>) {
        let value: *const c_void = selection.as_ref().map_or(ptr::null(), address);
        self.set_pointer(GhosttyTerminalOption::SELECTION, value);
    }

    fn autoscrolls(&self) -> bool {
        let direction: Option<i32> = read(|out| unsafe {
            ghostty_selection_gesture_get(
                self.gesture.raw,
                self.raw,
                GhosttySelectionGestureData::AUTOSCROLL,
                out,
            )
        });
        direction.is_some_and(|direction| direction != GhosttySelectionGestureAutoscroll::NONE)
    }

    /// The cell under a pixel, or the nearest one when the pointer left the grid.
    fn cell_at(&self, x: f32, y: f32) -> GhosttyPointCoordinate {
        let cell = |pixel: f32, size: u32, count: u16| {
            ((pixel.max(0.0) / size as f32) as u32).min(u32::from(count) - 1)
        };
        GhosttyPointCoordinate {
            x: cell(x, self.size.cell_width, self.size.cols) as u16,
            y: cell(y, self.size.cell_height, self.size.rows),
        }
    }

    fn grid_ref(&self, coordinate: GhosttyPointCoordinate) -> GhosttyGridRef {
        let point = GhosttyPoint {
            tag: GhosttyPointTag::VIEWPORT,
            value: GhosttyPointValue {
                coordinate,
                _padding: 0,
            },
        };
        read(|out| unsafe { ghostty_terminal_grid_ref(self.raw, point, out.cast()) })
            .expect("the cell is inside the grid")
    }
}

fn position(x: f32, y: f32) -> GhosttySurfacePosition {
    GhosttySurfacePosition {
        x: x.into(),
        y: y.into(),
    }
}

fn set<T>(event: *mut GestureEvent, option: i32, value: &T) {
    check(unsafe { ghostty_selection_gesture_event_set(event, option, address(value)) });
}

//! Keys and the pointer, sent to whoever they are for: the interface, the shortcuts, or the
//! program.

use super::state::{Effect, State};
use crate::{
    model::{KeyAction, KeyInput, Mods, MouseAction, MouseButton, MouseInput},
    settings::RightClick,
    ui::{PointerEvent, PointerKind, PointerShape},
};
use std::time::{Duration, Instant};
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{
        GetDoubleClickTime, GetKeyState, VIRTUAL_KEY, VK_CAPITAL, VK_CONTROL, VK_LCONTROL,
        VK_LMENU, VK_LSHIFT, VK_LWIN, VK_MENU, VK_NUMLOCK, VK_RCONTROL, VK_RETURN, VK_RMENU,
        VK_RSHIFT, VK_RWIN, VK_SCROLL, VK_SHIFT,
    },
    WindowsAndMessaging::{GetSystemMetrics, SM_CXDOUBLECLK},
};

/// How fast a selection grows while the pointer is above or below the grid. One line each.
const SCROLL_STEP: Duration = Duration::from_millis(40);
/// How often a program hears that the pointer moved. Programs read reports far slower than a hand
/// can cause them, and whatever else they are sent waits behind those reports.
const MOTION_STEP: Duration = Duration::from_millis(16);

/// Who the buttons belong to from the first press until all of them are up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Drag {
    #[default]
    None,
    Interface,
    Program,
    Selection,
    /// A right click that has yet to end.
    RightClick,
    Nothing,
}

#[derive(Default)]
pub struct Pointer {
    drag: Drag,
    held: Vec<MouseButton>,
    /// Pixels in the client area.
    pub at: (f32, f32),
    last_press: Option<Press>,
    /// Parts of a notch, from a wheel finer than notches. Sideways and up.
    wheel: (f32, f32),
    /// When to extend the selection again although the pointer rests.
    pub drag_at: Option<Instant>,
    /// When to report a move that came too soon after the last one.
    pub motion_at: Option<Instant>,
    last_motion: Option<Instant>,
    /// `None` where the terminal decides.
    pub shape: Option<PointerShape>,
}

struct Press {
    button: MouseButton,
    at: (f32, f32),
    time: Instant,
    clicks: u32,
}

impl Pointer {
    pub fn holds_any(&self) -> bool {
        !self.held.is_empty()
    }

    fn count_clicks(&mut self, button: MouseButton) -> u32 {
        let time = Instant::now();
        let interval = Duration::from_millis(unsafe { GetDoubleClickTime() }.into());
        let reach = unsafe { GetSystemMetrics(SM_CXDOUBLECLK) } as f32;
        let again = self.last_press.as_ref().filter(|last| {
            last.button == button
                && time.duration_since(last.time) <= interval
                && (last.at.0 - self.at.0).abs() <= reach
                && (last.at.1 - self.at.1).abs() <= reach
        });
        let clicks = again.map_or(1, |last| last.clicks + 1);
        self.last_press = Some(Press {
            button,
            at: self.at,
            time,
            clicks,
        });
        clicks
    }
}

pub fn is_modifier(virtual_key: u16) -> bool {
    [
        VK_SHIFT,
        VK_CONTROL,
        VK_MENU,
        VK_LSHIFT,
        VK_RSHIFT,
        VK_LCONTROL,
        VK_RCONTROL,
        VK_LMENU,
        VK_RMENU,
        VK_LWIN,
        VK_RWIN,
        VK_CAPITAL,
        VK_NUMLOCK,
        VK_SCROLL,
    ]
    .contains(&VIRTUAL_KEY(virtual_key))
}

/// The modifiers at the time of the message being handled.
pub fn modifiers() -> Mods {
    let state = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0.into()) };
    let held = |key| state(key) < 0;
    let locked = |key| state(key) & 1 != 0;
    let bits = [
        (held(VK_SHIFT), Mods::SHIFT),
        (held(VK_CONTROL), Mods::CTRL),
        (held(VK_MENU), Mods::ALT),
        (held(VK_LWIN) || held(VK_RWIN), Mods::SUPER),
        (locked(VK_CAPITAL), Mods::CAPS_LOCK),
        (locked(VK_NUMLOCK), Mods::NUM_LOCK),
        (held(VK_RSHIFT), Mods::RIGHT_SHIFT),
        (held(VK_RCONTROL), Mods::RIGHT_CTRL),
        (held(VK_RMENU), Mods::RIGHT_ALT),
        (held(VK_RWIN), Mods::RIGHT_SUPER),
    ];
    Mods(
        bits.iter()
            .filter(|(on, _)| *on)
            .fold(0, |all, (_, bit)| all | bit),
    )
}

/// Keys.
impl State {
    /// False if the key is left to Windows.
    pub fn key(&mut self, input: &KeyInput, dead: bool) -> bool {
        self.finish_motion();
        let key = input.virtual_key;
        if input.action == KeyAction::Release {
            // A program that never saw the press has no use for the release.
            let sent = self.sent_keys.iter().position(|sent| *sent == key);
            if let Some(index) = sent {
                self.sent_keys.swap_remove(index);
                if let Some(tab) = self.active_tab() {
                    tab.session.key(input);
                }
            }
            return sent.is_some();
        }
        if self.ui.panel_has_keys() {
            let response = self.ui.key(key, input.mods, &self.scene.model());
            let consumed = response.consumed;
            self.respond(response);
            return consumed;
        }
        // AltGr counts as Ctrl and Alt, and on its layouts it types text.
        let types =
            input.mods.has(Mods::CTRL | Mods::ALT) && input.text.chars().any(|c| !c.is_control());
        if !types
            && let Some(action) = self.scene.settings.keys.action_for(input.mods, key)
            && self.act(action)
        {
            return true;
        }
        if self.scene_tab_is_over() {
            if key == VK_RETURN.0 && input.action == KeyAction::Press {
                self.restart_tab();
            }
            return true;
        }
        if dead {
            return true;
        }
        let Some(tab) = self.active_tab() else {
            return true;
        };
        tab.session.key(input);
        if !is_modifier(key) {
            tab.session.clear_selection();
            self.touch();
        }
        if !self.sent_keys.contains(&key) {
            self.sent_keys.push(key);
        }
        true
    }

    /// Text that came without a key.
    pub fn text(&mut self, text: &str) {
        self.finish_motion();
        if self.ui.panel_has_keys() || self.scene_tab_is_over() {
            return;
        }
        if let Some(tab) = self.active_tab() {
            tab.session.clear_selection();
            tab.session.commit_text(text);
        }
        self.touch();
    }

    /// Puts together what arrives one UTF-16 unit at a time.
    pub fn text_units(&mut self, units: &[u16]) -> String {
        let units: Vec<u16> = self
            .high_surrogate
            .take()
            .into_iter()
            .chain(units.iter().copied())
            .collect();
        let mut text = String::new();
        for (index, decoded) in char::decode_utf16(units.iter().copied()).enumerate() {
            match decoded {
                Ok(c) => text.push(c),
                Err(error) if error.unpaired_surrogate() < 0xDC00 && index + 1 >= units.len() => {
                    self.high_surrogate = Some(error.unpaired_surrogate());
                }
                Err(_) => {}
            }
        }
        text
    }

    fn scene_tab_is_over(&mut self) -> bool {
        self.active_tab().is_some_and(|tab| tab.exit_code.is_some())
    }
}

/// The pointer.
impl State {
    pub fn pointer_move(&mut self, at: (f32, f32)) {
        self.pointer.at = at;
        if self.tell_interface(PointerKind::Move, 0) {
            self.pointer.motion_at = None;
            return;
        }
        match self.pointer.drag {
            Drag::None | Drag::Program => {
                let next = self.pointer.last_motion.map(|last| last + MOTION_STEP);
                self.pointer.motion_at = next.or(Some(Instant::now()));
                self.report_motion(Instant::now());
            }
            Drag::Selection => self.drag_selection(),
            _ => {}
        }
    }

    /// Reports the latest move once its time has come.
    pub fn report_motion(&mut self, now: Instant) {
        if self.pointer.motion_at.is_some_and(|at| at <= now) {
            self.pointer.motion_at = None;
            self.pointer.last_motion = Some(now);
            let button = self.pointer.held.first().copied();
            self.tell_program(MouseAction::Motion, button);
        }
    }

    /// Reports a waiting move now, because something is about to follow it.
    pub fn finish_motion(&mut self) {
        if let Some(at) = self.pointer.motion_at {
            self.report_motion(at);
        }
    }

    pub fn pointer_down(&mut self, button: MouseButton, at: (f32, f32)) {
        self.finish_motion();
        self.pointer.at = at;
        let clicks = self.pointer.count_clicks(button);
        let interface = self.tell_interface(PointerKind::Down(button), clicks);
        self.pointer.held.push(button);
        match self.pointer.drag {
            Drag::None if interface => self.pointer.drag = Drag::Interface,
            Drag::None => self.pointer.drag = self.start_drag(button),
            Drag::Program => {
                self.tell_program(MouseAction::Press, Some(button));
            }
            _ => {}
        }
    }

    fn start_drag(&mut self, button: MouseButton) -> Drag {
        self.touch();
        if self.tell_program(MouseAction::Press, Some(button)) {
            return Drag::Program;
        }
        match button {
            MouseButton::Left => {
                let (x, y) = self.grid_position();
                let time = self.started.elapsed();
                if let Some(tab) = self.active_tab() {
                    tab.session.select_press(x, y, time);
                }
                Drag::Selection
            }
            MouseButton::Right => Drag::RightClick,
            _ => Drag::Nothing,
        }
    }

    pub fn pointer_up(&mut self, button: MouseButton, at: (f32, f32)) {
        self.finish_motion();
        self.pointer.at = at;
        self.tell_interface(PointerKind::Up(button), 0);
        self.pointer.held.retain(|held| *held != button);
        match self.pointer.drag {
            Drag::Program => {
                self.tell_program(MouseAction::Release, Some(button));
            }
            Drag::Selection if button == MouseButton::Left => {
                self.end_selection();
                if self.scene.settings.copy_on_select {
                    let tab = self.active_tab();
                    let text = tab.and_then(|tab| tab.session.selection_text());
                    self.effects.extend(text.map(Effect::Copy));
                }
            }
            Drag::RightClick if button == MouseButton::Right => {
                match self.scene.settings.right_click {
                    RightClick::Menu => self.effects.push_back(Effect::TerminalMenu),
                    RightClick::Paste => self.paste_clipboard(),
                }
            }
            _ => {}
        }
        if self.pointer.held.is_empty() {
            self.pointer.drag = Drag::None;
        }
    }

    /// The pointer left the window, or another window took it.
    pub fn pointer_leave(&mut self) {
        self.let_go();
        self.tell_interface(PointerKind::Leave, 0);
    }

    /// Ends a drag in the shown tab, which gets the release that would otherwise go elsewhere.
    pub fn let_go(&mut self) {
        self.finish_motion();
        let drag = std::mem::take(&mut self.pointer.drag);
        for button in std::mem::take(&mut self.pointer.held) {
            if drag == Drag::Program {
                self.tell_program(MouseAction::Release, Some(button));
            }
        }
        if drag == Drag::Selection {
            self.end_selection();
        }
    }

    fn end_selection(&mut self) {
        self.pointer.drag_at = None;
        if let Some(tab) = self.active_tab() {
            tab.session.select_release();
        }
        self.redraw();
    }

    fn drag_selection(&mut self) {
        let (x, y) = self.grid_position();
        let block = modifiers().has(Mods::ALT);
        let outside = self
            .active_tab()
            .is_some_and(|tab| tab.session.select_drag(x, y, block));
        self.pointer.drag_at = outside.then(|| Instant::now() + SCROLL_STEP);
        self.redraw();
    }

    /// Keeps a selection growing while the pointer rests outside.
    pub fn drag_on(&mut self, now: Instant) {
        if self.pointer.drag_at.is_some_and(|at| at <= now) {
            self.drag_selection();
        }
    }

    /// `notches` go sideways to the right and up, away from people.
    pub fn wheel(&mut self, notches: (f32, f32), at: (f32, f32)) {
        self.finish_motion();
        self.pointer.at = at;
        if notches.1 != 0.0 && self.tell_interface(PointerKind::Wheel(notches.1), 0) {
            return;
        }
        let Some(tab) = self.active_tab() else {
            return;
        };
        let (x, y) = (notches.0, notches.1);
        let bar = tab.session.scrollbar();
        let shift = modifiers().has(Mods::SHIFT);
        // Without a history the program gets whole notches. It decides how far one goes.
        let notched = (tab.session.mouse_captured() && !shift) || bar.total <= bar.len;
        let step = if notched {
            1.0
        } else {
            tab.session.lines_per_notch() as f32
        };
        let whole = |part: &mut f32, moved: f32| {
            // Turning around must not work off what is left from the other way.
            if *part * moved < 0.0 {
                *part = 0.0;
            }
            *part += moved * step;
            let whole = part.trunc();
            *part -= whole;
            whole as isize
        };
        let right = whole(&mut self.pointer.wheel.0, x);
        let up = whole(&mut self.pointer.wheel.1, y);
        if !notched {
            if up != 0 {
                self.scroll(-up);
            }
            return;
        }
        for (count, forward, back) in [
            (up, MouseButton::WheelUp, MouseButton::WheelDown),
            (right, MouseButton::WheelRight, MouseButton::WheelLeft),
        ] {
            let button = if count > 0 { forward } else { back };
            for _ in 0..count.unsigned_abs() {
                self.tell_program(MouseAction::Press, Some(button));
            }
        }
    }

    /// True if the interface keeps the event to itself.
    fn tell_interface(&mut self, kind: PointerKind, clicks: u32) -> bool {
        let (x, y) = self.pointer.at;
        let event = PointerEvent {
            kind,
            x: x / self.scale,
            y: y / self.scale,
            clicks,
        };
        let response = self.ui.pointer(event, &self.scene.model());
        let consumed = response.consumed;
        let shape = self.respond(response);
        let free = matches!(self.pointer.drag, Drag::None | Drag::Interface);
        self.pointer.shape = shape.filter(|_| free);
        consumed && free
    }

    /// True if the program takes the event.
    fn tell_program(&mut self, action: MouseAction, button: Option<MouseButton>) -> bool {
        let (x, y) = self.grid_position();
        let any_held = self.pointer.holds_any();
        let mut input = MouseInput {
            action,
            button,
            x,
            y,
            mods: modifiers(),
        };
        let Some(tab) = self.active_tab() else {
            return false;
        };
        let mut taken = tab.session.mouse(&input, any_held);
        if !taken && action == MouseAction::Release {
            // Shift came down during the drag. The program still waits for its release.
            input.mods.0 &= !Mods::SHIFT;
            taken = tab.session.mouse(&input, any_held);
        }
        taken
    }

    fn grid_position(&self) -> (f32, f32) {
        let ((x, y), (left, top)) = (self.pointer.at, self.origin);
        (x - left, y - top)
    }
}

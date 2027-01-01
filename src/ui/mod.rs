//! The interface around the terminal: title bar, tabs, settings panel, and what floats over it.
//!
//! It gets the state of the app and input, and answers with what the app should do. It never
//! touches windows, sessions, files, or the clipboard. Everything is in DIP.

mod colors;
mod draw;
mod fields;
mod motion;
mod overlay;
mod panel;
mod search;
pub(crate) mod strings;
#[cfg(test)]
mod tests;
mod titlebar;
mod widgets;

use crate::{
    keys::Action,
    model::{Mods, MouseButton, Rgb, Scrollbar, Theme},
    settings::Settings,
    update::Status,
};
use colors::Colors;
use draw::{AppIcon, Canvas, Text};
use fields::Field;
pub(crate) use fields::with_page;
use motion::Motion;
use overlay::{BannerLayout, Tip, paint_drop_hint, paint_thumb, thumb, thumb_share};
pub(crate) use panel::chord_text;
use panel::{Layout, Panel};
use std::time::{Duration, Instant};
use strings::{Strings, strings};
use titlebar::{Growing, TitleBar};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::core::Result;

const TIP_DELAY: Duration = Duration::from_millis(600);
const BANNER_TIME: Duration = Duration::from_secs(6);
const THUMB_TIME: Duration = Duration::from_secs(1);
/// The terminal's scroll thumb shows when the pointer is this close to the right edge.
const THUMB_NEAR: f32 = 28.0;
/// One notch of the wheel.
const WHEEL_STEP: f32 = 66.0;
/// The panel's own thumb fits between its rows and its edge.
const PANEL_THUMB: f32 = 8.0;
/// A banner needs this much width next to the panel.
const BANNER_ROOM: f32 = 300.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SizeF {
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RectF {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl RectF {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }

    fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    fn overlaps(&self, other: Self) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    fn inset(self, x: f32, y: f32) -> Self {
        Self::new(
            self.x + x,
            self.y + y,
            (self.width - 2.0 * x).max(0.0),
            (self.height - 2.0 * y).max(0.0),
        )
    }

    fn shift(self, x: f32, y: f32) -> Self {
        Self::new(self.x + x, self.y + y, self.width, self.height)
    }

    /// The rest, and `width` at the right end.
    fn split_right(self, width: f32) -> (Self, Self) {
        let width = width.min(self.width);
        let rest = self.width - width;
        (
            Self {
                width: rest,
                ..self
            },
            Self::new(self.x + rest, self.y, width, self.height),
        )
    }

    /// As wide, but `height` tall and in the vertical middle.
    fn middle(self, height: f32) -> Self {
        let y = self.y + (self.height - height) / 2.0;
        Self { y, height, ..self }
    }
}

pub struct TabInfo {
    pub title: String,
    /// Something happened in this tab while another one was shown.
    pub attention: bool,
}

pub struct ThemeEntry {
    pub theme: Theme,
    pub imported: bool,
}

pub struct ShellEntry {
    pub label: String,
    pub command: String,
}

#[derive(Clone, Copy, Debug)]
pub struct WindowState {
    pub active: bool,
    pub maximized: bool,
    /// How far the maximized window reaches above the screen, where nobody sees it. Otherwise 0.
    pub overhang: f32,
    pub full_screen: bool,
    /// The buttons Windows draws in the top right corner.
    pub caption_buttons: SizeF,
}

pub struct UiModel<'a> {
    /// What the terminal is drawn with, so a previewed theme while there is one.
    pub theme: &'a Theme,
    pub settings: &'a Settings,
    pub tabs: &'a [TabInfo],
    pub active_tab: usize,
    /// Built-in themes first, then imported ones.
    pub themes: &'a [ThemeEntry],
    pub fonts: &'a [String],
    pub shells: &'a [ShellEntry],
    pub update: &'a Status,
    pub window: WindowState,
    pub korean: bool,
    pub reduce_motion: bool,
    pub high_contrast: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Theme,
    Look,
    Terminal,
    Shortcuts,
}

impl Page {
    pub(crate) fn label(self, strings: &Strings) -> &'static str {
        match self {
            Self::Theme => strings.theme,
            Self::Look => strings.look,
            Self::Terminal => strings.terminal,
            Self::Shortcuts => strings.shortcuts,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerAction {
    Undo,
    RestartShell,
    Update,
    /// Only takes the banner away.
    Dismiss,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BannerKind {
    Info,
    Problem,
    /// Stays until people answer it. Other banners go before it.
    Question,
}

#[derive(Clone, Debug)]
pub struct Banner {
    pub text: String,
    pub buttons: Vec<(String, BannerAction)>,
    pub kind: BannerKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropHint {
    ImportTheme,
    PastePath,
}

#[derive(Clone, Debug, PartialEq)]
#[expect(clippy::large_enum_variant, reason = "only a few exist at a time")]
pub enum UiAction {
    Run(Action),
    SelectTab(usize),
    CloseTab(usize),
    /// Open the native menu with its top right corner here.
    ShowMenu {
        x: f32,
        y: f32,
    },
    /// Apply now and save.
    Change(Settings),
    /// Draw with this theme, but do not save it.
    PreviewTheme(String),
    /// Draw with the theme from the settings again.
    EndPreview,
    ImportThemes,
    RemoveTheme(String),
    ResetPage(Page),
    OpenThemeSite,
    LookForUpdate,
    /// The page of the newer version.
    OpenDownload,
    CopyVersion,
    OpenRepository,
    OpenLicenses,
    PickStartFolder,
    /// The first row to show, as in `Scrollbar::offset`.
    ScrollTo(u64),
    Banner(BannerAction),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerShape {
    Arrow,
    Hand,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PointerKind {
    Move,
    Down(MouseButton),
    Up(MouseButton),
    /// In notches, positive away from the user.
    Wheel(f32),
    Leave,
}

#[derive(Clone, Copy, Debug)]
pub struct PointerEvent {
    pub kind: PointerKind,
    pub x: f32,
    pub y: f32,
    /// 2 for the second press of a double click.
    pub clicks: u32,
}

#[derive(Debug, Default)]
pub struct Response {
    /// The terminal must not get this input.
    pub consumed: bool,
    /// Carry them out in this order.
    pub actions: Vec<UiAction>,
    pub redraw: bool,
    /// `None` where the terminal decides.
    pub cursor: Option<PointerShape>,
}

/// Everything the pointer or the keyboard can be on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Id {
    TitleBar,
    Tab(usize),
    CloseTab(usize),
    NewTab,
    More,
    /// The terminal's scroll thumb.
    Thumb,

    Panel,
    PanelThumb,
    Back,
    ClosePanel,
    Pages,
    ClearSearch,
    Theme(usize),
    RemoveTheme(usize),
    /// Shown instead of the list when no theme has the typed name.
    NoTheme,
    Import,
    Site,
    ResetPage,
    Field(Field),
    ClearFolder,
    Choice(usize),
    Shortcut(usize),
    ResetShortcut(usize),
    Update,
    CopyVersion,
    Repository,
    Licenses,

    Banner,
    BannerButton(usize),
    Tip,
    DropHint,
}

/// Where the button went down.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    None,
    /// Not on the interface. Moves belong to the terminal until the button is up.
    Elsewhere,
    On {
        id: Id,
        part: u8,
        button: MouseButton,
        /// From the top of a thumb to the pointer.
        grab: f32,
    },
}

struct ShownBanner {
    banner: Banner,
    /// Starts over whenever the pointer leaves the banner.
    since: Option<Instant>,
    leaving: bool,
}

impl ShownBanner {
    fn new(banner: Banner) -> Self {
        Self {
            banner,
            since: None,
            leaving: false,
        }
    }
}

/// The tabs as last drawn, to see what changed.
#[derive(Default)]
struct Tabs {
    count: usize,
    active: usize,
    width: f32,
    scroll: f32,
    /// The tab that is gone since.
    closed: Option<usize>,
    /// A tab on its way in or out.
    growing: Option<(usize, bool)>,
    /// Where each was, also on its way. Empty once a single tab rests.
    drawn: Vec<RectF>,
    /// Where the other one of two tabs was when one came or went.
    from: Option<RectF>,
}

/// The views of the panel as last drawn, each with its scroll.
#[derive(Default)]
struct Views {
    shown: Option<(Layout, f32)>,
    leaving: Option<(Layout, f32)>,
}

/// Holds no graphics resources, so it outlives a lost device.
pub struct Ui {
    text: Text,
    app_icon: AppIcon,
    motion: Motion,
    size: SizeF,
    pointer: Option<(f32, f32)>,
    hover: Option<(Id, u8)>,
    /// Since when the pointer rests on `hover`. Set by the first frame that shows it.
    hover_since: Option<Instant>,
    /// Pressing hides the tooltip until the pointer moves on.
    tip_done: bool,
    press: Press,
    tabs: Tabs,
    panel: Panel,
    views: Views,
    banner: Option<ShownBanner>,
    /// A question that another banner went before.
    waiting: Option<Banner>,
    scrollbar: Scrollbar,
    /// The thumb was used and the next frame starts its timer.
    thumb_used: bool,
    thumb_since: Option<Instant>,
    drop_hint: Option<DropHint>,
}

impl Ui {
    pub fn new() -> Result<Self> {
        Ok(Self {
            text: Text::new()?,
            app_icon: AppIcon::new(),
            motion: Motion::new(),
            size: SizeF::default(),
            pointer: None,
            hover: None,
            hover_since: None,
            tip_done: false,
            press: Press::None,
            tabs: Tabs::default(),
            panel: Panel::new(),
            views: Views::default(),
            banner: None,
            waiting: None,
            scrollbar: Scrollbar::default(),
            thumb_used: false,
            thumb_since: None,
            drop_hint: None,
        })
    }

    /// Where the terminal goes, with the padding already removed.
    pub fn grid_area(&self, size: SizeF, model: &UiModel) -> RectF {
        let top = titlebar::height(model);
        let area = RectF::new(0.0, top, size.width, (size.height - top).max(0.0));
        let padding = model.settings.padding as f32;
        area.inset(padding, padding)
    }

    /// The color of the title bar and the window edge.
    pub fn bar_color(model: &UiModel) -> Rgb {
        Colors::new(model).bar
    }

    /// Whether the window can be dragged from here.
    pub fn caption_at(&self, x: f32, y: f32, model: &UiModel) -> bool {
        let corner = self.size.width - model.window.caption_buttons.width;
        x < corner && matches!(self.hit(x, y, model), Some((Id::TitleBar, _)))
    }

    #[cfg(test)]
    pub fn panel_open(&self) -> bool {
        self.panel.open
    }

    /// False while the panel shows the information about moa.
    pub fn settings_open(&self) -> bool {
        self.panel.shows_settings()
    }

    pub fn panel_has_keys(&self) -> bool {
        self.panel.has_keys(Panel::frame(self.size, 0.0))
    }

    /// Moves the keyboard between the panel and the terminal. False while the panel is closed.
    pub fn switch_keys(&mut self) -> bool {
        if self.panel.open {
            let to_panel = !self.panel_has_keys();
            self.panel.ring |= to_panel;
            self.panel.hold_keys(to_panel, Panel::frame(self.size, 0.0));
        }
        self.panel.open
    }

    /// The page of the settings that was open last.
    pub fn last_page(&self) -> Page {
        self.panel.page()
    }

    pub fn open_panel(&mut self, page: Page) -> Response {
        let mut out = Response {
            redraw: true,
            ..Default::default()
        };
        self.panel.show(page, &mut out);
        out
    }

    /// Opens the panel on the information about moa, also when it is open already.
    pub fn open_about(&mut self) -> Response {
        let mut out = Response {
            redraw: true,
            ..Default::default()
        };
        self.panel.show_about(&mut out);
        out
    }

    /// What the header of the panel says. `None` while the panel is closed.
    #[cfg(test)]
    pub fn panel_title(&self, model: &UiModel) -> Option<&'static str> {
        let layout = self.panel_layout(model)?;
        let [(_, header), ..] = layout.groups();
        header.iter().find_map(|item| match item.kind {
            widgets::Kind::Title(title) => Some(title),
            _ => None,
        })
    }

    /// Carries `EndPreview` when a theme was being tried.
    pub fn close_panel(&mut self) -> Response {
        let mut out = Response {
            redraw: true,
            ..Default::default()
        };
        self.panel.close(&mut out);
        out
    }

    /// Replaces the current banner, but a question waits until any other kind is gone.
    pub fn show_banner(&mut self, banner: Banner) {
        let is_question = banner.kind == BannerKind::Question;
        let goes_first =
            |shown: &ShownBanner| !shown.leaving && shown.banner.kind != BannerKind::Question;
        if is_question && self.banner.as_ref().is_some_and(goes_first) {
            self.waiting = Some(banner);
            return;
        }
        let old = self.banner.replace(ShownBanner::new(banner));
        if is_question {
            self.waiting = None;
        } else if let Some(old) = old
            && old.banner.kind == BannerKind::Question
            && !old.leaving
        {
            self.waiting = Some(old.banner);
        }
    }

    /// Whether a banner shows this button.
    pub fn offers(&self, action: BannerAction) -> bool {
        self.banner.as_ref().is_some_and(|shown| {
            let mut buttons = shown.banner.buttons.iter();
            !shown.leaving && buttons.any(|(_, offered)| *offered == action)
        })
    }

    #[cfg(test)]
    pub fn banner(&self) -> Option<&Banner> {
        self.banner.as_ref().map(|shown| &shown.banner)
    }

    /// The middle of a button in the banner, in DIP.
    #[cfg(test)]
    pub fn banner_button(&self, index: usize, model: &UiModel) -> (f32, f32) {
        self.banner_layout(model).unwrap().buttons[index].center()
    }

    /// Takes back a banner whose button makes no sense any more.
    pub fn withdraw_banner(&mut self, action: BannerAction) {
        if let Some(shown) = &mut self.banner
            && let buttons = &shown.banner.buttons
            && buttons.iter().any(|(_, offered)| *offered == action)
        {
            shown.leaving = true;
        }
    }

    /// Call it when a tab goes, because the next frame only shows that there is one less.
    pub fn tab_closed(&mut self, index: usize) {
        self.tabs.closed = Some(index);
    }

    pub fn set_scroll(&mut self, scrollbar: Scrollbar) {
        let below = |bar: Scrollbar| bar.total.saturating_sub(bar.offset + bar.len);
        // New output at the bottom changes the offset, new output below the view the distance
        // to the end. Only scrolling changes both.
        if scrollbar.offset != self.scrollbar.offset && below(scrollbar) != below(self.scrollbar) {
            self.thumb_used = true;
        }
        self.scrollbar = scrollbar;
    }

    pub fn set_drop_hint(&mut self, hint: Option<DropHint>) {
        self.drop_hint = hint;
    }

    /// When to paint again although nothing happens: a tooltip appears, or a banner goes away.
    pub fn wake_at(&self) -> Option<Instant> {
        self.motion.wake()
    }
}

impl Ui {
    /// Keep sending moves after a consumed `Down` until the `Up`, also from outside the window.
    /// Send `Leave` when the pointer leaves the window or its capture is lost.
    pub fn pointer(&mut self, event: PointerEvent, model: &UiModel) -> Response {
        let mut out = Response::default();
        let PointerEvent { kind, x, y, .. } = event;
        let was_near = self.near_edge(model);
        self.pointer = (kind != PointerKind::Leave).then_some((x, y));
        let mut changed = self.refresh_hover(model);
        out.consumed = match self.press {
            Press::None => self.hover.is_some(),
            Press::Elsewhere => false,
            Press::On { .. } => true,
        };
        match (kind, self.press) {
            (PointerKind::Move, Press::On { .. }) => self.drag((x, y), model, &mut out),
            (PointerKind::Down(button), Press::None) => {
                self.press = Press::Elsewhere;
                let panel = Panel::frame(self.size, titlebar::height(model));
                if self.hover.is_none() || matches!(self.hover, Some((Id::Tab(_) | Id::NewTab, _)))
                {
                    self.panel.hold_keys(false, panel);
                } else if panel.contains(x, y) {
                    self.panel.hold_keys(true, panel);
                }
                if let Some((id, part)) = self.hover {
                    self.tip_done = true;
                    let mut grab = 0.0;
                    if button == MouseButton::Left {
                        grab = self.press_on(id, (x, y), model, &mut out);
                    }
                    self.press = Press::On {
                        id,
                        part,
                        button,
                        grab,
                    };
                }
                changed = true;
            }
            (PointerKind::Up(_), Press::Elsewhere) => self.press = Press::None,
            (
                PointerKind::Up(up),
                Press::On {
                    id, part, button, ..
                },
            ) if up == button => {
                self.press = Press::None;
                if self.hover == Some((id, part)) {
                    self.release_on((id, part), button, x, model, &mut out);
                }
                changed = true;
            }
            (PointerKind::Wheel(notches), Press::None) => match self.hover {
                None | Some((Id::Thumb, _)) => out.consumed = false,
                Some((Id::TitleBar | Id::Tab(_) | Id::CloseTab(_), _)) => {
                    let bar = TitleBar::new(self.size, model, 0.0, None);
                    let scroll = self.tabs.scroll - notches * WHEEL_STEP;
                    self.tabs.scroll = scroll.clamp(0.0, bar.max_scroll);
                    changed = true;
                }
                Some(_) => {
                    self.panel.scroll -= notches * WHEEL_STEP;
                    changed = true;
                }
            },
            (PointerKind::Leave, _) => self.press = Press::None,
            _ => {}
        }
        // Scrolling, closing, and the like move things away from under the pointer.
        self.settle(model);
        changed |= self.refresh_hover(model);
        let near = self.near_edge(model);
        self.thumb_used |= was_near && !near;
        out.redraw = changed || was_near != near || !out.actions.is_empty();
        out.cursor = match self.hover {
            _ if self.press == Press::Elsewhere => None,
            Some((Id::Site, _)) => Some(PointerShape::Hand),
            Some(_) => Some(PointerShape::Arrow),
            None => None,
        };
        out
    }

    /// Ask this before the app's own shortcuts, because the panel can be recording one. While the
    /// panel has the keyboard, it runs those shortcuts itself, and the terminal gets no keys at
    /// all. What is not consumed then belongs to Windows, like Alt+F4.
    pub fn key(&mut self, virtual_key: u16, mods: Mods, model: &UiModel) -> Response {
        let mut out = Response::default();
        if self.panel_has_keys()
            && let Some(layout) = self.panel_layout(model)
        {
            self.panel.key(virtual_key, mods, &layout, model, &mut out);
            self.settle(model);
        }
        out
    }

    fn drag(&mut self, (x, y): (f32, f32), model: &UiModel, out: &mut Response) {
        let Press::On { id, grab, .. } = self.press else {
            return;
        };
        match id {
            Id::Thumb => {
                let area = self.thumb_area(model);
                if let Some(thumb) = self.thumb(model) {
                    let Scrollbar { total, len, .. } = self.scrollbar;
                    let share = thumb_share(area, thumb, y - grab);
                    let offset = (f64::from(share) * (total - len) as f64).round() as u64;
                    if offset != self.scrollbar.offset {
                        out.actions.push(UiAction::ScrollTo(offset));
                    }
                }
            }
            Id::PanelThumb => {
                if let Some(layout) = self.panel_layout(model)
                    && let Some(thumb) = panel_thumb(&layout, self.panel.scroll)
                {
                    let share = thumb_share(layout.viewport, thumb, y - grab);
                    self.panel.scroll = share * layout.max_scroll();
                    out.redraw = true;
                }
            }
            Id::Field(_) => self.slide(id, x, model, out),
            _ => {}
        }
    }

    /// The left button went down. Returns the distance from the top of a thumb.
    fn press_on(&mut self, id: Id, (x, y): (f32, f32), model: &UiModel, out: &mut Response) -> f32 {
        match id {
            Id::Tab(index) if index != model.active_tab => {
                out.actions.push(UiAction::SelectTab(index));
            }
            Id::Thumb => return self.thumb(model).map_or(0.0, |thumb| y - thumb.y),
            Id::PanelThumb => {
                let layout = self.panel_layout(model);
                let thumb = layout.and_then(|layout| panel_thumb(&layout, self.panel.scroll));
                return thumb.map_or(0.0, |thumb| y - thumb.y);
            }
            Id::Tab(_)
            | Id::CloseTab(_)
            | Id::NewTab
            | Id::More
            | Id::TitleBar
            | Id::Panel
            | Id::Banner
            | Id::BannerButton(_) => {}
            _ => {
                self.panel.press(id, out);
                self.slide(id, x, model, out);
            }
        }
        0.0
    }

    /// A slider follows the pointer from the moment it is pressed.
    fn slide(&mut self, id: Id, x: f32, model: &UiModel, out: &mut Response) {
        if let Some(layout) = self.panel_layout(model)
            && layout.is_slider(id)
        {
            self.panel.activate((id, 0), x, &layout, model, out);
        }
    }

    fn release_on(
        &mut self,
        (id, part): (Id, u8),
        button: MouseButton,
        x: f32,
        model: &UiModel,
        out: &mut Response,
    ) {
        match (id, button) {
            (Id::CloseTab(index), MouseButton::Left)
            | (Id::Tab(index) | Id::CloseTab(index), MouseButton::Middle) => {
                out.actions.push(UiAction::CloseTab(index));
            }
            (_, button) if button != MouseButton::Left => {}
            (Id::NewTab, _) => out.actions.push(UiAction::Run(Action::NewTab)),
            (Id::More, _) => {
                let more = TitleBar::new(self.size, model, 0.0, None).more;
                out.actions.push(UiAction::ShowMenu {
                    x: more.right(),
                    y: more.bottom() + 4.0,
                });
            }
            (Id::BannerButton(index), _) => {
                if let Some(shown) = &mut self.banner
                    && let Some((_, action)) = shown.banner.buttons.get(index)
                {
                    shown.leaving = true;
                    out.actions.push(UiAction::Banner(*action));
                }
            }
            _ => {
                if let Some(layout) = self.panel_layout(model)
                    && !layout.is_slider(id)
                {
                    self.panel.activate((id, part), x, &layout, model, out);
                }
            }
        }
    }

    fn settle(&mut self, model: &UiModel) {
        if let Some(layout) = self.panel_layout(model) {
            self.panel.settle(&layout);
        }
    }

    /// `None` while the panel is closed.
    fn panel_layout(&self, model: &UiModel) -> Option<Layout> {
        self.panel.open.then(|| self.any_panel_layout(model))
    }

    fn any_panel_layout(&self, model: &UiModel) -> Layout {
        let frame = Panel::frame(self.size, titlebar::height(model));
        let hover = self.hover.map(|(id, _)| id);
        self.panel.layout(&self.text, model, frame, hover)
    }

    fn banner_layout(&self, model: &UiModel) -> Option<BannerLayout> {
        let shown = self.banner.as_ref()?;
        let top = titlebar::height(model);
        let mut area = RectF::new(0.0, top, self.size.width, self.size.height - top);
        let panel = Panel::frame(self.size, top);
        // Beside the panel, or over it when the panel takes the whole window.
        if self.panel.open && panel.x > BANNER_ROOM {
            area.width = panel.x;
        }
        Some(BannerLayout::new(&self.text, &shown.banner, area))
    }

    /// The room for the terminal's scroll thumb.
    fn thumb_area(&self, model: &UiModel) -> RectF {
        let top = titlebar::height(model);
        RectF::new(0.0, top, self.size.width, self.size.height - top).inset(0.0, 3.0)
    }

    fn thumb(&self, model: &UiModel) -> Option<RectF> {
        let Scrollbar { total, offset, len } = self.scrollbar;
        thumb(
            self.thumb_area(model),
            total as f32,
            offset as f32,
            len as f32,
        )
    }

    fn near_edge(&self, model: &UiModel) -> bool {
        self.pointer.is_some_and(|(x, y)| {
            x >= self.size.width - THUMB_NEAR
                && self.thumb_area(model).contains(x, y)
                && matches!(self.hover, None | Some((Id::Thumb, _)))
        })
    }

    fn hit(&self, x: f32, y: f32, model: &UiModel) -> Option<(Id, u8)> {
        if let Some(banner) = self.banner_layout(model)
            && banner.frame.contains(x, y)
            && self.banner.as_ref().is_some_and(|shown| !shown.leaving)
        {
            let mut buttons = banner.buttons.iter();
            let on_button = buttons.position(|button| button.contains(x, y));
            return Some((on_button.map_or(Id::Banner, Id::BannerButton), 0));
        }
        if let Some(layout) = self.panel_layout(model)
            && layout.frame.contains(x, y)
        {
            let scroll = self.panel.scroll;
            let on_thumb = panel_thumb(&layout, scroll).is_some_and(|thumb| thumb.contains(x, y));
            return if on_thumb {
                Some((Id::PanelThumb, 0))
            } else {
                Some(layout.hit(x, y, scroll).unwrap_or((Id::Panel, 0)))
            };
        }
        let bar = TitleBar::new(self.size, model, self.tabs.scroll, None);
        if bar.rect.contains(x, y) {
            return Some((bar.hit(x, y).unwrap_or(Id::TitleBar), 0));
        }
        let thumb = self.thumb(model)?;
        thumb.contains(x, y).then_some((Id::Thumb, 0))
    }

    /// True when the pointer is on something else than before.
    fn refresh_hover(&mut self, model: &UiModel) -> bool {
        let before = self.hover;
        self.hover = self.hovered(model);
        // A theme shows its remove button only once the pointer is on it.
        if self.hover != before {
            self.hover = self.hovered(model);
        }
        let on_banner =
            |hover: Option<(Id, u8)>| matches!(hover, Some((Id::Banner | Id::BannerButton(_), _)));
        if on_banner(before)
            && !on_banner(self.hover)
            && let Some(shown) = &mut self.banner
        {
            shown.since = None;
        }
        let changed = self.hover != before;
        if changed {
            self.hover_since = None;
            self.tip_done = false;
        }
        changed
    }

    fn hovered(&self, model: &UiModel) -> Option<(Id, u8)> {
        let (x, y) = self.pointer?;
        match self.press {
            Press::None => self.hit(x, y, model),
            Press::Elsewhere => None,
            // Dragged things stay lit, and nothing else lights up.
            Press::On { id, part, .. } => {
                let dragged = matches!(id, Id::Thumb | Id::PanelThumb | Id::Field(_));
                let still = self.hit(x, y, model) == Some((id, part));
                (dragged || still).then_some((id, part))
            }
        }
    }
}

/// Along the right edge of the panel's content.
fn panel_thumb(layout: &Layout, scroll: f32) -> Option<RectF> {
    let viewport = layout.viewport;
    thumb(
        viewport.inset(0.0, 3.0),
        layout.content_height,
        scroll,
        viewport.height,
    )
    .map(|thumb| RectF {
        x: viewport.right() - PANEL_THUMB,
        width: PANEL_THUMB,
        ..thumb
    })
}

impl Ui {
    /// Call it after the terminal is drawn. True while something still moves, so paint again for
    /// the next frame. Otherwise see `wake_at`.
    pub fn paint(
        &mut self,
        dc: &ID2D1DeviceContext,
        size: SizeF,
        model: &UiModel,
        now: Instant,
    ) -> Result<bool> {
        self.size = size;
        self.motion.begin(now, !model.reduce_motion);
        let growing = self.follow_tabs(model);
        self.settle(model);
        self.refresh_hover(model);

        let motion = &mut self.motion;
        let tab_scroll = motion.value((Id::TitleBar, 1), self.tabs.scroll, self.tabs.scroll, 120);
        let mut bar = TitleBar::new(size, model, tab_scroll, growing);
        bar.glide(growing, &self.text, model);

        let open = motion.value((Id::Panel, 1), f32::from(self.panel.open), 0.0, 180);
        let panel = (open > 0.0).then(|| self.any_panel_layout(model));
        let at = self.follow_panel(panel.as_ref());

        if std::mem::take(&mut self.thumb_used) {
            self.thumb_since = Some(now);
        }
        let held = |wanted: Id| matches!(self.press, Press::On { id, .. } if id == wanted);
        let shown = self.near_edge(model)
            || held(Id::Thumb)
            || self
                .thumb_since
                .is_some_and(|since| !self.motion.reached(since, THUMB_TIME));
        let thumb_alpha = self
            .motion
            .value((Id::Thumb, 1), f32::from(shown), 0.0, 150);
        let thumb = self.thumb(model);

        let mut banner_alpha = 0.0;
        let mut comes_back = false;
        if let Some(shown) = &mut self.banner {
            let stays = shown.banner.kind == BannerKind::Question
                || matches!(self.hover, Some((Id::Banner | Id::BannerButton(_), _)));
            let since = *shown.since.get_or_insert(now);
            shown.leaving |= !stays && self.motion.reached(since, BANNER_TIME);
            let target = f32::from(!shown.leaving);
            banner_alpha = self.motion.value((Id::Banner, 1), target, 0.0, 160);
            if shown.leaving && banner_alpha == 0.0 {
                self.banner = self.waiting.take().map(ShownBanner::new);
                comes_back = self.banner.is_some();
            }
        }
        let banner = self.banner_layout(model);

        let since = *self.hover_since.get_or_insert(now);
        let tip = self
            .tip(model, &bar, panel.as_ref())
            .filter(|_| !self.tip_done && self.motion.reached(since, TIP_DELAY));

        let colors = Colors::new(model);
        let mut canvas = Canvas::new(
            dc,
            &self.text,
            &self.app_icon,
            &mut self.motion,
            colors,
            self.hover,
        )?;
        if let Some(thumb) = thumb {
            canvas.faded(thumb_alpha, |canvas| {
                paint_thumb(canvas, Id::Thumb, thumb, held(Id::Thumb));
                Ok(())
            })?;
        }
        bar.paint(&mut canvas, model)?;
        self.tabs.drawn = bar.lone.map_or(bar.tabs, |(tab, _)| vec![tab]);
        if let Some(layout) = panel {
            let away = (1.0 - open) * (size.width - layout.frame.x + 28.0);
            let key = (Id::Panel, 2 + self.panel.view_index());
            let scroll = canvas
                .motion
                .value(key, self.panel.scroll, self.panel.scroll, 100)
                // The list may have become shorter.
                .min(layout.max_scroll());
            let shown = (layout, scroll);
            let leaving = self.views.leaving.as_ref();
            let held = held(Id::PanelThumb);
            canvas.shifted(away, 0.0, |canvas| {
                self.panel.paint(canvas, model, &shown, leaving, at, held)
            })?;
            self.views.shown = Some(shown);
        }
        if let (Some(layout), Some(shown)) = (&banner, &self.banner) {
            canvas.shifted(0.0, (1.0 - banner_alpha) * 8.0, |canvas| {
                canvas.faded(banner_alpha, |canvas| layout.paint(canvas, &shown.banner))
            })?;
        }
        if let Some(hint) = self.drop_hint {
            let overhang = model.window.overhang;
            let area = RectF::new(0.0, 0.0, size.width, size.height - overhang);
            let alpha = canvas.motion.value((Id::DropHint, 0), 1.0, 0.0, 120);
            canvas.shifted(0.0, overhang, |canvas| {
                canvas.faded(alpha, |canvas| {
                    paint_drop_hint(canvas, hint, area, strings(model.korean))
                })
            })?;
        }
        if let Some((tip, target)) = tip {
            let rect = tip.place(&self.text, target, size);
            let alpha = canvas.motion.value((Id::Tip, 0), 1.0, 0.0, 100);
            canvas.faded(alpha, |canvas| tip.paint(canvas, rect))?;
        }
        Ok(self.motion.end() || comes_back)
    }

    /// Notices opened, closed, and newly chosen tabs, and keeps the active one in view.
    fn follow_tabs(&mut self, model: &UiModel) -> Option<Growing> {
        const KEY: (Id, u8) = (Id::TitleBar, 0);
        let count = model.tabs.len();
        let tabs = &mut self.tabs;
        if count != tabs.count {
            let closed = tabs.closed.take().unwrap_or(tabs.active);
            tabs.growing = if tabs.count > 0 && count == tabs.count + 1 {
                Some((model.active_tab, false))
            } else if count + 1 == tabs.count {
                Some((closed.min(count), true))
            } else {
                None
            };
            tabs.from = tabs.growing.and_then(|(index, _)| {
                let other = 1usize.checked_sub(index)?;
                tabs.drawn.get(other).copied()
            });
            self.motion.restart(KEY);
        }
        if (count, model.active_tab, self.size.width) != (tabs.count, tabs.active, tabs.width) {
            let bar = TitleBar::new(self.size, model, tabs.scroll, None);
            let scroll = tabs.scroll.min(bar.max_scroll);
            tabs.scroll = bar.reveal(model.active_tab, scroll);
            (tabs.count, tabs.active, tabs.width) = (count, model.active_tab, self.size.width);
        }
        let (index, closing) = tabs.growing?;
        // The title of a lone tab has a longer way to go.
        let far = matches!((count, index, closing), (2, 1, false) | (1, _, true));
        let time = if far { 200 } else { 140 };
        let progress = self.motion.value(KEY, 1.0, 0.0, time);
        if progress == 1.0 {
            tabs.growing = None;
            return None;
        }
        Some(Growing {
            index,
            share: if closing { 1.0 - progress } else { progress },
            closing,
            from: tabs.from,
        })
    }

    /// Notices when the panel goes to a list or back. Returns how much of the list is in view, from
    /// 0 to 1.
    fn follow_panel(&mut self, layout: Option<&Layout>) -> f32 {
        let views = &mut self.views;
        let Some(layout) = layout else {
            *views = Views::default();
            return 0.0;
        };
        let depth = layout.depth();
        let at = self.motion.value((Id::Back, 1), depth, depth, 180);
        if let Some(left) = views.shown.take_if(|(shown, _)| shown.depth() != depth) {
            views.leaving = Some(left);
        }
        views
            .leaving
            .take_if(|(left, _)| at == depth || !left.fits_beside(layout));
        if views.leaving.is_some() { at } else { depth }
    }

    /// The tooltip for what the pointer is on, and what it belongs to.
    fn tip(&self, model: &UiModel, bar: &TitleBar, panel: Option<&Layout>) -> Option<(Tip, RectF)> {
        let strings = strings(model.korean);
        let keys = |action: Action| match model.settings.keys.chord(action) {
            None => String::new(),
            chord => chord_text(chord, strings),
        };
        let (id, _) = self.hover?;
        let on_panel = |text: &str, keys: &str| {
            let rect = panel?.rect(id, self.panel.scroll)?;
            Some((text.to_owned(), keys.to_owned(), rect))
        };
        let (text, keys, target) = match id {
            Id::NewTab => {
                let info = Action::NewTab.info();
                let name = if model.korean {
                    info.korean
                } else {
                    info.english
                };
                (name.into(), keys(Action::NewTab), bar.new_tab)
            }
            Id::More => (strings.menu.into(), String::new(), bar.more),
            Id::CloseTab(index) => {
                let active = index == model.active_tab;
                let keys = if active {
                    keys(Action::CloseTab)
                } else {
                    String::new()
                };
                (strings.close.into(), keys, *bar.tabs.get(index)?)
            }
            Id::Tab(index) if bar.cut_off(index, &self.text, model) => {
                let title = model.tabs[index].title.clone();
                (title, String::new(), bar.tabs[index])
            }
            // While searching, Esc does not close the panel.
            Id::ClosePanel if self.panel.searching() => on_panel(strings.close, "")?,
            Id::ClosePanel => on_panel(strings.close, strings.escape)?,
            Id::ClearSearch => on_panel(strings.clear_search, strings.escape)?,
            Id::Back => on_panel(strings.back, strings.escape)?,
            Id::RemoveTheme(_) => on_panel(strings.remove, strings.delete)?,
            Id::ClearFolder => on_panel(strings.use_home_folder, strings.delete)?,
            Id::ResetShortcut(_) => on_panel(strings.reset, "")?,
            _ => return None,
        };
        Some((Tip { text, keys }, target))
    }
}

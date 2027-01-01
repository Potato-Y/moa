//! The settings panel. One list of items decides what is drawn, what the pointer hits, and where
//! the keyboard goes.

use super::{
    Id, Page, RectF, Response, SizeF, UiAction, UiModel,
    draw::{Canvas, Icon, Text, Type},
    fields::{Control, Field, LOOK, TERMINAL, with_page},
    overlay::paint_thumb,
    panel_thumb,
    search::Search,
    strings::{Strings, strings},
    widgets::{
        ABOUT_ROW, BLEED, BUTTON, Item, Kind, ROW, ShortcutParts, TALL_ROW, remove_button, stacked,
    },
};
use crate::{
    keys::{ACTIONS, Action, Chord},
    model::{Mods, Rgb},
    settings::Settings,
    update::Status,
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::Result;

const WIDTH: f32 = 340.0;
const MARGIN: f32 = 8.0;
const PADDING: f32 = 16.0;
const RADIUS: f32 = 12.0;
/// Below this window width the panel takes all of it.
const NARROW: f32 = 560.0;
const HEADER: f32 = 48.0;
/// The gap between a line and the rows around it.
const GROUP_GAP: f32 = 17.0;
/// How many steps Page Up and Page Down take.
const BIG_STEP: i32 = 10;
/// Modifiers a finger holds down, unlike Caps Lock.
const HELD: u16 = Mods::SHIFT | Mods::CTRL | Mods::ALT | Mods::SUPER;
/// A list with more themes than this gets a hint that it can be searched.
const MANY_THEMES: usize = 8;

const PAGES: [Page; 4] = [Page::Theme, Page::Look, Page::Terminal, Page::Shortcuts];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum View {
    Page(Page),
    /// Reached from the Look page.
    Fonts,
    /// Reached from the Terminal page.
    Shells,
    /// Not a part of the settings. Keeps the page they showed last.
    About(Page),
}

impl View {
    fn page(self) -> Page {
        match self {
            Self::Page(page) | Self::About(page) => page,
            Self::Fonts => Page::Look,
            Self::Shells => Page::Terminal,
        }
    }
}

/// Waiting for the new keys of one action.
struct Recording {
    row: usize,
    /// The last keys pressed cannot be a shortcut.
    refused: bool,
}

pub struct Panel {
    pub open: bool,
    /// Otherwise the terminal has the keyboard, although the panel is open.
    holds_keys: bool,
    view: View,
    /// `None`, or something that is gone by now: the first or the chosen item of the page.
    focus: Option<Id>,
    /// Only after keyboard use.
    pub ring: bool,
    pub scroll: f32,
    /// Bring the focus into view at the next chance.
    reveal: bool,
    /// The name of the theme that is shown but not saved. Lives while a theme has the focus.
    preview: Option<String>,
    /// Only on the theme page. It outlives closing until the panel opens again, so the list does not
    /// change while the panel slides away.
    search: Search,
    recording: Option<Recording>,
    /// The row that got a new shortcut, and the action that lost it.
    taken: Option<(usize, Action)>,
    /// What a look for a new version leaves empty, so nothing moves under the pointer.
    looking_room: f32,
}

pub struct Layout {
    view: View,
    pub frame: RectF,
    /// Where the content shows. It is laid out as if it were not scrolled.
    pub viewport: RectF,
    pub content_height: f32,
    header: Vec<Item>,
    content: Vec<Item>,
    footer: Vec<Item>,
}

impl Layout {
    /// 1 for a list, which lies to the right of its page, and 0 for everything else.
    pub fn depth(&self) -> f32 {
        f32::from(matches!(self.view, View::Fonts | View::Shells))
    }

    /// Whether these can lie side by side in the panel, as a page and its list do.
    pub fn fits_beside(&self, other: &Self) -> bool {
        let about = |layout: &Self| matches!(layout.view, View::About(_));
        let same_page = self.view.page() == other.view.page();
        same_page && !about(self) && !about(other) && self.frame == other.frame
    }

    pub fn max_scroll(&self) -> f32 {
        (self.content_height - self.viewport.height).max(0.0)
    }

    fn items(&self) -> impl DoubleEndedIterator<Item = &Item> {
        self.header.iter().chain(&self.content).chain(&self.footer)
    }

    pub fn item(&self, id: Id) -> Option<&Item> {
        self.items().find(|item| item.id == Some(id))
    }

    /// For tests: the items of each part, and whether that part stays in place.
    #[cfg(test)]
    pub fn groups(&self) -> [(bool, &[Item]); 3] {
        [
            (true, &self.header),
            (false, &self.content),
            (true, &self.footer),
        ]
    }

    pub fn is_slider(&self, id: Id) -> bool {
        self.item(id).is_some_and(|item| {
            matches!(
                item.kind,
                Kind::Field {
                    control: Control::Slider(_),
                    ..
                }
            )
        })
    }

    /// Where an item is on screen.
    pub fn rect(&self, id: Id, scroll: f32) -> Option<RectF> {
        let in_content = self.content.iter().find(|item| item.id == Some(id));
        match in_content {
            Some(item) => Some(item.rect.shift(0.0, -scroll)),
            None => self.item(id).map(|item| item.rect),
        }
    }

    pub fn hit(&self, x: f32, y: f32, scroll: f32) -> Option<(Id, u8)> {
        let content_y = self.viewport.contains(x, y).then_some(y + scroll);
        let content = content_y.map(|y| (&self.content, y));
        let fixed = [(&self.header, y), (&self.footer, y)];
        // Buttons in a row come after the row and win.
        fixed.into_iter().chain(content).find_map(|(items, y)| {
            items
                .iter()
                .rev()
                .find_map(|item| Some((item.id?, item.part_at(x, y)?)))
        })
    }

    /// Where Tab goes, in order. A list is one stop, at the row that has the focus or the chosen
    /// one, followed by the button in that row.
    fn stops(&self, focus: Option<Id>) -> Vec<Id> {
        let current = focus
            .and_then(|id| self.row_near(id))
            .or_else(|| self.chosen_row());
        self.items()
            .filter_map(|item| item.id)
            .filter(|id| row_of(*id).is_none_or(|row| Some(row) == current))
            .collect()
    }

    /// The row `id` is or belongs to. After a theme is removed, the next one that is shown, or the
    /// last one.
    fn row_near(&self, id: Id) -> Option<Id> {
        let row = row_of(id)?;
        let Id::Theme(index) = row else {
            return self.item(id).and(Some(row));
        };
        let mut themes = self
            .content
            .iter()
            .filter_map(|item| item.id)
            .filter(|id| matches!(id, Id::Theme(_)));
        let next = |id: &Id| matches!(id, Id::Theme(shown) if *shown >= index);
        themes.clone().find(next).or_else(|| themes.next_back())
    }

    fn chosen_row(&self) -> Option<Id> {
        let chosen = self.content.iter().find(|item| {
            matches!(
                item.kind,
                Kind::Theme { chosen: true, .. } | Kind::Choice { chosen: true, .. }
            )
        });
        let mut rows = self.content.iter().filter_map(|item| item.id);
        chosen
            .and_then(|item| item.id)
            .or_else(|| rows.find(|id| row_of(*id).is_some()))
    }
}

fn hides_terminal(frame: RectF) -> bool {
    frame.x <= MARGIN
}

/// The list row an item is or belongs to.
fn row_of(id: Id) -> Option<Id> {
    match id {
        Id::Theme(_) | Id::Choice(_) | Id::Shortcut(_) => Some(id),
        Id::RemoveTheme(index) => Some(Id::Theme(index)),
        Id::ResetShortcut(index) => Some(Id::Shortcut(index)),
        _ => None,
    }
}

/// Collects the items of a page from top to bottom.
struct Column {
    items: Vec<Item>,
    /// The text column. Rows reach `BLEED` out of it.
    x: f32,
    width: f32,
    y: f32,
}

impl Column {
    fn row(&mut self, height: f32) -> RectF {
        let rect = RectF::new(self.x - BLEED, self.y, self.width + 2.0 * BLEED, height);
        self.y += height;
        rect
    }

    fn push(&mut self, id: impl Into<Option<Id>>, rect: RectF, kind: Kind) {
        self.items.push(Item {
            id: id.into(),
            rect,
            kind,
        });
    }

    /// The import button and the line about the site.
    fn import(&mut self, text: &Text, strings: &'static Strings) {
        let button = RectF::new(self.x, self.y, self.width, BUTTON);
        let kind = Kind::Button {
            label: strings.import_themes,
            enabled: true,
        };
        self.push(Id::Import, button, kind);
        let y = button.bottom() + 8.0;
        let site = strings.theme_site;
        let line = strings.drop_themes.replace("{}", site);
        let start = line.find(site).unwrap_or(0);
        let part = start..start + site.len();
        let height = text.height(&line, Type::Small, self.width);
        let link = text.find(&line, Type::Small, self.width, part.clone());
        let rect = RectF::new(self.x, y, self.width, height);
        let kind = Kind::Linked {
            text: line,
            link: part,
        };
        self.push(None, rect, kind);
        let link = link.shift(self.x, y).inset(-4.0, -6.0);
        self.push(Id::Site, link, Kind::Link);
        self.y = rect.bottom();
    }
}

impl Panel {
    pub fn new() -> Self {
        Self {
            open: false,
            holds_keys: true,
            view: View::Page(Page::Theme),
            focus: None,
            ring: false,
            scroll: 0.0,
            reveal: false,
            preview: None,
            search: Search::default(),
            recording: None,
            taken: None,
            looking_room: 0.0,
        }
    }

    pub fn page(&self) -> Page {
        self.view.page()
    }

    pub fn searching(&self) -> bool {
        !self.search.0.is_empty()
    }

    /// Tells the pages and lists apart.
    pub fn view_index(&self) -> u8 {
        match self.view {
            View::Page(page) => page as u8,
            View::Fonts => 4,
            View::Shells => 5,
            View::About(_) => 6,
        }
    }

    pub fn show(&mut self, page: Page, out: &mut Response) {
        if !self.open {
            self.ring = false;
        }
        self.open = true;
        self.holds_keys = true;
        self.go(View::Page(page), out);
    }

    pub fn show_about(&mut self, out: &mut Response) {
        let page = self.page();
        self.show(page, out);
        self.view = View::About(page);
    }

    pub fn shows_settings(&self) -> bool {
        self.open && !matches!(self.view, View::About(_))
    }

    /// Nobody could type in a terminal that the panel hides.
    pub fn has_keys(&self, frame: RectF) -> bool {
        self.open && (self.holds_keys || hides_terminal(frame))
    }

    /// Gives the keyboard to the panel, or to the terminal if it can be seen. A theme on trial
    /// stays, so people can see it at work.
    pub fn hold_keys(&mut self, holds: bool, frame: RectF) {
        if hides_terminal(frame) {
            return;
        }
        self.holds_keys = holds;
        if !holds {
            self.recording = None;
        }
    }

    pub fn close(&mut self, out: &mut Response) {
        self.open = false;
        self.recording = None;
        self.focus(None, out);
    }

    fn go(&mut self, view: View, out: &mut Response) {
        self.view = view;
        self.search = Search::default();
        self.recording = None;
        self.taken = None;
        self.looking_room = 0.0;
        self.scroll = 0.0;
        self.focus(None, out);
        self.reveal = true;
    }

    fn focus(&mut self, id: Option<Id>, out: &mut Response) {
        self.focus = id;
        if !matches!(id, Some(Id::Theme(_))) {
            self.end_preview(out);
        }
    }

    fn end_preview(&mut self, out: &mut Response) {
        if self.preview.take().is_some() {
            out.actions.push(UiAction::EndPreview);
        }
    }

    /// The item that has the focus now.
    fn focused(&self, layout: &Layout) -> Option<Id> {
        let stops = layout.stops(self.focus);
        let content =
            |id: &&Id| !matches!(id, Id::Back | Id::ClosePanel | Id::Pages | Id::ClearSearch);
        self.focus
            .filter(|id| stops.contains(id))
            .or_else(|| stops.iter().find(content).copied())
    }

    #[cfg(test)]
    pub fn focus_rect(&self, layout: &Layout) -> Option<(Id, RectF)> {
        let id = self.focused(layout)?;
        Some((id, layout.rect(id, self.scroll)?))
    }

    pub fn frame(size: SizeF, top: f32) -> RectF {
        let width = if size.width < NARROW {
            size.width - 2.0 * MARGIN
        } else {
            WIDTH
        };
        RectF::new(
            size.width - MARGIN - width,
            top + MARGIN,
            width,
            (size.height - top - 2.0 * MARGIN).max(0.0),
        )
    }

    /// `hover` is the row that shows its button.
    pub fn layout(&self, text: &Text, model: &UiModel, frame: RectF, hover: Option<Id>) -> Layout {
        let strings = strings(model.korean);
        let column = |y: f32| Column {
            items: Vec::new(),
            x: frame.x + PADDING,
            width: frame.width - 2.0 * PADDING,
            y,
        };

        let mut header = column(frame.y + 8.0);
        let close = RectF::new(frame.right() - 12.0 - 28.0, header.y + 4.0, 28.0, 28.0);
        let mut title = RectF::new(header.x, header.y, close.x - header.x - 8.0, 36.0);
        if matches!(self.view, View::Fonts | View::Shells) {
            let back = RectF::new(frame.x + 12.0, close.y, 28.0, 28.0);
            header.push(Id::Back, back, Kind::Icon(Icon::Back));
            title = RectF::new(
                back.right() + 6.0,
                title.y,
                close.x - back.right() - 14.0,
                title.height,
            );
        }
        let name = match self.view {
            View::Page(page) => page.label(strings),
            View::Fonts => strings.font,
            View::Shells => strings.shell,
            View::About(_) => strings.about,
        };
        if self.searching() {
            let field = RectF::new(title.x, close.y, title.width, close.height);
            let kind = Kind::Search {
                text: self.search.0.clone(),
                typing: matches!(self.focus, Some(Id::Theme(_) | Id::NoTheme))
                    && self.has_keys(frame),
            };
            header.push(None, field, kind);
            let (_, clear) = field.split_right(close.width);
            header.push(Id::ClearSearch, clear, Kind::Icon(Icon::Close));
        } else {
            if self.view == View::Page(Page::Theme) && model.themes.len() > MANY_THEMES {
                let hint = strings.type_to_search;
                let rest;
                (title, rest) = title.split_right(text.width(hint, Type::Small));
                header.push(None, rest, Kind::Hint(hint));
            }
            header.push(None, title, Kind::Title(name));
        }
        header.push(Id::ClosePanel, close, Kind::Icon(Icon::Close));
        header.y = frame.y + HEADER;
        if let View::Page(page) = self.view {
            let rect = RectF::new(header.x, header.y, header.width, BUTTON);
            let kind = Kind::Segments {
                options: PAGES.map(|page| page.label(strings)).into(),
                chosen: page as usize,
            };
            header.push(Id::Pages, rect, kind);
            header.y = rect.bottom() + 8.0;
        }

        let mut footer = column(0.0);
        self.finish(&mut footer, text, model, strings);
        let below = if footer.y > 0.0 {
            footer.y + 2.0 * 12.0
        } else {
            0.0
        };
        let room = frame.bottom() - header.y;
        let pinned = room - below >= 3.0 * ROW;
        let viewport = RectF {
            y: header.y,
            height: (room - if pinned { below } else { 0.0 }).max(0.0),
            ..frame
        };
        for item in &mut footer.items {
            item.rect.y += viewport.bottom() + 12.0;
        }
        if !pinned {
            footer.items.clear();
        }

        let mut content = column(viewport.y);
        self.fill(&mut content, text, model, strings, hover);
        if below > 0.0 && !pinned {
            content.y += 8.0;
            self.finish(&mut content, text, model, strings);
        }
        Layout {
            view: self.view,
            frame,
            viewport,
            content_height: content.y + 8.0 - viewport.y,
            header: header.items,
            content: content.items,
            footer: footer.items,
        }
    }

    /// The buttons for the whole page, which stay in place when there is room.
    fn finish(&self, column: &mut Column, text: &Text, model: &UiModel, strings: &'static Strings) {
        match self.view {
            View::Page(Page::Theme) => column.import(text, strings),
            View::Page(page) => {
                let button = column.row(BUTTON).inset(BLEED, 0.0);
                let restored = with_page(page, model.settings, &Settings::default());
                let kind = Kind::Button {
                    label: strings.reset_page,
                    enabled: restored != *model.settings,
                };
                column.push(Id::ResetPage, button, kind);
            }
            View::Fonts | View::Shells | View::About(_) => {}
        }
    }

    fn fill(
        &self,
        column: &mut Column,
        text: &Text,
        model: &UiModel,
        strings: &'static Strings,
        hover: Option<Id>,
    ) {
        match self.view {
            View::Page(Page::Theme) => {
                let themes = model.themes.iter().enumerate();
                for (index, entry) in themes.filter(|(_, entry)| self.search.finds(entry)) {
                    let id = Id::Theme(index);
                    let rect = column.row(ROW);
                    let shows_button = [hover, self.focus]
                        .into_iter()
                        .flatten()
                        .any(|id| matches!(id, Id::Theme(i) | Id::RemoveTheme(i) if i == index));
                    let removable = entry.imported && shows_button;
                    let chosen = is_chosen(model, index);
                    let kind = Kind::Theme {
                        index,
                        chosen,
                        removable,
                    };
                    column.push(id, rect, kind);
                    if removable {
                        let button = remove_button(rect.inset(BLEED, 0.0), chosen);
                        let icon = Kind::Icon(Icon::Close);
                        column.push(Id::RemoveTheme(index), button, icon);
                    }
                }
                if column.items.is_empty() {
                    let rect = column.row(ROW);
                    column.push(Id::NoTheme, rect, Kind::Empty(strings.no_theme));
                }
            }
            View::Page(Page::Look) => fill_fields(column, &LOOK, model, strings),
            View::Page(Page::Terminal) => fill_fields(column, &TERMINAL, model, strings),
            View::Page(Page::Shortcuts) => {
                for (index, info) in ACTIONS.iter().enumerate() {
                    let label = if model.korean {
                        info.korean
                    } else {
                        info.english
                    };
                    let chord = model.settings.keys.chord(info.action);
                    let recording = self.recording.as_ref().filter(|it| it.row == index);
                    let (shown, note) = match (recording, self.taken) {
                        (Some(recording), _) if recording.refused => {
                            (strings.press_keys.into(), strings.needs_modifier.into())
                        }
                        (Some(_), _) => (strings.press_keys.into(), strings.recording_help.into()),
                        (None, Some((row, loser))) if row == index => {
                            let info = loser.info();
                            let name = if model.korean {
                                info.korean
                            } else {
                                info.english
                            };
                            let note = strings.taken_from.replace("{}", name);
                            (chord_text(chord, strings), note)
                        }
                        _ => (chord_text(chord, strings), String::new()),
                    };
                    let resettable = chord != Some(info.default) && recording.is_none();
                    let inner = RectF::new(column.x, column.y, column.width, 0.0);
                    let parts = ShortcutParts::new(text, inner, label, &shown, &note, resettable);
                    let rect = column.row(parts.height);
                    let kind = Kind::Shortcut {
                        label,
                        chord: shown,
                        recording: recording.is_some(),
                        note,
                        parts,
                    };
                    column.push(Id::Shortcut(index), rect, kind);
                    if resettable {
                        let icon = Kind::Icon(Icon::Reset);
                        column.push(Id::ResetShortcut(index), parts.reset(), icon);
                    }
                }
            }
            View::Fonts => {
                let chosen = &model.settings.font_family;
                let fonts = model
                    .fonts
                    .iter()
                    .map(|font| (font.as_str(), true, font == chosen));
                let default = (strings.default_font, false, chosen.is_empty());
                fill_choices(column, [default].into_iter().chain(fonts));
            }
            View::Shells => {
                let chosen = model.settings.shell.as_deref();
                let shells = model.shells.iter().map(|shell| {
                    let chosen = chosen == Some(shell.command.as_str());
                    (shell.label.as_str(), false, chosen)
                });
                let default = (strings.default_shell, false, chosen.is_none());
                fill_choices(column, [default].into_iter().chain(shells));
            }
            View::About(_) => {
                let version = strings.version.replace("{}", env!("CARGO_PKG_VERSION"));
                let rect = column.row(ABOUT_ROW);
                column.push(None, rect, Kind::About(version));
                column.y += 8.0;
                let (note, label) = match model.update {
                    Status::Unknown => (None, strings.look_for_update),
                    Status::Looking => (None, strings.looking),
                    Status::Latest => (Some(strings.up_to_date.into()), strings.look_for_update),
                    Status::Newer(release) => {
                        let version = release.version().to_string();
                        let note = strings.update_ready.replace("{}", &version);
                        (Some(note), strings.open_download)
                    }
                    Status::Failed => (Some(strings.look_failed.into()), strings.look_for_update),
                };
                if let Some(note) = note {
                    let height = text.height(&note, Type::Small, column.width);
                    let rect = column.row(height).inset(BLEED, 0.0);
                    column.push(None, rect, Kind::Note(note));
                    column.y += 8.0;
                }
                let looking = *model.update == Status::Looking;
                if looking {
                    column.y += self.looking_room;
                }
                let button = column.row(BUTTON).inset(BLEED, 0.0);
                let kind = Kind::Button {
                    label,
                    enabled: !looking,
                };
                column.push(Id::Update, button, kind);
                column.y += 8.0;
                let button = column.row(BUTTON).inset(BLEED, 0.0);
                let kind = Kind::Button {
                    label: strings.copy_version,
                    enabled: true,
                };
                column.push(Id::CopyVersion, button, kind);
                column.y += 8.0;
                let line = column.row(GROUP_GAP).inset(BLEED, 0.0);
                column.push(None, line, Kind::Line);
                for (id, label, value) in [
                    (Id::Repository, strings.repository, strings.repository_name),
                    (Id::Licenses, strings.licenses, ""),
                ] {
                    let rect = column.row(ROW);
                    let kind = Kind::Field {
                        label,
                        control: Control::Leaves(value.into()),
                        clearable: false,
                    };
                    column.push(id, rect, kind);
                }
                column.y += 8.0;
                let height = text.height(strings.copyright, Type::Small, column.width);
                let note = column.row(height).inset(BLEED, 0.0);
                column.push(None, note, Kind::Note(strings.copyright.into()));
            }
        }
    }

    /// Scrolls no further than there is content, and to the focus if it just moved.
    pub fn settle(&mut self, layout: &Layout) {
        if std::mem::take(&mut self.reveal)
            && let Some(id) = self.focused(layout)
            && let Some(rect) = layout
                .content
                .iter()
                .find_map(|item| (item.id == Some(id)).then_some(item.rect))
        {
            let above = rect.y - 8.0 - layout.viewport.y;
            // Nothing else brings what follows the last stop into view.
            let last = layout.content.iter().rev().find_map(|item| item.id);
            let bottom = if last == Some(id) {
                layout.viewport.y + layout.content_height
            } else {
                rect.bottom() + 8.0
            };
            let below = bottom - layout.viewport.bottom();
            self.scroll = self.scroll.min(above).max(below);
        }
        self.scroll = self.scroll.clamp(0.0, layout.max_scroll());
    }

    /// Each view comes with its scroll. `at` is 0 on a page, 1 in its list, and in between while
    /// `leaving` makes room for `shown`.
    pub fn paint(
        &self,
        canvas: &mut Canvas,
        model: &UiModel,
        shown: &(Layout, f32),
        leaving: Option<&(Layout, f32)>,
        at: f32,
        thumb_held: bool,
    ) -> Result<()> {
        let (layout, _) = shown;
        let focused = if self.ring {
            self.focused(layout)
        } else {
            None
        };
        let color = if self.has_keys(layout.frame) {
            canvas.colors.accent
        } else {
            canvas.colors.quiet
        };
        let ring = |item: &Item| (item.id.is_some() && item.id == focused).then_some(color);
        canvas.raise(layout.frame, RADIUS, 28.0);
        let inside = layout.frame.inset(1.0, 1.0);
        canvas.clipped(inside, |canvas| {
            for (layout, scroll) in leaving.into_iter().chain([shown]) {
                let away = (layout.depth() - at) * layout.frame.width;
                canvas.shifted(away, 0.0, |canvas| {
                    Self::paint_view(canvas, model, layout, *scroll, &ring)?;
                    if let Some(thumb) = panel_thumb(layout, *scroll) {
                        paint_thumb(canvas, Id::PanelThumb, thumb, thumb_held);
                    }
                    Ok(())
                })?;
            }
            Ok(())
        })?;
        if let Some(close) = layout.item(Id::ClosePanel) {
            // Hides the titles that pass by.
            let behind = RectF {
                width: inside.right() - close.rect.x,
                ..close.rect
            };
            canvas.fill(behind, 0.0, canvas.colors.surface);
            close.paint(canvas, model, ring(close))?;
        }
        Ok(())
    }

    /// Everything but the close button, which stays in place when the view changes.
    fn paint_view(
        canvas: &mut Canvas,
        model: &UiModel,
        layout: &Layout,
        scroll: f32,
        ring: &impl Fn(&Item) -> Option<Rgb>,
    ) -> Result<()> {
        let viewport = layout.viewport;
        // The last row must not poke out of the round corners.
        let mut visible = viewport.inset(1.0, 0.0);
        if layout.footer.is_empty() {
            visible.height -= 1.0;
        }
        canvas.clipped(visible, |canvas| {
            for item in &layout.content {
                let rect = item.rect.shift(0.0, -scroll);
                if rect.overlaps(viewport) {
                    canvas.shifted(0.0, -scroll, |canvas| item.paint(canvas, model, ring(item)))?;
                }
            }
            Ok(())
        })?;
        if scroll > 0.5 {
            canvas.hairline(viewport.x + 1.0, viewport.y, viewport.width - 2.0);
        }
        if !layout.footer.is_empty() {
            canvas.hairline(viewport.x + 1.0, viewport.bottom(), viewport.width - 2.0);
        }
        let fixed = layout.header.iter().chain(&layout.footer);
        for item in fixed.filter(|item| item.id != Some(Id::ClosePanel)) {
            item.paint(canvas, model, ring(item))?;
        }
        Ok(())
    }

    /// The pointer was pressed on `id`, which takes the focus.
    pub fn press(&mut self, id: Id, out: &mut Response) {
        self.ring = false;
        // Clearing the search must not end the preview of what it found.
        if id == Id::ClearSearch && matches!(self.focus, Some(Id::Theme(_))) {
            return;
        }
        let row = match id {
            Id::Shortcut(row) => Some(row),
            _ => None,
        };
        if self.recording.as_ref().map(|recording| recording.row) != row {
            self.recording = None;
        }
        // A press on a theme may continue a preview, any other ends it.
        self.focus(Some(id), out);
    }

    pub fn activate(
        &mut self,
        (id, part): (Id, u8),
        x: f32,
        layout: &Layout,
        model: &UiModel,
        out: &mut Response,
    ) {
        let kind = layout.item(id).map(|item| &item.kind);
        if matches!(kind, Some(Kind::Button { enabled: false, .. })) {
            return;
        }
        match id {
            Id::ClosePanel => self.close(out),
            Id::Back => self.back(out),
            Id::Pages => self.go(View::Page(PAGES[usize::from(part)]), out),
            Id::ClearSearch => self.clear_search(),
            Id::Theme(index) => {
                change(model, out, |settings| {
                    settings.theme = model.themes[index].theme.name.clone();
                });
                self.end_preview(out);
            }
            Id::RemoveTheme(index) => {
                self.end_preview(out);
                self.focus = Some(Id::Theme(index));
                let name = model.themes[index].theme.name.clone();
                out.actions.push(UiAction::RemoveTheme(name));
            }
            Id::Import => out.actions.push(UiAction::ImportThemes),
            Id::ResetPage => {
                self.taken = None;
                out.actions.push(UiAction::ResetPage(self.page()));
            }
            Id::Site => out.actions.push(UiAction::OpenThemeSite),
            Id::Update => {
                if let Some(button) = layout.item(id) {
                    let without = layout.viewport.y + ABOUT_ROW + 8.0;
                    self.looking_room = button.rect.y - without;
                }
                out.actions.push(match model.update {
                    Status::Newer(_) => UiAction::OpenDownload,
                    _ => UiAction::LookForUpdate,
                });
            }
            Id::CopyVersion => out.actions.push(UiAction::CopyVersion),
            Id::Repository => out.actions.push(UiAction::OpenRepository),
            Id::Licenses => out.actions.push(UiAction::OpenLicenses),
            Id::Field(Field::Font) => self.go(View::Fonts, out),
            Id::Field(Field::Shell) => self.go(View::Shells, out),
            Id::Field(Field::StartFolder) => out.actions.push(UiAction::PickStartFolder),
            Id::Field(field) => {
                let value = layout.item(id).and_then(|item| item.value_at(part, x));
                if let Some(value) = value {
                    change(model, out, |settings| field.set(settings, value));
                }
            }
            Id::ClearFolder => {
                change(model, out, |settings| settings.start_dir = None);
                self.focus = Some(Id::Field(Field::StartFolder));
            }
            Id::Choice(index) => {
                change(model, out, |settings| match self.view {
                    View::Fonts => {
                        let font = index.checked_sub(1).map(|index| model.fonts[index].clone());
                        settings.font_family = font.unwrap_or_default();
                    }
                    _ => {
                        let shell = index.checked_sub(1).map(|index| &model.shells[index]);
                        settings.shell = shell.map(|shell| shell.command.clone());
                    }
                });
            }
            Id::Shortcut(row) => {
                self.taken = None;
                self.recording = Some(Recording {
                    row,
                    refused: false,
                });
                self.reveal = true;
            }
            Id::ResetShortcut(row) => {
                self.focus = Some(Id::Shortcut(row));
                let action = ACTIONS[row].action;
                self.bind(row, Some(action.info().default), model, out);
            }
            _ => {}
        }
    }

    /// Leaves a list for the page it was opened from.
    fn back(&mut self, out: &mut Response) {
        let origin = match self.view {
            View::Page(_) | View::About(_) => return self.close(out),
            View::Fonts => Field::Font,
            View::Shells => Field::Shell,
        };
        self.go(View::Page(self.page()), out);
        self.focus = Some(Id::Field(origin));
    }

    fn bind(&mut self, row: usize, chord: Option<Chord>, model: &UiModel, out: &mut Response) {
        let mut loser = None;
        change(model, out, |settings| {
            loser = settings.keys.set(ACTIONS[row].action, chord);
        });
        self.recording = None;
        self.taken = loser.map(|loser| (row, loser));
        self.reveal = true;
    }

    /// Only for a panel that has the keyboard.
    pub fn key(
        &mut self,
        virtual_key: u16,
        mods: Mods,
        layout: &Layout,
        model: &UiModel,
        out: &mut Response,
    ) {
        out.consumed = true;
        out.redraw = true;
        let key = VIRTUAL_KEY(virtual_key);
        if self.recording.is_some() {
            return self.record(key, mods, model, out);
        }
        let shift = mods.has(Mods::SHIFT);
        let plain = mods.0 & (HELD & !Mods::SHIFT) == 0;
        let done = plain
            && (self.type_name(key, layout, model, out)
                || (!shift || key == VK_TAB) && self.navigate(key, shift, layout, model, out));
        if done {
            self.ring = true;
            self.reveal = true;
            return;
        }
        match model.settings.keys.action_for(mods, virtual_key) {
            Some(Action::Settings) if self.shows_settings() => self.close(out),
            // These act on the terminal, which does not have the focus.
            Some(
                Action::Copy
                | Action::Paste
                | Action::CopyOrInterrupt
                | Action::PasteText
                | Action::SelectAll,
            ) => {}
            Some(action) => out.actions.push(UiAction::Run(action)),
            // Alt+F4 and the like belong to Windows.
            None => out.consumed = !mods.has(Mods::ALT) && !mods.has(Mods::SUPER),
        }
    }

    fn record(&mut self, key: VIRTUAL_KEY, mods: Mods, model: &UiModel, out: &mut Response) {
        let Some(recording) = &mut self.recording else {
            return;
        };
        let row = recording.row;
        let bare = mods.0 & HELD == 0;
        match key {
            VK_ESCAPE if bare => self.recording = None,
            VK_BACK if bare => self.bind(row, None, model, out),
            // Wait for the key that goes with them.
            VK_SHIFT | VK_CONTROL | VK_MENU | VK_LWIN | VK_RWIN | VK_LSHIFT | VK_RSHIFT
            | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU => {}
            _ => match Chord::new(mods, key.0) {
                Some(chord) => self.bind(row, Some(chord), model, out),
                None => {
                    recording.refused = true;
                    self.reveal = true;
                }
            },
        }
    }

    /// Typing on the theme page finds a theme by its name. False for keys that do not.
    fn type_name(
        &mut self,
        key: VIRTUAL_KEY,
        layout: &Layout,
        model: &UiModel,
        out: &mut Response,
    ) -> bool {
        if self.view != View::Page(Page::Theme) {
            return false;
        }
        let focus = self.focused(layout);
        let in_list = matches!(focus, Some(Id::Theme(_) | Id::NoTheme));
        // Space presses the buttons around the list.
        if (key == VK_SPACE && !in_list) || !self.search.key(key) {
            return false;
        }
        if !in_list {
            self.focus = None;
        } else if focus != Some(Id::NoTheme) {
            // While nothing is found, the last theme stays the current one.
            self.focus = focus;
        }
        let current = match self.focus {
            Some(Id::Theme(index)) => Some(index),
            _ => (0..model.themes.len()).find(|index| is_chosen(model, *index)),
        };
        let found = |index: &usize| self.search.finds(&model.themes[*index]);
        let found: Vec<usize> = (0..model.themes.len()).filter(found).collect();
        if let Some(first) = found.first()
            && !current.is_some_and(|index| found.contains(&index))
        {
            self.focus = Some(Id::Theme(*first));
            self.try_theme(*first, model, out);
        }
        true
    }

    fn clear_search(&mut self) {
        self.search = Search::default();
        self.reveal = true;
    }

    /// False for keys that mean nothing here.
    fn navigate(
        &mut self,
        key: VIRTUAL_KEY,
        shift: bool,
        layout: &Layout,
        model: &UiModel,
        out: &mut Response,
    ) -> bool {
        let Some(focus) = self.focused(layout) else {
            return false;
        };
        match key {
            VK_ESCAPE if self.searching() => self.clear_search(),
            VK_ESCAPE => self.back(out),
            VK_TAB => {
                let stops = layout.stops(self.focus);
                let count = stops.len();
                let at = stops.iter().position(|id| *id == focus).unwrap_or(0);
                let next = (at + if shift { count - 1 } else { 1 }) % count;
                self.focus(Some(stops[next]), out);
            }
            VK_RETURN | VK_SPACE => {
                // A press on a slider or a stepper would need a position.
                let steps = matches!(focus, Id::Field(_))
                    && layout.item(focus).is_some_and(|item| {
                        matches!(&item.kind, Kind::Field { control, .. }
                            if !matches!(control, Control::Switch(_) | Control::Opens(_)))
                    });
                if !steps && focus != Id::Pages {
                    self.activate((focus, 0), 0.0, layout, model, out);
                }
            }
            VK_DELETE => match focus {
                Id::Theme(index) if model.themes[index].imported => {
                    self.activate((Id::RemoveTheme(index), 0), 0.0, layout, model, out);
                }
                Id::Field(Field::StartFolder) => {
                    self.activate((Id::ClearFolder, 0), 0.0, layout, model, out);
                }
                _ => return false,
            },
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_PRIOR | VK_NEXT => {
                let vertical = [VK_UP, VK_DOWN].contains(&key);
                if let Some(row) = row_of(focus) {
                    self.move_row(key, row, layout, model, out);
                } else if let Id::Field(field) = focus {
                    self.adjust(key, field, layout, model, out);
                } else if focus == Id::Pages && !vertical {
                    let at = self.page() as i32;
                    let page = at
                        .saturating_add(steps(key, 1))
                        .clamp(0, PAGES.len() as i32 - 1);
                    self.go(View::Page(PAGES[page as usize]), out);
                    self.focus = Some(Id::Pages);
                } else if focus == Id::Pages && key == VK_DOWN {
                    self.focus(None, out);
                }
            }
            _ => return false,
        }
        true
    }

    fn move_row(
        &mut self,
        key: VIRTUAL_KEY,
        row: Id,
        layout: &Layout,
        model: &UiModel,
        out: &mut Response,
    ) {
        let rows: Vec<Id> = layout
            .content
            .iter()
            .filter_map(|item| item.id)
            .filter(|id| row_of(*id) == Some(*id))
            .collect();
        let at = rows.iter().position(|id| *id == row).unwrap_or(0) as i32;
        let page = (layout.viewport.height / ROW) as i32 - 1;
        let step = match key {
            VK_LEFT | VK_RIGHT => return,
            VK_PRIOR | VK_NEXT => steps(key, -1).signum() * page.max(1),
            _ => steps(key, -1),
        };
        let next = at.saturating_add(step).clamp(0, rows.len() as i32 - 1);
        let next = rows[next as usize];
        self.focus(Some(next), out);
        self.taken = None;
        if let Id::Theme(index) = next {
            self.try_theme(index, model, out);
        }
    }

    /// Shows a theme without saving it.
    fn try_theme(&mut self, index: usize, model: &UiModel, out: &mut Response) {
        let name = &model.themes[index].theme.name;
        if self.preview.as_ref() != Some(name) {
            self.preview = Some(name.clone());
            out.actions.push(UiAction::PreviewTheme(name.clone()));
        }
    }

    fn adjust(
        &mut self,
        key: VIRTUAL_KEY,
        field: Field,
        layout: &Layout,
        model: &UiModel,
        out: &mut Response,
    ) {
        let Some(Kind::Field { control, .. }) = layout.item(Id::Field(field)).map(|it| &it.kind)
        else {
            return;
        };
        let amount = match control {
            // Down goes to the next option, but to a smaller number.
            Control::Segments { .. } => steps(key, -1),
            _ => steps(key, 1),
        };
        if let Some(value) = control.step(amount) {
            change(model, out, |settings| field.set(settings, value));
        }
    }
}

fn fill_fields(
    column: &mut Column,
    fields: &[Option<Field>],
    model: &UiModel,
    strings: &'static Strings,
) {
    for field in fields {
        let Some(field) = *field else {
            let rect = column.row(GROUP_GAP).inset(BLEED, 0.0);
            column.push(None, rect, Kind::Line);
            continue;
        };
        let control = field.control(model, strings);
        let height = match &control {
            Control::Segments { options, .. } if stacked(options.len()) => TALL_ROW,
            _ => ROW,
        };
        let clearable = field == Field::StartFolder && model.settings.start_dir.is_some();
        let rect = column.row(height);
        let kind = Kind::Field {
            label: field.label(strings),
            control,
            clearable,
        };
        column.push(Id::Field(field), rect, kind);
        if clearable {
            let (_, button) = rect.inset(BLEED, 0.0).split_right(28.0);
            let icon = Kind::Icon(Icon::Reset);
            column.push(Id::ClearFolder, button.middle(28.0), icon);
        }
    }
}

/// Label, whether it names a font, and whether it is the chosen one.
fn fill_choices<'a>(column: &mut Column, choices: impl Iterator<Item = (&'a str, bool, bool)>) {
    for (index, (label, font, chosen)) in choices.enumerate() {
        let rect = column.row(ROW);
        let kind = Kind::Choice {
            label: label.into(),
            font,
            chosen,
        };
        column.push(Id::Choice(index), rect, kind);
    }
}

fn is_chosen(model: &UiModel, index: usize) -> bool {
    let name = &model.themes[index].theme.name;
    name.eq_ignore_ascii_case(&model.settings.theme)
}

fn change(model: &UiModel, out: &mut Response, edit: impl FnOnce(&mut Settings)) {
    let mut settings = model.settings.clone();
    edit(&mut settings);
    if settings != *model.settings {
        out.actions.push(UiAction::Change(settings));
    }
}

/// How far a key moves. `up` is 1 where up means more, and -1 in a list.
fn steps(key: VIRTUAL_KEY, up: i32) -> i32 {
    match key {
        VK_LEFT => -1,
        VK_RIGHT => 1,
        VK_UP => up,
        VK_DOWN => -up,
        VK_PRIOR => up * BIG_STEP,
        VK_NEXT => -up * BIG_STEP,
        VK_HOME => i32::MIN,
        _ => i32::MAX,
    }
}

/// `ctrl+shift+pageup` becomes `Ctrl+Shift+Page Up`.
pub fn chord_text(chord: Option<Chord>, strings: &Strings) -> String {
    let Some(chord) = chord else {
        return strings.unset.into();
    };
    let parts = chord.to_string();
    let parts = parts.split('+').map(|part| match part {
        "comma" => ",".into(),
        "pageup" => "Page Up".into(),
        "pagedown" => "Page Down".into(),
        "numpad_add" => "Num +".into(),
        "numpad_subtract" => "Num -".into(),
        "numpad_multiply" => "Num *".into(),
        "numpad_divide" => "Num /".into(),
        "numpad_decimal" => "Num .".into(),
        "escape" => "Esc".into(),
        _ => match part.strip_prefix("numpad") {
            Some(digit) => format!("Num {digit}"),
            None => part[..1].to_uppercase() + &part[1..],
        },
    });
    parts.collect::<Vec<_>>().join("+")
}

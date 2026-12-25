//! Finding a theme by its name. The themes are moa Dark, moa Light, and Imported 1 to 12.

use super::*;
use crate::ui::widgets::Kind;

fn typed(app: &mut App, text: &str) {
    for c in text.chars() {
        let key = match c {
            ' ' => VK_SPACE,
            '-' => VK_OEM_MINUS,
            _ => VIRTUAL_KEY(c.to_ascii_uppercase() as u16),
        };
        app.keys(&[key]);
    }
}

fn layout(app: &App) -> Layout {
    app.ui.panel_layout(&app.state.model()).unwrap()
}

/// The names in the list.
fn shown(app: &App) -> Vec<&str> {
    let layout = layout(app);
    let [_, (_, content), _] = layout.groups();
    let rows = content.iter().filter_map(|item| match item.id {
        Some(Id::Theme(index)) => Some(app.state.themes[index].theme.name.as_str()),
        _ => None,
    });
    rows.collect()
}

/// The texts in the header.
fn header(app: &App) -> Vec<String> {
    let layout = layout(app);
    let [(_, header), ..] = layout.groups();
    let texts = header.iter().filter_map(|item| match &item.kind {
        Kind::Title(text) | Kind::Hint(text) => Some((*text).into()),
        Kind::Search { text, .. } => Some(text.clone()),
        _ => None,
    });
    texts.collect()
}

fn says_that_nothing_matches(app: &App) -> bool {
    let item = |item: &widgets::Item| matches!(item.kind, Kind::Empty("No themes match."));
    layout(app).groups()[1].1.iter().any(item)
}

fn focused(app: &App) -> Id {
    app.ui.panel.focus_rect(&layout(app)).unwrap().0
}

fn preview(name: &str) -> UiAction {
    UiAction::PreviewTheme(name.into())
}

#[test]
fn typing_shows_the_themes_with_that_name() {
    let mut app = App::open(Page::Theme);
    app.state.themes[4].theme.name = "Two-Tone 90".into();
    typed(&mut app, "ted 1");
    assert_eq!(
        shown(&app),
        ["Imported 1", "Imported 10", "Imported 11", "Imported 12"]
    );
    assert_eq!(header(&app), ["ted 1"]);

    app.ui.open_panel(Page::Theme);
    app.chord(Mods::CAPS_LOCK, VK_O);
    app.keys(&[VK_SUBTRACT]);
    app.chord(Mods::SHIFT, VK_T);
    assert_eq!(shown(&app), ["Two-Tone 90"]);
    assert_eq!(header(&app), ["o-t"]);

    app.ui.open_panel(Page::Theme);
    app.chord(Mods::NUM_LOCK, VK_NUMPAD9);
    app.chord(Mods::NUM_LOCK, VK_NUMPAD0);
    assert_eq!(shown(&app), ["Two-Tone 90"]);
}

#[test]
fn the_first_match_is_tried_when_the_current_theme_is_not_one() {
    let mut app = App::open(Page::Theme);
    typed(&mut app, "m");
    assert_eq!(app.actions, []);
    typed(&mut app, "p");
    assert_eq!(app.actions, [preview("Imported 1")]);
    app.keys(&[VK_DOWN]);
    // Imported 2 stays, although it is not the first one with a 2.
    app.state.themes[0].theme.name = "2 moa Dark".into();
    app.state.settings.theme = "2 moa Dark".into();
    app.keys(&[VK_BACK, VK_BACK, VK_2]);
    assert_eq!(shown(&app), ["2 moa Dark", "Imported 2", "Imported 12"]);
    assert_eq!(app.state.preview.as_deref(), Some("Imported 2"));
    assert_eq!(focused(&app), Id::Theme(3));
}

#[test]
fn the_keyboard_stays_on_the_themes_that_were_found() {
    let mut app = App::open(Page::Theme);
    typed(&mut app, "1");
    app.keys(&[VK_DOWN]);
    assert_eq!(app.state.preview.as_deref(), Some("Imported 10"));
    app.keys(&[VK_END, VK_DOWN]);
    assert_eq!(app.state.preview.as_deref(), Some("Imported 12"));
    app.keys(&[VK_HOME, VK_UP]);
    assert_eq!(app.state.preview.as_deref(), Some("Imported 1"));
    app.keys(&[VK_DOWN, VK_DOWN, VK_RETURN]);
    assert_eq!(app.state.settings.theme, "Imported 11");
    assert_eq!(app.state.preview, None);
    let marked = |app: &App| {
        let layout = layout(app);
        let [_, (_, content), _] = layout.groups();
        let marked = |item: &&widgets::Item| matches!(item.kind, Kind::Theme { chosen: true, .. });
        content.iter().filter(marked).map(|item| item.id).collect()
    };
    let marks: Vec<_> = marked(&app);
    assert_eq!(marks, [Some(Id::Theme(12))]);
    // The search is still there, without the mark when the chosen theme is not.
    typed(&mut app, "2");
    assert_eq!(shown(&app), ["Imported 12"]);
    let marks: Vec<_> = marked(&app);
    assert_eq!(marks, []);
}

#[test]
fn removing_goes_on_with_the_next_theme_that_was_found() {
    let mut app = App::open(Page::Theme);
    typed(&mut app, "1");
    for name in ["Imported 1", "Imported 10", "Imported 11", "Imported 12"] {
        app.keys(&[VK_DELETE]);
        assert_eq!(
            app.actions.last(),
            Some(&UiAction::RemoveTheme(name.into()))
        );
        app.state.themes.retain(|entry| entry.theme.name != name);
    }
    assert!(says_that_nothing_matches(&app));
    assert_eq!(app.state.preview, None);
    app.actions.clear();
    app.keys(&[VK_DELETE, VK_RETURN]);
    assert_eq!(app.actions, []);
}

#[test]
fn a_click_finds_the_right_theme_in_a_short_list() {
    let mut app = App::open(Page::Theme);
    typed(&mut app, "12");
    let first_row = app.find(Id::Theme(13));
    app.click(first_row);
    assert_eq!(app.state.settings.theme, "Imported 12");
    app.click_on(Id::RemoveTheme(13));
    let removed = UiAction::RemoveTheme("Imported 12".into());
    assert_eq!(app.actions.last(), Some(&removed));

    // The same place is another theme once the list is whole again.
    app.keys(&[VK_ESCAPE, VK_HOME]);
    app.click(first_row);
    assert_eq!(app.state.settings.theme, "moa Dark");
}

#[test]
fn backspace_takes_back_one_character() {
    let mut app = App::open(Page::Theme);
    typed(&mut app, "moa l");
    assert_eq!(shown(&app), ["moa Light"]);
    app.keys(&[VK_BACK]);
    assert_eq!(header(&app), ["moa "]);
    assert_eq!(shown(&app), ["moa Dark", "moa Light"]);
    app.keys(&[VK_BACK, VK_BACK, VK_BACK, VK_BACK]);
    assert_eq!(header(&app)[1], "Theme");
    assert_eq!(shown(&app).len(), 14);
    app.actions.clear();
    app.keys(&[VK_BACK]);
    assert!(app.ui.panel_open());
    assert_eq!(app.actions, []);
}

#[test]
fn escape_clears_the_search_before_it_closes() {
    let mut app = App::open(Page::Theme);
    typed(&mut app, "12");
    app.keys(&[VK_ESCAPE]);
    assert!(app.ui.panel_open());
    assert_eq!(shown(&app).len(), 14);
    // What was found stays, in view among the others.
    assert_eq!(app.state.preview.as_deref(), Some("Imported 12"));
    let (id, rect) = app.ui.panel.focus_rect(&layout(&app)).unwrap();
    assert_eq!(id, Id::Theme(13));
    assert!(inside(rect, layout(&app).viewport));
    app.keys(&[VK_ESCAPE]);
    assert!(!app.ui.panel_open());
    assert_eq!(app.state.preview, None);
    assert_eq!(app.state.settings, Settings::default());
}

#[test]
fn the_button_clears_the_search() {
    let mut app = App::open(Page::Theme);
    typed(&mut app, "12");
    app.click_on(Id::ClearSearch);
    assert_eq!(shown(&app).len(), 14);
    assert_eq!(app.state.preview.as_deref(), Some("Imported 12"));
    typed(&mut app, "moa");
    assert_eq!(shown(&app), ["moa Dark", "moa Light"]);

    app.chord(Mods::SHIFT, VK_TAB); // pages
    app.chord(Mods::SHIFT, VK_TAB); // close button
    app.chord(Mods::SHIFT, VK_TAB);
    assert_eq!(focused(&app), Id::ClearSearch);
    app.keys(&[VK_RETURN]);
    assert_eq!(shown(&app).len(), 14);
    assert_eq!(focused(&app), Id::Theme(0));
}

#[test]
fn a_name_that_no_theme_has_changes_nothing() {
    let mut app = App::open(Page::Theme);
    typed(&mut app, "12");
    app.actions.clear();
    assert!(!says_that_nothing_matches(&app));
    typed(&mut app, "x");
    assert!(shown(&app).is_empty());
    assert!(says_that_nothing_matches(&app));
    app.keys(&[
        VK_DOWN, VK_UP, VK_END, VK_PRIOR, VK_LEFT, VK_RETURN, VK_DELETE,
    ]);
    assert_eq!(app.actions, []);
    assert_eq!(app.state.preview.as_deref(), Some("Imported 12"));
    app.keys(&[VK_BACK]);
    assert_eq!(shown(&app), ["Imported 12"]);
    assert_eq!(app.actions, []);

    // The saved theme is still the current one after a look around the panel.
    let mut app = App::open(Page::Theme);
    typed(&mut app, "x");
    app.keys(&[VK_TAB]);
    app.chord(Mods::SHIFT, VK_TAB);
    app.keys(&[VK_BACK]);
    assert_eq!(app.actions, []);
    assert_eq!(focused(&app), Id::Theme(0));
}

#[test]
fn only_plain_typing_on_the_theme_page_searches() {
    let mut app = App::open(Page::Theme);
    for mods in [Mods::CTRL, Mods::ALT, Mods::CTRL | Mods::ALT, Mods::SUPER] {
        app.chord(mods, VK_1);
        app.chord(mods, VK_SPACE);
    }
    assert_eq!(shown(&app).len(), 14);
    assert_eq!(app.actions, []);

    let mut app = App::open(Page::Look);
    typed(&mut app, "1");
    assert_eq!(header(&app), ["Look"]);
}

#[test]
fn a_search_ends_with_its_page() {
    let ways: [fn(&mut App); 4] = [
        |app| {
            app.click_on(Id::Pages);
            app.ui.open_panel(Page::Theme);
        },
        |app| {
            app.chord(Mods::SHIFT, VK_TAB);
            app.keys(&[VK_RIGHT, VK_LEFT, VK_DOWN]);
        },
        |app| {
            app.click_on(Id::ClosePanel);
            app.ui.open_panel(Page::Theme);
        },
        |app| {
            app.ui.close_panel();
            app.ui.open_panel(Page::Theme);
        },
    ];
    for (index, leave) in ways.into_iter().enumerate() {
        let mut app = App::open(Page::Theme);
        typed(&mut app, "12");
        leave(&mut app);
        assert_eq!(header(&app)[1], "Theme", "way {index}");
        assert_eq!(shown(&app).len(), 14, "way {index}");
    }
}

#[test]
fn a_long_list_says_that_it_can_be_searched() {
    let mut app = App::open(Page::Theme);
    app.state.themes.truncate(9);
    assert_eq!(header(&app), ["Type to search", "Theme"]);
    app.state.themes.truncate(8);
    assert_eq!(header(&app), ["Theme"]);
    typed(&mut app, "moa");
    assert_eq!(header(&app), ["moa"]);

    let app = App::open(Page::Shortcuts);
    assert_eq!(header(&app), ["Shortcuts"]);
}

#[test]
fn a_shorter_list_is_never_scrolled_past_its_end() {
    let gfx = gfx();
    let mut app = App::open(Page::Theme);
    let start = Instant::now();
    app.paint(&gfx, start);
    app.keys(&[VK_END]);
    app.paint(&gfx, start + millis(1000));
    app.paint(&gfx, start + millis(2000));
    typed(&mut app, "12");
    app.paint(&gfx, start + millis(3000));
    let first = gfx.pixels().unwrap();
    app.paint(&gfx, start + millis(4000));
    assert!(gfx.pixels().unwrap() == first);
}

#[test]
fn typing_also_searches_after_a_click_on_import() {
    let mut app = App::open(Page::Theme);
    app.click_on(Id::Import);
    app.actions.clear();
    typed(&mut app, "ted 12");
    assert_eq!(shown(&app), ["Imported 12"]);
    app.keys(&[VK_RETURN]);
    assert_eq!(app.state.settings.theme, "Imported 12");

    app.click_on(Id::Import);
    app.actions.clear();
    app.keys(&[VK_SPACE]);
    assert_eq!(app.actions, [UiAction::ImportThemes]);
    assert_eq!(header(&app), ["ted 12"]);
}

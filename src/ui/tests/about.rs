//! The information about moa, which opens from the menu of the title bar.

use super::*;
use crate::ui::{
    draw::Type,
    fields::Control,
    widgets::{BLEED, Kind},
};

fn about() -> App {
    let mut app = App::new();
    app.open_about();
    app
}

fn layout(app: &App) -> Layout {
    app.ui.panel_layout(&app.state.model()).unwrap()
}

fn focused(app: &App) -> Id {
    app.ui.panel.focus_rect(&layout(app)).unwrap().0
}

fn title(app: &App) -> &'static str {
    let layout = layout(app);
    let [(_, header), ..] = layout.groups();
    let mut titles = header.iter().filter_map(|item| match item.kind {
        Kind::Title(title) => Some(title),
        _ => None,
    });
    titles.next_back().unwrap()
}

/// The page the panel shows, or `None` for the information about moa.
fn page(app: &App) -> Option<Page> {
    let layout = layout(app);
    let shown = layout.item(Id::Pages).map(|item| &item.kind);
    match shown {
        Some(Kind::Segments { chosen, .. }) => Some(PAGES[*chosen]),
        _ => None,
    }
}

#[test]
fn it_goes_back_to_the_page_it_was_opened_from() {
    let ways: [fn(&mut App); 3] = [
        |app| app.keys(&[VK_ESCAPE]),
        |app| app.click_on(Id::Back),
        |app| {
            while focused(app) != Id::Back {
                app.keys(&[VK_TAB]);
            }
            app.keys(&[VK_RETURN]);
        },
    ];
    for (index, back) in ways.into_iter().enumerate() {
        for from in PAGES {
            let mut app = App::open(from);
            // The terminal has the keyboard until the entry is chosen.
            app.click((100.0, 300.0));
            app.open_about();
            assert_eq!(title(&app), "About moa");
            assert_eq!(page(&app), None);
            assert!(app.ui.panel_has_keys());
            app.open_about();
            back(&mut app);
            assert_eq!(page(&app), Some(from), "way {index}");
        }
        let mut app = App::open(Page::Terminal);
        app.keys(&[VK_ESCAPE]);
        app.open_about();
        back(&mut app);
        assert_eq!(page(&app), Some(Page::Theme), "way {index}");
    }
}

#[test]
fn the_settings_open_on_a_page_after_it() {
    let mut app = App::open(Page::Look);
    app.open_about();
    app.click_on(Id::ClosePanel);
    assert!(!app.ui.panel_open());
    app.ui.open_panel(app.ui.last_page());
    assert_eq!(page(&app), Some(Page::Look));
}

#[test]
fn it_ends_a_preview_and_a_search() {
    let mut app = App::open(Page::Theme);
    app.keys(&[VK_L, VK_I]);
    assert!(app.state.preview.is_some());
    app.open_about();
    assert_eq!(app.state.preview, None);
    app.keys(&[VK_ESCAPE]);
    assert!(app.ui.panel_open() && !app.ui.panel.searching());
}

const STOPS: [(Id, Option<UiAction>); 5] = [
    (Id::CopyVersion, Some(UiAction::CopyVersion)),
    (Id::Repository, Some(UiAction::OpenRepository)),
    (Id::Licenses, Some(UiAction::OpenLicenses)),
    (Id::Back, None),
    (Id::ClosePanel, None),
];

#[test]
fn it_works_without_a_pointer() {
    let mut app = about();
    for (id, action) in STOPS {
        assert_eq!(focused(&app), id);
        if let Some(action) = action {
            app.keys(&[VK_RETURN, VK_SPACE]);
            assert_eq!(app.actions, [action.clone(), action]);
            app.actions.clear();
        }
        app.keys(&[VK_TAB]);
        assert!(app.ui.panel.ring);
    }
    assert_eq!(focused(&app), STOPS[0].0);
    app.chord(Mods::SHIFT, VK_TAB);
    app.keys(&[VK_RETURN]);
    assert!(!app.ui.panel_open());
}

#[test]
fn a_click_asks_for_the_same() {
    let mut app = about();
    for (id, action) in STOPS {
        if let Some(action) = action {
            app.click_on(id);
            assert_eq!(app.actions, [action]);
            app.actions.clear();
        }
    }
}

#[test]
fn it_names_the_version() {
    for (korean, version) in [(true, "버전 "), (false, "Version ")] {
        let mut app = about();
        app.state.korean = korean;
        let layout = layout(&app);
        let [_, (_, content), _] = layout.groups();
        let Kind::About(shown) = &content[0].kind else {
            panic!("the name of moa comes first");
        };
        assert_eq!(*shown, version.to_owned() + env!("CARGO_PKG_VERSION"));
    }
}

#[test]
fn nothing_is_cut_in_a_narrow_window() {
    for ((width, height), korean) in SIZES
        .into_iter()
        .flat_map(|size| [(size, true), (size, false)])
    {
        let what = format!("{width}x{height} {korean}");
        let mut app = about();
        app.ui.size = SizeF { width, height };
        app.state.korean = korean;
        let layout = layout(&app);
        let text = &app.ui.text;
        for item in layout.groups().iter().flat_map(|(_, items)| *items) {
            let room = item.rect.width;
            let (needed, room) = match &item.kind {
                Kind::Title(title) => (text.width(title, Type::Title), room),
                Kind::Button { label, .. } => (text.width(label, Type::Body), room),
                Kind::Field {
                    label,
                    control: Control::Leaves(value),
                    ..
                } => {
                    let texts = text.width(label, Type::Body) + text.width(value, Type::Body);
                    // The gap between them, and the sign at the end.
                    (texts + 16.0 + 18.0, room - 2.0 * BLEED)
                }
                Kind::Note(note) => (text.height(note, Type::Small, room), item.rect.height),
                _ => continue,
            };
            assert!(needed <= room, "{what}: {needed} in {room}");
        }

        // The last stop also shows the text under it.
        app.keys(&[VK_TAB, VK_TAB]);
        let (id, rect) = app.ui.panel.focus_rect(&layout).unwrap();
        assert_eq!(id, Id::Licenses);
        assert!(inside(rect, layout.viewport), "{what}: {rect:?}");
        assert_eq!(app.ui.panel.scroll, layout.max_scroll(), "{what}");
    }
}

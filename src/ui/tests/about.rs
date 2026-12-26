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
    app.ui.panel_title(&app.state.model()).unwrap()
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
fn every_way_out_closes_the_panel() {
    let ways: [fn(&mut App); 3] = [
        |app| app.keys(&[VK_ESCAPE]),
        |app| app.click_on(Id::ClosePanel),
        |app| {
            while focused(app) != Id::ClosePanel {
                app.keys(&[VK_TAB]);
            }
            app.keys(&[VK_RETURN]);
        },
    ];
    for (index, leave) in ways.into_iter().enumerate() {
        for from in PAGES {
            let mut app = App::open(from);
            // The terminal has the keyboard until the entry is chosen.
            app.click((100.0, 300.0));
            app.open_about();
            assert_eq!(title(&app), "About moa");
            assert_eq!(page(&app), None);
            assert!(app.ui.panel_has_keys());
            app.open_about();
            leave(&mut app);
            assert!(!app.ui.panel_open(), "way {index}");
        }
    }
}

#[test]
fn the_settings_open_on_their_last_page_after_it() {
    for from in PAGES {
        for closed in [false, true] {
            let mut app = App::open(from);
            if closed {
                app.keys(&[VK_ESCAPE]);
            }
            app.open_about();
            app.click_on(Id::ClosePanel);
            app.ui.open_panel(app.ui.last_page());
            assert_eq!(page(&app), Some(from), "{closed}");
        }
    }
}

#[test]
fn its_header_is_the_one_of_a_page() {
    let header = |app: &App| {
        let layout = layout(app);
        let [(_, header), ..] = layout.groups();
        let header = header.iter().filter(|item| item.id != Some(Id::Pages));
        header.map(|item| (item.id, item.rect)).collect::<Vec<_>>()
    };
    for (width, height) in SIZES {
        let mut app = App::open(Page::Look);
        app.ui.size = SizeF { width, height };
        let page = header(&app);
        app.open_about();
        assert_eq!(header(&app), page, "{width}x{height}");
    }
}

#[test]
fn it_ends_a_preview_and_a_search() {
    let mut app = App::open(Page::Theme);
    app.keys(&[VK_L, VK_I]);
    assert!(app.state.preview.is_some());
    app.open_about();
    assert_eq!(app.state.preview, None);
    // With a search, the first one would only clear it.
    app.keys(&[VK_ESCAPE]);
    assert!(!app.ui.panel_open());
}

const STOPS: [(Id, Option<UiAction>); 5] = [
    (Id::Update, Some(UiAction::LookForUpdate)),
    (Id::CopyVersion, Some(UiAction::CopyVersion)),
    (Id::Repository, Some(UiAction::OpenRepository)),
    (Id::Licenses, Some(UiAction::OpenLicenses)),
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

fn statuses() -> [Status; 5] {
    let page = "https://github.com/someone/moa/releases/tag/v10.20.30";
    [
        Status::Unknown,
        Status::Looking,
        Status::Latest,
        Status::Newer(Release::parse(page).unwrap()),
        Status::Failed,
    ]
}

/// The text about newer versions, and the button under it with whether it can be pressed.
fn news(app: &App) -> (Option<String>, &'static str, bool) {
    let layout = layout(app);
    let [_, (_, content), _] = layout.groups();
    let at = content.iter().position(|item| item.id == Some(Id::Update));
    let at = at.unwrap();
    let Kind::Button { label, enabled } = content[at].kind else {
        panic!("people press it");
    };
    let text = match &content[at - 1].kind {
        Kind::Note(text) => Some(text.clone()),
        _ => None,
    };
    (text, label, enabled)
}

#[test]
fn it_says_what_is_known_about_newer_versions() {
    let korean = [
        (None, "업데이트 확인", true),
        (None, "확인하는 중…", false),
        (Some("최신 버전입니다."), "업데이트 확인", true),
        (
            Some("moa 10.20.30 버전이 나왔습니다. 설치 파일을 다운로드해 실행하면 업데이트됩니다."),
            "다운로드 페이지 열기",
            true,
        ),
        (
            Some("새 버전을 확인하지 못했습니다. 인터넷 연결을 확인한 뒤 다시 시도해 주세요."),
            "업데이트 확인",
            true,
        ),
    ];
    let english = [
        (None, "Check for updates", true),
        (None, "Checking…", false),
        (Some("moa is up to date."), "Check for updates", true),
        (
            Some("moa 10.20.30 is available. Download and run the setup file to update."),
            "Open download page",
            true,
        ),
        (
            Some("Could not check for a new version. Check the internet connection and try again."),
            "Check for updates",
            true,
        ),
    ];
    let mut app = about();
    for (is_korean, expected) in [(true, korean), (false, english)] {
        app.state.korean = is_korean;
        for (status, (text, label, enabled)) in statuses().into_iter().zip(expected) {
            app.state.update = status;
            assert_eq!(news(&app), (text.map(Into::into), label, enabled));
        }
    }
}

#[test]
fn a_newer_version_opens_its_page_every_time() {
    let mut app = about();
    app.state.update = statuses()[3].clone();
    app.keys(&[VK_RETURN, VK_SPACE]);
    app.click_on(Id::Update);
    app.click_on(Id::Update);
    assert_eq!(app.actions, [const { UiAction::OpenDownload }; 4]);
}

#[test]
fn a_look_leaves_the_keyboard_and_the_buttons_in_place() {
    let places = |app: &App| {
        let layout = layout(app);
        [Id::Update, Id::CopyVersion, Id::Licenses].map(|id| layout.item(id).unwrap().rect)
    };
    let [unknown, looking, latest, newer, failed] = statuses();
    for before in [unknown, latest.clone(), failed.clone()] {
        for after in [&latest, &newer, &failed] {
            let what = format!("{before:?} {after:?}");
            let mut app = about();
            app.state.update = before.clone();
            let start = places(&app);
            app.click_on(Id::Update);
            app.state.update = looking.clone();
            assert_eq!(places(&app), start, "{what}");
            // The second press of a double click, and an impatient one.
            app.click_on(Id::Update);
            app.keys(&[VK_RETURN]);
            assert_eq!(app.actions, [UiAction::LookForUpdate], "{what}");
            assert_eq!(focused(&app), Id::Update, "{what}");
            app.state.update = after.clone();
            assert_eq!(focused(&app), Id::Update, "{what}");

            app.state.update = looking.clone();
            app.keys(&[VK_TAB]);
            app.state.update = after.clone();
            assert_eq!(focused(&app), Id::CopyVersion, "{what}");
        }
    }
}

#[test]
fn nothing_is_cut_in_a_narrow_window() {
    for (((width, height), korean), status) in SIZES
        .into_iter()
        .flat_map(|size| [(size, true), (size, false)])
        .flat_map(|window| statuses().map(|status| (window, status)))
    {
        let what = format!("{width}x{height} {korean} {status:?}");
        let mut app = about();
        app.ui.size = SizeF { width, height };
        app.state.korean = korean;
        app.state.update = status;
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
        app.keys(&[VK_TAB, VK_TAB, VK_TAB]);
        let (id, rect) = app.ui.panel.focus_rect(&layout).unwrap();
        assert_eq!(id, Id::Licenses);
        assert!(inside(rect, layout.viewport), "{what}: {rect:?}");
        assert_eq!(app.ui.panel.scroll, layout.max_scroll(), "{what}");
    }
}

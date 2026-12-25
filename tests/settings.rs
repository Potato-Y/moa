use std::{env, fs, path::PathBuf, process};

use moa::{
    keys::{Action, Chord, KeyBindings},
    model::CursorShape,
    settings::{Bell, RightClick, Settings, WindowPlacement},
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("moa-settings-{}-{name}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, text: impl AsRef<[u8]>) {
        fs::write(self.0.join("config"), text).unwrap();
    }

    fn text(&self) -> String {
        fs::read_to_string(self.0.join("config")).unwrap()
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn load(name: &str, text: &str) -> Settings {
    let dir = TempDir::new(name);
    dir.write(text);
    Settings::load(&dir.0)
}

#[test]
fn every_setting_survives_a_round_trip() {
    let mut keys = KeyBindings::default();
    // Swapped, so loading must not let one line undo the other.
    keys.set(Action::CloseTab, Chord::parse("ctrl+shift+t"));
    keys.set(Action::NewTab, Chord::parse("ctrl+shift+w"));
    keys.set(Action::Paste, None);
    let settings = Settings {
        theme: "밤 = 바다 #2".into(),
        font_family: "D2Coding ligature".into(),
        font_size: 13.5,
        line_height: 1.15,
        padding: 0,
        opacity: 0.85,
        cursor: CursorShape::Bar,
        cursor_blink: false,
        shell: Some(r#""C:\Program Files\Git\bin\bash.exe" -l -c "a=b""#.into()),
        start_dir: Some(r"C:\Users\한글 이름".into()),
        scrollback_lines: 1_000_000,
        bell: Bell::Sound,
        copy_on_select: true,
        right_click: RightClick::Paste,
        confirm_multiline_paste: false,
        restore_window: false,
        confirm_close: false,
        check_updates: false,
        window: Some(WindowPlacement {
            x: -1920,
            y: 12,
            width: 1200,
            height: 800,
            maximized: true,
        }),
        keys,
    };
    let dir = TempDir::new("round-trip");
    let nested = dir.0.join("not there yet");
    settings.save(&nested).unwrap();
    assert_eq!(Settings::load(&nested), settings);

    Settings::default().save(&nested).unwrap();
    assert_eq!(Settings::load(&nested), Settings::default());
    assert_eq!(
        fs::read_dir(&nested).unwrap().count(),
        1,
        "no temporary file stays"
    );
}

#[test]
fn bad_values_keep_the_default_and_numbers_are_clamped() {
    let dir = TempDir::new("missing");
    assert_eq!(Settings::load(&dir.0.join("nowhere")), Settings::default());

    let nonsense = "theme =\nfont_size = big\nline_height = NaN\npadding = 1.5\ncursor = star\n\
        cursor_blink = maybe\nscrollback_lines =\nbell = loud\nwindow = 1 2 0 4\n\
        key.copy = t\nkey.nothing = f5\n= = =\n\u{0}\u{1}";
    assert_eq!(load("nonsense", nonsense), Settings::default());

    let low = load(
        "low",
        "font_size = -3\nline_height = 0\npadding = -1\nopacity = 0\nscrollback_lines = -9",
    );
    assert_eq!((low.font_size, low.line_height, low.padding), (6.0, 0.8, 0));
    assert_eq!((low.opacity, low.scrollback_lines), (0.3, 0));
    let high = load(
        "high",
        "font_size = 1e9\nline_height = 9\npadding = 65\nopacity = 2\nscrollback_lines = 99999999999",
    );
    assert_eq!(
        (high.font_size, high.line_height, high.padding),
        (72.0, 2.0, 64)
    );
    assert_eq!((high.opacity, high.scrollback_lines), (1.0, 1_000_000));
}

#[test]
fn files_from_windows_editors_load() {
    let expected = Settings {
        font_size: 20.0,
        ..Settings::default()
    };
    let dir = TempDir::new("encodings");
    let text = "# 글꼴\r\nfont_size = 20\r\n";
    let utf16: Vec<u8> = "\u{feff}"
        .encode_utf16()
        .chain(text.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect();
    for bytes in [format!("\u{feff}{text}").into_bytes(), utf16] {
        dir.write(bytes);
        assert_eq!(Settings::load(&dir.0), expected);
    }
}

#[test]
fn saving_keeps_what_the_person_wrote() {
    let dir = TempDir::new("comments");
    dir.write("# 내 설정\r\n\r\nfont_size=20\r\n# font_size = 99\r\nfuture_option = 1\r\nfont_size = 14\r\nkey.paste = none\r\nkey.unknown = f9\r\n");
    let mut settings = Settings::load(&dir.0);
    assert_eq!(settings.font_size, 14.0);
    settings.font_size = 16.0;
    settings.keys.reset(Action::Paste);
    settings.keys.set(Action::Copy, None);
    settings.save(&dir.0).unwrap();

    let text = dir.text();
    let start = "# 내 설정\r\n\r\nfont_size = 16\r\n# font_size = 99\r\nfuture_option = 1\r\nkey.unknown = f9\r\ntheme = moa Dark\r\n";
    assert!(text.starts_with(start), "{text}");
    let keys: Vec<&str> = text
        .lines()
        .filter(|line| line.starts_with("key."))
        .collect();
    assert_eq!(keys, ["key.unknown = f9", "key.copy = none"]);

    settings.save(&dir.0).unwrap();
    assert_eq!(dir.text(), text);
}

#[test]
fn a_line_break_in_a_value_cannot_add_a_setting() {
    let dir = TempDir::new("line-break");
    let settings = Settings {
        shell: Some("cmd.exe\nconfirm_close = false".into()),
        ..Settings::default()
    };
    settings.save(&dir.0).unwrap();
    let loaded = Settings::load(&dir.0);
    assert!(loaded.confirm_close);
    assert_eq!(
        loaded.shell.as_deref(),
        Some("cmd.exe confirm_close = false")
    );
}

#[test]
fn a_file_that_cannot_be_replaced_is_left_alone() {
    let dir = TempDir::new("locked");
    fs::create_dir(dir.0.join("config")).unwrap();
    assert!(Settings::default().save(&dir.0).is_err());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

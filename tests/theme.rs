use std::{collections::BTreeMap, env, fs, path::PathBuf, process};

use moa::{
    model::{Rgb, Theme},
    theme::{self, ImportError, ThemeStore, parse},
};

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        let dir = env::temp_dir().join(format!("moa-theme-{}-{name}", process::id()));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str, bytes: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn gray(level: u8) -> Rgb {
    Rgb::new(level, level, level)
}

/// `colors` palette entries, each 10 brighter than the one before.
fn ghostty(colors: u8) -> String {
    let palette = (0..colors).map(|i| format!("palette = {i}=#{0:02x}{0:02x}{0:02x}\n", i * 10));
    palette.collect::<String>() + "background = #101820\nforeground = #e0e0e0\n"
}

fn plist_color(name: &str, space: &str, rgb: [f64; 3]) -> String {
    let [r, g, b] = rgb;
    format!(
        "<key>{name}</key>\n<dict><key>Blue Component</key><real>{b}</real>\
         <key>Color Space</key><string>{space}</string><key>Alpha Component</key><real>1</real>\
         <key>Red Component</key><real>{r}</real><key>Green Component</key><real>{g}</real></dict>\n"
    )
}

fn plist(extra: &str) -> String {
    let palette: String = (0..16)
        .map(|i| plist_color(&format!("Ansi {i} Color"), "sRGB", [f64::from(i) / 15.0; 3]))
        .collect();
    format!(
        "<?xml version=\"1.0\"?>\n<!DOCTYPE plist PUBLIC \"-//X\" \"x.dtd\">\n<!-- a <key>note</key> -->\n\
         <plist version=\"1.0\">\n<dict>\n{extra}{palette}{}{}</dict>\n</plist>\n",
        plist_color("Foreground Color", "Calibrated", [1.0, 0.8, 0.6]),
        plist_color("Background Color", "sRGB", [0.0, 0.2, 0.4]),
    )
}

#[test]
fn reads_a_property_list() {
    let extra = plist_color("Cursor Color", "sRGB", [0.2, 1.5, -1.0])
        + &plist_color("Ansi 3 Color (Dark)", "sRGB", [1.0, 0.0, 0.0])
        + &plist_color("Ansi 16 Color", "sRGB", [1.0, 0.0, 0.0])
        + "<key>Unrelated</key><dict><key>Deep</key><dict><key>Red Component</key><real>1</real></dict></dict>";
    let text = plist(&extra);
    let theme = parse("t", text.as_bytes()).unwrap();
    assert_eq!(theme.background, Rgb::hex(0x003366));
    assert_eq!(theme.foreground, Rgb::hex(0xffcc99));
    assert_eq!(theme.cursor, Rgb::hex(0x33ff00));
    for (index, color) in theme.palette.iter().enumerate() {
        assert_eq!(*color, gray(index as u8 * 17));
    }

    let crlf = format!("\u{feff}{}", text.replace('\n', "\r\n"));
    assert_eq!(parse("t", crlf.as_bytes()).unwrap(), theme);
    let utf16: Vec<u8> = crlf.encode_utf16().flat_map(u16::to_be_bytes).collect();
    assert_eq!(parse("t", &utf16).unwrap(), theme);
}

#[test]
fn converts_p3_to_srgb() {
    let cursor = |rgb| {
        let text = plist(&plist_color("Cursor Color", "P3", rgb));
        parse("t", text.as_bytes()).unwrap().cursor
    };
    assert_eq!(cursor([1.0, 1.0, 1.0]), gray(255));
    assert_eq!(cursor([0.6, 0.6, 0.6]), gray(153));
    // sRGB red is (0.9175, 0.2003, 0.1386) in Display P3.
    assert_eq!(cursor([0.9175, 0.2003, 0.1386]), Rgb::hex(0xff0000));
    assert_eq!(cursor([0.0, 1.0, 0.0]), Rgb::hex(0x00ff00));
}

#[test]
fn reads_the_ghostty_format() {
    let text = "\u{feff}# a comment = here\r\n  palette=1 = 0A0B0C\r\n".to_owned()
        + &ghostty(16)
            .replace("palette = 1=#0a0a0a\n", "")
            .replace('\n', "\r\n")
        + "cursor-color = \"#FF8800\"\r\nselection-background = cell-foreground\r\npalette = 200=#ffffff\r\nfont-size = 3\r\n";
    let theme = parse("t", text.as_bytes()).unwrap();
    assert_eq!(theme.palette[1], Rgb::hex(0x0a0b0c));
    assert_eq!(theme.palette[15], gray(150));
    assert_eq!(theme.background, Rgb::hex(0x101820));
    assert_eq!(theme.cursor, Rgb::hex(0xff8800));
}

#[test]
fn missing_colors_fall_back() {
    let theme = parse("t", ghostty(8).as_bytes()).unwrap();
    assert_eq!(theme.palette[7], gray(70));
    assert_eq!(theme.palette[8..], theme::dark().palette[8..]);
    assert_eq!(theme.cursor, theme.foreground);
    assert_eq!(theme.cursor_text, theme.background);
    assert_ne!(theme.selection_background, theme.background);
    assert!(
        theme
            .selection_foreground
            .contrast(theme.selection_background)
            >= 4.5
    );

    let light = "background = #ffffff\nforeground = #202020\n";
    let theme = parse("t", (ghostty(8) + light).as_bytes()).unwrap();
    assert_eq!(theme.palette[8..], theme::light().palette[8..]);

    for selection in [
        "background = #e8e8e8",
        "background = #181818",
        "foreground = #000000",
        "foreground = #ffffff",
    ] {
        let text = ghostty(8) + "selection-" + selection;
        let theme = parse("t", text.as_bytes()).unwrap();
        let contrast = theme
            .selection_foreground
            .contrast(theme.selection_background);
        assert!(contrast >= 4.5, "{selection}: {contrast:.2}");
    }
}

#[test]
fn rejects_what_is_not_a_complete_theme() {
    let error = parse("t", b"palette = 0=#000000\nbackground = #000000").unwrap_err();
    assert!(matches!(
        error,
        ImportError::Missing {
            background: false,
            foreground: true,
            palette_colors: 1
        }
    ));
    assert!(error.message(true).contains("글자색"));
    assert!(!error.message(true).contains("배경색"));
    assert!(error.message(false).contains("foreground"));
    assert!(matches!(
        parse("t", ghostty(7).as_bytes()),
        Err(ImportError::Missing {
            background: false,
            foreground: false,
            palette_colors: 7
        })
    ));

    let noise: Vec<u8> = (0..70_000u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect();
    let garbage: [&[u8]; 9] = [
        b"",
        b"<",
        b"<!--",
        b"</dict></dict></dict><dict>",
        b"<html><body>404</body></html>",
        b"\xff\xfe\x00",
        b"\xff\xfe",
        "palette = 한글=한글\nbackground = #한글\n".as_bytes(),
        &noise,
    ];
    for bytes in garbage {
        assert!(matches!(parse("t", bytes), Err(ImportError::NotATheme)));
    }
    let whole = plist("");
    for end in 0..whole.len() {
        let _ = parse("t", &whole.as_bytes()[..end]);
    }
}

#[test]
fn imported_themes_are_saved_and_listed() {
    let dir = TempDir::new("store");
    let store = ThemeStore::open(&dir.0.join("moa"));
    assert_eq!(names(&store), [theme::DARK, theme::LIGHT]);

    let source = dir.file("Zebra Night.itermcolors.txt", plist(""));
    let imported = store.import(&source).unwrap();
    assert_eq!(imported.name, "Zebra Night");
    store.import(&dir.file("apple 1.5", ghostty(16))).unwrap();
    assert_eq!(
        names(&store),
        [theme::DARK, theme::LIGHT, "apple 1.5", "Zebra Night"]
    );
    assert_eq!(store.get("Zebra Night"), Some(imported.clone()));
    assert_eq!(store.list()[3], imported);

    fs::write(&source, ghostty(16)).unwrap();
    let replaced = store.import(&source).unwrap();
    assert_ne!(replaced, imported);
    assert_eq!(store.get("Zebra Night"), Some(replaced));
    assert_eq!(names(&store).len(), 4);

    store.remove("Zebra Night").unwrap();
    assert_eq!(store.get("Zebra Night"), None);
    assert_eq!(names(&store), [theme::DARK, theme::LIGHT, "apple 1.5"]);
}

#[test]
fn names_are_safe_for_windows_and_do_not_hide_built_in_themes() {
    let dir = TempDir::new("names");
    let store = ThemeStore::open(&dir.0);
    let source = dir.file("source", ghostty(16));
    // Verbatim paths reach names that Windows would otherwise change.
    let verbatim = |name: &str| PathBuf::from(format!(r"\\?\{}\{name}", dir.0.display()));
    for (file, expected) in [
        ("MOA dark.itermcolors", "MOA dark 2"),
        ("nul.itermcolors", "_nul"),
        ("Com1.mine.conf", "_Com1.mine"),
        ("COM10.xml", "COM10"),
        ("dots...TXT", "dots"),
        (" spaced .txt", "spaced"),
        (".txt", "theme"),
        ("밤바다 (1)+.itermcolors", "밤바다 (1)+"),
    ] {
        fs::copy(&source, verbatim(file)).unwrap();
        let theme = store.import(&verbatim(file)).unwrap();
        assert_eq!(theme.name, expected);
        assert_eq!(store.get(expected), Some(theme));
        assert!(
            names(&store).iter().any(|name| name == expected),
            "{expected}"
        );
        fs::remove_file(verbatim(file)).unwrap();
    }
    assert_eq!(store.get(theme::DARK), Some(theme::dark()));
    assert!(store.remove(theme::DARK).is_err());
    for name in ["../source", r"..\source", "nul", "", ".", "C:source"] {
        assert_eq!(store.get(name), None, "{name}");
        assert!(store.remove(name).is_err(), "{name}");
    }
    assert!(source.exists());
}

#[test]
fn unreadable_files_are_reported() {
    let dir = TempDir::new("errors");
    let store = ThemeStore::open(&dir.0);
    let huge = ghostty(16) + &"#".repeat(1024 * 1024);
    let error = store.import(&dir.file("huge", huge)).unwrap_err();
    assert!(matches!(error, ImportError::TooLarge));
    assert!(matches!(
        store.import(&dir.0.join("nowhere")),
        Err(ImportError::Read(_))
    ));
    assert!(matches!(store.import(&dir.0), Err(ImportError::Read(_))));
    dir.file("themes", "in the way");
    let error = store.import(&dir.file("fine", ghostty(16))).unwrap_err();
    assert!(matches!(error, ImportError::Save(_)));
}

fn names(store: &ThemeStore) -> Vec<String> {
    store.list().into_iter().map(|theme| theme.name).collect()
}

/// Set `MOA_THEME_CORPUS` to one folder of theme files, or to several separated by `;`. A theme
/// found in more than one folder must have the same colors in each.
#[test]
#[ignore = "needs a folder of downloaded themes"]
fn corpus() {
    let folders = env::var("MOA_THEME_CORPUS").expect("MOA_THEME_CORPUS is set");
    let scratch = TempDir::new("corpus");
    let store = ThemeStore::open(&scratch.0);
    let mut first: BTreeMap<String, Theme> = BTreeMap::new();
    let (mut files, mut failures, mut differences) = (0, 0, 0);
    for folder in folders.split(';') {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            files += 1;
            let theme = match store.import(&path) {
                Ok(theme) => theme,
                Err(error) => {
                    failures += 1;
                    println!("FAILED {}: {}", path.display(), error.message(false));
                    continue;
                }
            };
            assert_eq!(store.get(&theme.name).as_ref(), Some(&theme));
            let Some(other) = first.get(&theme.name) else {
                first.insert(theme.name.clone(), theme);
                continue;
            };
            let largest = |(name, a, b): (String, Rgb, Rgb)| {
                let step =
                    a.r.abs_diff(b.r)
                        .max(a.g.abs_diff(b.g))
                        .max(a.b.abs_diff(b.b));
                (step > 1).then(|| format!("{name} {a:02x?} {b:02x?}"))
            };
            let different: Vec<String> = pairs(other, &theme)
                .into_iter()
                .filter_map(largest)
                .collect();
            if !different.is_empty() {
                differences += 1;
                println!("DIFFERS {}: {}", theme.name, different.join("; "));
            }
        }
    }
    println!("{files} files, {failures} failed, {differences} differ between folders");
    assert_eq!(failures, 0);
}

fn pairs(a: &Theme, b: &Theme) -> Vec<(String, Rgb, Rgb)> {
    let mut pairs: Vec<_> = (0..16)
        .map(|i| (format!("palette {i}"), a.palette[i], b.palette[i]))
        .collect();
    pairs.extend([
        ("background".into(), a.background, b.background),
        ("foreground".into(), a.foreground, b.foreground),
        ("cursor".into(), a.cursor, b.cursor),
        ("cursor text".into(), a.cursor_text, b.cursor_text),
        (
            "selection background".into(),
            a.selection_background,
            b.selection_background,
        ),
        (
            "selection foreground".into(),
            a.selection_foreground,
            b.selection_foreground,
        ),
    ]);
    pairs
}

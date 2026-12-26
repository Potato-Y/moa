//! Draws the interface in the states that matter, over a made-up terminal screen.
//!
//! `cargo run --example ui_sample -- <folder> [part of a name]` writes one PNG per state.

mod png;

use moa::model::{
    Cell, CellText, CellWidth, Cursor, Frame, ImagePixels, Line, Mods, Rgb, Scrollbar, Theme,
};
use moa::render::{FontSettings, Gfx, GridPainter, PaintOptions, monospace_families};
use moa::settings::Settings;
use moa::theme;
use moa::ui::*;
use moa::update::{Release, Status};
use std::path::Path;
use std::time::{Duration, Instant};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::core::Result;

const CAPTION: SizeF = SizeF {
    width: 138.0,
    height: 32.0,
};

fn main() -> Result<()> {
    let mut arguments = std::env::args().skip(1);
    let folder = arguments
        .next()
        .expect("usage: ui_sample <folder> [part of a name]");
    let wanted = arguments.next().unwrap_or_default();
    std::fs::create_dir_all(&folder).expect("the folder cannot be created");
    let fonts = monospace_families();

    let shoot = |name: &str, size: (f32, f32), dpi: f32, look: Look, steps: &dyn Fn(&mut Stage)| {
        if !name.contains(&wanted) {
            return Ok(());
        }
        let mut stage = Stage::new(size, dpi, look, &fonts)?;
        steps(&mut stage);
        let path = Path::new(&folder).join(format!("{name}.png"));
        png::write(&path, &stage.settled()?)?;
        println!("{}", path.display());
        Ok::<_, windows::core::Error>(())
    };
    use Look::*;

    let wide = (960.0, 600.0);
    shoot("tabs-1", wide, 96.0, Dark, &|_| {})?;
    shoot("tabs-1-light-168", wide, 168.0, Light, &|_| {})?;
    let five = |stage: &mut Stage| {
        stage.tabs(5);
        stage.app.active = 1;
        stage.hover(420.0, 16.0);
    };
    shoot("tabs-5", wide, 96.0, Dark, &five)?;
    shoot("tabs-5-light", wide, 96.0, Light, &five)?;
    shoot("tabs-5-168", wide, 168.0, Dark, &five)?;
    shoot("tabs-5-inactive", wide, 96.0, Dark, &|stage| {
        five(stage);
        stage.app.window.active = false;
    })?;
    shoot("tabs-many", wide, 96.0, Dark, &|stage| {
        stage.tabs(16);
        stage.app.active = 9;
    })?;

    for (look, look_name) in [(Dark, "dark"), (Light, "light")] {
        for (page, page_name) in [
            (Page::Theme, "theme"),
            (Page::Look, "look"),
            (Page::Terminal, "terminal"),
            (Page::Shortcuts, "shortcuts"),
        ] {
            let name = format!("panel-{page_name}-{look_name}");
            shoot(&name, (960.0, 640.0), 96.0, look, &|stage| {
                stage.app.korean = look == Dark;
                stage.open(page);
            })?;
            let name = format!("panel-{page_name}-{look_name}-168");
            shoot(&name, (640.0, 640.0), 168.0, look, &|stage| {
                stage.app.korean = look == Light;
                stage.open(page);
            })?;
        }
    }
    for (look, look_name) in [(Dark, "dark"), (Light, "light")] {
        for (keys, state) in [
            (&[VK_M, VK_O][..], "found"),
            (&[VK_M, VK_I], "tried"),
            (&[VK_X, VK_Y, VK_Z], "nothing"),
            (&[], "hint"),
        ] {
            for dpi in [96.0, 168.0] {
                let name = format!("search-{state}-{look_name}-{dpi}");
                shoot(&name, (640.0, 640.0), dpi, look, &|stage| {
                    stage.app.korean = (look == Dark) == (dpi == 96.0);
                    stage.open(Page::Theme);
                    for key in keys {
                        stage.press(*key);
                    }
                })?;
            }
        }
    }
    shoot("search-long", (320.0, 480.0), 168.0, Dark, &|stage| {
        stage.open(Page::Theme);
        for _ in 0..8 {
            for key in [VK_L, VK_O, VK_N, VK_G, VK_SPACE] {
                stage.press(key);
            }
        }
        stage.hover(250.0, 66.0);
    })?;
    shoot("search-contrast", wide, 96.0, Contrast, &|stage| {
        stage.open(Page::Theme);
        stage.press(VK_M);
    })?;
    shoot("panel-contrast", wide, 96.0, Contrast, &|stage| {
        stage.open(Page::Terminal);
    })?;
    shoot("panel-odd-theme", wide, 96.0, Odd, &|stage| {
        stage.tabs(3);
        stage.open(Page::Look);
    })?;
    shoot("fonts", wide, 96.0, Dark, &|stage| {
        stage.open(Page::Look);
        stage.press(VK_RETURN);
    })?;
    for (look, look_name) in [(Dark, "dark"), (Light, "light"), (Contrast, "contrast")] {
        for (size_name, size) in [
            ("", (640.0, 640.0)),
            ("-narrow", (320.0, 480.0)),
            ("-tiny", (320.0, 200.0)),
        ] {
            for dpi in [96.0, 168.0] {
                let name = format!("about-{look_name}{size_name}-{dpi}");
                shoot(&name, size, dpi, look, &|stage| {
                    stage.app.korean = look != Light;
                    stage.open_about();
                })?;
            }
        }
    }
    let page = "https://github.com/someone/moa/releases/tag/v0.2.0";
    let newer = Release::parse(page).expect("a page of a release");
    for (status, state) in [
        (Status::Looking, "looking"),
        (Status::Latest, "latest"),
        (Status::Newer(newer), "newer"),
        (Status::Failed, "failed"),
    ] {
        for (look, look_name) in [(Dark, "dark"), (Light, "light"), (Contrast, "contrast")] {
            for (size_name, size, dpi) in
                [("", (640.0, 640.0), 96.0), ("-tiny", (320.0, 200.0), 168.0)]
            {
                let name = format!("about-{state}-{look_name}{size_name}");
                shoot(&name, size, dpi, look, &|stage| {
                    stage.app.korean = look != Light;
                    stage.app.update = status.clone();
                    stage.open_about();
                })?;
            }
        }
    }
    for tabs in 1..=6 {
        let look = if tabs % 2 == 1 { Dark } else { Light };
        shoot(&format!("about-focus-{tabs}"), wide, 96.0, look, &|stage| {
            stage.open_about();
            for _ in 0..tabs {
                stage.press(VK_TAB);
            }
        })?;
    }
    shoot("about-tiny-end", (320.0, 200.0), 168.0, Dark, &|stage| {
        stage.open_about();
        stage.press(VK_TAB);
        stage.press(VK_TAB);
        stage.press(VK_TAB);
    })?;
    shoot("about-hover", (640.0, 640.0), 168.0, Dark, &|stage| {
        stage.open_about();
        stage.hover(500.0, 271.0);
    })?;
    shoot("about-copied", wide, 96.0, Light, &|stage| {
        stage.open_about();
        stage.ui.show_banner(Banner {
            text: "버전 정보를 복사했습니다.".into(),
            buttons: Vec::new(),
            kind: BannerKind::Info,
        });
    })?;
    shoot("narrow", (420.0, 480.0), 96.0, Dark, &|stage| {
        stage.tabs(3);
        stage.open(Page::Terminal);
    })?;
    shoot("narrow-english", (320.0, 760.0), 168.0, Light, &|stage| {
        stage.app.korean = false;
        stage.open(Page::Terminal);
    })?;
    shoot("tiny", (320.0, 200.0), 96.0, Light, &|stage| {
        stage.tabs(3);
        stage.open(Page::Theme);
    })?;
    let undo = |korean: bool| Banner {
        text: if korean {
            "‘Rose Dusk’ 테마를 적용했습니다."
        } else {
            "“Rose Dusk” is now your theme."
        }
        .into(),
        buttons: vec![(
            if korean { "되돌리기" } else { "Undo" }.into(),
            BannerAction::Undo,
        )],
        kind: BannerKind::Info,
    };
    shoot("banner", wide, 96.0, Dark, &|stage| {
        stage.ui.show_banner(undo(true))
    })?;
    shoot("banner-panel-light", wide, 96.0, Light, &|stage| {
        stage.open(Page::Theme);
        stage.ui.show_banner(undo(false));
    })?;
    shoot("banner-problem", (560.0, 360.0), 168.0, Dark, &|stage| {
        stage.ui.show_banner(Banner {
            text:
                "‘pwsh.exe’를 시작하지 못해 기본 셸을 열었습니다. 지정한 파일을 찾을 수 없습니다."
                    .into(),
            buttons: vec![("다시 시작".into(), BannerAction::RestartShell)],
            kind: BannerKind::Problem,
        });
    })?;
    let update = |korean: bool| {
        let [text, later, update] = if korean {
            [
                "moa 0.2.0 버전이 나왔습니다. 설치 파일을 다운로드해 실행하면 업데이트됩니다.",
                "나중에",
                "다운로드 페이지 열기",
            ]
        } else {
            [
                "moa 0.2.0 is available. Download and run the setup file to update.",
                "Later",
                "Open download page",
            ]
        };
        Banner {
            text: text.into(),
            buttons: vec![
                (later.into(), BannerAction::Dismiss),
                (update.into(), BannerAction::Update),
            ],
            kind: BannerKind::Question,
        }
    };
    for (look, look_name) in [(Dark, "dark"), (Light, "light"), (Contrast, "contrast")] {
        for (korean, language) in [(true, "korean"), (false, "english")] {
            for (size_name, size, dpi) in [("wide", wide, 96.0), ("tiny", (320.0, 200.0), 192.0)] {
                let name = format!("banner-update-{look_name}-{language}-{size_name}");
                shoot(&name, size, dpi, look, &|stage| {
                    stage.app.korean = korean;
                    stage.ui.show_banner(update(korean));
                })?;
            }
        }
    }
    shoot("drop-theme", wide, 96.0, Dark, &|stage| {
        stage.ui.set_drop_hint(Some(DropHint::ImportTheme));
    })?;
    shoot("drop-path-light", wide, 96.0, Light, &|stage| {
        stage.app.korean = false;
        stage.ui.set_drop_hint(Some(DropHint::PastePath));
    })?;
    shoot("tooltip", wide, 96.0, Dark, &|stage| {
        stage.hover(766.0, 16.0)
    })?;
    shoot("tooltip-tab-light", wide, 96.0, Light, &|stage| {
        stage.tabs(8);
        stage.hover(40.0, 16.0);
    })?;
    shoot("panel-behind", (960.0, 640.0), 96.0, Dark, &|stage| {
        stage.open(Page::Theme);
        stage.press(VK_DOWN);
        stage.ui.switch_keys();
    })?;
    shoot("panel-reset", (960.0, 640.0), 96.0, Light, &|stage| {
        stage.app.settings.opacity = 0.9;
        stage.open(Page::Look);
        stage.hover(780.0, 595.0);
    })?;
    shoot("recording", (960.0, 640.0), 96.0, Dark, &|stage| {
        stage.open(Page::Shortcuts);
        stage.press(VK_DOWN);
        stage.press(VK_RETURN);
    })?;
    shoot("recorded", (960.0, 640.0), 168.0, Light, &|stage| {
        stage.open(Page::Shortcuts);
        stage.press(VK_DOWN);
        stage.press(VK_RETURN);
        stage.press_with(Mods::CTRL | Mods::SHIFT, VK_T);
    })?;
    shoot("focus-theme", (960.0, 640.0), 96.0, Dark, &|stage| {
        stage.open(Page::Theme);
        stage.press(VK_DOWN);
        stage.press(VK_DOWN);
        stage.press(VK_DOWN);
    })?;
    shoot("focus-pages", (960.0, 640.0), 96.0, Light, &|stage| {
        stage.open(Page::Look);
        stage.press(VK_TAB);
        stage.press(VK_TAB);
        for _ in 0..3 {
            stage.press_with(Mods::SHIFT, VK_TAB);
        }
    })?;
    shoot("focus-slider", (960.0, 640.0), 168.0, Dark, &|stage| {
        stage.open(Page::Look);
        for _ in 0..4 {
            stage.press(VK_TAB);
        }
        stage.press(VK_LEFT);
        stage.press(VK_LEFT);
    })?;
    shoot("scrolled", wide, 96.0, Dark, &|stage| {
        stage.ui.set_scroll(Scrollbar {
            total: 400,
            offset: 120,
            len: 30,
        });
        stage.hover(952.0, 300.0);
    })?;
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Look {
    Dark,
    Light,
    Odd,
    Contrast,
}

/// Plays the app: keeps the state and does what the interface asks for.
struct Stage<'a> {
    ui: Ui,
    gfx: Gfx,
    size: SizeF,
    dpi: f32,
    now: Instant,
    app: App<'a>,
}

struct App<'a> {
    settings: Settings,
    preview: Option<String>,
    themes: Vec<ThemeEntry>,
    fonts: &'a [String],
    shells: Vec<ShellEntry>,
    update: Status,
    tabs: Vec<TabInfo>,
    active: usize,
    window: WindowState,
    korean: bool,
    contrast: bool,
}

impl App<'_> {
    fn model(&self) -> UiModel<'_> {
        UiModel {
            theme: self.theme(),
            settings: &self.settings,
            tabs: &self.tabs,
            active_tab: self.active,
            themes: &self.themes,
            fonts: self.fonts,
            shells: &self.shells,
            update: &self.update,
            window: self.window,
            korean: self.korean,
            reduce_motion: false,
            high_contrast: self.contrast,
        }
    }

    fn theme(&self) -> &Theme {
        let name = self.preview.as_ref().unwrap_or(&self.settings.theme);
        let entry = self.themes.iter().find(|entry| entry.theme.name == *name);
        &entry.expect("only known themes are asked for").theme
    }
}

impl<'a> Stage<'a> {
    fn new(size: (f32, f32), dpi: f32, look: Look, fonts: &'a [String]) -> Result<Self> {
        let scale = dpi / 96.0;
        let themes = themes();
        let theme = match look {
            Look::Dark | Look::Contrast => 0,
            Look::Light => 1,
            Look::Odd => 4,
        };
        let mut stage = Self {
            ui: Ui::new()?,
            gfx: Gfx::offscreen((size.0 * scale) as u32, (size.1 * scale) as u32)?,
            size: SizeF {
                width: size.0,
                height: size.1,
            },
            dpi,
            now: Instant::now(),
            app: App {
                settings: Settings {
                    theme: themes[theme].theme.name.clone(),
                    ..Default::default()
                },
                preview: None,
                themes,
                fonts,
                shells: [
                    ("PowerShell 7", "pwsh.exe"),
                    ("Windows PowerShell", "powershell.exe"),
                    ("명령 프롬프트", "cmd.exe"),
                    ("Ubuntu (WSL)", "wsl.exe -d Ubuntu"),
                ]
                .map(|(label, command)| ShellEntry {
                    label: label.into(),
                    command: command.into(),
                })
                .into(),
                update: Status::Unknown,
                tabs: Vec::new(),
                active: 0,
                window: WindowState {
                    active: true,
                    maximized: false,
                    overhang: 0.0,
                    full_screen: false,
                    caption_buttons: CAPTION,
                },
                korean: true,
                contrast: look == Look::Contrast,
            },
        };
        stage.tabs(1);
        stage.settled()?;
        Ok(stage)
    }

    fn tabs(&mut self, count: usize) {
        let titles = [
            "herdr — moa",
            "cargo watch",
            "~/Documents/moa/src/ui",
            "번역 작업 기록",
            "ssh build-server",
        ];
        self.app.tabs = (0..count)
            .map(|index| TabInfo {
                title: titles[index % titles.len()].into(),
                attention: index == 3,
            })
            .collect();
        // One frame with the old tabs, so the change is over when the picture is taken.
        self.settled().expect("the sample cannot be drawn");
    }

    fn open(&mut self, page: Page) {
        self.ui.open_panel(page);
        self.settled().expect("the sample cannot be drawn");
    }

    fn open_about(&mut self) {
        self.ui.open_about();
        self.settled().expect("the sample cannot be drawn");
    }

    fn hover(&mut self, x: f32, y: f32) {
        let event = PointerEvent {
            kind: PointerKind::Move,
            x,
            y,
            clicks: 0,
        };
        let model = self.app.model();
        let response = self.ui.pointer(event, &model);
        self.apply(response);
    }

    fn press(&mut self, key: VIRTUAL_KEY) {
        self.press_with(0, key);
    }

    fn press_with(&mut self, mods: u16, key: VIRTUAL_KEY) {
        let model = self.app.model();
        let response = self.ui.key(key.0, Mods(mods), &model);
        self.apply(response);
        self.settled().expect("the sample cannot be drawn");
    }

    fn apply(&mut self, response: Response) {
        for action in response.actions {
            match action {
                UiAction::Change(settings) => self.app.settings = settings,
                UiAction::PreviewTheme(name) => self.app.preview = Some(name),
                UiAction::EndPreview => self.app.preview = None,
                _ => {}
            }
        }
    }

    /// The picture once nothing moves any more.
    fn settled(&mut self) -> Result<ImagePixels> {
        loop {
            let moving = self.draw()?;
            // Tooltips take 600 ms, and a banner must still be there.
            self.now += Duration::from_millis(400);
            if !moving
                && self
                    .ui
                    .wake_at()
                    .is_none_or(|at| at > self.now + Duration::from_secs(1))
            {
                return self.gfx.pixels();
            }
        }
    }

    fn draw(&mut self) -> Result<bool> {
        let scale = self.dpi / 96.0;
        let model = self.app.model();
        let theme = self.app.theme();
        let area = self.ui.grid_area(self.size, &model);
        let font = FontSettings {
            family: self.app.settings.font_family.clone(),
            size_pt: self.app.settings.font_size,
            line_height: self.app.settings.line_height,
        };
        let mut painter = GridPainter::new(&self.gfx, &font, self.dpi)?;
        let cell = painter.metrics();
        let cols = (area.width * scale / cell.width as f32).max(1.0) as u16;
        let rows = (area.height * scale / cell.height as f32).max(1.0) as u16;
        let frame = screen(theme, cols, rows);
        let options = PaintOptions {
            theme,
            focused: true,
            cursor_on: true,
            cursor_shape_override: Some(self.app.settings.cursor),
            preedit: None,
            background_opacity: 1.0,
        };
        let dc = self.gfx.begin();
        let color = |rgb: Rgb| D2D1_COLOR_F {
            r: f32::from(rgb.r) / 255.0,
            g: f32::from(rgb.g) / 255.0,
            b: f32::from(rgb.b) / 255.0,
            a: 1.0,
        };
        unsafe { dc.Clear(Some(&color(theme.background))) };
        let origin = (area.x * scale, area.y * scale);
        painter.paint(dc, origin, &frame, &options, &mut |_| None)?;
        let moving;
        unsafe {
            dc.SetDpi(self.dpi, self.dpi);
            // Stands in for the buttons that Windows draws.
            let bar = dc.CreateSolidColorBrush(&color(Ui::bar_color(&model)), None)?;
            let ink = dc.CreateSolidColorBrush(&color(theme.foreground), None)?;
            let left = self.size.width - CAPTION.width;
            let rect = |x: f32, y: f32, width: f32, height: f32| D2D_RECT_F {
                left: x,
                top: y,
                right: x + width,
                bottom: y + height,
            };
            dc.FillRectangle(&rect(left, 0.0, CAPTION.width, CAPTION.height), &bar);
            dc.FillRectangle(&rect(left + 18.0, 16.0, 10.0, 1.0), &ink);
            dc.DrawRectangle(&rect(left + 64.5, 11.5, 9.0, 9.0), &ink, 1.0, None);
            dc.FillRectangle(&rect(left + 110.0, 15.0, 10.0, 2.0), &ink);
            moving = self.ui.paint(dc, self.size, &model, self.now)?;
            dc.SetDpi(96.0, 96.0);
        }
        self.gfx.present()?;
        Ok(moving)
    }
}

fn themes() -> Vec<ThemeEntry> {
    let mut themes: Vec<ThemeEntry> = [theme::dark(), theme::light()]
        .map(|theme| ThemeEntry {
            theme,
            imported: false,
        })
        .into();
    // Made up for this sample.
    for (name, background, foreground, colors) in [
        (
            "Rose Dusk",
            0x2a2130,
            0xe8dfe6,
            [0xe58fa4, 0xa3c59a, 0xe2c48d, 0x9db4ea, 0xcfa3e0, 0x8fc9cc],
        ),
        (
            "Pine Paper",
            0xf4f1e6,
            0x37473f,
            [0xa84a3c, 0x3f7a4d, 0x8a6a1f, 0x35688f, 0x7d5490, 0x2b7a78],
        ),
        (
            "Concrete Afternoon With a Long Name",
            0x7f7f7f,
            0x868686,
            [0x8a7070, 0x708a70, 0x8a8a70, 0x70708a, 0x8a708a, 0x708a8a],
        ),
        (
            "Midnight Tram",
            0x0b0d10,
            0xc9d1d9,
            [0xff7b72, 0x7ee787, 0xffa657, 0x79c0ff, 0xd2a8ff, 0x76e3ea],
        ),
        (
            "Lantern",
            0x1f1a14,
            0xe9dcc3,
            [0xe07856, 0xa9b665, 0xe0a84e, 0x7ba6b5, 0xc78fa5, 0x88b39a],
        ),
        (
            "Quiet Harbor",
            0x1b2b34,
            0xd5dde2,
            [0xec7a80, 0x99c794, 0xfac863, 0x6699cc, 0xc594c5, 0x5fb3b3],
        ),
        (
            "Morning Milk",
            0xfffdf8,
            0x4a4a4a,
            [0xc4534f, 0x4f8a4a, 0xa47a1a, 0x3f73b5, 0x955aa5, 0x2e8787],
        ),
    ] {
        let mut theme = theme::dark();
        theme.name = name.into();
        theme.background = Rgb::hex(background);
        theme.foreground = Rgb::hex(foreground);
        theme.cursor = Rgb::hex(foreground);
        theme.cursor_text = Rgb::hex(background);
        for (slot, color) in colors.into_iter().enumerate() {
            theme.palette[slot + 1] = Rgb::hex(color);
            theme.palette[slot + 9] = Rgb::hex(color);
        }
        themes.push(ThemeEntry {
            theme,
            imported: true,
        });
    }
    themes
}

/// `{n}` in a line switches to palette color n, `{}` back to the text color.
const SCREEN: &str = "\
{2}~/Documents/moa{} {4}feat/terminal{}
❯ cargo test
{2}   Compiling{} moa v0.1.0 (C:\\Users\\dev\\Documents\\moa)
{2}    Finished{} `test` profile in 8.42s
{2}     Running{} unittests src\\lib.rs

running 42 tests
test keys::tests::typing_cannot_be_bound ... {2}ok{}
test theme::tests::built_in_themes_are_readable ... {2}ok{}
test render::tests::한글_자모가_한_칸에_모인다 ... {2}ok{}
test settings::tests::unknown_lines_survive ... {2}ok{}

test result: {2}ok{}. 42 passed; 0 failed; finished in 1.31s

{2}~/Documents/moa{} {4}feat/terminal{}
❯ git log --oneline -4
{3}4a2abba{} feat(settings): 설정 파일 읽기와 저장 추가
{3}1853c8f{} feat(theme): 기본 테마와 테마 파일 가져오기 추가
{3}f4f47eb{} feat(keys): 단축키 표와 조합 해석 추가
{3}f2e1da4{} build: 배포 묶음 스크립트와 라이선스 고지 추가

{2}~/Documents/moa{} {4}feat/terminal{}
❯ {5}rg{} --stats \"palette\" src | {5}head{} -3
{6}src/theme/mod.rs{}:{2}24{}:        palette: [
{6}src/theme/parse.rs{}:{2}88{}:    palette: [Option<Rgb>; 16],

{2}~/Documents/moa{} {4}feat/terminal{}
❯ ";

fn screen(theme: &Theme, cols: u16, rows: u16) -> Frame {
    let mut lines = Vec::new();
    let mut cursor = Cursor {
        visible: true,
        in_view: true,
        ..Default::default()
    };
    for (row, text) in SCREEN.lines().take(rows.into()).enumerate() {
        let mut cells: Vec<Cell> = Vec::new();
        let mut color = theme.foreground;
        let mut characters = text.chars();
        while let Some(character) = characters.next() {
            if character == '{' {
                let slot: String = characters.by_ref().take_while(|c| *c != '}').collect();
                color = slot
                    .parse()
                    .map_or(theme.foreground, |slot: usize| theme.palette[slot]);
                continue;
            }
            let wide = ('가'..='힣').contains(&character);
            let cell = |text, width| Cell {
                text,
                width,
                fg: color,
                ..Default::default()
            };
            if wide {
                cells.push(cell(CellText::Char(character), CellWidth::Wide));
                cells.push(cell(CellText::Empty, CellWidth::Spacer));
            } else {
                cells.push(cell(CellText::Char(character), CellWidth::Narrow));
            }
        }
        (cursor.col, cursor.row) = ((cells.len() as u16).min(cols - 1), row as u16);
        cells.resize(cols.into(), Cell::default());
        lines.push(Line {
            dirty: true,
            cells,
            selection: None,
        });
    }
    lines.resize_with(rows.into(), || Line {
        dirty: true,
        cells: vec![Cell::default(); cols.into()],
        selection: None,
    });
    Frame {
        cols,
        rows,
        background: theme.background,
        foreground: theme.foreground,
        lines,
        cursor,
        images: Vec::new(),
    }
}

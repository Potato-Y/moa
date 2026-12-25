//! Renders a frame that shows everything the renderer can draw.
//!
//! `cargo run --example render_sample -- out.png` writes `out-96.png` and `out-168.png`.
//! `cargo run --release --example render_sample -- --measure` prints drawing times.

use moa::model::{
    Cell, CellText, CellWidth, Cursor, CursorShape, Frame, ImageKey, ImageLayer, ImagePixels, Line,
    PixelRect, Placement, Preedit, Rgb, Theme, Underline,
};
use moa::render::{FontSettings, Gfx, GridPainter, PaintOptions, monospace_families};
use std::path::Path;
use std::time::Instant;
use windows::Win32::Foundation::GENERIC_WRITE;
use windows::Win32::Graphics::Imaging::{
    CLSID_WICImagingFactory, GUID_ContainerFormatPng, GUID_WICPixelFormat32bppBGRA,
    GUID_WICPixelFormat32bppRGBA, IWICImagingFactory, WICBitmapEncoderNoCache,
    WICConvertBitmapSource,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{HSTRING, Result};

const COLS: u16 = 96;

fn main() -> Result<()> {
    let argument = std::env::args()
        .nth(1)
        .expect("usage: render_sample <out.png>");
    if argument == "--measure" {
        return measure();
    }
    let out = Path::new(&argument).with_extension("");
    for dpi in [96, 168] {
        let path = format!("{}-{dpi}.png", out.display());
        write_png(&path, &sample(dpi as f32)?)?;
        println!("{path}");
    }
    println!("monospace families: {}", monospace_families().join(", "));
    Ok(())
}

fn theme() -> Theme {
    Theme {
        name: "sample".into(),
        palette: [Rgb::default(); 16],
        background: Rgb::hex(0x1B2433),
        foreground: Rgb::hex(0xDEDDD7),
        cursor: Rgb::hex(0xE8B86B),
        cursor_text: Rgb::hex(0x1B2433),
        selection_background: Rgb::hex(0x46618A),
        selection_foreground: Rgb::hex(0xFFFFFF),
    }
}

const RED: Rgb = Rgb::hex(0xE27A7A);
const GREEN: Rgb = Rgb::hex(0x8FC48A);
const BLUE: Rgb = Rgb::hex(0x82AEE0);
const YELLOW: Rgb = Rgb::hex(0xE3C27A);
const SLATE: Rgb = Rgb::hex(0x34445C);

/// Collects lines of this many cells, choosing cell widths the way a terminal would.
struct Sheet(Vec<Line>, u16);

impl Sheet {
    fn line(&mut self, parts: &[(&str, Cell)]) {
        let mut cells = Vec::new();
        for (text, style) in parts {
            for cluster in text.split('\u{1F}').flat_map(clusters) {
                let first = cluster.chars().next().unwrap();
                let wide = matches!(first, '\u{1100}'..='\u{115F}' | '\u{3040}'..='\u{D7A3}' | '\u{1F000}'..)
                    || cluster.contains('\u{FE0F}');
                let text = if first == ' ' {
                    CellText::Empty
                } else if cluster.chars().count() == 1 {
                    CellText::Char(first)
                } else {
                    CellText::Cluster(cluster.into())
                };
                let width = if wide {
                    CellWidth::Wide
                } else {
                    CellWidth::Narrow
                };
                cells.push(Cell {
                    text,
                    width,
                    ..style.clone()
                });
                if wide {
                    cells.push(Cell {
                        width: CellWidth::Spacer,
                        ..style.clone()
                    });
                }
            }
        }
        assert!(
            cells.len() <= self.1.into(),
            "line {} is too long",
            self.0.len()
        );
        cells.resize(self.1.into(), Cell::default());
        self.0.push(Line {
            dirty: true,
            cells,
            selection: None,
        });
    }
}

/// Splits before every character that starts a cluster of its own.
fn clusters(text: &str) -> Vec<&str> {
    let mut starts: Vec<usize> = Vec::new();
    let mut joined = false;
    for (index, c) in text.char_indices() {
        let extends = matches!(c, '\u{300}'..='\u{36F}' | '\u{1160}'..='\u{11FF}' | '\u{200D}' | '\u{FE0F}' | '\u{20E3}' | '\u{1F3FB}'..='\u{1F3FF}');
        if !extends && !joined {
            starts.push(index);
        }
        joined = c == '\u{200D}';
    }
    let ends = starts.iter().skip(1).copied().chain([text.len()]);
    starts
        .iter()
        .zip(ends)
        .map(|(&start, end)| &text[start..end])
        .collect()
}

fn fg(color: Rgb) -> Cell {
    Cell {
        fg: color,
        ..Default::default()
    }
}

fn on(color: Rgb, background: Rgb) -> Cell {
    Cell {
        bg: Some(background),
        ..fg(color)
    }
}

fn sample(dpi: f32) -> Result<ImagePixels> {
    let theme = theme();
    let text = fg(theme.foreground);
    let mut sheet = Sheet(Vec::new(), COLS);
    let underlined = |underline, color| Cell {
        underline,
        underline_color: color,
        ..text.clone()
    };

    sheet.line(&[(
        "한글과 English를 섞어 쓴 줄, 받침 있는 글자: 값 닭 삶 뷁 (12,345원) 漢字 かな カナ",
        text.clone(),
    )]);
    sheet.line(&[
        ("regular 보통 ", text.clone()),
        (
            "bold 굵게 ",
            Cell {
                bold: true,
                ..text.clone()
            },
        ),
        (
            "italic 기울임 ",
            Cell {
                italic: true,
                ..text.clone()
            },
        ),
        (
            "both 둘 다 ",
            Cell {
                bold: true,
                italic: true,
                ..text.clone()
            },
        ),
        (
            "strike 취소선 ",
            Cell {
                strikethrough: true,
                ..text.clone()
            },
        ),
        (
            "overline 윗줄",
            Cell {
                overline: true,
                ..text.clone()
            },
        ),
    ]);
    sheet.line(&[
        ("single 한 줄", underlined(Underline::Single, None)),
        ("  ", text.clone()),
        ("double 두 줄", underlined(Underline::Double, Some(BLUE))),
        ("  ", text.clone()),
        ("curly 물결 gjpqy", underlined(Underline::Curly, Some(RED))),
        ("  ", text.clone()),
        ("dotted 점선", underlined(Underline::Dotted, Some(GREEN))),
        ("  ", text.clone()),
        ("dashed 파선", underlined(Underline::Dashed, Some(YELLOW))),
    ]);
    sheet.line(&[("0Oo 1lI| {}[]() <=> != -> => :: && ~~ @#$%^&* \"quoted\" 'single' `code` café e\u{301} a\u{308}\u{304}", text.clone())]);
    sheet.line(&[]);

    for (left, right) in [
        (
            "┌──────┬──────┐ ┏━━━━━━┳━━━━━━┓ ╔══════╦══════╗ ╭──────┬──────╮ ",
            "┍┑┎┒┕┙┖┚ ┝┥┞┦┟┧┠┨ ╒╕╓╖ ",
        ),
        (
            "│ 하나 │ 둘   │ ┃ 셋   ┃ 넷   ┃ ║ 다섯 ║ 여섯 ║ │ ╭──╮ │ ┌──┐ │ ",
            "┡┩┢┪┭┮┯┰ ┱┲┵┶┷┸┹┺ ╘╛╙╜ ",
        ),
        (
            "├──────┼──────┤ ┣━━━━━━╋━━━━━━┫ ╠══════╬══════╣ ├─┤  ├─┼─┤  ├─┤ ",
            "┽┾┿╀╁╂╃╄ ╅╆╇╈╉╊┼╋ ╞╡╟╢ ",
        ),
        (
            "│ a    │ b    │ ┃ c    ┃ d    ┃ ║ e    ║ f    ║ │ ╰──╯ │ └──┘ │ ",
            "┄┄┄┅┅┅┈┈ ┈┉┉┉╌╌╍╍ ╤╥╧╨ ",
        ),
        (
            "└──────┴──────┘ ┗━━━━━━┻━━━━━━┛ ╚══════╩══════╝ ╰──────┴──────╯ ",
            "┆┇┊┋╎╏╱╲ ╳╴╵╶╷╸╹╺ ╪╫╬ ╼╽╾╿",
        ),
    ] {
        sheet.line(&[(left, fg(BLUE)), (right, fg(YELLOW))]);
    }
    sheet.line(&[]);
    sheet.line(&[
        ("▁▂▃▄▅▆▇█ ▉▊▋▌▍▎▏ ▀▐▔▕ ", fg(GREEN)),
        ("░░░▒▒▒▓▓▓███ ", fg(BLUE)),
        ("▖▗▘▙▚▛▜▝▞▟ ", fg(YELLOW)),
        ("⠁⠃⠇⡇⣇⣧⣷⣿ ⢀⣠⣴⣾⣿⣷⣦⣄⡀ ", fg(RED)),
    ]);
    sheet.line(&[
        (" main ", on(theme.background, BLUE)),
        ("\u{E0B0}", on(BLUE, SLATE)),
        (" 한글 경로 ", on(theme.foreground, SLATE)),
        ("\u{E0B1}", on(BLUE, SLATE)),
        (" src ", on(theme.foreground, SLATE)),
        ("\u{E0B0}  ", fg(SLATE)),
        ("\u{E0B6}", fg(GREEN)),
        (" ok ", on(theme.background, GREEN)),
        ("\u{E0B4}  ", fg(GREEN)),
        ("\u{E0B2}", fg(YELLOW)),
        (" 12:34 ", on(theme.background, YELLOW)),
        ("\u{E0B3}", on(theme.background, YELLOW)),
        (" 끝 ", on(theme.background, YELLOW)),
        ("  \u{E0B5} \u{E0B7}", fg(RED)),
    ]);
    sheet.line(&[("😀🎉🚀👍🏽 👨‍👩‍👧‍👦 🏳️‍🌈 ❤️ ☺️ 1️⃣ 😀 각\u{1F}ᄒ\u{1161}\u{11AB} ← ↑ → ↓ ⇒ ∀ ∑ √ ≠ ≤ ● ○ ◆ ★ ✓ ✗ … · • αβγ Жя שלום", text.clone())]);
    sheet.line(&[(
        "선택: before 선택한 selected 글자 ┌─┐ 😀 after",
        text.clone(),
    )]);
    sheet.0.last_mut().unwrap().selection = Some((13, 41));
    sheet.line(&[]);
    // Cursors are painted one at a time below, each on a row of its own.
    let first_cursor = sheet.0.len() as u16;
    for name in [
        "block",
        "wide",
        "hollow",
        "bar",
        "underline",
        "unfocused",
        "composition",
        "right edge",
    ] {
        sheet.line(&[
            (&format!("{name:<20}"), text.clone()),
            ("Abc 한글", text.clone()),
        ]);
    }
    sheet.line(&[]);
    let images_row = sheet.0.len() as i32;
    for _ in 0..4 {
        sheet.line(&[
            ("under background ", text.clone()),
            ("opaque", on(theme.foreground, SLATE)),
            (
                "    under text 글자    over text 글자   clipped",
                text.clone(),
            ),
        ]);
    }

    let image = |generation, layer, col, width| Placement {
        image: ImageKey { id: 1, generation },
        layer,
        col,
        row: images_row,
        offset_x: 3,
        offset_y: 5,
        width,
        height: width / 2,
        source: PixelRect {
            x: 0,
            y: 0,
            width: 64,
            height: 32,
        },
    };
    let scale = dpi / 96.0;
    let size = (110.0 * scale) as u32;
    let mut frame = Frame {
        cols: COLS,
        rows: sheet.0.len() as u16,
        background: theme.background,
        foreground: theme.foreground,
        lines: sheet.0,
        cursor: Cursor::default(),
        images: vec![
            image(0, ImageLayer::BelowBackground, 14, size),
            image(1, ImageLayer::BelowText, 27, size),
            image(2, ImageLayer::AboveText, 44, size),
            image(2, ImageLayer::AboveText, 90, size),
        ],
    };

    let font = FontSettings {
        family: String::new(),
        size_pt: 12.0,
        line_height: 1.0,
    };
    let probe = GridPainter::new(&Gfx::offscreen(1, 1)?, &font, dpi)?.metrics();
    let padding = (10.0 * scale).round();
    let gfx = Gfx::offscreen(
        u32::from(frame.cols) * probe.width + 2 * padding as u32,
        u32::from(frame.rows) * probe.height + 2 * padding as u32,
    )?;
    let mut painter = GridPainter::new(&gfx, &font, dpi)?;
    println!("{dpi} dpi: {probe:?}");

    let short = Preedit {
        text: "안녕하".into(),
        caret: 3,
    };
    let long = Preedit {
        text: "조합 중인 글".into(),
        caret: 5,
    };
    let shapes = [
        (20, false, CursorShape::Block, true, None),
        (24, true, CursorShape::Block, true, None),
        (20, false, CursorShape::HollowBlock, true, None),
        (20, false, CursorShape::Bar, true, None),
        (20, false, CursorShape::Underline, true, None),
        (24, true, CursorShape::Block, false, None),
        (24, false, CursorShape::Block, true, Some(&short)),
        (COLS - 1, false, CursorShape::Block, true, Some(&long)),
    ];
    // Every cursor needs a pass of its own, so each pass keeps only its row.
    let mut result: Option<ImagePixels> = None;
    for (index, (col, wide, shape, focused, preedit)) in shapes.into_iter().enumerate() {
        let row = first_cursor + index as u16;
        frame.cursor = Cursor {
            col,
            row,
            wide,
            visible: true,
            in_view: true,
            shape,
            ..Default::default()
        };
        let options = PaintOptions {
            theme: &theme,
            focused,
            cursor_on: true,
            cursor_shape_override: None,
            preedit,
            background_opacity: 1.0,
        };
        let dc = gfx.begin();
        painter.paint(dc, (padding, padding), &frame, &options, &mut |key| {
            Some(picture(key))
        })?;
        gfx.present()?;
        let pixels = gfx.pixels()?;
        match &mut result {
            None => result = Some(pixels),
            Some(result) => {
                let stride = (pixels.width * 4) as usize;
                let top = (padding as usize + usize::from(row) * probe.height as usize) * stride;
                let area = top..top + probe.height as usize * stride;
                result.rgba[area.clone()].copy_from_slice(&pixels.rgba[area]);
            }
        }
    }
    Ok(result.unwrap())
}

/// A gradient with a frame and a diagonal, so scaling and orientation are visible.
fn picture(key: ImageKey) -> ImagePixels {
    let (width, height) = (64, 32);
    let mut rgba = Vec::new();
    for y in 0..height {
        for x in 0..width {
            let edge = x == 0 || y == 0 || x == width - 1 || y == height - 1 || x == y * 2;
            let tint = [[200, 90, 90], [70, 150, 90], [80, 110, 210]][key.generation as usize % 3];
            let [r, g, b] = tint.map(|channel: u32| (channel * (x + 32) / 96) as u8);
            rgba.extend(if edge {
                [255, 255, 255, 255]
            } else {
                [r, g, b, 220]
            });
        }
    }
    ImagePixels {
        width,
        height,
        rgba,
    }
}

fn write_png(path: &str, image: &ImagePixels) -> Result<()> {
    unsafe {
        // Fails harmlessly when the thread is already set up.
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let wic: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bitmap = wic.CreateBitmapFromMemory(
            image.width,
            image.height,
            &GUID_WICPixelFormat32bppRGBA,
            image.width * 4,
            &image.rgba,
        )?;
        let converted = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &bitmap)?;
        let stream = wic.CreateStream()?;
        stream.InitializeFromFilename(&HSTRING::from(path), GENERIC_WRITE.0)?;
        let encoder = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        encoder.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        encoder.CreateNewFrame(&mut frame, std::ptr::null_mut())?;
        let frame = frame.unwrap();
        frame.Initialize(None)?;
        frame.WriteSource(&converted, std::ptr::null())?;
        frame.Commit()?;
        encoder.Commit()
    }
}

/// Times a full screen of mixed text. Drawing is offscreen, so nothing waits for the display.
fn measure() -> Result<()> {
    const RUNS: usize = 300;
    let start = Instant::now();
    let families = monospace_families().len();
    println!(
        "{families} monospace families found in {:.1?}",
        start.elapsed()
    );
    let theme = theme();
    let words = [
        "fn",
        "render",
        "한글",
        "출력을",
        "│",
        "0x7f3a",
        "──────",
        "error:",
        "그리고",
        "src/main.rs",
    ];
    let colors = [theme.foreground, RED, GREEN, BLUE, YELLOW];
    let mut sheet = Sheet(Vec::new(), 200);
    for row in 0..50 {
        let mut parts = Vec::new();
        let mut column = 0;
        for index in row.. {
            // The number makes most words new, as real output does.
            let word = format!("{}{} ", words[index % words.len()], index * 37 % 1000);
            column += word
                .chars()
                .map(|c| if c >= '가' { 2 } else { 1 })
                .sum::<usize>();
            if column > 200 {
                break;
            }
            parts.push((word, fg(colors[index % colors.len()])));
        }
        let parts: Vec<_> = parts
            .iter()
            .map(|(word, style)| (word.as_str(), style.clone()))
            .collect();
        sheet.line(&parts);
    }
    let mut frame = Frame {
        cols: 200,
        rows: 50,
        background: theme.background,
        foreground: theme.foreground,
        lines: sheet.0,
        cursor: Cursor {
            col: 4,
            row: 4,
            visible: true,
            in_view: true,
            ..Default::default()
        },
        images: Vec::new(),
    };
    let options = PaintOptions {
        theme: &theme,
        focused: true,
        cursor_on: true,
        cursor_shape_override: None,
        preedit: None,
        background_opacity: 1.0,
    };
    let font = FontSettings {
        family: String::new(),
        size_pt: 12.0,
        line_height: 1.0,
    };
    for dpi in [96.0, 168.0] {
        let cell = GridPainter::new(&Gfx::offscreen(1, 1)?, &font, dpi)?.metrics();
        let gfx = Gfx::offscreen(200 * cell.width, 50 * cell.height)?;
        // Reading one pixel back waits for the graphics card without the cost of a large copy. The
        // rows are drawn in full either way, only the last step is cut to one pixel.
        let tiny = Gfx::offscreen(1, 1)?;
        let paint =
            |painter: &mut GridPainter, gfx: &Gfx, frame: &Frame, finish: bool| -> Result<f64> {
                let start = Instant::now();
                painter.paint(gfx.begin(), (0.0, 0.0), frame, &options, &mut |_| None)?;
                gfx.present()?;
                if finish {
                    gfx.pixels()?;
                }
                Ok(start.elapsed().as_secs_f64() * 1000.0)
            };
        let mut cold = Vec::new();
        for _ in 0..20 {
            let mut painter = GridPainter::new(&gfx, &font, dpi)?;
            cold.push(paint(&mut painter, &gfx, &frame, false)?);
        }
        report(dpi, "first paint, nothing shaped yet", cold);
        for (gfx, finish, name) in [
            (&gfx, false, "processor time"),
            (&tiny, true, "until the graphics card is done"),
        ] {
            let mut painter = GridPainter::new(gfx, &font, dpi)?;
            for (rows, dirty) in [("all rows", 50), ("one row", 1), ("no row", 0)] {
                paint(&mut painter, gfx, &frame, finish)?;
                for (row, line) in frame.lines.iter_mut().enumerate() {
                    line.dirty = row < dirty;
                }
                let times = (0..RUNS)
                    .map(|_| paint(&mut painter, gfx, &frame, finish))
                    .collect::<Result<_>>()?;
                report(dpi, &format!("{rows} dirty, {name}"), times);
            }
        }
    }
    Ok(())
}

fn report(dpi: f32, name: &str, mut times: Vec<f64>) {
    times.sort_by(f64::total_cmp);
    let at = |share: usize| times[(times.len() - 1) * share / 100];
    println!(
        "{dpi} dpi, {name}: median {:.3} ms, 5% {:.3}, 95% {:.3}, {} runs",
        at(50),
        at(5),
        at(95),
        times.len(),
    );
}

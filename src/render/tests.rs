//! Checks the pixels of frames drawn offscreen.

use super::{FontSettings, Gfx, GridPainter, PaintOptions, monospace_families};
use crate::model::{
    Cell, CellText, CellWidth, Cursor, CursorShape, Frame, ImageKey, ImageLayer, ImagePixels, Line,
    PixelRect, Placement, Preedit, Rgb, Theme, Underline,
};

const BACKGROUND: Rgb = Rgb::hex(0x102030);
const FOREGROUND: Rgb = Rgb::hex(0xF0E0D0);
const CURSOR: Rgb = Rgb::hex(0xFF8000);
const CURSOR_TEXT: Rgb = Rgb::hex(0x0000FF);
const SELECTION: Rgb = Rgb::hex(0x4060A0);

fn theme() -> Theme {
    Theme {
        name: String::new(),
        palette: [Rgb::default(); 16],
        background: BACKGROUND,
        foreground: FOREGROUND,
        cursor: CURSOR,
        cursor_text: CURSOR_TEXT,
        selection_background: SELECTION,
        selection_foreground: FOREGROUND,
    }
}

fn line(text: &str) -> Line {
    let mut cells = Vec::new();
    for c in text.chars() {
        let wide = matches!(c, '가'..='힣' | '\u{1F300}'..);
        let cell = Cell {
            text: CellText::Char(c),
            fg: FOREGROUND,
            ..Default::default()
        };
        if wide {
            cells.push(Cell {
                width: CellWidth::Wide,
                ..cell
            });
            cells.push(Cell {
                width: CellWidth::Spacer,
                ..Default::default()
            });
        } else {
            cells.push(cell);
        }
    }
    Line {
        dirty: true,
        cells,
        selection: None,
    }
}

fn frame(rows: &[&str]) -> Frame {
    let lines: Vec<Line> = rows.iter().map(|row| line(row)).collect();
    Frame {
        cols: lines.iter().map(|line| line.cells.len()).max().unwrap() as u16,
        rows: lines.len() as u16,
        background: BACKGROUND,
        foreground: FOREGROUND,
        lines,
        ..Default::default()
    }
}

fn font(size_pt: f32) -> FontSettings {
    FontSettings {
        family: String::new(),
        size_pt,
        line_height: 1.0,
    }
}

/// A painter and the surface it draws on, as large as the frames it is given.
struct Screen {
    gfx: Gfx,
    painter: GridPainter,
}

#[derive(Default)]
struct Extras<'a> {
    preedit: Option<&'a Preedit>,
    image: Option<&'a ImagePixels>,
    unfocused: bool,
    opacity: Option<f32>,
}

impl Screen {
    fn new(frame: &Frame, font: &FontSettings, dpi: f32) -> Self {
        let mut gfx = Gfx::offscreen(1, 1).unwrap();
        let painter = GridPainter::new(&gfx, font, dpi).unwrap();
        let cell = painter.metrics();
        gfx.resize(
            u32::from(frame.cols) * cell.width,
            u32::from(frame.rows) * cell.height,
        )
        .unwrap();
        Self { gfx, painter }
    }

    fn cell(&self) -> (u32, u32) {
        let metrics = self.painter.metrics();
        (metrics.width, metrics.height)
    }

    fn paint(&mut self, frame: &Frame, extras: Extras) -> Pixels {
        let options = PaintOptions {
            theme: &theme(),
            focused: !extras.unfocused,
            cursor_on: true,
            cursor_shape_override: None,
            preedit: extras.preedit,
            background_opacity: extras.opacity.unwrap_or(1.0),
        };
        self.painter
            .paint(self.gfx.begin(), (0.0, 0.0), frame, &options, &mut |_| {
                extras.image.cloned()
            })
            .unwrap();
        self.gfx.present().unwrap();
        Pixels(self.gfx.pixels().unwrap())
    }
}

fn draw(frame: &Frame, font: &FontSettings, dpi: f32) -> (Pixels, (u32, u32)) {
    let mut screen = Screen::new(frame, font, dpi);
    (screen.paint(frame, Extras::default()), screen.cell())
}

#[derive(PartialEq)]
struct Pixels(ImagePixels);

impl Pixels {
    fn rgba(&self, x: u32, y: u32) -> [u8; 4] {
        let start = ((y * self.0.width + x) * 4) as usize;
        self.0.rgba[start..start + 4].try_into().unwrap()
    }

    fn rgb(&self, x: u32, y: u32) -> Rgb {
        let [r, g, b, _] = self.rgba(x, y);
        Rgb::new(r, g, b)
    }

    fn column(&self, x: u32, rows: std::ops::Range<u32>) -> Vec<Rgb> {
        rows.map(|y| self.rgb(x, y)).collect()
    }

    fn row(&self, y: u32, columns: std::ops::Range<u32>) -> Vec<Rgb> {
        columns.map(|x| self.rgb(x, y)).collect()
    }

    /// Positions of the pixels that differ from the background.
    fn inked(&self) -> impl Iterator<Item = (u32, u32)> {
        (0..self.0.height)
            .flat_map(|y| (0..self.0.width).map(move |x| (x, y)))
            .filter(|&(x, y)| self.rgb(x, y) != BACKGROUND)
    }
}

#[test]
fn lines_of_neighboring_cells_join() {
    let figures = [
        ["┌─┬─┐", "│ │ │", "├─┼─┤", "│ │ │", "└─┴─┘"],
        ["┏━┳━┓", "┃ ┃ ┃", "┣━╋━┫", "┃ ┃ ┃", "┗━┻━┛"],
        ["╔═╦═╗", "║ ║ ║", "╠═╬═╣", "║ ║ ║", "╚═╩═╝"],
        ["╭─┬─╮", "│ │ │", "├─┼─┤", "│ │ │", "╰─┴─╯"],
        ["╒═╤═╕", "│ │ │", "╞═╪═╡", "│ │ │", "╘═╧═╛"],
        ["╓─╥─╖", "║ ║ ║", "╟─╫─╢", "║ ║ ║", "╙─╨─╜"],
        ["┍━┯━┑", "│ │ │", "┝━┿━┥", "│ │ │", "┕━┷━┙"],
        ["┎─┰─┒", "┃ ┃ ┃", "┠─╂─┨", "┃ ┃ ┃", "┖─┸─┚"],
    ];
    for size in [8.0, 10.5, 12.0, 15.0, 23.0] {
        for dpi in [96.0, 144.0, 168.0] {
            for figure in &figures {
                let (pixels, (width, height)) = draw(&frame(figure), &font(size), dpi);
                let context = format!("{} at {size} pt, {dpi} dpi", figure[0]);
                for cell_row in 0..5 {
                    for cell_col in 0..5 {
                        let (left, top) = (cell_col * width, cell_row * height);
                        // Lines run along the even rows and columns of the figure.
                        if cell_col < 4 {
                            let edge = left + width;
                            let last = pixels.column(edge - 1, top..top + height);
                            assert_eq!(last, pixels.column(edge, top..top + height), "{context}");
                            let inked = last.contains(&FOREGROUND);
                            assert_eq!(inked, cell_row % 2 == 0, "{context}");
                        }
                        if cell_row < 4 {
                            let edge = top + height;
                            let last = pixels.row(edge - 1, left..left + width);
                            assert_eq!(last, pixels.row(edge, left..left + width), "{context}");
                            let inked = last.contains(&FOREGROUND);
                            assert_eq!(inked, cell_col % 2 == 0, "{context}");
                        }
                    }
                }
                assert!(is_connected(&pixels), "{context}");
            }
        }
    }
}

/// Whether the figure is in one piece. One made of double lines has five, the outline and one around
/// each of the four rooms.
fn is_connected(pixels: &Pixels) -> bool {
    let (width, height) = (pixels.0.width as usize, pixels.0.height as usize);
    let inked: Vec<bool> = (0..width * height)
        .map(|index| pixels.rgb((index % width) as u32, (index / width) as u32) != BACKGROUND)
        .collect();
    let mut seen = vec![false; inked.len()];
    let mut parts = 0;
    for start in 0..inked.len() {
        if !inked[start] || seen[start] {
            continue;
        }
        parts += 1;
        let mut open = vec![start];
        seen[start] = true;
        while let Some(index) = open.pop() {
            let (x, y) = (index % width, index / width);
            for ny in y.saturating_sub(1)..(y + 2).min(height) {
                for nx in x.saturating_sub(1)..(x + 2).min(width) {
                    let next = ny * width + nx;
                    if inked[next] && !seen[next] {
                        seen[next] = true;
                        open.push(next);
                    }
                }
            }
        }
    }
    parts == 1 || parts == 5
}

#[test]
fn full_blocks_leave_no_background() {
    for size in [9.0, 12.0, 17.0] {
        let (pixels, _) = draw(&frame(&["██", "██", "▀▄", "▄▀"]), &font(size), 120.0);
        let inked = pixels.inked().count() as u32;
        // Two solid rows, and two rows of halves that add up to one.
        assert_eq!(inked, pixels.0.width * pixels.0.height * 3 / 4, "{size} pt");
        assert!(pixels.inked().all(|(x, y)| pixels.rgb(x, y) == FOREGROUND));
    }
}

#[test]
fn wide_characters_stay_in_their_cells() {
    for text in [" 뷁 ", " 가 ", " 힣 ", " 😀 "] {
        for size in [8.0, 12.0, 19.0] {
            let (pixels, (width, _)) = draw(&frame(&[text]), &font(size), 96.0);
            let columns: Vec<u32> = pixels.inked().map(|(x, _)| x).collect();
            assert!(!columns.is_empty(), "{text}");
            assert!(
                columns.iter().all(|x| (width..3 * width).contains(x)),
                "{text} at {size} pt"
            );
        }
    }
}

#[test]
fn hangul_in_separate_letters_looks_composed() {
    let cluster = |text: &str| {
        let mut frame = frame(&["한"]);
        frame.lines[0].cells[0].text = CellText::Cluster(text.into());
        draw(&frame, &font(12.0), 96.0).0
    };
    let composed = draw(&frame(&["한"]), &font(12.0), 96.0).0;
    assert!(cluster("\u{1112}\u{1161}\u{11AB}") == composed);
    assert!(cluster("\u{1112}\u{1161}\u{11AF}") != composed);
}

#[test]
fn text_stays_on_the_grid_in_a_proportional_font() {
    let font = FontSettings {
        family: "Segoe UI".into(),
        ..font(12.0)
    };
    let (together, (width, height)) = draw(&frame(&["ilrilr"]), &font, 96.0);
    let (alone, _) = draw(&frame(&["     r"]), &font, 96.0);
    let last = |pixels: &Pixels| {
        (5 * width..6 * width)
            .map(|x| pixels.column(x, 0..height))
            .collect::<Vec<_>>()
    };
    assert!(alone.inked().next().is_some());
    assert!(last(&together) == last(&alone));
}

#[test]
fn redrawing_one_row_matches_redrawing_all() {
    for line_height in [0.8, 1.0] {
        let font = FontSettings {
            line_height,
            ..font(13.0)
        };
        let tall = "gÅ뷁한|{}😀█│";
        let mut changing = frame(&[tall, tall, tall]);
        let mut screen = Screen::new(&changing, &font, 120.0);
        let before = screen.paint(&changing, Extras::default());

        changing.lines[1] = line("jyÊ글자(q)😀▄┼");
        changing.lines[1].cells[2].underline = Underline::Curly;
        changing.lines[1].selection = Some((3, 5));
        changing.lines[0].dirty = false;
        changing.lines[2].dirty = false;
        let partly = screen.paint(&changing, Extras::default());
        screen.painter.invalidate();
        let fully = screen.paint(&changing, Extras::default());

        assert!(before != partly);
        assert!(partly == fully, "line height {line_height}");
    }
}

#[test]
fn only_dirty_rows_are_drawn() {
    let mut changing = frame(&["aaa", "bbb"]);
    let mut screen = Screen::new(&changing, &font(12.0), 96.0);
    let before = screen.paint(&changing, Extras::default());
    changing.lines = vec![line("ccc"), line("ddd")];
    changing
        .lines
        .iter_mut()
        .for_each(|line| line.dirty = false);
    assert!(screen.paint(&changing, Extras::default()) == before);
    changing.lines[1].dirty = true;
    assert!(screen.paint(&changing, Extras::default()) != before);
}

#[test]
fn selection_covers_whole_wide_characters() {
    let mut selected = frame(&["a한글b"]);
    // From the second half of one character to the first half of the next.
    selected.lines[0].selection = Some((2, 3));
    let (pixels, (width, height)) = draw(&selected, &font(12.0), 96.0);
    let bottom = pixels.row(height - 1, 0..6 * width);
    let expected = |x: u32| {
        if (width..5 * width).contains(&x) {
            SELECTION
        } else {
            BACKGROUND
        }
    };
    assert!((0..6 * width).all(|x| bottom[x as usize] == expected(x)));
}

fn image_frame(layer: ImageLayer) -> Frame {
    let mut frame = frame(&["      ", "      ", "      "]);
    frame.images.push(Placement {
        image: ImageKey {
            id: 1,
            generation: 1,
        },
        layer,
        col: 1,
        row: 1,
        offset_x: 3,
        offset_y: 2,
        width: 8,
        height: 4,
        source: PixelRect {
            x: 0,
            y: 0,
            width: 8,
            height: 4,
        },
    });
    frame
}

/// Every pixel has a color of its own.
fn picture() -> ImagePixels {
    ImagePixels {
        width: 8,
        height: 4,
        rgba: (0..32)
            .flat_map(|index| [index * 8, 255 - index * 8, 40, 255])
            .collect(),
    }
}

#[test]
fn image_pixels_land_where_the_placement_says() {
    let picture = picture();
    let expected = |x: u32, y: u32| {
        let start = ((y * 8 + x) * 4) as usize;
        Rgb::new(
            picture.rgba[start],
            picture.rgba[start + 1],
            picture.rgba[start + 2],
        )
    };
    for layer in [
        ImageLayer::BelowBackground,
        ImageLayer::BelowText,
        ImageLayer::AboveText,
    ] {
        let frame = image_frame(layer);
        let mut screen = Screen::new(&frame, &font(12.0), 96.0);
        let (width, height) = screen.cell();
        let image = || Extras {
            image: Some(&picture),
            ..Default::default()
        };
        let pixels = screen.paint(&frame, image());
        let (left, top) = (width + 3, height + 2);
        for (x, y) in pixels.inked() {
            assert!((left..left + 8).contains(&x) && (top..top + 4).contains(&y));
            assert_eq!(pixels.rgb(x, y), expected(x - left, y - top), "{layer:?}");
        }
        assert_eq!(pixels.inked().count(), 32, "{layer:?}");

        let mut scrolled = image_frame(layer);
        scrolled.images[0].row = -1;
        scrolled.images[0].offset_y = height - 1;
        let pixels = screen.paint(&scrolled, image());
        assert_eq!(pixels.rgb(left, 0), expected(0, 1), "{layer:?}");
        assert_eq!(pixels.inked().count(), 24, "{layer:?}");

        let mut part = image_frame(layer);
        part.images[0].source = PixelRect {
            x: 4,
            y: 2,
            width: 4,
            height: 2,
        };
        (part.images[0].width, part.images[0].height) = (4, 2);
        let pixels = screen.paint(&part, image());
        assert_eq!(pixels.rgb(left, top), expected(4, 2), "{layer:?}");
        assert_eq!(pixels.rgb(left + 3, top + 1), expected(7, 3), "{layer:?}");

        scrolled.images.clear();
        let pixels = screen.paint(&scrolled, image());
        assert_eq!(pixels.inked().count(), 0, "{layer:?} is gone");
    }
}

#[test]
fn image_layers_lie_below_backgrounds_and_text() {
    let picture = ImagePixels {
        width: 8,
        height: 4,
        rgba: [0, 255, 0, 255].repeat(32),
    };
    let green = Rgb::hex(0x00FF00);
    let at_block = |layer, cell: Cell| {
        let mut frame = image_frame(layer);
        frame.lines[1].cells[1] = cell;
        let mut screen = Screen::new(&frame, &font(12.0), 96.0);
        let (width, height) = screen.cell();
        let extras = Extras {
            image: Some(&picture),
            ..Default::default()
        };
        screen.paint(&frame, extras).rgb(width + 4, height + 3)
    };
    let filled = || Cell {
        bg: Some(SELECTION),
        ..Default::default()
    };
    let block = || Cell {
        text: CellText::Char('█'),
        fg: FOREGROUND,
        ..Default::default()
    };
    assert_eq!(at_block(ImageLayer::BelowBackground, filled()), SELECTION);
    assert_eq!(at_block(ImageLayer::BelowText, filled()), green);
    assert_eq!(at_block(ImageLayer::BelowText, block()), FOREGROUND);
    assert_eq!(at_block(ImageLayer::AboveText, block()), green);
}

#[test]
fn block_cursor_repaints_its_text() {
    let mut frame = frame(&["█한"]);
    frame.cursor = Cursor {
        visible: true,
        in_view: true,
        ..Default::default()
    };
    let mut screen = Screen::new(&frame, &font(12.0), 96.0);
    let (width, height) = screen.cell();
    let pixels = screen.paint(&frame, Extras::default());
    assert_eq!(pixels.rgb(width / 2, height / 2), CURSOR_TEXT);

    frame.cursor.col = 1;
    frame.cursor.wide = true;
    let pixels = screen.paint(&frame, Extras::default());
    assert_eq!(pixels.rgb(width, 0), CURSOR);
    assert_eq!(pixels.rgb(3 * width - 1, height - 1), CURSOR);

    frame.cursor.color = Some(SELECTION);
    let pixels = screen.paint(&frame, Extras::default());
    assert_eq!(pixels.rgb(width, 0), SELECTION);

    let extras = Extras {
        unfocused: true,
        ..Default::default()
    };
    let pixels = screen.paint(&frame, extras);
    assert_eq!(pixels.rgb(width, height / 2), SELECTION);
    assert_eq!(pixels.rgb(width + 1, 1), BACKGROUND);

    frame.cursor.visible = false;
    let hidden = screen.paint(&frame, Extras::default());
    assert_eq!(hidden.rgb(width, 0), BACKGROUND);
}

#[test]
fn hidden_cursor_anchors_the_composition() {
    let mut frame = frame(&["          ", "██████████"]);
    frame.cursor = Cursor {
        col: 3,
        row: 1,
        visible: false,
        in_view: true,
        shape: CursorShape::Block,
        ..Default::default()
    };
    let preedit = Preedit {
        text: "한그".into(),
        caret: 2,
    };
    let mut screen = Screen::new(&frame, &font(12.0), 96.0);
    let (width, height) = screen.cell();
    for (col, start) in [(3, 3), (9, 6)] {
        frame.cursor.col = col;
        let area = screen.painter.preedit_rect(&frame, &preedit).unwrap();
        assert_eq!((area.x, area.y), (start * width, height));
        assert_eq!((area.width, area.height), (4 * width, height));

        let without = screen.paint(&frame, Extras::default());
        let extras = Extras {
            preedit: Some(&preedit),
            ..Default::default()
        };
        let with = screen.paint(&frame, extras);
        let inside = |x: u32, y: u32| {
            (area.x..area.x + area.width).contains(&x)
                && (area.y..area.y + area.height).contains(&y)
        };
        let mut covered = 0;
        for y in 0..2 * height {
            // The caret stands just past the text.
            for x in (0..10 * width).filter(|&x| x != area.x + area.width) {
                if !inside(x, y) {
                    assert_eq!(with.rgb(x, y), without.rgb(x, y));
                } else if with.rgb(x, y) == BACKGROUND {
                    covered += 1;
                }
            }
        }
        assert!(
            covered > area.width * area.height / 2,
            "it hides what is below"
        );
        let caret = (area.x + area.width).min(10 * width - 1);
        assert_eq!(with.rgb(caret, height), CURSOR);
    }

    frame.cursor.in_view = false;
    assert_eq!(screen.painter.preedit_rect(&frame, &preedit), None);
}

#[test]
fn composition_wider_than_the_grid_shows_the_caret() {
    let mut frame = frame(&["      "]);
    frame.cursor.in_view = true;
    let preedit = Preedit {
        text: "가나다라마".into(),
        caret: 5,
    };
    let mut screen = Screen::new(&frame, &font(12.0), 96.0);
    let (width, height) = screen.cell();
    let extras = Extras {
        preedit: Some(&preedit),
        ..Default::default()
    };
    let pixels = screen.paint(&frame, extras);
    assert!(pixels.row(height / 2, 0..6 * width).contains(&CURSOR));
}

#[test]
fn only_the_frame_background_is_translucent() {
    let mut frame = frame(&["  "]);
    frame.lines[0].cells[1].bg = Some(SELECTION);
    let mut screen = Screen::new(&frame, &font(12.0), 96.0);
    let (width, _) = screen.cell();
    let extras = Extras {
        opacity: Some(0.5),
        ..Default::default()
    };
    let pixels = screen.paint(&frame, extras);
    assert!((127..=128).contains(&pixels.rgba(0, 0)[3]));
    assert_eq!(pixels.rgba(width, 0)[3], 255);
}

#[test]
fn listed_fonts_can_be_used() {
    let families = monospace_families();
    assert!(families.iter().any(|family| family == "Consolas"));
    assert!(!families.iter().any(|family| family == "Segoe UI"));

    let gfx = Gfx::offscreen(1, 1).unwrap();
    let advance = |family: &str| {
        let font = FontSettings {
            family: family.into(),
            ..font(100.0)
        };
        GridPainter::new(&gfx, &font, 96.0).unwrap().metrics()
    };
    let courier = families.iter().find(|family| *family == "Courier New");
    assert!(advance(courier.unwrap()) != advance("Consolas"));
}

#[test]
fn draws_to_a_window() {
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, WINDOW_STYLE, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP,
    };
    use windows::core::w;

    let frame = frame(&["창"]);
    // Never shown, so it cannot take the focus.
    let window = unsafe {
        CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_NOACTIVATE,
            w!("STATIC"),
            None,
            WINDOW_STYLE(0),
            0,
            0,
            200,
            100,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    let mut gfx = Gfx::for_window(window).unwrap();
    let mut painter = GridPainter::new(&gfx, &font(12.0), 96.0).unwrap();
    let theme = theme();
    let options = PaintOptions {
        theme: &theme,
        focused: true,
        cursor_on: true,
        cursor_shape_override: None,
        preedit: None,
        background_opacity: 0.8,
    };
    for (width, height) in [(200, 100), (320, 240), (0, 0)] {
        gfx.resize(width, height).unwrap();
        painter
            .paint(gfx.begin(), (10.0, 10.0), &frame, &options, &mut |_| None)
            .unwrap();
        gfx.present().unwrap();
    }
    drop((painter, gfx));
    unsafe { DestroyWindow(window).unwrap() };
}

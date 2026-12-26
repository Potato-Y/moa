use super::*;
use std::{collections::HashSet, ffi::CStr};

/// Walks the library's description of its own types. It is machine-written JSON without escapes in
/// the parts read here, so finding the matching bracket is enough.
fn member<'a>(json: &'a str, name: &str) -> &'a str {
    let mut depth = 0;
    let mut start = 0;
    let bytes = json.as_bytes();
    let key = format!("\"{name}\":");
    for (at, byte) in bytes.iter().enumerate() {
        match byte {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => {
                depth -= 1;
                if start > 0 && depth == 0 {
                    return &json[start..at];
                }
            }
            b',' if start > 0 && depth == 1 => return &json[start..at],
            b'"' if start == 0 && depth == 1 && json[at..].starts_with(&key) => {
                start = at + key.len();
            }
            _ => {}
        }
    }
    panic!("no {name}");
}

fn library_types() -> &'static str {
    let json = unsafe { CStr::from_ptr(ghostty_type_json()) };
    member(json.to_str().unwrap(), "types")
}

#[test]
fn structs_match_the_library() {
    let types = library_types();
    assert!(LAYOUTS.len() > 25);
    for layout in LAYOUTS {
        let described = member(types, layout.name);
        let number = |json: &str, name| member(json, name).parse::<usize>().unwrap();
        assert_eq!(number(described, "size"), layout.size, "{}", layout.name);
        assert_eq!(number(described, "align"), layout.align, "{}", layout.name);
        let fields = member(described, "fields");
        let count = fields.matches("{\"offset\":").count();
        for (name, offset) in layout.fields {
            // Unions overlap on purpose, and the declarations say where.
            if member(described, "kind") == "\"union\"" && *name == "_padding" {
                continue;
            }
            let expected = number(member(fields, name), "offset");
            assert_eq!(expected, *offset, "{}.{name}", layout.name);
        }
        if member(described, "kind") == "\"struct\"" {
            assert_eq!(count, layout.fields.len(), "{} fields", layout.name);
        }
    }
}

#[test]
fn constants_match_the_library() {
    let types = library_types();
    for (name, constant, value) in CONSTANTS {
        let described = member(member(types, name), "values");
        let expected: i32 = member(described, constant).parse().unwrap();
        assert_eq!(expected, *value, "{name}::{constant}");
    }
    let names: HashSet<_> = CONSTANTS.iter().map(|(name, ..)| name).collect();
    assert!(names.len() > 30);
}

mod terminal {
    use super::super::*;
    use crate::model::*;
    use std::sync::mpsc::{Receiver, channel};

    const SIZE: GridSize = GridSize {
        cols: 20,
        rows: 5,
        cell_width: 10,
        cell_height: 20,
    };

    fn theme() -> Theme {
        let mut palette = [Rgb::default(); 16];
        palette[1] = Rgb::new(200, 0, 0);
        Theme {
            name: "test".into(),
            palette,
            background: Rgb::new(0, 0, 100),
            foreground: Rgb::new(200, 200, 200),
            cursor: Rgb::new(9, 9, 9),
            cursor_text: Rgb::default(),
            selection_background: Rgb::default(),
            selection_foreground: Rgb::default(),
        }
    }

    fn terminal(input: &str) -> (Terminal, Receiver<Vec<u8>>) {
        let (sender, receiver) = channel();
        let mut terminal = Terminal::new(SIZE, &theme(), 1000, sender);
        terminal.write(input.as_bytes());
        (terminal, receiver)
    }

    fn messages(receiver: &Receiver<Vec<u8>>) -> Vec<String> {
        receiver
            .try_iter()
            .map(|message| String::from_utf8(message).unwrap())
            .collect()
    }

    fn row_text(frame: &Frame, row: usize) -> String {
        let mut out = String::new();
        for cell in &frame.lines[row].cells {
            match &cell.text {
                CellText::Empty => {}
                CellText::Char(char) => out.push(*char),
                CellText::Cluster(text) => out.push_str(text),
            }
        }
        out
    }

    #[test]
    fn styles_become_final_colors() {
        let (mut terminal, _output) =
            terminal("\x1b[31mr\x1b[7mi\x1b[0;2mf\x1b[0;8mh\x1b[0;1;3;4:3;58;2;1;2;3mu\x1b[0;44mb");
        let blue = Rgb::default();
        let frame = terminal.frame();
        let theme = theme();
        let cells = &frame.lines[0].cells;
        assert_eq!((cells[0].fg, cells[0].bg), (theme.palette[1], None));
        assert_eq!(
            (cells[1].fg, cells[1].bg),
            (theme.background, Some(theme.palette[1]))
        );
        assert_eq!(cells[2].fg, Rgb::new(100, 100, 150));
        assert_eq!(cells[3].text, CellText::Empty);
        assert!(cells[4].bold && cells[4].italic);
        assert_eq!(cells[4].underline, Underline::Curly);
        assert_eq!(cells[4].underline_color, Some(Rgb::new(1, 2, 3)));
        assert_eq!(cells[4].fg, theme.foreground);
        assert_eq!(cells[5].bg, Some(blue));
        assert_eq!(frame.cursor.color, None);
    }

    #[test]
    fn only_changed_lines_are_dirty() {
        let (mut terminal, _output) = terminal("one\r\ntwo\r\n");
        assert!(terminal.frame().lines.iter().all(|line| line.dirty));
        terminal.write(b"x");
        let dirty: Vec<bool> = terminal
            .frame()
            .lines
            .iter()
            .map(|line| line.dirty)
            .collect();
        assert_eq!(dirty, [false, false, true, false, false]);
        assert_eq!(row_text(terminal.frame(), 1), "two");
    }

    #[test]
    fn program_colors_win_over_a_new_theme() {
        let (mut terminal, output) = terminal("\x1b]11;#010203\x1b\\\x1b[?2031h");
        assert_eq!(terminal.frame().background, Rgb::new(1, 2, 3));
        messages(&output);
        let light = Theme {
            background: Rgb::new(255, 255, 255),
            foreground: Rgb::new(7, 7, 7),
            ..theme()
        };
        terminal.set_theme(&light);
        assert_eq!(terminal.frame().background, Rgb::new(1, 2, 3));
        assert_eq!(terminal.frame().foreground, Rgb::new(7, 7, 7));
        assert_eq!(messages(&output), ["\x1b[?997;2n"]);
        terminal.write(b"\x1b[?996n\x1b[>q\x1b[c\x1b[14t");
        assert_eq!(
            messages(&output),
            [format!(
                "\x1b[?997;2n\x1bP>|{VERSION}\x1b\\\x1b[?62;22c\x1b[4;100;200t"
            )]
        );
    }

    #[test]
    fn a_held_screen_is_never_seen_half_drawn() {
        let (mut terminal, _output) = terminal("before");
        terminal.write(b"\r\x1b[2Kready\x1b[?2026h\r\x1b[2Khalf");
        assert_eq!(row_text(terminal.frame(), 0), "ready");
        assert!(terminal.animate().is_some());
        terminal.write(b"\r\x1b[2Kdone\x1b[?2026l");
        assert_eq!(row_text(terminal.frame(), 0), "done");
        // Back to back, the way a program that never idles draws.
        terminal.write(b"\x1b[?2026h\r\x1b[2Kstuck");
        assert_eq!(row_text(terminal.frame(), 0), "done");
        std::thread::sleep(HOLD_LIMIT + Duration::from_millis(20));
        assert_eq!(row_text(terminal.frame(), 0), "stuck");
        assert_eq!(terminal.animate(), None);
    }

    #[test]
    fn images_follow_the_text_and_play() {
        let red = "/wAA";
        let blue = "AAD/";
        let (mut terminal, output) = terminal(&format!(
            "\r\n\x1b_Ga=T,f=24,s=1,v=1,i=7,q=2,c=2,r=1,z=-1;{red}\x1b\\"
        ));
        let first = terminal.frame().images[0];
        assert_eq!((first.col, first.row), (0, 1));
        assert_eq!((first.width, first.height), (20, 20));
        assert_eq!(first.layer, ImageLayer::BelowText);
        assert_eq!(terminal.image(first.image).unwrap().rgba, [255, 0, 0, 255]);
        assert_eq!(terminal.animate(), None);

        terminal.write(b"\x1b[5;1H\r\n");
        assert_eq!(terminal.frame().images[0].row, 0);
        terminal.write(b"\n\n");
        assert_eq!(terminal.frame().images, []);
        terminal.scroll_lines(-1);
        assert_eq!(terminal.frame().images.len(), 0);
        terminal.scroll_lines(-1);
        assert_eq!(terminal.frame().images[0].row, 0);

        terminal.write(format!("\x1b_Ga=f,f=24,s=1,v=1,i=7,z=40,q=2;{blue}\x1b\\").as_bytes());
        terminal.write(b"\x1b_Ga=a,i=7,r=1,z=40,s=3,v=1,q=2\x1b\\");
        let mut seen = std::collections::HashSet::new();
        for _ in 0..8 {
            std::thread::sleep(terminal.animate().unwrap());
            terminal.animate();
            let image = terminal.frame().images[0].image;
            seen.insert(terminal.image(image).unwrap().rgba);
        }
        assert_eq!(seen.len(), 2);
        assert!(output.try_recv().is_err());

        // Claims 100,000 by 100,000 pixels in a few bytes.
        let bomb = "iVBORw0KGgoAAAANSUhEUgABhqAAAYagCAYAAACoUgvIAAAADklEQVR4nGP4z8AAQg0AD3oDfnfpf5cAAAAASUVORK5CYII=";
        terminal.write(format!("\x1b_Ga=T,f=100,i=8;{bomb}\x1b\\").as_bytes());
        let answer = messages(&output).concat();
        assert!(answer.starts_with("\x1b_Gi=8;E"), "{answer:?}");
    }

    #[test]
    fn clipboard_can_be_written_but_not_read() {
        let (mut terminal, output) =
            terminal("\x1b]52;c;7ZWc6riA\x1b\\\x1b]52;c;?\x1b\\\x07\x1b]2;제목\x1b\\");
        let requests = terminal.take_requests();
        assert_eq!(requests.clipboard.as_deref(), Some("한글"));
        assert!(requests.bell && requests.title_changed);
        assert_eq!(terminal.title(), "제목");
        assert_eq!(terminal.take_requests(), Requests::default());
        assert_eq!(messages(&output), [""; 0]);
    }

    #[test]
    fn a_notification_rings_like_the_bell() {
        let rings = |input: &str| terminal(input).0.take_requests().bell;
        assert!(rings("\x07"));
        assert!(rings("\x1b]9;Waiting for approval\x07"));
        assert!(rings("\x1b]777;notify;Agent;Waiting for approval\x07"));
        // A progress report, which programs send all the time.
        assert!(!rings("\x1b]9;4;1;50\x07"));
    }

    #[test]
    fn clicks_select_words_and_lines() {
        let (mut terminal, _output) = terminal("hello 한글 world\r\nnext");
        let ms = Duration::from_millis;
        terminal.select_press(75.0, 5.0, ms(0));
        terminal.select_release();
        assert_eq!(terminal.selection_text(), None);
        terminal.select_press(75.0, 5.0, ms(100));
        assert_eq!(terminal.selection_text().as_deref(), Some("한글"));
        assert_eq!(terminal.frame().lines[0].selection, Some((6, 9)));
        terminal.select_release();
        terminal.select_press(75.0, 5.0, ms(200));
        assert_eq!(
            terminal.selection_text().as_deref(),
            Some("hello 한글 world")
        );
        terminal.select_release();

        terminal.select_press(1.0, 5.0, ms(9000));
        assert!(!terminal.select_drag(29.0, 30.0, true));
        assert_eq!(terminal.selection_text().as_deref(), Some("hel\nnex"));
        assert!(!terminal.select_drag(29.0, 30.0, false));
        let text = terminal.selection_text().unwrap();
        assert_eq!(text, "hello 한글 world\nnex");
        terminal.clear_selection();
        assert_eq!(terminal.selection_text(), None);
        terminal.select_all();
        assert!(terminal.selection_text().unwrap().ends_with("next"));
    }

    #[test]
    fn dragging_past_the_edge_scrolls() {
        let lines: String = (0..30).map(|n| format!("line{n}\r\n")).collect();
        let (mut terminal, _output) = terminal(&lines);
        let bottom = terminal.scrollbar();
        assert_eq!((bottom.total, bottom.len), (31, 5));
        terminal.select_press(5.0, 50.0, Duration::ZERO);
        assert!(terminal.select_drag(5.0, -10.0, false));
        assert!(terminal.select_drag(5.0, -10.0, false));
        assert_eq!(terminal.scrollbar().offset, bottom.offset - 2);
        terminal.scroll_to_offset(3);
        assert_eq!(terminal.scrollbar().offset, 3);
        assert_eq!(row_text(terminal.frame(), 0), "line3");
        assert!(!terminal.frame().cursor.in_view);
        terminal.scroll_lines(-1);
        assert_eq!(terminal.scrollbar().offset, 2);
        terminal.scroll_to_bottom();
        assert_eq!(terminal.scrollbar(), bottom);
        terminal.set_scrollback(0);
        terminal.write(b"more\r\nmore\r\n");
        assert_eq!(terminal.scrollbar().total, 5);
    }

    #[test]
    fn paste_asks_before_it_runs_commands() {
        let (mut terminal, output) = terminal("");
        assert_eq!(terminal.paste("", false), Paste::Empty);
        assert_eq!(terminal.paste("a\nb", false), Paste::NeedsConfirmation);
        assert_eq!(messages(&output), [""; 0]);
        for text in ["a\nb", "a\r\nb"] {
            assert_eq!(terminal.paste(text, true), Paste::Sent);
            assert_eq!(messages(&output), ["a\rb"]);
        }
        terminal.write(b"\x1b[?2004h");
        assert_eq!(terminal.paste("a\r\nb", false), Paste::Sent);
        assert_eq!(messages(&output), ["\x1b[200~a\nb\x1b[201~"]);
        let escape = "x\x1b[201~y";
        assert_eq!(terminal.paste(escape, false), Paste::NeedsConfirmation);
        assert_eq!(terminal.paste(escape, true), Paste::Sent);
        let sent = messages(&output).concat();
        assert_eq!(sent.matches("\x1b[201~").count(), 1, "{sent:?}");
    }

    #[test]
    fn a_program_can_replace_the_cursor_people_chose() {
        let (mut terminal, _output) = terminal("");
        let cursor = |terminal: &mut Terminal, input: &str| {
            terminal.write(input.as_bytes());
            let cursor = terminal.frame().cursor;
            (cursor.shape, cursor.blinking)
        };
        terminal.set_cursor(CursorShape::Bar, true);
        assert_eq!(cursor(&mut terminal, ""), (CursorShape::Bar, true));
        let underline = (CursorShape::Underline, false);
        assert_eq!(cursor(&mut terminal, "\x1b[4 q"), underline);
        terminal.set_cursor(CursorShape::Block, true);
        assert_eq!(cursor(&mut terminal, ""), underline);
        let block = (CursorShape::Block, true);
        assert_eq!(cursor(&mut terminal, "\x1b[0 q"), block);
    }

    #[test]
    fn the_mouse_goes_to_whoever_asked_for_it() {
        let (mut terminal, output) = terminal("");
        let input = |action, button, mods| MouseInput {
            action,
            button,
            x: 25.0,
            y: 45.0,
            mods: Mods(mods),
        };
        let click = input(MouseAction::Press, Some(MouseButton::Left), 0);
        let wheel = input(MouseAction::Press, Some(MouseButton::WheelUp), 0);
        assert!(!terminal.mouse(&click, true));
        assert!(!terminal.mouse(&wheel, false));

        terminal.write(b"\x1b[?1049h\x1b[?1007h");
        assert!(terminal.mouse(&wheel, false));
        terminal.write(b"\x1b[?1h");
        assert!(terminal.mouse(&wheel, false));
        let lines = terminal.lines_per_notch();
        assert_eq!(
            messages(&output),
            ["\x1b[A".repeat(lines), "\x1bOA".repeat(lines)]
        );
        terminal.write(b"\x1b[?1007l");
        assert!(!terminal.mouse(&wheel, false));

        terminal.write(b"\x1b[?1003h\x1b[?1006h");
        assert!(terminal.mouse_captured());
        let moved = input(MouseAction::Motion, None, 0);
        assert!(terminal.mouse(&moved, false));
        assert!(terminal.mouse(&moved, false));
        assert!(terminal.mouse(&click, true));
        let shifted = input(MouseAction::Press, Some(MouseButton::Left), Mods::SHIFT);
        assert!(!terminal.mouse(&shifted, true));
        assert_eq!(messages(&output), ["\x1b[<35;3;3M", "\x1b[<0;3;3M"]);

        terminal.focus(true);
        assert_eq!(messages(&output), [""; 0]);
        terminal.write(b"\x1b[?1004h");
        terminal.focus(true);
        terminal.focus(false);
        assert_eq!(messages(&output), ["\x1b[I", "\x1b[O"]);
    }

    #[test]
    fn a_program_cannot_change_the_width() {
        let (mut terminal, _output) = terminal("\x1b[?40h");
        for columns in ["\x1b[?3l", "\x1b[?3h"] {
            terminal.write(columns.as_bytes());
            assert_eq!(terminal.frame().cols, SIZE.cols);
            let right = f32::from(SIZE.cols) * SIZE.cell_width as f32 - 1.0;
            terminal.select_press(right, 5.0, Duration::ZERO);
            terminal.select_release();
        }
    }

    #[test]
    fn motion_is_reported_once_per_cell_or_pixel() {
        let (mut terminal, output) = terminal("\x1b[?1003h\x1b[?1006h");
        let moves = |terminal: &mut Terminal, steps: i32, step: f32| {
            for n in 0..steps {
                let input = MouseInput {
                    action: MouseAction::Motion,
                    button: None,
                    x: 30.0 + n as f32 * step,
                    y: 45.0,
                    mods: Mods::default(),
                };
                assert!(terminal.mouse(&input, false));
            }
        };
        moves(&mut terminal, 1000, 0.009);
        assert_eq!(messages(&output), ["\x1b[<35;4;3M"]);
        moves(&mut terminal, 3, 10.0);
        assert_eq!(messages(&output), ["\x1b[<35;5;3M", "\x1b[<35;6;3M"]);

        terminal.write(b"\x1b[?1016h");
        moves(&mut terminal, 1000, 0.0004);
        moves(&mut terminal, 3, 1.0);
        let pixels = ["\x1b[<35;30;45M", "\x1b[<35;31;45M", "\x1b[<35;32;45M"];
        assert_eq!(messages(&output), pixels);
    }

    fn press(virtual_key: u16, scan_code: u16, extended: bool, mods: u16, text: &str) -> KeyInput {
        KeyInput {
            action: KeyAction::Press,
            virtual_key,
            scan_code,
            extended,
            mods: Mods(mods),
            text: text.into(),
        }
    }

    #[test]
    fn keys() {
        let a = press(0x41, 0x1E, false, 0, "a");
        let enter = press(0x0D, 0x1C, false, 0, "\r");
        let shift_enter = press(0x0D, 0x1C, false, Mods::SHIFT, "\r");
        let ctrl_c = press(0x43, 0x2E, false, Mods::CTRL, "\x03");
        let alt_x = press(0x58, 0x2D, false, Mods::ALT, "x");
        let up = press(0x26, 0x48, true, 0, "");
        let numpad_up = press(0x26, 0x48, false, 0, "");
        let numpad_8 = press(0x68, 0x48, false, Mods::NUM_LOCK, "8");
        let synthetic_up = press(0x26, 0, false, 0, "");
        let alt_gr = press(0x51, 0x10, false, Mods::CTRL | Mods::ALT, "@");
        let emoji = press(0x41, 0x1E, false, 0, "😀");
        let dead = press(0x58, 0x2D, false, 0, "´x");
        let ime = press(0xE5, 0x1E, false, 0, "");
        let release = KeyInput {
            action: KeyAction::Release,
            text: String::new(),
            ..a.clone()
        };
        let all = [
            &a,
            &enter,
            &shift_enter,
            &ctrl_c,
            &alt_x,
            &up,
            &numpad_up,
            &numpad_8,
            &synthetic_up,
            &alt_gr,
            &emoji,
            &dead,
            &ime,
            &release,
        ];
        let sent = |setup: &str| {
            let (mut terminal, output) = terminal(setup);
            all.map(|input| {
                let sent = terminal.key(input);
                let bytes = messages(&output).concat();
                assert_eq!(sent, !bytes.is_empty());
                bytes
            })
        };
        let legacy = [
            "a",
            "\r",
            "\x1b[27;2;13~",
            "\x03",
            "\x1bx",
            "\x1b[A",
            "\x1b[A",
            "8",
            "\x1b[A",
            "@",
            "😀",
            "´x",
            "",
            "",
        ];
        assert_eq!(sent(""), legacy);

        let application_cursor = legacy.map(|bytes| match bytes {
            "\x1b[A" => "\x1bOA",
            other => other,
        });
        assert_eq!(sent("\x1b[?1h"), application_cursor);

        // Virtual key, scan code, character, down, control key state, repeat count.
        let win32 = [
            "\x1b[65;30;97;1;0;1_",
            "\x1b[13;28;13;1;0;1_",
            "\x1b[13;28;13;1;16;1_",
            "\x1b[67;46;3;1;8;1_",
            "\x1b[88;45;120;1;2;1_",
            "\x1b[38;72;0;1;256;1_",
            "\x1b[38;72;0;1;0;1_",
            "\x1b[104;72;56;1;32;1_",
            "\x1b[38;72;0;1;0;1_",
            "\x1b[81;16;64;1;10;1_",
            "\x1b[65;30;55357;1;0;1_\x1b[65;30;56832;1;0;1_",
            "´x",
            "",
            "\x1b[65;30;97;0;0;1_",
        ];
        assert_eq!(sent("\x1b[?9001h"), win32);
        assert_eq!(sent("\x1b[?9001h\x1b[?1h"), win32);

        let kitty = [
            "a",
            "\r",
            "\x1b[13;2u",
            "\x1b[99;5u",
            "\x1b[120;3u",
            "\x1b[A",
            "\x1b[57419u",
            "8",
            "\x1b[57419u",
            "@",
            "😀",
            "´x",
            "",
            "",
        ];
        assert_eq!(sent("\x1b[?9001h\x1b[>1u"), kitty);

        let extended = sent("\x1b[?9001h\x1b[>4;2m");
        assert_eq!(extended[2..5], ["\x1b[27;2;13~", "\x03", "\x1b[27;3;120~"]);
        assert_eq!(extended[9], "@");
    }

    #[test]
    fn typing_returns_to_the_prompt() {
        let (mut terminal, _output) = terminal(&"line\r\n".repeat(30));
        let bottom = terminal.scrollbar();
        terminal.scroll_lines(-5);
        terminal.write(b"\x1b[?9001h");
        assert!(terminal.key(&press(0x11, 0x1D, false, Mods::CTRL, "")));
        assert_ne!(terminal.scrollbar(), bottom);
        assert!(terminal.key(&press(0x41, 0x1E, false, 0, "a")));
        assert_eq!(terminal.scrollbar(), bottom);
    }
}

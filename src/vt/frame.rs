//! Turns the library's render state into the [`Frame`] the renderer draws.

use super::{HOLD_LIMIT, Terminal, check, ffi::*, read};
use crate::model::*;
use std::{ffi::c_void, ptr, time::Duration};

/// A cell with this character stands for a piece of an image, which is listed separately.
const IMAGE_PLACEHOLDER: char = '\u{10EEEE}';

impl Terminal {
    /// The screen as it should look now. Lines keep their allocations between calls, and only the
    /// ones that changed are read again. Those are the ones marked dirty.
    pub fn frame(&mut self) -> &Frame {
        let render = self.host().render;
        if self.hold_left().is_none() {
            check(unsafe { ghostty_render_state_update(render, self.raw) });
        }

        let mut colors = GhosttyRenderStateColors {
            size: size_of::<GhosttyRenderStateColors>(),
            ..unsafe { std::mem::zeroed() }
        };
        get_into(render, GhosttyRenderStateData::COLORS, &mut colors);
        let background = colors.background.into();
        let foreground = colors.foreground.into();
        let dirty: i32 = state(render, GhosttyRenderStateData::DIRTY);
        // Inverse and faint cells carry the default colors in their own.
        let all_dirty = dirty == GhosttyRenderStateDirty::FULL
            || background != self.frame.background
            || foreground != self.frame.foreground;

        self.frame.cols = state(render, GhosttyRenderStateData::COLS);
        self.frame.rows = state(render, GhosttyRenderStateData::ROWS);
        self.frame.background = background;
        self.frame.foreground = foreground;
        self.frame
            .lines
            .resize_with(self.frame.rows.into(), Line::default);

        get_into(render, GhosttyRenderStateData::ROW_ITERATOR, &mut self.rows);
        for line in &mut self.frame.lines {
            if !unsafe { ghostty_render_state_row_iterator_next(self.rows) } {
                break;
            }
            line.dirty = all_dirty || row::<bool>(self.rows, GhosttyRenderStateRowData::DIRTY);
            if line.dirty {
                read_line(self.rows, &mut self.cells, &colors, line);
            }
        }

        self.frame.cursor = self.read_cursor(render, &colors);
        let generation = state(render, GhosttyRenderStateData::IMAGE_PLACEMENTS_GENERATION);
        if generation != self.images_generation {
            self.images_generation = generation;
            self.read_placements(render);
        }
        check(unsafe { ghostty_render_state_clean(render) });
        &self.frame
    }

    /// What [`frame`](Self::frame) returned last. The images on it can be read at the same time.
    pub fn last_frame(&self) -> &Frame {
        &self.frame
    }

    /// Moves playing images to the frame that is due. Returns how long the current picture stays
    /// right without new output, or `None` for as long as there is none. Call it before `frame`.
    pub fn animate(&mut self) -> Option<Duration> {
        // The kept picture shows the images as they were when the hold began.
        if let Some(left) = self.hold_left() {
            return Some(left);
        }
        let graphics: *mut KittyGraphics = self.get(GhosttyTerminalData::KITTY_GRAPHICS)?;
        let now = self.created.elapsed().as_millis() as u64;
        let next: u64 = read(|out| unsafe {
            ghostty_kitty_graphics_animation_tick(graphics, now, out.cast())
        })?;
        // An image that is behind schedule would otherwise ask to be redrawn without a pause.
        Some(Duration::from_millis(next.saturating_sub(now).max(8)))
    }

    /// Time left in the hold a program put on the screen. Ends a hold that took too long.
    fn hold_left(&mut self) -> Option<Duration> {
        let left = HOLD_LIMIT.checked_sub(self.host().hold_started?.elapsed());
        if left.is_none_or(|left| left.is_zero()) {
            self.host().hold_started = None;
            self.set(
                GhosttyTerminalOption::MODE,
                &GhosttyTerminalModeConfig {
                    mode: mode::SYNCHRONIZED_OUTPUT,
                    value: false,
                },
            );
            return None;
        }
        left
    }

    fn read_cursor(&self, render: *mut RenderState, colors: &GhosttyRenderStateColors) -> Cursor {
        let mut raw = GhosttyRenderStateCursor {
            size: size_of::<GhosttyRenderStateCursor>(),
            ..unsafe { std::mem::zeroed() }
        };
        get_into(render, GhosttyRenderStateData::CURSOR, &mut raw);
        let color = Rgb::from(colors.cursor);
        let mut cursor = Cursor {
            visible: raw.visible,
            in_view: raw.viewport_has_value,
            blinking: raw.blinking,
            shape: match raw.visual_style {
                GhosttyCursorStyle::BAR => CursorShape::Bar,
                GhosttyCursorStyle::UNDERLINE => CursorShape::Underline,
                GhosttyCursorStyle::BLOCK_HOLLOW => CursorShape::HollowBlock,
                _ => CursorShape::Block,
            },
            color: (colors.cursor_has_value && color != self.theme_cursor).then_some(color),
            ..Cursor::default()
        };
        if cursor.in_view {
            cursor.col = raw.viewport_x - u16::from(raw.wide_tail);
            cursor.row = raw.viewport_y;
            cursor.wide = self.frame.lines[usize::from(cursor.row)]
                .cells
                .get(usize::from(cursor.col))
                .is_some_and(|cell| cell.width == CellWidth::Wide);
        }
        cursor
    }

    fn read_placements(&mut self, render: *mut RenderState) {
        get_into(
            render,
            GhosttyRenderStateData::IMAGE_ITERATOR,
            &mut self.images,
        );
        let mut placements = Vec::new();
        while unsafe { ghostty_render_state_image_iterator_next(self.images) } {
            use GhosttyRenderStateImageData as Data;
            let images = self.images;
            if placement::<i32>(images, Data::PROTOCOL) != GhosttyImageProtocol::KITTY {
                continue;
            }
            let layer = match placement(images, Data::LAYER) {
                GhosttyImageLayer::BELOW_BACKGROUND => ImageLayer::BelowBackground,
                GhosttyImageLayer::BELOW_TEXT => ImageLayer::BelowText,
                _ => ImageLayer::AboveText,
            };
            let id = placement(images, Data::IMAGE_ID);
            let z: i32 = placement(images, Data::Z);
            placements.push((
                // The layer follows from the z index, so it needs no part in the order.
                (z, id),
                Placement {
                    image: ImageKey {
                        id,
                        generation: placement(images, Data::IMAGE_GENERATION),
                    },
                    layer,
                    col: placement(images, Data::VIEWPORT_COL),
                    row: placement(images, Data::VIEWPORT_ROW),
                    offset_x: placement(images, Data::CELL_OFFSET_X),
                    offset_y: placement(images, Data::CELL_OFFSET_Y),
                    width: placement(images, Data::PIXEL_WIDTH),
                    height: placement(images, Data::PIXEL_HEIGHT),
                    source: PixelRect {
                        x: placement(images, Data::SOURCE_X),
                        y: placement(images, Data::SOURCE_Y),
                        width: placement(images, Data::SOURCE_WIDTH),
                        height: placement(images, Data::SOURCE_HEIGHT),
                    },
                },
            ));
        }
        placements.sort_by_key(|(order, _)| *order);
        self.frame.images = placements.into_iter().map(|(_, image)| image).collect();
    }
}

fn read_line(
    rows: *mut RowIterator,
    cells: &mut *mut RowCells,
    colors: &GhosttyRenderStateColors,
    line: &mut Line,
) {
    let mut selection = GhosttyRenderStateRowSelection {
        size: size_of::<GhosttyRenderStateRowSelection>(),
        start_x: 0,
        end_x: 0,
    };
    let data = GhosttyRenderStateRowData::SELECTION;
    let result = unsafe { ghostty_render_state_row_get(rows, data, (&raw mut selection).cast()) };
    line.selection =
        (result == GhosttyResult::SUCCESS).then_some((selection.start_x, selection.end_x));

    let out = ptr::from_mut(cells).cast();
    check(unsafe { ghostty_render_state_row_get(rows, GhosttyRenderStateRowData::CELLS, out) });
    line.cells.clear();
    while unsafe { ghostty_render_state_row_cells_next(*cells) } {
        line.cells.push(read_cell(*cells, colors));
    }
}

fn read_cell(cells: *mut RowCells, colors: &GhosttyRenderStateColors) -> Cell {
    let raw: u64 =
        cell(cells, GhosttyRenderStateRowCellsData::RAW).expect("every cell has a value");
    let codepoint: u32 = part(raw, GhosttyCellData::CODEPOINT);
    let tag: i32 = part(raw, GhosttyCellData::CONTENT_TAG);
    let text = match char::from_u32(codepoint) {
        None | Some('\0' | IMAGE_PLACEHOLDER) => CellText::Empty,
        Some(_) if tag == GhosttyCellContentTag::CODEPOINT_GRAPHEME => {
            CellText::Cluster(cluster(cells).into())
        }
        Some(char) => CellText::Char(char),
    };
    let mut out = Cell {
        text,
        width: match part(raw, GhosttyCellData::WIDE) {
            GhosttyCellWide::WIDE => CellWidth::Wide,
            GhosttyCellWide::SPACER_TAIL => CellWidth::Spacer,
            _ => CellWidth::Narrow,
        },
        fg: colors.foreground.into(),
        ..Cell::default()
    };
    let styled: bool = part(raw, GhosttyCellData::HAS_STYLING);
    // An erased cell keeps its background in the content instead of a style.
    if styled || tag > GhosttyCellContentTag::CODEPOINT_GRAPHEME {
        out.bg =
            cell::<GhosttyColorRgb>(cells, GhosttyRenderStateRowCellsData::BG_COLOR).map(Rgb::from);
    }
    if styled {
        let style =
            cell(cells, GhosttyRenderStateRowCellsData::STYLE).expect("a styled cell has a style");
        apply_style(&mut out, &style, colors);
    }
    out
}

fn apply_style(cell: &mut Cell, style: &GhosttyStyle, colors: &GhosttyRenderStateColors) {
    let has = |flag| style.flags & flag != 0;
    if let Some(color) = resolve(style.fg_color, colors) {
        cell.fg = color;
    }
    cell.underline_color = resolve(style.underline_color, colors);
    if has(style_flag::INVERSE) {
        let fg = cell.fg;
        cell.fg = cell.bg.unwrap_or(colors.background.into());
        cell.bg = Some(fg);
    }
    let behind = cell.bg.unwrap_or(colors.background.into());
    if has(style_flag::FAINT) {
        cell.fg = middle(cell.fg, behind);
    }
    cell.bold = has(style_flag::BOLD);
    cell.italic = has(style_flag::ITALIC);
    cell.strikethrough = has(style_flag::STRIKETHROUGH);
    cell.overline = has(style_flag::OVERLINE);
    cell.underline = match style.flags >> style_flag::UNDERLINE_SHIFT & style_flag::UNDERLINE_MASK {
        0 => Underline::None,
        2 => Underline::Double,
        3 => Underline::Curly,
        4 => Underline::Dotted,
        5 => Underline::Dashed,
        _ => Underline::Single,
    };
    if has(style_flag::INVISIBLE) {
        // An emoji brings its own colors, so matching the background is not enough to hide it.
        cell.text = CellText::Empty;
        cell.fg = behind;
        cell.underline_color = None;
    }
}

fn resolve(color: GhosttyStyleColor, colors: &GhosttyRenderStateColors) -> Option<Rgb> {
    let [r, g, b] = color.value;
    match i32::from(color.tag) {
        GhosttyStyleColorTag::PALETTE => Some(colors.palette[usize::from(r)].into()),
        GhosttyStyleColorTag::RGB => Some(Rgb::new(r, g, b)),
        _ => None,
    }
}

fn middle(a: Rgb, b: Rgb) -> Rgb {
    Rgb::new(a.r.midpoint(b.r), a.g.midpoint(b.g), a.b.midpoint(b.b))
}

fn cluster(cells: *mut RowCells) -> String {
    let mut bytes = Vec::<u8>::with_capacity(32);
    loop {
        let mut buffer = GhosttyBuffer {
            ptr: bytes.as_mut_ptr(),
            cap: bytes.capacity(),
            len: 0,
        };
        let data = GhosttyRenderStateRowCellsData::GRAPHEMES_UTF8;
        let out = (&raw mut buffer).cast();
        let result = unsafe { ghostty_render_state_row_cells_get(cells, data, out) };
        if result == GhosttyResult::OUT_OF_SPACE {
            bytes.reserve(buffer.len);
            continue;
        }
        check(result);
        unsafe { bytes.set_len(buffer.len) };
        return String::from_utf8_lossy(&bytes).into_owned();
    }
}

fn get_into<T>(render: *mut RenderState, data: i32, out: &mut T) {
    let out: *mut c_void = ptr::from_mut(out).cast();
    check(unsafe { ghostty_render_state_get(render, data, out) });
}

fn state<T>(render: *mut RenderState, data: i32) -> T {
    read(|out| unsafe { ghostty_render_state_get(render, data, out) })
        .expect("render state value is always set")
}

fn row<T>(rows: *mut RowIterator, data: i32) -> T {
    read(|out| unsafe { ghostty_render_state_row_get(rows, data, out) })
        .expect("row value is always set")
}

fn cell<T>(cells: *mut RowCells, data: i32) -> Option<T> {
    read(|out| unsafe { ghostty_render_state_row_cells_get(cells, data, out) })
}

fn part<T>(cell: u64, data: i32) -> T {
    read(|out| unsafe { ghostty_cell_get(cell, data, out) }).expect("cell value is always set")
}

fn placement<T>(images: *mut ImageIterator, data: i32) -> T {
    read(|out| unsafe { ghostty_render_state_image_get(images, data, out) })
        .expect("placement value is always set")
}

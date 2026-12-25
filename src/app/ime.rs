//! Text an input method is composing, and where it is drawn.

use crate::model::{Cursor, Preedit};
use std::time::{Duration, Instant};

/// A cursor that stays this long somewhere is where text goes in. Shorter visits are a program
/// drawing.
const SETTLED: Duration = Duration::from_millis(40);
/// Most programs show typed text far sooner. Those that hide it, like a password prompt, never do.
const ECHO_LIMIT: Duration = Duration::from_millis(150);

pub struct Composition {
    /// The session people were typing into when they began. The result goes there.
    pub tab: u64,
    composing: Preedit,
    /// Text already sent that the program has not shown yet. Without it, each finished syllable
    /// would vanish until the program draws it.
    unseen: Option<(String, Instant)>,
    anchor: Cursor,
    /// Where the cursor went from the anchor, and since when.
    moved: Option<(Cursor, Instant)>,
}

impl Composition {
    pub fn new(tab: u64, cursor: Cursor) -> Self {
        Self {
            tab,
            composing: Preedit::default(),
            unseen: None,
            anchor: cursor,
            moved: None,
        }
    }

    pub fn is_open(&self) -> bool {
        !self.composing.text.is_empty()
    }

    pub fn composing(&self) -> &str {
        &self.composing.text
    }

    pub fn compose(&mut self, preedit: Preedit) {
        self.composing = preedit;
    }

    /// The input method is done with `text`.
    pub fn finish(&mut self, text: &str, now: Instant) {
        self.composing = Preedit::default();
        let mut unseen = self
            .unseen
            .take()
            .map_or_else(String::new, |(text, _)| text);
        unseen.push_str(text);
        self.unseen = Some((unseen, now + ECHO_LIMIT));
    }

    /// What to draw. `None` once there is nothing left.
    pub fn preedit(&self) -> Option<Preedit> {
        let unseen = self.unseen.as_ref().map_or("", |(text, _)| text);
        let text = format!("{unseen}{}", self.composing.text);
        (!text.is_empty()).then(|| Preedit {
            caret: unseen.chars().count() + self.composing.caret,
            text,
        })
    }

    /// Where to draw it, given where the cursor is now.
    pub fn place(&mut self, cursor: Cursor, now: Instant) -> Cursor {
        self.unseen.take_if(|(_, until)| *until <= now);
        let spot = |cursor: Cursor| (cursor.in_view, cursor.col, cursor.row);
        if spot(cursor) == spot(self.anchor) {
            self.moved = None;
        } else if self.unseen.take().is_some() || !self.anchor.in_view {
            // The program has shown the text, so what follows belongs behind it.
            self.moved = None;
            self.anchor = cursor;
        } else {
            match self.moved {
                Some((to, since)) if spot(to) == spot(cursor) => {
                    if now.duration_since(since) >= SETTLED {
                        self.moved = None;
                        self.anchor = cursor;
                    }
                }
                _ => self.moved = Some((cursor, now)),
            }
        }
        self.anchor
    }

    /// When `place` can give another answer although nothing happened.
    pub fn wake_at(&self) -> Option<Instant> {
        let settles = self.moved.map(|(_, since)| since + SETTLED);
        let gives_up = self.unseen.as_ref().map(|(_, until)| *until);
        settles.into_iter().chain(gives_up).min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(col: u16, row: u16) -> Cursor {
        Cursor {
            col,
            row,
            in_view: true,
            ..Cursor::default()
        }
    }

    fn composing(text: &str) -> Preedit {
        Preedit {
            text: text.into(),
            caret: text.chars().count(),
        }
    }

    #[test]
    fn a_wandering_cursor_does_not_take_the_composition_along() {
        let start = Instant::now();
        let ms = |ms| start + Duration::from_millis(ms);
        let mut composition = Composition::new(0, at(5, 5));
        composition.compose(composing("하"));
        assert_eq!(composition.place(at(5, 5), ms(0)), at(5, 5));
        assert_eq!(composition.place(at(0, 1), ms(10)), at(5, 5));
        assert_eq!(composition.place(at(0, 2), ms(35)), at(5, 5));
        assert_eq!(composition.place(at(5, 5), ms(60)), at(5, 5));
        assert_eq!(composition.wake_at(), None);
        // It moved for good, for example because the window got smaller.
        assert_eq!(composition.place(at(5, 3), ms(70)), at(5, 5));
        assert_eq!(composition.wake_at(), Some(ms(110)));
        assert_eq!(composition.place(at(5, 3), ms(110)), at(5, 3));
    }

    #[test]
    fn a_finished_syllable_stays_until_the_program_shows_it() {
        let start = Instant::now();
        let ms = |ms| start + Duration::from_millis(ms);
        let mut composition = Composition::new(0, at(5, 5));
        composition.compose(composing("안"));
        composition.finish("안", ms(0));
        composition.compose(composing("ㄴ"));
        assert_eq!(composition.place(at(5, 5), ms(1)), at(5, 5));
        assert_eq!(composition.preedit(), Some(composing("안ㄴ")));
        assert_eq!(composition.place(at(7, 5), ms(8)), at(7, 5));
        assert_eq!(composition.preedit(), Some(composing("ㄴ")));

        composition.finish("녕", ms(20));
        assert!(!composition.is_open());
        assert_eq!(composition.preedit(), Some(composing("녕")));
        // A password prompt shows nothing.
        assert_eq!(composition.wake_at(), Some(ms(170)));
        composition.place(at(7, 5), ms(170));
        assert_eq!(composition.preedit(), None);
    }
}

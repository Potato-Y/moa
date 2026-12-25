//! A terminal and the program inside it.
//!
//! The thread that made a session owns it. Other threads only move bytes in and out of queues, so
//! terminal state needs no lock.

pub use crate::{pty::SpawnOptions, vt::Paste};

use crate::{
    model::{GridSize, Theme},
    pty::{Pty, Streams},
    vt::Terminal,
};
use std::{
    io, mem,
    ops::{Deref, DerefMut},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{Receiver, TryRecvError},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SessionEvent {
    TitleChanged,
    Bell,
    /// A program copied text. Empty text clears the clipboard.
    SetClipboard(String),
    Exited(u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pump {
    /// The screen may look different now.
    pub changed: bool,
    /// The budget ran out first. Pump again, because no wake announces what is left.
    pub more: bool,
}

/// Everything about the screen, the input and the selection is on [`Terminal`], which a session
/// stands in for.
pub struct Session {
    terminal: Terminal,
    pty: Pty,
    size: GridSize,
    output: Receiver<Vec<u8>>,
    woken: Arc<AtomicBool>,
    /// Output that was read to find out that there is more.
    next: Option<Vec<u8>>,
    events: Vec<SessionEvent>,
    exited: bool,
}

impl Session {
    /// `wake` runs on another thread and means that `pump` has something to do.
    pub fn spawn(
        options: &SpawnOptions,
        size: GridSize,
        theme: &Theme,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let size = size.usable();
        let (pty, streams) = Pty::spawn(options, size.cols, size.rows, wake)?;
        let Streams {
            input,
            output,
            woken,
        } = streams;
        Ok(Self {
            terminal: Terminal::new(size, theme, options.scrollback_lines, input),
            pty,
            size,
            output,
            woken,
            next: None,
            events: Vec::new(),
            exited: false,
        })
    }

    /// Ends the program. Wait for the thread before the process ends, or the program may stay.
    pub fn close(self) -> Option<JoinHandle<()>> {
        self.pty.close()
    }

    /// Works through program output for about `budget`.
    pub fn pump(&mut self, budget: Duration) -> Pump {
        // Before the first read, so that output arriving after the last one wakes again.
        self.woken.store(false, Ordering::Release);
        let start = Instant::now();
        let mut changed = false;
        loop {
            match self.next.take().map_or_else(|| self.output.try_recv(), Ok) {
                Ok(chunk) if changed && start.elapsed() >= budget => {
                    self.next = Some(chunk);
                    break;
                }
                Ok(chunk) => {
                    self.terminal.write(&chunk);
                    changed = true;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !mem::replace(&mut self.exited, true) {
                        self.events.push(SessionEvent::Exited(self.pty.exit_code()));
                    }
                    break;
                }
            }
        }
        Pump {
            changed,
            more: self.next.is_some(),
        }
    }

    /// What happened since the last call.
    pub fn take_events(&mut self) -> Vec<SessionEvent> {
        let requests = self.terminal.take_requests();
        let mut events = Vec::new();
        if requests.title_changed {
            events.push(SessionEvent::TitleChanged);
        }
        if requests.bell {
            events.push(SessionEvent::Bell);
        }
        events.extend(requests.clipboard.map(SessionEvent::SetClipboard));
        events.append(&mut self.events);
        events
    }

    pub fn resize(&mut self, size: GridSize) {
        let size = size.usable();
        if size == self.size {
            return;
        }
        self.terminal.resize(size);
        // The console knows nothing of pixels, and redraws everything when told a size.
        if (size.cols, size.rows) != (self.size.cols, self.size.rows) {
            self.pty.resize(size.cols, size.rows);
        }
        self.size = size;
    }

    /// True while the shell has a child process, which closing the session would end.
    pub fn has_running_program(&self) -> bool {
        self.pty.has_child_process()
    }
}

impl Deref for Session {
    type Target = Terminal;

    fn deref(&self) -> &Terminal {
        &self.terminal
    }
}

impl DerefMut for Session {
    fn deref_mut(&mut self) -> &mut Terminal {
        &mut self.terminal
    }
}

use super::Id;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// Values that glide to where they belong. Everything runs on the time `paint` is given.
pub struct Motion {
    now: Instant,
    /// False when the system asks for less motion.
    enabled: bool,
    moving: bool,
    wake: Option<Instant>,
    tracks: HashMap<(Id, u8), Track>,
}

struct Track {
    from: f32,
    to: f32,
    start: Instant,
    duration: Duration,
    used: bool,
}

impl Track {
    fn progress(&self, now: Instant) -> f32 {
        if self.duration.is_zero() {
            return 1.0;
        }
        let elapsed = now.saturating_duration_since(self.start);
        (elapsed.as_secs_f32() / self.duration.as_secs_f32()).min(1.0)
    }

    fn value(&self, now: Instant) -> f32 {
        let left = 1.0 - self.progress(now);
        self.to + (self.from - self.to) * left.powi(3)
    }
}

impl Motion {
    pub fn new() -> Self {
        Self {
            now: Instant::now(),
            enabled: true,
            moving: false,
            wake: None,
            tracks: HashMap::new(),
        }
    }

    pub fn begin(&mut self, now: Instant, enabled: bool) {
        self.now = now;
        self.enabled = enabled;
        self.moving = false;
        self.wake = None;
    }

    /// Forgets what was not drawn. True while something still moves.
    pub fn end(&mut self) -> bool {
        self.tracks
            .retain(|_, track| std::mem::take(&mut track.used));
        self.moving
    }

    pub fn wake(&self) -> Option<Instant> {
        self.wake
    }

    /// True once `delay` has passed since `start`. Until then it asks for a frame at that moment.
    pub fn reached(&mut self, start: Instant, delay: Duration) -> bool {
        let at = start + delay;
        if self.now >= at {
            return true;
        }
        self.wake = Some(self.wake.map_or(at, |wake| wake.min(at)));
        false
    }

    /// The value on its way to `target`. A value nobody asked for in the last frame starts at
    /// `initial`.
    pub fn value(&mut self, key: (Id, u8), target: f32, initial: f32, millis: u64) -> f32 {
        let now = self.now;
        let track = self.tracks.entry(key).or_insert(Track {
            from: initial,
            to: initial,
            start: now,
            duration: Duration::ZERO,
            used: true,
        });
        track.used = true;
        if track.to != target {
            track.from = track.value(now);
            track.to = target;
            track.start = now;
            track.duration = Duration::from_millis(millis);
        }
        if !self.enabled {
            // Also ends what was already on its way.
            track.duration = Duration::ZERO;
        }
        self.moving |= track.progress(now) < 1.0;
        track.value(now)
    }

    /// Makes the next `value` start at its `initial` again.
    pub fn restart(&mut self, key: (Id, u8)) {
        self.tracks.remove(&key);
    }
}

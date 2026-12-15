//! The viewer settings the capture reads while it runs: how fast the wheel scrolls and whether
//! the system shortcuts are captured in fullscreen. The settings screen changes them from another
//! thread, so they sit in shared atomics.

use std::sync::{
    atomic::{AtomicBool, AtomicU32, Ordering},
    Arc,
};

#[derive(Clone, Debug)]
pub struct InputPrefs {
    /// The wheel factor, as `f32` bits.
    scroll: Arc<AtomicU32>,
    keyboard_lock: Arc<AtomicBool>,
}

impl Default for InputPrefs {
    fn default() -> Self {
        Self {
            scroll: Arc::new(AtomicU32::new(1.0f32.to_bits())),
            keyboard_lock: Arc::new(AtomicBool::new(true)),
        }
    }
}

impl InputPrefs {
    pub fn set_scroll(&self, factor: f64) {
        self.scroll
            .store((factor as f32).to_bits(), Ordering::Relaxed);
    }

    pub fn scroll(&self) -> f64 {
        f64::from(f32::from_bits(self.scroll.load(Ordering::Relaxed)))
    }

    pub fn set_keyboard_lock(&self, on: bool) {
        self.keyboard_lock.store(on, Ordering::Relaxed);
    }

    pub fn keyboard_lock(&self) -> bool {
        self.keyboard_lock.load(Ordering::Relaxed)
    }
}

/// Wheel distance times the scroll factor, with the fraction carried to the next event so a slow
/// factor loses no distance (the web viewer multiplies the wheel deltas the same way).
#[derive(Debug, Default)]
pub struct WheelScale {
    carry: [f64; 4],
}

impl WheelScale {
    /// `delta` is WHEEL_DELTA units on motion axis `axis`.
    pub fn scale(&mut self, prefs: &InputPrefs, axis: usize, delta: i32) -> i32 {
        let total = self.carry[axis] + f64::from(delta) * prefs.scroll();
        let whole = total.trunc();
        self.carry[axis] = total - whole;
        whole as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slow_wheel_keeps_the_fractions_and_a_fast_one_multiplies() {
        let prefs = InputPrefs::default();
        let mut wheel = WheelScale::default();
        assert_eq!(wheel.scale(&prefs, 3, 120), 120);
        prefs.set_scroll(0.5);
        // 30 units at half speed: 15 now, nothing lost over repeated events.
        let total: i32 = (0..7).map(|_| wheel.scale(&prefs, 3, 15)).sum();
        assert_eq!(total, 52);
        prefs.set_scroll(2.0);
        assert_eq!(wheel.scale(&prefs, 3, 120), 240);
    }
}

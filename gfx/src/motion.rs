//! Interface animation: menu entrance and button response. Visual state only.

use std::cell::RefCell;
use std::collections::HashMap;

/// Seconds a menu takes to appear.
const APPEAR: f64 = 0.22;

/// Ease out: fast at first, slow at the end.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t) * (1.0 - t) * (1.0 - t)
}

/// Brings `value` near `target` without passing it, whatever the frame duration.
pub fn approach(value: f32, target: f32, dt: f32) -> f32 {
    value + (target - value) * (dt * 16.0).clamp(0.0, 1.0)
}

thread_local! {
    static SHOWN: RefCell<(String, f64)> = Default::default();
    static GLOW: RefCell<HashMap<(i32, i32), f32>> = Default::default();
}

/// Progress (0 to 1) of the appearance of what `key` identifies; restarts when it changes.
pub fn appear(key: &str, now: f64) -> f32 {
    SHOWN.with(|s| {
        let mut s = s.borrow_mut();
        if s.0 != key {
            *s = (key.to_string(), now);
        }
        ease(((now - s.1) / APPEAR) as f32)
    })
}

/// How highlighted (0 to 1) the button at `at` is.
pub fn glow(at: (f32, f32), selected: bool, dt: f32) -> f32 {
    GLOW.with(|g| {
        let mut g = g.borrow_mut();
        let value = g.entry((at.0.round() as i32, at.1.round() as i32)).or_insert(0.0);
        *value = approach(*value, if selected { 1.0 } else { 0.0 }, dt);
        *value
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn animation_arrives_without_overshooting() {
        assert_eq!((ease(0.0), ease(1.0), ease(9.0)), (0.0, 1.0, 1.0));
        assert_eq!(approach(0.0, 1.0, 10.0), 1.0);
        assert!(appear("a", 1.0) < 0.01 && appear("a", 2.0) == 1.0);
        assert!(appear("b", 2.0) < 0.01, "otro menú vuelve a entrar");
    }
}

//! Virtual stage of 1280×720 scaled (with black bars) to any window.
//! The whole interface layout is in virtual coordinates.

pub const VIRTUAL_W: f32 = 1280.0;
pub const VIRTUAL_H: f32 = 720.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stage {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Stage {
    /// Biggest 16:9 rectangle centered inside the screen.
    pub fn fit(screen_w: f32, screen_h: f32) -> Stage {
        let scale = (screen_w / VIRTUAL_W).min(screen_h / VIRTUAL_H).max(0.01);
        let w = VIRTUAL_W * scale;
        let h = VIRTUAL_H * scale;
        Stage { x: (screen_w - w) / 2.0, y: (screen_h - h) / 2.0, w, h }
    }

    pub fn scale(&self) -> f32 {
        self.w / VIRTUAL_W
    }

    /// Coordenada X virtual → pantalla.
    pub fn sx(&self, v: f32) -> f32 {
        self.x + v * self.scale()
    }

    /// Coordenada Y virtual → pantalla.
    pub fn sy(&self, v: f32) -> f32 {
        self.y + v * self.scale()
    }

    /// Longitud virtual → pantalla.
    pub fn sz(&self, v: f32) -> f32 {
        v * self.scale()
    }
}

/// Rectangle (x, y, width, height) in virtual coordinates.
pub type VRect = (f32, f32, f32, f32);

/// Rectangles of the buttons of a menu with `n` options, centered vertically in the area
/// above the text box. With many options the buttons are lower and closer so
/// they all fit.
#[cfg(test)]
pub fn menu_rects(n: usize) -> Vec<VRect> {
    // Below 466 starts the label with the character name (and the text box).
    rects_between(n, 20.0, 466.0)
}

/// Like [`menu_rects`], leaving free a text box of another height.
pub fn menu_rects_for(n: usize, textbox_height: f32) -> Vec<VRect> {
    rects_between(n, 20.0, 666.0 - textbox_height)
}

/// Buttons of the application screens (below the title and above the warnings).
pub fn screen_rects(n: usize) -> Vec<VRect> {
    rects_between(n, 160.0, 650.0)
}

fn rects_between(n: usize, min_y: f32, max_y: f32) -> Vec<VRect> {
    const W: f32 = 760.0;
    let gap = if n <= 6 { 16.0 } else { 8.0 };
    let gaps = n.saturating_sub(1) as f32 * gap;
    let h = if n == 0 { 56.0 } else { ((max_y - min_y - gaps) / n as f32).clamp(20.0, 56.0) };
    let total = n as f32 * h + gaps;
    let top = ((min_y + max_y - total) / 2.0).max(min_y);
    (0..n).map(|i| ((VIRTUAL_W - W) / 2.0, top + i as f32 * (h + gap), W, h)).collect()
}

/// The "Back" button of the history.
pub fn history_back_rect() -> VRect {
    ((VIRTUAL_W - 260.0) / 2.0, 642.0, 260.0, 50.0)
}

pub fn contains(r: VRect, px: f32, py: f32) -> bool {
    px >= r.0 && px <= r.0 + r.2 && py >= r.1 && py <= r.1 + r.3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_16_9_fills_all() {
        let s = Stage::fit(1920.0, 1080.0);
        assert_eq!((s.x, s.y, s.w, s.h), (0.0, 0.0, 1920.0, 1080.0));
        assert_eq!(s.scale(), 1.5);
    }

    #[test]
    fn wide_window_leaves_side_bars() {
        let s = Stage::fit(2000.0, 720.0);
        assert_eq!(s.h, 720.0);
        assert_eq!(s.w, 1280.0);
        assert_eq!(s.x, 360.0);
        assert_eq!(s.y, 0.0);
    }

    #[test]
    fn tall_window_leaves_bars_top_and_bottom() {
        let s = Stage::fit(640.0, 1000.0);
        assert_eq!(s.w, 640.0);
        assert_eq!(s.h, 360.0);
        assert_eq!(s.y, 320.0);
    }

    #[test]
    fn menu_buttons_fit_above_the_text_box() {
        for n in 1..=14 {
            let rs = menu_rects(n);
            assert_eq!(rs.len(), n);
            let last = rs.last().unwrap();
            assert!(last.1 + last.3 <= 470.0, "n={n}");
            assert!(rs[0].1 >= 20.0 && rs.iter().all(|r| r.3 >= 20.0), "n={n}");
        }
    }

    #[test]
    fn few_buttons_keep_normal_size() {
        assert!(menu_rects(3).iter().all(|r| r.3 == 56.0));
        assert!(menu_rects(12).iter().all(|r| r.3 < 56.0));
    }

    #[test]
    fn contains_includes_edges() {
        assert!(contains((10.0, 10.0, 20.0, 20.0), 10.0, 30.0));
        assert!(!contains((10.0, 10.0, 20.0, 20.0), 31.0, 20.0));
    }
}

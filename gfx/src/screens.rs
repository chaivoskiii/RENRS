//! Layout of screens (`screen`): from a [`View`] to rectangles in virtual coordinates
//! (1280×720). Does not depend on macroquad: text is measured with a function given by the caller.

use crate::layout::{VRect, VIRTUAL_H, VIRTUAL_W};
use renrs::richtext;
use renrs::screen::{Action, Kind, View};

const TEXT_SIZE: f32 = 26.0;
const BUTTON_PAD: (f32, f32) = (22.0, 9.0);
const FRAME_PAD: f32 = 16.0;
const SPACING: f32 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ItemKind {
    Frame,
    Text,
    Button,
    Image,
    Bar,
    /// The dialogue text and the name of the speaker (`screen say`).
    What,
    Who,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub kind: ItemKind,
    pub rect: VRect,
    /// Text without tags.
    pub text: String,
    pub size: f32,
    pub color: Option<String>,
    /// Position between the screen buttons (for `actions` and the cursor).
    pub button: Option<usize>,
    /// Background image (frame), the shown one (`add`) or the idle one (`imagebutton`).
    pub image: Option<String>,
    /// Image of an `imagebutton` when pointed at.
    pub hover: Option<String>,
    /// Filled part of a bar.
    pub value: f32,
    /// `size` given in the script.
    pub own_size: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct Laid {
    pub items: Vec<Item>,
    /// Actions of each button, in order of appearance.
    pub actions: Vec<Vec<Action>>,
}

impl Laid {
    #[cfg(test)]
    pub fn button_rect(&self, i: usize) -> Option<VRect> {
        self.items.iter().find(|it| it.button == Some(i)).map(|it| it.rect)
    }

    pub fn button_at(&self, x: f32, y: f32) -> Option<usize> {
        self.items.iter().rev().find(|it| it.button.is_some() && crate::layout::contains(it.rect, x, y))?.button
    }
}

type Measure<'a> = &'a dyn Fn(&str, f32) -> f32;
/// Natural size of an image in virtual units.
type ImageSize<'a> = &'a dyn Fn(&str) -> (f32, f32);

fn size_of(v: &View) -> f32 {
    v.style.size.unwrap_or(TEXT_SIZE)
}

fn line_h(size: f32) -> f32 {
    size * 1.3
}

/// Natural size of an element.
fn natural(v: &View, m: Measure, img: ImageSize) -> (f32, f32) {
    let (w, h) = match v.kind {
        Kind::Text => (m(&richtext::plain(&v.text), size_of(v)), line_h(size_of(v))),
        Kind::Button => {
            (m(&richtext::plain(&v.text), size_of(v)) + 2.0 * BUTTON_PAD.0, line_h(size_of(v)) + 2.0 * BUTTON_PAD.1)
        }
        Kind::Null => (0.0, 0.0),
        Kind::Image => img(&v.text),
        Kind::ImageButton => img(v.style.idle.as_deref().unwrap_or_default()),
        Kind::Bar => (300.0, 24.0),
        Kind::What => (940.0, 130.0),
        Kind::Who => (300.0, line_h(size_of(v))),
        Kind::Vbox | Kind::Frame => {
            let sp = v.style.spacing.unwrap_or(SPACING);
            let kids: Vec<(f32, f32)> = v.children.iter().map(|c| natural(c, m, img)).collect();
            let gaps = kids.len().saturating_sub(1) as f32 * sp;
            let pad = if v.kind == Kind::Frame { 2.0 * FRAME_PAD } else { 0.0 };
            (kids.iter().map(|k| k.0).fold(0.0, f32::max) + pad, kids.iter().map(|k| k.1).sum::<f32>() + gaps + pad)
        }
        Kind::Hbox => {
            let sp = v.style.spacing.unwrap_or(SPACING);
            let kids: Vec<(f32, f32)> = v.children.iter().map(|c| natural(c, m, img)).collect();
            let gaps = kids.len().saturating_sub(1) as f32 * sp;
            (kids.iter().map(|k| k.0).sum::<f32>() + gaps, kids.iter().map(|k| k.1).fold(0.0, f32::max))
        }
    };
    (v.style.width.unwrap_or(w), v.style.height.unwrap_or(h))
}

/// A coordinate inside a gap `[start, start + len]`: `align` shares the free space
/// and `pos` is a pixel (or a fraction of the gap if between -1 and 1).
fn along(start: f32, len: f32, size: f32, align: Option<f32>, pos: Option<f32>) -> f32 {
    match (align, pos) {
        (Some(a), _) => start + (len - size) * a,
        (None, Some(p)) if p.abs() <= 1.0 => start + len * p,
        (None, Some(p)) => start + p,
        (None, None) => start,
    }
}

fn place(v: &View, slot: VRect, size: (f32, f32)) -> VRect {
    let (sx, sy, sw, sh) = slot;
    let s = &v.style;
    (along(sx, sw, size.0, s.xalign, s.xpos), along(sy, sh, size.1, s.yalign, s.ypos), size.0, size.1)
}

fn push(v: &View, rect: VRect, m: Measure, img: ImageSize, out: &mut Laid) {
    let text = richtext::plain(&v.text);
    let size = size_of(v);
    let item = |kind: ItemKind| Item {
        kind,
        rect,
        text: text.clone(),
        size,
        color: v.style.color.clone(),
        button: None,
        image: None,
        hover: None,
        value: v.value,
        own_size: v.style.size,
    };
    match v.kind {
        Kind::Text => out.items.push(item(ItemKind::Text)),
        Kind::Button | Kind::ImageButton => {
            let mut b = item(ItemKind::Button);
            b.button = Some(out.actions.len());
            b.image = v.style.idle.clone();
            b.hover = v.style.hover.clone();
            out.items.push(b);
            out.actions.push(v.actions.clone());
        }
        Kind::Image => out.items.push(Item { image: Some(v.text.clone()), ..item(ItemKind::Image) }),
        Kind::Bar => out.items.push(item(ItemKind::Bar)),
        Kind::What => out.items.push(item(ItemKind::What)),
        Kind::Who => out.items.push(item(ItemKind::Who)),
        Kind::Null => {}
        Kind::Vbox | Kind::Frame | Kind::Hbox => {
            let pad = if v.kind == Kind::Frame { FRAME_PAD } else { 0.0 };
            if v.kind == Kind::Frame {
                out.items.push(Item { image: v.style.background.clone(), ..item(ItemKind::Frame) });
            }
            let sp = v.style.spacing.unwrap_or(SPACING);
            let (inner_x, inner_y) = (rect.0 + pad, rect.1 + pad);
            let (inner_w, inner_h) = (rect.2 - 2.0 * pad, rect.3 - 2.0 * pad);
            let mut cursor = 0.0;
            for c in &v.children {
                let n = natural(c, m, img);
                if v.kind == Kind::Hbox {
                    let r = place(c, (inner_x + cursor, inner_y, n.0, inner_h), n);
                    push(c, r, m, img, out);
                    cursor += n.0 + sp;
                } else {
                    let r = place(c, (inner_x, inner_y + cursor, inner_w, n.1), n);
                    push(c, r, m, img, out);
                    cursor += n.1 + sp;
                }
            }
        }
    }
}

/// Lays out a screen. Its top level elements are placed each on their own
/// over the whole stage (`xalign`, `yalign`, `xpos`, `ypos`), like the Ren'Py screen layer.
pub fn layout(root: &View, m: Measure, img: ImageSize) -> Laid {
    let mut out = Laid::default();
    for c in &root.children {
        let n = natural(c, m, img);
        let r = place(c, (0.0, 0.0, VIRTUAL_W, VIRTUAL_H), n);
        push(c, r, m, img, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use renrs::Engine;

    /// Each character measures half its size.
    fn measure(s: &str, size: f32) -> f32 {
        s.chars().count() as f32 * size / 2.0
    }

    fn laid(src: &str) -> Laid {
        let e = Engine::from_source(src).unwrap();
        layout(&e.screen_view("s").unwrap(), &measure, &|_| (64.0, 32.0))
    }

    #[test]
    fn frame_top_right_with_text_and_button() {
        let l = laid(
            "screen s:\n    frame:\n        xalign 1.0\n        yalign 0.0\n        vbox:\n            text \"abcd\"\n            textbutton \"ok\" action Return()\nlabel start:\n    return\n",
        );
        let frame = &l.items[0];
        assert_eq!(frame.kind, ItemKind::Frame);
        // The button is the widest: 2 letters * 13 + 2 * 22 = 70; the text: 4 * 13 = 52.
        assert_eq!(frame.rect.2, 70.0 + 32.0);
        assert_eq!(frame.rect.0 + frame.rect.2, VIRTUAL_W);
        assert_eq!(frame.rect.1, 0.0);
        let text = &l.items[1];
        let button = &l.items[2];
        assert_eq!((text.rect.0, text.rect.1), (frame.rect.0 + FRAME_PAD, FRAME_PAD));
        assert_eq!(button.rect.1, FRAME_PAD + 26.0 * 1.3 + SPACING);
        assert_eq!(l.button_at(button.rect.0 + 1.0, button.rect.1 + 1.0), Some(0));
        assert_eq!(l.button_at(1.0, 700.0), None);
        assert_eq!(l.actions.len(), 1);
    }

    #[test]
    fn xalign_in_vbox_shares_width_and_hbox_makes_a_row() {
        let l = laid(
            "screen s:\n    vbox:\n        xpos 100\n        text \"abcdefgh\"\n        text \"ab\" xalign 1.0\n        hbox:\n            spacing 10\n            textbutton \"a\" action Return()\n            textbutton \"b\" action Return()\nlabel start:\n    return\n",
        );
        let long = &l.items[0].rect;
        let short = &l.items[1].rect;
        assert_eq!(long.0, 100.0);
        // The box is as wide as the hbox (57 + 10 + 57): the short text sticks to its right edge.
        assert_eq!(short.0 + short.2, 100.0 + 124.0);
        let (a, b) = (l.button_rect(0).unwrap(), l.button_rect(1).unwrap());
        assert_eq!(b.0, a.0 + a.2 + 10.0);
        assert_eq!(a.1, b.1);
    }
}

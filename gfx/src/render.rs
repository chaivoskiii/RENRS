//! Drawing with macroquad: scene, sprites, transitions, text box and menus.

use crate::app::{App, Screen};
use crate::assets::{Art, Assets};
use crate::color::{parse_hex, placeholder_color, Rgb};
use crate::history::LogEntry;
use crate::layout::{self, Stage};
use crate::present::{Mode, Presenter, Scene, Sprite, TransKind};
use crate::screens::{self, ItemKind, Laid};
use crate::text::{fit_size, wrap, wrap_ranges};
use crate::theme::Theme;
use crate::{motion, paint};
use macroquad::prelude::*;
use renrs::atl::Pose;
use renrs::richtext::{self, Rich, Span};
use renrs::screen::{Action, View};
use renrs::Dialogue;
use std::cell::RefCell;
use std::rc::Rc;

/// The game fonts. If the bold or italic variant is missing it is simulated: bold by
/// drawing the text twice, italic by underlining it (macroquad does not slant glyphs).
pub struct Fonts {
    pub regular: Font,
    pub bold: Option<Font>,
    pub italic: Option<Font>,
    pub bold_italic: Option<Font>,
}

struct Picked<'a> {
    font: &'a Font,
    faux_bold: bool,
    underline: bool,
}

impl Fonts {
    fn pick(&self, bold: bool, italic: bool) -> Picked<'_> {
        let (font, faux_bold, underline) = match (bold, italic) {
            (false, false) => (&self.regular, false, false),
            (true, false) => match &self.bold {
                Some(f) => (f, false, false),
                None => (&self.regular, true, false),
            },
            (false, true) => match &self.italic {
                Some(f) => (f, false, false),
                None => (&self.regular, false, true),
            },
            (true, true) => match (&self.bold_italic, &self.italic, &self.bold) {
                (Some(f), _, _) => (f, false, false),
                (None, Some(f), _) => (f, true, false),
                (None, None, Some(f)) => (f, false, true),
                _ => (&self.regular, true, true),
            },
        };
        Picked { font, faux_bold, underline }
    }
}

fn col(c: Rgb, a: f32) -> Color {
    Color::new(f32::from(c.0) / 255.0, f32::from(c.1) / 255.0, f32::from(c.2) / 255.0, a)
}

/// macroquad creates a glyph atlas for each different font size. If the exact size was
/// used, resizing the window would create hundreds of atlases; so there are only about ten
/// base sizes and the rest is done with `font_scale` (always near 1).
const BASE_SIZES: [f32; 10] = [12.0, 16.0, 20.0, 24.0, 28.0, 32.0, 40.0, 48.0, 64.0, 96.0];

fn snap(size: f32) -> (u16, f32) {
    let size = size.max(1.0);
    let base = BASE_SIZES
        .iter()
        .copied()
        .min_by(|a, b| (a / size).ln().abs().total_cmp(&(b / size).ln().abs()))
        .unwrap_or(32.0);
    (base as u16, size / base)
}

fn put(font: &Font, s: &str, x: f32, y: f32, size: f32, color: Color) {
    let (base, scale) = snap(size);
    draw_text_ex(
        s,
        x,
        y,
        TextParams { font: Some(font), font_size: base, font_scale: scale, color, ..Default::default() },
    );
}

fn width(font: &Font, s: &str, size: f32) -> f32 {
    let (base, scale) = snap(size);
    measure_text(s, Some(font), base, scale).width
}

fn put_centered(font: &Font, s: &str, cx: f32, y: f32, size: f32, color: Color) {
    put(font, s, cx - width(font, s, size) / 2.0, y, size, color);
}

pub fn draw(app: &App, assets: &mut Assets, fonts: &Fonts, st: &Stage, mouse: (f32, f32)) {
    clear_background(BLACK);
    let theme = app.presenter.theme();
    match app.screen {
        Screen::Picture(i) => {
            let scene = Scene { bg: app.gallery().get(i).cloned(), sprites: Vec::new(), nvl: Vec::new() };
            draw_scene(&app.presenter, assets, fonts, st, &scene, 1.0);
        }
        Screen::Gallery(_) => draw_main_background(assets, fonts, st, &app.presenter, &theme),
        Screen::Main => draw_main_background(assets, fonts, st, &app.presenter, &theme),
        _ => {
            let layers = screen_layers(&app.presenter, assets, fonts, app.screen == Screen::Playing);
            let custom = [Role::Say, Role::Choice].map(|r| layers.iter().any(|l| l.role == r));
            draw_game(&app.presenter, assets, fonts, st, &theme, app.screen == Screen::Playing, custom);
            // Only highlighted by the mouse while playing (under a menu they do not react).
            let pointer = (app.screen == Screen::Playing).then_some(mouse);
            let dialogue = spoken(&app.presenter);
            draw_screens(&layers, assets, fonts, st, &theme, pointer, dialogue);
            // The small "continue" triangle, in the corner of `text what`.
            if let Some((_, _, true)) = dialogue {
                let what = layers.iter().filter(|l| l.role == Role::Say).flat_map(|l| &l.laid.items);
                if let Some(it) = what.into_iter().find(|i| i.kind == ItemKind::What) {
                    let (x, y) = (it.rect.0 + it.rect.2 - 12.0, it.rect.1 + it.rect.3 - 12.0);
                    draw_indicator(st, &theme, x, y, app.presenter.clock);
                }
            }
        }
    }
    // Covers what shows through the black bars (sprites entering or leaving).
    let (sw, sh) = (screen_width(), screen_height());
    draw_rectangle(0.0, 0.0, st.x, sh, BLACK);
    draw_rectangle(st.x + st.w, 0.0, sw - st.x - st.w, sh, BLACK);
    draw_rectangle(0.0, 0.0, sw, st.y, BLACK);
    draw_rectangle(0.0, st.y + st.h, sw, sh - st.y - st.h, BLACK);
    if let Screen::Picture(_) = app.screen {
        draw_button(assets, &fonts.regular, st, &theme, picture_back_rect(st), "Back", true, true);
    } else if app.screen != Screen::Playing {
        match main_menu_layer(app, assets, fonts) {
            Some(layer) => draw_screens(&[layer], assets, fonts, st, &theme, Some(mouse), None),
            None => draw_screen(app, assets, &fonts.regular, st, &theme),
        }
    }
    if let Some((msg, _)) = &app.notice {
        let size = st.sz(22.0);
        let w = width(&fonts.regular, msg, size) + st.sz(32.0);
        draw_rectangle(st.sx(16.0), st.sy(668.0), w, st.sz(38.0), Color::new(0.0, 0.0, 0.0, 0.9));
        put(&fonts.regular, msg, st.sx(32.0), st.sy(694.0), size, WHITE);
    }
}

fn draw_main_background(assets: &mut Assets, fonts: &Fonts, st: &Stage, p: &Presenter, theme: &Theme) {
    if assets.has("main_menu") {
        let scene = Scene { bg: Some("main_menu".into()), sprites: Vec::new(), nvl: Vec::new() };
        draw_scene(p, assets, fonts, st, &scene, 1.0);
    } else {
        let base = col(theme.background_color, 1.0);
        paint::fill((st.x, st.y, st.w, st.h), 0.0, paint::shade(base, 0.14), paint::shade(base, -0.45));
    }
}

fn draw_screen(app: &App, assets: &mut Assets, font: &Font, st: &Stage, theme: &Theme) {
    let appeared = motion::appear(app.heading(), get_time());
    let shade = if app.screen == Screen::Main { 0.25 } else { 0.78 * appeared };
    draw_rectangle(st.x, st.y, st.w, st.h, Color::new(0.0, 0.0, 0.0, shade));
    // Outside the main menu the background is darkened: the title is white.
    let title = if app.screen == Screen::Main { col(theme.title_color, 1.0) } else { WHITE };
    // Title with shadow and an accent line below.
    let (cx, size) = (st.x + st.w / 2.0, st.sz(if app.screen == Screen::Main { 64.0 } else { 46.0 }));
    let y = st.sy(112.0) - st.sz(12.0) * (1.0 - appeared);
    put_centered(
        font,
        app.heading(),
        cx + st.sz(2.0),
        y + st.sz(3.0),
        size,
        Color::new(0.0, 0.0, 0.0, 0.45 * appeared),
    );
    put_centered(font, app.heading(), cx, y, size, Color { a: appeared, ..title });
    let line = (cx - st.sz(70.0) * appeared, y + st.sz(27.0), st.sz(140.0) * appeared, st.sz(4.0));
    paint::fill(line, line.3 / 2.0, col(theme.accent_color, 1.0), col(theme.accent_color, 1.0));
    if app.screen == Screen::History {
        draw_history(app, font, st, theme);
        draw_button(assets, font, st, theme, history_back_rect(st), "Back", true, true);
        return;
    }
    let buttons = app.buttons();
    for (i, (rect, (label, action))) in app_screen_rects(st, buttons.len()).into_iter().zip(&buttons).enumerate() {
        // Each button enters a bit after the previous one.
        let t = (appeared * 1.6 - i as f32 * 0.1).clamp(0.0, 1.0);
        let slid = (rect.0, rect.1 + st.sz(18.0) * (1.0 - t), rect.2, rect.3);
        if t > 0.05 {
            draw_button(assets, font, st, theme, slid, label, i == app.cursor, action.is_some());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_game(
    p: &Presenter,
    assets: &mut Assets,
    fonts: &Fonts,
    st: &Stage,
    theme: &Theme,
    playing: bool,
    custom: [bool; 2],
) {
    match p.transition() {
        Some(t) => {
            let prog = t.progress();
            match t.kind {
                TransKind::Dissolve => {
                    draw_scene(p, assets, fonts, st, &t.from, 1.0);
                    draw_scene(p, assets, fonts, st, p.scene(), prog);
                }
                TransKind::Fade => {
                    // First half: the old scene gets dark; second: the new one gets clear.
                    let (scene, black) =
                        if prog < 0.5 { (&t.from, prog * 2.0) } else { (p.scene(), (1.0 - prog) * 2.0) };
                    draw_scene(p, assets, fonts, st, scene, 1.0);
                    draw_rectangle(st.x, st.y, st.w, st.h, Color::new(0.0, 0.0, 0.0, black));
                }
                TransKind::Move | TransKind::MoveIn(_) | TransKind::MoveOut(_) => {
                    let ease = prog * prog * (3.0 - 2.0 * prog);
                    draw_bg(assets, fonts, st, &t.from, 1.0);
                    draw_bg(assets, fonts, st, p.scene(), prog);
                    for (from, to) in t.moves(p.scene()) {
                        let pose = Pose::lerp(p.pose(&from), p.pose(&to), ease);
                        draw_sprite(assets, fonts, st, &to, pose, 1.0);
                    }
                }
            }
        }
        None => draw_scene(p, assets, fonts, st, p.scene(), 1.0),
    }
    draw_ui(p, assets, fonts, st, theme, playing, custom);
}

fn draw_scene(p: &Presenter, assets: &mut Assets, fonts: &Fonts, st: &Stage, scene: &Scene, alpha: f32) {
    draw_bg(assets, fonts, st, scene, alpha);
    for sp in &scene.sprites {
        draw_sprite(assets, fonts, st, sp, p.pose(sp), alpha);
    }
}

fn draw_bg(assets: &mut Assets, fonts: &Fonts, st: &Stage, scene: &Scene, alpha: f32) {
    let font = &fonts.regular;
    if let Some(bg) = &scene.bg {
        match assets.get(bg) {
            Art::Tex(t) => draw_texture_ex(
                t,
                st.x,
                st.y,
                Color::new(1.0, 1.0, 1.0, alpha),
                DrawTextureParams { dest_size: Some(vec2(st.w, st.h)), ..Default::default() },
            ),
            Art::Solid(c) => draw_rectangle(st.x, st.y, st.w, st.h, col(*c, alpha)),
            Art::Missing => {
                draw_rectangle(st.x, st.y, st.w, st.h, col(placeholder_color(bg), alpha));
                let white = Color::new(1.0, 1.0, 1.0, alpha * 0.85);
                put_centered(font, bg, st.x + st.w / 2.0, st.sy(330.0), st.sz(44.0), white);
                let dim = Color::new(1.0, 1.0, 1.0, alpha * 0.45);
                put_centered(font, "(image not found)", st.x + st.w / 2.0, st.sy(372.0), st.sz(22.0), dim);
            }
        }
    }
}

/// Draws a sprite in the given pose (position, offset, zoom, rotation and transparency).
fn draw_sprite(assets: &mut Assets, fonts: &Fonts, st: &Stage, sp: &Sprite, pose: Pose, alpha: f32) {
    let font = &fonts.regular;
    let art = assets.get(&sp.key);
    let (w, h) = match art {
        // Images are expected to be made for the 1280×720 stage.
        Art::Tex(t) => {
            let (mut w, mut h) = (st.sz(t.width()), st.sz(t.height()));
            let max_h = st.h * 0.96;
            if h > max_h {
                w *= max_h / h;
                h = max_h;
            }
            (w, h)
        }
        _ => (st.sz(300.0), st.sz(520.0)),
    };
    let (w, h) = (w * pose.zoom, h * pose.zoom);
    let x = st.x + pose.x.place(st.w, w, st.scale()) + st.sz(pose.xoffset);
    let y = st.y + pose.y.place(st.h, h, st.scale()) + st.sz(pose.yoffset);
    let alpha = alpha * pose.alpha.clamp(0.0, 1.0);
    let rot = pose.rotate.to_radians();
    let rect = |color: Color| {
        draw_rectangle_ex(
            x + w / 2.0,
            y + h / 2.0,
            w,
            h,
            DrawRectangleParams { offset: vec2(0.5, 0.5), rotation: rot, color },
        )
    };
    match art {
        Art::Tex(t) => draw_texture_ex(
            t,
            x,
            y,
            Color::new(1.0, 1.0, 1.0, alpha),
            DrawTextureParams { dest_size: Some(vec2(w, h)), rotation: rot, ..Default::default() },
        ),
        Art::Solid(c) => rect(col(*c, alpha)),
        Art::Missing => {
            rect(col(placeholder_color(&sp.key), alpha * 0.9));
            if rot == 0.0 {
                draw_rectangle_lines(x, y, w, h, st.sz(3.0), Color::new(1.0, 1.0, 1.0, alpha * 0.5));
            }
            let white = Color::new(1.0, 1.0, 1.0, alpha * 0.9);
            put_centered(font, &sp.key, x + w / 2.0, y + h / 2.0, st.sz(26.0), white);
        }
    }
}

// ───────────────────────── Pantallas (`screen`) ─────────────────────────

/// Which part of the interface a layer is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Role {
    Say,
    Choice,
    Shown,
}

/// A screen already laid out, with its button highlighted by the keyboard.
pub struct Layer {
    pub role: Role,
    pub laid: Laid,
    pub cursor: Option<usize>,
}

fn lay_out(view: &View, assets: &mut Assets, fonts: &Fonts) -> Laid {
    let measure = |s: &str, size: f32| width(&fonts.regular, s, size);
    let assets = RefCell::new(assets);
    // Images measure their pixels (the stage is 1280×720); if missing, a visible gap.
    let image = |spec: &str| match art(&mut assets.borrow_mut(), spec) {
        Art::Tex(t) => (t.width(), t.height()),
        _ => (200.0, 120.0),
    };
    screens::layout(view, &measure, &image)
}

/// Image by name (`"cara feliz"`) or by path (`"gui/panel.png"`).
fn art<'a>(assets: &'a mut Assets, spec: &str) -> &'a Art {
    if spec.contains(['.', '/']) {
        assets.get_file(spec)
    } else {
        assets.get(spec)
    }
}

/// Button of the layer that chooses option `i`.
fn choice_button(laid: &Laid, i: usize) -> Option<usize> {
    laid.actions.iter().position(|a| a.contains(&Action::Choose(i)))
}

/// The project `screen say`, if there is dialogue and the screen shows `text what`.
fn say_layer(p: &Presenter, assets: &mut Assets, fonts: &Fonts) -> Option<Layer> {
    if !matches!(p.mode(), Mode::Say { .. } | Mode::Menu { prompt: Some(_), .. })
        || matches!(p.mode(), Mode::Say { d, .. } if d.nvl)
    {
        return None;
    }
    let laid = lay_out(&p.standard_view("say")?, assets, fonts);
    laid.items.iter().any(|i| i.kind == ItemKind::What).then_some(Layer { role: Role::Say, laid, cursor: None })
}

/// The project `screen choice`, if it has a button for each option (if not, you would get stuck).
fn choice_layer(p: &Presenter, assets: &mut Assets, fonts: &Fonts) -> Option<Layer> {
    let Mode::Menu { options, cursor, .. } = p.mode() else { return None };
    let laid = lay_out(&p.choice_view()?, assets, fonts);
    if !(0..options.len()).all(|i| choice_button(&laid, i).is_some()) {
        return None;
    }
    let cursor = choice_button(&laid, *cursor);
    Some(Layer { role: Role::Choice, laid, cursor })
}

/// Screen rectangles of each option when the project uses its own `screen choice`.
pub fn choice_rects(layers: &[Layer], st: &Stage, n: usize) -> Option<Vec<(f32, f32, f32, f32)>> {
    let layer = layers.iter().find(|l| l.role == Role::Choice)?;
    (0..n)
        .map(|i| {
            let button = choice_button(&layer.laid, i)?;
            let r = layer.laid.items.iter().find(|it| it.button == Some(button))?.rect;
            Some((st.sx(r.0), st.sy(r.1), st.sz(r.2), st.sz(r.3)))
        })
        .collect()
}

/// Lays out all screens: own dialogue and options, and visible screens. Used by
/// drawing and input (virtual rectangles: turned into screen ones with `Stage`).
pub fn screen_layers(p: &Presenter, assets: &mut Assets, fonts: &Fonts, playing: bool) -> Vec<Layer> {
    let called = match p.mode() {
        Mode::Screen { name, .. } => Some(name.as_str()),
        _ => None,
    };
    let mut layers: Vec<Layer> = say_layer(p, assets, fonts).into_iter().collect();
    if playing {
        layers.extend(choice_layer(p, assets, fonts));
    }
    for (name, view) in p.views() {
        let cursor = (called == Some(name.as_str())).then_some(p.screen_cursor);
        layers.push(Layer { role: Role::Shown, laid: lay_out(view, assets, fonts), cursor });
    }
    layers
}

/// Buttons of the own main menu (`screen main_menu`) on screen, in the order of their actions.
pub fn main_menu_layer(app: &App, assets: &mut Assets, fonts: &Fonts) -> Option<Layer> {
    if app.screen != Screen::Main || !app.custom_main_menu() {
        return None;
    }
    let laid = lay_out(&app.presenter.standard_view("main_menu")?, assets, fonts);
    Some(Layer { role: Role::Shown, laid, cursor: Some(app.cursor) })
}

/// Rectangles of the application menu buttons.
pub fn app_rects(app: &App, assets: &mut Assets, fonts: &Fonts, st: &Stage) -> Vec<(f32, f32, f32, f32)> {
    match main_menu_layer(app, assets, fonts) {
        Some(l) => l
            .laid
            .items
            .iter()
            .filter(|i| i.button.is_some())
            .map(|i| (st.sx(i.rect.0), st.sy(i.rect.1), st.sz(i.rect.2), st.sz(i.rect.3)))
            .collect(),
        None if app.screen == Screen::History => vec![history_back_rect(st)],
        None if matches!(app.screen, Screen::Picture(_)) => vec![picture_back_rect(st)],
        None => app_screen_rects(st, app.buttons().len()),
    }
}

/// Button under the mouse (screen coordinates): (layer, button). The top layer wins.
pub fn screen_hit(layers: &[Layer], st: &Stage, mouse: (f32, f32)) -> Option<(usize, usize)> {
    let (vx, vy) = ((mouse.0 - st.x) / st.scale(), (mouse.1 - st.y) / st.scale());
    layers.iter().enumerate().rev().find_map(|(i, l)| l.laid.button_at(vx, vy).map(|b| (i, b)))
}

/// (dialogue, visible characters, whether complete) for `text what` / `text who`.
type Spoken<'a> = Option<(&'a Dialogue, usize, bool)>;

fn spoken(p: &Presenter) -> Spoken<'_> {
    match p.mode() {
        Mode::Say { d, shown, rich, next, wait } => {
            let n = shown.floor() as usize;
            let finished = n >= rich.visible_len() && *next >= rich.pauses.len();
            Some((d, n, finished || wait.is_some()))
        }
        Mode::Menu { prompt: Some(d), .. } => Some((d, usize::MAX, false)),
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_screens(
    layers: &[Layer],
    assets: &mut Assets,
    fonts: &Fonts,
    st: &Stage,
    theme: &Theme,
    mouse: Option<(f32, f32)>,
    dialogue: Spoken,
) {
    let font = &fonts.regular;
    let hover = mouse.and_then(|m| screen_hit(layers, st, m));
    for (li, layer) in layers.iter().enumerate() {
        for it in &layer.laid.items {
            let (x, y, w, h) = (st.sx(it.rect.0), st.sy(it.rect.1), st.sz(it.rect.2), st.sz(it.rect.3));
            let size = st.sz(it.size);
            let own = it.color.as_deref().and_then(parse_hex).map(|c| col(c, 1.0));
            let color = own.unwrap_or_else(|| col(theme.text_color, 1.0));
            match it.kind {
                ItemKind::Frame => {
                    if !draw_image(assets, it.image.as_deref(), (x, y, w, h)) {
                        surface(st, theme, (x, y, w, h), col(theme.textbox_color, theme.textbox_opacity), 0.25);
                    }
                }
                ItemKind::Image => {
                    let spec = it.image.as_deref().unwrap_or_default();
                    if !draw_image(assets, Some(spec), (x, y, w, h)) {
                        draw_rectangle(x, y, w, h, col(placeholder_color(spec), 0.9));
                        put_centered(font, spec, x + w / 2.0, y + h / 2.0, st.sz(18.0), WHITE);
                    }
                }
                ItemKind::Bar => {
                    let round = h / 2.0;
                    let back = col(theme.button_color, theme.button_opacity);
                    paint::fill((x, y, w, h), round, back, back);
                    let color = own.unwrap_or_else(|| col(theme.hover_color, 1.0));
                    if it.value > 0.0 {
                        let part = (x, y, (w * it.value).max(h.min(w)), h);
                        paint::fill(part, round, paint::shade(color, 0.25), color);
                    }
                    paint::stroke((x, y, w, h), round, st.sz(1.5), col(theme.accent_color, 0.6));
                }
                ItemKind::What | ItemKind::Who => {
                    let Some((d, shown, _)) = dialogue else { continue };
                    if it.kind == ItemKind::Who {
                        if let Some(name) = &d.who {
                            let color = d.color.as_deref().and_then(parse_hex).unwrap_or(theme.name_color);
                            let size = st.sz(it.own_size.unwrap_or(theme.name_size));
                            put(font, name, x, y + size, size, own.unwrap_or_else(|| col(color, 1.0)));
                        }
                    } else {
                        let size = it.own_size.unwrap_or(theme.text_size);
                        let area = TextArea {
                            x: it.rect.0,
                            top: it.rect.1 + size,
                            width: it.rect.2,
                            bottom: it.rect.1 + it.rect.3,
                            size,
                        };
                        let color = d.text_color.as_deref().and_then(parse_hex).unwrap_or(theme.text_color);
                        draw_rich(fonts, st, &d.text, shown, area, own.unwrap_or_else(|| col(color, 1.0)));
                    }
                }
                ItemKind::Text => put(font, &it.text, x, y + size, size, color),
                ItemKind::Button => {
                    let i = it.button;
                    let selected = i.is_some() && (layer.cursor == i || hover == i.map(|b| (li, b)));
                    if let Some(idle) = it.image.as_deref() {
                        let shown = if selected { it.hover.as_deref().unwrap_or(idle) } else { idle };
                        if !draw_image(assets, Some(shown), (x, y, w, h)) {
                            button_box(assets, st, theme, (x, y, w, h), selected);
                        } else if selected && it.hover.is_none() {
                            draw_rectangle_lines(x, y, w, h, st.sz(3.0), col(theme.accent_color, 1.0));
                        }
                        continue;
                    }
                    button_box(assets, st, theme, (x, y, w, h), selected);
                    let label = own.unwrap_or_else(|| col(theme.button_text_color, 1.0));
                    put_centered(font, &it.text, x + w / 2.0, y + h / 2.0 + size * 0.36, size, label);
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_ui(
    p: &Presenter,
    assets: &mut Assets,
    fonts: &Fonts,
    st: &Stage,
    theme: &Theme,
    playing: bool,
    [own_say, own_choice]: [bool; 2],
) {
    let font = &fonts.regular;
    match p.mode() {
        // With an own `screen say`, the layers draw the dialogue.
        Mode::Say { d, .. } if own_say && !d.nvl => {}
        Mode::Say { d, shown, rich, next, wait } => {
            let total = rich.visible_len();
            let n = shown.floor() as usize;
            let finished = n >= total && *next >= rich.pauses.len();
            if d.nvl {
                draw_nvl(p, fonts, st, theme, d, n, finished || wait.is_some());
                return;
            }
            draw_say(assets, fonts, st, theme, d, n, finished || wait.is_some(), p.clock);
        }
        Mode::Input { prompt, text, .. } => draw_input(fonts, st, theme, prompt, text, p.clock),
        Mode::Menu { prompt, options, cursor } => {
            if let Some(d) = prompt.as_ref().filter(|_| !own_say) {
                draw_say(assets, fonts, st, theme, d, usize::MAX, false, p.clock);
            }
            // Under the pause menu the options would only get in the way.
            if playing && !own_choice {
                draw_menu(assets, font, st, theme, options, *cursor);
            }
        }
        Mode::Ended => {
            draw_rectangle(st.x, st.y, st.w, st.h, Color::new(0.0, 0.0, 0.0, 0.55));
            let cx = st.x + st.w / 2.0;
            put_centered(font, "The end", cx, st.sy(350.0), st.sz(64.0), WHITE);
            put_centered(
                font,
                "Click to go back to the menu",
                cx,
                st.sy(400.0),
                st.sz(24.0),
                Color::new(1.0, 1.0, 1.0, 0.7),
            );
        }
        Mode::Error(msg) => {
            draw_rectangle(st.x, st.y, st.w, st.h, Color::new(0.25, 0.05, 0.05, 0.95));
            put(font, "Runtime error", st.sx(80.0), st.sy(120.0), st.sz(44.0), Color::new(1.0, 0.6, 0.6, 1.0));
            let size = st.sz(28.0);
            let lines = wrap(msg, st.sz(1120.0), &|s| width(font, s, size));
            for (i, l) in lines.iter().enumerate() {
                put(font, l, st.sx(80.0), st.sy(190.0) + i as f32 * st.sz(36.0), size, WHITE);
            }
            put(
                font,
                "Esc: menu · Page Up: roll back",
                st.sx(80.0),
                st.sy(660.0),
                st.sz(22.0),
                Color::new(1.0, 1.0, 1.0, 0.6),
            );
        }
        Mode::Idle | Mode::Pause { .. } | Mode::Screen { .. } => {}
    }
}

/// The `renpy.input` question and the field to write, where the dialogue box is.
fn draw_input(fonts: &Fonts, st: &Stage, theme: &Theme, prompt: &str, text: &str, clock: f32) {
    let font = &fonts.regular;
    let top = 720.0 - theme.textbox_height;
    let panel = (st.sx(90.0), st.sy(top), st.sz(1100.0), st.sz(theme.textbox_height - 14.0));
    surface(st, theme, panel, col(theme.textbox_color, theme.textbox_opacity), 0.35);
    // The field is anchored at the bottom: the question uses the rest, whatever the box height.
    let field_top = 720.0 - 102.0;
    // `top` is the baseline of the first row.
    let area =
        TextArea { x: 170.0, top: top + 40.0, width: 940.0, bottom: field_top - 6.0, size: theme.text_size.min(28.0) };
    draw_rich(fonts, st, prompt, usize::MAX, area, col(theme.text_color, 1.0));

    let field = (st.sx(170.0), st.sy(field_top), st.sz(940.0), st.sz(44.0));
    surface(st, theme, field, col(theme.namebox_color, theme.namebox_opacity), 0.8);
    // If it does not fit, the end is shown, which is where you are writing.
    let size = st.sz(26.0);
    let mut visible = text;
    while width(font, visible, size) > st.sz(900.0) {
        let mut chars = visible.chars();
        chars.next();
        visible = chars.as_str();
    }
    let color = col(theme.text_color, 1.0);
    put(font, visible, st.sx(186.0), st.sy(field_top + 31.0), size, color);
    if clock.fract() < 0.5 {
        let x = st.sx(188.0) + width(font, visible, size);
        draw_rectangle(x, st.sy(field_top + 8.0), st.sz(2.0), st.sz(28.0), color);
    }
    let dim = Color { a: 0.55, ..color };
    put(font, "Enter to accept", st.sx(170.0), st.sy(field_top + 68.0), st.sz(17.0), dim);
}

// ───────────────────────── Styled dialogue ─────────────────────────

struct LChar {
    ch: char,
    span: usize,
    /// Position of the character in the whole text (for the typewriter).
    idx: usize,
}

struct Layout {
    size: f32,
    line_h: f32,
    lines: Vec<Vec<LChar>>,
    rich: Rich,
}

/// Last layout calculated and the key (text and sizes) that made it.
type LayoutCache = Option<(String, [u32; 4], Rc<Layout>)>;

thread_local! {
    /// Layout of the last text drawn: calculated again only if text or window size change.
    static CACHE: RefCell<LayoutCache> = const { RefCell::new(None) };
}

/// Smallest size a text is reduced to so it fits in the box.
const MIN_TEXT: f32 = 18.0;
const TEXT_BOTTOM: f32 = 708.0;

/// Width of `chars[a..b]` adding each run with the font of its style.
fn measure_range(fonts: &Fonts, rich: &Rich, a: usize, b: usize, size: f32) -> f32 {
    let mut total = 0.0;
    let mut i = a;
    while i < b {
        let span = rich.chars[i].span;
        let mut run = String::new();
        let mut j = i;
        while j < b && rich.chars[j].span == span {
            run.push(rich.chars[j].ch);
            j += 1;
        }
        let sp = &rich.spans[span];
        total += width(fonts.pick(sp.bold, sp.italic).font, &run, size);
        i = j;
    }
    total
}

fn build_layout(fonts: &Fonts, st: &Stage, area: TextArea, text: &str) -> Layout {
    let rich = richtext::parse(text).unwrap_or_else(|_| Rich::plain(text));
    let chars: Vec<char> = rich.chars.iter().map(|c| c.ch).collect();
    let max_w = st.sz(area.width);
    let mut chosen = None;
    let sizes = std::iter::successors(Some(area.size), |v| (v - 2.0 >= MIN_TEXT).then(|| v - 2.0));
    for v in sizes {
        let size = st.sz(v);
        let ranges = wrap_ranges(&chars, max_w, &|a, b| measure_range(fonts, &rich, a, b, size));
        let line_h = v * 38.0 / 30.0;
        let capacity = ((area.bottom - area.top).max(0.0) / line_h).floor() as usize + 1;
        if ranges.len() <= capacity || v - 2.0 < MIN_TEXT {
            chosen = Some((v, ranges));
            break;
        }
    }
    let (v, ranges) = chosen.unwrap_or((18.0, Vec::new()));
    let lines = ranges
        .into_iter()
        .map(|(a, b)| (a..b).map(|i| LChar { ch: chars[i], span: rich.chars[i].span, idx: i }).collect())
        .collect();
    Layout { size: st.sz(v), line_h: st.sz(v * 38.0 / 30.0), lines, rich }
}

fn text_top(theme: &Theme) -> f32 {
    720.0 - theme.textbox_height + 62.0
}

/// Area (virtual units) where the dialogue is written: `top` is the baseline of the first row.
#[derive(Clone, Copy)]
struct TextArea {
    x: f32,
    top: f32,
    width: f32,
    bottom: f32,
    size: f32,
}

fn layout_for(fonts: &Fonts, st: &Stage, area: TextArea, text: &str) -> Rc<Layout> {
    let bits = [st.scale(), area.size, area.width, area.bottom - area.top].map(f32::to_bits);
    CACHE.with(|c| {
        if let Some((t, b, l)) = &*c.borrow() {
            if *b == bits && t == text {
                return Rc::clone(l);
            }
        }
        let l = Rc::new(build_layout(fonts, st, area, text));
        *c.borrow_mut() = Some((text.to_string(), bits, Rc::clone(&l)));
        l
    })
}

/// Draws a run with one style and returns its width.
fn draw_run(fonts: &Fonts, st: &Stage, run: &str, span: &Span, pos: (f32, f32), size: f32, base: Color) -> f32 {
    let (x, y) = pos;
    let f = fonts.pick(span.bold, span.italic);
    let color = span.color.as_deref().and_then(parse_hex).map_or(base, |c| col(c, 1.0));
    put(f.font, run, x, y, size, color);
    if f.faux_bold {
        put(f.font, run, x + st.sz(1.3), y, size, color);
    }
    let w = width(f.font, run, size);
    if f.underline {
        let uy = y + size * 0.12;
        draw_line(x, uy, x + w, uy, (size * 0.06).max(1.0), color);
    }
    w
}

#[allow(clippy::too_many_arguments)]
fn draw_say(
    assets: &mut Assets,
    fonts: &Fonts,
    st: &Stage,
    theme: &Theme,
    d: &Dialogue,
    n_chars: usize,
    indicator: bool,
    clock: f32,
) {
    let font = &fonts.regular;
    let box_top = 720.0 - theme.textbox_height;
    let area = (st.sx(0.0), st.sy(box_top), st.sz(1280.0), st.sz(theme.textbox_height));
    if !draw_image(assets, theme.textbox.as_deref(), area) {
        // Floating panel, with margins at the sides and below.
        let panel = (st.sx(90.0), area.1, st.sz(1100.0), area.3 - st.sz(14.0));
        surface(st, theme, panel, col(theme.textbox_color, theme.textbox_opacity), 0.35);
    }

    if let Some(name) = &d.who {
        let name_col = col(d.color.as_deref().and_then(parse_hex).unwrap_or(theme.name_color), 1.0);
        let size = st.sz(theme.name_size);
        let (x, y) = (st.sx(150.0), st.sy(box_top - 46.0));
        let (w, h) = (width(font, name, size) + st.sz(48.0), st.sz(46.0));
        surface(st, theme, (x, y, w, h), col(theme.namebox_color, theme.namebox_opacity), 0.0);
        let inset = st.sz(theme.corner_radius).max(st.sz(4.0)).min(w / 4.0);
        draw_rectangle(x + inset, y + h - st.sz(5.0), w - 2.0 * inset, st.sz(3.0), name_col);
        put(font, name, x + st.sz(24.0), y + st.sz(33.0), size, name_col);
    }

    let text_col = col(d.text_color.as_deref().and_then(parse_hex).unwrap_or(theme.text_color), 1.0);
    let area = TextArea { x: 170.0, top: text_top(theme), width: 940.0, bottom: TEXT_BOTTOM, size: theme.text_size };
    draw_rich(fonts, st, &d.text, n_chars, area, text_col);

    if indicator {
        draw_indicator(st, theme, 1110.0, 684.0, clock);
    }
}

/// `nvl` text: the lines of the page, one under another, over the darkened scene.
fn draw_nvl(p: &Presenter, fonts: &Fonts, st: &Stage, theme: &Theme, d: &Dialogue, shown: usize, indicator: bool) {
    surface(
        st,
        theme,
        (st.sx(60.0), st.sy(30.0), st.sz(1160.0), st.sz(660.0)),
        col(theme.textbox_color, theme.textbox_opacity),
        0.35,
    );
    let area = |who: bool, top: f32| {
        let x = if who { 320.0 } else { 110.0 };
        TextArea { x, top, width: 1170.0 - x, bottom: top + 200.0, size: theme.text_size }
    };
    let height = |who: bool, text: &str| {
        let lay = layout_for(fonts, st, area(who, 0.0), text);
        lay.lines.len() as f32 * lay.line_h / st.scale() + 16.0
    };
    let past = p.scene().nvl.iter().map(|l| (l.who.as_deref(), l.color.as_deref(), l.text.as_str(), usize::MAX));
    let current = (d.who.as_deref(), d.color.as_deref(), d.text.as_str(), shown);
    // From the last one backwards, only until the page is full: the rest are not measured.
    let mut lines = Vec::new();
    let mut used = 0.0;
    for line in std::iter::once(current).chain(past.rev()) {
        let h = height(line.0.is_some(), line.2);
        used += h;
        if used > 610.0 && !lines.is_empty() {
            break;
        }
        lines.push((line, h));
    }
    let mut top = 80.0;
    for &((who, color, text, n), h) in lines.iter().rev() {
        if let Some(name) = who {
            let c = col(color.and_then(parse_hex).unwrap_or(theme.name_color), 1.0);
            put(&fonts.regular, name, st.sx(110.0), st.sy(top), st.sz(theme.text_size), c);
        }
        draw_rich(fonts, st, text, n, area(who.is_some(), top), col(theme.text_color, 1.0));
        top += h;
    }
    if indicator {
        draw_indicator(st, theme, 1170.0, 660.0, p.clock);
    }
}

/// Formatted text, fitted to the area, showing the first `n_chars` characters.
fn draw_rich(fonts: &Fonts, st: &Stage, text: &str, n_chars: usize, area: TextArea, color: Color) {
    let lay = layout_for(fonts, st, area, text);
    for (row, line) in lay.lines.iter().enumerate() {
        let y = st.sy(area.top) + row as f32 * lay.line_h;
        let mut x = st.sx(area.x);
        let mut i = 0;
        while i < line.len() && line[i].idx < n_chars {
            let span = line[i].span;
            let mut run = String::new();
            let mut j = i;
            while j < line.len() && line[j].span == span && line[j].idx < n_chars {
                run.push(line[j].ch);
                j += 1;
            }
            x += draw_run(fonts, st, &run, &lay.rich.spans[span], (x, y), lay.size, color);
            i = j;
        }
    }
}

/// Small bouncing triangle: "click to continue".
fn draw_indicator(st: &Stage, theme: &Theme, x: f32, y: f32, clock: f32) {
    let bounce = (clock * 5.0).sin() * 4.0;
    let (cx, cy) = (st.sx(x), st.sy(y + bounce));
    let r = st.sz(9.0);
    draw_triangle(vec2(cx - r, cy - r), vec2(cx + r, cy - r), vec2(cx, cy + r), col(theme.text_color, 0.8));
}

/// Screen rectangle (x, y, width, height) of each menu button; `main` also uses it
/// to detect the mouse.
pub fn menu_screen_rects(st: &Stage, n: usize, textbox_height: f32) -> Vec<(f32, f32, f32, f32)> {
    layout::menu_rects_for(n, textbox_height)
        .into_iter()
        .map(|(x, y, w, h)| (st.sx(x), st.sy(y), st.sz(w), st.sz(h)))
        .collect()
}

fn history_back_rect(st: &Stage) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = layout::history_back_rect();
    (st.sx(x), st.sy(y), st.sz(w), st.sz(h))
}

/// The history, newest entry at the bottom. `app.log_scroll` skips the last ones.
fn draw_history(app: &App, font: &Font, st: &Stage, theme: &Theme) {
    const TOP: f32 = 168.0;
    const BOTTOM: f32 = 624.0;
    const ROW: f32 = 30.0;
    surface(st, theme, (st.sx(140.0), st.sy(152.0), st.sz(1000.0), st.sz(480.0)), col(theme.textbox_color, 0.92), 0.35);
    let log: Vec<LogEntry> = app.presenter.log();
    let size = st.sz(22.0);
    let dim = Color::new(1.0, 1.0, 1.0, 0.6);
    if log.is_empty() {
        put_centered(font, "There is nothing yet", st.x + st.w / 2.0, st.sy(400.0), size, dim);
        return;
    }
    let shown = log.len() - app.log_scroll.min(log.len() - 1);
    let mut bottom = BOTTOM;
    let mut first = shown;
    for e in log[..shown].iter().rev() {
        // (text, indent, color) of each row.
        let mut rows: Vec<(String, f32, Color)> = Vec::new();
        let mut add = |text: &str, indent: f32, color: Color| {
            let max = st.sz(940.0 - indent);
            rows.extend(wrap(text, max, &|s| width(font, s, size)).into_iter().map(|l| (l, indent, color)));
        };
        if let Some(who) = &e.who {
            let color = e.color.as_deref().and_then(parse_hex).unwrap_or(theme.name_color);
            add(who, 0.0, col(color, 1.0));
        }
        if !e.text.is_empty() {
            add(&e.text, if e.who.is_some() { 24.0 } else { 0.0 }, col(theme.text_color, 1.0));
        }
        if let Some(choice) = &e.choice {
            add(&format!("› {choice}"), 24.0, col(theme.accent_color, 1.0));
        }
        let height = rows.len() as f32 * ROW;
        // A huge entry is cut, but at least one is always seen.
        if bottom - height < TOP && first < shown {
            break;
        }
        bottom -= height;
        first -= 1;
        for (i, (text, indent, color)) in rows.iter().enumerate() {
            let y = bottom.max(TOP) + i as f32 * ROW + 22.0;
            if y <= BOTTOM {
                put(font, text, st.sx(170.0 + indent), st.sy(y), size, *color);
            }
        }
        bottom -= 14.0;
    }
    let hint = st.sz(18.0);
    if first > 0 {
        put(font, "▲ there is more", st.sx(1150.0), st.sy(190.0), hint, dim);
    }
    if app.log_scroll > 0 {
        put(font, "▼ there is more", st.sx(1150.0), st.sy(610.0), hint, dim);
    }
}

/// "Back" of a gallery image: at the bottom, so it does not cover it.
fn picture_back_rect(st: &Stage) -> (f32, f32, f32, f32) {
    (st.sx(540.0), st.sy(650.0), st.sz(200.0), st.sz(46.0))
}

pub fn app_screen_rects(st: &Stage, n: usize) -> Vec<(f32, f32, f32, f32)> {
    layout::screen_rects(n).into_iter().map(|(x, y, w, h)| (st.sx(x), st.sy(y), st.sz(w), st.sz(h))).collect()
}

fn draw_menu(assets: &mut Assets, font: &Font, st: &Stage, theme: &Theme, options: &[String], cursor: usize) {
    for (i, rect) in menu_screen_rects(st, options.len(), theme.textbox_height).into_iter().enumerate() {
        let t = (motion::appear(&options.join("|"), get_time()) * 1.6 - i as f32 * 0.15).clamp(0.0, 1.0);
        let slid = (rect.0, rect.1 + st.sz(18.0) * (1.0 - t), rect.2, rect.3);
        if t > 0.05 {
            draw_button(assets, font, st, theme, slid, &options[i], i == cursor, true);
        }
    }
}

/// Stretches an interface image over `area`. `false` if there is no image to draw.
fn draw_image(assets: &mut Assets, path: Option<&str>, area: (f32, f32, f32, f32)) -> bool {
    let Some(Art::Tex(t)) = path.map(|p| assets.get_file(p)) else { return false };
    let params = DrawTextureParams { dest_size: Some(vec2(area.2, area.3)), ..Default::default() };
    draw_texture_ex(t, area.0, area.1, WHITE, params);
    true
}

/// Theme panel: shadow, soft gradient and a thin border of the accent color.
fn surface(st: &Stage, theme: &Theme, area: (f32, f32, f32, f32), color: Color, edge: f32) {
    let radius = st.sz(theme.corner_radius);
    paint::shadow(area, radius, theme.shadow * color.a, st.sz(1.0));
    paint::fill(area, radius, paint::shade(color, 0.07), paint::shade(color, -0.12));
    if edge > 0.0 {
        paint::stroke(area, radius, st.sz(1.5), col(theme.accent_color, edge));
    }
}

/// Draws a button box and returns where it was (grows a bit when highlighted, sinks when pressed).
fn button_box(
    assets: &mut Assets,
    st: &Stage,
    theme: &Theme,
    rect: (f32, f32, f32, f32),
    selected: bool,
) -> (f32, f32, f32, f32) {
    let glow = motion::glow((rect.0, rect.1), selected, get_frame_time());
    let pressed = selected && is_mouse_button_down(MouseButton::Left);
    let grow = st.sz(if pressed { -2.0 } else { 3.5 * glow });
    let area = (rect.0 - grow * 1.5, rect.1 - grow * 0.5, rect.2 + grow * 3.0, rect.3 + grow);
    let image =
        if selected { theme.button_hover.as_deref().or(theme.button.as_deref()) } else { theme.button.as_deref() };
    if draw_image(assets, image, area) {
        if selected && theme.button_hover.is_none() {
            paint::stroke(area, st.sz(theme.corner_radius), st.sz(2.5), col(theme.accent_color, 1.0));
        }
        return area;
    }
    let idle = col(theme.button_color, theme.button_opacity);
    let hover = col(theme.hover_color, 0.96);
    let blend = |a: f32, b: f32| a + (b - a) * glow;
    let color =
        Color::new(blend(idle.r, hover.r), blend(idle.g, hover.g), blend(idle.b, hover.b), blend(idle.a, hover.a));
    let radius = st.sz(theme.corner_radius);
    paint::shadow(area, radius, theme.shadow * (0.7 + 0.3 * glow), st.sz(1.0));
    paint::fill(area, radius, paint::shade(color, 0.08), paint::shade(color, -0.1));
    paint::stroke(area, radius, st.sz(1.5), col(theme.accent_color, 0.25 + 0.75 * glow));
    area
}

#[allow(clippy::too_many_arguments)]
fn draw_button(
    assets: &mut Assets,
    font: &Font,
    st: &Stage,
    theme: &Theme,
    rect: (f32, f32, f32, f32),
    label: &str,
    selected: bool,
    enabled: bool,
) {
    let (x, y, w, h) = button_box(assets, st, theme, rect, selected);
    // The text gets smaller (and at last is cut with "…") so it stays inside the button.
    let base = (h * 0.5).min(st.sz(28.0));
    let (size, text) = fit_size(&|s, sz| width(font, s, sz), label, w - st.sz(40.0), base, st.sz(14.0).min(base));
    let color = col(theme.button_text_color, if enabled { 1.0 } else { 0.4 });
    put_centered(font, &text, x + w / 2.0, y + h / 2.0 + size * 0.36, size, color);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_fit_few_bases_with_scale_near_one() {
        for tenth in 80..1200 {
            let size = tenth as f32 / 10.0;
            let (base, scale) = snap(size);
            assert!(BASE_SIZES.contains(&f32::from(base)));
            assert!((0.6..=1.3).contains(&scale), "size={size} base={base} scale={scale}");
            assert!((f32::from(base) * scale - size).abs() < 0.01);
        }
    }
}

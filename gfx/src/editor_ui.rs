//! Visual editor screen (`--editor <project>`). The logic is in [`crate::editor`].

use crate::assets::{Art, Assets};
use crate::color::{parse_hex, Rgb};
use crate::editor::{Editor, Kind, Row};
use crate::layout::{self, Stage};
use crate::render::Fonts;
use crate::theme::Theme;
use crate::{is_shortcut, paint};
use macroquad::prelude::*;
use std::collections::HashMap;

/// An editable line of text with a cursor.
#[derive(Default, Debug)]
pub struct TextField {
    chars: Vec<char>,
    cursor: usize,
}

impl TextField {
    pub fn new(text: &str) -> TextField {
        let chars: Vec<char> = text.chars().collect();
        TextField { cursor: chars.len(), chars }
    }

    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    /// The text with the cursor mark.
    fn shown(&self) -> String {
        let (a, b) = self.chars.split_at(self.cursor);
        format!("{}|{}", a.iter().collect::<String>(), b.iter().collect::<String>())
    }

    pub fn insert(&mut self, c: char) {
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    pub fn move_by(&mut self, step: isize) {
        self.cursor = self.cursor.saturating_add_signed(step).min(self.chars.len());
    }
}

const ROWS: usize = 20;
const ROW_H: f32 = 29.0;
const PREVIEW: (f32, f32, f32, f32) = (616.0, 62.0, 648.0, 364.5);

struct Ui {
    editor: Editor,
    fonts: Fonts,
    field: Option<TextField>,
    assets: Assets,
    declared: HashMap<String, String>,
    theme: Theme,
    scroll: usize,
    message: String,
    /// Errors or warnings of the script as it would be saved.
    status: Result<Vec<String>, String>,
    map: bool,
    quitting: bool,
    /// With a box on top, what is below does not react.
    blocked: bool,
    st: Stage,
    /// Game opened with "Try here".
    trial: Option<std::process::Child>,
}

fn color((r, g, b): Rgb, a: f32) -> Color {
    Color::new(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, a)
}

const PANEL: Color = Color::new(0.13, 0.14, 0.20, 1.0);
const ACCENT: Color = Color::new(0.45, 0.70, 1.0, 1.0);
const GREY: Color = Color::new(0.63, 0.66, 0.76, 1.0);

impl Ui {
    fn new(editor: Editor, fonts: Fonts) -> Ui {
        let assets = Assets::new(editor.project.game.clone(), HashMap::new());
        let mut ui = Ui {
            editor,
            fonts,
            field: None,
            assets,
            declared: HashMap::new(),
            theme: Theme::default(),
            scroll: 0,
            message: "Select a line. Ctrl+S saves, Ctrl+Z undoes.".into(),
            status: Ok(Vec::new()),
            map: false,
            quitting: false,
            blocked: false,
            st: Stage::fit(screen_width(), screen_height()),
            trial: None,
        };
        ui.refresh();
        ui.reveal();
        ui
    }

    /// Checks the script again and updates the theme and declared images.
    fn refresh(&mut self) {
        match self.editor.compile() {
            Ok(engine) => {
                self.theme = Theme::load(engine.initial_vars()).0;
                if engine.images() != &self.declared {
                    self.declared = engine.images().clone();
                    self.assets = Assets::new(self.editor.project.game.clone(), self.declared.clone());
                }
                let mut warnings = engine.warnings().to_vec();
                warnings.extend(engine.missing_assets(&self.editor.project.game));
                self.status = Ok(warnings);
            }
            Err(e) => self.status = Err(e),
        }
    }

    fn done(&mut self, result: Result<(), String>) -> bool {
        let ok = result.is_ok();
        match result {
            Ok(()) => {
                self.message.clear();
                self.refresh();
            }
            Err(e) => self.message = e,
        }
        ok
    }

    fn save(&mut self) {
        if self.commit() {
            self.message = match self.editor.save() {
                Ok(0) => "There were no changes to save".into(),
                Ok(n) => format!("Saved ({n} file(s)). In the open game, press F5"),
                Err(e) => e,
            };
        }
    }

    /// Saves and opens the game at the `label` of the selected line.
    fn try_here(&mut self) {
        if !self.commit() {
            return;
        }
        let Some(label) = self.editor.current_label() else {
            self.message = "Select a line inside a label".into();
            return;
        };
        if let Err(e) = self.editor.save() {
            self.message = e;
            return;
        }
        // Only one test window: the previous one is closed.
        if let Some(mut old) = self.trial.take() {
            let _ = old.kill();
            let _ = old.wait();
        }
        let child = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe).arg(&self.editor.project.root).env("RENRS_FROM", &label).spawn()
        });
        self.message = match child {
            Ok(c) => {
                self.trial = Some(c);
                format!("Trying from '{label}', with the variables at their first value")
            }
            Err(e) => format!("Could not open the game: {e}"),
        };
    }

    /// Applies the text being written. `false` if it could not (still editing).
    fn commit(&mut self) -> bool {
        let Some(field) = &self.field else { return true };
        let new = field.text();
        let unchanged = matches!(self.editor.row().map(|r| r.kind),
            Some(Kind::Say { ref text, .. } | Kind::Choice { ref text, .. }) if *text == new);
        let ok = unchanged || {
            let result = self.editor.set_text(&new);
            self.done(result)
        };
        if ok {
            self.field = None;
        }
        ok
    }

    fn select(&mut self, index: usize) {
        if self.commit() {
            let last = self.editor.rows().len().saturating_sub(1);
            self.editor.selected = index.min(last);
            self.reveal();
        }
    }

    fn reveal(&mut self) {
        let s = self.editor.selected;
        self.scroll = self.scroll.clamp(s.saturating_sub(ROWS - 1), s);
    }

    // ───── dibujo ─────

    fn text(&self, s: &str, x: f32, y: f32, size: f32, c: Color) {
        let st = &self.st;
        let params = TextParams {
            font: Some(&self.fonts.regular),
            font_size: st.sz(size).max(7.0) as u16,
            color: c,
            ..Default::default()
        };
        draw_text_ex(s, st.sx(x), st.sy(y), params);
    }

    fn width(&self, s: &str, size: f32) -> f32 {
        let px = self.st.sz(size).max(7.0) as u16;
        measure_text(s, Some(&self.fonts.regular), px, 1.0).width / self.st.sz(1.0)
    }

    fn fit(&self, s: &str, size: f32, max: f32) -> String {
        if self.width(s, size) <= max {
            return s.to_string();
        }
        let mut short: String = s.to_string();
        while short.pop().is_some() && self.width(&format!("{short}…"), size) > max {}
        format!("{short}…")
    }

    fn wrap(&self, s: &str, size: f32, max: f32) -> Vec<String> {
        let mut lines = Vec::new();
        for paragraph in s.split('\n') {
            let mut line = String::new();
            for word in paragraph.split_inclusive(' ') {
                if !line.is_empty() && self.width(&format!("{line}{word}"), size) > max {
                    lines.push(std::mem::take(&mut line));
                }
                line.push_str(word);
            }
            lines.push(line);
        }
        lines
    }

    fn rect(&self, (x, y, w, h): (f32, f32, f32, f32), c: Color, radius: f32) {
        let st = &self.st;
        paint::fill((st.sx(x), st.sy(y), st.sz(w), st.sz(h)), st.sz(radius), c, c);
    }

    fn over(&self, (x, y, w, h): (f32, f32, f32, f32)) -> bool {
        let (mx, my) = mouse_position();
        layout::contains((self.st.sx(x), self.st.sy(y), self.st.sz(w), self.st.sz(h)), mx, my)
    }

    fn button(&self, label: &str, r: (f32, f32, f32, f32), active: bool) -> bool {
        let hover = !self.blocked && self.over(r);
        let base = if active { Color::new(0.30, 0.45, 0.72, 1.0) } else { Color::new(0.20, 0.22, 0.31, 1.0) };
        self.rect(r, if hover { paint::shade(base, 0.18) } else { base }, 8.0);
        let size = 18.0;
        let shown = self.fit(label, size, r.2 - 12.0);
        self.text(&shown, r.0 + (r.2 - self.width(&shown, size)) / 2.0, r.1 + r.3 / 2.0 + 6.0, size, WHITE);
        hover && is_mouse_button_pressed(MouseButton::Left)
    }

    /// `◀ value ▶`: returns -1 or 1 when an arrow is pressed.
    fn chooser(&self, title: &str, value: &str, x: f32, y: f32) -> Option<isize> {
        self.text(title, x, y + 24.0, 18.0, GREY);
        let back = self.button("◀", (x + 120.0, y, 40.0, 36.0), false);
        self.rect((x + 166.0, y, 300.0, 36.0), PANEL, 8.0);
        self.text(&self.fit(value, 20.0, 284.0), x + 176.0, y + 25.0, 20.0, WHITE);
        let next = self.button("▶", (x + 472.0, y, 40.0, 36.0), false);
        if back {
            Some(-1)
        } else {
            next.then_some(1)
        }
    }

    fn top_bar(&mut self) {
        self.text(&self.fit(&self.editor.project.name, 24.0, 250.0), 16.0, 38.0, 24.0, WHITE);
        if self.button("◀", (280.0, 14.0, 36.0, 34.0), false) && self.commit() {
            self.editor.switch_file(-1);
            self.scroll = 0;
        }
        let file = self.fit(self.editor.file_name(), 18.0, 200.0);
        self.text(&file, 326.0, 37.0, 18.0, GREY);
        if self.button("▶", (540.0, 14.0, 36.0, 34.0), false) && self.commit() {
            self.editor.switch_file(1);
            self.scroll = 0;
        }
        if self.button("Scene map", (620.0, 14.0, 180.0, 34.0), self.map) && self.commit() {
            self.map = true;
        }
        if self.button("▶ Try here", (812.0, 14.0, 156.0, 34.0), false) {
            self.try_here();
        }
        if self.button("Undo", (980.0, 14.0, 130.0, 34.0), false) {
            self.field = None;
            if self.editor.undo() {
                self.reveal();
                self.refresh();
            }
        }
        let label = if self.editor.dirty() { "Save •" } else { "Save" };
        if self.button(label, (1124.0, 14.0, 140.0, 34.0), self.editor.dirty()) {
            self.save();
        }
    }

    fn list(&mut self, rows: &[Row]) {
        self.rect((12.0, 58.0, 590.0, ROWS as f32 * ROW_H + 8.0), PANEL, 10.0);
        let max = rows.len().saturating_sub(ROWS);
        let wheel = mouse_wheel().1;
        if !self.blocked && self.over((12.0, 58.0, 590.0, 588.0)) && wheel != 0.0 {
            self.scroll = if wheel < 0.0 { (self.scroll + 3).min(max) } else { self.scroll.saturating_sub(3) };
        }
        for (i, row) in rows.iter().enumerate().skip(self.scroll).take(ROWS) {
            let r = (18.0, 62.0 + (i - self.scroll) as f32 * ROW_H, 578.0, ROW_H - 2.0);
            if i == self.editor.selected {
                self.rect(r, Color::new(0.26, 0.36, 0.58, 1.0), 6.0);
            }
            let (tint, label) = match &row.kind {
                Kind::Label(name) => (Color::new(1.0, 0.78, 0.45, 1.0), format!("■ {name}")),
                Kind::Say { who, text } => {
                    (WHITE, format!("{}: {}", who.as_deref().unwrap_or("narrador"), text.replace('\n', " ")))
                }
                Kind::Scene { image, .. } => (Color::new(0.55, 0.85, 0.65, 1.0), format!("Background: {image}")),
                Kind::Show { image, at, .. } => {
                    let at = at.as_ref().map(|a| format!(" ({a})")).unwrap_or_default();
                    (Color::new(0.60, 0.80, 1.0, 1.0), format!("Shows: {image}{at}"))
                }
                Kind::Hide(tag) => (GREY, format!("Hides: {tag}")),
                Kind::Choice { text, .. } => (Color::new(1.0, 0.65, 0.80, 1.0), format!("▸ {text}")),
                Kind::Other => (GREY, row.code.clone()),
            };
            let indent = (row.indent as f32 * 4.0).min(120.0);
            self.text(&format!("{}", row.no), 24.0, r.1 + 19.0, 13.0, Color::new(0.45, 0.47, 0.58, 1.0));
            self.text(&self.fit(&label, 18.0, 520.0 - indent), 64.0 + indent, r.1 + 20.0, 18.0, tint);
            if !self.blocked && self.over(r) && is_mouse_button_pressed(MouseButton::Left) {
                self.select(i);
            }
        }
    }

    fn preview(&mut self) {
        let mut p = self.editor.preview();
        // What is being written is seen at once.
        if let (Some(field), Some(say)) = (&self.field, p.say.as_mut()) {
            if matches!(self.editor.row().map(|r| r.kind), Some(Kind::Say { .. })) {
                say.1 = field.text();
            }
        }
        let (px, py, pw, ph) = PREVIEW;
        let k = pw / 1280.0;
        self.rect(PREVIEW, BLACK, 0.0);
        let st_area = |x: f32, y: f32, w: f32, h: f32, st: &Stage| (st.sx(x), st.sy(y), st.sz(w), st.sz(h));
        if let Some(bg) = &p.bg {
            let area = st_area(px, py, pw, ph, &self.st);
            match self.assets.get(bg) {
                Art::Tex(t) => {
                    let params = DrawTextureParams { dest_size: Some(vec2(area.2, area.3)), ..Default::default() };
                    draw_texture_ex(t, area.0, area.1, WHITE, params);
                }
                Art::Solid(rgb) => draw_rectangle(area.0, area.1, area.2, area.3, color(*rgb, 1.0)),
                Art::Missing => self.text(&format!("Missing: {bg}"), px + 16.0, py + 30.0, 20.0, GREY),
            }
        } else {
            self.text("(the background comes from before this label)", px + 16.0, py + 26.0, 15.0, GREY);
        }
        for (_, image, at) in &p.sprites {
            let cx = px
                + pw * match at.as_deref().and_then(|a| a.split(',').next()).map(str::trim) {
                    Some("left") => 0.2,
                    Some("right") => 0.8,
                    _ => 0.5,
                };
            let size = match self.assets.get(image) {
                Art::Tex(t) => Some((t.clone(), t.width(), t.height())),
                _ => None,
            };
            match size {
                Some((tex, w, h)) => {
                    let fit = (0.96 * 720.0 / h).min(1.0) * k;
                    let (w, h) = (w * fit, h * fit);
                    let area = st_area(cx - w / 2.0, py + ph - h, w, h, &self.st);
                    let params = DrawTextureParams { dest_size: Some(vec2(area.2, area.3)), ..Default::default() };
                    draw_texture_ex(&tex, area.0, area.1, WHITE, params);
                }
                None => {
                    self.rect((cx - 50.0, py + ph - 200.0, 100.0, 200.0), Color::new(0.4, 0.4, 0.55, 0.9), 12.0);
                    self.text(&self.fit(image, 14.0, 96.0), cx - 46.0, py + ph - 100.0, 14.0, WHITE);
                }
            }
        }
        let characters = self.editor.characters();
        if let Some((who, text)) = &p.say {
            let height = self.theme.textbox_height * k;
            let top = py + ph - height;
            let panel = color(self.theme.textbox_color, self.theme.textbox_opacity);
            self.rect((px + 45.0, top, pw - 90.0, height - 7.0), panel, self.theme.corner_radius * k);
            if let Some(who) = who {
                let c = characters.iter().find(|c| &c.var == who);
                let name = c.map_or(who.as_str(), |c| c.name.as_str());
                let tint = c.and_then(|c| c.color.as_deref()).and_then(parse_hex).unwrap_or(self.theme.name_color);
                let box_w = self.width(name, 16.0) + 24.0;
                self.rect((px + 70.0, top - 20.0, box_w, 24.0), color(self.theme.namebox_color, 0.95), 7.0);
                self.text(name, px + 82.0, top - 3.0, 16.0, color(tint, 1.0));
            }
            let size = self.theme.text_size * k;
            // Without format tags (`{b}`), like in the game.
            let plain = renrs::richtext::parse(text)
                .map_or_else(|_| text.clone(), |r| r.chars.iter().map(|c| c.ch).collect::<String>());
            for (i, line) in self.wrap(&plain, size, pw - 170.0).iter().take(4).enumerate() {
                let y = top + 26.0 + i as f32 * (size + 5.0);
                self.text(line, px + 85.0, y, size, color(self.theme.text_color, 1.0));
            }
        }
        for (i, choice) in p.choices.iter().take(5).enumerate() {
            let r = (px + 124.0, py + 30.0 + i as f32 * 38.0, pw - 248.0, 32.0);
            self.rect(r, color(self.theme.button_color, self.theme.button_opacity), 9.0);
            let shown = self.fit(choice, 17.0, r.2 - 16.0);
            self.text(
                &shown,
                r.0 + (r.2 - self.width(&shown, 17.0)) / 2.0,
                r.1 + 22.0,
                17.0,
                color(self.theme.button_text_color, 1.0),
            );
        }
    }

    fn text_box(&mut self, current: &str) {
        let r = (616.0, 488.0, 648.0, 150.0);
        let editing = self.field.is_some();
        self.rect(r, if editing { Color::new(0.08, 0.09, 0.14, 1.0) } else { PANEL }, 10.0);
        if editing {
            self.rect((r.0, r.1 + r.3 - 3.0, r.2, 3.0), ACCENT, 0.0);
        }
        let shown = self.field.as_ref().map_or_else(|| current.to_string(), TextField::shown);
        let lines = self.wrap(&shown, 20.0, r.2 - 28.0);
        // The area where the cursor is stays visible.
        let cursor_line = lines.iter().position(|l| editing && l.contains('|')).unwrap_or(0);
        for (i, line) in lines.iter().skip(cursor_line.saturating_sub(4)).take(5).enumerate() {
            self.text(line, r.0 + 14.0, r.1 + 28.0 + i as f32 * 27.0, 20.0, WHITE);
        }
        if !self.blocked && !editing && self.over(r) && is_mouse_button_pressed(MouseButton::Left) {
            self.field = Some(TextField::new(current));
        }
    }

    fn properties(&mut self, row: &Row) {
        let hint = if self.field.is_some() { "Enter applies · Esc cancels" } else { "Click the text to write" };
        match &row.kind {
            Kind::Say { who, text } => {
                let mut speakers: Vec<Option<String>> = vec![None];
                speakers.extend(self.editor.characters().iter().map(|c| Some(c.var.clone())));
                let name =
                    self.editor.characters().iter().find(|c| Some(&c.var) == who.as_ref()).map(|c| c.name.clone());
                let shown = name.or_else(|| who.clone()).unwrap_or_else(|| "(narrator)".into());
                if let Some(step) = self.chooser("Who speaks", &shown, 616.0, 440.0) {
                    if self.commit() {
                        let next = cycle(&speakers, who, step);
                        let result = self.editor.set_speaker(next.as_deref());
                        self.done(result);
                    }
                }
                self.text_box(text);
                self.text(hint, 1010.0, 662.0, 14.0, GREY);
            }
            Kind::Choice { text, .. } => {
                self.text("Option text", 616.0, 466.0, 18.0, GREY);
                self.text_box(text);
                self.text(hint, 1010.0, 662.0, 14.0, GREY);
            }
            Kind::Scene { image, .. } => {
                let all = self.editor.images().to_vec();
                let mut choices: Vec<String> = all.iter().filter(|n| n.starts_with("bg ")).cloned().collect();
                if choices.is_empty() {
                    choices = all;
                }
                if let Some(step) = self.chooser("Background", image, 616.0, 440.0) {
                    if !choices.is_empty() {
                        let result = self.editor.set_image(&cycle(&choices, image, step));
                        self.done(result);
                    }
                }
            }
            Kind::Show { image, at, .. } => {
                let all: Vec<String> = self.editor.images().iter().filter(|n| !n.starts_with("bg ")).cloned().collect();
                let tag = |n: &str| n.split_whitespace().next().unwrap_or_default().to_string();
                let mut tags: Vec<String> = all.iter().map(|n| tag(n)).collect();
                tags.dedup();
                let current = tag(image);
                if let Some(step) = self.chooser("Character", &current, 616.0, 440.0) {
                    if !tags.is_empty() {
                        let next = cycle(&tags, &current, step);
                        if let Some(first) = all.iter().find(|n| tag(n) == next) {
                            let result = self.editor.set_image(first);
                            self.done(result);
                        }
                    }
                }
                let looks: Vec<String> = all.iter().filter(|n| tag(n) == current).cloned().collect();
                if let Some(step) = self.chooser("Expression", image, 616.0, 486.0) {
                    if !looks.is_empty() {
                        let result = self.editor.set_image(&cycle(&looks, image, step));
                        self.done(result);
                    }
                }
                self.text("Position", 616.0, 558.0, 18.0, GREY);
                for (i, (label, value)) in
                    [("Left", "left"), ("Center", "center"), ("Right", "right")].iter().enumerate()
                {
                    let active = at.as_deref().and_then(|a| a.split(',').next()).map(str::trim) == Some(value);
                    if self.button(label, (736.0 + i as f32 * 130.0, 534.0, 122.0, 36.0), active) {
                        let result = self.editor.set_position(Some(value));
                        self.done(result);
                    }
                }
            }
            _ => {
                self.text(&self.fit(&row.code, 18.0, 640.0), 616.0, 468.0, 18.0, WHITE);
                self.text("This line is changed in the code editor.", 616.0, 500.0, 16.0, GREY);
            }
        }
    }

    fn add(&mut self, what: usize) {
        if !self.commit() {
            return;
        }
        let images = self.editor.images().to_vec();
        let row = self.editor.row();
        let result = match what {
            0 => {
                // Sigue hablando quien hablaba.
                let who = match row.map(|r| r.kind) {
                    Some(Kind::Say { who, .. }) => who,
                    _ => self.editor.characters().first().map(|c| c.var.clone()),
                };
                let code = who.map_or_else(|| "\"New text\"".to_string(), |w| format!("{w} \"New text\""));
                self.editor.insert(&[(0, &code)])
            }
            1 => {
                let bg = images.iter().find(|n| n.starts_with("bg ")).map_or("black", String::as_str);
                self.editor.insert(&[(0, &format!("scene {bg} with fade"))])
            }
            2 => match images.iter().find(|n| !n.starts_with("bg ")) {
                Some(image) => self.editor.insert(&[(0, &format!("show {image} at center with dissolve"))]),
                None => Err("Add character images in game/images".into()),
            },
            _ => self.editor.insert(&[
                (0, "menu:"),
                (1, "\"Option 1\":"),
                (2, "pass"),
                (1, "\"Option 2\":"),
                (2, "pass"),
            ]),
        };
        if self.done(result) {
            self.reveal();
            if what == 0 {
                self.field = Some(TextField::new("New text"));
            }
        }
    }

    fn bottom_bar(&mut self) {
        for (i, label) in ["+ Dialogue", "+ Background", "+ Character", "+ Options"].iter().enumerate() {
            if self.button(label, (12.0 + i as f32 * 146.0, 652.0, 138.0, 34.0), false) {
                self.add(i);
            }
        }
        if self.button("Delete", (616.0, 652.0, 110.0, 34.0), false) && self.commit() {
            let result = self.editor.delete();
            self.done(result);
        }
        let (tint, status) = match &self.status {
            Err(e) => (Color::new(1.0, 0.5, 0.5, 1.0), e.clone()),
            Ok(w) if w.is_empty() => (Color::new(0.55, 0.85, 0.65, 1.0), "No errors".to_string()),
            Ok(w) => (Color::new(1.0, 0.80, 0.45, 1.0), format!("{} warning(s): {}", w.len(), w[0])),
        };
        let line = if self.message.is_empty() { status } else { self.message.clone() };
        let tint = if self.message.is_empty() { tint } else { WHITE };
        self.text(&self.fit(&line, 16.0, 1250.0), 14.0, 710.0, 16.0, tint);
    }

    fn map_overlay(&mut self) {
        self.rect((0.0, 0.0, 1280.0, 720.0), Color::new(0.0, 0.0, 0.0, 0.82), 0.0);
        self.text("Scene map (label → where it jumps)", 60.0, 60.0, 28.0, WHITE);
        for (i, (file, row, name, targets)) in self.editor.labels().into_iter().take(22).enumerate() {
            let y = 82.0 + i as f32 * 27.0;
            let arrow = if targets.is_empty() { String::new() } else { format!("  →  {}", targets.join(", ")) };
            if self.button(&name, (60.0, y, 280.0, 25.0), false) {
                self.editor.go_to(file, row);
                self.scroll = row.saturating_sub(3);
                self.map = false;
            }
            self.text(&self.fit(&arrow, 18.0, 880.0), 350.0, y + 19.0, 18.0, GREY);
        }
        if self.button("Close (Esc)", (1080.0, 30.0, 140.0, 38.0), false) || is_key_pressed(KeyCode::Escape) {
            self.map = false;
        }
    }

    fn keyboard(&mut self) {
        let down = |a, b| is_key_down(a) || is_key_down(b);
        let ctrl = down(KeyCode::LeftControl, KeyCode::RightControl);
        let shortcut = is_shortcut(ctrl, down(KeyCode::LeftAlt, KeyCode::RightAlt));
        if shortcut && is_key_pressed(KeyCode::S) {
            self.save();
        }
        if let Some(field) = &mut self.field {
            if shortcut && is_key_pressed(KeyCode::V) {
                let clip = macroquad::miniquad::window::clipboard_get().unwrap_or_default();
                clip.chars().filter(|c| !c.is_control()).for_each(|c| field.insert(c));
            }
            while let Some(c) = get_char_pressed() {
                if !shortcut && !c.is_control() && !('\u{e000}'..='\u{f8ff}').contains(&c) {
                    field.insert(c);
                }
            }
            if is_key_pressed(KeyCode::Backspace) {
                field.backspace();
            }
            if is_key_pressed(KeyCode::Delete) {
                field.delete();
            }
            for (key, step) in
                [(KeyCode::Left, -1), (KeyCode::Right, 1), (KeyCode::Home, isize::MIN), (KeyCode::End, isize::MAX)]
            {
                if is_key_pressed(key) {
                    field.move_by(step);
                }
            }
            if is_key_pressed(KeyCode::Enter) {
                self.commit();
            } else if is_key_pressed(KeyCode::Escape) {
                self.field = None;
                self.message.clear();
            }
            return;
        }
        while get_char_pressed().is_some() {}
        if shortcut && is_key_pressed(KeyCode::Z) && self.editor.undo() {
            self.reveal();
            self.refresh();
        }
        let selected = self.editor.selected;
        if is_key_pressed(KeyCode::Down) {
            self.select(selected + 1);
        }
        if is_key_pressed(KeyCode::Up) {
            self.select(selected.saturating_sub(1));
        }
        if is_key_pressed(KeyCode::Enter) {
            if let Some(Kind::Say { text, .. } | Kind::Choice { text, .. }) = self.editor.row().map(|r| r.kind) {
                self.field = Some(TextField::new(&text));
            }
        }
    }

    /// `true` when the window must close.
    fn frame(&mut self) -> bool {
        self.st = Stage::fit(screen_width(), screen_height());
        clear_background(Color::new(0.08, 0.08, 0.12, 1.0));
        if is_quit_requested() {
            if self.editor.dirty() || self.field.is_some() {
                self.quitting = true;
            } else {
                return true;
            }
        }
        if !self.quitting && !self.map {
            self.keyboard();
        }
        self.blocked = self.quitting || self.map;
        let rows = self.editor.rows();
        self.top_bar();
        self.list(&rows);
        self.preview();
        if let Some(row) = self.editor.row() {
            self.properties(&row);
        }
        self.bottom_bar();
        self.blocked = false;
        if self.map {
            self.map_overlay();
        }
        if self.quitting {
            self.rect((340.0, 260.0, 600.0, 190.0), Color::new(0.16, 0.17, 0.25, 1.0), 14.0);
            self.text("There are unsaved changes", 470.0, 320.0, 28.0, WHITE);
            if self.button("Save and quit", (370.0, 370.0, 180.0, 44.0), true) {
                self.save();
                if !self.editor.dirty() {
                    return true;
                }
                self.quitting = false;
            }
            if self.button("Quit without saving", (560.0, 370.0, 180.0, 44.0), false) {
                return true;
            }
            if self.button("Cancel", (750.0, 370.0, 160.0, 44.0), false) {
                self.quitting = false;
            }
        }
        false
    }
}

/// The element after (`step` = 1) or before (-1) `current`, going around.
fn cycle<T: Clone + PartialEq>(all: &[T], current: &T, step: isize) -> T {
    let i = all.iter().position(|x| x == current).map_or(0, |i| (i as isize + step).rem_euclid(all.len() as isize));
    all[i as usize].clone()
}

pub async fn run(editor: Editor, fonts: Fonts) {
    prevent_quit();
    let mut ui = Ui::new(editor, fonts);
    while !ui.frame() {
        next_frame().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_field_and_cycle() {
        let mut f = TextField::new("año");
        f.move_by(isize::MIN);
        f.delete();
        f.insert('A');
        f.move_by(isize::MAX);
        f.backspace();
        assert_eq!((f.text().as_str(), f.shown().as_str()), ("Añ", "Añ|"));
        let all = [1, 2, 3];
        assert_eq!((cycle(&all, &3, 1), cycle(&all, &1, -1), cycle(&all, &9, 1)), (1, 3, 1));
    }
}

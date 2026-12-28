//! Interface look, read from `define gui.*` in the scripts (usually `game/gui.rpy`).
//! Without any definition, the game looks as usual.

use crate::color::{parse_hex, Rgb};
use renrs::{Project, Value};
use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub text_color: Rgb,
    pub name_color: Rgb,
    pub title_color: Rgb,
    pub textbox_color: Rgb,
    pub textbox_opacity: f32,
    pub textbox_height: f32,
    pub textbox: Option<String>,
    pub namebox_color: Rgb,
    pub namebox_opacity: f32,
    pub text_size: f32,
    pub name_size: f32,
    pub button_color: Rgb,
    pub button_opacity: f32,
    pub hover_color: Rgb,
    pub accent_color: Rgb,
    pub button_text_color: Rgb,
    pub button: Option<String>,
    pub button_hover: Option<String>,
    pub background_color: Rgb,
    /// Corner radius and shadow strength.
    pub corner_radius: f32,
    pub shadow: f32,
}

impl Default for Theme {
    fn default() -> Theme {
        Theme {
            text_color: (255, 255, 255),
            name_color: (255, 255, 255),
            title_color: (255, 255, 255),
            textbox_color: (0, 0, 0),
            textbox_opacity: 0.86,
            textbox_height: 200.0,
            textbox: None,
            namebox_color: (0, 0, 0),
            namebox_opacity: 0.85,
            text_size: 30.0,
            name_size: 30.0,
            button_color: (0, 0, 0),
            button_opacity: 0.8,
            hover_color: (31, 69, 140),
            accent_color: (179, 217, 255),
            button_text_color: (255, 255, 255),
            button: None,
            button_hover: None,
            background_color: (18, 23, 43),
            corner_radius: 16.0,
            shadow: 0.5,
        }
    }
}

impl Theme {
    /// Builds the theme and returns a warning for each unknown or invalid `gui.*`
    /// (then the default value is kept).
    pub fn load(vars: &HashMap<String, Value>) -> (Theme, Vec<String>) {
        let mut t = Theme::default();
        let mut warnings = Vec::new();
        let mut names: Vec<&String> = vars.keys().filter(|k| k.starts_with("gui.")).collect();
        names.sort();
        for name in names {
            let value = &vars[name];
            let color = |slot: &mut Rgb| match value {
                Value::Str(s) => parse_hex(s).map(|c| *slot = c).ok_or("a color \"#rrggbb\""),
                _ => Err("a color \"#rrggbb\""),
            };
            let number = |slot: &mut f32, min: f32, max: f32| {
                let n = match value {
                    Value::Int(n) => Some(*n as f32),
                    Value::Float(f) => Some(*f as f32),
                    _ => None,
                };
                n.filter(|n| (min..=max).contains(n)).map(|n| *slot = n)
            };
            let image = |slot: &mut Option<String>| match value {
                Value::Str(s) => {
                    *slot = (!s.is_empty()).then(|| s.clone());
                    Ok(())
                }
                Value::None => Ok(()),
                _ => Err("the path of an image"),
            };
            let result: Result<(), String> = match &name[4..] {
                "text_color" => color(&mut t.text_color).map_err(Into::into),
                "name_color" => color(&mut t.name_color).map_err(Into::into),
                "title_color" => color(&mut t.title_color).map_err(Into::into),
                "textbox_color" => color(&mut t.textbox_color).map_err(Into::into),
                "namebox_color" => color(&mut t.namebox_color).map_err(Into::into),
                "button_color" => color(&mut t.button_color).map_err(Into::into),
                "hover_color" => color(&mut t.hover_color).map_err(Into::into),
                "accent_color" => color(&mut t.accent_color).map_err(Into::into),
                "button_text_color" => color(&mut t.button_text_color).map_err(Into::into),
                "background_color" => color(&mut t.background_color).map_err(Into::into),
                "textbox_opacity" => number(&mut t.textbox_opacity, 0.0, 1.0).ok_or("a number from 0 to 1".into()),
                "namebox_opacity" => number(&mut t.namebox_opacity, 0.0, 1.0).ok_or("a number from 0 to 1".into()),
                "button_opacity" => number(&mut t.button_opacity, 0.0, 1.0).ok_or("a number from 0 to 1".into()),
                "textbox_height" => {
                    number(&mut t.textbox_height, 150.0, 300.0).ok_or("a number from 150 to 300".into())
                }
                "text_size" => number(&mut t.text_size, 18.0, 44.0).ok_or("a number from 18 to 44".into()),
                "name_size" => number(&mut t.name_size, 18.0, 40.0).ok_or("a number from 18 to 40".into()),
                "textbox" => image(&mut t.textbox).map_err(Into::into),
                "corner_radius" => number(&mut t.corner_radius, 0.0, 40.0).ok_or("a number from 0 to 40".into()),
                "shadow" => number(&mut t.shadow, 0.0, 1.0).ok_or("a number from 0 to 1".into()),
                "button" => image(&mut t.button).map_err(Into::into),
                "button_hover" => image(&mut t.button_hover).map_err(Into::into),
                _ => {
                    warnings.push(format!("'{name}' is not a known theme option"));
                    continue;
                }
            };
            if let Err(expected) = result {
                warnings.push(format!("'{name}' must be {expected}; the default value is used"));
            }
        }
        (t, warnings)
    }
}

/// Theme warnings of a project, including missing images (for "Validate" and "Export").
pub fn project_warnings(p: &Project) -> Vec<String> {
    let Ok(engine) = p.engine() else { return Vec::new() };
    let (theme, mut warnings) = Theme::load(engine.initial_vars());
    for file in [&theme.textbox, &theme.button, &theme.button_hover].into_iter().flatten() {
        if !p.game.join(file).is_file() && !p.game.join("images").join(file).is_file() {
            warnings.push(format!("the interface image '{file}' is missing"));
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;
    use renrs::project::THEMES;

    #[test]
    fn included_themes_are_valid_and_night_is_default() {
        let d = std::env::temp_dir().join(format!("renrs-temas-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut seen = Vec::new();
        for name in THEMES {
            let p = Project::create_with_theme(d.join(name), "x", name).unwrap();
            assert_eq!(project_warnings(&p), Vec::<String>::new(), "{name}");
            let theme = Theme::load(p.engine().unwrap().initial_vars()).0;
            assert!(!seen.contains(&theme), "{name} repite otro tema");
            seen.push(theme);
        }
        assert_eq!(seen[0], Theme::default());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn reports_errors_and_does_not_apply_them() {
        let vars = HashMap::from([
            ("gui.text_colour".to_string(), Value::Str("#fff".into())),
            ("gui.accent_color".to_string(), Value::Str("rosa".into())),
            ("gui.textbox_height".to_string(), Value::Int(900)),
            ("gui.text_size".to_string(), Value::Int(24)),
        ]);
        let (t, w) = Theme::load(&vars);
        assert_eq!(w.len(), 3, "{w:?}");
        assert_eq!((t.text_size, t.textbox_height), (24.0, 200.0));
    }
}

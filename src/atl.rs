//! ATL: animations declared with `transform name:`.
//!
//! Here there is only data and math: [`Transform::eval`] says how a sprite is `t` seconds
//! after it is shown. The frontend draws it.

/// Built-in positions of `at` (no need to declare them).
pub const POSITIONS: [&str; 9] =
    ["left", "center", "right", "truecenter", "top", "topleft", "topright", "offscreenleft", "offscreenright"];

/// One axis: the sprite edge is at `frac * stage + px - anchor * size`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Axis {
    pub frac: f32,
    pub px: f32,
    pub anchor: f32,
    /// Explicit `xanchor`/`yanchor`: kept when `xpos`/`ypos` change.
    fixed: Option<f32>,
}

impl Axis {
    /// Like `xalign`. Less than 0 or more than 1 means off screen.
    pub fn align(a: f32) -> Axis {
        let (frac, anchor) = if a < 0.0 {
            (0.0, -a)
        } else if a > 1.0 {
            (1.0, 2.0 - a)
        } else {
            (a, a)
        };
        Axis { frac, px: 0.0, anchor, fixed: None }
    }

    /// Coordinate of the left (or top) edge of something of size `size`.
    pub fn place(&self, stage: f32, size: f32, scale: f32) -> f32 {
        self.frac * stage + self.px * scale - self.anchor * size
    }

    fn lerp(a: Axis, b: Axis, t: f32) -> Axis {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Axis { frac: l(a.frac, b.frac), px: l(a.px, b.px), anchor: l(a.anchor, b.anchor), fixed: b.fixed }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pose {
    pub x: Axis,
    pub y: Axis,
    /// Offset in pixels of the virtual stage (1280×720).
    pub xoffset: f32,
    pub yoffset: f32,
    pub alpha: f32,
    pub zoom: f32,
    /// Degrees, clockwise.
    pub rotate: f32,
}

impl Pose {
    pub fn new(xalign: f32, yalign: f32) -> Pose {
        Pose {
            x: Axis::align(xalign),
            y: Axis::align(yalign),
            xoffset: 0.0,
            yoffset: 0.0,
            alpha: 1.0,
            zoom: 1.0,
            rotate: 0.0,
        }
    }

    pub fn lerp(a: Pose, b: Pose, t: f32) -> Pose {
        let l = |a: f32, b: f32| a + (b - a) * t;
        Pose {
            x: Axis::lerp(a.x, b.x, t),
            y: Axis::lerp(a.y, b.y, t),
            xoffset: l(a.xoffset, b.xoffset),
            yoffset: l(a.yoffset, b.yoffset),
            alpha: l(a.alpha, b.alpha),
            zoom: l(a.zoom, b.zoom),
            rotate: l(a.rotate, b.rotate),
        }
    }

    fn set(&mut self, p: &Prop) {
        let v = p.value;
        let pos = |axis: &mut Axis| {
            // Like in Ren'Py: an integer is pixels and a decimal is a fraction of the screen.
            (axis.frac, axis.px) = if p.pixels { (0.0, v) } else { (v, 0.0) };
            axis.anchor = axis.fixed.unwrap_or(0.0);
        };
        match p.name {
            Name::Xalign => self.x = Axis::align(v),
            Name::Yalign => self.y = Axis::align(v),
            Name::Xpos => pos(&mut self.x),
            Name::Ypos => pos(&mut self.y),
            Name::Xanchor => (self.x.anchor, self.x.fixed) = (v, Some(v)),
            Name::Yanchor => (self.y.anchor, self.y.fixed) = (v, Some(v)),
            Name::Xoffset => self.xoffset = v,
            Name::Yoffset => self.yoffset = v,
            Name::Alpha => self.alpha = v,
            Name::Zoom => self.zoom = v,
            Name::Rotate => self.rotate = v,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Name {
    Xalign,
    Yalign,
    Xpos,
    Ypos,
    Xanchor,
    Yanchor,
    Xoffset,
    Yoffset,
    Alpha,
    Zoom,
    Rotate,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prop {
    pub name: Name,
    pub value: f32,
    pub pixels: bool,
}

impl Prop {
    pub fn parse(name: &str, value: &str) -> Result<Prop, String> {
        let name = match name {
            "xalign" => Name::Xalign,
            "yalign" => Name::Yalign,
            "xpos" => Name::Xpos,
            "ypos" => Name::Ypos,
            "xanchor" => Name::Xanchor,
            "yanchor" => Name::Yanchor,
            "xoffset" => Name::Xoffset,
            "yoffset" => Name::Yoffset,
            "alpha" => Name::Alpha,
            "zoom" => Name::Zoom,
            "rotate" => Name::Rotate,
            other => return Err(format!("transform property not supported: '{other}'")),
        };
        let v: f32 = value
            .parse()
            .ok()
            .filter(|v: &f32| v.is_finite())
            .ok_or_else(|| format!("a number was expected, not '{value}'"))?;
        Ok(Prop { name, value: v, pixels: value.parse::<i64>().is_ok() })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Warper {
    Linear,
    Ease,
    Easein,
    Easeout,
}

impl Warper {
    pub fn parse(s: &str) -> Option<Warper> {
        Some(match s {
            "linear" => Warper::Linear,
            "ease" => Warper::Ease,
            "easein" => Warper::Easein,
            "easeout" => Warper::Easeout,
            _ => return None,
        })
    }

    /// The same curves as Ren'Py (`easein` slows at the end; `easeout` starts slowly).
    fn apply(self, t: f32) -> f32 {
        use std::f32::consts::{FRAC_PI_2, PI};
        match self {
            Warper::Linear => t,
            Warper::Ease => 0.5 - (PI * t).cos() / 2.0,
            Warper::Easein => (FRAC_PI_2 * t).sin(),
            Warper::Easeout => 1.0 - (FRAC_PI_2 * t).cos(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    Set(Vec<Prop>),
    Interp { warper: Warper, secs: f32, props: Vec<Prop> },
    Pause(f32),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Transform {
    pub name: String,
    pub steps: Vec<Step>,
    /// `None` = only once; `Some(None)` = endless `repeat`; `Some(Some(n))` = `n` turns.
    pub repeat: Option<Option<u32>>,
}

impl Transform {
    /// Duration of one turn.
    pub fn period(&self) -> f32 {
        self.steps
            .iter()
            .map(|s| match s {
                Step::Set(_) => 0.0,
                Step::Interp { secs, .. } | Step::Pause(secs) => *secs,
            })
            .sum()
    }

    /// State `t` seconds after the start, beginning from `base`.
    pub fn eval(&self, t: f32, base: Pose) -> Pose {
        let period = self.period();
        let mut pose = base;
        let mut left = t.max(0.0);
        let total = match self.repeat {
            None => 1,
            Some(n) => n.unwrap_or(u32::MAX),
        };
        let mut done = 0;
        while done < total {
            for step in &self.steps {
                match step {
                    Step::Set(props) => props.iter().for_each(|p| pose.set(p)),
                    Step::Pause(secs) => {
                        if left < *secs {
                            return pose;
                        }
                        left -= secs;
                    }
                    Step::Interp { warper, secs, props } => {
                        let mut end = pose;
                        props.iter().for_each(|p| end.set(p));
                        if left < *secs {
                            return Pose::lerp(pose, end, warper.apply(left / secs));
                        }
                        left -= secs;
                        pose = end;
                    }
                }
            }
            done += 1;
            // After the first turn the initial state does not change: full turns are skipped.
            if done == 1 && period > 0.0 && total > 1 {
                let skip = ((left / period).floor() as u32).min(total - 2);
                left -= skip as f32 * period;
                done += skip;
            }
        }
        pose
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(n: &str, v: &str) -> Prop {
        Prop::parse(n, v).unwrap()
    }

    fn lin(secs: f32, n: &str, v: &str) -> Step {
        Step::Interp { warper: Warper::Linear, secs, props: vec![p(n, v)] }
    }

    #[test]
    fn interpolates_repeats_and_stops() {
        let mut t = Transform {
            name: "a".into(),
            steps: vec![Step::Set(vec![p("yoffset", "0")]), lin(1.0, "yoffset", "-10"), lin(1.0, "yoffset", "0")],
            repeat: None,
        };
        let y = |t: &Transform, s: f32| t.eval(s, Pose::new(0.5, 1.0)).yoffset;
        assert_eq!(y(&t, 0.5), -5.0);
        assert_eq!(y(&t, 9.0), 0.0);
        t.repeat = Some(None);
        assert_eq!(y(&t, 3600.5), -5.0);
        t.repeat = Some(Some(2));
        assert_eq!(y(&t, 2.5), -5.0);
        assert_eq!(y(&t, 4.5), 0.0);
    }

    #[test]
    fn off_screen_positions_pixels_and_fractions() {
        let at = |a: Axis| a.place(1000.0, 100.0, 1.0);
        assert_eq!(at(Axis::align(-1.0)), -100.0);
        assert_eq!(at(Axis::align(0.5)), 450.0);
        assert_eq!(at(Axis::align(2.0)), 1000.0);
        let mut pose = Pose::new(0.5, 1.0);
        pose.set(&p("xpos", "200"));
        assert_eq!(at(pose.x), 200.0);
        pose.set(&p("xanchor", "0.5"));
        pose.set(&p("xpos", "0.5"));
        assert_eq!(at(pose.x), 450.0);
    }
}

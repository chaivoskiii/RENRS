//! Color tools that do not depend on macroquad (so they can be tested without a window).

pub type Rgb = (u8, u8, u8);

/// `#rrggbb` (o `#rgb`) → componentes.
pub fn parse_hex(hex: &str) -> Option<Rgb> {
    let h = hex.trim().strip_prefix('#')?;
    // Only digits: cutting an accented letter by bytes would crash the program.
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let digit = |s: &str| u8::from_str_radix(s, 16).ok();
    match h.len() {
        6 => Some((digit(&h[0..2])?, digit(&h[2..4])?, digit(&h[4..6])?)),
        3 => {
            let d = |i: usize| digit(&h[i..i + 1]).map(|v| v * 17);
            Some((d(0)?, d(1)?, d(2)?))
        }
        _ => None,
    }
}

/// Stable color made from a name; used for missing images
/// (a different placeholder background or sprite for each name).
pub fn placeholder_color(name: &str) -> Rgb {
    // FNV-1a
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    // Medium-low brightness colors so white text reads well on top.
    let ch = |shift: u32| 40 + ((h >> shift) & 0xff) as u16 * 90 / 255;
    (ch(0) as u8, ch(8) as u8, ch(16) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_of_6_and_3_digits() {
        assert_eq!(parse_hex("#c8ffc8"), Some((200, 255, 200)));
        assert_eq!(parse_hex("#f80"), Some((255, 136, 0)));
    }

    #[test]
    fn invalid_hex() {
        assert_eq!(parse_hex("c8ffc8"), None);
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#zzzzzz"), None);
    }

    #[test]
    fn placeholder_is_stable_and_differs_by_name() {
        assert_eq!(placeholder_color("bg cafeteria"), placeholder_color("bg cafeteria"));
        assert_ne!(placeholder_color("bg cafeteria"), placeholder_color("eileen feliz"));
    }
}

#[cfg(test)]
mod no_ascii_tests {
    use super::*;

    #[test]
    fn color_with_accents_does_not_crash() {
        assert_eq!(parse_hex("#aébcd"), None);
        assert_eq!(parse_hex("#é1"), None);
        assert_eq!(parse_hex("#+f+f+f"), None);
    }
}

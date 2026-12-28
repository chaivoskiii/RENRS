//! Line wrap and typewriter effect (no macroquad).

/// Splits `text` into lines that do not pass `max_w` using `measure`.
/// Respects explicit `\n` and splits words that do not fit alone.
pub fn wrap(text: &str, max_w: f32, measure: &dyn Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut cur = String::new();
        for word in para.split(' ').filter(|w| !w.is_empty()) {
            if cur.is_empty() {
                cur = word.to_string();
            } else {
                let cand = format!("{cur} {word}");
                if measure(&cand) <= max_w {
                    cur = cand;
                } else {
                    lines.push(std::mem::take(&mut cur));
                    cur = word.to_string();
                }
            }
            cut_long(&mut cur, &mut lines, max_w, measure);
        }
        lines.push(cur);
    }
    lines
}

/// If `cur` is wider than `max_w` (a huge word), cuts it by characters.
fn cut_long(cur: &mut String, lines: &mut Vec<String>, max_w: f32, measure: &dyn Fn(&str) -> f32) {
    while measure(cur) > max_w {
        let chars: Vec<char> = cur.chars().collect();
        if chars.len() <= 1 {
            break;
        }
        let mut k = 1;
        while k < chars.len() && measure(&chars[..=k].iter().collect::<String>()) <= max_w {
            k += 1;
        }
        lines.push(chars[..k].iter().collect());
        *cur = chars[k..].iter().collect();
    }
}

/// Splits `chars` into lines of maximum width `max_w`. Returns `[start, end)` index ranges.
///
/// `measure(a, b)` gives the width of `chars[a..b]`. Spaces between words are kept at the
/// end of each line (or dropped at the break), `\n` force a break and belong
/// to no line, and a word that does not fit alone is cut by characters. Working with
/// indexes keeps the style of each character (bold, color…).
pub fn wrap_ranges(chars: &[char], max_w: f32, measure: &dyn Fn(usize, usize) -> f32) -> Vec<(usize, usize)> {
    let n = chars.len();
    let mut lines = Vec::new();
    let mut i = 0;
    loop {
        let pend = chars[i..].iter().position(|&c| c == '\n').map_or(n, |p| i + p);
        let mut start = i;
        let mut accepted = i; // end of the last word accepted in the current line
        let mut pos = i;
        while pos < pend {
            while pos < pend && chars[pos] == ' ' {
                pos += 1;
            }
            let word_start = pos;
            while pos < pend && chars[pos] != ' ' {
                pos += 1;
            }
            if word_start == pos {
                break; // only spaces were left
            }
            if accepted > start && measure(start, pos) > max_w {
                lines.push((start, accepted));
                start = word_start;
            }
            accepted = pos;
            // Huge word: cut by characters until it fits.
            while accepted - start > 1 && measure(start, accepted) > max_w {
                let mut k = start + 1;
                while k < accepted && measure(start, k + 1) <= max_w {
                    k += 1;
                }
                lines.push((start, k));
                start = k;
            }
        }
        lines.push((start, pend));
        if pend >= n {
            break;
        }
        i = pend + 1;
    }
    lines
}

/// Picks the biggest size (between `max_size` and `min_size`) where `text` fits in `max_w`.
/// If it does not fit even at `min_size`, cuts it with `…`. `measure(text, size)` gives the width.
pub fn fit_size(
    measure: &dyn Fn(&str, f32) -> f32,
    text: &str,
    max_w: f32,
    max_size: f32,
    min_size: f32,
) -> (f32, String) {
    let mut size = max_size;
    while size > min_size && measure(text, size) > max_w {
        size = (size * 0.92).max(min_size);
    }
    if measure(text, size) <= max_w {
        return (size, text.to_string());
    }
    let chars: Vec<char> = text.chars().collect();
    let mut keep = chars.len();
    while keep > 0 {
        keep -= 1;
        let cut: String = chars[..keep].iter().collect::<String>() + "…";
        if measure(&cut, size) <= max_w {
            return (size, cut);
        }
    }
    (size, "…".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn wraps_by_words() {
        assert_eq!(wrap("hola mundo cruel", 10.0, &m), vec!["hola mundo", "cruel"]);
    }

    #[test]
    fn respects_explicit_breaks() {
        assert_eq!(wrap("a\nb", 10.0, &m), vec!["a", "b"]);
    }

    #[test]
    fn cuts_very_long_words() {
        let lines = wrap("abcdefghij", 4.0, &m);
        assert_eq!(lines, vec!["abcd", "efgh", "ij"]);
    }

    #[test]
    fn empty_text_gives_empty_line() {
        assert_eq!(wrap("", 10.0, &m), vec![""]);
    }

    fn ranges(text: &str, max_w: f32) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        let meas = |a: usize, b: usize| (b - a) as f32;
        wrap_ranges(&chars, max_w, &meas).into_iter().map(|(a, b)| chars[a..b].iter().collect()).collect()
    }

    #[test]
    fn ranges_wrap_words_and_keep_indexes() {
        assert_eq!(ranges("hola mundo cruel", 10.0), vec!["hola mundo", "cruel"]);
        assert_eq!(ranges("a\nb", 10.0), vec!["a", "b"]);
        assert_eq!(ranges("", 10.0), vec![""]);
        assert_eq!(ranges("abcdefghij", 4.0), vec!["abcd", "efgh", "ij"]);
        // Final spaces are not lost, and a long line loses no letters.
        let r = ranges("uno dos tres cuatro cinco", 9.0);
        assert_eq!(r.concat().replace(' ', ""), "unodostrescuatrocinco");
        assert!(r.iter().all(|l| l.trim_end().chars().count() <= 9), "{r:?}");
    }

    #[test]
    fn ranges_do_not_lose_or_duplicate_characters() {
        let text = "Un texto bastante largo con   espacios dobles\ny un salto de línea aquí";
        let chars: Vec<char> = text.chars().collect();
        let meas = |a: usize, b: usize| (b - a) as f32;
        let lines = wrap_ranges(&chars, 12.0, &meas);
        let mut last_end = 0;
        for (a, b) in lines {
            assert!(a >= last_end && b >= a, "rangos ordenados y sin solaparse");
            last_end = b;
        }
        assert!(last_end <= chars.len());
    }

    #[test]
    fn fit_size_reduce_y_luego_recorta() {
        let m = |s: &str, size: f32| s.chars().count() as f32 * size;
        // Fits at the maximum size.
        assert_eq!(fit_size(&m, "hola", 100.0, 20.0, 10.0), (20.0, "hola".to_string()));
        // Cabe reduciendo.
        let (size, t) = fit_size(&m, "hola mundo", 150.0, 20.0, 10.0);
        assert!((10.0..20.0).contains(&size) && t == "hola mundo", "{size} {t}");
        // Does not fit even at the minimum: cut with dots.
        let (size, t) = fit_size(&m, "una opción larguísima", 100.0, 20.0, 10.0);
        assert_eq!(size, 10.0);
        assert!(t.ends_with('…') && m(&t, size) <= 100.0, "{t}");
    }
}

//! Inline color markup for text: `"You hit the [#f80]fire imp[/] for [#f00/#300]12[/]!"`.
//!
//! - `[#rgb]` or `[#rrggbb]` sets the foreground color.
//! - `[#fg/#bg]` sets foreground and background.
//! - `[/]` returns to the previous colors.
//! - `[[` prints a literal `[`.
//!
//! Tags that are not understood are printed as they are.

use crate::color::Rgba;

/// A run of text with the colors it should be drawn in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Span {
    /// The text.
    pub text: String,
    /// Its colour.
    pub fg: Rgba,
    /// Its background.
    pub bg: Rgba,
}

fn parse_tag(tag: &str) -> Option<(Rgba, Option<Rgba>)> {
    let mut parts = tag.splitn(2, '/');
    let fg = parts.next()?;
    if !fg.starts_with('#') {
        return None;
    }
    let fg = Rgba::hex(fg)?;
    match parts.next() {
        None => Some((fg, None)),
        Some(bg) if bg.starts_with('#') => Some((fg, Some(Rgba::hex(bg)?))),
        Some(_) => None,
    }
}

/// Split marked-up text into colored spans.
pub fn parse(text: &str, fg: Rgba, bg: Rgba) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let mut stack = vec![(fg, bg)];
    let mut cur = String::new();
    let mut rest = text;

    fn flush(cur: &mut String, spans: &mut Vec<Span>, (fg, bg): (Rgba, Rgba)) {
        if !cur.is_empty() {
            spans.push(Span { text: std::mem::take(cur), fg, bg });
        }
    }

    while let Some(c) = rest.chars().next() {
        if c != '[' {
            cur.push(c);
            rest = &rest[c.len_utf8()..];
            continue;
        }
        if rest.starts_with("[[") {
            cur.push('[');
            rest = &rest[2..];
            continue;
        }
        if let Some(end) = rest.find(']') {
            let tag = &rest[1..end];
            let top = *stack.last().unwrap();
            if tag == "/" {
                flush(&mut cur, &mut spans, top);
                if stack.len() > 1 {
                    stack.pop();
                }
                rest = &rest[end + 1..];
                continue;
            }
            if let Some((nfg, nbg)) = parse_tag(tag) {
                flush(&mut cur, &mut spans, top);
                stack.push((nfg, nbg.unwrap_or(top.1)));
                rest = &rest[end + 1..];
                continue;
            }
        }
        cur.push('[');
        rest = &rest[1..];
    }
    flush(&mut cur, &mut spans, *stack.last().unwrap());
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans() {
        let w = Rgba::WHITE;
        let k = Rgba::BLACK;
        let s = parse("a [#f00]red[/] b", w, k);
        assert_eq!(s.len(), 3);
        assert_eq!(s[0].text, "a ");
        assert_eq!((s[1].text.as_str(), s[1].fg), ("red", Rgba::rgb(255, 0, 0)));
        assert_eq!((s[2].text.as_str(), s[2].fg), (" b", w));
    }

    #[test]
    fn bg_escape_and_unknown() {
        let s = parse("[#fff/#00f]x[/] [[y] [nope]", Rgba::WHITE, Rgba::BLACK);
        assert_eq!(s[0].bg, Rgba::rgb(0, 0, 255));
        assert_eq!(s[1].text, " [y] [nope]");
    }

    #[test]
    fn unclosed_bracket() {
        let s = parse("hp [ 3", Rgba::WHITE, Rgba::BLACK);
        assert_eq!(s[0].text, "hp [ 3");
    }
}

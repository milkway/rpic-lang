//! The little SVG a string may carry (#493).
//!
//! dpic copies a string into the `<text>` element as written, so a source can
//! say `"<tspan font-style=\"italic\">x</tspan>"` or `"&#945;"`, and
//! Circuit_macros' `svg.m4` text macros (`svg_it`, `svg_sub`, `svg_alpha`, …)
//! are built on that. rpic never copies raw text into its output — the same
//! source may come from a stranger — so it reads the string instead and
//! writes back only what it recognised:
//!
//! - **character references** `&#NNN;`, `&#xHH;` and the five XML names
//!   (`&amp;` `&lt;` `&gt;` `&quot;` `&apos;`) become the character;
//! - **`<tspan …>` … `</tspan>`** whose attributes are all in [`ATTRS`], with
//!   values made of a harmless alphabet, is written back as a tspan built
//!   from the parsed pieces.
//!
//! Everything else — another element, an attribute outside the list, a value
//! with a parenthesis or a colon, a stray `</tspan>` — stays what it was
//! before: literal characters, escaped. The output is therefore always
//! well-formed, and can hold no element but `tspan` and no attribute but
//! the presentation ones listed.
//!
//! A string with neither `&` nor `<` never reaches this module's parser.

/// Presentation attributes a `<tspan>` may carry. No `style`, no `class`, no
/// `id`, no event handlers, no links, nothing that takes a URL.
const ATTRS: &[&str] = &[
    "font-family",
    "font-size",
    "font-style",
    "font-weight",
    "font-variant",
    "text-decoration",
    "fill",
    "fill-opacity",
    "baseline-shift",
    "dx",
    "dy",
    "letter-spacing",
    "word-spacing",
];

/// Nested tspans beyond this depth are left as literal text.
const MAX_DEPTH: usize = 16;
/// Longest attribute value accepted.
const MAX_VALUE: usize = 80;

/// What a string turned out to hold.
pub(crate) struct Parsed {
    /// Content for a `<text>` element: escaped characters and vetted tspans.
    pub svg: String,
    /// The characters the reader sees: references decoded, tags removed.
    pub plain: String,
    /// Width in average-character units: one per visible character, scaled
    /// by the percentage `font-size` of the tspans around it.
    pub units: f64,
}

/// Whether `s` can hold anything this module reads. False for nearly every
/// string, which then takes the unchanged classic path.
pub(crate) fn may_have_markup(s: &str) -> bool {
    s.contains('&') || s.contains('<')
}

/// The visible characters of `s`.
pub(crate) fn plain(s: &str) -> std::borrow::Cow<'_, str> {
    if may_have_markup(s) {
        std::borrow::Cow::Owned(parse(s).plain)
    } else {
        std::borrow::Cow::Borrowed(s)
    }
}

/// Read `s`.
pub(crate) fn parse(s: &str) -> Parsed {
    let mut out = Parsed {
        svg: String::with_capacity(s.len() + 8),
        plain: String::with_capacity(s.len()),
        units: 0.0,
    };
    // The width scale of each open tspan (the product down to it).
    let mut open: Vec<f64> = Vec::new();
    let mut rest = s;
    while let Some(c) = rest.chars().next() {
        let scale = open.last().copied().unwrap_or(1.0);
        if c == '&' {
            if let Some((ch, len)) = reference(rest) {
                push_char(&mut out, ch, scale);
                rest = &rest[len..];
                continue;
            }
        } else if c == '<' {
            if let Some(len) = close_tag(rest) {
                if open.pop().is_some() {
                    out.svg.push_str("</tspan>");
                    rest = &rest[len..];
                    continue;
                }
            } else if open.len() < MAX_DEPTH
                && let Some((attrs, len)) = open_tag(rest)
            {
                out.svg.push_str("<tspan");
                let mut inner = scale;
                for (name, value) in &attrs {
                    // The value alphabet has no character XML escapes.
                    out.svg.push_str(&format!(" {name}=\"{value}\""));
                    if *name == "font-size"
                        && let Some(f) = percent(value)
                    {
                        inner = scale * f;
                    }
                }
                out.svg.push('>');
                open.push(inner);
                rest = &rest[len..];
                continue;
            }
        }
        push_char(&mut out, c, scale);
        rest = &rest[c.len_utf8()..];
    }
    for _ in open {
        out.svg.push_str("</tspan>");
    }
    out
}

fn push_char(out: &mut Parsed, c: char, scale: f64) {
    match c {
        '&' => out.svg.push_str("&amp;"),
        '<' => out.svg.push_str("&lt;"),
        '>' => out.svg.push_str("&gt;"),
        _ => out.svg.push(c),
    }
    out.plain.push(c);
    out.units += scale;
}

/// A character reference at the start of `s`: the character and the bytes
/// it took. Only characters XML 1.0 allows in a document.
fn reference(s: &str) -> Option<(char, usize)> {
    let end = s.bytes().take(12).position(|b| b == b';')?;
    let body = &s[1..end];
    let ch = match body {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        _ => {
            let digits = body.strip_prefix('#')?;
            let code = match digits
                .strip_prefix('x')
                .or_else(|| digits.strip_prefix('X'))
            {
                Some(hex) if !hex.is_empty() && hex.bytes().all(|b| b.is_ascii_hexdigit()) => {
                    u32::from_str_radix(hex, 16).ok()?
                }
                Some(_) => return None,
                None if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => {
                    digits.parse::<u32>().ok()?
                }
                None => return None,
            };
            let ch = char::from_u32(code)?;
            let allowed = matches!(ch, '\t' | '\n' | '\r')
                || (ch >= ' ' && !matches!(ch, '\u{7f}'..='\u{9f}' | '\u{fffe}' | '\u{ffff}'));
            if !allowed {
                return None;
            }
            ch
        }
    };
    Some((ch, end + 1))
}

/// `</tspan>` at the start of `s`, with optional space before the `>`.
fn close_tag(s: &str) -> Option<usize> {
    let after = s.strip_prefix("</tspan")?;
    let trimmed = after.trim_start_matches(is_space);
    trimmed.strip_prefix('>')?;
    Some(s.len() - trimmed.len() + 1)
}

/// `<tspan a="v" …>` at the start of `s`: its attributes (empty values
/// dropped) and the bytes it took. `None` unless every attribute is in
/// [`ATTRS`], appears once and has an acceptable value.
fn open_tag(s: &str) -> Option<(Vec<(&'static str, &str)>, usize)> {
    let mut rest = s.strip_prefix("<tspan")?;
    let mut attrs: Vec<(&'static str, &str)> = Vec::new();
    let mut seen: Vec<&'static str> = Vec::new();
    loop {
        let trimmed = rest.trim_start_matches(is_space);
        if let Some(after) = trimmed.strip_prefix('>') {
            return Some((attrs, s.len() - after.len()));
        }
        // An attribute needs space before it (`<tspanx>` is not a tspan).
        if trimmed.len() == rest.len() {
            return None;
        }
        let name_len = trimmed
            .bytes()
            .position(|b| !(b.is_ascii_lowercase() || b == b'-'))?;
        let name = ATTRS.iter().copied().find(|a| *a == &trimmed[..name_len])?;
        if seen.contains(&name) {
            return None;
        }
        seen.push(name);
        let after = trimmed[name_len..].trim_start_matches(is_space);
        let after = after.strip_prefix('=')?.trim_start_matches(is_space);
        let quote = after.chars().next().filter(|q| *q == '"' || *q == '\'')?;
        let body = &after[1..];
        let end = body.find(quote)?;
        let value = body[..end].trim_matches(is_space);
        if value.len() > MAX_VALUE || !value.bytes().all(value_byte) {
            return None;
        }
        if !value.is_empty() {
            attrs.push((name, value));
        }
        rest = &body[end + 1..];
    }
}

fn is_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

/// The alphabet of an attribute value: enough for lengths, percentages,
/// keywords, colour names, `#rrggbb` and font-family lists; nothing that
/// can open a function (`url(`), a declaration or an entity.
fn value_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b' ' | b',' | b'.' | b'%' | b'#' | b'+' | b'-' | b'_')
}

/// `70%` → 0.7.
fn percent(value: &str) -> Option<f64> {
    let f = value.strip_suffix('%')?.trim().parse::<f64>().ok()? / 100.0;
    (f.is_finite() && f > 0.0).then_some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn svg(s: &str) -> String {
        parse(s).svg
    }

    #[test]
    fn references_become_characters_and_are_escaped_again() {
        let p = parse("&#945;&#x3b2; &amp; &lt;b&gt; &quot;q&apos;");
        assert_eq!(p.plain, "αβ & <b> \"q'");
        assert_eq!(p.svg, "αβ &amp; &lt;b&gt; \"q'");
        assert_eq!(p.units, 12.0);
    }

    #[test]
    fn what_is_not_a_reference_stays_literal() {
        for s in [
            "AT&T",
            "a & b",
            "&nbsp;",
            "&#;",
            "&#x;",
            "&#xZZ;",
            "&#0;",
            "&#27;",
            "&#1114112;",
            "&#55296;",
        ] {
            let p = parse(s);
            assert_eq!(p.plain, s, "{s}");
            assert_eq!(p.svg, s.replace('&', "&amp;"), "{s}");
        }
    }

    #[test]
    fn a_tspan_with_presentation_attributes_is_kept() {
        let p = parse("x<tspan font-style=\"italic\">y</tspan>z");
        assert_eq!(p.svg, "x<tspan font-style=\"italic\">y</tspan>z");
        assert_eq!(p.plain, "xyz");
        assert_eq!(p.units, 3.0);
    }

    #[test]
    fn the_subscript_of_svg_m4_reads_whole() {
        // What `svg_sub(1)` expands to: a newline inside the tag, an empty
        // `dx`, and a second tspan that undoes the shift.
        let s = "V<tspan font-size=\"70%\"\n dy=\"0.66ex\" dx=\"\">1</tspan><tspan\n font-size=\"70%\" dy=\"-0.66ex\"\n dx=\"-0.5ex\"> </tspan>";
        let p = parse(s);
        assert_eq!(
            p.svg,
            "V<tspan font-size=\"70%\" dy=\"0.66ex\">1</tspan><tspan font-size=\"70%\" dy=\"-0.66ex\" dx=\"-0.5ex\"> </tspan>"
        );
        assert_eq!(p.plain, "V1 ");
        assert!((p.units - 2.4).abs() < 1e-12);
    }

    #[test]
    fn nesting_multiplies_the_size_and_unclosed_tspans_are_closed() {
        let p = parse("<tspan font-size='50%'>a<tspan font-size='50%'>b");
        assert_eq!(
            p.svg,
            "<tspan font-size=\"50%\">a<tspan font-size=\"50%\">b</tspan></tspan>"
        );
        assert!((p.units - 0.75).abs() < 1e-12);
    }

    #[test]
    fn anything_else_stays_escaped_text() {
        for s in [
            "<b>x</b>",
            "<script>alert(1)</script>",
            "<tspan onclick=\"x\">a",
            "<tspan style=\"fill:red\">a",
            "<tspan fill=\"url(#g)\">a",
            "<tspan fill=\"red\" fill=\"blue\">a",
            "<tspan fill=red>a",
            "<tspan fill=\"a\"b>a",
            "<tspanx>a",
            "<tspan/>",
            "<tspan fill=\"red\"",
            "a</tspan>b",
            "<TSPAN>a",
            "<a href=\"javascript:alert(1)\">x</a>",
        ] {
            let p = parse(s);
            assert!(!p.svg.contains('<'), "{s} → {}", p.svg);
            assert_eq!(p.plain, s, "{s}");
        }
    }

    #[test]
    fn a_reference_inside_a_value_refuses_the_tag() {
        // The tag is text, and the reference in it is read as in any text.
        let p = parse("<tspan fill=\"a&quot;b\">a");
        assert_eq!(p.svg, "&lt;tspan fill=\"a\"b\"&gt;a");
        assert_eq!(p.plain, "<tspan fill=\"a\"b\">a");
    }

    #[test]
    fn a_refused_tag_leaves_its_closing_tag_literal_too() {
        assert_eq!(
            svg("<tspan class=\"k\">a</tspan>"),
            "&lt;tspan class=\"k\"&gt;a&lt;/tspan&gt;"
        );
    }

    #[test]
    fn the_output_never_holds_an_unvetted_angle_bracket() {
        // Every `<` in the output opens `<tspan` or `</tspan>`, whatever
        // prefix of a hostile string is fed in.
        let hostile = "<tspan fill=\"red\"><tspan dx='1'></tspan x><svg onload=a><tspan\tfill = \"#fff\" >&#60;script&#62;</tspan >&lt;/text&gt;<tspan fill=\"&#34;>";
        for end in 0..=hostile.len() {
            if !hostile.is_char_boundary(end) {
                continue;
            }
            let out = svg(&hostile[..end]);
            let mut depth = 0i32;
            let mut rest = out.as_str();
            while let Some(i) = rest.find('<') {
                rest = &rest[i..];
                if let Some(r) = rest.strip_prefix("</tspan>") {
                    depth -= 1;
                    rest = r;
                } else {
                    let r = rest.strip_prefix("<tspan").expect("only tspans");
                    let close = r.find('>').expect("closed tag");
                    assert!(!r[..close].contains('<'));
                    depth += 1;
                    rest = &r[close..];
                }
                assert!(depth >= 0);
            }
            assert_eq!(depth, 0, "{out}");
        }
    }

    #[test]
    fn depth_is_bounded() {
        let s = "<tspan>".repeat(MAX_DEPTH + 3);
        let out = svg(&s);
        assert_eq!(out.matches("<tspan>").count(), MAX_DEPTH);
        assert_eq!(out.matches("&lt;tspan&gt;").count(), 3);
    }
}

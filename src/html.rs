//! Canvas HTML (descriptions, pages, announcements) to compact plain text plus its links.
//! A small forgiving scanner, not a browser: output is for reading, not rendering.

#[derive(Debug, Default, PartialEq)]
pub struct Doc {
    pub text: String,
    /// `(label, href)` in document order, deduplicated.
    pub links: Vec<(String, String)>,
}

pub fn to_text(html: &str) -> Doc {
    let mut out = String::with_capacity(html.len() / 2);
    let mut links: Vec<(String, String)> = Vec::new();
    let mut open_link: Option<(String, usize)> = None;
    let mut skip_until: Option<&'static str> = None;
    let mut pre = 0_usize;
    let mut rest = html;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if skip_until.is_none() {
                push_text(&mut out, rest, pre > 0);
            }
            break;
        };
        if skip_until.is_none() {
            push_text(&mut out, &rest[..lt], pre > 0);
        }
        rest = &rest[lt..];
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |end| &rest[end + 3..]);
            continue;
        }
        let Some(gt) = rest.find('>') else {
            break;
        };
        let tag = &rest[1..gt];
        rest = &rest[gt + 1..];
        let closing = tag.starts_with('/');
        let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
        if let Some(end) = skip_until {
            if closing && name == end {
                skip_until = None;
            }
            continue;
        }
        match (name.as_str(), closing) {
            ("script" | "style" | "noscript" | "template", false) => {
                skip_until = Some(match name.as_str() {
                    "script" => "script",
                    "style" => "style",
                    "noscript" => "noscript",
                    _ => "template",
                })
            }
            ("br", _) => out.push('\n'),
            ("li", false) => {
                newline(&mut out);
                out.push_str("- ");
            }
            ("pre", false) => {
                pre += 1;
                newline(&mut out);
            }
            ("pre", true) => {
                pre = pre.saturating_sub(1);
                newline(&mut out);
            }
            ("td" | "th", true) => out.push_str(" | "),
            ("p" | "div" | "ul" | "ol" | "table" | "tr" | "blockquote" | "section" | "article" | "header" | "footer" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" | "dl" | "dt" | "dd" | "figure", _) => paragraph(&mut out),
            ("a", false) => {
                if let Some(href) = attribute(tag, "href") {
                    open_link = Some((href, out.len()));
                }
            }
            ("a", true) => {
                if let Some((href, start)) = open_link.take() {
                    let label = out.get(start..).unwrap_or("").trim().to_string();
                    if !href.starts_with("javascript:") && !href.starts_with('#') && !links.iter().any(|(_, existing)| *existing == href) {
                        links.push((label, href));
                    }
                }
            }
            ("img", _) => {
                if let Some(alt) = attribute(tag, "alt").filter(|alt| !alt.trim().is_empty()) {
                    out.push_str(&format!("[image: {}]", alt.trim()));
                }
            }
            ("iframe", false) => {
                if let Some(src) = attribute(tag, "src") {
                    links.push(("embedded".into(), src));
                }
            }
            _ => {}
        }
    }
    Doc { text: tidy(&out), links }
}

fn push_text(out: &mut String, raw: &str, preformatted: bool) {
    let decoded = decode_entities(raw);
    if preformatted {
        out.push_str(&decoded);
        return;
    }
    for (index, word) in decoded.split(|c: char| c.is_whitespace()).enumerate() {
        if index > 0 && !out.ends_with([' ', '\n']) && !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
}

fn newline(out: &mut String) {
    while out.ends_with(' ') {
        out.pop();
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

fn paragraph(out: &mut String) {
    newline(out);
    if !out.is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
}

fn tidy(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut blank = 0;
    for line in text.lines() {
        let line = line.trim_end();
        let line = line.trim_start_matches(' ');
        if line.is_empty() {
            blank += 1;
            continue;
        }
        if !result.is_empty() {
            result.push_str(if blank > 0 { "\n\n" } else { "\n" });
        }
        blank = 0;
        result.push_str(line);
    }
    result
}

fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut search = 0;
    while let Some(found) = lower[search..].find(name) {
        let at = search + found;
        search = at + name.len();
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = lower[at + name.len()..].trim_start();
        if !before_ok || !after.starts_with('=') {
            continue;
        }
        let value_start = tag.len() - after.len() + 1;
        let value = tag[value_start..].trim_start();
        let parsed = match value.chars().next()? {
            quote @ ('"' | '\'') => value[1..].split(quote).next().unwrap_or(""),
            _ => value.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or(""),
        };
        return Some(decode_entities(parsed));
    }
    None
}

pub fn decode_entities(raw: &str) -> String {
    if !raw.contains('&') {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp..];
        let end = rest.find(';').filter(|&end| end <= 10);
        let decoded = end.and_then(|end| entity(&rest[1..end]).map(|c| (c, end)));
        match decoded {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn entity(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let code = match number.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => number.parse().ok()?,
        };
        return char::from_u32(code).filter(|c| !c.is_control() || *c == '\n' || *c == '\t');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" | "ensp" | "emsp" | "thinsp" => ' ',
        "mdash" => '—',
        "ndash" => '–',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "bull" => '•',
        "middot" => '·',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "deg" => '°',
        "times" => '×',
        "divide" => '÷',
        "plusmn" => '±',
        "frac12" => '½',
        "frac14" => '¼',
        "frac34" => '¾',
        "sup2" => '²',
        "sup3" => '³',
        "micro" => 'µ',
        "para" => '¶',
        "sect" => '§',
        "le" => '≤',
        "ge" => '≥',
        "ne" => '≠',
        "rarr" => '→',
        "larr" => '←',
        "check" => '✓',
        "pi" => 'π',
        "alpha" => 'α',
        "beta" => 'β',
        "Delta" => 'Δ',
        "delta" => 'δ',
        "theta" => 'θ',
        "lambda" => 'λ',
        "mu" => 'μ',
        "sigma" => 'σ',
        "Sigma" => 'Σ',
        "infin" => '∞',
        "radic" => '√',
        "euro" => '€',
        "pound" => '£',
        "cent" => '¢',
        "zwnj" => '\u{200C}',
        "zwj" => '\u{200D}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn structure_entities_and_links_survive() {
        let doc = to_text("<h2>Lab&nbsp;4</h2><p>Read <a href=\"/courses/1/files/9\">the template</a> &amp; answer:</p><ul><li>Q1 &mdash; why?</li><li>Q2</li></ul><script>alert(1)</script><p>Due&#160;Friday</p>");
        assert_eq!(doc.text, "Lab 4\n\nRead the template & answer:\n\n- Q1 — why?\n- Q2\n\nDue Friday");
        assert_eq!(doc.links, vec![("the template".to_string(), "/courses/1/files/9".to_string())]);
    }

    #[test]
    fn malformed_html_never_panics() {
        for input in ["<", "<a href=", "&#xFFFFFFFF;", "<p>unclosed", "a < b > c", "<!-- open", "&;&&#;"] {
            let _ = to_text(input);
        }
        assert_eq!(to_text("x &unknown; y").text, "x &unknown; y");
    }
}

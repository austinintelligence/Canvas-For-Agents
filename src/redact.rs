//! Redaction: one boundary every string passes through before it is printed.
//! Removes signed links, session tokens, Canvas tokens, and invisible-text tricks.
//! Ported unchanged from 1.1 (`render.rs`), where it was hardened against real Canvas data.
pub fn is_sensitive_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    let compact = key.replace(['_', '-'], "");
    key == "ics"
        || key == "token"
        || key.ends_with("_token")
        || key.contains("secure_params")
        || key.contains("access_token")
        || key.contains("refresh_token")
        || key.contains("client_secret")
        || key.contains("api_key")
        || key == "secret"
        || key == "password"
        || key.contains("session_token")
        || key.contains("csrf_token")
        || key.contains("authorization")
        || key.contains("cookie")
        || key.contains("preview_url")
        || key == "blob"
        // Institutional login and SIS identifiers are not needed by an agent (SPEC: minimize identifiers).
        || matches!(key.as_str(), "login_id" | "sis_user_id" | "sis_login_id" | "integration_id" | "lti_user_id")
        || matches!(compact.as_str(), "accesstoken" | "refreshtoken" | "clientsecret" | "apikey")
}
/// Remove secrets and invisible-text tricks from one string. A lone URL or path is judged
/// as a whole; prose is scanned token by token so one signed link does not erase the rest.
pub fn scrub_string(value: &str) -> String {
    let value = clean_characters(value);
    let lower = value.to_ascii_lowercase();
    if lower.contains("/feeds/calendars/") && !value.contains(char::is_whitespace) {
        return "[private calendar feed removed]".to_string();
    }
    if value.split_once(':').is_some_and(|(scheme, rest)| scheme.eq_ignore_ascii_case("bearer") && !rest.trim().is_empty()) || lower.contains("authorization: bearer ") {
        return "[bearer credential removed]".to_string();
    }
    if !value.contains(char::is_whitespace) && (value.starts_with('/') || lower.contains("://")) {
        if let Some((start, end)) = embedded_url_span(&value)
            && let Some(marker) = scrub_url_token(&value[start..end])
        {
            return format!("{}{}{}", &value[..start], marker, &value[end..]);
        }
        return scrub_url_token(&value).or_else(|| has_credential_param(&lower).then(|| "[credential-bearing text removed]".to_string())).unwrap_or(value);
    }
    let mut output = String::with_capacity(value.len());
    let mut previous_word = String::new();
    for piece in value.split_inclusive(char::is_whitespace) {
        let word = piece.trim_end_matches(char::is_whitespace);
        let spacing = &piece[word.len()..];
        // A URL can sit inside markup such as `[label](https://...)`; redact the URL, keep its surroundings.
        if let Some((start, end)) = embedded_url_span(word)
            && let Some(marker) = scrub_url_token(&word[start..end])
        {
            output.push_str(&word[..start]);
            output.push_str(&marker);
            output.push_str(&word[end..]);
            output.push_str(spacing);
            previous_word = word.to_string();
            continue;
        }
        let core = word.trim_matches(|c: char| matches!(c, '(' | ')' | '<' | '>' | '"' | '\'' | '[' | ']' | ',' | ';' | '!' | '.' | '?')).trim_end_matches(':');
        let core_lower = core.to_ascii_lowercase();
        let replacement = if core_lower.contains("/feeds/calendars/") {
            Some("[private calendar feed removed]".to_string())
        } else if core_lower.contains("://") || (core.starts_with('/') && core.contains('?')) {
            // A link that does not parse still gets the credential-parameter check.
            scrub_url_token(core).or_else(|| has_credential_param(&core_lower).then(|| "[credential-bearing text removed]".to_string()))
        } else if looks_like_canvas_token(core) {
            Some("[Canvas token removed]".to_string())
        } else if previous_word.eq_ignore_ascii_case("bearer") && core.len() >= 16 {
            Some("[bearer credential removed]".to_string())
        } else if has_credential_param(&core_lower) {
            Some("[credential-bearing text removed]".to_string())
        } else {
            None
        };
        match replacement {
            Some(marker) => output.push_str(&word.replacen(core, &marker, 1)),
            None => output.push_str(word),
        }
        output.push_str(spacing);
        previous_word = core.to_string();
    }
    output
}
/// Drop control characters (keeping newlines and tabs) and invisible format characters that can
/// hide instructions from a human reviewer: bidi overrides/isolates, zero-width space, word joiners,
/// a mid-text BOM, and Unicode tag characters. ZWJ/ZWNJ and LRM/RLM are kept for real scripts.
/// Remove invisible format characters that can hide or reorder text (see [`clean_characters`]).
pub fn strip_hidden_characters(value: &str) -> String {
    value.chars().filter(|&c| !is_hidden_character(c)).collect()
}
fn is_hidden_character(c: char) -> bool {
    matches!(c as u32, 0x200B | 0x2060..=0x2064 | 0x202A..=0x202E | 0x2066..=0x2069 | 0xFEFF | 0xE0000..=0xE007F)
}
fn clean_characters(value: &str) -> String {
    let hidden = is_hidden_character;
    if !value.chars().any(|c| (c.is_control() && c != '\n' && c != '\t') || hidden(c) || c == '\r') {
        return value.to_string();
    }
    value.replace("\r\n", "\n").chars().map(|c| if c == '\r' { '\n' } else { c }).filter(|&c| !hidden(c) && (!c.is_control() || c == '\n' || c == '\t')).collect()
}
const CREDENTIAL_PARAMS: &[&str] = &["token", "access_token", "session_token", "refresh_token", "id_token", "client_secret", "signature", "sig", "verifier", "oauth_signature", "api_key", "apikey", "x-amz-signature", "x-amz-credential", "x-amz-security-token", "x-goog-signature", "x-goog-credential"];
/// `key=` for a credential key, at a parameter boundary (so `design=` does not match `sig=`).
fn has_credential_param(lower: &str) -> bool {
    CREDENTIAL_PARAMS.iter().any(|key| {
        let needle = format!("{key}=");
        lower.match_indices(&needle).any(|(index, _)| index == 0 || lower[..index].ends_with(['?', '&', ';', ',', ' ', '(', '#']))
    })
}
/// Canvas personal access tokens look like `<digits>~<long alphanumeric>`.
pub fn looks_like_canvas_token(value: &str) -> bool {
    value.split_once('~').is_some_and(|(prefix, secret)| !prefix.is_empty() && prefix.len() <= 10 && prefix.bytes().all(|b| b.is_ascii_digit()) && secret.len() >= 30 && secret.bytes().all(|b| b.is_ascii_alphanumeric()))
}
/// Byte span of the first http(s) URL inside a word, ending at the first closing delimiter.
fn embedded_url_span(word: &str) -> Option<(usize, usize)> {
    let lower = word.to_ascii_lowercase();
    let start = ["https://", "http://"].iter().filter_map(|scheme| lower.find(scheme)).min()?;
    let end = word[start..].find([')', ']', '>', '"', '\'', ',', ';']).map_or(word.len(), |offset| start + offset);
    Some((start, end))
}
/// `Some(marker)` when a URL or path carries credentials; ordinary fragments like `#heading=h.1` are kept.
fn scrub_url_token(token: &str) -> Option<String> {
    let parsed = match url::Url::parse(token) {
        Ok(parsed) => parsed,
        Err(_) if token.starts_with('/') => url::Url::parse(&format!("https://canvas.invalid{token}")).ok()?,
        Err(_) => return None,
    };
    if !parsed.username().is_empty() || parsed.password().is_some() || parsed.fragment().is_some_and(|fragment| has_credential_param(&fragment.to_ascii_lowercase())) {
        return Some("[credential-bearing URL removed]".to_string());
    }
    let sensitive_query = parsed.query_pairs().any(|(key, _)| {
        let key = key.to_ascii_lowercase();
        key == "expires" || key.starts_with("x-amz-") || key.starts_with("x-goog-") || CREDENTIAL_PARAMS.contains(&key.as_str())
    });
    sensitive_query.then(|| "[signed URL removed]".to_string())
}

/// Scrub every string inside a JSON value and drop sensitive keys (used for `canvas api`).
pub fn scrub_value(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => *text = scrub_string(text),
        serde_json::Value::Array(items) => items.iter_mut().for_each(scrub_value),
        serde_json::Value::Object(map) => {
            map.retain(|key, _| !is_sensitive_key(key));
            map.values_mut().for_each(scrub_value);
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_and_hidden_text_are_removed() {
        assert_eq!(scrub_string("https://user:secret@school.test/file"), "[credential-bearing URL removed]");
        assert_eq!(scrub_string("https://school.test/file#access_token=secret"), "[credential-bearing URL removed]");
        assert_eq!(scrub_string("https://storage.test/file?X-Goog-Signature=secret"), "[signed URL removed]");
        assert_eq!(scrub_string("Authorization: Bearer secret"), "[bearer credential removed]");
    }
    #[test]
    fn prose_keeps_structure_and_loses_only_the_secret() {
        // Built at runtime so the repository itself never contains a token-shaped literal.
        let fake_token = format!("1234~{}", "Ab9".repeat(14));
        assert_eq!(scrub_string(&format!("token {fake_token} leaked")), "token [Canvas token removed] leaked");
        assert_eq!(scrub_string("use Bearer abcdefghijklmnop1234 here"), "use Bearer [bearer credential removed] here");
        assert_eq!(scrub_string("design=modern layout"), "design=modern layout", "sig= only matches at a parameter boundary");
        assert_eq!(scrub_string("https://docs.google.com/document/d/x/edit#heading=h.1"), "https://docs.google.com/document/d/x/edit#heading=h.1");
        assert_eq!(scrub_string("Ignore\u{202E}txt.exe\u{E0041}\u{200B} hidden"), "Ignoretxt.exe hidden", "bidi overrides, tag and zero-width characters are stripped");
        assert_eq!(scrub_string("caf\u{00E9} \u{200D}"), "caf\u{00E9} \u{200D}", "real text and joiners are kept");
    }

    #[test]
    fn unparseable_links_and_markup_are_still_scrubbed() {
        assert_eq!(scrub_string("https://[bad-host/a?verifier=s123"), "[credential-bearing text removed]");
        assert_eq!(scrub_string("[link](https://files.test/a?verifier=s123)"), "[link]([signed URL removed])");
        assert_eq!(scrub_string("download?session_token=secret"), "[credential-bearing text removed]");
        assert_eq!(scrub_string("See (https://docs.google.com/document/d/x#heading=h.1) for details"), "See (https://docs.google.com/document/d/x#heading=h.1) for details");
    }
}

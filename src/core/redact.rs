use std::path::Path;

/// Redacts username segments in filesystem paths for safe public sharing.
/// When `redact` is false, returns the normalized forward-slash path as-is.
pub fn redact_path(path: &Path, home_dir: Option<&Path>, redact: bool) -> String {
    let raw = normalize_slashes(&path.to_string_lossy());
    if !redact {
        return raw;
    }

    let mut out = if let Some(home) = home_dir {
        let home_norm = normalize_slashes(&home.to_string_lossy());
        let home_trimmed = home_norm.trim_end_matches('/');
        if !home_trimmed.is_empty() && starts_with_ci(&raw, home_trimmed) {
            let rest = &raw[home_trimmed.len()..];
            if rest.is_empty() || rest.starts_with('/') {
                format!("~{rest}")
            } else {
                raw.clone()
            }
        } else {
            raw.clone()
        }
    } else {
        raw.clone()
    };

    out = redact_known_user_prefixes(&out);
    out
}

/// Redacts any embedded user directory segments in arbitrary strings (e.g. warnings).
pub fn redact_text(input: &str, home_dir: Option<&Path>, redact: bool) -> String {
    if !redact {
        return input.to_string();
    }
    let mut out = normalize_slashes(input);
    if let Some(home) = home_dir {
        let home_norm = normalize_slashes(&home.to_string_lossy());
        let home_trimmed = home_norm.trim_end_matches('/');
        if !home_trimmed.is_empty() {
            out = replace_ci(&out, home_trimmed, "~");
        }
    }
    redact_known_user_prefixes(&out)
}

fn normalize_slashes(s: &str) -> String {
    s.replace('\\', "/")
}

fn starts_with_ci(haystack: &str, prefix: &str) -> bool {
    if haystack.len() < prefix.len() {
        return false;
    }
    haystack
        .as_bytes()
        .iter()
        .zip(prefix.as_bytes().iter())
        .all(|(a, b)| a.eq_ignore_ascii_case(b))
}

fn replace_ci(haystack: &str, needle: &str, replacement: &str) -> String {
    if needle.is_empty() {
        return haystack.to_string();
    }
    let lower_h = haystack.to_ascii_lowercase();
    let lower_n = needle.to_ascii_lowercase();
    let mut result = String::with_capacity(haystack.len());
    let mut last = 0;
    for (idx, _) in lower_h.match_indices(&lower_n) {
        result.push_str(&haystack[last..idx]);
        result.push_str(replacement);
        last = idx + needle.len();
    }
    result.push_str(&haystack[last..]);
    result
}

fn redact_known_user_prefixes(s: &str) -> String {
    let mut out = s.to_string();
    for marker in ["/Users/", "/home/", ":/Users/"] {
        out = redact_after_marker(&out, marker);
    }
    out
}

fn redact_after_marker(input: &str, marker: &str) -> String {
    let lower_in = input.to_ascii_lowercase();
    let lower_m = marker.to_ascii_lowercase();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0;

    while let Some(rel) = lower_in[cursor..].find(&lower_m) {
        let start = cursor + rel;
        let user_start = start + marker.len();
        result.push_str(&input[cursor..user_start]);

        let rest = &input[user_start..];
        let user_end_rel = rest.find(['/', ' ', '"', '\'', ')']).unwrap_or(rest.len());
        let user_seg = &rest[..user_end_rel];
        if user_seg.is_empty() || user_seg == "<user>" {
            result.push_str(user_seg);
        } else {
            result.push_str("<user>");
        }
        cursor = user_start + user_end_rel;
    }
    result.push_str(&input[cursor..]);
    result
}

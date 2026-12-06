/// Replaces `:key`, `:Key`, and `:KEY` placeholders in a single pass.
///
/// Longer placeholder keys are matched before shorter prefixes so `:name_full` is never
/// partially replaced by `:name`, and replacement values containing colons are inserted verbatim
/// without being re-scanned.
#[must_use]
pub fn apply_replacements(line: &str, replacements: &[(&str, &str)]) -> String {
    if replacements.is_empty() || !line.contains(':') {
        return line.to_owned();
    }

    let mut pairs: Vec<(&str, &str)> = replacements
        .iter()
        .copied()
        .filter(|(key, _)| !key.is_empty())
        .collect();

    if pairs.is_empty() {
        return line.to_owned();
    }

    pairs.sort_by_key(|a| std::cmp::Reverse(a.0.len()));

    let mut output = String::with_capacity(line.len());
    let mut rest = line;

    while let Some(colon) = rest.find(':') {
        output.push_str(&rest[..colon]);
        let after_colon = &rest[colon + 1..];

        if let Some((matched_len, replacement)) = match_placeholder(after_colon, &pairs) {
            output.push_str(&replacement);
            rest = &after_colon[matched_len..];
        } else {
            output.push(':');
            rest = after_colon;
        }
    }

    output.push_str(rest);
    output
}

fn match_placeholder(after_colon: &str, pairs: &[(&str, &str)]) -> Option<(usize, String)> {
    for &(key, value) in pairs {
        if let Some(candidate) = take_same_char_len(after_colon, key) {
            if candidate == key {
                return Some((candidate.len(), value.to_owned()));
            }
            if candidate == key.to_uppercase() {
                return Some((candidate.len(), value.to_uppercase()));
            }
            if candidate == capitalize_first(key) {
                return Some((candidate.len(), capitalize_first(value)));
            }
        }
    }

    None
}

fn take_same_char_len<'a>(haystack: &'a str, key: &str) -> Option<&'a str> {
    let key_chars = key.chars().count();
    let mut indices = haystack.char_indices();
    for _ in 0..key_chars {
        indices.next()?;
    }

    let end = indices.next().map_or(haystack.len(), |(idx, _)| idx);
    Some(&haystack[..end])
}

fn capitalize_first(input: &str) -> String {
    let mut chars = input.chars();
    match chars.next() {
        Some(first) => {
            let mut result = first.to_uppercase().to_string();
            result.push_str(chars.as_str());
            result
        }
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_lowercase_capitalized_and_uppercase_placeholders() {
        let result = apply_replacements(
            "Welcome, :name! Hello :Name and :NAME.",
            &[("name", "dayle")],
        );
        assert_eq!(result, "Welcome, dayle! Hello Dayle and DAYLE.");
    }

    #[test]
    fn prefers_longer_keys_and_does_not_re_substitute_values() {
        let result = apply_replacements(
            ":name and :name_full",
            &[("name", ":name_full"), ("name_full", "Taylor Otwell")],
        );
        assert_eq!(result, ":name_full and Taylor Otwell");
    }
}

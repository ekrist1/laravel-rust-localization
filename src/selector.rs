/// Selects the appropriate plural form from a Laravel-style pipe-delimited translation line.
///
/// Mirrors Laravel's `MessageSelector`:
/// - Simple singular/plural segments: `"There is one apple|There are many apples"`
/// - Exact numeric selectors: `"{0} There are none|{1} There is one|[2,*] There are :count"`
/// - Inclusive ranges with `*` open bounds: `"[1,19] There are some|[20,*] There are many"`
///   (`{` and `[` are interchangeable, as in Laravel)
/// - Locale-aware plural rules when no explicit selector matches. When the line has no segment
///   for the computed plural form, the first segment is used.
#[must_use]
pub fn choose(line: &str, count: i64, locale: &str) -> String {
    let segments: Vec<&str> = line.split('|').collect();

    if let Some(matched) = segments
        .iter()
        .find_map(|segment| extract_explicit(segment, count))
    {
        return matched.trim().to_owned();
    }

    let stripped: Vec<&str> = segments.iter().map(|part| strip_selector(part)).collect();
    let index = plural_index(count, locale);

    stripped
        .get(index)
        .or_else(|| stripped.first())
        .copied()
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// Splits a leading `{condition}` / `[condition]` off `segment`, returning the condition and the
/// remaining body. Matches Laravel's `/^[\{\[]([^\[\]\{\}]*)[\}\]]/`.
pub(crate) fn split_condition(segment: &str) -> Option<(&str, &str)> {
    let trimmed = segment.trim_start();
    let rest = trimmed.strip_prefix(['{', '['])?;
    let end = rest.find(['[', ']', '{', '}'])?;

    if !matches!(rest.as_bytes()[end], b'}' | b']') {
        return None;
    }

    Some((&rest[..end], &rest[end + 1..]))
}

fn extract_explicit(segment: &str, count: i64) -> Option<&str> {
    let (condition, body) = split_condition(segment)?;

    let matched = match condition.split_once(',') {
        Some((low, high)) => bound_ok(low, count, true) && bound_ok(high, count, false),
        None => condition
            .trim()
            .parse::<i64>()
            .is_ok_and(|exact| exact == count),
    };

    matched.then_some(body)
}

fn bound_ok(bound: &str, count: i64, is_lower: bool) -> bool {
    match bound.trim() {
        "*" | "Inf" | "+Inf" | "-Inf" => true,
        value => value.parse::<i64>().is_ok_and(|limit| {
            if is_lower {
                count >= limit
            } else {
                count <= limit
            }
        }),
    }
}

fn strip_selector(segment: &str) -> &str {
    split_condition(segment).map_or(segment, |(_, body)| body)
}

/// Computes the plural form index, porting Laravel's `MessageSelector::getPluralIndex`.
///
/// Rules are chosen by the primary language subtag, except `pt_BR` / `pt-BR`, which (as in
/// Laravel) treats `0` as singular. Unlisted languages use the English rule (`1` vs. other).
fn plural_index(count: i64, locale: &str) -> usize {
    let n = count.unsigned_abs();
    let normalized = locale.replace('-', "_").to_ascii_lowercase();

    if normalized == "pt_br" {
        return usize::from(n > 1);
    }

    let lang = normalized.split('_').next().unwrap_or("en");

    match lang {
        "az" | "bo" | "dz" | "id" | "ja" | "jv" | "ka" | "km" | "kn" | "ko" | "ms" | "th"
        | "tr" | "vi" | "zh" => 0,

        "am" | "bh" | "fil" | "fr" | "gun" | "hi" | "hy" | "ln" | "mg" | "nso" | "ti" | "wa" => {
            usize::from(n > 1)
        }

        "be" | "bs" | "hr" | "ru" | "sh" | "sr" | "uk" => {
            if n % 10 == 1 && n % 100 != 11 {
                0
            } else if (2..=4).contains(&(n % 10)) && !(10..20).contains(&(n % 100)) {
                1
            } else {
                2
            }
        }

        "cs" | "sk" => match n {
            1 => 0,
            2..=4 => 1,
            _ => 2,
        },

        "ga" => match n {
            1 => 0,
            2 => 1,
            _ => 2,
        },

        "lt" => {
            if n % 10 == 1 && n % 100 != 11 {
                0
            } else if n % 10 >= 2 && !(10..20).contains(&(n % 100)) {
                1
            } else {
                2
            }
        }

        "sl" => match n % 100 {
            1 => 0,
            2 => 1,
            3 | 4 => 2,
            _ => 3,
        },

        "mk" => usize::from(n % 10 != 1),

        "mt" => {
            if n == 1 {
                0
            } else if n == 0 || (2..=10).contains(&(n % 100)) {
                1
            } else if (11..=19).contains(&(n % 100)) {
                2
            } else {
                3
            }
        }

        "lv" => {
            if n == 0 {
                0
            } else if n % 10 == 1 && n % 100 != 11 {
                1
            } else {
                2
            }
        }

        "pl" => {
            if n == 1 {
                0
            } else if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) {
                1
            } else {
                2
            }
        }

        "cy" => match n {
            1 => 0,
            2 => 1,
            8 | 11 => 2,
            _ => 3,
        },

        "ro" => {
            if n == 1 {
                0
            } else if n == 0 || (1..20).contains(&(n % 100)) {
                1
            } else {
                2
            }
        }

        "ar" => match n {
            0 => 0,
            1 => 1,
            2 => 2,
            n if (3..=10).contains(&(n % 100)) => 3,
            n if (11..=99).contains(&(n % 100)) => 4,
            _ => 5,
        },

        // en, es, de, nl, it, nb, sv, da, pt, ... and any unlisted language.
        _ => usize::from(n != 1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_simple_singular_and_plural() {
        let line = "There is one apple|There are many apples";
        assert_eq!(choose(line, 1, "en"), "There is one apple");
        assert_eq!(choose(line, 0, "en"), "There are many apples");
        assert_eq!(choose(line, 5, "en"), "There are many apples");
    }

    #[test]
    fn chooses_exact_and_interval_selectors() {
        let line = "{0} There are none|[1,19] There are some|[20,*] There are many";
        assert_eq!(choose(line, 0, "en"), "There are none");
        assert_eq!(choose(line, 1, "en"), "There are some");
        assert_eq!(choose(line, 19, "en"), "There are some");
        assert_eq!(choose(line, 20, "en"), "There are many");
        assert_eq!(choose(line, 500, "en"), "There are many");
        // No selector matches -3, so the plural rule picks the second segment (as in Laravel).
        assert_eq!(choose(line, -3, "en"), "There are some");
    }

    #[test]
    fn brackets_are_interchangeable_like_laravel() {
        let line = "[0] None|{1,3} A few|[4,Inf] Lots";
        assert_eq!(choose(line, 0, "en"), "None");
        assert_eq!(choose(line, 2, "en"), "A few");
        assert_eq!(choose(line, 99, "en"), "Lots");
        assert_eq!(
            choose("[*,0] Not positive|[1,*] Positive", -5, "en"),
            "Not positive"
        );
    }

    #[test]
    fn missing_plural_form_uses_first_segment_like_laravel() {
        // Russian needs three forms; with only two, Laravel falls back to the first.
        assert_eq!(choose("файл|файлы", 5, "ru"), "файл");
        assert_eq!(choose("файл|файлы", 2, "ru"), "файлы");
        assert_eq!(choose("only", 7, "en"), "only");
    }

    #[test]
    fn respects_locale_plural_rules() {
        let french = "Un article|Des articles";
        assert_eq!(choose(french, 0, "fr"), "Un article");
        assert_eq!(choose(french, 1, "fr"), "Un article");
        assert_eq!(choose(french, 2, "fr"), "Des articles");

        let polish = "1 plik|:count pliki|:count plików";
        assert_eq!(choose(polish, 1, "pl"), "1 plik");
        assert_eq!(choose(polish, 3, "pl"), ":count pliki");
        assert_eq!(choose(polish, 5, "pl"), ":count plików");
        assert_eq!(choose(polish, 22, "pl"), ":count pliki");
    }

    #[test]
    fn only_brazilian_portuguese_treats_zero_as_singular() {
        let line = "Um arquivo|:count arquivos";
        assert_eq!(choose(line, 0, "pt_BR"), "Um arquivo");
        assert_eq!(choose(line, 0, "pt-BR"), "Um arquivo");
        assert_eq!(choose(line, 0, "pt"), ":count arquivos");
        assert_eq!(choose(line, 0, "pt_PT"), ":count arquivos");
        assert_eq!(choose(line, 0, "pt-PT"), ":count arquivos");
        assert_eq!(choose(line, 1, "pt_PT"), "Um arquivo");
        assert_eq!(choose(line, 2, "pt_BR"), ":count arquivos");
    }

    #[test]
    fn plural_indexes_match_laravel_for_extended_languages() {
        // (locale, count, expected index)
        let cases = [
            ("ja", 5, 0),
            ("tr", 1, 0),
            ("en_US", 1, 0),
            ("en_US", 0, 1),
            ("be", 21, 0),
            ("be", 23, 1),
            ("be", 11, 2),
            ("lt", 1, 0),
            ("lt", 5, 1),
            ("lt", 10, 2),
            ("lv", 0, 0),
            ("lv", 21, 1),
            ("lv", 11, 2),
            ("ro", 1, 0),
            ("ro", 19, 1),
            ("ro", 20, 2),
            ("sl", 101, 0),
            ("sl", 102, 1),
            ("sl", 103, 2),
            ("sl", 5, 3),
            ("mk", 21, 0),
            ("mk", 2, 1),
            ("ga", 2, 1),
            ("ga", 3, 2),
            ("mt", 0, 1),
            ("mt", 15, 2),
            ("mt", 20, 3),
            ("cy", 8, 2),
            ("cy", 3, 3),
            ("ar", 0, 0),
            ("ar", 105, 3),
            ("ar", 111, 4),
            ("ar", 100, 5),
        ];

        for (locale, count, expected) in cases {
            assert_eq!(
                plural_index(count, locale),
                expected,
                "locale {locale}, count {count}"
            );
        }
    }
}

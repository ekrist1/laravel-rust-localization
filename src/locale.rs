use std::cell::RefCell;
use std::future::Future;

use laravel::context::Context;

use crate::config::LocalizationConfig;

const CONTEXT_LOCALE_KEY: &str = "laravel_localization.locale";

/// The locale used when there is neither a scoped override, an application context, nor a
/// configured `APP_LOCALE` (for example, in a plain unit test).
const BUILTIN_DEFAULT_LOCALE: &str = "en";

tokio::task_local! {
    /// A locale override that belongs to one future (or synchronous closure) only. Set by
    /// [`with_locale`] and [`with_locale_sync`], so concurrent futures never see each other's
    /// locale even though they share the same `laravel::context`.
    static LOCALE_OVERRIDE: RefCell<String>;
}

/// Implement on models such as `User` to advertise a preferred locale.
///
/// Pass the model to [`with_preferred_locale`] to run work (such as sending a mail or
/// notification) in that locale.
pub trait HasLocalePreference {
    /// Returns the entity's preferred locale tag (for example, `"es"` or `"pt_BR"`), if set.
    fn preferred_locale(&self) -> Option<&str>;
}

/// Returns the active locale for the current request, command, job, or [`with_locale`] scope.
///
/// Resolution order:
/// 1. The innermost [`with_locale`] / [`with_locale_sync`] scope.
/// 2. The locale set on the current `laravel::context` (by [`SetLocale`](crate::SetLocale) or
///    [`set_locale`]).
/// 3. [`LocalizationConfig::locale`] (`APP_LOCALE`).
///
/// Never panics: outside the application (with no scope), it returns `"en"`.
#[must_use]
pub fn locale() -> String {
    if let Some(scoped) = scoped_locale() {
        return scoped;
    }

    if Context::current().is_none() {
        return BUILTIN_DEFAULT_LOCALE.to_owned();
    }

    laravel::context::get_hidden::<String>(CONTEXT_LOCALE_KEY).unwrap_or_else(|| {
        laravel::config()
            .get::<LocalizationConfig>()
            .map_or_else(|| BUILTIN_DEFAULT_LOCALE.to_owned(), |c| c.locale.clone())
    })
}

/// Returns the configured fallback locale (`APP_FALLBACK_LOCALE`).
///
/// Never panics: outside the application, it returns `"en"`.
#[must_use]
pub fn fallback_locale() -> String {
    if Context::current().is_none() {
        return BUILTIN_DEFAULT_LOCALE.to_owned();
    }

    laravel::config().get::<LocalizationConfig>().map_or_else(
        || BUILTIN_DEFAULT_LOCALE.to_owned(),
        |c| c.fallback_locale.clone(),
    )
}

/// Sets the active locale.
///
/// Inside a [`with_locale`] scope, this changes the locale of that scope only. Otherwise, it
/// changes the locale of the current `laravel::context` (the whole request, command, or job),
/// re-shares `app_locale` with views rendered for the current request, and is carried into
/// queued jobs dispatched afterwards.
///
/// The request context is shared with tasks started by `laravel::task::spawn`, so calling
/// `set_locale` from such a task also changes the locale of the request that spawned it. Use
/// [`with_locale`] inside spawned tasks instead.
///
/// # Panics
///
/// Panics outside the application when no [`with_locale`] scope is active, like other
/// `laravel::context` helpers.
pub fn set_locale(target: impl Into<String>) {
    let target = target.into();

    if LOCALE_OVERRIDE
        .try_with(|scoped| scoped.replace(target.clone()))
        .is_ok()
    {
        return;
    }

    laravel::context::add_hidden(CONTEXT_LOCALE_KEY, &target);

    if Context::current().is_some_and(|context| context.is_request()) {
        laravel::view::share("app_locale", &target);
    }
}

/// Clears the context-level locale so lookups fall back to `APP_LOCALE`.
///
/// Has no effect on an active [`with_locale`] scope.
///
/// # Panics
///
/// Panics outside the application, like other `laravel::context` helpers.
pub fn clear_locale() {
    laravel::context::forget_hidden(CONTEXT_LOCALE_KEY);
}

/// Returns `true` if the active locale matches `expected` (case-insensitively, treating `-` and
/// `_` as equivalent).
#[must_use]
pub fn is_locale(expected: &str) -> bool {
    normalize_tag(&locale()) == normalize_tag(expected)
}

/// Runs `future` with `target` as the active locale.
///
/// The locale applies to `future` only: concurrent futures (for example, in `join!` or
/// `join_all`) and the surrounding request keep their own locale, and nothing needs to be
/// restored afterwards.
///
/// Tasks spawned from inside `future` with `laravel::task::spawn` do **not** inherit the scoped
/// locale; wrap their futures in `with_locale` as well.
pub async fn with_locale<T>(target: &str, future: impl Future<Output = T>) -> T {
    LOCALE_OVERRIDE
        .scope(RefCell::new(target.to_owned()), future)
        .await
}

/// Runs a synchronous closure with `target` as the active locale. See [`with_locale`].
pub fn with_locale_sync<T>(target: &str, f: impl FnOnce() -> T) -> T {
    LOCALE_OVERRIDE.sync_scope(RefCell::new(target.to_owned()), f)
}

/// Runs `future` in the preferred locale of `preference` (such as a `User`), or in the current
/// locale when it has no preference.
///
/// ```no_run
/// # use laravel_rust_translation::{HasLocalePreference, with_preferred_locale};
/// # struct User { locale: Option<String> }
/// # impl HasLocalePreference for User {
/// #     fn preferred_locale(&self) -> Option<&str> { self.locale.as_deref() }
/// # }
/// # async fn send_welcome_mail(_: &User) {}
/// # async fn example(user: User) {
/// with_preferred_locale(&user, send_welcome_mail(&user)).await;
/// # }
/// ```
pub async fn with_preferred_locale<P, T>(preference: &P, future: impl Future<Output = T>) -> T
where
    P: HasLocalePreference + ?Sized,
{
    match preference.preferred_locale() {
        Some(preferred) if is_valid_locale_tag(preferred) => with_locale(preferred, future).await,
        _ => future.await,
    }
}

/// Returns the locales requests may select: `APP_SUPPORTED_LOCALES`, or, when that is empty,
/// the locales that have files in the `lang/` directory (see
/// [`TranslationLoader::available_locales`](crate::TranslationLoader::available_locales)).
///
/// This is the allow-list [`SetLocale`](crate::SetLocale) negotiates against. Returns an empty
/// list outside the application.
#[must_use]
pub fn supported_locales() -> Vec<String> {
    if Context::current().is_none() {
        return Vec::new();
    }

    let config = laravel::config();
    if let Some(localization) = config.get::<LocalizationConfig>()
        && !localization.supported_locales.is_empty()
    {
        return localization.supported_locales.clone();
    }

    crate::current_translator()
        .map(|translator| translator.loader().available_locales().to_vec())
        .unwrap_or_default()
}

/// Matches `candidate` against [`supported_locales`] with the same rules as
/// [`SetLocale`](crate::SetLocale): case-insensitive, `-` and `_` treated alike, and a region
/// falling back to its language (`es-MX` -> `es`). Returns the supported spelling, or `None`.
///
/// Use it to validate a locale a user picks before storing it:
///
/// ```no_run
/// # use laravel_rust_translation::supported_locale;
/// # fn example(input: &str) -> Option<String> {
/// let locale = supported_locale(input)?; // "pt-br" -> Some("pt_BR")
/// # Some(locale)
/// # }
/// ```
#[must_use]
pub fn supported_locale(candidate: &str) -> Option<String> {
    match_supported_locale(candidate, &supported_locales())
}

/// The locale of the innermost [`with_locale`] scope, if any.
fn scoped_locale() -> Option<String> {
    LOCALE_OVERRIDE
        .try_with(|scoped| scoped.borrow().clone())
        .ok()
}

/// Resolves the active locale, using `default_locale` when there is no scope or context value.
pub(crate) fn active_locale_or(default_locale: &str) -> String {
    if let Some(scoped) = scoped_locale() {
        return scoped;
    }

    if Context::current().is_none() {
        return default_locale.to_owned();
    }

    laravel::context::get_hidden::<String>(CONTEXT_LOCALE_KEY)
        .unwrap_or_else(|| default_locale.to_owned())
}

/// Validates that a candidate locale tag is safe to use in file lookups (prevents path traversal).
#[must_use]
pub(crate) fn is_valid_locale_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 35
        && tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Matches a candidate locale tag against an allow-list of supported locales.
///
/// Tries an exact case-insensitive match (treating `-` and `_` equivalently), then matches on
/// the primary language subtag (for example, `es-MX` -> `es`). Returns the spelling used in
/// `supported`. An empty allow-list matches nothing.
#[must_use]
pub(crate) fn match_supported_locale(candidate: &str, supported: &[String]) -> Option<String> {
    let trimmed = candidate.trim();
    if !is_valid_locale_tag(trimmed) {
        return None;
    }

    let normalized = normalize_tag(trimmed);

    if let Some(exact) = supported
        .iter()
        .find(|loc| normalize_tag(loc) == normalized)
    {
        return Some(exact.clone());
    }

    let primary = normalized.split('-').next().unwrap_or_default();
    supported
        .iter()
        .find(|loc| normalize_tag(loc) == primary)
        .cloned()
}

/// Negotiates the best locale from an HTTP `Accept-Language` header value (RFC 9110).
///
/// Entries are ordered by quality weight (`q`), keeping header order for ties. Entries with
/// `q=0`, the `*` wildcard, and malformed entries are ignored. Returns the spelling used in
/// `supported`, or `None` when nothing matches.
#[must_use]
pub fn negotiate_accept_language(header: &str, supported: &[String]) -> Option<String> {
    let mut entries: Vec<(&str, f32, usize)> = header
        .split(',')
        .enumerate()
        .filter_map(|(index, raw)| {
            let mut parts = raw.trim().split(';');
            let tag = parts.next()?.trim();
            if tag.is_empty() || tag == "*" {
                return None;
            }

            let mut quality = 1.0_f32;
            for param in parts {
                let param = param.trim();
                if let Some(q) = param
                    .strip_prefix("q=")
                    .or_else(|| param.strip_prefix("Q="))
                {
                    match q.trim().parse::<f32>() {
                        Ok(parsed) if parsed.is_finite() => quality = parsed.clamp(0.0, 1.0),
                        _ => return None,
                    }
                }
            }

            if quality <= 0.0 {
                return None;
            }

            Some((tag, quality, index))
        })
        .collect();

    entries.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.2.cmp(&b.2)));

    entries
        .into_iter()
        .find_map(|(tag, _, _)| match_supported_locale(tag, supported))
}

/// Lowercases a tag and uses `-` as the subtag separator.
pub(crate) fn normalize_tag(tag: &str) -> String {
    tag.replace('_', "-").to_ascii_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn langs(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn negotiates_accept_language_by_quality_and_primary_subtag() {
        let supported = langs(&["en", "es", "fr"]);

        assert_eq!(
            negotiate_accept_language("de-DE,es-MX;q=0.9,en;q=0.8", &supported),
            Some("es".to_owned())
        );
        assert_eq!(
            negotiate_accept_language("fr-CA;q=0.5,en-US;q=0.9", &supported),
            Some("en".to_owned())
        );
        assert_eq!(
            negotiate_accept_language("ja;q=0.9,*;q=0.1", &supported),
            None
        );
    }

    #[test]
    fn accept_language_edge_cases() {
        let supported = langs(&["en", "es", "pt_BR"]);

        // q=0 means "not acceptable".
        assert_eq!(
            negotiate_accept_language("es;q=0, en;q=0.1", &supported),
            Some("en".to_owned())
        );
        // Malformed quality values drop the entry instead of defaulting to 1.0.
        assert_eq!(
            negotiate_accept_language("es;q=abc, en;q=0.5", &supported),
            Some("en".to_owned())
        );
        assert_eq!(
            negotiate_accept_language("es;q=NaN, en;q=0.5", &supported),
            Some("en".to_owned())
        );
        // Ties keep header order; whitespace and casing are tolerated.
        assert_eq!(
            negotiate_accept_language("  ES ; Q=0.7 ,en;q=0.7", &supported),
            Some("es".to_owned())
        );
        // Region tags match the configured spelling, regardless of separator.
        assert_eq!(
            negotiate_accept_language("pt-br", &supported),
            Some("pt_BR".to_owned())
        );
        // Garbage, empty, and path-like values never match.
        assert_eq!(negotiate_accept_language("", &supported), None);
        assert_eq!(negotiate_accept_language(",,;;", &supported), None);
        assert_eq!(negotiate_accept_language("../en", &supported), None);
        // An empty allow-list matches nothing.
        assert_eq!(negotiate_accept_language("en", &[]), None);
    }

    #[test]
    fn rejects_path_traversal_locale_tags() {
        assert!(!is_valid_locale_tag("../etc"));
        assert!(!is_valid_locale_tag("en/es"));
        assert!(!is_valid_locale_tag(""));
        assert!(!is_valid_locale_tag(&"a".repeat(36)));
        assert!(is_valid_locale_tag("pt_BR"));
        assert!(is_valid_locale_tag("zh-Hans"));
    }

    #[test]
    fn locale_helpers_work_outside_the_application() {
        assert_eq!(locale(), "en");
        assert_eq!(fallback_locale(), "en");

        let inner = with_locale_sync("es", || {
            assert!(is_locale("ES"));
            set_locale("fr");
            locale()
        });
        assert_eq!(inner, "fr");
        assert_eq!(locale(), "en");
    }
}

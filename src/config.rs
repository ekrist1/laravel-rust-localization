use std::path::PathBuf;

use laravel::config::Section;
#[cfg(feature = "libretranslate")]
use laravel::time::ExactDuration;

/// Configuration for Laravel-style localization.
///
/// Discovered automatically by [`LocalizationServiceProvider`](crate::LocalizationServiceProvider)
/// and overridable in `src/app.rs` via `config.section_mut::<LocalizationConfig>()`.
#[derive(Debug, Clone, Section)]
pub struct LocalizationConfig {
    /// The default application locale, such as `en`.
    #[env("APP_LOCALE", default = "en")]
    pub locale: String,

    /// The fallback locale used when a translation is missing from the active locale.
    #[env("APP_FALLBACK_LOCALE", default = "en")]
    pub fallback_locale: String,

    /// Comma-separated locales accepted during request negotiation (for example, `en,es,fr`).
    /// When empty, any valid locale tag found in session, cookie, query, or header is accepted.
    #[env("APP_SUPPORTED_LOCALES", separator = ",")]
    pub supported_locales: Vec<String>,

    /// Path to the translation directory, relative to `APP_BASE_PATH` unless absolute.
    #[env("APP_LANG_PATH", default = "lang")]
    pub path: PathBuf,

    /// Whether the service provider automatically appends [`SetLocale`](crate::SetLocale) to the
    /// `web` middleware group.
    #[env("LOCALIZATION_MIDDLEWARE", default = true)]
    pub middleware: bool,

    /// Whether the service provider also appends [`SetLocale`](crate::SetLocale) to the `api`
    /// middleware group.
    #[env("LOCALIZATION_API_MIDDLEWARE", default = false)]
    pub api_middleware: bool,

    /// Session key checked by [`SetLocale`](crate::SetLocale) for a persisted user locale.
    #[env("LOCALIZATION_SESSION_KEY", default = "locale")]
    pub session_key: String,

    /// Cookie name checked by [`SetLocale`](crate::SetLocale) when no session locale is present.
    #[env("LOCALIZATION_COOKIE_NAME", default = "locale")]
    pub cookie_name: String,

    /// Query parameter name checked by [`SetLocale`](crate::SetLocale) (empty to disable).
    #[env("LOCALIZATION_QUERY_PARAM", default = "locale")]
    pub query_param: String,
}

/// Configuration for the optional LibreTranslate machine-translation client.
#[cfg(feature = "libretranslate")]
#[derive(Debug, Clone, Section)]
pub struct LibreTranslateConfig {
    /// Base URL of the LibreTranslate server, such as `http://127.0.0.1:5000`.
    #[env("LIBRETRANSLATE_URL", default = "http://127.0.0.1:5000")]
    pub url: String,

    /// Optional API key sent in the `api_key` payload field.
    #[env("LIBRETRANSLATE_API_KEY")]
    pub api_key: Option<String>,

    /// HTTP request timeout in seconds.
    #[env("LIBRETRANSLATE_TIMEOUT", seconds, default = 10)]
    pub timeout: ExactDuration,

    /// How long dynamic translations are cached in seconds (set to `0` to disable caching).
    #[env("LIBRETRANSLATE_CACHE_TTL", seconds, default = 86400)]
    pub cache_ttl: ExactDuration,
}

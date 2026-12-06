use laravel::http::{Middleware, Next, Request, Response};
use percent_encoding::percent_decode_str;

use crate::config::LocalizationConfig;
use crate::locale::{
    is_valid_locale_tag, locale, match_supported_locale, negotiate_accept_language, set_locale,
    supported_locales,
};

/// Resolves the active locale for each incoming HTTP request.
///
/// Resolution priority:
/// 1. Query parameter (configured by `LOCALIZATION_QUERY_PARAM`, default `locale`)
/// 2. Session value (configured by `LOCALIZATION_SESSION_KEY`, default `locale`)
/// 3. Cookie value (configured by `LOCALIZATION_COOKIE_NAME`, default `locale`)
/// 4. `Accept-Language` HTTP header
/// 5. Configured default (`APP_LOCALE`)
///
/// Every candidate is checked against `APP_SUPPORTED_LOCALES`. When that list is empty, the
/// locales that have files in the `lang/` directory are used as the allow-list instead, so
/// clients can never select a locale the application doesn't ship.
///
/// Also shares `app_locale` with server-rendered views via `laravel::view::share` and sets the
/// `Content-Language` response header (unless disabled) to the locale that is active when the
/// handler finishes, so a handler that calls [`set_locale`] is reflected in both.
#[derive(Debug, Clone)]
pub struct SetLocale {
    set_content_language_header: bool,
}

impl Default for SetLocale {
    fn default() -> Self {
        Self::new()
    }
}

impl SetLocale {
    /// Creates the middleware with default behavior (`Content-Language` header enabled).
    #[must_use]
    pub const fn new() -> Self {
        Self {
            set_content_language_header: true,
        }
    }

    /// Disables setting the `Content-Language` header on responses.
    #[must_use]
    pub const fn without_content_language_header(mut self) -> Self {
        self.set_content_language_header = false;
        self
    }
}

impl Middleware for SetLocale {
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let resolved = {
            let app_config = laravel::config();
            let config = app_config.section::<LocalizationConfig>();
            resolve_request_locale(&request, config, &supported_locales())
        };

        // Also shares `app_locale` with views rendered for this request.
        set_locale(resolved);

        let response = next.run(request).await;

        // A locale set by the handler isn't validated (it may come from a database), and an
        // invalid header value would turn the whole response into a 500, so only valid tags
        // are sent.
        let active = locale();
        if self.set_content_language_header && is_valid_locale_tag(&active) {
            Ok(response.with_header("content-language", active.replace('_', "-")))
        } else {
            if self.set_content_language_header {
                tracing::warn!(locale = %active.escape_debug(), "Not sending Content-Language for an invalid locale tag");
            }
            Ok(response)
        }
    }
}

fn resolve_request_locale(
    request: &Request,
    config: &LocalizationConfig,
    supported: &[String],
) -> String {
    if !config.query_param.is_empty()
        && let Some(query_locale) = read_query_param(request, &config.query_param)
        && let Some(matched) = match_supported_locale(&query_locale, supported)
    {
        return matched;
    }

    if !config.session_key.is_empty()
        && let Ok(session) = request.session()
        && let Some(session_locale) = session.get::<String>(&config.session_key)
        && let Some(matched) = match_supported_locale(&session_locale, supported)
    {
        return matched;
    }

    if !config.cookie_name.is_empty()
        && let Some(cookie_locale) = request.cookie(&config.cookie_name)
        && let Some(matched) = match_supported_locale(&cookie_locale, supported)
    {
        return matched;
    }

    if let Some(header) = request.header("accept-language")
        && let Some(matched) = negotiate_accept_language(header, supported)
    {
        return matched;
    }

    config.locale.clone()
}

/// Returns the first non-empty, percent-decoded value of query parameter `name`.
fn read_query_param(request: &Request, name: &str) -> Option<String> {
    query_param(request.uri().query()?, name)
}

fn query_param(query: &str, name: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode_str(key).decode_utf8().ok()?;
        if key != name {
            return None;
        }

        let value = percent_decode_str(value).decode_utf8().ok()?;
        (!value.is_empty()).then(|| value.into_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::query_param;

    #[test]
    fn decodes_query_parameters() {
        assert_eq!(
            query_param("locale=pt%2DBR", "locale"),
            Some("pt-BR".to_owned())
        );
        assert_eq!(
            query_param("a=1&locale=es&locale=fr", "locale"),
            Some("es".to_owned())
        );
        assert_eq!(
            query_param("locale=&locale=fr", "locale"),
            Some("fr".to_owned())
        );
        assert_eq!(query_param("%6Cocale=es", "locale"), Some("es".to_owned()));
        assert_eq!(query_param("locale", "locale"), None);
        assert_eq!(query_param("locale=%FF", "locale"), None);
        assert_eq!(query_param("other=es", "locale"), None);
    }
}

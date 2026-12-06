use std::fmt::Write as _;
use std::sync::Arc;

use async_trait::async_trait;
use laravel::cache;
use laravel::config::Section;
use laravel::container::singleton;
use laravel::http::client::{self, PendingRequest};
use laravel::time::{ExactDuration, ToSpan as _};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::config::LibreTranslateConfig;

/// Contract for a machine-translation provider (LibreTranslate by default).
///
/// Inject `Inject<dyn MachineTranslator>` in handlers, jobs, or console commands, and swap it
/// with a fake in tests using `app.swap_as(...)` or `laravel::http::client::fake()`.
///
/// Locale arguments are application locale tags such as `"es"` or `"pt_BR"`; implementations
/// are responsible for mapping them to the provider's own language codes.
#[async_trait]
pub trait MachineTranslator: Send + Sync {
    /// Translates `text` into `target`. Pass `source = None` for automatic language detection.
    async fn translate(
        &self,
        text: &str,
        source: Option<&str>,
        target: &str,
    ) -> laravel::Result<String>;

    /// Translates several texts in one call, returning translations in the same order.
    ///
    /// The default implementation calls [`translate`](Self::translate) for each text;
    /// providers with a batch endpoint should override it.
    async fn translate_many(
        &self,
        texts: &[String],
        source: Option<&str>,
        target: &str,
    ) -> laravel::Result<Vec<String>> {
        let mut translated = Vec::with_capacity(texts.len());
        for text in texts {
            translated.push(self.translate(text, source, target).await?);
        }
        Ok(translated)
    }

    /// Translates `text` into `target`, caching the result in `laravel::cache` when configured.
    async fn translate_cached(
        &self,
        text: &str,
        source: Option<&str>,
        target: &str,
    ) -> laravel::Result<String> {
        self.translate(text, source, target).await
    }

    /// Detects the most likely languages for `text`.
    async fn detect(&self, text: &str) -> laravel::Result<Vec<DetectedLanguage>>;

    /// Lists languages supported by the translation server.
    async fn languages(&self) -> laravel::Result<Vec<LanguageInfo>>;
}

/// A candidate language returned by LibreTranslate's `/detect` endpoint.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct DetectedLanguage {
    /// ISO language code (for example, `"es"`).
    pub language: String,
    /// Confidence score between `0.0` and `100.0`.
    pub confidence: f64,
}

/// Metadata about a language supported by a LibreTranslate server (`/languages`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct LanguageInfo {
    /// ISO language code (for example, `"en"`).
    pub code: String,
    /// Human-readable language name (for example, `"English"`).
    pub name: String,
    /// Target language codes this language can be translated into.
    #[serde(default)]
    pub targets: Vec<String>,
}

/// Laravel-native client for the [LibreTranslate](https://libretranslate.com/) HTTP API.
///
/// Uses `laravel::http::client` under the hood so requests participate in Laravel's HTTP faking,
/// timeouts, and tracing automatically.
///
/// Application locale tags are mapped to the server's language codes: `pt_BR` is sent as `pt-BR`
/// when the server supports it, and a region the server doesn't list falls back to its language
/// (`es_MX` -> `es`). The server's language list is fetched once, the first time a regional tag
/// needs mapping, and shared by clones of the client.
#[derive(Clone)]
pub struct LibreTranslate {
    url: String,
    api_key: Option<String>,
    timeout: ExactDuration,
    cache_ttl: ExactDuration,
    languages: Arc<tokio::sync::OnceCell<Vec<LanguageInfo>>>,
}

impl std::fmt::Debug for LibreTranslate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibreTranslate")
            .field("url", &self.url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("timeout", &self.timeout)
            .field("cache_ttl", &self.cache_ttl)
            .finish()
    }
}

#[singleton(as = dyn MachineTranslator)]
async fn libretranslate(config: Section<LibreTranslateConfig>) -> laravel::Result<LibreTranslate> {
    Ok(LibreTranslate::from_config(&config))
}

impl LibreTranslate {
    /// Creates a client from [`LibreTranslateConfig`].
    #[must_use]
    pub fn from_config(config: &LibreTranslateConfig) -> Self {
        Self {
            url: config.url.trim_end_matches('/').to_owned(),
            api_key: config.api_key.clone().filter(|key| !key.is_empty()),
            timeout: config.timeout,
            cache_ttl: config.cache_ttl,
            languages: Arc::default(),
        }
    }

    /// Creates a client pointing at `url` with default timeout (10s) and cache TTL (24h).
    #[must_use]
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into().trim_end_matches('/').to_owned(),
            api_key: None,
            timeout: 10.seconds().into(),
            cache_ttl: 24.hours().into(),
            languages: Arc::default(),
        }
    }

    /// Sets the LibreTranslate API key.
    #[must_use]
    pub fn with_api_key(mut self, api_key: impl Into<String>) -> Self {
        self.api_key = Some(api_key.into());
        self
    }

    /// Sets the HTTP request timeout.
    #[must_use]
    pub const fn with_timeout(mut self, timeout: ExactDuration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets how long [`MachineTranslator::translate_cached`] keeps entries in `laravel::cache`.
    #[must_use]
    pub const fn with_cache_ttl(mut self, ttl: ExactDuration) -> Self {
        self.cache_ttl = ttl;
        self
    }

    /// Maps `source` (or `auto`) and `target` to the server's language codes.
    ///
    /// Plain language tags (`es`) are used as they are. Regional tags (`es_MX`) are matched
    /// against the server's language list, fetched once; if that list can't be fetched, they're
    /// sent with a dash (`es-MX`) and the fetch is retried on the next call.
    async fn language_pair(&self, source: Option<&str>, target: &str) -> (String, String) {
        let is_regional = |tag: &str| tag.contains(['_', '-']);
        let needs_list = source.is_some_and(is_regional) || is_regional(target);

        let languages: &[LanguageInfo] = if needs_list {
            match self
                .languages
                .get_or_try_init(|| async { self.languages().await })
                .await
            {
                Ok(languages) => languages,
                Err(error) => {
                    tracing::debug!(%error, "Could not list LibreTranslate languages");
                    &[]
                }
            }
        } else {
            &[]
        };

        (
            source.map_or_else(
                || "auto".to_owned(),
                |tag| resolve_language_code(tag, languages),
            ),
            resolve_language_code(target, languages),
        )
    }

    fn http(&self) -> PendingRequest {
        client::base_url(&self.url)
            .accept_json()
            .timeout(self.timeout)
            .ensure_successful()
    }
}

#[derive(Serialize)]
struct TranslateRequest<'a, Q: Serialize> {
    q: Q,
    source: &'a str,
    target: &'a str,
    format: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_key: Option<&'a str>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TranslateResponse<T> {
    translated_text: T,
}

#[derive(Serialize)]
struct DetectRequest<'a> {
    q: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    api_key: Option<&'a str>,
}

#[async_trait]
impl MachineTranslator for LibreTranslate {
    async fn translate(
        &self,
        text: &str,
        source: Option<&str>,
        target: &str,
    ) -> laravel::Result<String> {
        let (source, target) = self.language_pair(source, target).await;
        if source.eq_ignore_ascii_case(&target) {
            return Ok(text.to_owned());
        }

        let response: TranslateResponse<String> = self
            .http()
            .post("/translate")
            .json(TranslateRequest {
                q: text,
                source: &source,
                target: &target,
                format: "text",
                api_key: self.api_key.as_deref(),
            })
            .await?
            .json()?;

        Ok(response.translated_text)
    }

    async fn translate_many(
        &self,
        texts: &[String],
        source: Option<&str>,
        target: &str,
    ) -> laravel::Result<Vec<String>> {
        if texts.is_empty() {
            return Ok(Vec::new());
        }
        let (source, target) = self.language_pair(source, target).await;
        if source.eq_ignore_ascii_case(&target) {
            return Ok(texts.to_vec());
        }

        let response: TranslateResponse<Vec<String>> = self
            .http()
            .post("/translate")
            .json(TranslateRequest {
                q: texts,
                source: &source,
                target: &target,
                format: "text",
                api_key: self.api_key.as_deref(),
            })
            .await?
            .json()?;

        if response.translated_text.len() != texts.len() {
            return Err(laravel::Error::msg(format!(
                "LibreTranslate returned {} translations for {} texts",
                response.translated_text.len(),
                texts.len()
            )));
        }

        Ok(response.translated_text)
    }

    async fn translate_cached(
        &self,
        text: &str,
        source: Option<&str>,
        target: &str,
    ) -> laravel::Result<String> {
        if self.cache_ttl.as_secs() == 0 {
            return self.translate(text, source, target).await;
        }

        let key = cache_key(source.unwrap_or("auto"), target, text);
        let client = self.clone();
        let text = text.to_owned();
        let source = source.map(str::to_owned);
        let target = target.to_owned();

        cache::remember(&key, self.cache_ttl, async move || {
            client.translate(&text, source.as_deref(), &target).await
        })
        .await
    }

    async fn detect(&self, text: &str) -> laravel::Result<Vec<DetectedLanguage>> {
        let detected: Vec<DetectedLanguage> = self
            .http()
            .post("/detect")
            .json(DetectRequest {
                q: text,
                api_key: self.api_key.as_deref(),
            })
            .await?
            .json()?;

        Ok(detected)
    }

    async fn languages(&self) -> laravel::Result<Vec<LanguageInfo>> {
        let languages: Vec<LanguageInfo> = self.http().get("/languages").await?.json()?;

        Ok(languages)
    }
}

/// Converts an application locale tag (`pt_BR`) to LibreTranslate's separator style (`pt-BR`).
fn service_code(tag: &str) -> String {
    tag.trim().replace('_', "-")
}

/// Picks the provider language code that best matches the application locale `tag`: an exact
/// (case-insensitive, separator-insensitive) match first, then the primary subtag (`es_MX` ->
/// `es`). Falls back to the tag with a dash separator (`fr_CA` -> `fr-CA`) when `languages` is
/// empty or nothing matches.
pub(crate) fn resolve_language_code(tag: &str, languages: &[LanguageInfo]) -> String {
    let normalized = service_code(tag).to_ascii_lowercase();
    let primary = normalized.split('-').next().unwrap_or_default();

    languages
        .iter()
        .find(|lang| service_code(&lang.code).eq_ignore_ascii_case(&normalized))
        .or_else(|| {
            languages
                .iter()
                .find(|lang| service_code(&lang.code).eq_ignore_ascii_case(primary))
        })
        .map_or_else(|| service_code(tag), |lang| lang.code.clone())
}

/// A stable cache key: SHA-256 doesn't change across Rust releases (unlike `DefaultHasher`), so
/// entries in a persistent store (Redis, database) survive toolchain upgrades, and collisions are
/// practically impossible.
fn cache_key(source: &str, target: &str, text: &str) -> String {
    let mut hasher = Sha256::new();
    for part in [source, target, text] {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part.as_bytes());
    }

    let mut key = format!("localization:lt:{source}:{target}:");
    for byte in hasher.finalize() {
        let _ = write!(key, "{byte:02x}");
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_key_is_stable_and_unambiguous() {
        assert_eq!(
            cache_key("en", "es", "Hello"),
            "localization:lt:en:es:55a50b6a7931507a7d42273466ee7c652807a61404dba45e54c6ae1bca89c2a1"
        );
        // Length-prefixing keeps differently split inputs apart.
        assert_ne!(cache_key("en", "es", "ab"), cache_key("en", "esa", "b"));
    }

    #[test]
    fn maps_locale_tags_to_provider_codes() {
        let languages = ["en", "es", "pt", "pt-BR", "zh-Hans"]
            .map(|code| LanguageInfo {
                code: code.to_owned(),
                name: code.to_owned(),
                targets: Vec::new(),
            })
            .to_vec();

        assert_eq!(resolve_language_code("pt_BR", &languages), "pt-BR");
        assert_eq!(resolve_language_code("pt_PT", &languages), "pt");
        assert_eq!(resolve_language_code("es_MX", &languages), "es");
        assert_eq!(resolve_language_code("zh_hans", &languages), "zh-Hans");
        assert_eq!(resolve_language_code("de", &languages), "de");
        assert_eq!(resolve_language_code("fr_CA", &[]), "fr-CA");
        assert_eq!(service_code("pt_BR"), "pt-BR");
    }
}

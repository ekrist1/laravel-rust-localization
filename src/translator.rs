use std::future::Future;
use std::sync::{Arc, OnceLock, PoisonError, RwLock};

use laravel::config::Config;
use laravel::context::Context;
use serde_json::{Map, Value};

use crate::config::LocalizationConfig;
use crate::loader::{LangSource, LoaderError, TranslationLoader};
use crate::locale;
use crate::replace::apply_replacements;
use crate::selector;

tokio::task_local! {
    static CURRENT_TRANSLATOR: Translator;
}

type MissingKeyHandler = Arc<dyn Fn(&str, &str) + Send + Sync>;

/// A per-application handle to the registered [`Translator`], stored as a config section so the
/// synchronous helpers ([`trans`], [`choice`], [`has`], [`t!`](crate::t!), [`tc!`](crate::tc!))
/// can reach it from any context of that application: requests in any middleware group,
/// spawned tasks, queued jobs, and console commands.
#[derive(Clone, Default)]
pub(crate) struct TranslatorSlot(Arc<OnceLock<Translator>>);

impl TranslatorSlot {
    pub(crate) fn set(&self, translator: Translator) {
        // A second registration of the provider keeps the first translator.
        let _ = self.0.set(translator);
    }

    fn get(&self) -> Option<&Translator> {
        self.0.get()
    }
}

struct TranslatorInner {
    loader: TranslationLoader,
    default_locale: String,
    fallback_locale: String,
    missing_key_handler: RwLock<Option<MissingKeyHandler>>,
}

/// The application's translation service.
///
/// Registered as a singleton by [`LocalizationServiceProvider`](crate::LocalizationServiceProvider)
/// and injectable into handlers, middleware, jobs, and commands via `Inject<Translator>`.
///
/// Cloning a `Translator` is cheap and shares the same loader, caches, namespaces, and hooks.
#[derive(Clone)]
pub struct Translator {
    inner: Arc<TranslatorInner>,
}

impl std::fmt::Debug for Translator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Translator")
            .field("directory", &self.inner.loader.directory())
            .field("default_locale", &self.inner.default_locale)
            .field("fallback_locale", &self.inner.fallback_locale)
            .finish_non_exhaustive()
    }
}

impl Translator {
    /// Builds a translator from the application's finalized configuration.
    #[must_use]
    pub fn from_config(config: &Config) -> Self {
        let loc = config.section::<LocalizationConfig>();
        let loader = TranslationLoader::new(
            config.app.base_path.clone(),
            loc.path.clone(),
            config.app.debug,
        );

        Self {
            inner: Arc::new(TranslatorInner {
                loader,
                default_locale: loc.locale.clone(),
                fallback_locale: loc.fallback_locale.clone(),
                missing_key_handler: RwLock::default(),
            }),
        }
    }

    /// Registers a translation namespace (for example, a package's embedded `lang/` files).
    pub fn add_namespace(&self, namespace: impl Into<String>, source: impl Into<LangSource>) {
        self.inner.loader.add_namespace(namespace, source);
    }

    /// Registers a callback invoked whenever a translation key cannot be resolved in either the
    /// requested locale or the fallback locale.
    pub fn handle_missing_keys_using(&self, handler: impl Fn(&str, &str) + Send + Sync + 'static) {
        *self
            .inner
            .missing_key_handler
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(handler));
    }

    /// Returns the underlying loader (for example, to clear caches or inspect the lang directory).
    #[must_use]
    pub fn loader(&self) -> &TranslationLoader {
        &self.inner.loader
    }

    /// Returns the default locale configured for this translator.
    #[must_use]
    pub fn default_locale(&self) -> &str {
        &self.inner.default_locale
    }

    /// Returns the fallback locale configured for this translator.
    #[must_use]
    pub fn fallback_locale(&self) -> &str {
        &self.inner.fallback_locale
    }

    /// Validates all JSON files in the configured `lang/` directory.
    ///
    /// # Errors
    ///
    /// Returns [`LoaderError`] when a translation file cannot be read or is malformed JSON.
    pub fn validate(&self) -> Result<(), LoaderError> {
        self.inner.loader.validate()
    }

    /// Translates `key` for the current locale, applying `:param`, `:Param`, and `:PARAM`
    /// replacements.
    #[must_use]
    pub fn get(&self, key: &str, replace: &[(&str, &str)]) -> String {
        self.get_for(key, replace, &self.active_locale())
    }

    /// Translates `key` for an explicit `locale`, falling back to `fallback_locale` and then to
    /// `key` itself.
    #[must_use]
    pub fn get_for(&self, key: &str, replace: &[(&str, &str)], locale: &str) -> String {
        let line = match self.lookup_with_fallback(key, locale) {
            Some((line, _)) => line,
            None => {
                self.notify_missing(key, locale);
                key.to_owned()
            }
        };

        apply_replacements(&line, replace)
    }

    /// Returns `true` if a translation exists for `key` in the active locale, without consulting
    /// the fallback locale.
    ///
    /// Unlike Laravel PHP's `Lang::has()`, this does **not** fall back; use
    /// [`has_with_fallback`](Self::has_with_fallback) for that behavior.
    #[must_use]
    pub fn has(&self, key: &str) -> bool {
        self.has_for(key, &self.active_locale())
    }

    /// Returns `true` if a translation exists for `key` in `locale` (without falling back).
    #[must_use]
    pub fn has_for(&self, key: &str, locale: &str) -> bool {
        self.lookup_in_locale(key, locale).is_some()
    }

    /// Returns `true` if a translation exists for `key` in the active locale or the fallback
    /// locale, matching Laravel PHP's `Lang::has()`.
    #[must_use]
    pub fn has_with_fallback(&self, key: &str) -> bool {
        self.lookup_with_fallback(key, &self.active_locale())
            .is_some()
    }

    /// Translates and pluralizes `key` for the current locale based on `count`.
    ///
    /// Automatically provides `:count` as a placeholder replacement unless explicitly overridden.
    #[must_use]
    pub fn choice(&self, key: &str, count: i64, replace: &[(&str, &str)]) -> String {
        self.choice_for(key, count, replace, &self.active_locale())
    }

    /// Translates and pluralizes `key` for an explicit `locale` based on `count`.
    ///
    /// When the line comes from the fallback locale, it is pluralized with the fallback
    /// locale's rules (as Laravel PHP does), because its forms were written for that language.
    #[must_use]
    pub fn choice_for(
        &self,
        key: &str,
        count: i64,
        replace: &[(&str, &str)],
        locale: &str,
    ) -> String {
        match self.lookup_with_fallback(key, locale) {
            Some((raw, found_in)) => pluralize(&raw, count, replace, found_in),
            None => {
                self.notify_missing(key, locale);
                pluralize(key, count, replace, locale)
            }
        }
    }

    /// Exports all translations for `locale` (merged on top of `fallback_locale`) for use on
    /// the frontend, such as Inertia shared props. Cached per locale in production.
    ///
    /// See [`TranslationLoader::export`] for the shape of the result.
    #[must_use]
    pub fn export(&self, locale: &str) -> Arc<Map<String, Value>> {
        self.inner
            .loader
            .export(locale, &self.inner.fallback_locale)
    }

    fn active_locale(&self) -> String {
        locale::active_locale_or(&self.inner.default_locale)
    }

    /// Looks `key` up in `locale`, then in the fallback locale. Returns the line and the locale
    /// it was found in.
    fn lookup_with_fallback<'a>(&'a self, key: &str, locale: &'a str) -> Option<(String, &'a str)> {
        if let Some(found) = self.lookup_in_locale(key, locale) {
            return Some((found, locale));
        }

        let fallback = self.inner.fallback_locale.as_str();
        if !locale.eq_ignore_ascii_case(fallback) {
            return self
                .lookup_in_locale(key, fallback)
                .map(|found| (found, fallback));
        }

        None
    }

    fn lookup_in_locale(&self, key: &str, locale: &str) -> Option<String> {
        let (namespace, bare_key) = split_namespace(key);

        // 1. Check flat `{locale}.json` string-keyed translations first.
        if let Some(json_map) = self.inner.loader.load_json(namespace, locale)
            && let Some(Value::String(line)) = json_map.get(bare_key)
        {
            return Some(line.clone());
        }

        // 2. Check grouped `{locale}/{group}.json` dot-notation keys.
        let (group, item_path) = bare_key.split_once('.')?;
        let group_map = self.inner.loader.load_group(namespace, locale, group)?;
        walk_dot_path(&group_map, item_path)
    }

    fn notify_missing(&self, key: &str, locale: &str) {
        let handler = self
            .inner
            .missing_key_handler
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();

        if let Some(handler) = handler {
            handler(key, locale);
        }
    }
}

fn pluralize(raw: &str, count: i64, replace: &[(&str, &str)], locale: &str) -> String {
    let selected = selector::choose(raw, count, locale);

    if replace.iter().any(|(name, _)| *name == "count") {
        return apply_replacements(&selected, replace);
    }

    let count_str = count.to_string();
    let mut all = Vec::with_capacity(replace.len() + 1);
    all.push(("count", count_str.as_str()));
    all.extend_from_slice(replace);
    apply_replacements(&selected, &all)
}

/// Scopes `translator` into `future`, overriding the application's registered [`Translator`]
/// for the synchronous helpers ([`trans`], [`choice`], [`has`], [`t!`](crate::t!),
/// [`tc!`](crate::tc!)).
///
/// The helpers already find the registered translator anywhere inside the application, so this
/// is only needed to substitute a different translator (for example, in a test).
pub async fn scope_translator<T>(translator: Translator, future: impl Future<Output = T>) -> T {
    CURRENT_TRANSLATOR.scope(translator, future).await
}

/// Returns the [`Translator`] used by the synchronous helpers: the one set with
/// [`scope_translator`], or else the one registered by
/// [`LocalizationServiceProvider`](crate::LocalizationServiceProvider) for the current
/// application. Returns `None` outside the application.
#[must_use]
pub fn current_translator() -> Option<Translator> {
    if let Ok(scoped) = CURRENT_TRANSLATOR.try_with(Clone::clone) {
        return Some(scoped);
    }

    Context::current()?;
    laravel::config()
        .get::<TranslatorSlot>()
        .and_then(TranslatorSlot::get)
        .cloned()
}

/// Translates `key` using the [current translator](current_translator).
///
/// Works anywhere inside the application (requests in any middleware group, spawned tasks,
/// queued jobs, console commands). Outside the application, where no translator exists, it
/// returns `key` with placeholders replaced.
#[must_use]
pub fn trans(key: &str, replace: &[(&str, &str)]) -> String {
    match current_translator() {
        Some(translator) => translator.get(key, replace),
        None => apply_replacements(key, replace),
    }
}

/// Translates `key` with no placeholder replacements, mirroring Laravel PHP's `__()`.
#[must_use]
pub fn __(key: &str) -> String {
    trans(key, &[])
}

/// Translates and pluralizes `key` using the [current translator](current_translator).
///
/// Outside the application, it pluralizes `key` itself using the active locale's rules.
#[must_use]
pub fn choice(key: &str, count: i64, replace: &[(&str, &str)]) -> String {
    match current_translator() {
        Some(translator) => translator.choice(key, count, replace),
        None => pluralize(key, count, replace, &locale::locale()),
    }
}

/// Returns `true` if `key` exists in the active locale of the
/// [current translator](current_translator) (without falling back).
#[must_use]
pub fn has(key: &str) -> bool {
    current_translator().is_some_and(|translator| translator.has(key))
}

fn split_namespace(key: &str) -> (Option<&str>, &str) {
    match key.split_once("::") {
        Some((ns, rest)) if !ns.is_empty() && !rest.is_empty() => (Some(ns), rest),
        _ => (None, key),
    }
}

fn walk_dot_path(map: &Map<String, Value>, path: &str) -> Option<String> {
    if let Some(Value::String(exact)) = map.get(path) {
        return Some(exact.clone());
    }

    let mut segments = path.split('.');
    let first = segments.next()?;
    let mut current = map.get(first)?;

    for segment in segments {
        current = current.as_object()?.get(segment)?;
    }

    current.as_str().map(str::to_owned)
}

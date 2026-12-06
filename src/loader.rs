use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock};

use laravel::embed::Embedded;
use serde_json::{Map, Value};

use crate::locale::is_valid_locale_tag;

/// Upper bound on cached catalog lookups. Lookups past this bound are still served, but results
/// for files that don't exist are no longer remembered, so arbitrary locale strings passed to
/// [`Translator::get_for`](crate::Translator::get_for) can't grow memory without limit.
const MAX_CACHED_CATALOGS: usize = 4_096;

/// Upper bound on cached [`TranslationLoader::export`] dictionaries.
const MAX_CACHED_EXPORTS: usize = 64;

/// Where a translation namespace's files live: a directory on disk, or files compiled into the
/// binary with `laravel::embed!`.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum LangSource {
    /// A directory containing `{locale}.json` and `{locale}/{group}.json` files.
    Directory(PathBuf),
    /// Files embedded in the binary via `laravel::embed!("lang")`.
    ///
    /// Embedded files can be looked up but not listed, so they are not included in
    /// [`Translator::export`](crate::Translator::export) (and therefore not in Inertia's shared
    /// translations). Use [`LangSource::Directory`] for namespaces the frontend needs.
    Embedded(Embedded),
}

impl From<Embedded> for LangSource {
    fn from(files: Embedded) -> Self {
        Self::Embedded(files)
    }
}

impl From<PathBuf> for LangSource {
    fn from(directory: PathBuf) -> Self {
        Self::Directory(directory)
    }
}

impl<T: AsRef<OsStr> + ?Sized> From<&T> for LangSource {
    fn from(directory: &T) -> Self {
        Self::Directory(directory.into())
    }
}

impl From<String> for LangSource {
    fn from(directory: String) -> Self {
        Self::Directory(directory.into())
    }
}

/// Errors encountered while reading or validating translation files.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LoaderError {
    /// A translation JSON file could not be read from disk.
    #[error("could not read translation file `{path}`: {source}")]
    Io {
        /// Path of the unreadable file.
        path: PathBuf,
        /// Underlying IO error.
        source: std::io::Error,
    },
    /// A translation JSON file contained invalid JSON or a non-object root.
    #[error("invalid translation file `{path}`: {message}")]
    InvalidJson {
        /// Path of the malformed file.
        path: PathBuf,
        /// Description of the parse error.
        message: String,
    },
}

type Catalog = Arc<Map<String, Value>>;
type CatalogCache = HashMap<CacheKey, Option<Catalog>>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum CacheKey {
    Json(Option<String>, String),
    Group(Option<String>, String, String),
}

/// Loads JSON translation files from the application's `lang/` directory and package namespaces.
///
/// Mirrors `laravel::view::ViewFinder`: caches parsed files in production and re-reads from disk
/// on every lookup when `APP_DEBUG` is enabled.
#[derive(Debug)]
pub struct TranslationLoader {
    base_path: PathBuf,
    directory: PathBuf,
    namespaces: RwLock<BTreeMap<String, LangSource>>,
    debug: bool,
    cache: RwLock<CatalogCache>,
    exports: RwLock<HashMap<(String, String), Catalog>>,
    available: RwLock<Option<Arc<Vec<String>>>>,
    /// Bumped by [`clear_cache`](Self::clear_cache). A load that started before a clear doesn't
    /// store its (possibly stale) result afterwards.
    generation: AtomicU64,
}

impl TranslationLoader {
    /// Creates a loader rooted at `directory` (resolved against `base_path` when relative).
    #[must_use]
    pub fn new(base_path: PathBuf, directory: PathBuf, debug: bool) -> Self {
        let directory = if directory.is_relative() {
            base_path.join(directory)
        } else {
            directory
        };

        Self {
            base_path,
            directory,
            namespaces: RwLock::default(),
            debug,
            cache: RwLock::default(),
            exports: RwLock::default(),
            available: RwLock::default(),
            generation: AtomicU64::new(0),
        }
    }

    /// Returns the resolved root directory for application translations.
    #[must_use]
    pub fn directory(&self) -> &Path {
        &self.directory
    }

    /// Registers a translation namespace, such as a package's embedded `lang/` files.
    pub fn add_namespace(&self, namespace: impl Into<String>, source: impl Into<LangSource>) {
        let source = match source.into() {
            LangSource::Directory(dir) if dir.is_relative() => {
                LangSource::Directory(self.base_path.join(dir))
            }
            other => other,
        };

        self.namespaces
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(namespace.into(), source);
        self.clear_cache();
    }

    /// Clears cached translation catalogs, exports, and the list of available locales so
    /// subsequent reads reload from disk.
    pub fn clear_cache(&self) {
        // Hold every lock while bumping the generation, so an insert either lands before the
        // clear (and is cleared) or sees the new generation (and is skipped).
        let mut cache = self.cache.write().unwrap_or_else(PoisonError::into_inner);
        let mut exports = self.exports.write().unwrap_or_else(PoisonError::into_inner);
        let mut available = self
            .available
            .write()
            .unwrap_or_else(PoisonError::into_inner);

        self.generation.fetch_add(1, Ordering::SeqCst);
        cache.clear();
        exports.clear();
        *available = None;
    }

    fn generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    /// Returns the locales that have translation files in the application's `lang/` directory:
    /// every `{locale}.json` file and `{locale}/` directory (excluding `vendor/`), sorted.
    ///
    /// Cached in production; rescanned on each call when `APP_DEBUG` is enabled.
    #[must_use]
    pub fn available_locales(&self) -> Arc<Vec<String>> {
        if !self.debug
            && let Some(cached) = self
                .available
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .as_ref()
        {
            return Arc::clone(cached);
        }

        let generation = self.generation();
        let mut locales = BTreeSet::new();
        if let Ok(entries) = fs::read_dir(&self.directory) {
            for entry in entries.flatten() {
                let path = entry.path();
                let candidate = if path.is_dir() {
                    path.file_name().and_then(OsStr::to_str)
                } else if path.extension().and_then(OsStr::to_str) == Some("json") {
                    path.file_stem().and_then(OsStr::to_str)
                } else {
                    None
                };

                if let Some(name) = candidate
                    && name != "vendor"
                    && is_valid_locale_tag(name)
                {
                    locales.insert(name.to_owned());
                }
            }
        }

        let locales = Arc::new(locales.into_iter().collect::<Vec<_>>());
        if !self.debug {
            let mut available = self
                .available
                .write()
                .unwrap_or_else(PoisonError::into_inner);
            if self.generation() == generation {
                *available = Some(Arc::clone(&locales));
            }
        }
        locales
    }

    /// Loads the flat `{locale}.json` catalog for `locale` (and optional `namespace`).
    #[must_use]
    pub fn load_json(&self, namespace: Option<&str>, locale: &str) -> Option<Catalog> {
        if !is_valid_locale_tag(locale) {
            return None;
        }

        let key = CacheKey::Json(namespace.map(str::to_owned), locale.to_owned());
        self.cached(key, || self.read_json_file(namespace, locale))
    }

    /// Loads the grouped `{locale}/{group}.json` catalog for `locale` (and optional `namespace`).
    #[must_use]
    pub fn load_group(
        &self,
        namespace: Option<&str>,
        locale: &str,
        group: &str,
    ) -> Option<Catalog> {
        if !is_valid_locale_tag(locale) || !is_plain_segment(group) {
            return None;
        }

        let key = CacheKey::Group(
            namespace.map(str::to_owned),
            locale.to_owned(),
            group.to_owned(),
        );
        self.cached(key, || self.read_group_file(namespace, locale, group))
    }

    fn cached(
        &self,
        key: CacheKey,
        load: impl FnOnce() -> Option<Map<String, Value>>,
    ) -> Option<Catalog> {
        if self.debug {
            return load().map(Arc::new);
        }

        if let Some(cached) = self
            .cache
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
        {
            return cached.clone();
        }

        let generation = self.generation();
        let loaded = load().map(Arc::new);

        let mut cache = self.cache.write().unwrap_or_else(PoisonError::into_inner);
        if self.generation() == generation
            && (loaded.is_some() || cache.len() < MAX_CACHED_CATALOGS)
        {
            cache.insert(key, loaded.clone());
        }

        loaded
    }

    /// Exports all translations for `locale`, merged on top of `fallback` (when different), for
    /// frontend frameworks such as Inertia.
    ///
    /// The result contains:
    /// - every key of `{locale}.json`,
    /// - every group file as a nested object under its group name (`messages` -> `{...}`),
    /// - every group of a directory-backed namespace (and its `lang/vendor/{namespace}`
    ///   overrides) under `"{namespace}::{group}"`, so `"billing::messages.paid"` resolves with
    ///   the same dot-notation walk.
    ///
    /// Cached per `(locale, fallback)` in production.
    #[must_use]
    pub fn export(&self, locale: &str, fallback: &str) -> Catalog {
        let cache_key = (locale.to_owned(), fallback.to_owned());

        if !self.debug
            && let Some(cached) = self
                .exports
                .read()
                .unwrap_or_else(PoisonError::into_inner)
                .get(&cache_key)
        {
            return Arc::clone(cached);
        }

        let generation = self.generation();
        let mut merged = if locale.eq_ignore_ascii_case(fallback) {
            Map::new()
        } else {
            self.export_locale(fallback)
        };
        deep_merge(&mut merged, self.export_locale(locale));
        let merged = Arc::new(merged);

        if !self.debug {
            let mut exports = self.exports.write().unwrap_or_else(PoisonError::into_inner);
            if self.generation() == generation && exports.len() < MAX_CACHED_EXPORTS {
                exports.insert(cache_key, Arc::clone(&merged));
            }
        }

        merged
    }

    /// Exports the translations of exactly one `locale`, without fallback. See [`export`](Self::export).
    #[must_use]
    pub fn export_locale(&self, locale: &str) -> Map<String, Value> {
        let mut combined = Map::new();

        if !is_valid_locale_tag(locale) {
            return combined;
        }

        if let Some(flat) = self.load_json(None, locale) {
            combined.extend(flat.iter().map(|(k, v)| (k.clone(), v.clone())));
        }

        for group in list_groups(&self.directory.join(locale)) {
            if let Some(map) = self.load_group(None, locale, &group) {
                combined.insert(group, Value::Object((*map).clone()));
            }
        }

        let namespaces: Vec<(String, Option<PathBuf>)> = self
            .namespaces
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .map(|(name, source)| {
                let dir = match source {
                    LangSource::Directory(dir) => Some(dir.clone()),
                    LangSource::Embedded(_) => None,
                };
                (name.clone(), dir)
            })
            .collect();

        for (namespace, dir) in namespaces {
            let mut groups =
                list_groups(&self.directory.join("vendor").join(&namespace).join(locale));
            if let Some(dir) = dir {
                groups.extend(list_groups(&dir.join(locale)));
            }

            if let Some(flat) = self.load_json(Some(&namespace), locale) {
                for (k, v) in flat.iter() {
                    combined.insert(format!("{namespace}::{k}"), v.clone());
                }
            }

            for group in groups {
                if let Some(map) = self.load_group(Some(&namespace), locale, &group) {
                    combined.insert(
                        format!("{namespace}::{group}"),
                        Value::Object((*map).clone()),
                    );
                }
            }
        }

        combined
    }

    /// Validates that every `.json` file under the application's `lang/` directory parses as a
    /// JSON object. Called during application boot to catch syntax errors early.
    ///
    /// Symbolic links are followed, but each directory is visited only once, so link cycles
    /// can't recurse forever.
    ///
    /// # Errors
    ///
    /// Returns [`LoaderError`] if a file cannot be read or contains invalid JSON.
    pub fn validate(&self) -> Result<(), LoaderError> {
        if !self.directory.is_dir() {
            return Ok(());
        }

        let mut visited = HashSet::new();
        validate_dir(&self.directory, &mut visited)
    }

    fn read_json_file(&self, namespace: Option<&str>, locale: &str) -> Option<Map<String, Value>> {
        let rel = format!("{locale}.json");

        if let Some(ns) = namespace {
            if !is_plain_segment(ns) {
                return None;
            }
            let override_path = self.directory.join("vendor").join(ns).join(&rel);
            let override_map = read_json_object(&override_path);
            let base_map = self.read_namespace_file(ns, &rel);
            return merge_optional_maps(base_map, override_map);
        }

        read_json_object(&self.directory.join(rel))
    }

    fn read_group_file(
        &self,
        namespace: Option<&str>,
        locale: &str,
        group: &str,
    ) -> Option<Map<String, Value>> {
        let rel = format!("{locale}/{group}.json");

        if let Some(ns) = namespace {
            if !is_plain_segment(ns) {
                return None;
            }
            let override_path = self.directory.join("vendor").join(ns).join(&rel);
            let override_map = read_json_object(&override_path);
            let base_map = self.read_namespace_file(ns, &rel);
            return merge_optional_maps(base_map, override_map);
        }

        read_json_object(&self.directory.join(rel))
    }

    fn read_namespace_file(&self, namespace: &str, rel_path: &str) -> Option<Map<String, Value>> {
        let namespaces = self
            .namespaces
            .read()
            .unwrap_or_else(PoisonError::into_inner);
        let source = namespaces.get(namespace)?;

        match source {
            LangSource::Directory(dir) => read_json_object(&dir.join(rel_path)),
            LangSource::Embedded(files) => {
                let bytes = files.get(rel_path)?;
                let text = std::str::from_utf8(bytes).ok()?;
                match parse_json_object(text) {
                    Ok(map) => Some(map),
                    Err(message) => {
                        tracing::warn!(namespace, path = rel_path, error = %message, "Ignoring invalid embedded translation file");
                        None
                    }
                }
            }
        }
    }
}

/// Lists the group names (`*.json` file stems) directly inside `dir`, sorted.
fn list_groups(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let mut groups: Vec<String> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(OsStr::to_str) == Some("json") {
                path.file_stem()
                    .and_then(OsStr::to_str)
                    .filter(|stem| is_plain_segment(stem))
                    .map(str::to_owned)
            } else {
                None
            }
        })
        .collect();
    groups.sort();
    groups.dedup();
    groups
}

fn read_json_object(path: &Path) -> Option<Map<String, Value>> {
    let text = fs::read_to_string(path).ok()?;
    match parse_json_object(&text) {
        Ok(map) => Some(map),
        Err(message) => {
            tracing::warn!(path = %path.display(), error = %message, "Ignoring invalid translation file");
            None
        }
    }
}

fn parse_json_object(text: &str) -> Result<Map<String, Value>, String> {
    let value: Value = serde_json::from_str(text).map_err(|err| err.to_string())?;
    match value {
        Value::Object(map) => Ok(map),
        _ => Err("expected a top-level JSON object".to_owned()),
    }
}

fn merge_optional_maps(
    base: Option<Map<String, Value>>,
    overrides: Option<Map<String, Value>>,
) -> Option<Map<String, Value>> {
    match (base, overrides) {
        (None, None) => None,
        (Some(map), None) | (None, Some(map)) => Some(map),
        (Some(mut base), Some(overrides)) => {
            deep_merge(&mut base, overrides);
            Some(base)
        }
    }
}

/// Recursively merges `overrides` into `base`; nested objects merge, everything else replaces.
pub(crate) fn deep_merge(base: &mut Map<String, Value>, overrides: Map<String, Value>) {
    for (key, value) in overrides {
        match (base.get_mut(&key), value) {
            (Some(Value::Object(base_obj)), Value::Object(override_obj)) => {
                deep_merge(base_obj, override_obj);
            }
            (_, value) => {
                base.insert(key, value);
            }
        }
    }
}

fn validate_dir(dir: &Path, visited: &mut HashSet<PathBuf>) -> Result<(), LoaderError> {
    let canonical = fs::canonicalize(dir).map_err(|source| LoaderError::Io {
        path: dir.to_path_buf(),
        source,
    })?;
    if !visited.insert(canonical) {
        return Ok(());
    }

    let entries = fs::read_dir(dir).map_err(|source| LoaderError::Io {
        path: dir.to_path_buf(),
        source,
    })?;

    for entry in entries {
        let entry = entry.map_err(|source| LoaderError::Io {
            path: dir.to_path_buf(),
            source,
        })?;
        let path = entry.path();

        if path.is_dir() {
            validate_dir(&path, visited)?;
        } else if path.extension().and_then(OsStr::to_str) == Some("json") {
            let text = fs::read_to_string(&path).map_err(|source| LoaderError::Io {
                path: path.clone(),
                source,
            })?;
            parse_json_object(&text)
                .map_err(|message| LoaderError::InvalidJson { path, message })?;
        }
    }

    Ok(())
}

fn is_plain_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.starts_with('.')
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && !segment.contains("..")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, contents: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    #[test]
    fn missing_catalogs_do_not_grow_the_cache_without_bound() {
        let dir = tempfile::tempdir().unwrap();
        let loader = TranslationLoader::new(dir.path().to_path_buf(), "lang".into(), false);

        for i in 0..(MAX_CACHED_CATALOGS + 500) {
            assert!(loader.load_json(None, &format!("zz{i}")).is_none());
        }

        let cached = loader.cache.read().unwrap().len();
        assert_eq!(cached, MAX_CACHED_CATALOGS);
    }

    #[test]
    fn available_locales_lists_files_and_directories_but_not_vendor() {
        let dir = tempfile::tempdir().unwrap();
        let lang = dir.path().join("lang");
        write(&lang.join("en.json"), "{}");
        write(&lang.join("es/messages.json"), "{}");
        write(&lang.join("vendor/billing/en/messages.json"), "{}");
        write(&lang.join("README.md"), "not a locale");

        let loader = TranslationLoader::new(dir.path().to_path_buf(), "lang".into(), false);
        assert_eq!(
            *loader.available_locales(),
            vec!["en".to_owned(), "es".to_owned()]
        );
    }

    #[test]
    fn exports_are_cached_in_production_until_cleared() {
        let dir = tempfile::tempdir().unwrap();
        let lang = dir.path().join("lang");
        write(&lang.join("en/messages.json"), r#"{"hi": "Hi"}"#);

        let loader = TranslationLoader::new(dir.path().to_path_buf(), "lang".into(), false);
        let first = loader.export("en", "en");
        let second = loader.export("en", "en");
        assert!(Arc::ptr_eq(&first, &second));

        write(&lang.join("en/messages.json"), r#"{"hi": "Hello"}"#);
        assert_eq!(loader.export("en", "en")["messages"]["hi"], "Hi");

        loader.clear_cache();
        assert_eq!(loader.export("en", "en")["messages"]["hi"], "Hello");
    }

    #[test]
    fn a_load_that_overlaps_a_cache_clear_is_not_stored() {
        let dir = tempfile::tempdir().unwrap();
        let loader = TranslationLoader::new(dir.path().to_path_buf(), "lang".into(), false);
        let key = CacheKey::Json(None, "en".to_owned());

        // The file is read, then the cache is cleared before the result is stored.
        let loaded = loader.cached(key.clone(), || {
            loader.clear_cache();
            Some(Map::from_iter([("old".to_owned(), Value::from("stale"))]))
        });

        assert!(loaded.is_some());
        assert!(!loader.cache.read().unwrap().contains_key(&key));

        // A load with no clear in between is cached as usual.
        let _ = loader.cached(key.clone(), || None);
        assert!(loader.cache.read().unwrap().contains_key(&key));
    }

    #[cfg(unix)]
    #[test]
    fn validation_survives_symlink_cycles() {
        let dir = tempfile::tempdir().unwrap();
        let lang = dir.path().join("lang");
        write(&lang.join("en/messages.json"), r#"{"hi": "Hi"}"#);
        std::os::unix::fs::symlink(&lang, lang.join("en/loop")).unwrap();

        let loader = TranslationLoader::new(dir.path().to_path_buf(), "lang".into(), false);
        loader.validate().unwrap();
    }
}

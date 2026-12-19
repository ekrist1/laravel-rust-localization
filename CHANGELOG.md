# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Proposed as `0.2.0-beta.1`; the release date and tag are left to the maintainer.

### Changed

- Requires Laravel for Rust 0.4 (`laravel-rust = "0.4"`) instead of 0.2. This crate's own API is unchanged; its types now implement Laravel for Rust 0.4's traits. Applications on Laravel for Rust 0.2 can keep using `0.1.0-beta.2`.

## [0.1.0-beta.2] - 2026-12-06

### Added

- `supported_locales()` and `supported_locale(candidate)`: the allow-list `SetLocale` negotiates against, for validating a user's language choice and building a language menu.
- The agent skill in `skills/laravel-rust-translation` ships in the crate.

### Fixed

- `LibreTranslate::translate`, `translate_many` and `translate_cached` map regional locales to the server's language codes (`es_MX` -> `es`), instead of sending tags the server rejects.
- A plural line found only in the fallback locale is pluralized with the fallback locale's rules, as in Laravel PHP. Before, `pl` picked the wrong form of an English line.
- `lang:translate` keeps a target string where the source has a group, unless `--force` is passed, and reports it.
- `lang:translate` rejects a batch with the wrong number of translations instead of writing empty strings.
- `lang:translate` reports the skipped keys of a file even when a later batch fails.
- `lang:translate` only masks `:placeholders` that start a word, and protects literal `{0}` text in source strings.
- `SetLocale` doesn't send a `Content-Language` header for an invalid locale tag, which turned the response into a 500.
- A translation file read during `clear_cache()` is no longer stored in the cache afterwards with stale contents.
- The documented language-switch handler accepts the locales in `lang/` when `APP_SUPPORTED_LOCALES` is empty.

## [0.1.0-beta.1] - 2026-12-06

First public beta.

### Added

- JSON translation catalogs (`lang/{locale}.json` and `lang/{locale}/{group}.json`) with fallback locale, production caching, `APP_DEBUG` hot reload, and boot-time validation.
- `Translator` service with `get`, `get_for`, `choice`, `choice_for`, `has`, `has_for`, `has_with_fallback`, `export`, missing-key handlers, and package namespaces (`LangSource::Directory` / `LangSource::Embedded`) with `lang/vendor/{namespace}` overrides.
- `t!`, `tc!`, `__`, `trans`, and `choice` helpers that work in every context of the application.
- Context-scoped locale (`locale`, `set_locale`, `is_locale`, `clear_locale`) and per-future scopes (`with_locale`, `with_locale_sync`, `with_preferred_locale` with `HasLocalePreference`).
- Laravel-compatible placeholder casing and pluralization, including Laravel's plural rules.
- `SetLocale` middleware: query, session, cookie, and `Accept-Language` negotiation against an allow-list, `app_locale` view sharing, and `Content-Language` header.
- `minijinja` feature: `__()`, `trans()`, `trans_choice()`, and `locale()` template functions.
- `inertia` feature: `inertia::shared()` with a cached, merged translation dictionary.
- `libretranslate` feature: `MachineTranslator` trait, `LibreTranslate` client with batching and caching, and the `lang:translate` command.
- `lang:publish` and `lang:missing` console commands.

[Unreleased]: https://github.com/ekrist1/laravel-rust-localization/compare/v0.1.0-beta.2...HEAD
[0.1.0-beta.2]: https://crates.io/crates/laravel-rust-translation/0.1.0-beta.2
[0.1.0-beta.1]: https://crates.io/crates/laravel-rust-translation/0.1.0-beta.1

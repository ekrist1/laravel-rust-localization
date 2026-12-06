# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0-beta.1] - Unreleased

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

[0.1.0-beta.1]: https://crates.io/crates/laravel-rust-localization/0.1.0-beta.1

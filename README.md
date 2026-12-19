# Laravel Rust Translation

Laravel-style localization and optional [LibreTranslate](https://libretranslate.com/) support for [Laravel for Rust](https://laravel.com/rust).

> **Status: beta.** `0.2.0-beta.1` is a pre-release. The API may still change before `0.2.0`; feedback and bug reports are very welcome.

## Installation

```shell
cargo add laravel-rust-translation@0.2.0-beta.1 --features minijinja,inertia
```

This version requires Laravel for Rust 0.4 (see [Laravel for Rust versions](#laravel-for-rust-versions)).

Register the service provider in `src/app.rs`:

```rust
use laravel_rust_translation::LocalizationServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(LocalizationServiceProvider);
});
```

Then translate anywhere in your application:

```rust
use laravel_rust_translation::prelude::*;

let greeting = t!("messages.welcome", name => "Taylor");
let apples = tc!("messages.apples", basket.len());
```

## Features

- **JSON translation catalogs** supporting both grouped dot-notation files (`lang/{locale}/{group}.json`) and string-keyed files (`lang/{locale}.json`), with production caching, `APP_DEBUG` hot reload, and boot-time validation.
- **Per-request locale** stored in `laravel::context` (`locale()`, `set_locale()`, `is_locale()`), plus per-future `with_locale()` and `with_preferred_locale()` scopes that are safe under concurrency.
- **Helpers that work everywhere in the application**: `t!`, `tc!`, `__()`, `trans()`, and `choice()` in handlers on any route group, spawned tasks, queued jobs, and console commands.
- **Parameter casing & pluralization** matching Laravel PHP (`:name`, `:Name`, `:NAME`; `{0}` / `[1,19]` / `[20,*]` selectors with automatic `:count`; Laravel's plural rules).
- **`SetLocale` middleware** with query, session, cookie, and RFC 9110 `Accept-Language` negotiation against an allow-list (by default, the locales present in `lang/`), and a `Content-Language` header.
- **Package namespaces & vendor overrides** via `LangSource::Embedded(laravel::embed!(...))` or `LangSource::Directory` and `lang/vendor/{namespace}/...`.
- **Optional MiniJinja helpers** (`features = ["minijinja"]`): `__()`, `trans()`, `trans_choice()`, `locale()`, and `app_locale`.
- **Optional Inertia sharing** (`features = ["inertia"]`): `inertia::shared()` with a cached, merged dictionary.
- **Optional LibreTranslate client** (`features = ["libretranslate"]`): `MachineTranslator` trait backed by `laravel::http::client` + `laravel::cache`, and a placeholder-safe `laravel lang:translate`.
- **Console commands**: `lang:publish`, `lang:missing` (CI-friendly exit code), and `lang:translate`.

## Documentation

Read the full Laravel-style usage guide in [docs/localization.md](docs/localization.md), and the API reference on [docs.rs](https://docs.rs/laravel-rust-translation).

## AI agent skill

The repository ships an [agent skill](skills/laravel-rust-translation/SKILL.md) that teaches coding agents (Claude Code and other tools that read `SKILL.md` skills) how to use this crate correctly. Install it into a project by copying the folder:

```shell
mkdir -p .claude/skills
cp -r path/to/laravel-rust-localization/skills/laravel-rust-translation .claude/skills/
```

It's also included in the published crate, under `~/.cargo/registry/src/*/laravel-rust-translation-*/skills/`.

## Laravel for Rust versions

| laravel-rust-translation | Laravel for Rust |
| --- | --- |
| `0.2.0-beta.1` | `0.4` |
| `0.1.0-beta.1`, `0.1.0-beta.2` | `0.2` |

No release supports Laravel for Rust 0.3.

## Minimum supported Rust version

Rust 1.99 (edition 2024).

## Contributing

Issues and pull requests are welcome. Before opening a pull request, please run:

```shell
cargo fmt --check
cargo clippy --all-features --all-targets
cargo test --all-features
cargo test --no-default-features
```

## License

Laravel Rust Translation is open-source software licensed under the [MIT license](LICENSE).

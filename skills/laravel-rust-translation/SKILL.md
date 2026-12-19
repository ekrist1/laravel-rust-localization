---
name: laravel-rust-translation
description: How to add and use localization (i18n, translations, multiple languages) in Laravel for Rust applications with the `laravel-rust-translation` crate (Rust import `laravel_rust_translation`). Use this whenever a Laravel for Rust (`laravel::` crate) app needs translated strings, `lang/` JSON files, `t!`/`tc!`/`__()` helpers, pluralization, per-request locale detection (Accept-Language, session, cookie, `?locale=`), a language switcher, localized MiniJinja views or Inertia pages, package translation namespaces, LibreTranslate machine translation, or the `lang:publish` / `lang:missing` / `lang:translate` commands — even if the user just says "make the app multilingual", "translate the UI", or "add Spanish".
---

# laravel-rust-translation

Laravel-style localization for [Laravel for Rust](https://laravel.com/rust). This guide covers how to use the crate correctly, and the mistakes that are easy to make because the crate deliberately differs from Laravel PHP in a few places.

## Names: read this first

- The crate is **`laravel-rust-translation`**, and you import it as **`laravel_rust_translation`**.
- Its GitHub repository is named `laravel-rust-localization`, but that is *not* the crate name. A **different, unrelated crate** called `laravel-rust-localization` exists on crates.io, by another author. Don't add it, and don't "correct" imports to it.
- The full guide ships inside the crate as `docs/localization.md`. If `cargo` has fetched the crate, it's at `~/.cargo/registry/src/*/laravel-rust-translation-*/docs/localization.md`. Read it when you need detail beyond this guide.

## Setup

```toml
# Cargo.toml: pick features to match the app
laravel-rust-translation = { version = "0.2.0-beta.1", features = ["minijinja", "inertia"] }
```

`0.2.0-beta.1` requires Laravel for Rust 0.4 (`laravel-rust = "0.4"`). An app still on Laravel for Rust 0.2 needs `0.1.0-beta.2`; no release supports 0.3.

| Feature | Adds |
| --- | --- |
| `minijinja` | `__()`, `trans()`, `trans_choice()`, `locale()` template functions |
| `inertia` | `laravel_rust_translation::inertia::shared()` |
| `libretranslate` | `MachineTranslator`, `LibreTranslate`, the `lang:translate` command |

Register the provider in `src/app.rs`:

```rust
use laravel_rust_translation::LocalizationServiceProvider;

Application::configure()
    .with_providers(|providers| {
        providers.add(LocalizationServiceProvider);
    })
```

Registering the provider is all the wiring needed:
- It binds the `Translator`, adds the `SetLocale` middleware to the `web` group, and registers the console commands.
- It also validates every `lang/**/*.json` file at boot. A malformed JSON file makes the app **fail to boot**, so after editing translation files, check they are valid JSON objects.

Configure in `.env`:

```ini
APP_LOCALE=en
APP_FALLBACK_LOCALE=en
APP_SUPPORTED_LOCALES=en,es,fr   # allow-list for request negotiation
APP_LANG_PATH=lang
```

If `APP_SUPPORTED_LOCALES` is empty, the allow-list is "locales that have files in `lang/`" (`{locale}.json` or a `{locale}/` directory). A locale with no files can never be selected by a request. So when adding a language, create its files, or list it explicitly.

Other variables: `LOCALIZATION_MIDDLEWARE` (default `true`), `LOCALIZATION_API_MIDDLEWARE` (default `false`), `LOCALIZATION_SESSION_KEY`, `LOCALIZATION_COOKIE_NAME`, `LOCALIZATION_QUERY_PARAM` (all default `locale`; set the query parameter to empty to disable it).

To scaffold starter files: `laravel lang:publish`.

## Translation files

Translation files are JSON only. PHP array files aren't supported.

```text
lang/
├── en.json               # strings as keys: {"I love programming.": "I love programming."}
├── es.json               # {"I love programming.": "Me encanta programar."}
├── en/messages.json      # short keys, nestable: {"welcome": "Welcome, :name!", "nav": {"home": "Home"}}
└── es/messages.json
```

- A key is `group.path.to.leaf`: `messages.nav.home` means `lang/{locale}/messages.json` → `nav` → `home`.
- `{locale}.json` is checked first, then group files. A key that's missing falls back to `APP_FALLBACK_LOCALE`, then to the key text itself.
- When you add a key, add it to **every** locale's file. `laravel lang:missing es` lists the keys `es` lacks and exits with status 1, which makes it usable in CI.

## Translating in Rust

```rust
use laravel_rust_translation::prelude::*;

let title = t!("messages.welcome", name => user.name);   // placeholders: ident => value (any Display)
let plain = __("I love programming.");
let count = tc!("messages.apples", cart.items.len());    // any integer type, including usize
```

- `t!`, `tc!`, `__`, `trans` and `choice` work **anywhere inside the app**: handlers in `web` or `api` routes, `laravel::task::spawn` tasks, queued jobs, and console commands. They need no `Inject`.
- Outside the app, for example in a plain `#[test]` with no `Application`, they just return the key with its placeholders filled in.
- For explicit control, inject the translator:

```rust
use laravel_rust_translation::Translator;

pub async fn show(translator: Inject<Translator>) -> String {
    translator.get("messages.welcome", &[("name", "Ann")])        // active locale
        + &translator.get_for("messages.welcome", &[], "es")       // explicit locale
}
```

- `translator.has(key)` checks the active locale **without** falling back to the fallback locale.
- Use `has_with_fallback(key)` for the behaviour of Laravel PHP's `Lang::has()`.
- `choice` / `choice_for` are the pluralizing versions of `get` / `get_for`.

### Placeholders

- In translation strings, write `:name`, `:Name` or `:NAME`. The value's case adapts to match: `name => "dayle"` gives `dayle`, `Dayle` or `DAYLE`.
- Longer names win over shorter prefixes, so `:name_full` is never partly replaced by `:name`.
- Replacement values are inserted literally, never re-scanned for placeholders.

### Pluralization

```json
{
  "apples": "There is one apple|There are many apples",
  "items": "{0} No items|[1,19] Some items (:count)|[20,*] Many items (:count)"
}
```

- `|` separates the forms. `{n}` matches one exact count; `[a,b]` matches an inclusive range, with `*` for an open end. `{}` and `[]` are interchangeable.
- `:count` is filled in automatically.
- When no selector matches, the plural form is chosen by Laravel's per-language rules: Russian and Polish need three forms, Arabic six, and `pt_BR` and French treat `0` as singular. If a line has too few forms, the first one is used. When translating into such languages, write all the forms.

## The active locale

```rust
let current = locale();     // "es"; never panics
if is_locale("es") { /* ... */ }
set_locale("fr");           // changes the rest of this request, job, or command
```

To run one piece of work in another locale, such as a mail in the recipient's language, use a scope, not `set_locale`:

```rust
let subject = with_locale("es", async { t!("mail.shipped.subject") }).await;

// With a model implementing HasLocalePreference:
impl HasLocalePreference for User {
    fn preferred_locale(&self) -> Option<&str> { self.locale.as_deref() }
}
with_preferred_locale(&user, async { mail::to(&user.email).send(Shipped { id }).await }).await?;
```

Why this matters:
- A `with_locale` scope applies only to the future you pass in. Concurrent futures (`join!`, `join_all`) and the surrounding request are unaffected, and nothing needs to be restored afterwards.
- `set_locale` is different: it writes the request's context. **That context is shared with tasks started by `laravel::task::spawn`.** So inside a spawned task, use `with_locale`, never `set_locale`, or you'll change the language of the parent request's response.
- A spawned task also does *not* inherit an enclosing `with_locale` scope. Wrap the spawned future itself.
- There's a synchronous version: `with_locale_sync("es", || ...)`.

## Detecting the request's locale (`SetLocale`)

The provider appends `SetLocale` to the `web` group. It checks these sources in order, testing each against the allow-list:

1. the `?locale=` query parameter
2. the session `locale`
3. the `locale` cookie
4. the `Accept-Language` header (by quality weight; `es-MX` matches `es`)
5. `APP_LOCALE`

Matching ignores case and treats `-` and `_` alike.

Practical consequences:
- **API routes:** `SetLocale` is not added to the `api` group unless you set `LOCALIZATION_API_MIDDLEWARE=true`. Without it, API handlers translate in `APP_LOCALE`.
- **Language switcher:** store the choice in the session, e.g. `session.put(&config.session_key, &locale)` in a handler that receives `config: Section<LocalizationConfig>`. Validate the value with `supported_locale(&input)` first: it returns the supported spelling, or `None` (respond 422). Don't compare against `config.supported_locales` directly; it's empty by default, and `SetLocale` then allows the locales found in `lang/`. `supported_locales()` lists them for a language menu. `SetLocale` re-checks the stored value on every request anyway.
- **Cookies:** cookies on `web` routes are encrypted. A `locale` cookie set by frontend JavaScript is unreadable and silently ignored. Set the cookie from the server, or use the session.
- **`Content-Language` header:** the response gets this header, reflecting the locale when the handler finishes (so it includes a `set_locale` in the handler). To drop it: `.with_middleware(|m, _| { m.replace(SetLocale::new().without_content_language_header()); })`. To disable the middleware completely, set `LOCALIZATION_MIDDLEWARE=false`, or `m.remove::<SetLocale>()`.

## Views (MiniJinja, feature `minijinja`)

```html
<html lang="{{ app_locale }}">
  <h1>{{ __("messages.welcome", name=user.name) }}</h1>
  <p>{{ trans("I love programming.") }}</p>
  <span>{{ trans_choice("messages.apples", count) }}</span>
```

- `app_locale` is the request's locale.
- Inside a `with_locale` scope (for example, a localized mail template), use `{{ locale() }}`, which follows the innermost scope.
- Output is HTML-escaped as usual.

## Inertia (feature `inertia`)

Share the dictionary from `HandleInertiaRequests::share`:

```rust
let i18n = laravel_rust_translation::inertia::shared().await?;
Ok(props! { locale => i18n.locale, translations => i18n.translations })
```

- `translations` is the active locale merged over the fallback locale, cached in production. Package namespaces backed by a directory appear as `"ns::group"` keys.
- The whole dictionary is sent with every Inertia response, so keep it lean.
- For the frontend `useLang()` hook that reads it, see `references/inertia-frontend.md`.

## Package namespaces and overrides

```rust
// In a package's ServiceProvider::boot:
let translator = app.resolve::<Translator>().await?;
translator.add_namespace("billing", LangSource::Embedded(laravel::embed!("lang")));
// or LangSource::Directory("path/to/lang".into())

t!("billing::messages.paid", amount => "$42");
```

- An app can override a package's strings with `lang/vendor/{namespace}/{locale}/{group}.json` (or `.../{locale}.json`). Overrides are deep-merged, so the file only needs the changed keys.
- Embedded namespaces aren't included in the Inertia export. Use `LangSource::Directory` for namespaces the frontend needs.

## Missing keys

Register a handler in `booted`, in `src/app.rs`:

```rust
.booted(async |app| {
    let translator = app.resolve::<Translator>().await?;
    translator.handle_missing_keys_using(|key, locale| tracing::warn!(key, locale, "Missing translation"));
    Ok(())
})
```

## Machine translation (feature `libretranslate`)

- For dynamic content: inject `Inject<dyn MachineTranslator>` and call `translate_cached(&text, None, &locale())`. It's cached in `laravel::cache`.
- To fill in missing keys in `lang/` files: `laravel lang:translate es [--source en] [--force]`.
- Configuration goes in `LIBRETRANSLATE_URL`, `LIBRETRANSLATE_API_KEY`, `LIBRETRANSLATE_TIMEOUT` and `LIBRETRANSLATE_CACHE_TTL`.
- For details, including how `lang:translate` protects placeholders and when it skips keys, read `references/libretranslate.md`.

## Testing

`#[laravel::test]` apps are isolated, so locale tests can run in parallel.

```rust
app.get("/").header("accept-language", "es").await
    .assert_header("content-language", "es")
    .assert_see("¡Bienvenido");
app.get("/").with_session(json!({ "locale": "es" })).await;
app.get("/").cookie("locale", "es").await;   // the test helper encrypts it like a browser cookie
```

For tests that need their own `lang/` files, faking LibreTranslate, and command tests, see `references/testing.md`.

## Checklist when localizing a feature

1. Add the provider and crate features; set `APP_LOCALE`, `APP_FALLBACK_LOCALE`, and `APP_SUPPORTED_LOCALES` (or create the locale's files).
2. Put strings in `lang/{locale}/{group}.json` (short keys) or `lang/{locale}.json` (strings as keys), in **every** supported locale. Keep the JSON valid, or the app won't boot.
3. Use `t!` / `tc!` / `__()` in Rust and `__()` / `trans_choice()` in templates. Use placeholders, never `format!` concatenation, so translators can reorder words.
4. Use `with_locale` / `with_preferred_locale` for per-recipient work; never `set_locale` inside spawned tasks.
5. Enable `LOCALIZATION_API_MIDDLEWARE` if API clients need negotiation.
6. Run `laravel lang:missing <locale>` for each locale, and add a test that checks a translated page.

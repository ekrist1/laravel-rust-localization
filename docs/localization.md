# Localization

- [Introduction](#introduction)
- [Installation](#installation)
    - [Registering the service provider](#registering-the-service-provider)
    - [Publishing the language files](#publishing-the-language-files)
- [Configuration](#configuration)
    - [Configuring the locale](#configuring-the-locale)
    - [Determining the current locale](#determining-the-current-locale)
    - [Request locale negotiation](#request-locale-negotiation)
    - [Switching the user's locale](#switching-the-users-locale)
- [Defining translation strings](#defining-translation-strings)
    - [Using short keys](#using-short-keys)
    - [Using translation strings as keys](#using-translation-strings-as-keys)
- [Retrieving translation strings](#retrieving-translation-strings)
    - [Replacing parameters in translation strings](#replacing-parameters-in-translation-strings)
    - [Pluralization](#pluralization)
    - [Handling missing translation keys](#handling-missing-translation-keys)
- [Overriding package language files](#overriding-package-language-files)
- [Views and Inertia](#views-and-inertia)
    - [MiniJinja templates](#minijinja-templates)
    - [Inertia pages](#inertia-pages)
- [Machine translation with LibreTranslate](#machine-translation-with-libretranslate)
    - [Configuring LibreTranslate](#configuring-libretranslate)
    - [Translating and caching dynamic text](#translating-and-caching-dynamic-text)
    - [Detecting languages](#detecting-languages)
    - [Auto-translating language files](#auto-translating-language-files)
- [Console commands](#console-commands)
- [Testing](#testing)
- [Differences from Laravel PHP](#differences-from-laravel-php)

<a name="introduction"></a>
## Introduction

`laravel-rust-translation` brings Laravel's localization features to Laravel for Rust as an optional package. It provides a convenient way to retrieve strings in multiple languages from JSON files in your application's `lang` directory, negotiate the active locale per request, handle parameter casing and pluralization, and optionally connect to a [LibreTranslate](https://libretranslate.com/) server for machine translation.

Because a Laravel for Rust server handles many requests concurrently in one process, the active locale is stored in [the request context](https://github.com/laravel/rust-framework/blob/0.x/docs/context.md) rather than a global variable. Concurrent users never interfere with one another, and the locale flows automatically into views and queued jobs.

> [!NOTE]
> This package is in **beta**. The API may still change before `0.2.0`; please report anything surprising.

<a name="installation"></a>
## Installation

Add `laravel-rust-translation` to your application, enabling the optional Cargo features that match the parts of Laravel your application uses:

```shell
cargo add laravel-rust-translation@0.2.0-beta.1 --features minijinja,inertia
```

```toml
# Cargo.toml
[dependencies]
laravel-rust-translation = { version = "0.2.0-beta.1", features = ["minijinja", "inertia"] }
```

This version requires Laravel for Rust 0.4.0. Applications on Laravel for Rust 0.2 can use `0.1.0-beta.2`.

| Feature | Enables |
| --- | --- |
| `minijinja` | The `__()`, `trans()`, `trans_choice()`, and `locale()` template functions in MiniJinja views. |
| `inertia` | `laravel_rust_translation::inertia::shared()` for sharing the active locale and translation dictionary with Inertia pages. |
| `libretranslate` | The `MachineTranslator` trait contract, the `LibreTranslate` HTTP client, and the `lang:translate` console command. |

<a name="registering-the-service-provider"></a>
### Registering the service provider

Activate the package by registering `LocalizationServiceProvider` in your application's `src/app.rs`:

```rust
// src/app.rs
use laravel::foundation::ApplicationBuilder;
use laravel::Application;
use laravel_rust_translation::LocalizationServiceProvider;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        // ...
}
```

Once registered, the provider loads your localization configuration from the environment, binds the `Translator` singleton, registers its console commands, appends the `SetLocale` middleware to the `web` middleware group, and validates your JSON translation files when the application boots (a malformed file stops the application from booting).

<a name="publishing-the-language-files"></a>
### Publishing the language files

To scaffold a starter `lang` directory with default English files, run the `lang:publish` console command:

```shell
laravel lang:publish
```

This creates `lang/en.json` and `lang/en/messages.json`. Pass `--force` to overwrite existing starter files.

<a name="configuration"></a>
## Configuration

<a name="configuring-the-locale"></a>
### Configuring the locale

Configure your application's default, fallback, and supported locales in your `.env` file:

```ini
APP_LOCALE=en
APP_FALLBACK_LOCALE=en
APP_SUPPORTED_LOCALES=en,es,fr
APP_LANG_PATH=lang
```

When a translation key does not exist in the active locale, the translator automatically looks it up in `APP_FALLBACK_LOCALE` before falling back to the raw key itself.

| Environment variable | Default | Purpose |
| --- | --- | --- |
| `APP_LOCALE` | `en` | The default locale when none is resolved for a request or task. |
| `APP_FALLBACK_LOCALE` | `en` | The fallback locale used when a key is missing from the active locale. |
| `APP_SUPPORTED_LOCALES` | *(empty)* | Comma-separated allow-list for request negotiation. When empty, the locales that have files in `lang/` (`{locale}.json` or `{locale}/`) are allowed. |
| `APP_LANG_PATH` | `lang` | Path to your translation files, resolved against `APP_BASE_PATH` when relative. |
| `LOCALIZATION_MIDDLEWARE` | `true` | Automatically register `SetLocale` in the `web` middleware group. |
| `LOCALIZATION_API_MIDDLEWARE` | `false` | Automatically register `SetLocale` in the `api` middleware group. |
| `LOCALIZATION_SESSION_KEY` | `locale` | Session key read by `SetLocale`. |
| `LOCALIZATION_COOKIE_NAME` | `locale` | Cookie name read by `SetLocale`. |
| `LOCALIZATION_QUERY_PARAM` | `locale` | Query string parameter read by `SetLocale` (set empty to disable). |

You may also override any field programmatically in `src/app.rs` using `with_config`:

```rust
use laravel_rust_translation::LocalizationConfig;

Application::configure()
    .with_providers(|providers| {
        providers.add(LocalizationServiceProvider);
    })
    .with_config(|config, _| {
        let loc = config.section_mut::<LocalizationConfig>();
        loc.supported_locales = vec!["en".into(), "es".into(), "fr".into()];
        loc.api_middleware = true;
    })
```

> [!NOTE]
> When `APP_DEBUG=true`, translation files are re-read from disk on each lookup so edits appear immediately without restarting your server. In production (`APP_DEBUG=false`), parsed JSON files, the list of available locales, and Inertia exports are cached in memory. Run `translator.loader().clear_cache()` if you change files at runtime.

<a name="determining-the-current-locale"></a>
### Determining the current locale

Use `locale`, `is_locale`, and `set_locale` anywhere inside a request, console command, or queued job:

```rust
use laravel_rust_translation::prelude::*;

let current = locale();

if is_locale("es") {
    // The current locale is Spanish...
}

// Change the active locale for the remainder of the current request, command, or job...
set_locale("fr");
```

`locale()` and `is_locale()` never panic: outside the application they return `"en"` (or the locale of an enclosing `with_locale`). `set_locale()` needs the application context, like other `laravel::context` helpers.

To run a single operation in another locale (such as rendering an email in a recipient's preferred language), use `with_locale`. The locale applies only to the future you pass, so concurrent futures (`join!`, `join_all`) and the surrounding request keep their own locale, and nothing has to be restored afterwards:

```rust
use laravel_rust_translation::with_locale;

let subject = with_locale("es", async { t!("mail.order_shipped.subject") }).await;
```

Implement `HasLocalePreference` on your `User` model and use `with_preferred_locale` to run work in that user's language (or in the current locale when they have no preference):

```rust
// src/models/user.rs
use laravel_rust_translation::HasLocalePreference;

impl HasLocalePreference for User {
    fn preferred_locale(&self) -> Option<&str> {
        self.locale.as_deref()
    }
}
```

```rust
use laravel::mail;
use laravel_rust_translation::with_preferred_locale;

with_preferred_locale(&user, async {
    mail::to(&user.email).send(OrderShipped { order_id: order.id }).await
})
.await?;
```

> [!WARNING]
> A task started with `laravel::task::spawn` shares its parent's context. Calling `set_locale` inside such a task changes the locale of the request that spawned it. Inside spawned tasks, wrap the work in `with_locale` instead. Spawned tasks also don't inherit an enclosing `with_locale` scope; wrap the spawned future itself.

<a name="request-locale-negotiation"></a>
### Request locale negotiation

By default, `LocalizationServiceProvider` appends `SetLocale` to the `web` middleware group. It runs after `StartSession` (so it can read the session) and before your application's `HandleInertiaRequests` middleware (so shared Inertia props receive the resolved locale). Set `LOCALIZATION_API_MIDDLEWARE=true` to add it to the `api` group too.

For each incoming request, `SetLocale` resolves the locale in the following order, checking each candidate against the allow-list (`APP_SUPPORTED_LOCALES`, or the locales found in `lang/` when that is empty):

1. **Query parameter** (`?locale=es`, configured by `LOCALIZATION_QUERY_PARAM`)
2. **Session** (`session.get("locale")`, configured by `LOCALIZATION_SESSION_KEY`)
3. **Cookie** (`request.cookie("locale")`, configured by `LOCALIZATION_COOKIE_NAME`)
4. **`Accept-Language` header** (parsed by RFC 9110 quality weights, matching exact tags first and primary subtags like `es-MX` → `es` second)
5. **Default locale** (`APP_LOCALE`)

Matching ignores case and treats `-` and `_` alike, so `pt-br` selects a locale configured as `pt_BR`.

> [!NOTE]
> Cookies on `web` routes are encrypted by `EncryptCookies`. A `locale` cookie written by your frontend JavaScript can't be decrypted and is ignored. Either set the cookie from the server (for example, with `laravel::cookie`), or exclude its name from cookie encryption.

`SetLocale` also shares `app_locale` with server-rendered views and sets the `Content-Language` response header. Both follow `set_locale` calls made by your handler, so the header always describes the language of the response. To keep the middleware but drop the header, replace it in `src/app.rs`:

```rust
use laravel_rust_translation::SetLocale;

.with_middleware(|middleware, _| {
    middleware.replace(SetLocale::new().without_content_language_header());
    // Or remove it from every group:
    // middleware.remove::<SetLocale>();
})
```

To stop the provider from registering it at all, set `LOCALIZATION_MIDDLEWARE=false`.

<a name="switching-the-users-locale"></a>
### Switching the user's locale

To let users choose their preferred language and persist it in their session, add a resource handler in `src/http/handlers/locale.rs`:

```rust
// src/http/handlers/locale.rs
use laravel::config::Section;
use laravel::prelude::*;
use laravel_rust_translation::{LocalizationConfig, supported_locale};

#[laravel::input]
#[validate(anyone)]
pub struct UpdateLocale {
    #[validate(required)]
    pub locale: String,
}

pub async fn update(
    config: Section<LocalizationConfig>,
    session: Session,
    Valid(input): Valid<UpdateLocale>,
) -> laravel::Result<Redirect> {
    // Accepts the same locales as `SetLocale`: `APP_SUPPORTED_LOCALES`, or the locales in
    // `lang/` when that is empty. Returns the supported spelling ("pt-br" -> "pt_BR").
    let Some(locale) = supported_locale(&input.locale) else {
        laravel::abort!(422);
    };

    session.put(&config.session_key, &locale);

    Ok(Redirect::back())
}
```

Then register `route.put("/locale", locale::update)` in `src/routes/web.rs`. `supported_locales()` returns the whole allow-list, for building the language menu. (`SetLocale` validates the session value against the allow-list on every request anyway, so an unsupported value is ignored rather than trusted.)

<a name="defining-translation-strings"></a>
## Defining translation strings

Translation files live in the `lang` directory at the root of your application. You may define translations using **short keys** in grouped files, **translation strings as keys** in top-level JSON files, or both together.

```text
lang/
├── en.json
├── es.json
├── en/
│   └── messages.json
└── es/
    └── messages.json
```

<a name="using-short-keys"></a>
### Using short keys

Organize related strings into named JSON files under `lang/{locale}/`. Objects may be nested arbitrarily deep and accessed with dot notation:

```json
// lang/en/messages.json
{
  "welcome": "Welcome to our application!",
  "nav": {
    "home": "Home",
    "settings": "Settings"
  }
}
```

```json
// lang/es/messages.json
{
  "welcome": "¡Bienvenido a nuestra aplicación!",
  "nav": {
    "home": "Inicio",
    "settings": "Configuración"
  }
}
```

<a name="using-translation-strings-as-keys"></a>
### Using translation strings as keys

For applications with many translatable strings, using the default-language string itself as the key avoids inventing symbolic names. Place these translations in `lang/{locale}.json`:

```json
// lang/es.json
{
  "I love programming.": "Me encanta programar."
}
```

When a key exists in both places, the `{locale}.json` entry wins, as in Laravel PHP.

<a name="retrieving-translation-strings"></a>
## Retrieving translation strings

Use the `t!` macro or `__` helper anywhere inside the application: in handlers on any route (`web` or `api`), in tasks spawned with `laravel::task::spawn`, in queued jobs, and in console commands:

```rust
use laravel_rust_translation::prelude::*;

pub async fn show() -> String {
    let heading = t!("messages.welcome");
    let subheading = __("I love programming.");
    let home = t!("messages.nav.home");

    format!("{heading} — {subheading} ({home})")
}
```

Outside the application (for example, in a plain unit test with no `Application`), there is no translator, so the helpers return the key itself with its placeholders replaced.

Keys may be string literals or owned `String`s: `t!(key)` and `t!(&key)` both work.

You may also take `Inject<Translator>` (or resolve it with `laravel::resolve::<Translator>().await?`):

```rust
use laravel::prelude::*;
use laravel_rust_translation::Translator;

pub async fn show(translator: Inject<Translator>) -> String {
    translator.get("messages.welcome", &[])
}
```

To translate for a specific locale regardless of the active locale, use `get_for`:

```rust
let spanish = translator.get_for("messages.welcome", &[], "es");
```

To check whether a translation exists in the active locale, use `has` (or `has_for` with an explicit locale). Neither falls back to `APP_FALLBACK_LOCALE`; use `has_with_fallback` for Laravel PHP's `Lang::has()` behavior:

```rust
if translator.has("messages.welcome") {
    // Translated in the active locale...
}

if translator.has_with_fallback("messages.welcome") {
    // Translated in the active or the fallback locale...
}
```

<a name="replacing-parameters-in-translation-strings"></a>
### Replacing parameters in translation strings

Prefix placeholder names with a colon (`:`) in your translation strings:

```json
// lang/en/messages.json
{
  "welcome": "Welcome, :name"
}
```

Pass placeholder values to `t!` (or as a slice of pairs to `translator.get`):

```rust
let line = t!("messages.welcome", name => "dayle");
// "Welcome, dayle"
```

Just like Laravel PHP, placeholder capitalization automatically adapts the replacement value:

```json
{
  "welcome": "Welcome, :NAME",
  "goodbye": "Goodbye, :Name"
}
```

```rust
t!("messages.welcome", name => "dayle"); // "Welcome, DAYLE"
t!("messages.goodbye", name => "dayle"); // "Goodbye, Dayle"
```

Longer placeholder names win over shorter prefixes (`:name_full` isn't replaced by `:name`), and replacement values are inserted verbatim, never re-scanned for placeholders.

<a name="pluralization"></a>
### Pluralization

Separate singular and plural forms with a pipe (`|`):

```json
// lang/en/messages.json
{
  "apples": "There is one apple|There are many apples"
}
```

Retrieve the appropriate form with `tc!` or `translator.choice`. The count may be any integer type, including the `usize` returned by `.len()`:

```rust
tc!("messages.apples", 1);           // "There is one apple"
tc!("messages.apples", items.len()); // "There are many apples"
```

You may also specify exact counts and inclusive ranges using `{n}` and `[min,max]` selectors (with `*` representing an unbounded side; as in Laravel, `{}` and `[]` are interchangeable). The `:count` placeholder is injected automatically:

```json
// lang/en/messages.json
{
  "apples": "{0} There are none|[1,19] There are some (:count)|[20,*] There are many (:count)"
}
```

```rust
tc!("messages.apples", 0);  // "There are none"
tc!("messages.apples", 5);  // "There are some (5)"
tc!("messages.apples", 25); // "There are many (25)"
```

You may pass additional placeholders alongside the count:

```rust
tc!("messages.minutes_ago", count, author => user.name);
```

When no selector matches, the plural form is chosen by the locale's plural rules, ported from Laravel's `MessageSelector`: one form for languages such as Japanese, Korean, Chinese, Turkish, and Vietnamese; `0`/`1` as singular for French, Brazilian Portuguese (`pt_BR`), and Hindi; three or more forms for Russian, Ukrainian, Polish, Czech, Slovak, Lithuanian, Latvian, Romanian, Slovenian, Irish, Maltese, Welsh, Arabic, and others. Languages without a specific rule use the English rule (`1` vs. everything else). When a line has fewer forms than the rule needs, the first form is used.

<a name="handling-missing-translation-keys"></a>
### Handling missing translation keys

To log or report missing keys whenever a translation cannot be found in either the active or fallback locale, register a handler in `booted` inside `src/app.rs`:

```rust
use laravel_rust_translation::Translator;

Application::configure()
    // ...
    .booted(async |app| {
        let translator = app.resolve::<Translator>().await?;
        translator.handle_missing_keys_using(|key, locale| {
            tracing::warn!(key, locale, "Missing translation key");
        });

        Ok(())
    })
```

<a name="overriding-package-language-files"></a>
## Overriding package language files

Third-party packages can ship their own translation files, either embedded in the binary with `laravel::embed!` or read from a directory, and register them under a namespace during boot:

```rust
use laravel_rust_translation::{LangSource, Translator};

// Inside a package's ServiceProvider::boot:
let translator = app.resolve::<Translator>().await?;
translator.add_namespace("billing", LangSource::Embedded(laravel::embed!("lang")));
```

Reference namespaced translations using `namespace::key` syntax:

```rust
t!("billing::messages.paid", amount => "$42")
```

To override a package's translations in your application without modifying the package, place JSON files at `lang/vendor/{namespace}/{locale}/{group}.json` (or `lang/vendor/{namespace}/{locale}.json`). Your overrides are deep-merged on top of the package's defaults, so you only need to include the keys you want to change.

<a name="views-and-inertia"></a>
## Views and Inertia

<a name="minijinja-templates"></a>
### MiniJinja templates

With the `minijinja` feature enabled, every view automatically has access to the `__()`, `trans()`, `trans_choice()`, and `locale()` functions, plus the `app_locale` shared variable (matching Laravel's built-in `app_name` and `app_url` globals):

```html
<!-- resources/views/app.html -->
<!DOCTYPE html>
<html lang="{{ app_locale }}">
    <body>
        <h1>{{ __("messages.welcome", name=user.name) }}</h1>
        <p>{{ trans("I love programming.") }}</p>
        <span>{{ trans_choice("messages.apples", count) }}</span>
    </body>
</html>
```

`app_locale` is the request's locale (updated by `set_locale`). Inside a `with_locale` scope, such as a mail rendered in the recipient's language, use `{{ locale() }}`, which always reflects the innermost scope.

<a name="inertia-pages"></a>
### Inertia pages

With the `inertia` feature enabled, share the active locale and merged translation dictionary from `HandleInertiaRequests` in `src/http/middleware/handle_inertia_requests.rs`:

```rust
use laravel::inertia::{self, Props, props};
use laravel::prelude::*;

pub struct HandleInertiaRequests;

impl inertia::Middleware for HandleInertiaRequests {
    async fn share(&self, request: &Request) -> laravel::Result<Props> {
        let i18n = laravel_rust_translation::inertia::shared().await?;

        Ok(props! {
            name => laravel::config().app.name.clone(),
            locale => i18n.locale,
            translations => i18n.translations,
            status => request.session().ok().and_then(|session| session.get::<String>("status")),
        })
    }
}
```

The dictionary contains every `{locale}.json` key, every group file under its group name, and every group of a directory-backed package namespace under `"{namespace}::{group}"`, all merged on top of the fallback locale. It is built once per locale and cached in production. Namespaces registered with `LangSource::Embedded` can't be listed and are not exported; register a `LangSource::Directory` for namespaces your frontend needs.

> [!NOTE]
> The whole dictionary is sent with every Inertia response. Keep strings your frontend doesn't need out of `lang/`, or share a smaller subset yourself.

On the React frontend, add a small `useLang` hook that reads the shared `translations` prop and applies the same dot-notation and `:placeholder` rules as the Rust side (longer placeholder names first, single pass, case-adapted values):

```tsx
// resources/js/hooks/use-lang.ts
import { usePage } from '@inertiajs/react';

type Dict = Record<string, unknown>;

const escapeRegExp = (value: string) => value.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
const capitalize = (value: string) => value.charAt(0).toUpperCase() + value.slice(1);

function replacePlaceholders(line: string, replace: Record<string, string | number>): string {
    const variants = new Map<string, string>();
    for (const [name, raw] of Object.entries(replace)) {
        if (!name) continue;
        const value = String(raw);
        variants.set(capitalize(name), capitalize(value));
        variants.set(name.toUpperCase(), value.toUpperCase());
        variants.set(name, value); // The exact name wins, as in Laravel.
    }
    if (variants.size === 0) return line;

    const names = [...variants.keys()].sort((a, b) => b.length - a.length).map(escapeRegExp);
    return line.replace(new RegExp(`:(${names.join('|')})`, 'g'), (match, name: string) => variants.get(name) ?? match);
}

export function useLang() {
    const { locale, translations } = usePage<{ locale: string; translations: Dict }>().props;

    function __(key: string, replace: Record<string, string | number> = {}): string {
        const line = typeof translations[key] === 'string'
            ? translations[key]
            : key.split('.').reduce<unknown>((acc, part) => (
                acc && typeof acc === 'object' ? (acc as Dict)[part] : undefined
            ), translations);

        return replacePlaceholders(typeof line === 'string' ? line : key, replace);
    }

    return { locale, __ };
}
```

<a name="machine-translation-with-libretranslate"></a>
## Machine translation with LibreTranslate

For applications that need automated translation of dynamic user content or want to bootstrap new `lang/` files automatically, enable the `libretranslate` feature:

```toml
[dependencies]
laravel-rust-translation = { version = "0.2.0-beta.1", features = ["libretranslate"] }
```

The built-in `LibreTranslate` client uses `laravel::http::client` and `laravel::cache`, so it integrates directly with Laravel's HTTP faking, timeouts, tracing, and configured cache store.

<a name="configuring-libretranslate"></a>
### Configuring LibreTranslate

Add your LibreTranslate endpoint and optional API key to `.env`:

```ini
LIBRETRANSLATE_URL=http://127.0.0.1:5000
LIBRETRANSLATE_API_KEY=
LIBRETRANSLATE_TIMEOUT=10
LIBRETRANSLATE_CACHE_TTL=86400
```

<a name="translating-and-caching-dynamic-text"></a>
### Translating and caching dynamic text

Inject `Inject<dyn MachineTranslator>` (or `Inject<LibreTranslate>`) into any handler, job, or command:

```rust
use laravel::prelude::*;
use laravel_rust_translation::{MachineTranslator, locale};

pub async fn show(
    post: Post,
    translator: Inject<dyn MachineTranslator>,
) -> laravel::Result<String> {
    let target = locale();
    let body = translator.translate_cached(&post.body, None, &target).await?;

    Ok(body)
}
```

Pass `None` as the source language to let LibreTranslate auto-detect the input language, or `Some("en")` when the source language is known. Locale tags are mapped to the server's language codes: `pt_BR` is sent as `pt-BR`, and a region the server doesn't support falls back to its language (`es_MX` is sent as `es`). The server's language list is fetched once, the first time a regional tag needs it. `translate_cached` stores results in `laravel::cache` for `LIBRETRANSLATE_CACHE_TTL` seconds (keyed by a SHA-256 hash of the text, so keys stay stable across deployments) and `translate_many` translates a batch in a single request.

<a name="detecting-languages"></a>
### Detecting languages

Call `detect` to identify the language of arbitrary text, or `languages` to query the server's supported language pairs:

```rust
let guesses = translator.detect("¡Hola mundo!").await?;
let supported = translator.languages().await?;
```

<a name="auto-translating-language-files"></a>
### Auto-translating language files

Generate or update a locale's JSON files from your default locale using `lang:translate`:

```shell
laravel lang:translate es
laravel lang:translate fr --source en --force
```

By default, `lang:translate` only translates keys that do not yet exist in the target locale, preserving any human-edited translations. Pass `--force` to overwrite existing entries.

The command is careful with Laravel's syntax:

- `:placeholders` are replaced with neutral tokens before translation and restored afterwards, so `:name` never becomes `:nombre`.
- Pluralization lines are translated segment by segment, keeping `{0}` / `[1,19]` selectors and the `|` structure intact.
- If the translation engine drops or duplicates a placeholder, the key is **skipped** with a warning instead of written broken. Translate those few keys by hand.
- Locale tags are mapped to the server's language codes (`es_MX` → `es`, `pt_BR` → `pt-BR`) using its `/languages` list.
- Strings are sent in batches, and progress is saved after every file even when a request fails, so re-running the command continues where it stopped.

<a name="console-commands"></a>
## Console commands

| Command | Description |
| --- | --- |
| `laravel lang:publish [--force]` | Creates starter `lang/{locale}.json` and `lang/{locale}/messages.json` files. |
| `laravel lang:missing <target> [--source <locale>]` | Lists keys present in the source locale that are missing from `<target>` (exits with status `1` if any are missing, making it suitable for CI checks). |
| `laravel lang:translate <target> [--source <locale>] [--force]` | Translates missing keys from the source locale into `<target>` via `MachineTranslator` (requires the `libretranslate` feature). |

Locale arguments must be plain locale tags (letters, digits, `-`, and `_`), so the commands never read or write outside `lang/`.

<a name="testing"></a>
## Testing

Because each `#[laravel::test]` boots an isolated `Application` and stores the active locale in `laravel::context`, localization tests run safely in parallel.

Test HTTP locale negotiation with `.header("accept-language", ...)`, `.cookie(...)`, or `.with_session(...)`:

```rust
use laravel::testing::prelude::*;

#[laravel::test]
async fn welcome_page_renders_in_spanish(app: Application) {
    app.get("/")
        .header("accept-language", "es-MX,es;q=0.9,en;q=0.5")
        .await
        .assert_ok()
        .assert_header("content-language", "es")
        .assert_see("¡Bienvenido");
}

#[laravel::test]
async fn session_locale_overrides_accept_language(app: Application) {
    app.get("/")
        .with_session(json!({ "locale": "es" }))
        .header("accept-language", "en")
        .await
        .assert_ok()
        .assert_header("content-language", "es");
}
```

When using the `libretranslate` feature, fake outgoing LibreTranslate requests with `laravel::http::client::fake()` so tests never hit the network:

```rust
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel_rust_translation::MachineTranslator;

#[laravel::test]
async fn translates_dynamic_text_with_faked_libretranslate(app: Application) {
    let http = client::fake().with(
        "*/translate",
        json!({ "translatedText": "Hola mundo" }),
    );

    let translator = app.resolve::<dyn MachineTranslator>().await;
    let result = translator.translate("Hello world", Some("en"), "es").await.unwrap();

    assert_eq!(result, "Hola mundo");
    http.assert_sent_count(1);
}
```

<a name="differences-from-laravel-php"></a>
## Differences from Laravel PHP

- Translation files are JSON only; PHP array files (`lang/en/messages.php`) aren't supported.
- `Translator::has` doesn't fall back to the fallback locale; use `has_with_fallback` for `Lang::has()` semantics.
- The locale is per request (stored in the request context), not process-global, and `with_locale` scopes are per future.
- Unlisted languages pluralize with the English rule instead of always choosing the first form.
- `SetLocale` (request negotiation) is built in; Laravel PHP leaves this to your own middleware.

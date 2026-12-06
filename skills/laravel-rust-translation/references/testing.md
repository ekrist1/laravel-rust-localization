# Testing localized Laravel for Rust apps

Read this when writing tests for translated pages, locale negotiation, translation files, or the console commands.

## Request negotiation

```rust
use laravel::testing::prelude::*;

#[laravel::test]
async fn home_renders_in_spanish(app: Application) {
    app.get("/")
        .header("accept-language", "es-MX,es;q=0.9,en;q=0.5")
        .await
        .assert_ok()
        .assert_header("content-language", "es")
        .assert_see("¡Bienvenido");
}

#[laravel::test]
async fn priority_is_query_then_session_then_cookie_then_header(app: Application) {
    app.get("/?locale=es").with_session(json!({ "locale": "en" })).await
        .assert_header("content-language", "es");
    app.get("/").with_session(json!({ "locale": "es" })).cookie("locale", "en").await
        .assert_header("content-language", "es");
    app.get("/").cookie("locale", "es").header("accept-language", "en").await
        .assert_header("content-language", "es");
}
```

- `.cookie(name, value)` encrypts the cookie the way the `web` group expects.
- To persist a locale across requests, send the cookies from an earlier response: `app.get("/").with_cookies_from(&previous_response)`.
- Unsupported values (`?locale=zz`) fall back to `APP_LOCALE`. That's worth asserting, so a typo in the allow-list gets caught.

## Using your own `lang/` files

Point the app at a temporary directory with `with_config`:

```rust
let dir = tempfile::tempdir().unwrap();
let lang = dir.path().join("lang");
std::fs::create_dir_all(lang.join("en")).unwrap();
std::fs::write(lang.join("en/messages.json"), r#"{"hi": "Hi :name"}"#).unwrap();

let app = crate::app::configure()        // the app's own ApplicationBuilder
    .with_config(move |config, _| {
        config.section_mut::<laravel_rust_translation::LocalizationConfig>().path = lang.clone();
    })
    .create();

let translator = app.resolve::<laravel_rust_translation::Translator>().await;
assert_eq!(translator.get("messages.hi", &[("name", "Ann")]), "Hi Ann");
```

- In production mode, files are cached. After changing them mid-test, call `translator.loader().clear_cache()`, or set `config.app.debug = true` to re-read on every lookup.
- A malformed JSON file makes `app.boot()` fail with an error containing `invalid translation file`. That's useful as a regression test for translation files.

## Helpers outside requests

```rust
app.scope(async || {
    assert_eq!(t!("messages.hi", name => "Job"), "Hi Job");
    assert_eq!(with_locale("es", async { __("Hello") }).await, "Hola");
}).await;
```

## Console commands

```rust
app.command("lang:publish").await.assert_successful();

let missing = app.command("lang:missing es").await;
missing.assert_exit_code(1);                         // 1 = keys missing, 0 = complete
missing.assert_output_contains("messages.welcome");

app.command("lang:missing ../etc").await.assert_failed();   // invalid locale tags are rejected
```

A CI check that every locale is complete can simply assert `assert_exit_code(0)` for each supported locale.

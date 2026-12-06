# Machine translation with LibreTranslate

Read this when an app needs automatic translation: either of dynamic content (user posts, product descriptions), or to bootstrap a new locale's `lang/` files. It requires the `libretranslate` feature.

## Configuration

```ini
LIBRETRANSLATE_URL=http://127.0.0.1:5000   # self-hosted or https://libretranslate.com
LIBRETRANSLATE_API_KEY=                     # optional
LIBRETRANSLATE_TIMEOUT=10                   # seconds
LIBRETRANSLATE_CACHE_TTL=86400              # seconds; 0 disables translate_cached caching
```

The provider registers `LibreTranslate` as the `dyn MachineTranslator` singleton. You can also build one by hand: `LibreTranslate::new(url).with_api_key(key).with_timeout(...)`.

## Dynamic content

```rust
use laravel_rust_translation::{MachineTranslator, locale};

pub async fn show(post: Post, mt: Inject<dyn MachineTranslator>) -> laravel::Result<String> {
    mt.translate_cached(&post.body, None, &locale()).await   // None = auto-detect source
}
```

- `translate`: uncached, one string.
- `translate_cached`: cached in `laravel::cache`. The key is a SHA-256 of source, target and text, so it stays stable across deploys and Rust upgrades.
- `translate_many(&[String], source, target)`: one batch request. Prefer it in loops.
- `detect(text)`: returns `Vec<DetectedLanguage { language, confidence }>`.
- `languages()`: returns `Vec<LanguageInfo { code, name, targets }>`.
- Locale tags are mapped to the server's codes, so passing `&locale()` straight through is safe: `pt_BR` → `pt-BR`, and an unsupported region falls back to its language (`es_MX` → `es`). The server's `/languages` list is fetched once, the first time a regional tag is used; in tests that use regional locales, fake `*/languages` too, or the tag is sent as-is with a dash (`es-MX`).
- Calls go through `laravel::http::client`, so timeouts, tracing and `client::fake()` all apply.
- Machine translation of user content is a privacy decision: the text leaves the app for the translation server. Mention this when proposing it.

## Bootstrapping `lang/` files: `lang:translate`

```shell
laravel lang:translate es                 # from APP_LOCALE into es, missing keys only
laravel lang:translate fr --source en --force   # re-translate everything
```

What it guarantees, so you can rely on it rather than re-implementing it:
- Existing target strings are kept unless you pass `--force`. Non-string values are copied.
- `:placeholders` are masked as `{0}`, `{1}`, … before sending, and restored afterwards.
- Plural lines are split on `|`, and the `{n}` / `[a,b]` selectors are kept verbatim; only the text of each segment is translated.
- A target string where the source has a group (`"auth": "…"` vs `"auth": { … }`) is kept and reported (`Kept `auth` …`) unless you pass `--force`.
- `:placeholders` must start a word: `Note:Important` is translated as text. Literal `{0}` text in a source string is protected too.
- If the engine drops, duplicates or invents a placeholder token, that key is **skipped**, and a warning (`Skipped `key` …`) goes to stderr. Those keys need a human translation. Look for them, then run `lang:missing` afterwards.
- Locale tags are mapped to the server's codes using `/languages` (`es_MX` → `es`, `pt_BR` → `pt-BR`). Files are still written under the app's tag (`lang/es_MX/...`).
- Requests go in batches of 50. A batch that returns the wrong number of translations is an error, not blank strings. When a request fails, what was translated so far is saved and the skipped keys are still reported, so re-running continues where it stopped.
- Locale arguments must be plain tags (letters, digits, `-`, `_`). Anything path-like is rejected.

Machine output is a first draft. Recommend a human review, especially for plural forms in languages that have more than two.

## Testing without the network

```rust
use laravel::http::client;

let http = client::fake()
    .with("*/translate", json!({ "translatedText": "Hola mundo" }))     // single string
    .with("*/languages", json!([{ "code": "es", "name": "Spanish", "targets": [] }]));

// Batch requests (`translate_many`, `lang:translate`) send `q` as an array and expect an array back:
let http = client::fake().with("*/translate", |request: &client::Request| {
    let body: serde_json::Value = serde_json::from_slice(request.body()).unwrap();
    let out: Vec<String> = body["q"].as_array().unwrap().iter()
        .map(|q| format!("ES:{}", q.as_str().unwrap())).collect();
    json!({ "translatedText": out })
});
```

Run commands inside `app.scope(async || { ... })` when the fake must apply to `app.command(...)`. Use `client::response().status(503)` to simulate a failure.

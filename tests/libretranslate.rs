#![cfg(feature = "libretranslate")]

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use laravel::http::client;
use laravel::testing::prelude::*;
use laravel_rust_translation::{
    LibreTranslate, LocalizationConfig, LocalizationServiceProvider, MachineTranslator,
};
use serde_json::{Value, json};

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("LIBRETRANSLATE_URL", "https://translate.test"),
            ("LIBRETRANSLATE_API_KEY", "test-secret"),
        ])
        .with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        .create()
}

fn create_with_lang(lang_dir: &Path) -> Application {
    let lang_dir = lang_dir.to_path_buf();
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([("LIBRETRANSLATE_URL", "https://translate.test")])
        .with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        .with_config(move |config, _| {
            config.section_mut::<LocalizationConfig>().path = lang_dir.clone();
        })
        .create()
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

fn read_json(path: PathBuf) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn body(request: &client::Request) -> Value {
    serde_json::from_slice(request.body()).unwrap_or_default()
}

/// A fake `/translate` endpoint that translates batches (`q` as an array) with `dictionary`,
/// echoing unknown texts with an `ES:` prefix.
fn translate_batch(request: &client::Request, dictionary: &[(&str, &str)]) -> Value {
    let texts: Vec<String> = body(request)["q"]
        .as_array()
        .expect("lang:translate sends batches")
        .iter()
        .map(|q| {
            let q = q.as_str().unwrap();
            dictionary
                .iter()
                .find(|(from, _)| *from == q)
                .map_or_else(|| format!("ES:{q}"), |(_, to)| (*to).to_owned())
        })
        .collect();
    json!({ "translatedText": texts })
}

#[laravel::test(app = create)]
async fn libretranslate_translates_detects_and_lists_languages(app: Application) {
    let http = client::fake()
        .with(
            "translate.test/translate",
            json!({ "translatedText": "Hola mundo" }),
        )
        .with(
            "translate.test/detect",
            json!([{ "language": "es", "confidence": 98.5 }]),
        )
        .with(
            "translate.test/languages",
            json!([{ "code": "en", "name": "English", "targets": ["es", "fr"] }]),
        );

    let translator = app.resolve::<dyn MachineTranslator>().await;

    let translated = translator
        .translate("Hello world", Some("en"), "es")
        .await
        .unwrap();
    assert_eq!(translated, "Hola mundo");

    let detected = translator.detect("Hola mundo").await.unwrap();
    assert_eq!(detected[0].language, "es");

    let languages = translator.languages().await.unwrap();
    assert_eq!(languages[0].code, "en");
    assert_eq!(languages[0].targets, vec!["es", "fr"]);

    http.assert_sent_count(3);
    http.assert_sent(|request| {
        let body = body(request);
        body["q"] == "Hello world" && body["api_key"] == "test-secret" && body["format"] == "text"
    });
}

#[laravel::test(app = create)]
async fn libretranslate_maps_regional_locales_to_supported_languages(app: Application) {
    let http = client::fake()
        .with("translate.test/translate", |request: &client::Request| {
            if body(request)["q"].is_array() {
                translate_batch(request, &[])
            } else {
                json!({ "translatedText": "Hola" })
            }
        })
        .with(
            "translate.test/languages",
            json!([
                { "code": "en", "name": "English", "targets": [] },
                { "code": "es", "name": "Spanish", "targets": [] },
                { "code": "pt-BR", "name": "Portuguese (Brazil)", "targets": [] },
            ]),
        );

    let translator = app.resolve::<dyn MachineTranslator>().await;
    translator
        .translate("Hello", Some("en_US"), "es_MX")
        .await
        .unwrap();
    translator
        .translate_many(&["Hello".into()], None, "pt_BR")
        .await
        .unwrap();
    translator
        .translate("Hello", Some("en"), "es")
        .await
        .unwrap();

    http.assert_sent(|request| {
        let body = body(request);
        body["source"] == "en" && body["target"] == "es" && body["q"] == "Hello"
    });
    http.assert_sent(|request| {
        let body = body(request);
        body["source"] == "auto" && body["target"] == "pt-BR"
    });
    // The language list is fetched once and reused.
    http.assert_sent_count(4);
}

#[laravel::test(app = create)]
async fn libretranslate_sends_regional_locales_with_a_dash_without_a_language_list(
    app: Application,
) {
    let http = client::fake().with(
        "translate.test/translate",
        json!({ "translatedText": "Olá" }),
    );

    let translator = app.resolve::<dyn MachineTranslator>().await;
    translator
        .translate("Hello", Some("en_US"), "pt_BR")
        .await
        .unwrap();

    http.assert_sent(|request| {
        let body = body(request);
        body["source"] == "en-US" && body["target"] == "pt-BR"
    });
}

#[laravel::test(app = create)]
async fn libretranslate_translate_many_uses_one_batch_request(app: Application) {
    let http = client::fake().with("translate.test/translate", |request: &client::Request| {
        translate_batch(request, &[("One", "Uno"), ("Two", "Dos")])
    });

    let translator = app.resolve::<dyn MachineTranslator>().await;
    let translated = translator
        .translate_many(&["One".into(), "Two".into()], Some("en"), "es")
        .await
        .unwrap();

    assert_eq!(translated, ["Uno", "Dos"]);
    http.assert_sent_count(1);
}

#[laravel::test(app = create)]
async fn libretranslate_rejects_mismatched_batch_responses(app: Application) {
    let _http = client::fake().with(
        "translate.test/translate",
        json!({ "translatedText": ["only one"] }),
    );

    let translator = app.resolve::<dyn MachineTranslator>().await;
    let error = translator
        .translate_many(&["One".into(), "Two".into()], Some("en"), "es")
        .await
        .expect_err("a short batch response must fail");
    assert!(error.to_string().contains("1 translations for 2 texts"));
}

#[laravel::test(app = create)]
async fn libretranslate_caches_repeated_dynamic_translations(app: Application) {
    let http = client::fake().with(
        "translate.test/translate",
        json!({ "translatedText": "Bonjour" }),
    );

    let translator = app.resolve::<LibreTranslate>().await;

    let first = translator
        .translate_cached("Hello", Some("en"), "fr")
        .await
        .unwrap();
    let second = translator
        .translate_cached("Hello", Some("en"), "fr")
        .await
        .unwrap();

    assert_eq!(first, "Bonjour");
    assert_eq!(second, "Bonjour");
    http.assert_sent_count(1);
}

#[laravel::test]
async fn lang_translate_command_generates_missing_locale_files() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");
    write(&lang_dir.join("en.json"), r#"{"Hello": "Hello"}"#);
    write(
        &lang_dir.join("en/messages.json"),
        r#"{"greeting": "Welcome", "nested": {"bye": "Goodbye"}, "flag": true}"#,
    );
    // Existing human translations are kept.
    write(
        &lang_dir.join("es/messages.json"),
        r#"{"greeting": "Hola a todos"}"#,
    );

    let app = create_with_lang(&lang_dir);

    app.scope(async || {
        let http = client::fake().with("translate.test/translate", |request: &client::Request| {
            translate_batch(request, &[("Hello", "Hola"), ("Goodbye", "Adiós")])
        });

        app.command("lang:translate es").await.assert_successful();
        // One batch per file; the unstubbed `/languages` lookup is tolerated.
        http.assert_sent(|request| request.url().ends_with("/translate"));
    })
    .await;

    assert_eq!(read_json(lang_dir.join("es.json"))["Hello"], "Hola");

    let messages = read_json(lang_dir.join("es/messages.json"));
    assert_eq!(messages["greeting"], "Hola a todos");
    assert_eq!(messages["nested"]["bye"], "Adiós");
    assert_eq!(messages["flag"], true);
}

#[laravel::test]
async fn lang_translate_protects_placeholders_and_plural_selectors() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");
    write(
        &lang_dir.join("en/messages.json"),
        r#"{
            "welcome": "Welcome, :name!",
            "apples": "{0} There are none|[1,19] There are some (:count)|[20,*] There are many (:count)",
            "simple": "One apple|Many apples",
            "bye": "Goodbye, :name"
        }"#,
    );

    let app = create_with_lang(&lang_dir);

    app.scope(async || {
        let http = client::fake()
            .with(
                "translate.test/languages",
                json!([
                    { "code": "en", "name": "English", "targets": ["es"] },
                    { "code": "es", "name": "Spanish", "targets": ["en"] }
                ]),
            )
            .with("translate.test/translate", |request: &client::Request| {
                translate_batch(
                    request,
                    &[
                        ("Welcome, {0}!", "¡Bienvenido, {0}!"),
                        ("There are none", "No hay ninguna"),
                        ("There are some ({0})", "Hay algunas ({0})"),
                        ("There are many ({1})", "Hay muchas ({1})"),
                        ("One apple", "Una manzana"),
                        ("Many apples", "Muchas manzanas"),
                        // The engine drops the placeholder token: must not be written.
                        ("Goodbye, {0}", "Adiós"),
                    ],
                )
            });

        let result = app.command("lang:translate es_MX").await;
        result.assert_successful();
        result.assert_error_output_contains("Skipped `bye`");

        // `es_MX` is mapped to the provider's `es`, and no `:name` ever reaches the provider.
        http.assert_sent(|request| {
            let body = body(request);
            request.url().ends_with("/translate")
                && body["target"] == "es"
                && !body.to_string().contains(":name")
                && !body.to_string().contains(":count")
        });
    })
    .await;

    let messages = read_json(lang_dir.join("es_MX/messages.json"));
    assert_eq!(messages["welcome"], "¡Bienvenido, :name!");
    assert_eq!(
        messages["apples"],
        "{0} No hay ninguna|[1,19] Hay algunas (:count)|[20,*] Hay muchas (:count)"
    );
    assert_eq!(messages["simple"], "Una manzana|Muchas manzanas");
    assert!(messages.get("bye").is_none());
}

#[laravel::test]
async fn lang_translate_saves_progress_when_a_batch_fails() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");
    let source: serde_json::Map<String, Value> = (0..60)
        .map(|i| (format!("key{i:02}"), Value::String(format!("Text {i}"))))
        .collect();
    write(
        &lang_dir.join("en/messages.json"),
        &serde_json::to_string(&source).unwrap(),
    );

    let app = create_with_lang(&lang_dir);

    // The first batch (50 strings) succeeds, the second fails.
    app.scope(async || {
        let calls = Arc::new(AtomicUsize::new(0));
        let _http = client::fake().with("translate.test/translate", {
            let calls = Arc::clone(&calls);
            move |request: &client::Request| {
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    client::response().json(translate_batch(request, &[]))
                } else {
                    client::response().status(503)
                }
            }
        });

        app.command("lang:translate es").await.assert_failed();
    })
    .await;

    let partial = read_json(lang_dir.join("es/messages.json"));
    assert_eq!(partial.as_object().unwrap().len(), 50);
    assert_eq!(partial["key00"], "ES:Text 0");

    // A retry only sends the remaining 10 strings.
    app.scope(async || {
        let http = client::fake().with("translate.test/translate", |request: &client::Request| {
            assert_eq!(body(request)["q"].as_array().unwrap().len(), 10);
            translate_batch(request, &[])
        });

        app.command("lang:translate es").await.assert_successful();
        http.assert_sent(|request| request.url().ends_with("/translate"));
    })
    .await;

    let complete = read_json(lang_dir.join("es/messages.json"));
    assert_eq!(complete.as_object().unwrap().len(), 60);
    assert_eq!(complete["key59"], "ES:Text 59");
}

#[laravel::test]
async fn lang_translate_rejects_locales_that_are_not_plain_tags() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");
    write(&lang_dir.join("en.json"), r#"{"Hello": "Hello"}"#);

    let app = create_with_lang(&lang_dir);

    app.scope(async || {
        let http = client::fake();

        let result = app.command("lang:translate ../escaped").await;
        result.assert_failed();
        result.assert_error_output_contains("is not a valid locale");
        http.assert_nothing_sent();
    })
    .await;

    assert!(!dir.path().join("escaped.json").exists());
}

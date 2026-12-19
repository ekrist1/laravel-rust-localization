mod common;

use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex};

use laravel::foundation::ApplicationBuilder;
use laravel::testing::prelude::*;
use laravel_rust_translation::prelude::*;
use laravel_rust_translation::{
    LangSource, LocalizationConfig, LocalizationServiceProvider, SetLocale,
};

struct User {
    locale: Option<String>,
}

impl HasLocalePreference for User {
    fn preferred_locale(&self) -> Option<&str> {
        self.locale.as_deref()
    }
}

fn configure_routes() -> ApplicationBuilder {
    common::configure().with_routing(|routing, _| {
        routing.web(|route| {
            route.get("/greeting", async || {
                format!(
                    "{}|{}|{}|{}|{}",
                    t!("messages.welcome", name => "Taylor"),
                    t!("messages.greeting", name => "dayle"),
                    __("I love programming."),
                    t!("messages.nav.only_en"),
                    tc!("messages.apples", 5),
                )
            });

            route.get("/locale-info", async || {
                format!("{}:{}", locale(), is_locale("es"))
            });

            route.post(
                "/set-session-locale/{code}",
                async |Params(code): Params<String>, session: Session| {
                    session.put("locale", code);
                    "ok"
                },
            );

            route.get("/view", async || {
                view(
                    "fixtures::greeting",
                    data! { name => "Taylor", count => 25 },
                )
            });

            route.get("/namespace", async |translator: Inject<Translator>| {
                translator.get("billing::messages.paid", &[("amount", "$42")])
            });

            route.get("/invalid-locale", async || {
                set_locale("es\n");
                "ok"
            });

            route.get("/switch", async || {
                set_locale("es");
                t!("messages.welcome", name => "Taylor")
            });

            route.get("/spawned", async || -> laravel::Result<String> {
                let line = laravel::task::spawn(async { t!("messages.welcome", name => "Taylor") })
                    .await?;
                Ok(line)
            });

            route.get("/join", async || {
                // `b` outlives `a`, which corrupted the locale with a restore-on-drop guard.
                let (a, b) = tokio::join!(
                    with_locale("es", async {
                        tokio::task::yield_now().await;
                        (locale(), __("I love programming."))
                    }),
                    with_locale("fr", async {
                        for _ in 0..3 {
                            tokio::task::yield_now().await;
                        }
                        locale()
                    }),
                );
                format!("a={}:{} b={b} after={}", a.0, a.1, locale())
            });

            route.get("/spawn-leak", async || -> laravel::Result<String> {
                let (tx, rx) = tokio::sync::oneshot::channel::<()>();
                let task = laravel::task::spawn(async move {
                    with_locale("es", async move {
                        let _ = rx.await;
                    })
                    .await;
                });
                tokio::task::yield_now().await;
                let during = locale();
                let _ = tx.send(());
                task.await?;
                Ok(format!("during={during}"))
            });

            route.get("/macros", async || {
                let key = String::from("messages.apples");
                let items = ["a", "b", "c"];
                format!(
                    "{}|{}|{}",
                    tc!(key, items.len()),
                    tc!(&key, 0u8),
                    t!(String::from("messages.welcome"), name => "Ann"),
                )
            });

            route.get("/preferred/{code}", async |Params(code): Params<String>| {
                let user = User {
                    locale: (code != "none").then_some(code),
                };
                with_preferred_locale(&user, async { __("I love programming.") }).await
            });

            #[cfg(feature = "inertia")]
            route.get(
                "/inertia-payload",
                async || -> laravel::Result<Json<serde_json::Value>> {
                    let shared = laravel_rust_translation::inertia::shared().await?;
                    Ok(Json(serde_json::to_value(shared)?))
                },
            );

            #[cfg(feature = "inertia")]
            route.get("/inertia-page", async || {
                laravel::inertia::render("Home", ())
            });
        });

        routing.api(|route| {
            route.get("/greeting", async || {
                format!("{}|{}", locale(), t!("messages.welcome", name => "Api"))
            });
        });
    })
}

fn create() -> Application {
    configure_routes().create()
}

fn create_with_api_middleware() -> Application {
    configure_routes()
        .with_envs([("LOCALIZATION_API_MIDDLEWARE", "true")])
        .create()
}

fn create_with_empty_allow_list() -> Application {
    configure_routes()
        .with_config(|config, _| {
            config.section_mut::<LocalizationConfig>().supported_locales = Vec::new();
        })
        .create()
}

/// A Portuguese-only application whose `lang/pt.json` uses dotted string keys.
fn configure_portuguese() -> ApplicationBuilder {
    configure_routes().with_config(|config, _| {
        let localization = config.section_mut::<LocalizationConfig>();
        localization.locale = "pt".to_owned();
        localization.fallback_locale = "pt".to_owned();
        localization.supported_locales = vec!["pt".to_owned()];
        localization.path = "tests/fixtures/pt_lang".into();
    })
}

fn create_portuguese() -> Application {
    configure_portuguese().create()
}

/// The Portuguese application with `pt_BR` as a second supported locale. `pt_BR` comes first,
/// so `pt-PT` has to match `pt` by its primary subtag rather than by prefix.
fn configure_portuguese_with_brazilian() -> ApplicationBuilder {
    configure_portuguese().with_config(|config, _| {
        config.section_mut::<LocalizationConfig>().supported_locales =
            vec!["pt_BR".to_owned(), "pt".to_owned()];
    })
}

fn create_portuguese_with_brazilian() -> Application {
    configure_portuguese_with_brazilian().create()
}

#[cfg(feature = "inertia")]
struct HandleInertiaRequests;

#[cfg(feature = "inertia")]
impl laravel::inertia::Middleware for HandleInertiaRequests {
    fn root_view(
        &self,
        page: &laravel::inertia::RootPage<'_>,
    ) -> laravel::Result<laravel::view::Html> {
        Ok(page.body())
    }

    async fn share(&self, _request: &Request) -> laravel::Result<laravel::inertia::Props> {
        let i18n = laravel_rust_translation::inertia::shared().await?;

        Ok(laravel::inertia::props! {
            locale => i18n.locale,
            translations => i18n.translations,
        })
    }
}

fn write(path: &Path, contents: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, contents).unwrap();
}

#[laravel::test(app = create)]
async fn translates_default_locale_with_replacements_and_plurals(app: Application) {
    let response = app.get("/greeting").await;

    response
        .assert_ok()
        .assert_header("content-language", "en")
        .assert_see("Welcome, Taylor!|Hello Dayle (DAYLE)!|I love programming.|English Only|There are some (5)");
}

#[laravel::test(app = create)]
async fn negotiates_locale_from_accept_language_and_falls_back(app: Application) {
    let response = app
        .get("/greeting")
        .header("accept-language", "de-DE,es-MX;q=0.9,en;q=0.5")
        .await;

    response
        .assert_ok()
        .assert_header("content-language", "es")
        .assert_see("¡Bienvenido, Taylor!|¡Hola Dayle (DAYLE)!|Me encanta programar.|English Only|Hay algunas (5)");
}

#[laravel::test(app = create)]
async fn resolves_locale_from_query_param_and_session(app: Application) {
    app.get("/locale-info?locale=es")
        .await
        .assert_ok()
        .assert_see("es:true");

    // Unsupported query locale falls back to default.
    app.get("/locale-info?locale=ja")
        .await
        .assert_ok()
        .assert_see("en:false");

    // Persisted session locale applies to subsequent requests with cookies.
    let saved = app.post("/set-session-locale/es").await;
    saved.assert_ok();
    app.get("/locale-info")
        .with_cookies_from(&saved)
        .await
        .assert_ok()
        .assert_see("es:true");

    // Seeded session locale also works directly in tests.
    app.get("/locale-info")
        .with_session(json!({ "locale": "es" }))
        .await
        .assert_ok()
        .assert_see("es:true");
}

#[laravel::test(app = create)]
async fn query_parameters_are_percent_decoded(app: Application) {
    app.get("/locale-info?locale=e%73")
        .await
        .assert_ok()
        .assert_see("es:true");
}

#[laravel::test(app = create)]
async fn resolves_locale_from_cookie_with_lower_priority_than_session(app: Application) {
    app.get("/locale-info")
        .cookie("locale", "es")
        .await
        .assert_ok()
        .assert_see("es:true");

    // Session beats cookie...
    app.get("/locale-info")
        .cookie("locale", "es")
        .with_session(json!({ "locale": "en" }))
        .await
        .assert_ok()
        .assert_see("en:false");

    // ...and query beats both.
    app.get("/locale-info?locale=es")
        .cookie("locale", "en")
        .with_session(json!({ "locale": "en" }))
        .await
        .assert_ok()
        .assert_see("es:true");

    // Cookie beats Accept-Language; unsupported cookies are ignored.
    app.get("/locale-info")
        .cookie("locale", "es")
        .header("accept-language", "en")
        .await
        .assert_ok()
        .assert_see("es:true");
    app.get("/locale-info")
        .cookie("locale", "../../etc")
        .await
        .assert_ok()
        .assert_see("en:false");
}

#[laravel::test(app = create_with_empty_allow_list)]
async fn empty_allow_list_accepts_only_locales_that_have_files(app: Application) {
    app.get("/locale-info?locale=ES")
        .await
        .assert_ok()
        .assert_header("content-language", "es")
        .assert_see("es:true");

    for unknown in ["zz", "xx-YY", "a1b2c3"] {
        app.get(format!("/locale-info?locale={unknown}"))
            .await
            .assert_ok()
            .assert_header("content-language", "en")
            .assert_see("en:false");
    }

    app.get("/locale-info")
        .header("accept-language", "zz, es-MX;q=0.5")
        .await
        .assert_ok()
        .assert_see("es:true");
}

#[laravel::test(app = create_with_empty_allow_list)]
async fn supported_locale_uses_the_same_allow_list_as_the_middleware(app: Application) {
    app.scope(async || {
        let available = supported_locales();
        assert!(available.contains(&"en".to_owned()), "{available:?}");
        assert!(available.contains(&"es".to_owned()), "{available:?}");
        assert_eq!(supported_locale("ES").as_deref(), Some("es"));
        assert_eq!(supported_locale("es-MX").as_deref(), Some("es"));
        assert_eq!(supported_locale("zz"), None);
    })
    .await;
}

#[laravel::test(app = create)]
async fn supported_locale_prefers_the_configured_allow_list(app: Application) {
    app.scope(async || {
        assert_eq!(supported_locales(), ["en", "es"]);
        assert_eq!(supported_locale("en_GB").as_deref(), Some("en"));
    })
    .await;
}

#[laravel::test(app = create)]
async fn invalid_locale_tags_do_not_break_the_response(app: Application) {
    app.get("/invalid-locale")
        .await
        .assert_ok()
        .assert_header_missing("content-language")
        .assert_see("ok");
}

#[laravel::test]
async fn fallback_lines_are_pluralized_with_the_fallback_locale_rules() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");
    write(
        &lang_dir.join("en/cart.json"),
        r#"{"items": "One item|:count items"}"#,
    );
    write(
        &lang_dir.join("pl/cart.json"),
        r#"{"files": "Jeden plik|:count pliki|:count plików"}"#,
    );

    let app = common::configure()
        .with_config({
            let lang_dir = lang_dir.clone();
            move |config, _| {
                config.section_mut::<LocalizationConfig>().path = lang_dir.clone();
            }
        })
        .create();

    let translator = app.resolve::<Translator>().await;
    // Only in `en`: English rules pick the second form, not Polish index 2 (missing).
    assert_eq!(translator.choice_for("cart.items", 5, &[], "pl"), "5 items");
    assert_eq!(
        translator.choice_for("cart.items", 1, &[], "pl"),
        "One item"
    );
    // Found in `pl`: Polish rules.
    assert_eq!(
        translator.choice_for("cart.files", 5, &[], "pl"),
        "5 plików"
    );
    assert_eq!(translator.choice_for("cart.files", 3, &[], "pl"), "3 pliki");
}

#[laravel::test(app = create)]
async fn content_language_follows_set_locale_in_the_handler(app: Application) {
    app.get("/switch")
        .await
        .assert_ok()
        .assert_header("content-language", "es")
        .assert_see("¡Bienvenido, Taylor!");
}

#[laravel::test]
async fn content_language_header_can_be_disabled_by_replacing_the_middleware() {
    let app = configure_routes()
        .with_middleware(|middleware, _| {
            middleware.replace(SetLocale::new().without_content_language_header());
        })
        .create();

    app.get("/locale-info?locale=es")
        .await
        .assert_ok()
        .assert_header_missing("content-language")
        .assert_see("es:true");
}

#[laravel::test(app = create)]
async fn helpers_translate_inside_spawned_tasks(app: Application) {
    app.get("/spawned")
        .header("accept-language", "es")
        .await
        .assert_ok()
        .assert_see("¡Bienvenido, Taylor!");
}

#[laravel::test(app = create)]
async fn concurrent_with_locale_scopes_are_isolated(app: Application) {
    app.get("/join")
        .await
        .assert_ok()
        .assert_see("a=es:Me encanta programar. b=fr after=en");
}

#[laravel::test(app = create)]
async fn with_locale_in_a_spawned_task_does_not_leak_into_the_request(app: Application) {
    app.get("/spawn-leak")
        .await
        .assert_ok()
        .assert_see("during=en");
}

#[laravel::test(app = create)]
async fn macros_accept_owned_keys_and_any_integer_count(app: Application) {
    app.get("/macros")
        .await
        .assert_ok()
        .assert_see("There are some (3)|There are none|Welcome, Ann!");
}

#[laravel::test(app = create)]
async fn with_preferred_locale_uses_the_model_preference(app: Application) {
    app.get("/preferred/es")
        .await
        .assert_ok()
        .assert_see("Me encanta programar.");
    app.get("/preferred/none")
        .await
        .assert_ok()
        .assert_see("I love programming.");
}

#[laravel::test(app = create)]
async fn api_routes_translate_without_the_api_middleware(app: Application) {
    // `SetLocale` isn't in the `api` group by default, so the default locale applies, but the
    // helpers still find the translator instead of returning raw keys.
    app.get("/api/greeting")
        .header("accept-language", "es")
        .await
        .assert_ok()
        .assert_header_missing("content-language")
        .assert_see("en|Welcome, Api!");
}

#[laravel::test(app = create_with_api_middleware)]
async fn api_middleware_negotiates_locale_when_enabled(app: Application) {
    app.get("/api/greeting")
        .header("accept-language", "es")
        .await
        .assert_ok()
        .assert_header("content-language", "es")
        .assert_see("es|¡Bienvenido, Api!");
}

#[laravel::test(app = create)]
async fn helpers_work_in_application_scope_and_console_context(app: Application) {
    app.scope(async || {
        assert_eq!(t!("messages.welcome", name => "Job"), "Welcome, Job!");
        let spanish = with_locale("es", async { __("I love programming.") }).await;
        assert_eq!(spanish, "Me encanta programar.");
    })
    .await;
}

#[laravel::test(app = create)]
async fn with_locale_scopes_and_restores_previous_locale(app: Application) {
    let translator = app.resolve::<Translator>().await;

    assert_eq!(locale(), "en");
    assert_eq!(
        translator.get("I love programming.", &[]),
        "I love programming."
    );

    let spanish = with_locale("es", async {
        assert!(is_locale("es"));
        translator.get("I love programming.", &[])
    })
    .await;

    assert_eq!(spanish, "Me encanta programar.");
    assert_eq!(locale(), "en");
}

#[laravel::test(app = create)]
async fn has_does_not_fall_back_but_has_with_fallback_does(app: Application) {
    let translator = app.resolve::<Translator>().await;

    with_locale("es", async {
        assert!(!translator.has("messages.nav.only_en"));
        assert!(translator.has_with_fallback("messages.nav.only_en"));
        assert!(!translator.has_with_fallback("messages.nope"));
    })
    .await;
}

#[laravel::test(app = create)]
async fn invokes_missing_key_handler_and_returns_raw_key(app: Application) {
    let translator = app.resolve::<Translator>().await;
    let seen = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let seen_clone = Arc::clone(&seen);

    translator.handle_missing_keys_using(move |key, loc| {
        seen_clone
            .lock()
            .unwrap()
            .push((key.to_owned(), loc.to_owned()));
    });

    assert_eq!(
        translator.get("messages.does_not_exist", &[]),
        "messages.does_not_exist"
    );
    assert!(!translator.has("messages.does_not_exist"));
    assert!(translator.has("messages.welcome"));

    let recorded = seen.lock().unwrap();
    assert_eq!(
        recorded.as_slice(),
        &[("messages.does_not_exist".to_owned(), "en".to_owned())]
    );
}

#[laravel::test]
async fn supports_package_namespaces_and_vendor_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let app_lang = dir.path().join("app_lang");
    let pkg_lang = dir.path().join("pkg_lang");

    write(
        &pkg_lang.join("en/messages.json"),
        r#"{"paid": "Package paid :amount", "refunded": "Package refunded"}"#,
    );
    write(
        &app_lang.join("vendor/billing/en/messages.json"),
        r#"{"paid": "Custom paid :amount"}"#,
    );

    let app = configure_routes()
        .with_config({
            let app_lang = app_lang.clone();
            move |config, _| {
                config.section_mut::<LocalizationConfig>().path = app_lang.clone();
            }
        })
        .create();

    let translator = app.resolve::<Translator>().await;
    translator.add_namespace("billing", LangSource::Directory(pkg_lang));

    app.get("/namespace")
        .await
        .assert_ok()
        .assert_see("Custom paid $42");

    assert_eq!(
        translator.get("billing::messages.refunded", &[]),
        "Package refunded"
    );
}

#[laravel::test]
async fn supports_embedded_namespaces_with_flat_json_vendor_overrides() {
    let dir = tempfile::tempdir().unwrap();
    let app_lang = dir.path().join("lang");
    write(
        &app_lang.join("vendor/shop/en.json"),
        r#"{"Invoice": "Receipt"}"#,
    );

    let app = common::configure()
        .with_config({
            let app_lang = app_lang.clone();
            move |config, _| {
                config.section_mut::<LocalizationConfig>().path = app_lang.clone();
            }
        })
        .create();

    let translator = app.resolve::<Translator>().await;
    translator.add_namespace(
        "shop",
        LangSource::Embedded(laravel::embed!("tests/fixtures/pkg_lang")),
    );

    // Embedded grouped and flat files.
    assert_eq!(
        translator.get_for("shop::messages.paid", &[("amount", "€5")], "es"),
        "Paquete pagado €5"
    );
    assert_eq!(
        translator.get_for("shop::messages.refunded", &[], "es"),
        "Package refunded"
    );
    assert_eq!(
        translator.get("shop::Thanks for your order", &[]),
        "Thanks for your order"
    );
    // The application's flat vendor override wins, other keys still come from the package.
    assert_eq!(translator.get("shop::Invoice", &[]), "Receipt");
}

#[laravel::test]
async fn debug_mode_hot_reloads_translation_files() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");
    write(&lang_dir.join("en/messages.json"), r#"{"hi": "Hi"}"#);

    let app = common::configure()
        .with_config({
            let lang_dir = lang_dir.clone();
            move |config, _| {
                config.app.debug = true;
                config.section_mut::<LocalizationConfig>().path = lang_dir.clone();
            }
        })
        .create();

    let translator = app.resolve::<Translator>().await;
    assert_eq!(translator.get("messages.hi", &[]), "Hi");

    write(&lang_dir.join("en/messages.json"), r#"{"hi": "Hello"}"#);
    assert_eq!(translator.get("messages.hi", &[]), "Hello");
}

#[laravel::test]
async fn production_mode_caches_translation_files_until_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");
    write(&lang_dir.join("en/messages.json"), r#"{"hi": "Hi"}"#);

    let app = common::configure()
        .with_config({
            let lang_dir = lang_dir.clone();
            move |config, _| {
                config.app.debug = false;
                config.section_mut::<LocalizationConfig>().path = lang_dir.clone();
            }
        })
        .create();

    let translator = app.resolve::<Translator>().await;
    assert_eq!(translator.get("messages.hi", &[]), "Hi");

    write(&lang_dir.join("en/messages.json"), r#"{"hi": "Hello"}"#);
    assert_eq!(translator.get("messages.hi", &[]), "Hi");

    translator.loader().clear_cache();
    assert_eq!(translator.get("messages.hi", &[]), "Hello");
}

#[cfg(feature = "minijinja")]
#[laravel::test(app = create)]
async fn minijinja_helpers_render_localized_views(app: Application) {
    let response = app.get("/view").header("accept-language", "es").await;

    response
        .assert_ok()
        .assert_see(r#"<html lang="es" data-locale="es">"#)
        .assert_see("<h1>¡Bienvenido, Taylor!</h1>")
        .assert_see("<p>Me encanta programar.</p>")
        .assert_see("<span>Hay muchas (25)</span>");
}

#[cfg(feature = "inertia")]
#[laravel::test(app = create)]
async fn inertia_shared_payload_merges_active_and_fallback_translations(app: Application) {
    let translator = app.resolve::<Translator>().await;
    translator.add_namespace(
        "shop",
        LangSource::Directory("tests/fixtures/pkg_lang".into()),
    );

    let response = app
        .get("/inertia-payload")
        .header("accept-language", "es")
        .await;

    response.assert_ok();
    let payload: serde_json::Value = response.json();

    assert_eq!(payload["locale"], "es");
    assert_eq!(payload["fallback_locale"], "en");
    assert_eq!(
        payload["translations"]["I love programming."],
        "Me encanta programar."
    );
    assert_eq!(
        payload["translations"]["Fallback only"],
        "Fallback only in English"
    );
    assert_eq!(payload["translations"]["messages"]["nav"]["home"], "Inicio");
    assert_eq!(
        payload["translations"]["messages"]["nav"]["only_en"],
        "English Only"
    );
    // Directory-backed namespaces are exported under `namespace::group`.
    assert_eq!(
        payload["translations"]["shop::messages"]["paid"],
        "Paquete pagado :amount"
    );
    assert_eq!(
        payload["translations"]["shop::messages"]["refunded"],
        "Package refunded"
    );
    assert_eq!(payload["translations"]["shop::Invoice"], "Invoice");
}

#[laravel::test(app = create_portuguese)]
async fn string_keys_with_dots_translate_from_the_flat_json_file(app: Application) {
    app.scope(async || {
        assert_eq!(t!("auth.sign_in.title"), "Entrar na conta");
        assert_eq!(__("auth.sign_in.title"), "Entrar na conta");
        assert_eq!(t!("auth.sign_in.greeting", name => "Ana"), "Olá, Ana!");
        assert_eq!(t!("auth.sign_in.greeting", name => "ana"), "Olá, ana!");
        assert_eq!(t!("auth.sign_up.title"), "auth.sign_up.title");
    })
    .await;
}

#[laravel::test(app = create_portuguese)]
async fn portuguese_plurals_follow_laravel_rules(app: Application) {
    let translator = app.resolve::<Translator>().await;

    app.scope(async || {
        // `pt` (European Portuguese) is singular only for 1, like English.
        assert_eq!(tc!("cards.due", 0), "Tens 0 cartões para rever");
        assert_eq!(tc!("cards.due", 1), "Tens 1 cartão para rever");
        assert_eq!(tc!("cards.due", 2), "Tens 2 cartões para rever");
        assert_eq!(tc!("tests.questions", 0), "Sem perguntas");
        assert_eq!(tc!("tests.questions", 1), "Uma pergunta");
        assert_eq!(tc!("tests.questions", 7), "7 perguntas");
    })
    .await;

    // `pt_PT` has its own file, so its line is pluralized with the `pt_PT` rule: 0 is plural.
    assert_eq!(
        translator.choice_for("cards.due", 0, &[], "pt_PT"),
        "Tens 0 cartões por rever"
    );
    assert_eq!(
        translator.choice_for("cards.due", 1, &[], "pt_PT"),
        "Tens 1 cartão por rever"
    );
    // `pt_BR` treats 0 as singular.
    assert_eq!(
        translator.choice_for("cards.due", 0, &[], "pt_BR"),
        "Você tem 0 cartão para revisar"
    );
    assert_eq!(
        translator.choice_for("cards.due", 2, &[], "pt_BR"),
        "Você tem 2 cartões para revisar"
    );
}

#[laravel::test(app = create_portuguese_with_brazilian)]
async fn accept_language_picks_pt_or_pt_br_and_falls_back_to_pt(app: Application) {
    for (header, locale, content_language) in [
        ("pt-PT,pt;q=0.9,en;q=0.8", "pt", "pt"),
        ("pt-BR", "pt_BR", "pt-BR"),
        ("en-GB,en;q=0.9", "pt", "pt"),
    ] {
        app.get("/locale-info")
            .header("accept-language", header)
            .await
            .assert_ok()
            .assert_header("content-language", content_language)
            .assert_see(&format!("{locale}:false"));
    }
}

#[cfg(feature = "inertia")]
#[laravel::test]
async fn inertia_middleware_shares_the_string_keyed_dictionary() {
    let app = configure_portuguese_with_brazilian()
        .with_middleware(|middleware, _| {
            middleware.web(|web| {
                web.append(laravel::inertia::middleware(HandleInertiaRequests));
            });
        })
        .create();

    let response = app
        .get("/inertia-page")
        .header("accept-language", "pt-PT,pt;q=0.9")
        .await;

    response
        .assert_ok()
        .assert_header("content-language", "pt")
        .assert_inertia()
        .component("Home")
        .equals("locale", "pt")
        .satisfies(
            "translations",
            |translations: serde_json::Map<String, serde_json::Value>| {
                translations["auth.sign_in.title"] == "Entrar na conta"
                    && translations["auth.sign_in.greeting"] == "Olá, :name!"
                    && translations["cards.due"]
                        == "Tens :count cartão para rever|Tens :count cartões para rever"
            },
        );

    // `SetLocale` runs before `HandleInertiaRequests`, so `share` sees the negotiated locale.
    app.get("/inertia-page")
        .header("accept-language", "pt-BR")
        .await
        .assert_inertia()
        .equals("locale", "pt_BR")
        .satisfies(
            "translations",
            |translations: serde_json::Map<String, serde_json::Value>| {
                translations["cards.due"]
                    == "Você tem :count cartão para revisar|Você tem :count cartões para revisar"
                    && translations["auth.sign_in.title"] == "Entrar na conta"
            },
        );
}

#[laravel::test]
async fn lang_publish_and_lang_missing_commands_work() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");

    let app = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        .with_config({
            let lang_dir = lang_dir.clone();
            move |config, _| {
                config.section_mut::<LocalizationConfig>().path = lang_dir.clone();
            }
        })
        .create();

    app.command("lang:publish").await.assert_successful();

    assert!(lang_dir.join("en.json").is_file());
    assert!(lang_dir.join("en/messages.json").is_file());

    let missing = app.command("lang:missing es").await;
    missing.assert_exit_code(1);
    missing.assert_output_contains("messages.welcome");
}

#[laravel::test(app = create_portuguese)]
async fn lang_missing_exits_with_one_only_when_keys_are_missing(app: Application) {
    // The source defaults to the configured locale, `pt` (set by `configure_portuguese`), which
    // has keys `pt_BR` lacks.
    let missing = app.command("lang:missing pt_BR").await;
    missing.assert_exit_code(1);
    missing.assert_output_contains("auth.sign_in.title");
    missing.assert_output_missing("cards.due");

    app.command("lang:missing pt --source pt_BR")
        .await
        .assert_exit_code(0);
}

#[laravel::test(app = create)]
async fn lang_missing_rejects_locales_that_are_not_plain_tags(app: Application) {
    let result = app.command("lang:missing ../../etc").await;
    result.assert_failed();
    result.assert_error_output_contains("is not a valid locale");

    let result = app.command("lang:missing es --source ../en").await;
    result.assert_failed();
    result.assert_error_output_contains("is not a valid locale");
}

#[laravel::test]
async fn invalid_translation_json_prevents_application_from_booting() {
    let dir = tempfile::tempdir().unwrap();
    let lang_dir = dir.path().join("lang");
    fs::create_dir_all(&lang_dir).unwrap();
    fs::write(lang_dir.join("en.json"), "{ invalid json").unwrap();

    let error = Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        .with_config(move |config, _| {
            config.section_mut::<LocalizationConfig>().path = lang_dir.clone();
        })
        .create()
        .boot()
        .await
        .expect_err("boot should fail on malformed JSON")
        .to_string();

    assert!(error.contains("invalid translation file"), "{error}");
}

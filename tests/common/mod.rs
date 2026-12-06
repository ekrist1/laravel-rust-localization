use laravel::foundation::ApplicationBuilder;
use laravel::prelude::*;
use laravel_rust_localization::LocalizationServiceProvider;

pub fn configure() -> ApplicationBuilder {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_envs([
            ("APP_LOCALE", "en"),
            ("APP_FALLBACK_LOCALE", "en"),
            ("APP_SUPPORTED_LOCALES", "en,es"),
            ("APP_LANG_PATH", "tests/fixtures/lang"),
        ])
        .with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        .with_views(|views, _| {
            views.namespace("fixtures", "tests/fixtures/views");
        })
}

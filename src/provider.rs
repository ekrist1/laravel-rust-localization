use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::foundation::ServiceProvider;

use crate::config::LocalizationConfig;
use crate::middleware::SetLocale;
use crate::translator::{Translator, TranslatorSlot};

/// Registers localization configuration, the [`Translator`] singleton, console commands,
/// [`SetLocale`] middleware, and optional template helpers.
///
/// Register in `src/app.rs`:
///
/// ```no_run
/// use laravel::Application;
/// use laravel_rust_localization::LocalizationServiceProvider;
///
/// Application::configure().with_providers(|providers| {
///     providers.add(LocalizationServiceProvider);
/// });
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalizationServiceProvider;

impl ServiceProvider for LocalizationServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
        if config.get::<TranslatorSlot>().is_none() {
            config.set(TranslatorSlot::default());
        }
    }

    fn register(&self, app: &mut Registrar) {
        let loc_config = app.config().section::<LocalizationConfig>().clone();
        let translator = Translator::from_config(app.config());

        if let Some(slot) = app.config().get::<TranslatorSlot>() {
            slot.set(translator.clone());
        }

        #[cfg(feature = "minijinja")]
        register_minijinja_helpers(app);

        app.instance(translator);
        app.discover(env!("CARGO_CRATE_NAME"));

        if loc_config.middleware {
            // Appended in `web` so it runs after `StartSession` (enabling session locale lookup)
            // and before the consuming application's `HandleInertiaRequests`.
            app.middleware().web(|web| {
                web.append(SetLocale::new());
            });
        }

        if loc_config.api_middleware {
            app.middleware().api(|api| {
                api.append(SetLocale::new());
            });
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let translator = app.resolve::<Translator>().await?;
        translator.validate()?;

        Ok(())
    }
}

#[cfg(feature = "minijinja")]
fn register_minijinja_helpers(app: &mut Registrar) {
    use laravel::view::minijinja::value::{Kwargs, Value};

    fn kwargs_to_pairs(kwargs: &Kwargs) -> Vec<(String, String)> {
        kwargs
            .args()
            .filter_map(|name| {
                let value: Value = kwargs.get(name).ok()?;
                Some((name.to_owned(), value.to_string()))
            })
            .collect()
    }

    fn translate(key: &str, kwargs: &Kwargs) -> String {
        let owned = kwargs_to_pairs(kwargs);
        let refs: Vec<(&str, &str)> = owned
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        crate::trans(key, &refs)
    }

    app.views().minijinja(move |env| {
        env.add_function("__", |key: String, kwargs: Kwargs| translate(&key, &kwargs));
        env.add_function("trans", |key: String, kwargs: Kwargs| {
            translate(&key, &kwargs)
        });
        env.add_function("trans_choice", |key: String, count: i64, kwargs: Kwargs| {
            let owned = kwargs_to_pairs(&kwargs);
            let refs: Vec<(&str, &str)> = owned
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            crate::choice(&key, count, &refs)
        });
        env.add_function("locale", crate::locale::locale);
    });
}

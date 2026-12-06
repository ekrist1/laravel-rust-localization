use std::sync::Arc;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::locale::{fallback_locale, locale};
use crate::translator::{Translator, current_translator};

/// Localization payload ready to be shared with Inertia pages.
#[derive(Debug, Clone, Serialize)]
pub struct SharedLocalization {
    /// Active request locale (for example, `"es"`).
    pub locale: String,
    /// Configured fallback locale (for example, `"en"`).
    pub fallback_locale: String,
    /// Merged translation dictionary for the active locale (falling back to `fallback_locale`).
    ///
    /// Shared (not copied) between requests in production; see
    /// [`TranslationLoader::export`](crate::TranslationLoader::export) for its shape.
    pub translations: Arc<Map<String, Value>>,
}

/// Builds a [`SharedLocalization`] payload for the current request's locale.
///
/// Use inside your application's `HandleInertiaRequests::share` method:
///
/// ```no_run
/// use laravel::inertia::{self, Props, props};
/// use laravel::prelude::*;
///
/// pub struct HandleInertiaRequests;
///
/// impl inertia::Middleware for HandleInertiaRequests {
///     async fn share(&self, _request: &Request) -> laravel::Result<Props> {
///         let i18n = laravel_rust_localization::inertia::shared().await?;
///
///         Ok(props! {
///             locale => i18n.locale,
///             translations => i18n.translations,
///         })
///     }
/// }
/// ```
///
/// # Errors
///
/// Returns an error if [`Translator`] cannot be resolved from the service container.
///
/// The whole dictionary is sent with every Inertia response; keep strings the frontend doesn't
/// need out of the `lang/` files it exports, or share a subset yourself.
pub async fn shared() -> laravel::Result<SharedLocalization> {
    let active = locale();
    let translator = match current_translator() {
        Some(translator) => translator,
        None => (*laravel::resolve::<Translator>().await?).clone(),
    };

    Ok(SharedLocalization {
        translations: translator.export(&active),
        locale: active,
        fallback_locale: fallback_locale(),
    })
}

//! Laravel-style localization and optional LibreTranslate support for Laravel for Rust.
//!
//! Register [`LocalizationServiceProvider`] in `src/app.rs`:
//!
//! ```no_run
//! use laravel::Application;
//! use laravel_rust_translation::LocalizationServiceProvider;
//!
//! Application::configure().with_providers(|providers| {
//!     providers.add(LocalizationServiceProvider);
//! });
//! ```
//!
//! The full usage guide lives in `docs/localization.md` in the source repository.

#![warn(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]

mod commands;
mod config;
/// Inertia integration helpers for sharing the active locale and translation dictionary.
#[cfg(feature = "inertia")]
#[cfg_attr(docsrs, doc(cfg(feature = "inertia")))]
pub mod inertia;
#[cfg(feature = "libretranslate")]
mod libretranslate;
mod loader;
mod locale;
mod middleware;
mod provider;
mod replace;
mod selector;
mod translator;

#[cfg(feature = "libretranslate")]
#[cfg_attr(docsrs, doc(cfg(feature = "libretranslate")))]
pub use crate::commands::translate_locale;
pub use crate::commands::{missing_translations, publish_lang};
#[cfg(feature = "libretranslate")]
#[cfg_attr(docsrs, doc(cfg(feature = "libretranslate")))]
pub use crate::config::LibreTranslateConfig;
pub use crate::config::LocalizationConfig;
#[cfg(feature = "libretranslate")]
#[cfg_attr(docsrs, doc(cfg(feature = "libretranslate")))]
pub use crate::libretranslate::{
    DetectedLanguage, LanguageInfo, LibreTranslate, MachineTranslator,
};
pub use crate::loader::{LangSource, LoaderError, TranslationLoader};
pub use crate::locale::{
    HasLocalePreference, clear_locale, fallback_locale, is_locale, locale,
    negotiate_accept_language, set_locale, supported_locale, supported_locales, with_locale,
    with_locale_sync, with_preferred_locale,
};
pub use crate::middleware::SetLocale;
pub use crate::provider::LocalizationServiceProvider;
pub use crate::translator::{
    __, Translator, choice, current_translator, has, scope_translator, trans,
};

/// Commonly used localization items in one import.
pub mod prelude {
    pub use crate::{
        __, HasLocalePreference, Translator, choice, has, is_locale, locale, set_locale,
        supported_locale, supported_locales, t, tc, trans, with_locale, with_preferred_locale,
    };
}

/// Translates a key using the [current translator](current_translator), with optional
/// `:placeholder` replacements. The key may be a `&str`, `String`, or anything else that
/// implements `AsRef<str>`.
///
/// ```
/// use laravel_rust_translation::t;
///
/// let plain = t!("messages.welcome");
/// let greeting = t!("Welcome, :Name!", name => "dayle");
/// assert_eq!(greeting, "Welcome, Dayle!");
///
/// let key = String::from("messages.welcome");
/// let owned = t!(key);
/// ```
#[macro_export]
macro_rules! t {
    ($key:expr $(,)?) => {
        $crate::trans(::core::convert::AsRef::<str>::as_ref(&$key), &[])
    };
    ($key:expr, $($name:ident => $value:expr),+ $(,)?) => {{
        let __values = [$(($crate::__stringify_key!($name), ::std::string::ToString::to_string(&$value))),+];
        let __refs: ::std::vec::Vec<(&str, &str)> = __values
            .iter()
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        $crate::trans(::core::convert::AsRef::<str>::as_ref(&$key), &__refs)
    }};
}

/// Translates and pluralizes a key based on `count` using the
/// [current translator](current_translator).
///
/// `count` may be any primitive integer type (including `usize` from `.len()`); values outside
/// the `i64` range saturate.
///
/// ```
/// use laravel_rust_translation::tc;
///
/// let msg = tc!("{0} None|{1} One apple|[2,*] :count apples", 5);
/// assert_eq!(msg, "5 apples");
///
/// let items = vec!["a", "b"];
/// assert_eq!(tc!("One item|:count items", items.len()), "2 items");
/// ```
#[macro_export]
macro_rules! tc {
    ($key:expr, $count:expr $(,)?) => {
        $crate::choice(
            ::core::convert::AsRef::<str>::as_ref(&$key),
            $crate::__plural_count($count),
            &[],
        )
    };
    ($key:expr, $count:expr, $($name:ident => $value:expr),+ $(,)?) => {{
        let __values = [$(($crate::__stringify_key!($name), ::std::string::ToString::to_string(&$value))),+];
        let __refs: ::std::vec::Vec<(&str, &str)> = __values
            .iter()
            .map(|(k, v)| (*k, v.as_str()))
            .collect();
        $crate::choice(
            ::core::convert::AsRef::<str>::as_ref(&$key),
            $crate::__plural_count($count),
            &__refs,
        )
    }};
}

#[doc(hidden)]
#[macro_export]
macro_rules! __stringify_key {
    ($name:ident) => {
        stringify!($name)
    };
}

/// Integer types accepted as a pluralization count by [`tc!`].
#[doc(hidden)]
pub trait PluralCount {
    /// Converts the count to `i64`, saturating values outside its range.
    fn into_plural_count(self) -> i64;
}

macro_rules! impl_plural_count {
    ($($ty:ty),*) => {$(
        impl PluralCount for $ty {
            fn into_plural_count(self) -> i64 {
                i64::try_from(self).unwrap_or(if self > 0 { i64::MAX } else { i64::MIN })
            }
        }

        impl PluralCount for &$ty {
            fn into_plural_count(self) -> i64 {
                (*self).into_plural_count()
            }
        }
    )*};
}

impl_plural_count!(
    i8, i16, i32, i64, i128, isize, u8, u16, u32, u64, u128, usize
);

#[doc(hidden)]
pub fn __plural_count(count: impl PluralCount) -> i64 {
    count.into_plural_count()
}

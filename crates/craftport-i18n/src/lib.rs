// SPDX-FileCopyrightText: 2026 The Craft Port Authors
// SPDX-License-Identifier: GPL-3.0-or-later

mod i18n_errors_gen;

use std::sync::LazyLock;

use craftport_common::Language;
use i18n_embed::{
    DesktopLanguageRequester, LanguageLoader,
    fluent::{FluentLanguageLoader, fluent_language_loader},
};
use rust_embed::RustEmbed;
use unic_langid::LanguageIdentifier;

#[derive(RustEmbed)]
#[folder = "../../assets/i18n/"]
struct Localizations;

pub static LANGUAGE_LOADER: LazyLock<FluentLanguageLoader> = LazyLock::new(|| {
    let loader = fluent_language_loader!();
    if let Err(err) = loader.load_fallback_language(&Localizations) {
        tracing::error!("Failed to load fallback en-US language: {err}");
    }

    loader
});

fn select_language(loader: &FluentLanguageLoader, requested: &[LanguageIdentifier]) {
    let parse_lang = |lang: Language| {
        lang.tag()
            .and_then(|tag| tag.parse::<LanguageIdentifier>().ok())
    };
    let fallback = loader.fallback_language();
    let en_qabs = parse_lang(Language::UpsideDownEnglish);
    let zh_cn = parse_lang(Language::SimplifiedChinese);
    let zh_qabm = parse_lang(Language::MartianChinese);

    let normalized: Vec<LanguageIdentifier> = requested
        .iter()
        .map(|id| {
            let script = id.script.as_ref().map(|s| s.as_str());
            // Normalize English and Chinese locales so private-script variants (en-Qabs / zh-Qabm)
            // match explicitly even with region subtags, without affecting standard locales.
            match (id.language.as_str(), script) {
                ("en", Some("Qabs")) => en_qabs.as_ref().unwrap_or(id).clone(),
                ("en", _) => fallback.clone(),
                ("zh", Some("Qabm")) => zh_qabm.as_ref().unwrap_or(id).clone(),
                ("zh", _) => zh_cn.as_ref().unwrap_or(id).clone(),
                _ => id.clone(),
            }
        })
        .collect();
    let _ = i18n_embed::select(loader, &Localizations, &normalized);
}

pub fn apply_language(lang: Language) {
    let requested: Vec<LanguageIdentifier> = match lang.tag() {
        Some(tag) => tag.parse().into_iter().collect(),
        None => DesktopLanguageRequester::requested_languages(),
    };

    select_language(&LANGUAGE_LOADER, &requested);
}

pub trait LocalizeError {
    fn to_i18n(&self) -> String;
}

impl<T: LocalizeError + ?Sized> LocalizeError for &T {
    fn to_i18n(&self) -> String {
        (**self).to_i18n()
    }
}

// A hacky trick.

/// Perform type dispatch by reference, using autoref-based specialization
/// So that "LocalizeError" automatically calls "to_i18n()" to obtain the translated string
/// "Path" automatically uses "display()" to display the path
#[doc(hidden)]
pub struct I18nWrapper<T>(pub T);

#[doc(hidden)]
pub trait I18nErrorKind {
    fn to_i18n_arg(&self) -> String;
}
impl<T: LocalizeError> I18nErrorKind for &&I18nWrapper<T> {
    fn to_i18n_arg(&self) -> String {
        self.0.to_i18n()
    }
}

#[doc(hidden)]
pub trait I18nPathKind {
    fn to_i18n_arg(&self) -> String;
}
impl I18nPathKind for &I18nWrapper<&std::path::Path> {
    fn to_i18n_arg(&self) -> String {
        self.0.display().to_string()
    }
}
impl I18nPathKind for &I18nWrapper<&&std::path::Path> {
    fn to_i18n_arg(&self) -> String {
        self.0.display().to_string()
    }
}
impl I18nPathKind for &I18nWrapper<&std::path::PathBuf> {
    fn to_i18n_arg(&self) -> String {
        self.0.display().to_string()
    }
}
impl I18nPathKind for &I18nWrapper<&&std::path::PathBuf> {
    fn to_i18n_arg(&self) -> String {
        self.0.display().to_string()
    }
}

#[doc(hidden)]
pub trait I18nDisplayKind {
    fn to_i18n_arg(&self) -> String;
}
impl<T: std::fmt::Display> I18nDisplayKind for I18nWrapper<T> {
    fn to_i18n_arg(&self) -> String {
        self.0.to_string()
    }
}

#[doc(hidden)]
pub trait I18nAnyhowKind {
    fn to_i18n_arg(&self) -> String;
}
impl I18nAnyhowKind for &I18nWrapper<&anyhow::Error> {
    fn to_i18n_arg(&self) -> String {
        format!("{:#}", self.0)
    }
}
impl I18nAnyhowKind for &I18nWrapper<&&anyhow::Error> {
    fn to_i18n_arg(&self) -> String {
        format!("{:#}", self.0)
    }
}

#[macro_export]
macro_rules! t {
    // Garbage syntax

    // "default_en" is used by xtask to automatically generate the English source text.
    ($message_id:literal, $default_en:literal) => {{
        $crate::LANGUAGE_LOADER.get($message_id)
    }};
    ($message_id:literal, $default_en:literal, $($key:ident = $value:expr),+$(,)?) => {{
        let mut args = std::collections::HashMap::new();
        #[allow(unused_imports)]
        use $crate::{I18nDisplayKind as _, I18nErrorKind as _, I18nPathKind as _, I18nAnyhowKind as _};
        $(
            args.insert(
                stringify!($key),
                (&&&$crate::I18nWrapper(&$value)).to_i18n_arg(),
            );
        )+

        $crate::LANGUAGE_LOADER.get_args($message_id, args)

    }};
}

pub trait LocalizedResultExt<T> {
    fn localize(self) -> anyhow::Result<T>;
}

impl<T, E: LocalizeError> LocalizedResultExt<T> for Result<T, E> {
    fn localize(self) -> anyhow::Result<T> {
        self.map_err(|err| anyhow::anyhow!(err.to_i18n()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_language_loader_initialization_safety() {
        let loader = &*LANGUAGE_LOADER;
        assert_eq!(loader.get("navigation-page-home"), "Home");

        let missing = loader.get("nonexistent.key");
        assert!(missing.contains("nonexistent.key"));
    }

    #[test]
    fn test_apply_language_all_variants() {
        // Use isolated loader instances so changing language does not race with or
        // mutate the global LANGUAGE_LOADER used by other tests.
        for (lang, expected_home, expected_title) in [
            (Language::English, Some("Home"), Some("Craft Port")),
            (
                Language::SimplifiedChinese,
                Some("首页"),
                Some("Craft Port"),
            ),
            (
                Language::UpsideDownEnglish,
                Some("ǝɯoH"),
                Some("ʇɹoԀ ʇɟɐɹƆ"),
            ),
            (Language::MartianChinese, Some("渞頁"), Some("Craft Port")),
            (Language::System, None, None),
        ] {
            let requested: Vec<LanguageIdentifier> = match lang.tag() {
                Some(tag) => tag.parse().into_iter().collect(),
                None => DesktopLanguageRequester::requested_languages(),
            };
            let loader = fluent_language_loader!();
            loader
                .load_fallback_language(&Localizations)
                .expect("fallback en-US language should load");
            select_language(&loader, &requested);

            let home_text = loader.get("navigation-page-home");
            match expected_home {
                Some(want) => assert_eq!(home_text, want),
                None => assert!(
                    home_text == "Home"
                        || home_text == "首页"
                        || home_text == "ǝɯoH"
                        || home_text == "渞頁",
                    "unexpected system fallback text: {home_text}"
                ),
            }

            let title_text = loader.get("app-title");
            match expected_title {
                Some(want) => assert_eq!(title_text, want),
                None => assert!(
                    title_text == "Craft Port" || title_text == "ʇɹoԀ ʇɟɐɹƆ",
                    "unexpected system fallback app title: {title_text}"
                ),
            }
        }
    }

    #[test]
    fn test_standard_english_locales_do_not_match_upside_down_english() {
        for tag in ["en", "en-GB", "en-AU", "en-Latn-GB"] {
            let requested: Vec<LanguageIdentifier> = vec![tag.parse().expect("valid lang tag")];
            let loader = fluent_language_loader!();
            loader
                .load_fallback_language(&Localizations)
                .expect("fallback en-US language should load");
            select_language(&loader, &requested);

            assert_eq!(
                loader.get("navigation-page-home"),
                "Home",
                "locale '{tag}' should fall back to standard English, not en-Qabs"
            );
            assert_eq!(
                loader.get("app-title"),
                "Craft Port",
                "locale '{tag}' should fall back to standard English, not en-Qabs"
            );
        }

        for tag in ["en-Qabs", "en-Qabs-US"] {
            let requested: Vec<LanguageIdentifier> = vec![tag.parse().expect("valid lang tag")];
            let loader = fluent_language_loader!();
            loader
                .load_fallback_language(&Localizations)
                .expect("fallback en-US language should load");
            select_language(&loader, &requested);

            assert_eq!(
                loader.get("navigation-page-home"),
                "ǝɯoH",
                "locale '{tag}' should select upside-down English"
            );
            assert_eq!(
                loader.get("app-title"),
                "ʇɹoԀ ʇɟɐɹƆ",
                "locale '{tag}' should select upside-down English"
            );
        }
    }

    #[test]
    fn test_standard_chinese_locales_do_not_match_martian_chinese() {
        for tag in [
            "zh",
            "zh-CN",
            "zh-SG",
            "zh-TW",
            "zh-HK",
            "zh-Hans",
            "zh-Hant",
            "zh-Hans-CN",
            "zh-Qabs",
        ] {
            let requested: Vec<LanguageIdentifier> = vec![tag.parse().expect("valid lang tag")];
            let loader = fluent_language_loader!();
            loader
                .load_fallback_language(&Localizations)
                .expect("fallback en-US language should load");
            select_language(&loader, &requested);

            assert_eq!(
                loader.get("navigation-page-home"),
                "首页",
                "locale '{tag}' should fall back to Simplified Chinese, not zh-Qabm"
            );
            assert_eq!(
                loader.get("app-title"),
                "Craft Port",
                "locale '{tag}' should keep standard app title"
            );
        }

        for tag in ["zh-Qabm", "zh-Qabm-CN"] {
            let requested: Vec<LanguageIdentifier> = vec![tag.parse().expect("valid lang tag")];
            let loader = fluent_language_loader!();
            loader
                .load_fallback_language(&Localizations)
                .expect("fallback en-US language should load");
            select_language(&loader, &requested);

            assert_eq!(
                loader.get("navigation-page-home"),
                "渞頁",
                "locale '{tag}' should select Martian Chinese"
            );
            assert_eq!(
                loader.get("app-title"),
                "Craft Port",
                "locale '{tag}' should keep app title"
            );
        }
    }

    #[test]
    fn test_t_macro_basic_expansion() {
        assert_eq!(t!("navigation-page-home", "Home"), "Home");
    }

    #[test]
    fn test_t_macro_with_arguments() {
        let single_arg = t!("tasks-update-mod", "Update {name}", name = "Sodium");
        assert!(single_arg.starts_with("Update "));
        assert!(single_arg.contains("Sodium"));

        let multi_arg = t!(
            "instance-mods-toast-deleted-partial",
            "Deleted {succeeded} mods, {failed} failed",
            succeeded = 3,
            failed = 1
        );
        assert!(multi_arg.contains("3"));
        assert!(multi_arg.contains("1"));
        assert!(multi_arg.contains("mods"));
        assert!(multi_arg.contains("failed"));
    }

    #[test]
    fn test_localize_error_ref_blanket_impl() {
        struct MockError;
        impl LocalizeError for MockError {
            fn to_i18n(&self) -> String {
                "Mocked in-memory error".to_string()
            }
        }

        let err = MockError;
        let ref_err = &err;
        assert_eq!(ref_err.to_i18n(), "Mocked in-memory error");
        let ref_ref_err = &&err;
        assert_eq!(ref_ref_err.to_i18n(), "Mocked in-memory error");
    }

    #[test]
    #[allow(clippy::needless_borrow)]
    fn test_i18n_wrapper_path_dispatch() {
        #[allow(unused_imports)]
        use super::{I18nDisplayKind as _, I18nErrorKind as _, I18nPathKind as _};
        use std::path::{Path, PathBuf};

        let path = Path::new("/custom/mock/path.log");
        let arg1 = (&&&I18nWrapper(&path)).to_i18n_arg();
        assert_eq!(arg1, "/custom/mock/path.log");

        let path_buf = PathBuf::from("/custom/mock/path.log");
        let arg2 = (&&&I18nWrapper(&path_buf)).to_i18n_arg();
        assert_eq!(arg2, "/custom/mock/path.log");

        let arg3 = (&&&I18nWrapper(&&path_buf)).to_i18n_arg();
        assert_eq!(arg3, "/custom/mock/path.log");
    }

    #[test]
    #[allow(clippy::needless_borrow)]
    fn test_i18n_wrapper_error_kind_dispatch() {
        #[allow(unused_imports)]
        use super::{I18nDisplayKind as _, I18nErrorKind as _, I18nPathKind as _};

        struct MockError;
        impl LocalizeError for MockError {
            fn to_i18n(&self) -> String {
                "Mocked error message".to_string()
            }
        }

        let err = MockError;
        let arg1 = (&&&I18nWrapper(&err)).to_i18n_arg();
        assert_eq!(arg1, "Mocked error message");

        let ref_err = &err;
        let arg2 = (&&&I18nWrapper(&ref_err)).to_i18n_arg();
        assert_eq!(arg2, "Mocked error message");
    }

    #[test]
    #[allow(clippy::needless_borrow)]
    fn test_i18n_wrapper_display_fallback_dispatch() {
        #[allow(unused_imports)]
        use super::{I18nDisplayKind as _, I18nErrorKind as _, I18nPathKind as _};

        let val = 42;
        let arg1 = (&&&I18nWrapper(&val)).to_i18n_arg();
        assert_eq!(arg1, "42");

        let text = "sample_string";
        let arg2 = (&&&I18nWrapper(&text)).to_i18n_arg();
        assert_eq!(arg2, "sample_string");
    }

    #[test]
    fn test_localized_result_ext_localize() {
        #[derive(Debug)]
        struct MockLocalizedError(&'static str);

        impl LocalizeError for MockLocalizedError {
            fn to_i18n(&self) -> String {
                format!("localized: {}", self.0)
            }
        }

        let ok_res: Result<u32, MockLocalizedError> = Ok(42);
        assert_eq!(ok_res.localize().expect("Ok should pass through"), 42);

        let err_res: Result<u32, MockLocalizedError> = Err(MockLocalizedError("boom"));
        let err = err_res
            .localize()
            .expect_err("Err should convert to anyhow::Error");
        assert_eq!(err.to_string(), "localized: boom");
    }

    #[test]
    #[allow(clippy::needless_borrow)]
    fn test_i18n_wrapper_anyhow_kind_dispatch() {
        #[allow(unused_imports)]
        use super::{
            I18nAnyhowKind as _, I18nDisplayKind as _, I18nErrorKind as _, I18nPathKind as _,
        };

        let err = anyhow::anyhow!("root cause").context("outer context");

        let arg1 = (&&&I18nWrapper(&err)).to_i18n_arg();
        assert_eq!(arg1, "outer context: root cause");

        let ref_err = &err;
        let arg2 = (&&&I18nWrapper(&ref_err)).to_i18n_arg();
        assert_eq!(arg2, "outer context: root cause");

        // Verify the `t!` macro itself dispatches `anyhow::Error` (both owned and borrowed)
        // through `I18nAnyhowKind` and preserves the full error chain.
        let by_ref = t!(
            "download-browser-error-search-projects",
            "Failed to search projects: {err}",
            err = &err
        );
        assert!(
            by_ref.contains("outer context: root cause"),
            "expected full error chain in formatted message, got: {by_ref}"
        );

        let by_value = t!(
            "download-browser-error-search-projects",
            "Failed to search projects: {err}",
            err = err
        );
        assert!(
            by_value.contains("outer context: root cause"),
            "expected full error chain in formatted message, got: {by_value}"
        );
    }
}

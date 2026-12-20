use std::{cell::LazyCell, sync::OnceLock};

use fluent_bundle::{FluentArgs, FluentResource, FluentValue, concurrent::FluentBundle};
use icu_decimal::{DecimalFormatter, input::Decimal};
use icu_locale_core::Locale;
use serde::{Deserialize, Serialize};

macro_rules! message {
    ($language:expr, $key:literal) => {
        $crate::i18n::translate($language, $key, None)
    };
    ($language:expr, $key:literal, $($name:ident = $value:expr),+ $(,)?) => {{
        let mut args = fluent_bundle::FluentArgs::new();
        $(args.set(stringify!($name), $value);)+
        $crate::i18n::translate($language, $key, Some(&args))
    }};
}
pub(crate) use message;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) enum Language {
    #[serde(rename = "en")]
    English,
    #[serde(rename = "pt-BR")]
    Portuguese,
    #[serde(rename = "fr")]
    French,
    #[serde(rename = "it")]
    Italian,
    #[serde(rename = "es")]
    Spanish,
    #[serde(rename = "ru")]
    Russian,
    #[serde(rename = "de")]
    German,
    #[serde(rename = "ja")]
    Japanese,
    #[serde(rename = "zh-CN")]
    Chinese,
    #[serde(rename = "id")]
    Indonesian,
}

impl Language {
    pub(crate) const ALL: [Self; 10] = [
        Self::English,
        Self::Portuguese,
        Self::French,
        Self::Italian,
        Self::Spanish,
        Self::Russian,
        Self::German,
        Self::Japanese,
        Self::Chinese,
        Self::Indonesian,
    ];

    pub(crate) fn resolve(preference: Option<Self>) -> Self {
        static SYSTEM: OnceLock<Language> = OnceLock::new();
        preference.unwrap_or_else(|| {
            *SYSTEM.get_or_init(|| {
                let locale = sys_locale::get_locale().unwrap_or_default();
                Self::from_system_locale(&locale)
            })
        })
    }

    fn from_system_locale(locale: &str) -> Self {
        match locale.trim().split(['-', '_', '.', '@']).next() {
            Some(code) if code.eq_ignore_ascii_case("pt") => Self::Portuguese,
            Some(code) if code.eq_ignore_ascii_case("fr") => Self::French,
            Some(code) if code.eq_ignore_ascii_case("it") => Self::Italian,
            Some(code) if code.eq_ignore_ascii_case("es") => Self::Spanish,
            Some(code) if code.eq_ignore_ascii_case("ru") => Self::Russian,
            Some(code) if code.eq_ignore_ascii_case("de") => Self::German,
            Some(code) if code.eq_ignore_ascii_case("ja") => Self::Japanese,
            Some(code) if code.eq_ignore_ascii_case("zh") => Self::Chinese,
            Some(code) if code.eq_ignore_ascii_case("id") => Self::Indonesian,
            _ => Self::English,
        }
    }

    pub(crate) fn code(self) -> &'static str {
        [
            "en", "pt-BR", "fr", "it", "es", "ru", "de", "ja", "zh-CN", "id",
        ][self as usize]
    }
}

/// Ignore an unsupported language preference without discarding the workspace.
pub(crate) fn deserialize_language_preference<'de, D>(
    deserializer: D,
) -> Result<Option<Language>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let code = Option::<String>::deserialize(deserializer)?;
    Ok(code.and_then(|code| {
        Language::ALL
            .into_iter()
            .find(|language| language.code() == code)
    }))
}

const CATALOGS: [&str; Language::ALL.len()] = [
    include_str!("i18n/en.ftl"),
    include_str!("i18n/pt-BR.ftl"),
    include_str!("i18n/fr.ftl"),
    include_str!("i18n/it.ftl"),
    include_str!("i18n/es.ftl"),
    include_str!("i18n/ru.ftl"),
    include_str!("i18n/de.ftl"),
    include_str!("i18n/ja.ftl"),
    include_str!("i18n/zh-CN.ftl"),
    include_str!("i18n/id.ftl"),
];

thread_local! {
    static DECIMALS: LazyCell<[DecimalFormatter; Language::ALL.len()]> = LazyCell::new(|| {
        Language::ALL.map(|language| {
            let locale = language.code().parse::<Locale>().expect("valid locale");
            DecimalFormatter::try_new(locale.into(), Default::default())
                .expect("compiled decimal symbols for the supported locale")
        })
    });
}

fn format_number<const INDEX: usize, M>(value: &FluentValue<'_>, _: &M) -> Option<String> {
    let FluentValue::Number(number) = value else {
        return None;
    };
    let decimal = number.as_string().parse::<Decimal>().ok()?;
    Some(DECIMALS.with(|formatters| formatters[INDEX].format_to_string(&decimal)))
}

struct Catalog {
    messages: FluentBundle<FluentResource>,
}

impl Catalog {
    fn new(language: Language) -> Self {
        let resource = FluentResource::try_new(CATALOGS[language as usize].to_owned())
            .expect("valid embedded Fluent patterns");
        let mut messages = FluentBundle::new_concurrent(vec![language.code().parse().unwrap()]);
        messages
            .add_resource(resource)
            .expect("unique locale messages");
        messages.set_formatter(Some(match language {
            Language::English => format_number::<{ Language::English as usize }, _>,
            Language::Portuguese => format_number::<{ Language::Portuguese as usize }, _>,
            Language::French => format_number::<{ Language::French as usize }, _>,
            Language::Italian => format_number::<{ Language::Italian as usize }, _>,
            Language::Spanish => format_number::<{ Language::Spanish as usize }, _>,
            Language::Russian => format_number::<{ Language::Russian as usize }, _>,
            Language::German => format_number::<{ Language::German as usize }, _>,
            Language::Japanese => format_number::<{ Language::Japanese as usize }, _>,
            Language::Chinese => format_number::<{ Language::Chinese as usize }, _>,
            Language::Indonesian => format_number::<{ Language::Indonesian as usize }, _>,
        }));
        Self { messages }
    }

    fn format(&self, key: &str, args: Option<&FluentArgs<'_>>) -> Option<String> {
        let pattern = self.messages.get_message(key)?.value()?;
        let mut errors = Vec::new();
        let rendered = self.messages.format_pattern(pattern, args, &mut errors);
        errors.is_empty().then(|| rendered.into_owned())
    }
}

pub(crate) fn translate(language: Language, key: &str, args: Option<&FluentArgs<'_>>) -> String {
    static BUNDLES: OnceLock<[Catalog; Language::ALL.len()]> = OnceLock::new();
    let bundles = BUNDLES.get_or_init(|| Language::ALL.map(Catalog::new));
    translate_with_fallback(
        &bundles[language as usize],
        &bundles[Language::English as usize],
        language,
        key,
        args,
    )
}

fn translate_with_fallback(
    catalog: &Catalog,
    fallback: &Catalog,
    language: Language,
    key: &str,
    args: Option<&FluentArgs<'_>>,
) -> String {
    catalog.format(key, args).unwrap_or_else(|| {
        if cfg!(debug_assertions) {
            use std::io::Write as _;
            let _ = writeln!(
                std::io::stderr().lock(),
                "Localization failed for {}: {key}",
                language.code()
            );
        }
        fallback.format(key, args).unwrap_or_else(|| key.to_owned())
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UiError {
    Message {
        key: &'static str,
        arguments: Vec<(&'static str, String)>,
    },
    Context {
        key: &'static str,
        detail: Box<UiError>,
        arguments: Vec<(&'static str, String)>,
    },
    Provider(crate::provider::Unavailable),
    External(String),
}

impl UiError {
    pub(crate) fn context(key: &'static str, detail: impl Into<Self>) -> Self {
        Self::context_with_args(key, detail, [])
    }

    pub(crate) fn context_with_args(
        key: &'static str,
        detail: impl Into<Self>,
        arguments: impl Into<Vec<(&'static str, String)>>,
    ) -> Self {
        Self::Context {
            key,
            detail: Box::new(detail.into()),
            arguments: arguments.into(),
        }
    }

    pub(crate) fn message(key: &'static str) -> Self {
        Self::Message {
            key,
            arguments: Vec::new(),
        }
    }

    pub(crate) fn with_arg(key: &'static str, name: &'static str, value: String) -> Self {
        Self::with_args(key, [(name, value)])
    }

    pub(crate) fn with_args(
        key: &'static str,
        arguments: impl Into<Vec<(&'static str, String)>>,
    ) -> Self {
        Self::Message {
            key,
            arguments: arguments.into(),
        }
    }

    pub(crate) fn localized(&self, language: Language) -> String {
        match self {
            Self::Message { key, arguments } => {
                let mut args = FluentArgs::new();
                for (name, value) in arguments {
                    args.set(*name, value.as_str());
                }
                translate(language, key, Some(&args))
            }
            Self::Provider(error) => error.localized(language),
            Self::Context {
                key,
                detail,
                arguments,
            } => {
                let mut args = FluentArgs::new();
                for (name, value) in arguments {
                    args.set(*name, value.as_str());
                }
                args.set("detail", detail.localized(language));
                translate(language, key, Some(&args))
            }
            Self::External(detail) => detail.clone(),
        }
    }
}

impl std::fmt::Display for UiError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.localized(Language::Portuguese))
    }
}

impl std::error::Error for UiError {}

impl From<std::io::Error> for UiError {
    fn from(error: std::io::Error) -> Self {
        if let Some(reason) = crate::provider::unavailable_in(&error) {
            return Self::Provider(reason.clone());
        }
        error
            .get_ref()
            .and_then(|source| source.downcast_ref::<Self>())
            .cloned()
            .unwrap_or_else(|| Self::External(error.to_string()))
    }
}

pub(crate) fn io_message(kind: std::io::ErrorKind, key: &'static str) -> std::io::Error {
    std::io::Error::new(kind, UiError::message(key))
}

pub(crate) fn fold_search(text: &str) -> String {
    use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.nfd()
        .filter(|character| !is_combining_mark(*character))
        .flat_map(char::to_lowercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};

    use super::*;

    #[test]
    fn missing_translation_preserves_named_arguments_in_the_fallback() {
        let french = Catalog {
            messages: FluentBundle::new_concurrent(vec!["fr".parse().unwrap()]),
        };
        let english = Catalog::new(Language::English);
        let mut args = FluentArgs::new();
        args.set("account", "Renée & Co");
        let key = "confirmAccountDeletion";
        let result = translate_with_fallback(&french, &english, Language::French, key, Some(&args));
        assert!(result.contains("Renée & Co"));
        assert_eq!(Some(result), english.format(key, Some(&args)));
    }

    fn inline_parameters(expression: &InlineExpression<&str>, names: &mut BTreeSet<String>) {
        match expression {
            InlineExpression::VariableReference { id } => {
                names.insert(id.name.to_owned());
            }
            InlineExpression::Placeable { expression } => expression_parameters(expression, names),
            InlineExpression::FunctionReference { arguments, .. }
            | InlineExpression::TermReference {
                arguments: Some(arguments),
                ..
            } => {
                for argument in &arguments.positional {
                    inline_parameters(argument, names);
                }
                for argument in &arguments.named {
                    inline_parameters(&argument.value, names);
                }
            }
            _ => {}
        }
    }

    fn expression_parameters(expression: &Expression<&str>, names: &mut BTreeSet<String>) {
        match expression {
            Expression::Inline(inline) => inline_parameters(inline, names),
            Expression::Select { selector, variants } => {
                inline_parameters(selector, names);
                assert_eq!(variants.iter().filter(|variant| variant.default).count(), 1);
                for variant in variants {
                    pattern_parameters(&variant.value, names);
                }
            }
        }
    }

    fn pattern_parameters(pattern: &Pattern<&str>, names: &mut BTreeSet<String>) {
        for element in &pattern.elements {
            if let PatternElement::Placeable { expression } = element {
                expression_parameters(expression, names);
            }
        }
    }

    fn messages(source: &str) -> BTreeMap<String, BTreeSet<String>> {
        let resource = FluentResource::try_new(source.to_owned()).unwrap();
        resource
            .entries()
            .filter_map(|entry| {
                let Entry::Message(message) = entry else {
                    return None;
                };
                let key = message.id.name;
                assert!(
                    key.starts_with(|character: char| character.is_ascii_lowercase())
                        && key.bytes().all(|byte| byte.is_ascii_alphanumeric()),
                    "expected a lower-camel-case key: {key}",
                );
                assert!(message.attributes.is_empty(), "expected a flat key: {key}");
                let mut names = BTreeSet::new();
                pattern_parameters(
                    message.value.as_ref().expect("message has a value"),
                    &mut names,
                );
                Some((key.to_owned(), names))
            })
            .collect()
    }

    #[test]
    fn locale_resolution_handles_regional_and_posix_forms() {
        for (locale, expected) in [
            ("pt_BR.UTF-8", Language::Portuguese),
            ("fr-CA", Language::French),
            (" IT_it ", Language::Italian),
            ("es@traditional", Language::Spanish),
            ("es.UTF-8", Language::Spanish),
            ("de-DE", Language::German),
            ("ru_RU.UTF-8", Language::Russian),
            ("ja-JP", Language::Japanese),
            ("zh_Hans_CN", Language::Chinese),
            ("id_ID", Language::Indonesian),
            ("nl-NL", Language::English),
            ("C.UTF-8", Language::English),
            ("", Language::English),
        ] {
            assert_eq!(Language::from_system_locale(locale), expected, "{locale}");
        }
        for language in Language::ALL {
            assert_eq!(Language::resolve(Some(language)), language);
            assert_eq!(
                serde_json::from_value::<Language>(serde_json::json!(language.code())).unwrap(),
                language,
            );
        }
    }

    #[test]
    fn numeric_arguments_use_local_grouping_and_keep_plural_selection() {
        for (count, noun) in [(1, "токен"), (2, "токена"), (5, "токенов"), (21, "токен")]
        {
            assert!(message!(Language::Russian, "tokenCount", count = count).ends_with(noun));
        }
        for (language, number, spaced_percent, singular, plural) in [
            (Language::English, "12,345", false, "token", "tokens"),
            (Language::Portuguese, "12.345", false, "token", "tokens"),
            (Language::French, "12\u{202f}345", true, "jeton", "jetons"),
            (Language::Italian, "12.345", false, "token", "token"),
            (Language::Spanish, "12.345", true, "token", "tokens"),
        ] {
            let text = message!(language, "tokenCount", count = 12_345);
            assert!(text.contains(number), "{}: {text}", language.code());
            let percent = message!(language, "quotaPercent", value = 75);
            assert!(percent.ends_with('%'));
            assert_eq!(
                percent.ends_with("\u{a0}%"),
                spaced_percent,
                "{}: {percent}",
                language.code(),
            );
            assert!(message!(language, "tokenCount", count = 1).ends_with(singular));
            assert!(message!(language, "tokenCount", count = 2).ends_with(plural));
        }
    }

    #[test]
    fn io_errors_keep_their_kind_and_render_in_the_active_language() {
        let cancelled = io_message(std::io::ErrorKind::Interrupted, "cloneCancelled");
        assert_eq!(cancelled.kind(), std::io::ErrorKind::Interrupted);
        let cancelled = UiError::from(cancelled);
        assert_eq!(cancelled.localized(Language::English), "Clone cancelled.");
        assert_eq!(cancelled.localized(Language::French), "Clonage annulé.");
        let wrapped = UiError::context("workspaceSaveFailed", cancelled);
        assert!(
            wrapped
                .localized(Language::French)
                .contains("Clonage annulé.")
        );

        let external = UiError::from(std::io::Error::other("fatal: repository not found"));
        assert_eq!(
            external.localized(Language::Italian),
            "fatal: repository not found"
        );
    }

    #[test]
    fn catalogs_cover_the_same_keys_and_format_named_plurals() {
        let baseline = messages(CATALOGS[0]);
        for language in Language::ALL {
            assert_eq!(
                baseline,
                messages(CATALOGS[language as usize]),
                "{}",
                language.code()
            );
            let catalog = Catalog::new(language);
            for (key, names) in &baseline {
                for count in [0, 1, 2] {
                    let mut args = FluentArgs::new();
                    for name in names {
                        if name == "count" {
                            args.set(name.as_str(), count);
                        } else {
                            args.set(name.as_str(), "Renée & Co");
                        }
                    }
                    assert!(
                        catalog.format(key, Some(&args)).is_some(),
                        "{} could not render {key}",
                        language.code(),
                    );
                }
            }

            let mut account = FluentArgs::new();
            account.set("account", "Renée & Co");
            assert!(
                catalog
                    .format("confirmAccountDeletion", Some(&account))
                    .is_some_and(|text| text.contains("Renée & Co"))
            );
        }
    }
}

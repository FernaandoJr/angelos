use std::sync::OnceLock;

use fluent_bundle::{FluentArgs, FluentResource, concurrent::FluentBundle};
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
}

impl Language {
    pub(crate) const ALL: [Self; 5] = [
        Self::English,
        Self::Portuguese,
        Self::French,
        Self::Italian,
        Self::Spanish,
    ];

    pub(crate) fn resolve(preference: Option<Self>) -> Self {
        static SYSTEM: OnceLock<Language> = OnceLock::new();
        preference.unwrap_or_else(|| {
            *SYSTEM.get_or_init(|| {
                let locale = sys_locale::get_locale().unwrap_or_default();
                match locale
                    .split(['-', '_'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .as_str()
                {
                    "pt" => Self::Portuguese,
                    "fr" => Self::French,
                    "it" => Self::Italian,
                    "es" => Self::Spanish,
                    _ => Self::English,
                }
            })
        })
    }

    pub(crate) fn code(self) -> &'static str {
        ["en", "pt-BR", "fr", "it", "es"][self as usize]
    }
}

const CATALOGS: [&str; 5] = [
    include_str!("i18n/en.ftl"),
    include_str!("i18n/pt-BR.ftl"),
    include_str!("i18n/fr.ftl"),
    include_str!("i18n/it.ftl"),
    include_str!("i18n/es.ftl"),
];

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
    static BUNDLES: OnceLock<[Catalog; 5]> = OnceLock::new();
    let bundles = BUNDLES.get_or_init(|| Language::ALL.map(Catalog::new));
    bundles[language as usize]
        .format(key, args)
        .unwrap_or_else(|| {
            #[cfg(debug_assertions)]
            eprintln!("Localization failed for {}: {key}", language.code());
            bundles[Language::English as usize]
                .format(key, args)
                .unwrap_or_else(|| key.to_owned())
        })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum UiError {
    Message {
        key: &'static str,
        argument: Option<(&'static str, String)>,
    },
    Provider(crate::provider::Unavailable),
    External(String),
}

impl UiError {
    pub(crate) fn with_arg(key: &'static str, name: &'static str, value: String) -> Self {
        Self::Message {
            key,
            argument: Some((name, value)),
        }
    }

    pub(crate) fn localized(&self, language: Language) -> String {
        match self {
            Self::Message {
                key,
                argument: Some((name, value)),
            } => {
                let mut args = FluentArgs::new();
                args.set(*name, value.as_str());
                translate(language, key, Some(&args))
            }
            Self::Message {
                key,
                argument: None,
            } => translate(language, key, None),
            Self::Provider(error) => error.localized(language),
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
    std::io::Error::new(
        kind,
        UiError::Message {
            key,
            argument: None,
        },
    )
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use fluent_syntax::ast::{Entry, Expression, InlineExpression, Pattern, PatternElement};

    use super::*;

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
                let mut names = BTreeSet::new();
                pattern_parameters(
                    message.value.as_ref().expect("message has a value"),
                    &mut names,
                );
                Some((message.id.name.to_owned(), names))
            })
            .collect()
    }

    #[test]
    fn io_errors_keep_their_kind_and_render_in_the_active_language() {
        let cancelled = io_message(std::io::ErrorKind::Interrupted, "cloneCancelled");
        assert_eq!(cancelled.kind(), std::io::ErrorKind::Interrupted);
        let cancelled = UiError::from(cancelled);
        assert_eq!(cancelled.localized(Language::English), "Clone cancelled.");
        assert_eq!(cancelled.localized(Language::French), "Clonage annulé.");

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

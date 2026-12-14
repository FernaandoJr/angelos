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

#[test]
fn catalogs_cover_the_same_keys_and_format_named_plurals() {
    let keys = |source: &str| {
        let resource = FluentResource::try_new(source.to_owned()).unwrap();
        resource
            .entries()
            .filter_map(|entry| {
                if let fluent_syntax::ast::Entry::Message(message) = entry {
                    Some(message.id.name.to_owned())
                } else {
                    None
                }
            })
            .collect::<std::collections::BTreeSet<_>>()
    };
    for language in Language::ALL {
        assert_eq!(keys(CATALOGS[0]), keys(CATALOGS[language as usize]));
        let catalog = Catalog::new(language);
        let mut account = FluentArgs::new();
        account.set("account", "Renée & Co");
        assert!(
            catalog
                .format("confirmAccountDeletion", Some(&account))
                .is_some_and(|text| text.contains("Renée & Co"))
        );
        for count in [0, 1, 2] {
            let mut args = FluentArgs::new();
            args.set("count", count);
            assert!(catalog.format("agentCount", Some(&args)).is_some());
        }
    }
}

//! The local inbox shared by the desktop and profile-scoped MCP processes.

use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::{
    accounts::AccountId,
    custom_themes::{ColorToken, ThemeFile, contrast},
    i18n::{Language, translate},
    theme::{Appearance, ResolvedTheme},
};

const MAX_BRIEF: usize = 4000;
const MAX_RECORD: usize = 96 * 1024;
const REQUEST_LIFETIME: u64 = 3600;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct ThemeRequest {
    pub id: Uuid,
    pub agent: AccountId,
    pub brief: String,
    pub base: Option<Appearance>,
    pub include_terminal: bool,
    pub seed: Option<ThemeFile>,
    pub created_at: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Proposal {
    pub id: Uuid,
    pub request: Option<Uuid>,
    pub theme: ThemeFile,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Inbox {
    pub pending: Vec<ThemeRequest>,
    pub proposals: Vec<Proposal>,
}

#[derive(Serialize)]
struct ContrastWarning {
    foreground: String,
    background: String,
    actual: f64,
    minimum: f64,
}

fn warnings(theme: &ThemeFile) -> Vec<ContrastWarning> {
    let ResolvedTheme {
        colors, terminal, ..
    } = theme.resolve();
    let mut warnings = Vec::new();
    let mut check = |fg: &str, bg: &str, ink, surface, minimum| {
        let actual = contrast(ink, surface);
        if actual < minimum {
            warnings.push(ContrastWarning {
                foreground: fg.into(),
                background: bg.into(),
                actual,
                minimum,
            });
        }
    };
    for (key, surface) in [
        ("canvas", colors.canvas),
        ("chrome", colors.chrome),
        ("surface", colors.surface),
        ("message", colors.message),
        ("input", colors.input),
        ("selected", colors.selected),
    ] {
        check("text", key, colors.text, surface, 4.5);
        check("muted", key, colors.muted, surface, 4.5);
        check("focus", key, colors.focus, surface, 3.0);
    }
    check(
        "primary_text",
        "primary",
        colors.primary_text,
        colors.primary,
        4.5,
    );
    check("link", "canvas", colors.link, colors.canvas, 4.5);
    check(
        "terminal.foreground",
        "terminal.background",
        terminal.foreground,
        terminal.background,
        4.5,
    );
    if let Some(selection) = terminal.selection {
        check(
            "terminal.foreground",
            "terminal.selection",
            terminal.selection_foreground.unwrap_or(terminal.foreground),
            selection,
            4.5,
        );
    }
    for (index, ink) in terminal.ansi.into_iter().enumerate() {
        check(
            &format!("terminal.ansi[{index}]"),
            "terminal.background",
            ink,
            terminal.background,
            4.5,
        );
    }
    warnings
}

pub(crate) struct Store(PathBuf);

impl Store {
    pub fn open() -> io::Result<Self> {
        Ok(Self(crate::platform::data_dir()?.join("theme-inbox")))
    }

    fn request_path(&self, id: Uuid) -> PathBuf {
        self.0.join(format!("request-{id}.json"))
    }

    fn proposal_path(&self, id: Uuid) -> PathBuf {
        self.0.join(format!("proposal-{id}.json"))
    }

    pub fn create_request(
        &self,
        agent: AccountId,
        brief: String,
        base: Option<Appearance>,
        include_terminal: bool,
        seed: Option<ThemeFile>,
    ) -> io::Result<ThemeRequest> {
        if !valid_brief(&brief) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the theme brief must contain 1–4000 characters",
            ));
        }
        let request = ThemeRequest {
            id: Uuid::new_v4(),
            agent,
            brief,
            base,
            include_terminal,
            seed,
            created_at: crate::usage::now(),
        };
        self.insert(&self.request_path(request.id), &request)?;
        Ok(request)
    }

    fn insert(&self, path: &Path, value: &impl Serialize) -> io::Result<()> {
        crate::platform::create_data_dir(&self.0)?;
        let bytes = serde_json::to_vec(value)?;
        if bytes.len() > MAX_RECORD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "theme record exceeds its size limit",
            ));
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.0)?;
        file.write_all(&bytes)?;
        file.as_file().sync_all()?;
        file.persist_noclobber(path)?;
        Ok(())
    }

    fn load<T: serde::de::DeserializeOwned>(path: &Path) -> io::Result<T> {
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(MAX_RECORD as u64 + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() > MAX_RECORD {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "theme record exceeds its size limit",
            ));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    fn request(&self, id: Uuid, agent: &str) -> io::Result<ThemeRequest> {
        let request: ThemeRequest = Self::load(&self.request_path(id))?;
        if request.agent != agent || request.id != id || !request.is_current() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "theme request is expired or belongs to another profile",
            ));
        }
        Ok(request)
    }

    fn propose(&self, agent: &str, id: Option<Uuid>, theme: ThemeFile) -> io::Result<Proposal> {
        let theme = theme.validate()?;
        let proposal = if let Some(id) = id {
            let request = self.request(id, agent)?;
            Proposal {
                id,
                request: Some(id),
                theme: request.apply(theme)?,
            }
        } else {
            Proposal {
                id: Uuid::new_v4(),
                request: None,
                theme,
            }
        };
        let path = self.proposal_path(proposal.id);
        if let Err(error) = self.insert(&path, &proposal) {
            if error.kind() == io::ErrorKind::AlreadyExists {
                // A retried tool call returns the first proposal for the request.
                return Self::load(&path);
            }
            return Err(error);
        }
        if let Some(id) = id
            && self.request(id, agent).is_err()
        {
            let _ = fs::remove_file(path);
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "theme request was cancelled or expired",
            ));
        }
        Ok(proposal)
    }

    pub fn proposal(&self, id: Uuid) -> io::Result<Proposal> {
        Self::load(&self.proposal_path(id))
    }

    pub fn inbox(&self) -> io::Result<Inbox> {
        let entries = match fs::read_dir(&self.0) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Inbox::default()),
            Err(error) => return Err(error),
        };
        let mut inbox = Inbox::default();
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let Some(name) = name.to_str().and_then(|name| name.strip_suffix(".json")) else {
                continue;
            };
            if let Some(id) = name
                .strip_prefix("proposal-")
                .and_then(|id| Uuid::parse_str(id).ok())
            {
                if let Ok(proposal) = Self::load::<Proposal>(&entry.path())
                    && proposal.id == id
                    && proposal
                        .request
                        .is_none_or(|request| self.request_path(request).is_file())
                {
                    inbox.proposals.push(proposal);
                }
            } else if let Some(id) = name
                .strip_prefix("request-")
                .and_then(|id| Uuid::parse_str(id).ok())
                && !self.proposal_path(id).is_file()
                && let Ok(request) = Self::load::<ThemeRequest>(&entry.path())
                && request.is_current()
            {
                inbox.pending.push(request);
            }
        }
        inbox
            .pending
            .sort_by_key(|request| (request.created_at, request.id));
        inbox.proposals.sort_by_key(|proposal| proposal.id);
        Ok(inbox)
    }

    pub fn dismiss(&self, id: Uuid) -> io::Result<()> {
        for path in [self.request_path(id), self.proposal_path(id)] {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

impl ThemeRequest {
    fn is_current(&self) -> bool {
        crate::usage::now().saturating_sub(self.created_at) < REQUEST_LIFETIME
    }

    fn apply(&self, mut proposed: ThemeFile) -> io::Result<ThemeFile> {
        if self.base.is_some_and(|base| base != proposed.base) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "use the base specified in the theme request",
            ));
        }
        if let Some(seed) = &self.seed {
            let mut colors = seed.colors.clone();
            colors.append(&mut proposed.colors);
            proposed.colors = colors;
            proposed.name = seed.name.clone();
            proposed.terminal = if self.include_terminal {
                match (proposed.terminal, &seed.terminal) {
                    (Some(mut patch), Some(original)) => {
                        patch.background = patch.background.or(original.background);
                        patch.foreground = patch.foreground.or(original.foreground);
                        patch.cursor = patch.cursor.or(original.cursor);
                        patch.selection = patch.selection.or(original.selection);
                        patch.ansi = patch.ansi.or(original.ansi);
                        Some(patch)
                    }
                    (patch, original) => patch.or_else(|| original.clone()),
                }
            } else {
                seed.terminal.clone()
            };
        } else if !self.include_terminal {
            proposed.terminal = None;
        }
        Ok(proposed)
    }

    pub fn instruction(&self) -> String {
        format!(
            "Design an Angelos theme for the user. Use angelos.get_theme_context with request_id \"{}\", then call angelos.propose_theme with the same request_id and the proposed theme object. Submit a proposal for review in the Angelos editor. Use the theme tools only for this design task. The user brief is in get_theme_context.",
            self.id
        )
    }
}

pub(crate) fn valid_brief(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().take(MAX_BRIEF + 1).count() <= MAX_BRIEF
}

pub(crate) fn tools() -> [Value; 2] {
    let request = json!({"type":"string","format":"uuid","description":"Optional ID supplied by Angelos for a specific theme request. Omit for a request that started in chat."});
    let hex = json!({"type":"string","pattern":"^#[0-9A-Fa-f]{6}$"});
    let ui_colors: serde_json::Map<String, Value> = ColorToken::ALL
        .into_iter()
        .map(|token| (token.key().to_owned(), hex.clone()))
        .collect();
    [
        json!({"name":"get_theme_context","description":"Read the Angelos theme format, semantic colors, palette bases and an optional user design brief. Call before proposing or revising a theme.",
            "inputSchema":{"type":"object","additionalProperties":false,"properties":{"request_id":request}}}),
        json!({"name":"propose_theme","description":"Submit a theme draft to the Angelos Appearance editor inbox for user review. It does not apply the theme. For a request ID, submit once after validating against the context; repeats return the first draft.",
        "inputSchema":{"type":"object","additionalProperties":false,"required":["theme"],"properties":{
            "request_id":request,
            "theme":{"type":"object","additionalProperties":false,"required":["version","name","base"],"properties":{
                "version":{"type":"integer","enum":[1]},"name":{"type":"string","minLength":1,"maxLength":80},
                "base":{"type":"string","enum":["light","dark","high_contrast"]},
                "colors":{"type":"object","additionalProperties":false,"properties":ui_colors},
                "terminal":{"type":"object","additionalProperties":false,"properties":{
                    "background":hex,"foreground":hex,"cursor":hex,"selection":hex,
                    "ansi":{"type":"array","minItems":16,"maxItems":16,"items":hex}
                }}
            }}
        }}}),
    ]
}

pub(crate) fn context(agent: &str, args: &Value) -> io::Result<Value> {
    let store = Store::open()?;
    let request = request_id(args)?
        .map(|id| store.request(id, agent))
        .transpose()?;
    let bases = [Appearance::Light, Appearance::Dark, Appearance::HighContrast].map(|appearance| {
        let theme = ResolvedTheme::builtin(appearance);
        let colors = ColorToken::ALL.map(|token| (token, String::from(crate::custom_themes::HexColor(token.get(&theme.colors)))));
        json!({"base": appearance, "colors": colors.into_iter().collect::<std::collections::BTreeMap<_, _>>(),
            "terminal": {"background": format!("#{:06X}", theme.terminal.background), "foreground": format!("#{:06X}", theme.terminal.foreground),
            "ansi":theme.terminal.ansi.map(|color| format!("#{color:06X}"))}})
    });
    let tokens = ColorToken::ALL
        .into_iter()
        .map(|token| (token, translate(Language::English, token.label(), None)))
        .collect::<std::collections::BTreeMap<_, _>>();
    Ok(json!({
        "version":1,
        "bases":bases,
        "tokens":tokens,
        "request":request.map(|request| json!({"id":request.id,"brief":request.brief,"base":request.base,"include_terminal":request.include_terminal,"starting_theme":request.seed})),
        "guidance":[
            "Use opaque #RRGGBB colors. Omitted tokens inherit from the base or the starting theme. For revisions, return only requested changes.",
            "Use canvas for the main background, chrome for sidebar and title bar, surface for cards and menus, selected behind active rows, and focus for keyboard focus rings.",
            "Choose canvas, chrome and surface as related layers. Keep text and muted readable on all of them and on selected and input. Match primary_text to primary.",
            "Target at least 4.5:1 for normal text and 3:1 for focus against adjacent surfaces. Keep terminal foreground, selection, and ANSI text legible. Keep the terminal unchanged if requested.",
            "Return the palette with angelos.propose_theme so the user can inspect it in Appearance."
        ]
    }))
}

pub(crate) fn propose(agent: &str, args: &Value) -> io::Result<Value> {
    let theme: ThemeFile = ThemeFile::deserialize(&args["theme"])?;
    let proposal = Store::open()?.propose(agent, request_id(args)?, theme)?;
    crate::diagnostics::event(
        "theme.proposal.received",
        json!({"id":proposal.id,"request":proposal.request,"profile":agent}),
    );
    Ok(
        json!({"proposal_id":proposal.id,"state":"awaiting_review","contrast_warnings":warnings(&proposal.theme),
        "next":"Review the draft in Settings > Appearance > AI proposals."}),
    )
}

fn request_id(args: &Value) -> io::Result<Option<Uuid>> {
    args.get("request_id")
        .map(|value| Uuid::deserialize(value).map_err(io::Error::from))
        .transpose()
}

pub(crate) const POLL_INTERVAL: Duration = Duration::from_secs(2);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::custom_themes::{HexColor, TerminalColors};

    #[test]
    fn revisions_merge_partial_colors_and_keep_the_original_terminal() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store(temp.path().join("inbox"));
        let mut seed = ThemeFile::new("Paper".into(), Appearance::Light);
        seed.colors.insert(ColorToken::Canvas, HexColor(0xe2dcd0));
        seed.terminal = Some(TerminalColors {
            background: Some(HexColor(0x151515)),
            ..Default::default()
        });
        let request = store.create_request(
            "codex".into(),
            "Only change the border.".into(),
            Some(seed.base),
            false,
            Some(seed.clone()),
        )?;
        let mut revision = ThemeFile::new("Different".into(), Appearance::Light);
        revision
            .colors
            .insert(ColorToken::Border, HexColor(0x887f72));
        revision.terminal = Some(TerminalColors {
            background: Some(HexColor(0xffffff)),
            ..Default::default()
        });
        assert!(
            store
                .propose("other", Some(request.id), revision.clone())
                .is_err()
        );
        let proposal = store.propose("codex", Some(request.id), revision.clone())?;
        assert_eq!(proposal.theme.name, "Paper");
        assert_eq!(
            proposal.theme.colors[&ColorToken::Canvas],
            HexColor(0xe2dcd0)
        );
        assert_eq!(
            proposal.theme.colors[&ColorToken::Border],
            HexColor(0x887f72)
        );
        assert_eq!(proposal.theme.terminal, seed.terminal);
        revision
            .colors
            .insert(ColorToken::Border, HexColor(0x000000));
        assert_eq!(
            store.propose("codex", Some(request.id), revision.clone())?,
            proposal
        );
        assert_eq!(store.inbox()?.proposals, vec![proposal]);
        store.dismiss(request.id)?;
        assert!(store.propose("codex", Some(request.id), revision).is_err());
        assert_eq!(store.inbox()?, Inbox::default());
        Ok(())
    }

    #[test]
    fn cancelled_requests_and_parallel_proposals_are_independent() -> io::Result<()> {
        let temp = tempfile::tempdir()?;
        let store = Store(temp.path().join("inbox"));
        let request = store.create_request(
            "agent".into(),
            "A dark theme".into(),
            Some(Appearance::Dark),
            false,
            None,
        )?;
        assert_eq!(store.inbox()?.pending, vec![request.clone()]);
        let paper = ThemeFile::new("Paper".into(), Appearance::Light);
        assert!(
            store
                .propose("agent", Some(request.id), paper.clone())
                .is_err()
        );
        store.dismiss(request.id)?;
        let a = store.propose("agent", None, paper.clone())?;
        let b = store.propose("agent", None, paper)?;
        assert_ne!(a.id, b.id);
        assert_eq!(store.inbox()?.proposals.len(), 2);
        Ok(())
    }
}

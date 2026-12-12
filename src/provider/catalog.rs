use super::ProviderId;

pub(crate) struct Candidate {
    pub(crate) id: ProviderId,
    pub(crate) name: &'static str,
    pub(crate) documentation: &'static str,
}

impl Candidate {
    const fn new(id: &'static str, name: &'static str, documentation: &'static str) -> Self {
        Self {
            id: ProviderId::from_static(id),
            name,
            documentation,
        }
    }
}

pub(crate) const CANDIDATES: &[Candidate] = &[
    Candidate::new(
        "antigravity",
        "Google Antigravity",
        "https://antigravity.google/docs/cli/acp/",
    ),
    Candidate::new(
        "opencode",
        "OpenCode",
        "https://opencode.ai/docs/providers/",
    ),
    Candidate::new(
        "grok-build",
        "Grok Build / Cursor",
        "https://docs.grok.com/build/whats-new",
    ),
    Candidate::new(
        "github-copilot",
        "GitHub Copilot CLI",
        "https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference",
    ),
    Candidate::new(
        "gemini-cli",
        "Gemini CLI",
        "https://github.com/google-gemini/gemini-cli",
    ),
    Candidate::new(
        "kiro",
        "Kiro CLI",
        "https://kiro.dev/docs/cli/reference/cli-commands/",
    ),
    Candidate::new(
        "qwen-code",
        "Qwen Code",
        "https://qwenlm.github.io/qwen-code-docs/en/users/features/headless/",
    ),
    Candidate::new(
        "mistral-vibe",
        "Mistral Vibe",
        "https://docs.mistral.ai/vibe/code/cli/work-with-cli",
    ),
    Candidate::new("cline", "Cline", "https://cline.bot/cli"),
    Candidate::new("amp", "Amp", "https://ampcode.com/docs/sdk"),
    Candidate::new("pi", "Pi", "https://pi.dev/"),
    Candidate::new(
        "droid",
        "Factory Droid",
        "https://docs.factory.ai/cli/getting-started/overview",
    ),
    Candidate::new(
        "continue",
        "Continue",
        "https://docs.continue.dev/cli/quickstart",
    ),
    Candidate::new("aider", "Aider", "https://aider.chat/docs/"),
];

pub(crate) fn planned(registry: &super::Registry) -> impl Iterator<Item = &'static Candidate> {
    CANDIDATES
        .iter()
        .filter(|item| registry.resolve(&item.id).is_err())
}

#[cfg(test)]
#[test]
fn catalog_uses_unique_ids_and_official_https_links() {
    use std::collections::HashSet;
    let mut ids = HashSet::new();
    for entry in CANDIDATES {
        assert!(ids.insert(&entry.id), "Duplicate candidate {}", entry.id);
        assert!(entry.documentation.starts_with("https://"));
    }
}

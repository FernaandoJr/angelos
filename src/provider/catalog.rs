use super::ProviderId;

pub(crate) struct Candidate {
    pub(crate) id: ProviderId,
    pub(crate) name: &'static str,
    pub(crate) documentation: &'static str,
    pub(crate) setup: &'static str,
}

impl Candidate {
    const fn new(
        id: &'static str,
        name: &'static str,
        documentation: &'static str,
        setup: &'static str,
    ) -> Self {
        Self {
            id: ProviderId::from_static(id),
            name,
            documentation,
            setup,
        }
    }
}

pub(crate) const CANDIDATES: &[Candidate] = &[
    Candidate::new(
        "codex",
        "Codex",
        "https://learn.chatgpt.com/docs/codex/cli",
        "https://github.com/openai/codex#install-and-run-codex-cli",
    ),
    Candidate::new(
        "claude",
        "Claude Code",
        "https://code.claude.com/docs/en/setup",
        "https://code.claude.com/docs/en/setup",
    ),
    Candidate::new(
        "antigravity",
        "Google Antigravity",
        "https://antigravity.google/docs/cli/acp/",
        "https://antigravity.google/docs/cli-getting-started",
    ),
    Candidate::new(
        "opencode",
        "OpenCode",
        "https://opencode.ai/docs/providers/",
        "https://opencode.ai/docs/#install",
    ),
    Candidate::new(
        "grok-build",
        "Grok Build / Cursor",
        "https://docs.grok.com/build/whats-new",
        "https://docs.grok.com/build/agents-window/help/getting-started/install",
    ),
    Candidate::new(
        "github-copilot",
        "GitHub Copilot CLI",
        "https://docs.github.com/en/copilot/reference/copilot-cli-reference/cli-command-reference",
        "https://docs.github.com/en/copilot/how-tos/set-up/install-copilot-cli",
    ),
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
        assert!(entry.setup.starts_with("https://"));
    }
}

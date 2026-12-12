use std::{io::Read, time::Duration};

use gpui_pre_reqwest::{StatusCode, blocking::Client, redirect::Policy};
use semver::Version;
use serde::Deserialize;

pub(crate) const INSTALLED: &str = env!("CARGO_PKG_VERSION");
const LATEST: &str = "https://api.github.com/repos/FernaandoJr/angelos/releases/latest";
const RELEASES: &str = "https://github.com/FernaandoJr/angelos/releases";
const MAX_RESPONSE: u64 = 512 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateCheckSource {
    Startup,
    Settings,
    ProfileMenu,
}

#[derive(Default)]
pub(crate) enum UpdateCheck {
    #[default]
    Ready,
    Checking,
    Current,
    Available(Release),
    Failed(&'static str),
}

#[derive(Deserialize)]
pub(crate) struct Release {
    pub(crate) tag_name: String,
    draft: bool,
    prerelease: bool,
}

impl Release {
    pub(crate) fn notes_url(&self) -> String {
        format!("{RELEASES}/tag/{}", self.tag_name)
    }
}

pub(crate) fn check() -> Result<Option<Release>, &'static str> {
    let client = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("Angelos/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "Não foi possível iniciar a consulta de atualizações.")?;
    let response = client
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|_| "Não foi possível conectar ao GitHub. Tente novamente.")?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            return Err("O GitHub limitou ou bloqueou a consulta. Tente novamente mais tarde.");
        }
        _ => return Err("O GitHub não retornou uma release publicada."),
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "A leitura da resposta do GitHub foi interrompida.")?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err("A resposta do GitHub excedeu o tamanho esperado.");
    }
    let installed = Version::parse(INSTALLED).map_err(|_| "Versão local inválida.")?;
    let release = serde_json::from_slice(&bytes).map_err(|_| "Resposta inválida do GitHub.")?;
    newer_stable_release(release, &installed)
}

fn newer_stable_release(
    release: Release,
    installed: &Version,
) -> Result<Option<Release>, &'static str> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let tag = release.tag_name.strip_prefix('v').unwrap_or(&release.tag_name);
    let version = Version::parse(tag).map_err(|_| "A release do GitHub tem uma versão inválida.")?;
    Ok((version.pre.is_empty() && version.cmp_precedence(installed).is_gt()).then_some(release))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(tag: &str) -> Release {
        Release {
            tag_name: tag.into(),
            draft: false,
            prerelease: false,
        }
    }

    #[test]
    fn compares_release_versions_by_number() {
        let installed = Version::new(0, 0, 9);
        let next = newer_stable_release(release("v0.0.10"), &installed)
            .unwrap()
            .unwrap();
        assert_eq!(next.notes_url(), format!("{RELEASES}/tag/v0.0.10"));
        for tag in ["v0.0.9", "v0.0.8", "v0.0.9+build"] {
            assert!(newer_stable_release(release(tag), &installed).unwrap().is_none());
        }
    }

    #[test]
    fn ignores_drafts_and_prereleases_and_rejects_invalid_versions() {
        let installed = Version::new(0, 0, 2);
        let draft = Release { draft: true, ..release("v0.0.3") };
        let preview = Release { prerelease: true, ..release("v0.0.3") };
        for release in [draft, preview, release("v0.0.3-rc.1")] {
            assert!(newer_stable_release(release, &installed).unwrap().is_none());
        }
        assert!(newer_stable_release(release("unexpected"), &installed).is_err());
    }
}

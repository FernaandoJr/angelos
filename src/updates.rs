use std::{io::Read, time::Duration};

use gpui_pre_reqwest::{StatusCode, blocking::Client, redirect::Policy};
use semver::Version;
use serde::{Deserialize, Serialize};

pub(crate) mod install;

#[derive(Default)]
pub(crate) enum Transfer {
    #[default]
    Idle,
    Downloading(std::sync::Arc<install::Progress>),
    Ready(install::StagedUpdate),
    Installing,
}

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

#[derive(Clone, Deserialize)]
pub(crate) struct Release {
    pub(crate) tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct Asset {
    name: String,
    size: u64,
    digest: Option<String>,
}

impl Release {
    pub(crate) fn package(&self, target: install::Target) -> Option<Asset> {
        let name = target.filename(self.tag_name.strip_prefix('v')?);
        self.assets
            .iter()
            .find(|asset| {
                asset.name == name
                    && asset.expected_hash().is_some()
                    && asset.size > 0
                    && asset.size <= install::MAX_PACKAGE_SIZE
            })
            .cloned()
    }

    pub(crate) fn notes_url(&self) -> String {
        format!("{RELEASES}/tag/{}", self.tag_name)
    }
}

impl Asset {
    pub(crate) fn size(&self) -> u64 {
        self.size
    }

    fn expected_hash(&self) -> Option<&str> {
        self.digest
            .as_deref()?
            .strip_prefix("sha256:")
            .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
    }
}

pub(crate) fn check() -> Result<Option<Release>, &'static str> {
    let client = Client::builder()
        .https_only(true)
        .redirect(Policy::none())
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("Angelos/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|_| "updateClientFailed")?;
    let response = client
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|_| "updateConnectionFailed")?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            return Err("updateRequestLimited");
        }
        _ => return Err("updateReleaseMissing"),
    }
    let mut bytes = Vec::new();
    response
        .take(MAX_RESPONSE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "updateConnectionFailed")?;
    if bytes.len() as u64 > MAX_RESPONSE {
        return Err("updateResponseTooLarge");
    }
    let installed = Version::parse(INSTALLED).map_err(|_| "invalidInstalledVersion")?;
    let release = serde_json::from_slice(&bytes).map_err(|_| "invalidUpdateResponse")?;
    newer_stable_release(release, &installed)
}

fn parse_release_tag(tag: &str) -> Result<Version, semver::Error> {
    Version::parse(tag.strip_prefix('v').unwrap_or(tag))
}

fn newer_stable_release(
    release: Release,
    installed: &Version,
) -> Result<Option<Release>, &'static str> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let version = parse_release_tag(&release.tag_name).map_err(|_| "invalidReleaseVersion")?;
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
            assets: Vec::new(),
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
            assert!(
                newer_stable_release(release(tag), &installed)
                    .unwrap()
                    .is_none()
            );
        }
    }

    #[test]
    fn ignores_drafts_and_prereleases_and_rejects_invalid_versions() {
        let installed = Version::new(0, 0, 2);
        let draft = Release {
            draft: true,
            ..release("v0.0.3")
        };
        let preview = Release {
            prerelease: true,
            ..release("v0.0.3")
        };
        for release in [draft, preview, release("v0.0.3-rc.1")] {
            assert!(newer_stable_release(release, &installed).unwrap().is_none());
        }
        assert!(newer_stable_release(release("unexpected"), &installed).is_err());
    }
}

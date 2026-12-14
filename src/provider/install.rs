use std::{process::Command, time::Duration};

use super::{cli_output, find_in_path};
use crate::i18n::UiError;

pub(crate) enum Installer {
    Winget {
        program: std::path::PathBuf,
        package: &'static str,
    },
    NativeScript {
        curl: std::path::PathBuf,
        bash: std::path::PathBuf,
        url: &'static str,
    },
}

impl Installer {
    pub(super) fn winget(package: &'static str) -> Option<Self> {
        Some(Self::Winget {
            program: find_in_path("winget.exe")?,
            package,
        })
    }

    pub(super) fn native_script(url: &'static str) -> Option<Self> {
        Some(Self::NativeScript {
            curl: find_in_path("curl")?,
            bash: find_in_path("bash")?,
            url,
        })
    }

    pub(crate) fn run(self) -> Result<(), UiError> {
        match self {
            Self::Winget { program, package } => run(Command::new(program).args([
                "install",
                "--id",
                package,
                "--exact",
                "--source",
                "winget",
                "--accept-source-agreements",
                "--accept-package-agreements",
                "--disable-interactivity",
            ])),
            Self::NativeScript { curl, bash, url } => {
                let script = tempfile::NamedTempFile::new().map_err(|error| {
                    UiError::with_arg("installerTempFileFailed", "detail", error.to_string())
                })?;
                run(Command::new(curl)
                    .args([
                        "--fail",
                        "--silent",
                        "--show-error",
                        "--location",
                        "--proto",
                        "=https",
                        "--proto-redir",
                        "=https",
                        "--output",
                    ])
                    .arg(script.path())
                    .arg(url))?;
                run(Command::new(bash).arg(script.path()))
            }
        }
    }
}

fn run(command: &mut Command) -> Result<(), UiError> {
    let (status, _) = cli_output::capture(command, Duration::from_secs(300)).map_err(UiError::from)?;
    if status.success() {
        Ok(())
    } else {
        Err(UiError::with_arg("installerExitFailed", "detail", status.to_string()))
    }
}

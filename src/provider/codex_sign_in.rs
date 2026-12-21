use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use super::{live, usage};

pub(crate) struct Replacement {
    home: PathBuf,
    original_auth: Option<Vec<u8>>,
    original_config: Option<Vec<u8>>,
    auth: Vec<u8>,
    pub(crate) previous_email: Option<String>,
    pub(crate) email: String,
}

fn optional_file(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => fs::read(path).map(Some),
        Ok(_) => Err(io::ErrorKind::InvalidData.into()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn authenticate(
    home: &Path,
    cancelled: &AtomicBool,
    browser: futures_channel::oneshot::Sender<String>,
) -> io::Result<Replacement> {
    let config = optional_file(&home.join("config.toml"))?;
    let mut staged_config: toml::Table = match &config {
        Some(bytes) => {
            // Avoid including config contents in the error shown to the user.
            let invalid =
                || io::Error::new(io::ErrorKind::InvalidData, "Invalid Codex configuration");
            std::str::from_utf8(bytes)
                .map_err(|_| invalid())?
                .parse()
                .map_err(|_| invalid())?
        }
        None => toml::Table::new(),
    };
    if staged_config
        .get("cli_auth_credentials_store")
        .is_some_and(|store| store.as_str() != Some("file"))
    {
        return Err(crate::i18n::io_message(
            io::ErrorKind::Unsupported,
            "codexSignInFileStore",
        ));
    }
    let original_auth = optional_file(&home.join("auth.json"))?;
    let previous_email = live::read_account_identity(home)
        .ok()
        .flatten()
        .map(|identity| identity.email)
        .filter(|email| !email.trim().is_empty());
    if previous_email.is_some() && original_auth.is_none() {
        return Err(crate::i18n::io_message(
            io::ErrorKind::Unsupported,
            "codexSignInFileStore",
        ));
    }
    staged_config.insert(
        "cli_auth_credentials_store".into(),
        toml::Value::String("file".into()),
    );
    let staging = tempfile::Builder::new()
        .prefix("angelos-login-")
        .tempdir_in(home)?;
    fs::write(
        staging.path().join("config.toml"),
        toml::to_string(&staged_config).map_err(|_| {
            io::Error::new(io::ErrorKind::InvalidData, "Invalid Codex configuration")
        })?,
    )?;
    let email = live::browser_sign_in(staging.path(), cancelled, move |url| {
        browser
            .send(url)
            .map_err(|_| io::ErrorKind::Interrupted.into())
    })?
    .email;
    if email.trim().is_empty() {
        return Err(crate::i18n::io_message(
            io::ErrorKind::InvalidData,
            "codexSignInIdentityMissing",
        ));
    }
    let auth = optional_file(&staging.path().join("auth.json"))?.ok_or(io::ErrorKind::NotFound)?;
    Ok(Replacement {
        home: home.to_owned(),
        original_auth,
        original_config: config,
        auth,
        previous_email,
        email,
    })
}

impl Replacement {
    pub(crate) fn needs_confirmation(&self) -> bool {
        self.changes_account() || (self.original_auth.is_some() && self.previous_email.is_none())
    }

    pub(crate) fn changes_account(&self) -> bool {
        self.previous_email
            .as_ref()
            .is_some_and(|email| !email.eq_ignore_ascii_case(&self.email))
    }

    pub(crate) fn publish(self) -> io::Result<()> {
        let auth = self.home.join("auth.json");
        if optional_file(&auth)? != self.original_auth
            || optional_file(&self.home.join("config.toml"))? != self.original_config
            || live::account_session_open(&self.home)
        {
            return Err(crate::i18n::io_message(
                io::ErrorKind::WouldBlock,
                "codexSignInProfileChanged",
            ));
        }
        usage::invalidate_limits(&self.home)?;
        crate::accounts::write_atomic(&auth, &self.auth)
    }
}

#[cfg(test)]
#[test]
fn replacement_preserves_existing_auth_if_the_profile_changed() -> io::Result<()> {
    let home = tempfile::tempdir()?;
    let auth = home.path().join("auth.json");
    let replacement = || Replacement {
        home: home.path().to_owned(),
        original_auth: Some(b"original".to_vec()),
        original_config: None,
        auth: b"replacement".to_vec(),
        previous_email: Some("old@example.invalid".into()),
        email: "new@example.invalid".into(),
    };
    fs::write(&auth, b"changed")?;
    assert!(replacement().changes_account());
    assert_eq!(
        replacement().publish().unwrap_err().kind(),
        io::ErrorKind::WouldBlock
    );
    assert_eq!(fs::read(&auth)?, b"changed");
    fs::write(&auth, b"original")?;
    replacement().publish()?;
    assert_eq!(fs::read(&auth)?, b"replacement");
    Ok(())
}

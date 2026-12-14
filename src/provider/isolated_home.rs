//! Isolated home directories for CLIs that follow the platform home and XDG variables.

use std::{
    ffi::{OsStr, OsString},
    path::Path,
    process::Command,
};

use gpui_terminal::PtyCommand;

pub(super) fn inherited_system_variable(key: &OsStr) -> bool {
    const SYSTEM: &[&str] = &[
        "PATH",
        "PATHEXT",
        "SYSTEMROOT",
        "WINDIR",
        "COMSPEC",
        "SYSTEMDRIVE",
        "TEMP",
        "TMP",
        "TMPDIR",
        "LANG",
        "LC_ALL",
        "LC_CTYPE",
    ];
    key.to_str()
        .is_some_and(|key| SYSTEM.iter().any(|system| key.eq_ignore_ascii_case(system)))
}

pub(super) fn home_variables(home: &Path) -> [(&'static str, OsString); 8] {
    [
        ("HOME", home.to_owned()),
        ("USERPROFILE", home.to_owned()),
        ("APPDATA", home.join("roaming")),
        ("LOCALAPPDATA", home.join("local")),
        ("XDG_CONFIG_HOME", home.join("config")),
        ("XDG_DATA_HOME", home.join("data")),
        ("XDG_CACHE_HOME", home.join("cache")),
        ("XDG_STATE_HOME", home.join("state")),
    ]
    .map(|(key, path)| (key, path.into_os_string()))
}

pub(super) fn command(program: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .env_clear()
        .envs(std::env::vars_os().filter(|(key, _)| inherited_system_variable(key)))
        .envs(home_variables(home));
    command
}

pub(super) fn terminal(program: &Path, home: &Path) -> PtyCommand {
    let mut terminal = PtyCommand::new(program);
    for (key, _) in std::env::vars_os().filter(|(key, _)| !inherited_system_variable(key)) {
        terminal = terminal.env_remove(key);
    }
    for (key, value) in home_variables(home) {
        terminal = terminal.env(key, value);
    }
    terminal
}

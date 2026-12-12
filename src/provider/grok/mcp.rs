use std::{
    ffi::OsString,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use super::{profile_command, usage::command_output};
use crate::accounts;

#[derive(Deserialize)]
struct Server {
    name: String,
    command: Option<PathBuf>,
    args: Option<Vec<String>>,
}

#[derive(Deserialize, PartialEq, Serialize)]
struct Registration {
    executable: PathBuf,
    data_root: PathBuf,
}

pub(super) fn configure(
    program: &Path,
    home: &Path,
    executable: &Path,
    data: &Path,
) -> io::Result<()> {
    let data_root = data
        .parent()
        .ok_or_else(|| io::Error::other("Raiz de dados do Angelos inválida."))?;
    let desired = Registration {
        executable: executable.to_owned(),
        data_root: data_root.to_owned(),
    };
    let marker = home.join("angelos-grok-mcp.json");
    let previous = match fs::read(&marker) {
        Ok(contents) => Some(serde_json::from_slice::<Registration>(&contents)?),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let mut list = profile_command(program, home);
    list.current_dir(home).args(["mcp", "list", "--json"]);
    let servers: Vec<Server> = serde_json::from_slice(&command_output(list)?)?;
    if let Some(server) = servers.iter().find(|server| server.name == "angelos") {
        let owned = previous.as_ref().is_some_and(|registration| {
            server.command.as_deref() == Some(registration.executable.as_path())
                && server
                    .args
                    .as_deref()
                    .is_some_and(|args| args == ["agent", "serve"])
        });
        if !owned {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "O perfil já tem uma configuração MCP chamada angelos. Renomeie-a para conectar o MCP do aplicativo.",
            ));
        }
        if previous.as_ref() == Some(&desired) {
            return Ok(());
        }
    }
    let platform_key = if cfg!(windows) {
        "LOCALAPPDATA="
    } else {
        "XDG_DATA_HOME="
    };
    let mut data_env = OsString::from(platform_key);
    data_env.push(data_root);
    let mut profile_env = OsString::from("ANGELOS_AGENT=");
    profile_env.push(home);
    let mut add = profile_command(program, home);
    add.current_dir(home)
        .args(["mcp", "add", "--scope", "user", "angelos", "--env"])
        .arg(profile_env)
        .arg("--env")
        .arg(data_env)
        .arg("--")
        .arg(executable)
        .args(["agent", "serve"]);
    command_output(add)?;
    accounts::write_atomic(&marker, &serde_json::to_vec(&desired)?)
}

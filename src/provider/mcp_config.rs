use std::{fs, io, path::Path};

use serde_json::{Value, json};

pub(super) fn register(
    path: &Path,
    home: &Path,
    executable: &Path,
    data: &Path,
    fields: serde_json::Map<String, Value>,
) -> io::Result<()> {
    let data_root = data
        .parent()
        .ok_or_else(|| io::Error::other("Raiz de dados do Angelos inválida."))?;
    let mut settings: Value = match fs::read(path) {
        Ok(contents) => serde_json::from_slice(&contents)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error),
    };
    let invalid = || io::Error::new(io::ErrorKind::InvalidData, "Configuração do MCP inválida.");
    let servers = settings
        .as_object_mut()
        .ok_or_else(invalid)?
        .entry("mcpServers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or_else(invalid)?;
    let platform_key = if cfg!(windows) {
        "LOCALAPPDATA"
    } else {
        "XDG_DATA_HOME"
    };
    let mut desired = fields;
    desired.insert("command".into(), json!(executable));
    desired.insert("args".into(), json!(["agent", "serve"]));
    desired.insert(
        "env".into(),
        json!({"ANGELOS_AGENT": home, (platform_key): data_root}),
    );
    if let Some(existing) = servers.get("angelos") {
        if existing["args"] != desired["args"]
            || existing["env"]["ANGELOS_AGENT"] != desired["env"]["ANGELOS_AGENT"]
        {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                "O perfil já tem um servidor MCP chamado angelos.",
            ));
        }
        if let Some(fields) = existing.as_object() {
            for (name, value) in fields {
                desired.entry(name.clone()).or_insert_with(|| value.clone());
            }
        }
        if existing.as_object() == Some(&desired) {
            return Ok(());
        }
    }
    servers.insert("angelos".into(), Value::Object(desired));
    let directory = path.parent().ok_or_else(invalid)?;
    fs::create_dir_all(directory)?;
    crate::accounts::write_atomic(path, &serde_json::to_vec_pretty(&settings)?)
}

use std::{fs, process::Command};

#[test]
fn startup_validation_uses_the_saved_language() -> Result<(), Box<dyn std::error::Error>> {
    let data = tempfile::tempdir()?;
    let accounts = data
        .path()
        .join(if cfg!(windows) { "Angelos" } else { "angelos" })
        .join("accounts");
    fs::create_dir_all(&accounts)?;
    for (language, expected) in [
        ("en", "Specify up to two distinct Codex directories."),
        ("pt-BR", "Informe até dois diretórios Codex distintos."),
        ("fr", "Indiquez jusqu’à deux dossiers Codex distincts."),
        ("it", "Indica al massimo due cartelle Codex distinte."),
        ("es", "Indica hasta dos carpetas de Codex distintas."),
    ] {
        fs::write(
            accounts.join("workspace.json"),
            serde_json::to_vec(&serde_json::json!({ "language": language }))?,
        )?;
        let output = Command::new(env!("CARGO_BIN_EXE_angelos"))
            .env("LOCALAPPDATA", data.path())
            .env("XDG_DATA_HOME", data.path())
            .arg(data.path())
            .arg(data.path())
            .output()?;
        let stderr = String::from_utf8(output.stderr)?;
        assert_eq!(output.status.code(), Some(1), "{language}: {stderr}");
        assert!(stderr.contains(expected), "{language}: {stderr}");
    }
    Ok(())
}

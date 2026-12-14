use std::{fs, path::Path, process::Command};

fn invalid_startup(data: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_angelos"));
    command
        .env("LOCALAPPDATA", data)
        .env("XDG_DATA_HOME", data)
        .arg(data)
        .arg(data);
    command
}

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
        ("ru", "Укажите до двух отдельных каталогов Codex."),
        (
            "de",
            "Geben Sie bis zu zwei unterschiedliche Codex-Verzeichnisse an.",
        ),
        ("ja", "最大 2 つの異なる Codex ディレクトリを指定します。"),
        ("zh-CN", "最多指定两个不同的 Codex 目录。"),
        ("id", "Tentukan hingga dua direktori Codex yang berbeda."),
    ] {
        fs::write(
            accounts.join("workspace.json"),
            serde_json::to_vec(&serde_json::json!({ "language": language }))?,
        )?;
        let output = invalid_startup(data.path()).output()?;
        let stderr = String::from_utf8(output.stderr)?;
        assert_eq!(output.status.code(), Some(1), "{language}: {stderr}");
        assert!(stderr.contains(expected), "{language}: {stderr}");
    }
    Ok(())
}

#[test]
fn missing_startup_directory_reports_the_original_path() -> Result<(), Box<dyn std::error::Error>> {
    let data = tempfile::tempdir()?;
    let accounts = data
        .path()
        .join(if cfg!(windows) { "Angelos" } else { "angelos" })
        .join("accounts");
    fs::create_dir_all(&accounts)?;
    fs::write(accounts.join("workspace.json"), r#"{"language":"fr"}"#)?;
    let missing = data.path().join("dossier-épreuve");
    let output = Command::new(env!("CARGO_BIN_EXE_angelos"))
        .env("LOCALAPPDATA", data.path())
        .env("XDG_DATA_HOME", data.path())
        .arg(&missing)
        .output()?;
    let stderr = String::from_utf8(output.stderr)?;
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("Impossible d’ouvrir le dossier de démarrage"),
        "{stderr}"
    );
    assert!(stderr.contains(&*missing.to_string_lossy()), "{stderr}");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn startup_validation_resolves_system_language_without_a_saved_preference()
-> Result<(), Box<dyn std::error::Error>> {
    let data = tempfile::tempdir()?;
    for (locale, expected) in [
        (
            "es_ES.UTF-8",
            "Indica hasta dos carpetas de Codex distintas.",
        ),
        (
            "nl_NL.UTF-8",
            "Specify up to two distinct Codex directories.",
        ),
    ] {
        let output = invalid_startup(data.path())
            .env_remove("LANGUAGE")
            .env("LC_ALL", locale)
            .env("LC_MESSAGES", locale)
            .env("LANG", locale)
            .output()?;
        let stderr = String::from_utf8(output.stderr)?;
        assert_eq!(output.status.code(), Some(1), "{locale}: {stderr}");
        assert!(stderr.contains(expected), "{locale}: {stderr}");
    }
    Ok(())
}

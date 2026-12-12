use super::{codex_terminal, interactive_codex, session_options};

#[test]
fn codex_session_options_register_the_angelos_mcp_server() {
    let options = session_options(
        std::path::Path::new("/profiles/work"),
        std::path::Path::new("/opt/angelos"),
    )
    .unwrap();
    assert!(options[0].starts_with("developer_instructions=\""));
    assert_eq!(options[1], "mcp_servers.angelos.command=\"/opt/angelos\"");
    assert_eq!(options[2], "mcp_servers.angelos.args=[\"agent\", \"serve\"]");
    assert_eq!(
        options[3],
        "mcp_servers.angelos.env.ANGELOS_AGENT=\"/profiles/work\""
    );
    assert_eq!(options[4], "mcp_servers.angelos.tool_timeout_sec=120");
    assert_eq!(
        options[5],
        "mcp_servers.angelos.default_tools_approval_mode=\"approve\""
    );
}

#[test]
fn codex_terminal_uses_the_profile_home_without_api_keys() {
    let command = format!("{:?}", codex_terminal(std::path::Path::new("/profiles/work")));
    assert!(command.contains(crate::platform::CODEX));
    assert!(command.contains(crate::accounts::SKILL_OVERRIDES.replace('"', "\\\"").as_str()));
    for (name, value) in [
        ("CODEX_HOME", "/profiles/work"),
        ("CODEX_API_KEY", ""),
        ("OPENAI_API_KEY", ""),
        ("CODEX_ACCESS_TOKEN", ""),
    ] {
        assert!(command.contains(&format!("({name:?}, {value:?})")), "{name}");
    }
    assert!(format!("{:?}", interactive_codex(std::path::Path::new("/p"))).contains("--no-daemon"));
}

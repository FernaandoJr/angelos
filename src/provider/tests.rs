use super::*;

#[test]
fn legacy_provider_ids_default_to_codex_and_unknown_ids_round_trip() {
    assert_eq!(ProviderId::default(), ProviderId::CODEX);
    let unknown: ProviderId = serde_json::from_str("\"future\"").unwrap();
    assert_eq!(serde_json::to_string(&unknown).unwrap(), "\"future\"");
    assert_eq!(ProviderId::new("codex"), ProviderId::CODEX);
}

#[test]
fn registry_reports_structured_unavailable_states() {
    let registry = Registry::builtin();
    assert!(registry.resolve(&ProviderId::CODEX).is_ok());
    let missing = ProviderId::new("future");
    assert_eq!(
        registry.resolve(&missing).err(),
        Some(Unavailable::UnknownProvider(missing.clone()))
    );
    let error: io::Error = registry
        .require(&missing, Capability::Usage)
        .err()
        .unwrap()
        .into();
    assert_eq!(error.kind(), io::ErrorKind::NotFound);
    assert!(matches!(
        unavailable_in(&error),
        Some(Unavailable::UnknownProvider(id)) if id == &missing
    ));
}

#[test]
fn duplicate_provider_ids_are_rejected() {
    let mut registry = Registry::builtin();
    assert_eq!(
        registry.register(Arc::new(codex::CodexAdapter)).err(),
        Some(ProviderId::CODEX)
    );
}

/// Every advertised capability must be backed by its interface, and every
/// unsupported one must not be.
pub(super) fn assert_capabilities_are_honest(adapter: &dyn ProviderAdapter) {
    for capability in Capability::ALL {
        let backed = match capability {
            Capability::SignIn => adapter
                .login_command(Path::new("/x"), Path::new(adapter.executable()))
                .is_ok(),
            Capability::ListConversations => adapter
                .list_conversations(Path::new("/definitely/missing"), None)
                .as_ref()
                .map_or_else(|error| unavailable_in(error).is_none(), |_| true),
            // Launch-time resume has no separate interface to probe.
            Capability::ResumeConversation | Capability::McpTools => continue,
            Capability::Activity => adapter.activity().is_some(),
            Capability::Usage => adapter.usage().is_some(),
            Capability::AutomaticUsageWindow => adapter.automatic_window().is_some(),
            Capability::Delegation => adapter.delegation().is_some(),
        };
        assert_eq!(
            adapter.support(capability).is_supported(),
            backed,
            "{} {:?}",
            adapter.id(),
            capability
        );
    }
}

#[test]
fn builtin_adapters_advertise_only_what_they_implement() {
    for adapter in Registry::builtin().adapters() {
        assert_capabilities_are_honest(adapter.as_ref());
    }
}

#[test]
fn dotenv_guard_rejects_a_checkout_before_creating_a_session_binding() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let checkout = root.path().join("checkout");
    fs::create_dir(&checkout)?;
    #[cfg(unix)]
    let launch_path = {
        let alias = tempfile::tempdir()?;
        std::os::unix::fs::symlink(&checkout, alias.path().join("alias"))?;
        alias
    };
    #[cfg(unix)]
    let checkout_for_launch = launch_path.path().join("alias");
    #[cfg(not(unix))]
    let checkout_for_launch = checkout.clone();
    let registry = Registry::builtin();
    let scope = uuid::Uuid::new_v4();
    for (id, directory) in [("qwen-code", ".qwen"), ("gemini-cli", ".gemini")] {
        let id = ProviderId::from_static(id);
        let adapter = registry.resolve(&id)?;
        let account = crate::accounts::create_account(&registry, root.path(), &id, directory)?;
        let config = checkout.join(directory);
        fs::create_dir(&config)?;
        fs::write(config.join(".env"), b"TEST_FIXTURE=1")?;
        let error = adapter
            .start_session(
                SessionRequest {
                    account: &account,
                    conversation: None,
                    checkout: Some(CheckoutRequest {
                        path: &checkout_for_launch,
                        id: scope,
                        previous: &[],
                    }),
                    executable: Path::new("angelos"),
                },
                Path::new(adapter.executable()),
            )
            .err()
            .expect("workspace dotenv must block launch");
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        assert!(error.to_string().contains(directory));
        assert!(
            !account
                .home
                .join(format!("angelos-{id}-{scope}.json"))
                .exists()
        );
    }
    Ok(())
}

#[cfg(windows)]
#[test]
#[ignore = "requires npm-installed Qwen Code, Gemini CLI, Copilot, and Node on PATH"]
fn native_windows_npm_profiles_report_versions() {
    let registry = Registry::builtin();
    for provider in ["qwen-code", "gemini-cli", "github-copilot"] {
        let id = ProviderId::from_static(provider);
        let cli = registry.resolve(&id).unwrap().detect().unwrap();
        assert_eq!(cli.path.extension(), Some(std::ffi::OsStr::new("js")));
        assert!(
            cli.version
                .as_deref()
                .is_some_and(|version| semver::Version::parse(version).is_ok()),
            "Unexpected CLI version for {provider}: {:?}",
            cli.version
        );
    }
}

/// A third provider defined entirely in this file. Registering it must be
/// enough for the shared account, session, delegation and usage flows: nothing
/// below edits Codex, Claude, workspace routing or the Providers screen.
mod fake_provider {
    use super::*;
    use crate::{accounts, mcp};

    const ID: ProviderId = ProviderId::from_static("fake");

    struct Fake {
        /// Points `executable` at a real file or at a name that cannot exist.
        installed: bool,
    }

    impl ProviderAdapter for Fake {
        fn id(&self) -> ProviderId {
            ID
        }

        fn name(&self) -> &'static str {
            "Fake CLI"
        }

        fn description(&self) -> &'static str {
            "Provedor de teste."
        }

        fn icon(&self) -> IconSource {
            IconSource {
                path: "icons/lucide/bot.svg",
                bytes: None,
            }
        }

        fn executable(&self) -> &'static str {
            if self.installed {
                Box::leak(
                    std::env::current_exe()
                        .unwrap()
                        .to_string_lossy()
                        .into_owned()
                        .into_boxed_str(),
                )
            } else {
                "angelos-fake-cli-that-does-not-exist"
            }
        }

        fn support(&self, capability: Capability) -> Support {
            match capability {
                Capability::SignIn
                | Capability::ResumeConversation
                | Capability::Usage
                | Capability::Delegation => Support::Supported,
                _ => Support::Unsupported("o provedor de teste não implementa esta ação"),
            }
        }

        fn prepare_profile(&self, home: &Path) -> io::Result<()> {
            fs::write(home.join("fake-profile"), "ready")
        }

        fn interactive_terminal(&self, home: &Path, program: &Path) -> gpui_terminal::PtyCommand {
            gpui_terminal::PtyCommand::new(program).env("FAKE_HOME", home.as_os_str())
        }

        fn start_session(
            &self,
            request: SessionRequest<'_>,
            _program: &Path,
        ) -> io::Result<Box<dyn AgentSession>> {
            Ok(Box::new(FakeSession(request.account.home.clone())))
        }

        fn login_command(&self, home: &Path, program: &Path) -> Result<Command, Unavailable> {
            let mut command = Command::new(program);
            command.env("FAKE_HOME", home).arg("login");
            Ok(command)
        }

        fn login_state(&self, _home: &Path) -> io::Result<LoginState> {
            Ok(LoginState::LoggedIn)
        }

        fn usage(&self) -> Option<&dyn UsageSource> {
            Some(self)
        }

        fn delegation(&self) -> Option<&dyn DelegationEndpoint> {
            Some(self)
        }
    }

    struct FakeSession(PathBuf);

    impl AgentSession for FakeSession {
        fn terminal(&self) -> gpui_terminal::PtyCommand {
            gpui_terminal::PtyCommand::new("fake-cli").env("FAKE_HOME", self.0.as_os_str())
        }

        fn hold_checkout(&mut self, _guard: ActivityGuard) {}
    }

    impl UsageSource for Fake {
        fn refresh_open_session(&self, _home: &Path, _manual: bool) -> io::Result<()> {
            Ok(())
        }

        fn refresh_closed_profile(&self, _home: &Path, _manual: bool) -> io::Result<()> {
            Ok(())
        }

        fn identity(&self, _home: &Path) -> io::Result<Option<AccountIdentity>> {
            Ok(None)
        }

        fn usage_conversation(&self, _home: &Path) -> Option<String> {
            Some("fake-conversation".into())
        }
    }

    impl DelegationEndpoint for Fake {
        fn capture(&self, _home: &Path) -> io::Result<Box<dyn DelegationTarget>> {
            Ok(Box::new(FakeTarget))
        }
    }

    struct FakeTarget;

    impl DelegationTarget for FakeTarget {
        fn conversation(&self) -> &str {
            "fake-conversation"
        }

        fn context(&self) -> io::Result<serde_json::Value> {
            Ok(serde_json::json!({"thread_id": "fake-conversation"}))
        }

        fn check_conversation(&self, expected: Option<&str>) -> io::Result<()> {
            match expected {
                Some(id) if id != "fake-conversation" => Err(io::Error::other("changed")),
                _ => Ok(()),
            }
        }

        fn send(
            self: Box<Self>,
            sender: &str,
            body: &str,
            _control: Option<&DelegationControl>,
        ) -> io::Result<Vec<String>> {
            Ok(vec![format!("{sender} said: {body}")])
        }
    }

    fn registry_with(installed: bool) -> Registry {
        let mut registry = Registry::builtin();
        registry.register(Arc::new(Fake { installed })).unwrap();
        registry
    }

    #[test]
    fn a_registered_provider_gets_accounts_sessions_delegation_and_usage() -> io::Result<()> {
        let registry = registry_with(true);
        let root = tempfile::tempdir()?;

        // Shared account creation: stored with the provider and prepared by the adapter.
        let account = accounts::create_account(&registry, root.path(), &ID, "Fake one")?;
        assert_eq!(account.provider, ID);
        assert_eq!(
            fs::read_to_string(account.home.join("fake-profile"))?,
            "ready"
        );
        let stored = accounts::read_accounts(root.path())?;
        assert_eq!(stored[0].provider, ID);

        // Shared session start resolves the adapter from the account.
        let session = registry.start_session(SessionRequest {
            account: &stored[0],
            conversation: None,
            checkout: None,
            executable: Path::new("/opt/angelos"),
        })?;
        assert!(format!("{:?}", session.terminal()).contains("fake-cli"));
        assert!(session.prompt_input().is_none());
        assert!(session.turn_status() == TurnStatus::Idle);

        // Shared MCP delegation reaches the fake target through the contract.
        let target = mcp::capture_target_in(&registry, &stored[0])?;
        assert_eq!(target.conversation(), "fake-conversation");
        assert!(target.check_conversation(Some("other")).is_err());
        let reply = target.send("Ana", "hello", None)?;
        assert_eq!(reply, ["Ana said: hello"]);

        // Usage is routed through the same interface.
        let usage = registry.require(&ID, Capability::Usage)?.usage().unwrap();
        usage.refresh_open_session(&stored[0].home, true)?;

        // The Providers screen enumerates the adapter without knowing it.
        assert!(
            registry
                .adapters()
                .any(|adapter| adapter.name() == "Fake CLI")
        );
        assert_capabilities_are_honest(registry.resolve(&ID)?.as_ref());
        Ok(())
    }

    #[test]
    fn unsupported_features_of_the_fake_are_structured_and_do_not_affect_others() {
        let registry = registry_with(true);
        assert!(matches!(
            registry.require(&ID, Capability::ListConversations),
            Err(Unavailable::Unsupported { provider, capability: Capability::ListConversations, .. })
                if provider == ID
        ));
        // Built-in providers are untouched by the registration.
        assert!(registry.supports(&ProviderId::CODEX, Capability::Delegation));
        assert!(!registry.supports(&ProviderId::CLAUDE, Capability::Usage));
        assert!(!registry.supports(&ProviderId::CLAUDE, Capability::Delegation));
    }

    #[test]
    fn a_missing_cli_blocks_launch_with_a_setup_error_and_keeps_the_account() -> io::Result<()> {
        let registry = registry_with(false);
        let root = tempfile::tempdir()?;
        let account = accounts::create_account(&registry, root.path(), &ID, "Fake two")?;
        let error = registry
            .start_session(SessionRequest {
                account: &account,
                conversation: None,
                checkout: None,
                executable: Path::new("/opt/angelos"),
            })
            .err()
            .expect("the CLI is not installed");
        assert!(matches!(
            unavailable_in(&error),
            Some(Unavailable::CliMissing { provider, .. }) if provider == &ID
        ));
        assert!(matches!(
            registry.resolve(&ID).unwrap().detect(),
            Err(Unavailable::CliMissing { .. })
        ));
        assert_eq!(accounts::read_accounts(root.path())?.len(), 1);
        Ok(())
    }

    #[test]
    fn the_builtin_registry_does_not_know_the_fake_and_keeps_its_accounts() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let account = accounts::create_account(&registry_with(true), root.path(), &ID, "Kept")?;
        let builtin = Registry::builtin();
        assert!(matches!(
            builtin.resolve(&ID),
            Err(Unavailable::UnknownProvider(_))
        ));
        assert!(accounts::create_account(&builtin, root.path(), &ID, "Another").is_err());
        let reread = accounts::read_accounts(root.path())?;
        assert_eq!(reread.len(), 1);
        assert_eq!(reread[0].home, account.home);
        assert_eq!(reread[0].provider, ID);
        Ok(())
    }
}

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
    let error: io::Error = registry.require(&missing, Capability::Usage).err().unwrap().into();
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
            Capability::SignIn => adapter.login_command(Path::new("/x")).is_ok(),
            Capability::ListConversations => adapter
                .list_conversations(Path::new("/definitely/missing"), None)
                .as_ref()
                .map_or_else(|error| unavailable_in(error).is_none(), |_| true),
            // Launch-time resume has no separate interface to probe.
            Capability::ResumeConversation => continue,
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

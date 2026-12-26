use super::{model::*, targets};

#[test]
fn closed_sets_parse_only_protocol_spellings() {
    use strum::IntoEnumIterator;
    for role in Role::iter() {
        assert_eq!(role.to_string().parse::<Role>(), Ok(role));
    }
    assert!("Admin".parse::<Role>().is_err());
    assert!("operator".parse::<Role>().is_err());
    assert_eq!("heartbeat".parse::<AuditKind>(), Ok(AuditKind::Heartbeat));
    assert_eq!("edge_push".parse::<Mode>(), Ok(Mode::EdgePush));
    assert_eq!("draining".parse::<Lifecycle>(), Ok(Lifecycle::Draining));
    assert!("unknown".parse::<Lifecycle>().is_err());
    assert!("push".parse::<Mode>().is_err());
}
fn node() -> Node {
    let enrollment: Enrollment = serde_json::from_str(
        r#"{
        "node_id":"n01","server_id":"tw01","source_id":"disk-1",
        "name":"North",
        "region":"TW","mode":"edge_push",
        "weight":1,"public":true,"reason":"setup"
    }"#,
    )
    .unwrap();
    Node::new(&enrollment, None, 100).unwrap()
}
fn reason() -> Reason {
    "maintenance".to_string().try_into().unwrap()
}
#[test]
fn reject_invalid_identifiers_and_revisions() {
    for value in ["", "a b", "x/y", "a\n"] {
        assert!(NodeId::try_from(value.to_owned()).is_err());
    }
    assert!(Revision::try_from(-1).is_err());
    assert!(Fingerprint::try_from("A".repeat(64)).is_err());
    assert!(Instance::try_from("0".repeat(31)).is_err());
}
#[test]
fn reject_clock_regression_and_invalid_transition() {
    let mut n = node();
    let approve = Action::Approve(Approval {
        reason: reason(),
        source_verified: true,
    });
    assert!(n.change(&approve, 99).is_err());
    assert!(
        n.change(&Action::Drain(Note { reason: reason() }), 101)
            .is_err()
    );
    assert_eq!(n.revision, Revision(1));
    n.change(&approve, 101).unwrap();
    assert!(n.change(&approve, 102).is_err());
    assert_eq!(n.active_at, Some(101));
}
#[test]
fn discovery_is_scoped_and_independent_of_health() {
    let mut n = node();
    n.offline = true;
    let id = n.node_id.clone();
    let edge = |n: &Node| targets(std::slice::from_ref(n), Some(&id));
    assert!(edge(&n).is_empty());
    n.state = Lifecycle::Draining;
    assert_eq!(edge(&n).len(), 1);
    assert!(targets(std::slice::from_ref(&n), None).is_empty());
    n.endpoint = EndpointMode::CentralScrape {
        snapshot_addr: "10.24.0.1:9443".parse().unwrap(),
    };
    assert!(edge(&n).is_empty());
    assert_eq!(targets(&[n], None).len(), 1);
}

#[test]
fn push_tokens_are_node_scoped_and_not_certificates() {
    let id: NodeId = "node_id_with_under_scores".to_string().try_into().unwrap();
    let (token, fp) = PushToken::issue(&id).unwrap();
    let bytes = zeroize::Zeroizing::new(serde_json::to_string(&token).unwrap());
    let raw = bytes.trim_matches('"');
    let (subject, actual) = PushToken::identify(raw).unwrap();
    assert_eq!(subject, id);
    assert!(fp.matches(actual.as_str()));
    assert!(PushToken::identify(fp.as_str()).is_err());
    assert!(PushToken::identify(&raw[..raw.len() - 1]).is_err());
    assert!(!fp.matches(PushToken::issue(&id).unwrap().1.as_str()));
}
#[test]
fn only_scrape_accepts_an_address() {
    let addr = "10.24.0.1:9443".parse().unwrap();
    assert!(EndpointMode::parse(Mode::EdgePush, Some(addr)).is_err());
    assert!(EndpointMode::parse(Mode::CentralScrape, None).is_err());
    assert_eq!(
        EndpointMode::parse(Mode::CentralScrape, Some(addr))
            .unwrap()
            .address(),
        Some(addr)
    );
}

use super::*;
use strum::IntoEnumIterator;

#[test]
fn all_hosts_and_highest_semver_survive_later_peers() {
    let [mut first, mut second]: [Peer; 2] = serde_json::from_str(include_str!(
        "../../../../tests/fixtures/fc4e981/inputs.json"
    ))
    .unwrap();
    first.version = Version::new(3, 12, 0);
    second.version = Version::new(3, 2, 0);
    let mut input = BTreeMap::new();
    for site in Site::iter() {
        let name: &'static str = site.into();
        input.insert(
            name.to_owned(),
            Series {
                total: u64::MAX,
                ..Default::default()
            },
        );
    }
    input.insert("private.invalid".into(), Series::default());
    first.requests.hosts = input.into();
    let mut merge = Merge::default();
    merge.online(first);
    merge.online(second);
    let data = merge.finish(98765);
    assert_eq!(data.last_updated, 98765);
    assert_eq!(data.version, "3.12.0");
    let hosts = data.requests.hosts.unwrap();
    assert_eq!(hosts.len(), 6);
    assert!(!hosts.contains_key(&Site::Other));
    assert_eq!(hosts[&Site::V1].total, u128::from(u64::MAX) + 2000);
}

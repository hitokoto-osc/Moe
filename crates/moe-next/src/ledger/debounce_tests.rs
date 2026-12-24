use super::*;
#[test]
fn silence_and_age_are_independent_and_replaced_keys_do_not_grow() {
    let mut pending = Pending::default();
    let row = Hour {
        node: "n01".to_owned().try_into().unwrap(),
        site: crate::collector::Site::Other,
        hour: HOUR,
        delta: 1,
        expected: HOUR,
        observed: HOUR,
        resets: 0,
        complete: true,
    };
    let t = Instant::now();
    pending.insert(row.clone(), t);
    assert_eq!(pending.deadline(), Some(t + Duration::from_secs(5)));
    for i in 1..59 {
        pending.insert(row.clone(), t + Duration::from_secs(i));
    }
    assert_eq!(pending.rows.len(), 1);
    assert_eq!(pending.deadline(), Some(t + Duration::from_secs(60)));
}

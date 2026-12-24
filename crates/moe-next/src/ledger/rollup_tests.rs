use super::*;

#[test]
fn counters_use_exact_endpoints_and_reject_missing_coverage() {
    let mut points = BTreeMap::from([(1000, 72), (16000, 75), (31000, 82), (46000, 83)]);
    assert_eq!(
        increments(&points, 0, 60000, Some((70, 84))).unwrap(),
        (14, 60, 0)
    );
    points.remove(&16000);
    points.remove(&31000);
    assert_eq!(
        increments(&points, 0, 60000, Some((70, 84))).unwrap(),
        (14, 15, 0)
    );
}

#[test]
fn a_reset_is_a_new_segment_and_not_a_negative_delta() {
    let points = BTreeMap::from([(15000, 75), (30000, 2), (45000, 3)]);
    assert_eq!(
        increments(&points, 0, 60000, Some((70, 5))).unwrap(),
        (10, 60, 1)
    );
}

#[test]
fn empty_samples_cannot_prove_an_hour() {
    assert_eq!(
        increments(&BTreeMap::new(), 0, 3600000, Some((70, 84))).unwrap(),
        (14, 0, 0)
    );
}

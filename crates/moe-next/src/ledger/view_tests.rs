use super::*;

#[test]
fn shanghai_summer_time_sets_historical_day_and_month_boundaries() {
    // In July 1988 Shanghai observed UTC+9. Midnight was 15:00 UTC.
    let midnight = chrono::Utc
        .with_ymd_and_hms(1988, 6, 30, 15, 0, 0)
        .unwrap()
        .timestamp();
    for grain in [Grain::Day, Grain::Month] {
        let q = Query {
            from: Some(midnight - HOUR),
            to: Some(midnight + HOUR),
            grain,
            ..Default::default()
        };
        assert_eq!(
            q.windows().unwrap(),
            vec![(midnight - HOUR, midnight), (midnight, midnight + HOUR)]
        );
    }
}

#[test]
fn shanghai_boundaries_are_clipped_and_point_count_is_bounded() {
    let t = Shanghai
        .with_ymd_and_hms(2024, 2, 29, 23, 0, 0)
        .unwrap()
        .timestamp();
    for grain in [Grain::Day, Grain::Month] {
        let q = Query {
            from: Some(t),
            to: Some(t + 2 * HOUR),
            grain,
            ..Default::default()
        };
        assert_eq!(
            q.windows().unwrap(),
            vec![(t, t + HOUR), (t + HOUR, t + 2 * HOUR)]
        );
    }
    let mut q = Query {
        from: Some(t),
        to: Some(t + 744 * HOUR),
        ..Default::default()
    };
    assert_eq!(q.windows().unwrap().len(), 744);
    q.to = Some(t + 745 * HOUR);
    assert!(q.windows().is_err());
}
#[test]
fn wrong_generation_and_regression_fail_closed() {
    let old = State {
        generation: 2,
        sealed_before: 2 * HOUR,
        manifest_hash: crate::registry::model::Fingerprint::hash(b"manifest"),
        totals: Totals::zero(),
    };
    let mut next = old.clone();
    next.totals.add(crate::collector::Site::Other, 7).unwrap();
    assert!(next.dominates(&old).is_err());
    next.generation += 1;
    assert!(next.dominates(&old).is_ok());
    assert!(old.dominates(&next).is_err());
}

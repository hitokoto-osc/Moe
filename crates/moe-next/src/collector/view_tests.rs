use super::*;

#[test]
fn expired_and_superseded_rounds_are_cache_misses() {
    let (publish, changes) = watch::channel(0);
    let view = View {
        slot: Arc::default(),
        changes,
    };
    let store = |expires| {
        view.slot.store(Some(Arc::new(Published {
            epoch: 0,
            expires,
            data: Arc::default(),
        })))
    };
    assert!(view.read().is_none());
    store(Instant::now());
    assert!(view.read().is_none());
    store(Instant::now() + Duration::from_secs(1800));
    assert!(view.read().is_some());
    publish.send_replace(1);
    assert!(view.read().is_none());
    store(Instant::now() + Duration::from_secs(1800));
    assert!(view.read().is_none());
}

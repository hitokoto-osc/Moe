use super::*;

fn sample(seq: i64) -> Sample {
    let counts = || Counts {
        all: 12,
        sites: BTreeMap::from([(Site::Other, 12)]),
    };
    Sample {
        instance_id: "0".repeat(32).try_into().unwrap(),
        generation: 1,
        sample_seq: seq,
        sampled_at_s: seq * 3600,
        lifetime: counts(),
        process: counts(),
        pending_import: false,
    }
}
fn receipt() -> Durable {
    Durable {
        generation: 1,
        sequence: 3,
        through_sample_seq: 13,
        last_second: 13 * 3600,
    }
}

#[test]
fn bounded_history_rejects_reordering_and_unconfirmed_hours() {
    let latest = sample(13);
    let valid = |anchors: &[Anchor]| latest.confirms(receipt(), anchors, latest.sampled_at_s);
    let mut anchors: Vec<_> = (1..=13)
        .map(|seq| Anchor {
            sample: sample(seq),
            durable: receipt(),
        })
        .collect();
    assert!(!valid(&anchors));
    anchors.pop();
    assert!(valid(&anchors));
    anchors.swap(1, 2);
    assert!(!valid(&anchors));
    anchors.swap(1, 2);
    anchors[0].sample.sampled_at_s += 1;
    assert!(!valid(&anchors));
    anchors[0].sample = sample(1);
    anchors[0].durable.generation = 2;
    assert!(!valid(&anchors));
    anchors[0].durable = Durable {
        sequence: 0,
        ..receipt()
    };
    assert!(!valid(&anchors));
    anchors[0].durable = receipt();
    anchors[0].sample.instance_id = "1".repeat(32).try_into().unwrap();
    assert!(!valid(&anchors));
    anchors[0].sample = sample(1);
    anchors[0].sample.process.all = 1;
    assert!(!valid(&anchors));
}

#[test]
fn a_historical_batch_needs_its_own_receipt() {
    let mut latest = sample(13);
    latest.generation = 2;
    let head = Durable {
        generation: 2,
        ..receipt()
    };
    let valid = |anchor| latest.confirms(head, &[anchor], latest.sampled_at_s);
    let check = |durable| {
        valid(Anchor {
            sample: sample(12),
            durable,
        })
    };
    assert!(check(receipt()));
    assert!(!check(head));
    assert!(!check(Durable {
        through_sample_seq: 11,
        ..receipt()
    }));
    assert!(!check(Durable {
        last_second: 11 * 3600,
        ..receipt()
    }));
    assert!(!latest.confirms(head, &[], latest.sampled_at_s + 91));
}

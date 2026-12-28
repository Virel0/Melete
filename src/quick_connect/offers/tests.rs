use super::*;

const HOME: &str = "192.168.1.10";

fn asked(store: &QuickConnect, address: &str, now: Instant) -> Started {
    store.start_at("Phone", address, now).unwrap().unwrap()
}

fn codes(store: &QuickConnect, user: i64, now: Instant) -> Vec<String> {
    let waiting = store.waiting_at(user, now).into_iter();
    waiting.map(|w| w.code).collect()
}

#[test]
fn a_device_is_shown_to_whom_it_names_and_approved_without_typing() {
    let store = QuickConnect::default();
    let t0 = Instant::now();
    let started = asked(&store, HOME, t0);
    assert!(store.waiting_at(7, t0).is_empty(), "it named nobody");
    store.offer_at(&started.code, 7, t0);
    let shown = store.waiting_at(7, t0);
    assert_eq!(shown.len(), 1);
    assert_eq!(
        (&shown[0].code, shown[0].address.as_str()),
        (&started.code, HOME)
    );
    assert_eq!(shown[0].expires_at - shown[0].asked_at, 300);
    assert!(store.waiting_at(8, t0).is_empty(), "nobody else sees it");
    assert_eq!(store.approve(&started.code, 8), None, "or approves it");
    assert_eq!(store.approve_at(&started.code, 7, t0), Some("Phone".into()));
    assert!(store.waiting_at(7, t0).is_empty(), "it waits no more");
    assert!(matches!(
        store.poll_at(&started.secret, t0),
        Poll::Approved { user_id: 7, .. }
    ));
}

#[test]
fn a_device_runs_out_of_the_list_with_its_code() {
    let store = QuickConnect::default();
    let t0 = Instant::now();
    let started = asked(&store, HOME, t0);
    store.offer_at(&started.code, 7, t0);
    assert!(store.waiting_at(7, t0 + LIFETIME).is_empty());
    assert_eq!(store.refuse_at(&started.code, 7, t0 + LIFETIME), None);
}

#[test]
fn refusing_one_silences_its_address_for_an_hour() {
    let store = QuickConnect::default();
    let t0 = Instant::now();
    let started = asked(&store, HOME, t0);
    store.offer_at(&started.code, 7, t0);
    assert_eq!(
        store.refuse_at(&started.code, 8, t0),
        None,
        "only whom it's shown to"
    );
    assert_eq!(store.refuse_at(&started.code, 7, t0), Some("Phone".into()));
    assert_eq!(store.poll_at(&started.secret, t0), Poll::Unknown);

    let again = asked(&store, HOME, t0);
    store.offer_at(&again.code, 7, t0);
    assert!(store.waiting_at(7, t0).is_empty(), "silenced");
    // Its code still works, typed; and others are still shown devices from there.
    assert!(store.lookup_at(&again.code, 7, t0).is_ok());
    let theirs = asked(&store, HOME, t0);
    store.offer_at(&theirs.code, 8, t0);
    assert_eq!(codes(&store, 8, t0), [theirs.code]);
    let elsewhere = asked(&store, "192.168.1.11", t0);
    store.offer_at(&elsewhere.code, 7, t0);
    assert_eq!(codes(&store, 7, t0), [elsewhere.code]);

    let later = t0 + SILENCED;
    let after = asked(&store, HOME, later);
    store.offer_at(&after.code, 7, later);
    assert_eq!(codes(&store, 7, later), [after.code]);
}

#[test]
fn only_a_few_are_shown_at_once_newest_first() {
    let store = QuickConnect::default();
    let t0 = Instant::now();
    let mut all = Vec::new();
    for n in 0..MAX_OFFERED + 1 {
        let now = t0 + Duration::from_secs(n as u64);
        let started = asked(&store, &format!("192.168.1.{}", n + 1), now);
        store.offer_at(&started.code, 7, now);
        all.push(started.code);
    }
    all.truncate(MAX_OFFERED);
    all.reverse();
    assert_eq!(codes(&store, 7, t0 + Duration::from_secs(9)), all);
}

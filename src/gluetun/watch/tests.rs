use super::*;

fn up(country: &str, port: Option<u16>) -> Result<State, Trouble> {
    Ok(State {
        running: true,
        public_ip: Some("203.0.113.7".into()),
        country: Some(country.into()),
        forwarded_port: port,
    })
}

fn no_address(running: bool) -> Result<State, Trouble> {
    Ok(State {
        running,
        public_ip: None,
        country: None,
        forwarded_port: None,
    })
}

fn silent() -> Result<State, Trouble> {
    Err(Trouble::Unreachable("it timed out".into()))
}

fn codes(watched: &Watched, now: i64) -> Vec<&'static str> {
    watched.findings(now).iter().map(|f| f.code).collect()
}

#[test]
fn it_counts_as_down_after_three_checks_and_is_told_once_each_way() {
    for wrong in [
        silent as fn() -> _,
        || no_address(false),
        || no_address(true),
    ] {
        let mut watched = Watched::default();
        assert_eq!(watched.take(up("Sweden", None), 0), None);
        assert_eq!(watched.take(wrong(), 100), None);
        assert_eq!(watched.take(wrong(), 200), None);
        assert!(watched.findings(200).is_empty());
        assert!(matches!(
            watched.take(wrong(), 300),
            Some(Change::Down { .. })
        ));
        assert_eq!(watched.take(wrong(), 400), None);
        assert_eq!(codes(&watched, 700), ["vpn_down"]);
        let said = &watched.findings(700)[0];
        assert_eq!(said.level, Level::Problem);
        assert!(said.message.contains("10 min"), "{}", said.message);
        assert_eq!(
            watched.take(up("Sweden", None), 800),
            Some(Change::Back { since: 100 })
        );
        assert!(watched.findings(800).is_empty());
    }
}

#[test]
fn a_short_break_says_nothing() {
    let mut watched = Watched::default();
    for (i, found) in [
        silent(),
        silent(),
        up("Sweden", None),
        silent(),
        silent(),
        up("Sweden", None),
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(watched.take(found, i as i64), None);
    }
    assert!(watched.findings(10).is_empty());
}

#[test]
fn one_stopped_from_melete_is_left_alone_until_its_started() {
    let mut watched = Watched::default();
    watched.take(up("Sweden", Some(5)), 0);
    watched.steered(true);
    for now in 1..9 {
        assert_eq!(watched.take(no_address(false), now), None);
    }
    assert!(watched.findings(9).is_empty());
    // Its control server going away is still news.
    let told: Vec<_> = (9..13)
        .filter_map(|now| watched.take(silent(), now))
        .collect();
    assert!(matches!(told[..], [Change::Down { .. }]), "{told:?}");
    // Started again and stopped by something else, it counts.
    watched.steered(false);
    let told: Vec<_> = (20..24)
        .filter_map(|now| watched.take(no_address(false), now))
        .collect();
    assert!(matches!(told[..], [Change::Down { .. }]), "{told:?}");
}

#[test]
fn a_tunnel_that_never_told_its_address_isnt_down() {
    let mut watched = Watched::default();
    assert!((0..9).all(|now| watched.take(no_address(true), now).is_none()));
}

#[test]
fn another_country_and_a_lost_port_are_notes() {
    let mut watched = Watched::default();
    watched.take(up("Sweden", Some(5)), 0);
    watched.take(up("Norway", None), 60);
    assert_eq!(codes(&watched, 60), ["vpn_moved"]);
    assert_eq!(watched.findings(60)[0].level, Level::Note);
    assert!(
        watched.findings(60)[0]
            .message
            .contains("in Norway now; it was Sweden")
    );
    watched.take(up("Norway", None), 120);
    watched.take(up("Norway", None), 180);
    assert_eq!(codes(&watched, 180), ["vpn_moved", "vpn_port_gone"]);
    assert_eq!(codes(&watched, 60 + MOVED_FOR), ["vpn_port_gone"]);
    watched.take(up("Norway", Some(9)), 240);
    assert_eq!(codes(&watched, 60 + MOVED_FOR), Vec::<&str>::new());
    // An admin's own restart may well come out somewhere else.
    watched.steered(false);
    watched.take(up("Iceland", None), 300);
    assert!(watched.findings(300).is_empty());
}

#[test]
fn an_alert_never_holds_the_address() {
    let mut watched = Watched::default();
    watched.take(up("Sweden", Some(51413)), 0);
    let told: Vec<_> = (1..4)
        .filter_map(|now| watched.take(silent(), now))
        .collect();
    for change in told.iter().chain([&Change::Back { since: 1 }]) {
        let alert = crate::alerts::Alert::vpn(change, 600);
        let said = format!("{} {}", alert.title, alert.message);
        assert!(
            !said.contains("203.0.113.7") && !said.contains("51413"),
            "{said}"
        );
    }
}

/// Everything the loop does, against the stand-in: nothing without the VPN set up, then only
/// its control server asked.
#[tokio::test]
async fn it_asks_gluetun_as_the_settings_stand() {
    let pool = crate::db::open_in_memory().await;
    let known = Mutex::new(Watched::default());
    let trouble = || known.lock().unwrap().latest.clone().unwrap().1;
    assert_eq!(check(&pool, &known).await.unwrap(), None);
    assert_eq!(known.lock().unwrap().latest, None);
    let (base, fake) = super::super::testing::start().await;
    for (name, value) in [
        ("MELETE_VPN_URL", base.as_str()),
        ("MELETE_VPN_KEY", super::super::testing::KEY),
    ] {
        sqlx::query("INSERT INTO settings (name, value, updated_at) VALUES (?, ?, 0)")
            .bind(name)
            .bind(value)
            .execute(&pool)
            .await
            .unwrap();
    }
    assert_eq!(check(&pool, &known).await.unwrap(), None);
    assert_eq!(trouble(), None);
    fake.lock().unwrap().running = false;
    assert_eq!(check(&pool, &known).await.unwrap(), None);
    assert_eq!(trouble().unwrap(), "It's stopped.");
    sqlx::query("DELETE FROM settings")
        .execute(&pool)
        .await
        .unwrap();
    check(&pool, &known).await.unwrap();
    assert_eq!(known.lock().unwrap().latest, None);
}

#[test]
fn coming_out_at_home_is_told_at_once() {
    let mut watched = Watched {
        household: vec!["203.0.113.7".parse().unwrap()],
        ..Watched::default()
    };
    let told = watched.take(up("Sweden", None), 0);
    assert!(
        matches!(
            told,
            Some(Change::Down {
                how: How::Exposed,
                ..
            })
        ),
        "{told:?}"
    );
    assert_eq!(watched.take(up("Sweden", None), 100), None);
    let said = &watched.findings(100)[0];
    assert_eq!(said.code, "vpn_down");
    assert!(
        said.message.contains("Stop what uses it"),
        "{}",
        said.message
    );
    assert!(!said.message.contains("nothing goes direct"));
    // Restarted, it's compared again, and one that comes out elsewhere is fine.
    watched.steered(false);
    assert!(watched.take(up("Sweden", None), 200).is_some());
    watched.household = vec!["198.51.100.20".parse().unwrap()];
    assert_eq!(
        watched.take(up("Sweden", None), 300),
        Some(Change::Back { since: 200 })
    );
}

#[test]
fn slskd_waiting_for_an_address_the_tunnel_never_had_is_told_of() {
    // Without slskd waiting for it, a tunnel that never had one may be set not to look it up.
    let mut watched = Watched::default();
    for now in 0..6 {
        assert_eq!(watched.take(no_address(true), now * 100), None);
    }
    assert!(watched.no_address && watched.findings(600).is_empty());
    // slskd is away or signed out meanwhile.
    watched.slskd_waits = true;
    assert_eq!(watched.take(no_address(true), 600), None);
    assert_eq!(watched.take(no_address(true), 700), None);
    let told = watched.take(no_address(true), 800).unwrap();
    let Change::Down { why, how } = &told else {
        panic!("{told:?}")
    };
    assert_eq!(*how, How::NoAddress);
    assert_eq!(
        why,
        "slskd is waiting for the VPN: Gluetun is running but doesn't know its public address. Restart the VPN."
    );
    let alert = crate::alerts::Alert::vpn(&told, 800);
    assert_eq!(alert.title, "Soulseek is waiting for the VPN");
    assert!(alert.message.contains("Restart the VPN."));
    assert!(watched.findings(900)[0].message.contains(SLSKD_WAITS));
    // Restarted, and it knows its address: back.
    assert_eq!(
        watched.take(up("Sweden", None), 1000),
        Some(Change::Back { since: 600 })
    );
    assert!(!watched.no_address);
}

#[tokio::test]
async fn slskd_is_away_when_it_doesnt_answer_or_isnt_signed_in() {
    assert!(!slskd_away(None).await.unwrap());
    let (_, seen) = crate::slskd::testing::start(serde_json::json!([]), 1).await;
    let at = |url: String, key: &str| crate::config::Slskd {
        url,
        api_key: crate::config::Secret::for_tests(key),
        downloads: None,
    };
    let base = seen.lock().unwrap().base.clone();
    let slskd = at(base.clone(), crate::slskd::testing::KEY);
    assert!(!slskd_away(Some(&slskd)).await.unwrap());
    seen.lock().unwrap().signed_out = true;
    assert!(slskd_away(Some(&slskd)).await.unwrap());
    // One that turns the key away is up.
    assert!(!slskd_away(Some(&at(base, "wrong"))).await.unwrap());
    // Nothing listens there.
    let nobody = at("http://127.0.0.1:1".into(), crate::slskd::testing::KEY);
    assert!(slskd_away(Some(&nobody)).await.unwrap());
}

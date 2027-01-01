use super::*;
use crate::diagnostics_settings::QUALITY_KEY;
use serde_json::json;

#[test]
fn only_matching_settings_activate_counters_and_a_changed_notice_stops_them() {
    for doc in [
        json!({}),
        json!({"perf_telemetry":true}),
        json!({(QUALITY_KEY):true}),
        json!({(QUALITY_KEY):{"default_on":true,"enabled":true,"notice":"one","epoch":2}}),
        json!({(QUALITY_KEY):{"default_on":true,"notice":"one","epoch":0}}),
        json!({(QUALITY_KEY):{"default_on":true,"notice":"one","epoch":"4"}}),
    ] {
        assert_eq!(Sharing::read(&doc, Some("one")), Sharing::Inactive);
    }
    let doc = json!({(QUALITY_KEY):{"notice":"one","enabled":true,"epoch":42}});
    assert_eq!(Sharing::read(&doc, Some("one")), Sharing::Enabled(42));
    assert_eq!(Sharing::read(&doc, Some("two")), Sharing::Inactive);
    assert_eq!(Sharing::read(&doc, None), Sharing::Inactive);
    assert_eq!(
        Sharing::read(&json!({(QUALITY_KEY):{"enabled":false}}), Some("two")),
        Sharing::Declined
    );
    for saved in [
        json!(false),
        json!({"enabled":false,"default_on":true,"notice":"one","epoch":2}),
    ] {
        assert_eq!(
            Sharing::read(&json!({(QUALITY_KEY):saved}), Some("one")),
            Sharing::Declined
        );
    }
    assert!(notice().is_none());
}

#[test]
fn report_contains_only_known_counts_and_resets_on_withdrawal() {
    let home = crate::selection_tests::TestHome::new();
    let mut reporter = Reporter::new(&home.0);
    let before = Instant::now();
    reporter.import("暗黑核", before, ImportOutcome::Read);
    reporter.overlay_error(true);
    assert!(reporter.counts.0.is_empty());
    reporter.switch(5);
    reporter.import(
        "暗黑核",
        before - Duration::from_secs(1),
        ImportOutcome::Read,
    );
    reporter.import("unknown", Instant::now(), ImportOutcome::Read);
    reporter.import("Maxroll", Instant::now(), ImportOutcome::Timeout);
    let row = Quality {
        epoch: 5,
        fresh: 120,
        grab_lt4: 120,
        ocr_fast: 3,
        ..Default::default()
    };
    reporter.observe(InstanceId(7), row);
    reporter.observe(InstanceId(7), row);
    reporter.observe(
        InstanceId(7),
        Quality {
            fresh: 150,
            grab_lt4: 150,
            ..row
        },
    );
    reporter.observe(
        InstanceId(7),
        Quality {
            epoch: 4,
            fresh: 400,
            ..row
        },
    );
    reporter.observe(InstanceId(7), Quality { fresh: 110, ..row });
    reporter.observe(
        InstanceId(8),
        Quality {
            fresh: 12,
            grab_lt4: 12,
            ..row
        },
    );
    let body = reporter.counts.encode("v1.2.3", "portable", 21000).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        json!({
            "schema":2,"day":21000,"version":"v1.2.3","channel":"portable","counts":{
                "sessions":1,"maxroll_failed":1,"import_timeout":1,"fresh":162,"grab_lt4":162,"ocr_fast":6
            }
        })
    );
    reporter.configure(Sharing::Declined);
    assert!(reporter
        .counts
        .encode("v1.2.3", "portable", 21000)
        .is_none());
    reporter.switch(6);
    reporter.observe(InstanceId(8), row);
    assert_eq!(reporter.counts.0.len(), 1);
    assert_eq!(reporter.counts.0.get("sessions"), Some(&1));
}

#[test]
fn an_update_result_belongs_only_to_its_original_epoch() {
    let home = crate::selection_tests::TestHome::new();
    let mut reporter = Reporter::new(&home.0);
    reporter.begin_update(false);
    reporter.switch(1);
    reporter.update(&json!({"state":"available"}));
    reporter.begin_update(false);
    reporter.switch(0);
    reporter.switch(2);
    reporter.update(&json!({"state":"error"}));
    assert_eq!(reporter.counts.0.len(), 1);
    reporter.begin_update(false);
    reporter.update(&json!({"state":"progress"}));
    reporter.update(&json!({"state":"current"}));
    reporter.update(&json!({"state":"error"}));
    assert_eq!(reporter.counts.0.get("update_ok"), Some(&1));
    assert!(!reporter.counts.0.contains_key("update_failed"));
    reporter.begin_update(false);
    reporter.update(&json!({"state":"progress","offline":true}));
    reporter.update(&json!({"state":"error","offline":true}));
    assert!(!reporter.counts.0.contains_key("update_failed"));
    reporter.begin_update(false);
    reporter.update(&json!({"state":"restart"}));
    assert_eq!(reporter.counts.0.get("update_ok"), Some(&1));
}

#[test]
fn each_counter_saturates_at_the_receivers_limit() {
    let mut counts = Counts::default();
    counts.add("private", 1);
    assert!(counts.0.is_empty());
    for (key, limit) in [
        ("sessions", 1),
        ("update_failed", 100),
        ("overlay_error", 100),
        ("maxroll_ok", 500),
        ("ocr_error", 100_000),
        ("fresh", 1_000_000),
    ] {
        counts.add(key, 1);
        counts.add(key, u32::MAX);
        assert_eq!(counts.0.get(key), Some(&limit));
    }
}

#[test]
fn fixed_https_destination_requires_a_complete_notice_and_stable_version() {
    let mut data = json!({"host":"metrics.example.invalid","recipient":"example",
        "region":"test", "privacy":"https://example.invalid/privacy","revision":"1","channel":"portable","schema":2});
    let service = parse_notice(&data.to_string(), "v1.2.3").unwrap();
    assert_eq!(transport::send(&service, b"{}", || false), None);
    data["schema"] = json!(1);
    assert!(parse_notice(&data.to_string(), "v1.2.3").is_none());
    data["schema"] = json!(2);
    for v in [
        "",
        "dev",
        "v01.2.3",
        "v1.2.65536",
        "v1.2.3-rc.1",
        "v1.2.3.4",
    ] {
        assert!(parse_notice(&data.to_string(), v).is_none());
    }
    for host in [
        "",
        "127.0.0.1",
        "example.com/path",
        "example.com:443",
        "a@example.com",
        "localhost",
    ] {
        data["host"] = json!(host);
        assert!(parse_notice(&data.to_string(), "v1.2.3").is_none());
    }
    data["host"] = json!("metrics.example.invalid");
    for privacy in [
        "file:///invalid",
        "https://example.invalid/\0extra",
        " https://example.invalid/privacy",
        "https://example.invalid\\privacy",
        "https://a@example.invalid/privacy",
    ] {
        data["privacy"] = json!(privacy);
        assert!(parse_notice(&data.to_string(), "v1.2.3").is_none());
    }
}

#[test]
fn every_catalog_key_fits_a_single_report_and_unknown_attributes_never_leave() {
    let mut counts = Counts::default();
    for (k, max) in limits() {
        counts.add(k, *max);
    }
    let bytes = counts
        .encode("v65535.65535.65535", "portable", 22_000)
        .unwrap();
    assert!(bytes.len() <= MAX_BODY);
    let home = crate::selection_tests::TestHome::new();
    let mut q = Reporter::new(&home.0);
    q.switch(99);
    q.guide(
        &json!({"class":"Rogue","profile":"private","title":"hidden"}),
        true,
    );
    q.guide(&json!({"class":"unexpected role","id":"private"}), false);
    q.import("private", Instant::now(), ImportOutcome::Data);
    q.action("arbitrary");
    q.observe(
        InstanceId(42),
        Quality {
            epoch: 99,
            show_paragon: 2,
            foreground_seconds: 10,
            input_controller: 10,
            height_1440: 10,
            aspect_standard: 10,
            ..Default::default()
        },
    );
    q.observe(
        InstanceId(42),
        Quality {
            epoch: 99,
            show_paragon: 2,
            ..Default::default()
        },
    );
    q.running = Duration::from_secs(301);
    q.ending();
    assert_eq!(q.counts.0["class_rogue"], 1);
    assert_eq!(q.counts.0["class_unknown"], 1);
    assert_eq!(q.counts.0["duration_5_30"], 1);
    assert_eq!(q.counts.0["end_shown"], 1);
    assert_eq!(q.counts.0["show_paragon"], 2);
    let text = String::from_utf8(q.counts.encode("v1.2.3", "portable", 21_003).unwrap()).unwrap();
    for private in [
        "epoch",
        "private",
        "arbitrary",
        "unexpected role",
        "hidden",
        "profile",
        "session_id",
    ] {
        assert!(!text.contains(private));
    }
}

#[test]
fn update_retries_and_known_failures_do_not_inflate_successful_checks() {
    let home = crate::selection_tests::TestHome::new();
    let mut q = Reporter::new(&home.0);
    q.switch(9);
    q.begin_update(true);
    q.update(&json!({"state":"progress","message":"retry","switching":true}));
    q.update(&json!({"state":"error","code":"limited"}));
    q.update(&json!({"state":"restart"}));
    assert_eq!(q.counts.0["fail_limited"], 1);
    assert_eq!(q.counts.0["update_mirror"], 1);
    assert_eq!(q.counts.0["update_install_error"], 1);
    assert!(!q.counts.0.contains_key("update_ready"));
    q.begin_update(true);
    q.update(&json!({"state":"restart"}));
    assert_eq!(q.counts.0["update_ready"], 1);
    assert!(!q.counts.0.contains_key("update_ok"));
    q.begin_update(false);
    q.update(&json!({"state":"error","code":"untrusted error text"}));
    assert_eq!(q.counts.0["fail_other"], 1);
    assert_eq!(q.counts.0["update_check_error"], 1);
    assert_eq!(q.counts.0["update_failed"], 2);
    q.switch(0);
    q.receive(Receipt {
        epoch: 9,
        day: Some(21_000),
        status: Some(204),
    });
    assert!(q.counts.0.is_empty());
}

#[test]
fn stale_days_are_not_credited_to_today_and_long_suspends_are_excluded() {
    let home = crate::selection_tests::TestHome::new();
    let mut q = Reporter::new(&home.0);
    q.switch(5);
    q.day -= 2;
    q.tick(q.last_tick + Duration::from_secs(2));
    q.tick(q.last_tick + Duration::from_secs(600));
    assert_eq!(q.running.as_secs(), 2);
    q.rollover();
    assert_eq!(q.counts.0["discarded_day"], 1);
    assert!(!q.counts.0.contains_key("sessions"));
    assert!(!q.active);
    q.action("core_edit");
    assert!(q.active);
    q.configure(Sharing::Declined);
    assert!(q.counts.0.is_empty());
    let file = home.0.join("quality-activity.json");
    std::fs::write(&file, b"old").unwrap();
    q.configure(Sharing::Declined);
    assert!(!file.exists());
}

// The Worker and the offline dashboard consume this exact Rust-encoded fixture.
#[test]
fn operations_contract_matches_the_receiver_fixture() {
    let home = crate::selection_tests::TestHome::new();
    let mut q = Reporter::new(&home.0);
    q.switch(11);
    q.journal = activity::Activity::start(&q.settings, 11, &mut q.counts);
    q.action("initial_empty");
    q.import("Maxroll", Instant::now(), ImportOutcome::Read);
    q.action("preview_open");
    q.action("preview_apply");
    q.guide(&json!({"class":"Rogue","title":"private"}), false);
    q.action("tab_boards");
    let sample = Quality {
        epoch: 11,
        show_paragon: 3,
        foreground_seconds: 60,
        shown_seconds: 15,
        input_controller: 50,
        input_unknown: 10,
        height_1440: 60,
        aspect_standard: 60,
        fresh: 5,
        grab_lt4: 4,
        grab_16_33: 1,
        ocr_fast: 2,
        ocr_error: 1,
        ..Default::default()
    };
    q.observe(InstanceId(5), sample);
    q.observe(InstanceId(5), sample);
    q.begin_update(false);
    q.update(&json!({"state":"error","code":"timeout"}));
    q.overlay_error(false);
    q.running = Duration::from_secs(315);
    q.last_tick = Instant::now();
    q.ending();
    assert!(q.journal.reserve(21_003, &mut q.counts));
    let body = q.counts.encode("v1.2.3", "portable", 21_003).unwrap();
    let expected: serde_json::Value =
        serde_json::from_str(include_str!("../../../../test/fixtures/operations-v2.json")).unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        expected
    );
    let (tx, rx) = mpsc::sync_channel(1);
    q.sending = Some(rx);
    q.configure(Sharing::Declined);
    assert!(tx
        .send(Receipt {
            epoch: 11,
            status: Some(204),
            day: Some(21_003)
        })
        .is_err());
    assert!(!home.0.join("quality-activity.json").exists());
    assert!(q.counts.0.is_empty());
}

// Run explicitly before packaging a portable release with an embedded notice.
// Reuse the real parser, and never print the environment value to the build log.
#[test]
fn portable_release_notice_matches_runtime() {
    let Some(raw) = std::env::var_os("HONGHUD_QUALITY_NOTICE") else {
        return;
    };
    if raw.is_empty() {
        return;
    }
    let version = std::env::var("HONGHUD_PREFLIGHT_VERSION").unwrap_or_default();
    if version.is_empty() {
        // Normal local tests may inherit a notice without packaging anything.
        return;
    }
    let notice = raw.to_str().and_then(|text| parse_notice(text, &version));
    assert!(
        notice.is_some_and(|n| n.channel == "portable"),
        "Invalid portable QUALITY_NOTICE or release version. See docs/quality.md."
    );
}

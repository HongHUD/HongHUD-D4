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
    for saved in [json!(false), json!({"enabled":false,"default_on":true,"notice":"one","epoch":2})] {
        assert_eq!(Sharing::read(&json!({(QUALITY_KEY):saved}), Some("one")), Sharing::Declined);
    }
    assert!(notice().is_none());
}

#[test]
fn report_contains_only_known_counts_and_resets_on_withdrawal() {
    let mut reporter = Reporter::new(Path::new("."), Sharing::Inactive);
    let before = Instant::now();
    reporter.import("暗黑核", before, true);
    reporter.overlay_error();
    assert!(reporter.counts.0.is_empty());
    reporter.switch(5);
    reporter.import("暗黑核", before - Duration::from_secs(1), true);
    reporter.import("unknown", Instant::now(), true);
    reporter.import("Maxroll", Instant::now(), false);
    let row = Quality {
        epoch: 5,
        fresh: 120,
        ocr_fast: 3,
        ..Default::default()
    };
    reporter.observe(InstanceId(7), row);
    reporter.observe(InstanceId(7), row);
    reporter.observe(InstanceId(7), Quality { fresh: 150, ..row });
    reporter.observe(
        InstanceId(7),
        Quality {
            epoch: 4,
            fresh: 400,
            ..row
        },
    );
    reporter.observe(InstanceId(7), Quality { fresh: 110, ..row });
    reporter.observe(InstanceId(8), Quality { fresh: 12, ..row });
    let body = reporter.counts.encode("v1.2.3", "portable").unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        json!({
            "schema":1,"version":"v1.2.3","channel":"portable","counts":{
                "sessions":1,"maxroll_failed":1,"fresh":162,"ocr_fast":6
            }
        })
    );
    reporter.configure(Sharing::Declined);
    assert!(reporter.counts.encode("v1.2.3", "portable").is_none());
    reporter.switch(6);
    reporter.observe(InstanceId(8), row);
    assert_eq!(reporter.counts.0.len(), 1);
    assert_eq!(reporter.counts.0.get("sessions"), Some(&1));
}

#[test]
fn an_update_result_belongs_only_to_its_original_epoch() {
    let mut reporter = Reporter::new(Path::new("."), Sharing::Inactive);
    reporter.begin_update();
    reporter.switch(1);
    reporter.update("available", false);
    reporter.begin_update();
    reporter.switch(0);
    reporter.switch(2);
    reporter.update("error", false);
    assert_eq!(reporter.counts.0.len(), 1);
    reporter.begin_update();
    reporter.update("progress", false);
    reporter.update("current", false);
    reporter.update("error", false);
    assert_eq!(reporter.counts.0.get("update_ok"), Some(&1));
    assert!(!reporter.counts.0.contains_key("update_failed"));
    reporter.begin_update();
    reporter.update("progress", true);
    reporter.update("error", true);
    assert!(!reporter.counts.0.contains_key("update_failed"));
    reporter.begin_update();
    reporter.update("restart", false);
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
        "region":"test", "privacy":"https://example.invalid/privacy","revision":"1","channel":"portable"});
    let service = parse_notice(&data.to_string(), "v1.2.3").unwrap();
    assert_eq!(transport::send(&service, b"{}", || false), None);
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

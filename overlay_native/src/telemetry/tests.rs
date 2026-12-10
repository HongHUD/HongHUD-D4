use super::*;
use serde_json::{json, Value};
use std::fs;
use std::sync::atomic::AtomicUsize;

const MIB: usize = 1024 * 1024;
const LINE_BYTES: usize = 32 * 1024;

struct TestDir(PathBuf);

impl TestDir {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        loop {
            let dir = std::env::temp_dir().join(format!(
                "honghud-perf-test-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            match fs::create_dir(&dir) {
                Ok(()) => return Self(dir),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("creating test directory: {error}"),
            }
        }
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn records(path: &Path) -> Vec<Value> {
    let text = fs::read_to_string(path).unwrap();
    assert!(text.ends_with('\n'));
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

fn sized_record(id: usize) -> Value {
    let mut record = json!({"id": format!("{id:03}"), "padding": ""});
    let overhead = serde_json::to_vec(&record).unwrap().len() + 1;
    record["padding"] = json!("x".repeat(LINE_BYTES - overhead));
    record
}

fn ids(path: &Path) -> Vec<usize> {
    records(path)
        .iter()
        .map(|record| record["id"].as_str().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn rotates_before_exceeding_one_mib_and_keeps_complete_recent_lines() {
    let dir = TestDir::new();
    let path = dir.0.join("perf.jsonl");
    let mut log = RollingLog::new(path.clone());
    for id in 0..49 {
        log.write(&sized_record(id)).unwrap();
        let len = fs::metadata(&path).unwrap().len();
        assert!(len <= MIB as u64);
        if id == 31 {
            assert_eq!(len, MIB as u64);
            assert_eq!(ids(&path), (0..32).collect::<Vec<_>>());
        } else if id == 32 {
            assert_eq!(ids(&path), (8..33).collect::<Vec<_>>());
        }
    }
    assert_eq!(ids(&path), (24..49).collect::<Vec<_>>());
    assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
}

#[test]
fn repairs_invalid_lines_and_an_unterminated_tail_on_open() {
    let dir = TestDir::new();
    let path = dir.0.join("perf.jsonl");
    fs::write(&path, b"{\"id\":1}\r\n{\"id\":\n{\"id\":2}\n{\"id\":3}").unwrap();
    RollingLog::new(path.clone())
        .write(&json!({"id":4}))
        .unwrap();
    assert_eq!(
        fs::read(&path).unwrap(),
        b"{\"id\":1}\r\n{\"id\":2}\n{\"id\":4}\n"
    );
}

#[test]
fn trims_oversized_legacy_logs_and_skips_the_truncated_boundary_and_tail() {
    let dir = TestDir::new();
    let path = dir.0.join("perf.jsonl");
    let mut original = Vec::new();
    for id in 0..40 {
        serde_json::to_writer(&mut original, &sized_record(id)).unwrap();
        original.push(b'\n');
    }
    original.extend_from_slice(b"{\"partial\":");
    fs::write(&path, original).unwrap();
    RollingLog::new(path.clone())
        .write(&sized_record(40))
        .unwrap();
    assert_eq!(ids(&path), (17..41).collect::<Vec<_>>());
    assert!(fs::metadata(&path).unwrap().len() < MIB as u64);
}

#[test]
fn failed_replacement_leaves_the_previous_file_and_can_be_retried() {
    let dir = TestDir::new();
    let path = dir.0.join("perf.jsonl");
    let pending = dir.0.join("perf.jsonl.pending");
    let mut log = RollingLog::new(path.clone());
    for id in 0..32 {
        log.write(&sized_record(id)).unwrap();
    }
    fs::create_dir(&pending).unwrap();
    assert!(log.write(&sized_record(32)).is_err());
    assert_eq!(ids(&path), (0..32).collect::<Vec<_>>());
    fs::remove_dir(&pending).unwrap();
    log.write(&sized_record(32)).unwrap();
    assert_eq!(ids(&path), (8..33).collect::<Vec<_>>());
}

#[test]
fn shared_log_serializes_concurrent_appends_and_rotation() {
    let dir = TestDir::new();
    let path = dir.0.join("perf.jsonl");
    let mut log = RollingLog::new(path.clone());
    for id in 0..32 {
        log.write(&sized_record(id)).unwrap();
    }

    let start = std::sync::Barrier::new(4);
    std::thread::scope(|threads| {
        for id in 32..36 {
            let path = path.clone();
            let start = &start;
            threads.spawn(move || {
                start.wait();
                RollingLog::new(path).write(&sized_record(id)).unwrap();
            });
        }
    });
    let mut found = ids(&path);
    assert_eq!(found[..24], (8..32).collect::<Vec<_>>());
    found[24..].sort_unstable();
    assert_eq!(found[24..], [32, 33, 34, 35]);
    assert!(fs::metadata(&path).unwrap().len() <= MIB as u64);
}

#[test]
fn oversized_single_record_preserves_previous_output() {
    let dir = TestDir::new();
    let path = dir.0.join("perf.jsonl");
    let mut log = RollingLog::new(path.clone());
    log.write(&json!({"id":1})).unwrap();
    let error = log.write(&"x".repeat(MIB)).unwrap_err();
    assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    assert_eq!(records(&path), [json!({"id":1})]);
}

fn set_preference(path: &Path, enabled: bool) {
    let pending = path.with_extension("pending");
    let data = json!({(perf_settings::PREFERENCE_KEY): enabled});
    fs::write(&pending, serde_json::to_vec(&data).unwrap()).unwrap();
    fs::rename(pending, path).unwrap();
}

fn wait_for_generation(exporter: &Exporter, expected: u32) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while exporter.sampling.generation() != expected && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(exporter.sampling.generation(), expected);
}

#[test]
fn desktop_preference_overrides_the_environment_and_hot_switches_recording() {
    let dir = TestDir::new();
    let settings = dir.0.join(perf_settings::SETTINGS_FILE);
    let path = dir.0.join("override.jsonl");
    set_preference(&settings, false);
    let exporter = Exporter::spawn(path.clone(), Some(settings.clone()), true).unwrap();
    exporter.flush();
    assert_eq!(exporter.sampling.enabled_generation(), None);
    assert!(!path.exists());

    set_preference(&settings, true);
    wait_for_generation(&exporter, 1);
    for micros in [10, 20, 30] {
        exporter.record(1, "timed", Some(micros));
    }
    exporter.record(1, "counted", None);
    exporter.flush();

    set_preference(&settings, false);
    wait_for_generation(&exporter, 2);
    exporter.record(1, "after_disable", None);
    exporter.flush();
    assert_eq!(records(&path).len(), 1);

    set_preference(&settings, true);
    wait_for_generation(&exporter, 3);
    exporter.record(1, "stale_span", Some(100));
    exporter.record(3, "after_enable", None);
    exporter.flush();

    let output = records(&path);
    assert_eq!(output.len(), 2);
    assert!(output[0]["unix_ms"].as_u64().unwrap() > 0);
    assert!(output[0]["window_ms"].is_u64());
    assert_eq!(output[0]["dropped"], 0);
    assert_eq!(
        output[0]["stages"],
        json!({"counted":{"count":1}, "timed":{"count":3,"p50_us":20,"p95_us":30,"max_us":30}})
    );
    assert_eq!(output[1]["stages"], json!({"after_enable":{"count":1}}));
}

#[test]
fn unconfigured_desktop_falls_back_to_the_environment() {
    let dir = TestDir::new();
    let settings = dir.0.join(perf_settings::SETTINGS_FILE);
    let default_path = perf_settings::log_path(&dir.0, None);
    assert_eq!(default_path, dir.0.join("perf.jsonl"));
    let default = Exporter::spawn(default_path.clone(), Some(settings.clone()), false).unwrap();
    default.flush();
    assert_eq!(default.sampling.enabled_generation(), None);
    assert!(!default_path.exists());

    let override_path = dir.0.join("override.jsonl");
    let path = perf_settings::log_path(&dir.0, Some(&override_path));
    let inherited = Exporter::spawn(path, Some(settings), true).unwrap();
    wait_for_generation(&inherited, 1);
    inherited.record(1, "legacy", None);
    inherited.flush();
    assert_eq!(
        records(&override_path)[0]["stages"],
        json!({"legacy":{"count":1}})
    );
}

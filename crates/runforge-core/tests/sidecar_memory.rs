use runforge_core::{Board, remember, write_tools};
use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;

fn scratch(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "runforge-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir(&path).unwrap();
    path
}

fn board(name: &str) -> Board {
    Board {
        series: vec![],
        skipped: 0,
        shared: [("name".to_owned(), json!(name))].into_iter().collect(),
        varying: vec![],
    }
}

#[test]
fn notes_refuse_to_replace_unreadable_history() {
    let dir = scratch("broken");
    let file = dir.join("sidecar-memory.json");
    for bad in ["{", "[]", "null", ""] {
        fs::write(&file, bad).unwrap();
        assert!(remember(&dir, &board("one"), "note").is_err());
        assert_eq!(fs::read(&file).unwrap(), bad.as_bytes());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn workbench_refuses_to_replace_unreadable_history() {
    let dir = scratch("broken-workbench");
    let file = dir.join("sidecar-memory.json");
    for bad in ["{", "[]", "null", ""] {
        fs::write(&file, bad).unwrap();
        assert!(write_tools(&dir, &[]).is_err());
        assert_eq!(fs::read(&file).unwrap(), bad.as_bytes());
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn both_writers_preserve_siblings_and_open_snapshots() {
    let dir = scratch("snapshot");
    let file = dir.join("sidecar-memory.json");
    let initial = r#"{"extra":{"kept":true}}"#;
    fs::write(&file, initial).unwrap();
    let snapshot = fs::File::open(&file).unwrap();
    remember(&dir, &board("one"), "note").unwrap();
    assert_eq!(std::io::read_to_string(snapshot).unwrap(), initial);
    let before = fs::read_to_string(&file).unwrap();
    let snapshot = fs::File::open(&file).unwrap();
    write_tools(&dir, &[]).unwrap();
    assert_eq!(std::io::read_to_string(snapshot).unwrap(), before);
    let saved: Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    assert_eq!(saved["extra"]["kept"], true);
    assert_eq!(saved["notes"][0]["text"], "note");
    assert_eq!(saved["tools"], json!([]));
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn malformed_sections_are_not_silently_rebuilt() {
    let dir = scratch("sections");
    let file = dir.join("sidecar-memory.json");
    let bad =
        r#"{"notes":[{}],"tools":[null],"hypotheses":true,"checkpoints":{"list":[{}]},"other":1}"#;
    fs::write(&file, bad).unwrap();
    assert!(remember(&dir, &board("one"), "note").is_err());
    assert!(write_tools(&dir, &[]).is_err());
    assert!(runforge_core::write_hypotheses(&dir, &[]).is_err());
    assert!(runforge_core::write_book(&dir, &Default::default()).is_err());
    assert_eq!(fs::read(file).unwrap(), bad.as_bytes());
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn processes_share_one_memory_lock() {
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};
    const CHILD: &str = "RUNFORGE_MEMORY_TEST_CHILD";
    if std::env::var_os(CHILD).is_some() {
        let dir = std::env::current_dir().unwrap();
        assert!(dir.join("fixture").exists());
        fs::write(dir.join("ready"), []).unwrap();
        remember(&dir, &board("two"), "second").unwrap();
        write_tools(&dir, &[]).unwrap();
        return;
    }
    let dir = scratch("process");
    fs::write(dir.join("fixture"), []).unwrap();
    let file = dir.join("sidecar-memory.json");
    remember(&dir, &board("one"), "first").unwrap();
    let mut child = None;
    workbench::update_memory(&file, |memory| {
        let mut writer = Command::new(std::env::current_exe()?)
            .args(["--exact", "processes_share_one_memory_lock"])
            .env(CHILD, "1")
            .current_dir(&dir)
            .stdin(Stdio::null())
            .spawn()?;
        let start = Instant::now();
        while !dir.join("ready").exists() {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(100));
        assert!(writer.try_wait()?.is_none());
        memory.insert("sibling".into(), json!(true));
        child = Some(writer);
        Ok(true)
    })
    .unwrap();
    assert!(child.unwrap().wait().unwrap().success());
    let saved = workbench::read_memory(&file);
    assert_eq!(saved["notes"][0]["text"], "second");
    assert_eq!(saved["notes"][1]["text"], "first");
    assert_eq!(saved["sibling"], true);
    assert_eq!(saved["tools"], json!([]));
    fs::remove_dir_all(dir).unwrap();
}

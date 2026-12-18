use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use fs2::FileExt;
use media_sorterr_core::config::{Config, EditableSettings};
use media_sorterr_core::localization::Language;
use media_sorterr_core::types::TransferMode;
use serde_json::{json, Value};
use tempfile::TempDir;

struct Fixture {
    dir: TempDir,
    config: PathBuf,
    landing: PathBuf,
    archive: PathBuf,
    work: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let landing = root.join("landing");
        let archive = root.join("archive");
        let work = root.join("work");
        fs::create_dir_all(&landing).unwrap();
        fs::create_dir_all(&archive).unwrap();
        fs::create_dir_all(&work).unwrap();
        // Existing archive layout with supported media so non-interactive scan
        // setup accepts the archive folder.
        write_file(&archive.join("2024/06/15/existing-a.jpg"), b"archive-a");
        write_file(&archive.join("2024/06/15/existing-b.jpg"), b"archive-b");
        write_file(&landing.join("20260625_090000.jpg"), b"landing-a");
        write_file(&landing.join("20260625_100000.jpg"), b"landing-b");
        let config = root.join("media-sorterr.toml");
        write_config(&config, &landing, &archive, &work);
        Self {
            dir,
            config,
            landing,
            archive,
            work,
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_media-sorterr"))
            .arg("--config")
            .arg(&self.config)
            .args(args)
            .output()
            .unwrap()
    }

    fn run_with_stdin(&self, args: &[&str], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_media-sorterr"))
            .arg("--config")
            .arg(&self.config)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "command {:?} failed with status {:?}\nstdout:\n{}\nstderr:\n{}",
            args,
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn ok_with_stdin(&self, args: &[&str], input: &str) -> String {
        let output = self.run_with_stdin(args, input);
        assert!(
            output.status.success(),
            "command {:?} failed with status {:?}\nstdout:\n{}\nstderr:\n{}",
            args,
            output.status.code(),
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    fn fail(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(
            !output.status.success(),
            "command {:?} unexpectedly succeeded\nstdout:\n{}",
            args,
            String::from_utf8_lossy(&output.stdout)
        );
        String::from_utf8_lossy(&output.stderr).into_owned()
    }

    fn json(&self, args: &[&str]) -> Value {
        let stdout = self.ok(args);
        serde_json::from_str(&stdout).unwrap_or_else(|err| {
            panic!("invalid JSON from {:?}: {err}\n{stdout}", args);
        })
    }

    fn json_with_stdin(&self, args: &[&str], input: &str) -> Value {
        let stdout = self.ok_with_stdin(args, input);
        serde_json::from_str(&stdout).unwrap_or_else(|err| {
            panic!("invalid JSON from {:?}: {err}\n{stdout}", args);
        })
    }

    fn scan(&self) -> Value {
        self.json(&["scan", "--json"])
    }
}

fn write_file(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn toml_path(path: &Path) -> String {
    serde_json::to_string(path.to_str().unwrap()).unwrap()
}

fn write_config(config: &Path, landing: &Path, archive: &Path, work: &Path) {
    let text = format!(
        r#"[paths]
landing_zone = {}
archive_root = {}
work_dir = {}
create_archive_root = true

[scan]
extension_filter = "include"
include_extensions = ["jpg"]
settle_window_secs = 0
settle_max_wait_secs = 0

[dedupe]
mode = "off"

[archive_dedup]
mode = "exact"

[geocoding]
enabled = false

[inference]
visual_analysis = false
"#,
        toml_path(landing),
        toml_path(archive),
        toml_path(work),
    );
    fs::write(config, text).unwrap();
}

fn plan_items(plan: &Value) -> &Vec<Value> {
    plan["items"].as_array().unwrap()
}

fn find_item<'a>(plan: &'a Value, id: &str) -> &'a Value {
    plan_items(plan)
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("item {id} not found"))
}

fn find_cluster<'a>(plan: &'a Value, id: &str) -> &'a Value {
    plan["clusters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|cluster| cluster["id"] == id)
        .unwrap_or_else(|| panic!("cluster {id} not found"))
}

#[test]
fn settings_set_autodetects_new_archive_and_validates_before_saving() {
    let fixture = Fixture::new();
    let other_archive = fixture.dir.path().join("other-archive");
    write_file(&other_archive.join("2024/06/15/a.jpg"), b"a");
    write_file(&other_archive.join("2024/07/04/b.jpg"), b"b");
    let patch = fixture.dir.path().join("patch.json");
    fs::write(
        &patch,
        serde_json::to_vec(&json!({
            "paths": { "archive_root": other_archive },
        }))
        .unwrap(),
    )
    .unwrap();
    let patch_text = patch.to_str().unwrap();

    let result = fixture.json(&["settings", "set", "--file", patch_text, "--json"]);
    assert_eq!(result["applied"], true);
    assert_eq!(result["archive_structure_applied"], true);
    assert_eq!(
        result["settings"]["paths"]["archive_root"],
        other_archive.to_str().unwrap()
    );
    assert_eq!(
        result["settings"]["folders"]["folder_template"],
        "{year}/{month}/{day}"
    );
    assert_eq!(
        result["archive_structure"]["folder_template"],
        "{year}/{month}/{day}"
    );
    let saved_to = PathBuf::from(result["saved_to"].as_str().unwrap());
    assert!(saved_to.is_file());
    assert!(fixture
        .archive
        .join(".media-sorterr/settings.toml")
        .is_file());
    assert!(other_archive.join(".media-sorterr/settings.toml").is_file());

    let loaded = fixture.json(&["settings", "--json"]);
    assert_eq!(
        loaded["settings"]["paths"]["archive_root"],
        other_archive.to_str().unwrap()
    );
    assert_eq!(
        loaded["settings"]["folders"]["folder_template"],
        "{year}/{month}/{day}"
    );

    // Envelope input and stdin are accepted; omitted settings are preserved.
    let stdin_patch = r#"{"settings":{"localization":{"language":"nl"}}}"#;
    let updated =
        fixture.json_with_stdin(&["settings", "set", "--file", "-", "--json"], stdin_patch);
    assert_eq!(updated["settings"]["localization"]["language"], "nl");
    assert_eq!(
        updated["settings"]["folders"]["folder_template"],
        "{year}/{month}/{day}"
    );
    assert_eq!(
        updated["settings"]["paths"]["archive_root"],
        other_archive.to_str().unwrap()
    );

    // Invalid settings fail with a field-specific error and leave the file untouched.
    let settings_path = other_archive.join(".media-sorterr/settings.toml");
    let before = fs::read(&settings_path).unwrap();
    let invalid_patch = fixture.dir.path().join("invalid.json");
    fs::write(&invalid_patch, r#"{"clustering":{"gap_hours":0}}"#).unwrap();
    let stderr = fixture.fail(&["settings", "set", "--file", invalid_patch.to_str().unwrap()]);
    assert!(stderr.contains("clustering.gap_hours"), "{stderr}");
    assert_eq!(fs::read(&settings_path).unwrap(), before);
}

#[test]
fn detect_archive_structure_reports_and_applies_patterns() {
    let fixture = Fixture::new();
    let report = fixture.json(&["detect-archive-structure", "--json"]);
    assert_eq!(report["total_files"], 2);
    assert_eq!(report["folder_template"], "{year}/{month}/{day}");
    assert_eq!(report["changes_needed"], true);
    assert!(!fixture
        .archive
        .join(".media-sorterr/settings.toml")
        .exists());

    let applied = fixture.json(&["detect-archive-structure", "--apply", "--json"]);
    assert_eq!(applied["applied"], true);
    assert_eq!(applied["archive_structure_applied"], true);
    assert_eq!(
        applied["settings"]["folders"]["folder_template"],
        "{year}/{month}/{day}"
    );
    assert_eq!(applied["archive_structure"]["changes_needed"], false);
    assert_eq!(
        applied["archive_structure"]["current_folder_template"],
        "{year}/{month}/{day}"
    );
    let settings_path = fixture.archive.join(".media-sorterr/settings.toml");
    assert_eq!(
        applied["saved_to"].as_str().unwrap(),
        settings_path.to_str().unwrap()
    );
    assert!(settings_path.is_file());
    let settings = fixture.json(&["settings", "--json"]);
    assert_eq!(
        settings["settings"]["folders"]["folder_template"],
        "{year}/{month}/{day}"
    );

    // Applying again is a successful no-op that reports no saved path.
    let before = fs::read(&settings_path).unwrap();
    let again = fixture.json(&["detect-archive-structure", "--apply", "--json"]);
    assert_eq!(again["applied"], false);
    assert_eq!(again["archive_structure_applied"], false);
    assert!(again["saved_to"].is_null());
    assert_eq!(again["archive_structure"]["changes_needed"], false);
    assert_eq!(fs::read(&settings_path).unwrap(), before);

    // Explicit apply refuses an archive with no detected pattern.
    let empty_fixture = Fixture::new();
    fs::remove_dir_all(&empty_fixture.archive).unwrap();
    fs::create_dir_all(&empty_fixture.archive).unwrap();
    let empty_report = empty_fixture.json(&["detect-archive-structure", "--json"]);
    assert_eq!(empty_report["total_files"], 0);
    assert_eq!(empty_report["folder_template"], "");
    assert!(empty_report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|warning| warning.as_str().unwrap().contains("no eligible media")));
    let stderr = empty_fixture.fail(&["detect-archive-structure", "--apply"]);
    assert!(
        stderr.contains("Could not detect an archive folder layout"),
        "{stderr}"
    );
}

#[test]
fn review_edits_decline_reopen_execute_runs_and_storage() {
    let fixture = Fixture::new();
    let plan = fixture.scan();
    let batch_id = plan["batch_id"].as_str().unwrap().to_string();
    let item_id = plan["items"][0]["id"].as_str().unwrap().to_string();
    let other_item_id = plan["items"][1]["id"].as_str().unwrap().to_string();
    let cluster_id = plan["clusters"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(plan["status"], "draft");
    assert_eq!(plan_items(&plan).len(), 2);

    // A draft plan blocks another analysis until it is declined or executed.
    let stderr = fixture.fail(&["scan"]);
    assert!(stderr.contains("still in progress"), "{stderr}");

    let edited = fixture.json(&[
        "edit-item",
        &batch_id,
        &item_id,
        "--decision",
        "approved",
        "--transfer-mode",
        "move",
        "--activity",
        "Beach",
        "--capture-time",
        "2026-06-25T11:30:00",
        "--city",
        "Lyon",
        "--country",
        "France",
        "--utc-offset-minutes",
        "60",
        "--lat",
        "45.7",
        "--lon",
        "4.8",
        "--altitude-m",
        "170",
        "--target-dir",
        "custom/path",
        "--target-name",
        "custom.jpg",
        "--json",
    ]);
    let item = find_item(&edited, &item_id);
    assert_eq!(item["decision"], "approved");
    assert_eq!(item["transfer_mode"], "move");
    assert_eq!(item["overrides"]["activity"], "Beach");
    assert_eq!(item["overrides"]["capture_time"], "2026-06-25T11:30:00");
    assert_eq!(item["overrides"]["city"], "Lyon");
    assert_eq!(item["overrides"]["country"], "France");
    assert_eq!(item["overrides"]["utc_offset_minutes"], 60);
    assert_eq!(item["overrides"]["gps"]["lat"], 45.7);
    assert_eq!(item["overrides"]["gps"]["lon"], 4.8);
    assert_eq!(item["overrides"]["gps"]["altitude_m"], 170.0);
    assert_eq!(item["overrides"]["target_dir"], "custom/path");
    assert_eq!(item["overrides"]["target_name"], "custom.jpg");
    assert!(item["target_path"]
        .as_str()
        .unwrap()
        .ends_with("custom/path/custom.jpg"));

    // Invalid override values fail without saving partial edits.
    let before_invalid = fixture.json(&["show", &batch_id]);
    let stderr = fixture.fail(&[
        "edit-item",
        &batch_id,
        &item_id,
        "--utc-offset-minutes",
        "900",
    ]);
    assert!(stderr.contains("must be between -840 and 840"), "{stderr}");
    assert_eq!(fixture.json(&["show", &batch_id]), before_invalid);

    // Replacing overrides with only one field clears the others and resets the
    // item's transfer mode to the plan default.
    let replacement = fixture.dir.path().join("overrides.json");
    fs::write(&replacement, r#"{"activity":"Replaced"}"#).unwrap();
    let replaced = fixture.json(&[
        "edit-item",
        &batch_id,
        &item_id,
        "--overrides-file",
        replacement.to_str().unwrap(),
        "--json",
    ]);
    let item = find_item(&replaced, &item_id);
    assert_eq!(item["overrides"], json!({"activity": "Replaced"}));
    assert_eq!(item["transfer_mode"], "copy");

    // Clearing every field restores the inferred target.
    let cleared = fixture.json(&[
        "edit-item",
        &batch_id,
        &item_id,
        "--clear",
        "activity",
        "--clear",
        "capture-time",
        "--clear",
        "gps",
        "--clear",
        "city",
        "--clear",
        "country",
        "--clear",
        "utc-offset-minutes",
        "--clear",
        "target-dir",
        "--clear",
        "target-name",
        "--clear",
        "transfer-mode",
        "--json",
    ]);
    let item = find_item(&cleared, &item_id);
    assert_eq!(item["overrides"], json!({}));
    assert_eq!(item["transfer_mode"], "copy");
    assert_ne!(
        item["target_path"].as_str().unwrap(),
        find_item(&edited, &item_id)["target_path"]
            .as_str()
            .unwrap()
    );

    let cluster_edited = fixture.json(&[
        "edit-cluster",
        &batch_id,
        &cluster_id,
        "--label",
        "Trip",
        "--decision",
        "approved",
        "--transfer-mode",
        "move",
        "--json",
    ]);
    let cluster = find_cluster(&cluster_edited, &cluster_id);
    assert_eq!(cluster["label"]["value"], "Trip");
    assert_eq!(cluster["decision"], "approved");
    assert_eq!(cluster["transfer_mode"], "move");
    assert_eq!(find_item(&cluster_edited, &item_id)["decision"], "approved");

    let cluster_inherit = fixture.json(&[
        "edit-cluster",
        &batch_id,
        &cluster_id,
        "--transfer-mode",
        "inherit",
        "--json",
    ]);
    assert!(find_cluster(&cluster_inherit, &cluster_id)
        .get("transfer_mode")
        .is_none());

    let bulk = fixture.json(&[
        "edit-items",
        &batch_id,
        &other_item_id,
        "--decision",
        "denied",
        "--json",
    ]);
    assert_eq!(find_item(&bulk, &other_item_id)["decision"], "denied");

    let stderr = fixture.fail(&[
        "edit-items",
        &batch_id,
        "item-does-not-exist",
        "--decision",
        "approved",
    ]);
    assert!(stderr.contains("unknown item"), "{stderr}");
    assert_eq!(
        find_item(&fixture.json(&["show", &batch_id]), &other_item_id)["decision"],
        "denied"
    );

    let declined = fixture.json(&["decline", &batch_id, "--json"]);
    assert_eq!(declined["status"], "declined");
    assert_eq!(declined["summary"]["denied"], 2);
    assert_eq!(declined["summary"]["pending"], 0);

    let reopened = fixture.json(&["reopen", &batch_id, "--json"]);
    assert_eq!(reopened["status"], "draft");
    assert_eq!(reopened["summary"]["pending"], 2);

    let approved = fixture.json(&["approve", &batch_id, "--all", "--json"]);
    assert_eq!(approved["status"], "approved");
    assert_eq!(approved["summary"]["approved"], 2);

    let edited_after_approve =
        fixture.fail(&["edit-item", &batch_id, &item_id, "--decision", "denied"]);
    assert!(
        edited_after_approve.contains("review edits require draft")
            || edited_after_approve.contains("item edits require draft")
            || edited_after_approve.contains("expected draft"),
        "{edited_after_approve}"
    );

    let run = fixture.json(&["execute", &batch_id, "--mode", "copy", "--json"]);
    assert_eq!(run["batch_id"], batch_id);
    assert_eq!(run["status"], "completed");
    let destinations: Vec<PathBuf> = run["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| PathBuf::from(item["destination_path"].as_str().unwrap()))
        .collect();
    assert!(destinations.iter().all(|path| path.is_file()));

    let stderr = fixture.fail(&["execute", &batch_id, "--mode", "copy"]);
    assert!(
        stderr.contains("already has a run record") || stderr.contains("approval gate"),
        "{stderr}"
    );

    let runs = fixture.json(&["runs", "--json"]);
    let listed = runs["runs"].as_array().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["batch_id"], batch_id);

    let shown = fixture.json(&["show-run", &batch_id, "--json"]);
    assert_eq!(shown["status"], "completed");
    assert_eq!(shown["items"].as_array().unwrap().len(), 2);

    let storage = fixture.json(&["storage", "--json"]);
    assert_eq!(storage["landing_exists"], true);
    assert_eq!(storage["landing_has_media"], true);
    assert_eq!(storage["archive_exists"], true);
    assert_eq!(storage["archive_has_media"], true);

    let plans = fixture.json(&["plans", "--json"]);
    assert!(plans["plans"]
        .as_array()
        .unwrap()
        .iter()
        .any(|plan| plan["batch_id"] == batch_id));

    let rolled_back = fixture.json(&["rollback", &batch_id, "--json"]);
    assert_eq!(rolled_back["status"], "rolled_back");
    assert!(destinations.iter().all(|path| !path.exists()));
}

#[test]
fn empty_landing_and_archive_guards_fail_cleanly() {
    // A truly empty landing folder is treated as setup needed in non-interactive
    // mode, preserving the existing CLI prompt behavior.
    let fixture = Fixture::new();
    fs::remove_dir_all(&fixture.landing).unwrap();
    fs::create_dir_all(&fixture.landing).unwrap();
    let stderr = fixture.fail(&["scan"]);
    assert!(
        stderr.contains("landing zone") && stderr.contains("not a terminal"),
        "{stderr}"
    );
    let storage = fixture.json(&["storage", "--json"]);
    assert_eq!(storage["landing_exists"], true);
    assert_eq!(storage["landing_has_media"], false);
    assert_eq!(storage["archive_has_media"], true);

    // A non-empty folder with no supported media passes setup and hits the
    // shared media guard with the same message as the server API.
    let fixture = Fixture::new();
    fs::remove_dir_all(&fixture.landing).unwrap();
    fs::create_dir_all(&fixture.landing).unwrap();
    fs::write(fixture.landing.join("notes.txt"), b"not media").unwrap();
    let stderr = fixture.fail(&["scan"]);
    assert!(stderr.contains("Landing folder is empty"), "{stderr}");

    let fixture = Fixture::new();
    fs::remove_dir_all(&fixture.landing).unwrap();
    fs::create_dir_all(&fixture.landing).unwrap();
    fs::write(fixture.landing.join("zero.jpg"), b"").unwrap();
    let stderr = fixture.fail(&["scan"]);
    assert!(stderr.contains("Landing folder is empty"), "{stderr}");

    let fixture = Fixture::new();
    fs::remove_dir_all(&fixture.archive).unwrap();
    fs::create_dir_all(&fixture.archive).unwrap();
    let stderr = fixture.fail(&["scan"]);
    assert!(
        stderr.contains("archive") && stderr.contains("not a terminal"),
        "{stderr}"
    );
    let stderr = fixture.fail(&["scan-archive"]);
    assert!(
        stderr.contains("archive folder is missing or empty"),
        "{stderr}"
    );
    let report = fixture.json(&["detect-archive-structure", "--json"]);
    assert_eq!(report["total_files"], 0);
}

#[test]
fn cross_process_mutation_lock_blocks_until_released() {
    let fixture = Fixture::new();
    let lock_path = fixture.work.join(".mutation.lock");
    let lock_file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&lock_path)
        .unwrap();
    lock_file.try_lock_exclusive().unwrap();

    let stderr = fixture.fail(&["scan"]);
    assert!(
        stderr.contains("another media-sorterr process"),
        "expected lock contention error, got: {stderr}"
    );

    fs2::FileExt::unlock(&lock_file).unwrap();
    let plan = fixture.scan();
    assert_eq!(plan["status"], "draft");
}

#[test]
fn web_gui_saved_settings_are_used_by_cli() {
    let fixture = Fixture::new();
    let base = Config::load(Some(&fixture.config)).unwrap();
    let mut gui_config = base.clone();
    gui_config.folders.folder_template = "{year}/gui-{activity}".into();
    gui_config.folders.filename_template = "gui-{original_name}".into();
    gui_config.transfer.default_mode = TransferMode::Move;
    gui_config.localization.language = Language::Nl;

    // This is exactly where the web console saves settings on PUT /api/settings.
    let settings_path = fixture.archive.join(".media-sorterr/settings.toml");
    fs::create_dir_all(settings_path.parent().unwrap()).unwrap();
    EditableSettings::from_config(&gui_config)
        .save(&settings_path)
        .unwrap();

    let settings = fixture.json(&["settings", "--json"]);
    assert_eq!(
        settings["settings"]["folders"]["folder_template"],
        "{year}/gui-{activity}"
    );
    assert_eq!(
        settings["settings"]["folders"]["filename_template"],
        "gui-{original_name}"
    );
    assert_eq!(settings["settings"]["transfer"]["default_mode"], "move");
    assert_eq!(settings["settings"]["localization"]["language"], "nl");

    // Offline scan uses the GUI-configured templates and default mode without
    // any extra export step.
    let plan = fixture.scan();
    assert_eq!(plan["folder_template"], "{year}/gui-{activity}");
    assert_eq!(plan["filename_template"], "gui-{original_name}");
    assert_eq!(plan["default_transfer_mode"], "move");
    for item in plan_items(&plan) {
        let target = item["target_path"].as_str().unwrap();
        assert!(target.contains("/gui-"), "{target}");
        let name = Path::new(target).file_name().unwrap().to_str().unwrap();
        assert!(name.starts_with("gui-20260625_"), "{name}");
        assert_eq!(item["transfer_mode"], "move");
    }
}

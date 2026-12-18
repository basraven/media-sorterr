mod folders;
mod update;

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, bail, Context, Result};
use chrono::NaiveDateTime;
use clap::{Parser, Subcommand, ValueEnum};
use media_sorterr_core::archive_structure::{detect_archive_structure, ArchiveStructureReport};
use media_sorterr_core::config::{Config, EditableSettings};
use media_sorterr_core::lock::ProcessLock;
use media_sorterr_core::planner::Engine;
use media_sorterr_core::settings::{
    config_with_archive_structure, prepare_settings, save_editable_settings,
};
use media_sorterr_core::storage::{
    active_run_guard, directory_has_media, media_missing_message, storage_status, StorageStatus,
};
use media_sorterr_core::store::StateStore;
use media_sorterr_core::types::{
    AnalysisPlan, AnalysisProgress, AnalysisStage, Decision, ExecutionProgress, GeoPoint,
    ItemOverrides, PlanKind, PlanStatus, RunItemStatus, RunRecord, TransferMode,
};
use media_sorterr_core::CancelToken;
use serde_json::{json, Value};
use tracing_subscriber::EnvFilter;

#[derive(Debug, Parser)]
#[command(
    name = "media-sorterr",
    version,
    about = "Self-contained media sorter with a two-commit approval workflow"
)]
struct Cli {
    /// TOML config file. Defaults to ./media-sorterr.toml or MEDIA_SORTER_CONFIG.
    #[arg(long, global = true, env = "MEDIA_SORTER_CONFIG", value_name = "FILE")]
    config: Option<PathBuf>,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
#[allow(clippy::large_enum_variant)]
enum Command {
    /// Start the embedded Web GUI / API server.
    Serve,
    /// Commit 1: analyze the landing zone and create a draft plan (read-only).
    Scan {
        /// Wait for files observed at startup to finish settling.
        #[arg(long)]
        wait: bool,
        /// Print the full plan JSON instead of a summary.
        #[arg(long)]
        json: bool,
    },
    /// Commit 1: scan the archive for duplicate groups and propose quarantine moves.
    ScanArchive {
        /// Print the full plan JSON instead of a summary.
        #[arg(long)]
        json: bool,
    },
    /// Scan an existing archive and infer folder/filename template patterns (read-only unless --apply).
    DetectArchiveStructure {
        /// Save the detected templates to the archive settings file.
        #[arg(long)]
        apply: bool,
        /// Print the scan report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show effective editable settings, or save them with `settings set`.
    Settings {
        /// Print the settings envelope as JSON.
        #[arg(long)]
        json: bool,
        #[command(subcommand)]
        action: Option<SettingsAction>,
    },
    /// Decline a draft plan, denying every item (reversible with `reopen`).
    Decline {
        batch_id: String,
        /// Print the updated plan as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Reopen a declined plan so its items return to pending review.
    Reopen {
        batch_id: String,
        /// Print the updated plan as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Edit one draft item's decision or review overrides.
    EditItem {
        batch_id: String,
        item_id: String,
        #[arg(long, value_enum)]
        decision: Option<DecisionArg>,
        #[arg(long, value_enum)]
        transfer_mode: Option<ModeArg>,
        /// Replace all overrides from a JSON file (use - for stdin).
        #[arg(long, value_name = "FILE")]
        overrides_file: Option<String>,
        /// Clear one override field; repeatable.
        #[arg(long = "clear", value_enum)]
        clear: Vec<OverrideFieldArg>,
        /// Set the activity override (empty clears it).
        #[arg(long)]
        activity: Option<String>,
        /// Set the capture-time override as YYYY-MM-DDTHH:MM:SS (empty clears it).
        #[arg(long)]
        capture_time: Option<String>,
        /// Set the city override (empty clears it).
        #[arg(long)]
        city: Option<String>,
        /// Set the country override (empty clears it).
        #[arg(long)]
        country: Option<String>,
        /// Set the UTC offset override in minutes, -840..840.
        #[arg(long)]
        utc_offset_minutes: Option<i32>,
        /// Set GPS latitude with --lon.
        #[arg(long)]
        lat: Option<f64>,
        /// Set GPS longitude with --lat.
        #[arg(long)]
        lon: Option<f64>,
        /// Set GPS altitude in metres with --lat and --lon.
        #[arg(long)]
        altitude_m: Option<f64>,
        /// Set the archive-relative target directory (empty clears it).
        #[arg(long)]
        target_dir: Option<String>,
        /// Set the target filename (empty clears it).
        #[arg(long)]
        target_name: Option<String>,
        /// Print the updated plan as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Set the same decision on several draft items.
    EditItems {
        batch_id: String,
        #[arg(required = true)]
        item_ids: Vec<String>,
        #[arg(long, value_enum)]
        decision: DecisionArg,
        /// Print the updated plan as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Edit a draft cluster's label, decision, or transfer mode.
    EditCluster {
        batch_id: String,
        cluster_id: String,
        #[arg(long)]
        label: Option<String>,
        #[arg(long, value_enum)]
        decision: Option<DecisionArg>,
        #[arg(long, value_enum)]
        transfer_mode: Option<ClusterModeArg>,
        /// Print the updated plan as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List plans in the state directory.
    Plans {
        /// Print plans as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show a plan as JSON.
    Show {
        batch_id: String,
        /// Print the plan JSON (default).
        #[arg(long)]
        json: bool,
    },
    /// Approve a draft plan (all items must be decided unless --all is used).
    Approve {
        batch_id: String,
        /// Approve every remaining pending item first.
        #[arg(long)]
        all: bool,
        /// Print the updated plan as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Commit 2: execute an approved plan.
    Execute {
        batch_id: String,
        /// Override the batch transfer mode.
        #[arg(long, value_enum)]
        mode: Option<ModeArg>,
        /// Validate sources/destinations without writing anything.
        #[arg(long)]
        dry_run: bool,
        /// Print the run record as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Roll back a batch from its run.
    Rollback {
        batch_id: String,
        /// Print the run record as JSON.
        #[arg(long)]
        json: bool,
    },
    /// List durable run records.
    Runs {
        /// Print runs as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show one run record.
    ShowRun {
        batch_id: String,
        /// Print the run record as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Check landing and archive folder existence and media status.
    Storage {
        /// Print storage status as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print the effective, redacted configuration as JSON.
    Config {
        /// Print the configuration JSON (default).
        #[arg(long)]
        json: bool,
    },
    /// Check for and install the latest release from GitHub.
    Update {
        /// Only check whether an update is available; do not download or install.
        #[arg(long)]
        check: bool,
        /// Reinstall the latest release even if already up to date.
        #[arg(long)]
        force: bool,
    },
}

#[derive(Debug, Subcommand)]
enum SettingsAction {
    /// Validate, save, and apply an editable-settings JSON file (use - for stdin).
    Set {
        /// JSON file containing editable settings or a `settings --json` envelope.
        #[arg(long, value_name = "FILE")]
        file: String,
        /// Print the settings update result as JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum DecisionArg {
    Pending,
    Approved,
    Denied,
}

impl From<DecisionArg> for Decision {
    fn from(value: DecisionArg) -> Self {
        match value {
            DecisionArg::Pending => Decision::Pending,
            DecisionArg::Approved => Decision::Approved,
            DecisionArg::Denied => Decision::Denied,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ModeArg {
    Copy,
    Move,
}

impl From<ModeArg> for TransferMode {
    fn from(value: ModeArg) -> Self {
        match value {
            ModeArg::Copy => TransferMode::Copy,
            ModeArg::Move => TransferMode::Move,
        }
    }
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum ClusterModeArg {
    Copy,
    Move,
    /// Clear the cluster override so it inherits the plan default.
    Inherit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum OverrideFieldArg {
    Activity,
    CaptureTime,
    Gps,
    City,
    Country,
    UtcOffsetMinutes,
    TargetDir,
    TargetName,
    TransferMode,
}

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let config_path = cli.config.clone();
    if let Command::Update { check, force } = &cli.command {
        let check = *check;
        let force = *force;
        return update::run_update(check, force).await;
    }

    let quiet_logging = matches!(
        &cli.command,
        Command::Scan { .. } | Command::ScanArchive { .. } | Command::DetectArchiveStructure { .. }
    );
    let unvalidated = matches!(
        &cli.command,
        Command::Scan { .. }
            | Command::ScanArchive { .. }
            | Command::DetectArchiveStructure { .. }
            | Command::Settings { .. }
            | Command::Runs { .. }
            | Command::ShowRun { .. }
            | Command::Storage { .. }
    );
    let mut config = if matches!(&cli.command, Command::Serve) {
        Config::load_for_serve(config_path.as_deref())?
    } else if unvalidated {
        Config::load_unvalidated(config_path.as_deref())?
    } else {
        Config::load(config_path.as_deref())?
    };
    init_logging(&config, quiet_logging);

    match cli.command {
        Command::Update { .. } => unreachable!("update is handled before configuration loading"),
        Command::Serve => media_sorterr_server::serve(config).await,
        Command::Scan { wait, json } => {
            if wait && config.scan.settle_max_wait_secs == 0 {
                config.scan.settle_max_wait_secs = 30;
            }
            if !wait {
                config.scan.settle_max_wait_secs = 0;
            }
            let config = folders::prepare_scan_config(config)?;
            let _lock = mutation_lock(&config)?;
            let store = StateStore::from_config(&config);
            active_run_guard(&store)?;
            if !directory_has_media(&config.paths.landing_zone, &config, PlanKind::Landing) {
                bail!(
                    "{}",
                    media_missing_message(PlanKind::Landing, &config.paths.landing_zone)
                );
            }
            let engine = build_engine(&config)?;
            let progress = analysis_progress_printer(false);
            let cancel = cancel_on_ctrl_c();
            let plan = engine.analyze_with_cancel(progress, cancel).await?;
            print_analysis_result(&plan, json)?;
            Ok(())
        }
        Command::ScanArchive { json } => {
            let config = folders::prepare_scan_archive_config(config)?;
            let _lock = mutation_lock(&config)?;
            let store = StateStore::from_config(&config);
            active_run_guard(&store)?;
            if !directory_has_media(&config.paths.archive_root, &config, PlanKind::ArchiveDedup) {
                bail!(
                    "{}",
                    media_missing_message(PlanKind::ArchiveDedup, &config.paths.archive_root)
                );
            }
            let engine = build_engine(&config)?;
            let progress = analysis_progress_printer(true);
            let cancel = cancel_on_ctrl_c();
            let plan = engine.analyze_archive_with_cancel(progress, cancel).await?;
            print_analysis_result(&plan, json)?;
            Ok(())
        }
        Command::DetectArchiveStructure { apply, json } => {
            let config = folders::prepare_structure_config(config)?;
            let _lock = if apply {
                Some(mutation_lock(&config)?)
            } else {
                None
            };
            let mut report = detect_archive_structure(&config.paths.archive_root, &config)?;
            let mut applied = false;
            let mut saved_to = None;
            let mut next = config.clone();
            if apply {
                if !report.has_folder_pattern() {
                    let detail = report
                        .warnings
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "no folder pattern was detected".into());
                    bail!("Could not detect an archive folder layout: {detail}");
                }
                let (prepared_next, changed) = config_with_archive_structure(&config, &report)?;
                report.current_folder_template = prepared_next.folders.folder_template.clone();
                report.current_filename_template = prepared_next.folders.filename_template.clone();
                report.changes_needed = false;
                next = prepared_next;
                if changed {
                    let next_engine = validate_applicable_engine(&next)?;
                    let path = save_editable_settings(&config, &next)?;
                    next_engine.state.append_event(
                        "settings_updated",
                        None,
                        json!({
                            "saved_to": path,
                            "by": "cli",
                            "archive_structure": true,
                        }),
                    )?;
                    applied = true;
                    saved_to = Some(path);
                }
            }
            if json {
                if apply {
                    print_json(&json!({
                        "applied": applied,
                        "archive_structure_applied": applied,
                        "settings": EditableSettings::from_config(&next),
                        "saved_to": saved_to,
                        "archive_structure": report,
                    }))?;
                } else {
                    print_json(&report)?;
                }
                if let Some(path) = &saved_to {
                    eprintln!("applied archive structure to {}", path.display());
                }
            } else {
                print_archive_structure_report(&report, applied, saved_to.as_deref());
            }
            Ok(())
        }
        Command::Settings { json, action } => match action {
            None => print_settings(&config, json),
            Some(SettingsAction::Set {
                file,
                json: set_json,
            }) => {
                let raw = read_text_input(&file)?;
                let value: Value = serde_json::from_str(&raw)
                    .with_context(|| format!("parse settings JSON from {file}"))?;
                let settings_value = match value.get("settings") {
                    Some(inner) if inner.is_object() => inner.clone(),
                    _ => value,
                };
                if !settings_value.is_object() {
                    bail!("settings JSON must be an object or an object with a \"settings\" field");
                }
                let json = json || set_json;
                let _lock = mutation_lock(&config)?;
                let current = Config::load_unvalidated(config_path.as_deref())?;
                let mut base = serde_json::to_value(EditableSettings::from_config(&current))?;
                merge_json(&mut base, settings_value);
                let editable: EditableSettings =
                    serde_json::from_value(base).context("parse editable settings from JSON")?;
                let prepared = prepare_settings(&current, &editable)
                    .map_err(|err| anyhow!("invalid settings: {err:#}"))?;
                // If archive_root moved and work_dir is derived from it, guard
                // both the old and new work directories.
                let _next_lock = mutation_lock(&prepared.next)?;
                let next_engine = validate_applicable_engine(&prepared.next)?;
                let saved_to = save_editable_settings(&current, &prepared.next)?;
                next_engine.state.append_event(
                    "settings_updated",
                    None,
                    json!({"saved_to": saved_to, "by": "cli"}),
                )?;
                if json {
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&json!({
                            "settings": EditableSettings::from_config(&prepared.next),
                            "applied": true,
                            "saved_to": saved_to,
                            "archive_structure": prepared.archive_structure,
                            "archive_structure_applied": prepared.archive_structure_applied,
                        }))?
                    );
                } else {
                    println!("settings saved to {}", saved_to.display());
                    if let Some(report) = &prepared.archive_structure {
                        if prepared.archive_structure_applied {
                            println!(
                                "archive layout detected and applied: folder template {:?}, \
                                 filename template {:?}",
                                report.folder_template, report.filename_template
                            );
                        } else if report.has_folder_pattern() && report.changes_needed {
                            println!(
                                "archive layout detected ({} files matched, {:.0}% coverage); it \
                                 was not applied automatically. Review with \
                                 `detect-archive-structure` or apply with \
                                 `detect-archive-structure --apply`.",
                                report.matched_files,
                                report.coverage * 100.0
                            );
                        } else if report.has_folder_pattern() {
                            println!("archive layout already matches the current templates");
                        }
                    }
                }
                Ok(())
            }
        },
        Command::Decline { batch_id, json } => {
            let _lock = mutation_lock(&config)?;
            let engine = build_engine(&config)?;
            let mut plan = engine.state.load_plan(&batch_id)?;
            if plan.status != PlanStatus::Draft {
                bail!("plan is {:?}, expected draft", plan.status);
            }
            engine.decline_plan(&mut plan, Some("cli"))?;
            if json {
                print_json(&plan)?;
            } else {
                println!(
                    "declined {}: {} item(s) denied",
                    batch_id, plan.summary.denied
                );
            }
            Ok(())
        }
        Command::Reopen { batch_id, json } => {
            let _lock = mutation_lock(&config)?;
            let engine = build_engine(&config)?;
            let mut plan = engine.state.load_plan(&batch_id)?;
            if plan.status != PlanStatus::Declined {
                bail!("plan is {:?}, expected declined", plan.status);
            }
            active_run_guard(&engine.state)?;
            engine.reopen_plan(&mut plan, Some("cli"))?;
            if json {
                print_json(&plan)?;
            } else {
                println!(
                    "reopened {}: {} item(s) pending",
                    batch_id, plan.summary.pending
                );
            }
            Ok(())
        }
        Command::EditItem {
            batch_id,
            item_id,
            decision,
            transfer_mode,
            overrides_file,
            clear,
            activity,
            capture_time,
            city,
            country,
            utc_offset_minutes,
            lat,
            lon,
            altitude_m,
            target_dir,
            target_name,
            json,
        } => {
            let _lock = mutation_lock(&config)?;
            let engine = build_engine(&config)?;
            let mut plan = engine.state.load_plan(&batch_id)?;
            if plan.status != PlanStatus::Draft {
                bail!("plan is {:?}; item edits require draft", plan.status);
            }
            let overrides = build_item_overrides(
                &plan,
                &item_id,
                overrides_file.as_deref(),
                &clear,
                activity,
                capture_time,
                city,
                country,
                utc_offset_minutes,
                lat,
                lon,
                altitude_m,
                target_dir,
                target_name,
                transfer_mode.is_some(),
            )?;
            engine.patch_item(
                &mut plan,
                &item_id,
                decision.map(Into::into),
                overrides,
                transfer_mode.map(Into::into),
            )?;
            if json {
                print_json(&plan)?;
            } else if let Some(item) = plan.item(&item_id) {
                println!("updated item {}", item_id);
                println!("  decision: {}", decision_label(item.decision));
                println!("  target: {}", item.target_path.display());
            }
            Ok(())
        }
        Command::EditItems {
            batch_id,
            item_ids,
            decision,
            json,
        } => {
            let _lock = mutation_lock(&config)?;
            let engine = build_engine(&config)?;
            let mut plan = engine.state.load_plan(&batch_id)?;
            if plan.status != PlanStatus::Draft {
                bail!("plan is {:?}; bulk item edits require draft", plan.status);
            }
            let changed = engine.patch_items_bulk(&mut plan, &item_ids, decision.into())?;
            if json {
                print_json(&plan)?;
            } else {
                println!(
                    "updated {} item(s) in {}: {} approved, {} denied, {} pending",
                    changed,
                    batch_id,
                    plan.summary.approved,
                    plan.summary.denied,
                    plan.summary.pending
                );
            }
            Ok(())
        }
        Command::EditCluster {
            batch_id,
            cluster_id,
            label,
            decision,
            transfer_mode,
            json,
        } => {
            let _lock = mutation_lock(&config)?;
            let engine = build_engine(&config)?;
            let mut plan = engine.state.load_plan(&batch_id)?;
            if plan.status != PlanStatus::Draft {
                bail!("plan is {:?}; cluster edits require draft", plan.status);
            }
            let cluster_mode = transfer_mode.map(|mode| match mode {
                ClusterModeArg::Copy => Some(TransferMode::Copy),
                ClusterModeArg::Move => Some(TransferMode::Move),
                ClusterModeArg::Inherit => None,
            });
            engine.patch_cluster_with_mode(
                &mut plan,
                &cluster_id,
                label,
                decision.map(Into::into),
                cluster_mode,
            )?;
            if json {
                print_json(&plan)?;
            } else if let Some(cluster) = plan.cluster(&cluster_id) {
                println!("updated cluster {}", cluster_id);
                println!(
                    "  label: {}",
                    cluster.label.value.as_deref().unwrap_or("not set")
                );
                println!(
                    "  transfer mode: {}",
                    cluster
                        .transfer_mode
                        .map(TransferMode::as_str)
                        .unwrap_or("inherit plan default")
                );
                println!("  decision: {}", decision_label(cluster.decision));
            }
            Ok(())
        }
        Command::Plans { json } => {
            let store = StateStore::from_config(&config);
            let plans = store.list_plans()?;
            if json {
                print_json(&json!({"plans": plans}))?;
            } else if plans.is_empty() {
                println!("no plans in {}", store.plans_dir().display());
            } else {
                println!(
                    "{:<28} {:<14} {:<22} {:>6} {:>8} {:>7} {:>7}",
                    "BATCH", "KIND", "STATUS", "ITEMS", "APPROVED", "PENDING", "LOWCONF"
                );
                for plan in plans {
                    println!(
                        "{:<28} {:<14} {:<22} {:>6} {:>8} {:>7} {:>7}",
                        plan.batch_id,
                        plan.kind.as_str(),
                        format!("{:?}", plan.status).to_lowercase(),
                        plan.summary.items,
                        plan.summary.approved,
                        plan.summary.pending,
                        plan.summary.low_confidence_clusters,
                    );
                }
            }
            Ok(())
        }
        Command::Show { batch_id, json: _ } => {
            let store = StateStore::from_config(&config);
            let plan = store.load_plan(&batch_id)?;
            println!("{}", serde_json::to_string_pretty(&plan)?);
            Ok(())
        }
        Command::Approve {
            batch_id,
            all,
            json,
        } => {
            let _lock = mutation_lock(&config)?;
            let engine = build_engine(&config)?;
            let mut plan = engine.state.load_plan(&batch_id)?;
            if all {
                let now = chrono::Utc::now();
                for item in plan.items.iter_mut().filter(|i| i.decision.is_pending()) {
                    item.decision = Decision::Approved;
                    item.approved_at = Some(now);
                }
                plan.recompute_summary();
            }
            engine.approve_plan(&mut plan, Some("cli"))?;
            if json {
                print_json(&plan)?;
            } else {
                println!(
                    "approved {} with {} approved item(s), {} denied",
                    batch_id, plan.summary.approved, plan.summary.denied
                );
            }
            Ok(())
        }
        Command::Execute {
            batch_id,
            mode,
            dry_run,
            json,
        } => {
            let _lock = mutation_lock(&config)?;
            let engine = build_engine(&config)?;
            let mode = mode.map(Into::into);
            let progress = execution_progress_printer();
            let cancel = cancel_on_ctrl_c();
            let run = engine
                .execute_with_cancel(&batch_id, mode, dry_run, progress, cancel)
                .await?;
            if json {
                print_json(&run)?;
            } else {
                print_execute_result(&run, dry_run);
            }
            Ok(())
        }
        Command::Rollback { batch_id, json } => {
            let _lock = mutation_lock(&config)?;
            let engine = build_engine(&config)?;
            let progress = execution_progress_printer();
            let cancel = cancel_on_ctrl_c();
            let run = engine
                .rollback_with_cancel(&batch_id, progress, cancel)
                .await?;
            if json {
                print_json(&run)?;
            } else {
                println!("{}: rollback status {:?}", run.batch_id, run.status);
                if let Some(record) = &run.rollback {
                    for entry in &record.entries {
                        println!(
                            "  {} {} {}",
                            entry.item_id,
                            entry.status,
                            entry.error.as_deref().unwrap_or("")
                        );
                    }
                }
            }
            Ok(())
        }
        Command::Runs { json } => {
            let store = StateStore::from_config(&config);
            let runs = store.list_runs()?;
            if json {
                print_json(&json!({"runs": runs}))?;
            } else if runs.is_empty() {
                println!("no runs in {}", store.runs_dir().display());
            } else {
                println!(
                    "{:<28} {:<20} {:<6} {:>6} {:>8}",
                    "BATCH", "STATUS", "MODE", "ITEMS", "FAILURES"
                );
                for run in runs {
                    println!(
                        "{:<28} {:<20} {:<6} {:>6} {:>8}",
                        run.batch_id,
                        format!("{:?}", run.status).to_lowercase(),
                        run.mode.as_str(),
                        run.items,
                        run.failures,
                    );
                }
            }
            Ok(())
        }
        Command::ShowRun { batch_id, json } => {
            let store = StateStore::from_config(&config);
            let run = store.load_run(&batch_id)?;
            if json {
                print_json(&run)?;
            } else {
                print_run_summary(&run);
            }
            Ok(())
        }
        Command::Storage { json } => {
            let status = storage_status(&config);
            if json {
                print_json(&status)?;
            } else {
                print_storage_status(&status);
            }
            Ok(())
        }
        Command::Config { json: _ } => {
            println!("{}", serde_json::to_string_pretty(&config.redacted())?);
            Ok(())
        }
    }
}

fn mutation_lock(config: &Config) -> Result<ProcessLock> {
    ProcessLock::try_acquire(&config.work_dir()).map_err(|err| anyhow!("{err:#}"))
}

fn build_engine(config: &Config) -> Result<Engine> {
    media_sorterr_media::build_engine(config.clone())
}

/// Validate that persisted settings can actually be applied by a future server
/// or CLI run before writing them to disk (matching the server's save path).
fn validate_applicable_engine(config: &Config) -> Result<Engine> {
    let engine =
        build_engine(config).map_err(|err| anyhow!("settings could not be applied: {err:#}"))?;
    media_sorterr_server::ntfy::NtfyClient::new(&config.notifications.ntfy)
        .map_err(|err| anyhow!("notification settings: {err:#}"))?;
    Ok(engine)
}

fn print_json<T: serde::Serialize>(value: &T) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn read_text_input(source: &str) -> Result<String> {
    if source == "-" {
        let mut text = String::new();
        io::stdin()
            .read_to_string(&mut text)
            .context("read stdin")?;
        Ok(text)
    } else {
        std::fs::read_to_string(source).with_context(|| format!("read {}", source))
    }
}

fn merge_json(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(base_map), Value::Object(patch_map)) => {
            for (key, value) in patch_map {
                match base_map.get_mut(&key) {
                    Some(existing) if existing.is_object() && value.is_object() => {
                        merge_json(existing, value);
                    }
                    _ => {
                        base_map.insert(key, value);
                    }
                }
            }
        }
        (base, patch) => *base = patch,
    }
}

fn print_settings(config: &Config, json: bool) -> Result<()> {
    let editable = EditableSettings::from_config(config);
    if json {
        print_json(&json!({
            "settings": editable,
            "archive_root": config.paths.archive_root,
            "work_dir": config.work_dir(),
            "startup_only": ["server.bind", "paths.work_dir", "auth", "logging"],
        }))?;
    } else {
        println!(
            "# Effective editable settings (archive root: {})",
            config.paths.archive_root.display()
        );
        println!("# Settings file: {}", config.settings_path().display());
        print!("{}", toml::to_string_pretty(&editable)?);
    }
    Ok(())
}

fn print_execute_result(run: &RunRecord, dry_run: bool) {
    println!(
        "{}: {} item(s), status {:?}, mode {:?}",
        run.batch_id,
        run.items.len(),
        run.status,
        run.mode
    );
    for entry in run
        .items
        .iter()
        .filter(|e| e.status == RunItemStatus::Failed)
    {
        println!(
            "  FAILED {}: {}",
            entry.source_path.display(),
            entry.error.as_deref().unwrap_or("unknown error")
        );
    }
    if dry_run {
        println!("dry run: no files were written");
    }
}

fn print_run_summary(run: &RunRecord) {
    let failures = run
        .items
        .iter()
        .filter(|item| item.status == RunItemStatus::Failed)
        .count();
    println!("Run {}", run.batch_id);
    println!("  status: {}", format!("{:?}", run.status).to_lowercase());
    println!("  mode: {}", run.mode.as_str());
    println!("  archive: {}", run.archive_root.display());
    println!("  created: {}", run.created_at.to_rfc3339());
    println!("  updated: {}", run.updated_at.to_rfc3339());
    println!("  items: {} ({} failed)", run.items.len(), failures);
    for item in &run.items {
        println!(
            "  [{}] {} -> {} ({})",
            format!("{:?}", item.status).to_lowercase(),
            item.source_path.display(),
            item.destination_path.display(),
            item.transfer_mode.as_str()
        );
        if let Some(error) = &item.error {
            println!("    error: {error}");
        }
    }
    if let Some(record) = &run.rollback {
        println!("  rollback entries: {}", record.entries.len());
        for entry in &record.entries {
            println!(
                "    {} {} {}",
                entry.item_id,
                entry.status,
                entry.error.as_deref().unwrap_or("")
            );
        }
    }
}

fn print_storage_status(status: &StorageStatus) {
    println!("Storage status");
    println!(
        "  landing zone: {} ({})",
        status.landing_zone.display(),
        storage_state(status.landing_exists, status.landing_has_media)
    );
    println!(
        "  archive root: {} ({})",
        status.archive_root.display(),
        storage_state(status.archive_exists, status.archive_has_media)
    );
}

fn storage_state(exists: bool, has_media: bool) -> &'static str {
    if !exists {
        "missing"
    } else if has_media {
        "exists, supported media found"
    } else {
        "exists, no supported media"
    }
}

fn decision_label(decision: Decision) -> &'static str {
    match decision {
        Decision::Pending => "pending",
        Decision::Approved => "approved",
        Decision::Denied => "denied",
    }
}

fn trimmed_or_none(value: String) -> Option<String> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn parse_capture_time(value: &str) -> Result<Option<NaiveDateTime>> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    for format in [
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d %H:%M",
    ] {
        if let Ok(time) = NaiveDateTime::parse_from_str(value, format) {
            return Ok(Some(time));
        }
    }
    bail!("invalid --capture-time {value:?}; use YYYY-MM-DDTHH:MM:SS")
}

#[allow(clippy::too_many_arguments)]
fn build_item_overrides(
    plan: &AnalysisPlan,
    item_id: &str,
    overrides_file: Option<&str>,
    clear: &[OverrideFieldArg],
    activity: Option<String>,
    capture_time: Option<String>,
    city: Option<String>,
    country: Option<String>,
    utc_offset_minutes: Option<i32>,
    lat: Option<f64>,
    lon: Option<f64>,
    altitude_m: Option<f64>,
    target_dir: Option<String>,
    target_name: Option<String>,
    set_transfer_mode: bool,
) -> Result<Option<ItemOverrides>> {
    let any_clear = !clear.is_empty();
    let any_individual = activity.is_some()
        || capture_time.is_some()
        || city.is_some()
        || country.is_some()
        || utc_offset_minutes.is_some()
        || lat.is_some()
        || lon.is_some()
        || altitude_m.is_some()
        || target_dir.is_some()
        || target_name.is_some();
    if overrides_file.is_some() && (any_clear || any_individual || set_transfer_mode) {
        bail!(
            "--overrides-file replaces all overrides and cannot be combined with --clear, \
             individual override options, or --transfer-mode"
        );
    }
    if let Some(source) = overrides_file {
        let raw = read_text_input(source)?;
        let overrides: ItemOverrides = serde_json::from_str(&raw)
            .with_context(|| format!("parse overrides JSON from {source}"))?;
        return Ok(Some(overrides));
    }
    if !any_clear && !any_individual {
        return Ok(None);
    }

    let has_clear = |field: OverrideFieldArg| clear.contains(&field);
    if activity.is_some() && has_clear(OverrideFieldArg::Activity) {
        bail!("--activity cannot be combined with --clear activity");
    }
    if capture_time.is_some() && has_clear(OverrideFieldArg::CaptureTime) {
        bail!("--capture-time cannot be combined with --clear capture-time");
    }
    if city.is_some() && has_clear(OverrideFieldArg::City) {
        bail!("--city cannot be combined with --clear city");
    }
    if country.is_some() && has_clear(OverrideFieldArg::Country) {
        bail!("--country cannot be combined with --clear country");
    }
    if utc_offset_minutes.is_some() && has_clear(OverrideFieldArg::UtcOffsetMinutes) {
        bail!("--utc-offset-minutes cannot be combined with --clear utc-offset-minutes");
    }
    if (lat.is_some() || lon.is_some() || altitude_m.is_some()) && has_clear(OverrideFieldArg::Gps)
    {
        bail!("GPS override options cannot be combined with --clear gps");
    }
    if target_dir.is_some() && has_clear(OverrideFieldArg::TargetDir) {
        bail!("--target-dir cannot be combined with --clear target-dir");
    }
    if target_name.is_some() && has_clear(OverrideFieldArg::TargetName) {
        bail!("--target-name cannot be combined with --clear target-name");
    }
    if set_transfer_mode && has_clear(OverrideFieldArg::TransferMode) {
        bail!("--transfer-mode cannot be combined with --clear transfer-mode");
    }

    let existing = plan
        .item(item_id)
        .with_context(|| format!("unknown item {item_id}"))?;
    let mut overrides = existing.overrides.clone();
    for field in clear {
        match field {
            OverrideFieldArg::Activity => overrides.activity = None,
            OverrideFieldArg::CaptureTime => overrides.capture_time = None,
            OverrideFieldArg::Gps => overrides.gps = None,
            OverrideFieldArg::City => overrides.city = None,
            OverrideFieldArg::Country => overrides.country = None,
            OverrideFieldArg::UtcOffsetMinutes => overrides.utc_offset_minutes = None,
            OverrideFieldArg::TargetDir => overrides.target_dir = None,
            OverrideFieldArg::TargetName => overrides.target_name = None,
            OverrideFieldArg::TransferMode => overrides.transfer_mode = None,
        }
    }
    if let Some(value) = activity {
        overrides.activity = trimmed_or_none(value);
    }
    if let Some(value) = capture_time {
        overrides.capture_time = parse_capture_time(&value)?;
    }
    if let Some(value) = city {
        overrides.city = trimmed_or_none(value);
    }
    if let Some(value) = country {
        overrides.country = trimmed_or_none(value);
    }
    if let Some(value) = utc_offset_minutes {
        if !(-840..=840).contains(&value) {
            bail!("--utc-offset-minutes must be between -840 and 840");
        }
        overrides.utc_offset_minutes = Some(value);
    }
    if lat.is_some() || lon.is_some() || altitude_m.is_some() {
        let lat = lat.ok_or_else(|| anyhow!("--lat and --lon must be provided together"))?;
        let lon = lon.ok_or_else(|| anyhow!("--lat and --lon must be provided together"))?;
        let gps = GeoPoint {
            lat,
            lon,
            altitude_m,
        };
        if !gps.is_valid() {
            bail!("GPS override must have finite latitude -90..90 and longitude -180..180");
        }
        if let Some(altitude) = altitude_m {
            if !altitude.is_finite() {
                bail!("--altitude-m must be finite");
            }
        }
        overrides.gps = Some(gps);
    }
    if let Some(value) = target_dir {
        overrides.target_dir = trimmed_or_none(value);
    }
    if let Some(value) = target_name {
        overrides.target_name = trimmed_or_none(value);
    }
    Ok(Some(overrides))
}

fn cancel_on_ctrl_c() -> CancelToken {
    let cancel = CancelToken::new();
    let token = cancel.clone();
    tokio::spawn(async move {
        loop {
            if tokio::signal::ctrl_c().await.is_err() {
                break;
            }
            if token.is_cancelled() {
                eprintln!("cancelled: forcing exit");
                std::process::exit(130);
            }
            eprintln!("cancelling... (press Ctrl-C again to exit immediately)");
            token.cancel();
        }
    });
    cancel
}

fn init_logging(config: &Config, quiet_default: bool) {
    let fallback = if quiet_default {
        "warn".to_string()
    } else {
        config.logging.level.clone()
    };
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(fallback));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr);
    if config.logging.json {
        let _ = builder.json().try_init();
    } else {
        let _ = builder.try_init();
    }
}

fn analysis_progress_printer(scanning_archive: bool) -> impl Fn(AnalysisProgress) + Send + Sync {
    let last_stage = Arc::new(Mutex::new(None::<AnalysisStage>));
    move |progress: AnalysisProgress| {
        let mut last = last_stage.lock().unwrap_or_else(|e| e.into_inner());
        if *last == Some(progress.stage) {
            return;
        }
        let line = match progress.stage {
            AnalysisStage::Scanning => {
                if scanning_archive {
                    "Scanning archive..."
                } else {
                    "Scanning landing zone..."
                }
            }
            AnalysisStage::Settling => "Checking incoming files...",
            AnalysisStage::Probing => "Analyzing media...",
            AnalysisStage::Hashing => "Hashing media...",
            AnalysisStage::VisualAnalysis => "Analyzing visuals...",
            AnalysisStage::Clustering => "Grouping media...",
            AnalysisStage::Enriching => "Enriching metadata...",
            AnalysisStage::Planning => "Building plan...",
            AnalysisStage::Done => "Done.",
        };
        eprintln!("{line}");
        *last = Some(progress.stage);
    }
}

fn execution_progress_printer() -> impl Fn(ExecutionProgress) + Send + Sync {
    let last_done = Arc::new(Mutex::new(usize::MAX));
    move |progress: ExecutionProgress| {
        let mut last = last_done.lock().unwrap_or_else(|e| e.into_inner());
        if progress.done != *last || progress.done == progress.total || progress.done == 0 {
            eprintln!(
                "[{:>5}/{:<5}] {}",
                progress.done, progress.total, progress.message
            );
            *last = progress.done;
        }
    }
}

fn print_analysis_result(plan: &AnalysisPlan, json: bool) -> Result<()> {
    if json {
        println!("{}", serde_json::to_string_pretty(plan)?);
    } else {
        print_plan_summary(plan);
    }
    Ok(())
}

fn print_plan_summary(plan: &AnalysisPlan) {
    let kind_label = match plan.kind {
        PlanKind::Landing => "landing import",
        PlanKind::ArchiveDedup => "archive dedup",
    };
    println!("Plan {} created ({kind_label})", plan.batch_id);
    if plan.summary.items == 0 {
        let source = match plan.kind {
            PlanKind::Landing => &plan.landing_zone,
            PlanKind::ArchiveDedup => &plan.archive_root,
        };
        println!("  No eligible media found in {}", source.display());
        if let Some(first) = plan.warnings.first() {
            println!("  Note: {first}");
        }
        let extra_notes = plan.warnings.len().saturating_sub(1);
        if extra_notes > 0 {
            println!(
                "  Notes: {extra_notes} additional analysis note{} (use --json for details)",
                if extra_notes == 1 { "" } else { "s" }
            );
        }
        if plan.kind == PlanKind::Landing {
            println!("  Archive: {}", plan.archive_root.display());
        }
    } else {
        println!(
            "  Items: {} · Groups: {} · Low confidence: {} · Duplicates: {}",
            plan.summary.items,
            plan.summary.clusters,
            plan.summary.low_confidence_clusters,
            plan.summary.duplicates
        );
        println!("  Landing: {}", plan.landing_zone.display());
        println!("  Archive: {}", plan.archive_root.display());
        let notes = plan.warnings.len();
        if notes > 0 {
            println!(
                "  Notes: {notes} analysis note{} (use --json for details)",
                if notes == 1 { "" } else { "s" }
            );
        }
    }
    println!(
        "Next: media-sorterr serve  (review in the browser), or: media-sorterr show {}",
        plan.batch_id
    );
}

fn print_archive_structure_report(
    report: &ArchiveStructureReport,
    applied: bool,
    saved_to: Option<&Path>,
) {
    println!("Archive layout scan: {}", report.archive_root.display());
    println!(
        "  Media files: {} in {} folder(s)",
        report.total_files, report.folder_count
    );
    if report.folder_template.is_empty() {
        println!("  Folder pattern: not detected");
    } else {
        println!("  Folder pattern: {}", report.folder_template);
        println!(
            "  File name pattern: {}{}",
            report.filename_template,
            if report.filename_detected {
                " (detected)"
            } else {
                " (kept current)"
            }
        );
        println!(
            "  Match: {}/{} files ({:.0}%)",
            report.matched_files,
            report.total_files,
            report.coverage * 100.0
        );
    }
    for example in &report.examples {
        println!("  Example: {example}");
    }
    for warning in &report.warnings {
        println!("  Note: {warning}");
    }
    if applied {
        if let Some(path) = saved_to {
            println!("  Applied to {}", path.display());
        }
    } else if report.changes_needed {
        println!("  Run with --apply to save these patterns to settings.");
    } else if report.has_folder_pattern() {
        println!("  Current settings already match this layout.");
    }
}

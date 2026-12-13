use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use anyhow::Result;
use clap::{Parser, Subcommand, ValueEnum};
use media_sorterr_core::config::Config;
use media_sorterr_core::planner::Engine;
use media_sorterr_core::store::StateStore;
use media_sorterr_core::types::{
    AnalysisProgress, AnalysisStage, Decision, ExecutionProgress, TransferMode,
};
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
    /// List plans in the state directory.
    Plans,
    /// Show a plan as JSON.
    Show { batch_id: String },
    /// Approve a draft plan (all items must be decided unless --all is used).
    Approve {
        batch_id: String,
        /// Approve every remaining pending item first.
        #[arg(long)]
        all: bool,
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
    },
    /// Roll back a batch from its run.
    Rollback { batch_id: String },
    /// Print the effective, redacted configuration.
    Config,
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

#[tokio::main]
async fn main() {
    if let Err(err) = run().await {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

async fn run() -> Result<()> {
    let cli = Cli::parse();
    let mut config = if matches!(&cli.command, Command::Serve) {
        Config::load_for_serve(cli.config.as_deref())?
    } else {
        Config::load(cli.config.as_deref())?
    };
    init_logging(&config);

    match cli.command {
        Command::Serve => media_sorterr_server::serve(config).await,
        Command::Scan { wait, json } => {
            if wait && config.scan.settle_max_wait_secs == 0 {
                config.scan.settle_max_wait_secs = 30;
            }
            if !wait {
                config.scan.settle_max_wait_secs = 0;
            }
            let engine = build_engine(&config)?;
            let progress = analysis_progress_printer();
            let plan = engine.analyze(progress).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&plan)?);
            } else {
                print_plan_summary(&plan);
            }
            Ok(())
        }
        Command::ScanArchive { json } => {
            let engine = build_engine(&config)?;
            let progress = analysis_progress_printer();
            let plan = engine.analyze_archive(progress).await?;
            if json {
                println!("{}", serde_json::to_string_pretty(&plan)?);
            } else {
                print_plan_summary(&plan);
            }
            Ok(())
        }
        Command::Plans => {
            let store = StateStore::from_config(&config);
            let plans = store.list_plans()?;
            if plans.is_empty() {
                println!("no plans in {}", store.plans_dir().display());
                return Ok(());
            }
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
            Ok(())
        }
        Command::Show { batch_id } => {
            let store = StateStore::from_config(&config);
            let plan = store.load_plan(&batch_id)?;
            println!("{}", serde_json::to_string_pretty(&plan)?);
            Ok(())
        }
        Command::Approve { batch_id, all } => {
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
            println!(
                "approved {} with {} approved item(s), {} denied",
                batch_id, plan.summary.approved, plan.summary.denied
            );
            Ok(())
        }
        Command::Execute {
            batch_id,
            mode,
            dry_run,
        } => {
            let engine = build_engine(&config)?;
            let mode = mode.map(Into::into);
            let progress = execution_progress_printer();
            let run = engine.execute(&batch_id, mode, dry_run, progress).await?;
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
                .filter(|e| e.status == media_sorterr_core::types::RunItemStatus::Failed)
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
            Ok(())
        }
        Command::Rollback { batch_id } => {
            let engine = build_engine(&config)?;
            let progress = execution_progress_printer();
            let run = engine.rollback(&batch_id, progress).await?;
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
            Ok(())
        }
        Command::Config => {
            println!("{}", serde_json::to_string_pretty(&config.redacted())?);
            Ok(())
        }
    }
}

fn build_engine(config: &Config) -> Result<Engine> {
    media_sorterr_media::build_engine(config.clone())
}

fn init_logging(config: &Config) {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new(config.logging.level.clone()));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr);
    if config.logging.json {
        let _ = builder.json().try_init();
    } else {
        let _ = builder.try_init();
    }
}

fn analysis_progress_printer() -> impl Fn(AnalysisProgress) + Send + Sync {
    let state = Arc::new(Mutex::new((AnalysisStage::Scanning, 0usize)));
    move |progress: AnalysisProgress| {
        let mut last = state.lock().unwrap_or_else(|e| e.into_inner());
        let should_print = last.0 != progress.stage
            || progress.done == progress.total
            || progress.done >= last.1.saturating_add(100)
            || progress.total == 0;
        if should_print {
            eprintln!(
                "[{:<16}] {:>5}/{:<5} {}",
                progress.stage.as_str(),
                progress.done,
                progress.total,
                progress.message
            );
            *last = (progress.stage, progress.done);
        }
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

fn print_plan_summary(plan: &media_sorterr_core::types::AnalysisPlan) {
    println!("plan:    {}", plan.batch_id);
    println!("kind:    {}", plan.kind.as_str());
    println!("status:  {:?}", plan.status);
    println!("source:  {}", plan.landing_zone.display());
    println!("archive: {}", plan.archive_root.display());
    println!(
        "items:   {} total, {} pending, {} approved, {} denied",
        plan.summary.items, plan.summary.pending, plan.summary.approved, plan.summary.denied
    );
    println!(
        "clusters: {} ({} low confidence), duplicates: {}",
        plan.summary.clusters, plan.summary.low_confidence_clusters, plan.summary.duplicates
    );
    if plan.requires_review() {
        println!("\nreview recommended:");
        for cluster in plan.clusters.iter().filter(|c| c.low_confidence).take(10) {
            println!(
                "  {} {:.0}% {} ({} items)",
                cluster.id,
                cluster.confidence * 100.0,
                cluster.label.value.as_deref().unwrap_or("unlabelled"),
                cluster.item_ids.len()
            );
        }
    }
    for warning in &plan.warnings {
        println!("warning: {warning}");
    }
    println!(
        "\nNext: review in the Web GUI (`media-sorterr serve`) or inspect with \
         `media-sorterr show {}`.",
        plan.batch_id
    );
}

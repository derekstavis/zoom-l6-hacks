//! Reproducible suite driver. All guest runners are supervised child processes.
mod accounting;
mod address;
mod baseline;
mod cache;
mod case;
mod catalog;
mod config;
mod fixture;
mod gui_capture;
mod gui_probe;
mod hashing;
mod identity;
mod nodes;
mod patch_matrix;
mod patch_parity;
mod pins;
mod plan;
mod progress;
mod records;
mod report;
mod retention;
mod schedule;
mod schema;
mod screen_gif;
mod select;
mod supervise;
mod tools;
mod update;
mod website;

use cache::RunCache;
use case::{Context, run_case};
use catalog::Case;
use config::{Config, load_config};
use fixture::case_fixture;
use hashing::{files, hash};
use l6fw::Model;
use l6max_host::engine::Options;
use report::{CaseResult, Outcome};
use schedule::schedule;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use smoke_core::{Backend, Scenario};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use supervise::{interrupt, supervise};

#[derive(clap::Args)]
struct Args {
    #[arg(skip)]
    command: String,
    #[arg(long, default_value = l6max_host::config::FILE_NAME)]
    config: PathBuf,
    #[arg(long, default_value = "quick")]
    suite: String,
    #[arg(skip)]
    suite_given: bool,
    /// Keep generated cases that install this patch.
    #[arg(long)]
    patch: Option<String>,
    /// Case IDs or globs, separated by commas.
    #[arg(long)]
    case: Option<String>,
    #[arg(long, default_value = "headless", value_parser = ["headless", "gui", "both"])]
    backend: String,
    #[arg(skip)]
    backend_given: bool,
    #[arg(long, default_value = "all", value_parser = ["l6", "l6max", "all"])]
    model: String,
    #[arg(skip)]
    model_given: bool,
    #[arg(long, value_name = "NEW_DIR")]
    output: Option<PathBuf>,
    #[arg(long = "no-build", action = clap::ArgAction::SetFalse)]
    build: bool,
    #[arg(long = "jobs", default_value_t = default_jobs(), value_parser = clap::value_parser!(u64).range(1..))]
    job_count: u64,
    #[arg(skip)]
    jobs: usize,
    #[arg(skip)]
    jobs_given: bool,
    #[arg(long)]
    qemu: Option<PathBuf>,
    /// Run the HLE's guest clock this many times faster than real time, at
    /// most. Needs `--qemu` to name the HLE.
    #[arg(long, value_name = "SPEED", value_parser = l6max_host::engine::parse_hle_speed)]
    hle_speed: Option<f64>,
    #[arg(long)]
    app: Option<PathBuf>,
    #[arg(long, default_value = "text", value_parser = ["text", "json"])]
    format: String,
    #[arg(skip)]
    json: bool,
    #[arg(long, default_value_t = 0)]
    retries: usize,
    #[arg(long)]
    strict: bool,
    #[arg(long, value_parser = select::Shard::parse)]
    shard: Option<select::Shard>,
    #[arg(long, conflicts_with_all = ["suite", "case"])]
    rerun: Option<PathBuf>,
    #[arg(long = "only", value_name = "OUTCOMES")]
    only_values: Option<String>,
    #[arg(skip)]
    only: Vec<Outcome>,
    /// Build fixtures and compute their identities without booting.
    #[arg(long)]
    fixtures_only: bool,
    #[arg(long)]
    no_cache: bool,
    /// Keep built artifacts in DIRECTORY between runs. Runs from any
    /// checkout may share it.
    #[arg(long, value_name = "DIRECTORY")]
    cache: Option<PathBuf>,
    /// Replace changed or missing display references for review.
    #[arg(long)]
    update_references: bool,
    /// Keep every artifact of passing cases. By default a passing case keeps
    /// only its results, identities, logs and display captures.
    #[arg(long)]
    keep_artifacts: bool,
    /// Find results in earlier runs: a run directory, its `results.json`, or
    /// published `accounting.json`. A test whose key a record holds is up to
    /// date and does not run. Repeat to add records.
    #[arg(long, value_name = "RUN")]
    records: Vec<PathBuf>,
    /// Build every artifact instead of predicting it from records, and fail
    /// if one differs from a record of the same key.
    #[arg(long)]
    verify: bool,
    /// Treat tests and artifacts whose address matches GLOB as stale. Repeat
    /// or separate globs with commas.
    #[arg(long, value_name = "GLOB")]
    force: Vec<String>,
    /// Leave the committed baseline unchanged.
    #[arg(long)]
    no_record: bool,
    /// With `plan`, show the inputs of the tests whose address matches GLOB,
    /// role by role, against their records.
    #[arg(long, value_name = "GLOB")]
    explain: Option<String>,
    #[arg(long = "resource-accounting", value_name = "DIRECTORY", num_args = 0..=1)]
    accounting: Option<Option<PathBuf>>,
    #[arg(skip)]
    resource_accounting: bool,
    #[arg(skip)]
    accounting_output: Option<PathBuf>,
}

impl Args {
    fn resolve(mut self, command: &str, matches: &clap::ArgMatches) -> Result<Self, String> {
        use clap::parser::ValueSource;
        let given = |id| matches.value_source(id) == Some(ValueSource::CommandLine);
        self.command = command.into();
        self.suite_given = given("suite");
        self.backend_given = given("backend");
        self.model_given = given("model");
        self.json = self.format == "json";
        self.jobs = usize::try_from(self.job_count).map_err(|_| "job count is too large")?;
        self.jobs_given = given("job_count");
        self.only = self
            .only_values
            .as_deref()
            .map(select::parse_outcomes)
            .transpose()?
            .unwrap_or_else(|| select::RERUN_DEFAULT.to_vec());
        self.resource_accounting = self.accounting.is_some();
        self.accounting_output = self.accounting.take().flatten();
        if let Some(directory) = &self.accounting_output {
            if self.command != "run" || self.fixtures_only {
                return Err("--resource-accounting DIRECTORY requires an executed test run".into());
            }
            if !directory.is_dir() {
                return Err(format!(
                    "accounting output is not an existing directory: {}",
                    directory.display()
                ));
            }
        }
        if self.rerun.is_some() && !self.backend_given {
            self.backend = "both".into();
        }
        Ok(self)
    }
}

#[derive(clap::Parser)]
#[command(
    about = "Run and inspect LiveTrak emulator scenarios",
    arg_required_else_help = true,
    args_override_self = true
)]
struct Cli {
    #[command(subcommand)]
    command: CliCommand,
}

#[derive(clap::Subcommand)]
enum CliCommand {
    /// List the case catalog or preview a filtered job selection.
    List(Args),
    /// Validate job selection and local configuration.
    Check(Args),
    /// Execute a suite or selection of cases.
    Run(Args),
    /// Show which tests are new, stale or up to date and why, building only
    /// the artifacts that decide it; runs nothing.
    Plan(Args),
    /// Write the scenario schemas.
    Schema,
    /// Follow a run's progress stream.
    Watch { run_directory: PathBuf },
    /// Manage the local fixture cache.
    Cache {
        #[command(subcommand)]
        command: CacheCommand,
    },
    /// Observe the display during scripted interaction.
    Probe {
        #[command(subcommand)]
        command: ProbeCommand,
    },
    /// Capture an LCD animation or a GUI screenshot.
    Capture {
        #[command(subcommand)]
        command: CaptureCommand,
    },
    #[command(name = "__scenario", hide = true)]
    Scenario(ScenarioChild),
    #[command(name = "__supervised-din-scenario", hide = true)]
    SupervisedDinScenario(ScenarioChild),
    #[command(name = "__campaign-member", hide = true)]
    CampaignMember { request: PathBuf },
}

#[derive(clap::Subcommand)]
enum CacheCommand {
    /// Remove every entry of a cache kept with `--cache`.
    Clean {
        #[arg(long, value_name = "DIRECTORY")]
        cache: PathBuf,
    },
}

#[derive(clap::Subcommand)]
enum ProbeCommand {
    Gui(gui_probe::Args),
}

#[derive(clap::Subcommand)]
enum CaptureCommand {
    Gui(gui_capture::Args),
    Screen(screen_gif::Args),
}

#[derive(clap::Args)]
struct ScenarioChild {
    scenario: PathBuf,
    #[command(flatten)]
    engine: l6max_host::engine::EngineArgs,
}

/// A quarter of the cores: headroom for each guest and its scenario process.
fn default_jobs() -> u64 {
    thread::available_parallelism().map_or(1, |cores| (cores.get() / 4).max(1) as u64)
}

#[cfg(test)]
fn parse_args(arguments: impl IntoIterator<Item = String>) -> Result<Args, String> {
    use clap::{CommandFactory, FromArgMatches};
    let matches = Cli::command()
        .try_get_matches_from(std::iter::once("l6test".to_owned()).chain(arguments))
        .map_err(|error| error.to_string())?;
    let (name, sub) = matches.subcommand().ok_or("missing subcommand")?;
    let args = Args::from_arg_matches(sub).map_err(|error| error.to_string())?;
    args.resolve(name, sub)
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let command = format!("git {}", args.join(" "));
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .output()
        .map_err(|error| format!("{command}: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "{command}: {} ({})",
            String::from_utf8_lossy(&output.stderr).trim(),
            output.status
        ));
    }
    Ok(output.stdout)
}

/// How a run names itself in the records it leaves: its tooling commit,
/// `+` when the working tree differs from it, and its UTC date. It names no
/// machine or path.
fn run_label(root: &Path) -> Result<String, String> {
    let commit = git(root, &["rev-parse", "--short=8", "HEAD"])?;
    let dirty = !git(root, &["status", "--porcelain", "--untracked-files=no"])?.is_empty();
    let days = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_secs()
        / 86_400;
    let (year, month, day) = civil_date(days as i64);
    Ok(format!(
        "{}{} {year:04}-{month:02}-{day:02}",
        String::from_utf8_lossy(&commit).trim(),
        if dirty { "+" } else { "" }
    ))
}

/// The proleptic Gregorian date `days` after 1970-01-01.
fn civil_date(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

fn git_provenance(root: &Path) -> Result<Value, String> {
    let commit = git(root, &["rev-parse", "HEAD"])?;
    let status = git(root, &["status", "--short"])?;
    let diff = git(root, &["diff", "--binary", "HEAD"])?;
    let names = git(root, &["ls-files", "-z", "--others", "--exclude-standard"])?;
    let names = std::str::from_utf8(&names).map_err(|error| format!("untracked paths: {error}"))?;
    let mut untracked = BTreeMap::new();
    for name in names.split_terminator('\0') {
        let path = root.join(name);
        if path.is_file() {
            untracked.insert(name, hash(&path)?);
        }
    }
    Ok(json!({
        "tooling_commit": String::from_utf8_lossy(&commit).trim(),
        "working_tree": String::from_utf8_lossy(&status).trim_end(),
        "tracked_diff_sha256": format!("{:x}", Sha256::digest(diff)),
        "untracked": untracked,
    }))
}

fn child_scenario(args: ScenarioChild, supervised_din: bool) -> Result<(), String> {
    let options = Options::from_cli(args.engine)?;
    let scenario = Scenario::load_for_case(&args.scenario)?;
    if scenario
        .step
        .iter()
        .any(|step| matches!(step.action, smoke_core::Action::PatchParityPrepare))
    {
        patch_parity::run(scenario, options)
    } else {
        if supervised_din {
            smoke_core::run_supervised_din(scenario, options)
        } else {
            smoke_core::run(scenario, options)
        }
    }
}
struct RunJournal(PathBuf, bool);
impl Drop for RunJournal {
    fn drop(&mut self) {
        let path = self.0.join(report::RESULTS);
        let mut report = fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .unwrap_or_else(|| json!({"schema":report::SCHEMA}));
        if report.get("outcome").is_none() || report["outcome"] == "RUNNING" {
            report["outcome"] = json!("BLOCKED");
            report["error"] = json!(
                "driver exited before suite completion; inspect invocation/build logs and the terminal error"
            );
            let _ = fs::write(&path, serde_json::to_vec_pretty(&report).unwrap());
        }
        if self.1 && !self.0.join("accounting.json").exists() {
            let cases = report::read_results(&path).unwrap_or_default();
            if let Err(error) = accounting::write(
                &self.0,
                report["outcome"].as_str().unwrap_or("BLOCKED"),
                &cases,
            ) {
                tracing::warn!(%error, "could not write resource accounting");
            }
        }
    }
}
fn select_jobs(
    catalog: &catalog::Catalog,
    args: &Args,
    rerun: Option<&select::Rerun>,
) -> Result<Vec<(usize, l6fw::Model, Backend)>, String> {
    let suite = catalog.suites.members(&args.suite)?;
    let cases: Vec<_> = catalog
        .cases
        .iter()
        .enumerate()
        .filter(|(_, c)| match (rerun, &args.case) {
            (Some(rerun), _) => rerun.has_case(&c.id),
            (None, Some(selection)) => {
                select::case_matches(selection, &c.id)
                    && (!args.suite_given || c.suites.iter().any(|s| suite.contains(s)))
            }
            (None, None) => c.suites.iter().any(|s| suite.contains(s)),
        })
        .filter(|(_, c)| {
            args.patch
                .as_deref()
                .is_none_or(|patch| catalog.patch_selects(&c.id, patch))
        })
        .collect();
    if let Some(patch) = &args.patch
        && !catalog.generated.iter().any(|c| c.installs.contains(patch))
    {
        return Err(format!("--patch {patch}: no generated case installs it"));
    }
    if let (None, Some(selection)) = (rerun, &args.case) {
        let ids: Vec<&str> = catalog.cases.iter().map(|c| c.id.as_str()).collect();
        let unmatched = select::unmatched(selection, &ids);
        if !unmatched.is_empty() {
            return Err(format!("--case matches no case: {}", unmatched.join(", ")));
        }
    }
    if cases.is_empty() {
        return Err("no cases selected".into());
    }
    let requested: &[_] = match args.backend.as_str() {
        "both" => &[Backend::Headless, Backend::Gui],
        "gui" => &[Backend::Gui],
        _ => &[Backend::Headless],
    };
    let mut jobs = Vec::new();
    for (index, case) in cases {
        let scenario = catalog.scenarios.get(&case.id)?;
        for model in case
            .models
            .iter()
            .copied()
            .filter(|m| args.model == "all" || m.name() == args.model)
        {
            for backend in catalog::backends(case, scenario, requested) {
                if args
                    .shard
                    .is_some_and(|s| !s.contains(&case.id, model, backend))
                    || rerun.is_some_and(|r| {
                        !requested.contains(&backend) || !r.contains(&case.id, model, backend)
                    })
                {
                    continue;
                }
                jobs.push((index, model, backend));
            }
        }
    }
    if jobs.is_empty() {
        return Err("no model/case combinations selected".into());
    }
    Ok(jobs)
}

fn execute(args: Args) -> Result<i32, String> {
    let root = l6max_host::paths::repository_root();
    let catalog_started = Instant::now();
    let mut catalog = catalog::load(root)?;
    let catalog_s = catalog_started.elapsed().as_secs_f64();
    let rerun = args
        .rerun
        .as_ref()
        .map(|report| select::Rerun::load(report, &args.only))
        .transpose()?;
    if rerun.as_ref().is_some_and(select::Rerun::is_empty) {
        return Err("the report has no results with the selected outcomes".into());
    }
    let filter_list = args.case.is_some()
        || args.suite_given
        || args.patch.is_some()
        || args.backend_given
        || args.model_given
        || args.rerun.is_some()
        || args.shard.is_some();
    let selection_started = Instant::now();
    if args.command == "list" && filter_list {
        let selected = select_jobs(&catalog, &args, rerun.as_ref())?;
        if args.json {
            let rows = selected
                .into_iter()
                .map(|(index, model, backend)| {
                    catalog::selected_row(&catalog, &catalog.cases[index], model, backend)
                })
                .collect::<Result<Vec<_>, _>>()?;
            println!(
                "{}",
                serde_json::to_string_pretty(&rows).map_err(|error| error.to_string())?
            );
        } else {
            for (index, model, backend) in selected {
                let case = &catalog.cases[index];
                println!(
                    "{:<24} {:<12} {:<8}{}{}",
                    case.id,
                    model,
                    backend,
                    if case.scenario.is_none() && case.campaign.is_empty() {
                        " [packaged app required]"
                    } else {
                        ""
                    },
                    case.blocked
                        .as_ref()
                        .map_or_else(String::new, |reason| format!(" [blocked: {reason}]"))
                );
            }
        }
        return Ok(0);
    }
    if args.command == "list" {
        if args.json {
            let rows = catalog::matrix(&catalog)?;
            println!("{}", serde_json::to_string_pretty(&rows).unwrap());
            return Ok(0);
        }
        for case in &catalog.cases {
            println!(
                "{:<24} {:<12} {}{}",
                case.id,
                case.models
                    .iter()
                    .map(|model| model.name())
                    .collect::<Vec<_>>()
                    .join(","),
                case.suites.join(","),
                if case.scenario.is_none() && case.campaign.is_empty() {
                    " [packaged app required]"
                } else {
                    ""
                }
            );
        }
        return Ok(0);
    }
    let selected = select_jobs(&catalog, &args, rerun.as_ref())?;
    let selection_s = selection_started.elapsed().as_secs_f64();
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let output = args
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("/tmp/l6smk-{stamp:x}")));
    if output.exists() {
        return Err(
            "output directory already exists; choose a new one to preserve evidence".into(),
        );
    }
    fs::create_dir_all(&output).map_err(|e| e.to_string())?;
    let output = fs::canonicalize(output).map_err(|e| e.to_string())?;
    tracing::info!(event="run_started", artifacts=%output.display(), suite=%args.suite, backend=%args.backend, model=%args.model,"smoke run started");
    let _journal = RunJournal(output.clone(), args.resource_accounting);
    let mut run_timings = report::RunTimings::default();
    run_timings.catalog_s = catalog_s;
    // Cases run from the spec in place; only the generated scenarios are
    // written, into the run, so case processes can load them.
    let generated_dir = output.join("generated");
    let started = Instant::now();
    catalog::write_generated(
        &mut catalog,
        &generated_dir,
        &selected.iter().map(|(index, _, _)| *index).collect(),
    )?;
    run_timings.generated_s = started.elapsed().as_secs_f64();
    let blocked_report = |error: &str, timings: &report::RunTimings| {
        fs::write(
            output.join(report::RESULTS),
            serde_json::to_vec_pretty(
                &json!({"schema":report::SCHEMA,"outcome":"BLOCKED","error":error,"run_timings":timings}),
            )
            .unwrap(),
        )
        .map_err(|e| e.to_string())
    };
    let preflight = || -> Result<(Config, Value), String> {
        let browser_template_source_sha256 = patch_parity::verify_embedded_templates(root)?;
        let mut config = load_config(
            &args.config,
            root,
            args.build,
            args.qemu.as_deref(),
            args.app.as_deref(),
        )?;
        if args.hle_speed.is_some() && !l6max_host::engine::is_hle(&config.qemu) {
            return Err("--hle-speed needs --qemu to name the HLE: QEMU runs in real time".into());
        }
        config.hle_speed = args.hle_speed;
        let _shared = l6max_host::shared_memory::SharedRam::new(2048).map_err(|e| {
            format!("shared memory unavailable: {e}; rerun with the required sandbox permissions")
        })?;
        let mut manifest = json!({"schema":report::SCHEMA,"qemu":config.qemu,"qemu_sha256":config.qemu_sha256,"qemu_provenance":"explicitly pinned external binary; build source not attested","scenario_files":catalog::spec_dirs(root)?.iter().map(|dir|Ok((dir.strip_prefix(root).unwrap().display().to_string(),files(dir)?))).collect::<Result<BTreeMap<_,_>,String>>()?,"generated_scenarios":files(&generated_dir)?,"board_sources":files(&root.join("emulator/qemu/hw/arm"))?,"qemu_patches":files(&root.join("emulator/qemu/patches"))?,"logging":{"format":env::var("L6_LOG_FORMAT").unwrap_or_else(|_|"json".into()),"filter":env::var("RUST_LOG").unwrap_or_else(|_|l6max_host::logging::DEFAULT_FILTER.into())},"driver_sha256":hash(&env::current_exe().map_err(|e|e.to_string())?)?,"suite":args.suite,"case":args.case,"backend":args.backend,"model":args.model,"shard":args.shard.map(|s|format!("{}/{}",s.index,s.count)),"rerun":args.rerun,"retries":args.retries,"hle_speed":args.hle_speed});
        match git_provenance(root) {
            Ok(mut provenance) => manifest
                .as_object_mut()
                .unwrap()
                .append(provenance.as_object_mut().unwrap()),
            Err(error) => {
                tracing::warn!(%error, "Git provenance unavailable");
                manifest["git_provenance_error"] = json!(error);
                for field in [
                    "tooling_commit",
                    "working_tree",
                    "tracked_diff_sha256",
                    "untracked",
                ] {
                    manifest[field] = Value::Null;
                }
            }
        }
        manifest["browser_template_source_sha256"] = json!(browser_template_source_sha256);
        if args.resource_accounting {
            manifest["resource_accounting"] = json!(true);
        }
        Ok((config, manifest))
    };
    let started = Instant::now();
    let (config, manifest) = match preflight() {
        Ok(v) => v,
        Err(error) => {
            run_timings.preflight_s = started.elapsed().as_secs_f64();
            blocked_report(&error, &run_timings)?;
            return Err(error);
        }
    };
    fs::write(
        output.join("manifest.json"),
        serde_json::to_vec_pretty(&manifest).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    run_timings.preflight_s = started.elapsed().as_secs_f64();
    let started = Instant::now();
    if args.command == "check" {
        fs::write(
            output.join(report::RESULTS),
            serde_json::to_vec_pretty(
                &json!({"schema":report::SCHEMA,"outcome":"PASS","preflight_only":true,"selected_jobs":selected.len()}),
            )
            .unwrap(),
        )
        .map_err(|e| e.to_string())?;
        println!("Preflight passed. QEMU is pinned by binary hash for this run.");
        return Ok(0);
    }
    let mut jobs: Vec<_> = selected
        .into_iter()
        .enumerate()
        .map(|(job, (index, model, backend))| {
            let case = &catalog.cases[index];
            Job {
                case,
                model,
                backend,
                exclusive: backend == Backend::Gui,
                midi_namespace: format!("p{}-{job}", std::process::id()),
                dir: output.join(address::Address::test(&case.id, model, backend).directory_name()),
            }
        })
        .collect();
    // The prebuilt patch assets key the results of cases whose child
    // installs patches, and identify what published accounting measured.
    let patch_assets = l6patch::prebuilt::accounting::assets(root)?;
    let run_label = run_label(root)?;
    let accounting_assets = (args.accounting_output.is_some()
        && jobs
            .iter()
            .any(|job| patch_matrix::is_prebuilt(&job.case.id)))
    .then(|| patch_assets.clone());
    let progress = progress::Journal::new(&output, jobs.len());
    let mut packages = BTreeSet::new();
    let mut needs_patch_macros = false;
    for job in &jobs {
        let case = job.case;
        if case.blocked.is_some()
            || case.scenario.is_none() && case.campaign.is_empty() && config.app.is_none()
        {
            continue;
        }
        if job.backend == Backend::Gui && case.scenario.is_some() && args.command != "plan" {
            packages.insert("l6max-gui");
        }
        needs_patch_macros |= case
            .campaign
            .iter()
            .filter(|member| member.model == job.model)
            .any(|member| {
                Scenario::load(&catalog::scenario_file(&member.scenario))
                    .is_ok_and(|scenario| scenario.needs_patch_builder())
            });
        needs_patch_macros |= catalog
            .scenarios
            .get(&case.id)?
            .is_some_and(Scenario::needs_patch_builder);
    }
    run_timings.selection_s = selection_s + started.elapsed().as_secs_f64();
    // Fixture building uses the l6patch library in this process. Payload
    // compilation needs its procedural macro artifact, not the l6patch CLI.
    // Patch compilation resolves its procedural macro in the debug artifact
    // directory. GUI scenarios use the independently built release binary.
    if args.build && (!packages.is_empty() || needs_patch_macros) {
        progress.run_phase(smoke_core::progress::RunPhase::Building);
        let started = Instant::now();
        for (enabled, cargo_args) in [
            (
                needs_patch_macros,
                &["build", "--offline", "--locked", "-p", "patch-hook-macros"][..],
            ),
            (
                !packages.is_empty(),
                &[
                    "build",
                    "--offline",
                    "--locked",
                    "--release",
                    "-p",
                    "l6max-gui",
                ][..],
            ),
        ] {
            if enabled {
                let mut command = Command::new("cargo");
                command.current_dir(root).args(cargo_args);
                let built = supervise(
                    command,
                    &output,
                    600,
                    crate::supervise::LaunchMode::FreshGroup,
                );
                run_timings.build_s = Some(started.elapsed().as_secs_f64());
                if !matches!(built, Ok(true)) {
                    let error = built
                        .err()
                        .unwrap_or_else(|| "build failed; inspect stdout.log/stderr.log".into());
                    blocked_report(&error, &run_timings)?;
                    return Err(error);
                }
            }
        }
    }
    progress.run_phase(smoke_core::progress::RunPhase::Staging);
    let started = Instant::now();
    // Resolve Cargo's actual output directory; CARGO_TARGET_DIR or workspace
    // configuration must not make us copy an older binary from root/target.
    let metadata = Command::new("cargo")
        .current_dir(root)
        .args([
            "metadata",
            "--offline",
            "--locked",
            "--no-deps",
            "--format-version",
            "1",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !metadata.status.success() {
        return Err("cargo metadata failed while resolving built executables".into());
    }
    let metadata: Value = serde_json::from_slice(&metadata.stdout).map_err(|e| e.to_string())?;
    let target_dir = PathBuf::from(
        metadata["target_directory"]
            .as_str()
            .ok_or("Cargo metadata omitted target_directory")?,
    );
    let built_dir = target_dir.join("debug");
    fs::create_dir_all(output.join("bin")).map_err(|e| e.to_string())?;
    fs::copy(
        env::current_exe().map_err(|e| e.to_string())?,
        output.join("bin/l6test"),
    )
    .map_err(|e| e.to_string())?;
    for package in packages {
        let source = target_dir.join("release").join(package);
        fs::copy(&source, output.join("bin").join(package))
            .map_err(|e| format!("cannot stage release executable {}: {e}", source.display()))?;
    }
    if args.no_cache && args.cache.is_some() {
        return Err("--no-cache and --cache cannot be combined".into());
    }
    let cache = if args.no_cache {
        RunCache::disabled(output.join("cache"))
    } else if let Some(path) = &args.cache {
        RunCache::persistent(path)?
    } else {
        RunCache::new(output.join("cache"))
    };
    run_timings.staging_s = started.elapsed().as_secs_f64();
    let baseline = baseline::Baseline::load(root)?;
    let mut records = records::Records::load(&args.records)?;
    records.add_baseline(&baseline);
    tracing::info!(results = records.len(), "loaded records");
    let keys = records::Keys {
        patch_assets: patch_assets.clone(),
        records: Some(records),
        force: args.force.join(","),
    };
    let pins = pins::Pins::default();
    let tools = tools::Tools::load(root)?;
    let nodes = nodes::Nodes::new(&cache, &pins, &tools, keys.records.as_ref(), &output)
        .with_force(&keys.force);
    let ctx = Context {
        nested_campaign: false,
        root,
        output: &output,
        config: &config,
        cache: &cache,
        patch_artifact_dir: &built_dir,
        fixtures_only: args.fixtures_only,
        plan_only: args.command == "plan",
        update_references: args.update_references,
        verify: args.verify,
        resource_accounting: args.resource_accounting,
        keys: Some(&keys),
        threads: 1,
        guests: None,
        pins: &pins,
        nodes: &nodes,
        scenarios: &catalog.scenarios,
    };
    let run_job = |job: &Job, gate: &schedule::Gate| -> CaseResult {
        let ctx = Context {
            guests: Some(gate),
            threads: gate.share(),
            ..ctx
        };
        let progress_case = smoke_core::progress::CaseId {
            case: job.case.id.clone(),
            model: job.model,
            backend: job.backend,
        };
        let case_span = tracing::info_span!("smoke_case",case=%job.case.id,model=%job.model,backend=job.backend.name(),artifacts=%job.dir.display());
        let _entered = case_span.enter();
        tracing::info!(event = "case_started", "case started");
        let fixture = catalog
            .scenarios
            .get(&job.case.id)
            .and_then(|scenario| case_fixture(&config, job.model, &job.case.id, scenario));
        let result = match fixture {
            Ok(fixture) => report::with_retries(args.retries, |attempt| {
                let (dir, namespace) = if attempt == 1 {
                    (job.dir.clone(), job.midi_namespace.clone())
                } else {
                    (
                        PathBuf::from(format!("{}.attempt-{attempt}", job.dir.display())),
                        format!("{}-a{attempt}", job.midi_namespace),
                    )
                };
                let id = smoke_core::progress::AttemptId {
                    case: progress_case.clone(),
                    attempt: attempt as u32,
                };
                progress.attempt_started(
                    id.clone(),
                    dir.strip_prefix(&output)
                        .expect("attempt lives in run directory")
                        .join("progress.jsonl"),
                );
                progress.attempt_phase(id.clone(), smoke_core::progress::Phase::PreparingFixture);
                let result = run_case(
                    &ctx,
                    &fixture,
                    job.case,
                    job.backend,
                    &dir,
                    &namespace,
                    &id,
                    &progress,
                    None,
                );
                progress.attempt_finished(id, result.outcome);
                result
            }),
            Err(detail) => CaseResult {
                detail,
                ..CaseResult::new(&job.case.id, job.model, job.backend, &job.dir)
            },
        };
        let mut result = result;
        if result.outcome == Outcome::Pass
            && result.phase == report::Phase::Execute
            && !args.keep_artifacts
        {
            match retention::prune(&result.artifacts) {
                Ok(bytes) => tracing::debug!(bytes, "pruned passing case artifacts"),
                Err(error) => tracing::warn!(%error, "could not prune passing case artifacts"),
            }
        }
        if let Ok(list) = fs::read_to_string(
            result
                .artifacts
                .join(smoke_core::devices::UPDATED_REFERENCES_FILE),
        ) {
            result.updated_references = list.lines().map(str::to_owned).collect();
        }
        match result.outcome {
            Outcome::Pass => {
                tracing::info!(event="case_finished",outcome=%result.outcome,detail=%result.detail,seconds=result.duration_s,"case completed")
            }
            Outcome::Blocked | Outcome::Xfail | Outcome::Flaky => {
                tracing::warn!(event="case_finished",outcome=%result.outcome,detail=%result.detail,seconds=result.duration_s,"case incomplete")
            }
            _ => {
                tracing::error!(event="case_finished",outcome=%result.outcome,detail=%result.detail,seconds=result.duration_s,"case failed")
            }
        }
        progress.case_finished(progress_case, result.outcome);
        result
    };
    // Queue shareable cases first so an exclusive one never idles the pool.
    jobs.sort_by_key(|job| job.exclusive);
    progress.run_phase(smoke_core::progress::RunPhase::Executing);
    let started = Instant::now();
    // Artifacts and keys are host work and run across every core; only
    // booting a guest is limited to --jobs. --jobs 1 stays sequential.
    let cores = thread::available_parallelism().map_or(1, |cores| cores.get());
    // An HLE machine needs a fraction of a core, so unless --jobs says
    // otherwise an HLE run boots a guest per core.
    let guest_jobs = if !args.jobs_given && l6max_host::engine::is_hle(&config.qemu) {
        cores
    } else {
        args.jobs
    };
    let workers = if guest_jobs > 1 { cores } else { 1 };
    // The running snapshot is for people watching a long run. Writing it
    // after every result would serialize up-to-date tests, which finish in
    // microseconds, behind a rewrite of every result so far.
    let snapshot = std::sync::Mutex::new(None::<Instant>);
    let results = schedule(
        &jobs,
        workers,
        guest_jobs,
        cores,
        |job| job.exclusive,
        run_job,
        |finished| {
            let mut last = snapshot.lock().unwrap();
            if last.is_some_and(|last| last.elapsed() < std::time::Duration::from_secs(10)) {
                return Ok(());
            }
            *last = Some(Instant::now());
            let finished: Vec<CaseResult> = finished.iter().map(|r| (*r).clone()).collect();
            fs::write(
                output.join(report::RESULTS),
                serde_json::to_vec_pretty(&report::report(
                    "RUNNING",
                    &finished,
                    json!({"run": run_label}),
                ))
                .unwrap(),
            )
            .map_err(|e| e.to_string())
        },
    )?;
    run_timings.cases_s = started.elapsed().as_secs_f64();
    if args.command == "plan" {
        let lineage = nodes.lineage();
        write_artifacts(&output, &lineage)?;
        return write_plan(
            &output,
            &results,
            keys.records.as_ref(),
            &lineage,
            &nodes.mismatches(),
            args.explain.as_deref(),
        );
    }
    // Cases compare executables by file stamp; confirm their content once.
    let changed = pins.changed();
    let mut results = results;
    if !changed.is_empty() {
        let names = changed
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ");
        tracing::error!(%names, "an executable changed during the run");
        for result in results
            .iter_mut()
            .filter(|result| result.phase == report::Phase::Execute && result.recorded_in.is_none())
        {
            result.outcome = Outcome::Blocked;
            result.detail = format!("{names} changed during the run; result is invalid");
        }
    }
    let (mut outcome, mut code) = report::summarize(&results, args.strict);
    // A node that differs from a record of its key makes every prediction
    // from that record suspect.
    let mismatches = nodes.mismatches();
    if !mismatches.is_empty() {
        for mismatch in &mismatches {
            tracing::error!(%mismatch, "artifact differs from its record");
        }
        outcome = Outcome::Fail;
        code = code.max(1);
    }
    let cache_stats = cache.stats();
    let report = report::report(
        &outcome.to_string(),
        &results,
        json!({"run": run_label, "cache": cache_stats, "strict": args.strict, "fixtures_only": args.fixtures_only, "run_timings": run_timings, "mismatches": mismatches}),
    );
    fs::write(
        output.join(report::RESULTS),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    let lineage = nodes.lineage();
    write_artifacts(&output, &lineage)?;
    if args.command == "run"
        && !args.no_record
        && !args.fixtures_only
        && !args.update_references
        && mismatches.is_empty()
    {
        let mut baseline = baseline;
        baseline.update(
            &results,
            &catalog::keyed_tests(&catalog, None)?,
            &lineage,
            &run_label,
        );
        baseline.write(root)?;
    }
    if args.resource_accounting {
        let assets = accounting_assets.as_deref();
        if outcome == Outcome::Pass && assets.is_some() {
            let current = l6patch::prebuilt::accounting::assets(root);
            if current.as_deref().ok() != assets {
                accounting::write_run(&output, None, outcome, &results, assets, Some(&run_label))?;
                return Err("prebuilt assets changed or became unreadable during the run; external accounting left unchanged".into());
            }
        }
        accounting::write_run(
            &output,
            args.accounting_output.as_deref(),
            outcome,
            &results,
            assets,
            Some(&run_label),
        )?;
    }
    report::write_summary(
        &output.join("summary.md"),
        outcome,
        &results,
        &cache_stats,
        args.fixtures_only,
        &run_timings,
    )?;
    progress.complete(outcome);
    Ok(code)
}
/// Write `artifacts.json`: the nodes this run's tests depend on, by key.
fn write_artifacts(output: &Path, lineage: &BTreeMap<String, nodes::Node>) -> Result<(), String> {
    fs::write(
        output.join(report::ARTIFACTS),
        serde_json::to_vec_pretty(&json!({"schema": 1, "nodes": lineage}))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())
}

/// Write `plan.json` and print which tests are new, stale or up to date,
/// and why the stale ones are.
fn write_plan(
    output: &Path,
    results: &[CaseResult],
    records: Option<&records::Records>,
    lineage: &BTreeMap<String, nodes::Node>,
    mismatches: &[String],
    explain: Option<&str>,
) -> Result<i32, String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    let mut causes: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    let tests = results
        .iter()
        .map(|result| {
            let recorded = records.and_then(|records| records.test(&result.test));
            let (state, cause) = match (result.outcome, result.detail.as_str()) {
                (Outcome::Pass, detail) if detail.starts_with("plan: up to date") => {
                    ("up to date", None)
                }
                (Outcome::Pass, _) => match recorded {
                    None => ("new", None),
                    Some((key, before)) => (
                        "stale",
                        Some(if result.backend == Backend::Gui {
                            "GUI tests always run".to_owned()
                        } else if result.inputs.is_empty() {
                            "not keyed".to_owned()
                        } else if *before != result.inputs {
                            records::cause(&result.inputs, before, lineage, records.unwrap())
                        } else if result.key.as_ref() != Some(key) {
                            "the test key format changed".to_owned()
                        } else {
                            "recorded without measurements".to_owned()
                        }),
                    ),
                },
                (Outcome::Blocked, _) => ("blocked", None),
                _ => ("failed", None),
            };
            *counts.entry(state).or_default() += 1;
            if let Some(cause) = &cause {
                causes.entry(cause.clone()).or_default().push(&result.test);
            }
            json!({
                "test": result.test,
                "case": result.case,
                "model": result.model,
                "backend": result.backend,
                "state": state,
                "cause": cause,
                "detail": result.detail,
                "key": result.key,
                "inputs": result.inputs,
            })
        })
        .collect::<Vec<_>>();
    fs::write(
        output.join("plan.json"),
        serde_json::to_vec_pretty(&json!({"schema": 2, "tests": tests, "mismatches": mismatches}))
            .map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    for (cause, tests) in &causes {
        println!("~ {cause} ({} tests)", tests.len());
        for test in tests.iter().take(5) {
            println!("    {test}");
        }
        if tests.len() > 5 {
            println!("    … {} more", tests.len() - 5);
        }
    }
    for result in results {
        if result.outcome != Outcome::Pass {
            println!("! {}: {}", result.test, result.detail);
        }
    }
    let count = |state| counts.get(state).copied().unwrap_or(0);
    println!(
        "Plan: {} new, {} stale, {} up to date.",
        count("new"),
        count("stale"),
        count("up to date")
    );
    if count("blocked") + count("failed") > 0 {
        println!(
            "{} blocked, {} failed while planning.",
            count("blocked"),
            count("failed")
        );
    }
    for mismatch in mismatches {
        println!("! artifact differs from its record: {mismatch}");
    }
    if let Some(pattern) = explain {
        let empty = records::Records::default();
        let records = records.unwrap_or(&empty);
        for result in results
            .iter()
            .filter(|result| select::case_matches(pattern, &result.test))
        {
            print!("{}", records::explain(result, lineage, records));
        }
    }
    fs::write(
        output.join("changes.mmd"),
        records::changes_diagram(&causes),
    )
    .map_err(|e| e.to_string())?;
    println!("Plan written to {}", output.join("plan.json").display());
    Ok(i32::from(
        count("failed") + count("blocked") > 0 || !mismatches.is_empty(),
    ))
}
struct Job<'a> {
    case: &'a Case,
    model: Model,
    backend: Backend,
    exclusive: bool,
    midi_namespace: String,
    dir: PathBuf,
}
fn main() {
    use clap::{CommandFactory, FromArgMatches};
    let mut command = Cli::command();
    let matches = command.get_matches_mut();
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|error| error.exit());
    if let CliCommand::Watch { run_directory } = cli.command {
        if let Err(error) = progress::watch(run_directory) {
            eprintln!("{error}");
            std::process::exit(2);
        }
        return;
    }
    if let Err(error) = l6max_host::logging::init(l6max_host::logging::Format::Json) {
        eprintln!("{error}");
        std::process::exit(2);
    }
    let context = l6max_host::logging::context("driver");
    let _entered = context.enter();
    let (name, sub) = matches.subcommand().expect("required subcommand");
    let root = l6max_host::paths::repository_root();
    let result = match cli.command {
        CliCommand::Schema => schema::write(root).map(|()| 0),
        CliCommand::Cache {
            command: CacheCommand::Clean { cache },
        } => RunCache::clean(&cache).map(|removed| {
            println!(
                "{}",
                if removed {
                    "Removed the cached artifacts."
                } else {
                    "The cache is empty."
                }
            );
            0
        }),
        CliCommand::CampaignMember { request } => case::campaign_member_entry(&request).map(|()| 0),
        CliCommand::Scenario(args) => child_scenario(args, false).map(|()| 0),
        CliCommand::SupervisedDinScenario(args) => child_scenario(args, true).map(|()| 0),
        CliCommand::Probe {
            command: ProbeCommand::Gui(args),
        } => gui_probe::run(args)
            .map(|()| 0)
            .map_err(|error| error.to_string()),
        CliCommand::Capture {
            command: CaptureCommand::Gui(args),
        } => gui_capture::run(args).map(|()| 0),
        CliCommand::Capture {
            command: CaptureCommand::Screen(args),
        } => {
            let (_, screen) = sub.subcommand().expect("screen capture arguments");
            screen_gif::run(args, screen).map(|()| 0)
        }
        CliCommand::Run(args)
        | CliCommand::Plan(args)
        | CliCommand::Check(args)
        | CliCommand::List(args) => {
            unsafe {
                libc::signal(libc::SIGINT, interrupt as *const () as libc::sighandler_t);
                libc::signal(libc::SIGTERM, interrupt as *const () as libc::sighandler_t);
            }
            args.resolve(name, sub).and_then(execute)
        }
        CliCommand::Watch { .. } => unreachable!(),
    };
    match result {
        Ok(code) => std::process::exit(code),
        Err(error) if name == "__campaign-member" => {
            eprintln!("{error}");
            std::process::exit(1);
        }
        Err(error) => {
            let (event, message, code) = match (name, sub.subcommand_name()) {
                ("__scenario" | "__supervised-din-scenario", _) => {
                    ("scenario_failed", "scenario failed", 1)
                }
                ("probe", _) => ("gui_probe_failed", "GUI screen probe failed", 1),
                ("capture", Some("screen")) => (
                    "screen_capture_failed",
                    "L6max screen GIF capture failed",
                    1,
                ),
                ("capture", _) => ("gui_capture_failed", "GPUI GUI capture failed", 1),
                _ => ("run_blocked", "smoke run blocked", 2),
            };
            tracing::error!(event, %error, "{message}");
            std::process::exit(code);
        }
    }
}

#[cfg(test)]
mod run_label_tests {
    #[test]
    fn civil_dates_follow_the_gregorian_calendar() {
        assert_eq!(super::civil_date(0), (1970, 1, 1));
        assert_eq!(super::civil_date(11_016), (2000, 2, 29));
        assert_eq!(super::civil_date(20_805), (2026, 12, 18));
    }
}

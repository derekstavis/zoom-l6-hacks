//! Reproducible suite driver. All guest runners are supervised child processes.
mod accounting;
mod cache;
mod case;
mod catalog;
mod config;
mod fixture;
mod gui_capture;
mod gui_probe;
mod hashing;
mod identity;
mod patch_matrix;
mod patch_parity;
mod progress;
mod report;
mod schedule;
mod schema;
mod screen_gif;
mod select;
mod supervise;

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

struct Args {
    command: String,
    cache_action: Option<String>,
    config: PathBuf,
    suite: String,
    /// `--suite` was given: with `--case`, only that suite's cases match.
    suite_given: bool,
    /// `--patch`: generated patch cases run only if they install this patch.
    patch: Option<String>,
    case: Option<String>,
    backend: String,
    backend_given: bool,
    model: String,
    model_given: bool,
    output: Option<PathBuf>,
    build: bool,
    jobs: usize,
    qemu: Option<PathBuf>,
    app: Option<PathBuf>,
    /// `list --format json`.
    json: bool,
    retries: usize,
    strict: bool,
    shard: Option<select::Shard>,
    rerun: Option<PathBuf>,
    only: Vec<Outcome>,
    /// Build every fixture and compute identities without booting.
    fixtures_only: bool,
    /// Build every fixture per case, without the run cache.
    no_cache: bool,
    persistent_cache: Option<PathBuf>,
    /// Replace display references that are missing or differ with the
    /// rendered display, for review in the diff.
    update_references: bool,
    resource_accounting: bool,
    accounting_output: Option<PathBuf>,
}
/// Each guest runs one single-threaded TCG engine plus its scenario process.
/// Leave headroom so concurrent guests keep up with real time.
fn default_jobs() -> usize {
    thread::available_parallelism().map_or(1, |cores| (cores.get() / 4).clamp(1, 4))
}
fn parse_args(arguments: impl IntoIterator<Item = String>) -> Result<Args, String> {
    let mut args = arguments.into_iter().peekable();
    let command = args.next().unwrap_or_else(|| "help".into());
    let cache_action = if command == "cache" {
        Some(args.next().ok_or("cache needs an action: clean")?)
    } else {
        None
    };
    let mut result = Args {
        command,
        cache_action,
        config: PathBuf::from(l6max_host::config::FILE_NAME),
        suite: "quick".into(),
        suite_given: false,
        patch: None,
        case: None,
        backend: "headless".into(),
        backend_given: false,
        model: "all".into(),
        model_given: false,
        output: None,
        build: true,
        jobs: default_jobs(),
        qemu: None,
        app: None,
        json: false,
        retries: 0,
        strict: false,
        shard: None,
        rerun: None,
        only: select::RERUN_DEFAULT.to_vec(),
        fixtures_only: false,
        no_cache: false,
        persistent_cache: None,
        update_references: false,
        resource_accounting: false,
        accounting_output: None,
    };
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--config" => {
                result.config = PathBuf::from(args.next().ok_or("--config needs a file")?)
            }
            "--suite" => {
                result.suite = args.next().ok_or("--suite needs a name")?;
                result.suite_given = true;
            }
            "--case" => result.case = Some(args.next().ok_or("--case needs a name")?),
            "--patch" => result.patch = Some(args.next().ok_or("--patch needs a patch name")?),
            "--backend" => {
                result.backend = args.next().ok_or("--backend needs headless, gui or both")?;
                result.backend_given = true;
            }
            "--model" => {
                result.model = args.next().ok_or("--model needs l6, l6max or all")?;
                result.model_given = true;
            }
            "--output" => {
                result.output = Some(PathBuf::from(
                    args.next().ok_or("--output needs a directory")?,
                ))
            }
            "--no-build" => result.build = false,
            "--qemu" => {
                result.qemu = Some(PathBuf::from(args.next().ok_or("--qemu needs a binary")?))
            }
            "--app" => {
                result.app = Some(PathBuf::from(
                    args.next().ok_or("--app needs a packaged application")?,
                ))
            }
            "--format" => match args.next().as_deref() {
                Some("json") => result.json = true,
                Some("text") => result.json = false,
                _ => return Err("--format needs text or json".into()),
            },
            "--retries" => {
                result.retries = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .ok_or("--retries needs a number")?
            }
            "--strict" => result.strict = true,
            "--fixtures-only" => result.fixtures_only = true,
            "--resource-accounting" => {
                result.resource_accounting = true;
                if args.peek().is_some_and(|next| !next.starts_with('-')) {
                    result.accounting_output = args.next().map(PathBuf::from);
                }
            }
            "--no-cache" => result.no_cache = true,
            "--persistent-cache" => {
                result.persistent_cache = Some(PathBuf::from(
                    args.next().ok_or("--persistent-cache needs a directory")?,
                ))
            }
            "--update-references" => result.update_references = true,
            "--shard" => {
                result.shard = Some(select::Shard::parse(
                    &args.next().ok_or("--shard needs I/N")?,
                )?)
            }
            "--rerun" => {
                result.rerun = Some(PathBuf::from(
                    args.next()
                        .ok_or("--rerun needs a report or run directory")?,
                ))
            }
            "--only" => {
                result.only = select::parse_outcomes(&args.next().ok_or("--only needs outcomes")?)?
            }
            "--jobs" => {
                result.jobs = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .filter(|jobs| *jobs > 0)
                    .ok_or("--jobs needs a positive number")?
            }
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    if !["headless", "gui", "both"].contains(&result.backend.as_str())
        || !["l6", "l6max", "all"].contains(&result.model.as_str())
    {
        return Err("invalid backend or model".into());
    }
    if result.rerun.is_some() && result.suite_given {
        return Err("--rerun selects cases itself; do not combine it with --suite".into());
    }
    if result.rerun.is_some() && result.case.is_some() {
        return Err("--rerun selects cases itself; do not combine it with --case".into());
    }
    if let Some(directory) = &result.accounting_output {
        if result.command != "run" || result.fixtures_only {
            return Err("--resource-accounting DIRECTORY requires an executed test run".into());
        }
        if !directory.is_dir() {
            return Err(format!(
                "accounting output is not an existing directory: {}",
                directory.display()
            ));
        }
    }
    if result.rerun.is_some() && !result.backend_given {
        result.backend = "both".into();
    }
    Ok(result)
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

fn child_scenario(supervised_din: bool) -> Result<(), String> {
    let mut args = env::args_os().skip(2);
    let path = PathBuf::from(args.next().ok_or("missing scenario")?);
    let options = Options::parse_args(args)?;
    let scenario = Scenario::load_for_case(&path)?;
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
        let path = self.0.join("report.json");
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
        let scenario = catalog.scenarios.get(&case.id);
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

fn execute() -> Result<i32, String> {
    let args = parse_args(env::args().skip(1))?;
    let root = l6max_host::paths::repository_root();
    if args.command == "cache" {
        if args.cache_action.as_deref() != Some("clean") {
            return Err("unknown cache action; use cache clean".into());
        }
        let path = args
            .persistent_cache
            .as_ref()
            .ok_or("cache clean needs --persistent-cache DIRECTORY")?;
        let removed = RunCache::clean(path, root)?;
        println!(
            "{}",
            if removed {
                "Removed this checkout's fixture cache."
            } else {
                "No fixture cache for this checkout."
            }
        );
        return Ok(0);
    }
    if args.command == "schema" {
        schema::write(root)?;
        return Ok(0);
    }
    if matches!(args.command.as_str(), "help" | "--help" | "-h") {
        println!(
            "Usage: cargo l6test list [--format text|json] [selection options]\n       cargo l6test schema\n       cargo l6test watch RUN_DIRECTORY\n       cargo l6test cache clean --persistent-cache DIRECTORY\n       cargo l6test check|run [--config config.toml] [--suite NAME] [--case ID,GLOB,... | --rerun RUN [--only OUTCOMES]] [--patch NAME] [--model l6|l6max|all] [--backend headless|gui|both] [--shard I/N] [--retries N] [--strict] [--fixtures-only] [--no-cache | --persistent-cache DIRECTORY] [--update-references] [--resource-accounting [DIRECTORY]] [--output NEW_DIR] [--no-build] [--jobs N] [--qemu BINARY] [--app PACKAGED_APP]\n       cargo l6test probe gui --keys TARGET,... --volatile [engine options]\n       cargo l6test capture screen --out FILE.gif [capture options] --volatile [engine options]"
        );
        return Ok(0);
    }
    if !matches!(args.command.as_str(), "run" | "check" | "list") {
        return Err(format!(
            "unknown command {}; see cargo l6test help",
            args.command
        ));
    }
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
    catalog::write_generated(&mut catalog, &generated_dir)?;
    run_timings.generated_s = started.elapsed().as_secs_f64();
    let blocked_report = |error: &str, timings: &report::RunTimings| {
        fs::write(
            output.join("report.json"),
            serde_json::to_vec_pretty(
                &json!({"schema":report::SCHEMA,"outcome":"BLOCKED","error":error,"run_timings":timings}),
            )
            .unwrap(),
        )
        .map_err(|e| e.to_string())
    };
    let preflight = || -> Result<(Config, Value), String> {
        let browser_template_source_sha256 = patch_parity::verify_embedded_templates(root)?;
        let config = load_config(
            &args.config,
            root,
            args.build,
            args.qemu.as_deref(),
            args.app.as_deref(),
        )?;
        let _shared = l6max_host::shared_memory::SharedRam::new(2048).map_err(|e| {
            format!("shared memory unavailable: {e}; rerun with the required sandbox permissions")
        })?;
        let mut manifest = json!({"schema":report::SCHEMA,"qemu":config.qemu,"qemu_sha256":config.qemu_sha256,"qemu_provenance":"explicitly pinned external binary; build source not attested","scenario_files":catalog::spec_dirs(root)?.iter().map(|dir|Ok((dir.strip_prefix(root).unwrap().display().to_string(),files(dir)?))).collect::<Result<BTreeMap<_,_>,String>>()?,"generated_scenarios":files(&generated_dir)?,"board_sources":files(&root.join("emulator/qemu/hw/arm"))?,"qemu_patches":files(&root.join("emulator/qemu/patches"))?,"logging":{"format":env::var("L6_LOG_FORMAT").unwrap_or_else(|_|"json".into()),"filter":env::var("RUST_LOG").unwrap_or_else(|_|l6max_host::logging::DEFAULT_FILTER.into())},"driver_sha256":hash(&env::current_exe().map_err(|e|e.to_string())?)?,"suite":args.suite,"case":args.case,"backend":args.backend,"model":args.model,"shard":args.shard.map(|s|format!("{}/{}",s.index,s.count)),"rerun":args.rerun,"retries":args.retries});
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
            output.join("report.json"),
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
                dir: output.join(format!("{}-{model}-{backend}", case.id.replace('/', "-"))),
            }
        })
        .collect();
    let accounting_assets = if args.accounting_output.is_some()
        && jobs.iter().any(|job| job.case.id.ends_with(".prebuilt"))
    {
        Some(l6patch::prebuilt::accounting::assets(root)?)
    } else {
        None
    };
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
        if job.backend == Backend::Gui && case.scenario.is_some() {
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
        needs_patch_macros |= case
            .scenario
            .as_ref()
            .and_then(|path| Scenario::load(&catalog::scenario_file(path)).ok())
            .is_some_and(|scenario| scenario.needs_patch_builder());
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
    if args.no_cache && args.persistent_cache.is_some() {
        return Err("--no-cache and --persistent-cache cannot be combined".into());
    }
    let cache = if args.no_cache {
        RunCache::disabled(output.join("cache"))
    } else if let Some(path) = &args.persistent_cache {
        RunCache::persistent(path, root)?
    } else {
        RunCache::new(output.join("cache"))
    };
    run_timings.staging_s = started.elapsed().as_secs_f64();
    let ctx = Context {
        nested_campaign: false,
        root,
        output: &output,
        config: &config,
        cache: &cache,
        patch_artifact_dir: &built_dir,
        fixtures_only: args.fixtures_only,
        update_references: args.update_references,
        resource_accounting: args.resource_accounting,
    };
    let run_job = |job: &Job| -> CaseResult {
        let progress_case = smoke_core::progress::CaseId {
            case: job.case.id.clone(),
            model: job.model,
            backend: job.backend,
        };
        let case_span = tracing::info_span!("smoke_case",case=%job.case.id,model=%job.model,backend=job.backend.name(),artifacts=%job.dir.display());
        let _entered = case_span.enter();
        tracing::info!(event = "case_started", "case started");
        let fixture = job
            .case
            .scenario
            .as_ref()
            .map(|path| Scenario::load(&catalog::scenario_file(path)))
            .transpose()
            .and_then(|scenario| case_fixture(&config, job.model, &job.case.id, scenario.as_ref()));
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
    let results = schedule(
        &jobs,
        args.jobs,
        |job| job.exclusive,
        run_job,
        |finished| {
            let finished: Vec<CaseResult> = finished.iter().map(|r| (*r).clone()).collect();
            fs::write(
                output.join("report.json"),
                serde_json::to_vec_pretty(&report::report("RUNNING", &finished, json!({})))
                    .unwrap(),
            )
            .map_err(|e| e.to_string())
        },
    )?;
    run_timings.cases_s = started.elapsed().as_secs_f64();
    let (outcome, code) = report::summarize(&results, args.strict);
    let cache_stats = cache.stats();
    let report = report::report(
        &outcome.to_string(),
        &results,
        json!({"cache": cache_stats, "strict": args.strict, "fixtures_only": args.fixtures_only, "run_timings": run_timings}),
    );
    fs::write(
        output.join("report.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .map_err(|e| e.to_string())?;
    if args.resource_accounting {
        let assets = accounting_assets.as_deref();
        if outcome == Outcome::Pass && assets.is_some() {
            let current = l6patch::prebuilt::accounting::assets(root);
            if current.as_deref().ok() != assets {
                accounting::write_run(&output, None, outcome, &results, assets)?;
                return Err("prebuilt assets changed or became unreadable during the run; external accounting left unchanged".into());
            }
        }
        accounting::write_run(
            &output,
            args.accounting_output.as_deref(),
            outcome,
            &results,
            assets,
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
struct Job<'a> {
    case: &'a Case,
    model: Model,
    backend: Backend,
    exclusive: bool,
    midi_namespace: String,
    dir: PathBuf,
}
fn main() {
    let cli_args = env::args_os().skip(1).collect::<Vec<_>>();
    if cli_args.first().is_some_and(|arg| arg == "watch") {
        if let Err(error) = progress::watch(&cli_args[1..]) {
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
    if cli_args
        .first()
        .is_some_and(|arg| arg == "__campaign-member")
    {
        let result = cli_args
            .get(1)
            .ok_or_else(|| "missing campaign request".to_string())
            .and_then(|path| case::campaign_member_entry(std::path::Path::new(path)));
        if let Err(error) = result {
            eprintln!("{error}");
            std::process::exit(1);
        }
        return;
    }
    if cli_args.first().is_some_and(|arg| arg == "__scenario") {
        if let Err(error) = child_scenario(false) {
            tracing::error!(event="scenario_failed",%error,"scenario failed");
            std::process::exit(1);
        }
        return;
    }
    if cli_args
        .first()
        .is_some_and(|arg| arg == "__supervised-din-scenario")
    {
        if let Err(error) = child_scenario(true) {
            tracing::error!(event="scenario_failed",%error,"scenario failed");
            std::process::exit(1);
        }
        return;
    }
    if cli_args.len() >= 2 && cli_args[0] == "probe" && cli_args[1] == "gui" {
        if let Err(error) = gui_probe::run(cli_args[2..].to_vec()) {
            tracing::error!(event="gui_probe_failed",%error,"GUI screen probe failed");
            std::process::exit(1);
        }
        return;
    }
    if cli_args.len() >= 2 && cli_args[0] == "capture" && cli_args[1] == "screen" {
        if let Err(error) = screen_gif::run(cli_args[2..].to_vec()) {
            tracing::error!(event="screen_capture_failed",%error,"L6max screen GIF capture failed");
            std::process::exit(1);
        }
        return;
    }
    if cli_args.len() >= 2 && cli_args[0] == "capture" && cli_args[1] == "gui" {
        if let Err(error) = gui_capture::run(cli_args[2..].to_vec()) {
            tracing::error!(event="gui_capture_failed",%error,"GPUI GUI capture failed");
            std::process::exit(1);
        }
        return;
    }
    unsafe {
        libc::signal(libc::SIGINT, interrupt as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, interrupt as *const () as libc::sighandler_t);
    }
    match execute() {
        Ok(code) => std::process::exit(code),
        Err(error) => {
            tracing::error!(event="run_blocked",%error,"smoke run blocked");
            std::process::exit(2);
        }
    }
}

//! `cargo run -p qemu-build -- [--minimal] [--plugins] [--optimized] [QEMU_SOURCE]`:
//! print the built binary path.
//! `cargo run -p qemu-build -- --train-pgo --config FILE`: refresh this platform's profile.
mod train;

use clap::Parser;
use qemu_build::{Optimization, Request, build_locked, rebuild_cached_locked};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(about = "Build the pinned LiveTrak QEMU fork")]
struct Cli {
    /// Build from an alternative QEMU source checkout.
    source: Option<PathBuf>,
    #[arg(long)]
    minimal: bool,
    #[arg(long)]
    plugins: bool,
    #[arg(long, conflicts_with = "train_pgo")]
    optimized: bool,
    #[arg(long)]
    train_pgo: bool,
    #[arg(long)]
    reuse_ci_build: bool,
    #[arg(long, value_name = "FILE")]
    config: Option<PathBuf>,
}

fn run() -> Result<(), String> {
    let Cli {
        source,
        minimal,
        plugins,
        optimized,
        train_pgo,
        reuse_ci_build,
        config: train_config,
    } = Cli::parse();
    let optimization = if train_pgo {
        Optimization::Instrumented
    } else if optimized {
        Optimization::Pgo
    } else {
        Optimization::Standard
    };
    let repository = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .map_err(|e| e.to_string())?;
    if reuse_ci_build {
        if source.is_some()
            || minimal
            || plugins
            || optimization != Optimization::Standard
            || train_config.is_some()
        {
            return Err("--reuse-ci-build takes no other build options".into());
        }
        println!("{}", rebuild_cached_locked(&repository)?.display());
        return Ok(());
    }
    if optimization == Optimization::Instrumented {
        let config =
            train_config.ok_or("--train-pgo requires --config FILE with local firmware")?;
        if plugins || minimal || source.is_some() {
            return Err("--train-pgo trains the default pinned build only".into());
        }
        let profile = train::run(&repository, &config)?;
        println!("{}", profile.display());
        return Ok(());
    }
    if train_config.is_some() {
        return Err("--config is only used with --train-pgo".into());
    }
    let binary = build_locked(&Request {
        repository,
        source,
        minimal,
        plugins,
        optimization,
    })?;
    println!("{}", binary.display());
    Ok(())
}
fn main() -> ExitCode {
    if let Err(error) = run() {
        eprintln!("qemu-build: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

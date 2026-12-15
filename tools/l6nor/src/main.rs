use l6nor::{
    Device, FieldValue, PanelRtc, Settings, StateSpec,
    catalog::{self, Match},
    rtc::DateTime,
    settings::parse_value,
    state::{self, MAIN_NOR_FILE, PANEL_RTC_FILE, RESOURCE_NOR_FILE},
};
use serde_json::json;
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::ExitCode,
};

#[derive(clap::Parser)]
#[command(
    about = "Inspect and manage simulator NOR and settings",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Show device information, versions, and the active settings bank.
    Info { path: PathBuf },
    /// Mark a stopped L6 NOR to run the replacement installer.
    UpdateMarkL6Pending { path: PathBuf },
    /// Compare a stopped L6 installation against an update package.
    UpdateCompareL6 {
        before: PathBuf,
        after: PathBuf,
        resource: PathBuf,
        package: PathBuf,
    },
    /// Compare a stopped L6max installation against an update package.
    UpdateCompare {
        before: PathBuf,
        after: PathBuf,
        panel: PathBuf,
        package: PathBuf,
    },
    /// Print all settings in the active bank.
    Dump { path: PathBuf },
    /// Print selected fields from the active settings bank.
    Get {
        path: PathBuf,
        #[arg(required = true)]
        fields: Vec<String>,
    },
    /// Commit settings to the device.
    Set {
        path: PathBuf,
        #[arg(required = true, value_name = "FIELD=VALUE")]
        fields: Vec<String>,
        #[arg(long, value_parser = ["defaults", "installed"])]
        base: Option<String>,
    },
    /// Compare the active settings banks.
    Diff { before: PathBuf, after: PathBuf },
    /// Seed state from an unpacked directory or firmware package.
    Seed {
        #[arg(long)]
        firmware: PathBuf,
        state_dir: PathBuf,
    },
    /// Apply a declarative state specification.
    Apply {
        #[arg(long)]
        spec: PathBuf,
        #[arg(long)]
        firmware: Option<PathBuf>,
        state_dir: PathBuf,
    },
    /// Display or program the panel calendar.
    Rtc {
        state_dir: PathBuf,
        #[arg(long, value_name = "YYYY-MM-DDTHH:MM:SS")]
        set: Option<String>,
    },
}

fn open(path: &Path) -> Result<Device, String> {
    Ok(Device::open(path)?.0)
}

fn settings_of(device: &Device) -> Result<(Settings, Match), String> {
    let (catalog, matched) = device.catalog()?;
    let settings = device
        .settings(&catalog)?
        .ok_or("no valid settings bank; the firmware would load defaults")?;
    Ok((settings, matched))
}

/// Write a device back to where `open` read it from.
fn persist(device: &Device, path: &Path) -> Result<(), String> {
    if path.is_dir() {
        device.save(path)
    } else {
        state::write_device_file(path, device.main.bytes())
    }
}

/// Resolve FIRMWARE to an unpacked directory, unpacking a package into a
/// temporary directory that the returned guard removes.
struct Firmware {
    dir: PathBuf,
    temporary: bool,
}

impl Firmware {
    fn open(path: &Path) -> Result<Self, String> {
        if path.is_dir() {
            return Ok(Self {
                dir: path.into(),
                temporary: false,
            });
        }
        let dir = env::temp_dir().join(format!("l6nor-firmware-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        l6fw::unpack(path, &dir)?;
        Ok(Self {
            dir,
            temporary: true,
        })
    }
}

impl Drop for Firmware {
    fn drop(&mut self) {
        if self.temporary {
            let _ = fs::remove_dir_all(&self.dir);
        }
    }
}

fn print_json(value: &serde_json::Value) {
    println!("{}", serde_json::to_string_pretty(value).unwrap());
}

fn info(path: &Path) -> Result<(), String> {
    let device = open(path)?;
    let nor = &device.main;
    let model = nor.model()?;
    let mut report = json!({
        "model": catalog::model_name(model),
        "versions": state::versions_json(nor),
        "regions": state::regions().iter().map(|(name, start, end)| json!({
            "name": name,
            "range": format!("{start:#08x}-{end:#08x}"),
            "erased": nor.bytes()[*start..*end].iter().all(|&b| b == 0xff),
        })).collect::<Vec<_>>(),
    });
    match device.catalog() {
        Ok((catalog, matched)) => {
            report["settings"] = json!({
                "catalog": catalog.system_version,
                "catalog_match": matched.as_str(),
                "device": catalog.bank.device.file(),
            });
            match device.active_bank(&catalog) {
                Ok(active) => {
                    report["settings"]["active_slot"] =
                        json!(active.map(|a| format!("{:#x}", catalog.bank.slots[a.slot])));
                    report["settings"]["marker"] = json!(active.map(|a| a.marker));
                }
                Err(reason) => report["settings"]["unavailable"] = json!(reason),
            }
            if let Ok(Some(settings)) = device.settings(&catalog) {
                for name in [
                    "setup_required",
                    "battery_type",
                    "auto_power_off",
                    "saved_scenes",
                ] {
                    if let Ok(value) = settings.get(name) {
                        report["settings"][name] = json!(value.to_string());
                    }
                }
            }
        }
        Err(reason) => report["settings"] = json!({ "unavailable": reason }),
    }
    let rtc = path.is_dir().then(|| path.join(PANEL_RTC_FILE));
    if let Some(bytes) = rtc
        .as_deref()
        .map(state::read_device_file)
        .transpose()?
        .flatten()
    {
        report["rtc"] = json!(
            PanelRtc::from_bytes(&bytes)?
                .calendar()
                .map(|t| t.to_string())
        );
    }
    print_json(&report);
    Ok(())
}

fn set(path: &Path, args: Vec<String>, base: Option<String>) -> Result<(), String> {
    let mut device = open(path)?;
    let (catalog, matched) = device.catalog()?;
    let mut settings = match base.as_deref() {
        Some("defaults") => Settings::defaults(&catalog),
        Some("installed") | None => device.settings(&catalog)?.ok_or(
            "no valid settings bank; pass --base defaults to start from firmware defaults",
        )?,
        Some(other) => return Err(format!("unknown base {other}")),
    };
    if args.is_empty() {
        return Err("set needs FIELD=VALUE arguments".into());
    }
    for arg in &args {
        let (field, value) = arg
            .split_once('=')
            .ok_or_else(|| format!("expected FIELD=VALUE, got {arg:?}"))?;
        settings.set(field, &parse_value(value)?)?;
    }
    let bank = device.store_settings(&settings)?;
    persist(&device, path)?;
    eprintln!(
        "committed {} bank at {:#x}, marker {} (catalog {}, {} match)",
        catalog.bank.device.file(),
        catalog.bank.slots[bank.slot],
        bank.marker,
        catalog.system_version,
        matched.as_str()
    );
    Ok(())
}

fn diff(a: &Path, b: &Path) -> Result<(), String> {
    let (left, _) = settings_of(&open(a)?)?;
    let (right, _) = settings_of(&open(b)?)?;
    if left.catalog().model != right.catalog().model
        || left.catalog().system_version != right.catalog().system_version
    {
        return Err("banks use different catalogs".into());
    }
    let (l, r) = (left.payload(), right.payload());
    let show = |value: FieldValue| match value {
        FieldValue::Bytes(bytes) if bytes.len() > 16 => format!("<{} bytes>", bytes.len()),
        value => value.to_string(),
    };
    let mut covered = vec![false; l.len()];
    let mut differences = 0;
    for (path, offset, value) in left.entries() {
        let size = left.locate(&path)?.field.size;
        covered[offset..offset + size].fill(true);
        let other = right.get(&path)?;
        if other != value {
            differences += 1;
            println!("{offset:#06x}\t{path}\t{} -> {}", show(value), show(other));
        }
    }
    // Bytes outside every catalog element are reported as raw ranges.
    let mut offset = 0;
    while offset < l.len() {
        if covered[offset] || l[offset] == r[offset] {
            offset += 1;
            continue;
        }
        let start = offset;
        while offset < l.len() && !covered[offset] && l[offset] != r[offset] {
            offset += 1;
        }
        differences += 1;
        let hex = |bytes: &[u8]| show(FieldValue::Bytes(bytes.to_vec()));
        println!(
            "{start:#06x}\tunclassified[{}]\t{} -> {}",
            offset - start,
            hex(&l[start..offset]),
            hex(&r[start..offset])
        );
    }
    eprintln!("{differences} differences");
    Ok(())
}

fn run() -> Result<(), String> {
    use clap::Parser;
    match Cli::parse().command {
        Command::UpdateMarkL6Pending { path } => {
            let path = &path;
            let mut device = open(path)?;
            l6nor::update::mark_l6_pending(&mut device.main)?;
            persist(&device, path)?;
            print_json(&json!({"model":"l6","update_marker":"pending"}));
            Ok(())
        }
        Command::UpdateCompareL6 {
            before,
            after,
            resource,
            package,
        } => {
            let before = l6nor::MainNor::read(&before)?;
            let after = l6nor::MainNor::read(&after)?;
            let resource = fs::read(resource).map_err(|e| e.to_string())?;
            let package = fs::read(package).map_err(|e| e.to_string())?;
            let result = l6nor::update::compare_l6(&before, &after, &resource, &package)?;
            println!(
                "{}",
                serde_json::to_string(&result).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        Command::UpdateCompare {
            before,
            after,
            panel,
            package,
        } => {
            let before = l6nor::MainNor::read(&before)?;
            let after = l6nor::MainNor::read(&after)?;
            let panel = fs::read(panel).map_err(|e| e.to_string())?;
            let package = fs::read(package).map_err(|e| e.to_string())?;
            let result = l6nor::update::compare_l6max(&before, &after, &panel, &package)?;
            println!(
                "{}",
                serde_json::to_string(&result).map_err(|e| e.to_string())?
            );
            Ok(())
        }
        Command::Info { path } => info(&path),
        Command::Dump { path } => {
            let (settings, matched) = settings_of(&open(&path)?)?;
            eprintln!(
                "catalog {} ({} match)",
                settings.catalog().system_version,
                matched.as_str()
            );
            for (path, offset, value) in settings.entries() {
                println!("{offset:#06x}\t{path}\t{value}");
            }
            Ok(())
        }
        Command::Get { path, fields } => {
            let (settings, _) = settings_of(&open(&path)?)?;
            for field in fields {
                println!("{}", settings.get(&field)?);
            }
            Ok(())
        }
        Command::Set { path, fields, base } => set(&path, fields, base),
        Command::Diff { before, after } => diff(&before, &after),
        Command::Seed {
            firmware,
            state_dir,
        } => {
            let firmware = Firmware::open(&firmware)?;
            for file in [MAIN_NOR_FILE, RESOURCE_NOR_FILE] {
                if state_dir.join(file).exists() {
                    return Err(format!("{} already has {file}", state_dir.display()));
                }
            }
            fs::create_dir_all(&state_dir).map_err(|e| e.to_string())?;
            let device = Device::load(&state_dir, Some(&firmware.dir))?;
            device.save(&state_dir)?;
            print_json(&state::versions_json(&device.main));
            Ok(())
        }
        Command::Apply {
            spec,
            firmware,
            state_dir,
        } => {
            let firmware = firmware.as_deref().map(Firmware::open).transpose()?;
            let spec = StateSpec::load(&spec)?;
            let report = state::apply(
                &spec,
                firmware.as_ref().map(|f| f.dir.as_path()),
                &state_dir,
            )?;
            print_json(&report);
            Ok(())
        }
        Command::Rtc {
            state_dir,
            set: time,
        } => {
            let path = state_dir.join(PANEL_RTC_FILE);
            let mut rtc = match state::read_device_file(&path)? {
                Some(bytes) => PanelRtc::from_bytes(&bytes)?,
                None => PanelRtc::seed(),
            };
            if let Some(time) = time {
                rtc.set_calendar(DateTime::parse(&time)?);
                state::write_device_file(&path, rtc.bytes())?;
            }
            match rtc.calendar() {
                Some(time) => println!("{time}"),
                None => println!("invalid (the firmware will ask for Date/Time)"),
            }
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

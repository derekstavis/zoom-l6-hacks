//! Host-only browser-template/native parity scenario execution.
use l6max_host::engine::Options;
use serde::Serialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use smoke_core::{
    Action, Scenario,
    progress::{CaseEvent, CaseProgress, Outcome, step_label, unix_ms},
};
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::Instant,
};

/// How many comparisons a parity case runs at once. The driver sets it to the
/// case's share of the machine; a direct run uses every core.
pub(crate) const THREADS_ENV: &str = "L6TEST_CASE_THREADS";

#[derive(Serialize)]
struct ProfileEvidence {
    patches: Vec<String>,
    bytes: usize,
    sha256: String,
    usage: String,
}

struct Parity {
    model: l6fw::Model,
    firmware: PathBuf,
    root: PathBuf,
    stock: Vec<u8>,
}

/// What one comparison step records for the parity report.
enum Found {
    Firmware(ProfileEvidence),
    Loader(ProfileEvidence),
    Nothing,
}

/// Bind the driver to the generated inputs it actually exercises. A direct
/// invocation may reuse a runner compiled before `l6patch prebuilt`.
pub(crate) fn verify_embedded_templates(root: &Path) -> Result<&'static str, String> {
    let path = root.join("tools/patch-wasm/templates/manifest.json");
    let manifest: Value =
        serde_json::from_slice(&fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    let expected = manifest["generator_source_sha256"]
        .as_str()
        .ok_or_else(|| format!("{} lacks generator_source_sha256", path.display()))?;
    let embedded = patch_wasm::template_source_sha256();
    if embedded != expected {
        return Err(format!(
            "l6test embeds stale browser templates ({embedded}, expected {expected}); rebuild the driver with cargo l6test"
        ));
    }
    Ok(embedded)
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn native(
    firmware: &Path,
    output: &Path,
    patches: &[String],
    mode: l6patch::BuildMode,
) -> Result<Vec<u8>, String> {
    l6patch::build(l6patch::BuildRequest {
        source: firmware.to_owned(),
        output: output.to_owned(),
        patches: patches.to_vec(),
        effect_replacements: Vec::new(),
        version: None,
        mode,
    })
    .map_err(|e| e.to_string())?;
    let model = l6fw::model_from_main(
        &fs::read(firmware.join("main_firmware.bin")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fs::read(output.join(model.package_file_name())).map_err(|e| e.to_string())
}

fn evidence(patches: &[String], bytes: &[u8], report: &Value) -> ProfileEvidence {
    ProfileEvidence {
        patches: patches.to_vec(),
        bytes: bytes.len(),
        sha256: digest(bytes),
        usage: report["usage"].as_str().unwrap_or("").into(),
    }
}

fn compare_bytes(
    model: l6fw::Model,
    patches: &[String],
    browser: &[u8],
    native: &[u8],
) -> Result<(), String> {
    if browser == native {
        return Ok(());
    }
    Err(format!(
        "{} {patches:?} mismatch: WASM {} bytes SHA-256 {}, native {} bytes SHA-256 {}",
        model.name(),
        browser.len(),
        digest(browser),
        native.len(),
        digest(native)
    ))
}
fn knob_callback(report: &Value) -> Result<Option<u64>, String> {
    let patches = report["patches"]
        .as_array()
        .ok_or("patch report has no patches")?;
    let mut entries = patches
        .iter()
        .filter(|entry| entry["name"].as_str() == Some("knob-dialog"));
    let Some(entry) = entries.next() else {
        return Ok(None);
    };
    if entries.next().is_some() {
        return Err("duplicate knob-dialog report entry".into());
    }
    Ok(Some(
        entry["knob_callback"]
            .as_u64()
            .ok_or("knob callback export missing")?,
    ))
}
fn compare_metadata(native_path: &Path, browser: &Value) -> Result<(), String> {
    let native: Value = serde_json::from_slice(
        &fs::read(native_path.join("patch.json")).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let capacity = native["resident_free_bytes"].as_u64();
    if capacity.is_none() || capacity != browser["resident_free_bytes"].as_u64() {
        return Err("native/browser resident patch capacity mismatch".into());
    }
    let a = knob_callback(&native)?;
    let b = knob_callback(browser)?;
    if a != b {
        return Err(format!(
            "native/browser knob callback metadata mismatch: {a:?} != {b:?}"
        ));
    }
    Ok(())
}

fn validate_resident_limit_rejection(
    patches: &[String],
    native: &str,
    browser: Result<(Vec<u8>, Value), String>,
) -> Result<(), String> {
    match browser {
        Err(error) if error.contains("exceeds the Patch loader resident limit") => Ok(()),
        Err(error) => Err(format!(
            "native and WASM reject {patches:?} for different reasons: {native} / {error}"
        )),
        Ok(_) => Err(format!(
            "WASM accepted {patches:?}, which native rejects because its static payload exceeds the loader resident limit"
        )),
    }
}

impl Parity {
    fn prepare(options: &Options) -> Result<Self, String> {
        let main =
            fs::read(options.firmware_dir.join("main_firmware.bin")).map_err(|e| e.to_string())?;
        let model = l6fw::model_from_main(&main).map_err(|e| e.to_string())?;
        let root = options.logs.join("wasm-patch-lifecycle");
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let path = root.join("stock.bin");
        l6fw::repack(&options.firmware_dir, &path, false).map_err(|e| e.to_string())?;
        let stock = fs::read(path).map_err(|e| e.to_string())?;
        if l6fw::model_from_package(&stock).map_err(|e| e.to_string())? != model {
            return Err(format!(
                "repacked firmware package does not detect as {}",
                model.name()
            ));
        }
        let browser_model = patch_wasm::detect_firmware_model(&stock)
            .map_err(|e| format!("WASM firmware model detection failed: {e:?}"))?;
        if browser_model != model.label() {
            return Err(format!(
                "WASM detected {browser_model}, expected {}",
                model.label()
            ));
        }
        Ok(Self {
            model,
            firmware: options.firmware_dir.clone(),
            root,
            stock,
        })
    }
    /// Run one comparison step. Steps are independent, so they run in
    /// parallel; `index` names the step's own output directory.
    fn compare(&self, index: usize, action: &Action) -> Result<Found, String> {
        match action {
            Action::PatchParityFirmware { patches } => {
                self.firmware(index, patches).map(Found::Firmware)
            }
            Action::PatchParityLoader { patches } => self
                .loader(patches)
                .map(|found| found.map_or(Found::Nothing, Found::Loader)),
            Action::PatchParityUnsupported { patch } => {
                self.unsupported(patch).map(|()| Found::Nothing)
            }
            _ => Err("invalid patch parity step".into()),
        }
    }
    fn firmware(&self, index: usize, patches: &[String]) -> Result<ProfileEvidence, String> {
        let out = self.root.join(format!("native-{index}"));
        let native = native(&self.firmware, &out, patches, l6patch::BuildMode::Firmware)
            .map_err(|e| format!("native patch build failed for {patches:?}: {e}"))?;
        let selected: Vec<_> = patches.iter().map(String::as_str).collect();
        let (browser, report) = patch_wasm::apply_patches(&self.stock, &selected)
            .map_err(|e| format!("WASM patching failed for {patches:?}: {e}"))?;
        compare_bytes(self.model, patches, &browser, &native)?;
        compare_metadata(&out, &report)?;
        Ok(evidence(patches, &browser, &report))
    }
    /// `None` when both builders reject the profile for exceeding the
    /// loader's resident limit.
    fn loader(&self, patches: &[String]) -> Result<Option<ProfileEvidence>, String> {
        let key = if patches.is_empty() {
            "stock".to_owned()
        } else {
            patches.join("_")
        };
        let out = self.root.join(format!("native-loader-{key}"));
        let native = native(
            &self.firmware,
            &out,
            patches,
            l6patch::BuildMode::PatchLoader,
        );
        let selected: Vec<_> = patches.iter().map(String::as_str).collect();
        let browser = patch_wasm::apply_patches_with_loader(&self.stock, &selected, true);
        let native = match native {
            Ok(bytes) => bytes,
            Err(n) if n.contains("exceeds the Patch loader resident limit") => {
                return validate_resident_limit_rejection(patches, &n, browser).map(|()| None);
            }
            Err(error) => {
                return Err(format!(
                    "native patch-loader build failed for {patches:?}: {error}"
                ));
            }
        };
        let (browser, report) =
            browser.map_err(|e| format!("WASM patch-loader build failed for {patches:?}: {e}"))?;
        if browser != native {
            fs::write(self.root.join(format!("wasm-loader-{key}.bin")), &browser)
                .map_err(|e| e.to_string())?;
            let differences = browser
                .iter()
                .zip(&native)
                .enumerate()
                .filter_map(|(i, (a, b))| (a != b).then_some((i, *a, *b)))
                .take(16)
                .collect::<Vec<_>>();
            return Err(format!(
                "{:?} loader {patches:?} mismatch at {differences:?}: WASM {} bytes SHA-256 {}, native {} bytes SHA-256 {}",
                self.model,
                browser.len(),
                digest(&browser),
                native.len(),
                digest(&native)
            ));
        }
        compare_metadata(&out, &report)?;
        Ok(Some(evidence(patches, &browser, &report)))
    }
    fn unsupported(&self, patch: &str) -> Result<(), String> {
        match patch_wasm::apply_patches(&self.stock, &[patch]) {
            Err(message) if message.contains("is not available for L6 in the browser") => {}
            Err(message) => {
                return Err(format!(
                    "WASM rejected unsupported L6 profile {patch} for an unexpected reason: {message}"
                ));
            }
            Ok(_) => return Err(format!("WASM accepted unsupported L6 profile {patch}")),
        }
        match native(
            &self.firmware,
            &self.root.join(format!("native-unsupported-{patch}")),
            &[patch.into()],
            l6patch::BuildMode::Firmware,
        ) {
            Err(message) if message.contains("is not available for L6 firmware") => Ok(()),
            Err(_) => Err(format!(
                "native patcher rejected unsupported L6 profile {patch} for an unexpected reason"
            )),
            Ok(_) => Err(format!(
                "native patcher accepted unsupported L6 profile {patch}"
            )),
        }
    }
    fn finish(
        &self,
        logs: &Path,
        profiles: &[ProfileEvidence],
        loader_profiles: &[ProfileEvidence],
    ) -> Result<(), String> {
        let report = json!({"model":self.model.name(),"stock_sha256":digest(&self.stock),"profiles":profiles,"patch_loader_profiles":loader_profiles});
        fs::write(
            logs.join("wasm-patch.json"),
            serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())
    }
}

fn is_comparison(action: &Action) -> bool {
    matches!(
        action,
        Action::PatchParityFirmware { .. }
            | Action::PatchParityLoader { .. }
            | Action::PatchParityUnsupported { .. }
    )
}

/// Run `work` for `0..count` on up to `threads` workers and pass each result
/// to `record` in order, with its start time. Stops starting new work once
/// `record` returns false, and records nothing after that.
fn parallel_in_order<T: Send>(
    count: usize,
    threads: usize,
    work: impl Fn(usize) -> T + Sync,
    mut record: impl FnMut(usize, u64, T) -> bool,
) {
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    let (sender, receiver) = mpsc::channel();
    thread::scope(|scope| {
        for _ in 0..threads.min(count) {
            let sender = sender.clone();
            let (next, stop, work) = (&next, &stop, &work);
            scope.spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    let item = next.fetch_add(1, Ordering::Relaxed);
                    if item >= count {
                        break;
                    }
                    let started = unix_ms();
                    if sender.send((item, started, work(item))).is_err() {
                        break;
                    }
                }
            });
        }
        drop(sender);
        let mut ready = BTreeMap::new();
        let mut applied = 0;
        for (item, started, result) in receiver {
            if stop.load(Ordering::Relaxed) {
                continue;
            }
            ready.insert(item, (started, result));
            while let Some((started, result)) = ready.remove(&applied) {
                if !record(applied, started, result) {
                    stop.store(true, Ordering::Relaxed);
                    break;
                }
                applied += 1;
            }
        }
    });
}

pub(crate) fn run(scenario: Scenario, options: Options) -> Result<(), String> {
    let main =
        fs::read(options.firmware_dir.join("main_firmware.bin")).map_err(|e| e.to_string())?;
    let model = l6fw::model_from_main(&main).map_err(|e| e.to_string())?;
    let steps: Vec<_> = scenario
        .step
        .iter()
        .filter(|step| step.applies_to(model))
        .collect();
    let progress = CaseProgress::from_env();
    progress.emit(CaseEvent::ScenarioStarted {
        total_steps: steps.len(),
    });
    let start = Instant::now();
    let threads = std::env::var(THREADS_ENV)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| thread::available_parallelism().map_or(1, |n| n.get()))
        .max(1);
    let mut parity: Option<Parity> = None;
    let mut profiles = Vec::new();
    let mut loader_profiles = Vec::new();
    let mut completed = Vec::new();
    let mut failure = None;
    let mut index = 0;
    while index < steps.len() && failure.is_none() {
        let action = &steps[index].action;
        if let (Some(parity), true) = (&parity, is_comparison(action)) {
            // Compare the run of independent steps from here in parallel,
            // and record them in step order.
            let end = steps[index..]
                .iter()
                .position(|step| !is_comparison(&step.action))
                .map_or(steps.len(), |offset| index + offset);
            let first = index;
            parallel_in_order(
                end - first,
                threads,
                |offset| parity.compare(first + offset, &steps[first + offset].action),
                |offset, started, result| {
                    let step = first + offset;
                    progress.emit(CaseEvent::StepStarted {
                        index: step + 1,
                        label: step_label(&steps[step].action),
                        started_unix_ms: started,
                    });
                    match result {
                        Ok(found) => {
                            match found {
                                Found::Firmware(evidence) => profiles.push(evidence),
                                Found::Loader(evidence) => loader_profiles.push(evidence),
                                Found::Nothing => {}
                            }
                            completed.push(json!({"step":step + 1,"device":true}));
                            true
                        }
                        Err(error) => {
                            failure = Some((step + 1, error));
                            false
                        }
                    }
                },
            );
            index = end;
            continue;
        }
        progress.emit(CaseEvent::StepStarted {
            index: index + 1,
            label: step_label(action),
            started_unix_ms: unix_ms(),
        });
        let result = match action {
            Action::PatchParityPrepare => Parity::prepare(&options).map(|value| {
                parity = Some(value);
            }),
            Action::PatchParityFinish => parity
                .as_ref()
                .ok_or_else(|| "missing patch parity preparation".to_string())
                .and_then(|p| p.finish(&options.logs, &profiles, &loader_profiles)),
            _ if is_comparison(action) => Err("missing patch parity preparation".into()),
            _ => Err("invalid patch parity step".into()),
        };
        match result {
            Ok(()) => completed.push(json!({"step":index + 1,"device":true})),
            Err(error) => failure = Some((index + 1, error)),
        }
        index += 1;
    }
    let report = json!({"schema":1,"scenario":scenario.name,"model":model.name(),"outcome":if failure.is_none(){"PASS"}else{"FAIL"},"failed_step":failure.as_ref().map(|f|f.0),"failed_step_label":failure.as_ref().map(|f|step_label(&steps[f.0-1].action)),"error":failure.as_ref().map(|f|&f.1),"wall_seconds":start.elapsed().as_secs_f64(),"completed_steps":completed});
    fs::write(
        options.logs.join("scenario.json"),
        serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    progress.emit(CaseEvent::ScenarioFinished {
        failure: failure
            .as_ref()
            .map(|(index, error)| smoke_core::progress::StepFailure {
                index: *index,
                label: step_label(&steps[*index - 1].action),
                error: error.clone(),
            }),
        finished_unix_ms: unix_ms(),
        outcome: if failure.is_none() {
            Outcome::Pass
        } else {
            Outcome::Fail
        },
    });
    failure.map_or(Ok(()), |(_, error)| Err(error))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_driver_built_before_template_regeneration() {
        let root =
            std::env::temp_dir().join(format!("l6test-template-preflight-{}", std::process::id()));
        let templates = root.join("tools/patch-wasm/templates");
        fs::create_dir_all(&templates).unwrap();
        let manifest = templates.join("manifest.json");
        let embedded = patch_wasm::template_source_sha256();
        fs::write(
            &manifest,
            json!({"generator_source_sha256": embedded}).to_string(),
        )
        .unwrap();
        let current = verify_embedded_templates(&root);
        fs::write(
            &manifest,
            json!({"generator_source_sha256": "different checkout"}).to_string(),
        )
        .unwrap();
        let stale = verify_embedded_templates(&root);
        fs::remove_dir_all(root).unwrap();
        assert_eq!(current.unwrap(), embedded);
        assert!(
            stale
                .unwrap_err()
                .contains("embeds stale browser templates")
        );
    }

    #[test]
    fn parallel_work_is_recorded_in_order_and_stops_at_the_first_failure() {
        let mut recorded = Vec::new();
        parallel_in_order(
            40,
            8,
            |item| {
                // Finish out of order.
                std::thread::sleep(std::time::Duration::from_millis((40 - item) as u64 % 7));
                item
            },
            |item, _, value| {
                assert_eq!(item, value);
                recorded.push(item);
                item != 25
            },
        );
        assert_eq!(recorded, (0..=25).collect::<Vec<_>>());
    }

    #[test]
    fn knob_metadata_requires_one_export_only_when_knob_is_present() {
        assert_eq!(knob_callback(&json!({"patches":[]})).unwrap(), None);
        assert_eq!(
            knob_callback(&json!({"patches":[{"name":"knob-dialog","knob_callback":42}]})).unwrap(),
            Some(42)
        );
        assert!(knob_callback(&json!({"patches":[{"name":"knob-dialog"}]})).is_err());
        assert!(knob_callback(&json!({"patches":[{"name":"knob-dialog","knob_callback":42},{"name":"knob-dialog","knob_callback":42}]})).is_err());
    }

    #[test]
    fn loader_rejection_requires_matching_resident_limit_error() {
        let profiles = vec!["knob-dialog".into()];
        assert!(
            validate_resident_limit_rejection(
                &profiles,
                "native resident limit",
                Err("exceeds the Patch loader resident limit".into())
            )
            .is_ok()
        );
        assert!(
            validate_resident_limit_rejection(
                &profiles,
                "native resident limit",
                Err("different failure".into())
            )
            .is_err()
        );
        assert!(
            validate_resident_limit_rejection(
                &profiles,
                "native resident limit",
                Ok((vec![], Value::Null))
            )
            .is_err()
        );
    }

    #[test]
    fn mismatch_checks_full_bytes_including_length_and_reports_hashes() {
        assert!(compare_bytes(l6fw::Model::L6, &["midi-sync".into()], b"same", b"same").is_ok());
        let error = compare_bytes(
            l6fw::Model::L6,
            &["midi-sync".into()],
            b"same",
            b"same-extra",
        )
        .unwrap_err();
        assert!(error.contains("midi-sync") && error.contains("SHA-256"));
        assert!(compare_bytes(l6fw::Model::L6max, &[], b"a", b"b").is_err());
    }
}

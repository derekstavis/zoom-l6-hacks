//! Backend-independent scenario state machine and assertions.
use crate::{
    Action, Command, Scenario, control_target, devices,
    scenario::mode_index,
    trace::{self, TraceCursor},
};
use l6fw::Model;
use l6max_host::{
    indicators::{l6_button_leds, l6_mode_leds, leds, rings},
    input::InputSnapshot,
    panel::PanelData,
    readiness::BootReadiness,
};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
#[derive(Clone)]
struct Observation {
    data: PanelData,
    main: InputSnapshot,
    panel: InputSnapshot,
    reports: u64,
    traces: BTreeMap<String, u64>,
}
#[derive(Clone)]
struct MomentaryState {
    control: String,
    started: Instant,
    guest_start: u32,
    guest_timeout_ms: u32,
    wall_timeout_s: u64,
    target: u32,
    press_pattern: String,
    release_pattern: String,
    press_count: u64,
    release_count: u64,
}

// MAIN and panel have independent virtual clocks. A CLOCK sampled before the
// last frame cannot establish how long MAIN has held that frame. Half-range
// arithmetic rejects a stale sample while permitting the u32 millisecond wrap.
fn main_display_quiet(main: &InputSnapshot) -> bool {
    let elapsed = main.guest_ms.wrapping_sub(main.frame_guest_ms);
    main.connected
        && main.frame_ready > 0
        && main.clock_updates > main.frame_clock_updates
        && (1000..=i32::MAX as u32).contains(&elapsed)
}

struct WarmResetReadiness {
    old_indicators: [u32; 8],
    barrier_updates: u64,
    fresh_transition_seen: bool,
}

fn panel_led_state(model: Model, data: PanelData, index: usize) -> bool {
    if model == Model::L6 {
        return l6_button_leds(data.indicators)[index];
    }
    // Match the L6max GUI's sampled PWM threshold so this assertion checks
    // the lamp state the user actually sees, including firmware blink phases.
    let (row, column) = l6max_host::indicators::LED_PINS[index];
    let full_scale = [41u16, 42, 41, 41, 41, 41, 40, 41][row];
    let measured = u16::from(data.indicator_levels[row][(column ^ 7) as usize]);
    ((measured * 255 + full_scale / 2) / full_scale).min(255) >= 128
}

impl Observation {
    fn summary(&self) -> Value {
        json!({"guest_ms": self.panel.guest_ms, "rings": rings(self.data.indicators), "rows": self.data.indicators,
            "ring_levels": l6max_host::indicators::ring_levels(self.data.indicator_levels),
            "main": {"sent":self.main.sent,"applied":self.main.applied,"released":self.main.released,"frames":self.main.frame_ready,"frame_guest_ms":self.main.frame_guest_ms,"guest_ms":self.main.guest_ms,"clock_updates":self.main.clock_updates},
            "panel": {"sent":self.panel.sent,"applied":self.panel.applied,"released":self.panel.released}, "encoder_reports":self.reports,"trace_counts":self.traces})
    }
}
#[derive(Debug)]
pub enum Progress {
    Waiting,
    Dispatch(Command),
    Device(devices::Operation),
    Complete,
}
pub struct Runner {
    pub scenario: Scenario,
    model: Model,
    logs: PathBuf,
    step: usize,
    entered: Option<(Instant, u32)>,
    /// For a display check recording a reference: the display and the guest
    /// time it has stayed unchanged since.
    settling: Option<([u8; 1024], u32)>,
    dispatched: bool,
    baseline: Option<Observation>,
    last_command: Option<Command>,
    /// The previous press's start and budgets, shared with its display check.
    last_press_deadline: Option<(Instant, u32, u64, u32)>,
    startup: BootReadiness,
    warm_reset_readiness: Option<WarmResetReadiness>,
    trace: TraceCursor,
    trace_path: PathBuf,
    history: VecDeque<Value>,
    completed: Vec<Value>,
    resource_boots: Option<Vec<crate::resources::Boot>>,
    deferred_failures: Vec<(usize, crate::progress::StepFailure)>,
    deferred_terminal: bool,
    last: Option<Observation>,
    started: Instant,
    last_progress: Instant,
    panel_quiet: Option<([u32; 8], u32)>,
    ring_quiet: Option<([u32; 8], u32)>,
    last_report_guest: u32,
    checkpoints: BTreeMap<String, Observation>,
    momentary: Option<MomentaryState>,
    allowed_rejections: [u64; 2],
    progress: crate::progress::CaseProgress,
}
impl Runner {
    pub fn new(scenario: Scenario, model: Model, logs: PathBuf) -> Result<Self, String> {
        Self::with_progress(
            scenario,
            model,
            logs,
            crate::progress::CaseProgress::from_env(),
        )
    }
    pub fn with_progress(
        scenario: Scenario,
        model: Model,
        logs: PathBuf,
        progress: crate::progress::CaseProgress,
    ) -> Result<Self, String> {
        if !scenario.models.contains(&model) {
            return Err("scenario does not support this model".into());
        }
        if scenario
            .step
            .iter()
            .any(|s| matches!(s.action, Action::Include { .. }))
        {
            return Err("load includes with Scenario::load before running".into());
        }
        let mut trace = TraceCursor::default();
        for step in &scenario.step {
            if !step.applies_to(model) {
                continue;
            }
            match &step.action {
                Action::ExpectTrace { contains, absent } => {
                    for pattern in contains.iter().chain(absent) {
                        trace.watch(pattern)?;
                    }
                }
                Action::ExpectTraceCount { pattern, .. } => trace.watch(pattern)?,
                Action::ExpectButtonReport { control } => {
                    for pattern in trace::button_packets(model, control)? {
                        trace.watch(&pattern)?;
                    }
                }
                Action::ExpectStartupReport { control } => {
                    for pattern in trace::button_packets(model, control)? {
                        trace.watch(&pattern)?;
                    }
                }
                Action::MomentaryDown { control, .. } => {
                    for pattern in trace::button_packets(model, control)? {
                        trace.watch(&pattern)?;
                    }
                }
                _ => {}
            }
        }
        fs::create_dir_all(&logs).map_err(|e| e.to_string())?;
        let no_setup_screens = scenario.spec_state;
        progress.emit(crate::progress::CaseEvent::ScenarioStarted {
            total_steps: scenario.step.iter().filter(|s| s.applies_to(model)).count(),
        });
        Ok(Self {
            scenario,
            model,
            trace_path: logs.join("engine.trace"),
            logs,
            step: 0,
            entered: None,
            settling: None,
            dispatched: false,
            baseline: None,
            last_command: None,
            last_press_deadline: None,
            startup: BootReadiness::new(no_setup_screens),
            warm_reset_readiness: None,
            trace,
            history: Default::default(),
            completed: vec![],
            resource_boots: (std::env::var_os(crate::resources::ENV).as_deref()
                == Some(std::ffi::OsStr::new("1")))
            .then(Vec::new),
            deferred_failures: vec![],
            deferred_terminal: false,
            last: None,
            started: Instant::now(),
            last_progress: Instant::now(),
            panel_quiet: None,
            ring_quiet: None,
            last_report_guest: 0,
            checkpoints: Default::default(),
            momentary: None,
            allowed_rejections: [0, 0],
            progress,
        })
    }
    /// Advance the scenario. After `Complete`, the adapter must call `finish`
    /// only after its own cleanup and result checks succeed.
    pub fn tick(
        &mut self,
        data: PanelData,
        inputs: &l6ctl::InputObserver,
    ) -> Result<Progress, String> {
        self.tick_observation(
            data,
            inputs.snapshot(l6ctl::InputSource::Main),
            inputs.snapshot(l6ctl::InputSource::Panel),
        )
    }
    /// Advance without input; completion has the same explicit `finish` contract as `tick`.
    pub fn tick_without_input(&mut self, data: PanelData) -> Result<Progress, String> {
        let guest_ms = self.last.as_ref().map_or(0, |last| last.panel.guest_ms);
        let status = InputSnapshot {
            connected: true,
            powered_off: !data.powered,
            guest_ms,
            ..Default::default()
        };
        self.tick_observation(data, status.clone(), status)
    }
    fn tick_observation(
        &mut self,
        data: PanelData,
        main: InputSnapshot,
        panel: InputSnapshot,
    ) -> Result<Progress, String> {
        let result = self.trace.sample(&self.trace_path).and_then(|reports| {
            self.advance(
                Observation {
                    data,
                    main,
                    panel,
                    reports,
                    traces: self.trace.counts.clone(),
                },
                Instant::now(),
            )
        });
        if let Err(error) = &result {
            self.finish("FAIL", Some(error))?;
        }
        result
    }
    fn advance(&mut self, obs: Observation, now: Instant) -> Result<Progress, String> {
        let mut visible = rings(obs.data.indicators);
        if self.model == Model::L6 {
            visible[6..].fill(0);
        }
        if self.ring_quiet.is_none_or(|(old, _)| old != visible) {
            self.ring_quiet = Some((visible, obs.panel.guest_ms));
        }
        if self
            .last
            .as_ref()
            .is_some_and(|last| last.reports != obs.reports)
        {
            self.last_report_guest = obs.panel.guest_ms;
        }
        let quiet_rows = settling_rows(self.model, obs.data.indicators);
        if self.panel_quiet.is_none_or(|(rows, _)| rows != quiet_rows) {
            self.panel_quiet = Some((quiet_rows, obs.panel.guest_ms));
        }
        let can_observe_boot = match &mut self.warm_reset_readiness {
            Some(reset) => {
                if obs.panel.indicator_updates > reset.barrier_updates
                    && rings(obs.data.indicators)[..self.model.channels()]
                        != rings(reset.old_indicators)[..self.model.channels()]
                {
                    reset.fresh_transition_seen = true;
                }
                reset.fresh_transition_seen
            }
            None => true,
        };
        let ready = can_observe_boot
            && self
                .startup
                .observe(self.model, obs.panel.guest_ms, obs.data.indicators);
        if ready {
            self.warm_reset_readiness = None;
        }
        if self.last.as_ref().is_none_or(|last| {
            obs.panel.guest_ms.wrapping_sub(last.panel.guest_ms) >= 1000
                || obs.data.indicators != last.data.indicators
                || obs.panel.applied != last.panel.applied
                || obs.main.applied != last.main.applied
        }) {
            self.record(json!({"event":"observation","step":self.step+1,"state":obs.summary()}));
        }
        if now.saturating_duration_since(self.last_progress) >= Duration::from_secs(15) {
            tracing::info!(event="scenario_progress",scenario=%self.scenario.name,model=self.model.name(),step=self.step+1,guest_ms=obs.panel.guest_ms,rings=?rings(obs.data.indicators),sweep_seen=self.startup.all_lit_seen,"scenario running");
            self.last_progress = now;
        }
        self.last = Some(obs.clone());
        let powered_off_action = self.scenario.step[self.step..]
            .iter()
            .find(|step| step.applies_to(self.model))
            .is_some_and(|step| match &step.action {
                Action::ExpectPowered { powered: false }
                | Action::PowerWaitAck
                | Action::PowerWaitOff { .. }
                | Action::PowerObserveStopped { .. }
                | Action::PowerEnd => true,
                Action::LifecycleStop => true,
                Action::Press { control } if control == "power" => true,
                Action::Hold { control, .. } if control == "power" => true,
                Action::Press { control } if self.model == Model::L6 && control == "rec-record" => {
                    true
                }
                _ => false,
            });
        if !obs.main.connected
            || !obs.panel.connected
            || obs.main.rejected != self.allowed_rejections[0]
            || obs.panel.rejected != self.allowed_rejections[1]
            || (!obs.data.powered
                && !powered_off_action
                && !matches!(
                    self.scenario.step[self.step..]
                        .iter()
                        .find(|s| s.applies_to(self.model))
                        .map(|s| &s.action),
                    Some(Action::Restart)
                ))
        {
            return Err(format!(
                "device input/power failed: main={:?}, panel={:?}",
                obs.main, obs.panel
            ));
        }
        while self.step < self.scenario.step.len() {
            let step = self.scenario.step[self.step].clone();
            if !step.applies_to(self.model) {
                self.step += 1;
                continue;
            }
            let (entered, guest_start) = *self.entered.get_or_insert_with(|| {
                let index = self.scenario.step[..=self.step].iter().filter(|s| s.applies_to(self.model)).count();
                let label = crate::progress::step_label(&step.action);
                self.progress.emit(crate::progress::CaseEvent::StepStarted { index, label, started_unix_ms: crate::progress::unix_ms() });
                tracing::info!(event="step_started",scenario=%self.scenario.name,model=self.model.name(),step=self.step+1,action=?step.action,guest_ms=obs.panel.guest_ms,"step started");
                (now, obs.panel.guest_ms)
            });
            let elapsed = obs.panel.guest_ms.wrapping_sub(guest_start);
            if let Some(scope) = &self.momentary {
                if now.duration_since(scope.started) > Duration::from_secs(scope.wall_timeout_s)
                    || obs.panel.guest_ms.wrapping_sub(scope.guest_start) > scope.guest_timeout_ms
                {
                    return Err("momentary input shared deadline exceeded".into());
                }
                let presses = obs
                    .traces
                    .get(&scope.press_pattern)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(scope.press_count);
                let releases = obs
                    .traces
                    .get(&scope.release_pattern)
                    .copied()
                    .unwrap_or(0)
                    .saturating_sub(scope.release_count);
                if presses > 1 {
                    return Err(format!("duplicate {} press report", scope.control));
                }
                if releases > 1 {
                    return Err(format!("duplicate {} release report", scope.control));
                }
            }
            if !matches!(step.action, Action::ExpectDisplayAfterPress)
                && (now.duration_since(entered) > Duration::from_secs(step.wall_timeout_s)
                    || elapsed > step.guest_timeout_ms)
            {
                if let Action::ExpectDisplayImage { image, .. } = &step.action {
                    let path = crate::scenario::spec_path(image)?;
                    return Err(format!(
                        "step {}: {}",
                        self.step + 1,
                        devices::display_mismatch(
                            &obs.data.display,
                            &path,
                            &self.logs,
                            &reference_label(&path)
                        )
                    ));
                }
                return Err(format!(
                    "step {} timed out: {:?}; observed {}; startup={:?}",
                    self.step + 1,
                    step.action,
                    obs.summary(),
                    self.startup
                ));
            }
            let done = match step.action {
                Action::Include { .. } => return Err("unresolved include".into()),
                Action::Checkpoint { name } => {
                    save_display(&obs.data, &self.logs, &name)?;
                    self.record(json!({
                        "event": "checkpoint",
                        "step": self.step + 1,
                        "name": name,
                        "trace_counts": &obs.traces,
                    }));
                    self.checkpoints.insert(name, obs.clone());
                    true
                }
                Action::ExpectDisplay {
                    checkpoint,
                    changed,
                } => {
                    if self.model == Model::L6 {
                        return Err("L6 has no display".into());
                    }
                    let base = self
                        .checkpoints
                        .get(&checkpoint)
                        .ok_or("checkpoint not executed for this model")?;
                    (base.data.display != obs.data.display) == changed
                }
                Action::ExpectDisplayImage { image, settle_ms } => {
                    if self.model == Model::L6 {
                        return Err("L6 has no display".into());
                    }
                    // The display may still be redrawing, so wait, within the
                    // step's timeout, for it to match. A reference is recorded
                    // only once the display has held still for half a second.
                    let path = crate::scenario::spec_path(&image)?;
                    let display = obs.data.display;
                    if devices::reference_differences(&display, &path) == Some(0) {
                        if settle_ms == 0 {
                            true
                        } else {
                            let guest = obs.panel.guest_ms;
                            match self.settling {
                                Some((frame, since)) if frame == display => {
                                    guest.wrapping_sub(since) >= settle_ms
                                }
                                _ => {
                                    self.settling = Some((display, guest));
                                    false
                                }
                            }
                        }
                    } else if devices::updating_references() {
                        let guest = obs.panel.guest_ms;
                        match self.settling {
                            Some((frame, since))
                                if frame == display && guest.wrapping_sub(since) >= 500 =>
                            {
                                devices::record_display_reference(
                                    &display,
                                    &path,
                                    &self.logs,
                                    &reference_label(&path),
                                )?;
                                true
                            }
                            Some((frame, _)) if frame == display => false,
                            _ => {
                                self.settling = Some((display, guest));
                                false
                            }
                        }
                    } else {
                        self.settling = None;
                        false
                    }
                }
                Action::ExpectTrace { contains, absent } => {
                    if absent
                        .iter()
                        .any(|p| obs.traces.get(p).copied().unwrap_or(0) > 0)
                    {
                        return Err("forbidden trace observed".into());
                    }
                    contains
                        .iter()
                        .all(|p| obs.traces.get(p).copied().unwrap_or(0) > 0)
                }
                Action::ExpectTraceCount {
                    pattern,
                    count,
                    at_least,
                    checkpoint,
                } => {
                    let current = obs.traces.get(&pattern).copied().unwrap_or(0);
                    let baseline = checkpoint
                        .as_ref()
                        .and_then(|name| self.checkpoints.get(name))
                        .and_then(|observation| observation.traces.get(&pattern))
                        .copied()
                        .unwrap_or(0);
                    let observed = current.saturating_sub(baseline);
                    if at_least {
                        observed >= count
                    } else if observed > count {
                        return Err(format!(
                            "trace {pattern:?} occurred {observed} times, expected exactly {count}"
                        ));
                    } else {
                        observed == count
                    }
                }
                Action::ExpectButtonReport { control } => {
                    if !matches!(self.last_command, Some(Command::Press { target } | Command::Switch { target, .. }) if target == control_target(self.model, &control)?)
                    {
                        return Err(
                            "button report assertion needs the matching preceding press".into()
                        );
                    }
                    let base = self.baseline.as_ref().unwrap();
                    let mut complete = true;
                    for (index, pattern) in trace::button_packets(self.model, &control)?
                        .into_iter()
                        .enumerate()
                    {
                        let delta = obs
                            .traces
                            .get(&pattern)
                            .copied()
                            .unwrap_or(0)
                            .saturating_sub(base.traces.get(&pattern).copied().unwrap_or(0));
                        let expected = match self.last_command {
                            Some(Command::Switch { enabled, .. }) => {
                                u64::from(enabled == (index == 0))
                            }
                            _ => 1,
                        };
                        if delta > expected {
                            return Err(format!(
                                "duplicate or unexpected button report for {control}"
                            ));
                        }
                        complete &= delta == expected;
                    }
                    complete && elapsed >= 1000
                }
                Action::ExpectStartupReport { control } => {
                    let press = &trace::button_packets(self.model, &control)?[0];
                    obs.traces.get(press).copied().unwrap_or(0) > 0
                }
                Action::SdCard { inserted } => {
                    return Ok(Progress::Device(devices::Operation::SdCard { inserted }));
                }
                Action::UsbControllerReady => {
                    return Ok(Progress::Device(devices::Operation::UsbControllerReady));
                }
                Action::UsbEnumerate => {
                    return Ok(Progress::Device(devices::Operation::UsbEnumerate));
                }
                Action::UsbAudioRoundtrip {
                    sample_rate,
                    float,
                    multitrack,
                    expect_silence,
                } => {
                    return Ok(Progress::Device(devices::Operation::UsbAudioRoundtrip {
                        sample_rate,
                        float,
                        multitrack,
                        expect_silence,
                    }));
                }
                Action::UsbControl {
                    label,
                    setup,
                    output,
                    expect,
                } => {
                    return Ok(Progress::Device(devices::Operation::UsbControl {
                        label,
                        setup,
                        output,
                        expect,
                    }));
                }
                Action::UsbMidiOpen => {
                    return Ok(Progress::Device(devices::Operation::UsbMidiOpen));
                }
                Action::UsbMidiBegin => {
                    return Ok(Progress::Device(devices::Operation::UsbMidiBegin));
                }
                Action::UsbMidiExpectEncoder => {
                    return Ok(Progress::Device(devices::Operation::UsbMidiExpectEncoder));
                }
                Action::UsbMidiPrepareLevel { value } => {
                    return Ok(Progress::Device(devices::Operation::UsbMidiPrepareLevel {
                        value,
                    }));
                }
                Action::UsbMidiSetAlternate => {
                    return Ok(Progress::Device(devices::Operation::UsbMidiSetAlternate));
                }
                Action::UsbMidiSetTarget => {
                    return Ok(Progress::Device(devices::Operation::UsbMidiSetTarget));
                }
                Action::UsbMidiEnd => return Ok(Progress::Device(devices::Operation::UsbMidiEnd)),
                Action::HostMidiConnect => {
                    return Ok(Progress::Device(devices::Operation::HostMidiConnect));
                }
                Action::DirectMidiConnect { cable } => {
                    return Ok(Progress::Device(devices::Operation::DirectMidiConnect {
                        cable,
                    }));
                }
                Action::MidiEncoderAlternate => {
                    return Ok(Progress::Device(devices::Operation::MidiEncoderAlternate));
                }
                Action::HostMidiDrain { quiet_wall_ms } => {
                    return Ok(Progress::Device(devices::Operation::HostMidiDrain {
                        quiet_wall_ms,
                    }));
                }
                Action::HostMidiExpectCount { count } => {
                    return Ok(Progress::Device(devices::Operation::HostMidiExpectCount {
                        count,
                    }));
                }
                Action::HostMidiBegin => {
                    return Ok(Progress::Device(devices::Operation::HostMidiBegin));
                }
                Action::HostMidiEnd => {
                    return Ok(Progress::Device(devices::Operation::HostMidiEnd));
                }
                Action::EnqueueEncoder {
                    channel,
                    steps,
                    midi_transaction,
                } => {
                    return Ok(Progress::Device(devices::Operation::EnqueueEncoder {
                        channel,
                        steps,
                        midi_transaction,
                    }));
                }
                Action::HostMidiExpectCc {
                    channel,
                    controller,
                } => {
                    return Ok(Progress::Device(devices::Operation::HostMidiExpectCc {
                        channel,
                        controller,
                    }));
                }
                Action::HostMidiSettle { guest_ms } => {
                    return Ok(Progress::Device(devices::Operation::HostMidiSettle {
                        guest_ms,
                    }));
                }
                Action::HostMidiSendCc {
                    channel,
                    controller,
                    value,
                } => {
                    return Ok(Progress::Device(devices::Operation::HostMidiSendCc {
                        channel,
                        controller,
                        value,
                    }));
                }
                Action::ExpectRingUnchanged {
                    channel,
                    checkpoint,
                    observe_wall_ms,
                } => {
                    let before = self
                        .checkpoints
                        .get(&checkpoint)
                        .ok_or("checkpoint not executed for this model")?
                        .data
                        .indicators;
                    return Ok(Progress::Device(devices::Operation::ExpectRingChanged {
                        channel,
                        before,
                        expected_change: false,
                        observe_wall_ms: Some(observe_wall_ms),
                        midi_transaction: true,
                    }));
                }
                Action::ExpectRingChanged {
                    channel,
                    checkpoint,
                    observe_wall_ms,
                    midi_transaction,
                } => {
                    let before = self
                        .checkpoints
                        .get(&checkpoint)
                        .ok_or("checkpoint not executed for this model")?
                        .data
                        .indicators;
                    return Ok(Progress::Device(devices::Operation::ExpectRingChanged {
                        channel,
                        before,
                        expected_change: true,
                        observe_wall_ms,
                        midi_transaction,
                    }));
                }
                Action::MidiProbeBegin => {
                    return Ok(Progress::Device(devices::Operation::MidiProbeBegin));
                }
                Action::MidiProbeSendCc {
                    port,
                    channel,
                    controller,
                    value,
                    capture_ring_channel,
                } => {
                    return Ok(Progress::Device(devices::Operation::MidiProbeSendCc {
                        port,
                        channel,
                        controller,
                        value,
                        capture_ring_channel,
                    }));
                }
                Action::MidiProbeExpectRing {
                    channel,
                    changed,
                    guest_ms,
                    wall_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::MidiProbeExpectRing {
                        channel,
                        changed,
                        guest_ms,
                        wall_ms,
                    }));
                }
                Action::MidiProbeWaitRingStable {
                    channel,
                    guest_ms,
                    wall_ms,
                } => {
                    return Ok(Progress::Device(
                        devices::Operation::MidiProbeWaitRingStable {
                            channel,
                            guest_ms,
                            wall_ms,
                        },
                    ));
                }
                Action::MidiProbeDrainAndTap {
                    port,
                    target,
                    hold_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::MidiProbeDrainAndTap {
                        port,
                        target,
                        hold_ms,
                    }));
                }
                Action::MidiProbeExpectNoEvents { port, wall_ms } => {
                    return Ok(Progress::Device(
                        devices::Operation::MidiProbeExpectNoEvents { port, wall_ms },
                    ));
                }
                Action::MidiProbeEnd => {
                    return Ok(Progress::Device(devices::Operation::MidiProbeEnd));
                }
                Action::DinUsbBegin => {
                    return Ok(Progress::Device(devices::Operation::DinUsbBegin));
                }
                Action::DinUsbAttach => {
                    return Ok(Progress::Device(devices::Operation::DinUsbAttach));
                }
                Action::DinUsbSend { bytes } => {
                    return Ok(Progress::Device(devices::Operation::DinUsbSend { bytes }));
                }
                Action::DinUsbExpect { bytes, cable } => {
                    return Ok(Progress::Device(devices::Operation::DinUsbExpect {
                        bytes,
                        cable,
                    }));
                }
                Action::DinUsbEnd => return Ok(Progress::Device(devices::Operation::DinUsbEnd)),
                Action::HostMidiSyncBegin => {
                    return Ok(Progress::Device(devices::Operation::HostMidiSyncBegin));
                }
                Action::HostMidiExpectSync => {
                    return Ok(Progress::Device(devices::Operation::HostMidiExpectSync));
                }
                Action::L6MidiProbeBegin => {
                    return Ok(Progress::Device(devices::Operation::L6MidiProbeBegin));
                }
                Action::L6MidiProbeInject => {
                    return Ok(Progress::Device(devices::Operation::L6MidiProbeInject));
                }
                Action::L6MidiProbeExpectHook => {
                    return Ok(Progress::Device(devices::Operation::L6MidiProbeExpectHook));
                }
                Action::L6MidiProbeExpectReplies => {
                    return Ok(Progress::Device(
                        devices::Operation::L6MidiProbeExpectReplies,
                    ));
                }
                Action::L6MidiProbeFinish => {
                    return Ok(Progress::Device(devices::Operation::L6MidiProbeFinish));
                }
                Action::L6IndicatorBegin => {
                    return Ok(Progress::Device(devices::Operation::L6IndicatorBegin));
                }
                Action::L6RingSample {
                    cc,
                    value,
                    guest_ms,
                    ring,
                } => {
                    return Ok(Progress::Device(devices::Operation::L6RingSample {
                        cc,
                        value,
                        guest_ms,
                        ring,
                    }));
                }
                Action::L6RingCoverage { mask } => {
                    return Ok(Progress::Device(devices::Operation::L6RingCoverage {
                        mask,
                    }));
                }
                Action::L6MuteSample {
                    cc,
                    value,
                    guest_ms,
                    expected,
                    reuse_previous,
                } => {
                    return Ok(Progress::Device(devices::Operation::L6MuteSample {
                        cc,
                        value,
                        guest_ms,
                        expected,
                        reuse_previous,
                    }));
                }
                Action::L6IndicatorEnd => {
                    return Ok(Progress::Device(devices::Operation::L6IndicatorEnd));
                }
                Action::UsbSysexBegin => {
                    return Ok(Progress::Device(devices::Operation::UsbSysexBegin));
                }
                Action::UsbSysexExchange {
                    request,
                    complete_on_match,
                } => {
                    return Ok(Progress::Device(devices::Operation::UsbSysexExchange {
                        request,
                        complete_on_match,
                    }));
                }
                Action::UsbSysexEnd => {
                    return Ok(Progress::Device(devices::Operation::UsbSysexEnd));
                }
                Action::EditorAssignBegin => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignBegin));
                }
                Action::EditorAssignIdentity => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignIdentity));
                }
                Action::EditorAssignGlobal => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignGlobal));
                }
                Action::EditorAssignVersion => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignVersion));
                }
                Action::EditorAssignSdInfo => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignSdInfo));
                }
                Action::EditorAssignRefresh => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignRefresh));
                }
                Action::EditorAssignCount { pad } => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignCount {
                        pad,
                    }));
                }
                Action::EditorAssignFilename { pad } => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignFilename {
                        pad,
                    }));
                }
                Action::EditorAssignSend { pad } => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignSend {
                        pad,
                    }));
                }
                Action::EditorAssignDialog { pad } => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignDialog {
                        pad,
                    }));
                }
                Action::EditorAssignState { pad } => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignState {
                        pad,
                    }));
                }
                Action::EditorAssignAssert { pad } => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignAssert {
                        pad,
                    }));
                }
                Action::EditorAssignEnd => {
                    return Ok(Progress::Device(devices::Operation::EditorAssignEnd));
                }
                Action::EditorPlaybackBegin { pad } => {
                    return Ok(Progress::Device(devices::Operation::EditorPlaybackBegin {
                        pad,
                    }));
                }
                Action::EditorPlaybackPlay => {
                    return Ok(Progress::Device(devices::Operation::EditorPlaybackPlay));
                }
                Action::EditorPlaybackWait => {
                    return Ok(Progress::Device(devices::Operation::EditorPlaybackWait));
                }
                Action::EditorPlaybackObserve => {
                    return Ok(Progress::Device(devices::Operation::EditorPlaybackObserve));
                }
                Action::EditorPlaybackSample => {
                    return Ok(Progress::Device(devices::Operation::EditorPlaybackSample));
                }
                Action::EditorPlaybackAssert => {
                    return Ok(Progress::Device(devices::Operation::EditorPlaybackAssert));
                }
                Action::EditorPlaybackEnd => {
                    return Ok(Progress::Device(devices::Operation::EditorPlaybackEnd));
                }
                Action::UiPadBegin { pad } => {
                    return Ok(Progress::Device(devices::Operation::UiPadBegin { pad }));
                }
                Action::UiPadIdentity => {
                    return Ok(Progress::Device(devices::Operation::UiPadIdentity));
                }
                Action::UiPadGlobal => {
                    return Ok(Progress::Device(devices::Operation::UiPadGlobal));
                }
                Action::UiPadKeepAlive => {
                    return Ok(Progress::Device(devices::Operation::UiPadKeepAlive));
                }
                Action::UiPadQuery => return Ok(Progress::Device(devices::Operation::UiPadQuery)),
                Action::UiPadAssert => {
                    return Ok(Progress::Device(devices::Operation::UiPadAssert));
                }
                Action::UiPadEnd => return Ok(Progress::Device(devices::Operation::UiPadEnd)),
                Action::SoundPadBegin {
                    pad,
                    target,
                    assignment,
                    require_pad_led_change,
                    playback_window_ms,
                    require_stereo_meter,
                    expect_source,
                    max_residual_db,
                } => {
                    return Ok(Progress::Device(devices::Operation::SoundPadBegin {
                        pad,
                        target,
                        assignment,
                        require_pad_led_change,
                        playback_window_ms,
                        require_stereo_meter,
                        expect_source,
                        max_residual_db,
                    }));
                }
                Action::WaitL6SoundPadFile { path } => {
                    return Ok(Progress::Device(devices::Operation::WaitL6SoundPadFile {
                        path,
                    }));
                }
                Action::SoundPadPress => {
                    return Ok(Progress::Device(devices::Operation::SoundPadPress));
                }
                Action::SoundPadHold => {
                    return Ok(Progress::Device(devices::Operation::SoundPadHold));
                }
                Action::SoundPadRelease => {
                    return Ok(Progress::Device(devices::Operation::SoundPadRelease));
                }
                Action::SoundPadObserve => {
                    return Ok(Progress::Device(devices::Operation::SoundPadObserve));
                }
                Action::SoundPadSample => {
                    return Ok(Progress::Device(devices::Operation::SoundPadSample));
                }
                Action::SoundPadAssertWaveform => {
                    return Ok(Progress::Device(devices::Operation::SoundPadAssertWaveform));
                }
                Action::SoundPadAssertAudio => {
                    return Ok(Progress::Device(devices::Operation::SoundPadAssertAudio));
                }
                Action::SoundPadAssertLed => {
                    return Ok(Progress::Device(devices::Operation::SoundPadAssertLed));
                }
                Action::SoundPadAssertMeter => {
                    return Ok(Progress::Device(devices::Operation::SoundPadAssertMeter));
                }
                Action::SoundPadFinish => {
                    return Ok(Progress::Device(devices::Operation::SoundPadFinish));
                }
                Action::L6RecorderBegin { target } => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderBegin {
                        target,
                    }));
                }
                Action::L6RecorderPress => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderPress));
                }
                Action::L6RecorderDispatcher => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderDispatcher));
                }
                Action::L6RecorderAssertEvent => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderAssertEvent));
                }
                Action::L6RecorderHandler => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderHandler));
                }
                Action::L6RecorderAssertSelection => {
                    return Ok(Progress::Device(
                        devices::Operation::L6RecorderAssertSelection,
                    ));
                }
                Action::L6RecorderCallback => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderCallback));
                }
                Action::L6RecorderAssertCallback => {
                    return Ok(Progress::Device(
                        devices::Operation::L6RecorderAssertCallback,
                    ));
                }
                Action::L6RecorderObserve => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderObserve));
                }
                Action::L6RecorderRelease => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderRelease));
                }
                Action::L6RecorderSample => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderSample));
                }
                Action::L6RecorderEvidence => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderEvidence));
                }
                Action::L6RecorderAssertTrace => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderAssertTrace));
                }
                Action::L6RecorderAssertDma => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderAssertDma));
                }
                Action::L6RecorderEnd => {
                    return Ok(Progress::Device(devices::Operation::L6RecorderEnd));
                }
                Action::L6maxRecorderBegin { target } => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderBegin {
                        target,
                    }));
                }
                Action::L6maxRecorderPress => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderPress));
                }
                Action::L6maxRecorderSubmit => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderSubmit));
                }
                Action::L6maxRecorderQueue => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderQueue));
                }
                Action::L6maxRecorderDispatch => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderDispatch));
                }
                Action::L6maxRecorderScheduler => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderScheduler));
                }
                Action::L6maxRecorderCallback => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderCallback));
                }
                Action::L6maxRecorderAction => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderAction));
                }
                Action::L6maxRecorderStream => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderStream));
                }
                Action::L6maxRecorderObserve => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderObserve));
                }
                Action::L6maxRecorderSample => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderSample));
                }
                Action::L6maxRecorderEvidence => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderEvidence));
                }
                Action::L6maxRecorderAssertAudio => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxRecorderAssertAudio,
                    ));
                }
                Action::L6maxRecorderEnd => {
                    return Ok(Progress::Device(devices::Operation::L6maxRecorderEnd));
                }
                Action::ExpectMemory { symbol, bytes } => {
                    let address = crate::firmware::symbol(self.model, &symbol)
                        .ok_or_else(|| format!("{symbol} is not declared for this model"))?;
                    return Ok(Progress::Device(devices::Operation::ExpectMemory {
                        symbol,
                        address,
                        bytes,
                    }));
                }
                Action::WaitMemory { symbol, bytes } => {
                    let address = crate::firmware::symbol(self.model, &symbol)
                        .ok_or_else(|| format!("{symbol} is not declared for this model"))?;
                    return Ok(Progress::Device(devices::Operation::WaitMemory {
                        symbol,
                        address,
                        bytes,
                    }));
                }
                Action::ExpectSdLoader => {
                    return Ok(Progress::Device(devices::Operation::ExpectSdLoader));
                }
                Action::CaptureSdModule { loaded } => {
                    return Ok(Progress::Device(devices::Operation::CaptureSdModule {
                        loaded,
                    }));
                }
                Action::ExpectSdAllocation { loaded } => {
                    return Ok(Progress::Device(devices::Operation::ExpectSdAllocation {
                        loaded,
                    }));
                }
                Action::ExpectSdChains {
                    loaded,
                    chain_count,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectSdChains {
                        loaded,
                        chain_count,
                    }));
                }
                Action::ExpectSdContinuations { loaded } => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectSdContinuations { loaded },
                    ));
                }
                Action::ExpectSdModuleImages { loaded } => {
                    return Ok(Progress::Device(devices::Operation::ExpectSdModuleImages {
                        loaded,
                    }));
                }
                Action::ExpectSdLatestModule { loaded } => {
                    return Ok(Progress::Device(devices::Operation::ExpectSdLatestModule {
                        loaded,
                    }));
                }
                Action::EffectPacedTurn { channel, steps } => {
                    self.baseline = Some(obs.clone());
                    self.last_command = Some(Command::Encoder {
                        channel,
                        steps,
                        gesture: crate::scenario::Gesture::Scroll,
                    });
                    return Ok(Progress::Device(devices::Operation::EffectPacedTurn {
                        channel,
                        steps,
                    }));
                }
                Action::CaptureEffectRing { encoder } => {
                    return Ok(Progress::Device(devices::Operation::CaptureEffectRing {
                        encoder,
                    }));
                }
                Action::ExpectEffectRingChanged { encoder } => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectEffectRingChanged { encoder },
                    ));
                }
                Action::ExpectEffectType { value } => {
                    return Ok(Progress::Device(devices::Operation::ExpectEffectType {
                        value,
                    }));
                }
                Action::ExpectEffectProcessor { value } => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectEffectProcessor { value },
                    ));
                }
                Action::CaptureEffectState { edits, dialog } => {
                    return Ok(Progress::Device(devices::Operation::CaptureEffectState {
                        edits,
                        dialog,
                    }));
                }
                Action::ExpectEffectName { name } => {
                    return Ok(Progress::Device(devices::Operation::ExpectEffectName {
                        name,
                    }));
                }
                Action::ExpectEffectOutput => {
                    return Ok(Progress::Device(devices::Operation::ExpectEffectOutput));
                }
                Action::ExpectEffectEdits { minimum } => {
                    return Ok(Progress::Device(devices::Operation::ExpectEffectEdits {
                        minimum,
                    }));
                }
                Action::ExpectEffectDialog { active } => {
                    return Ok(Progress::Device(devices::Operation::ExpectEffectDialog {
                        active,
                    }));
                }
                Action::ExpectEffectPanelMode { value } => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectEffectPanelMode { value },
                    ));
                }
                Action::ExpectEffectEditMode { enabled } => {
                    return Ok(Progress::Device(devices::Operation::ExpectEffectEditMode {
                        enabled,
                    }));
                }
                Action::EffectStateEnd => {
                    return Ok(Progress::Device(devices::Operation::EffectStateEnd));
                }
                Action::WaitEffectMode {
                    panel_mode,
                    edit_mode,
                } => {
                    return Ok(Progress::Device(devices::Operation::WaitEffectMode {
                        panel_mode,
                        edit_mode,
                    }));
                }
                Action::WaitEffectSlot {
                    expected_effect_type,
                    expected_processor_type,
                    expected_effect,
                    require_output,
                } => {
                    return Ok(Progress::Device(devices::Operation::WaitEffectSlot {
                        expected_effect_type,
                        expected_processor_type,
                        expected_effect,
                        require_output,
                    }));
                }
                Action::ExpectHeap { minimum_free } => {
                    return Ok(Progress::Device(devices::Operation::ExpectHeap {
                        minimum_free,
                    }));
                }
                Action::HoldChord {
                    controls,
                    stagger_ms,
                    duration_ms,
                    until,
                } => {
                    let targets = controls
                        .iter()
                        .map(|control| control_target(self.model, control))
                        .collect::<Result<Vec<_>, _>>()?;
                    return Ok(Progress::Device(devices::Operation::HoldChord {
                        targets,
                        stagger_ms,
                        duration_ms,
                        until,
                    }));
                }
                Action::UsbStorageBegin => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageBegin));
                }
                Action::UsbStorageInquiry => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageInquiry));
                }
                Action::UsbStorageReady => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageReady));
                }
                Action::UsbStorageCapacity => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageCapacity));
                }
                Action::UsbStorageReadBoot => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageReadBoot));
                }
                Action::UsbStorageAssertBoot => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageAssertBoot));
                }
                Action::UsbStorageLastRead => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageLastRead));
                }
                Action::UsbStorageLastWrite => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageLastWrite));
                }
                Action::UsbStorageLastReadback => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageLastReadback));
                }
                Action::UsbStorageLastAssert => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageLastAssert));
                }
                Action::UsbStorageFatOpen => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageFatOpen));
                }
                Action::UsbStorageCreate {
                    length,
                    multiplier,
                    increment,
                } => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageCreate {
                        length,
                        multiplier,
                        increment,
                    }));
                }
                Action::UsbStorageFlushCreated => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageFlushCreated));
                }
                Action::UsbStorageReadFile => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageReadFile));
                }
                Action::UsbStorageRemoveFile => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageRemoveFile));
                }
                Action::UsbStorageAssertFile => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageAssertFile));
                }
                Action::UsbStorageFlushRemoved => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageFlushRemoved));
                }
                Action::UsbStorageEnd => {
                    return Ok(Progress::Device(devices::Operation::UsbStorageEnd));
                }

                Action::ExpectRecorder => {
                    return Ok(Progress::Device(devices::Operation::ExpectRecorder));
                }
                Action::Restart => return Ok(Progress::Device(devices::Operation::Restart)),
                Action::WarmReset => return Ok(Progress::Device(devices::Operation::WarmReset)),
                Action::PowerBegin { hold_ms, powered } => {
                    return Ok(Progress::Device(devices::Operation::PowerBegin {
                        hold_ms,
                        powered,
                    }));
                }
                Action::PowerWaitAck => {
                    return Ok(Progress::Device(devices::Operation::PowerWaitAck));
                }
                Action::PowerObserveOn { guest_ms } => {
                    return Ok(Progress::Device(devices::Operation::PowerObserveOn {
                        guest_ms,
                    }));
                }
                Action::PowerWaitOff {
                    min_cutoff_ms,
                    max_cutoff_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::PowerWaitOff {
                        min_cutoff_ms,
                        max_cutoff_ms,
                    }));
                }
                Action::PowerObserveStopped {
                    settle_wall_ms,
                    observe_wall_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::PowerObserveStopped {
                        settle_wall_ms,
                        observe_wall_ms,
                    }));
                }
                Action::PowerEnd => return Ok(Progress::Device(devices::Operation::PowerEnd)),
                Action::ExpectPowered { powered } => obs.data.powered == powered,
                Action::SettingsCapture { restored } => {
                    return Ok(Progress::Device(devices::Operation::SettingsCapture {
                        restored,
                    }));
                }
                Action::SettingsVersions => {
                    return Ok(Progress::Device(devices::Operation::SettingsVersions));
                }
                Action::SettingsRtc => {
                    return Ok(Progress::Device(devices::Operation::SettingsRtc));
                }
                Action::SettingsBank => {
                    return Ok(Progress::Device(devices::Operation::SettingsBank));
                }
                Action::SettingsTrace => {
                    return Ok(Progress::Device(devices::Operation::SettingsTrace));
                }
                Action::SettingsPanel => {
                    return Ok(Progress::Device(devices::Operation::SettingsPanel));
                }
                Action::SettingsReload => {
                    return Ok(Progress::Device(devices::Operation::SettingsReload));
                }
                Action::SettingsRtcTiming => {
                    return Ok(Progress::Device(devices::Operation::SettingsRtcTiming));
                }
                Action::SettingsEnd => {
                    return Ok(Progress::Device(devices::Operation::SettingsEnd));
                }
                Action::AudioCallbacksBegin => {
                    return Ok(Progress::Device(devices::Operation::AudioCallbacksBegin));
                }
                Action::AudioCallbacksNext => {
                    return Ok(Progress::Device(devices::Operation::AudioCallbacksNext));
                }
                Action::AudioCallbacksCapture => {
                    return Ok(Progress::Device(devices::Operation::AudioCallbacksCapture));
                }
                Action::AudioCallbacksAssert => {
                    return Ok(Progress::Device(devices::Operation::AudioCallbacksAssert));
                }
                Action::AudioCallbacksEnd => {
                    return Ok(Progress::Device(devices::Operation::AudioCallbacksEnd));
                }
                Action::KnobDialogReady => {
                    return Ok(Progress::Device(devices::Operation::KnobDialogReady));
                }
                Action::KnobDialogGuard => {
                    return Ok(Progress::Device(devices::Operation::KnobDialogGuard));
                }
                Action::KnobDialogBaseline => {
                    return Ok(Progress::Device(devices::Operation::KnobDialogBaseline));
                }
                Action::KnobDialogPreflightBegin => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogPreflightBegin {
                            sd_knob: self.scenario.expects_sd_knob(),
                        },
                    ));
                }
                Action::KnobProbePrepare { probe } => {
                    return Ok(Progress::Device(devices::Operation::KnobProbePrepare {
                        probe,
                    }));
                }
                Action::KnobProbeInject => {
                    return Ok(Progress::Device(devices::Operation::KnobProbeInject));
                }
                Action::KnobProbeTrigger { delta } => {
                    return Ok(Progress::Device(devices::Operation::KnobProbeTrigger {
                        delta,
                    }));
                }
                Action::KnobProbeSample => {
                    return Ok(Progress::Device(devices::Operation::KnobProbeSample));
                }
                Action::KnobProbeRestore => {
                    return Ok(Progress::Device(devices::Operation::KnobProbeRestore));
                }
                Action::KnobProbeAssert => {
                    return Ok(Progress::Device(devices::Operation::KnobProbeAssert));
                }
                Action::KnobRaceBegin => {
                    return Ok(Progress::Device(devices::Operation::KnobRaceBegin));
                }
                Action::KnobRaceWaitRegistration => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobRaceWaitRegistration,
                    ));
                }
                Action::KnobRaceArmCallback => {
                    return Ok(Progress::Device(devices::Operation::KnobRaceArmCallback));
                }
                Action::KnobRaceWaitCallback => {
                    return Ok(Progress::Device(devices::Operation::KnobRaceWaitCallback));
                }
                Action::KnobRaceSample => {
                    return Ok(Progress::Device(devices::Operation::KnobRaceSample));
                }
                Action::KnobRaceRestore => {
                    return Ok(Progress::Device(devices::Operation::KnobRaceRestore));
                }
                Action::KnobRaceAssert => {
                    return Ok(Progress::Device(devices::Operation::KnobRaceAssert));
                }
                Action::KnobRaceCapture { guest_ms, artifact } => {
                    return Ok(Progress::Device(devices::Operation::KnobRaceCapture {
                        guest_ms,
                        artifact: artifact.clone(),
                    }));
                }
                Action::KnobActivationTrigger => {
                    return Ok(Progress::Device(devices::Operation::KnobActivationTrigger));
                }
                Action::KnobActivationWait => {
                    return Ok(Progress::Device(devices::Operation::KnobActivationWait));
                }
                Action::KnobActivationSample => {
                    return Ok(Progress::Device(devices::Operation::KnobActivationSample));
                }
                Action::KnobActivationRestore => {
                    return Ok(Progress::Device(devices::Operation::KnobActivationRestore));
                }
                Action::KnobActivationAssert => {
                    return Ok(Progress::Device(devices::Operation::KnobActivationAssert));
                }
                Action::KnobActiveBegin => {
                    return Ok(Progress::Device(devices::Operation::KnobActiveBegin));
                }
                Action::KnobActiveSampleCallbacks => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobActiveSampleCallbacks,
                    ));
                }
                Action::KnobActiveCheckCallbacks => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobActiveCheckCallbacks,
                    ));
                }
                Action::KnobActiveCheckFrame => {
                    return Ok(Progress::Device(devices::Operation::KnobActiveCheckFrame));
                }
                Action::KnobActiveFinish => {
                    return Ok(Progress::Device(devices::Operation::KnobActiveFinish));
                }
                Action::KnobLevelBegin => {
                    return Ok(Progress::Device(devices::Operation::KnobLevelBegin));
                }
                Action::KnobLevelStart { demo, artifact } => {
                    return Ok(Progress::Device(devices::Operation::KnobLevelStart {
                        demo: demo.clone(),
                        artifact: artifact.clone(),
                    }));
                }
                Action::KnobLevelSweep { sweep } => {
                    return Ok(Progress::Device(devices::Operation::KnobLevelSweep {
                        sweep: sweep.clone(),
                    }));
                }
                Action::KnobLevelExpectZero => {
                    return Ok(Progress::Device(devices::Operation::KnobLevelExpectZero));
                }
                Action::KnobLevelFinish => {
                    return Ok(Progress::Device(devices::Operation::KnobLevelFinish));
                }
                Action::KnobTaskBegin => {
                    return Ok(Progress::Device(devices::Operation::KnobTaskBegin));
                }
                Action::KnobTaskArmHook => {
                    return Ok(Progress::Device(devices::Operation::KnobTaskArmHook));
                }
                Action::KnobTaskWaitHook => {
                    return Ok(Progress::Device(devices::Operation::KnobTaskWaitHook));
                }
                Action::KnobTaskArmCallback => {
                    return Ok(Progress::Device(devices::Operation::KnobTaskArmCallback));
                }
                Action::KnobTaskWaitCallback => {
                    return Ok(Progress::Device(devices::Operation::KnobTaskWaitCallback));
                }
                Action::KnobTaskAssertDistinct => {
                    return Ok(Progress::Device(devices::Operation::KnobTaskAssertDistinct));
                }
                Action::KnobTaskRelease => {
                    return Ok(Progress::Device(devices::Operation::KnobTaskRelease));
                }
                Action::KnobTaskFinish => {
                    return Ok(Progress::Device(devices::Operation::KnobTaskFinish));
                }
                Action::KnobOverlayBegin => {
                    return Ok(Progress::Device(devices::Operation::KnobOverlayBegin));
                }
                Action::KnobOverlayCheckWindow => {
                    return Ok(Progress::Device(devices::Operation::KnobOverlayCheckWindow));
                }
                Action::KnobOverlaySnapshotDescriptors => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlaySnapshotDescriptors,
                    ));
                }
                Action::KnobOverlayCheckDescriptor { field } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayCheckDescriptor { field },
                    ));
                }
                Action::KnobOverlayFinishDescriptors => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayFinishDescriptors,
                    ));
                }
                Action::KnobOverlayCheckResource => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayCheckResource,
                    ));
                }
                Action::KnobOverlayCheckCorners => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayCheckCorners,
                    ));
                }
                Action::KnobOverlayCheckSignature => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayCheckSignature,
                    ));
                }
                Action::KnobOverlayCheckBitmap => {
                    return Ok(Progress::Device(devices::Operation::KnobOverlayCheckBitmap));
                }
                Action::KnobOverlayCheckHeap => {
                    return Ok(Progress::Device(devices::Operation::KnobOverlayCheckHeap));
                }
                Action::KnobOverlayFinish => {
                    return Ok(Progress::Device(devices::Operation::KnobOverlayFinish));
                }
                Action::KnobBitmapReactivate { delta } => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapReactivate {
                        delta,
                    }));
                }
                Action::KnobBitmapWaitActive => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapWaitActive));
                }
                Action::KnobBitmapBegin => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapBegin));
                }
                Action::KnobBitmapCheckBackground {
                    background,
                    expected,
                } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobBitmapCheckBackground {
                            background,
                            expected,
                        },
                    ));
                }
                Action::KnobBitmapStoreBefore => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapStoreBefore));
                }
                Action::KnobBitmapArm => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapArm));
                }
                Action::KnobBitmapWait => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapWait));
                }
                Action::KnobBitmapInvoke { background } => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapInvoke {
                        background,
                    }));
                }
                Action::KnobBitmapCheckFrame => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapCheckFrame));
                }
                Action::KnobBitmapCheckSignature => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobBitmapCheckSignature,
                    ));
                }
                Action::KnobBitmapCheckDescriptor => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobBitmapCheckDescriptor,
                    ));
                }
                Action::KnobBitmapFinish => {
                    return Ok(Progress::Device(devices::Operation::KnobBitmapFinish));
                }
                Action::KnobOverlayReactivate { delta } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayReactivate { delta },
                    ));
                }
                Action::KnobOverlayWaitActive => {
                    return Ok(Progress::Device(devices::Operation::KnobOverlayWaitActive));
                }
                Action::KnobOverlayRefreshBegin => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayRefreshBegin,
                    ));
                }
                Action::KnobOverlayRefreshValue => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayRefreshValue,
                    ));
                }
                Action::KnobOverlayRefreshPixels => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayRefreshPixels,
                    ));
                }
                Action::KnobOverlayRefreshFinish => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobOverlayRefreshFinish,
                    ));
                }
                Action::KnobLockAcquire => {
                    return Ok(Progress::Device(devices::Operation::KnobLockAcquire));
                }
                Action::KnobLockTrigger { delta } => {
                    return Ok(Progress::Device(devices::Operation::KnobLockTrigger {
                        delta,
                    }));
                }
                Action::KnobLockWait => {
                    return Ok(Progress::Device(devices::Operation::KnobLockWait));
                }
                Action::KnobLockSample => {
                    return Ok(Progress::Device(devices::Operation::KnobLockSample));
                }
                Action::KnobLockRestore => {
                    return Ok(Progress::Device(devices::Operation::KnobLockRestore));
                }
                Action::KnobLockAssert => {
                    return Ok(Progress::Device(devices::Operation::KnobLockAssert));
                }
                Action::KnobLockFinish => {
                    return Ok(Progress::Device(devices::Operation::KnobLockFinish));
                }
                Action::KnobDialogModeBegin { scene } => {
                    return Ok(Progress::Device(devices::Operation::KnobDialogModeBegin {
                        scene: scene.clone(),
                    }));
                }
                Action::EnqueueTap { target, hold_ms } => {
                    return Ok(Progress::Device(devices::Operation::EnqueueTap {
                        target,
                        hold_ms,
                    }));
                }
                Action::WaitInputApplied => {
                    return Ok(Progress::Device(devices::Operation::WaitInputApplied));
                }
                Action::WaitKnobParameterMode { mode } => {
                    return Ok(Progress::Device(
                        devices::Operation::WaitKnobParameterMode { mode },
                    ));
                }
                Action::WaitKnobDisplayImage {
                    image,
                    main_timeout_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::WaitKnobDisplayImage {
                        image,
                        main_timeout_ms,
                    }));
                }
                Action::CaptureDisplay { guest_ms, artifact } => {
                    return Ok(Progress::Device(devices::Operation::CaptureDisplay {
                        guest_ms,
                        artifact: artifact.clone(),
                    }));
                }
                Action::ExpectCapturedDisplayImage { image } => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectCapturedDisplayImage {
                            image: image.clone(),
                        },
                    ));
                }
                Action::KnobDialogExpectHeap => {
                    return Ok(Progress::Device(devices::Operation::KnobDialogExpectHeap));
                }
                Action::KnobDialogModeEnd => {
                    return Ok(Progress::Device(devices::Operation::KnobDialogModeEnd));
                }
                Action::KnobDialogAdaptive { ref plan } => {
                    return Ok(Progress::Device(devices::Operation::KnobDialogAdaptive {
                        plan: plan.clone(),
                    }));
                }
                Action::KnobDialogInjectInvalidTag { tag } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogInjectInvalidTag { tag },
                    ));
                }
                Action::KnobDialogWaitInvalidTag => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogWaitInvalidTag,
                    ));
                }
                Action::KnobDialogConfirmInvalidTag => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogConfirmInvalidTag,
                    ));
                }
                Action::KnobDialogSettleLevel { artifact } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogSettleLevel {
                            artifact: artifact.clone(),
                        },
                    ));
                }
                Action::KnobDialogInjectInvalidSignature => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogInjectInvalidSignature,
                    ));
                }
                Action::KnobDialogObserveInvalidSignature { guest_ms } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogObserveInvalidSignature { guest_ms },
                    ));
                }
                Action::KnobDialogSampleInvalidSignature => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogSampleInvalidSignature,
                    ));
                }
                Action::KnobDialogRestoreInvalidSignature => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogRestoreInvalidSignature,
                    ));
                }
                Action::KnobDialogPrepareNotification => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogPrepareNotification,
                    ));
                }
                Action::KnobDialogArmNotificationCallback => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogArmNotificationCallback,
                    ));
                }
                Action::KnobDialogWaitNotificationCallback => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogWaitNotificationCallback,
                    ));
                }
                Action::KnobDialogInvokeNotification { message } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogInvokeNotification { message },
                    ));
                }
                Action::KnobDialogWaitNotificationFrame {
                    clear,
                    artifact,
                    guest_ms,
                    limit_ms,
                } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogWaitNotificationFrame {
                            clear,
                            artifact: artifact.clone(),
                            guest_ms,
                            limit_ms,
                        },
                    ));
                }
                Action::KnobDialogExpectNotificationInvariants { clear } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogExpectNotificationInvariants { clear },
                    ));
                }
                Action::KnobDialogWaitExpiry {
                    interval_ms,
                    limit_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::KnobDialogWaitExpiry {
                        interval_ms,
                        limit_ms,
                    }));
                }
                Action::KnobDialogExpectExpiryFrame { after } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogExpectExpiryFrame { after },
                    ));
                }
                Action::KnobDialogSnapshotRestoration => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogSnapshotRestoration,
                    ));
                }
                Action::KnobDialogCheckRestoration { field } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogCheckRestoration { field },
                    ));
                }
                Action::KnobDialogFinishRestoration => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogFinishRestoration,
                    ));
                }
                Action::KnobDialogExpectRestoredHeap => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogExpectRestoredHeap,
                    ));
                }
                Action::EnqueueEncoderNoAck { channel, steps } => {
                    return Ok(Progress::Device(devices::Operation::EnqueueEncoderNoAck {
                        channel,
                        steps,
                    }));
                }
                Action::EnqueueTapNoAck { target, hold_ms } => {
                    return Ok(Progress::Device(devices::Operation::EnqueueTapNoAck {
                        target,
                        hold_ms,
                    }));
                }
                Action::ReleaseCapturedDisplay => {
                    return Ok(Progress::Device(devices::Operation::ReleaseCapturedDisplay));
                }
                Action::KnobDialogSnapshotNavigation => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogSnapshotNavigation,
                    ));
                }
                Action::KnobDialogCheckNavigation { field } => {
                    return Ok(Progress::Device(
                        devices::Operation::KnobDialogCheckNavigation { field },
                    ));
                }
                Action::KnobDialog => {
                    return Ok(Progress::Device(devices::Operation::KnobDialog));
                }
                Action::KnobPopupOpen {
                    first_steps,
                    fallback_steps,
                    attempt_guest_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::KnobPopupOpen {
                        first_steps,
                        fallback_steps,
                        attempt_guest_ms,
                    }));
                }
                Action::KnobPopupExpectOpen => {
                    return Ok(Progress::Device(devices::Operation::KnobPopupExpectOpen));
                }
                Action::KnobPopupExpectDisplay => {
                    return Ok(Progress::Device(devices::Operation::KnobPopupExpectDisplay));
                }
                Action::KnobPopupExpectValue => {
                    return Ok(Progress::Device(devices::Operation::KnobPopupExpectValue));
                }
                Action::CaptureMenu { menu, path } => {
                    return Ok(Progress::Device(devices::Operation::CaptureMenu {
                        menu,
                        path,
                    }));
                }
                Action::ExpectMenuItems {
                    items,
                    ordered_prefix,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectMenuItems {
                        items,
                        ordered_prefix,
                    }));
                }
                Action::SelectMenuItem { menu, path, title } => {
                    return Ok(Progress::Device(devices::Operation::SelectMenuItem {
                        menu,
                        path,
                        title,
                    }));
                }
                Action::LifecycleStart { profile } => {
                    return Ok(Progress::Device(devices::Operation::LifecycleStart {
                        profile,
                    }));
                }
                Action::LifecycleStop => {
                    return Ok(Progress::Device(devices::Operation::LifecycleStop));
                }
                Action::ExpectLiveUpdateMarkerAbsent => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectLiveUpdateMarkerAbsent,
                    ));
                }
                Action::MarkL6UpdatePending => {
                    return Ok(Progress::Device(devices::Operation::MarkL6UpdatePending));
                }
                Action::ExpectL6UpdateResetVector => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectL6UpdateResetVector,
                    ));
                }
                Action::ExpectL6UpdateComparison { field } => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectL6UpdateComparison { field },
                    ));
                }
                Action::CaptureUpdateMarkerPending => {
                    return Ok(Progress::Device(
                        devices::Operation::CaptureUpdateMarkerPending,
                    ));
                }
                Action::ExpectInstallerOutcome { expected } => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectInstallerOutcome { expected },
                    ));
                }
                Action::BeginWallDeadline { duration_s } => {
                    return Ok(Progress::Device(devices::Operation::BeginWallDeadline {
                        duration_s,
                    }));
                }
                Action::EndWallDeadline => {
                    return Ok(Progress::Device(devices::Operation::EndWallDeadline));
                }
                Action::WaitUsbController => {
                    return Ok(Progress::Device(devices::Operation::WaitUsbController));
                }
                Action::WaitUpdatePanelReady {
                    require_programming,
                } => {
                    return Ok(Progress::Device(devices::Operation::WaitUpdatePanelReady {
                        require_programming,
                    }));
                }
                Action::ExpectUpdateMode { mode } => {
                    return Ok(Progress::Device(devices::Operation::ExpectUpdateMode {
                        mode,
                    }));
                }
                Action::ExpectMainMemory { address, bytes } => {
                    return Ok(Progress::Device(devices::Operation::ExpectMainMemory {
                        address,
                        bytes,
                    }));
                }
                Action::ExpectUpdateComparison { field } => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectUpdateComparison { field },
                    ));
                }
                Action::CaptureInstalledPanel => {
                    return Ok(Progress::Device(devices::Operation::CaptureInstalledPanel));
                }
                Action::ExpectPanelUnchanged => {
                    return Ok(Progress::Device(devices::Operation::ExpectPanelUnchanged));
                }
                Action::ExpectUpdateGui {
                    window,
                    progress_mask,
                    progress_value,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectUpdateGui {
                        window,
                        progress_mask,
                        progress_value,
                    }));
                }
                Action::WaitPanelUptime { guest_ms } => {
                    return Ok(Progress::Device(devices::Operation::WaitPanelUptime {
                        guest_ms,
                    }));
                }
                Action::ExpectUpdateState {
                    mode,
                    flags_mask,
                    flags_value,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectUpdateState {
                        mode,
                        flags_mask,
                        flags_value,
                    }));
                }
                Action::ExpectUpdateMarkerAbsent => {
                    return Ok(Progress::Device(
                        devices::Operation::ExpectUpdateMarkerAbsent,
                    ));
                }
                Action::PatchParityPrepare
                | Action::PatchParityFirmware { .. }
                | Action::PatchParityLoader { .. }
                | Action::PatchParityUnsupported { .. }
                | Action::PatchParityFinish => {
                    return Ok(Progress::Device(devices::Operation::PatchParityHostOnly));
                }
                Action::PanelEventBegin {
                    target,
                    column,
                    row,
                    event,
                } => {
                    return Ok(Progress::Device(devices::Operation::PanelEventBegin {
                        target,
                        column,
                        row,
                        event,
                    }));
                }
                Action::PanelEventPress => {
                    return Ok(Progress::Device(devices::Operation::PanelEventPress));
                }
                Action::PanelEventCapture => {
                    return Ok(Progress::Device(devices::Operation::PanelEventCapture));
                }
                Action::PanelEventReport => {
                    return Ok(Progress::Device(devices::Operation::PanelEventReport));
                }
                Action::PanelEventMapping => {
                    return Ok(Progress::Device(devices::Operation::PanelEventMapping));
                }
                Action::PanelEventRelease => {
                    return Ok(Progress::Device(devices::Operation::PanelEventRelease));
                }
                Action::PanelEventSettle => {
                    return Ok(Progress::Device(devices::Operation::PanelEventSettle));
                }
                Action::PanelEventEnd => {
                    return Ok(Progress::Device(devices::Operation::PanelEventEnd));
                }
                Action::L6GpioBegin { target, event } => {
                    return Ok(Progress::Device(devices::Operation::L6GpioBegin {
                        target,
                        event,
                    }));
                }
                Action::L6GpioPress => {
                    return Ok(Progress::Device(devices::Operation::L6GpioPress));
                }
                Action::L6GpioSubmit => {
                    return Ok(Progress::Device(devices::Operation::L6GpioSubmit));
                }
                Action::L6GpioAssert => {
                    return Ok(Progress::Device(devices::Operation::L6GpioAssert));
                }
                Action::L6GpioDispatch => {
                    return Ok(Progress::Device(devices::Operation::L6GpioDispatch));
                }
                Action::L6GpioRelease => {
                    return Ok(Progress::Device(devices::Operation::L6GpioRelease));
                }
                Action::L6GpioSettle => {
                    return Ok(Progress::Device(devices::Operation::L6GpioSettle));
                }
                Action::L6GpioEnd => return Ok(Progress::Device(devices::Operation::L6GpioEnd)),
                Action::ExpectCardEntry {
                    path,
                    size,
                    matches_state,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectCardEntry {
                        path: path.clone(),
                        size,
                        matches_state,
                    }));
                }
                Action::ExpectPadRecording {
                    pad,
                    sample_rate,
                    hz,
                    duration_ms,
                    playback_window_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectPadRecording {
                        pad,
                        sample_rate,
                        hz,
                        duration_ms,
                        playback_window_ms,
                    }));
                }
                Action::WaitRecordedFiles { files } => {
                    return Ok(Progress::Device(devices::Operation::WaitRecordedFiles {
                        files,
                    }));
                }
                Action::MidiSend { port, bytes } => {
                    return Ok(Progress::Device(devices::Operation::MidiSend {
                        port,
                        bytes,
                    }));
                }
                Action::ExpectRecordedMidi {
                    file,
                    present,
                    track_name,
                    events,
                    duration_of,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectRecordedMidi {
                        file,
                        present,
                        track_name,
                        events,
                        duration_of,
                    }));
                }
                Action::AudioInputTransport {
                    command,
                    position_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::AudioInputTransport {
                        command: command.clone(),
                        position_ms,
                    }));
                }
                Action::AudioInputLoad { channel, loaded } => {
                    return Ok(Progress::Device(devices::Operation::AudioInputLoad {
                        channel,
                        loaded,
                    }));
                }
                Action::WaitAudioInput {
                    playing,
                    min_ms,
                    max_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::WaitAudioInput {
                        playing,
                        min_ms,
                        max_ms,
                    }));
                }
                Action::ExpectAudioInput {
                    playing,
                    min_ms,
                    max_ms,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectAudioInput {
                        playing,
                        min_ms,
                        max_ms,
                    }));
                }
                Action::ExpectOutputTone {
                    sample_rate,
                    hz,
                    left_db,
                    right_db,
                    tolerance_db,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectTone {
                        file: None,
                        match_frames: None,
                        sample_rate,
                        hz,
                        levels: [left_db, right_db],
                        tolerance_db,
                    }));
                }
                Action::ExpectRecordedTone {
                    file,
                    match_frames,
                    sample_rate,
                    hz,
                    left_db,
                    right_db,
                    tolerance_db,
                } => {
                    return Ok(Progress::Device(devices::Operation::ExpectTone {
                        file: Some(file.clone()),
                        match_frames,
                        sample_rate,
                        hz,
                        levels: [left_db, right_db],
                        tolerance_db,
                    }));
                }
                Action::L6maxTapBegin => {
                    return Ok(Progress::Device(devices::Operation::L6maxTapBegin));
                }
                Action::L6maxTapPress => {
                    return Ok(Progress::Device(devices::Operation::L6maxTapPress));
                }
                Action::L6maxTapWait => {
                    return Ok(Progress::Device(devices::Operation::L6maxTapWait));
                }
                Action::L6maxTapAssert => {
                    return Ok(Progress::Device(devices::Operation::L6maxTapAssert));
                }
                Action::L6maxTapRelease => {
                    return Ok(Progress::Device(devices::Operation::L6maxTapRelease));
                }
                Action::L6maxTapEnd => {
                    return Ok(Progress::Device(devices::Operation::L6maxTapEnd));
                }
                Action::L6UsbStartupBegin => {
                    return Ok(Progress::Device(devices::Operation::L6UsbStartupBegin));
                }
                Action::L6UsbStartupCapture => {
                    return Ok(Progress::Device(devices::Operation::L6UsbStartupCapture));
                }
                Action::L6UsbStartupAssertHits => {
                    return Ok(Progress::Device(devices::Operation::L6UsbStartupAssertHits));
                }
                Action::L6UsbStartupAssertWrites => {
                    return Ok(Progress::Device(
                        devices::Operation::L6UsbStartupAssertWrites,
                    ));
                }
                Action::L6UsbStartupAssertReplay => {
                    return Ok(Progress::Device(
                        devices::Operation::L6UsbStartupAssertReplay,
                    ));
                }
                Action::L6UsbStartupEnd => {
                    return Ok(Progress::Device(devices::Operation::L6UsbStartupEnd));
                }
                Action::L6DispatchBegin { group, cc, value } => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchBegin {
                        group,
                        cc,
                        value,
                    }));
                }
                Action::L6DispatchTask => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchTask));
                }
                Action::L6DispatchSemaphore => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchSemaphore));
                }
                Action::L6DispatchIdle => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchIdle));
                }
                Action::L6DispatchInject => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchInject));
                }
                Action::L6DispatchWake => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchWake));
                }
                Action::L6DispatchState => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchState));
                }
                Action::L6DispatchReader => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchReader));
                }
                Action::L6DispatchEvent => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchEvent));
                }
                Action::L6DispatchEq => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchEq));
                }
                Action::L6DispatchObserve => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchObserve));
                }
                Action::L6DispatchSetter { index, value } => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchSetter {
                        index,
                        value,
                    }));
                }
                Action::L6DispatchFinish => {
                    return Ok(Progress::Device(devices::Operation::L6DispatchFinish));
                }
                Action::L6SweepBegin => {
                    return Ok(Progress::Device(devices::Operation::L6SweepBegin));
                }
                Action::L6SweepPanelTap => {
                    return Ok(Progress::Device(devices::Operation::L6SweepPanelTap));
                }
                Action::L6SweepPanelWait => {
                    return Ok(Progress::Device(devices::Operation::L6SweepPanelWait));
                }
                Action::L6SweepPanelTrace => {
                    return Ok(Progress::Device(devices::Operation::L6SweepPanelTrace));
                }
                Action::L6SweepPanelAssert => {
                    return Ok(Progress::Device(devices::Operation::L6SweepPanelAssert));
                }
                Action::L6SweepEncoderBaseline => {
                    return Ok(Progress::Device(devices::Operation::L6SweepEncoderBaseline));
                }
                Action::L6SweepEncoderWait => {
                    return Ok(Progress::Device(devices::Operation::L6SweepEncoderWait));
                }
                Action::L6SweepEncoderTrace => {
                    return Ok(Progress::Device(devices::Operation::L6SweepEncoderTrace));
                }
                Action::L6SweepEncoderAssert => {
                    return Ok(Progress::Device(devices::Operation::L6SweepEncoderAssert));
                }
                Action::L6SweepRejectPanel => {
                    return Ok(Progress::Device(devices::Operation::L6SweepRejectPanel));
                }
                Action::L6SweepRejectEncoder => {
                    return Ok(Progress::Device(devices::Operation::L6SweepRejectEncoder));
                }
                Action::L6SweepEnd => return Ok(Progress::Device(devices::Operation::L6SweepEnd)),
                Action::L6SweepRejectMain { target } => {
                    return Ok(Progress::Device(devices::Operation::L6SweepRejectMain {
                        target,
                    }));
                }
                Action::L6SweepPanelBaseline { target } => {
                    return Ok(Progress::Device(devices::Operation::L6SweepPanelBaseline {
                        target,
                    }));
                }
                Action::L6SweepEncoderSend { index } => {
                    return Ok(Progress::Device(devices::Operation::L6SweepEncoderSend {
                        index,
                    }));
                }
                Action::L6DinSweepBegin => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepBegin));
                }
                Action::L6DinSweepReady => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepReady));
                }
                Action::L6DinSweepMonitor => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepMonitor));
                }
                Action::L6DinSweepBaseline => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepBaseline));
                }
                Action::L6DinSweepSample { cc } => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepSample {
                        cc,
                    }));
                }
                Action::L6DinSweepTrace => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepTrace));
                }
                Action::L6DinSweepDrain => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepDrain));
                }
                Action::L6DinSweepStop => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepStop));
                }
                Action::L6DinSweepCapture => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepCapture));
                }
                Action::L6DinSweepAssert { check } => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepAssert {
                        check,
                    }));
                }
                Action::L6DinSweepEnd => {
                    return Ok(Progress::Device(devices::Operation::L6DinSweepEnd));
                }
                Action::L6maxTimingBegin => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingBegin));
                }
                Action::L6maxTimingSettle { wall_ms } => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingSettle {
                        wall_ms,
                    }));
                }
                Action::L6maxTimingBaseline => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingBaseline));
                }
                Action::L6maxTimingEnqueue {
                    target,
                    hold_ms,
                    pairs,
                } => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingEnqueue {
                        target,
                        hold_ms,
                        pairs,
                    }));
                }
                Action::L6maxTimingWaitFirst => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingWaitFirst));
                }
                Action::L6maxTimingObservePaused { wall_ms } => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingObservePaused { wall_ms },
                    ));
                }
                Action::L6maxTimingCapturePaused => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingCapturePaused,
                    ));
                }
                Action::L6maxTimingAssertPausedClock => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingAssertPausedClock,
                    ));
                }
                Action::L6maxTimingAssertPausedInput => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingAssertPausedInput,
                    ));
                }
                Action::L6maxTimingResume => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingResume));
                }
                Action::L6maxTimingWaitQueued => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingWaitQueued));
                }
                Action::L6maxTimingWaitReports => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingWaitReports));
                }
                Action::L6maxTimingAssertReports => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingAssertReports,
                    ));
                }
                Action::L6maxTimingObserveDisplay { guest_ms } => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingObserveDisplay { guest_ms },
                    ));
                }
                Action::L6maxTimingAssertDisplay => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingAssertDisplay,
                    ));
                }
                Action::L6maxTimingEncoder { index, steps } => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingEncoder {
                        index,
                        steps,
                    }));
                }
                Action::L6maxTimingWaitEncoder => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingWaitEncoder));
                }
                Action::L6maxTimingWaitEncoderReport => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingWaitEncoderReport,
                    ));
                }
                Action::L6maxTimingAssertEncoder => {
                    return Ok(Progress::Device(
                        devices::Operation::L6maxTimingAssertEncoder,
                    ));
                }
                Action::L6maxTimingEnd => {
                    return Ok(Progress::Device(devices::Operation::L6maxTimingEnd));
                }
                Action::L6maxPanelKeyBegin => {
                    return Ok(Progress::Device(devices::Operation::L6maxPanelKeyBegin));
                }
                Action::L6maxPanelKeyCheck {
                    code,
                    bit,
                    word_index,
                    active,
                    wait,
                } => {
                    return Ok(Progress::Device(devices::Operation::L6maxPanelKeyCheck {
                        code,
                        bit,
                        word_index,
                        active,
                        wait,
                    }));
                }
                Action::L6maxPanelKeyInput { target, pressed } => {
                    return Ok(Progress::Device(devices::Operation::L6maxPanelKeyInput {
                        target,
                        pressed,
                    }));
                }
                Action::L6maxPanelKeyEnd => {
                    return Ok(Progress::Device(devices::Operation::L6maxPanelKeyEnd));
                }
                Action::SignalPwmBegin => {
                    return Ok(Progress::Device(devices::Operation::SignalPwmBegin));
                }
                Action::SignalPwmWarmup { start, end, value } => {
                    return Ok(Progress::Device(devices::Operation::SignalPwmWarmup {
                        start,
                        end,
                        value,
                    }));
                }
                Action::SignalPwmDrain { band } => {
                    return Ok(Progress::Device(devices::Operation::SignalPwmDrain {
                        band,
                    }));
                }
                Action::SignalPwmStage {
                    band,
                    start,
                    end,
                    value,
                } => {
                    return Ok(Progress::Device(devices::Operation::SignalPwmStage {
                        band,
                        start,
                        end,
                        value,
                    }));
                }
                Action::SignalPwmAssert { band, channel } => {
                    return Ok(Progress::Device(devices::Operation::SignalPwmAssert {
                        band,
                        channel,
                    }));
                }
                Action::SignalPwmEnd => {
                    return Ok(Progress::Device(devices::Operation::SignalPwmEnd));
                }
                Action::L6MeterBegin => {
                    return Ok(Progress::Device(devices::Operation::L6MeterBegin));
                }
                Action::L6MeterStage { value } => {
                    return Ok(Progress::Device(devices::Operation::L6MeterStage { value }));
                }
                Action::L6MeterAssert => {
                    return Ok(Progress::Device(devices::Operation::L6MeterAssert));
                }
                Action::L6MeterEnd => return Ok(Progress::Device(devices::Operation::L6MeterEnd)),
                Action::Wait { until } => {
                    if until == "sd-patch-loaded" {
                        return Ok(Progress::Device(devices::Operation::WaitSdPatchLoaded));
                    }
                    if until == "sd-patch-empty" {
                        return Ok(Progress::Device(devices::Operation::WaitSdPatchEmpty));
                    }
                    if until == "boot-ready" {
                        // Without the setup floor, L6max also needs its screen
                        // to have held one frame for a guest second.
                        let display_settled =
                            !self.scenario.spec_state || main_display_quiet(&obs.main);
                        ready
                            && (self.model == Model::L6
                                || (obs.data.display.iter().any(|b| *b != 0) && display_settled))
                    } else if until == "mixer-ready" {
                        // MAIN restores every ring at once after the sweep;
                        // L6 then lights its editing-mode lamp.
                        self.warm_reset_readiness.is_none()
                            && rings(obs.data.indicators)[..self.model.channels()]
                                .iter()
                                .all(|mask| *mask != 0)
                            && (self.model != Model::L6
                                || l6_mode_leds(obs.data.indicators).contains(&true))
                    } else {
                        self.panel_quiet.is_some_and(|(_, since)| {
                            obs.panel.guest_ms.wrapping_sub(since) >= 1000
                        })
                    }
                }
                Action::SelectMode { mode } => {
                    let index = mode_index(self.model, &mode)?;
                    let lit = if self.model == Model::L6 {
                        l6_mode_leds(obs.data.indicators)[index]
                    } else {
                        leds(obs.data.indicators)[17 + index]
                    };
                    if !self.dispatched && !lit {
                        let settled = self.panel_quiet.is_some_and(|(_, since)| {
                            obs.panel.guest_ms.wrapping_sub(since) >= 1000
                        });
                        if !settled {
                            return Ok(Progress::Waiting);
                        }
                        return self.dispatch(
                            Command::Press {
                                target: control_target(self.model, &format!("mode.{mode}"))?,
                            },
                            obs,
                        );
                    }
                    lit && (!self.dispatched || self.acknowledged(&obs)?)
                }
                Action::ExpectMode { mode } => {
                    let index = mode_index(self.model, &mode)?;
                    if self.model == Model::L6 {
                        l6_mode_leds(obs.data.indicators)[index]
                    } else {
                        leds(obs.data.indicators)[17 + index]
                    }
                }
                Action::Delay { guest_ms } | Action::ObserveDuration { guest_ms, .. } => {
                    elapsed >= guest_ms
                }
                Action::Switch { control, enabled } => {
                    if !self.dispatched {
                        return self.dispatch(
                            Command::Switch {
                                target: control_target(self.model, &control)?,
                                enabled,
                            },
                            obs,
                        );
                    }
                    self.acknowledged(&obs)?
                        && obs.data.switches[control_target(self.model, &control)? as usize]
                            == enabled
                }
                Action::ExpectDisplayAfterPress => {
                    let (press_started, press_guest, wall_timeout, guest_timeout) = self
                        .last_press_deadline
                        .ok_or("display change requires a preceding press")?;
                    if !matches!(self.last_command, Some(Command::Press { .. })) {
                        return Err("display change requires a preceding press".into());
                    }
                    if now.duration_since(press_started) > Duration::from_secs(wall_timeout)
                        || obs.panel.guest_ms.wrapping_sub(press_guest) > guest_timeout
                    {
                        return Err(format!(
                            "step {} timed out: display did not change before the press deadline; observed {}; startup={:?}",
                            self.step + 1,
                            obs.summary(),
                            self.startup
                        ));
                    }
                    self.acknowledged(&obs)?
                        && self
                            .baseline
                            .as_ref()
                            .is_some_and(|baseline| baseline.data.display != obs.data.display)
                }
                Action::Press { control } => {
                    if !self.dispatched {
                        return self.dispatch(
                            Command::Press {
                                target: control_target(self.model, &control)?,
                            },
                            obs,
                        );
                    }
                    let target = control_target(self.model, &control)?;
                    if control == "power"
                        && self
                            .baseline
                            .as_ref()
                            .is_some_and(|baseline| baseline.data.powered != obs.data.powered)
                    {
                        true
                    } else if !obs.data.powered && self.model == Model::L6 && target != 53 {
                        obs.data.switches[target as usize]
                    } else {
                        self.acknowledged(&obs)?
                    }
                }
                Action::Hold {
                    control,
                    duration_ms,
                } => {
                    let target = control_target(self.model, &control)?;
                    if !self.dispatched {
                        return self.dispatch(
                            Command::HoldDown {
                                target,
                                duration_ms,
                            },
                            obs,
                        );
                    }
                    if control == "power" && !obs.data.powered {
                        if elapsed < duration_ms {
                            return Err("power shut down before the required hold duration".into());
                        }
                        true
                    } else {
                        match self.last_command.as_ref() {
                            Some(Command::HoldDown { .. }) if elapsed < duration_ms => false,
                            Some(Command::HoldDown { .. }) => {
                                return self.dispatch(Command::Release { target }, obs);
                            }
                            Some(Command::Release { .. }) => self.acknowledged(&obs)?,
                            _ => return Err("hold action lost its press state".into()),
                        }
                    }
                }
                Action::MomentaryDown {
                    control,
                    duration_ms,
                } => {
                    if !self.dispatched {
                        if self.momentary.is_some() {
                            return Err("momentary input already held".into());
                        }
                        let target = control_target(self.model, &control)?;
                        let [press_pattern, release_pattern] =
                            trace::button_packets(self.model, &control)?;
                        self.momentary = Some(MomentaryState {
                            control,
                            target,
                            started: entered,
                            guest_start,
                            guest_timeout_ms: step.guest_timeout_ms,
                            wall_timeout_s: step.wall_timeout_s,
                            press_count: obs.traces.get(&press_pattern).copied().unwrap_or(0),
                            release_count: obs.traces.get(&release_pattern).copied().unwrap_or(0),
                            press_pattern,
                            release_pattern,
                        });
                        return self.dispatch(
                            Command::HoldDown {
                                target,
                                duration_ms,
                            },
                            obs,
                        );
                    }
                    let state = self.momentary.as_ref().ok_or("momentary input missing")?;
                    let presses = obs
                        .traces
                        .get(&state.press_pattern)
                        .copied()
                        .unwrap_or(0)
                        .saturating_sub(state.press_count);
                    self.acknowledged(&obs)? && presses == 1
                }
                Action::MomentaryUp { control } => {
                    let state = self.momentary.as_ref().ok_or("momentary input missing")?;
                    if state.control != control {
                        return Err("momentary release does not match held input".into());
                    }
                    let target = state.target;
                    if !self.dispatched {
                        return self.dispatch(Command::Release { target }, obs);
                    }
                    let releases = obs
                        .traces
                        .get(&state.release_pattern)
                        .copied()
                        .unwrap_or(0)
                        .saturating_sub(state.release_count);
                    if self.acknowledged(&obs)? && releases == 1 {
                        self.momentary = None;
                        true
                    } else {
                        false
                    }
                }
                Action::ExpectScene {
                    scene,
                    lit,
                    checkpoint,
                    changed,
                } => {
                    if self.model != Model::L6 {
                        return Err("scene lamp assertions currently support L6 only".into());
                    }
                    let current = l6max_host::indicators::l6_scene_leds(obs.data.indicators);
                    let previous = checkpoint
                        .as_ref()
                        .map(|name| {
                            self.checkpoints
                                .get(name)
                                .ok_or("checkpoint not executed for this model")
                                .map(|state| {
                                    l6max_host::indicators::l6_scene_leds(state.data.indicators)
                                })
                        })
                        .transpose()?;
                    current[scene - 1] == lit
                        && (!changed
                            || previous
                                .is_some_and(|previous| current[scene - 1] != previous[scene - 1]))
                }
                Action::ExpectButtonLed {
                    control,
                    lit,
                    checkpoint,
                    changed,
                    same,
                } => {
                    let index = crate::scenario::l6_button_led_index(self.model, &control)?;
                    let current = panel_led_state(self.model, obs.data, index);
                    let previous = checkpoint
                        .as_ref()
                        .map(|name| {
                            self.checkpoints
                                .get(name)
                                .ok_or("checkpoint not executed for this model")
                                .map(|state| panel_led_state(self.model, state.data, index))
                        })
                        .transpose()?;
                    lit.is_none_or(|lit| current == lit)
                        && (!changed || previous.is_some_and(|previous| current != previous))
                        && (!same || previous.is_some_and(|previous| current == previous))
                }
                Action::ExpectSignalLamp {
                    channel,
                    green,
                    red,
                } => {
                    let [red_duty, green_duty] =
                        l6max_host::indicators::signal_levels(obs.data.indicator_levels)
                            [channel - 1];
                    green.is_none_or(|lit| (green_duty > 0) == lit)
                        && red.is_none_or(|lit| (red_duty > 0) == lit)
                }
                Action::ExpectEffect { effect } => {
                    if self.model != Model::L6 {
                        return Err("effect assertions currently support L6 only".into());
                    }
                    let effects = ["hall", "room", "spring", "delay", "echo"];
                    let index = effects
                        .iter()
                        .position(|value| *value == effect)
                        .ok_or("unknown effect")?;
                    l6max_host::indicators::l6_effect_leds(obs.data.indicators)
                        == std::array::from_fn(|i| i == index)
                }
                Action::Encoder {
                    channel,
                    steps,
                    gesture,
                } => {
                    if !self.dispatched {
                        return self.dispatch(
                            Command::Encoder {
                                channel,
                                steps,
                                gesture,
                            },
                            obs,
                        );
                    }
                    self.acknowledged(&obs)?
                }
                Action::Analog {
                    channel,
                    steps,
                    gesture,
                } => {
                    if !self.dispatched {
                        return self.dispatch(
                            Command::Analog {
                                channel,
                                steps,
                                gesture,
                            },
                            obs,
                        );
                    }
                    self.acknowledged(&obs)?
                }
                Action::ExpectAnalog { channel, value } => {
                    let Some(Command::Analog {
                        channel: previous, ..
                    }) = self.last_command.as_ref()
                    else {
                        return Err("analog assertion needs a preceding analog action".into());
                    };
                    if *previous != channel {
                        return Err("analog assertion channel differs from preceding action".into());
                    }
                    let adc_index = (l6max_host::controls::analog_channels(self.model)[channel - 1]
                        - 3) as usize;
                    obs.data.analog[channel - 1] == value
                        && obs.main.adc_samples[adc_index] == value
                }
                Action::ExpectEncoderReports => {
                    if !matches!(self.last_command, Some(Command::Encoder { .. })) {
                        return Err(
                            "encoder report assertion needs a preceding encoder action".into()
                        );
                    }
                    self.encoder_reports_ready(&obs)?
                        && obs.panel.guest_ms.wrapping_sub(self.last_report_guest) >= 1000
                }
                Action::ExpectRing {
                    channel,
                    mask,
                    same_as_checkpoint,
                    changed,
                    only,
                    checkpoint,
                    settle_ms,
                } => {
                    let base = self
                        .baseline
                        .as_ref()
                        .ok_or("ring assertion needs a preceding action")?;
                    let before = rings(base.data.indicators);
                    let after = rings(obs.data.indicators);
                    let same_as_checkpoint = same_as_checkpoint.as_ref().is_none_or(|name| {
                        self.checkpoints.get(name).is_some_and(|checkpoint| {
                            rings(checkpoint.data.indicators)[channel - 1] == after[channel - 1]
                        })
                    });
                    let reports_ready = self.encoder_reports_ready(&obs)?;
                    if only
                        && after
                            .iter()
                            .take(self.model.channels())
                            .zip(before)
                            .enumerate()
                            .any(|(i, (a, b))| i != channel - 1 && *a != b)
                    {
                        return Err("encoder changed an unrelated ring".into());
                    }
                    let settled = self.ring_quiet.is_some_and(|(_, since)| {
                        obs.panel.guest_ms.wrapping_sub(since) >= settle_ms
                    }) && obs.panel.guest_ms.wrapping_sub(self.last_report_guest)
                        >= settle_ms;
                    reports_ready
                        && settled
                        // Firmware accelerates encoders by report spacing, so
                        // assert the direction of a turn and not its exact mask.
                        && checkpoint.as_ref().is_none_or(|_| {
                            let moved = after[channel - 1].count_ones() as i64
                                - before[channel - 1].count_ones() as i64;
                            match self.last_command {
                                Some(Command::Encoder { steps, .. }) => {
                                    moved.signum() == i64::from(steps.signum())
                                }
                                _ => moved == 0,
                            }
                        })
                        && mask.is_none_or(|v| after[channel - 1] == v)
                        && same_as_checkpoint
                        && (!changed || before[channel - 1] != after[channel - 1])
                }
                Action::ExpectRingLevel {
                    channel,
                    segment,
                    min,
                    max,
                } => {
                    let levels =
                        l6max_host::indicators::ring_levels(obs.data.indicator_levels)[channel - 1];
                    let level = segment.map_or_else(
                        || levels.into_iter().max().unwrap_or(0),
                        |segment| levels[usize::from(segment - 1)],
                    );
                    (min..=max).contains(&level)
                }
                Action::ExpectMute { channel } => {
                    let base = self
                        .baseline
                        .as_ref()
                        .ok_or("mute assertion needs a preceding action")?;
                    let decode = |data: PanelData| {
                        if self.model == Model::L6 {
                            l6_button_leds(data.indicators)[channel - 1]
                        } else {
                            leds(data.indicators)[channel - 1]
                        }
                    };
                    decode(obs.data) != decode(base.data)
                        && self.panel_quiet.is_some_and(|(_, since)| {
                            obs.panel.guest_ms.wrapping_sub(since) >= 1000
                        })
                }
            };
            if !done {
                return Ok(Progress::Waiting);
            }
            self.record(
                json!({"event":"step-passed","step":self.step+1,"observation":obs.summary()}),
            );
            self.completed
                .push(json!({"step":self.step+1,"guest_ms":obs.panel.guest_ms}));
            self.step += 1;
            self.entered = None;
            self.settling = None;
            self.dispatched = false;
        }
        Ok(Progress::Complete)
    }
    fn encoder_reports_ready(&self, obs: &Observation) -> Result<bool, String> {
        let Some(Command::Encoder { steps, .. }) = self.last_command else {
            return Ok(true);
        };
        let base = self
            .baseline
            .as_ref()
            .ok_or("encoder assertion needs an action baseline")?;
        let delta = obs.reports.saturating_sub(base.reports);
        if delta > u64::from(steps.unsigned_abs()) {
            return Err(format!("duplicate encoder reports: {delta}"));
        }
        Ok(delta == u64::from(steps.unsigned_abs()))
    }
    pub(crate) fn trace_file(&mut self, path: PathBuf) {
        self.trace_path = path;
    }
    pub(crate) fn restarted(&mut self, logs: &Path) {
        self.guest_restarted(logs);
        self.baseline = None;
        self.last_command = None;
    }
    pub fn guest_restarted(&mut self, logs: &Path) {
        self.trace.restart();
        self.trace_path = logs.join("engine.trace");
        self.startup = BootReadiness::new(self.scenario.spec_state);
        self.warm_reset_readiness = None;
        self.entered = None;
        self.settling = None;
        self.last_press_deadline = None;
        self.panel_quiet = None;
        self.ring_quiet = None;
        self.last_report_guest = 0;
        self.last = None;
        self.allowed_rejections = [0, 0];
    }
    pub fn current_display_index(&self) -> usize {
        self.scenario.step[..=self.step]
            .iter()
            .filter(|step| step.applies_to(self.model))
            .count()
    }
    pub fn current_progress_index(&self) -> usize {
        self.scenario.step[..=self.step]
            .iter()
            .filter(|step| step.applies_to(self.model))
            .count()
    }

    /// Discard readiness from before an in-place MAIN reset. Panel firmware
    /// and its input connection continue running, so require a new indicator
    /// transition after the QMP reset barrier before recognizing a boot sweep.
    pub fn warm_reset(&mut self, old_indicators: [u32; 8], barrier_updates: u64) {
        self.startup = BootReadiness::new(true);
        self.warm_reset_readiness = Some(WarmResetReadiness {
            old_indicators,
            barrier_updates,
            fresh_transition_seen: false,
        });
        self.panel_quiet = None;
        self.ring_quiet = None;
        self.last = None;
        self.baseline = None;
        self.last_command = None;
        self.last_press_deadline = None;
    }
    pub fn current_step(&self) -> usize {
        self.step
    }

    /// Complete a typed engine operation; its assertion evidence joins the same report.
    /// Retain an assertion failure while later steps collect evidence.
    pub fn defer_assertion_failure(&mut self, error: String) {
        let failure = crate::progress::StepFailure {
            index: self.current_display_index(),
            label: crate::progress::step_label(&self.scenario.step[self.step].action),
            error,
        };
        self.progress
            .emit(crate::progress::CaseEvent::DeferredAssertionFailed {
                failure: failure.clone(),
            });
        self.deferred_failures.push((self.step + 1, failure));
    }
    pub fn mark_deferred_terminal(&mut self) {
        self.deferred_terminal = true;
    }
    pub fn deferred_assertion_error(&self) -> Option<String> {
        (!self.deferred_failures.is_empty()).then(|| {
            self.deferred_failures
                .iter()
                .map(|(_, f)| f.error.as_str())
                .collect::<Vec<_>>()
                .join("; ")
        })
    }

    pub fn device_finished(&mut self, evidence: Value) {
        // The L6 sweep verifies these exact counts before completing each
        // scoped action. Device evidence is data, not runner policy.
        if self.model == Model::L6 {
            self.allowed_rejections = match self.scenario.step[self.step].action {
                Action::L6SweepRejectMain { target: 0 } => [1, 0],
                Action::L6SweepRejectMain { target: 5 } => [2, 0],
                Action::L6SweepRejectPanel => [2, 1],
                Action::L6SweepRejectEncoder | Action::L6SweepEnd => [2, 2],
                _ => self.allowed_rejections,
            };
        }
        self.record(json!({"event":"device-result","step":self.step+1,"evidence":evidence}));
        self.completed
            .push(json!({"step":self.step+1,"device":true}));
        self.step += 1;
        self.entered = None;
        self.settling = None;
        self.dispatched = false;
    }
    fn dispatch(&mut self, command: Command, obs: Observation) -> Result<Progress, String> {
        self.last_press_deadline = match (
            &command,
            &self.scenario.step[self.step].action,
            self.entered,
        ) {
            (Command::Press { .. }, Action::Press { .. }, Some((started, guest))) => {
                let step = &self.scenario.step[self.step];
                Some((started, guest, step.wall_timeout_s, step.guest_timeout_ms))
            }
            _ => None,
        };
        self.record(json!({"event":"dispatch","step":self.step+1,"command":format!("{command:?}"),"observation":obs.summary()}));
        self.baseline = Some(obs);
        self.last_command = Some(command.clone());
        self.dispatched = true;
        Ok(Progress::Dispatch(command))
    }
    /// Take a held momentary input for adapter cleanup after any failure.
    pub fn take_held_release(&mut self) -> Option<Command> {
        self.momentary.take().map(|scope| Command::Release {
            target: scope.target,
        })
    }

    fn acknowledged(&self, obs: &Observation) -> Result<bool, String> {
        let base = self.baseline.as_ref().unwrap();
        let (current, old, count) = match self.last_command.as_ref().unwrap() {
            Command::Encoder { .. } | Command::Switch { .. } => (&obs.panel, &base.panel, 1),
            Command::Analog { .. } => (&obs.main, &base.main, 1),
            Command::HoldDown { target, .. } | Command::Release { target } => {
                if matches!(target, 0 | 4 | 5 | 48..=53) {
                    (&obs.main, &base.main, 1)
                } else {
                    (&obs.panel, &base.panel, 1)
                }
            }
            Command::Press { target } if matches!(target, 0 | 4 | 5 | 48..=53) => {
                (&obs.main, &base.main, 2)
            }
            Command::Press { .. } => (&obs.panel, &base.panel, 2),
        };
        if current.sent > old.sent + count {
            return Err("unexpected concurrent input; leave the test window untouched".into());
        }
        // DOWN and explicit UP each return APPLIED; UP is acknowledged after
        // the minimum hold expires. RELEASED belongs to automatic TAP only.
        Ok(current.applied >= old.applied + count)
    }

    fn record(&mut self, event: Value) {
        tracing::debug!(event=event["event"].as_str().unwrap_or("observation"),scenario=%self.scenario.name,model=self.model.name(),step=self.step+1,detail=%event,"scenario event");
        if self.history.len() == 128 {
            self.history.pop_front();
        }
        self.history.push_back(event);
    }
    /// Capture before disposing of a boot, outside the scenario's timed steps.
    pub fn capture_resources(
        &mut self,
        control: &l6ctl::OwnedControl<'_>,
        boundary: crate::resources::Boundary,
    ) {
        if let Some(boots) = &mut self.resource_boots {
            boots.push(crate::resources::Boot::capture(
                self.model, control, boundary, self.step,
            ));
        }
    }

    pub fn finish(&self, outcome: &str, error: Option<&str>) -> Result<(), String> {
        let deferred = if error.is_some() && self.deferred_terminal {
            self.deferred_failures.first()
        } else {
            None
        };
        let failure = deferred.map(|(_, failure)| failure.clone()).or_else(|| {
            error.map(|error| crate::progress::StepFailure {
                index: self
                    .scenario
                    .step
                    .iter()
                    .take(self.step.saturating_add(1))
                    .filter(|step| step.applies_to(self.model))
                    .count(),
                label: self
                    .scenario
                    .step
                    .get(self.step)
                    .map(|step| crate::progress::step_label(&step.action))
                    .unwrap_or_else(|| "Scenario cleanup".into()),
                error: error.to_owned(),
            })
        });
        self.progress
            .emit(crate::progress::CaseEvent::ScenarioFinished {
                failure: failure.clone(),
                finished_unix_ms: crate::progress::unix_ms(),
                outcome: if outcome == "PASS" {
                    crate::progress::Outcome::Pass
                } else {
                    crate::progress::Outcome::Fail
                },
            });
        if let Some(error) = error {
            tracing::error!(event="scenario_finished",scenario=%self.scenario.name,model=self.model.name(),step=self.step+1,outcome,%error,"scenario failed");
        } else {
            tracing::info!(event="scenario_finished",scenario=%self.scenario.name,model=self.model.name(),outcome,"scenario completed");
        }
        let mut report = json!({"schema":1,"scenario":self.scenario.name,"model":self.model.name(),"outcome":outcome,
            "failed_step": if error.is_some(){Some(deferred.map_or(self.step + 1, |(step, _)| *step))}else{None}, "failed_step_label":failure.as_ref().map(|f| &f.label), "error":error,"deferred_failures":self.deferred_failures.iter().map(|(_, failure)| failure).collect::<Vec<_>>(),"wall_seconds":self.started.elapsed().as_secs_f64(),
            "trace_file":self.trace_path,"completed_steps":self.completed,"last_observation":self.last.as_ref().map(Observation::summary),"events":self.history});
        if let Some(boots) = &self.resource_boots {
            report["resource_boots"] = json!(boots);
        }
        fs::write(
            self.logs.join("scenario.json"),
            serde_json::to_vec_pretty(&report).unwrap(),
        )
        .map_err(|e| e.to_string())?;
        if let Some(last) = &self.last {
            save_display(&last.data, &self.logs, "display")?;
        }
        Ok(())
    }
}

fn save_display(data: &PanelData, logs: &Path, name: &str) -> Result<(), String> {
    fs::write(logs.join(format!("{name}.txt")), data.display_ascii()).map_err(|e| e.to_string())?;
    image::GrayImage::from_fn(128, 64, |x, y| {
        let index = ((63 - y as usize) / 8) * 128 + x as usize;
        image::Luma(
            [if data.display[index] >> ((63 - y as usize) % 8) & 1 != 0 {
                255
            } else {
                0
            }],
        )
    })
    .save(logs.join(format!("{name}.png")))
    .map_err(|e| e.to_string())
}

/// L6max non-ring lamp index of TAP in `indicators::LED_PINS`.
const L6MAX_TAP_LED: usize = 33;
/// Indicator rows used to decide that panel output has settled. The L6max
/// TAP lamp flashes at the effect tempo (about every 500 guest ms at the
/// default 120 BPM) for as long as the device runs, so it never settles.
/// It is excluded; every other lamp and ring still has to hold still.
fn settling_rows(model: Model, mut rows: [u32; 8]) -> [u32; 8] {
    if model == Model::L6max {
        let (row, column) = l6max_host::indicators::LED_PINS[L6MAX_TAP_LED];
        rows[row] &= !(1 << (column ^ 7));
    }
    rows
}

#[cfg(test)]
mod tests;

/// The name a display check's saved frame takes after its reference.
fn reference_label(path: &Path) -> String {
    path.file_stem()
        .map_or("display".into(), |stem| stem.to_string_lossy().into_owned())
}

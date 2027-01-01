//! Strict scenario schema, composition and semantic model mappings.
use crate::trace;
use l6fw::Model;
pub use l6max_host::controls::{control_target, mode_index};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub mod adaptive;
mod validate;
/// How a case drives the emulator.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Deserialize,
    schemars::JsonSchema,
    Serialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Backend {
    /// The scenario runner drives a headless engine.
    Headless,
    /// The scenario runs through the GUI.
    Gui,
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, schemars::JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum DinSweepCheck {
    Uart,
    RingBytes,
    WriteIndex,
    ReadIndex,
    Indicator,
    Handler,
    Submitter,
    Reader,
    Setter,
    Mixer,
}

/// Named fields in the ordered, non-atomic dialog restoration snapshot.
#[derive(Clone, Copy, Debug, Deserialize, schemars::JsonSchema, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum RestorationField {
    Window,
    Signature,
    Bitmap,
    BitmapDescriptor,
    NotificationSemaphore,
    TextResources,
    SharedPointer,
    SharedContents,
    TextLengths,
    Widget7,
    Widget33,
    Background10,
    Background37,
    Background48,
    Callback,
}

/// Individual navigation restoration fields in original check order.
#[derive(Clone, Copy, Debug, Deserialize, schemars::JsonSchema, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum NavigationField {
    Window,
    Signature,
    Bitmap,
    BitmapDescriptor,
    NotificationSemaphore,
    SharedContents,
    Widget7,
    Widget33,
    Background10,
    Background37,
    Background48,
    Callback,
}

/// Ordered fields in the retained overlay descriptor snapshot.
#[derive(Clone, Copy, Debug, Deserialize, schemars::JsonSchema, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum PreflightProbe {
    Descriptor,
    TextAlias,
    LayerCollision,
    WidgetLayer,
    BackgroundLayer,
}
impl PreflightProbe {
    pub(crate) fn index(self) -> usize {
        match self {
            Self::Descriptor => 0,
            Self::TextAlias => 1,
            Self::LayerCollision => 2,
            Self::WidgetLayer => 3,
            Self::BackgroundLayer => 4,
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, schemars::JsonSchema, Serialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum OverlayDescriptorField {
    Widget7,
    Widget33,
    Background10,
    Background37,
    Background48,
}

/// A condition that ends a held chord.
#[derive(Clone, Copy, Debug, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ChordCondition {
    FactoryMode,
}

/// A deliberate test observation, rather than a readiness delay.
#[derive(Clone, Copy, Debug, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ObservationActivity {
    Recording,
    Playback,
    AudioOutput,
}

/// Where a `midi-send` step delivers its bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MidiSendPort {
    /// The MIDI IN jack.
    Din,
    /// USB MIDI cable 0, the MIDI IN/OUT port.
    Usb,
}

/// A channel message `expect-recorded-midi` requires, in file order.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RecordedMidiEvent {
    /// The complete message, status byte first.
    pub bytes: Vec<u8>,
    /// Match a message that starts with `bytes`: a status byte and fewer data
    /// bytes than the message has, for values that depend on earlier state.
    #[serde(default)]
    pub prefix: bool,
    /// Earliest time into the take, in milliseconds.
    #[serde(default)]
    pub min_ms: Option<u32>,
    /// Latest time into the take, in milliseconds.
    #[serde(default)]
    pub max_ms: Option<u32>,
}

/// MIDI transport used by a bounded mixer/DIN observation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MidiProbePort {
    Mixer,
    Din,
}

/// Case-local synthetic L6max update card variant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateFixture {
    BadChecksum,
    BadChecksumStock,
    L6Stock,
    L6Matching,
    L6PatchedMidi,
    L6PatchedRate,
    L6PatchedMidiRecorder,
    SyntheticValid,
    PatchedMidi,
    PatchedDin,
    PatchedRate,
    PatchedMidiRecorder,
    PatchedKnob,
    PatchedKnobMidi,
}

impl UpdateFixture {
    pub fn is_l6(self) -> bool {
        matches!(
            self,
            Self::L6Stock
                | Self::L6Matching
                | Self::L6PatchedMidi
                | Self::L6PatchedRate
                | Self::L6PatchedMidiRecorder
        )
    }

    pub fn is_patched(self) -> bool {
        matches!(
            self,
            Self::PatchedMidi
                | Self::PatchedDin
                | Self::PatchedMidiRecorder
                | Self::L6PatchedMidi
                | Self::L6PatchedRate
                | Self::PatchedRate
                | Self::L6PatchedMidiRecorder
                | Self::PatchedKnob
                | Self::PatchedKnobMidi
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateGoal {
    Handoff,
    Install,
}

/// One boot generation of a managed update lifecycle.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum LifecycleBoot {
    Initial,
    Installer,
    Restart,
    Verify,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallerExpected {
    Installed,
    NoPending,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum UpdateComparisonField {
    MainPayload,
    BootRegion,
    ProtectedRegion,
    PanelImage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum L6UpdateField {
    MainFirmware,
    MainTrailer,
    SecondaryFirmware,
    SecondaryTrailer,
    PackageFooter,
    BootRegion,
    ProtectedRegion,
    ResourceNor,
}

/// Where a scenario's effect replacements are installed.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, schemars::JsonSchema, Serialize,
)]
#[serde(rename_all = "kebab-case")]
pub enum EffectPlacement {
    /// In the composed SD bundle the Patch loader loads; needs `sd_patches`.
    #[default]
    Sd,
    /// In the firmware the case boots, with its `patches`.
    Firmware,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::Headless => "headless",
            Backend::Gui => "gui",
        }
    }
}

impl std::fmt::Display for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

#[derive(Clone, Debug, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub version: u32,
    /// What logs and reports call the scenario: its file's name, or the
    /// case id when the test driver loads it. Never written in the file, so
    /// a case has one name, from its path, and renaming it changes nothing
    /// the scenario does.
    #[serde(skip)]
    #[schemars(skip)]
    pub name: String,
    pub models: Vec<Model>,
    /// The scenario owns a disposable factory state and card instead of the
    /// driver's, as the factory protocol test needs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub factory_fixture: bool,
    /// Boot from the state spec `tests/emulator/fixtures/states/<model>-<state>.toml`;
    /// [`DEFAULT_STATE`] when the file names none, and no state (first boot)
    /// for `"none"`.
    pub state: Option<String>,
    /// Build the case's card from `tests/emulator/fixtures/cards/<card>.toml`;
    /// [`DEFAULT_CARD`] when the file names none, and no card for `"none"`.
    pub card: Option<String>,
    /// How the test driver runs this scenario as a case; the scenario itself
    /// ignores it.
    #[serde(default, skip_serializing)]
    #[schemars(skip)]
    pub case: Option<toml::Table>,
    /// Firmware patches applied to the configured package.
    #[serde(default)]
    pub patches: Vec<String>,
    /// Patches the engine installs on a device already running the stock firmware.
    #[serde(default)]
    pub installed_patches: Vec<String>,
    /// Patches the engine delivers on the case's card, as `--sd-patch` does: it
    /// installs the Patch loader and writes the hosted modules to `PATCHES/`.
    #[serde(default)]
    pub installed_sd_patches: Vec<String>,
    /// Build the experimental persistent Patch loader and the selected SD bundle.
    /// An empty list installs only the loader for a no-module baseline.
    pub sd_patches: Option<Vec<String>>,
    /// Explicit stock effect slot assignments, installed where
    /// `effect_placement` says.
    #[serde(default)]
    pub effect_replacements: std::collections::BTreeMap<String, String>,
    /// Where `effect_replacements` are installed: the SD bundle (default) or
    /// the firmware.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect_placement: Option<EffectPlacement>,
    /// SD bundle content: valid (default), absent, or deliberately corrupted.
    pub sd_bundle_mode: Option<String>,
    /// Patches for the update package, per model, applied to the configured package.
    #[serde(default)]
    pub update_patches: std::collections::BTreeMap<Model, Vec<String>>,
    /// Build a case-local synthetic L6max update card before execution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_fixture: Option<UpdateFixture>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_goal: Option<UpdateGoal>,
    #[serde(default)]
    pub gdb: bool,
    pub audio_device: Option<String>,
    /// Audio fed to input channels for the whole run.
    #[serde(default)]
    pub audio_input: Vec<AudioInput>,
    #[serde(default = "default_backends")]
    pub backends: Vec<Backend>,
    #[serde(default)]
    pub trace_sd: bool,
    pub step: Vec<Step>,
    /// The case state was built from a state spec: setup input is dropped
    /// and boot readiness does not wait out first-boot setup screens.
    #[serde(skip)]
    pub spec_state: bool,
    /// The scenario file and every fragment it includes, in load order.
    #[serde(skip)]
    pub sources: Vec<PathBuf>,
}
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AudioInput {
    /// One-based input channel. See the audio model for each model's channels.
    pub channel: u8,
    #[serde(flatten)]
    pub content: sd_image::spec::Content,
}
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema, Serialize)]
pub struct Step {
    #[serde(default)]
    pub models: Vec<Model>,
    /// UI input that only brings the device to the scenario's starting
    /// state. Skipped when the case state was built from a state spec.
    #[serde(default)]
    pub setup_input: bool,
    #[serde(default = "guest_timeout")]
    pub guest_timeout_ms: u32,
    #[serde(default = "wall_timeout")]
    pub wall_timeout_s: u64,
    #[serde(flatten)]
    pub action: Action,
}
impl Step {
    /// Whether the step runs on `model`; a step without its own models runs
    /// on every model the scenario supports.
    pub fn applies_to(&self, model: Model) -> bool {
        self.models.is_empty() || self.models.contains(&model)
    }
}
fn default_backends() -> Vec<Backend> {
    vec![Backend::Headless, Backend::Gui]
}
fn default_true() -> bool {
    true
}
fn ring_settle() -> u32 {
    1000
}
fn default_playback_window_ms() -> u32 {
    6000
}

fn default_tone_tolerance_db() -> f64 {
    1.0
}
fn default_max_residual_db() -> f64 {
    -60.
}
fn is_zero(value: &u32) -> bool {
    *value == 0
}
fn guest_timeout() -> u32 {
    10_000
}
fn wall_timeout() -> u64 {
    180
}
#[derive(Clone, Copy, Debug, Default, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Gesture {
    #[default]
    Scroll,
    DragVertical,
    DragHorizontal,
}
#[derive(
    Clone, Copy, Debug, Default, Deserialize, schemars::JsonSchema, Serialize, PartialEq, Eq,
)]
#[serde(rename_all = "kebab-case")]
pub enum PadAssignmentSource {
    #[default]
    Editor,
    SavedState,
}
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct UsbSysexRequest {
    pub bytes: Vec<u8>,
    pub expect_prefix: Option<Vec<u8>>,
    #[serde(default)]
    pub reject_prefixes: Vec<Vec<u8>>,
    #[serde(default)]
    pub expect_reply: bool,
    pub min_reply_bytes: Option<usize>,
    pub reply_timeout_ms: Option<u32>,
}
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(tag = "action", rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    LifecycleStart {
        profile: LifecycleBoot,
    },
    LifecycleStop,
    WaitPanelUptime {
        guest_ms: u32,
    },
    ExpectUpdateState {
        mode: u32,
        flags_mask: u8,
        flags_value: u8,
    },
    ExpectUpdateMarkerAbsent,
    ExpectLiveUpdateMarkerAbsent,
    CaptureUpdateMarkerPending,
    MarkL6UpdatePending,
    ExpectL6UpdateResetVector,
    ExpectL6UpdateComparison {
        field: L6UpdateField,
    },
    ExpectInstallerOutcome {
        expected: InstallerExpected,
    },
    WaitUpdatePanelReady {
        require_programming: bool,
    },
    WaitUsbController,
    BeginWallDeadline {
        duration_s: u64,
    },
    EndWallDeadline,
    ExpectUpdateMode {
        mode: u32,
    },
    ExpectMainMemory {
        address: u32,
        bytes: Vec<u8>,
    },
    ExpectUpdateComparison {
        field: UpdateComparisonField,
    },
    CaptureInstalledPanel,
    ExpectPanelUnchanged,
    ExpectUpdateGui {
        window: u32,
        progress_mask: u32,
        progress_value: u32,
    },
    Include {
        path: PathBuf,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        include_guest_timeout_ms: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        include_wall_timeout_s: Option<u64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        effect_slot: Option<EffectSlotBinding>,
    },
    Checkpoint {
        name: String,
    },
    ExpectDisplay {
        checkpoint: String,
        changed: bool,
    },
    ExpectDisplayImage {
        image: PathBuf,
        /// Require the matching image to remain visible for this guest time.
        #[serde(default, skip_serializing_if = "is_zero")]
        settle_ms: u32,
    },
    ExpectTrace {
        contains: Vec<String>,
        #[serde(default)]
        absent: Vec<String>,
    },
    ExpectTraceCount {
        pattern: String,
        count: u64,
        #[serde(default)]
        at_least: bool,
        checkpoint: Option<String>,
    },
    ExpectButtonReport {
        control: String,
    },
    ExpectStartupReport {
        control: String,
    },
    SdCard {
        inserted: bool,
    },
    UsbControllerReady,
    UsbEnumerate,
    /// Assert the response to an endpoint-zero transfer on the enumerated device.
    UsbControl {
        label: String,
        setup: [u8; 8],
        #[serde(default)]
        output: Vec<u8>,
        #[serde(default)]
        expect: Vec<u8>,
    },
    /// Stream an unequal stereo WAV through the guest's open USB audio alternates.
    UsbAudioRoundtrip {
        sample_rate: u32,
        /// Use IEEE float instead of 24-bit PCM in 32-bit slots.
        #[serde(default)]
        float: bool,
        /// Use the multitrack alternate and compare the stereo master pair.
        #[serde(default)]
        multitrack: bool,
        /// Expect silence when the USB return is muted or excluded.
        #[serde(default)]
        expect_silence: bool,
    },
    UsbStorageBegin,
    UsbStorageInquiry,
    UsbStorageReady,
    UsbStorageCapacity,
    UsbStorageReadBoot,
    UsbStorageAssertBoot,
    UsbStorageLastRead,
    UsbStorageLastWrite,
    UsbStorageLastReadback,
    UsbStorageLastAssert,
    UsbStorageFatOpen,
    UsbStorageCreate {
        length: u32,
        multiplier: u32,
        increment: u32,
    },
    UsbStorageFlushCreated,
    UsbStorageReadFile,
    UsbStorageRemoveFile,
    UsbStorageAssertFile,
    UsbStorageFlushRemoved,
    UsbStorageEnd,
    UsbMidiOpen,
    UsbMidiBegin,
    UsbMidiExpectEncoder,
    UsbMidiPrepareLevel {
        value: u8,
    },
    UsbMidiSetAlternate,
    UsbMidiSetTarget,
    UsbMidiEnd,
    MidiProbeBegin,
    MidiProbeSendCc {
        port: MidiProbePort,
        channel: u8,
        controller: u8,
        value: u8,
        capture_ring_channel: usize,
    },
    MidiProbeExpectRing {
        channel: usize,
        changed: bool,
        guest_ms: Option<u32>,
        wall_ms: u32,
    },
    MidiProbeWaitRingStable {
        channel: usize,
        guest_ms: u32,
        wall_ms: u32,
    },
    MidiProbeDrainAndTap {
        port: MidiProbePort,
        target: u32,
        hold_ms: u32,
    },
    MidiProbeExpectNoEvents {
        port: MidiProbePort,
        wall_ms: u32,
    },
    MidiProbeEnd,
    HostMidiConnect,
    DirectMidiConnect {
        cable: u8,
    },
    MidiEncoderAlternate,
    HostMidiBegin,
    HostMidiSyncBegin,
    HostMidiExpectSync,
    HostMidiDrain {
        quiet_wall_ms: u32,
    },
    HostMidiExpectCount {
        count: usize,
    },
    HostMidiEnd,
    EnqueueEncoder {
        channel: usize,
        steps: i32,
        #[serde(default)]
        midi_transaction: bool,
    },
    HostMidiExpectCc {
        channel: u8,
        controller: u8,
    },
    HostMidiSettle {
        guest_ms: u32,
    },
    HostMidiSendCc {
        channel: u8,
        controller: u8,
        value: u8,
    },
    ExpectRingUnchanged {
        channel: usize,
        checkpoint: String,
        observe_wall_ms: u32,
    },
    ExpectRingChanged {
        channel: usize,
        checkpoint: String,
        #[serde(default)]
        observe_wall_ms: Option<u32>,
        #[serde(default)]
        midi_transaction: bool,
    },

    L6MidiProbeBegin,
    L6MidiProbeInject,
    L6MidiProbeExpectHook,
    L6MidiProbeExpectReplies,
    L6MidiProbeFinish,
    DinUsbBegin,
    DinUsbAttach,
    DinUsbSend {
        bytes: Vec<u8>,
    },
    DinUsbExpect {
        bytes: Vec<u8>,
        cable: u8,
    },
    DinUsbEnd,
    L6IndicatorBegin,
    L6RingSample {
        cc: u8,
        value: u8,
        guest_ms: u32,
        ring: Option<usize>,
    },
    L6RingCoverage {
        mask: u32,
    },
    L6MuteSample {
        cc: u8,
        value: u8,
        guest_ms: u32,
        expected: [u32; 8],
        #[serde(default)]
        reuse_previous: bool,
    },
    L6IndicatorEnd,
    UsbSysexBegin,
    UsbSysexExchange {
        #[serde(flatten)]
        request: UsbSysexRequest,
        #[serde(default)]
        complete_on_match: bool,
    },
    UsbSysexEnd,
    EditorAssignBegin,
    EditorAssignIdentity,
    EditorAssignGlobal,
    EditorAssignVersion,
    EditorAssignSdInfo,
    EditorAssignRefresh,
    EditorAssignCount {
        pad: u8,
    },
    EditorAssignFilename {
        pad: u8,
    },
    EditorAssignSend {
        pad: u8,
    },
    EditorAssignDialog {
        pad: u8,
    },
    EditorAssignState {
        pad: u8,
    },
    EditorAssignAssert {
        pad: u8,
    },
    EditorAssignEnd,
    EditorPlaybackBegin {
        pad: u8,
    },
    EditorPlaybackPlay,
    EditorPlaybackWait,
    EditorPlaybackObserve,
    EditorPlaybackSample,
    EditorPlaybackAssert,
    EditorPlaybackEnd,
    UiPadBegin {
        pad: u8,
    },
    UiPadIdentity,
    UiPadGlobal,
    UiPadKeepAlive,
    UiPadQuery,
    UiPadAssert,
    UiPadEnd,
    SoundPadBegin {
        pad: u8,
        target: u32,
        #[serde(default)]
        assignment: PadAssignmentSource,
        #[serde(default = "default_true")]
        require_pad_led_change: bool,
        #[serde(default = "default_playback_window_ms")]
        playback_window_ms: u32,
        #[serde(default)]
        require_stereo_meter: bool,
        #[serde(default)]
        expect_source: Option<String>,
        #[serde(default = "default_max_residual_db")]
        max_residual_db: f64,
    },
    /// Wait for L6 pad 1's active SD file assignment.
    WaitL6SoundPadFile {
        path: String,
    },
    SoundPadPress,
    SoundPadHold,
    SoundPadRelease,
    SoundPadObserve,
    SoundPadSample,
    SoundPadAssertWaveform,
    SoundPadAssertAudio,
    SoundPadAssertLed,
    SoundPadAssertMeter,
    SoundPadFinish,
    L6RecorderBegin {
        target: u32,
    },
    L6RecorderPress,
    L6RecorderDispatcher,
    L6RecorderAssertEvent,
    L6RecorderHandler,
    L6RecorderAssertSelection,
    L6RecorderCallback,
    L6RecorderAssertCallback,
    L6RecorderObserve,
    L6RecorderRelease,
    L6RecorderSample,
    L6RecorderEvidence,
    L6RecorderAssertTrace,
    L6RecorderAssertDma,
    L6RecorderEnd,
    L6maxRecorderBegin {
        target: u32,
    },
    L6maxRecorderPress,
    L6maxRecorderSubmit,
    L6maxRecorderQueue,
    L6maxRecorderDispatch,
    L6maxRecorderScheduler,
    L6maxRecorderCallback,
    L6maxRecorderAction,
    L6maxRecorderStream,
    L6maxRecorderObserve,
    L6maxRecorderSample,
    L6maxRecorderEvidence,
    L6maxRecorderAssertAudio,
    L6maxRecorderEnd,
    ExpectMemory {
        /// A name declared in `patches/api/firmware` for the model the step runs on.
        #[schemars(schema_with = "crate::firmware::symbol_schema")]
        symbol: String,
        bytes: Vec<u8>,
    },
    /// Wait for a declared firmware symbol to match the expected bytes.
    WaitMemory {
        #[schemars(schema_with = "crate::firmware::symbol_schema")]
        symbol: String,
        bytes: Vec<u8>,
    },
    ExpectSdLoader,
    CaptureSdModule {
        loaded: bool,
    },
    ExpectSdAllocation {
        loaded: bool,
    },
    ExpectSdChains {
        loaded: bool,
        #[serde(default)]
        chain_count: Option<u8>,
    },
    ExpectSdContinuations {
        loaded: bool,
    },
    ExpectSdModuleImages {
        loaded: bool,
    },
    ExpectSdLatestModule {
        loaded: bool,
    },
    EffectPacedTurn {
        channel: usize,
        steps: i32,
    },
    CaptureEffectRing {
        encoder: u8,
    },
    ExpectEffectRingChanged {
        encoder: u8,
    },
    CaptureEffectState {
        #[serde(default)]
        edits: bool,
        #[serde(default)]
        dialog: bool,
    },
    ExpectEffectName {
        name: String,
    },
    ExpectEffectOutput,
    ExpectEffectEdits {
        minimum: u32,
    },
    ExpectEffectDialog {
        active: bool,
    },
    ExpectEffectType {
        value: u8,
    },
    ExpectEffectProcessor {
        value: u8,
    },
    ExpectEffectPanelMode {
        value: u8,
    },
    ExpectEffectEditMode {
        enabled: bool,
    },
    EffectStateEnd,
    /// Wait for effect editor and panel-mode state in the loaded module.
    WaitEffectMode {
        #[serde(default)]
        panel_mode: Option<u8>,
        #[serde(default)]
        edit_mode: Option<bool>,
    },
    WaitEffectSlot {
        expected_effect_type: u8,
        expected_processor_type: u8,
        #[serde(default)]
        expected_effect: Option<String>,
        #[serde(default)]
        require_output: bool,
    },
    ExpectHeap {
        minimum_free: u32,
    },
    HoldChord {
        controls: Vec<String>,
        /// Guest milliseconds between successive key presses.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stagger_ms: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        duration_ms: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        until: Option<ChordCondition>,
    },
    AudioCallbacksBegin,
    AudioCallbacksNext,
    AudioCallbacksCapture,
    AudioCallbacksAssert,
    AudioCallbacksEnd,
    KnobDialogReady,
    KnobDialogGuard,
    KnobDialogBaseline,
    KnobDialogPreflightBegin,
    KnobProbePrepare {
        probe: PreflightProbe,
    },
    KnobProbeInject,
    KnobProbeTrigger {
        delta: i32,
    },
    KnobProbeSample,
    KnobProbeRestore,
    KnobProbeAssert,
    KnobRaceBegin,
    KnobRaceWaitRegistration,
    KnobRaceArmCallback,
    KnobRaceWaitCallback,
    KnobRaceCapture {
        guest_ms: u32,
        artifact: String,
    },
    KnobRaceSample,
    KnobRaceRestore,
    KnobRaceAssert,
    KnobActivationTrigger,
    KnobActivationWait,
    KnobActivationSample,
    KnobActivationRestore,
    KnobActivationAssert,
    KnobActiveBegin,
    KnobActiveSampleCallbacks,
    KnobActiveCheckCallbacks,
    KnobActiveCheckFrame,
    KnobActiveFinish,
    KnobLevelBegin,
    KnobLevelStart {
        demo: crate::scenario::adaptive::DemoCapture,
        artifact: String,
    },
    KnobLevelSweep {
        sweep: crate::scenario::adaptive::LevelSweep,
    },
    KnobLevelExpectZero,
    KnobLevelFinish,
    KnobTaskBegin,
    KnobTaskArmHook,
    KnobTaskWaitHook,
    KnobTaskArmCallback,
    KnobTaskWaitCallback,
    KnobTaskAssertDistinct,
    KnobTaskRelease,
    KnobTaskFinish,
    KnobOverlayBegin,
    KnobOverlayCheckWindow,
    KnobOverlaySnapshotDescriptors,
    KnobOverlayCheckDescriptor {
        field: OverlayDescriptorField,
    },
    KnobOverlayFinishDescriptors,
    KnobOverlayCheckResource,
    KnobOverlayCheckCorners,
    KnobOverlayCheckSignature,
    KnobOverlayCheckBitmap,
    KnobOverlayCheckHeap,
    KnobOverlayFinish,
    KnobBitmapReactivate {
        delta: i32,
    },
    KnobBitmapWaitActive,
    KnobBitmapBegin,
    KnobBitmapCheckBackground {
        background: u32,
        expected: u16,
    },
    KnobBitmapStoreBefore,
    KnobBitmapArm,
    KnobBitmapWait,
    KnobBitmapInvoke {
        background: u32,
    },
    KnobBitmapCheckFrame,
    KnobBitmapCheckSignature,
    KnobBitmapCheckDescriptor,
    KnobBitmapFinish,
    KnobOverlayReactivate {
        delta: i32,
    },
    KnobOverlayWaitActive,
    KnobOverlayRefreshBegin,
    KnobOverlayRefreshValue,
    KnobOverlayRefreshPixels,
    KnobOverlayRefreshFinish,
    KnobLockAcquire,
    KnobLockTrigger {
        delta: i32,
    },
    KnobLockWait,
    KnobLockSample,
    KnobLockRestore,
    KnobLockAssert,
    KnobLockFinish,
    KnobDialogModeBegin {
        scene: String,
    },
    EnqueueTap {
        target: u32,
        hold_ms: u32,
    },
    WaitInputApplied,
    WaitKnobParameterMode {
        mode: u8,
    },
    WaitKnobDisplayImage {
        image: PathBuf,
        main_timeout_ms: u32,
    },
    CaptureDisplay {
        guest_ms: u32,
        artifact: String,
    },
    ExpectCapturedDisplayImage {
        image: PathBuf,
    },
    KnobDialogExpectHeap,
    KnobDialogModeEnd,
    KnobDialogAdaptive {
        plan: adaptive::Plan,
    },
    KnobDialogInjectInvalidTag {
        tag: u8,
    },
    KnobDialogWaitInvalidTag,
    KnobDialogConfirmInvalidTag,
    KnobDialogSettleLevel {
        artifact: String,
    },
    KnobDialogInjectInvalidSignature,
    KnobDialogObserveInvalidSignature {
        guest_ms: u32,
    },
    KnobDialogSampleInvalidSignature,
    KnobDialogRestoreInvalidSignature,
    KnobDialogPrepareNotification,
    KnobDialogArmNotificationCallback,
    KnobDialogWaitNotificationCallback,
    KnobDialogInvokeNotification {
        message: u32,
    },
    KnobDialogWaitNotificationFrame {
        clear: bool,
        artifact: String,
        guest_ms: u32,
        limit_ms: u32,
    },
    KnobDialogExpectNotificationInvariants {
        clear: bool,
    },
    KnobDialogWaitExpiry {
        interval_ms: u32,
        limit_ms: u32,
    },
    KnobDialogExpectExpiryFrame {
        after: bool,
    },
    KnobDialogSnapshotRestoration,
    KnobDialogCheckRestoration {
        field: crate::scenario::RestorationField,
    },
    KnobDialogFinishRestoration,
    KnobDialogExpectRestoredHeap,
    EnqueueEncoderNoAck {
        channel: u32,
        steps: i32,
    },
    EnqueueTapNoAck {
        target: u32,
        hold_ms: u32,
    },
    ReleaseCapturedDisplay,
    KnobDialogSnapshotNavigation,
    KnobDialogCheckNavigation {
        field: crate::scenario::NavigationField,
    },
    KnobDialog,
    /// Turn the channel 1 level knob once on the recorder screen and check
    /// that Knob Dialog shows the new value.
    KnobPopupOpen {
        first_steps: i32,
        fallback_steps: i32,
        attempt_guest_ms: u32,
    },
    KnobPopupExpectOpen,
    KnobPopupExpectDisplay,
    KnobPopupExpectValue,
    /// Compare a menu's child titles with `items`. `menu` names a stock menu
    /// (`main`, `project`, `sound-pad`, `mixer` or `system`); `path` then
    /// descends through child titles.
    CaptureMenu {
        menu: String,
        #[serde(default)]
        path: Vec<String>,
    },
    ExpectMenuItems {
        items: Vec<String>,
        #[serde(default)]
        ordered_prefix: Option<usize>,
    },
    SelectMenuItem {
        menu: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        path: Vec<String>,
        title: String,
    },
    PatchParityPrepare,
    PatchParityFirmware {
        patches: Vec<String>,
    },
    PatchParityLoader {
        patches: Vec<String>,
    },
    PatchParityUnsupported {
        patch: String,
    },
    PatchParityFinish,
    WarmReset,
    Restart,
    ExpectRecorder,
    PowerBegin {
        hold_ms: u32,
        powered: bool,
    },
    PowerWaitAck,
    PowerObserveOn {
        guest_ms: u32,
    },
    PowerWaitOff {
        min_cutoff_ms: Option<u32>,
        max_cutoff_ms: Option<u32>,
    },
    PowerObserveStopped {
        settle_wall_ms: u64,
        observe_wall_ms: u64,
    },
    PowerEnd,
    ExpectPowered {
        powered: bool,
    },
    SettingsCapture {
        restored: bool,
    },
    SettingsVersions,
    SettingsRtc,
    SettingsBank,
    SettingsTrace,
    SettingsPanel,
    SettingsReload,
    SettingsRtcTiming,
    SettingsEnd,

    Wait {
        until: String,
    },
    Delay {
        guest_ms: u32,
    },
    /// Observe an activity for a test-defined duration of guest time.
    ObserveDuration {
        activity: ObservationActivity,
        guest_ms: u32,
    },
    /// Wait for the display to differ from the preceding press's baseline.
    ExpectDisplayAfterPress,
    Press {
        control: String,
    },
    Hold {
        control: String,
        duration_ms: u32,
    },
    MomentaryDown {
        control: String,
        duration_ms: u32,
    },
    MomentaryUp {
        control: String,
    },
    ExpectScene {
        scene: usize,
        lit: bool,
        checkpoint: Option<String>,
        #[serde(default)]
        changed: bool,
    },
    ExpectButtonLed {
        control: String,
        lit: Option<bool>,
        checkpoint: Option<String>,
        #[serde(default)]
        changed: bool,
        #[serde(default)]
        same: bool,
    },
    ExpectEffect {
        effect: String,
    },
    /// Check a channel's SIGNAL lamps; a lamp is lit when its sampled duty
    /// is above zero. Green steps up with the channel's input level; red
    /// lights instead at full scale.
    ExpectSignalLamp {
        /// One-based channel: 1–6 on L6, 1–8 on L6max.
        channel: usize,
        green: Option<bool>,
        red: Option<bool>,
    },
    Switch {
        control: String,
        enabled: bool,
    },
    Encoder {
        channel: usize,
        steps: i32,
        #[serde(default)]
        gesture: Gesture,
    },
    Analog {
        channel: usize,
        steps: i32,
        #[serde(default)]
        gesture: Gesture,
    },
    ExpectAnalog {
        channel: usize,
        value: u16,
    },
    PanelEventBegin {
        target: u32,
        column: u8,
        row: u8,
        event: u8,
    },
    PanelEventPress,
    PanelEventCapture,
    PanelEventReport,
    PanelEventMapping,
    PanelEventRelease,
    PanelEventSettle,
    PanelEventEnd,
    L6GpioBegin {
        target: u32,
        event: u8,
    },
    L6GpioPress,
    L6GpioSubmit,
    L6GpioAssert,
    L6GpioDispatch,
    L6GpioRelease,
    L6GpioSettle,
    L6GpioEnd,

    L6maxTapBegin,
    L6maxTapPress,
    L6maxTapWait,
    L6maxTapAssert,
    L6maxTapRelease,
    L6maxTapEnd,
    /// Wait until an entry appears on the card, written by the firmware.
    /// Optionally check its size, or that its bytes equal a file in the
    /// device state directory (for example `main-nor.bin`).
    ExpectCardEntry {
        path: String,
        #[serde(default)]
        size: Option<u64>,
        #[serde(default)]
        matches_state: Option<String>,
    },
    /// Verify a newly sampled pad WAV and compare it with recent SAI playback.
    ExpectPadRecording {
        pad: u8,
        sample_rate: u32,
        hz: f64,
        duration_ms: [u32; 2],
        playback_window_ms: u32,
    },
    /// Wait for the newest recording's WAV files to be finalized.
    WaitRecordedFiles {
        files: Vec<String>,
    },
    /// Send raw MIDI bytes to the MIDI IN jack or USB MIDI cable 0. The port
    /// opens on first use and stays open for the rest of the case.
    MidiSend {
        port: MidiSendPort,
        bytes: Vec<u8>,
    },
    /// Wait for a finished Standard MIDI File in the newest recorder project
    /// and check its channel messages, or that it is absent.
    ExpectRecordedMidi {
        file: String,
        #[serde(default = "default_true")]
        present: bool,
        #[serde(default)]
        track_name: Option<String>,
        /// Exactly these channel messages, in order.
        #[serde(default)]
        events: Vec<RecordedMidiEvent>,
        /// A WAV in the same project whose length the End of Track must match.
        #[serde(default)]
        duration_of: Option<String>,
    },
    /// Control input playback: `play`, `pause`, `stop` or `seek` to `position_ms`.
    AudioInputTransport {
        command: String,
        #[serde(default)]
        position_ms: i32,
    },
    /// Map a channel's prepared audio again, or drop it.
    AudioInputLoad {
        channel: u32,
        loaded: bool,
    },
    /// Check the reported input playback state.
    ExpectAudioInput {
        playing: bool,
        min_ms: u32,
        max_ms: u32,
    },
    /// Wait for the reported input transport state and position.
    WaitAudioInput {
        playing: bool,
        min_ms: u32,
        max_ms: u32,
    },
    /// Measure a tone in the last second of captured output. A side without
    /// a level must be below -70 dB.
    ExpectOutputTone {
        /// Expected frames per second. The default is 48,000.
        sample_rate: Option<u32>,
        hz: f64,
        left_db: Option<f64>,
        right_db: Option<f64>,
        #[serde(default = "default_tone_tolerance_db")]
        tolerance_db: f64,
    },
    /// Measure a tone in a file of the newest recorder project, skipping its
    /// first second. A side without a level must be below -70 dB.
    ExpectRecordedTone {
        file: String,
        /// Another file in the same project with the expected frame count.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        match_frames: Option<String>,
        /// Expected frames per second. The default is 48,000.
        sample_rate: Option<u32>,
        hz: f64,
        left_db: Option<f64>,
        right_db: Option<f64>,
        #[serde(default = "default_tone_tolerance_db")]
        tolerance_db: f64,
    },
    L6UsbStartupBegin,
    L6UsbStartupCapture,
    L6UsbStartupAssertHits,
    L6UsbStartupAssertWrites,
    L6UsbStartupAssertReplay,
    L6UsbStartupEnd,

    L6DispatchBegin {
        group: u8,
        cc: u8,
        value: u8,
    },
    L6DispatchTask,
    L6DispatchSemaphore,
    L6DispatchIdle,
    L6DispatchInject,
    L6DispatchWake,
    L6DispatchState,
    L6DispatchReader,
    L6DispatchEvent,
    L6DispatchEq,
    L6DispatchObserve,
    L6DispatchSetter {
        index: u8,
        value: u8,
    },
    L6DispatchFinish,

    L6SweepBegin,
    L6SweepRejectMain {
        target: u32,
    },
    L6SweepPanelBaseline {
        target: u32,
    },
    L6SweepPanelTap,
    L6SweepPanelWait,
    L6SweepPanelTrace,
    L6SweepPanelAssert,
    L6SweepEncoderBaseline,
    L6SweepEncoderSend {
        index: u32,
    },
    L6SweepEncoderWait,
    L6SweepEncoderTrace,
    L6SweepEncoderAssert,
    L6SweepRejectPanel,
    L6SweepRejectEncoder,
    L6SweepEnd,
    L6DinSweepBegin,
    L6DinSweepReady,
    L6DinSweepMonitor,
    L6DinSweepBaseline,
    L6DinSweepSample {
        cc: u8,
    },
    L6DinSweepTrace,
    L6DinSweepDrain,
    L6DinSweepStop,
    L6DinSweepCapture,
    L6DinSweepAssert {
        check: DinSweepCheck,
    },
    L6DinSweepEnd,
    L6maxTimingBegin,
    L6maxTimingSettle {
        wall_ms: u32,
    },
    L6maxTimingBaseline,
    L6maxTimingEnqueue {
        target: u32,
        hold_ms: u32,
        pairs: u32,
    },
    L6maxTimingWaitFirst,
    L6maxTimingObservePaused {
        wall_ms: u32,
    },
    L6maxTimingCapturePaused,
    L6maxTimingAssertPausedClock,
    L6maxTimingAssertPausedInput,
    L6maxTimingResume,
    L6maxTimingWaitQueued,
    L6maxTimingWaitReports,
    L6maxTimingAssertReports,
    L6maxTimingObserveDisplay {
        guest_ms: u32,
    },
    L6maxTimingAssertDisplay,
    L6maxTimingEncoder {
        index: u32,
        steps: i32,
    },
    L6maxTimingWaitEncoder,
    L6maxTimingWaitEncoderReport,
    L6maxTimingAssertEncoder,
    L6maxTimingEnd,
    L6maxPanelKeyBegin,
    L6maxPanelKeyCheck {
        code: u32,
        bit: u32,
        word_index: u32,
        active: bool,
        wait: bool,
    },
    L6maxPanelKeyInput {
        target: u32,
        pressed: bool,
    },
    L6maxPanelKeyEnd,
    SignalPwmBegin,
    SignalPwmWarmup {
        start: u8,
        end: u8,
        value: f32,
    },
    SignalPwmDrain {
        band: u8,
    },
    SignalPwmStage {
        band: u8,
        start: u8,
        end: u8,
        value: f32,
    },
    SignalPwmAssert {
        band: u8,
        channel: u8,
    },
    SignalPwmEnd,
    L6MeterBegin,
    L6MeterStage {
        value: u32,
    },
    L6MeterAssert,
    L6MeterEnd,
    ExpectEncoderReports,
    ExpectRing {
        channel: usize,
        mask: Option<u32>,
        same_as_checkpoint: Option<String>,
        #[serde(default)]
        changed: bool,
        #[serde(default)]
        only: bool,
        checkpoint: Option<String>,
        #[serde(default = "ring_settle")]
        settle_ms: u32,
    },
    /// The brightest segment of a ring must read this raw PWM level.
    ExpectRingLevel {
        channel: usize,
        #[serde(default)]
        segment: Option<u8>,
        min: u8,
        max: u8,
    },
    ExpectMute {
        channel: usize,
    },
    SelectMode {
        mode: String,
    },
    ExpectMode {
        mode: String,
    },
}

impl Scenario {
    /// The effect replacements the SD bundle carries.
    pub fn sd_effect_replacements(&self) -> Vec<(String, String)> {
        self.effect_replacements_at(EffectPlacement::Sd)
    }
    /// The effect replacements the firmware build carries.
    pub fn firmware_effect_replacements(&self) -> Vec<(String, String)> {
        self.effect_replacements_at(EffectPlacement::Firmware)
    }
    fn effect_replacements_at(&self, placement: EffectPlacement) -> Vec<(String, String)> {
        if self.effect_placement.unwrap_or_default() != placement {
            return Vec::new();
        }
        self.effect_replacements
            .iter()
            .map(|(slot, effect)| (slot.clone(), effect.clone()))
            .collect()
    }
    pub(crate) fn expects_sd_knob(&self) -> bool {
        self.sd_patches
            .as_ref()
            .is_some_and(|patches| patches.iter().any(|p| p == "knob-dialog"))
            || self.installed_sd_patches.iter().any(|p| p == "knob-dialog")
    }
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut value: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        value.apply_defaults();
        value.validate()?;
        Ok(value)
    }
    /// A scenario boots from the completed-setup state with an empty card
    /// unless it names others; `"none"` asks for no state (first boot) or no
    /// card.
    fn apply_defaults(&mut self) {
        for (field, default) in [
            (&mut self.state, DEFAULT_STATE),
            (&mut self.card, DEFAULT_CARD),
        ] {
            match field.as_deref() {
                None => *field = Some(default.into()),
                Some(NONE) => *field = None,
                Some(_) => {}
            }
        }
    }
    /// Load the scenario file at `path`. Its includes and images are paths
    /// from the repository root; see [`spec_path`].
    pub fn load(path: &Path) -> Result<Self, String> {
        let path = fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::compose(&text, Some(path))
    }
    /// Parse and compose a scenario that is not a file, such as a generated
    /// one. Includes resolve from the repository root as in any scenario.
    pub fn from_text(text: &str) -> Result<Self, String> {
        Self::compose(text, None)
    }
    fn compose(text: &str, path: Option<PathBuf>) -> Result<Self, String> {
        let mut value: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        value.apply_defaults();
        if let Some(stem) = path.as_ref().and_then(|path| path.file_stem()) {
            value.name = stem.to_string_lossy().into_owned();
        }
        value.sources.extend(path.clone());
        let scope = value.models.clone();
        value.step = expand_steps(
            value.step,
            &scope,
            &mut path.into_iter().collect(),
            &mut value.sources,
        )?;
        value.validate()?;
        Ok(value)
    }
    /// Load a scenario for a case process. When the driver built the case
    /// state from a state spec it sets [`STATE_SPEC_ENV`], and setup-input
    /// steps are dropped because the state already holds their result.
    pub fn load_for_case(path: &Path) -> Result<Self, String> {
        let scenario = Self::load(path)?;
        if std::env::var(STATE_SPEC_ENV).as_deref() == Ok("1") {
            scenario.without_setup_input()
        } else {
            Ok(scenario)
        }
    }
    pub fn without_setup_input(mut self) -> Result<Self, String> {
        self.step.retain(|step| !step.setup_input);
        self.spec_state = true;
        self.validate()?;
        Ok(self)
    }
    /// Whether a step stops MAIN in the ARM debugger. These probes check
    /// machine code and registers inside stock functions, which only a
    /// backend running the firmware's own code can show.
    pub fn needs_arm_debugger(&self) -> bool {
        self.step.iter().any(|step| {
            matches!(
                step.action,
                Action::KnobDialogPreflightBegin
                    | Action::AudioCallbacksBegin
                    | Action::L6maxRecorderBegin { .. }
                    | Action::L6maxTapBegin
                    | Action::SignalPwmBegin
                    | Action::L6RecorderBegin { .. }
                    | Action::L6DispatchBegin { .. }
                    | Action::L6DinSweepBegin
                    | Action::PanelEventBegin { .. }
                    | Action::L6MidiProbeBegin
                    | Action::L6GpioBegin { .. }
                    | Action::L6UsbStartupBegin
                    | Action::L6MeterBegin
            )
        })
    }

    /// Whether this scenario needs the native patch builder for its setup or
    /// for a native-versus-WASM patch comparison.
    pub fn needs_patch_builder(&self) -> bool {
        self.sd_patches.is_some()
            || !self.patches.is_empty()
            || !self.installed_patches.is_empty()
            || !self.installed_sd_patches.is_empty()
            || !self.update_patches.is_empty()
            || self
                .step
                .iter()
                .any(|step| matches!(step.action, Action::PatchParityPrepare))
    }
}
/// Resolve a path written in a scenario or fragment (an include or a
/// reference image). Every such path is relative to the repository root,
/// whichever file it appears in; absolute paths and `..` are rejected.
pub fn spec_path(path: &Path) -> Result<PathBuf, String> {
    if path.as_os_str().is_empty()
        || !path
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
    {
        return Err(format!(
            "{}: scenario paths are relative to the repository root, without `..`",
            path.display()
        ));
    }
    Ok(l6max_host::paths::repository_root().join(path))
}
/// The state a scenario boots from when it names none.
pub const DEFAULT_STATE: &str = "setup-complete";
/// The card a scenario gets when it names none.
pub const DEFAULT_CARD: &str = "empty";
/// The `state` or `card` value that asks for none.
const NONE: &str = "none";
/// Environment variable the driver sets to `1` for cases whose persistent
/// state was built from a state spec.
pub const STATE_SPEC_ENV: &str = "SMOKE_STATE_SPEC";
/// Expected observations for the reusable patch-matrix effect-slot fragment.
#[derive(Clone, Debug, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSlotBinding {
    pub effect_type: u8,
    pub processor_type: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effect: Option<String>,
}
/// A file of steps that scenarios include.
#[derive(Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fragment {
    pub step: Vec<Step>,
}
/// Validate a bounded mode transaction without embedding scene test data in Rust.
/// The final Pan selector is required by the diagnostic's subsequent Pan sweep.
pub(crate) fn valid_knob_mode_steps(steps: &[&Step]) -> bool {
    if steps.is_empty() || steps.len() % 11 != 0 || steps.len() / 11 > 23 {
        return false;
    }
    let valid = steps.chunks_exact(11).all(|group| {
        matches!(&group[0].action, Action::KnobDialogModeBegin { scene } if !scene.is_empty() && scene.len() <= 64 && scene.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        && matches!(group[1].action, Action::EnqueueTap { target, hold_ms } if l6ctl::button_source(target).is_some() && (1..=60_000).contains(&hold_ms))
        && matches!(group[2].action, Action::WaitInputApplied)
        && matches!(group[3].action, Action::WaitKnobParameterMode { mode } if mode <= 9)
        && matches!(group[4].action, Action::EnqueueEncoder { channel, steps, midi_transaction: false } if (1..=8).contains(&channel) && steps != 0 && steps.unsigned_abs() <= 1000)
        && matches!(group[5].action, Action::WaitInputApplied)
        && matches!(&group[6].action, Action::WaitKnobDisplayImage { image, main_timeout_ms } if spec_path(image).is_ok() && image.extension().is_some_and(|extension| extension == "png") && *main_timeout_ms > 0)
        && matches!(&group[7].action, Action::CaptureDisplay { guest_ms, artifact } if *guest_ms > 0 && *guest_ms <= group[7].guest_timeout_ms && !artifact.is_empty() && artifact.len() <= 64 && artifact.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        && matches!(&group[8].action, Action::ExpectCapturedDisplayImage { image } if spec_path(image).is_ok() && image.extension().is_some_and(|extension| extension == "png"))
        && matches!((&group[6].action, &group[8].action), (Action::WaitKnobDisplayImage { image: a, .. }, Action::ExpectCapturedDisplayImage { image: b }) if a == b)
        && matches!(group[9].action, Action::KnobDialogExpectHeap)
        && matches!(group[10].action, Action::KnobDialogModeEnd)
    });
    valid
        && matches!(
            steps[steps.len() - 8].action,
            Action::WaitKnobParameterMode { mode: 8 }
        )
}

pub(crate) fn valid_invalid_tag_steps(steps: &[&Step]) -> bool {
    matches!(steps, [begin, inject1, wait1, confirm1, inject2, wait2, confirm2]
        if matches!(&begin.action, Action::KnobDialogAdaptive { plan } if plan.validate().is_ok())
        && matches!(inject1.action, Action::KnobDialogInjectInvalidTag { tag } if tag & 0x0f >= 10 && tag >> 4 < 8)
        && matches!(wait1.action, Action::KnobDialogWaitInvalidTag)
        && matches!(confirm1.action, Action::KnobDialogConfirmInvalidTag)
        && matches!(inject2.action, Action::KnobDialogInjectInvalidTag { tag } if tag >> 4 >= 8 && tag & 0x0f <= 9)
        && matches!(wait2.action, Action::KnobDialogWaitInvalidTag)
        && matches!(confirm2.action, Action::KnobDialogConfirmInvalidTag))
}

pub(crate) fn valid_invalid_signature_steps(steps: &[&Step]) -> bool {
    let valid_artifact = |name: &str| {
        !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    matches!(steps, [before, inject, observe, sample, restore, after]
        if matches!(&before.action, Action::KnobDialogSettleLevel { artifact } if valid_artifact(artifact))
        && matches!(inject.action, Action::KnobDialogInjectInvalidSignature)
        && matches!(observe.action, Action::KnobDialogObserveInvalidSignature { guest_ms } if guest_ms > 0 && guest_ms <= observe.guest_timeout_ms)
        && matches!(sample.action, Action::KnobDialogSampleInvalidSignature)
        && matches!(restore.action, Action::KnobDialogRestoreInvalidSignature)
        && matches!(&after.action, Action::KnobDialogSettleLevel { artifact } if valid_artifact(artifact)))
}

pub(crate) fn valid_knob_notification_steps(steps: &[&Step]) -> bool {
    let valid_artifact = |name: &str| {
        !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    matches!(steps, [prepare, arm, wait, invoke, frame, check, clear, check_clear]
        if matches!(prepare.action, Action::KnobDialogPrepareNotification)
        && matches!(arm.action, Action::KnobDialogArmNotificationCallback)
        && matches!(wait.action, Action::KnobDialogWaitNotificationCallback)
        && matches!(invoke.action, Action::KnobDialogInvokeNotification { message: 4 })
        && matches!(&frame.action, Action::KnobDialogWaitNotificationFrame { clear: false, artifact, guest_ms, limit_ms } if valid_artifact(artifact) && *guest_ms > 0 && *limit_ms >= *guest_ms && *limit_ms <= frame.guest_timeout_ms)
        && matches!(check.action, Action::KnobDialogExpectNotificationInvariants { clear: false })
        && matches!(&clear.action, Action::KnobDialogWaitNotificationFrame { clear: true, artifact, guest_ms, limit_ms } if valid_artifact(artifact) && *guest_ms > 0 && *limit_ms >= *guest_ms && *limit_ms <= clear.guest_timeout_ms)
        && matches!(check_clear.action, Action::KnobDialogExpectNotificationInvariants { clear: true }))
}

pub(crate) fn valid_knob_expiry_steps(steps: &[&Step]) -> bool {
    matches!(steps, [wait, capture, scene, notification]
        if matches!(wait.action, Action::KnobDialogWaitExpiry { interval_ms, limit_ms } if interval_ms > 0 && limit_ms >= interval_ms && limit_ms <= wait.guest_timeout_ms)
        && matches!(&capture.action, Action::CaptureDisplay { guest_ms, artifact } if *guest_ms > 0 && *guest_ms <= capture.guest_timeout_ms && !artifact.is_empty() && artifact.len() <= 64 && artifact.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        && matches!(scene.action, Action::KnobDialogExpectExpiryFrame { after: true })
        && matches!(notification.action, Action::KnobDialogExpectExpiryFrame { after: false }))
}

pub(crate) fn valid_knob_restoration_steps(steps: &[&Step]) -> bool {
    use RestorationField as F;
    const FIELDS: [F; 15] = [
        F::Window,
        F::Signature,
        F::Bitmap,
        F::BitmapDescriptor,
        F::NotificationSemaphore,
        F::TextResources,
        F::SharedPointer,
        F::SharedContents,
        F::TextLengths,
        F::Widget7,
        F::Widget33,
        F::Background10,
        F::Background37,
        F::Background48,
        F::Callback,
    ];
    steps.len() == 18 && matches!(steps[0].action, Action::KnobDialogSnapshotRestoration)
        && steps[1..16].iter().zip(FIELDS).all(|(step, expected)| matches!(step.action, Action::KnobDialogCheckRestoration { field } if field == expected))
        && matches!(steps[16].action, Action::KnobDialogFinishRestoration)
        && matches!(steps[17].action, Action::KnobDialogExpectRestoredHeap)
}

pub(crate) fn valid_knob_navigation_steps(steps: &[&Step]) -> bool {
    use NavigationField as F;
    const FIELDS: [F; 12] = [
        F::Window,
        F::Signature,
        F::Bitmap,
        F::BitmapDescriptor,
        F::NotificationSemaphore,
        F::SharedContents,
        F::Widget7,
        F::Widget33,
        F::Background10,
        F::Background37,
        F::Background48,
        F::Callback,
    ];
    let artifact = |name: &str| {
        !name.is_empty()
            && name.len() <= 64
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    steps.len() == 19
        && matches!(steps[0].action, Action::EnqueueEncoderNoAck { channel: 1, steps: 3 })
        && matches!(&steps[1].action, Action::CaptureDisplay { guest_ms, artifact: name } if *guest_ms > 0 && *guest_ms <= steps[1].guest_timeout_ms && artifact(name))
        && matches!(steps[2].action, Action::ReleaseCapturedDisplay)
        && matches!(steps[3].action, Action::EnqueueTapNoAck { target: 0, hold_ms } if (1..=60_000).contains(&hold_ms))
        && matches!(&steps[4].action, Action::CaptureDisplay { guest_ms, artifact: name } if *guest_ms > 0 && *guest_ms <= steps[4].guest_timeout_ms && artifact(name))
        && matches!(steps[5].action, Action::ReleaseCapturedDisplay)
        && matches!(steps[6].action, Action::KnobDialogSnapshotNavigation)
        && steps[7..].iter().zip(FIELDS).all(|(step, expected)| matches!(step.action, Action::KnobDialogCheckNavigation { field } if field == expected))
}

/// Bind only the reviewed effect-slot fragment shape. Refuse a changed or
/// incomplete fragment rather than silently omitting an assertion.
fn bind_effect_slot(steps: &mut [Step], binding: &EffectSlotBinding) -> Result<(), String> {
    if binding.effect_type == 0 || binding.effect.as_ref().is_some_and(String::is_empty) {
        return Err("effect slot binding needs a nonzero type and nonempty effect ID".into());
    }
    let replacement = binding.effect.is_some();
    let expected_len = if replacement { 7 } else { 5 };
    let valid = steps.len() == expected_len
        && matches!(
            &steps[0].action,
            Action::WaitEffectSlot {
                expected_effect_type: 0,
                expected_processor_type: 0,
                expected_effect: None,
                require_output: false
            }
        )
        && matches!(
            &steps[1].action,
            Action::CaptureEffectState {
                edits: false,
                dialog: false
            }
        )
        && matches!(&steps[2].action, Action::ExpectEffectType { value: 0 })
        && matches!(&steps[3].action, Action::ExpectEffectProcessor { value: 0 })
        && matches!(
            steps.last().map(|s| &s.action),
            Some(Action::EffectStateEnd)
        )
        && (!replacement
            || (matches!(&steps[4].action, Action::ExpectEffectName { name } if name == "__effect_slot__")
                && matches!(&steps[5].action, Action::ExpectEffectOutput)));
    if !valid {
        return Err(
            "effect slot binding requires the complete stock or replacement fragment".into(),
        );
    }
    steps[0].action = Action::WaitEffectSlot {
        expected_effect_type: binding.effect_type,
        expected_processor_type: binding.processor_type,
        expected_effect: binding.effect.clone(),
        require_output: replacement,
    };
    steps[2].action = Action::ExpectEffectType {
        value: binding.effect_type,
    };
    steps[3].action = Action::ExpectEffectProcessor {
        value: binding.processor_type,
    };
    if let Some(name) = &binding.effect {
        steps[4].action = Action::ExpectEffectName { name: name.clone() };
    }
    Ok(())
}

/// Expand includes. A fragment is shared, so its steps scoped only to models
/// the scenario does not run (`scope`) are left out.
fn expand_steps(
    steps: Vec<Step>,
    scope: &[Model],
    stack: &mut Vec<PathBuf>,
    sources: &mut Vec<PathBuf>,
) -> Result<Vec<Step>, String> {
    let mut expanded = vec![];
    for step in steps {
        if let Action::Include {
            path,
            include_guest_timeout_ms,
            include_wall_timeout_s,
            effect_slot,
        } = &step.action
        {
            if stack.len() >= 8 {
                return Err("scenario include depth exceeds eight".into());
            }
            let resolved = spec_path(path)?;
            let path = fs::canonicalize(&resolved)
                .map_err(|e| format!("include {}: {e}", resolved.display()))?;
            if stack.contains(&path) {
                return Err(format!("include {} creates a cycle", path.display()));
            }
            let fragment: Fragment =
                toml::from_str(&fs::read_to_string(&path).map_err(|e| e.to_string())?)
                    .map_err(|e| e.to_string())?;
            stack.push(path.clone());
            if !sources.contains(&path) {
                sources.push(path.clone());
            }
            let mut nested = expand_steps(fragment.step, scope, stack, sources)?;
            stack.pop();
            if let Some(binding) = effect_slot {
                bind_effect_slot(&mut nested, binding)?;
            }
            for child in &mut nested {
                child.setup_input |= step.setup_input;
                if !step.models.is_empty() {
                    if child.models.is_empty() {
                        child.models = step.models.clone();
                    } else {
                        child.models.retain(|m| step.models.contains(m));
                        if child.models.is_empty() {
                            return Err("include and child model scopes do not intersect".into());
                        }
                    }
                }
            }
            nested.retain(|child| {
                child.models.is_empty() || child.models.iter().any(|m| scope.contains(m))
            });
            if let Some(timeout) = include_guest_timeout_ms {
                if *timeout == 0
                    || nested.first().is_some_and(|first| {
                        nested
                            .iter()
                            .any(|child| child.guest_timeout_ms != first.guest_timeout_ms)
                    })
                {
                    return Err("include guest timeout override requires a positive value and uniform child guest deadlines".into());
                }
                for child in &mut nested {
                    child.guest_timeout_ms = *timeout;
                }
            }
            if let Some(timeout) = include_wall_timeout_s {
                if *timeout == 0
                    || nested.first().is_some_and(|first| {
                        nested
                            .iter()
                            .any(|child| child.wall_timeout_s != first.wall_timeout_s)
                    })
                {
                    return Err("include wall timeout override requires a positive value and uniform child wall deadlines".into());
                }
                for child in &mut nested {
                    child.wall_timeout_s = *timeout;
                }
            }
            expanded.extend(nested);
        } else {
            expanded.push(step);
        }
    }
    Ok(expanded)
}
fn validate_models(models: &[Model]) -> Result<(), String> {
    if models.is_empty() {
        return Err("models must contain l6 and/or l6max".into());
    }
    Ok(())
}

pub fn is_switch(model: Model, target: u32) -> bool {
    model == Model::L6max && matches!(target, 8 | 13 | 18 | 23 | 47)
}

pub fn l6_button_led_index(model: Model, control: &str) -> Result<usize, String> {
    if model == Model::L6max {
        return match control {
            // L6max has no SEL lamp; EFX and TAP use outputs 23 and 33.
            "efx-select" => Ok(23),
            "tap-button" => Ok(33),
            _ => Err(format!("{control} has no mapped L6max lamp")),
        };
    }
    if model != Model::L6 {
        return Err("unsupported model for LED assertion".into());
    }
    let target = control_target(model, control)?;
    match target {
        10 => Ok(0),
        13 => Ok(1),
        16 => Ok(2),
        19 => Ok(3),
        22 => Ok(4),
        25 => Ok(5),
        2 => Ok(6),
        3 => Ok(7),
        6 => Ok(8),
        47 => Ok(9),
        12 => Ok(10),
        7 => Ok(11),
        _ => Err(format!("{control} has no L6 button LED")),
    }
}

pub(crate) fn valid_overlay_invariant_steps(steps: &[&Step]) -> bool {
    steps.len() == 15
        && matches!(steps[0].action, Action::KnobOverlayBegin)
        && matches!(steps[1].action, Action::KnobOverlayCheckWindow)
        && matches!(steps[2].action, Action::KnobOverlaySnapshotDescriptors)
        && matches!(
            steps[3].action,
            Action::KnobOverlayCheckDescriptor {
                field: OverlayDescriptorField::Widget7
            }
        )
        && matches!(
            steps[4].action,
            Action::KnobOverlayCheckDescriptor {
                field: OverlayDescriptorField::Widget33
            }
        )
        && matches!(
            steps[5].action,
            Action::KnobOverlayCheckDescriptor {
                field: OverlayDescriptorField::Background10
            }
        )
        && matches!(
            steps[6].action,
            Action::KnobOverlayCheckDescriptor {
                field: OverlayDescriptorField::Background37
            }
        )
        && matches!(
            steps[7].action,
            Action::KnobOverlayCheckDescriptor {
                field: OverlayDescriptorField::Background48
            }
        )
        && matches!(steps[8].action, Action::KnobOverlayFinishDescriptors)
        && matches!(steps[9].action, Action::KnobOverlayCheckResource)
        && matches!(steps[10].action, Action::KnobOverlayCheckCorners)
        && matches!(steps[11].action, Action::KnobOverlayCheckSignature)
        && matches!(steps[12].action, Action::KnobOverlayCheckBitmap)
        && matches!(steps[13].action, Action::KnobOverlayCheckHeap)
        && matches!(steps[14].action, Action::KnobOverlayFinish)
}

#[cfg(test)]
mod overlay_fragment_tests {
    use super::*;
    #[test]
    fn descriptor_order_and_completeness_are_enforced() {
        let mut fragment: crate::Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/overlay-invariants.toml"
        ))
        .unwrap();
        assert!(valid_overlay_invariant_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(3, 4);
        assert!(!valid_overlay_invariant_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(3, 4);
        fragment.step.pop();
        assert!(!valid_overlay_invariant_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

pub(crate) fn valid_refreshed_overlay_steps(steps: &[&Step]) -> bool {
    matches!(steps, [reactivate, wait, begin, value, capture, pixels, finish]
        if matches!(reactivate.action, Action::KnobOverlayReactivate { delta: -1 })
        && matches!(wait.action, Action::KnobOverlayWaitActive)
        && matches!(begin.action, Action::KnobOverlayRefreshBegin)
        && matches!(value.action, Action::KnobOverlayRefreshValue)
        && matches!(&capture.action, Action::CaptureDisplay { guest_ms: 500, artifact } if artifact == "window-scene-refreshed")
        && matches!(pixels.action, Action::KnobOverlayRefreshPixels)
        && matches!(finish.action, Action::KnobOverlayRefreshFinish))
}

#[cfg(test)]
mod refreshed_overlay_fragment_tests {
    use super::*;
    #[test]
    fn rejects_altered_duration_and_missing_pixel_check() {
        let mut fragment: crate::Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/refreshed-overlay.toml"
        ))
        .unwrap();
        assert!(valid_refreshed_overlay_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        if let Action::CaptureDisplay { guest_ms, .. } = &mut fragment.step[4].action {
            *guest_ms = 499;
        } else {
            panic!("expected capture");
        }
        assert!(!valid_refreshed_overlay_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.remove(5);
        assert!(!valid_refreshed_overlay_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

pub(crate) fn valid_locked_update_steps(steps: &[&Step]) -> bool {
    matches!(steps, [acquire, trigger, wait, sample, restore, check, capture, finish]
        if matches!(acquire.action, Action::KnobLockAcquire)
        && matches!(trigger.action, Action::KnobLockTrigger { delta: -1 })
        && matches!(wait.action, Action::KnobLockWait)
        && matches!(sample.action, Action::KnobLockSample)
        && matches!(restore.action, Action::KnobLockRestore)
        && matches!(check.action, Action::KnobLockAssert)
        && matches!(&capture.action, Action::CaptureDisplay { guest_ms: 500, artifact } if artifact == "window-scene-after-callback-contention")
        && matches!(finish.action, Action::KnobLockFinish))
}

#[cfg(test)]
mod locked_update_fragment_tests {
    use super::*;
    #[test]
    fn requires_restore_before_assert_and_original_capture() {
        let mut fragment: crate::Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/locked-update.toml"
        ))
        .unwrap();
        assert!(valid_locked_update_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(4, 5);
        assert!(!valid_locked_update_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(4, 5);
        if let Action::CaptureDisplay { guest_ms, .. } = &mut fragment.step[6].action {
            *guest_ms = 1;
        } else {
            panic!("expected capture");
        }
        assert!(!valid_locked_update_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

pub(crate) fn valid_active_display_steps(steps: &[&Step]) -> bool {
    matches!(steps, [begin, input, capture, sample, callbacks, frame, finish]
        if matches!(begin.action, Action::KnobActiveBegin)
        && matches!(input.action, Action::EnqueueEncoderNoAck { channel: 1, steps: 3 })
        && matches!(&capture.action, Action::CaptureDisplay { guest_ms: 500, artifact } if artifact == "knob-dialog-active")
        && matches!(sample.action, Action::KnobActiveSampleCallbacks)
        && matches!(callbacks.action, Action::KnobActiveCheckCallbacks)
        && matches!(frame.action, Action::KnobActiveCheckFrame)
        && matches!(finish.action, Action::KnobActiveFinish))
}

#[cfg(test)]
mod active_display_fragment_tests {
    use super::*;
    #[test]
    fn preserves_encoder_direction_capture_and_assertion_order() {
        let mut fragment: crate::Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/active-display.toml"
        ))
        .unwrap();
        assert!(valid_active_display_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        if let Action::EnqueueEncoderNoAck { steps, .. } = &mut fragment.step[1].action {
            *steps = -3;
        } else {
            panic!("expected encoder");
        }
        assert!(!valid_active_display_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(3, 4);
        assert!(!valid_active_display_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

pub(crate) fn valid_callback_race_steps(steps: &[&Step]) -> bool {
    let [
        begin,
        registration,
        arm,
        callback,
        capture,
        sample,
        restore,
        assertion,
    ] = steps
    else {
        return false;
    };
    matches!(begin.action, Action::KnobRaceBegin)
        && matches!(registration.action, Action::KnobRaceWaitRegistration)
        && matches!(arm.action, Action::KnobRaceArmCallback)
        && matches!(callback.action, Action::KnobRaceWaitCallback)
        && matches!(&capture.action, Action::KnobRaceCapture { guest_ms: 150, artifact } if artifact == "window-scene-callback-preflight-race")
        && matches!(sample.action, Action::KnobRaceSample)
        && matches!(restore.action, Action::KnobRaceRestore)
        && matches!(assertion.action, Action::KnobRaceAssert)
}

pub(crate) fn valid_preflight_probe_steps(steps: &[&Step]) -> bool {
    use PreflightProbe as P;
    const PROBES: [P; 5] = [
        P::Descriptor,
        P::TextAlias,
        P::LayerCollision,
        P::WidgetLayer,
        P::BackgroundLayer,
    ];
    steps.len() == 30
        && steps.chunks_exact(6).zip(PROBES).all(|(chunk, expected)| {
            matches!(chunk[0].action, Action::KnobProbePrepare { probe } if probe == expected)
                && matches!(chunk[1].action, Action::KnobProbeInject)
                && matches!(chunk[2].action, Action::KnobProbeTrigger { delta: -1 })
                && matches!(chunk[3].action, Action::KnobProbeSample)
                && matches!(chunk[4].action, Action::KnobProbeRestore)
                && matches!(chunk[5].action, Action::KnobProbeAssert)
        })
}

#[cfg(test)]
mod preflight_fragment_tests {
    use super::*;
    #[test]
    fn preserves_probe_order_alias_dependency_and_restoration() {
        let mut fragment: crate::Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/preflight-probes.toml"
        ))
        .unwrap();
        assert!(valid_preflight_probe_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(6, 12);
        assert!(!valid_preflight_probe_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(6, 12);
        fragment.step.swap(4, 5);
        assert!(!valid_preflight_probe_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

pub(crate) fn valid_task_context_steps(steps: &[&Step]) -> bool {
    matches!(steps, [begin, arm, input, hook, arm_cb, cb, distinct, release, capture, finish]
        if matches!(begin.action, Action::KnobTaskBegin)
        && matches!(arm.action, Action::KnobTaskArmHook)
        && matches!(input.action, Action::EnqueueEncoderNoAck { channel: 1, steps: 1 })
        && matches!(hook.action, Action::KnobTaskWaitHook)
        && matches!(arm_cb.action, Action::KnobTaskArmCallback)
        && matches!(cb.action, Action::KnobTaskWaitCallback)
        && matches!(distinct.action, Action::KnobTaskAssertDistinct)
        && matches!(release.action, Action::KnobTaskRelease)
        && matches!(&capture.action, Action::CaptureDisplay { guest_ms: 150, artifact } if artifact == "window-scene-task-context-probe")
        && matches!(finish.action, Action::KnobTaskFinish))
}

#[cfg(test)]
mod task_context_fragment_tests {
    use super::*;
    #[test]
    fn requires_correct_input_capture_and_order() {
        let mut fragment: crate::Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/task-contexts.toml"
        ))
        .unwrap();
        assert!(valid_task_context_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        if let Action::EnqueueEncoderNoAck { steps, .. } = &mut fragment.step[2].action {
            *steps = -1;
        } else {
            panic!("expected encoder");
        }
        assert!(!valid_task_context_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(6, 7);
        assert!(!valid_task_context_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

pub(crate) fn valid_level_demo_steps(steps: &[&Step]) -> bool {
    use adaptive::LevelDirection as D;
    matches!(steps, [begin, start, up, peak, down, zero_check, zero, finish]
        if matches!(begin.action, Action::KnobLevelBegin)
        && matches!(&start.action, Action::KnobLevelStart { demo, artifact } if adaptive::demo(demo) && artifact == "knob-dialog-demo-level-start")
        && matches!(&up.action, Action::KnobLevelSweep { sweep } if sweep.direction == D::Up && sweep.validate().is_ok())
        && matches!(&peak.action, Action::CaptureDisplay { guest_ms: 500, artifact } if artifact == "knob-dialog-demo-level-peak")
        && matches!(&down.action, Action::KnobLevelSweep { sweep } if sweep.direction == D::Down && sweep.validate().is_ok())
        && matches!(zero_check.action, Action::KnobLevelExpectZero)
        && matches!(&zero.action, Action::CaptureDisplay { guest_ms: 500, artifact } if artifact == "knob-dialog-demo-level-zero")
        && matches!(finish.action, Action::KnobLevelFinish))
}

#[cfg(test)]
mod level_demo_fragment_tests {
    use super::*;
    #[test]
    fn requires_bounded_ordered_sweeps_and_final_zero_assertion() {
        let mut fragment: crate::Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/level-demo.toml"
        ))
        .unwrap();
        assert!(valid_level_demo_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        if let Action::KnobLevelSweep { sweep } = &mut fragment.step[2].action {
            sweep.max_attempts = 129;
        } else {
            panic!("expected sweep");
        }
        assert!(!valid_level_demo_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        if let Action::KnobLevelSweep { sweep } = &mut fragment.step[2].action {
            sweep.max_attempts = 128;
            sweep.children.swap(1, 2);
        }
        assert!(!valid_level_demo_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.remove(5);
        assert!(!valid_level_demo_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

pub(crate) fn valid_bitmap_probe_steps(steps: &[&Step]) -> bool {
    matches!(steps, [reactivate, active, begin, background, before, store, arm, wait, invoke, after, frame, sig, descriptor, finish]
        if matches!(reactivate.action, Action::KnobBitmapReactivate { delta: -1 })
        && matches!(active.action, Action::KnobBitmapWaitActive)
        && matches!(begin.action, Action::KnobBitmapBegin)
        && matches!(background.action, Action::KnobBitmapCheckBackground { background: 47, expected: 0 })
        && matches!(&before.action, Action::CaptureDisplay { guest_ms: 50, artifact } if artifact == "window-scene-before-null-bitmap-probe")
        && matches!(store.action, Action::KnobBitmapStoreBefore)
        && matches!(arm.action, Action::KnobBitmapArm)
        && matches!(wait.action, Action::KnobBitmapWait)
        && matches!(invoke.action, Action::KnobBitmapInvoke { background: 47 })
        && matches!(&after.action, Action::CaptureDisplay { guest_ms: 100, artifact } if artifact == "window-scene-after-null-bitmap-probe")
        && matches!(frame.action, Action::KnobBitmapCheckFrame)
        && matches!(sig.action, Action::KnobBitmapCheckSignature)
        && matches!(descriptor.action, Action::KnobBitmapCheckDescriptor)
        && matches!(finish.action, Action::KnobBitmapFinish))
}

#[cfg(test)]
mod bitmap_probe_fragment_tests {
    use super::*;
    #[test]
    fn requires_capture_order_and_short_circuit_assertions() {
        let mut fragment: crate::Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/bitmap-zero.toml"
        ))
        .unwrap();
        assert!(valid_bitmap_probe_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(10, 11);
        assert!(!valid_bitmap_probe_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(10, 11);
        if let Action::KnobBitmapInvoke { background } = &mut fragment.step[8].action {
            *background = 48;
        } else {
            panic!("expected bitmap invocation");
        }
        assert!(!valid_bitmap_probe_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

#[cfg(test)]
mod callback_race_fragment_tests {
    use super::*;

    #[test]
    fn requires_ordered_race_steps_and_reviewed_capture() {
        let mut fragment: Fragment = toml::from_str(include_str!(
            "../../../../patches/knob-dialog/tests/emulator/fragments/callback-race.toml"
        ))
        .unwrap();
        assert!(valid_callback_race_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(5, 6);
        assert!(!valid_callback_race_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
        fragment.step.swap(5, 6);
        if let Action::KnobRaceCapture { guest_ms, .. } = &mut fragment.step[4].action {
            *guest_ms = 149;
        }
        assert!(!valid_callback_race_steps(
            &fragment.step.iter().collect::<Vec<_>>()
        ));
    }
}

#[cfg(test)]
mod l6_meter_tests {
    use super::*;
    const CASE: &str =
        include_str!("../../../../tests/emulator/cases/l6/panel/level-meter-pwm.toml");
    #[test]
    fn meter_requires_ordered_windows_matching_model_and_budget() {
        assert!(Scenario::parse(CASE).is_ok());
        assert!(Scenario::parse(&CASE.replace("value = 2000000", "value = 1000000")).is_err());
        assert!(
            Scenario::parse(&CASE.replace("models = [\"l6\"]", "models = [\"l6max\"]")).is_err()
        );
        assert!(
            Scenario::parse(&CASE.replacen(
                "wall_timeout_s = 1800\n\n[[step]]\naction = \"l6-meter-assert\"",
                "wall_timeout_s = 1799\n\n[[step]]\naction = \"l6-meter-assert\"",
                1
            ))
            .is_err()
        );
        assert!(
            Scenario::parse(
                &CASE.replace("action = \"l6-meter-end\"", "action = \"l6-meter-assert\"")
            )
            .is_err()
        );
    }
}

#[cfg(test)]
mod panel_event_fragment_tests {
    use super::*;
    #[test]
    fn all_panel_rows_expand_into_complete_scopes() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/emulator/cases/l6/panel/panel-event-map.toml");
        let scenario = Scenario::load(&path).unwrap();
        let starts = scenario
            .step
            .iter()
            .filter(|s| matches!(s.action, Action::PanelEventBegin { .. }))
            .count();
        let captures = scenario
            .step
            .iter()
            .filter(|s| matches!(s.action, Action::PanelEventCapture))
            .count();
        let ends = scenario
            .step
            .iter()
            .filter(|s| matches!(s.action, Action::PanelEventEnd))
            .count();
        assert_eq!((starts, captures, ends), (26, 26, 26));
        let actual: Vec<_> = scenario
            .step
            .iter()
            .filter_map(|step| match step.action {
                Action::PanelEventBegin {
                    target,
                    column,
                    row,
                    event,
                } => Some((target, column, row, event)),
                _ => None,
            })
            .collect();
        assert_eq!(
            actual,
            vec![
                (7, 1, 0, 7),
                (8, 2, 0, 12),
                (9, 3, 0, 26),
                (10, 1, 1, 0),
                (11, 2, 1, 13),
                (12, 3, 1, 6),
                (13, 1, 2, 1),
                (14, 2, 2, 14),
                (15, 3, 2, 27),
                (16, 1, 3, 2),
                (17, 2, 3, 15),
                (18, 3, 3, 28),
                (19, 1, 4, 3),
                (20, 2, 4, 16),
                (21, 3, 4, 29),
                (22, 1, 5, 4),
                (23, 2, 5, 17),
                (24, 3, 5, 31),
                (25, 1, 6, 5),
                (26, 2, 6, 18),
                (28, 1, 7, 20),
                (29, 2, 7, 19),
                (2, 0, 1, 8),
                (3, 0, 2, 9),
                (6, 0, 3, 10),
                (47, 0, 4, 11)
            ]
        );
        let mut broken = scenario.clone();
        let i = broken
            .step
            .iter()
            .position(|s| matches!(s.action, Action::PanelEventCapture))
            .unwrap();
        broken.step.remove(i);
        assert!(broken.validate().is_err());
    }
}

#[cfg(test)]
mod knob_delivery_tests {
    use super::*;
    #[test]
    fn preflight_delivery_comes_from_the_scenario_plan() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        for (path, expected) in [
            (
                "patches/knob-dialog/tests/emulator/cases/l6max/knob-dialog.toml",
                false,
            ),
            (
                "patches/knob-dialog/tests/emulator/cases/l6max/sd-knob-dialog.toml",
                false,
            ),
            (
                "patches/knob-dialog/tests/emulator/cases/l6max/sd-knob-dialog-dynamic.toml",
                true,
            ),
            (
                "tests/emulator/cases/l6max/patching/sd-all-patches.toml",
                true,
            ),
            (
                "tests/emulator/cases/l6max/boot/update-patched-knob.toml",
                false,
            ),
        ] {
            assert_eq!(
                Scenario::load(&root.join(path)).unwrap().expects_sd_knob(),
                expected,
                "{path}"
            );
        }
    }
}

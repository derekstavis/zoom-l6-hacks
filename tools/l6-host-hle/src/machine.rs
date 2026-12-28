//! One emulated L6 or L6max: guest memory, the heap, and the payloads that
//! run in them.

use crate::exec::{self, Core, Exec};
use crate::heap::{Heap, Owner};
use crate::memory::Guest;
use crate::screens::Recorder;
use crate::services::boot::{self, Point};
use crate::services::fs::{Card, Files};
use crate::services::midi;
use crate::services::rtos::Semaphore;
use crate::services::{self, Call, OffsetHook};
use crate::tasks::Task;
use crate::{Error, startup};
use firmware_api::l6max::{self, MIXER_ENCODER_MODES, MixerSetting};
use patch_core::layout::Layout;
use std::collections::BTreeMap;

/// Machine state the firmware services read and change.
pub struct State {
    /// The model whose firmware this machine models.
    pub model: l6fw::Model,
    /// The L6's card semaphore, which the boot creates after freeing its
    /// first and the recorder renews; 0 on the L6max.
    pub card_semaphore: u32,
    /// Lines for the machine's trace log, in QEMU's wording, not yet
    /// written.
    pub trace: Vec<String>,
    pub heap: Heap,
    pub critical_nesting: u32,
    pub semaphores: Vec<Semaphore>,
    pub tasks: Vec<crate::tasks::Task>,
    /// The task running now, if any.
    pub(crate) current_task: Option<usize>,
    /// The current task blocked in the service now returning.
    pub(crate) suspending: bool,
    /// Firmware service calls in progress.
    pub(crate) service_depth: u32,
    /// Windows pushed with `gui_push_window`, oldest first.
    pub windows: Vec<u32>,
    /// Notification IDs shown, oldest first.
    pub notifications: Vec<u32>,
    /// The rate the audio clock runs at, as `native_audio_clock_select`
    /// last chose it.
    pub audio_clock_hz: u32,
    /// LEDs payloads set through `l6max_panel_led_value_store`.
    pub leds: [Option<bool>; crate::panel::LEDS],
    /// The busy overlay, while it shows.
    pub busy: Option<crate::setup::BusyOverlay>,
    /// Route-0 events queued for the UI task.
    pub(crate) ui_events: std::collections::VecDeque<[u32; 5]>,
    /// Whether the last event reached the stock button handler.
    pub(crate) ui_continued: bool,
    /// UI timers, by slot.
    pub(crate) periodic: BTreeMap<u32, crate::services::ui::Periodic>,
    /// The Record lamp, as payloads set it.
    pub(crate) record_lamp: bool,
    /// A Play/Stop lamp state a payload set since the device last read it.
    pub(crate) play_lamp: Option<bool>,
    /// Offset hooks by site, in load order, which the models of the stock
    /// functions run.
    pub(crate) offset_hooks: BTreeMap<String, Vec<OffsetHook>>,
    /// Bytes of the HLE's scratch area in use.
    pub(crate) scratch_used: u32,
    /// Guest time, in milliseconds since power-on.
    pub now_ms: u64,
    pub midi: services::midi::Midi,
    /// The L6 Editor session on USB cable 2.
    pub editor: services::editor::Session,
    /// A pad assignment the Editor sent, until its dialog is answered.
    pub editor_pad_pending: Option<(usize, String)>,
    /// The L6's pad paths as `sound_assign` keeps them, held here: where
    /// the L6 keeps all four is not declared.
    pub l6_pad_paths: [Option<String>; 4],
    /// Pads the Editor asked to play, for the device to start.
    pub editor_pad_plays: Vec<usize>,
    /// Which pads play, as the device last reported them.
    pub pads_playing: [bool; 4],
    /// A pad the chooser or the Editor assigned, and its file (below `A:\`),
    /// once.
    pub pad_assignment: Option<(usize, Option<String>)>,
    /// The SD card image, and the rate the recorder writes its files at.
    pub card_image: Option<std::path::PathBuf>,
    pub file_rate: u32,
    pub dsp: services::dsp::Dsp,
    /// The settings bank the stock loader selects: its slot (1 for A, 2 for
    /// B) and generation marker.
    /// MAIN NOR and the panel's RTC.
    pub persistent: crate::settings::Persistent,
    /// The Date/Time editor, while its window shows.
    pub date_editor: crate::setup::DateEditor,
    /// The notification on screen, and those waiting for it to go.
    pub notification: Option<crate::setup::Notification>,
    pub notification_queue: std::collections::VecDeque<u16>,
    /// When the factory session last received a message.
    pub factory_message_ms: u64,
    pub panel: services::mixer::Panel,
    /// USB audio: its mode, streaming interfaces and rings.
    pub usb_audio: crate::usb_audio::UsbAudio,
    /// Bursts that ended, to answer.
    pub usb_replies: Vec<crate::usb_audio::Reply>,
    /// The SD card and the files payloads have open on it.
    pub files: Files,
    /// What the GUI draws and what the display shows.
    pub gui: crate::gui::Gui,
    pub recorder: crate::screens::Recorder,
    /// The L6 panel's mixer controls.
    pub l6: crate::l6_mixer::Panel,
}

/// `fs_mount`'s call in startup, where the Patch loader's post hook loads
/// the card's modules, and the drive it mounts.
const STARTUP_MOUNT_CALL: u32 = firmware_api::l6max::startup_fs_mount_call;
const DRIVE_A: i32 = 0x41;

/// A background or a text widget a screen draws.
#[derive(Clone, Copy)]
enum Part {
    Background(l6max::BackgroundId),
    Text(l6max::WidgetId),
}

/// What the recorder screen draws, in the order its window clears it as
/// it leaves.
const RECORDER_PARTS: [Part; 9] = [
    Part::Background(l6max::BackgroundId::TITLE_BAND),
    Part::Background(l6max::BackgroundId::PROJECT_ICON),
    Part::Text(l6max::WidgetId::PROJECT_NAME),
    Part::Background(l6max::BackgroundId::TRANSPORT),
    Part::Text(l6max::WidgetId::COUNTER),
    Part::Text(l6max::WidgetId::REMAINING),
    Part::Background(l6max::BackgroundId::PROGRESS_FRAME),
    Part::Background(l6max::BackgroundId::PROGRESS),
    Part::Background(l6max::BackgroundId::BATTERY),
];

/// Guest memory between ITCM and the module slots where the HLE builds the
/// frames stock trampolines would build on the stack.
pub(crate) const SCRATCH: u32 = 0x0080_0000;
pub(crate) const SCRATCH_LEN: u32 = 0x0001_0000;
pub(crate) const OFFSET_FRAME_LEN: u32 = 16;

/// Something that happens to the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// The user opens the main menu: `menu_window_enter` runs.
    MenuEnter,
    /// The recorder starts a take: `rec_start_callback` runs with no sound
    /// pad recording and no bounce.
    RecordStart,
    /// The recorder stops: `rec_stop_callback` runs.
    RecordStop,
    /// The recorder starts sampling into sound pad `pad` (0-3).
    PadSampleStart(u8),
    /// The pad sampler stops: `rec_stop_callback` runs, then no pad
    /// records.
    PadSampleStop,
    /// The user selects a patch's menu item with this title, and the menu
    /// calls its action.
    MenuSelect(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HookKind {
    /// Runs in place of the function, and may continue into it.
    Entry,
    /// Runs at an instruction inside the function.
    Offset { offset: u32 },
    /// Runs before or after one call instruction in the firmware.
    Call { address: u32, post: bool },
}

/// A payload function the firmware runs at a hook site.
#[derive(Clone, Debug)]
pub struct Hook {
    pub kind: HookKind,
    pub site: String,
    pub handler: String,
    pub payload: String,
}

/// What the mixer lights on the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixerLamps {
    pub rings: [crate::mixer::Ring; l6max::MIXER_CHANNELS],
    pub mutes: [bool; l6max::MIXER_CHANNELS],
    pub mode: MixerSetting,
}

pub struct Machine {
    core: Core,
    /// Static payloads in placement order: name, members and identity
    /// record.
    units: Vec<(String, Vec<String>, u32)>,
    /// Where payloads' `static_buffers!` go.
    hooks: Vec<Hook>,
    /// A Bounce menu action asked for a bounce: real time when true.
    bounce_request: Option<bool>,
    /// First-boot setup has ended: startup checks the card for the
    /// new-card prompt.
    setup_finished: bool,
    /// The Sound Assign chooser while it shows.
    sound_assign: Option<crate::sound_assign::Chooser>,
    /// The firmware update startup offers, until it is answered.
    update_dialog: Option<crate::update::Dialog>,
    /// Execute chose to install the offered update at the next start.
    update_requested: bool,
    /// When USB File Transfer opened.
    usb_transfer_opened_ms: Option<u64>,
    /// Assembles the MIDI IN jack's messages.
    din: midi::DinParser,
}

impl Machine {
    /// Set up `model` as it stands when `main` begins: map its MAIN `image`
    /// and run the image's startup copy.
    pub fn new(model: l6fw::Model, image: &[u8]) -> Result<Self, Error> {
        let state = State {
            model,
            heap: Heap::new(model),
            critical_nesting: 0,
            semaphores: Vec::new(),
            tasks: Vec::new(),
            current_task: None,
            suspending: false,
            ui_events: Default::default(),
            ui_continued: false,
            periodic: BTreeMap::new(),
            record_lamp: false,
            play_lamp: None,
            service_depth: 0,
            windows: Vec::new(),
            notifications: Vec::new(),
            audio_clock_hz: 0,
            busy: None,
            trace: Vec::new(),
            leds: [None; crate::panel::LEDS],
            offset_hooks: BTreeMap::new(),
            scratch_used: 0,
            now_ms: 0,
            midi: Default::default(),
            editor: Default::default(),
            editor_pad_pending: None,
            l6_pad_paths: Default::default(),
            editor_pad_plays: Vec::new(),
            pads_playing: [false; 4],
            pad_assignment: None,
            card_image: None,
            file_rate: 48_000,
            card_semaphore: 0,
            dsp: Default::default(),
            persistent: crate::settings::Persistent::new(model, None, None, None)
                .map_err(Error::Image)?,
            date_editor: crate::setup::DateEditor::new(None),
            notification: None,
            notification_queue: Default::default(),
            factory_message_ms: 0,
            panel: Default::default(),
            usb_audio: crate::usb_audio::UsbAudio::new(model),
            usb_replies: Vec::new(),
            files: Files::default(),
            gui: crate::gui::Gui::default(),
            recorder: crate::screens::Recorder::default(),
            l6: crate::l6_mixer::Panel::default(),
        };
        let mut core = Core {
            state,
            exec: Exec::new(model)?,
        };
        let (mut guest, state) = core.parts();
        startup::load(model, image, &mut guest)?;
        if model == l6fw::Model::L6max {
            crate::mixer::lay_out(&mut guest)?;
            let assets = l6fw::gui_assets::l6max(image).map_err(Error::Image)?;
            state.gui.set_assets(assets);
        }
        Ok(Self {
            core,
            units: Vec::new(),
            hooks: Vec::new(),
            bounce_request: None,
            setup_finished: false,
            sound_assign: None,
            update_dialog: None,
            update_requested: false,
            usb_transfer_opened_ms: None,
            din: Default::default(),
        })
    }

    pub fn guest(&mut self) -> Guest<'_> {
        self.core.guest()
    }

    pub fn heap(&self) -> &Heap {
        &self.core.state.heap
    }

    pub fn hooks(&self) -> &[Hook] {
        &self.hooks
    }

    /// Tasks payloads created. None of them has run.
    pub fn tasks(&self) -> &[Task] {
        &self.core.state.tasks
    }

    /// Run the stock boot: its own allocations, in order, and the payload
    /// hooks at the points between them. The stock code itself does not run.
    pub fn boot(&mut self) -> Result<(), Error> {
        if self.state().model == l6fw::Model::L6 {
            return self.boot_l6();
        }
        // The stock boot leaves no sound pad recording.
        self.guest().write(l6max::recording_pad, &[0xff])?;
        let mut next = 0;
        for (before, point) in boot::L6MAX_POINTS {
            self.stock_allocations(&boot::L6MAX_ALLOCATIONS[next..before])?;
            next = before;
            match point {
                Point::ConfigInit => {
                    self.call_site("cfg_runtime_init", &[])?;
                }
                Point::Reset => self.offset_point("sys_main_startup_initialize", 0)?,
                Point::CardMount => {
                    if self.core.state.files.card.is_some() {
                        self.trace_card_init();
                        self.mount(STARTUP_MOUNT_CALL)?;
                    }
                }
                Point::UsbStart => {
                    // The audio clock starts at 48 kHz after the card is
                    // mounted, before USB starts.
                    self.call_site("native_audio_clock_select", &[USB_AUDIO_STOCK_HZ, 0])?;
                    self.start_usb()?;
                }
                Point::Scheduler => {}
            }
        }
        self.stock_allocations(&boot::L6MAX_ALLOCATIONS[next..])?;
        // The encoders start in the panel's mode.
        let mode = self.state().panel.mode;
        let index = MIXER_ENCODER_MODES
            .iter()
            .position(|setting| *setting == mode)
            .expect("the panel's mode is an encoder mode");
        self.guest()
            .write(l6max::panel_parameter_mode, &[index as u8])?;
        // The UI starts on the recorder home screen.
        self.update_recorder(|_| {})
    }

    /// The L6's stock boot: its allocations and frees in order, and the
    /// payload hooks at the points between them.
    fn boot_l6(&mut self) -> Result<(), Error> {
        // The stock boot leaves no sound pad sampling.
        self.guest().write(
            firmware_api::l6::rec_state,
            &[firmware_api::l6::REC_STATE_IDLE as u8],
        )?;
        let mut addresses = Vec::with_capacity(boot::L6_STEPS.len());
        let mut next = 0;
        for (before, point) in boot::L6_POINTS {
            self.stock_steps(&boot::L6_STEPS[next..before], &mut addresses)?;
            next = before;
            match point {
                Point::Reset => {
                    self.call_site("sys_l6_initialize_and_start_scheduler", &[])?;
                }
                Point::Scheduler => {
                    self.offset_point("sys_l6_initialize_and_start_scheduler", 0x24)?
                }
                Point::CardMount => {
                    if self.core.state.files.card.is_some() {
                        self.mount(firmware_api::l6::startup_fs_mount_call)?;
                    }
                }
                Point::UsbStart => {
                    self.call_site("native_audio_clock_select", &[USB_AUDIO_STOCK_HZ, 0])?;
                    self.start_usb()?;
                }
                Point::ConfigInit => {}
            }
        }
        self.stock_steps(&boot::L6_STEPS[next..], &mut addresses)?;
        let free = boot::L6_STEPS
            .iter()
            .position(|step| matches!(step, boot::Step::Free(_)))
            .expect("the L6 boot frees its first card semaphore");
        self.core.state.card_semaphore = addresses[free + 1];
        Ok(())
    }

    /// An L6 playback start renews the card semaphore.
    pub fn renew_card_semaphore(&mut self) -> Result<(), Error> {
        let (mut guest, state) = self.core.parts();
        services::l6::renew_card_semaphore(&mut guest, state)
    }

    /// Run boot steps, keeping each allocation's address in `addresses` by
    /// step, for the frees that name them.
    fn stock_steps(&mut self, steps: &[boot::Step], addresses: &mut Vec<u32>) -> Result<(), Error> {
        let (mut guest, state) = self.core.parts();
        for step in steps {
            let address = match *step {
                boot::Step::Alloc(caller, request) => {
                    let address =
                        state
                            .heap
                            .malloc(&mut guest, request, Owner::Stock { caller })?;
                    if address == 0 {
                        return Err(Error::Heap(format!(
                            "the stock boot's {request}-byte allocation failed"
                        )));
                    }
                    address
                }
                boot::Step::Free(index) => {
                    state.heap.free(&mut guest, addresses[index])?;
                    0
                }
            };
            addresses.push(address);
        }
        Ok(())
    }

    /// Change what the recorder shows and redraw its home screen.
    pub fn update_recorder(&mut self, change: impl FnOnce(&mut Recorder)) -> Result<(), Error> {
        let (mut guest, state) = self.core.parts();
        change(&mut state.recorder);
        let card = state.files.card.is_some();
        crate::screens::draw_recorder_home(&mut guest, &mut state.gui, card, &state.recorder)
    }

    pub fn recorder(&self) -> &Recorder {
        &self.core.state.recorder
    }

    /// How many frames the GUI has published.
    pub fn frame_generation(&self) -> u64 {
        self.core.state.gui.generation()
    }

    /// Whether this machine rasterizes frames, which needs firmware.
    pub fn rasterizes(&self) -> bool {
        self.core.state.gui.rasterizes()
    }

    /// The display framebuffer, as `gui_display_framebuffer` holds it. Only
    /// a machine with firmware rasterizes frames.
    pub fn display(&mut self) -> Result<[u8; 1024], Error> {
        let frame = self
            .guest()
            .bytes(l6max::gui_display_framebuffer, 1024)?
            .to_vec();
        Ok(frame.try_into().unwrap())
    }

    /// The frame the display shows, as the GUI was asked to draw it.
    pub fn scene(&self) -> &crate::gui::Scene {
        self.core.state.gui.published()
    }

    fn stock_allocations(&mut self, allocations: &[(u32, u32)]) -> Result<(), Error> {
        let (mut guest, state) = self.core.parts();
        for &(caller, request) in allocations {
            if state
                .heap
                .malloc(&mut guest, request, Owner::Stock { caller })?
                == 0
            {
                return Err(Error::Heap(format!(
                    "the stock boot's {request}-byte allocation failed"
                )));
            }
        }
        Ok(())
    }

    /// Run the payloads of the patched image the machine holds, as its
    /// build's `layout` places them: the image already holds their bytes,
    /// their buffers' addresses and their linked identity records.
    pub fn load_layout(&mut self, layout: &Layout) -> Result<(), Error> {
        for unit in &layout.units {
            let end = unit.base + unit.length;
            self.core.exec.flush(unit.base, end)?;
            self.core.exec.add_unit(unit.base, end, &unit.name);
            // Startup clears each buffer the build assigned.
            for workspace in &unit.workspaces {
                self.guest()
                    .fill(workspace.address, workspace.bytes as usize, 0)?;
            }
            self.units
                .push((unit.name.clone(), unit.members.clone(), unit.identity));
        }
        let sites: BTreeMap<&str, &patch_core::layout::Site> = layout
            .sites
            .iter()
            .map(|site| (site.name.as_str(), site))
            .collect();
        for head in &layout.heads {
            self.core.exec.heads.insert(head.address, head.target);
            if let Some(site) = sites.get(head.site.as_str())
                && site.runtime_address != 0
            {
                self.core
                    .exec
                    .heads
                    .insert(site.runtime_address, head.target);
            }
        }
        for site in &layout.sites {
            self.core
                .exec
                .resumes
                .insert(site.resume(), services::canonical(&site.name).to_owned());
        }
        for continuation in &layout.continuations {
            self.core.exec.continue_at(
                continuation.address,
                services::canonical(&continuation.site),
            )?;
        }
        for hook in &layout.hooks {
            let kind = match hook.kind {
                patch_core::layout::HookKind::Entry => HookKind::Entry,
                patch_core::layout::HookKind::Offset { offset, registers } => {
                    self.core
                        .state
                        .offset_hooks
                        .entry(hook.site.clone())
                        .or_default()
                        .push(OffsetHook {
                            offset,
                            handler: hook.address,
                            registers,
                        });
                    HookKind::Offset { offset }
                }
                patch_core::layout::HookKind::Call { address, post } => {
                    HookKind::Call { address, post }
                }
            };
            self.hooks.push(Hook {
                kind,
                site: hook.site.clone(),
                handler: hook.handler.clone(),
                payload: hook.unit.clone(),
            });
        }
        Ok(())
    }

    /// Run the offset hooks at `offset` into stock function `site`, a point
    /// the machine's own model of the function reaches.
    fn offset_point(&mut self, site: &str, offset: u32) -> Result<(), Error> {
        self.stock(|call| call.offset_hooks(site, offset, [0; 4]).map(|_| ()))
    }

    /// The device mounts the card with the `fs_mount` call at `call`, after
    /// which the Patch loader loads the card's modules.
    fn mount(&mut self, call: u32) -> Result<(), Error> {
        self.stock(|stock| {
            stock
                .site_from(call, "fs_mount", &[DRIVE_A as u32])
                .map(|_| ())
        })
    }

    /// Note a directory the device made on the card.
    pub fn add_card_directory(&mut self, path: &str) {
        if let Some(card) = self.core.state.files.card.as_mut() {
            card.add_directory(&path.replace('/', "\\"));
        }
    }

    /// Directories payloads made and files they wrote and closed since the
    /// last call, `/`-separated; a directory has no bytes.
    pub fn take_written_files(&mut self) -> Vec<(String, Option<Vec<u8>>)> {
        self.core
            .state
            .files
            .take_written()
            .into_iter()
            .map(|(path, bytes)| (path.replace('\\', "/"), bytes))
            .collect()
    }

    /// Insert an SD card. Do it before `boot`, as the device mounts the card
    /// during startup.
    pub fn insert_card(&mut self, card: Card) {
        self.core.state.files.card = Some(card);
    }

    /// The card is removed while the device runs.
    pub fn remove_card(&mut self) {
        self.core.state.files.card = None;
        self.trace("l6 SD card detect=0\n".into());
    }

    /// A card is inserted while the device runs: the recorder mounts it as
    /// it handles the insertion event, where the Patch loader's post hook
    /// loads its modules.
    pub fn card_inserted(&mut self, card: Card) -> Result<(), Error> {
        self.core.state.files.card = Some(card);
        self.trace("l6 SD card detect=1\n".into());
        self.trace_card_init();
        let event = [0, 0, firmware_api::l6max::UiEventId::CARD_INSERTED.0, 0, 0];
        if !self.ui_event(event)? {
            return Ok(());
        }
        self.mount(firmware_api::l6max::card_insert_fs_mount_call)
    }

    /// The SD host controller's commands as the card is identified and its
    /// boot sector read, in the form of QEMU's `sdhci_send_command` trace.
    fn trace_card_init(&mut self) {
        const RCA: u32 = 0x0001_0000;
        let commands = [
            (0, 0),
            (8, 0x1aa),
            (55, 0),
            (41, 0x40ff_8000),
            (2, 0),
            (3, 0),
            (9, RCA),
            (7, RCA),
            (16, 0x200),
            (17, 0),
        ];
        for (command, argument) in commands {
            self.trace(format!(
                "sdhci_send_command CMD{command:02} ARG[{argument:#010x}]\n"
            ));
        }
    }

    fn trace(&mut self, line: String) {
        self.state_mut().trace.push(line);
    }

    /// Guest memory as host tools read it.
    pub fn read_memory(&mut self, address: u32, len: usize) -> Result<Vec<u8>, Error> {
        Ok(self.guest().bytes(address, len)?.to_vec())
    }

    /// The guest address of a static payload's identity record.
    pub fn patch_info(&mut self, payload: &str) -> Result<u32, Error> {
        self.units
            .iter()
            .find(|(name, _, _)| name == payload)
            .map(|(_, _, record)| *record)
            .ok_or_else(|| Error::Payload(format!("{payload} is not loaded")))
    }

    pub fn send(&mut self, event: Event) -> Result<(), Error> {
        match event {
            Event::MenuEnter => {
                crate::menu::enter(&mut self.guest(), 0, 0, l6max::menu_node_main)?;
                self.call_site("menu_window_enter", &[]).map(|_| ())
            }
            Event::RecordStart => {
                let mut guest = self.guest();
                guest.write(l6max::recording_pad, &[0xff])?;
                guest.write(l6max::rec_bounce_mode, &[0])?;
                self.call_site("rec_start_callback", &[0]).map(|_| ())
            }
            Event::RecordStop => self.call_site("rec_stop_callback", &[0]).map(|_| ()),
            Event::PadSampleStart(pad) => {
                let mut guest = self.guest();
                guest.write(l6max::recording_pad, &[pad])?;
                guest.write(l6max::rec_bounce_mode, &[0])?;
                self.call_site("rec_start_callback", &[0]).map(|_| ())
            }
            Event::PadSampleStop => {
                self.call_site("rec_stop_callback", &[0])?;
                self.guest().write(l6max::recording_pad, &[0xff])
            }
            Event::MenuSelect(title) => {
                let action = self.menu_action(&title)?;
                self.call_code(action, &[]).map(|_| ())
            }
        }
    }

    /// Call stock function `site` as the firmware does: through the entry
    /// hooks payloads placed on it, then its model.
    pub fn call_site(&mut self, site: &str, args: &[u32]) -> Result<u32, Error> {
        let site = services::canonical(site);
        // A function whose only hooks displace its first instruction runs
        // them as a payload's call would.
        if services::head(&self.core, site).is_none()
            && self.core.state.offset_hooks.contains_key(site)
            && let Some(value) = services::hooked_call(&mut self.core, site, args)?
        {
            return Ok(value);
        }
        services::call_site(&mut self.core, site, args)
    }

    /// Run `body` as stock code, with the machine's services.
    pub fn stock<T>(
        &mut self,
        body: impl FnOnce(&mut Call) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut call = Call::new(&mut self.core, "the firmware");
        body(&mut call)
    }

    /// Set guest time before an event.
    pub fn set_now(&mut self, ms: u64) {
        self.core.state.now_ms = ms;
        let tick_count = crate::sym!(self.core.state.model, xTickCount);
        // One tick a millisecond, as payloads count them.
        self.guest()
            .set_u32(tick_count, ms as u32)
            .expect("xTickCount is in SDRAM");
    }

    /// Queue a route-0 event for the UI task.
    pub fn queue_ui_event(&mut self, words: [u32; 5]) {
        self.state_mut().ui_events.push_back(words);
    }

    /// The next queued UI event.
    pub fn next_ui_event(&mut self) -> Option<[u32; 5]> {
        self.state_mut().ui_events.pop_front()
    }

    /// Run `panel_handle_main_button_event` for one event through the
    /// hooks payloads placed on it. `true` if the stock handler should
    /// take it.
    pub fn ui_event(&mut self, words: [u32; 5]) -> Result<bool, Error> {
        const SITE: &str = "panel_handle_main_button_event";
        if services::head(&self.core, SITE).is_none() {
            return Ok(true);
        }
        let window = self.current_window()?;
        let event = services::scratch_push(&mut self.core.state, 20)?;
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.guest().write(event, &bytes)?;
        self.core.state.ui_continued = false;
        let result = services::call_site(&mut self.core, SITE, &[event, window]);
        self.core.state.scratch_used -= 20;
        result?;
        let continued = self.state().ui_continued;
        self.flush_windows()?;
        Ok(continued)
    }

    /// Run the UI timers due by now.
    pub fn run_periodic(&mut self) -> Result<(), Error> {
        loop {
            let now = self.state().now_ms;
            let due = self
                .state()
                .periodic
                .iter()
                .filter(|(_, timer)| timer.due_ms <= now)
                .min_by_key(|(_, timer)| timer.due_ms)
                .map(|(&slot, &timer)| (slot, timer));
            let Some((slot, timer)) = due else {
                return Ok(());
            };
            if let Some(entry) = self.state_mut().periodic.get_mut(&slot) {
                entry.due_ms = (timer.due_ms + timer.period_ms).max(now + 1);
            }
            self.call_window(timer.callback, &[])?;
            self.flush_windows()?;
        }
    }

    /// A Play/Stop lamp state a payload set since the last call.
    pub fn take_play_lamp(&mut self) -> Option<bool> {
        self.state_mut().play_lamp.take()
    }

    /// Call the current payload window's key callback `slot` (the stock
    /// window table's order) with `pressed`.
    pub fn window_key(&mut self, slot: u32, pressed: bool) -> Result<(), Error> {
        let window = self.current_window()?;
        let buttons = self
            .guest()
            .u32(window + (core::mem::offset_of!(l6max::Window, buttons) as u32))?;
        let button = self.guest().u32(buttons + slot * 4)?;
        self.call_window(button, &[u32::from(pressed), 0, 0])?;
        self.flush_windows()
    }

    /// The host sent one complete MIDI message on USB MIDI cable `cable`.
    pub fn midi_from_usb(&mut self, cable: u32, bytes: &[u8]) -> Result<(), Error> {
        let length = bytes.len() as u32;
        let to_din = sym!(self.core.state.model, usb_cable0_to_din_call);
        self.stock(|call| match cable {
            midi::CABLE_MIXER => {
                let mut message = length.to_le_bytes().to_vec();
                message.extend_from_slice(bytes);
                call.with_bytes(&message, |call, message| call.site("midi_in", &[message]))
                    .map(|_| ())
            }
            midi::CABLE_IO => call.with_bytes(bytes, |call, data| {
                let args = [data, length, midi::ROUTE_HOST];
                call.site_from(to_din, "din_midi_queue_send", &args)
                    .map(|_| ())
            }),
            midi::CABLE_EDITOR => services::editor::receive(call, bytes),
            // The device has no other cable; their messages reach nothing.
            _ => Ok(()),
        })
    }

    /// The MIDI IN jack received bytes. Each complete message is assembled
    /// in `midi_message_buffer`, where hooks see it, and goes on to the host
    /// on USB cable 0.
    pub fn midi_from_din(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if self.core.state.model == l6fw::Model::L6 {
            // The L6 forwards the jack's stream to USB cable 0 as received.
            return self.stock(|call| {
                call.with_bytes(bytes, |call, data| {
                    let length = bytes.len() as u32;
                    call.site("usb_midi_endpoint_send", &[midi::CABLE_IO, data, length])
                })
                .map(|_| ())
            });
        }
        for &byte in bytes {
            let Some(message) = self.din.push(byte) else {
                continue;
            };
            let length = message.len() as u32;
            if length > 3 {
                // SysEx passes through without the message buffer.
                self.stock(|call| {
                    call.with_bytes(&message, |call, data| {
                        call.site("usb_midi_queue_send", &[data, length, midi::CABLE_IO])
                    })
                })?;
                continue;
            }
            let buffer = l6max::midi_message_buffer;
            let mut guest = self.guest();
            guest.set_u32(buffer, length)?;
            guest.write(buffer + midi::MESSAGE_BYTES, &message)?;
            guest.write(l6max::midi_message_length, &(length as u16).to_le_bytes())?;
            for point in [
                l6max::midi_uart_message_ready,
                l6max::midi_uart_message_checked,
            ] {
                self.offset_point(
                    "midi_uart_rcv_msg_task",
                    point - l6max::midi_uart_rcv_msg_task,
                )?;
            }
            self.call_site(
                "usb_midi_queue_send",
                &[buffer + midi::MESSAGE_BYTES, length, midi::CABLE_IO],
            )?;
        }
        Ok(())
    }

    /// Turn channel `channel`'s encoder by `detents`, negative down: one
    /// stock encoder call per detent.
    pub fn turn(&mut self, channel: usize, detents: i32) -> Result<(), Error> {
        let mode = self.state().panel.mode;
        let mode = MIXER_ENCODER_MODES
            .iter()
            .position(|setting| *setting == mode)
            .expect("the panel edits an encoder mode") as u32;
        for _ in 0..detents.unsigned_abs() {
            let args = [channel as u32, mode, 0, detents.signum() as u32, 0];
            self.stock(|call| {
                call.site_from(
                    l6max::encoder_apply_parameter_call,
                    "mixer_apply_channel_parameter",
                    &args,
                )
                .map(|_| ())
            })?;
        }
        Ok(())
    }

    /// Press a blue mode button: the encoders edit `setting`.
    pub fn select_mode(&mut self, setting: MixerSetting) -> Result<(), Error> {
        let mode = MIXER_ENCODER_MODES
            .iter()
            .position(|mode| *mode == setting)
            .expect("a mode button selects an encoder mode") as u32;
        self.call_site("l6max_panel_select_parameter_mode", &[mode, 1])
            .map(|_| ())
    }

    /// Press channel `channel`'s MUTE button.
    pub fn press_mute(&mut self, channel: usize) -> Result<(), Error> {
        let parameter = crate::mixer::Parameter::Channel(MixerSetting::Mute, channel);
        let muted = crate::mixer::value(&self.guest(), parameter)? != 0;
        crate::mixer::set(&mut self.guest(), parameter, u8::from(!muted))?;
        let announced = if muted {
            l6max::MIXER_MUTE_OFF_VALUE
        } else {
            l6max::MIXER_MUTE_ON_VALUE
        };
        self.call_site(
            "midi_send_cc",
            &[u32::from(parameter.identifier()), u32::from(announced)],
        )
        .map(|_| ())
    }

    /// One DisplayCycle2 pass: each payload callback in the slot table runs,
    /// in slot order. Stock callbacks are the HLE's own screens.
    pub fn display_cycle(&mut self) -> Result<(), Error> {
        self.notification_cycle()?;
        if let Some(mut busy) = self.state().busy {
            let now = self.state().now_ms;
            self.with_gui(|guest, gui| crate::setup::busy_cycle(guest, gui, &mut busy, now))?;
            self.state_mut().busy = Some(busy);
        }
        for slot in 0..l6max::GUI_DISPLAY_CALLBACK_COUNT as u32 {
            let callback = self
                .guest()
                .u32(l6max::gui_display_callback_table + 4 * slot)?;
            if self.is_payload_code(callback) {
                self.call_code(callback, &[])?;
            }
        }
        Ok(())
    }

    /// The settings bank the stock loader finds in MAIN NOR.
    /// Use `persistent` as the device's NOR and RTC.
    pub fn set_persistent(&mut self, persistent: crate::settings::Persistent) {
        self.core.state.persistent = persistent;
    }

    /// The device's NOR and RTC, which outlive a reset; the machine keeps
    /// blank ones.
    pub fn take_persistent(&mut self) -> Result<crate::settings::Persistent, Error> {
        let model = self.state().model;
        let blank =
            crate::settings::Persistent::new(model, None, None, None).map_err(Error::Image)?;
        Ok(std::mem::replace(&mut self.state_mut().persistent, blank))
    }

    /// Write the NOR and RTC changes into state directory `directory`.
    pub fn save_persistent(&mut self, directory: &std::path::Path) -> Result<(), Error> {
        self.state_mut()
            .persistent
            .save(directory)
            .map_err(Error::Image)
    }

    /// A button event reached the stock handler: a press takes a
    /// notification on screen away, and goes no further.
    pub fn notification_takes(&mut self, edge: u32) -> Result<bool, Error> {
        if self.state().notification.is_none() || edge != 0 {
            return Ok(false);
        }
        self.state_mut().notification = None;
        self.with_gui(crate::setup::hide_notification)?;
        Ok(true)
    }

    /// Show stock notification `message`.
    /// Whether USB File Transfer has started the USB device again as a
    /// card reader.
    pub fn usb_card_reader(&self) -> bool {
        self.usb_transfer_opened_ms
            .is_some_and(|opened| self.state().now_ms >= opened + l6max::USB_TRANSFER_RESTART_MS)
    }

    /// Whether a card is in the slot.
    pub fn card_present(&self) -> bool {
        self.core.state.files.card.is_some()
    }

    pub fn notify(&mut self, message: l6max::NotificationId) -> Result<(), Error> {
        let (mut guest, state) = self.parts();
        notification_show(&mut guest, state, message.0 as u16)
    }

    /// A notification on screen counts down one display cycle, and goes
    /// when its time is up; the next waiting one then shows.
    fn notification_cycle(&mut self) -> Result<(), Error> {
        if let Some(notification) = &mut self.state_mut().notification {
            notification.cycles = notification.cycles.saturating_sub(1);
            if notification.cycles != 0 {
                return Ok(());
            }
            self.state_mut().notification = None;
            self.with_gui(crate::setup::hide_notification)?;
        }
        if let Some(message) = self.state_mut().notification_queue.pop_front() {
            self.notify(l6max::NotificationId(u32::from(message)))?;
        }
        Ok(())
    }

    /// A Date/Time editor key: 2 Up, 3 Down, 4 Confirm.
    fn date_key(&mut self, key: u32) -> Result<(), Error> {
        let mut editor = self.state().date_editor;
        match key {
            2 => editor.step(1),
            3 => editor.step(-1),
            4 if editor.cursor == crate::setup::OK => return self.date_confirmed(),
            4 => editor.editing = !editor.editing,
            _ => {
                return Err(Error::Unsupported {
                    service: format!("recorder function key {key} in the Date/Time editor"),
                    payload: "the recorder".into(),
                });
            }
        }
        self.state_mut().date_editor = editor;
        self.with_gui(|guest, gui| crate::setup::draw_date_editor(guest, gui, &editor, false))
    }

    /// OK in the Date/Time editor: set the calendar, then, during setup,
    /// choose the battery type.
    fn date_confirmed(&mut self) -> Result<(), Error> {
        let time = self.state().date_editor.date_time();
        let persistent = &mut self.state_mut().persistent;
        persistent.rtc.set_calendar(time);
        persistent.rtc_changed = true;
        let node = self.battery_type_node()?;
        let battery = self
            .state()
            .persistent
            .get("battery_type")
            .map_err(Error::Image)? as u16;
        let mut guest = self.guest();
        guest.write(
            node + core::mem::offset_of!(l6max::MenuNode, selected) as u32,
            &battery.to_le_bytes(),
        )?;
        guest.write(
            node + core::mem::offset_of!(l6max::MenuNode, scroll) as u32,
            &0u16.to_le_bytes(),
        )?;
        crate::menu::enter(&mut guest, l6max::MenuContext::FIRST_BOOT.0, 0, node)?;
        self.push_window(l6max::gui_main_menu_window)
    }

    /// The System menu's Battery Type choice.
    fn battery_type_node(&mut self) -> Result<u32, Error> {
        let guest = self.guest();
        let children = guest.u32(
            l6max::menu_node_system + core::mem::offset_of!(l6max::MenuNode, children) as u32,
        )?;
        let count = guest.u16(
            l6max::menu_node_system + core::mem::offset_of!(l6max::MenuNode, child_count) as u32,
        )?;
        for index in 0..u32::from(count) {
            let node = guest.u32(children + index * 4)?;
            let title = guest.u16(node + core::mem::offset_of!(l6max::MenuNode, title) as u32)?;
            if l6max::TextId(u32::from(title)) == l6max::TextId::BATTERY_TYPE {
                return Ok(node);
            }
        }
        Err(Error::Image(
            "the System menu has no Battery Type choice".into(),
        ))
    }

    /// An option of the first-boot Battery Type choice: store it with setup
    /// done, say so, and go to the recorder.
    fn battery_type_chosen(&mut self) -> Result<(), Error> {
        let view = crate::menu::select(&mut self.guest())?;
        self.state_mut()
            .persistent
            .set("battery_type", i64::from(view.cursor()))
            .map_err(Error::Image)?;
        self.call_site("cfg_set_setup_required", &[0])?;
        self.call_site("cfg_request_save", &[])?;
        self.notify(l6max::NotificationId::DONE)?;
        self.setup_finished = true;
        self.push_window(l6max::gui_recorder_window)
    }

    /// Whether first-boot setup has just ended, once.
    pub fn take_setup_finished(&mut self) -> bool {
        std::mem::take(&mut self.setup_finished)
    }

    /// The new-card prompt: SD Card opens with the cursor on Quick Test,
    /// and the notification asks whether to test the card.
    pub fn new_card_prompt(&mut self) -> Result<(), Error> {
        let node = self.main_menu_child("SD Card")?;
        let mut guest = self.guest();
        guest.write(
            node + core::mem::offset_of!(l6max::MenuNode, selected) as u32,
            &l6max::MENU_NEW_CARD_SELECTED.to_le_bytes(),
        )?;
        guest.write(
            node + core::mem::offset_of!(l6max::MenuNode, scroll) as u32,
            &0u16.to_le_bytes(),
        )?;
        crate::menu::enter(&mut guest, l6max::MenuContext::NEW_CARD.0, 0, node)?;
        self.push_window(l6max::gui_main_menu_window)?;
        self.notify(l6max::NotificationId::NEW_CARD)
    }

    /// The main menu's entry titled `title`.
    fn main_menu_child(&mut self, title: &str) -> Result<u32, Error> {
        let guest = self.guest();
        let children = guest
            .u32(l6max::menu_node_main + core::mem::offset_of!(l6max::MenuNode, children) as u32)?;
        let count = guest.u16(
            l6max::menu_node_main + core::mem::offset_of!(l6max::MenuNode, child_count) as u32,
        )?;
        for index in 0..u32::from(count) {
            let node = guest.u32(children + index * 4)?;
            let resource =
                guest.u16(node + core::mem::offset_of!(l6max::MenuNode, title) as u32)?;
            if crate::gui::text(&guest, l6max::TextId(u32::from(resource)))? == title {
                return Ok(node);
            }
        }
        Err(Error::Image(format!("the main menu has no {title} entry")))
    }

    /// Whether a factory session is connected.
    pub fn factory_session(&self) -> bool {
        self.state().editor == services::editor::Session::Factory
    }

    /// The factory session ends once no message has arrived for its
    /// timeout.
    pub fn expire_factory_session(&mut self) -> Result<(), Error> {
        let state = self.state();
        if state.editor == services::editor::Session::Factory
            && state.now_ms >= state.factory_message_ms + l6max::FACTORY_SESSION_TIMEOUT_MS
        {
            let (mut guest, state) = self.parts();
            services::editor::set_session(&mut guest, state, services::editor::Session::Idle)?;
        }
        Ok(())
    }
    /// The mixer applies its stored effect type, as startup does.
    pub fn apply_stored_effect(&mut self) -> Result<(), Error> {
        self.call_site("mixer_apply_effect_type_from_mixer", &[1])
            .map(|_| ())
    }

    /// The gain of channel `channel`'s effect send: its EFX level, silent
    /// when muted.
    pub fn effect_send(&mut self, channel: usize) -> Result<f32, Error> {
        use crate::mixer::{Parameter, value};
        let guest = self.guest();
        if value(&guest, Parameter::Channel(MixerSetting::Mute, channel))? != 0 {
            return Ok(0.0);
        }
        let efx = value(&guest, Parameter::Channel(MixerSetting::Efx, channel))?;
        Ok(f32::from(efx) / 127.0)
    }

    /// A global mixer setting, as its getter reports it.
    pub fn mixer_global(&mut self, global: l6max::MixerGlobal) -> Result<u8, Error> {
        crate::mixer::get_global(&self.guest(), global)
    }

    /// Switch a global toggle on or off.
    pub fn toggle_mixer_global(&mut self, global: l6max::MixerGlobal) -> Result<(), Error> {
        let parameter = crate::mixer::Parameter::Global(global);
        let on = crate::mixer::value(&self.guest(), parameter)? != 0;
        crate::mixer::set(&mut self.guest(), parameter, u8::from(!on))
    }

    /// Channel `channel`'s linear gain to the main mix: its fader, or
    /// nothing while muted.
    pub fn fader_gain(&mut self, channel: usize) -> Result<f32, Error> {
        use crate::mixer::{Parameter, value};
        let guest = self.guest();
        if value(&guest, Parameter::Channel(MixerSetting::Mute, channel))? != 0 {
            return Ok(0.0);
        }
        let level = value(&guest, Parameter::Channel(MixerSetting::Level, channel))?;
        Ok(crate::mix::channel_gain(channel, level as u8))
    }

    /// The audio task's EQ stage takes channel 1's HIGH shelf.
    pub fn publish_eq(&mut self) -> Result<(), Error> {
        use crate::mixer::{Parameter, value};
        let model = self.state().model;
        let high = match model {
            // Channel 1's record, group HIGH.
            l6fw::Model::L6 => crate::l6_mixer::get(&self.guest(), 0, 0)?,
            l6fw::Model::L6max => value(&self.guest(), Parameter::Channel(MixerSetting::High, 0))?,
        };
        let bytes: Vec<u8> = crate::eq::high_shelf(high)
            .iter()
            .flat_map(|c| c.to_le_bytes())
            .collect();
        self.guest().write(sym!(model, dsp_eq_coefficients), &bytes)
    }

    /// Press EFX TYPE: the next effect type.
    pub fn next_effect(&mut self) -> Result<(), Error> {
        let stored = u32::from(self.guest().u8(l6max::mixer_efx_type)?);
        let next = (stored + 1) % u32::from(l6max::MIXER_EFX_POSITIONS);
        self.call_site("mixer_set_efx_type", &[0, next]).map(|_| ())
    }

    /// One audio block's effect stage: the stream wrapper publishes the
    /// effect callback, which processes `send`, the mixed effect send, in
    /// place. A stock effect leaves the send as it is.
    /// The live mixer's block. Payloads hooking its entry see the strips'
    /// pre-fader input, `strips`; those hooking the AINR veneer may change
    /// the output planes in place, which start silent here. Returns what
    /// they leave in the output planes, left and right, at full scale 1.0;
    /// none when no payload hooks either.
    pub fn live_mixer_block(
        &mut self,
        strips: &[[f32; l6max::DSP_EFFECT_BLOCK_FRAMES]; l6max::DSP_LIVE_INPUT_PLANES],
    ) -> Result<Option<[[f32; l6max::DSP_EFFECT_BLOCK_FRAMES]; 2]>, Error> {
        const FRAMES: usize = l6max::DSP_EFFECT_BLOCK_FRAMES;
        const SCALE: f32 = l6max::DSP_NATIVE_FULL_SCALE;
        if services::head(&self.core, "dsp_live_frame_mixer").is_none()
            && services::head(&self.core, "dsp_live_ainr_veneer").is_none()
        {
            return Ok(None);
        }
        let input: Vec<u8> = strips
            .iter()
            .flatten()
            .flat_map(|sample| (sample * SCALE).to_le_bytes())
            .collect();
        self.guest().write(l6max::dsp_live_input_planes, &input)?;
        self.call_site("dsp_live_frame_mixer", &[])?;
        let planes = l6max::dsp_live_ainr_planes;
        self.guest().fill(planes, 2 * FRAMES * 4, 0)?;
        for plane in 0..2u32 {
            let at = planes + plane * FRAMES as u32 * 4;
            self.call_site("dsp_live_ainr_veneer", &[at, at, plane])?;
        }
        let guest = self.guest();
        let bytes = guest.bytes(planes, 2 * FRAMES * 4)?;
        let mut output = [[0.0; FRAMES]; 2];
        for (index, chunk) in bytes.chunks_exact(4).enumerate() {
            let sample = f32::from_le_bytes(chunk.try_into().unwrap());
            output[index / FRAMES][index % FRAMES] = sample / SCALE;
        }
        Ok(Some(output))
    }

    pub fn effect_block(
        &mut self,
        send: &[(f32, f32); l6max::DSP_EFFECT_BLOCK_FRAMES],
    ) -> Result<(), Error> {
        const FRAMES: u32 = l6max::DSP_EFFECT_BLOCK_FRAMES as u32;
        self.call_site("dsp_stream_callback", &[])?;
        let callback = self.guest().u32(l6max::dsp_active_effect_callback)?;
        if !self.is_payload_code(callback) {
            return Ok(());
        }
        // The descriptor, the control link and target, the control source
        // and the planar buffer, in the scratch area.
        let descriptor_len = 36;
        let len = descriptor_len + 8 + 4 * FRAMES + 8 * FRAMES;
        let descriptor = services::scratch_push(&mut self.core.state, len)?;
        let link = descriptor + descriptor_len;
        let target = link + 4;
        let source = target + 4;
        let buffer = source + 4 * FRAMES;
        let result = (|| {
            let mut guest = self.guest();
            guest.fill(descriptor, len as usize, 0)?;
            guest.set_u32(
                descriptor + core::mem::offset_of!(l6max::EffectDescriptor, buffer) as u32,
                buffer,
            )?;
            guest.set_u32(
                descriptor + core::mem::offset_of!(l6max::EffectDescriptor, control_link) as u32,
                link,
            )?;
            guest.set_u32(
                descriptor + core::mem::offset_of!(l6max::EffectDescriptor, control_source) as u32,
                source,
            )?;
            guest.set_u32(link, target)?;
            for (frame, (left, right)) in send.iter().enumerate() {
                let frame = frame as u32;
                guest.write(buffer + 4 * frame, &left.to_le_bytes())?;
                guest.write(buffer + 4 * (frame + FRAMES), &right.to_le_bytes())?;
            }
            self.call_code(callback, &[0, descriptor]).map(|_| ())
        })();
        self.core.state.scratch_used -= len;
        result
    }

    /// The recorder home screen becomes the current window, as at the end
    /// of startup; a device that needs setup goes on to the Date/Time
    /// editor.
    pub fn show_home(&mut self) -> Result<(), Error> {
        self.guest()
            .set_u32(l6max::current_window, l6max::gui_recorder_window)?;
        if self.update_dialog.is_some() {
            self.push_window(l6max::gui_update_dialog_window)?;
        } else if self
            .state()
            .persistent
            .setup_required()
            .map_err(Error::Image)?
        {
            self.push_window(l6max::gui_date_time_window)?;
        }
        Ok(())
    }

    pub fn current_window(&mut self) -> Result<u32, Error> {
        self.guest().u32(l6max::current_window)
    }

    /// Run `body` on guest memory and the GUI.
    fn with_gui<T>(
        &mut self,
        body: impl FnOnce(&mut Guest, &mut crate::gui::Gui) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let (mut guest, state) = self.core.parts();
        body(&mut guest, &mut state.gui)
    }

    /// Make `window` the current window: the current one leaves, then
    /// `window` enters. A payload's window records the one it replaced.
    pub fn push_window(&mut self, window: u32) -> Result<(), Error> {
        let old = self.current_window()?;
        match old {
            l6max::gui_recorder_window => self.with_gui(|guest, gui| {
                for part in RECORDER_PARTS {
                    match part {
                        Part::Background(background) => gui.clear_background(guest, background)?,
                        Part::Text(widget) => gui.clear_widget(guest, widget)?,
                    }
                }
                Ok(())
            })?,
            l6max::gui_main_menu_window => {
                self.with_gui(|guest, gui| crate::menu::clear(guest, gui))?
            }
            l6max::gui_date_time_window => self.with_gui(crate::setup::clear_date_editor)?,
            l6max::gui_sound_assign_window => {
                self.with_gui(|guest, gui| crate::sound_assign::Chooser::leave(guest, gui))?
            }
            l6max::gui_update_dialog_window => {
                self.with_gui(|guest, gui| crate::update::Dialog::leave(guest, gui))?
            }
            l6max::gui_firmware_info_window => {
                self.with_gui(|guest, gui| crate::firmware_info::Info::leave(guest, gui))?
            }
            l6max::gui_usb_transfer_window => {
                self.usb_transfer_opened_ms = None;
                self.with_gui(|guest, gui| {
                    gui.clear_background(guest, l6max::BackgroundId::USB_TRANSFER)?;
                    gui.clear_background(guest, l6max::BackgroundId::MENU_TITLE_BAND)?;
                    gui.clear_widget(guest, l6max::WidgetId::MENU_TITLE)
                })?
            }
            0 => {}
            record => {
                let leave = self
                    .guest()
                    .u32(record + (core::mem::offset_of!(l6max::Window, leave) as u32))?;
                self.call_window(leave, &[])?;
            }
        }
        if !STOCK_WINDOWS.contains(&window) {
            self.guest().set_u32(
                window + (core::mem::offset_of!(l6max::Window, previous) as u32),
                old,
            )?;
        }
        self.guest().set_u32(l6max::current_window, window)?;
        match window {
            l6max::gui_recorder_window => self.update_recorder(|_| {}),
            l6max::gui_main_menu_window => self.call_site("menu_window_enter", &[]).map(|_| ()),
            l6max::gui_date_time_window => {
                let time = self.state().persistent.rtc.calendar();
                let editor = crate::setup::DateEditor::new(time);
                self.state_mut().date_editor = editor;
                self.with_gui(|guest, gui| {
                    crate::setup::draw_date_editor(guest, gui, &editor, true)
                })
            }
            l6max::gui_sound_assign_window => {
                let chooser = self
                    .sound_assign
                    .clone()
                    .expect("the chooser opens with its list");
                self.with_gui(|guest, gui| chooser.enter(guest, gui))
            }
            l6max::gui_update_dialog_window => {
                let dialog = self
                    .update_dialog
                    .clone()
                    .expect("the dialog opens with its offer");
                self.with_gui(|guest, gui| dialog.enter(guest, gui))
            }
            l6max::gui_update_progress_window => self.with_gui(crate::update::enter_progress),
            l6max::gui_firmware_info_window => {
                let persistent = &self.state().persistent;
                let info = crate::firmware_info::Info::read(
                    &persistent.nor,
                    persistent.panel_flash.as_deref(),
                );
                self.with_gui(|guest, gui| info.enter(guest, gui))
            }
            l6max::gui_usb_transfer_window => self.with_gui(|guest, gui| {
                gui.draw_background(guest, l6max::BackgroundId::USB_TRANSFER)?;
                gui.draw_background(guest, l6max::BackgroundId::MENU_TITLE_BAND)?;
                crate::gui::set_widget_resource(
                    guest,
                    l6max::WidgetId::MENU_TITLE,
                    l6max::TextId::USB_FILE_TRANSFER,
                )?;
                gui.draw_widget(guest, l6max::WidgetId::MENU_TITLE)?;
                gui.publish(guest)
            }),
            record => {
                let enter = self
                    .guest()
                    .u32(record + (core::mem::offset_of!(l6max::Window, enter) as u32))?;
                self.call_window(enter, &[]).map(|_| ())
            }
        }
    }

    /// Call a window callback a payload supplied.
    fn call_window(&mut self, callback: u32, args: &[u32]) -> Result<Option<u32>, Error> {
        if !self.is_payload_code(callback) {
            return Err(Error::Unsupported {
                service: format!("a window callback at {callback:#010x}"),
                payload: "the GUI".into(),
            });
        }
        self.call_code(callback, args).map(Some)
    }

    /// Run the payload tasks that are ready, as the scheduler would.
    pub fn run_tasks(&mut self) -> Result<(), Error> {
        crate::tasks::run(&mut self.core)?;
        self.flush_windows()
    }

    /// When a blocked task next times out.
    pub fn next_task_deadline(&self) -> Option<u64> {
        crate::tasks::next_deadline(self.state())
    }

    /// Push the windows payloads asked for, in order.
    pub fn flush_windows(&mut self) -> Result<(), Error> {
        loop {
            let pending = std::mem::take(&mut self.state_mut().windows);
            if pending.is_empty() {
                return Ok(());
            }
            for window in pending {
                self.push_window(window)?;
            }
        }
    }

    /// The user presses recorder function key `key`, 1 to 4: Menu, Up,
    /// Down and Enter in the menu.
    pub fn press_function(&mut self, key: u32) -> Result<(), Error> {
        let result = match self.current_window()? {
            l6max::gui_recorder_window if key == 1 => {
                crate::menu::enter(&mut self.guest(), 0, 0, l6max::menu_node_main)?;
                self.push_window(l6max::gui_main_menu_window)
            }
            l6max::gui_date_time_window => self.date_key(key),
            l6max::gui_sound_assign_window => self.sound_assign_key(key),
            l6max::gui_update_dialog_window => self.update_key(key),
            // Only restarting leaves "Please restart.".
            l6max::gui_update_progress_window => Ok(()),
            // MENU returns to the System menu; Firmware Update from here
            // has not been observed.
            l6max::gui_firmware_info_window if key == 1 => {
                self.push_window(l6max::gui_main_menu_window)
            }
            l6max::gui_firmware_info_window if key == 4 => Err(Error::Unsupported {
                service: "System > Firmware > Firmware Update".into(),
                payload: "the menu".into(),
            }),
            l6max::gui_firmware_info_window => Ok(()),
            l6max::gui_usb_transfer_window => Err(Error::Unsupported {
                service: "leaving USB File Transfer".into(),
                payload: "the menu".into(),
            }),
            l6max::gui_main_menu_window
                if key == 4
                    && crate::menu::context(&self.guest())? == l6max::MenuContext::FIRST_BOOT.0 =>
            {
                self.battery_type_chosen()
            }
            l6max::gui_main_menu_window => self.menu_command(match key {
                1 => l6max::MenuCommand::Back as u32,
                2 => l6max::MenuCommand::Up as u32,
                3 => l6max::MenuCommand::Down as u32,
                _ => l6max::MenuCommand::Confirm as u32,
            }),
            // Up and Down do nothing on the recorder screen. Enter undoes,
            // and the HLE keeps no undo history.
            l6max::gui_recorder_window if key == 2 || key == 3 => Ok(()),
            l6max::gui_recorder_window => self.notify(l6max::NotificationId::NO_UNDO_HISTORY),
            record => {
                let buttons = self
                    .guest()
                    .u32(record + (core::mem::offset_of!(l6max::Window, buttons) as u32))?;
                let slot = l6max::WINDOW_BUTTON_FUNCTION_1 as u32 + key - 1;
                let button = self.guest().u32(buttons + slot * 4)?;
                self.call_window(button, &[l6max::WINDOW_BUTTON_PRESSED, 0, 0])
                    .map(|_| ())
            }
        };
        result?;
        self.flush_windows()
    }

    /// A recorder key in the Sound Assign chooser.
    fn sound_assign_key(&mut self, key: u32) -> Result<(), Error> {
        let mut chooser = self.sound_assign.clone().expect("the chooser shows");
        match key {
            2 | 3 => {
                if key == 2 {
                    chooser.up()
                } else {
                    chooser.down()
                }
                self.sound_assign = Some(chooser.clone());
                self.with_gui(|guest, gui| chooser.draw(guest, gui))
            }
            4 => {
                let path = chooser
                    .chosen()
                    .map(|name| format!("{}\\{name}", crate::sound_assign::folder(chooser.pad)));
                crate::sound_assign::assign(&mut self.guest(), chooser.pad, path.as_deref())?;
                self.state_mut().pad_assignment = Some((chooser.pad, path));
                self.push_window(l6max::gui_main_menu_window)
            }
            _ => self.push_window(l6max::gui_main_menu_window),
        }
    }

    /// A recorder key in the Firmware Update dialog.
    fn update_key(&mut self, key: u32) -> Result<(), Error> {
        let mut dialog = self.update_dialog.clone().expect("the dialog shows");
        match key {
            2 | 3 => {
                dialog.toggle();
                self.update_dialog = Some(dialog.clone());
                self.with_gui(|guest, gui| dialog.draw(guest, gui))
            }
            4 if dialog.cursor == 0 => {
                self.update_requested = true;
                self.push_window(l6max::gui_update_progress_window)
            }
            // Cancel has not been observed; it is taken to go on with
            // startup as without the package.
            4 => {
                self.update_dialog = None;
                self.push_window(l6max::gui_recorder_window)?;
                if self
                    .state()
                    .persistent
                    .setup_required()
                    .map_err(Error::Image)?
                {
                    self.push_window(l6max::gui_date_time_window)?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Offer a firmware update when startup finishes, from `installed` to
    /// `offered`, four-digit versions.
    pub fn offer_update(&mut self, installed: [u8; 4], offered: [u8; 4]) {
        self.update_dialog = Some(crate::update::Dialog::new(installed, offered));
    }

    /// Whether Execute chose to install the offered update.
    pub fn update_requested(&self) -> bool {
        self.update_requested
    }

    /// The pad assignment the chooser made, once: the pad and its file
    /// below `A:\`, `\`-separated.
    pub fn take_pad_assignment(&mut self) -> Option<(usize, Option<String>)> {
        self.state_mut().pad_assignment.take()
    }

    /// Run a menu controller command on the active node.
    fn menu_command(&mut self, command: u32) -> Result<(), Error> {
        use l6max::MenuCommand;
        match command {
            command if command == MenuCommand::Down as u32 => self.with_gui(|guest, gui| {
                crate::menu::down(guest)?;
                crate::menu::draw(guest, gui, crate::menu::Title::Keep)
            }),
            command if command == MenuCommand::Up as u32 => self.with_gui(|guest, gui| {
                crate::menu::up(guest)?;
                crate::menu::draw(guest, gui, crate::menu::Title::Keep)
            }),
            command if command == MenuCommand::Back as u32 => {
                let view = crate::menu::view(&self.guest())?;
                if view.depth == 0 {
                    return self.push_window(l6max::gui_recorder_window);
                }
                let parent = crate::menu::stack_node(&self.guest(), view.depth - 1)?;
                let context = crate::menu::context(&self.guest())?;
                self.with_gui(|guest, gui| {
                    crate::menu::enter(guest, context, view.depth - 1, parent)?;
                    crate::menu::draw(guest, gui, crate::menu::Title::Change)
                })
            }
            _ => {
                let view = crate::menu::view(&self.guest())?;
                if view.count == 0 {
                    return Ok(());
                }
                let entry = view.entry(&self.guest(), view.cursor())?;
                let action = self
                    .guest()
                    .u32(entry + core::mem::offset_of!(l6max::MenuNode, action) as u32)?;
                // An option becomes the selection, then its action runs.
                if view.choice {
                    crate::menu::select(&mut self.guest())?;
                    self.run_menu_action(action, entry)?;
                    return self.with_gui(|guest, gui| {
                        crate::menu::draw(guest, gui, crate::menu::Title::Change)
                    });
                }
                // Other entries' actions find the cursor in the node's
                // selection too, as the looper's sections read it.
                crate::menu::select(&mut self.guest())?;
                let redraw = self.run_menu_action(action, entry)?;
                // An action returning 1, as the submenu action does, has
                // the controller draw the active node whole.
                if redraw == 1 {
                    self.with_gui(|guest, gui| {
                        crate::menu::draw(guest, gui, crate::menu::Title::Change)
                    })?;
                }
                Ok(())
            }
        }
    }

    /// Stock USB setup publishes its audio clock-rate list, which lives in
    /// .bss, then starts the device: rate-44k1hz+usb-host finds the list
    /// there in QEMU and allocates its converter. It runs at 48 kHz, its
    /// only rate. A mode change starts it again.
    fn start_usb(&mut self) -> Result<(), Error> {
        let model = self.state().model;
        let mut guest = self.guest();
        let stock_rates = crate::sym!(model, usb_audio_stock_rates);
        guest.set_u32(stock_rates, USB_AUDIO_STOCK_HZ)?;
        guest.set_u32(
            crate::sym!(model, usb_audio_clock_current_hz),
            USB_AUDIO_STOCK_HZ,
        )?;
        guest.set_u32(crate::sym!(model, usb_audio_rate_hz), USB_AUDIO_STOCK_HZ)?;
        let rates = crate::sym!(model, usb_audio_clock_rates);
        guest.set_u32(rates, 1)?;
        guest.set_u32(rates + 4, stock_rates)?;
        self.offset_point("usb_start_initializer", 6)
    }

    /// Start the USB device again once a mode change's restart is due.
    pub fn finish_usb_restart(&mut self) -> Result<(), Error> {
        let now = self.state().now_ms;
        let usb = &mut self.state_mut().usb_audio;
        if usb.restart_at_ms.is_some_and(|at| now >= at) {
            usb.restart_at_ms = None;
            self.start_usb()?;
        }
        Ok(())
    }

    /// Whether the USB device is stopped for a mode change.
    pub fn usb_restarting(&self) -> bool {
        self.state().usb_audio.restart_at_ms.is_some()
    }

    pub fn usb_stereo_mix(&self) -> bool {
        self.state().usb_audio.stereo_mix
    }

    pub fn usb_audio(&mut self) -> &mut crate::usb_audio::UsbAudio {
        &mut self.state_mut().usb_audio
    }

    /// The clock's rates, as GET RANGE reports them: their count, then
    /// each as a range of one.
    pub fn usb_clock_range(&mut self) -> Result<Vec<u8>, Error> {
        let rates = self.usb_clock_rates()?;
        let mut range = (rates.len() as u16).to_le_bytes().to_vec();
        for rate in rates {
            for word in [rate, rate, 0] {
                range.extend_from_slice(&word.to_le_bytes());
            }
        }
        Ok(range)
    }

    /// The rates `usb_audio_clock_rates` lists.
    fn usb_clock_rates(&mut self) -> Result<Vec<u32>, Error> {
        const MOST: u32 = 16;
        let rates = sym!(self.state().model, usb_audio_clock_rates);
        let guest = self.guest();
        let count = guest.u32(rates)?;
        let list = guest.u32(rates + 4)?;
        (0..count.min(MOST))
            .map(|index| guest.u32(list + 4 * index))
            .collect()
    }

    pub fn usb_clock_current(&mut self) -> Result<u32, Error> {
        let current = sym!(self.state().model, usb_audio_clock_current_hz);
        self.guest().u32(current)
    }

    /// SET CUR: a listed rate, while the streaming interfaces are idle,
    /// becomes the clock's and the stream's. What stock does with any
    /// other request is not observed; the HLE stalls it.
    pub fn usb_clock_select(&mut self, hz: u32) -> Result<bool, Error> {
        if !self.usb_clock_rates()?.contains(&hz) || !self.state().usb_audio.idle() {
            return Ok(false);
        }
        let model = self.state().model;
        let mut guest = self.guest();
        guest.set_u32(sym!(model, usb_audio_clock_current_hz), hz)?;
        guest.set_u32(sym!(model, usb_audio_rate_hz), hz)?;
        Ok(true)
    }

    pub fn usb_rate(&mut self) -> Result<u32, Error> {
        let rate = sym!(self.state().model, usb_audio_rate_hz);
        self.guest().u32(rate)
    }

    /// One mixer block's USB playback: `usb_playback_to_mixer` fills four
    /// lanes per frame, or leaves them silent while its ring fills.
    pub fn usb_playback_block(
        &mut self,
    ) -> Result<Vec<[f32; crate::usb_audio::PLAYBACK_LANES]>, Error> {
        use crate::usb_audio::PLAYBACK_LANES;
        const FRAMES: usize = l6max::DSP_EFFECT_BLOCK_FRAMES;
        let len = (FRAMES * PLAYBACK_LANES * 4) as u32;
        let buffer = services::scratch_push(&mut self.core.state, len)?;
        let result = (|| {
            self.guest().fill(buffer, len as usize, 0)?;
            self.call_site("usb_playback_to_mixer", &[buffer, FRAMES as u32])?;
            let guest = self.guest();
            let bytes = guest.bytes(buffer, len as usize)?;
            Ok(bytes
                .chunks_exact(PLAYBACK_LANES * 4)
                .map(|frame| {
                    let mut lanes = [0.0; PLAYBACK_LANES];
                    for (lane, sample) in lanes.iter_mut().zip(frame.chunks_exact(4)) {
                        *lane = f32::from_le_bytes(sample.try_into().unwrap());
                    }
                    lanes
                })
                .collect())
        })();
        self.core.state.scratch_used -= len;
        result
    }

    /// One mixer block's lanes go to `usb_capture_from_mixer`.
    pub fn usb_capture_block(
        &mut self,
        frames: &[[f32; crate::usb_audio::CAPTURE_LANES]],
    ) -> Result<(), Error> {
        let width = self.state().usb_audio.capture_lanes();
        let bytes: Vec<u8> = frames
            .iter()
            .flat_map(|lanes| &lanes[..width])
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let len = bytes.len() as u32;
        let buffer = services::scratch_push(&mut self.core.state, len)?;
        let result = (|| {
            self.guest().write(buffer, &bytes)?;
            self.call_site("usb_capture_from_mixer", &[buffer, frames.len() as u32])
                .map(|_| ())
        })();
        self.core.state.scratch_used -= len;
        result
    }

    /// Run menu action `action` of entry `entry`, under the cursor; its
    /// result, 1 to have the controller draw the active node whole.
    fn run_menu_action(&mut self, action: u32, entry: u32) -> Result<u32, Error> {
        match action {
            0 => Ok(0),
            _ if action == l6max::menu_action_none | 1 => Ok(0),
            _ if action == l6max::menu_open_submenu | 1 => self.call_site("menu_open_submenu", &[]),
            _ if action == l6max::menu_display_brightness_open | 1 => {
                let brightness = self.guest().u8(l6max::cfg_display_brightness)?;
                let selected = entry + core::mem::offset_of!(l6max::MenuNode, selected) as u32;
                self.guest()
                    .write(selected, &u16::from(brightness).to_le_bytes())?;
                self.call_site("menu_open_submenu", &[])
            }
            _ if action == l6max::menu_quick_bounce | 1
                || action == l6max::menu_real_time_bounce | 1 =>
            {
                self.bounce_request = Some(action == l6max::menu_real_time_bounce | 1);
                self.push_window(l6max::gui_recorder_window)?;
                Ok(0)
            }
            _ if action == l6max::menu_sound_pad_assign | 1 => {
                // The menu shows this pad selected when it returns.
                let pad = usize::from(crate::menu::select(&mut self.guest())?.cursor());
                let files = self
                    .state()
                    .files
                    .card
                    .as_ref()
                    .map(|card| card.wavs_in(&crate::sound_assign::folder(pad)))
                    .unwrap_or_default();
                self.sound_assign = Some(crate::sound_assign::Chooser::new(pad, files)?);
                self.push_window(l6max::gui_sound_assign_window)?;
                Ok(0)
            }
            _ if action == l6max::menu_usb_file_transfer | 1 => {
                self.notify(l6max::NotificationId::USB_TRANSFER_OPENED)?;
                self.push_window(l6max::gui_usb_transfer_window)?;
                self.usb_transfer_opened_ms = Some(self.state().now_ms);
                Ok(0)
            }
            _ if action == l6max::menu_usb_audio_mode_open | 1 => {
                let option = u16::from(!self.state().usb_audio.stereo_mix);
                let selected = entry + core::mem::offset_of!(l6max::MenuNode, selected) as u32;
                self.guest().write(selected, &option.to_le_bytes())?;
                self.call_site("menu_open_submenu", &[])
            }
            _ if action == l6max::menu_usb_audio_mode_choose | 1 => {
                let stereo_mix = crate::menu::view(&self.guest())?.cursor() == 0;
                let now = self.state().now_ms;
                if let Some(reply) = self.state_mut().usb_audio.set_mode(stereo_mix, now) {
                    self.state_mut().usb_replies.push(reply);
                }
                Ok(0)
            }
            _ if action == l6max::menu_firmware_info | 1 => {
                self.push_window(l6max::gui_firmware_info_window)?;
                Ok(0)
            }
            _ if action == l6max::menu_display_brightness_choose | 1 => {
                let brightness = crate::menu::view(&self.guest())?.cursor() as u8;
                self.guest()
                    .write(l6max::cfg_display_brightness, &[brightness])?;
                Ok(0)
            }
            _ => Ok(self.call_window(action, &[])?.unwrap_or(0)),
        }
    }

    /// BOUNCE on the recorder screen opens the Bounce menu.
    pub fn open_bounce_menu(&mut self) -> Result<(), Error> {
        if self.current_window()? != l6max::gui_recorder_window {
            return Ok(());
        }
        crate::menu::enter(
            &mut self.guest(),
            l6max::MenuContext::BOUNCE.0,
            0,
            l6max::menu_node_bounce,
        )?;
        self.push_window(l6max::gui_main_menu_window)
    }

    fn parts(&mut self) -> (Guest<'_>, &mut State) {
        self.core.parts()
    }

    /// The bounce a Bounce menu action asked for, once: real time when true.
    pub fn take_bounce_request(&mut self) -> Option<bool> {
        self.bounce_request.take()
    }

    /// A TAP press reaches `l6max_tap_press_handler`, whose stock body
    /// sets Delay's or Echo's TIME, or starts the first EFX position's lamp
    /// pattern.
    pub fn press_tap(&mut self) -> Result<(), Error> {
        self.call_site("l6max_tap_press_handler", &[]).map(|_| ())
    }

    /// A short Scene press: an empty scene recalls nothing. Recalling a
    /// saved one is not modelled.
    pub fn press_scene(&mut self, scene: usize) -> Result<(), Error> {
        let saved = self
            .state()
            .persistent
            .get("saved_scenes")
            .map_err(Error::Image)?;
        if saved & (1 << scene) == 0 {
            return Ok(());
        }
        Err(Error::Unsupported {
            service: format!("recalling saved scene {scene}"),
            payload: "the mixer".into(),
        })
    }

    /// Trace lines since the last call.
    pub fn take_trace(&mut self) -> Vec<String> {
        std::mem::take(&mut self.state_mut().trace)
    }

    /// The LEDs payloads have set.
    pub fn payload_leds(&self) -> [Option<bool>; crate::panel::LEDS] {
        self.state().leds
    }

    /// Stock shutdown starts: the settings are saved.
    pub fn shutdown_save(&mut self) -> Result<(), Error> {
        self.call_site("cfg_request_save", &[]).map(|_| ())
    }

    /// Whether a notification shows.
    pub fn notification_shows(&self) -> bool {
        self.state().notification.is_some()
    }

    /// The periodic autosave event reaches the UI task.
    pub fn autosave(&mut self) -> Result<(), Error> {
        self.call_site("cfg_autosave", &[]).map(|_| ())
    }

    /// Show the mixer on the panel's rings, as startup does once it is ready.
    pub fn show_mixer(&mut self) -> Result<(), Error> {
        self.stock(services::mixer::refresh_rings)
    }

    /// The mixer's lamps: each ring's segments and each channel's MUTE.
    pub fn mixer_lamps(&mut self) -> Result<MixerLamps, Error> {
        let rings = self
            .state()
            .panel
            .rings
            .map(|(pattern, position)| crate::mixer::pattern_ring(pattern, position));
        let guest = self.guest();
        let mut mutes = [false; l6max::MIXER_CHANNELS];
        for (channel, muted) in mutes.iter_mut().enumerate() {
            let parameter = crate::mixer::Parameter::Channel(MixerSetting::Mute, channel);
            *muted = crate::mixer::value(&guest, parameter)? != 0;
        }
        Ok(MixerLamps {
            rings,
            mutes,
            mode: self.state().panel.mode,
        })
    }

    pub fn state(&self) -> &State {
        &self.core.state
    }

    pub fn state_mut(&mut self) -> &mut State {
        &mut self.core.state
    }

    /// Call the payload function at a code address, as stock code calls a
    /// callback a payload registered.
    /// Call payload code at `address` with word arguments: its r0.
    pub fn call_code(&mut self, address: u32, args: &[u32]) -> Result<u32, Error> {
        exec::call(&mut self.core, address, args)
    }

    /// Whether `address` is a payload function's, not stock code's or null.
    fn is_payload_code(&self, address: u32) -> bool {
        address != 0 && !exec::is_stock_code(self.core.state.model, address)
    }

    /// The identity records of the loaded payloads: static ones in placement
    /// order, then the card modules the Patch loader published.
    fn identity_records(&mut self) -> Result<Vec<u32>, Error> {
        use patch_abi::registry;
        let mut records: Vec<u32> = self.units.iter().map(|(_, _, record)| *record).collect();
        let (pointer, stock) = match self.state().model {
            l6fw::Model::L6 => (registry::L6_POINTER, registry::L6_POINTER_STOCK),
            l6fw::Model::L6max => (registry::L6MAX_POINTER, registry::L6MAX_POINTER_STOCK),
        };
        let guest = self.guest();
        let base = guest.u32(pointer)?;
        if base == stock || guest.u32(base)? != registry::MAGIC {
            return Ok(records);
        }
        let count = guest.u32(base + registry::MODULE_COUNT_OFFSET)?;
        for index in 0..count.min(registry::MAX_MODULES) {
            let entry =
                base + registry::MODULE_TABLE_OFFSET + index * registry::MODULE_TABLE_ENTRY_LEN;
            let module = guest.u32(entry)?;
            if guest.u32(module)? == crate::PATCH_INFO_MAGIC {
                records.push(module);
            }
        }
        Ok(records)
    }

    /// The action of the patch menu item titled `title`, from the identity
    /// records menu-loader reads.
    fn menu_action(&mut self, title: &str) -> Result<u32, Error> {
        let records = self.identity_records()?;
        let guest = self.guest();
        let mut found = Vec::new();
        for record in records {
            let (groups, count) = (guest.u32(record + 16)?, guest.u32(record + 12)?);
            for group in 0..count {
                let (items, items_count) = (
                    guest.u32(groups + group * 8)?,
                    guest.u32(groups + group * 8 + 4)?,
                );
                for item in 0..items_count {
                    let item = items + item * MENU_ITEM_LEN;
                    if guest.text(item + 4, (MENU_TITLE_LEN + 1) as usize)? == title {
                        found.push(guest.u32(item + 4 + MENU_TITLE_LEN + 1)?);
                    }
                }
            }
        }
        match found.as_slice() {
            [action] if *action != 0 => Ok(*action),
            [_] => Err(Error::Payload(format!("menu item {title:?} has no action"))),
            [] => Err(Error::Payload(format!(
                "no loaded patch has a menu item {title:?}"
            ))),
            _ => Err(Error::Payload(format!(
                "several menu items are titled {title:?}"
            ))),
        }
    }
}

/// Windows the HLE draws itself; a payload's window draws through its
/// callbacks.
pub const STOCK_WINDOWS: [u32; 8] = [
    l6max::gui_recorder_window,
    l6max::gui_main_menu_window,
    l6max::gui_date_time_window,
    l6max::gui_sound_assign_window,
    l6max::gui_update_dialog_window,
    l6max::gui_update_progress_window,
    l6max::gui_firmware_info_window,
    l6max::gui_usb_transfer_window,
];
/// The USB audio interface's stock rate.
const USB_AUDIO_STOCK_HZ: u32 = 48_000;

/// `MenuItem`: parent, a NUL-terminated title, action and requirements.
const MENU_TITLE_LEN: u32 = 23;
const MENU_ITEM_LEN: u32 = 4 + MENU_TITLE_LEN + 1 + 4 + 4;

/// Show notification `message`, or queue it while another shows.
pub(crate) fn notification_show(
    guest: &mut Guest,
    state: &mut State,
    message: u16,
) -> Result<(), Error> {
    if let Some(showing) = &state.notification {
        // A message already showing or waiting is not shown again: in QEMU
        // a USB host that connects twice while the firmware also shows
        // "USB host connected" leaves one notification through the queue.
        if showing.message == message || state.notification_queue.contains(&message) {
            return Ok(());
        }
        if state.notification_queue.len() == l6max::GUI_NOTIFICATION_QUEUE_LEN {
            return Err(Error::Unsupported {
                service: format!("notification {message} with the queue full"),
                payload: "the GUI".into(),
            });
        }
        state.notification_queue.push_back(message);
        return Ok(());
    }
    crate::setup::show_notification(
        guest,
        &mut state.gui,
        l6max::NotificationId(u32::from(message)),
    )?;
    state.notification = Some(crate::setup::Notification::new(message));
    Ok(())
}

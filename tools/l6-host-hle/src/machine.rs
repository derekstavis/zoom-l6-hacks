//! One emulated L6max: guest memory, the heap, and the payload instances that
//! share them.

use crate::Bundle;
use crate::bundle::CardModule;
use crate::heap::{Heap, Owner};
use crate::memory::{self, Guest};
use crate::screens::Recorder;
use crate::services::boot::{self, Point};
use crate::services::fs::{Card, Files};
use crate::services::midi;
use crate::services::rtos::Semaphore;
use crate::services::{self, Call, EntryHook};
use crate::tasks::Task;
use crate::{Error, startup};
use firmware_api::l6max::{self, MIXER_ENCODER_MODES, MixerSetting};
use std::collections::{BTreeMap, BTreeSet};
use wasmtime::{
    AsContextMut, Caller, Engine, Extern, Func, FuncType, Instance, Memory, MemoryType, Module,
    Ref, RefType, Store, StoreContextMut, Table, TableType, Val,
};

/// The shared function table: `patch-compile` links module slot `n`'s
/// functions from `TABLE_BASE + n * TABLE_SLOT`.
use patch_compile::hle::{TABLE_BASE, TABLE_SIZE, TABLE_SLOT};

/// Machine state the firmware services read and change.
pub struct State {
    /// Lines for the machine's trace log, in QEMU's wording, not yet
    /// written.
    pub trace: Vec<String>,
    pub heap: Heap,
    pub critical_nesting: u32,
    pub semaphores: Vec<Semaphore>,
    pub tasks: Vec<crate::tasks::Task>,
    /// The task running now, if any.
    pub(crate) current_task: Option<usize>,
    /// Payload modules built to suspend tasks.
    pub(crate) contexts: crate::tasks::Contexts,
    /// Firmware service calls in progress.
    pub(crate) service_depth: u32,
    /// The shared function table.
    pub(crate) table: Option<Table>,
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
    /// The patched image's continuation of each dispatched stock function.
    pub(crate) continuations: BTreeMap<String, u32>,
    /// The stock function whose next call from a payload is its
    /// continuation (`call_original!`).
    pub(crate) original_next: Option<String>,
    /// UI timers, by slot.
    pub(crate) periodic: BTreeMap<u32, crate::services::ui::Periodic>,
    /// The Record lamp, as payloads set it.
    pub(crate) record_lamp: bool,
    /// A Play/Stop lamp state a payload set since the device last read it.
    pub(crate) play_lamp: Option<bool>,
    /// The memory every payload shares.
    pub(crate) memory: Option<Memory>,
    /// Entry hooks by stock function, in load order: the first runs when the
    /// function is called, and each continues into the next.
    pub(crate) entry_hooks: BTreeMap<String, Vec<EntryHook>>,
    /// Hooks before (`false`) and after (`true`) one call instruction.
    pub(crate) call_hooks: BTreeMap<(u32, bool), Vec<(Func, String)>>,
    /// Offset hooks by site, in load order, to run when a payload calls the
    /// stock function.
    pub(crate) offset_hooks: BTreeMap<String, Vec<(u32, Func, String)>>,
    /// Bytes of the HLE's scratch area in use.
    pub(crate) scratch_used: u32,
    /// Guest time, in milliseconds since power-on.
    pub now_ms: u64,
    pub midi: services::midi::Midi,
    /// The L6 Editor session on USB cable 2.
    pub editor: services::editor::Session,
    /// A pad assignment the Editor sent, until its dialog is answered.
    pub editor_pad_pending: Option<(usize, String)>,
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
}

/// `fs_mount`'s call in startup, where the Patch loader's post hook loads
/// the card's modules, and the drive it mounts.
const STARTUP_MOUNT_CALL: u32 = firmware_api::l6max::startup_fs_mount_call;
const DRIVE_A: i32 = 0x41;

/// A background or a text widget a screen draws.
#[derive(Clone, Copy)]
enum Part {
    Background(u16),
    Text(u16),
}

/// What the recorder screen draws, in the order its window clears it as
/// it leaves.
const RECORDER_PARTS: [Part; 9] = [
    Part::Background(l6max::GUI_BACKGROUND_TITLE_BAND),
    Part::Background(l6max::GUI_BACKGROUND_PROJECT_ICON),
    Part::Text(l6max::GUI_WIDGET_PROJECT_NAME),
    Part::Background(l6max::GUI_BACKGROUND_TRANSPORT),
    Part::Text(l6max::GUI_WIDGET_COUNTER),
    Part::Text(l6max::GUI_WIDGET_REMAINING),
    Part::Background(l6max::GUI_BACKGROUND_PROGRESS_FRAME),
    Part::Background(l6max::GUI_BACKGROUND_PROGRESS),
    Part::Background(l6max::GUI_BACKGROUND_BATTERY),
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
    func: Func,
}

/// What the mixer lights on the panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MixerLamps {
    pub rings: [crate::mixer::Ring; l6max::MIXER_CHANNELS],
    pub mutes: [bool; l6max::MIXER_CHANNELS],
    pub mode: MixerSetting,
}

struct Payload {
    name: String,
    instance: Instance,
}

/// Where a card module's exported static lives in its ARM image and in its
/// twin, which is the copy that runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Alias {
    image: u32,
    twin: u32,
    len: u32,
}

pub struct Machine {
    engine: Engine,
    store: Store<State>,
    memory: Memory,
    table: Table,
    payloads: Vec<Payload>,
    /// Where payloads' `static_buffers!` go.
    workspaces: crate::workspaces::Arena,
    hooks: Vec<Hook>,
    /// wasm builds of SD modules, loaded once the Patch loader publishes the
    /// module they stand in for.
    twins: Vec<(CardModule, Vec<u8>)>,
    /// Each card module's exports, offsets into its ARM image, from the
    /// card build's report, by the module's sorted members.
    image_exports: BTreeMap<String, BTreeMap<String, u32>>,
    /// Hook entries of card modules that only pass the call on, as module
    /// offsets, from the card build's report.
    pass_through_entries: BTreeSet<u32>,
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
    /// The members of each firmware unit's payload, by payload name.
    unit_members: Vec<(String, Vec<String>)>,
    /// Exported statics of loaded twins, by their ARM image address.
    aliases: Vec<Alias>,
    /// The twin's function for each menu action in a card module's ARM
    /// image, which stock code reads from the module's identity record.
    code_aliases: BTreeMap<u32, u32>,
    /// Assembles the MIDI IN jack's messages.
    din: midi::DinParser,
}

const PAGE: u32 = 0x1_0000;

impl Machine {
    /// Set up an L6max as it stands when `main` begins. With a MAIN image,
    /// map it, run its startup copy and check the declarations the HLE runs
    /// without firmware against it. Without one, lay out the stock state from
    /// those declarations.
    pub fn l6max(image: Option<&[u8]>) -> Result<Self, Error> {
        let engine = Engine::default();
        let state = State {
            heap: Heap::l6max(),
            critical_nesting: 0,
            semaphores: Vec::new(),
            tasks: Vec::new(),
            current_task: None,
            ui_events: Default::default(),
            ui_continued: false,
            periodic: BTreeMap::new(),
            continuations: BTreeMap::new(),
            original_next: None,
            record_lamp: false,
            play_lamp: None,
            contexts: Default::default(),
            service_depth: 0,
            table: None,
            windows: Vec::new(),
            notifications: Vec::new(),
            audio_clock_hz: 0,
            busy: None,
            trace: Vec::new(),
            leds: [None; crate::panel::LEDS],
            memory: None,
            entry_hooks: BTreeMap::new(),
            call_hooks: BTreeMap::new(),
            offset_hooks: BTreeMap::new(),
            scratch_used: 0,
            now_ms: 0,
            midi: Default::default(),
            editor: Default::default(),
            editor_pad_pending: None,
            pad_assignment: None,
            card_image: None,
            file_rate: 48_000,
            dsp: Default::default(),
            persistent: crate::settings::Persistent::l6max(None, None).map_err(Error::Image)?,
            date_editor: crate::setup::DateEditor::new(None),
            notification: None,
            notification_queue: Default::default(),
            factory_message_ms: 0,
            panel: Default::default(),
            usb_audio: Default::default(),
            usb_replies: Vec::new(),
            files: Files::default(),
            gui: crate::gui::Gui::default(),
            recorder: crate::screens::Recorder::default(),
        };
        let mut store = Store::new(&engine, state);
        let reserve = |error: wasmtime::Error| {
            Error::Payload(format!("cannot reserve guest memory: {error}"))
        };
        let ty = MemoryType::new(memory::L6MAX_END / PAGE, None).map_err(reserve)?;
        let memory = Memory::new(&mut store, ty).map_err(reserve)?;
        store.data_mut().memory = Some(memory);
        let mut guest = Guest::new(memory.data_mut(&mut store));
        match image {
            Some(image) => {
                startup::load_l6max(image, &mut guest)?;
                let problems = crate::stock::check_l6max(&guest)?;
                if !problems.is_empty() {
                    return Err(Error::Image(format!(
                        "the image disagrees with firmware-api's declarations: {}",
                        problems.join("; ")
                    )));
                }
            }
            None => crate::stock::lay_out_l6max(&mut guest)?,
        }
        crate::mixer::lay_out(&mut guest)?;
        if let Some(image) = image {
            let assets = l6fw::gui_assets::l6max(image).map_err(Error::Image)?;
            store.data_mut().gui.set_assets(assets);
        }
        let ty = TableType::new(RefType::FUNCREF, TABLE_SIZE, Some(TABLE_SIZE)).map_err(reserve)?;
        let table = Table::new(&mut store, ty, Ref::Func(None)).map_err(reserve)?;
        store.data_mut().table = Some(table);
        Ok(Self {
            engine,
            store,
            memory,
            table,
            payloads: Vec::new(),
            workspaces: crate::workspaces::Arena::default(),
            hooks: Vec::new(),
            twins: Vec::new(),
            image_exports: BTreeMap::new(),
            unit_members: Vec::new(),
            pass_through_entries: BTreeSet::new(),
            bounce_request: None,
            setup_finished: false,
            sound_assign: None,
            update_dialog: None,
            update_requested: false,
            usb_transfer_opened_ms: None,
            aliases: Vec::new(),
            code_aliases: BTreeMap::new(),
            din: Default::default(),
        })
    }

    pub fn guest(&mut self) -> Guest<'_> {
        Guest::new(self.memory.data_mut(&mut self.store))
    }

    pub fn heap(&self) -> &Heap {
        &self.store.data().heap
    }

    pub fn hooks(&self) -> &[Hook] {
        &self.hooks
    }

    /// Tasks payloads created. None of them has run.
    pub fn tasks(&self) -> &[Task] {
        &self.store.data().tasks
    }

    /// Run the stock boot: its own allocations, in order, and the payload
    /// hooks at the points between them. The stock code itself does not run.
    pub fn boot(&mut self) -> Result<(), Error> {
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
                Point::Reset => self.run_hooks(
                    "sys_main_startup_initialize",
                    |kind| *kind == HookKind::Offset { offset: 0 },
                    &[],
                )?,
                Point::CardMount => {
                    if self.store.data().files.card.is_some() {
                        self.trace_card_init();
                        let call = HookKind::Call {
                            address: STARTUP_MOUNT_CALL,
                            post: true,
                        };
                        self.run_hooks("fs_mount", |kind| *kind == call, &[Val::I32(DRIVE_A)])?;
                        self.load_published_modules()?;
                    }
                }
                Point::UsbStart => {
                    // The audio clock starts at 48 kHz after the card is
                    // mounted, before USB starts.
                    self.call_site("native_audio_clock_select", &[USB_AUDIO_STOCK_HZ, 0])?;
                    self.start_usb()?;
                }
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

    /// Change what the recorder shows and redraw its home screen.
    pub fn update_recorder(&mut self, change: impl FnOnce(&mut Recorder)) -> Result<(), Error> {
        let (bytes, state) = self.memory.data_and_store_mut(&mut self.store);
        change(&mut state.recorder);
        let card = state.files.card.is_some();
        crate::screens::draw_recorder_home(
            &mut Guest::new(bytes),
            &mut state.gui,
            card,
            &state.recorder,
        )
    }

    pub fn recorder(&self) -> &Recorder {
        &self.store.data().recorder
    }

    /// How many frames the GUI has published.
    pub fn frame_generation(&self) -> u64 {
        self.store.data().gui.generation()
    }

    /// Whether this machine rasterizes frames, which needs firmware.
    pub fn rasterizes(&self) -> bool {
        self.store.data().gui.rasterizes()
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
        self.store.data().gui.published()
    }

    fn stock_allocations(&mut self, allocations: &[(u32, u32)]) -> Result<(), Error> {
        let (bytes, state) = self.memory.data_and_store_mut(&mut self.store);
        let mut guest = Guest::new(bytes);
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

    /// Instantiate a payload's `wasm32` build. Firmware functions it imports
    /// without a model still link, and fail with `Error::Unsupported` when
    /// called; `unsupported` lists them.
    pub fn load_payload(&mut self, name: &str, wasm: &[u8]) -> Result<(), Error> {
        let module = Module::new(&self.engine, wasm)
            .map_err(|error| Error::Payload(format!("{name}: {error}")))?;
        let services: Vec<String> = module
            .imports()
            .filter(|import| import.module() == "l6")
            .map(|import| import.name().to_owned())
            .collect();
        let instrumented = crate::tasks::instrument(name, wasm, &services)?;
        let module = if instrumented == wasm {
            module
        } else {
            Module::new(&self.engine, &instrumented)
                .map_err(|error| Error::Payload(format!("{name}: {error}")))?
        };
        let declared = module
            .exports()
            .filter_map(|export| parse_hook(export.name()).transpose())
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| Error::Payload(format!("{name}: {error}")))?;
        let mut imports = Vec::new();
        for import in module.imports() {
            let ty = import.ty();
            let item: Extern = match (import.module(), import.name(), ty.func()) {
                ("env", "memory", None) => self.memory.into(),
                ("env", "__indirect_function_table", None) => self.table.into(),
                ("l6", service, Some(ty)) => self.service_import(name, service, ty.clone()).into(),
                ("env", continuation, Some(ty)) if continuation.starts_with("original_") => {
                    let site = declared
                        .iter()
                        .find(|(_, site, handler)| {
                            continuation == format!("original_{site}_{handler}")
                        })
                        .map(|(_, site, _)| site.clone())
                        .ok_or_else(|| {
                            Error::Payload(format!("{name}: {continuation} continues no hook"))
                        })?;
                    let handler = continuation
                        .strip_prefix(&format!("original_{site}_"))
                        .unwrap_or_default()
                        .to_owned();
                    self.continuation_import(name, site, handler, ty.clone())
                        .into()
                }
                (module_name, item, _) => {
                    return Err(Error::Payload(format!(
                        "{name} imports {module_name}.{item}, which no HLE service provides"
                    )));
                }
            };
            imports.push(item);
        }
        let instance = Instance::new(&mut self.store, &module, &imports)
            .map_err(|error| Error::Payload(format!("{name}: {error}")))?;
        // As the firmware composer does before boot: each declared buffer
        // gets cleared space, and its slot the address.
        let declared_workspaces = crate::workspaces::declared(wasm)
            .map_err(|error| Error::Payload(format!("{name}: {error}")))?;
        for workspace in declared_workspaces {
            let address = self
                .workspaces
                .assign(&workspace)
                .map_err(|error| Error::Payload(format!("{name}: {error}")))?;
            let mut guest = self.guest();
            guest.fill(address, workspace.bytes as usize, 0)?;
            guest.set_u32(workspace.slot, address)?;
        }
        if let Some(context) =
            crate::tasks::Context::of(&mut self.store.as_context_mut(), &instance)
        {
            self.store
                .data_mut()
                .contexts
                .insert(name.to_owned(), context);
        }
        for (kind, site, handler) in declared {
            let func = instance
                .get_func(&mut self.store, &handler)
                .ok_or_else(|| {
                    Error::Payload(format!("{name}: hook handler {handler} is not exported"))
                })?;
            if kind == HookKind::Entry {
                let chain = self
                    .store
                    .data_mut()
                    .entry_hooks
                    .entry(services::canonical(&site).to_owned())
                    .or_default();
                chain.push(EntryHook {
                    func,
                    payload: name.to_owned(),
                    handler: handler.clone(),
                });
            }
            if let HookKind::Call { address, post } = kind {
                let hooks = self
                    .store
                    .data_mut()
                    .call_hooks
                    .entry((address, post))
                    .or_default();
                hooks.push((func, name.to_owned()));
            }
            if let HookKind::Offset { offset } = kind {
                let hooks = self
                    .store
                    .data_mut()
                    .offset_hooks
                    .entry(site.clone())
                    .or_default();
                hooks.push((offset, func, name.to_owned()));
            }
            self.hooks.push(Hook {
                kind,
                site,
                handler,
                payload: name.to_owned(),
                func,
            });
        }
        self.payloads.push(Payload {
            name: name.to_owned(),
            instance,
        });
        Ok(())
    }

    /// Load every unit of an `l6patch hle` firmware build and link their
    /// identity records in placement order, as the image builder does.
    pub fn load_bundle(&mut self, bundle: &Bundle) -> Result<(), Error> {
        let mut records = Vec::with_capacity(bundle.units.len());
        for unit in &bundle.units {
            self.load_payload(&unit.name, &bundle.wasm(unit)?)?;
            self.unit_members
                .push((unit.name.clone(), unit.members.clone()));
            records.push(self.patch_info(&unit.name)?);
        }
        if !records.is_empty() {
            self.link_static_records(&records)?;
        }
        Ok(())
    }

    /// Note a directory the device made on the card.
    pub fn add_card_directory(&mut self, path: &str) {
        if let Some(card) = self.store.data_mut().files.card.as_mut() {
            card.add_directory(&path.replace('/', "\\"));
        }
    }

    /// Directories payloads made and files they wrote and closed since the
    /// last call, `/`-separated; a directory has no bytes.
    pub fn take_written_files(&mut self) -> Vec<(String, Option<Vec<u8>>)> {
        self.store
            .data_mut()
            .files
            .take_written()
            .into_iter()
            .map(|(path, bytes)| (path.replace('\\', "/"), bytes))
            .collect()
    }

    /// Insert an SD card. Do it before `boot`, as the device mounts the card
    /// during startup.
    pub fn insert_card(&mut self, card: Card) {
        self.store.data_mut().files.card = Some(card);
    }

    /// The card is removed while the device runs.
    pub fn remove_card(&mut self) {
        self.store.data_mut().files.card = None;
        self.trace("l6 SD card detect=0\n".into());
    }

    /// A card is inserted while the device runs: the recorder mounts it as
    /// it handles the insertion event, where the Patch loader's post hook
    /// loads its modules.
    pub fn card_inserted(&mut self, card: Card) -> Result<(), Error> {
        self.store.data_mut().files.card = Some(card);
        self.trace("l6 SD card detect=1\n".into());
        self.trace_card_init();
        let event = [0, 0, firmware_api::l6max::UI_EVENT_CARD_INSERTED, 0, 0];
        if !self.ui_event(event)? {
            return Ok(());
        }
        let call = HookKind::Call {
            address: firmware_api::l6max::card_insert_fs_mount_call,
            post: true,
        };
        self.run_hooks("fs_mount", |kind| *kind == call, &[Val::I32(DRIVE_A)])?;
        self.load_published_modules()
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

    /// Offer the wasm builds of an `l6patch hle --module` build's modules. A
    /// module runs only once the Patch loader publishes its card file.
    pub fn offer_modules(&mut self, bundle: &Bundle) -> Result<(), Error> {
        for module in &bundle.modules {
            let wasm = bundle.module_wasm(module)?;
            let module = CardModule {
                file: module.file.clone(),
                members: module.members.clone(),
                wasm: module.wasm.clone(),
            };
            self.twins.push((module, wasm));
        }
        Ok(())
    }

    /// Load the twin of each module the Patch loader published, in its load
    /// order, matched by the packages in the module's identity record.
    fn load_published_modules(&mut self) -> Result<(), Error> {
        use patch_abi::registry;
        let guest = self.guest();
        let base = guest.u32(registry::L6MAX_POINTER)?;
        if base == registry::L6MAX_POINTER_STOCK || guest.u32(base)? != registry::MAGIC {
            return Ok(());
        }
        let count = guest.u32(base + registry::MODULE_COUNT_OFFSET)?;
        let mut published = Vec::new();
        for index in 0..count.min(registry::MAX_MODULES) {
            let entry =
                base + registry::MODULE_TABLE_OFFSET + index * registry::MODULE_TABLE_ENTRY_LEN;
            let module = guest.u32(entry)?;
            let mut packages = Vec::new();
            if guest.u32(module)? == crate::PATCH_INFO_MAGIC {
                let (records, count) = (guest.u32(module + 8)?, u32::from(guest.u16(module + 6)?));
                for record in 0..count {
                    packages.push(guest.text(records + record * PACKAGE_RECORD_LEN, 32)?);
                }
            }
            published.push((module, packages));
        }
        for (module, packages) in published {
            let index = self
                .twins
                .iter()
                .position(|(twin, _)| twin.packages() == packages);
            let Some(index) = index else {
                if self.passes_through(&packages)? {
                    continue;
                }
                return Err(Error::Unsupported {
                    service: format!(
                        "the card module at {module:#010x} ({})",
                        packages.join(", ")
                    ),
                    payload: "patch-loader, which loaded it without a wasm build to run".into(),
                });
            };
            let (twin, wasm) = self.twins.remove(index);
            self.load_payload(&twin.file, &wasm)?;
            self.alias_exports(&twin.file, &twin.members, module)?;
            self.alias_menu_actions(&twin.file, module)?;
        }
        Ok(())
    }

    /// Whether the card's module with `packages` only passes each hook on:
    /// every hook enters at a pass-through entry the card build reported.
    /// Such a module changes nothing, so it needs no twin.
    fn passes_through(&self, packages: &[String]) -> Result<bool, Error> {
        let Some(card) = &self.state().files.card else {
            return Ok(false);
        };
        for (path, bytes) in card.files() {
            if !path.to_ascii_uppercase().starts_with("PATCHES\\") {
                continue;
            }
            let Ok(module) = patch_abi::dynamic::Module::decode(bytes) else {
                continue;
            };
            if module_packages(&module.code).as_deref() != Some(packages) {
                continue;
            }
            return Ok(!module.hooks.is_empty()
                && module
                    .hooks
                    .iter()
                    .all(|hook| self.pass_through_entries.contains(&hook.entry_offset)));
        }
        Ok(false)
    }

    /// Pair the menu actions of a card module's identity record in its ARM
    /// image with its twin's, which list the same items in the same order.
    fn alias_menu_actions(&mut self, file: &str, image: u32) -> Result<(), Error> {
        let twin = self.patch_info(file)?;
        let guest = self.guest();
        let groups = |record: u32| -> Result<Vec<(u32, u32)>, Error> {
            let (groups, count) = (guest.u32(record + 16)?, guest.u32(record + 12)?);
            (0..count)
                .map(|group| {
                    Ok((
                        guest.u32(groups + group * 8)?,
                        guest.u32(groups + group * 8 + 4)?,
                    ))
                })
                .collect()
        };
        let (image_groups, twin_groups) = (groups(image)?, groups(twin)?);
        if image_groups.len() != twin_groups.len() {
            return Err(Error::Payload(format!(
                "{file}: its image and its twin list different menu groups"
            )));
        }
        let mut pairs = Vec::new();
        for ((image_items, image_count), (twin_items, twin_count)) in
            image_groups.into_iter().zip(twin_groups)
        {
            if image_count != twin_count {
                return Err(Error::Payload(format!(
                    "{file}: its image and its twin list different menu items"
                )));
            }
            for item in 0..image_count {
                let action =
                    |items: u32| guest.u32(items + item * MENU_ITEM_LEN + 4 + MENU_TITLE_LEN + 1);
                pairs.push((action(image_items)?, action(twin_items)?));
            }
        }
        for (image, twin) in pairs {
            if image != twin && image != 0 {
                self.code_aliases.insert(image, twin);
            }
        }
        Ok(())
    }

    /// Read the card build's report: the ARM image offset of each module's
    /// exports, so host tools that read a module's statics in its image see
    /// the twin's.
    /// Read the firmware build's report: the continuation of each stock
    /// function the patched image dispatches, which the Patch loader links
    /// modules to.
    pub fn read_continuations(&mut self, report: &serde_json::Value) {
        let sites = report["patches"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|patch| patch["name"] == "dynamic-dispatch")
            .flat_map(|patch| patch["sites"].as_array().into_iter().flatten());
        for site in sites {
            if let (Some(function), Some(fallback)) =
                (site["function"].as_str(), site["fallback"].as_u64())
            {
                self.state_mut()
                    .continuations
                    .insert(function.to_owned(), fallback as u32);
            }
        }
    }

    pub fn read_image_exports(&mut self, report: &serde_json::Value) {
        for patch in report["patches"].as_array().into_iter().flatten() {
            let entries = patch["pass_through_entry_offsets"]
                .as_array()
                .into_iter()
                .flatten();
            self.pass_through_entries
                .extend(entries.filter_map(|offset| u32::try_from(offset.as_u64()?).ok()));
            if let Some((members, exports)) = writable_exports(patch) {
                self.image_exports.insert(members_key(&members), exports);
            }
        }
    }

    /// Pair the writable statics of each unit the firmware build installed
    /// in the image with the statics of the loaded payload that runs in its
    /// place, matched by members, so host tools that read a unit's state in
    /// the image see the payload's.
    pub fn alias_firmware_units(&mut self, report: &serde_json::Value) -> Result<(), Error> {
        for patch in report["patches"].as_array().into_iter().flatten() {
            let Some(base) = patch["payload_address"]
                .as_str()
                .and_then(|text| u32::from_str_radix(text.trim_start_matches("0x"), 16).ok())
            else {
                continue;
            };
            let Some((members, exports)) = writable_exports(patch) else {
                continue;
            };
            let key = members_key(&members);
            let Some(file) = self
                .unit_members
                .iter()
                .find(|(_, unit)| members_key(unit) == key)
                .map(|(file, _)| file.clone())
            else {
                continue;
            };
            self.alias_statics(&file, &exports, base)?;
        }
        Ok(())
    }

    /// Pair the twin's exported statics with their places in the ARM image
    /// loaded at `image`. Each window runs to the next export on either
    /// side.
    fn alias_exports(&mut self, file: &str, members: &[String], image: u32) -> Result<(), Error> {
        let Some(exports) = self.image_exports.get(&members_key(members)).cloned() else {
            return Ok(());
        };
        self.alias_statics(file, &exports, image)
    }

    /// Pair payload `file`'s statics named in `exports` with their offsets
    /// in the ARM image at `image`.
    fn alias_statics(
        &mut self,
        file: &str,
        exports: &BTreeMap<String, u32>,
        image: u32,
    ) -> Result<(), Error> {
        let instance = self
            .payloads
            .iter()
            .find(|payload| payload.name == file)
            .map(|payload| payload.instance)
            .ok_or_else(|| Error::Payload(format!("{file} is not loaded")))?;
        let mut pairs = Vec::new();
        for (name, offset) in exports {
            if let Some(global) = instance.get_global(&mut self.store, name) {
                let twin = word(&global.get(&mut self.store));
                pairs.push((*offset, twin));
            }
        }
        let next =
            |values: Vec<u32>, value: u32| values.into_iter().filter(|other| *other > value).min();
        let image_offsets: Vec<u32> = exports.values().copied().collect();
        let twins: Vec<u32> = pairs.iter().map(|(_, twin)| *twin).collect();
        for &(offset, twin) in &pairs {
            let image_len = next(image_offsets.clone(), offset).map(|next| next - offset);
            let twin_len = next(twins.clone(), twin).map(|next| next - twin);
            let len = match (image_len, twin_len) {
                (Some(a), Some(b)) => a.min(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => 4,
            };
            self.aliases.push(Alias {
                image: image + offset,
                twin,
                len,
            });
        }
        Ok(())
    }

    /// Guest memory as host tools read it: a card module's exported statics
    /// read from the twin that runs, not its idle ARM image.
    pub fn read_memory(&mut self, address: u32, len: usize) -> Result<Vec<u8>, Error> {
        let mut bytes = self.guest().bytes(address, len)?.to_vec();
        let end = u64::from(address) + len as u64;
        for alias in self.aliases.clone() {
            let (start, stop) = (
                u64::from(alias.image),
                u64::from(alias.image) + u64::from(alias.len),
            );
            let from = start.max(u64::from(address));
            let to = stop.min(end);
            if from >= to {
                continue;
            }
            let twin = alias.twin + (from - start) as u32;
            let source = self.guest().bytes(twin, (to - from) as usize)?.to_vec();
            let at = (from - u64::from(address)) as usize;
            bytes[at..at + source.len()].copy_from_slice(&source);
        }
        Ok(bytes)
    }

    /// The guest address of a payload's identity record.
    pub fn patch_info(&mut self, payload: &str) -> Result<u32, Error> {
        let instance = self
            .payloads
            .iter()
            .find(|loaded| loaded.name == payload)
            .ok_or_else(|| Error::Payload(format!("{payload} is not loaded")))?
            .instance;
        let global = instance
            .get_global(&mut self.store, "__l6_patch_info")
            .ok_or_else(|| Error::Payload(format!("{payload} exports no identity record")))?;
        match global.get(&mut self.store) {
            Val::I32(address) => Ok(address as u32),
            other => Err(Error::Payload(format!(
                "{payload}: identity record address is {other:?}"
            ))),
        }
    }

    /// Link identity records into the ring the image builder makes for static
    /// payloads, in placement order.
    pub fn link_static_records(&mut self, records: &[u32]) -> Result<(), Error> {
        let mut guest = self.guest();
        for (index, &record) in records.iter().enumerate() {
            let next = records[(index + 1) % records.len()];
            // `next` is the last word of the 24-byte PatchInfo.
            guest.set_u32(record + 20, if records.len() == 1 { 0 } else { next })?;
        }
        Ok(())
    }

    pub fn send(&mut self, event: Event) -> Result<(), Error> {
        match event {
            Event::MenuEnter => {
                crate::menu::enter(&mut self.guest(), 0, 0, l6max::MENU_NODE_MAIN)?;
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
        let mut cx = self.store.as_context_mut();
        let site = services::canonical(site);
        // A function whose only hooks displace its first instruction runs
        // them as a payload's call would.
        if !cx.data().entry_hooks.contains_key(site)
            && cx.data().offset_hooks.contains_key(site)
            && let Some(value) = hooked_call(&mut cx, site, args)?
        {
            return Ok(value);
        }
        services::call_site(&mut cx, site, args)
    }

    /// Run `body` as stock code, with the machine's services.
    pub fn stock<T>(
        &mut self,
        body: impl FnOnce(&mut Call) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let mut cx = self.store.as_context_mut();
        let mut call = Call::new(&mut cx, "the firmware");
        body(&mut call)
    }

    /// Set guest time before an event.
    pub fn set_now(&mut self, ms: u64) {
        self.store.data_mut().now_ms = ms;
        // One tick a millisecond, as payloads count them.
        self.guest()
            .set_u32(l6max::xTickCount, ms as u32)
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
        if !self.state().entry_hooks.contains_key(SITE) {
            return Ok(true);
        }
        let window = self.current_window()?;
        let mut cx = self.store.as_context_mut();
        let event = services::scratch_push(&mut cx, 20)?;
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        let memory = cx.data().memory.expect("a running machine has memory");
        Guest::new(memory.data_mut(&mut cx)).write(event, &bytes)?;
        cx.data_mut().ui_continued = false;
        let result = services::call_site(&mut cx, SITE, &[event, window]);
        cx.data_mut().scratch_used -= 20;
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
        let buttons = self.guest().u32(window + l6max::GUI_WINDOW_BUTTONS)?;
        let button = self.guest().u32(buttons + slot * 4)?;
        self.call_window(button, &[u32::from(pressed), 0, 0])?;
        self.flush_windows()
    }

    /// The host sent one complete MIDI message on USB MIDI cable `cable`.
    pub fn midi_from_usb(&mut self, cable: u32, bytes: &[u8]) -> Result<(), Error> {
        let length = bytes.len() as u32;
        self.stock(|call| match cable {
            midi::CABLE_MIXER => {
                let mut message = length.to_le_bytes().to_vec();
                message.extend_from_slice(bytes);
                call.with_bytes(&message, |call, message| call.site("midi_in", &[message]))
                    .map(|_| ())
            }
            midi::CABLE_IO => call.with_bytes(bytes, |call, data| {
                let args = [data, length, midi::ROUTE_HOST];
                call.call_hooks(l6max::usb_cable0_to_din_call, false, &args)?;
                call.site("din_midi_queue_send", &args)?;
                call.call_hooks(l6max::usb_cable0_to_din_call, true, &args)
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
                let point = HookKind::Offset {
                    offset: point - l6max::midi_uart_rcv_msg_task,
                };
                self.run_hooks("midi_uart_rcv_msg_task", |kind| *kind == point, &[])?;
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
                call.site("mixer_apply_channel_parameter", &args)?;
                call.call_hooks(l6max::encoder_apply_parameter_call, true, &args)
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
            if let Some(index) = payload_code(callback) {
                self.call_code(index, &[])?;
            }
        }
        Ok(())
    }

    /// The settings bank the stock loader finds in MAIN NOR.
    /// Use `persistent` as the device's NOR and RTC.
    pub fn set_persistent(&mut self, persistent: crate::settings::Persistent) {
        self.store.data_mut().persistent = persistent;
    }

    /// The device's NOR and RTC, which outlive a reset; the machine keeps
    /// blank ones.
    pub fn take_persistent(&mut self) -> Result<crate::settings::Persistent, Error> {
        let blank = crate::settings::Persistent::l6max(None, None).map_err(Error::Image)?;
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
        self.store.data().files.card.is_some()
    }

    pub fn notify(&mut self, message: u16) -> Result<(), Error> {
        let (mut guest, state) = self.parts();
        notification_show(&mut guest, state, message)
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
            self.notify(message)?;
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
            node + l6max::MENU_NODE_SELECTED as u32,
            &battery.to_le_bytes(),
        )?;
        guest.write(node + l6max::MENU_NODE_SCROLL as u32, &0u16.to_le_bytes())?;
        crate::menu::enter(&mut guest, l6max::MENU_CONTEXT_FIRST_BOOT, 0, node)?;
        self.push_window(l6max::GUI_MAIN_MENU_WINDOW)
    }

    /// The System menu's Battery Type choice.
    fn battery_type_node(&mut self) -> Result<u32, Error> {
        let guest = self.guest();
        let children = guest.u32(l6max::MENU_NODE_SYSTEM + l6max::MENU_NODE_CHILDREN as u32)?;
        let count = guest.u16(l6max::MENU_NODE_SYSTEM + l6max::MENU_NODE_CHILD_COUNT as u32)?;
        for index in 0..u32::from(count) {
            let node = guest.u32(children + index * 4)?;
            if guest.u16(node + l6max::MENU_NODE_TITLE as u32)? == l6max::GUI_TEXT_BATTERY_TYPE {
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
        self.notify(l6max::NOTIFICATION_DONE)?;
        self.setup_finished = true;
        self.push_window(l6max::GUI_RECORDER_WINDOW)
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
            node + l6max::MENU_NODE_SELECTED as u32,
            &l6max::MENU_NEW_CARD_SELECTED.to_le_bytes(),
        )?;
        guest.write(node + l6max::MENU_NODE_SCROLL as u32, &0u16.to_le_bytes())?;
        crate::menu::enter(&mut guest, l6max::MENU_CONTEXT_NEW_CARD, 0, node)?;
        self.push_window(l6max::GUI_MAIN_MENU_WINDOW)?;
        self.notify(l6max::NOTIFICATION_NEW_CARD)
    }

    /// The main menu's entry titled `title`.
    fn main_menu_child(&mut self, title: &str) -> Result<u32, Error> {
        let guest = self.guest();
        let children = guest.u32(l6max::MENU_NODE_MAIN + l6max::MENU_NODE_CHILDREN as u32)?;
        let count = guest.u16(l6max::MENU_NODE_MAIN + l6max::MENU_NODE_CHILD_COUNT as u32)?;
        for index in 0..u32::from(count) {
            let node = guest.u32(children + index * 4)?;
            let resource = guest.u16(node + l6max::MENU_NODE_TITLE as u32)?;
            if crate::gui::text(&guest, resource)? == title {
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
        let high = value(&self.guest(), Parameter::Channel(MixerSetting::High, 0))?;
        let bytes: Vec<u8> = crate::eq::high_shelf(high)
            .iter()
            .flat_map(|c| c.to_le_bytes())
            .collect();
        self.guest().write(l6max::dsp_eq_coefficients, &bytes)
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
        let hooks = &self.store.data().entry_hooks;
        if !hooks.contains_key("dsp_live_frame_mixer")
            && !hooks.contains_key("dsp_live_ainr_veneer")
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
        let Some(index) = payload_code(callback) else {
            return Ok(());
        };
        // The descriptor, the control link and target, the control source
        // and the planar buffer, in the scratch area.
        let descriptor_len = 36;
        let len = descriptor_len + 8 + 4 * FRAMES + 8 * FRAMES;
        let descriptor = services::scratch_push(&mut self.store.as_context_mut(), len)?;
        let link = descriptor + descriptor_len;
        let target = link + 4;
        let source = target + 4;
        let buffer = source + 4 * FRAMES;
        let result = (|| {
            let mut guest = self.guest();
            guest.fill(descriptor, len as usize, 0)?;
            guest.set_u32(descriptor + l6max::DSP_EFFECT_DESCRIPTOR_BUFFER, buffer)?;
            guest.set_u32(descriptor + l6max::DSP_EFFECT_DESCRIPTOR_CONTROL_LINK, link)?;
            guest.set_u32(
                descriptor + l6max::DSP_EFFECT_DESCRIPTOR_CONTROL_SOURCE,
                source,
            )?;
            guest.set_u32(link, target)?;
            for (frame, (left, right)) in send.iter().enumerate() {
                let frame = frame as u32;
                guest.write(buffer + 4 * frame, &left.to_le_bytes())?;
                guest.write(buffer + 4 * (frame + FRAMES), &right.to_le_bytes())?;
            }
            self.call_code(index, &[Val::I32(0), Val::I32(descriptor as i32)])
                .map(|_| ())
        })();
        self.store.data_mut().scratch_used -= len;
        result
    }

    /// The recorder home screen becomes the current window, as at the end
    /// of startup; a device that needs setup goes on to the Date/Time
    /// editor.
    pub fn show_home(&mut self) -> Result<(), Error> {
        self.guest()
            .set_u32(l6max::current_window, l6max::GUI_RECORDER_WINDOW)?;
        if self.update_dialog.is_some() {
            self.push_window(l6max::GUI_UPDATE_DIALOG_WINDOW)?;
        } else if self
            .state()
            .persistent
            .setup_required()
            .map_err(Error::Image)?
        {
            self.push_window(l6max::GUI_DATE_TIME_WINDOW)?;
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
        let (bytes, state) = self.memory.data_and_store_mut(&mut self.store);
        body(&mut Guest::new(bytes), &mut state.gui)
    }

    /// Make `window` the current window: the current one leaves, then
    /// `window` enters. A payload's window records the one it replaced.
    pub fn push_window(&mut self, window: u32) -> Result<(), Error> {
        let old = self.current_window()?;
        match old {
            l6max::GUI_RECORDER_WINDOW => self.with_gui(|guest, gui| {
                for part in RECORDER_PARTS {
                    match part {
                        Part::Background(background) => gui.clear_background(guest, background)?,
                        Part::Text(widget) => gui.clear_widget(guest, widget)?,
                    }
                }
                Ok(())
            })?,
            l6max::GUI_MAIN_MENU_WINDOW => {
                self.with_gui(|guest, gui| crate::menu::clear(guest, gui))?
            }
            l6max::GUI_DATE_TIME_WINDOW => self.with_gui(crate::setup::clear_date_editor)?,
            l6max::GUI_SOUND_ASSIGN_WINDOW => {
                self.with_gui(|guest, gui| crate::sound_assign::Chooser::leave(guest, gui))?
            }
            l6max::GUI_UPDATE_DIALOG_WINDOW => {
                self.with_gui(|guest, gui| crate::update::Dialog::leave(guest, gui))?
            }
            l6max::GUI_FIRMWARE_INFO_WINDOW => {
                self.with_gui(|guest, gui| crate::firmware_info::Info::leave(guest, gui))?
            }
            l6max::GUI_USB_TRANSFER_WINDOW => {
                self.usb_transfer_opened_ms = None;
                self.with_gui(|guest, gui| {
                    gui.clear_background(guest, l6max::GUI_BACKGROUND_USB_TRANSFER)?;
                    gui.clear_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
                    gui.clear_widget(guest, l6max::GUI_WIDGET_MENU_TITLE)
                })?
            }
            0 => {}
            record => {
                let leave = self.guest().u32(record + l6max::GUI_WINDOW_LEAVE)?;
                self.call_window(leave, &[])?;
            }
        }
        if !STOCK_WINDOWS.contains(&window) {
            self.guest()
                .set_u32(window + l6max::GUI_WINDOW_PREVIOUS, old)?;
        }
        self.guest().set_u32(l6max::current_window, window)?;
        match window {
            l6max::GUI_RECORDER_WINDOW => self.update_recorder(|_| {}),
            l6max::GUI_MAIN_MENU_WINDOW => self.call_site("menu_window_enter", &[]).map(|_| ()),
            l6max::GUI_DATE_TIME_WINDOW => {
                let time = self.state().persistent.rtc.calendar();
                let editor = crate::setup::DateEditor::new(time);
                self.state_mut().date_editor = editor;
                self.with_gui(|guest, gui| {
                    crate::setup::draw_date_editor(guest, gui, &editor, true)
                })
            }
            l6max::GUI_SOUND_ASSIGN_WINDOW => {
                let chooser = self
                    .sound_assign
                    .clone()
                    .expect("the chooser opens with its list");
                self.with_gui(|guest, gui| chooser.enter(guest, gui))
            }
            l6max::GUI_UPDATE_DIALOG_WINDOW => {
                let dialog = self
                    .update_dialog
                    .clone()
                    .expect("the dialog opens with its offer");
                self.with_gui(|guest, gui| dialog.enter(guest, gui))
            }
            l6max::GUI_UPDATE_PROGRESS_WINDOW => self.with_gui(crate::update::enter_progress),
            l6max::GUI_FIRMWARE_INFO_WINDOW => {
                let persistent = &self.state().persistent;
                let info = crate::firmware_info::Info::read(
                    &persistent.nor,
                    persistent.panel_flash.as_deref(),
                );
                self.with_gui(|guest, gui| info.enter(guest, gui))
            }
            l6max::GUI_USB_TRANSFER_WINDOW => self.with_gui(|guest, gui| {
                gui.draw_background(guest, l6max::GUI_BACKGROUND_USB_TRANSFER)?;
                gui.draw_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
                crate::gui::set_widget_field(
                    guest,
                    l6max::GUI_WIDGET_MENU_TITLE,
                    crate::gui::Widget::RESOURCE,
                    l6max::GUI_TEXT_USB_FILE_TRANSFER,
                )?;
                gui.draw_widget(guest, l6max::GUI_WIDGET_MENU_TITLE)?;
                gui.publish(guest)
            }),
            record => {
                let enter = self.guest().u32(record + l6max::GUI_WINDOW_ENTER)?;
                self.call_window(enter, &[]).map(|_| ())
            }
        }
    }

    /// Call a window callback a payload supplied.
    fn call_window(&mut self, callback: u32, args: &[u32]) -> Result<Option<u32>, Error> {
        let callback = self
            .code_aliases
            .get(&callback)
            .copied()
            .unwrap_or(callback);
        // A payload's function pointer is its table index; a code address
        // from `code_address!` is odd.
        let index = payload_code(callback)
            .or_else(|| {
                (TABLE_BASE..TABLE_SIZE)
                    .contains(&callback)
                    .then_some(callback)
            })
            .ok_or_else(|| Error::Unsupported {
                service: format!("a window callback at {callback:#010x}"),
                payload: "the GUI".into(),
            })?;
        let args: Vec<Val> = args.iter().map(|&arg| Val::I32(arg as i32)).collect();
        Ok(self.call_code(index, &args)?.as_ref().map(word))
    }

    /// Run the payload tasks that are ready, as the scheduler would.
    pub fn run_tasks(&mut self) -> Result<(), Error> {
        let table = self.table;
        crate::tasks::run(&mut self.store.as_context_mut(), table)?;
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
            l6max::GUI_RECORDER_WINDOW if key == 1 => {
                crate::menu::enter(&mut self.guest(), 0, 0, l6max::MENU_NODE_MAIN)?;
                self.push_window(l6max::GUI_MAIN_MENU_WINDOW)
            }
            l6max::GUI_DATE_TIME_WINDOW => self.date_key(key),
            l6max::GUI_SOUND_ASSIGN_WINDOW => self.sound_assign_key(key),
            l6max::GUI_UPDATE_DIALOG_WINDOW => self.update_key(key),
            // Only restarting leaves "Please restart.".
            l6max::GUI_UPDATE_PROGRESS_WINDOW => Ok(()),
            // MENU returns to the System menu; Firmware Update from here
            // has not been observed.
            l6max::GUI_FIRMWARE_INFO_WINDOW if key == 1 => {
                self.push_window(l6max::GUI_MAIN_MENU_WINDOW)
            }
            l6max::GUI_FIRMWARE_INFO_WINDOW if key == 4 => Err(Error::Unsupported {
                service: "System > Firmware > Firmware Update".into(),
                payload: "the menu".into(),
            }),
            l6max::GUI_FIRMWARE_INFO_WINDOW => Ok(()),
            l6max::GUI_USB_TRANSFER_WINDOW => Err(Error::Unsupported {
                service: "leaving USB File Transfer".into(),
                payload: "the menu".into(),
            }),
            l6max::GUI_MAIN_MENU_WINDOW
                if key == 4
                    && crate::menu::context(&self.guest())? == l6max::MENU_CONTEXT_FIRST_BOOT =>
            {
                self.battery_type_chosen()
            }
            l6max::GUI_MAIN_MENU_WINDOW => self.menu_command(match key {
                1 => l6max::MENU_COMMAND_BACK,
                2 => l6max::MENU_COMMAND_UP,
                3 => l6max::MENU_COMMAND_DOWN,
                _ => l6max::MENU_COMMAND_CONFIRM,
            }),
            // Up and Down do nothing on the recorder screen. Enter undoes,
            // and the HLE keeps no undo history.
            l6max::GUI_RECORDER_WINDOW if key == 2 || key == 3 => Ok(()),
            l6max::GUI_RECORDER_WINDOW => self.notify(l6max::NOTIFICATION_NO_UNDO_HISTORY),
            record => {
                let buttons = self.guest().u32(record + l6max::GUI_WINDOW_BUTTONS)?;
                let slot = l6max::GUI_WINDOW_BUTTON_FUNCTION_1 + key - 1;
                let button = self.guest().u32(buttons + slot * 4)?;
                self.call_window(button, &[l6max::GUI_WINDOW_BUTTON_PRESSED, 0, 0])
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
                self.push_window(l6max::GUI_MAIN_MENU_WINDOW)
            }
            _ => self.push_window(l6max::GUI_MAIN_MENU_WINDOW),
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
                self.push_window(l6max::GUI_UPDATE_PROGRESS_WINDOW)
            }
            // Cancel has not been observed; it is taken to go on with
            // startup as without the package.
            4 => {
                self.update_dialog = None;
                self.push_window(l6max::GUI_RECORDER_WINDOW)?;
                if self
                    .state()
                    .persistent
                    .setup_required()
                    .map_err(Error::Image)?
                {
                    self.push_window(l6max::GUI_DATE_TIME_WINDOW)?;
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
        match command {
            l6max::MENU_COMMAND_DOWN => self.with_gui(|guest, gui| {
                crate::menu::down(guest)?;
                crate::menu::draw(guest, gui, crate::menu::Title::Keep)
            }),
            l6max::MENU_COMMAND_UP => self.with_gui(|guest, gui| {
                crate::menu::up(guest)?;
                crate::menu::draw(guest, gui, crate::menu::Title::Keep)
            }),
            l6max::MENU_COMMAND_BACK => {
                let view = crate::menu::view(&self.guest())?;
                if view.depth == 0 {
                    return self.push_window(l6max::GUI_RECORDER_WINDOW);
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
                let action = self.guest().u32(entry + l6max::MENU_NODE_ACTION as u32)?;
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
        let mut guest = self.guest();
        guest.set_u32(l6max::usb_audio_stock_rates, USB_AUDIO_STOCK_HZ)?;
        guest.set_u32(l6max::usb_audio_clock_current_hz, USB_AUDIO_STOCK_HZ)?;
        guest.set_u32(l6max::usb_audio_rate_hz, USB_AUDIO_STOCK_HZ)?;
        guest.set_u32(l6max::usb_audio_clock_rates, 1)?;
        guest.set_u32(
            l6max::usb_audio_clock_rates + 4,
            l6max::usb_audio_stock_rates,
        )?;
        self.run_hooks(
            "usb_start_initializer",
            |kind| *kind == HookKind::Offset { offset: 6 },
            &[],
        )?;
        Ok(())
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
        let guest = self.guest();
        let count = guest.u32(l6max::usb_audio_clock_rates)?;
        let list = guest.u32(l6max::usb_audio_clock_rates + 4)?;
        (0..count.min(MOST))
            .map(|index| guest.u32(list + 4 * index))
            .collect()
    }

    pub fn usb_clock_current(&mut self) -> Result<u32, Error> {
        self.guest().u32(l6max::usb_audio_clock_current_hz)
    }

    /// SET CUR: a listed rate, while the streaming interfaces are idle,
    /// becomes the clock's and the stream's. What stock does with any
    /// other request is not observed; the HLE stalls it.
    pub fn usb_clock_select(&mut self, hz: u32) -> Result<bool, Error> {
        if !self.usb_clock_rates()?.contains(&hz) || !self.state().usb_audio.idle() {
            return Ok(false);
        }
        let mut guest = self.guest();
        guest.set_u32(l6max::usb_audio_clock_current_hz, hz)?;
        guest.set_u32(l6max::usb_audio_rate_hz, hz)?;
        Ok(true)
    }

    pub fn usb_rate(&mut self) -> Result<u32, Error> {
        self.guest().u32(l6max::usb_audio_rate_hz)
    }

    /// One mixer block's USB playback: `usb_playback_to_mixer` fills four
    /// lanes per frame, or leaves them silent while its ring fills.
    pub fn usb_playback_block(
        &mut self,
    ) -> Result<Vec<[f32; crate::usb_audio::PLAYBACK_LANES]>, Error> {
        use crate::usb_audio::PLAYBACK_LANES;
        const FRAMES: usize = l6max::DSP_EFFECT_BLOCK_FRAMES;
        let len = (FRAMES * PLAYBACK_LANES * 4) as u32;
        let buffer = services::scratch_push(&mut self.store.as_context_mut(), len)?;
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
        self.store.data_mut().scratch_used -= len;
        result
    }

    /// One mixer block's lanes go to `usb_capture_from_mixer`.
    pub fn usb_capture_block(
        &mut self,
        frames: &[[f32; crate::usb_audio::CAPTURE_LANES]],
    ) -> Result<(), Error> {
        let bytes: Vec<u8> = frames
            .iter()
            .flatten()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let len = bytes.len() as u32;
        let buffer = services::scratch_push(&mut self.store.as_context_mut(), len)?;
        let result = (|| {
            self.guest().write(buffer, &bytes)?;
            self.call_site("usb_capture_from_mixer", &[buffer, frames.len() as u32])
                .map(|_| ())
        })();
        self.store.data_mut().scratch_used -= len;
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
                let selected = entry + l6max::MENU_NODE_SELECTED as u32;
                self.guest()
                    .write(selected, &u16::from(brightness).to_le_bytes())?;
                self.call_site("menu_open_submenu", &[])
            }
            _ if action == l6max::menu_quick_bounce | 1
                || action == l6max::menu_real_time_bounce | 1 =>
            {
                self.bounce_request = Some(action == l6max::menu_real_time_bounce | 1);
                self.push_window(l6max::GUI_RECORDER_WINDOW)?;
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
                self.push_window(l6max::GUI_SOUND_ASSIGN_WINDOW)?;
                Ok(0)
            }
            _ if action == l6max::menu_usb_file_transfer | 1 => {
                self.notify(l6max::NOTIFICATION_USB_TRANSFER_OPENED)?;
                self.push_window(l6max::GUI_USB_TRANSFER_WINDOW)?;
                self.usb_transfer_opened_ms = Some(self.state().now_ms);
                Ok(0)
            }
            _ if action == l6max::menu_usb_audio_mode_open | 1 => {
                let option = u16::from(!self.state().usb_audio.stereo_mix);
                let selected = entry + l6max::MENU_NODE_SELECTED as u32;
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
                self.push_window(l6max::GUI_FIRMWARE_INFO_WINDOW)?;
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
        if self.current_window()? != l6max::GUI_RECORDER_WINDOW {
            return Ok(());
        }
        crate::menu::enter(
            &mut self.guest(),
            l6max::MENU_CONTEXT_BOUNCE,
            0,
            l6max::MENU_NODE_BOUNCE,
        )?;
        self.push_window(l6max::GUI_MAIN_MENU_WINDOW)
    }

    fn parts(&mut self) -> (Guest<'_>, &mut State) {
        let (bytes, state) = self.memory.data_and_store_mut(&mut self.store);
        (Guest::new(bytes), state)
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
        self.store.data()
    }

    pub fn state_mut(&mut self) -> &mut State {
        self.store.data_mut()
    }

    /// Call the payload function at a code address, as stock code calls a
    /// callback a payload registered.
    pub fn call_code(&mut self, address: u32, args: &[Val]) -> Result<Option<Val>, Error> {
        let func = match self.table.get(&mut self.store, u64::from(address)) {
            Some(Ref::Func(Some(func))) => func,
            _ => {
                return Err(Error::Unsupported {
                    service: format!("a call to code address {address:#010x}"),
                    payload: "stock firmware".into(),
                });
            }
        };
        let payload = self.owner_of(address);
        let mut results = vec![Val::I32(0); func.ty(&self.store).results().len()];
        func.call(&mut self.store, args, &mut results)
            .map_err(|error| trap(&payload, error))?;
        Ok(results.into_iter().next())
    }

    /// The payload whose table slot holds `address`.
    fn owner_of(&self, address: u32) -> String {
        let slot = address
            .checked_sub(TABLE_BASE)
            .map(|offset| (offset / TABLE_SLOT) as usize);
        slot.and_then(|slot| self.payloads.get(slot))
            .map_or_else(|| "?".into(), |payload| payload.name.clone())
    }

    /// The action of the patch menu item titled `title`, from the identity
    /// records menu-loader reads.
    fn menu_action(&mut self, title: &str) -> Result<u32, Error> {
        let records = (0..self.payloads.len())
            .map(|index| self.patch_info(&self.payloads[index].name.clone()))
            .collect::<Result<Vec<_>, _>>()?;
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

    fn run_hooks(
        &mut self,
        site: &str,
        kind: impl Fn(&HookKind) -> bool,
        args: &[Val],
    ) -> Result<(), Error> {
        let hooks: Vec<Hook> = self
            .hooks
            .iter()
            .filter(|hook| hook.site == site && kind(&hook.kind))
            .cloned()
            .collect();
        for hook in hooks {
            let mut results = vec![Val::I32(0); hook.func.ty(&self.store).results().len()];
            hook.func
                .call(&mut self.store, args, &mut results)
                .map_err(|error| trap(&hook.payload, error))?;
        }
        Ok(())
    }

    fn service_import(&mut self, payload: &str, service: &str, ty: FuncType) -> Func {
        let model = services::lookup(service);
        let payload = payload.to_owned();
        let service = service.to_owned();
        Func::new(
            &mut self.store,
            ty,
            move |mut caller: Caller<'_, State>, params, results| {
                let unsupported = |service: String| {
                    wasmtime::Error::new(Error::Unsupported {
                        service,
                        payload: payload.clone(),
                    })
                };
                let args = params.iter().map(word).collect::<Vec<_>>();
                let mut cx = caller.as_context_mut();
                cx.data_mut().service_depth += 1;
                let site = services::canonical(&service);
                let original = cx.data().original_next.as_deref() == Some(service.as_str());
                if original {
                    cx.data_mut().original_next = None;
                }
                let value = (|| -> Result<Option<u32>, wasmtime::Error> {
                    Ok(if !original && cx.data().entry_hooks.contains_key(site) {
                        Some(
                            services::call_site(&mut cx, site, &args)
                                .map_err(wasmtime::Error::new)?,
                        )
                    } else if cx.data().offset_hooks.contains_key(&service)
                        && !services::runs_offset_hooks(&service)
                    {
                        let value = hooked_call(&mut cx, &service, &args)
                            .map_err(wasmtime::Error::new)?
                            .ok_or_else(|| {
                                unsupported(format!("{service}, which a loaded payload hooks,"))
                            })?;
                        Some(value)
                    } else {
                        let model = model.ok_or_else(|| unsupported(service.clone()))?;
                        let mut call = Call::new(&mut cx, &payload);
                        model(&mut call, &args).map_err(wasmtime::Error::new)?
                    })
                })();
                cx.data_mut().service_depth -= 1;
                let value = value?;
                if let Some(slot) = results.first_mut() {
                    let value =
                        value.ok_or_else(|| unsupported(format!("{service} (with a result)")))?;
                    *slot = match slot {
                        Val::I64(_) => Val::I64(i64::from(value)),
                        _ => Val::I32(value as i32),
                    };
                }
                Ok(())
            },
        )
    }

    /// `original_<site>_<handler>`: continue `site`'s entry-hook chain after
    /// this payload's hook, into the next hook or the stock body.
    fn continuation_import(
        &mut self,
        payload: &str,
        site: String,
        handler: String,
        ty: FuncType,
    ) -> Func {
        let payload = payload.to_owned();
        let site = services::canonical(&site).to_owned();
        Func::new(
            &mut self.store,
            ty,
            move |mut caller: Caller<'_, State>, params, results| {
                let args = params.iter().map(word).collect::<Vec<_>>();
                let mut cx = caller.as_context_mut();
                let position = cx
                    .data()
                    .entry_hooks
                    .get(&site)
                    .and_then(|chain| {
                        chain
                            .iter()
                            .position(|hook| hook.payload == payload && hook.handler == handler)
                    })
                    .ok_or_else(|| {
                        wasmtime::Error::new(Error::Payload(format!(
                            "{payload} continues {site}, which it does not hook"
                        )))
                    })?;
                let value = services::call_chain(&mut cx, &site, position + 1, &args)
                    .map_err(wasmtime::Error::new)?;
                if let Some(slot) = results.first_mut() {
                    *slot = match slot {
                        Val::I64(_) => Val::I64(i64::from(value)),
                        _ => Val::I32(value as i32),
                    };
                }
                Ok(())
            },
        )
    }
}

/// Windows the HLE draws itself; a payload's window draws through its
/// callbacks.
pub const STOCK_WINDOWS: [u32; 8] = [
    l6max::GUI_RECORDER_WINDOW,
    l6max::GUI_MAIN_MENU_WINDOW,
    l6max::GUI_DATE_TIME_WINDOW,
    l6max::GUI_SOUND_ASSIGN_WINDOW,
    l6max::GUI_UPDATE_DIALOG_WINDOW,
    l6max::GUI_UPDATE_PROGRESS_WINDOW,
    l6max::GUI_FIRMWARE_INFO_WINDOW,
    l6max::GUI_USB_TRANSFER_WINDOW,
];
/// The USB audio interface's stock rate.
const USB_AUDIO_STOCK_HZ: u32 = 48_000;

/// A card module's identity in the report: its members, in name order.
/// A build report entry's members and the exports in its writable state:
/// its `.data` and the zeroed tail past the loaded code. The rest of the
/// image stays as it was built or relocated.
fn writable_exports(patch: &serde_json::Value) -> Option<(Vec<String>, BTreeMap<String, u32>)> {
    let members = patch["members"]
        .as_array()?
        .iter()
        .filter_map(|member| member.as_str().map(str::to_owned))
        .collect::<Vec<_>>();
    let exports = patch["exports"].as_object()?;
    let field =
        |value: &serde_json::Value| value.as_u64().and_then(|value| u32::try_from(value).ok());
    let mut writable = Vec::new();
    if let (Some(offset), Some(length)) = (
        field(&patch["writable_data"]["offset"]),
        field(&patch["writable_data"]["length"]),
    ) {
        writable.push(offset..offset + length);
    }
    if let (Some(code), Some(memory)) = (
        field(&patch["payload_length"]),
        field(&patch["memory_length"]),
    ) {
        writable.push(code..memory);
    }
    let exports = exports
        .iter()
        .filter_map(|(name, offset)| Some((name.clone(), u32::try_from(offset.as_u64()?).ok()?)))
        .filter(|(_, offset)| writable.iter().any(|range| range.contains(offset)))
        .collect();
    Some((members, exports))
}

/// The packages a module's identity record at the start of its code lists.
fn module_packages(code: &[u8]) -> Option<Vec<String>> {
    let word = |offset: usize| {
        Some(u32::from_le_bytes(
            code.get(offset..offset + 4)?.try_into().ok()?,
        ))
    };
    if word(0)? != crate::PATCH_INFO_MAGIC {
        return None;
    }
    let count = u16::from_le_bytes(code.get(6..8)?.try_into().ok()?) as usize;
    let records = word(8)? as usize;
    (0..count)
        .map(|record| {
            let start = records + record * PACKAGE_RECORD_LEN as usize;
            let name = code.get(start..start + 32)?;
            let end = name.iter().position(|byte| *byte == 0).unwrap_or(32);
            Some(String::from_utf8_lossy(&name[..end]).into_owned())
        })
        .collect()
}

fn members_key(members: &[String]) -> String {
    let mut members = members.to_vec();
    members.sort();
    members.join(",")
}

/// The table index of a payload function stock code calls by a code
/// address (see `code_address!`), or none for stock code and null.
fn payload_code(address: u32) -> Option<u32> {
    let index = (address & 0xf000_0001 == CODE_ADDRESS_BASE | 1)
        .then_some((address & !CODE_ADDRESS_BASE) >> 1)?;
    (TABLE_BASE..TABLE_SIZE).contains(&index).then_some(index)
}

/// Where `code_address!` puts payload functions in the host emulator.
const CODE_ADDRESS_BASE: u32 = 0x1000_0000;

pub(crate) fn word(value: &Val) -> u32 {
    match value {
        Val::I32(value) => *value as u32,
        Val::I64(value) => *value as u32,
        _ => 0,
    }
}

/// A hook export, `__l6_patch_hook_<kind>__<site>__…__<handler>`, as
/// `patch-hook-macros` names it.
fn parse_hook(export: &str) -> Result<Option<(HookKind, String, String)>, String> {
    let Some(rest) = export.strip_prefix("__l6_patch_hook_") else {
        return Ok(None);
    };
    let fields = rest.split("__").collect::<Vec<_>>();
    let malformed = || format!("malformed hook export {export}");
    let hex = |field: &str| u32::from_str_radix(field, 16).map_err(|_| malformed());
    let (kind, site, handler) = match fields.as_slice() {
        ["entry", site, handler] => (HookKind::Entry, site, handler),
        ["offset" | "offset_frame", site, offset, _, _, handler] => (
            HookKind::Offset {
                offset: hex(offset)?,
            },
            site,
            handler,
        ),
        [phase @ ("pre" | "post"), site, address, _, handler] => (
            HookKind::Call {
                address: hex(address)?,
                post: *phase == "post",
            },
            site,
            handler,
        ),
        _ => return Err(malformed()),
    };
    Ok(Some((kind, (*site).to_owned(), (*handler).to_owned())))
}

/// `MenuItem`: parent, a NUL-terminated title, action and requirements.
const MENU_TITLE_LEN: u32 = 23;
const MENU_ITEM_LEN: u32 = 4 + MENU_TITLE_LEN + 1 + 4 + 4;

/// An HLE error a service raised inside a call, or the payload's own trap.
pub(crate) fn trap(payload: &str, error: wasmtime::Error) -> Error {
    match error.downcast::<Error>() {
        Ok(error) => error,
        Err(error) => Error::Trap {
            payload: payload.to_owned(),
            reason: format!("{error:?}"),
        },
    }
}

/// Run the offset hooks loaded payloads placed at the start of stock function
/// `service`, which a payload called, when the HLE knows what their displaced
/// instruction does. `None` when it does not.
fn hooked_call(
    cx: &mut StoreContextMut<'_, State>,
    service: &str,
    args: &[u32],
) -> Result<Option<u32>, Error> {
    let Some(displaced) = services::displaced_movw_r0(service) else {
        return Ok(None);
    };
    let memory = cx.data().memory.expect("a running machine has memory");
    let state = cx.data();
    let hooks = state.offset_hooks.get(service).cloned().unwrap_or_default();
    let only_at_start = !hooks.is_empty() && hooks.iter().all(|(offset, _, _)| *offset == 0);
    if !only_at_start {
        return Ok(None);
    }
    let frame = services::scratch_push(cx, OFFSET_FRAME_LEN)?;
    let result = (|| {
        let mut registers = [0u32; 4];
        registers[..args.len().min(4)].copy_from_slice(&args[..args.len().min(4)]);
        for (index, register) in registers.iter().enumerate() {
            Guest::new(memory.data_mut(&mut *cx)).set_u32(frame + 4 * index as u32, *register)?;
        }
        for (_, func, payload) in &hooks {
            let action = services::call_func(cx, func, payload, &[frame])?;
            if action == 1 {
                return Ok(Some(Guest::new(memory.data_mut(&mut *cx)).u32(frame)?));
            }
        }
        Ok(Some(displaced))
    })();
    cx.data_mut().scratch_used -= OFFSET_FRAME_LEN;
    result
}

/// `PackageRecord`: a 32-byte name and a 16-byte version.
const PACKAGE_RECORD_LEN: u32 = 48;

/// Show notification `message`, or queue it while another shows.
pub(crate) fn notification_show(
    guest: &mut Guest,
    state: &mut State,
    message: u16,
) -> Result<(), Error> {
    if state.notification.is_some() {
        if state.notification_queue.len() == l6max::GUI_NOTIFICATION_QUEUE_LEN {
            return Err(Error::Unsupported {
                service: format!("notification {message} with the queue full"),
                payload: "the GUI".into(),
            });
        }
        state.notification_queue.push_back(message);
        return Ok(());
    }
    crate::setup::show_notification(guest, &mut state.gui, message)?;
    state.notification = Some(crate::setup::Notification::new(message));
    Ok(())
}

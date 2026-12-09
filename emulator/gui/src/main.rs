mod audio_window;
mod bundle;
mod bundle_smoke;
mod components;
mod configuration;
mod debug_window;
#[cfg(feature = "headless-screenshots")]
mod headless_screenshot;
mod knob_input;
mod menu_smoke;
mod patches_window;
mod scenario_smoke;

use components::layout::Layout;
use gpui::{
    App, Bounds, Context, Entity, ImageSource, KeyBinding, Menu, MenuItem, PathPromptOptions,
    Render, RenderImage, SharedString, Window, WindowBounds, WindowOptions, actions, div, img,
    prelude::*, px, rgb, size,
};
use gpui_component::{
    Icon, Root, Sizable, StyledExt, WindowExt, alert::Alert, dialog::DialogEntrance,
    shimmer::ShimmerText,
};
use gpui_platform::application;
use image::{Frame, ImageBuffer, Rgba};
use knob_input::KnobInput;
use l6max_host::{
    engine::{Engine, Options},
    input::InputHub,
    panel::PanelFeed,
};
use smallvec::SmallVec;
use std::{
    sync::{Arc, Mutex, atomic::AtomicU32},
    thread,
    time::{Duration, Instant},
};

const LCD_BUFFER_WIDTH: u32 = 128;
const LCD_BUFFER_HEIGHT: u32 = 64;
const DEFAULT_BUTTON_PRESS_TICKS: u32 = 50;
#[cfg(target_os = "macos")]
const AUDIO_INPUT_SHORTCUT: &str = "cmd-alt-i";
#[cfg(not(target_os = "macos"))]
const AUDIO_INPUT_SHORTCUT: &str = "ctrl-alt-i";

fn startup_key_targets(
    model: l6fw::Model,
    layout: &Layout,
    pressed: &[Arc<std::sync::atomic::AtomicBool>],
) -> Vec<u32> {
    if model != l6fw::Model::L6 {
        return Vec::new();
    }
    layout
        .buttons
        .iter()
        .filter_map(|(control, _)| {
            pressed[control.id as usize]
                .load(std::sync::atomic::Ordering::Relaxed)
                .then_some(control.id)
        })
        .collect()
}

fn queue_startup_keys(engine: &Engine, controls: &InputHub, targets: &[u32]) -> Result<(), String> {
    let main_before = controls.main.snapshot().applied;
    let panel_before = controls.panel.snapshot().applied;
    let main_expected = targets
        .iter()
        .filter(|target| matches!(target, 0 | 4 | 5 | 48..=53))
        .count() as u64;
    let panel_expected = targets.len() as u64 - main_expected;
    for target in targets {
        // TAP acknowledgements wait for the guest virtual clock, which is
        // paused until startup keys have been queued. DOWN is acknowledged as
        // soon as QEMU records the physical level and stays held into boot.
        controls
            .down(*target, 10_000)
            .map_err(|error| error.to_string())?;
    }

    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        let main = controls.main.snapshot();
        let panel = controls.panel.snapshot();
        if !main.connected || !panel.connected {
            return Err(format!(
                "startup key input disconnected: MAIN={main:?}, panel={panel:?}"
            ));
        }
        if main.applied >= main_before + main_expected
            && panel.applied >= panel_before + panel_expected
        {
            break;
        }
        if Instant::now() >= deadline {
            return Err(format!(
                "startup key input was not applied: MAIN={main:?}, panel={panel:?}"
            ));
        }
        thread::sleep(Duration::from_millis(2));
    }
    for client in &engine.management {
        client.resume().map_err(|error| error.to_string())?;
    }
    Ok(())
}

fn model_name(model: l6fw::Model) -> &'static str {
    match model {
        l6fw::Model::L6 => "L6",
        l6fw::Model::L6max => "L6max",
    }
}

actions!(
    l6max,
    [
        OpenFirmware,
        OpenSdFolder,
        Quit,
        ConnectUsb,
        DisconnectUsb,
        ConnectMidi,
        DisconnectMidi,
        EjectSdCard,
        InsertSdCard,
        OpenPatchesWindow,
        OpenAudioWindow,
        OpenDebugWindow,
        PlayAudioInputs,
        PauseAudioInputs,
        StopAudioInputs,
        RewindAudioInputs
    ]
);

/// The emulator state the menu bar follows.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct MenuState {
    /// Whether the emulated USB cable and MIDI jacks are connected.
    usb: bool,
    midi: bool,
    /// Whether a card is in the slot, and whether an ejected one can go back.
    card: bool,
    ejected_card: bool,
    /// Whether the audio inputs are playing.
    playing: bool,
}

/// The menu bar. Items that toggle state offer only the action that changes the
/// current state. Without firmware selection, Open Firmware and Use SD Card
/// Folder have no handler, which is what disables them: AppKit's menu
/// validation overrides `MenuItem::disabled`.
fn app_menus(state: MenuState) -> Vec<Menu> {
    let usb = if state.usb {
        MenuItem::action("Disconnect USB", DisconnectUsb)
    } else {
        MenuItem::action("Connect USB", ConnectUsb)
    };
    let midi = if state.midi {
        MenuItem::action("Disconnect MIDI", DisconnectMidi)
    } else {
        MenuItem::action("Connect MIDI", ConnectMidi)
    };
    let mut file = vec![
        MenuItem::action("Open Firmware…", OpenFirmware),
        MenuItem::action("Firmware Patches…", OpenPatchesWindow),
        MenuItem::action("Use SD Card Folder…", OpenSdFolder),
    ];
    if state.card {
        file.push(MenuItem::action("Eject SD Card", EjectSdCard));
    } else if state.ejected_card {
        file.push(MenuItem::action("Insert SD Card", InsertSdCard));
    }
    let play = if state.playing {
        MenuItem::action("Pause", PauseAudioInputs)
    } else {
        MenuItem::action("Play", PlayAudioInputs)
    };
    vec![
        Menu::new("L6 Emulator").items([MenuItem::action("Quit L6 Emulator", Quit)]),
        Menu::new("File").items(file),
        Menu::new("Audio Input").items([
            MenuItem::action("Channels and Playback…", OpenAudioWindow),
            MenuItem::separator(),
            play,
            MenuItem::action("Stop", StopAudioInputs),
            MenuItem::action("Rewind", RewindAudioInputs),
        ]),
        Menu::new("Connections").items([usb, midi]),
        Menu::new("Debug").items([MenuItem::action("FreeRTOS…", OpenDebugWindow)]),
    ]
}

/// A message shown along the top of the main window, over the jacks rather than
/// the controls. Errors and hints stay until resolved; confirmations fade.
struct Notice {
    text: SharedString,
    error: bool,
    sticky: bool,
    shown: Instant,
}

/// How long a confirmation stays.
const NOTICE_SECONDS: u64 = 3;

/// Centre a notice on the model's nameplate, inside the scaled panel.
pub(crate) fn notice_anchor(model: l6fw::Model, scale: f32) -> gpui::Div {
    let plate = components::panel::nameplate(model);
    let (x, y) = (plate.x + plate.width / 2.0, plate.y + plate.height / 2.0);
    div()
        .absolute()
        .left(px(x * scale - 300.0))
        .top(px(y * scale - 30.0))
        .w(px(600.0))
        .h(px(60.0))
        .flex()
        .items_center()
        .justify_center()
}

/// The notice element, shared with headless rendering.
pub(crate) fn notice_view(text: SharedString, error: bool) -> Alert {
    let (background, border) = if error {
        (0x3a1c22, 0x7a3a40)
    } else {
        (0x171f30, 0x34405c)
    };
    let alert = if error {
        Alert::error("emulator-notice", text)
    } else {
        Alert::info("emulator-notice", text)
    };
    alert
        .with_size(gpui_component::Size::Small)
        .icon(Icon::default().w(px(1.0)).h(px(1.0)))
        .w_auto()
        .max_w(px(560.0))
        .pl(px(8.5))
        .pr(px(15.5))
        .text_center()
        .bg(rgb(background))
        .border_color(rgb(border))
}

fn open_firmware_selection_dialog(
    window: &mut Window,
    cx: &mut App,
    panel_view: Entity<NativePanel>,
    error: Option<String>,
    has_firmware: bool,
) {
    let description: SharedString = match error {
        Some(error) => format!("{error}\nChoose another firmware file to try again.").into(),
        None if has_firmware => {
            "Choose another L6 or L6max firmware update. The current firmware will keep running until it is ready.".into()
        }
        None => "Choose your L6 or L6max firmware update to start the emulator. Firmware is not included.".into(),
    };

    window.open_alert_dialog(cx, move |alert, _, _| {
        let action_view = panel_view.clone();
        let alert = alert
            .title(div().text_2xl().child("Select firmware"))
            .description(description.clone())
            .centered()
            .width(px(420.0))
            .entrance(DialogEntrance::Fade)
            .keyboard(false)
            .ok_text(if has_firmware {
                "Choose firmware…"
            } else {
                "Select firmware…"
            })
            .on_ok(move |_, _, cx| {
                action_view.update(cx, |panel, cx| {
                    panel.selection_dialog_open = false;
                    panel.choose_firmware(cx);
                });
                true
            });

        if has_firmware {
            let keep_view = panel_view.clone();
            alert
                .confirm()
                .cancel_text("Keep current firmware")
                .on_cancel(move |_, _, cx| {
                    keep_view.update(cx, |panel, cx| {
                        panel.firmware_error = None;
                        panel.selection_dialog_open = false;
                        cx.notify();
                    });
                    true
                })
        } else {
            alert
        }
    });
}

fn open_patch_application_dialog(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, _| {
        dialog
            .centered()
            .width(px(420.0))
            .entrance(DialogEntrance::Fade)
            .keyboard(false)
            .overlay_closable(false)
            .close_button(false)
            .child(
                div()
                    .w_full()
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(ShimmerText::new("Applying patches...").font_semibold()),
            )
    });
}

struct NativePanel {
    /// The model the window is sized for.
    window_model: l6fw::Model,
    window_settling_frames: u8,
    audio_window: Option<gpui::WindowHandle<Root>>,
    debug_window: Option<gpui::WindowHandle<Root>>,
    patches_window: Option<gpui::WindowHandle<Root>>,
    root_window: Option<gpui::WindowHandle<Root>>,
    /// The card taken out with Eject SD Card, which Insert SD Card puts back.
    ejected_card: Option<std::path::PathBuf>,
    notice: Option<Notice>,
    /// Set while a restart for a new patch selection runs in the background.
    applying_patches: bool,
    patch_application_dialog_open: bool,
    patch_error: Option<String>,
    /// The engine that restart is starting, locked for as long as it takes.
    starting_engine: Arc<Mutex<Option<Engine>>>,
    /// Files assigned to input channels, by one-based channel.
    audio_patch: std::collections::BTreeMap<u32, std::path::PathBuf>,
    /// Set while files convert, with each channel's progress.
    audio_conversion: Option<Arc<Mutex<std::collections::BTreeMap<u32, f32>>>>,
    /// The guest restarted, so its channels need the patch applied.
    audio_sync_needed: bool,
    audio_length_ms: u32,
    audio_error: Option<String>,
    layout: Layout,
    model: l6fw::Model,
    bundle: Option<bundle::Bundle>,
    firmware_error: Option<String>,
    selection_dialog_open: bool,
    choosing_firmware: bool,
    importing_sd: bool,
    display: Option<PanelFeed>,
    frame: Arc<RenderImage>,
    last_frame: [u8; 1024],
    last_control_revision: Option<(
        u64,
        [u16; 5],
        bool,
        [bool; l6max_host::controls::INPUT_COUNT],
        [bool; 13],
    )>,
    status: SharedString,
    controls: Option<Arc<InputHub>>,
    button_pressed: [Arc<std::sync::atomic::AtomicBool>; l6max_host::controls::INPUT_COUNT],
    scenario_press_duration: Arc<AtomicU32>,
    knob_drags: [Arc<Mutex<KnobInput>>; 13],
    _qemu: Option<Engine>,
    options: Options,
    powered_off: bool,
    powered_off_signal: Arc<std::sync::atomic::AtomicBool>,
    power_on_requested: Arc<std::sync::atomic::AtomicBool>,
    physical_analog: [u16; 5],
    scenario_smoke: Option<smoke_core::Runner>,
    bundle_smoke: Option<bundle_smoke::BundleSmoke>,
    menu_smoke: Option<menu_smoke::MenuSmoke>,
}

fn defer_panel_update(
    cx: &mut App,
    view: &Entity<NativePanel>,
    update: impl FnOnce(&mut NativePanel, &mut Context<NativePanel>) + 'static,
) {
    let view = view.clone();
    cx.defer(move |cx| view.update(cx, update));
}

fn should_show_firmware_dialog(
    has_bundle: bool,
    dialog_open: bool,
    choosing_firmware: bool,
    applying_patches: bool,
    waiting_for_startup_firmware: bool,
    has_error: bool,
) -> bool {
    has_bundle
        && !dialog_open
        && !choosing_firmware
        && !applying_patches
        && (waiting_for_startup_firmware || has_error)
}

impl NativePanel {
    fn firmware_dialog_state(&self) -> Option<(Option<String>, bool)> {
        let should_show = should_show_firmware_dialog(
            self.bundle.is_some(),
            self.selection_dialog_open,
            self.choosing_firmware,
            self.applying_patches,
            self.controls.is_none() && !self.powered_off,
            self.firmware_error.is_some(),
        );
        should_show.then(|| (self.firmware_error.clone(), self.controls.is_some()))
    }

    fn panel_data(&self) -> components::panel::PanelData {
        let switches = std::array::from_fn(|id| {
            self.button_pressed[id].load(std::sync::atomic::Ordering::Relaxed)
        });
        self.display
            .as_ref()
            .map(|feed| feed.data(switches, !self.powered_off))
            .unwrap_or(components::panel::PanelData {
                switches,
                analog: self.physical_analog,
                powered: !self.powered_off,
                ..Default::default()
            })
    }

    fn panel_interactions(&self, scale: f32) -> components::panel::PanelInteractions {
        use std::sync::atomic::Ordering;

        let model = self.model;
        let pressed: Arc<Vec<_>> = Arc::new(self.button_pressed.iter().cloned().collect());
        let controls = self.controls.clone();
        let powered_off = self.powered_off_signal.clone();
        let power_on_requested = self.power_on_requested.clone();
        let scenario_press_duration = self.scenario_press_duration.clone();
        let down_pressed = pressed.clone();
        let down_controls = controls.clone();
        let down_powered_off = powered_off.clone();
        let down_power_on_requested = power_on_requested.clone();
        let button_down = Arc::new(move |id: u32, is_switch: bool| {
            let id = id as usize;
            if down_powered_off.load(Ordering::Relaxed) {
                if id == 53 {
                    down_power_on_requested.store(true, Ordering::Relaxed);
                } else if model == l6fw::Model::L6 {
                    down_pressed[id].fetch_xor(true, Ordering::Relaxed);
                }
                return;
            }
            if is_switch {
                let was_down = down_pressed[id].fetch_xor(true, Ordering::Relaxed);
                if let Some(controls) = &down_controls {
                    let result = if was_down {
                        controls.up(id as u32)
                    } else {
                        controls.down(id as u32, 0)
                    };
                    if let Err(error) = result {
                        tracing::error!(%error, "Switch failed");
                    }
                }
                return;
            }
            down_pressed[id].store(true, Ordering::Relaxed);
            if let Some(controls) = &down_controls {
                let requested = scenario_press_duration.swap(0, Ordering::Relaxed);
                let duration = if requested != 0 {
                    requested
                } else {
                    match (model, id) {
                        (l6fw::Model::L6, 53) => 500,
                        (l6fw::Model::L6max, 53) => 4_000,
                        _ => DEFAULT_BUTTON_PRESS_TICKS,
                    }
                };
                if let Err(error) = controls.down(id as u32, duration) {
                    tracing::error!(%error, "Button down failed");
                }
            }
        });

        let up_pressed = pressed;
        let up_controls = controls;
        let up_powered_off = powered_off;
        let button_up = Arc::new(move |id: u32| {
            let id = id as usize;
            if up_powered_off.load(Ordering::Relaxed)
                || !up_pressed[id].swap(false, Ordering::Relaxed)
            {
                return;
            }
            if let Some(controls) = &up_controls {
                if let Err(error) = controls.up(id as u32) {
                    tracing::error!(%error, "Button up failed");
                }
            }
        });

        let switch_down = button_down.clone();
        let switch_toggle = Arc::new(move |id: u32| switch_down(id, true));

        let drag_states = Arc::new(self.knob_drags.clone());
        let drag_controls = self.controls.clone();
        let drag_start_states = drag_states.clone();
        let encoder_drag_start = Arc::new(move |channel: usize, x: f32, y: f32| {
            drag_start_states[channel].lock().unwrap().start(x, y);
        });
        let drag_move_states = drag_states.clone();
        let move_controls = drag_controls.clone();
        let encoder_drag_move = Arc::new(move |channel: usize, dragging: bool, x: f32, y: f32| {
            let mut drag = drag_move_states[channel].lock().unwrap();
            if !dragging {
                drag.stop();
                return;
            }
            let steps = drag.drag(x, y, 8.0 * scale);
            if steps != 0 {
                if let Some(controls) = &move_controls {
                    if let Err(error) = controls.knob(channel, steps) {
                        tracing::error!(%error, "Encoder drag failed");
                    }
                }
            }
        });
        let scroll_states = drag_states.clone();
        let scroll_controls = drag_controls.clone();
        let encoder_scroll = Arc::new(move |channel: usize, delta: f32| {
            let steps = scroll_states[channel].lock().unwrap().scroll(delta);
            if steps != 0 {
                if let Some(controls) = &scroll_controls {
                    if let Err(error) = controls.knob(channel, steps) {
                        tracing::error!(%error, "Encoder scroll failed");
                    }
                }
            }
        });
        let end_states = drag_states;
        let encoder_drag_end =
            Arc::new(move |channel: usize| end_states[channel].lock().unwrap().stop());

        components::panel::PanelInteractions {
            button_down,
            button_up,
            switch_toggle,
            encoder_drag_start,
            encoder_drag_move,
            encoder_scroll,
            encoder_drag_end,
        }
    }

    fn choose_firmware(&mut self, cx: &mut Context<Self>) {
        if self.bundle.is_none()
            || self.choosing_firmware
            || self.importing_sd
            || self.applying_patches
        {
            return;
        }
        self.choosing_firmware = true;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select L6 or L6max firmware".into()),
        });
        let panel_view = cx.entity();
        let root_window = self.root_window;
        cx.spawn(async move |_this, cx| {
            let selection = prompt.await;
            let dialog_state = panel_view.update(cx, |panel, cx| {
                panel.choosing_firmware = false;
                let mut reopen = false;
                match selection {
                    Ok(Ok(Some(paths))) => {
                        if let Some(path) = paths.first() {
                            if let Err(error) = panel.load_firmware(path) {
                                panel.firmware_error = Some(error);
                                reopen = true;
                            }
                        } else {
                            reopen = panel.controls.is_none();
                        }
                    }
                    Ok(Ok(None)) => reopen = panel.controls.is_none(),
                    Ok(Err(error)) => {
                        panel.firmware_error = Some(error.to_string());
                        reopen = true;
                    }
                    Err(error) => {
                        panel.firmware_error = Some(error.to_string());
                        reopen = true;
                    }
                }
                reopen |= panel.firmware_error.is_some();
                let dialog_state =
                    reopen.then(|| (panel.firmware_error.clone(), panel.controls.is_some()));
                panel.selection_dialog_open = reopen;
                cx.notify();
                dialog_state
            });
            if let (Some((error, has_firmware)), Some(root_window)) = (dialog_state, root_window) {
                let panel_view = panel_view.clone();
                let _ = cx.update_window(root_window.into(), move |_, window, cx| {
                    window.close_dialog(cx);
                    open_firmware_selection_dialog(window, cx, panel_view, error, has_firmware);
                });
            }
        })
        .detach();
        cx.notify();
    }

    fn choose_sd_folder(&mut self, cx: &mut Context<Self>) {
        if self.bundle.is_none()
            || self.choosing_firmware
            || self.importing_sd
            || self.applying_patches
        {
            return;
        }
        if self.controls.is_none() {
            self.report("Select firmware before adding an SD card.", true);
            cx.notify();
            return;
        }
        self.choosing_firmware = true;
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Use as SD card".into()),
        });
        cx.spawn(async move |this, cx| {
            let selected = prompt.await;
            let path = match selected {
                Ok(Ok(Some(paths))) => paths.into_iter().next(),
                Ok(Ok(None)) => None,
                result => {
                    let _ = this.update(cx, |panel, cx| {
                        panel.report(format!("Could not select SD folder: {result:?}"), true);
                        cx.notify();
                    });
                    None
                }
            };
            let image = this
                .update(cx, |panel, cx| {
                    panel.choosing_firmware = false;
                    if path.is_none() {
                        return None;
                    }
                    panel.importing_sd = true;
                    panel.status = "Importing SD card folder…".into();
                    cx.notify();
                    Some(panel.new_sd_image())
                })
                .ok()
                .flatten();
            if let (Some(folder), Some(image)) = (path, image) {
                let model = this.update(cx, |panel, _| panel.model).ok();
                let model = model.unwrap_or(l6fw::Model::L6max);
                let result = cx
                    .background_executor()
                    .spawn(async move {
                        l6max_host::demo_sd::from_directory(&image, &folder, model)
                            .map(|()| image)
                            .map_err(|error| error.to_string())
                    })
                    .await;
                let _ = this.update(cx, |panel, cx| {
                    panel.importing_sd = false;
                    let result = result.and_then(|image| panel.use_sd_image(image));
                    if let Err(error) = result {
                        panel.report(format!("SD card folder: {error}"), true);
                    }
                    cx.notify();
                });
            }
        })
        .detach();
    }

    /// Open the firmware patches window, or bring it forward if it is already open.
    fn open_patches_window(&mut self, cx: &mut Context<Self>) {
        if self.applying_patches {
            return;
        }
        if self.patches_window.is_some_and(|window| {
            window
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        }) {
            return;
        }
        // Opening draws the window, which reads this panel: finish this update first.
        let panel = cx.entity();
        cx.defer(move |cx| {
            let bounds = Bounds::centered(
                None,
                size(px(patches_window::WIDTH), px(patches_window::HEIGHT)),
                cx,
            );
            let view = panel.clone();
            let window = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    is_resizable: true,
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("Firmware Patches");
                    let patches = cx.new(|cx| patches_window::PatchesWindow::new(view, cx));
                    cx.new(|cx| Root::new(patches, window, cx))
                },
            );
            panel.update(cx, |panel, cx| match window {
                Ok(window) => panel.patches_window = Some(window),
                Err(error) => {
                    panel.report(format!("Could not open the patches window: {error}"), true);
                    cx.notify();
                }
            });
        });
    }

    /// The patches the configuration lists for this model.
    fn saved_patches(&self) -> Vec<String> {
        self.options
            .config
            .as_ref()
            .map_or_else(Vec::new, |config| config.patches(self.model).to_vec())
    }

    /// The patches the configuration loads from this model's SD card.
    fn saved_sd_patches(&self) -> Vec<String> {
        self.options
            .config
            .as_ref()
            .map_or_else(Vec::new, |config| config.sd_patches(self.model).to_vec())
    }

    /// Restart the guest running `selection` without blocking the UI, and save the
    /// choice once it has started. A selection that cannot apply keeps the guest running.
    fn apply_patches(&mut self, selection: patches_window::Selection, cx: &mut Context<Self>) {
        if self.applying_patches {
            return;
        }
        self.applying_patches = true;
        self.patch_application_dialog_open = true;
        self.patch_error = None;
        cx.notify();
        let root_window = self.root_window;
        let panel_view = cx.entity();
        cx.defer(move |cx| {
            if !panel_view.read(cx).patch_application_dialog_open {
                return;
            }
            if let Some(root_window) = root_window {
                let _ = cx.update_window(root_window.into(), move |_, window, cx| {
                    open_patch_application_dialog(window, cx);
                });
            }
        });
        let model = self.model;
        let patches_window::Selection {
            firmware: selected,
            sd_card: sd_selected,
            effect_replacements,
        } = selection;
        let mut options = self.options.clone();
        options.patches = Some(selected.clone());
        options.sd_patches = Some(sd_selected.clone());
        options.effect_replacements = Some(effect_replacements.clone());
        let previous = (
            self.options.patches.clone(),
            self.options.sd_patches.clone(),
            self.options.effect_replacements.clone(),
        );
        let starting = self.starting_engine.clone();
        cx.spawn(async move |this, cx| {
            let checked = {
                let (options, selected) = (options.clone(), selected.clone());
                let sd_selected = sd_selected.clone();
                cx.background_spawn(async move {
                    l6max_host::firmware_patches::check(&options, model, &selected, &sd_selected)
                })
                .await
            };
            let result = match checked {
                Err(error) => Err(error),
                Ok(()) => {
                    let Ok((old, start, startup_keys)) = this.update(cx, |panel, cx| {
                        panel.physical_analog = [512; 5];
                        let old = panel.stop_guest(options);
                        let (start, startup_keys) = panel.start_options();
                        cx.notify();
                        (old, start, startup_keys)
                    }) else {
                        return;
                    };
                    let started = cx
                        .background_spawn(async move {
                            // Quitting waits on this, so that no QEMU outlives the app.
                            let mut engine = starting.lock().unwrap();
                            drop(old);
                            *engine = Some(Engine::start(&start)?);
                            Ok::<_, String>(())
                        })
                        .await;
                    let adopted = this.update(cx, |panel, _| {
                        started.and_then(|()| {
                            let engine = panel.starting_engine.lock().unwrap().take().unwrap();
                            panel.adopt_engine(engine, &startup_keys)?;
                            if let Some(path) = panel.options.config_path.clone() {
                                l6max_host::config::save_patches(
                                    &path,
                                    panel.model,
                                    &selected,
                                    &sd_selected,
                                    &effect_replacements,
                                )?;
                                panel.options.reload_config()?;
                                panel.options.patches = None;
                                panel.options.sd_patches = None;
                                panel.options.effect_replacements = None;
                            }
                            Ok(())
                        })
                    });
                    let Ok(adopted) = adopted else {
                        return;
                    };
                    adopted
                }
            };
            let close_dialog = this.update(cx, |panel, cx| {
                panel.applying_patches = false;
                let close_dialog =
                    std::mem::replace(&mut panel.patch_application_dialog_open, false);
                if let Err(error) = result {
                    (
                        panel.options.patches,
                        panel.options.sd_patches,
                        panel.options.effect_replacements,
                    ) = previous;
                    // With no guest left, the main window has to say why.
                    if panel.controls.is_none() {
                        panel.firmware_error = Some(error.clone());
                    }
                    panel.patch_error = Some(error);
                    panel.open_patches_window(cx);
                }
                cx.notify();
                close_dialog
            });
            if matches!(close_dialog, Ok(true))
                && let Some(root_window) = root_window
            {
                let _ = cx.update_window(root_window.into(), |_, window, cx| {
                    window.close_dialog(cx);
                });
            }
        })
        .detach();
    }

    /// Open the audio input window, or bring it forward if it is already open.
    fn open_audio_window(&mut self, cx: &mut Context<Self>) {
        if self.audio_window.is_some_and(|window| {
            window
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        }) {
            return;
        }
        // Opening draws the window, which reads this panel: finish this update first.
        let panel = cx.entity();
        cx.defer(move |cx| {
            let bounds = Bounds::centered(None, size(px(audio_window::WIDTH), px(520.0)), cx);
            let view = panel.clone();
            let window = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    is_resizable: false,
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("Audio Input");
                    let audio = cx.new(|cx| audio_window::AudioWindow::new(view, cx));
                    cx.new(|cx| Root::new(audio, window, cx))
                },
            );
            panel.update(cx, |panel, cx| match window {
                Ok(window) => panel.audio_window = Some(window),
                Err(error) => {
                    panel.report(format!("Could not open the audio window: {error}"), true);
                    cx.notify();
                }
            });
        });
    }

    fn open_debug_window(&mut self, cx: &mut Context<Self>) {
        if self.debug_window.is_some_and(|window| {
            window
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        }) {
            return;
        }
        let panel = cx.entity();
        cx.defer(move |cx| {
            let bounds = Bounds::centered(None, size(px(760.0), px(600.0)), cx);
            let view = panel.clone();
            let window = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    is_resizable: true,
                    ..Default::default()
                },
                |window, cx| {
                    window.set_window_title("FreeRTOS");
                    let debug = cx.new(|cx| debug_window::DebugWindow::new(view, window, cx));
                    cx.new(|cx| Root::new(debug, window, cx))
                },
            );
            panel.update(cx, |panel, cx| match window {
                Ok(window) => panel.debug_window = Some(window),
                Err(error) => {
                    panel.report(format!("Could not open FreeRTOS window: {error}"), true);
                    cx.notify();
                }
            });
        });
    }

    /// The assigned files as the configuration lists them.
    fn saved_audio_patch(&self) -> std::collections::BTreeMap<u32, std::path::PathBuf> {
        self.options
            .config
            .as_ref()
            .and_then(|config| config.input_patch_paths(self.model))
            .unwrap_or_default()
    }

    /// Each converting or converted channel's progress in this conversion.
    fn audio_progress(&self) -> std::collections::BTreeMap<u32, f32> {
        self.audio_conversion
            .as_ref()
            .map_or_else(Default::default, |progress| {
                progress.lock().unwrap().clone()
            })
    }

    fn audio_position(&self) -> (u32, bool) {
        self.controls.as_ref().map_or((0, false), |controls| {
            let status = controls.main.snapshot();
            (status.audio_input_position_ms, status.audio_input_playing)
        })
    }

    /// Assign the chosen files to the input channels in name order, from channel 1.
    fn assign_audio_inputs(&mut self, cx: &mut Context<Self>) {
        let channels = l6max_host::controls::audio_input_channels(self.model);
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(format!("Assign up to {channels} WAV files to channels").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = prompt.await else {
                return;
            };
            paths.sort();
            let _ = this.update(cx, |panel, cx| {
                if paths.len() > channels as usize {
                    panel.audio_error =
                        Some(format!("Choose at most {channels} files for this model."));
                    cx.notify();
                    return;
                }
                panel.assign_audio_patch((1..).zip(paths).collect(), cx);
            });
        })
        .detach();
    }

    fn choose_audio_file(&mut self, channel: u32, cx: &mut Context<Self>) {
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(format!("Choose a WAV file for channel {channel}").into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            if let Some(path) = paths.into_iter().next() {
                let _ = this.update(cx, |panel, cx| {
                    panel.set_audio_file(channel, Some(path), cx)
                });
            }
        })
        .detach();
    }

    fn set_audio_file(
        &mut self,
        channel: u32,
        file: Option<std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let mut patch = self.audio_patch.clone();
        match file {
            Some(file) => patch.insert(channel, file),
            None => patch.remove(&channel),
        };
        self.assign_audio_patch(patch, cx);
    }

    fn clear_audio_inputs(&mut self, cx: &mut Context<Self>) {
        self.assign_audio_patch(Default::default(), cx);
    }

    /// Save a patch and bring the channels in line with it.
    fn assign_audio_patch(
        &mut self,
        patch: std::collections::BTreeMap<u32, std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let saved = self.options.config_path.clone().map_or(Ok(()), |path| {
            l6max_host::config::save_input_patch(&path, self.model, &patch)
                .and_then(|()| self.options.reload_config())
        });
        self.audio_patch = patch;
        match saved {
            Ok(()) => self.sync_audio_inputs(cx),
            Err(error) => self.audio_error = Some(error),
        }
        cx.notify();
    }

    /// Convert changed files in the background, then have the running guest map them.
    fn sync_audio_inputs(&mut self, cx: &mut Context<Self>) {
        if self.audio_conversion.is_some() {
            return;
        }
        self.audio_error = None;
        let patch = self.audio_patch.clone();
        let directory = self.options.audio_input_directory();
        let channels = l6max_host::controls::audio_input_channels(self.model);
        // A conversion shows its progress, so bring the window up for it.
        match l6max_host::audio_input::stale_channels(&directory, &patch) {
            Ok(stale) if !stale.is_empty() => self.open_audio_window(cx),
            Ok(_) => {}
            Err(error) => {
                self.open_audio_window(cx);
                self.audio_error = Some(error);
                return;
            }
        }
        let progress: Arc<Mutex<std::collections::BTreeMap<u32, f32>>> = Default::default();
        self.audio_conversion = Some(progress.clone());
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let result = l6max_host::audio_input::apply_patch_with_progress(
                        &directory,
                        channels,
                        &patch,
                        &|channel, fraction| {
                            progress.lock().unwrap().insert(channel, fraction);
                        },
                    );
                    (
                        result,
                        l6max_host::audio_input::length_ms(&directory, channels),
                    )
                })
                .await;
            let _ = this.update(cx, |panel, cx| {
                panel.audio_conversion = None;
                panel.audio_length_ms = result.1;
                if let Err(error) = result.0.and_then(|()| panel.load_audio_inputs()) {
                    panel.audio_error = Some(error);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Map the assigned channels and drop the rest.
    fn load_audio_inputs(&self) -> Result<(), String> {
        let Some(controls) = &self.controls else {
            return Ok(());
        };
        for channel in 1..=l6max_host::controls::audio_input_channels(self.model) {
            controls
                .main
                .audio_input_load(channel - 1, self.audio_patch.contains_key(&channel))
                .map_err(|error| error.to_string())?;
        }
        Ok(())
    }

    fn audio_input_seek(&mut self, position_ms: i32, cx: &mut Context<Self>) {
        if let Some(controls) = &self.controls {
            if let Err(error) = controls
                .main
                .audio_input_transport(l6max_host::protocol::AUDIO_INPUT_SEEK, position_ms)
            {
                self.audio_error = Some(format!("Audio playback failed: {error}"));
                cx.notify();
            }
        }
    }

    fn audio_input_transport(&mut self, command: u32, cx: &mut Context<Self>) {
        let Some(inputs) = self
            ._qemu
            .as_ref()
            .and_then(|engine| engine.inputs.as_ref())
        else {
            return;
        };
        if let Err(error) = inputs.main.audio_input_transport(command, 0) {
            self.report(format!("Audio playback failed: {error}"), true);
            cx.notify();
        }
    }

    /// Like plugging in the USB cable: neither needs the engine to restart,
    /// mirroring how the real hardware's USB and MIDI jacks can be connected
    /// or disconnected at any time.
    fn connect_usb(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self._qemu.as_mut() else {
            return;
        };
        match engine.connect_usb() {
            Ok(()) => self.report("USB connected", false),
            Err(error) => self.report(format!("USB connect failed: {error}"), true),
        }
        cx.notify();
    }
    fn disconnect_usb(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self._qemu.as_mut() else {
            return;
        };
        engine.disconnect_usb();
        self.report("USB disconnected", false);
        cx.notify();
    }
    fn connect_midi(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self._qemu.as_ref() else {
            return;
        };
        engine.connect_midi();
        self.report("MIDI IN/OUT jacks connected", false);
        cx.notify();
    }
    fn disconnect_midi(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self._qemu.as_ref() else {
            return;
        };
        engine.disconnect_midi();
        self.report("MIDI IN/OUT jacks disconnected", false);
        cx.notify();
    }

    /// Show the result of an action in the window, and in its title.
    fn report(&mut self, text: impl Into<SharedString>, error: bool) {
        let text = text.into();
        self.status = text.clone();
        self.notice = Some(Notice {
            text,
            error,
            sticky: error,
            shown: Instant::now(),
        });
    }

    /// Drop a confirmation once it has been read. Returns whether one went.
    fn expire_notice(&mut self) -> bool {
        let expired = self.notice.as_ref().is_some_and(|notice| {
            !notice.sticky && notice.shown.elapsed() >= Duration::from_secs(NOTICE_SECONDS)
        });
        if expired {
            self.notice = None;
        }
        expired
    }

    /// The state the menu bar shows.
    fn menu_state(&self) -> MenuState {
        let (usb, midi) = self._qemu.as_ref().map_or((false, false), |engine| {
            (engine.usb_connected(), engine.midi_connected())
        });
        MenuState {
            usb,
            midi,
            card: self.controls.is_some() && self.options.sd_image.is_some(),
            ejected_card: self.controls.is_some() && self.ejected_card.is_some(),
            playing: self.audio_position().1,
        }
    }

    /// Like pulling the SD card out of the slot: no engine restart needed.
    fn eject_sd_card(&mut self, cx: &mut Context<Self>) {
        let Some(engine) = self._qemu.as_ref() else {
            return;
        };
        match engine.eject_sd() {
            Ok(()) => {
                self.ejected_card = self.options.sd_image.take();
                self.report("SD card ejected", false);
            }
            Err(error) => self.report(format!("Eject SD card failed: {error}"), true),
        }
        cx.notify();
    }

    /// Put the card ejected last back in the slot.
    fn insert_sd_card(&mut self, cx: &mut Context<Self>) {
        let Some(card) = self.ejected_card.clone() else {
            return;
        };
        match self.use_sd_image(card) {
            Ok(()) => self.report("SD card inserted", false),
            Err(error) => self.report(format!("Insert SD card failed: {error}"), true),
        }
        cx.notify();
    }

    fn new_sd_image(&self) -> std::path::PathBuf {
        let root = self.bundle.as_ref().unwrap().data.join("cards");
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        root.join(format!("card-{stamp}-{}.img", std::process::id()))
    }

    fn use_sd_image(&mut self, image: std::path::PathBuf) -> Result<(), String> {
        let engine = self._qemu.as_ref().ok_or("no running engine")?;
        // The Patch loader scans the card when it mounts, so a new card needs
        // the selected patches before it goes in. With none selected, the card
        // is used as it is.
        let effect_replacements = self.options.selected_effect_replacements(self.model);
        let (_, sd_selected) = l6max_host::firmware_patches::installation_patches(
            &self.options.selected_patches(self.model),
            &self.options.selected_sd_patches(self.model),
            &effect_replacements,
        )?;
        if !sd_selected.is_empty() || !effect_replacements.is_empty() {
            l6max_host::sd_patches::install(
                &image,
                self.model,
                &sd_selected,
                &effect_replacements,
            )?;
        }
        engine.insert_sd(&image)?;
        self.ejected_card = None;
        self.options.sd_image = Some(image.clone());
        self.options.no_sd = false;
        if let Some(path) = self.options.config_path.clone() {
            l6max_host::config::save_sd_card(&path, self.model, &image)?;
            self.options.reload_config()?;
        }
        self.firmware_error = None;
        Ok(())
    }

    fn load_firmware(&mut self, path: &std::path::Path) -> Result<(), String> {
        let bundle = self
            .bundle
            .as_ref()
            .ok_or("Not running from an app bundle")?;
        let mut options = self.options.clone();
        bundle.import(path, &mut options)?;
        let package = bundle::selected_package(&options.firmware_dir)?;
        configuration::configure_with_package(&mut options, Some(&package))
            .map_err(|e| e.to_string())?;
        self.physical_analog = [512; 5];
        self.restart_with_options(options)?;
        let bundle = self.bundle.as_ref().unwrap();
        bundle.remember(&mut self.options)?;
        self.firmware_error = None;
        Ok(())
    }

    fn restart_with_options(&mut self, options: Options) -> Result<(), String> {
        drop(self.stop_guest(options));
        self.power_on()
    }

    /// Stop using the running guest, and return it for the caller to shut down.
    fn stop_guest(&mut self, options: Options) -> Option<Engine> {
        if let (Some(test), Some(engine)) = (&mut self.scenario_smoke, &self._qemu) {
            test.capture_resources(
                &l6ctl::OwnedControl::new(engine),
                smoke_core::resources::Boundary::Restart,
            );
        }
        self.display.take();
        self.controls.take();
        let engine = self._qemu.take();
        self.options = options;
        for button in &self.button_pressed {
            button.store(false, std::sync::atomic::Ordering::Relaxed);
        }
        for drag in &self.knob_drags {
            drag.lock().unwrap().stop();
        }
        self.frame = Arc::new(RenderImage::new(SmallVec::new()));
        self.last_frame = [0; 1024];
        self.power_on_requested
            .store(false, std::sync::atomic::Ordering::Relaxed);
        engine
    }

    /// What the next engine starts with, and the startup keys to give it.
    fn start_options(&self) -> (Options, Vec<u32>) {
        let startup_keys = startup_key_targets(self.model, &self.layout, &self.button_pressed);
        let mut options = self.options.clone();
        options.defer_input_patch = true;
        if !startup_keys.is_empty() {
            options.start_paused = true;
        }
        (options, startup_keys)
    }

    fn power_on(&mut self) -> Result<(), String> {
        let (options, startup_keys) = self.start_options();
        let engine = Engine::start(&options)?;
        self.adopt_engine(engine, &startup_keys)
    }

    fn adopt_engine(&mut self, engine: Engine, startup_keys: &[u32]) -> Result<(), String> {
        if self.model != engine.model() {
            self.layout = Layout::for_model(engine.model());
        }
        self.model = engine.model();
        self.audio_patch = self.saved_audio_patch();
        self.audio_sync_needed = true;
        let controls = engine.inputs.clone().ok_or("QEMU unavailable")?;
        let display = PanelFeed::new(&engine)?;
        controls
            .restore_analog_positions(self.physical_analog)
            .map_err(|e| e.to_string())?;
        if !startup_keys.is_empty() {
            queue_startup_keys(&engine, &controls, startup_keys)?;
            for target in startup_keys {
                self.button_pressed[*target as usize]
                    .store(false, std::sync::atomic::Ordering::Relaxed);
            }
        }
        self.controls = Some(controls);
        self.display = Some(display);
        self._qemu = Some(engine);
        self.powered_off = false;
        self.powered_off_signal
            .store(false, std::sync::atomic::Ordering::Relaxed);
        self.status = "Starting firmware".into();
        // A hint about the stopped guest no longer applies; errors stay.
        self.notice = self.notice.take().filter(|notice| notice.error);
        Ok(())
    }

    fn refresh_power(&mut self) {
        if self.powered_off
            && self
                .power_on_requested
                .swap(false, std::sync::atomic::Ordering::Relaxed)
        {
            if let Err(error) = self.power_on() {
                self.report(format!("Power-on failed: {error}"), true);
            }
            return;
        }
        if !self
            .controls
            .as_ref()
            .is_some_and(|c| c.main.snapshot().powered_off)
        {
            return;
        }
        if let (Some(test), Some(engine)) = (&mut self.scenario_smoke, &self._qemu) {
            test.capture_resources(
                &l6ctl::OwnedControl::new(engine),
                smoke_core::resources::Boundary::Stop,
            );
        }
        self.physical_analog = self.controls.as_ref().unwrap().analog_positions();
        self.display.take();
        self.controls.take();
        drop(self._qemu.take());
        for (control, _) in &self.layout.buttons {
            if !control.switch {
                self.button_pressed[control.id as usize]
                    .store(false, std::sync::atomic::Ordering::Relaxed);
            }
        }
        for drag in &self.knob_drags {
            drag.lock().unwrap().stop();
        }
        self.frame = Arc::new(RenderImage::new(SmallVec::new()));
        self.last_frame = [0; 1024];
        self.powered_off = true;
        self.powered_off_signal
            .store(true, std::sync::atomic::Ordering::Relaxed);
        let hint = if self.model == l6fw::Model::L6 {
            "Powered off · select startup buttons, then press Power"
        } else {
            "Powered off · press Power to start"
        };
        self.report(hint, false);
        // The hint stays until power returns.
        if let Some(notice) = &mut self.notice {
            notice.sticky = true;
        }
    }
    fn refresh_frame(&mut self) -> bool {
        let Some(display) = &self.display else {
            return false;
        };
        let snapshot = match display.sample() {
            Ok(Some(frame)) => frame,
            Ok(None) => return false,
            Err(error) => {
                self.report(format!("Display disconnected: {error}"), true);
                return true;
            }
        };
        if snapshot == self.last_frame {
            return false;
        }
        let image = ImageBuffer::from_fn(LCD_BUFFER_WIDTH, LCD_BUFFER_HEIGHT, |x, y| {
            let index = ((63 - y as usize) / 8) * 128 + x as usize;
            let bit = (snapshot[index] >> ((63 - y as usize) % 8)) & 1;
            let [r, g, b] = if bit != 0 {
                [172, 207, 224]
            } else {
                [8, 12, 15]
            };
            // GPUI uploads RenderImage frames as BGRA, including this buffer.
            Rgba([b, g, r, 255])
        });
        let frame = Frame::new(image);
        self.last_frame.copy_from_slice(&snapshot);
        self.frame = Arc::new(RenderImage::new(SmallVec::from_elem(frame, 1)));
        self.status = if self.model == l6fw::Model::L6 {
            "Live L6 panel · verified controls".into()
        } else {
            "Live display · completed SPI transfers".into()
        };
        true
    }
}

impl Render for NativePanel {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let scale = (viewport.width.as_f32() / self.layout.width)
            .min(viewport.height.as_f32() / self.layout.height)
            .max(0.001);
        let panel_data = self.panel_data();
        let lcd = self.layout.lcd;
        let lcd_scale =
            (lcd.width / LCD_BUFFER_WIDTH as f32).min(lcd.height / LCD_BUFFER_HEIGHT as f32);
        let lcd_width = LCD_BUFFER_WIDTH as f32 * lcd_scale;
        let lcd_height = LCD_BUFFER_HEIGHT as f32 * lcd_scale;
        let interactions = self.panel_interactions(scale);
        let drag_move = interactions.encoder_drag_move.clone();
        let channels = components::layout::interactive_knob_indices(self.model);
        div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .size_full()
            .bg(rgb(0x000000))
            .on_mouse_move(move |event, _, _| {
                let position = event.position;
                for channel in &channels {
                    drag_move(
                        *channel,
                        event.dragging(),
                        position.x.as_f32(),
                        position.y.as_f32(),
                    );
                }
            })
            .child(
                div()
                    .relative()
                    .w(px(self.layout.width * scale))
                    .h(px(self.layout.height * scale))
                    .flex_shrink_0()
                    .child(components::panel::panel(
                        &self.layout,
                        scale,
                        panel_data,
                        self.model,
                        &interactions,
                    ))
                    .child(if self.model == l6fw::Model::L6max {
                        div()
                            .absolute()
                            .left(px(lcd.x * scale))
                            .top(px(lcd.y * scale))
                            .w(px(lcd.width * scale))
                            .h(px(lcd.height * scale))
                            .overflow_hidden()
                            .bg(rgb(0x050708))
                            .child(
                                img(ImageSource::Render(self.frame.clone()))
                                    .absolute()
                                    .left(px((lcd.width - lcd_width) * 0.5 * scale))
                                    .top(px((lcd.height - lcd_height) * 0.5 * scale))
                                    .w(px(lcd_width * scale))
                                    .h(px(lcd_height * scale))
                                    .object_fit(gpui::ObjectFit::Contain),
                            )
                    } else {
                        div()
                    })
                    .when_some(
                        self.notice
                            .as_ref()
                            .filter(|_| !self.applying_patches)
                            .map(|notice| (notice.text.clone(), notice.error)),
                        |element, (text, error)| {
                            element.child(
                                notice_anchor(self.model, scale).child(notice_view(text, error)),
                            )
                        },
                    ),
            )
    }
}

#[cfg(target_os = "macos")]
fn lock_window_shape(window: &mut Window, device_width: f32, device_height: f32) {
    use objc2_app_kit::NSView;
    use objc2_foundation::NSSize;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).expect("native window handle");
    if let RawWindowHandle::AppKit(handle) = handle.as_raw() {
        // SAFETY: GPUI supplies a live NSView handle, and this callback runs on
        // the AppKit main thread. The borrow does not outlive the window.
        let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
        if let Some(window) = view.window() {
            window.setContentAspectRatio(NSSize::new(device_width as f64, device_height as f64));
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn lock_window_shape(_window: &mut Window, _device_width: f32, _device_height: f32) {}

#[cfg(target_os = "macos")]
fn configure_window(window: &mut Window, device_width: f32, device_height: f32) {
    use objc2_app_kit::NSView;
    use objc2_foundation::NSSize;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = HasWindowHandle::window_handle(window).expect("native window handle");
    if let RawWindowHandle::AppKit(handle) = handle.as_raw() {
        // SAFETY: GPUI supplies a live NSView handle, and this callback runs on
        // the AppKit main thread. The borrow does not outlive the window.
        let view = unsafe { &*handle.ns_view.as_ptr().cast::<NSView>() };
        if let Some(window) = view.window() {
            window.setContentAspectRatio(NSSize::new(device_width as f64, device_height as f64));
            window.setContentSize(NSSize::new(device_width as f64, device_height as f64));
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn configure_window(window: &mut Window, device_width: f32, device_height: f32) {
    window.resize(size(px(device_width), px(device_height)));
}

/// Linux builds use GPUI's Wayland backend only. Without a session the window
/// system connection never completes, so fail early with the reason.
#[cfg(target_os = "linux")]
fn require_wayland_session() -> Result<(), String> {
    let socket = std::env::var_os("WAYLAND_DISPLAY").map(std::path::PathBuf::from);
    let default = std::env::var_os("XDG_RUNTIME_DIR")
        .map(|runtime| std::path::PathBuf::from(runtime).join("wayland-0"));
    match (socket, default) {
        (Some(_), _) => Ok(()),
        (None, Some(path)) if path.exists() => Ok(()),
        _ => Err("no Wayland session found: WAYLAND_DISPLAY is not set and \
$XDG_RUNTIME_DIR/wayland-0 does not exist. Run this from a Wayland desktop session; \
X11-only sessions are not supported by this build."
            .into()),
    }
}

fn main() {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let format = if args.iter().any(|s| s == "--smoke-scenario") {
        l6max_host::logging::Format::Json
    } else {
        l6max_host::logging::Format::Text
    };
    if let Err(error) = l6max_host::logging::init(format) {
        eprintln!("{error}");
        std::process::exit(2);
    }
    let context = l6max_host::logging::context("gui");
    let _entered = context.enter();
    if args.first().is_some_and(|arg| arg == "--render-patches") {
        #[cfg(feature = "headless-screenshots")]
        if let Err(error) = headless_screenshot::render_patches(&args[1..]) {
            tracing::error!(%error, "Could not render the Patches window");
            std::process::exit(1);
        }
        #[cfg(not(feature = "headless-screenshots"))]
        {
            eprintln!("Rebuild with --features headless-screenshots to render the Patches window");
            std::process::exit(2);
        }
        #[cfg(feature = "headless-screenshots")]
        return;
    }
    if args.first().is_some_and(|arg| arg == "--render-panel") {
        #[cfg(feature = "headless-screenshots")]
        if let Err(error) = headless_screenshot::render(&args[1..]) {
            tracing::error!(%error, "Could not render panel screenshot");
            std::process::exit(1);
        }
        #[cfg(not(feature = "headless-screenshots"))]
        {
            eprintln!("Rebuild with --features headless-screenshots to render a panel screenshot");
            std::process::exit(2);
        }
        #[cfg(feature = "headless-screenshots")]
        return;
    }
    #[cfg(target_os = "linux")]
    if let Err(error) = require_wayland_session() {
        tracing::error!(%error, "l6max-gui");
        std::process::exit(1);
    }
    let mut options = Options::parse().unwrap_or_else(|error| {
        tracing::error!(%error, "GUI operation failed");
        std::process::exit(2);
    });
    #[cfg(target_os = "macos")]
    if options.audio_device.is_none() {
        // Match the firmware's stream so QEMU's mixer does not resample it.
        options.audio_device = Some(
            "driver=coreaudio,id=l6-audio,out.frequency=48000,out.channels=2,out.format=f32,out.buffer-count=12"
                .into(),
        );
    }
    #[cfg(target_os = "linux")]
    if options.audio_device.is_none() {
        options.audio_device =
            Some("driver=pa,id=l6-audio,out.frequency=48000,out.channels=2,out.format=f32".into());
    }
    let mut bundle = bundle::Bundle::detect().unwrap_or_else(|error| {
        tracing::error!(%error, "Could not open app data");
        std::process::exit(1);
    });
    // A packaged app ships QEMU and imports firmware through its UI.
    if bundle.is_some() {
        options.auto_setup = false;
    }
    let bundle_testing = std::env::var_os("L6_BUNDLE_SMOKE_FIRST").is_some();
    let menu_testing = std::env::var_os("L6_MENU_SMOKE_FIRMWARE").is_some();
    let mut firmware_error = None;
    if let Some(bundle) = &bundle {
        if let Err(error) = bundle.restore(&mut options) {
            options.qemu = None;
            firmware_error = Some(error);
        }
        if options.qemu.is_some() {
            match bundle::selected_package(&options.firmware_dir) {
                Ok(package) => {
                    if let Err(error) =
                        configuration::configure_with_package(&mut options, Some(&package))
                    {
                        options.qemu = None;
                        firmware_error = Some(error.to_string());
                    }
                }
                Err(error) => {
                    options.qemu = None;
                    firmware_error = Some(error);
                }
            }
        }
    } else {
        // Build QEMU and unpack firmware on first run, so one `cargo run` works.
        if options.auto_setup {
            if let Some(path) = options
                .config_path
                .as_ref()
                .filter(|_| options.smoke_scenario.is_none())
            {
                l6max_host::config::ensure_file(path).unwrap_or_else(|error| {
                    tracing::error!(%error, "Could not create the configuration");
                    std::process::exit(1);
                });
            }
            match options.prepare() {
                Err(error)
                    if error == l6max_host::setup::MISSING_FIRMWARE
                        && options.smoke_scenario.is_none()
                        && options.qemu.is_some() =>
                {
                    // Nothing to run yet: ask for firmware, as a packaged app does.
                    let state = l6max_host::paths::repository_root().join("emulator/state");
                    bundle = Some(bundle::Bundle::development(
                        options.qemu.take().unwrap(),
                        &state,
                    ));
                    options.auto_setup = false;
                    options.reload_config().unwrap_or_else(|error| {
                        tracing::error!(%error, "Could not read the configuration");
                        std::process::exit(1);
                    });
                }
                result => result.unwrap_or_else(|error| {
                    tracing::error!(%error, "Could not start QEMU");
                    std::process::exit(1);
                }),
            }
        }
        if options.smoke_scenario.is_none() && bundle.is_none() {
            configuration::configure(&mut options).unwrap_or_else(|error| {
                tracing::error!(%error, "Could not prepare demo SD card");
                std::process::exit(1);
            });
            // Configured firmware still leaves the File menu able to open
            // other firmware and SD card folders, as a packaged app can.
            // A volatile run has no device to switch, so it keeps them disabled.
            if let (Some(qemu), Some(state)) = (options.qemu.clone(), options.state_dir.as_ref()) {
                bundle = Some(bundle::Bundle::development_for_state(qemu, state));
            }
        }
    }
    let bundled = bundle.is_some();
    let selected_scenario = options
        .smoke_scenario
        .as_ref()
        .map(|path| {
            smoke_core::Scenario::load_for_case(path).and_then(|scenario| {
                if !scenario.backends.contains(&smoke_core::Backend::Gui) {
                    return Err("scenario requires the headless backend".into());
                }
                Ok(scenario)
            })
        })
        .transpose()
        .unwrap_or_else(|error| {
            tracing::error!(%error, "Invalid smoke scenario");
            std::process::exit(2);
        });
    options.defer_input_patch = options.smoke_scenario.is_none();
    let progress = smoke_core::progress::CaseProgress::from_env();
    if selected_scenario.is_some() {
        progress.emit(smoke_core::progress::CaseEvent::PhaseChanged {
            phase: smoke_core::progress::CasePhase::StartingEmulator,
            started_unix_ms: smoke_core::progress::unix_ms(),
        });
    }
    let qemu_processes = Engine::start(&options).unwrap_or_else(|error| {
        if bundle.is_some() {
            firmware_error = Some(error);
            options.qemu = None;
            Engine::start(&options).expect("empty engine")
        } else {
            tracing::error!(%error, "Could not start QEMU");
            std::process::exit(1);
        }
    });
    let model = qemu_processes.model();
    let audio_patch = options
        .config
        .as_ref()
        .and_then(|config| config.input_patch_paths(model))
        .unwrap_or_default();
    let controls = qemu_processes.inputs.clone();
    let display = qemu_processes
        .inputs
        .as_ref()
        .map(|_| PanelFeed::new(&qemu_processes).expect("valid panel feed"));
    let run_tick = display.is_some() || bundle.is_some();
    let testing = options.smoke_scenario.is_some();
    if selected_scenario.is_some() {
        progress.emit(smoke_core::progress::CaseEvent::PhaseChanged {
            phase: smoke_core::progress::CasePhase::PreparingScenario,
            started_unix_ms: smoke_core::progress::unix_ms(),
        });
    }
    let scenario_smoke = selected_scenario
        .map(|scenario| {
            smoke_core::Runner::with_progress(scenario, model, options.logs.clone(), progress)
        })
        .transpose()
        .unwrap_or_else(|error| {
            tracing::error!(%error, "Invalid smoke scenario");
            std::process::exit(2)
        });
    let passed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let result = passed.clone();
    let application = application().with_assets(gpui_kit_assets::Assets);
    application.run(move |cx: &mut App| {
        components::theme::init(cx);
        let layout = Layout::for_model(model);
        let device_width = components::layout::window_width(model);
        let device_height = device_width * layout.height / layout.width;
        let bounds = Bounds::centered(None, size(px(device_width), px(device_height)), cx);
        let panel = cx.new(|_| NativePanel {
            window_model: model,
            window_settling_frames: 0,
            audio_window: None,
            debug_window: None,
            patches_window: None,
            root_window: None,
            ejected_card: None,
            notice: None,
            applying_patches: false,
            patch_application_dialog_open: false,
            patch_error: None,
            starting_engine: Arc::new(Mutex::new(None)),
            audio_patch,
            audio_conversion: None,
            audio_sync_needed: true,
            audio_length_ms: 0,
            audio_error: None,
            layout,
            model,
            bundle,
            firmware_error,
            selection_dialog_open: false,
            choosing_firmware: false,
            importing_sd: false,
            display,
            frame: Arc::new(RenderImage::new(SmallVec::new())),
            last_frame: [0; 1024],
            last_control_revision: None,
            status: "Waiting for firmware".into(),
            controls: controls.clone(),
            button_pressed: std::array::from_fn(|_| {
                Arc::new(std::sync::atomic::AtomicBool::new(false))
            }),
            scenario_press_duration: Arc::new(AtomicU32::new(0)),
            knob_drags: std::array::from_fn(|_| Arc::new(Mutex::new(KnobInput::default()))),
            _qemu: Some(qemu_processes),
            powered_off: false,
            powered_off_signal: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            power_on_requested: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            physical_analog: [512; 5],
            scenario_smoke,
            bundle_smoke: bundle_smoke::BundleSmoke::from_environment(),
            menu_smoke: menu_smoke::MenuSmoke::from_environment(),
            options,
        });
        let view = panel.clone();
        let panel_window = cx
            .open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    is_resizable: true,
                    window_min_size: Some(size(px(600.0), px(device_height / 2.0))),
                    ..Default::default()
                },
                move |window, cx| {
                    configure_window(window, device_width, device_height);
                    window.set_window_title(&format!("{} Emulator", model_name(model)));
                    cx.new(|cx| Root::new(panel, window, cx))
                },
            )
            .expect("open L6 family native window");
        let selection_dialog = view.update(cx, |panel, _| {
            panel.root_window = Some(panel_window);
            let dialog = panel.firmware_dialog_state();
            panel.selection_dialog_open = dialog.is_some();
            dialog
        });
        if let Some((error, has_firmware)) = selection_dialog {
            let panel_view = view.clone();
            let _ = cx.update_window(panel_window.into(), move |_, window, cx| {
                open_firmware_selection_dialog(window, cx, panel_view, error, has_firmware);
            });
        }
        if bundled {
            let action_view = view.clone();
            cx.on_action(move |_: &OpenFirmware, cx| {
                // Global actions bubble while GPUI holds the active window. Updating
                // it here fails with "window not found"; defer until dispatch ends.
                defer_panel_update(cx, &action_view, |panel, cx| panel.choose_firmware(cx));
            });
            let action_view = view.clone();
            cx.on_action(move |_: &OpenSdFolder, cx| {
                defer_panel_update(cx, &action_view, |panel, cx| panel.choose_sd_folder(cx));
            });
        }
        cx.on_action(|_: &Quit, cx| cx.quit());
        let action_view = view.clone();
        cx.on_action(move |_: &OpenPatchesWindow, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| {
                panel.patch_error = None;
                panel.open_patches_window(cx)
            });
        });
        let action_view = view.clone();
        cx.on_action(move |_: &OpenDebugWindow, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.open_debug_window(cx));
        });
        let action_view = view.clone();
        cx.on_action(move |_: &OpenAudioWindow, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.open_audio_window(cx));
        });
        let action_view = view.clone();
        cx.on_action(move |_: &PlayAudioInputs, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| {
                panel.audio_input_transport(l6max_host::protocol::AUDIO_INPUT_PLAY, cx)
            });
        });
        let action_view = view.clone();
        cx.on_action(move |_: &PauseAudioInputs, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| {
                panel.audio_input_transport(l6max_host::protocol::AUDIO_INPUT_PAUSE, cx)
            });
        });
        let action_view = view.clone();
        cx.on_action(move |_: &StopAudioInputs, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| {
                panel.audio_input_transport(l6max_host::protocol::AUDIO_INPUT_STOP, cx)
            });
        });
        let action_view = view.clone();
        cx.on_action(move |_: &RewindAudioInputs, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.audio_input_seek(0, cx));
        });
        let action_view = view.clone();
        cx.on_action(move |_: &ConnectUsb, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.connect_usb(cx));
        });
        let action_view = view.clone();
        cx.on_action(move |_: &DisconnectUsb, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.disconnect_usb(cx));
        });
        let action_view = view.clone();
        cx.on_action(move |_: &ConnectMidi, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.connect_midi(cx));
        });
        let action_view = view.clone();
        cx.on_action(move |_: &DisconnectMidi, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.disconnect_midi(cx));
        });
        let action_view = view.clone();
        cx.on_action(move |_: &InsertSdCard, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.insert_sd_card(cx));
        });
        let action_view = view.clone();
        cx.on_action(move |_: &EjectSdCard, cx| {
            defer_panel_update(cx, &action_view, |panel, cx| panel.eject_sd_card(cx));
        });
        cx.bind_keys([
            KeyBinding::new("cmd-o", OpenFirmware, None),
            KeyBinding::new("cmd-shift-o", OpenSdFolder, None),
            KeyBinding::new("cmd-q", Quit, None),
            // Command on macOS, Control elsewhere.
            KeyBinding::new(AUDIO_INPUT_SHORTCUT, OpenAudioWindow, None),
        ]);
        cx.set_menus(app_menus(MenuState::default()));
        // macOS normally keeps apps alive after their last window closes.
        cx.on_window_closed(move |cx, _| {
            let panel_open = cx
                .windows()
                .iter()
                .any(|window| window.window_id() == panel_window.window_id());
            if !panel_open {
                cx.quit();
            }
        })
        .detach();
        view.update(cx, |_, cx| {
            cx.on_app_quit(|panel, _| {
                // Platform termination does not necessarily unwind Rust.
                // Stop and reap QEMU before permitting the app to exit.
                drop(panel._qemu.take());
                drop(panel.starting_engine.lock().unwrap().take());
                std::future::ready(())
            })
            .detach();
        });
        cx.activate(true);
        if run_tick {
            cx.spawn(async move |cx| {
                let mut menu_state = MenuState::default();
                loop {
                    // Tick once per display frame. macOS coalesces short
                    // timers to about 24 Hz, which shows a fast lamp blink,
                    // such as TAP's Noise Reduction speed-up, as uneven. A
                    // hidden window gets no frames, so a slow timer keeps
                    // the tick running.
                    let frame = next_frame::Signal::default();
                    let fired = frame.clone();
                    if panel_window
                        .update(cx, |_, window, _| {
                            window.on_next_frame(move |_, _| fired.fire());
                        })
                        .is_err()
                    {
                        break;
                    }
                    let fallback = frame.clone();
                    let timer = cx.background_executor().timer(Duration::from_millis(50));
                    cx.background_spawn(async move {
                        timer.await;
                        fallback.fire();
                    })
                    .detach();
                    frame.await;
                    if panel_window
                        .update(cx, |root, window, root_cx| {
                            let panel_view = root
                                .view()
                                .clone()
                                .downcast::<NativePanel>()
                                .expect("panel window root is NativePanel");
                            panel_view.update(root_cx, |panel, cx| {
                                // This state changes from the menus, the windows, a
                                // restart or a failure, so follow the emulator's.
                                let state = panel.menu_state();
                                if state != menu_state {
                                    menu_state = state;
                                    // Outside this window update: rebuilding the
                                    // menu bar can validate items against it.
                                    cx.defer(move |cx| cx.set_menus(app_menus(state)));
                                }
                                if panel.window_model != panel.model {
                                    panel.window_model = panel.model;
                                    let width = components::layout::window_width(panel.model);
                                    let height = width * panel.layout.height / panel.layout.width;
                                    // Change the shape lock first, then resize through GPUI so
                                    // that it lays out for the new size straight away.
                                    lock_window_shape(window, width, height);
                                    window.resize(size(px(width), px(height)));
                                    panel.window_settling_frames = 60;
                                    window.set_window_title(&format!(
                                        "{} Emulator",
                                        model_name(panel.model)
                                    ));
                                }
                                // A resize lands asynchronously and does not redraw by itself.
                                if panel.window_settling_frames > 0 {
                                    panel.window_settling_frames -= 1;
                                    window.refresh();
                                }
                                if panel.audio_sync_needed && panel.options.smoke_scenario.is_none()
                                {
                                    panel.audio_sync_needed = false;
                                    panel.sync_audio_inputs(cx);
                                }
                                let previous = panel.status.clone();
                                let previous_powered_off = panel.powered_off;
                                panel.refresh_power();
                                let guest_restarted = previous_powered_off && !panel.powered_off;
                                let frame_changed = panel.refresh_frame();
                                let indicator_updates =
                                    panel.controls.as_ref().map_or(0, |controls| {
                                        controls.panel.snapshot().indicator_updates
                                    });
                                let analog = panel
                                    .controls
                                    .as_ref()
                                    .map_or(panel.physical_analog, |controls| {
                                        controls.analog_positions()
                                    });
                                let button_pressed = std::array::from_fn(|id| {
                                    panel.button_pressed[id]
                                        .load(std::sync::atomic::Ordering::Relaxed)
                                });
                                let knob_dragging = std::array::from_fn(|id| {
                                    panel.knob_drags[id].lock().unwrap().dragging()
                                });
                                let control_revision = Some((
                                    indicator_updates,
                                    analog,
                                    panel.powered_off,
                                    button_pressed,
                                    knob_dragging,
                                ));
                                let controls_changed =
                                    control_revision != panel.last_control_revision;
                                panel.last_control_revision = control_revision;
                                if let Some(mut test) = panel.menu_smoke.take() {
                                    match test.tick(panel, cx) {
                                        Ok(true) => {
                                            passed
                                                .store(true, std::sync::atomic::Ordering::Relaxed);
                                            cx.quit();
                                        }
                                        Ok(false) => panel.menu_smoke = Some(test),
                                        Err(error) => {
                                            tracing::error!(%error, "Menu smoke failed");
                                            panel._qemu.take();
                                            std::process::exit(1);
                                        }
                                    }
                                }
                                if let Some(mut test) = panel.bundle_smoke.take() {
                                    match test.tick(panel, window, cx) {
                                        Ok(true) => {
                                            passed
                                                .store(true, std::sync::atomic::Ordering::Relaxed);
                                            cx.quit();
                                        }
                                        Ok(false) => panel.bundle_smoke = Some(test),
                                        Err(error) => {
                                            tracing::error!(%error, "Bundle smoke failed");
                                            panel._qemu.take();
                                            std::process::exit(1);
                                        }
                                    }
                                }
                                let panel_data = panel.panel_data();
                                if guest_restarted {
                                    if let Some(test) = &mut panel.scenario_smoke {
                                        test.guest_restarted(&panel.options.logs);
                                    }
                                }
                                if let Some(test) = &mut panel.scenario_smoke {
                                    let input_observer = panel.controls.as_ref().map(|inputs| {
                                        l6ctl::InputObserver::from_hub(inputs.clone())
                                    });
                                    let result = scenario_smoke::tick(
                                        test,
                                        &panel.layout,
                                        input_observer.as_ref(),
                                        panel_data,
                                        &panel.scenario_press_duration,
                                        window,
                                        cx,
                                    );
                                    if !matches!(&result, Ok(false)) {
                                        if let Some(engine) = &panel._qemu {
                                            test.capture_resources(
                                                &l6ctl::OwnedControl::new(engine),
                                                smoke_core::resources::Boundary::ScenarioEnd,
                                            );
                                        }
                                    }
                                    let result = match result {
                                        Ok(false) => Ok(false),
                                        Ok(true) => test.finish("PASS", None).map(|()| true),
                                        Err(error) => match test.finish("FAIL", Some(&error)) {
                                            Ok(()) => Err(error),
                                            Err(report) => {
                                                Err(format!("{error}; scenario report: {report}"))
                                            }
                                        },
                                    };
                                    match result {
                                        Ok(true) => {
                                            passed
                                                .store(true, std::sync::atomic::Ordering::Relaxed);
                                            cx.quit();
                                        }
                                        Ok(false) => {}
                                        Err(error) => {
                                            tracing::error!(%error, "Scenario failed");
                                            panel._qemu.take();
                                            std::process::exit(1);
                                        }
                                    }
                                }
                                if panel.status != previous {
                                    window.set_window_title(&format!(
                                        "{} Emulator — {}",
                                        model_name(panel.model),
                                        panel.status
                                    ));
                                }
                                let notice_expired = panel.expire_notice();
                                if panel.status != previous
                                    || notice_expired
                                    || panel.powered_off != previous_powered_off
                                    || frame_changed
                                    || controls_changed
                                {
                                    cx.notify();
                                }
                            });
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
    });
    if (testing || bundle_testing || menu_testing)
        && !result.load(std::sync::atomic::Ordering::Relaxed)
    {
        std::process::exit(1);
    }
}

#[cfg(test)]
mod startup_key_tests {
    use super::*;

    #[test]
    fn armed_l6_controls_become_startup_taps_only_for_l6() {
        let pressed: [Arc<std::sync::atomic::AtomicBool>; l6max_host::controls::INPUT_COUNT] =
            std::array::from_fn(|_| Arc::new(std::sync::atomic::AtomicBool::new(false)));
        pressed[8].store(true, std::sync::atomic::Ordering::Relaxed);
        pressed[24].store(true, std::sync::atomic::Ordering::Relaxed);
        let l6_layout = Layout::for_model(l6fw::Model::L6);
        let l6_targets = startup_key_targets(l6fw::Model::L6, &l6_layout, &pressed);
        assert_eq!(l6_targets.len(), 2);
        assert!(l6_targets.contains(&8));
        assert!(l6_targets.contains(&24));

        let l6max_layout = Layout::for_model(l6fw::Model::L6max);
        assert!(startup_key_targets(l6fw::Model::L6max, &l6max_layout, &pressed).is_empty());
    }
}

#[cfg(test)]
mod firmware_dialog_tests {
    use super::should_show_firmware_dialog;

    #[test]
    fn startup_dialog_stays_closed_while_firmware_picker_is_open() {
        assert!(should_show_firmware_dialog(
            true, false, false, false, true, false
        ));
        assert!(!should_show_firmware_dialog(
            true, false, true, false, true, false
        ));
    }
}

/// Completes once the window has drawn its next frame.
mod next_frame {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll, Waker};

    #[derive(Clone, Default)]
    pub struct Signal(Arc<Mutex<(bool, Option<Waker>)>>);

    impl Signal {
        pub fn fire(&self) {
            let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
            state.0 = true;
            if let Some(waker) = state.1.take() {
                waker.wake();
            }
        }
    }

    impl Future for Signal {
        type Output = ();
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            let mut state = self.0.lock().unwrap_or_else(|error| error.into_inner());
            if state.0 {
                Poll::Ready(())
            } else {
                state.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

#[cfg(test)]
mod menu_tests {
    use super::*;

    fn labels(menus: &[Menu], menu: &str) -> Vec<String> {
        let menu = menus.iter().find(|m| m.name == menu).unwrap();
        menu.items
            .iter()
            .map(|item| match item {
                MenuItem::Action { name, .. } => name.to_string(),
                MenuItem::Separator => "-".into(),
                _ => "?".into(),
            })
            .collect()
    }

    #[test]
    fn connections_menu_offers_the_opposite_of_each_state() {
        for (usb, midi, expected) in [
            (false, false, ["Connect USB", "Connect MIDI"]),
            (true, false, ["Disconnect USB", "Connect MIDI"]),
            (false, true, ["Connect USB", "Disconnect MIDI"]),
            (true, true, ["Disconnect USB", "Disconnect MIDI"]),
        ] {
            let menus = app_menus(MenuState {
                usb,
                midi,
                ..Default::default()
            });
            assert_eq!(labels(&menus, "Connections"), expected);
        }
    }

    #[test]
    fn file_menu_ejects_a_card_or_puts_the_last_one_back() {
        let file = |card, ejected_card| {
            labels(
                &app_menus(MenuState {
                    card,
                    ejected_card,
                    ..Default::default()
                }),
                "File",
            )
            .last()
            .unwrap()
            .clone()
        };
        assert_eq!(file(true, false), "Eject SD Card");
        assert_eq!(file(false, true), "Insert SD Card");
        // Nothing to put back: only Use SD Card Folder adds one.
        assert_eq!(file(false, false), "Use SD Card Folder…");
    }

    #[test]
    fn audio_menu_offers_play_or_pause() {
        let playback = |playing| {
            labels(
                &app_menus(MenuState {
                    playing,
                    ..Default::default()
                }),
                "Audio Input",
            )[2]
            .clone()
        };
        assert_eq!(playback(false), "Play");
        assert_eq!(playback(true), "Pause");
    }

    #[test]
    fn audio_window_has_a_platform_shortcut() {
        assert_eq!(
            labels(&app_menus(MenuState::default()), "Audio Input")[0],
            "Channels and Playback…"
        );
        let binding = KeyBinding::new(AUDIO_INPUT_SHORTCUT, OpenAudioWindow, None);
        let keystroke = &binding.keystrokes()[0];
        assert_eq!(keystroke.key(), "i");
        assert!(keystroke.modifiers().alt);
        if cfg!(target_os = "macos") {
            assert!(keystroke.modifiers().platform && !keystroke.modifiers().control);
        } else {
            assert!(keystroke.modifiers().control && !keystroke.modifiers().platform);
        }
    }
}

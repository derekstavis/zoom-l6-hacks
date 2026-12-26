//! Models of the firmware functions payloads import, one module per
//! `patches/api/firmware/l6max` subsystem, and the dispatcher that runs a
//! stock function as the firmware would call it: through the entry hooks
//! loaded payloads placed on it, then its model.

pub mod boot;
pub mod dsp;
pub mod editor;
pub mod fs;
mod gui;
pub mod midi;
pub mod mixer;
mod rec;
pub mod rtos;
pub mod ui;
mod usb;

use crate::Error;
use crate::machine::State;
use crate::memory::Guest;
use firmware_api::l6max;
use wasmtime::{AsContextMut, Func, StoreContextMut, Val, ValType};

/// What a service sees of the machine while it runs.
pub struct Call<'a, 'b> {
    cx: &'a mut StoreContextMut<'b, State>,
    /// The payload making the call, or the firmware for a stock call.
    pub payload: &'a str,
}

impl<'a, 'b> Call<'a, 'b> {
    pub fn new(cx: &'a mut StoreContextMut<'b, State>, payload: &'a str) -> Self {
        Self { cx, payload }
    }

    /// Guest memory and machine state at once.
    pub fn parts(&mut self) -> (Guest<'_>, &mut State) {
        let memory = self.cx.data().memory.expect("a running machine has memory");
        let (bytes, state) = memory.data_and_store_mut(&mut *self.cx);
        (Guest::new(bytes), state)
    }

    pub fn guest(&mut self) -> Guest<'_> {
        self.parts().0
    }

    pub fn state(&mut self) -> &mut State {
        self.cx.data_mut()
    }

    /// Call stock function `site` as the firmware does, hooks included.
    pub fn site(&mut self, site: &str, args: &[u32]) -> Result<u32, Error> {
        call_site(self.cx, site, args)
    }

    /// Run the offset hooks at `offset` into stock function `site` with
    /// `registers` r0-r3: the registers they leave, and whether one
    /// replaced the instruction there.
    pub fn offset_hooks(
        &mut self,
        site: &str,
        offset: u32,
        registers: [u32; 4],
    ) -> Result<([u32; 4], bool), Error> {
        run_offset_hooks(self.cx, site, offset, registers)
    }

    /// Whether the current task is resuming in this call, and what the call
    /// returns if so.
    pub fn resumed(&mut self) -> Result<Option<u32>, Error> {
        crate::tasks::resumed(self.cx, self.payload)
    }

    /// Suspend the current task, blocked on `semaphore` for `ticks`, if it
    /// can be; `true` if it is unwinding.
    pub fn suspend(&mut self, semaphore: u32, ticks: u32) -> Result<bool, Error> {
        crate::tasks::suspend(self.cx, self.payload, semaphore, ticks)
    }

    /// Run the ready tasks.
    pub fn run_tasks(&mut self) -> Result<(), Error> {
        let table = self.cx.data().table.expect("a running machine has a table");
        crate::tasks::run(self.cx, table)
    }

    /// Run the hooks placed before or after one call instruction.
    pub fn call_hooks(&mut self, address: u32, post: bool, args: &[u32]) -> Result<(), Error> {
        run_call_hooks(self.cx, address, post, args)
    }

    /// Copy `bytes` to the HLE's scratch area, run `body` with their
    /// address, and release them.
    pub fn with_bytes<T>(
        &mut self,
        bytes: &[u8],
        body: impl FnOnce(&mut Self, u32) -> Result<T, Error>,
    ) -> Result<T, Error> {
        let len = (bytes.len() as u32).next_multiple_of(4);
        let address = scratch_push(self.cx, len)?;
        let result = self
            .guest()
            .write(address, bytes)
            .and_then(|()| body(self, address));
        self.state().scratch_used -= len;
        result
    }
}

/// Reserve `len` bytes of the scratch area; the caller releases them.
pub(crate) fn scratch_push(cx: &mut StoreContextMut<'_, State>, len: u32) -> Result<u32, Error> {
    let state = cx.data_mut();
    if state.scratch_used + len > crate::machine::SCRATCH_LEN {
        return Err(Error::Heap("the HLE's scratch area is full".into()));
    }
    let address = crate::machine::SCRATCH + state.scratch_used;
    state.scratch_used += len;
    Ok(address)
}

/// A firmware function's model: its arguments and result as raw words.
pub type Service = fn(&mut Call, &[u32]) -> Result<Option<u32>, Error>;

/// The model of the firmware function `name`, if the HLE has one.
pub fn lookup(name: &str) -> Option<Service> {
    rtos::lookup(name)
        .or_else(|| fs::lookup(name))
        .or_else(|| rec::lookup(name))
        .or_else(|| gui::lookup(name))
        .or_else(|| midi::lookup(name))
        .or_else(|| dsp::lookup(name))
        .or_else(|| ui::lookup(name))
        .or_else(|| usb::lookup(name))
        .or_else(|| match name {
            "cfg_runtime_init" => Some(cfg_runtime_init as Service),
            "cfg_set_setup_required" => Some(cfg_set_setup_required as Service),
            "cfg_request_save" => Some(cfg_request_save as Service),
            "cfg_write_bank" => Some(cfg_write_bank as Service),
            "cfg_autosave" => Some(cfg_autosave as Service),
            "cfg_bank_load" => Some(cfg_bank_load as Service),
            "native_audio_clock_select" => Some(native_audio_clock_select as Service),
            "nor_read" => Some(nor_read as Service),
            "sys_read_clock" => Some(read_clock as Service),
            "nor_erase" => Some(nor_erase as Service),
            "nor_program" => Some(nor_program as Service),
            "menu_window_enter" => Some(menu_window_enter as Service),
            "menu_open_submenu" => Some(menu_open_submenu as Service),
            "menu_nav_set" => Some(menu_nav_set as Service),
            "menu_controller" => Some(menu_controller as Service),
            "__l6_continuation_address" => Some(continuation_address as Service),
            "__l6_original_next" => Some(original_next as Service),
            "__l6_bus_probe_copy" => Some(bus_probe_copy as Service),
            _ => None,
        })
        .or_else(|| mixer::lookup(name))
}

/// Two names firmware-api gives one stock function; hooks on either run for
/// both.
pub fn canonical(site: &str) -> &str {
    match site {
        // The inbound MIDI handler, as hooks and as callers name it.
        "apply_mixer_cc" => "midi_in",
        other => other,
    }
}

/// Sites the machine itself calls, as events or boot points, whose stock
/// bodies have no effect the HLE models beyond the event itself.
const DISPATCHED_SITES: [&str; 2] = ["rec_start_callback", "rec_stop_callback"];

/// `cfg_runtime_init`: the stock loader selects the settings bank.
fn cfg_runtime_init(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let size = call.state().persistent.catalog.bank.payload_size;
    call.with_bytes(&vec![0; size], |call, image| {
        call.site("cfg_bank_load", &[image])
    })?;
    let [slot, marker] = call.state().persistent.active_bank();
    let mut guest = call.guest();
    guest.set_u32(firmware_api::l6max::cfg_active_bank, slot)?;
    guest.set_u32(firmware_api::l6max::cfg_active_bank + 4, marker)?;
    let brightness = call
        .state()
        .persistent
        .get("display_brightness")
        .map_err(Error::Image)?;
    call.guest().write(
        firmware_api::l6max::cfg_display_brightness,
        &[brightness as u8],
    )?;
    if slot != 0 {
        // The live mixer has the saved current block's layout.
        let block = call
            .state()
            .persistent
            .mixer_block("current")
            .map_err(Error::Image)?;
        call.guest()
            .write(firmware_api::l6max::mixer_strips, &block)?;
    }
    Ok(None)
}

/// `native_audio_clock_select(hz, mode)`: the audio clock runs at `hz`.
fn native_audio_clock_select(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    call.state().audio_clock_hz = args[0];
    Ok(None)
}

/// `cfg_bank_load(payload)`: the active bank's payload is read into
/// `payload`; 0, or nonzero when there is no bank or the read failed. The
/// HLE keeps the settings it decoded from the same NOR.
fn cfg_bank_load(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let [slot, _] = call.state().persistent.active_bank();
    if slot == 0 {
        return Ok(Some(-1i32 as u32));
    }
    let layout = &call.state().persistent.catalog.bank;
    let offset = (layout.slots[slot as usize - 1] + layout.payload_offset) as u32;
    let length = layout.payload_size as u32;
    let read = [offset, args[0], length, 0];
    let ([result, ..], replaced) = call.offset_hooks(
        "cfg_bank_load",
        firmware_api::l6max::CFG_BANK_LOAD_PAYLOAD_READ,
        read,
    )?;
    if replaced {
        return Ok(Some(result));
    }
    call.site("nor_read", &read[..3]).map(Some)
}

/// The settings image with the live values the HLE keeps in guest memory.
fn live_settings(call: &mut Call) -> Result<l6nor::settings::Settings, Error> {
    let brightness = call
        .guest()
        .u8(firmware_api::l6max::cfg_display_brightness)?;
    let mut settings = call.state().persistent.settings.clone();
    settings
        .set(
            "display_brightness",
            &l6nor::settings::FieldValue::Int(i64::from(brightness)),
        )
        .map_err(Error::Image)?;
    Ok(settings)
}

/// `cfg_autosave()`: save when a live setting changed.
fn cfg_autosave(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let live = live_settings(call)?;
    if live.payload() != call.state().persistent.settings.payload() {
        call.site("cfg_request_save", &[])?;
    }
    Ok(None)
}

/// `cfg_set_setup_required(required)`.
fn cfg_set_setup_required(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    call.state()
        .persistent
        .set("setup_required", i64::from(args[0] as u8))
        .map_err(Error::Image)?;
    Ok(None)
}

/// `cfg_request_save()`: the live values go into the settings image, which
/// goes to `cfg_write_bank`.
fn cfg_request_save(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let payload = live_settings(call)?.payload().to_vec();
    call.with_bytes(&payload, |call, image| {
        call.site("cfg_write_bank", &[image])
    })?;
    Ok(None)
}

/// `cfg_write_bank(payload)`: commit the image to the inactive bank and
/// select it.
fn cfg_write_bank(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let size = call.state().persistent.catalog.bank.payload_size;
    let payload = call.guest().bytes(args[0], size)?.to_vec();
    let active = call
        .state()
        .persistent
        .store(&payload)
        .map_err(Error::Image)?;
    let mut guest = call.guest();
    guest.set_u32(firmware_api::l6max::cfg_active_bank, active.slot as u32 + 1)?;
    guest.set_u32(firmware_api::l6max::cfg_active_bank + 4, active.marker)?;
    Ok(None)
}

/// A NOR range a driver call may touch, or none past the device.
fn nor_range(offset: u32, length: u32) -> Option<std::ops::Range<usize>> {
    let end = offset.checked_add(length)?;
    (end <= firmware_api::l6max::NOR_SIZE).then_some(offset as usize..end as usize)
}

/// `nor_read(offset, data, length)`: 0, or -1 for a null buffer or a range
/// past the NOR.
/// `sys_read_clock(fields)`: year, month, day, hour, minute and second as
/// six u16 values, from the panel RTC's calendar as startup read it, run on
/// since then.
fn read_clock(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let seconds = call.state().now_ms / 1000;
    let time = call
        .state()
        .persistent
        .rtc
        .registers()
        .after_seconds(seconds);
    let fields = [
        time.year,
        time.month.into(),
        time.day.into(),
        time.hour.into(),
        time.minute.into(),
        time.second.into(),
    ];
    let bytes: Vec<u8> = fields
        .iter()
        .flat_map(|field| field.to_le_bytes())
        .collect();
    call.guest().write(args[0], &bytes)?;
    Ok(None)
}

fn nor_read(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (offset, data, length) = (args[0], args[1], args[2]);
    let Some(range) = nor_range(offset, length).filter(|_| data != 0 && length <= 0xffff) else {
        return Ok(Some(-1i32 as u32));
    };
    let bytes = call.state().persistent.nor[range].to_vec();
    call.guest().write(data, &bytes)?;
    // QEMU logs each FlexSPI IP command; a read is one, its length in IPCR1.
    call.state().trace.push(format!(
        "l6 FlexSPI IP command: addr={offset:08x} ipcr1={length:08x}\n"
    ));
    Ok(Some(0))
}

/// `nor_erase(offset, length)`: 4 KiB sectors become 0xff.
fn nor_erase(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    const SECTOR: u32 = 0x1000;
    let (offset, length) = (args[0], args[1]);
    let Some(range) =
        nor_range(offset, length).filter(|_| offset % SECTOR == 0 && length % SECTOR == 0)
    else {
        return Ok(Some(-1i32 as u32));
    };
    let persistent = &mut call.state().persistent;
    persistent.nor[range].fill(0xff);
    persistent.nor_changed = true;
    Ok(Some(0))
}

/// `nor_program(offset, data, length)`: programming only clears bits.
fn nor_program(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (offset, data, length) = (args[0], args[1], args[2]);
    let Some(range) = nor_range(offset, length).filter(|_| data != 0) else {
        return Ok(Some(-1i32 as u32));
    };
    let bytes = call.guest().bytes(data, length as usize)?.to_vec();
    let persistent = &mut call.state().persistent;
    for (cell, byte) in persistent.nor[range].iter_mut().zip(bytes) {
        *cell &= byte;
    }
    persistent.nor_changed = true;
    persistent.reload().map_err(Error::Image)?;
    Ok(Some(0))
}

/// `menu_window_enter`: the menu window draws its active node whole.
fn menu_window_enter(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let (mut guest, state) = call.parts();
    crate::menu::draw(&mut guest, &mut state.gui, crate::menu::Title::Enter)?;
    Ok(Some(0))
}

/// `menu_open_submenu()`: save the cursor as the active node's selection
/// and make the entry under it active. 1 asks the controller to redraw.
fn menu_open_submenu(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    let mut guest = call.guest();
    let view = crate::menu::select(&mut guest)?;
    let entry = view.entry(&guest, view.cursor())?;
    let context = crate::menu::context(&guest)?;
    crate::menu::enter(&mut guest, context, view.depth + 1, entry)?;
    Ok(Some(1))
}

/// `menu_controller(command)` as payloads call it: draw the active node
/// whole, or clear the menu as its window leaves. The navigation commands
/// run from the panel's keys, in `Machine`.
fn menu_controller(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (mut guest, state) = call.parts();
    match args[0] {
        l6max::MENU_COMMAND_DRAW => {
            crate::menu::draw(&mut guest, &mut state.gui, crate::menu::Title::Enter)?
        }
        l6max::MENU_COMMAND_LEAVE => crate::menu::clear(&guest, &mut state.gui)?,
        command => {
            return Err(Error::Unsupported {
                service: format!("menu_controller command {command} from a payload"),
                payload: call.payload.to_owned(),
            });
        }
    }
    Ok(Some(0))
}

/// Where the patched image continues stock function `name` (a pointer and
/// a length), as the firmware build placed it.
/// `__l6_bus_probe_copy(source, destination, words)`: the bus-fault probe
/// of a payload that reads raw memory. The HLE's bus is guest memory: a
/// range inside it is copied, and 1 returned; any other range reads as a bus
/// fault, 0, with nothing copied.
fn bus_probe_copy(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (source, destination, words) = (args[0], args[1], args[2] as usize);
    let len = words * 4;
    let readable = u64::from(source) + len as u64 <= u64::from(crate::memory::L6MAX_END);
    if !readable {
        return Ok(Some(0));
    }
    let bytes = call.guest().bytes(source, len)?.to_vec();
    call.guest().write(destination, &bytes)?;
    Ok(Some(1))
}

/// `__l6_original_next(name, len)`: the payload's next call of stock
/// function `name` is its continuation, past the function's entry hooks.
fn original_next(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let name = String::from_utf8_lossy(call.guest().bytes(args[0], args[1] as usize)?).into_owned();
    call.state().original_next = Some(name);
    Ok(None)
}

/// `__l6_continuation_address(name, len)`: where a dispatched stock
/// function continues past its hooks, as the firmware build reports it.
/// Prebuilt images report no dispatch table; their Patch loader carries its
/// own. There the HLE answers the stock function's entry, which only marks
/// the link: modules continue through their own imports, never through it.
fn continuation_address(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let name = call.guest().bytes(args[0], args[1] as usize)?.to_vec();
    let name = String::from_utf8_lossy(&name).into_owned();
    let reported = call.state().continuations.get(&name).copied();
    match reported.or_else(|| firmware_api::l6max::symbol(&name)) {
        Some(address) => Ok(Some(address)),
        None => Err(Error::Unsupported {
            service: format!("the continuation of {name}, without a firmware report giving it,"),
            payload: call.payload.to_owned(),
        }),
    }
}

/// `menu_nav_set(context, depth, node)`.
fn menu_nav_set(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (context, depth, node) = (args[0], args[1], args[2]);
    if depth > u32::from(u8::MAX) {
        return Err(Error::Unsupported {
            service: format!("menu_nav_set in context {context} at depth {depth}"),
            payload: call.payload.to_owned(),
        });
    }
    crate::menu::enter(&mut call.guest(), context, depth as u8, node)?;
    Ok(None)
}

/// The stock body of `site` when the machine calls it: its model, or none
/// for a dispatched site.
fn stock_body(site: &str) -> Option<Service> {
    lookup(site).or_else(|| {
        DISPATCHED_SITES
            .contains(&site)
            .then_some((|_, _| Ok(Some(0))) as Service)
    })
}

/// An entry hook a payload placed on a stock function.
#[derive(Clone)]
pub struct EntryHook {
    pub func: Func,
    pub payload: String,
    pub handler: String,
}

/// Call stock function `site`: its first entry hook, which may continue
/// into the next and finally the stock body, or the body itself.
pub fn call_site(
    cx: &mut StoreContextMut<'_, State>,
    site: &str,
    args: &[u32],
) -> Result<u32, Error> {
    call_chain(cx, canonical(site), 0, args)
}

/// Continue `site`'s chain from hook `from`; past the last hook, the stock
/// body runs.
pub fn call_chain(
    cx: &mut StoreContextMut<'_, State>,
    site: &str,
    from: usize,
    args: &[u32],
) -> Result<u32, Error> {
    let hook = cx
        .data()
        .entry_hooks
        .get(site)
        .and_then(|chain| chain.get(from))
        .cloned();
    match hook {
        Some(hook) => call_func(cx, &hook.func, &hook.payload, args),
        None => {
            let body = stock_body(site).ok_or_else(|| Error::Unsupported {
                service: format!("stock {site}"),
                payload: "the firmware".into(),
            })?;
            let mut call = Call::new(cx, "the firmware");
            Ok(body(&mut call, args)?.unwrap_or(0))
        }
    }
}

/// Call a payload function with word arguments, as many as it takes.
pub fn call_func(
    cx: &mut StoreContextMut<'_, State>,
    func: &Func,
    payload: &str,
    args: &[u32],
) -> Result<u32, Error> {
    let ty = func.ty(&*cx);
    let params = ty
        .params()
        .enumerate()
        .map(|(index, ty)| {
            let word = args.get(index).copied().unwrap_or(0);
            match ty {
                ValType::I64 => Val::I64(i64::from(word)),
                _ => Val::I32(word as i32),
            }
        })
        .collect::<Vec<_>>();
    let mut results = vec![Val::I32(0); ty.results().len()];
    func.call(cx.as_context_mut(), &params, &mut results)
        .map_err(|error| crate::machine::trap(payload, error))?;
    Ok(results.first().map_or(0, crate::machine::word))
}

/// Stock functions whose models run the offset hooks inside them.
const OFFSET_HOOK_MODELS: [&str; 1] = ["gui_confirmation_draw"];

pub fn runs_offset_hooks(site: &str) -> bool {
    OFFSET_HOOK_MODELS.contains(&site)
}

/// `hook_done`: the hook replaced the displaced instruction.
const HOOK_DONE: u32 = 1;

fn run_offset_hooks(
    cx: &mut StoreContextMut<'_, State>,
    site: &str,
    offset: u32,
    mut registers: [u32; 4],
) -> Result<([u32; 4], bool), Error> {
    let hooks: Vec<_> = cx
        .data()
        .offset_hooks
        .get(site)
        .into_iter()
        .flatten()
        .filter(|(at, _, _)| *at == offset)
        .cloned()
        .collect();
    if hooks.is_empty() {
        return Ok((registers, false));
    }
    let len = crate::machine::OFFSET_FRAME_LEN;
    let frame = scratch_push(cx, len)?;
    let memory = cx.data().memory.expect("a running machine has memory");
    let result = (|| {
        let mut done = false;
        for (_, func, payload) in &hooks {
            let mut guest = Guest::new(memory.data_mut(&mut *cx));
            for (index, register) in registers.iter().enumerate() {
                guest.set_u32(frame + 4 * index as u32, *register)?;
            }
            let action = call_func(cx, func, payload, &[frame])?;
            let guest = Guest::new(memory.data_mut(&mut *cx));
            for (index, register) in registers.iter_mut().enumerate() {
                *register = guest.u32(frame + 4 * index as u32)?;
            }
            if action == HOOK_DONE {
                done = true;
                break;
            }
        }
        Ok((registers, done))
    })();
    cx.data_mut().scratch_used -= len;
    result
}

/// Run the hooks placed before (`post` false) or after one call instruction.
pub fn run_call_hooks(
    cx: &mut StoreContextMut<'_, State>,
    address: u32,
    post: bool,
    args: &[u32],
) -> Result<(), Error> {
    let hooks = cx
        .data()
        .call_hooks
        .get(&(address, post))
        .cloned()
        .unwrap_or_default();
    for (func, payload) in hooks {
        call_func(cx, &func, &payload, args)?;
    }
    Ok(())
}

/// For a stock function whose first instruction is a `movw r0, #value`
/// followed by its return, that value. An offset hook at 0 displaces exactly
/// that instruction: continuing runs it, finishing returns the frame's r0.
pub fn displaced_movw_r0(name: &str) -> Option<u32> {
    match name {
        "rec_file_rate" | "pad_mixer_rate" => Some(48_000),
        _ => None,
    }
}

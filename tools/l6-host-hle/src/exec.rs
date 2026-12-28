//! Running payload ARM code against the machine's models.
//!
//! The guest address space is shared memory (`arm`), every address at its
//! own offset, and the `l6-arm-exec` worker runs payload code in it. The
//! stock firmware's code ranges trap: when payload code reaches one, the
//! worker stops and the HLE runs what is there. A hooked stock function
//! continues at its first handler, as the patched image's branch does; a
//! continuation's resume address and any other stock function run the
//! function's model with the call's arguments (AAPCS: r0-r3, then stack
//! words) and return to the link register. A call the HLE makes into
//! payload code returns to `RETURN`, an address that also traps.

use crate::Error;
use crate::arm::{Builtin, Cpu, SharedMemory, Stop, Worker};
use crate::machine::State;
use crate::memory::Guest;
use std::collections::BTreeMap;

/// Bytes of shared memory: through the private peripheral bus.
pub const GUEST_SIZE: usize = 0xe010_0000;
/// The private peripheral bus and the system control space page in it.
const PPB: u32 = 0xe000_0000;
const PPB_END: u32 = 0xe010_0000;
const SYSTEM_CONTROL: u32 = 0xe000_e000;
const PAGE: u32 = 0x1000;

/// Where a call the HLE makes returns: the link register it passes.
pub const RETURN: u32 = 0x0070_0000;
/// Where a task's function returns.
pub const TASK_EXIT: u32 = RETURN + 0x10;
/// The stack the HLE's own calls into payload code start on, in guest memory
/// no firmware or payload address reaches.
const STACK_TOP: u32 = 0x0100_0000;
/// Space left below an interrupted payload frame before a nested call's.
const NESTED_GAP: u32 = 64;
/// Stack words past r0-r3 a model may read as arguments.
const STACK_ARGUMENTS: usize = 4;
/// How long one run of payload code may take before the HLE takes it for
/// a hang, in microseconds.
const TIMEOUT_US: u64 = 60_000_000;

/// The worker, the memory it shares, and what traps mean.
pub struct Exec {
    memory: SharedMemory,
    worker: Worker,
    /// The stack pointer of each payload frame a model runs inside,
    /// innermost last.
    pub(crate) frames: Vec<u32>,
    /// The handler each hooked stock address continues at, Thumb bit set.
    pub(crate) heads: BTreeMap<u32, u32>,
    /// The stock function each continuation stub, or resume address,
    /// continues.
    pub(crate) resumes: BTreeMap<u32, String>,
    /// Declared firmware names by address.
    functions: BTreeMap<u32, Vec<&'static str>>,
    /// Static payloads' address ranges, for naming a caller.
    units: Vec<(u32, u32, String)>,
}

impl Exec {
    /// Start a worker over fresh guest memory for `model`: the firmware's
    /// address space and the PPB mapped, its code ranges trapped, and its
    /// memory routines run by the worker itself.
    pub fn new(model: l6fw::Model) -> Result<Self, Error> {
        let fail = |error: &dyn std::fmt::Display| {
            Error::Payload(format!("cannot start the ARM worker: {error}"))
        };
        let memory = SharedMemory::create(GUEST_SIZE).map_err(|error| fail(&error))?;
        let executable = crate::arm::worker_executable()
            .ok_or_else(|| fail(&"no l6-arm-exec beside this executable (or L6_ARM_EXEC)"))?;
        let mut worker = Worker::start(&executable, &memory).map_err(|error| fail(&error))?;
        let setup = |worker: &mut Worker| -> Result<(), crate::arm::ExecError> {
            worker.map(0, crate::memory::L6MAX_END)?;
            worker.map(PPB, SYSTEM_CONTROL - PPB)?;
            worker.map(SYSTEM_CONTROL + PAGE, PPB_END - SYSTEM_CONTROL - PAGE)?;
            worker.system_control(SYSTEM_CONTROL)?;
            for (start, end) in stock_code(model) {
                worker.trap(start, end)?;
            }
            for (address, builtin) in builtins(model) {
                worker.builtin(address, builtin)?;
            }
            Ok(())
        };
        setup(&mut worker).map_err(|error| fail(&error))?;
        let mut functions = BTreeMap::<u32, Vec<&'static str>>::new();
        let symbols: Vec<&'static firmware_api::Symbol> = match model {
            l6fw::Model::L6 => firmware_api::l6::symbols().collect(),
            l6fw::Model::L6max => firmware_api::l6max::symbols().collect(),
        };
        for symbol in symbols {
            functions
                .entry(symbol.address & !1)
                .or_default()
                .push(symbol.name);
        }
        Ok(Self {
            memory,
            worker,
            frames: Vec::new(),
            heads: BTreeMap::new(),
            resumes: BTreeMap::new(),
            functions,
            units: Vec::new(),
        })
    }

    pub fn bytes(&mut self) -> &mut [u8] {
        self.memory.bytes()
    }

    pub fn guest(&mut self) -> Guest<'_> {
        Guest::new(self.memory.bytes())
    }

    /// Code at `start..end` changed: drop the worker's translation of it.
    pub fn flush(&mut self, start: u32, end: u32) -> Result<(), Error> {
        self.worker
            .flush(start, end)
            .map_err(|error| Error::Payload(error.to_string()))
    }

    /// Stop payload code that reaches `address`, a continuation stub, and
    /// serve stock function `site` there instead.
    pub fn continue_at(&mut self, address: u32, site: &str) -> Result<(), Error> {
        self.worker
            .trap(address, address + 2)
            .map_err(|error| Error::Payload(error.to_string()))?;
        self.resumes.insert(address, site.to_owned());
        Ok(())
    }

    /// Note a static payload at `base..end` named `name`.
    pub fn add_unit(&mut self, base: u32, end: u32, name: &str) {
        self.units.push((base, end, name.to_owned()));
    }

    /// The firmware names declared at `address` whose model is `model`.
    pub fn functions_at(&self, address: u32) -> &[&'static str] {
        self.functions
            .get(&address)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// The payload whose code holds `address`.
    pub fn owner(&self, address: u32) -> String {
        let address = address & !1;
        self.units
            .iter()
            .find(|(base, end, _)| (*base..*end).contains(&address))
            .map_or_else(|| "a card module".into(), |(_, _, name)| name.clone())
    }

    fn run(&mut self, cpu: &Cpu) -> Result<(Stop, Cpu), Error> {
        self.worker
            .run(cpu, TIMEOUT_US)
            .map_err(|error| Error::Payload(error.to_string()))
    }
}

/// The stock code ranges of `model`'s address space: the ITCM and the
/// HLE's stubs below its own data, the tightly coupled and on-chip RAM that
/// startup copies code into, the FlexSPI window, and the stock MAIN image.
fn stock_code(model: l6fw::Model) -> [(u32, u32); 4] {
    let main_end = crate::sym!(model, main_image_end);
    [
        (0, 0x0080_0000),
        (0x2000_0000, 0x3000_0000),
        (0x6000_0000, 0x7000_0000),
        (0x8000_0000, main_end),
    ]
}

/// Whether `address` is in `model`'s stock code.
pub fn is_stock_code(model: l6fw::Model, address: u32) -> bool {
    let address = address & !1;
    stock_code(model)
        .iter()
        .any(|&(start, end)| (start..end).contains(&address))
}

/// The firmware's memory routines, which payloads bind to.
fn builtins(model: l6fw::Model) -> [(u32, Builtin); 5] {
    [
        (crate::sym!(model, firmware_memcpy), Builtin::Copy),
        (crate::sym!(model, firmware_memset), Builtin::Fill),
        (
            crate::sym!(model, firmware_aeabi_memset),
            Builtin::AeabiFill,
        ),
        (crate::sym!(model, firmware_aeabi_memclr), Builtin::Clear),
        (crate::sym!(model, firmware_memcmp), Builtin::Compare),
    ]
}

/// The machine's state and the code that runs against it.
pub struct Core {
    pub state: State,
    pub exec: Exec,
}

impl Core {
    pub fn guest(&mut self) -> Guest<'_> {
        self.exec.guest()
    }

    /// Guest memory and machine state at once.
    pub fn parts(&mut self) -> (Guest<'_>, &mut State) {
        (Guest::new(self.exec.memory.bytes()), &mut self.state)
    }
}

/// How a run of payload code ended.
pub enum Ran {
    /// It returned where the call said, with these registers.
    Returned(Cpu),
    /// The task it runs blocked; these registers continue it.
    Suspended(Cpu),
}

/// Registers for calling `address` with `args` on the stack at `sp`,
/// returning to `link`. Arguments past four go on the stack, which this
/// writes.
pub fn call_frame(
    core: &mut Core,
    address: u32,
    args: &[u32],
    sp: u32,
    link: u32,
) -> Result<Cpu, Error> {
    let mut cpu = Cpu {
        xpsr: 1 << 24,
        ..Cpu::default()
    };
    let extra = args.len().saturating_sub(4) as u32;
    let sp = (sp - extra * 4) & !7;
    for (index, &arg) in args.iter().enumerate().skip(4) {
        core.guest().set_u32(sp + 4 * (index as u32 - 4), arg)?;
    }
    for (register, &arg) in cpu.r.iter_mut().zip(args.iter().take(4)) {
        *register = arg;
    }
    cpu.r[Cpu::SP] = sp;
    cpu.r[Cpu::LR] = link | 1;
    cpu.r[Cpu::PC] = address & !1;
    Ok(cpu)
}

/// Where the HLE's next call into payload code puts its frame: below the
/// innermost payload frame a model runs inside, or at the top of its stack.
fn next_stack(core: &Core) -> u32 {
    core.exec
        .frames
        .last()
        .map_or(STACK_TOP, |sp| (sp - NESTED_GAP) & !7)
}

/// Call payload code at `address` with word arguments: its r0.
pub fn call(core: &mut Core, address: u32, args: &[u32]) -> Result<u32, Error> {
    call_returning_to(core, address, args, RETURN)
}

/// Call `address` as the instruction before `link` does, returning there:
/// the hooks on one call instruction tell their caller by the link register.
pub fn call_returning_to(
    core: &mut Core,
    address: u32,
    args: &[u32],
    link: u32,
) -> Result<u32, Error> {
    let cpu = call_frame(core, address, args, next_stack(core), link)?;
    match run(core, cpu, link)? {
        Ran::Returned(cpu) => Ok(cpu.r[0]),
        Ran::Suspended(_) => Err(Error::Trap {
            payload: core.exec.owner(address),
            reason: "a task blocked outside its own frames".into(),
        }),
    }
}

/// What a model did with a call.
pub enum Served {
    /// It returned, with r0 if it sets it.
    Value(Option<u32>),
    /// The current task blocked in it.
    Blocked,
}

/// Run payload code from `cpu` until it returns to `link` with the stack
/// it started with.
pub fn run(core: &mut Core, mut cpu: Cpu, link: u32) -> Result<Ran, Error> {
    let entry_sp = cpu.r[Cpu::SP];
    let link = link & !1;
    loop {
        let (stop, mut stopped) = core.exec.run(&cpu)?;
        let pc = stopped.r[Cpu::PC];
        match stop {
            Stop::Trap if pc == link && stopped.r[Cpu::SP] == entry_sp => {
                return Ok(Ran::Returned(stopped));
            }
            Stop::Trap => {
                if let Some(&head) = core.exec.heads.get(&pc) {
                    stopped.r[Cpu::PC] = head & !1;
                    cpu = stopped;
                    continue;
                }
                let caller = stopped.r[Cpu::LR];
                let mut args = stopped.r[..4].to_vec();
                for index in 0..STACK_ARGUMENTS as u32 {
                    let word = core.guest().u32(stopped.r[Cpu::SP] + 4 * index);
                    args.push(word.unwrap_or(0));
                }
                let payload = core.exec.owner(caller);
                core.exec.frames.push(stopped.r[Cpu::SP]);
                let served = crate::services::serve(core, pc, &payload, &args);
                core.exec.frames.pop();
                match served? {
                    Served::Value(value) => {
                        if let Some(value) = value {
                            stopped.r[0] = value;
                        }
                        stopped.r[Cpu::PC] = caller & !1;
                        cpu = stopped;
                    }
                    Served::Blocked => {
                        stopped.r[Cpu::PC] = caller & !1;
                        return Ok(Ran::Suspended(stopped));
                    }
                }
            }
            Stop::Fault { access, address } => {
                return Err(Error::Trap {
                    payload: core.exec.owner(pc),
                    reason: format!(
                        "{access:?} of unmapped {address:#010x} at {pc:#010x} (lr {:#010x})",
                        stopped.r[Cpu::LR]
                    ),
                });
            }
            Stop::Timeout => {
                return Err(Error::Trap {
                    payload: core.exec.owner(pc),
                    reason: format!(
                        "ran for {} s without returning, at {pc:#010x}",
                        TIMEOUT_US / 1_000_000
                    ),
                });
            }
        }
    }
}

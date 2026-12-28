//! `l6-arm-exec --fd N --size BYTES`: runs ARM Cortex-M7 code in the
//! Unicorn engine for `l6-host-hle`, which starts it and talks to it over
//! its standard input and output (see `arm-exec-protocol`).
//!
//! The worker knows nothing about the firmware or the patches. It maps the
//! host's shared guest memory, runs code until it reaches a range the host
//! traps, and runs the few C library routines the host names as builtins.

use arm_exec_protocol::{Access, Builtin, Cpu, Reply, Request, Stop};
use std::collections::HashMap;
use std::io::{self, BufReader, BufWriter};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use unicorn_engine::{
    Arch, ArmCpuModel, HookType, MemType, Mode, Prot, RegisterARM, Unicorn, uc_error,
};

struct Worker {
    /// The shared memory, mapped here: guest address = offset.
    base: *mut u8,
    size: usize,
    builtins: HashMap<u32, Builtin>,
    stop: Option<Stop>,
    /// The system control space page, if modelled.
    system_control: Option<u32>,
    /// Zero pages that back reads made with bus faults ignored, until the
    /// run ends.
    zero_pages: Vec<(u32, Box<[u8; PAGE]>)>,
    watchdog: Option<Watchdog>,
}

/// Stops a run that outlives its time limit. Unicorn's own limit starts a
/// thread for every run, which costs more than a short run itself; this
/// one thread serves them all.
struct Watchdog {
    state: Arc<(Mutex<Watch>, Condvar)>,
}

#[derive(Default)]
struct Watch {
    /// The running run's deadline.
    deadline: Option<Instant>,
    expired: bool,
}

/// The engine handle, for the one call Unicorn allows from another thread.
struct Handle(*mut unicorn_engine::uc_engine);
unsafe impl Send for Handle {}

impl Watchdog {
    fn start(handle: Handle) -> Self {
        let state = Arc::new((Mutex::new(Watch::default()), Condvar::new()));
        let shared = Arc::clone(&state);
        std::thread::spawn(move || {
            let handle = handle;
            let (lock, wake) = &*shared;
            let mut watch = lock.lock().expect("watchdog lock");
            loop {
                watch = match watch.deadline {
                    None => wake.wait(watch).expect("watchdog lock"),
                    Some(deadline) if Instant::now() >= deadline => {
                        watch.expired = true;
                        watch.deadline = None;
                        // Under the lock: the run cannot have ended and
                        // another begun.
                        unsafe { unicorn_engine::uc_emu_stop(handle.0) };
                        watch
                    }
                    Some(deadline) => {
                        let left = deadline.saturating_duration_since(Instant::now());
                        wake.wait_timeout(watch, left).expect("watchdog lock").0
                    }
                };
            }
        });
        Self { state }
    }

    /// A run starts that may take `timeout_us` microseconds, 0 for ever.
    fn arm(&self, timeout_us: u64) {
        let (lock, wake) = &*self.state;
        let mut watch = lock.lock().expect("watchdog lock");
        watch.expired = false;
        watch.deadline =
            (timeout_us != 0).then(|| Instant::now() + Duration::from_micros(timeout_us));
        wake.notify_one();
    }

    /// The run ended: whether its time ran out.
    fn disarm(&self) -> bool {
        let (lock, _) = &*self.state;
        let mut watch = lock.lock().expect("watchdog lock");
        watch.deadline = None;
        watch.expired
    }
}

impl Worker {
    fn word(&self, address: u32) -> u32 {
        let at = address as usize;
        assert!(at + 4 <= self.size);
        // SAFETY: in bounds of the mapping, which lives as long as the worker.
        unsafe { std::ptr::read_unaligned(self.base.add(at).cast::<u32>()) }
    }

    fn set_word(&mut self, address: u32, value: u32) {
        let at = address as usize;
        assert!(at + 4 <= self.size);
        // SAFETY: as in `word`.
        unsafe { std::ptr::write_unaligned(self.base.add(at).cast::<u32>(), value) }
    }
}

const PAGE: usize = 0x1000;
/// System control space offsets.
const CCR: u32 = 0xd14;
const CFSR: u32 = 0xd28;
const BFAR: u32 = 0xd38;
/// CFSR and HFSR, whose bits a write of one clears.
const WRITE_ONE_TO_CLEAR: std::ops::Range<u32> = 0xd28..0xd30;
const CCR_BFHFNMIGN: u32 = 1 << 8;
const CFSR_PRECISERR: u32 = 1 << 9;
const CFSR_BFARVALID: u32 = 1 << 15;

fn main() {
    if let Err(error) = run() {
        eprintln!("l6-arm-exec: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let (mut fd, mut size) = (None, None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--fd" => fd = args.next().map(|fd| fd.parse::<i32>()).transpose()?,
            "--size" => size = args.next().map(|size| size.parse::<usize>()).transpose()?,
            _ => return Err(format!("unknown argument {arg}").into()),
        }
    }
    let (fd, size) = (
        fd.ok_or("missing --fd N")?,
        size.ok_or("missing --size BYTES")?,
    );
    let base = map_shared(fd, size)?;

    let worker = Worker {
        base,
        size,
        builtins: HashMap::new(),
        stop: None,
        system_control: None,
        zero_pages: Vec::new(),
        watchdog: None,
    };
    // Not `Mode::MCLASS`: Unicorn 2.1.5 then always builds a Cortex-M33,
    // which has no double-precision unit. The Cortex-M7 model is M-profile
    // by itself.
    let mut uc = Unicorn::new_with_data(Arch::ARM, Mode::THUMB, worker).map_err(engine)?;
    uc.ctl_set_cpu_model(ArmCpuModel::CORTEX_M7 as i32)
        .map_err(engine)?;
    uc.get_data_mut().watchdog = Some(Watchdog::start(Handle(uc.get_handle())));
    uc.add_mem_hook(
        HookType::MEM_READ_UNMAPPED | HookType::MEM_WRITE_UNMAPPED | HookType::MEM_FETCH_UNMAPPED,
        0,
        u64::MAX,
        |uc, kind, address, _, _| {
            if kind == MemType::READ_UNMAPPED && ignores_bus_fault(uc, address as u32) {
                return true;
            }
            let access = match kind {
                MemType::WRITE_UNMAPPED => Access::Write,
                MemType::FETCH_UNMAPPED => Access::Fetch,
                _ => Access::Read,
            };
            uc.get_data_mut().stop = Some(Stop::Fault {
                access,
                address: address as u32,
            });
            false
        },
    )
    .map_err(engine)?;

    let mut input = BufReader::new(io::stdin().lock());
    let mut output = BufWriter::new(io::stdout().lock());
    loop {
        let request = match Request::receive(&mut input) {
            Ok(request) => request,
            // The host went away.
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error.into()),
        };
        let reply = match request {
            Request::Quit => return Ok(()),
            request => handle(&mut uc, base, size, request).unwrap_or_else(Reply::Error),
        };
        reply.send(&mut output)?;
    }
}

/// With FAULTMASK set and `CCR.BFHFNMIGN`, a precise data bus fault is
/// recorded and the load completes: back the page with zeros for the rest of
/// the run.
fn ignores_bus_fault(uc: &mut Unicorn<'_, Worker>, address: u32) -> bool {
    let Some(page) = uc.get_data().system_control else {
        return false;
    };
    let faultmask = uc.reg_read(RegisterARM::FAULTMASK).unwrap_or(0) & 1 != 0;
    if !faultmask || uc.get_data().word(page + CCR) & CCR_BFHFNMIGN == 0 {
        return false;
    }
    let worker = uc.get_data_mut();
    let status = worker.word(page + CFSR);
    worker.set_word(page + CFSR, status | CFSR_PRECISERR | CFSR_BFARVALID);
    worker.set_word(page + BFAR, address);
    let address = address & !(PAGE as u32 - 1);
    let mut zeros = Box::new([0u8; PAGE]);
    // SAFETY: the page lives in `zero_pages` until it is unmapped.
    let mapped = unsafe {
        uc.mem_map_ptr(
            address.into(),
            PAGE as u64,
            Prot::READ,
            zeros.as_mut_ptr().cast(),
        )
    };
    if mapped.is_err() {
        return false;
    }
    uc.get_data_mut().zero_pages.push((address, zeros));
    true
}

fn engine(error: uc_error) -> String {
    format!("unicorn: {error:?}")
}

/// Open and map the host's shared object.
/// Map the host's shared memory, which it passed on descriptor `fd`.
fn map_shared(fd: i32, size: usize) -> Result<*mut u8, Box<dyn std::error::Error>> {
    unsafe {
        let base = libc::mmap(
            std::ptr::null_mut(),
            size,
            libc::PROT_READ | libc::PROT_WRITE,
            libc::MAP_SHARED,
            fd,
            0,
        );
        libc::close(fd);
        if base == libc::MAP_FAILED {
            return Err(format!("mmap: {}", io::Error::last_os_error()).into());
        }
        Ok(base.cast())
    }
}

fn handle(
    uc: &mut Unicorn<'_, Worker>,
    base: *mut u8,
    size: usize,
    request: Request,
) -> Result<Reply, String> {
    match request {
        Request::Map { address, size: len } => {
            let end = address as usize + len as usize;
            if end > size {
                return Err(format!(
                    "{address:#x}+{len:#x} is past the shared memory's end"
                ));
            }
            unsafe {
                uc.mem_map_ptr(
                    address.into(),
                    len.into(),
                    Prot::ALL,
                    base.add(address as usize).cast(),
                )
            }
            .map_err(engine)?;
        }
        Request::Trap { start, end } => {
            uc.add_code_hook(start.into(), u64::from(end) - 1, |uc, address, _| {
                let address = address as u32;
                if let Some(&builtin) = uc.get_data().builtins.get(&address) {
                    if let Err(stop) = run_builtin(uc, builtin) {
                        uc.get_data_mut().stop = Some(stop);
                        let _ = uc.emu_stop();
                    }
                    return;
                }
                uc.get_data_mut().stop = Some(Stop::Trap);
                let _ = uc.emu_stop();
            })
            .map_err(engine)?;
        }
        Request::Builtin { address, builtin } => {
            uc.get_data_mut().builtins.insert(address, builtin);
        }
        Request::Run { cpu, timeout_us } => {
            set_cpu(uc, &cpu).map_err(engine)?;
            uc.get_data_mut().stop = None;
            let watchdog = uc.get_data().watchdog.as_ref().expect("the watchdog runs");
            watchdog.arm(timeout_us);
            let result = uc.emu_start(u64::from(cpu.r[Cpu::PC]) | 1, 0, 0, 0);
            let expired = uc
                .get_data()
                .watchdog
                .as_ref()
                .is_some_and(Watchdog::disarm);
            let stop = uc.get_data_mut().stop.take();
            for (address, _) in std::mem::take(&mut uc.get_data_mut().zero_pages) {
                uc.mem_unmap(address.into(), PAGE as u64).map_err(engine)?;
            }
            let stop = match (result, stop) {
                (_, Some(stop)) => stop,
                (Ok(()), None) if expired => Stop::Timeout,
                // Unicorn ends a run at its `until` address, 0, before any
                // hook: a call through a null pointer.
                (Ok(()), None) if uc.reg_read(RegisterARM::PC) == Ok(0) => Stop::Trap,
                (Ok(()), None) => return Err("the run ended without a stop".into()),
                (Err(error), None) => {
                    return Err(format!(
                        "{} at {:#x}",
                        engine(error),
                        uc.reg_read(RegisterARM::PC).unwrap_or(0)
                    ));
                }
            };
            return Ok(Reply::Stopped {
                stop,
                cpu: get_cpu(uc).map_err(engine)?,
            });
        }
        Request::Flush { start, end } => {
            uc.ctl_remove_cache(start.into(), end.into())
                .map_err(engine)?;
        }
        Request::SystemControl { address } => {
            if address as usize + PAGE > size || address as usize % PAGE != 0 {
                return Err(format!("{address:#x} is no page of the shared memory"));
            }
            // It replaces the page's plain mapping, if any.
            let _ = uc.mem_unmap(address.into(), PAGE as u64);
            uc.mmio_map(
                address.into(),
                PAGE as u64,
                Some(
                    move |uc: &mut Unicorn<'_, Worker>, offset: u64, len: usize| {
                        let worker = uc.get_data();
                        let at = address as usize + offset as usize;
                        let mut bytes = [0u8; 8];
                        // SAFETY: inside the page, which is inside the mapping.
                        unsafe {
                            std::ptr::copy_nonoverlapping(
                                worker.base.add(at),
                                bytes.as_mut_ptr(),
                                len.min(8),
                            )
                        };
                        u64::from_le_bytes(bytes)
                    },
                ),
                Some(
                    move |uc: &mut Unicorn<'_, Worker>, offset: u64, len: usize, value: u64| {
                        let worker = uc.get_data_mut();
                        for index in 0..len.min(8) {
                            let register = offset as u32 + index as u32;
                            let at = address as usize + register as usize;
                            let byte = (value >> (8 * index)) as u8;
                            // SAFETY: as for reads.
                            unsafe {
                                let cell = worker.base.add(at);
                                *cell = if WRITE_ONE_TO_CLEAR.contains(&register) {
                                    *cell & !byte
                                } else {
                                    byte
                                };
                            }
                        }
                    },
                ),
            )
            .map_err(engine)?;
            uc.get_data_mut().system_control = Some(address);
        }
        Request::Quit => unreachable!(),
    }
    Ok(Reply::Done)
}

/// Run a builtin with the AAPCS arguments in R0-R2, then return to LR.
fn run_builtin(uc: &mut Unicorn<'_, Worker>, builtin: Builtin) -> Result<(), Stop> {
    let reg = |uc: &Unicorn<'_, Worker>, index: i32| {
        uc.reg_read(RegisterARM::R0 as i32 + index).unwrap_or(0) as u32
    };
    let (a, b, c) = (reg(uc, 0), reg(uc, 1), reg(uc, 2));
    let fault = |access, address| Stop::Fault { access, address };
    let read = |uc: &Unicorn<'_, Worker>, address: u32, len: u32| {
        uc.mem_read_as_vec(address.into(), len as usize)
            .map_err(|_| fault(Access::Read, address))
    };
    let result = match builtin {
        Builtin::Copy => {
            let bytes = read(uc, b, c)?;
            uc.mem_write(a.into(), &bytes)
                .map_err(|_| fault(Access::Write, a))?;
            Some(a)
        }
        Builtin::Fill | Builtin::AeabiFill | Builtin::Clear => {
            let (len, value) = match builtin {
                Builtin::Fill => (c, b as u8),
                Builtin::AeabiFill => (b, c as u8),
                _ => (b, 0),
            };
            uc.mem_write(a.into(), &vec![value; len as usize])
                .map_err(|_| fault(Access::Write, a))?;
            (builtin == Builtin::Fill).then_some(a)
        }
        Builtin::Compare => {
            let (left, right) = (read(uc, a, c)?, read(uc, b, c)?);
            let sign = left
                .iter()
                .zip(&right)
                .find(|(x, y)| x != y)
                .map_or(0, |(x, y)| i32::from(*x) - i32::from(*y));
            Some(sign as u32)
        }
    };
    if let Some(result) = result {
        let _ = uc.reg_write(RegisterARM::R0, result.into());
    }
    let lr = uc.reg_read(RegisterARM::LR).unwrap_or(0);
    let _ = uc.reg_write(RegisterARM::PC, lr | 1);
    Ok(())
}

fn set_cpu(uc: &mut Unicorn<'_, Worker>, cpu: &Cpu) -> Result<(), uc_error> {
    for (index, &value) in cpu.r[..13].iter().enumerate() {
        uc.reg_write(RegisterARM::R0 as i32 + index as i32, value.into())?;
    }
    uc.reg_write(RegisterARM::SP, cpu.r[Cpu::SP].into())?;
    uc.reg_write(RegisterARM::LR, cpu.r[Cpu::LR].into())?;
    for (index, &value) in cpu.s.iter().enumerate() {
        uc.reg_write(RegisterARM::S0 as i32 + index as i32, value.into())?;
    }
    uc.reg_write(RegisterARM::FPSCR, cpu.fpscr.into())?;
    uc.reg_write(RegisterARM::XPSR, cpu.xpsr.into())?;
    uc.reg_write(RegisterARM::PRIMASK, cpu.primask.into())?;
    uc.reg_write(RegisterARM::FAULTMASK, cpu.faultmask.into())?;
    uc.reg_write(RegisterARM::BASEPRI, cpu.basepri.into())?;
    uc.reg_write(RegisterARM::CONTROL, cpu.control.into())?;
    Ok(())
}

fn get_cpu(uc: &Unicorn<'_, Worker>) -> Result<Cpu, uc_error> {
    let read = |reg: i32| uc.reg_read(reg).map(|value| value as u32);
    let mut cpu = Cpu::default();
    for index in 0..13 {
        cpu.r[index] = read(RegisterARM::R0 as i32 + index as i32)?;
    }
    cpu.r[Cpu::SP] = read(RegisterARM::SP as i32)?;
    cpu.r[Cpu::LR] = read(RegisterARM::LR as i32)?;
    cpu.r[Cpu::PC] = read(RegisterARM::PC as i32)? & !1;
    for index in 0..32 {
        cpu.s[index] = read(RegisterARM::S0 as i32 + index as i32)?;
    }
    cpu.fpscr = read(RegisterARM::FPSCR as i32)?;
    cpu.xpsr = read(RegisterARM::XPSR as i32)?;
    cpu.primask = read(RegisterARM::PRIMASK as i32)?;
    cpu.faultmask = read(RegisterARM::FAULTMASK as i32)?;
    cpu.basepri = read(RegisterARM::BASEPRI as i32)?;
    cpu.control = read(RegisterARM::CONTROL as i32)?;
    Ok(cpu)
}

//! Guest memory and ARM execution: a POSIX shared-memory object holds the
//! guest address space, with every address at its own offset, and the
//! `l6-arm-exec` worker process runs payload code in it.
//!
//! The worker links the GPL-2.0-only Unicorn engine, so it runs in its own
//! process and this crate links only its message definitions.

pub use arm_exec_protocol::{Access, Builtin, Cpu, Stop};
use arm_exec_protocol::{Reply, Request};
use std::{
    io::{BufReader, BufWriter},
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};

/// The descriptor the worker finds the shared memory on.
const WORKER_MEMORY_FD: i32 = 3;

/// The guest address space: a shared-memory object of `len` bytes mapped
/// into this process. Pages the guest never touches take no memory. Its
/// name is removed as soon as it exists, so nothing outlives the process;
/// the worker inherits the descriptor.
pub struct SharedMemory {
    fd: OwnedFd,
    base: *mut u8,
    len: usize,
}

impl SharedMemory {
    pub fn create(len: usize) -> std::io::Result<Self> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let fd = loop {
            // macOS limits shared-memory names to 31 bytes. A name an
            // earlier process with this ID left is skipped.
            let name = format!(
                "/l6hle.{}.{}",
                std::process::id(),
                NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            );
            let c_name = std::ffi::CString::new(name).unwrap();
            let fd = unsafe {
                libc::shm_open(
                    c_name.as_ptr(),
                    libc::O_RDWR | libc::O_CREAT | libc::O_EXCL,
                    0o600 as libc::c_uint,
                )
            };
            if fd >= 0 {
                unsafe { libc::shm_unlink(c_name.as_ptr()) };
                break unsafe { OwnedFd::from_raw_fd(fd) };
            }
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::EEXIST) {
                return Err(error);
            }
        };
        unsafe {
            let sized = libc::ftruncate(fd.as_raw_fd(), len as libc::off_t);
            let base = if sized == 0 {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_SHARED,
                    fd.as_raw_fd(),
                    0,
                )
            } else {
                libc::MAP_FAILED
            };
            if base == libc::MAP_FAILED {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self {
                fd,
                base: base.cast(),
                len,
            })
        }
    }

    pub fn bytes(&mut self) -> &mut [u8] {
        unsafe { std::slice::from_raw_parts_mut(self.base, self.len) }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}

impl Drop for SharedMemory {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.base.cast(), self.len) };
    }
}

// The mapping is owned by this value alone; the worker writes it only while
// a request is outstanding, which takes `&mut Worker`.
unsafe impl Send for SharedMemory {}

/// Errors from the worker or its pipe.
#[derive(Debug)]
pub struct ExecError(pub String);

impl std::fmt::Display for ExecError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "ARM worker: {}", self.0)
    }
}

impl std::error::Error for ExecError {}

impl From<std::io::Error> for ExecError {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

/// The running `l6-arm-exec` process.
pub struct Worker {
    child: Child,
    input: BufWriter<ChildStdin>,
    output: BufReader<ChildStdout>,
}

/// Where the worker executable is: `L6_ARM_EXEC`, else beside this
/// executable or in one of its parent directories, where Cargo puts the
/// target directory's binaries for a test executable.
pub fn worker_executable() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("L6_ARM_EXEC") {
        return Some(path.into());
    }
    let exe = std::env::current_exe().ok()?;
    let name = format!("l6-arm-exec{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .take(6)
        .map(|dir| dir.join(&name))
        .find(|path| path.is_file())
}

impl Worker {
    pub fn start(executable: &Path, memory: &SharedMemory) -> Result<Self, ExecError> {
        let fd = memory.fd.as_raw_fd();
        let mut command = Command::new(executable);
        command.args([
            "--fd",
            &WORKER_MEMORY_FD.to_string(),
            "--size",
            &memory.len().to_string(),
        ]);
        // `dup2` leaves the copy open across exec; on the descriptor itself
        // it does nothing, so clear close-on-exec there.
        unsafe {
            command.pre_exec(move || {
                let kept = if fd == WORKER_MEMORY_FD {
                    libc::fcntl(fd, libc::F_SETFD, 0)
                } else {
                    libc::dup2(fd, WORKER_MEMORY_FD)
                };
                if kept < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| ExecError(format!("{}: {error}", executable.display())))?;
        let input = BufWriter::new(child.stdin.take().unwrap());
        let output = BufReader::new(child.stdout.take().unwrap());
        Ok(Self {
            child,
            input,
            output,
        })
    }

    fn request(&mut self, request: Request) -> Result<Reply, ExecError> {
        request.send(&mut self.input)?;
        match Reply::receive(&mut self.output)? {
            Reply::Error(message) => Err(ExecError(message)),
            reply => Ok(reply),
        }
    }

    fn done(&mut self, request: Request) -> Result<(), ExecError> {
        match self.request(request)? {
            Reply::Done => Ok(()),
            reply => Err(ExecError(format!("unexpected reply {reply:?}"))),
        }
    }

    pub fn map(&mut self, address: u32, size: u32) -> Result<(), ExecError> {
        self.done(Request::Map { address, size })
    }

    pub fn trap(&mut self, start: u32, end: u32) -> Result<(), ExecError> {
        self.done(Request::Trap { start, end })
    }

    pub fn builtin(&mut self, address: u32, builtin: Builtin) -> Result<(), ExecError> {
        self.done(Request::Builtin { address, builtin })
    }

    pub fn flush(&mut self, start: u32, end: u32) -> Result<(), ExecError> {
        self.done(Request::Flush { start, end })
    }

    /// Model the system control space page at `address`.
    pub fn system_control(&mut self, address: u32) -> Result<(), ExecError> {
        self.done(Request::SystemControl { address })
    }

    /// Run from `cpu` until a trap or fault, or `timeout_us` microseconds.
    pub fn run(&mut self, cpu: &Cpu, timeout_us: u64) -> Result<(Stop, Cpu), ExecError> {
        match self.request(Request::Run {
            cpu: *cpu,
            timeout_us,
        })? {
            Reply::Stopped { stop, cpu } => Ok((stop, cpu)),
            reply => Err(ExecError(format!("unexpected reply {reply:?}"))),
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = Request::Quit.send(&mut self.input);
        let _ = self.child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STOCK: u32 = 0x8000_0000;
    const PAYLOAD: u32 = 0x8010_0000;
    const RETURN: u32 = 0x8000_1000;

    fn worker(memory: &SharedMemory) -> Option<Worker> {
        // The worker is its own package: build it if this test run did not.
        let executable = worker_executable().or_else(|| {
            let status = Command::new(env!("CARGO"))
                .args(["build", "-q", "-p", "l6-arm-exec"])
                .status()
                .ok()?;
            status.success().then_some(())?;
            worker_executable()
        })?;
        Some(Worker::start(&executable, memory).unwrap())
    }

    fn put(memory: &mut SharedMemory, address: u32, halves: &[u16]) {
        for (i, half) in halves.iter().enumerate() {
            let at = address as usize + i * 2;
            memory.bytes()[at..at + 2].copy_from_slice(&half.to_le_bytes());
        }
    }

    #[test]
    fn runs_thumb_code_until_stock_code() {
        let mut memory = SharedMemory::create(0x8400_0000).unwrap();
        put(
            &mut memory,
            PAYLOAD,
            &[
                0xb500, // push {lr}
                0xee00, 0x0a10, // vmov s0, r0
                0xee30, 0x0a00, // vadd.f32 s0, s0, s0
                // Effects use the M7's double-precision unit.
                0xeeb6, 0x2b00, // vmov.f64 d2, #0.5
                0xeeb7, 0x0ac0, // vcvt.f64.f32 d0, s0
                0xee30, 0x0b02, // vadd.f64 d0, d0, d2
                0xeeb7, 0x0bc0, // vcvt.f32.f64 s0, d0
                0xee10, 0x0a10, // vmov r0, s0
                0x4788, // blx r1
                0xbd00, // pop {pc}
            ],
        );
        let Some(mut worker) = worker(&memory) else {
            panic!("l6-arm-exec is not built");
        };
        worker.map(STOCK, 0x20_0000).unwrap();
        worker.trap(STOCK, PAYLOAD).unwrap();
        let mut cpu = Cpu::default();
        cpu.r[Cpu::SP] = PAYLOAD + 0x8000;
        cpu.r[0] = 1.5f32.to_bits();
        cpu.r[1] = STOCK | 1;
        cpu.r[Cpu::LR] = RETURN | 1;
        cpu.r[Cpu::PC] = PAYLOAD;
        let (stop, mut cpu) = worker.run(&cpu, 0).unwrap();
        assert_eq!((stop, cpu.r[Cpu::PC]), (Stop::Trap, STOCK));
        assert_eq!(f32::from_bits(cpu.r[0]), 3.5);
        // Model the stock function: add one, then return.
        cpu.r[0] = (f32::from_bits(cpu.r[0]) + 1.0).to_bits();
        cpu.r[Cpu::PC] = cpu.r[Cpu::LR] & !1;
        let (stop, cpu) = worker.run(&cpu, 0).unwrap();
        assert_eq!((stop, cpu.r[Cpu::PC]), (Stop::Trap, RETURN));
        assert_eq!(f32::from_bits(cpu.r[0]), 4.5);
        // The worker wrote the stack in shared memory.
        let pushed = PAYLOAD + 0x8000 - 4;
        let word = &memory.bytes()[pushed as usize..pushed as usize + 4];
        assert_eq!(u32::from_le_bytes(word.try_into().unwrap()), RETURN | 1);
    }

    #[test]
    fn runs_builtins_and_reports_faults() {
        let mut memory = SharedMemory::create(0xe010_0000).unwrap();
        put(
            &mut memory,
            PAYLOAD,
            &[
                0xb500, // push {lr}
                0x4798, // blx r3
                0x6820, // ldr r0, [r4]
                0xbd00, // pop {pc}
            ],
        );
        memory.bytes()[0x8020_0000..0x8020_0004].copy_from_slice(b"abcd");
        let mut worker = worker(&memory).unwrap();
        worker.map(STOCK, 0x40_0000).unwrap();
        worker.trap(STOCK, PAYLOAD).unwrap();
        let memcpy = STOCK + 0x100;
        worker.builtin(memcpy, Builtin::Copy).unwrap();
        let mut cpu = Cpu::default();
        cpu.r[Cpu::SP] = PAYLOAD + 0x8000;
        (cpu.r[0], cpu.r[1], cpu.r[2], cpu.r[3]) = (0x8030_0000, 0x8020_0000, 4, memcpy | 1);
        cpu.r[4] = 0x6000_0000;
        cpu.r[Cpu::LR] = RETURN | 1;
        cpu.r[Cpu::PC] = PAYLOAD;
        let start = cpu;
        let (stop, cpu) = worker.run(&cpu, 0).unwrap();
        assert_eq!(&memory.bytes()[0x8030_0000..0x8030_0004], b"abcd");
        assert_eq!(
            stop,
            Stop::Fault {
                access: Access::Read,
                address: 0x6000_0000
            }
        );
        assert_eq!(cpu.r[Cpu::PC], PAYLOAD + 4);
        // With bus faults ignored, the read records a precise fault and
        // reads zero.
        const SCB: u32 = 0xe000_e000;
        worker.map(SCB, 0x1000).unwrap();
        worker.system_control(SCB).unwrap();
        let ccr = (SCB + 0xd14) as usize;
        memory.bytes()[ccr..ccr + 4].copy_from_slice(&(1u32 << 8).to_le_bytes());
        let mut cpu = start;
        cpu.faultmask = 1;
        let (stop, cpu) = worker.run(&cpu, 0).unwrap();
        assert_eq!((stop, cpu.r[Cpu::PC], cpu.r[0]), (Stop::Trap, RETURN, 0));
        let word = |memory: &mut SharedMemory, address: u32| {
            let at = address as usize;
            u32::from_le_bytes(memory.bytes()[at..at + 4].try_into().unwrap())
        };
        assert_eq!(word(&mut memory, SCB + 0xd28), (1 << 9) | (1 << 15));
        assert_eq!(word(&mut memory, SCB + 0xd38), 0x6000_0000);
        // Writing ones clears the status bits: str r1, [r0]; bx lr.
        put(&mut memory, PAYLOAD + 0x100, &[0x6001, 0x4770]);
        let mut cpu = start;
        (cpu.r[0], cpu.r[1]) = (SCB + 0xd28, 0xff00);
        cpu.r[Cpu::PC] = PAYLOAD + 0x100;
        worker.run(&cpu, 0).unwrap();
        assert_eq!(word(&mut memory, SCB + 0xd28), 0);
    }

    #[test]
    fn stops_a_run_that_outlives_its_time() {
        let mut memory = SharedMemory::create(0x8400_0000).unwrap();
        put(&mut memory, PAYLOAD, &[0xe7fe]); // b .
        let mut worker = worker(&memory).expect("l6-arm-exec is built");
        worker.map(STOCK, 0x20_0000).unwrap();
        let mut cpu = Cpu::default();
        cpu.r[Cpu::SP] = PAYLOAD + 0x8000;
        cpu.r[Cpu::PC] = PAYLOAD;
        let start = std::time::Instant::now();
        let (stop, _) = worker.run(&cpu, 50_000).unwrap();
        assert_eq!(stop, Stop::Timeout);
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        // The next run gets its own time.
        put(&mut memory, PAYLOAD, &[0x4770]); // bx lr
        worker.flush(PAYLOAD, PAYLOAD + 2).unwrap();
        cpu.r[Cpu::LR] = RETURN | 1;
        worker.trap(RETURN, RETURN + 2).unwrap();
        let (stop, cpu) = worker.run(&cpu, 50_000).unwrap();
        assert_eq!((stop, cpu.r[Cpu::PC]), (Stop::Trap, RETURN));
    }
}

#[cfg(test)]
mod cost {
    use super::*;

    #[test]
    #[ignore]
    fn round_trip_cost() {
        let mut memory = SharedMemory::create(0x8400_0000).unwrap();
        // bx lr
        memory.bytes()[0x8010_0000..0x8010_0002].copy_from_slice(&0x4770u16.to_le_bytes());
        let mut worker = Worker::start(&worker_executable().unwrap(), &memory).unwrap();
        worker.map(0x8000_0000, 0x40_0000).unwrap();
        worker.trap(0x8000_0000, 0x8010_0000).unwrap();
        let mut cpu = Cpu::default();
        cpu.r[Cpu::SP] = 0x8010_8000;
        cpu.r[Cpu::LR] = 0x8000_1001;
        cpu.r[Cpu::PC] = 0x8010_0000;
        let start = std::time::Instant::now();
        let n = 20_000;
        for _ in 0..n {
            worker.run(&cpu, 0).unwrap();
        }
        eprintln!("round trip: {:?}", start.elapsed() / n);
    }
}

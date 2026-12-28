//! The messages `l6-host-hle` exchanges with `l6-arm-exec`, the process that
//! runs ARM code for it.
//!
//! The host owns guest memory as a POSIX shared-memory object in which a
//! guest address is its own offset, and asks the worker to map parts of it.
//! It then runs ARM code by sending a full CPU state; the worker runs until
//! the code reaches a trap range the host declared, faults, or runs out of
//! time, and returns the CPU state at that point. The worker keeps no
//! context between runs, so the host can keep any number of them (tasks,
//! nested calls) without the worker knowing.
//!
//! Every message is a little-endian frame: its length as a `u32`, a tag byte,
//! then its fields.

use std::io::{self, Read, Write};

/// The CPU state a run starts from and stops with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cpu {
    /// R0-R12, then SP (the active stack), LR and PC. PC has no Thumb bit.
    pub r: [u32; 16],
    pub xpsr: u32,
    pub primask: u32,
    pub faultmask: u32,
    pub basepri: u32,
    pub control: u32,
    /// S0-S31.
    pub s: [u32; 32],
    pub fpscr: u32,
}

impl Cpu {
    pub const SP: usize = 13;
    pub const LR: usize = 14;
    pub const PC: usize = 15;
    const WORDS: usize = 16 + 5 + 32 + 1;

    fn write(&self, out: &mut Vec<u8>) {
        let words = self
            .r
            .iter()
            .chain([
                &self.xpsr,
                &self.primask,
                &self.faultmask,
                &self.basepri,
                &self.control,
            ])
            .chain(self.s.iter())
            .chain([&self.fpscr]);
        for word in words {
            out.extend_from_slice(&word.to_le_bytes());
        }
    }

    fn read(input: &mut Fields) -> io::Result<Self> {
        let mut words = [0u32; Self::WORDS];
        for word in &mut words {
            *word = input.u32()?;
        }
        let mut cpu = Cpu::default();
        cpu.r.copy_from_slice(&words[..16]);
        [
            cpu.xpsr,
            cpu.primask,
            cpu.faultmask,
            cpu.basepri,
            cpu.control,
        ] = words[16..21].try_into().unwrap();
        cpu.s.copy_from_slice(&words[21..53]);
        cpu.fpscr = words[53];
        Ok(cpu)
    }
}

/// A C library routine the worker runs itself when code calls its address,
/// without a round trip to the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Builtin {
    /// `memcpy(dst, src, n)` and the `__aeabi_memcpy` family: returns `dst`.
    Copy = 0,
    /// `memset(dst, value, n)`: returns `dst`.
    Fill = 1,
    /// `__aeabi_memset(dst, n, value)`.
    AeabiFill = 2,
    /// `__aeabi_memclr(dst, n)`.
    Clear = 3,
    /// `memcmp(a, b, n)`: the sign of the first differing byte pair.
    Compare = 4,
}

impl Builtin {
    fn from_u8(value: u8) -> io::Result<Self> {
        Ok(match value {
            0 => Self::Copy,
            1 => Self::Fill,
            2 => Self::AeabiFill,
            3 => Self::Clear,
            4 => Self::Compare,
            _ => return Err(invalid("unknown builtin")),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Request {
    /// Map `size` bytes at guest `address`, backed by the shared object at
    /// the same offset. Both are 4 KiB aligned.
    Map {
        address: u32,
        size: u32,
    },
    /// Stop before running any instruction in `start..end`.
    Trap {
        start: u32,
        end: u32,
    },
    /// Run `builtin` whenever code reaches `address`.
    Builtin {
        address: u32,
        builtin: Builtin,
    },
    /// Run from `cpu` until a trap, a fault, or `timeout_us` microseconds
    /// (0 for no limit). A time limit, not an instruction count: Unicorn
    /// counts instructions with a hook on every one, which slows all code.
    Run {
        cpu: Cpu,
        timeout_us: u64,
    },
    /// Drop translated code for `start..end`, which the host rewrote.
    Flush {
        start: u32,
        end: u32,
    },
    /// Model the Cortex-M system control space's 4 KiB page at `address`
    /// (0xe000_e000): its fault status registers clear the bits written as
    /// one, and with FAULTMASK set and `CCR.BFHFNMIGN` a read of unmapped
    /// memory records a precise bus fault and reads zero, as the
    /// architecture has it. The page's other words are plain memory.
    SystemControl {
        address: u32,
    },
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Access {
    Read = 0,
    Write = 1,
    Fetch = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stop {
    /// PC reached a trap range; the instruction there has not run.
    Trap,
    /// An access to unmapped memory; the faulting instruction has not
    /// completed and PC is its address.
    Fault { access: Access, address: u32 },
    /// The time limit ran out.
    Timeout,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reply {
    Done,
    Stopped { stop: Stop, cpu: Cpu },
    Error(String),
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

struct Fields<'a> {
    bytes: &'a [u8],
}

impl Fields<'_> {
    fn take(&mut self, len: usize) -> io::Result<&[u8]> {
        if self.bytes.len() < len {
            return Err(invalid("truncated message"));
        }
        let (head, tail) = self.bytes.split_at(len);
        self.bytes = tail;
        Ok(head)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

fn send(out: &mut impl Write, body: &[u8]) -> io::Result<()> {
    out.write_all(&(body.len() as u32).to_le_bytes())?;
    out.write_all(body)?;
    out.flush()
}

fn receive(input: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut len = [0; 4];
    input.read_exact(&mut len)?;
    let mut body = vec![0; u32::from_le_bytes(len) as usize];
    input.read_exact(&mut body)?;
    Ok(body)
}

impl Request {
    pub fn send(&self, out: &mut impl Write) -> io::Result<()> {
        let mut body = Vec::new();
        match self {
            Request::Map { address, size } => {
                body.push(0);
                body.extend_from_slice(&address.to_le_bytes());
                body.extend_from_slice(&size.to_le_bytes());
            }
            Request::Trap { start, end } => {
                body.push(1);
                body.extend_from_slice(&start.to_le_bytes());
                body.extend_from_slice(&end.to_le_bytes());
            }
            Request::Builtin { address, builtin } => {
                body.push(2);
                body.extend_from_slice(&address.to_le_bytes());
                body.push(*builtin as u8);
            }
            Request::Run { cpu, timeout_us } => {
                body.push(3);
                cpu.write(&mut body);
                body.extend_from_slice(&timeout_us.to_le_bytes());
            }
            Request::Flush { start, end } => {
                body.push(4);
                body.extend_from_slice(&start.to_le_bytes());
                body.extend_from_slice(&end.to_le_bytes());
            }
            Request::SystemControl { address } => {
                body.push(5);
                body.extend_from_slice(&address.to_le_bytes());
            }
            Request::Quit => body.push(6),
        }
        send(out, &body)
    }

    pub fn receive(input: &mut impl Read) -> io::Result<Self> {
        let body = receive(input)?;
        let mut fields = Fields { bytes: &body };
        Ok(match fields.u8()? {
            0 => Request::Map {
                address: fields.u32()?,
                size: fields.u32()?,
            },
            1 => Request::Trap {
                start: fields.u32()?,
                end: fields.u32()?,
            },
            2 => Request::Builtin {
                address: fields.u32()?,
                builtin: Builtin::from_u8(fields.u8()?)?,
            },
            3 => Request::Run {
                cpu: Cpu::read(&mut fields)?,
                timeout_us: fields.u64()?,
            },
            4 => Request::Flush {
                start: fields.u32()?,
                end: fields.u32()?,
            },
            5 => Request::SystemControl {
                address: fields.u32()?,
            },
            6 => Request::Quit,
            _ => return Err(invalid("unknown request")),
        })
    }
}

impl Reply {
    pub fn send(&self, out: &mut impl Write) -> io::Result<()> {
        let mut body = Vec::new();
        match self {
            Reply::Done => body.push(0),
            Reply::Stopped { stop, cpu } => {
                body.push(1);
                match stop {
                    Stop::Trap => body.push(0),
                    Stop::Fault { access, address } => {
                        body.push(1);
                        body.push(*access as u8);
                        body.extend_from_slice(&address.to_le_bytes());
                    }
                    Stop::Timeout => body.push(2),
                }
                cpu.write(&mut body);
            }
            Reply::Error(message) => {
                body.push(2);
                body.extend_from_slice(message.as_bytes());
            }
        }
        send(out, &body)
    }

    pub fn receive(input: &mut impl Read) -> io::Result<Self> {
        let body = receive(input)?;
        let mut fields = Fields { bytes: &body };
        Ok(match fields.u8()? {
            0 => Reply::Done,
            1 => {
                let stop = match fields.u8()? {
                    0 => Stop::Trap,
                    1 => {
                        let access = match fields.u8()? {
                            0 => Access::Read,
                            1 => Access::Write,
                            2 => Access::Fetch,
                            _ => return Err(invalid("unknown access")),
                        };
                        Stop::Fault {
                            access,
                            address: fields.u32()?,
                        }
                    }
                    2 => Stop::Timeout,
                    _ => return Err(invalid("unknown stop")),
                };
                Reply::Stopped {
                    stop,
                    cpu: Cpu::read(&mut fields)?,
                }
            }
            2 => Reply::Error(String::from_utf8_lossy(fields.bytes).into_owned()),
            _ => return Err(invalid("unknown reply")),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_round_trip() {
        let mut cpu = Cpu::default();
        cpu.r[0] = 1;
        cpu.r[Cpu::PC] = 0x8010_0000;
        cpu.s[31] = 7;
        cpu.fpscr = 9;
        let requests = [
            Request::Map {
                address: 0x8000_0000,
                size: 0x400_0000,
            },
            Request::Trap {
                start: 0,
                end: 0x1000,
            },
            Request::Builtin {
                address: 0x8000_1234,
                builtin: Builtin::Compare,
            },
            Request::Run { cpu, timeout_us: 5 },
            Request::Flush { start: 1, end: 2 },
            Request::SystemControl {
                address: 0xe000_e000,
            },
            Request::Quit,
        ];
        for request in requests {
            let mut bytes = Vec::new();
            request.send(&mut bytes).unwrap();
            assert_eq!(Request::receive(&mut bytes.as_slice()).unwrap(), request);
        }
        let replies = [
            Reply::Done,
            Reply::Stopped {
                stop: Stop::Fault {
                    access: Access::Read,
                    address: 0x6000_0000,
                },
                cpu,
            },
            Reply::Stopped {
                stop: Stop::Timeout,
                cpu,
            },
            Reply::Error("no".into()),
        ];
        for reply in replies {
            let mut bytes = Vec::new();
            reply.send(&mut bytes).unwrap();
            assert_eq!(Reply::receive(&mut bytes.as_slice()).unwrap(), reply);
        }
    }
}

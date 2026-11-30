//! The CPU backend boundary and the correctness-first interpreter.
//!
//! The interpreter is deliberately small, but it is no longer only a `mov` fixture: it owns a
//! guest stack, call/return, indirect GOT calls, and the boundary where a bound import becomes a
//! native host call. Unsupported instructions remain hard errors; a guessed instruction is a
//! debugging trap, not compatibility.

use elvora_loader::LoadedImage;
use std::collections::HashMap;
use std::fmt;

/// The guest register file. PS5 code uses the x86-64 general-purpose registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestState {
    pub registers: [u64; 16],
    pub rip: u64,
}

impl GuestState {
    pub const RSP: usize = 4;

    pub fn at(rip: u64) -> Self {
        Self {
            registers: [0; 16],
            rip,
        }
    }

    pub fn rax(&self) -> u64 {
        self.registers[0]
    }

    pub fn rsp(&self) -> u64 {
        self.registers[Self::RSP]
    }
}

/// What a completed run produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult {
    pub state: GuestState,
    pub instructions: u64,
}

/// A CPU backend boundary. The native translator will implement the same contract later.
pub trait CpuBackend {
    fn run(&mut self, image: &mut LoadedImage) -> Result<RunResult, CpuError>;
}

/// A native host function reached through a bound guest import slot.
///
/// The host sees the guest register file, not a raw pointer into the arena. Later HLE libraries
/// receive an explicit checked-memory handle as well; keeping that boundary explicit is what
/// makes a missing or malformed import a controlled error.
pub trait HostCall: Send {
    fn call(&mut self, token: u64, state: &mut GuestState) -> Result<(), CpuError>;
}

/// The correctness-first interpreter.
#[derive(Default)]
pub struct Interpreter {
    max_instructions: Option<u64>,
    stack_top: Option<u64>,
    hosts: HashMap<u64, Box<dyn HostCall>>,
}

impl Interpreter {
    pub fn new() -> Self {
        Self {
            max_instructions: Some(1_000_000),
            stack_top: None,
            hosts: HashMap::new(),
        }
    }

    /// Overrides the instruction budget, for tests or a deliberate long-running fixture.
    pub fn with_instruction_limit(mut self, limit: u64) -> Self {
        self.max_instructions = Some(limit);
        self
    }

    /// Sets the initial guest stack pointer. The stack pages must already be writable in the
    /// loaded image; every push and pop is checked instead of assuming the mapping.
    pub fn with_stack_top(mut self, stack_top: u64) -> Self {
        self.stack_top = Some(stack_top);
        self
    }

    /// Makes a guest call to `token` dispatch to `host`.
    pub fn register_host(&mut self, token: u64, host: Box<dyn HostCall>) {
        self.hosts.insert(token, host);
    }
}

impl CpuBackend for Interpreter {
    fn run(&mut self, image: &mut LoadedImage) -> Result<RunResult, CpuError> {
        let mut state = GuestState::at(image.entry);
        if let Some(stack_top) = self.stack_top {
            state.registers[GuestState::RSP] = stack_top;
        }
        let mut executed = 0_u64;
        loop {
            if let Some(limit) = self.max_instructions {
                if executed >= limit {
                    return Err(CpuError::InstructionLimit(limit));
                }
            }

            // A call through a bound GOT slot lands on a host token instead of guest code.
            if let Some(host) = self.hosts.get_mut(&state.rip) {
                let token = state.rip;
                state.rip = pop_u64(image, &mut state)?;
                host.call(token, &mut state)?;
                executed += 1;
                continue;
            }

            let opcode = read_u8(image, state.rip)?;
            match opcode {
                0x90 => state.rip = next_address(state.rip, 1)?,
                0xf4 => {
                    executed += 1;
                    return Ok(RunResult {
                        state,
                        instructions: executed,
                    });
                }
                0x50..=0x57 => {
                    let value = state.registers[usize::from(opcode - 0x50)];
                    push_u64(image, &mut state, value)?;
                    state.rip = next_address(state.rip, 1)?;
                }
                0x58..=0x5f => {
                    let register = usize::from(opcode - 0x58);
                    state.registers[register] = pop_u64(image, &mut state)?;
                    state.rip = next_address(state.rip, 1)?;
                }
                0x68 => {
                    let value = read_u32(image, next_address(state.rip, 1)?)?;
                    push_u64(image, &mut state, u64::from(value))?;
                    state.rip = next_address(state.rip, 5)?;
                }
                0xb8..=0xbf => {
                    let register = usize::from(opcode - 0xb8);
                    let value = read_u32(image, next_address(state.rip, 1)?)?;
                    state.registers[register] = u64::from(value);
                    state.rip = next_address(state.rip, 5)?;
                }
                0x48 => {
                    let op = read_u8(image, next_address(state.rip, 1)?)?;
                    match op {
                        0xb8..=0xbf => {
                            let register = usize::from(op - 0xb8);
                            let value = read_u64(image, next_address(state.rip, 2)?)?;
                            state.registers[register] = value;
                            state.rip = next_address(state.rip, 10)?;
                        }
                        0x89 | 0x8b => {
                            let modrm = read_u8(image, next_address(state.rip, 2)?)?;
                            if modrm >> 6 != 3 {
                                return Err(CpuError::Unsupported {
                                    rip: state.rip,
                                    opcode: modrm,
                                });
                            }
                            let reg = ((modrm >> 3) & 7) as usize;
                            let rm = (modrm & 7) as usize;
                            if op == 0x89 {
                                state.registers[rm] = state.registers[reg];
                            } else {
                                state.registers[reg] = state.registers[rm];
                            }
                            state.rip = next_address(state.rip, 3)?;
                        }
                        _ => {
                            return Err(CpuError::Unsupported {
                                rip: state.rip,
                                opcode: op,
                            });
                        }
                    }
                }
                0xc3 => state.rip = pop_u64(image, &mut state)?,
                0xe8 => {
                    let displacement = read_i32(image, next_address(state.rip, 1)?)?;
                    let return_address = next_address(state.rip, 5)?;
                    let target = add_signed(return_address, displacement, state.rip)?;
                    push_u64(image, &mut state, return_address)?;
                    state.rip = target;
                }
                0xe9 => {
                    let displacement = read_i32(image, next_address(state.rip, 1)?)?;
                    state.rip = add_signed(next_address(state.rip, 5)?, displacement, state.rip)?;
                }
                0xff => {
                    let op = read_u8(image, next_address(state.rip, 1)?)?;
                    match op {
                        0x15 | 0x25 => {
                            let displacement = read_i32(image, next_address(state.rip, 2)?)?;
                            let slot =
                                add_signed(next_address(state.rip, 6)?, displacement, state.rip)?;
                            let target = read_u64(image, slot)?;
                            let return_address = next_address(state.rip, 6)?;
                            if op == 0x15 {
                                push_u64(image, &mut state, return_address)?;
                            }
                            state.rip = target;
                        }
                        _ => {
                            return Err(CpuError::Unsupported {
                                rip: state.rip,
                                opcode: op,
                            });
                        }
                    }
                }
                _ => {
                    return Err(CpuError::Unsupported {
                        rip: state.rip,
                        opcode,
                    });
                }
            }
            executed += 1;
        }
    }
}

/// A CPU execution failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CpuError {
    Memory { rip: u64, length: usize },
    Unsupported { rip: u64, opcode: u8 },
    AddressOverflow { rip: u64 },
    InstructionLimit(u64),
    Host(String),
}

impl fmt::Display for CpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Memory { rip, length } => {
                write!(f, "guest memory at 0x{rip:x} cannot supply {length} bytes")
            }
            Self::Unsupported { rip, opcode } => {
                write!(f, "unsupported opcode 0x{opcode:02x} at 0x{rip:x}")
            }
            Self::AddressOverflow { rip } => {
                write!(f, "instruction address overflows at 0x{rip:x}")
            }
            Self::InstructionLimit(limit) => write!(f, "instruction limit of {limit} reached"),
            Self::Host(message) => write!(f, "host call failed: {message}"),
        }
    }
}

impl std::error::Error for CpuError {}

fn next_address(rip: u64, amount: u64) -> Result<u64, CpuError> {
    rip.checked_add(amount)
        .ok_or(CpuError::AddressOverflow { rip })
}

fn add_signed(base: u64, displacement: i32, rip: u64) -> Result<u64, CpuError> {
    if displacement >= 0 {
        base.checked_add(displacement as u64)
            .ok_or(CpuError::AddressOverflow { rip })
    } else {
        base.checked_sub(u64::from(displacement.unsigned_abs()))
            .ok_or(CpuError::AddressOverflow { rip })
    }
}

fn push_u64(image: &mut LoadedImage, state: &mut GuestState, value: u64) -> Result<(), CpuError> {
    let stack = state
        .rsp()
        .checked_sub(8)
        .ok_or(CpuError::AddressOverflow { rip: state.rip })?;
    let offset = usize::try_from(stack).map_err(|_| CpuError::Memory {
        rip: stack,
        length: 8,
    })?;
    image
        .arena
        .write(offset, 8)
        .map_err(|_| CpuError::Memory {
            rip: stack,
            length: 8,
        })?
        .copy_from_slice(&value.to_le_bytes());
    state.registers[GuestState::RSP] = stack;
    Ok(())
}

fn pop_u64(image: &LoadedImage, state: &mut GuestState) -> Result<u64, CpuError> {
    let stack = state.rsp();
    let value = read_u64(image, stack)?;
    state.registers[GuestState::RSP] = stack
        .checked_add(8)
        .ok_or(CpuError::AddressOverflow { rip: state.rip })?;
    Ok(value)
}

fn read(image: &LoadedImage, address: u64, length: usize) -> Result<&[u8], CpuError> {
    let offset = usize::try_from(address).map_err(|_| CpuError::Memory {
        rip: address,
        length,
    })?;
    image
        .arena
        .read(offset, length)
        .map_err(|_| CpuError::Memory {
            rip: address,
            length,
        })
}

fn read_u8(image: &LoadedImage, address: u64) -> Result<u8, CpuError> {
    Ok(read(image, address, 1)?[0])
}

fn read_u32(image: &LoadedImage, address: u64) -> Result<u32, CpuError> {
    let bytes = read(image, address, 4)?;
    Ok(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(image: &LoadedImage, address: u64) -> Result<u64, CpuError> {
    let bytes = read(image, address, 8)?;
    Ok(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

fn read_i32(image: &LoadedImage, address: u64) -> Result<i32, CpuError> {
    Ok(read_u32(image, address)? as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }

    fn synthetic(code: &[u8], data: &[(usize, u64)]) -> Vec<u8> {
        let mut bytes = vec![0_u8; 0x300];
        put(&mut bytes, 0, b"\x7fELF");
        bytes[4] = 2;
        bytes[5] = 1;
        bytes[6] = 1;
        put(&mut bytes, 16, &0xfe10_u16.to_le_bytes());
        put(&mut bytes, 18, &0x3e_u16.to_le_bytes());
        put(&mut bytes, 20, &1_u32.to_le_bytes());
        put(&mut bytes, 24, &0x1000_u64.to_le_bytes());
        put(&mut bytes, 32, &0x40_u64.to_le_bytes());
        put(&mut bytes, 52, &64_u16.to_le_bytes());
        put(&mut bytes, 54, &56_u16.to_le_bytes());
        put(&mut bytes, 56, &1_u16.to_le_bytes());

        let header = 0x40;
        put(&mut bytes, header, &1_u32.to_le_bytes());
        put(&mut bytes, header + 4, &7_u32.to_le_bytes());
        put(&mut bytes, header + 8, &0x100_u64.to_le_bytes());
        put(&mut bytes, header + 16, &0x1000_u64.to_le_bytes());
        put(&mut bytes, header + 32, &0x200_u64.to_le_bytes());
        put(&mut bytes, header + 40, &0x200_u64.to_le_bytes());
        put(&mut bytes, 0x100, code);
        for (address, value) in data {
            put(&mut bytes, *address, &value.to_le_bytes());
        }
        bytes
    }

    struct SetResult(u64);

    impl HostCall for SetResult {
        fn call(&mut self, _token: u64, state: &mut GuestState) -> Result<(), CpuError> {
            state.registers[0] = self.0;
            Ok(())
        }
    }

    #[test]
    fn executes_mov_imm32_and_hlt() {
        let image = elvora_loader::load(&synthetic(&[0x90, 0xb8, 42, 0, 0, 0, 0xf4], &[]));
        let mut image = image.expect("load");
        let result = Interpreter::new().run(&mut image).expect("run");
        assert_eq!(result.state.rax(), 42);
        assert_eq!(result.instructions, 3);
        assert_eq!(result.state.rip, 0x1006);
    }

    #[test]
    fn executes_mov_imm64() {
        let code = [
            0x48, 0xb8, 0x34, 0x12, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xf4,
        ];
        let mut image = elvora_loader::load(&synthetic(&code, &[])).expect("load");
        let result = Interpreter::new().run(&mut image).expect("run");
        assert_eq!(result.state.rax(), 0x1234);
    }

    #[test]
    fn calls_a_bound_host_import_and_returns() {
        // mov rsp, 0x11f0; call qword ptr [rip+0xf0]; hlt
        // [0x1100] is a host token, not an executable guest address.
        let mut code = vec![0x48, 0xbc];
        code.extend_from_slice(&0x11f0_u64.to_le_bytes());
        code.extend_from_slice(&[0xff, 0x15, 0xf0, 0x00, 0x00, 0x00, 0xf4]);
        let token = 0xe1fa_0000_0000_0001;
        let mut image = elvora_loader::load(&synthetic(&code, &[(0x200, token)])).expect("load");
        let mut interpreter = Interpreter::new().with_stack_top(0x11f0);
        interpreter.register_host(token, Box::new(SetResult(42)));
        let result = interpreter.run(&mut image).expect("run");
        assert_eq!(result.state.rax(), 42);
        assert_eq!(result.state.rip, 0x1010);
    }

    #[test]
    fn rejects_unknown_instructions() {
        let mut image = elvora_loader::load(&synthetic(&[0xcc], &[])).expect("load");
        let error = Interpreter::new().run(&mut image).unwrap_err();
        assert!(matches!(error, CpuError::Unsupported { opcode: 0xcc, .. }));
    }

    #[test]
    fn rejects_address_overflow() {
        assert_eq!(
            next_address(u64::MAX, 1),
            Err(CpuError::AddressOverflow { rip: u64::MAX })
        );
    }
}

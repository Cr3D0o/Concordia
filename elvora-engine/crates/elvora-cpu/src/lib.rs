//! The CPU backend boundary and the first interpreter.
//!
//! The shipping backend will be a native arm64 translator. This interpreter exists to make the
//! loader testable and to serve as the correctness reference for that translator. It executes a
//! deliberately tiny instruction subset: `nop`, `hlt`, and `mov` of an immediate into a general
//! register. Anything else is an explicit error, never a guessed execution.

use elvora_loader::LoadedImage;
use std::fmt;

/// The guest register file. PS5 code uses the x86-64 general-purpose registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestState {
    pub registers: [u64; 16],
    pub rip: u64,
}

impl GuestState {
    pub fn at(rip: u64) -> Self {
        Self {
            registers: [0; 16],
            rip,
        }
    }

    pub fn rax(&self) -> u64 {
        self.registers[0]
    }
}

/// What a completed run produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult {
    pub state: GuestState,
    pub instructions: u64,
}

/// A CPU backend boundary. The translator will implement the same contract later.
pub trait CpuBackend {
    fn run(&mut self, image: &mut LoadedImage) -> Result<RunResult, CpuError>;
}

/// The correctness-first interpreter.
#[derive(Default)]
pub struct Interpreter {
    max_instructions: Option<u64>,
}

impl Interpreter {
    pub fn new() -> Self {
        Self {
            max_instructions: Some(1_000_000),
        }
    }

    /// Overrides the instruction budget, for tests or a deliberate long-running fixture.
    pub fn with_instruction_limit(mut self, limit: u64) -> Self {
        self.max_instructions = Some(limit);
        self
    }
}

impl CpuBackend for Interpreter {
    fn run(&mut self, image: &mut LoadedImage) -> Result<RunResult, CpuError> {
        let mut state = GuestState::at(image.entry);
        let mut executed = 0_u64;
        loop {
            if let Some(limit) = self.max_instructions {
                if executed >= limit {
                    return Err(CpuError::InstructionLimit(limit));
                }
            }
            let opcode = read_u8(image, state.rip)?;
            match opcode {
                0x90 => {
                    state.rip = next_address(state.rip, 1)?;
                }
                0xf4 => {
                    executed += 1;
                    return Ok(RunResult {
                        state,
                        instructions: executed,
                    });
                }
                0x48 => {
                    let op = read_u8(image, next_address(state.rip, 1)?)?;
                    if !(0xb8..=0xbf).contains(&op) {
                        return Err(CpuError::Unsupported {
                            rip: state.rip,
                            opcode: op,
                        });
                    }
                    let register = usize::from(op - 0xb8);
                    let value = read_u64(image, next_address(state.rip, 2)?)?;
                    state.registers[register] = value;
                    state.rip = next_address(state.rip, 10)?;
                }
                0xb8..=0xbf => {
                    let register = usize::from(opcode - 0xb8);
                    let value = read_u32(image, next_address(state.rip, 1)?)?;
                    state.registers[register] = u64::from(value);
                    state.rip = next_address(state.rip, 5)?;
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
        }
    }
}

impl std::error::Error for CpuError {}

fn next_address(rip: u64, amount: u64) -> Result<u64, CpuError> {
    rip.checked_add(amount)
        .ok_or(CpuError::AddressOverflow { rip })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
        bytes[at..at + value.len()].copy_from_slice(value);
    }

    fn synthetic(code: &[u8]) -> Vec<u8> {
        let mut bytes = vec![0_u8; 0x200];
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
        put(&mut bytes, header + 8, &0x100_u64.to_le_bytes());
        put(&mut bytes, header + 16, &0x1000_u64.to_le_bytes());
        put(&mut bytes, header + 32, &(code.len() as u64).to_le_bytes());
        put(&mut bytes, header + 40, &(code.len() as u64).to_le_bytes());
        put(&mut bytes, 0x100, code);
        bytes
    }

    #[test]
    fn executes_mov_imm32_and_hlt() {
        let image = elvora_loader::load(&synthetic(&[0x90, 0xb8, 42, 0, 0, 0, 0xf4]));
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
        let mut image = elvora_loader::load(&synthetic(&code)).expect("load");
        let result = Interpreter::new().run(&mut image).expect("run");
        assert_eq!(result.state.rax(), 0x1234);
    }

    #[test]
    fn rejects_unknown_instructions() {
        let mut image = elvora_loader::load(&synthetic(&[0xcc])).expect("load");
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

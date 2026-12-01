//! The CPU backend boundary and a correctness-first x86-64 interpreter.
//!
//! The interpreter executes a documented subset of 64-bit x86: general-purpose ALU operations,
//! moves, LEA, comparisons, conditional branches, push/pop, call/return, shifts, multiply/divide,
//! and the importing-call convention that reaches a native host function through a patched GOT or
//! IAT slot. Anything outside that subset is a hard [`CpuError::Unsupported`] naming the exact
//! instruction address and opcode; a guessed instruction is a debugging trap, not compatibility.
//!
//! Memory access goes through [`Memory`], so the same interpreter runs a mapped ELF image and a
//! mapped Xbox PE image. Guest-visible protections are enforced by the arena behind that trait.

use arcane_loader::LoadedImage;
use std::collections::HashMap;
use std::fmt;

/// The guest register file. x86-64 code uses 16 general-purpose registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestState {
    pub registers: [u64; 16],
    pub rip: u64,
    /// Arithmetic flags. See [`flags`].
    pub rflags: u64,
}

/// Named bits of [`GuestState::rflags`]. Only the flags the interpreter maintains are listed.
pub mod flags {
    pub const CF: u64 = 1 << 0;
    pub const PF: u64 = 1 << 2;
    pub const AF: u64 = 1 << 4;
    pub const ZF: u64 = 1 << 6;
    pub const SF: u64 = 1 << 7;
    pub const OF: u64 = 1 << 11;
    /// Bit 1 is architecturally always one.
    pub const RESERVED: u64 = 1 << 1;
    /// The arithmetic flags this interpreter computes.
    pub const ARITHMETIC: u64 = CF | PF | AF | ZF | SF | OF;
}

impl GuestState {
    pub const RSP: usize = 4;
    pub const RAX: usize = 0;
    pub const RCX: usize = 1;
    pub const RDX: usize = 2;
    pub const R8: usize = 8;
    pub const R9: usize = 9;

    pub fn at(rip: u64) -> Self {
        Self {
            registers: [0; 16],
            rip,
            rflags: flags::RESERVED,
        }
    }

    pub fn rax(&self) -> u64 {
        self.registers[Self::RAX]
    }

    pub fn rsp(&self) -> u64 {
        self.registers[Self::RSP]
    }

    pub fn flag(&self, flag: u64) -> bool {
        self.rflags & flag != 0
    }
}

/// What a completed run produced.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult {
    pub state: GuestState,
    pub instructions: u64,
}

/// Guest memory seen by the CPU. Implementations apply their own protection checks; the
/// interpreter never dereferences a host pointer itself.
pub trait Memory {
    fn read(&self, address: u64, out: &mut [u8]) -> Result<(), CpuError>;
    fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), CpuError>;
}

/// A CPU backend boundary.
pub trait CpuBackend {
    fn run(&mut self, image: &mut LoadedImage) -> Result<RunResult, CpuError>;
}

/// A native host function reached through a bound guest import slot.
///
/// The host sees the guest register file, not a raw pointer into the arena. A missing or
/// malformed import is a controlled error, never a jump into host code.
pub trait HostCall: Send {
    fn call(&mut self, token: u64, state: &mut GuestState) -> Result<(), CpuError>;

    /// The call with the guest memory the instruction is running against.
    ///
    /// Handlers that read or write guest buffers override this. The default keeps handlers that
    /// only touch registers working unchanged, and never sees a host pointer.
    fn call_with_memory(
        &mut self,
        token: u64,
        state: &mut GuestState,
        _memory: &mut dyn Memory,
    ) -> Result<(), CpuError> {
        self.call(token, state)
    }
}

/// Adapts the ELF loader's arena to [`Memory`]; guest addresses are arena offsets.
pub struct ImageMemory<'a>(pub &'a mut LoadedImage);

impl Memory for ImageMemory<'_> {
    fn read(&self, address: u64, out: &mut [u8]) -> Result<(), CpuError> {
        let length = out.len();
        let offset = usize::try_from(address).map_err(|_| CpuError::Memory {
            rip: address,
            length,
        })?;
        let bytes = self
            .0
            .arena
            .read(offset, length)
            .map_err(|_| CpuError::Memory {
                rip: address,
                length,
            })?;
        out.copy_from_slice(bytes);
        Ok(())
    }

    fn write(&mut self, address: u64, bytes: &[u8]) -> Result<(), CpuError> {
        let length = bytes.len();
        let offset = usize::try_from(address).map_err(|_| CpuError::Memory {
            rip: address,
            length,
        })?;
        self.0
            .arena
            .write(offset, length)
            .map_err(|_| CpuError::Memory {
                rip: address,
                length,
            })?
            .copy_from_slice(bytes);
        Ok(())
    }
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
    /// mapped image; every push and pop is checked instead of assuming the mapping.
    pub fn with_stack_top(mut self, stack_top: u64) -> Self {
        self.stack_top = Some(stack_top);
        self
    }

    /// Makes a guest call to `token` dispatch to `host`.
    pub fn register_host(&mut self, token: u64, host: Box<dyn HostCall>) {
        self.hosts.insert(token, host);
    }

    /// Executes from `entry` until `hlt`, a dispatch to a bound host token that returns to an
    /// uncommitted address, or the instruction budget runs out.
    pub fn execute(
        &mut self,
        memory: &mut dyn Memory,
        entry: u64,
    ) -> Result<RunResult, CpuError> {
        let mut state = GuestState::at(entry);
        if let Some(stack_top) = self.stack_top {
            state.registers[GuestState::RSP] = stack_top;
        }
        self.execute_state(memory, state)
    }

    /// Executes from a caller-supplied guest state, for an entry that carries arguments in
    /// registers (a TLS callback) or resumes after a host call.
    pub fn execute_state(
        &mut self,
        memory: &mut dyn Memory,
        mut state: GuestState,
    ) -> Result<RunResult, CpuError> {
        let mut executed = 0_u64;
        loop {
            if let Some(limit) = self.max_instructions {
                if executed >= limit {
                    return Err(CpuError::InstructionLimit(limit));
                }
            }

            // A call through a bound GOT/IAT slot lands on a host token instead of guest code.
            if let Some(host) = self.hosts.get_mut(&state.rip) {
                let token = state.rip;
                state.rip = pop_u64(memory, &mut state)?;
                host.call_with_memory(token, &mut state, memory)?;
                executed += 1;
                continue;
            }

            match self.step(memory, &mut state)? {
                Step::Next => executed += 1,
                Step::Halt => {
                    executed += 1;
                    return Ok(RunResult {
                        state,
                        instructions: executed,
                    });
                }
            }
        }
    }

    fn step(&mut self, memory: &mut dyn Memory, state: &mut GuestState) -> Result<Step, CpuError> {
        let start = state.rip;
        let mut cursor = Cursor::new(start);
        let mut rex = 0_u8;
        let mut rex_present = false;
        let mut operand_override = false;
        let opcode = loop {
            let byte = cursor.u8(memory)?;
            match byte {
                0x66 => operand_override = true,
                0x40..=0x4f => {
                    rex = byte;
                    rex_present = true;
                }
                // Segment, lock and repeat prefixes are decoded but not modelled.
                0x26 | 0x2e | 0x36 | 0x3e | 0x64 | 0x65 | 0x67 | 0xf0 | 0xf2 | 0xf3 => {}
                _ => break byte,
            }
            if cursor.address.wrapping_sub(start) > 12 {
                return Err(CpuError::Unsupported { rip: start, opcode: byte });
            }
        };

        // A 16-bit operand size changes register semantics the interpreter does not model. A
        // multi-byte NOP prefix is the only accepted use.
        if operand_override && opcode != 0x90 && opcode != 0x0f {
            return Err(CpuError::Unsupported { rip: start, opcode });
        }

        let size = if rex & 0x08 != 0 { 8 } else { 4 };

        match opcode {
            0x90 => state.rip = cursor.address,
            0xf4 => return Ok(Step::Halt),
            0xc3 => state.rip = pop_u64(memory, state)?,
            0x50..=0x57 => {
                let index = (opcode & 7) | rex_extension(rex, 0x01);
                push_u64(memory, state, state.registers[usize::from(index & 15)])?;
                state.rip = cursor.address;
            }
            0x58..=0x5f => {
                let index = usize::from((opcode & 7) | rex_extension(rex, 0x01));
                state.registers[index] = pop_u64(memory, state)?;
                state.rip = cursor.address;
            }
            0x68 => {
                let value = cursor.u32(memory)?;
                push_u64(memory, state, u64::from(value))?;
                state.rip = cursor.address;
            }
            0x6a => {
                let value = cursor.u8(memory)? as i8 as i64 as u64;
                push_u64(memory, state, value)?;
                state.rip = cursor.address;
            }
            0xb0..=0xb7 => {
                let index = (opcode & 7) | rex_extension(rex, 0x01);
                let value = u64::from(cursor.u8(memory)?);
                write_register(state, index, 1, value, rex_present);
                state.rip = cursor.address;
            }
            0xb8..=0xbf => {
                let index = (opcode & 7) | rex_extension(rex, 0x01);
                let value = if size == 8 {
                    cursor.u64(memory)?
                } else {
                    u64::from(cursor.u32(memory)?)
                };
                write_register(state, index, size, value, rex_present);
                state.rip = cursor.address;
            }
            0x63 if rex & 0x08 != 0 => {
                // movsxd r64, r/m32
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let value = read_operand(memory, decoded.operand, 4, state, rex_present)? as u32;
                write_operand(
                    memory,
                    Operand::Register(decoded.reg),
                    8,
                    u64::from(value as i32 as u32) as i64 as u64,
                    state,
                    rex_present,
                )?;
                state.rip = cursor.address;
            }
            0xe8 => {
                let displacement = cursor.i32(memory)?;
                let return_address = cursor.address;
                let target = return_address.wrapping_add(displacement as i64 as u64);
                push_u64(memory, state, return_address)?;
                state.rip = target;
            }
            0xe9 => {
                let displacement = cursor.i32(memory)?;
                state.rip = cursor.address.wrapping_add(displacement as i64 as u64);
            }
            0xeb => {
                let displacement = cursor.u8(memory)? as i8;
                state.rip = cursor.address.wrapping_add(displacement as i64 as u64);
            }
            0x70..=0x7f => {
                let displacement = cursor.u8(memory)? as i8;
                state.rip = if condition(opcode & 0x0f, state) {
                    cursor.address.wrapping_add(displacement as i64 as u64)
                } else {
                    cursor.address
                };
            }
            0x98 => {
                // cbw/cwde/cdqe
                if size == 8 {
                    state.registers[GuestState::RAX] = (state.registers[GuestState::RAX] as u32 as i32) as i64 as u64;
                } else {
                    let low = state.registers[GuestState::RAX] as u16;
                    state.registers[GuestState::RAX] = u64::from(low as i16 as i32 as u32);
                }
                state.rip = cursor.address;
            }
            0x99 => {
                // cwd/cdq/cqo
                if size == 8 {
                    let value = state.registers[GuestState::RAX] as i64;
                    state.registers[GuestState::RDX] = if value < 0 { u64::MAX } else { 0 };
                } else {
                    let value = state.registers[GuestState::RAX] as u32 as i32;
                    state.registers[GuestState::RDX] = u64::from(if value < 0 { u32::MAX } else { 0 });
                }
                state.rip = cursor.address;
            }
            0x88..=0x8b => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let width = if opcode & 1 == 0 { 1 } else { size };
                let from_register = opcode & 2 == 0;
                let (destination, source) = if from_register {
                    // 0x88 / 0x89: r/m <- reg
                    (decoded.operand, Operand::Register(decoded.reg))
                } else {
                    // 0x8a / 0x8b: reg <- r/m
                    (Operand::Register(decoded.reg), decoded.operand)
                };
                let value = read_operand(memory, source, width, state, rex_present)?;
                write_operand(memory, destination, width, value, state, rex_present)?;
                state.rip = cursor.address;
            }
            0x8d => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let Operand::Memory(address) = decoded.operand else {
                    return Err(CpuError::Unsupported { rip: start, opcode });
                };
                write_operand(
                    memory,
                    Operand::Register(decoded.reg),
                    size,
                    address,
                    state,
                    rex_present,
                )?;
                state.rip = cursor.address;
            }
            0xc6 | 0xc7 => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                if decoded.reg != 0 {
                    return Err(CpuError::Unsupported { rip: start, opcode });
                }
                let width = if opcode == 0xc6 { 1 } else { size };
                let value = match width {
                    1 => u64::from(cursor.u8(memory)?),
                    4 => u64::from(cursor.u32(memory)?),
                    _ => cursor.u32(memory)? as i32 as i64 as u64,
                };
                write_operand(memory, decoded.operand, width, value, state, rex_present)?;
                state.rip = cursor.address;
            }
            0x01 | 0x03 | 0x09 | 0x0b | 0x11 | 0x13 | 0x19 | 0x1b | 0x21 | 0x23 | 0x29 | 0x2b
            | 0x31 | 0x33 | 0x39 | 0x3b => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let operation = opcode >> 3;
                let (destination, source) = if opcode & 2 == 0 {
                    (decoded.operand, Operand::Register(decoded.reg))
                } else {
                    (Operand::Register(decoded.reg), decoded.operand)
                };
                let left = read_operand(memory, destination, size, state, rex_present)?;
                let right = read_operand(memory, source, size, state, rex_present)?;
                let result = alu(operation, left, right, size, state);
                if operation != 7 {
                    write_operand(memory, destination, size, result, state, rex_present)?;
                }
                state.rip = cursor.address;
            }
            0x84 | 0x85 => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let width = if opcode == 0x84 { 1 } else { size };
                let left = read_operand(memory, decoded.operand, width, state, rex_present)?;
                let right = read_operand(
                    memory,
                    Operand::Register(decoded.reg),
                    width,
                    state,
                    rex_present,
                )?;
                logical_flags(left & right, width, state);
                state.rip = cursor.address;
            }
            0x80 | 0x81 | 0x83 => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let width = if opcode == 0x80 { 1 } else { size };
                let left = read_operand(memory, decoded.operand, width, state, rex_present)?;
                let right = match opcode {
                    0x80 => u64::from(cursor.u8(memory)?),
                    0x83 => cursor.u8(memory)? as i8 as i64 as u64,
                    _ => {
                        let raw = cursor.u32(memory)?;
                        if width == 8 {
                            raw as i32 as i64 as u64
                        } else {
                            u64::from(raw)
                        }
                    }
                };
                let result = alu(decoded.reg, left, right, width, state);
                if decoded.reg != 7 {
                    write_operand(memory, decoded.operand, width, result, state, rex_present)?;
                }
                state.rip = cursor.address;
            }
            0x04 | 0x0c | 0x14 | 0x1c | 0x24 | 0x2c | 0x34 | 0x3c => {
                let operation = opcode >> 3;
                let left = state.registers[GuestState::RAX] & 0xff;
                let right = u64::from(cursor.u8(memory)?);
                let result = alu(operation, left, right, 1, state);
                if operation != 7 {
                    write_register(state, 0, 1, result, rex_present);
                }
                state.rip = cursor.address;
            }
            0x05 | 0x0d | 0x15 | 0x1d | 0x25 | 0x2d | 0x35 | 0x3d => {
                let operation = opcode >> 3;
                let left = read_operand(
                    memory,
                    Operand::Register(0),
                    size,
                    state,
                    rex_present,
                )?;
                let raw = cursor.u32(memory)?;
                let right = if size == 8 {
                    raw as i32 as i64 as u64
                } else {
                    u64::from(raw)
                };
                let result = alu(operation, left, right, size, state);
                if operation != 7 {
                    write_operand(
                        memory,
                        Operand::Register(0),
                        size,
                        result,
                        state,
                        rex_present,
                    )?;
                }
                state.rip = cursor.address;
            }
            0xa8 | 0xa9 => {
                let width = if opcode == 0xa8 { 1 } else { size };
                let left = read_operand(memory, Operand::Register(0), width, state, rex_present)?;
                let right = if width == 1 {
                    u64::from(cursor.u8(memory)?)
                } else {
                    let raw = cursor.u32(memory)?;
                    if width == 8 {
                        raw as i32 as i64 as u64
                    } else {
                        u64::from(raw)
                    }
                };
                logical_flags(left & right, width, state);
                state.rip = cursor.address;
            }
            0xc0 | 0xc1 | 0xd0 | 0xd1 | 0xd2 | 0xd3 => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let width = if opcode & 1 == 0 { 1 } else { size };
                let count = match opcode {
                    0xc0 | 0xc1 => u64::from(cursor.u8(memory)?),
                    0xd0 | 0xd1 => 1,
                    _ => state.registers[1] & 0x3f,
                };
                let value = read_operand(memory, decoded.operand, width, state, rex_present)?;
                let result = shift(decoded.reg, value, count, width, state);
                write_operand(memory, decoded.operand, width, result, state, rex_present)?;
                state.rip = cursor.address;
            }
            0xf6 | 0xf7 => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let width = if opcode == 0xf6 { 1 } else { size };
                let value = read_operand(memory, decoded.operand, width, state, rex_present)?;
                match decoded.reg {
                    0 => {
                        let immediate = if width == 1 {
                            u64::from(cursor.u8(memory)?)
                        } else {
                            let raw = cursor.u32(memory)?;
                            if width == 8 {
                                raw as i32 as i64 as u64
                            } else {
                                u64::from(raw)
                            }
                        };
                        logical_flags(value & immediate, width, state);
                    }
                    2 => {
                        let result = !value & mask(width);
                        write_operand(
                            memory,
                            decoded.operand,
                            width,
                            result,
                            state,
                            rex_present,
                        )?;
                    }
                    3 => {
                        let result = alu(5, 0, value, width, state);
                        write_operand(
                            memory,
                            decoded.operand,
                            width,
                            result,
                            state,
                            rex_present,
                        )?;
                    }
                    4 => multiply(value, width, false, state)?,
                    5 => multiply(value, width, true, state)?,
                    6 => divide(value, width, false, state)?,
                    7 => divide(value, width, true, state)?,
                    _ => return Err(CpuError::Unsupported { rip: start, opcode }),
                }
                state.rip = cursor.address;
            }
            0x69 | 0x6b => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let source = read_operand(memory, decoded.operand, size, state, rex_present)?;
                let immediate = if opcode == 0x6b {
                    cursor.u8(memory)? as i8 as i64 as u64
                } else {
                    let raw = cursor.u32(memory)?;
                    if size == 8 {
                        raw as i32 as i64 as u64
                    } else {
                        u64::from(raw)
                    }
                };
                let (left, right) = if size == 8 {
                    (source as i64, immediate as i64)
                } else {
                    (source as u32 as i32 as i64, immediate as u32 as i32 as i64)
                };
                let product = left.wrapping_mul(right) as u64;
                write_operand(
                    memory,
                    Operand::Register(decoded.reg),
                    size,
                    product,
                    state,
                    rex_present,
                )?;
                state.rip = cursor.address;
            }
            0xfe => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let value = read_operand(memory, decoded.operand, 1, state, rex_present)?;
                let result = match decoded.reg {
                    0 => alu(0, value, 1, 1, state),
                    1 => alu(5, value, 1, 1, state),
                    _ => return Err(CpuError::Unsupported { rip: start, opcode }),
                };
                write_operand(memory, decoded.operand, 1, result, state, rex_present)?;
                state.rip = cursor.address;
            }
            0xff => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                // In long mode a near call/jmp/push has a 64-bit default operand size, so the
                // IAT/GOT slot is read as a full 64-bit token even without REX.W.
                let branch_size = 8;
                match decoded.reg {
                    0 | 1 => {
                        let value =
                            read_operand(memory, decoded.operand, size, state, rex_present)?;
                        let result = if decoded.reg == 0 {
                            let carry = state.rflags & flags::CF;
                            let result = alu(0, value, 1, size, state);
                            // INC/DEC leave CF untouched.
                            state.rflags = (state.rflags & !flags::CF) | carry;
                            result
                        } else {
                            let carry = state.rflags & flags::CF;
                            let result = alu(5, value, 1, size, state);
                            state.rflags = (state.rflags & !flags::CF) | carry;
                            result
                        };
                        write_operand(
                            memory,
                            decoded.operand,
                            size,
                            result,
                            state,
                            rex_present,
                        )?;
                        state.rip = cursor.address;
                    }
                    2 => {
                        let target = read_operand(
                            memory,
                            decoded.operand,
                            branch_size,
                            state,
                            rex_present,
                        )?;
                        push_u64(memory, state, cursor.address)?;
                        state.rip = target;
                    }
                    4 => {
                        state.rip = read_operand(
                            memory,
                            decoded.operand,
                            branch_size,
                            state,
                            rex_present,
                        )?;
                    }
                    6 => {
                        let value = read_operand(
                            memory,
                            decoded.operand,
                            branch_size,
                            state,
                            rex_present,
                        )?;
                        push_u64(memory, state, value)?;
                        state.rip = cursor.address;
                    }
                    _ => return Err(CpuError::Unsupported { rip: start, opcode }),
                }
            }
            0x0f => {
                let second = cursor.u8(memory)?;
                match second {
                    // Long NOPs: decode the operand and continue.
                    0x1f => {
                        let _ = decode_modrm(memory, &mut cursor, rex, state)?;
                        state.rip = cursor.address;
                    }
                    0x80..=0x8f => {
                        let displacement = cursor.i32(memory)?;
                        state.rip = if condition(second & 0x0f, state) {
                            cursor.address.wrapping_add(displacement as i64 as u64)
                        } else {
                            cursor.address
                        };
                    }
                    0xb6 | 0xb7 | 0xbe | 0xbf => {
                        let source_width = if second & 1 == 0 { 1 } else { 2 };
                        let signed = second >= 0xbe;
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        let raw = read_operand(
                            memory,
                            decoded.operand,
                            source_width,
                            state,
                            rex_present,
                        )?;
                        let value = match (signed, source_width) {
                            (false, _) => raw,
                            (true, 1) => raw as u8 as i8 as i64 as u64,
                            (true, _) => raw as u16 as i16 as i64 as u64,
                        };
                        write_operand(
                            memory,
                            Operand::Register(decoded.reg),
                            size,
                            value,
                            state,
                            rex_present,
                        )?;
                        state.rip = cursor.address;
                    }
                    0xaf => {
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        let left = read_operand(
                            memory,
                            Operand::Register(decoded.reg),
                            size,
                            state,
                            rex_present,
                        )?;
                        let right =
                            read_operand(memory, decoded.operand, size, state, rex_present)?;
                        let product = if size == 8 {
                            (left as i64).wrapping_mul(right as i64) as u64
                        } else {
                            (left as u32 as i32).wrapping_mul(right as u32 as i32) as u32 as u64
                        };
                        write_operand(
                            memory,
                            Operand::Register(decoded.reg),
                            size,
                            product,
                            state,
                            rex_present,
                        )?;
                        state.rip = cursor.address;
                    }
                    // CMOVcc r32/64, r/m32/64. The source is read unconditionally, as the
                    // architecture does; the destination is written only when the condition holds.
                    0x40..=0x4f => {
                        if operand_override {
                            return Err(CpuError::Unsupported { rip: start, opcode: second });
                        }
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        let value =
                            read_operand(memory, decoded.operand, size, state, rex_present)?;
                        if condition(second & 0x0f, state) {
                            write_operand(
                                memory,
                                Operand::Register(decoded.reg),
                                size,
                                value,
                                state,
                                rex_present,
                            )?;
                        }
                        state.rip = cursor.address;
                    }
                    // SETcc r/m8.
                    0x90..=0x9f => {
                        if operand_override {
                            return Err(CpuError::Unsupported { rip: start, opcode: second });
                        }
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        let value = u64::from(condition(second & 0x0f, state));
                        write_operand(
                            memory,
                            decoded.operand,
                            1,
                            value,
                            state,
                            rex_present,
                        )?;
                        state.rip = cursor.address;
                    }
                    // SHLD/SHRD r/m32/64, r32/64, imm8 | CL.
                    0xa4 | 0xa5 | 0xac | 0xad => {
                        if operand_override {
                            return Err(CpuError::Unsupported { rip: start, opcode: second });
                        }
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        let count = if second & 1 == 0 {
                            u64::from(cursor.u8(memory)?)
                        } else {
                            read_register(state, 1, 1, rex_present) & 0xff
                        };
                        let destination =
                            read_operand(memory, decoded.operand, size, state, rex_present)?;
                        let source = read_operand(
                            memory,
                            Operand::Register(decoded.reg),
                            size,
                            state,
                            rex_present,
                        )?;
                        let result = shift_double(
                            destination,
                            source,
                            count,
                            size,
                            matches!(second, 0xa4 | 0xa5),
                            state,
                        );
                        write_operand(
                            memory,
                            decoded.operand,
                            size,
                            result,
                            state,
                            rex_present,
                        )?;
                        state.rip = cursor.address;
                    }
                    // BSWAP r32/64.
                    0xc8..=0xcf => {
                        let index = (second & 7) | rex_extension(rex, 0x01);
                        let value = state.registers[usize::from(index & 15)];
                        let swapped = if size == 8 {
                            value.swap_bytes()
                        } else {
                            u64::from((value as u32).swap_bytes())
                        };
                        write_register(state, index, size, swapped, rex_present);
                        state.rip = cursor.address;
                    }
                    other => {
                        return Err(CpuError::Unsupported {
                            rip: start,
                            opcode: other,
                        })
                    }
                }
            }
            _ => return Err(CpuError::Unsupported { rip: start, opcode }),
        }
        Ok(Step::Next)
    }
}

impl CpuBackend for Interpreter {
    fn run(&mut self, image: &mut LoadedImage) -> Result<RunResult, CpuError> {
        let entry = image.entry;
        self.execute(&mut ImageMemory(image), entry)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Next,
    Halt,
}

/// A decoded memory or register operand.
#[derive(Clone, Copy, Debug)]
enum Operand {
    /// A general-purpose register index, 0..=15.
    Register(u8),
    /// A resolved guest address.
    Memory(u64),
}

struct Decoded {
    /// The ModR/M `reg` field, extended by REX.R.
    reg: u8,
    operand: Operand,
}

/// A CPU execution failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CpuError {
    Memory { rip: u64, length: usize },
    Unsupported { rip: u64, opcode: u8 },
    AddressOverflow { rip: u64 },
    InstructionLimit(u64),
    DivisionByZero { rip: u64 },
    DivisionOverflow { rip: u64 },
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
            Self::DivisionByZero { rip } => write!(f, "division by zero at 0x{rip:x}"),
            Self::DivisionOverflow { rip } => write!(f, "division overflow at 0x{rip:x}"),
            Self::Host(message) => write!(f, "host call failed: {message}"),
        }
    }
}

impl std::error::Error for CpuError {}

struct Cursor {
    address: u64,
}

impl Cursor {
    fn new(address: u64) -> Self {
        Self { address }
    }

    fn bytes<const N: usize>(&mut self, memory: &dyn Memory) -> Result<[u8; N], CpuError> {
        let mut buffer = [0_u8; N];
        memory.read(self.address, &mut buffer)?;
        self.address = self.address.wrapping_add(N as u64);
        Ok(buffer)
    }

    fn u8(&mut self, memory: &dyn Memory) -> Result<u8, CpuError> {
        Ok(self.bytes::<1>(memory)?[0])
    }

    fn u32(&mut self, memory: &dyn Memory) -> Result<u32, CpuError> {
        Ok(u32::from_le_bytes(self.bytes::<4>(memory)?))
    }

    fn i32(&mut self, memory: &dyn Memory) -> Result<i32, CpuError> {
        Ok(self.u32(memory)? as i32)
    }

    fn u64(&mut self, memory: &dyn Memory) -> Result<u64, CpuError> {
        Ok(u64::from_le_bytes(self.bytes::<8>(memory)?))
    }
}

fn rex_extension(rex: u8, bit: u8) -> u8 {
    if rex & bit != 0 {
        8
    } else {
        0
    }
}

fn mask(size: u8) -> u64 {
    match size {
        1 => 0xff,
        2 => 0xffff,
        4 => 0xffff_ffff,
        _ => u64::MAX,
    }
}

fn bit_count(size: u8) -> u32 {
    u32::from(size) * 8
}

/// Reads the ModR/M byte and any SIB/displacement bytes, resolving the effective address.
fn decode_modrm(
    memory: &dyn Memory,
    cursor: &mut Cursor,
    rex: u8,
    state: &GuestState,
) -> Result<Decoded, CpuError> {
    let byte = cursor.u8(memory)?;
    let mode = byte >> 6;
    let reg = ((byte >> 3) & 7) | rex_extension(rex, 0x04);
    let rm = byte & 7;
    if mode == 3 {
        let index = rm | rex_extension(rex, 0x01);
        return Ok(Decoded {
            reg,
            operand: Operand::Register(index),
        });
    }

    let mut address: u64 = 0;
    let mut has_base = true;
    if rm == 4 {
        let sib = cursor.u8(memory)?;
        let scale = 1_u64 << (sib >> 6);
        let index_field = (sib >> 3) & 7;
        let base_field = sib & 7;
        let index_value = if index_field == 4 && rex & 0x02 == 0 {
            0
        } else {
            let index = index_field | rex_extension(rex, 0x02);
            state.registers[usize::from(index & 15)]
        };
        if base_field == 5 && mode == 0 {
            // No base register: disp32 only.
            has_base = false;
            address = index_value.wrapping_mul(scale);
        } else {
            let base = base_field | rex_extension(rex, 0x01);
            address = state.registers[usize::from(base & 15)]
                .wrapping_add(index_value.wrapping_mul(scale));
        }
    } else if rm == 5 && mode == 0 {
        // RIP-relative addressing.
        has_base = false;
    } else {
        let base = rm | rex_extension(rex, 0x01);
        address = state.registers[usize::from(base & 15)];
    }

    let displacement = match mode {
        0 if has_base => 0,
        0 => i64::from(cursor.i32(memory)?),
        1 => i64::from(cursor.u8(memory)? as i8),
        _ => i64::from(cursor.i32(memory)?),
    };

    if mode == 0 && rm == 5 {
        address = (cursor.address as i64).wrapping_add(displacement) as u64;
    } else {
        address = address.wrapping_add(displacement as u64);
    }
    Ok(Decoded {
        reg,
        operand: Operand::Memory(address),
    })
}

fn read_value(memory: &dyn Memory, address: u64, size: u8) -> Result<u64, CpuError> {
    let mut buffer = [0_u8; 8];
    let length = usize::from(size);
    memory.read(address, &mut buffer[..length])?;
    Ok(u64::from_le_bytes(buffer))
}

fn write_value(
    memory: &mut dyn Memory,
    address: u64,
    size: u8,
    value: u64,
) -> Result<(), CpuError> {
    let bytes = value.to_le_bytes();
    memory.write(address, &bytes[..usize::from(size)])
}

fn read_register(state: &GuestState, index: u8, size: u8, rex_present: bool) -> u64 {
    let raw = state.registers[usize::from(index & 15)];
    match size {
        // Without REX, indices 4..=7 name AH, CH, DH and BH.
        1 if !rex_present && (4..=7).contains(&index) => (raw >> 8) & 0xff,
        1 => raw & 0xff,
        2 => raw & 0xffff,
        4 => raw & 0xffff_ffff,
        _ => raw,
    }
}

fn write_register(state: &mut GuestState, index: u8, size: u8, value: u64, rex_present: bool) {
    let slot = &mut state.registers[usize::from(index & 15)];
    match size {
        1 if !rex_present && (4..=7).contains(&index) => {
            *slot = (*slot & !0xff00) | ((value & 0xff) << 8);
        }
        1 => *slot = (*slot & !0xff) | (value & 0xff),
        2 => *slot = (*slot & !0xffff) | (value & 0xffff),
        // A 32-bit write zero-extends into the 64-bit register.
        4 => *slot = value & 0xffff_ffff,
        _ => *slot = value,
    }
}

fn read_operand(
    memory: &dyn Memory,
    operand: Operand,
    size: u8,
    state: &GuestState,
    rex_present: bool,
) -> Result<u64, CpuError> {
    match operand {
        Operand::Register(index) => Ok(read_register(state, index, size, rex_present)),
        Operand::Memory(address) => read_value(memory, address, size),
    }
}

fn write_operand(
    memory: &mut dyn Memory,
    operand: Operand,
    size: u8,
    value: u64,
    state: &mut GuestState,
    rex_present: bool,
) -> Result<(), CpuError> {
    match operand {
        Operand::Register(index) => {
            write_register(state, index, size, value, rex_present);
            Ok(())
        }
        Operand::Memory(address) => write_value(memory, address, size, value),
    }
}

/// Applies an ALU operation and records the arithmetic flags. `operation` is the x86 group
/// number: 0 add, 1 or, 2 adc, 3 sbb, 4 and, 5 sub, 6 xor, 7 cmp.
fn alu(operation: u8, left: u64, right: u64, size: u8, state: &mut GuestState) -> u64 {
    let width = mask(size);
    let bits = bit_count(size);
    let sign = 1_u64 << (bits - 1);
    let carry_in = u64::from(state.rflags & flags::CF != 0);
    state.rflags &= !flags::ARITHMETIC;

    let (result, carry, overflow) = match operation {
        1 | 4 | 6 => {
            let result = match operation {
                1 => left | right,
                4 => left & right,
                _ => left ^ right,
            } & width;
            (result, false, false)
        }
        2 | 3 => {
            if operation == 2 {
                let wide = u128::from(left) + u128::from(right) + u128::from(carry_in);
                let result = (wide as u64) & width;
                let carry = wide > u128::from(width);
                let overflow = ((left ^ result) & (right ^ result) & sign) != 0;
                (result, carry, overflow)
            } else {
                let borrow = u128::from(right) + u128::from(carry_in);
                let result = (u128::from(left).wrapping_sub(borrow) as u64) & width;
                let carry = borrow > u128::from(left);
                let overflow = ((left ^ right) & (left ^ result) & sign) != 0;
                (result, carry, overflow)
            }
        }
        0 | 5 | 7 => {
            if operation == 0 {
                let wide = u128::from(left) + u128::from(right);
                let result = (wide as u64) & width;
                let carry = wide > u128::from(width);
                let overflow = ((left ^ result) & (right ^ result) & sign) != 0;
                (result, carry, overflow)
            } else {
                let result = left.wrapping_sub(right) & width;
                let carry = right > left;
                let overflow = ((left ^ right) & (left ^ result) & sign) != 0;
                (result, carry, overflow)
            }
        }
        _ => (left, false, false),
    };

    set_flags(state, result, width, bits, carry, overflow);
    result
}

fn logical_flags(result: u64, size: u8, state: &mut GuestState) {
    let width = mask(size);
    let bits = bit_count(size);
    state.rflags &= !flags::ARITHMETIC;
    set_flags(state, result & width, width, bits, false, false);
}

fn set_flags(
    state: &mut GuestState,
    result: u64,
    width: u64,
    bits: u32,
    carry: bool,
    overflow: bool,
) {
    let sign = 1_u64 << (bits - 1);
    let parity = (result & 0xff).count_ones().is_multiple_of(2);
    state.rflags |= flags::RESERVED;
    if carry {
        state.rflags |= flags::CF;
    }
    if overflow {
        state.rflags |= flags::OF;
    }
    if parity {
        state.rflags |= flags::PF;
    }
    if result & width == 0 {
        state.rflags |= flags::ZF;
    }
    if result & sign != 0 {
        state.rflags |= flags::SF;
    }
}

fn condition(code: u8, state: &GuestState) -> bool {
    let cf = state.flag(flags::CF);
    let zf = state.flag(flags::ZF);
    let sf = state.flag(flags::SF);
    let of = state.flag(flags::OF);
    let pf = state.flag(flags::PF);
    match code {
        0x0 => of,
        0x1 => !of,
        0x2 => cf,
        0x3 => !cf,
        0x4 => zf,
        0x5 => !zf,
        0x6 => cf || zf,
        0x7 => !cf && !zf,
        0x8 => sf,
        0x9 => !sf,
        0xa => pf,
        0xb => !pf,
        0xc => sf != of,
        0xd => sf == of,
        0xe => zf || sf != of,
        0xf => !zf && sf == of,
        _ => false,
    }
}

/// `operation` is the group-2 sub-opcode: 4/5 shift left, 6/7 logical right, 7 arithmetic right.
fn shift(operation: u8, value: u64, count: u64, size: u8, state: &mut GuestState) -> u64 {
    let width = mask(size);
    let bits = bit_count(size);
    let value = value & width;
    let count = count & 0x3f;
    state.rflags &= !(flags::CF | flags::OF | flags::ZF | flags::SF | flags::PF);
    if count == 0 {
        return value;
    }
    let (result, carry) = match operation {
        // SHL and SAL.
        4 | 6 => {
            let effective = count.min(u64::from(bits) + 1);
            let wide = u128::from(value) << effective;
            let result = (wide as u64) & width;
            let carry = (wide >> u128::from(bits)) & 1 != 0;
            (result, carry)
        }
        // SHR: logical right.
        5 => {
            let effective = count.min(u64::from(bits) + 1);
            let carry = (u128::from(value) >> u128::from(effective - 1)) & 1 != 0;
            (value >> effective.min(63), carry)
        }
        // SAR: arithmetic right.
        7 => {
            let shift_by = count.min(u64::from(bits) - 1);
            let signed = if bits == 64 {
                (value as i64) >> shift_by
            } else {
                ((value as u32 as i32) >> shift_by) as i64
            } as u64;
            let carry = (u128::from(value) >> u128::from(shift_by)) & 1 != 0;
            (signed & width, carry)
        }
        _ => (value, false),
    };
    set_flags(state, result & width, width, bits, carry, false);
    state.rflags &= !flags::OF;
    result & width
}

/// SHLD/SHRD: the result takes bits from both registers and keeps the last bit shifted out in
/// CF. A count at or beyond the operand size yields the source register, and past that zero;
/// the architecture leaves those cases undefined, so the choice is documented rather than
/// guessed per title.
fn shift_double(
    destination: u64,
    source: u64,
    count: u64,
    size: u8,
    left: bool,
    state: &mut GuestState,
) -> u64 {
    let width = mask(size);
    let bits = u64::from(bit_count(size));
    let destination = destination & width;
    let source = source & width;
    let count = count & 0x3f;
    if count == 0 {
        return destination;
    }
    let (result, carry) = if left {
        let carry = (destination >> (bits - count.min(bits))) & 1 != 0;
        let result = if count < bits {
            ((destination << count) | (source >> (bits - count))) & width
        } else if count == bits {
            source
        } else {
            0
        };
        (result, carry)
    } else {
        let carry = (destination >> (count.min(bits) - 1)) & 1 != 0;
        let result = if count < bits {
            ((destination >> count) | (source << (bits - count))) & width
        } else if count == bits {
            source
        } else {
            0
        };
        (result, carry)
    };
    set_flags(state, result, width, bit_count(size), carry, false);
    state.rflags &= !flags::OF;
    if count == 1 {
        let sign = 1_u64 << (bit_count(size) - 1);
        if (destination & sign != 0) != (result & sign != 0) {
            state.rflags |= flags::OF;
        }
    }
    result
}

fn multiply(value: u64, size: u8, signed: bool, state: &mut GuestState) -> Result<(), CpuError> {
    let rip = state.rip;
    // One-operand MUL/IMUL is only modelled at 32 and 64 bits; the 8/16-bit accumulator forms
    // write AX and are rejected rather than guessed.
    if size < 4 {
        return Err(CpuError::Unsupported {
            rip,
            opcode: 0xf7,
        });
    }
    let width = mask(size);
    let left = state.registers[GuestState::RAX] & width;
    let value = value & width;
    let (low, high, overflow) = if signed {
        let (left, right) = if size == 8 {
            (left as i64 as i128, value as i64 as i128)
        } else {
            (left as u32 as i32 as i128, value as u32 as i32 as i128)
        };
        let product = left.wrapping_mul(right);
        let low = product as u64 & width;
        let high = ((product >> bit_count(size)) as u64) & width;
        let sign_extension = if product < 0 { width } else { 0 };
        (low, high, high != sign_extension)
    } else {
        let product = u128::from(left) * u128::from(value);
        let low = product as u64 & width;
        let high = ((product >> bit_count(size)) as u64) & width;
        (low, high, high != 0)
    };
    write_register(state, GuestState::RAX as u8, size, low, true);
    write_register(state, GuestState::RDX as u8, size, high, true);
    state.rflags &= !(flags::CF | flags::OF);
    if overflow {
        state.rflags |= flags::CF | flags::OF;
    }
    Ok(())
}

fn divide(value: u64, size: u8, signed: bool, state: &mut GuestState) -> Result<(), CpuError> {
    let rip = state.rip;
    if size < 4 {
        return Err(CpuError::Unsupported {
            rip,
            opcode: 0xf7,
        });
    }
    let width = mask(size);
    let divisor = value & width;
    if divisor == 0 {
        return Err(CpuError::DivisionByZero { rip });
    }
    let high = read_register(state, GuestState::RDX as u8, size, true) & width;
    let low = state.registers[GuestState::RAX] & width;
    let (quotient, remainder) = if signed {
        let dividend = if size == 8 {
            (i128::from(high as i64) << 64) | i128::from(low)
        } else {
            i128::from((high << 32 | low) as i64)
        };
        let divisor = if size == 8 {
            divisor as i64 as i128
        } else {
            divisor as u32 as i32 as i128
        };
        let quotient = dividend / divisor;
        let remainder = dividend % divisor;
        let fits = if size == 8 {
            quotient >= i128::from(i64::MIN) && quotient <= i128::from(i64::MAX)
        } else {
            quotient >= i128::from(i32::MIN) && quotient <= i128::from(i32::MAX)
        };
        if !fits {
            return Err(CpuError::DivisionOverflow { rip });
        }
        (quotient as u64, remainder as u64)
    } else {
        let dividend = (u128::from(high) << bit_count(size)) | u128::from(low);
        let quotient = dividend / u128::from(divisor);
        let remainder = dividend % u128::from(divisor);
        if quotient > u128::from(width) {
            return Err(CpuError::DivisionOverflow { rip });
        }
        (quotient as u64, remainder as u64)
    };
    write_register(state, GuestState::RAX as u8, size, quotient & width, true);
    write_register(state, GuestState::RDX as u8, size, remainder & width, true);
    Ok(())
}

fn push_u64(memory: &mut dyn Memory, state: &mut GuestState, value: u64) -> Result<(), CpuError> {
    let stack = state.rsp().wrapping_sub(8);
    write_value(memory, stack, 8, value)?;
    state.registers[GuestState::RSP] = stack;
    Ok(())
}

fn pop_u64(memory: &dyn Memory, state: &mut GuestState) -> Result<u64, CpuError> {
    let stack = state.rsp();
    let value = read_value(memory, stack, 8)?;
    state.registers[GuestState::RSP] = stack.wrapping_add(8);
    Ok(value)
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

    fn run(code: &[u8], data: &[(usize, u64)]) -> RunResult {
        try_run(code, data).expect("run")
    }

    fn try_run(code: &[u8], data: &[(usize, u64)]) -> Result<RunResult, CpuError> {
        let mut image = arcane_loader::load(&synthetic(code, data)).expect("load");
        Interpreter::new().run(&mut image)
    }

    #[test]
    fn executes_mov_imm32_and_hlt() {
        let result = run(&[0x90, 0xb8, 42, 0, 0, 0, 0xf4], &[]);
        assert_eq!(result.state.rax(), 42);
        assert_eq!(result.instructions, 3);
        assert_eq!(result.state.rip, 0x1006);
    }

    #[test]
    fn sets_a_byte_from_a_condition_code() {
        // mov eax, 5; cmp eax, 5; sete cl; movzx eax, cl; hlt
        let code = [
            0xb8, 5, 0, 0, 0, 0x83, 0xf8, 5, 0x0f, 0x94, 0xc1, 0x0f, 0xb6, 0xc1, 0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 1);
    }

    #[test]
    fn conditionally_moves_a_register() {
        // mov eax, 7; xor ecx, ecx; cmp ecx, ecx; cmove eax, ecx; hlt
        let code = [
            0xb8, 7, 0, 0, 0, 0x31, 0xc9, 0x39, 0xc9, 0x0f, 0x44, 0xc1, 0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 0);
        // The opposite condition leaves the destination alone.
        let code = [
            0xb8, 7, 0, 0, 0, 0x31, 0xc9, 0x39, 0xc9, 0x0f, 0x45, 0xc1, 0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 7);
    }

    #[test]
    fn shifts_across_two_registers() {
        // mov eax, 0x12345678; mov ecx, 0x9abcdef0; shld eax, ecx, 4; hlt
        let code = [
            0xb8, 0x78, 0x56, 0x34, 0x12, 0xb9, 0xf0, 0xde, 0xbc, 0x9a, 0x0f, 0xa4, 0xc8, 0x04,
            0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 0x2345_6789);

        // The same registers with shrd eax, ecx, 4.
        let mut code = code.to_vec();
        code[11] = 0xac;
        assert_eq!(run(&code, &[]).state.rax(), 0x0123_4567);
    }

    #[test]
    fn byte_swaps_a_register() {
        // mov eax, 0x11223344; bswap eax; hlt
        let code = [0xb8, 0x44, 0x33, 0x22, 0x11, 0x0f, 0xc8, 0xf4];
        assert_eq!(run(&code, &[]).state.rax(), 0x4433_2211);
    }

    #[test]
    fn executes_mov_imm64() {
        let code = [
            0x48, 0xb8, 0x34, 0x12, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 0x1234);
    }

    #[test]
    fn calls_a_bound_host_import_and_returns() {
        // mov rsp, 0x11f0; call qword ptr [rip+0xf0]; hlt
        let mut code = vec![0x48, 0xbc];
        code.extend_from_slice(&0x11f0_u64.to_le_bytes());
        code.extend_from_slice(&[0xff, 0x15, 0xf0, 0x00, 0x00, 0x00, 0xf4]);
        let token = 0xe1fa_0000_0000_0001;
        let mut image = arcane_loader::load(&synthetic(&code, &[(0x200, token)])).expect("load");
        let mut interpreter = Interpreter::new().with_stack_top(0x11f0);
        interpreter.register_host(token, Box::new(SetResult(42)));
        let result = interpreter.run(&mut image).expect("run");
        assert_eq!(result.state.rax(), 42);
        assert_eq!(result.state.rip, 0x1010);
    }

    #[test]
    fn computes_arithmetic_and_flags() {
        // mov eax, 5; add eax, 7; cmp eax, 12; hlt
        let code = [
            0xb8, 5, 0, 0, 0, 0x83, 0xc0, 7, 0x83, 0xf8, 12, 0xf4,
        ];
        let result = run(&code, &[]);
        assert_eq!(result.state.rax(), 12);
        assert!(result.state.flag(flags::ZF), "cmp equal must set ZF");
        assert!(!result.state.flag(flags::CF));
    }

    #[test]
    fn branches_on_comparison() {
        // mov eax, 3; cmp eax, 3; jne +5; mov eax, 1; hlt
        // The values are equal, so `jne` falls through into `mov eax, 1`.
        let code = [0xb8, 3, 0, 0, 0, 0x83, 0xf8, 3, 0x75, 0x05, 0xb8, 1, 0, 0, 0, 0xf4];
        assert_eq!(run(&code, &[]).state.rax(), 1);

        // The same shape with `je` skips the overwrite and halts with the compared value.
        let code = [0xb8, 3, 0, 0, 0, 0x83, 0xf8, 3, 0x74, 0x05, 0xb8, 1, 0, 0, 0, 0xf4];
        assert_eq!(run(&code, &[]).state.rax(), 3);
    }

    #[test]
    fn runs_a_counted_loop_over_memory() {
        // xor ecx, ecx; mov dword [0x1200], 0; loop: add dword [0x1200], 2; inc ecx;
        // cmp ecx, 3; jne loop; mov eax, [0x1200]; hlt
        let code = [
            0x31, 0xc9, // xor ecx, ecx
            0xc7, 0x04, 0x25, 0x00, 0x12, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, // mov dword [0x1200], 0
            0x83, 0x04, 0x25, 0x00, 0x12, 0x00, 0x00, 0x02, // add dword [0x1200], 2
            0xff, 0xc1, // inc ecx
            0x83, 0xf9, 0x03, // cmp ecx, 3
            0x75, 0xf1, // jne back to the add
            0x8b, 0x04, 0x25, 0x00, 0x12, 0x00, 0x00, // mov eax, [0x1200]
            0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 6);
    }

    #[test]
    fn calls_and_returns_through_the_guest_stack() {
        // mov rsp, 0x11f0; call +6; hlt; (callee) mov eax, 9; ret
        let mut code = vec![0x48, 0xbc];
        code.extend_from_slice(&0x11f0_u64.to_le_bytes());
        code.extend_from_slice(&[0xe8, 0x01, 0x00, 0x00, 0x00, 0xf4]); // call 0x1011
        code.extend_from_slice(&[0xb8, 9, 0, 0, 0, 0xc3]); // mov eax, 9; ret
        let result = run(&code, &[]);
        assert_eq!(result.state.rax(), 9);
        // Ret returns to the hlt at 0x100f.
        assert_eq!(result.state.rip, 0x100f);
    }

    #[test]
    fn lea_computes_a_rip_relative_address_without_loading_it() {
        // lea rax, [rip+0x1f9]; hlt  -- the displacement targets 0x1200.
        let mut code = vec![0x48, 0x8d, 0x05, 0, 0, 0, 0, 0xf4];
        code[3..7].copy_from_slice(&(0x1200_i32 - 0x1007).to_le_bytes());
        assert_eq!(run(&code, &[]).state.rax(), 0x1200);
    }

    #[test]
    fn rejects_unknown_instructions() {
        let mut image = arcane_loader::load(&synthetic(&[0xcc], &[])).expect("load");
        let error = Interpreter::new().run(&mut image).unwrap_err();
        assert!(matches!(error, CpuError::Unsupported { opcode: 0xcc, .. }));
    }

    #[test]
    fn rejects_division_by_zero() {
        // mov eax, 4; xor ecx, ecx; div ecx; hlt
        let code = [0xb8, 4, 0, 0, 0, 0x31, 0xc9, 0xf7, 0xf1, 0xf4];
        let error = try_run(&code, &[]).unwrap_err();
        assert!(matches!(error, CpuError::DivisionByZero { .. }), "{error}");
    }

    #[test]
    fn divides_and_keeps_the_remainder() {
        // mov eax, 17; xor edx, edx; mov ecx, 5; div ecx; hlt  -> eax = 3, edx = 2
        let code = [
            0xb8, 17, 0, 0, 0, 0x31, 0xd2, 0xb9, 5, 0, 0, 0, 0xf7, 0xf1, 0xf4,
        ];
        let result = run(&code, &[]);
        assert_eq!(result.state.rax(), 3);
        assert_eq!(result.state.registers[GuestState::RDX], 2);
    }

    #[test]
    fn shift_and_multiply_are_exact() {
        // mov eax, 3; shl eax, 4; imul eax, eax, 2; hlt
        let code = [0xb8, 3, 0, 0, 0, 0xc1, 0xe0, 4, 0x6b, 0xc0, 2, 0xf4];
        assert_eq!(run(&code, &[]).state.rax(), 96);
    }

    #[test]
    fn thirty_two_bit_writes_zero_extend() {
        // mov rax, -1; mov eax, 7; hlt
        let mut code = vec![0x48, 0xb8];
        code.extend_from_slice(&u64::MAX.to_le_bytes());
        code.extend_from_slice(&[0xb8, 7, 0, 0, 0, 0xf4]);
        assert_eq!(run(&code, &[]).state.rax(), 7);
    }
}

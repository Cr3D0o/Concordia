//! The CPU backend boundary and a correctness-first x86-64 interpreter.
//!
//! The interpreter executes a documented subset of 64-bit x86: general-purpose ALU operations,
//! moves, LEA, comparisons, conditional branches, push/pop, call/return, shifts, multiply/divide,
//! a verified SSE/SSE2 subset (16-byte moves, xor/add, scalar compare), the x86 string operations
//! with REP/REPE/REPNE and DF, CPUID and RDTSC, and the importing-call convention that reaches a
//! native host function through a patched GOT or IAT slot. Anything outside that subset is a hard
//! [`CpuError::Unsupported`] naming the exact instruction address and opcode; a guessed
//! instruction is a debugging trap, not compatibility.
//!
//! Memory access goes through [`Memory`], so the same interpreter runs a mapped ELF image and a
//! mapped Xbox PE image. Guest-visible protections are enforced by the arena behind that trait.

use arcane_loader::LoadedImage;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Mutex, OnceLock};

/// The guest register file. x86-64 code uses 16 general-purpose registers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuestState {
    pub registers: [u64; 16],
    /// The sixteen 128-bit SSE registers, low 128 bits of each YMM register.
    pub xmm: [u128; 16],
    /// The upper 128 bits of each YMM register. VEX.128 writes clear these halves, as AVX
    /// requires; legacy SSE writes leave them unchanged.
    pub ymm_high: [u128; 16],
    pub rip: u64,
    /// Arithmetic flags. See [`flags`].
    pub rflags: u64,
    /// The 64-bit GS base used by `gs:` memory operands (the Windows TEB on x86-64).
    pub gs_base: u64,
    /// The segment override active for the instruction being decoded. This is a decoder detail,
    /// reset at the start of every step; it is not architectural CPU state.
    pub active_segment: Option<u8>,
    /// The instruction carried a `lock` prefix. Reset at the start of every step.
    pub lock_prefix: bool,
}

/// Named bits of [`GuestState::rflags`]. Only the flags the interpreter maintains are listed.
pub mod flags {
    pub const CF: u64 = 1 << 0;
    pub const PF: u64 = 1 << 2;
    pub const AF: u64 = 1 << 4;
    pub const ZF: u64 = 1 << 6;
    pub const SF: u64 = 1 << 7;
    pub const OF: u64 = 1 << 11;
    /// Direction flag for the string operations.
    pub const DF: u64 = 1 << 10;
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
    pub const RSI: usize = 6;
    pub const RDI: usize = 7;

    pub fn at(rip: u64) -> Self {
        Self {
            registers: [0; 16],
            xmm: [0; 16],
            ymm_high: [0; 16],
            rip,
            rflags: flags::RESERVED,
            gs_base: 0,
            active_segment: None,
            lock_prefix: false,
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

    /// Reads instruction bytes. Implementations with an execute permission override this; the
    /// default keeps data-only test memories usable as instruction sources.
    fn fetch(&self, address: u64, out: &mut [u8]) -> Result<(), CpuError> {
        self.read(address, out)
    }

    /// The shared guest space behind this memory, when there is one. A host call that creates a
    /// guest thread uses it to allocate the thread's stack and to share the same mapping with the
    /// new thread instead of opening a second address model.
    fn shared_space(&self) -> Option<std::sync::Arc<arcane_mem::SharedSpace>> {
        None
    }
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
    tsc: VirtualTsc,
    gs_base: u64,
}

/// A monotonic virtual timestamp counter shared by every interpreter in the process, so guest
/// threads and nested interpreters observe one timeline. It starts on the first RDTSC and never
/// steps backwards, even if the host clock is adjusted.
#[derive(Default)]
struct VirtualTsc;

struct TscState {
    epoch: std::time::Instant,
    last: u64,
}

static VIRTUAL_TSC: OnceLock<Mutex<TscState>> = OnceLock::new();

/// Serialises locked guest read-modify-write operations across every interpreter in the process.
/// A single interpreter is already serial, but guest threads have their own interpreters over the
/// same shared guest space. Non-locked accesses are not made atomic by this guard; x86 only
/// promises atomicity for the locked operations themselves.
static ATOMIC_GUEST_LOCK: Mutex<()> = Mutex::new(());

impl VirtualTsc {
    fn next(&mut self) -> u64 {
        let clock = VIRTUAL_TSC.get_or_init(|| {
            Mutex::new(TscState {
                epoch: std::time::Instant::now(),
                last: 0,
            })
        });
        let mut clock = clock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let elapsed = clock.epoch.elapsed().as_nanos().min(u128::from(u64::MAX)) as u64;
        clock.last = elapsed.max(clock.last.saturating_add(1));
        clock.last
    }
}

impl Interpreter {
    pub fn new() -> Self {
        Self {
            max_instructions: Some(1_000_000),
            stack_top: None,
            hosts: HashMap::new(),
            tsc: VirtualTsc,
            gs_base: 0,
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

    /// Sets the guest GS base for every run. Windows x64 code reads its TEB through `gs:`; a
    /// base of zero is the default for tests and non-Windows guests.
    pub fn with_gs_base(mut self, gs_base: u64) -> Self {
        self.gs_base = gs_base;
        self
    }

    /// Sets the guest GS base for a caller that reuses one interpreter across callbacks.
    pub fn set_gs_base(&mut self, gs_base: u64) {
        self.gs_base = gs_base;
    }

    /// Makes a guest call to `token` dispatch to `host`.
    pub fn register_host(&mut self, token: u64, host: Box<dyn HostCall>) {
        self.hosts.insert(token, host);
    }

    /// Executes from `entry` until `hlt`, a dispatch to a bound host token that returns to an
    /// uncommitted address, or the instruction budget runs out.
    pub fn execute(&mut self, memory: &mut dyn Memory, entry: u64) -> Result<RunResult, CpuError> {
        let mut state = GuestState::at(entry);
        state.gs_base = self.gs_base;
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
        state.gs_base = self.gs_base;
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
        state.active_segment = None;
        state.lock_prefix = false;
        let mut cursor = Cursor::new(start);
        let mut rex = 0_u8;
        let mut rex_present = false;
        let mut operand_override = false;
        let mut repeat = None;
        let mut segment_override = false;
        let mut address_override = false;
        let mut override_prefix = None;
        let mut lock_prefix = false;
        let opcode = loop {
            let byte = cursor.u8(memory)?;
            match byte {
                0x66 => operand_override = true,
                0x40..=0x4f => {
                    rex = byte;
                    rex_present = true;
                }
                // Repeat prefixes select the string operations; segment and address overrides
                // are rejected by the string path instead of being silently ignored.
                0xf2 | 0xf3 => repeat = Some(byte),
                0x26 | 0x2e | 0x36 | 0x3e | 0x64 | 0x65 => {
                    segment_override = true;
                    override_prefix.get_or_insert(byte);
                }
                0x67 => {
                    address_override = true;
                    override_prefix.get_or_insert(byte);
                }
                0xf0 => lock_prefix = true,
                _ => break byte,
            }
            if cursor.address.wrapping_sub(start) > 12 {
                return Err(CpuError::Unsupported {
                    rip: start,
                    opcode: byte,
                });
            }
        };

        let string_opcode = matches!(opcode, 0xa4..=0xa7 | 0xaa..=0xaf);
        // A 16-bit operand size changes register semantics the interpreter does not model, except
        // for the string operations where it selects the element width. 0F instructions decide
        // for themselves whether 66 names a real SSE2 form.
        if operand_override && opcode != 0x90 && opcode != 0x0f && opcode != 0xc7 && !string_opcode
        {
            return Err(CpuError::Unsupported { rip: start, opcode });
        }
        if repeat.is_some() && !string_opcode && opcode != 0x0f {
            return Err(CpuError::Unsupported { rip: start, opcode });
        }
        // Only the instructions with a verified atomic form accept `lock`. Everything else is a
        // hard error, not a silently non-atomic update.
        state.lock_prefix = lock_prefix;
        if lock_prefix && opcode != 0x0f {
            return Err(CpuError::Unsupported {
                rip: start,
                opcode: 0xf0,
            });
        }
        if !string_opcode {
            if let Some(prefix) = override_prefix {
                if prefix == 0x65 {
                    state.active_segment = Some(prefix);
                } else {
                    return Err(CpuError::Unsupported {
                        rip: start,
                        opcode: prefix,
                    });
                }
            }
        }

        let size = if operand_override {
            2
        } else if rex & 0x08 != 0 {
            8
        } else {
            4
        };

        match opcode {
            0x90 => state.rip = cursor.address,
            0xc4 | 0xc5 => {
                execute_vex(
                    memory,
                    &mut cursor,
                    state,
                    opcode,
                    start,
                    rex_present,
                    operand_override,
                    repeat,
                    lock_prefix,
                )?;
                state.rip = cursor.address;
            }
            0xfc => {
                state.rflags &= !flags::DF;
                state.rip = cursor.address;
            }
            0xfd => {
                state.rflags |= flags::DF;
                state.rip = cursor.address;
            }
            0xa4..=0xa7 | 0xaa..=0xaf => {
                execute_string(
                    memory,
                    &mut cursor,
                    state,
                    opcode,
                    rex,
                    operand_override,
                    repeat,
                    segment_override,
                    address_override,
                    start,
                )?;
            }
            0xf4 => return Ok(Step::Halt),
            0xc3 => state.rip = pop_u64(memory, state)?,
            0xc2 => {
                let extra = u64::from(cursor.u16(memory)?);
                state.rip = pop_u64(memory, state)?;
                state.registers[GuestState::RSP] = state.registers[GuestState::RSP]
                    .checked_add(extra)
                    .ok_or_else(|| {
                        CpuError::Host("ret imm16 stack adjustment overflows".to_owned())
                    })?;
            }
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
                    state.registers[GuestState::RAX] =
                        (state.registers[GuestState::RAX] as u32 as i32) as i64 as u64;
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
                    state.registers[GuestState::RDX] =
                        u64::from(if value < 0 { u32::MAX } else { 0 });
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
                    2 => u64::from(cursor.u16(memory)?),
                    4 => u64::from(cursor.u32(memory)?),
                    _ => cursor.u32(memory)? as i32 as i64 as u64,
                };
                write_operand(memory, decoded.operand, width, value, state, rex_present)?;
                state.rip = cursor.address;
            }
            0x00..=0x03
            | 0x08..=0x0b
            | 0x10..=0x13
            | 0x18..=0x1b
            | 0x20..=0x23
            | 0x28..=0x2b
            | 0x30..=0x33
            | 0x38..=0x3b => {
                let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                let operation = opcode >> 3;
                let width = if opcode & 1 == 0 { 1 } else { size };
                let (destination, source) = if opcode & 2 == 0 {
                    (decoded.operand, Operand::Register(decoded.reg))
                } else {
                    (Operand::Register(decoded.reg), decoded.operand)
                };
                let left = read_operand(memory, destination, width, state, rex_present)?;
                let right = read_operand(memory, source, width, state, rex_present)?;
                let result = alu(operation, left, right, width, state);
                if operation != 7 {
                    write_operand(memory, destination, width, result, state, rex_present)?;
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
                let left = read_operand(memory, Operand::Register(0), size, state, rex_present)?;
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
                        write_operand(memory, decoded.operand, width, result, state, rex_present)?;
                    }
                    3 => {
                        let result = alu(5, 0, value, width, state);
                        write_operand(memory, decoded.operand, width, result, state, rex_present)?;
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
                        write_operand(memory, decoded.operand, size, result, state, rex_present)?;
                        state.rip = cursor.address;
                    }
                    2 => {
                        let target =
                            read_operand(memory, decoded.operand, branch_size, state, rex_present)?;
                        push_u64(memory, state, cursor.address)?;
                        state.rip = target;
                    }
                    4 => {
                        state.rip =
                            read_operand(memory, decoded.operand, branch_size, state, rex_present)?;
                    }
                    6 => {
                        let value =
                            read_operand(memory, decoded.operand, branch_size, state, rex_present)?;
                        push_u64(memory, state, value)?;
                        state.rip = cursor.address;
                    }
                    _ => return Err(CpuError::Unsupported { rip: start, opcode }),
                }
            }
            0x0f => {
                let second = cursor.u8(memory)?;
                if lock_prefix && second != 0xb1 {
                    return Err(CpuError::Unsupported {
                        rip: start,
                        opcode: 0xf0,
                    });
                }
                // 66 and REP/F2/F3 change the meaning of most 0F forms. Only the verified SSE
                // encodings (which inspect the exact combination themselves) and the 66-prefixed
                // multi-byte NOP may carry them; every other form is rejected, not mis-decoded by
                // ignoring the prefix.
                let sse = matches!(
                    second,
                    0x10 | 0x11 | 0x28 | 0x29 | 0x57 | 0x58 | 0x2e | 0x2f | 0x6f | 0x7f | 0xef
                );
                if (repeat.is_some() || (operand_override && second != 0x1f)) && !sse {
                    return Err(CpuError::Unsupported {
                        rip: start,
                        opcode: second,
                    });
                }
                match second {
                    // CMPXCHG r/m32/64, r32/64. The lock form is the common spinlock primitive;
                    // the guard makes the read/compare/write one atomic step for guest threads.
                    0xb1 => {
                        let _atomic = state.lock_prefix.then(|| {
                            ATOMIC_GUEST_LOCK
                                .lock()
                                .unwrap_or_else(|poisoned| poisoned.into_inner())
                        });
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        if state.lock_prefix && matches!(decoded.operand, Operand::Register(_)) {
                            return Err(CpuError::Unsupported {
                                rip: start,
                                opcode: second,
                            });
                        }
                        let value =
                            read_operand(memory, decoded.operand, size, state, rex_present)?;
                        let accumulator = read_register(state, 0, size, rex_present);
                        // Compare flags, then write only on equality. Do not write RAX when the
                        // comparison succeeds: the source operand is independent of the accumulator.
                        let _ = alu(5, accumulator, value, size, state);
                        if accumulator == value {
                            let source = read_operand(
                                memory,
                                Operand::Register(decoded.reg),
                                size,
                                state,
                                rex_present,
                            )?;
                            write_operand(
                                memory,
                                decoded.operand,
                                size,
                                source,
                                state,
                                rex_present,
                            )?;
                        } else {
                            write_register(state, 0, size, value, rex_present);
                        }
                        state.rip = cursor.address;
                    }
                    // SSE/SSE2 forms verified against the Intel encoding tables. The prefix
                    // combinations that would name a packed-double or scalar-single form this
                    // subset does not implement are rejected, not executed as their packed
                    // single-precision lookalike.
                    0x10 | 0x11 | 0x28 | 0x29 | 0x57 | 0x58 | 0x2e | 0x2f | 0x6f | 0x7f | 0xef => {
                        execute_sse(
                            memory,
                            &mut cursor,
                            rex,
                            state,
                            second,
                            operand_override,
                            repeat,
                            start,
                        )?;
                    }
                    // CPUID leaf in EAX, subleaf in ECX.
                    0xa2 => {
                        if repeat.is_some() {
                            return Err(CpuError::Unsupported {
                                rip: start,
                                opcode: second,
                            });
                        }
                        execute_cpuid(state);
                        state.rip = cursor.address;
                    }
                    // RDTSC: EDX:EAX from the virtual, monotonic timestamp counter.
                    0x31 => {
                        if repeat.is_some() {
                            return Err(CpuError::Unsupported {
                                rip: start,
                                opcode: second,
                            });
                        }
                        let value = self.tsc.next();
                        state.registers[GuestState::RAX] = value & 0xffff_ffff;
                        state.registers[GuestState::RDX] = value >> 32;
                        state.rip = cursor.address;
                    }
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
                    // BT/BTS/BTR/BTC r/m32/64, imm8. Group 8 sub-opcodes 4..7. The immediate
                    // can address beyond one operand for a memory destination; that is part of
                    // the instruction, not a decoder error.
                    0xba => {
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        let operation = decoded.reg & 7;
                        if !(4..=7).contains(&operation) {
                            return Err(CpuError::Unsupported {
                                rip: start,
                                opcode: second,
                            });
                        }
                        let immediate = u64::from(cursor.u8(memory)?);
                        let bits = u64::from(bit_count(size));
                        let (operand, bit) = match decoded.operand {
                            Operand::Memory(address) => {
                                let word = immediate / bits;
                                let offset =
                                    word.checked_mul(u64::from(size)).ok_or_else(|| {
                                        CpuError::Host(format!(
                                            "bit test address overflows at 0x{address:x}"
                                        ))
                                    })?;
                                let address = address.checked_add(offset).ok_or_else(|| {
                                    CpuError::Host(format!(
                                        "bit test address overflows at 0x{address:x}"
                                    ))
                                })?;
                                (Operand::Memory(address), immediate % bits)
                            }
                            operand => (operand, immediate & (bits - 1)),
                        };
                        let value = read_operand(memory, operand, size, state, rex_present)?;
                        let mask = 1_u64 << bit;
                        state.rflags = (state.rflags & !flags::CF)
                            | if value & mask != 0 { flags::CF } else { 0 };
                        let updated = match operation {
                            5 => Some(value | mask),
                            6 => Some(value & !mask),
                            7 => Some(value ^ mask),
                            _ => None,
                        };
                        if let Some(updated) = updated {
                            write_operand(memory, operand, size, updated, state, rex_present)?;
                        }
                        state.rip = cursor.address;
                    }
                    // BT/BTS/BTR/BTC r/m32/64, r32/64. The index is in ModR/M.reg; the base is
                    // the r/m operand. A memory base is a bit string, so the index selects both a
                    // word and a bit within it.
                    0xa3 | 0xab | 0xb3 | 0xbb => {
                        if state.lock_prefix {
                            return Err(CpuError::Unsupported {
                                rip: start,
                                opcode: second,
                            });
                        }
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        let index = read_operand(
                            memory,
                            Operand::Register(decoded.reg),
                            size,
                            state,
                            rex_present,
                        )?;
                        let bits = u64::from(bit_count(size));
                        let (operand, bit) = match decoded.operand {
                            Operand::Memory(address) => {
                                let word = index / bits;
                                let offset =
                                    word.checked_mul(u64::from(size)).ok_or_else(|| {
                                        CpuError::Host(format!(
                                            "bit test address overflows at 0x{address:x}"
                                        ))
                                    })?;
                                let address = address.checked_add(offset).ok_or_else(|| {
                                    CpuError::Host(format!(
                                        "bit test address overflows at 0x{address:x}"
                                    ))
                                })?;
                                (Operand::Memory(address), index % bits)
                            }
                            operand => (operand, index & (bits - 1)),
                        };
                        let value = read_operand(memory, operand, size, state, rex_present)?;
                        let mask = 1_u64 << bit;
                        state.rflags = (state.rflags & !flags::CF)
                            | if value & mask != 0 { flags::CF } else { 0 };
                        let updated = match second {
                            0xab => Some(value | mask),
                            0xb3 => Some(value & !mask),
                            0xbb => Some(value ^ mask),
                            _ => None,
                        };
                        if let Some(updated) = updated {
                            write_operand(memory, operand, size, updated, state, rex_present)?;
                        }
                        state.rip = cursor.address;
                    }
                    // CMOVcc r32/64, r/m32/64. The source is read unconditionally, as the
                    // architecture does; the destination is written only when the condition holds.
                    0x40..=0x4f => {
                        if operand_override {
                            return Err(CpuError::Unsupported {
                                rip: start,
                                opcode: second,
                            });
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
                            return Err(CpuError::Unsupported {
                                rip: start,
                                opcode: second,
                            });
                        }
                        let decoded = decode_modrm(memory, &mut cursor, rex, state)?;
                        let value = u64::from(condition(second & 0x0f, state));
                        write_operand(memory, decoded.operand, 1, value, state, rex_present)?;
                        state.rip = cursor.address;
                    }
                    // SHLD/SHRD r/m32/64, r32/64, imm8 | CL.
                    0xa4 | 0xa5 | 0xac | 0xad => {
                        if operand_override {
                            return Err(CpuError::Unsupported {
                                rip: start,
                                opcode: second,
                            });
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
                        write_operand(memory, decoded.operand, size, result, state, rex_present)?;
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
    Misaligned { rip: u64, address: u64, needed: u64 },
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
            Self::Misaligned {
                rip,
                address,
                needed,
            } => write!(
                f,
                "aligned SSE access needs {needed} bytes at 0x{address:x} (instruction 0x{rip:x})"
            ),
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

    /// Every byte consumed by the decoder is instruction-stream data: the opcode, prefixes,
    /// ModR/M, SIB and displacement/immediate bytes. Fetching all of them prevents an instruction
    /// from starting in RX memory and continuing into a neighbouring data page.
    fn bytes<const N: usize>(&mut self, memory: &dyn Memory) -> Result<[u8; N], CpuError> {
        let mut buffer = [0_u8; N];
        memory.fetch(self.address, &mut buffer)?;
        self.address = self.address.wrapping_add(N as u64);
        Ok(buffer)
    }

    fn u8(&mut self, memory: &dyn Memory) -> Result<u8, CpuError> {
        Ok(self.bytes::<1>(memory)?[0])
    }

    fn u16(&mut self, memory: &dyn Memory) -> Result<u16, CpuError> {
        Ok(u16::from_le_bytes(self.bytes::<2>(memory)?))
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
    if state.active_segment == Some(0x65) {
        address = address.wrapping_add(state.gs_base);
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

/// The aligned SSE moves require the memory operand to be 16-byte aligned. A misaligned access
/// reports the exact guest address instead of silently degrading to the unaligned form.
fn aligned_address(address: u64, needed: u64, start: u64) -> Result<(), CpuError> {
    if address.is_multiple_of(needed) {
        Ok(())
    } else {
        Err(CpuError::Misaligned {
            rip: start,
            address,
            needed,
        })
    }
}

fn read_xmm_operand(
    memory: &dyn Memory,
    operand: Operand,
    state: &GuestState,
    aligned: bool,
    start: u64,
) -> Result<u128, CpuError> {
    match operand {
        Operand::Register(index) => Ok(state.xmm[usize::from(index & 15)]),
        Operand::Memory(address) => {
            if aligned {
                aligned_address(address, 16, start)?;
            }
            let mut bytes = [0_u8; 16];
            memory.read(address, &mut bytes)?;
            Ok(u128::from_le_bytes(bytes))
        }
    }
}

fn write_xmm_operand(
    memory: &mut dyn Memory,
    operand: Operand,
    state: &mut GuestState,
    aligned: bool,
    start: u64,
    value: u128,
) -> Result<(), CpuError> {
    match operand {
        Operand::Register(index) => {
            state.xmm[usize::from(index & 15)] = value;
            Ok(())
        }
        Operand::Memory(address) => {
            if aligned {
                aligned_address(address, 16, start)?;
            }
            memory.write(address, &value.to_le_bytes())
        }
    }
}

fn read_ymm_operand(
    memory: &dyn Memory,
    operand: Operand,
    state: &GuestState,
    aligned: bool,
    start: u64,
) -> Result<(u128, u128), CpuError> {
    match operand {
        Operand::Register(index) => {
            let index = usize::from(index & 15);
            Ok((state.xmm[index], state.ymm_high[index]))
        }
        Operand::Memory(address) => {
            if aligned {
                aligned_address(address, 32, start)?;
            }
            let mut bytes = [0_u8; 32];
            memory.read(address, &mut bytes)?;
            Ok((
                u128::from_le_bytes(bytes[..16].try_into().expect("low")),
                u128::from_le_bytes(bytes[16..].try_into().expect("high")),
            ))
        }
    }
}

fn write_ymm_operand(
    memory: &mut dyn Memory,
    operand: Operand,
    state: &mut GuestState,
    aligned: bool,
    start: u64,
    value: (u128, u128),
) -> Result<(), CpuError> {
    match operand {
        Operand::Register(index) => {
            let index = usize::from(index & 15);
            state.xmm[index] = value.0;
            state.ymm_high[index] = value.1;
            Ok(())
        }
        Operand::Memory(address) => {
            if aligned {
                aligned_address(address, 32, start)?;
            }
            let mut bytes = [0_u8; 32];
            bytes[..16].copy_from_slice(&value.0.to_le_bytes());
            bytes[16..].copy_from_slice(&value.1.to_le_bytes());
            memory.write(address, &bytes)
        }
    }
}

/// Executes one verified SSE/SSE2 instruction and advances RIP. `66` selects movdqa/pxor, `F3`
/// selects the unaligned movdqu forms, and without a prefix the same opcodes are
/// movups/movaps/xorps/allps. Forms such as movupd, addpd, movss and ucomisd are not implemented
/// and are reported rather than mistranslated.
#[allow(clippy::too_many_arguments)]
fn execute_sse(
    memory: &mut dyn Memory,
    cursor: &mut Cursor,
    rex: u8,
    state: &mut GuestState,
    second: u8,
    operand_override: bool,
    repeat: Option<u8>,
    start: u64,
) -> Result<(), CpuError> {
    let packed_integer = matches!(second, 0x6f | 0x7f | 0xef);
    let unaligned_move = repeat == Some(0xf3) && matches!(second, 0x6f | 0x7f);
    if (repeat.is_some() && !unaligned_move)
        || (!unaligned_move && packed_integer != operand_override)
    {
        return Err(CpuError::Unsupported {
            rip: start,
            opcode: second,
        });
    }
    let decoded = decode_modrm(memory, cursor, rex, state)?;
    let register = Operand::Register(decoded.reg);
    match second {
        0x10 | 0x28 => {
            let aligned = second == 0x28;
            let value = read_xmm_operand(memory, decoded.operand, state, aligned, start)?;
            write_xmm_operand(memory, register, state, false, start, value)?;
        }
        0x11 | 0x29 => {
            let aligned = second == 0x29;
            let value = state.xmm[usize::from(decoded.reg & 15)];
            write_xmm_operand(memory, decoded.operand, state, aligned, start, value)?;
        }
        0x6f => {
            let value = read_xmm_operand(memory, decoded.operand, state, !unaligned_move, start)?;
            write_xmm_operand(memory, register, state, false, start, value)?;
        }
        0x7f => {
            let value = state.xmm[usize::from(decoded.reg & 15)];
            write_xmm_operand(
                memory,
                decoded.operand,
                state,
                !unaligned_move,
                start,
                value,
            )?;
        }
        0x57 | 0xef => {
            let source = read_xmm_operand(memory, decoded.operand, state, false, start)?;
            state.xmm[usize::from(decoded.reg & 15)] ^= source;
        }
        0x58 => {
            let source = read_xmm_operand(memory, decoded.operand, state, false, start)?;
            let destination = state.xmm[usize::from(decoded.reg & 15)];
            let mut lanes = [0_u8; 16];
            for lane in 0..4 {
                let base = lane * 4;
                let left = f32::from_le_bytes(
                    destination.to_le_bytes()[base..base + 4]
                        .try_into()
                        .expect("lane"),
                );
                let right = f32::from_le_bytes(
                    source.to_le_bytes()[base..base + 4]
                        .try_into()
                        .expect("lane"),
                );
                lanes[base..base + 4].copy_from_slice(&(left + right).to_le_bytes());
            }
            state.xmm[usize::from(decoded.reg & 15)] = u128::from_le_bytes(lanes);
        }
        0x2e | 0x2f => {
            let left = f32::from_bits(state.xmm[usize::from(decoded.reg & 15)] as u32);
            let right = match decoded.operand {
                Operand::Register(index) => {
                    f32::from_bits(state.xmm[usize::from(index & 15)] as u32)
                }
                Operand::Memory(address) => {
                    let mut bytes = [0_u8; 4];
                    memory.read(address, &mut bytes)?;
                    f32::from_bits(u32::from_le_bytes(bytes))
                }
            };
            state.rflags &=
                !(flags::CF | flags::PF | flags::ZF | flags::OF | flags::SF | flags::AF);
            if left.is_nan() || right.is_nan() {
                state.rflags |= flags::CF | flags::PF | flags::ZF;
            } else if left < right {
                state.rflags |= flags::CF;
            } else if left == right {
                state.rflags |= flags::ZF;
            }
        }
        _ => {
            return Err(CpuError::Unsupported {
                rip: start,
                opcode: second,
            })
        }
    }
    state.rip = cursor.address;
    Ok(())
}

/// Executes the VEX-encoded 128-bit AVX forms used by static initializers. VEX.vvvv is the
/// three-operand source for logical/arithmetic forms. 256-bit forms are rejected because the
/// interpreter has no YMM state; truncating them to XMM would be silent miscompilation.
#[allow(clippy::too_many_arguments)]
fn execute_vex(
    memory: &mut dyn Memory,
    cursor: &mut Cursor,
    state: &mut GuestState,
    first: u8,
    start: u64,
    rex_present: bool,
    operand_override: bool,
    repeat: Option<u8>,
    lock_prefix: bool,
) -> Result<(), CpuError> {
    if rex_present || operand_override || repeat.is_some() || lock_prefix {
        return Err(CpuError::Unsupported {
            rip: start,
            opcode: first,
        });
    }
    let p1 = cursor.u8(memory)?;
    let (r, x, b, w, vvvv, l, pp, map) = if first == 0xc5 {
        (
            (p1 >> 7) & 1 == 0,
            false,
            false,
            false,
            (!(p1 >> 3)) & 0xf,
            (p1 >> 2) & 1,
            p1 & 3,
            1_u8,
        )
    } else {
        let p2 = cursor.u8(memory)?;
        (
            (p1 >> 7) & 1 == 0,
            (p1 >> 6) & 1 == 0,
            (p1 >> 5) & 1 == 0,
            (p2 >> 7) & 1 != 0,
            (!(p2 >> 3)) & 0xf,
            (p2 >> 2) & 1,
            p2 & 3,
            p1 & 0x1f,
        )
    };
    let second = cursor.u8(memory)?;
    if map != 1 || w {
        return Err(CpuError::Unsupported {
            rip: start,
            opcode: second,
        });
    }
    // VZEROUPPER / VZEROALL have no ModR/M byte. They are the only VEX instructions that do not.
    if second == 0x77 && pp == 0 {
        if l == 0 {
            state.ymm_high = [0; 16];
        } else {
            state.xmm = [0; 16];
            state.ymm_high = [0; 16];
        }
        return Ok(());
    }
    let rex = (if r { 0x04 } else { 0 }) | (if x { 0x02 } else { 0 }) | (if b { 0x01 } else { 0 });
    let decoded = decode_modrm(memory, cursor, rex, state)?;
    let register = Operand::Register(decoded.reg);
    let source1 = usize::from(vvvv & 15);
    if l != 0 {
        match (second, pp) {
            (0x10, 0) | (0x28, 0) => {
                let aligned = second == 0x28;
                let (low, high) = read_ymm_operand(memory, decoded.operand, state, aligned, start)?;
                state.xmm[usize::from(decoded.reg & 15)] = low;
                state.ymm_high[usize::from(decoded.reg & 15)] = high;
            }
            (0x11, 0) | (0x29, 0) => {
                let aligned = second == 0x29;
                let value = (
                    state.xmm[usize::from(decoded.reg & 15)],
                    state.ymm_high[usize::from(decoded.reg & 15)],
                );
                write_ymm_operand(memory, decoded.operand, state, aligned, start, value)?;
            }
            (0x6f, 1) | (0x6f, 2) => {
                let aligned = pp == 1;
                let (low, high) = read_ymm_operand(memory, decoded.operand, state, aligned, start)?;
                state.xmm[usize::from(decoded.reg & 15)] = low;
                state.ymm_high[usize::from(decoded.reg & 15)] = high;
            }
            (0x7f, 1) | (0x7f, 2) => {
                let aligned = pp == 1;
                let value = (
                    state.xmm[usize::from(decoded.reg & 15)],
                    state.ymm_high[usize::from(decoded.reg & 15)],
                );
                write_ymm_operand(memory, decoded.operand, state, aligned, start, value)?;
            }
            (0x57, 0) | (0x57, 1) | (0xef, 1) => {
                let (low, high) = read_ymm_operand(memory, decoded.operand, state, false, start)?;
                let index = usize::from(decoded.reg & 15);
                state.xmm[index] = state.xmm[source1] ^ low;
                state.ymm_high[index] = state.ymm_high[source1] ^ high;
            }
            (0x58, 0) => {
                let (low, high) = read_ymm_operand(memory, decoded.operand, state, false, start)?;
                let left_low = state.xmm[source1];
                let left_high = state.ymm_high[source1];
                let mut lanes = [0_u8; 32];
                for (half, (left, right)) in
                    [(left_low, low), (left_high, high)].into_iter().enumerate()
                {
                    for lane in 0..4 {
                        let base = half * 16 + lane * 4;
                        let a = f32::from_le_bytes(
                            left.to_le_bytes()[lane * 4..lane * 4 + 4]
                                .try_into()
                                .expect("lane"),
                        );
                        let b = f32::from_le_bytes(
                            right.to_le_bytes()[lane * 4..lane * 4 + 4]
                                .try_into()
                                .expect("lane"),
                        );
                        lanes[base..base + 4].copy_from_slice(&(a + b).to_le_bytes());
                    }
                }
                let index = usize::from(decoded.reg & 15);
                state.xmm[index] = u128::from_le_bytes(lanes[..16].try_into().expect("low"));
                state.ymm_high[index] = u128::from_le_bytes(lanes[16..].try_into().expect("high"));
            }
            _ => {
                return Err(CpuError::Unsupported {
                    rip: start,
                    opcode: second,
                })
            }
        }
        return Ok(());
    }
    match (second, pp) {
        // vmovaps / vmovups
        (0x28, 0) => {
            let value = read_xmm_operand(memory, decoded.operand, state, true, start)?;
            write_xmm_operand(memory, register, state, false, start, value)?;
            state.ymm_high[usize::from(decoded.reg & 15)] = 0;
        }
        (0x29, 0) => {
            let value = state.xmm[usize::from(decoded.reg & 15)];
            write_xmm_operand(memory, decoded.operand, state, true, start, value)?;
        }
        (0x10, 0) => {
            let value = read_xmm_operand(memory, decoded.operand, state, false, start)?;
            write_xmm_operand(memory, register, state, false, start, value)?;
            state.ymm_high[usize::from(decoded.reg & 15)] = 0;
        }
        (0x11, 0) => {
            let value = state.xmm[usize::from(decoded.reg & 15)];
            write_xmm_operand(memory, decoded.operand, state, false, start, value)?;
        }
        // vmovdqa / vmovdqu
        (0x6f, 1) | (0x6f, 2) => {
            let aligned = pp == 1;
            let value = read_xmm_operand(memory, decoded.operand, state, aligned, start)?;
            write_xmm_operand(memory, register, state, false, start, value)?;
            state.ymm_high[usize::from(decoded.reg & 15)] = 0;
        }
        (0x7f, 1) | (0x7f, 2) => {
            let aligned = pp == 1;
            let value = state.xmm[usize::from(decoded.reg & 15)];
            write_xmm_operand(memory, decoded.operand, state, aligned, start, value)?;
        }
        // vxorps / vxorpd / vpxor: bitwise, so the same implementation is exact for all three.
        (0x57, 0) | (0x57, 1) | (0xef, 1) => {
            let source2 = read_xmm_operand(memory, decoded.operand, state, false, start)?;
            let index = usize::from(decoded.reg & 15);
            state.xmm[index] = state.xmm[source1] ^ source2;
            state.ymm_high[index] = 0;
        }
        (0x58, 0) => {
            let source2 = read_xmm_operand(memory, decoded.operand, state, false, start)?;
            let left = state.xmm[source1];
            let mut lanes = [0_u8; 16];
            for lane in 0..4 {
                let base = lane * 4;
                let a = f32::from_le_bytes(
                    left.to_le_bytes()[base..base + 4].try_into().expect("lane"),
                );
                let b = f32::from_le_bytes(
                    source2.to_le_bytes()[base..base + 4]
                        .try_into()
                        .expect("lane"),
                );
                lanes[base..base + 4].copy_from_slice(&(a + b).to_le_bytes());
            }
            state.xmm[usize::from(decoded.reg & 15)] = u128::from_le_bytes(lanes);
            state.ymm_high[usize::from(decoded.reg & 15)] = 0;
        }
        _ => {
            return Err(CpuError::Unsupported {
                rip: start,
                opcode: second,
            })
        }
    }
    Ok(())
}

/// CPUID leaves implemented by the virtual x86-64 CPU. Only features the interpreter actually
/// executes are advertised; AVX, SSE3+, x87 and the other unimplemented extensions are absent.
fn execute_cpuid(state: &mut GuestState) {
    let leaf = state.registers[GuestState::RAX] as u32;
    let subleaf = state.registers[GuestState::RCX] as u32;
    let (eax, ebx, ecx, edx) = match leaf {
        0 => {
            let vendor = *b"ElvoraVCPU\0\0";
            (
                1,
                u32::from_le_bytes(vendor[0..4].try_into().expect("vendor")),
                u32::from_le_bytes(vendor[8..12].try_into().expect("vendor")),
                u32::from_le_bytes(vendor[4..8].try_into().expect("vendor")),
            )
        }
        1 => {
            let features: u32 = (1 << 4) | (1 << 8) | (1 << 15) | (1 << 25) | (1 << 26);
            (0x0000_06f1_u32, 0, 0, features)
        }
        0x8000_0000 => (0x8000_0001, 0, 0, 0),
        0x8000_0001 => (0, 0, 0, 1_u32 << 29),
        _ => (0, 0, 0, 0),
    };
    let _ = subleaf;
    state.registers[GuestState::RAX] = u64::from(eax);
    state.registers[3] = u64::from(ebx);
    state.registers[GuestState::RCX] = u64::from(ecx);
    state.registers[GuestState::RDX] = u64::from(edx);
}

/// The largest REP count the interpreter expands in one step, so a bad RCX cannot hang the host.
const MAX_REPETITIONS: u64 = 1_000_000;

/// Executes MOVS/STOS/LODS/CMPS/SCAS with an optional REP/REPE/REPNE prefix and the direction
/// flag. Segment and address-size overrides are rejected because this subset has no segment
/// model and 32-bit addressing would silently change which memory the guest named.
#[allow(clippy::too_many_arguments)]
fn execute_string(
    memory: &mut dyn Memory,
    cursor: &mut Cursor,
    state: &mut GuestState,
    opcode: u8,
    rex: u8,
    operand_override: bool,
    repeat: Option<u8>,
    segment_override: bool,
    address_override: bool,
    start: u64,
) -> Result<(), CpuError> {
    if segment_override || address_override {
        return Err(CpuError::Unsupported { rip: start, opcode });
    }
    let byte = matches!(opcode, 0xa4 | 0xa6 | 0xaa | 0xac | 0xae);
    let width: u8 = if byte {
        1
    } else if rex & 0x08 != 0 {
        8
    } else if operand_override {
        2
    } else {
        4
    };
    let repeats = repeat.is_some();
    if repeats && state.registers[GuestState::RCX] > MAX_REPETITIONS {
        return Err(CpuError::InstructionLimit(MAX_REPETITIONS));
    }
    let delta = if state.flag(flags::DF) {
        -(i64::from(width))
    } else {
        i64::from(width)
    };
    loop {
        if repeats && state.registers[GuestState::RCX] == 0 {
            break;
        }
        let rsi = state.registers[GuestState::RSI];
        let rdi = state.registers[GuestState::RDI];
        match opcode {
            0xa4 | 0xa5 => {
                let value = read_value(memory, rsi, width)?;
                write_value(memory, rdi, width, value)?;
                state.registers[GuestState::RSI] = rsi.wrapping_add(delta as u64);
                state.registers[GuestState::RDI] = rdi.wrapping_add(delta as u64);
            }
            0xaa | 0xab => {
                let value = read_register(state, GuestState::RAX as u8, width, true);
                write_value(memory, rdi, width, value)?;
                state.registers[GuestState::RDI] = rdi.wrapping_add(delta as u64);
            }
            0xac | 0xad => {
                let value = read_value(memory, rsi, width)?;
                write_register(state, GuestState::RAX as u8, width, value, true);
                state.registers[GuestState::RSI] = rsi.wrapping_add(delta as u64);
            }
            0xa6 | 0xa7 => {
                let left = read_value(memory, rsi, width)?;
                let right = read_value(memory, rdi, width)?;
                let _ = alu(5, left, right, width, state);
                state.registers[GuestState::RSI] = rsi.wrapping_add(delta as u64);
                state.registers[GuestState::RDI] = rdi.wrapping_add(delta as u64);
            }
            0xae | 0xaf => {
                let left = read_register(state, GuestState::RAX as u8, width, true);
                let right = read_value(memory, rdi, width)?;
                let _ = alu(5, left, right, width, state);
                state.registers[GuestState::RDI] = rdi.wrapping_add(delta as u64);
            }
            _ => return Err(CpuError::Unsupported { rip: start, opcode }),
        }
        if repeats {
            state.registers[GuestState::RCX] = state.registers[GuestState::RCX].wrapping_sub(1);
            let repeat_while_equal = repeat == Some(0xf3);
            let repeat_while_not_equal = repeat == Some(0xf2);
            if matches!(opcode, 0xa6 | 0xa7 | 0xae | 0xaf)
                && ((repeat_while_equal && !state.flag(flags::ZF))
                    || (repeat_while_not_equal && state.flag(flags::ZF)))
            {
                break;
            }
        } else {
            break;
        }
    }
    state.rip = cursor.address;
    Ok(())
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
        return Err(CpuError::Unsupported { rip, opcode: 0xf7 });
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
        return Err(CpuError::Unsupported { rip, opcode: 0xf7 });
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
        // Data addresses are guest virtual addresses in the one segment, whose file offset is
        // 0x100 and whose virtual address is 0x1000.
        for (address, value) in data {
            // Data above 0x1000 is addressed in the mapped segment; low addresses are raw file
            // offsets used by the import-dispatch fixtures.
            let offset = if *address >= 0x1000 {
                0x100 + (*address - 0x1000)
            } else {
                *address
            };
            put(&mut bytes, offset, &value.to_le_bytes());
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

    fn try_run_image(
        code: &[u8],
        data: &[(usize, u64)],
    ) -> Result<(RunResult, arcane_loader::LoadedImage), CpuError> {
        let mut image = arcane_loader::load(&synthetic(code, data)).expect("load");
        let result = Interpreter::new().run(&mut image)?;
        Ok((result, image))
    }

    fn run_image(code: &[u8], data: &[(usize, u64)]) -> (RunResult, arcane_loader::LoadedImage) {
        try_run_image(code, data).expect("run")
    }

    fn float_bits(value: f32) -> u64 {
        u64::from(value.to_bits())
    }

    fn pair(low: f32, high: f32) -> u64 {
        (float_bits(high) << 32) | float_bits(low)
    }

    #[test]
    fn executes_mov_imm32_and_hlt() {
        let result = run(&[0x90, 0xb8, 42, 0, 0, 0, 0xf4], &[]);
        assert_eq!(result.state.rax(), 42);
        assert_eq!(result.instructions, 3);
        assert_eq!(result.state.rip, 0x1006);
    }

    #[test]
    fn ret_imm16_pops_the_return_and_adjusts_the_stack() {
        // mov rax, 0x1100; push rax; ret 8; then hlt at 0x1100.
        let code = [
            0x48, 0xb8, 0x00, 0x11, 0, 0, 0, 0, 0, 0, 0x50, 0xc2, 0x08, 0x00,
        ];
        let mut image = arcane_loader::load(&synthetic(&code, &[(0x1100, 0xf4)])).expect("load");
        let result = Interpreter::new()
            .with_stack_top(0x1180)
            .run(&mut image)
            .expect("run");
        assert_eq!(result.state.rip, 0x1100);
        assert_eq!(result.state.rsp(), 0x1188);
    }

    #[test]
    fn byte_alu_operations_keep_the_upper_register_bits() {
        // mov rdi, 0x1234; xor dil, dil; mov rax, rdi; hlt
        let code = [
            0x48, 0xbf, 0x34, 0x12, 0, 0, 0, 0, 0, 0, 0x40, 0x32, 0xff, 0x48, 0x89, 0xf8, 0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 0x1200);
    }

    #[test]
    fn gs_segment_reads_the_supplied_teb_base() {
        // mov rax, gs:[0x30]; hlt -- the TEB self pointer at offset 0x30.
        let code = [0x65, 0x48, 0x8b, 0x04, 0x25, 0x30, 0, 0, 0, 0xf4];
        let mut image = arcane_loader::load(&synthetic(&code, &[(0x1030, 0x1234)])).expect("load");
        let mut interpreter = Interpreter::new().with_gs_base(0x1000);
        let result = interpreter.run(&mut image).expect("run");
        assert_eq!(result.state.rax(), 0x1234);
    }

    #[test]
    fn lock_cmpxchg_updates_only_on_equality() {
        // mov rax, 1; mov rcx, 2; mov rdx, 0x1100; lock cmpxchg [rdx], rcx;
        // mov rax, [rdx]; hlt
        let mut code = vec![
            0x48, 0xb8, 1, 0, 0, 0, 0, 0, 0, 0, 0x48, 0xb9, 2, 0, 0, 0, 0, 0, 0, 0, 0x48, 0xba, 0,
            0x11, 0, 0, 0, 0, 0, 0, 0, 0xf0, 0x48, 0x0f, 0xb1, 0x0a, 0x48, 0x8b, 0x02, 0xf4,
        ];
        let result = run(&code, &[(0x1100, 1)]);
        assert_eq!(result.state.rax(), 2);
        assert!(result.state.flag(flags::ZF));

        // The same sequence with a mismatched accumulator leaves memory unchanged and loads it
        // back into RAX.
        code[2] = 3;
        let result = run(&code, &[(0x1100, 1)]);
        assert_eq!(result.state.rax(), 1);
        assert!(!result.state.flag(flags::ZF));
    }

    #[test]
    fn bit_tests_read_and_modify_registers_and_set_carry() {
        // mov rax, 8; bt rax, 3; setc cl; movzx eax, cl; hlt
        let code = [
            0x48, 0xb8, 8, 0, 0, 0, 0, 0, 0, 0, 0x48, 0x0f, 0xba, 0xe0, 3, 0x0f, 0x92, 0xc1, 0x0f,
            0xb6, 0xc1, 0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 1);
        // bts rax, 4
        assert_eq!(
            run(&[0x48, 0x0f, 0xba, 0xe8, 4, 0xf4], &[]).state.rax(),
            0x10
        );
        // btr rax, 0 after setting it
        assert_eq!(
            run(
                &[0x48, 0xb8, 1, 0, 0, 0, 0, 0, 0, 0, 0x48, 0x0f, 0xba, 0xf0, 0, 0xf4],
                &[]
            )
            .state
            .rax(),
            0
        );
        // btc rax, 1
        assert_eq!(
            run(
                &[0x48, 0xb8, 2, 0, 0, 0, 0, 0, 0, 0, 0x48, 0x0f, 0xba, 0xf8, 1, 0xf4],
                &[]
            )
            .state
            .rax(),
            0
        );
    }

    #[test]
    fn bit_tests_address_beyond_one_memory_word() {
        // mov rax, 0x1100; bt qword ptr [rax], 70; setc cl; movzx eax, cl; hlt
        let code = [
            0x48, 0xb8, 0, 0x11, 0, 0, 0, 0, 0, 0, 0x48, 0x0f, 0xba, 0x20, 70, 0x0f, 0x92, 0xc1,
            0x0f, 0xb6, 0xc1, 0xf4,
        ];
        assert_eq!(run(&code, &[(0x1100, 0), (0x1108, 0x40)]).state.rax(), 1);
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
        let code = [0xb8, 5, 0, 0, 0, 0x83, 0xc0, 7, 0x83, 0xf8, 12, 0xf4];
        let result = run(&code, &[]);
        assert_eq!(result.state.rax(), 12);
        assert!(result.state.flag(flags::ZF), "cmp equal must set ZF");
        assert!(!result.state.flag(flags::CF));
    }

    #[test]
    fn branches_on_comparison() {
        // mov eax, 3; cmp eax, 3; jne +5; mov eax, 1; hlt
        // The values are equal, so `jne` falls through into `mov eax, 1`.
        let code = [
            0xb8, 3, 0, 0, 0, 0x83, 0xf8, 3, 0x75, 0x05, 0xb8, 1, 0, 0, 0, 0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 1);

        // The same shape with `je` skips the overwrite and halts with the compared value.
        let code = [
            0xb8, 3, 0, 0, 0, 0x83, 0xf8, 3, 0x74, 0x05, 0xb8, 1, 0, 0, 0, 0xf4,
        ];
        assert_eq!(run(&code, &[]).state.rax(), 3);
    }

    #[test]
    fn runs_a_counted_loop_over_memory() {
        // xor ecx, ecx; mov dword [0x1200], 0; loop: add dword [0x1200], 2; inc ecx;
        // cmp ecx, 3; jne loop; mov eax, [0x1200]; hlt
        let code = [
            0x31, 0xc9, // xor ecx, ecx
            0xc7, 0x04, 0x25, 0x00, 0x12, 0x00, 0x00, 0x00, 0x00, 0x00,
            0x00, // mov dword [0x1200], 0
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

    #[test]
    fn sse_loads_adds_and_stores_sixteen_byte_vectors() {
        // movaps xmm0, [rip+0xf9]; addps xmm0, [rip+0x102];
        // movaps [rip+0x10b], xmm0; mov rax, [rip+0x104]; hlt
        let code = [
            0x0f, 0x28, 0x05, 0xf9, 0x00, 0x00, 0x00, 0x0f, 0x58, 0x05, 0x02, 0x01, 0x00, 0x00,
            0x0f, 0x29, 0x05, 0x0b, 0x01, 0x00, 0x00, 0x48, 0x8b, 0x05, 0x04, 0x01, 0x00, 0x00,
            0xf4,
        ];
        let data = [
            (0x1100, pair(1.5, 2.5)),
            (0x1108, pair(3.5, 4.5)),
            (0x1110, pair(10.0, 20.0)),
            (0x1118, pair(30.0, 40.0)),
        ];
        let (run, _image) = run_image(&code, &data);
        let low = f32::from_bits(run.state.rax() as u32);
        let high = f32::from_bits((run.state.rax() >> 32) as u32);
        assert_eq!((low, high), (11.5, 22.5));
    }

    #[test]
    fn pxor_zeroes_a_vector_and_movdqa_round_trips_it() {
        // movdqa xmm0, [rip+0xf9]; pxor xmm0, xmm0; movdqa [rip+0x10c], xmm0;
        // mov rax, [rip+0x105]; hlt
        let code = [
            0x66, 0x0f, 0x6f, 0x05, 0xf8, 0x00, 0x00, 0x00, 0x66, 0x0f, 0xef, 0xc0, 0x66, 0x0f,
            0x7f, 0x05, 0x0c, 0x01, 0x00, 0x00, 0x48, 0x8b, 0x05, 0x05, 0x01, 0x00, 0x00, 0xf4,
        ];
        let data = [(0x1100, u64::MAX), (0x1108, u64::MAX)];
        let result = run(&code, &data);
        assert_eq!(result.state.rax(), 0);
    }

    #[test]
    fn a_misaligned_movaps_is_an_explicit_fault() {
        // movaps xmm0, [rip+0xfd] -- 0x1104 is not 16-byte aligned.
        let code = [0x0f, 0x28, 0x05, 0xfd, 0x00, 0x00, 0x00, 0xf4];
        let error = try_run(&code, &[]).unwrap_err();
        assert_eq!(
            error,
            CpuError::Misaligned {
                rip: 0x1000,
                address: 0x1104,
                needed: 16,
            }
        );
        assert!(error.to_string().contains("0x1104"), "{error}");
    }

    #[test]
    fn movdqu_accepts_unaligned_memory_but_movdqa_does_not() {
        // mov rdx, 0x1101; movdqu xmm0, [rdx]; movdqu [rdx], xmm0; hlt
        let movdqu = [
            0x48, 0xba, 0x01, 0x11, 0, 0, 0, 0, 0, 0, 0xf3, 0x0f, 0x6f, 0x02, 0xf3, 0x0f, 0x7f,
            0x02, 0xf4,
        ];
        assert!(try_run(&movdqu, &[]).is_ok());
        // The aligned movdqa form has the same address and must fault with the exact address.
        let movdqa = [
            0x48, 0xba, 0x01, 0x11, 0, 0, 0, 0, 0, 0, 0x66, 0x0f, 0x6f, 0x02, 0xf4,
        ];
        assert!(matches!(
            try_run(&movdqa, &[]),
            Err(CpuError::Misaligned { .. })
        ));
    }

    #[test]
    fn ucomiss_sets_the_unordered_comparison_flags() {
        // movaps xmm0, [rip+0xf9]; movaps xmm1, [rip+0x102];
        // ucomiss xmm0, xmm1; setb al; movzx eax, al; hlt
        let code = [
            0x0f, 0x28, 0x05, 0xf9, 0x00, 0x00, 0x00, 0x0f, 0x28, 0x0d, 0x02, 0x01, 0x00, 0x00,
            0x0f, 0x2e, 0xc1, 0x0f, 0x92, 0xc0, 0x0f, 0xb6, 0xc0, 0xf4,
        ];
        let data = [(0x1100, float_bits(1.0)), (0x1110, float_bits(2.0))];
        assert_eq!(run(&code, &data).state.rax(), 1);
        // Equal operands set ZF and clear CF: sete al -> 1, setb al -> 0.
        let data = [(0x1100, float_bits(2.0)), (0x1110, float_bits(2.0))];
        let code = [
            0x0f, 0x28, 0x05, 0xf9, 0x00, 0x00, 0x00, 0x0f, 0x28, 0x0d, 0x02, 0x01, 0x00, 0x00,
            0x0f, 0x2e, 0xc1, 0x0f, 0x94, 0xc0, 0x0f, 0xb6, 0xc0, 0xf4,
        ];
        assert_eq!(run(&code, &data).state.rax(), 1);
    }

    #[test]
    fn cpuid_reports_the_virtual_vendor_and_only_implemented_features() {
        // mov eax, 0; cpuid; hlt
        let result = run(&[0xb8, 0, 0, 0, 0, 0x0f, 0xa2, 0xf4], &[]);
        assert_eq!(result.state.rax(), 1, "maximum basic leaf");
        assert_eq!(
            result.state.registers[3] as u32,
            u32::from_le_bytes(*b"Elvo")
        );
        assert_eq!(
            result.state.registers[GuestState::RDX] as u32,
            u32::from_le_bytes(*b"raVC")
        );
        assert_eq!(
            result.state.registers[GuestState::RCX] as u32,
            u32::from_le_bytes(*b"PU\0\0")
        );

        // mov eax, 1; cpuid; hlt
        let result = run(&[0xb8, 1, 0, 0, 0, 0x0f, 0xa2, 0xf4], &[]);
        let features = result.state.registers[GuestState::RDX] as u32;
        assert_ne!(features & (1 << 4), 0, "TSC");
        assert_ne!(features & (1 << 25), 0, "SSE");
        assert_ne!(features & (1 << 26), 0, "SSE2");
        assert_eq!(features & (1 << 28), 0, "AVX is not implemented");
        assert_eq!(features & (1 << 0), 0, "x87 is not implemented");

        // mov eax, 0x80000000; cpuid; hlt
        let result = run(&[0xb8, 0, 0, 0, 0x80, 0x0f, 0xa2, 0xf4], &[]);
        assert_eq!(result.state.rax(), 0x8000_0001);
    }

    #[test]
    fn rdtsc_is_monotonic_and_returns_edx_eax() {
        // rdtsc; mov rcx, rax; rdtsc; hlt
        let code = [0x0f, 0x31, 0x48, 0x89, 0xc1, 0x0f, 0x31, 0xf4];
        let result = run(&code, &[]);
        assert!(
            result.state.rax() > result.state.registers[GuestState::RCX],
            "the second sample is later"
        );
        assert_eq!(
            result.state.registers[GuestState::RDX],
            0,
            "the counter is small"
        );
    }

    #[test]
    fn rep_movsb_copies_rcx_bytes_and_advances_both_indices() {
        // mov rsi, 0x1100; mov rdi, 0x1140; mov ecx, 4; rep movsb; hlt
        let mut code = vec![0x48, 0xbe];
        code.extend_from_slice(&0x1100_u64.to_le_bytes());
        code.extend_from_slice(&[0x48, 0xbf]);
        code.extend_from_slice(&0x1140_u64.to_le_bytes());
        code.extend_from_slice(&[0xb9, 4, 0, 0, 0, 0xf3, 0xa4, 0xf4]);
        let (result, image) = run_image(&code, &[(0x1100, 0x4443_4241)]);
        assert_eq!(image.arena.read(0x1140, 4).expect("copy"), b"ABCD");
        assert_eq!(result.state.registers[GuestState::RSI], 0x1104);
        assert_eq!(result.state.registers[GuestState::RDI], 0x1144);
        assert_eq!(result.state.registers[GuestState::RCX], 0);
    }

    #[test]
    fn std_makes_stosb_walk_backwards_and_cld_restores_it() {
        // mov rdi, 0x1143; mov al, 0x5a; mov ecx, 3; std; rep stosb; cld; hlt
        let mut code = vec![0x48, 0xbf];
        code.extend_from_slice(&0x1143_u64.to_le_bytes());
        code.extend_from_slice(&[0xb0, 0x5a, 0xb9, 3, 0, 0, 0, 0xfd, 0xf3, 0xaa, 0xfc, 0xf4]);
        let (result, image) = run_image(&code, &[]);
        assert_eq!(image.arena.read(0x1141, 3).expect("stos"), &[0x5a; 3]);
        assert_eq!(result.state.registers[GuestState::RDI], 0x1140);
        assert!(
            !result.state.flag(flags::DF),
            "cld cleared the direction flag"
        );
    }

    #[test]
    fn repe_cmpsb_stops_at_the_first_mismatch() {
        // mov rsi, 0x1100; mov rdi, 0x1140; mov ecx, 6; repe cmpsb; hlt
        let mut code = vec![0x48, 0xbe];
        code.extend_from_slice(&0x1100_u64.to_le_bytes());
        code.extend_from_slice(&[0x48, 0xbf]);
        code.extend_from_slice(&0x1140_u64.to_le_bytes());
        code.extend_from_slice(&[0xb9, 6, 0, 0, 0, 0xf3, 0xa6, 0xf4]);
        // Source: AAAAAAAA. Destination: AAABAAAA -> fourth byte differs.
        let data = [
            (0x1100, 0x4141_4141_4141_4141),
            (0x1140, 0x4141_4141_4241_4141),
        ];
        let result = run(&code, &data);
        assert_eq!(result.state.registers[GuestState::RCX], 2);
        assert!(!result.state.flag(flags::ZF));
    }

    #[test]
    fn segment_address_and_lock_prefixes_are_rejected_not_ignored() {
        // fs mov rax, [0x2000] -- the interpreter has no segment model.
        let error = try_run(
            &[0x64, 0x48, 0x8b, 0x04, 0x25, 0x00, 0x20, 0x00, 0x00, 0xf4],
            &[],
        )
        .unwrap_err();
        assert_eq!(
            error,
            CpuError::Unsupported {
                rip: 0x1000,
                opcode: 0x64
            }
        );
        // mov eax, [eax] with a 32-bit address-size override.
        let error = try_run(&[0x67, 0x8b, 0x00, 0xf4], &[]).unwrap_err();
        assert!(matches!(error, CpuError::Unsupported { opcode: 0x67, .. }));
        // lock add qword ptr [0x2000], 0 -- accepted without atomicity would be a false claim.
        let error = try_run(
            &[
                0xf0, 0x48, 0x83, 0x04, 0x25, 0x00, 0x20, 0x00, 0x00, 0x00, 0xf4,
            ],
            &[],
        )
        .unwrap_err();
        assert!(matches!(error, CpuError::Unsupported { opcode: 0xf0, .. }));
    }

    #[test]
    fn unsupported_sse_and_vector_forms_name_the_rejected_encoding() {
        // UD2: 0f 0b
        let error = try_run(&[0x0f, 0x0b], &[]).unwrap_err();
        assert_eq!(
            error,
            CpuError::Unsupported {
                rip: 0x1000,
                opcode: 0x0b
            }
        );
        assert!(error.to_string().contains("0x0b"), "{error}");
        // movss xmm0, xmm1 is F3 0F 10 C1; this subset implements only movups.
        let error = try_run(&[0xf3, 0x0f, 0x10, 0xc1], &[]).unwrap_err();
        assert_eq!(
            error,
            CpuError::Unsupported {
                rip: 0x1000,
                opcode: 0x10
            }
        );
        // 66 0F B6 would be movzx r16, r/m8; the 16-bit destination is not implemented.
        let error = try_run(&[0x66, 0x0f, 0xb6, 0xc0], &[]).unwrap_err();
        assert!(matches!(error, CpuError::Unsupported { opcode: 0xb6, .. }));
        // F3 0F B6 is not a valid alternative spelling of movzx.
        let error = try_run(&[0xf3, 0x0f, 0xb6, 0xc0], &[]).unwrap_err();
        assert!(matches!(error, CpuError::Unsupported { opcode: 0xb6, .. }));
        // movapd xmm0, xmm1 is 66 0F 28 C1; only packed-single is implemented.
        let error = try_run(&[0x66, 0x0f, 0x28, 0xc1], &[]).unwrap_err();
        assert_eq!(
            error,
            CpuError::Unsupported {
                rip: 0x1000,
                opcode: 0x28
            }
        );
        // VEX-encoded 128-bit AVX is decoded explicitly; a 256-bit form must still be refused.
        let result = try_run(&[0xc5, 0xf8, 0x57, 0xc0, 0xf4], &[]).expect("vxorps");
        assert_eq!(result.state.xmm[0], 0);
        let error = try_run(&[0xc5, 0xfc, 0x59, 0xc0, 0xf4], &[]).unwrap_err();
        assert!(matches!(error, CpuError::Unsupported { opcode: 0x59, .. }));
    }
}

//! Minimal portable Windows minidump (MDMP) template builder.
//!
//! Unix native signal handlers cannot allocate while handling a fatal signal.
//! `build_template` does all allocation at install time: it lays out the
//! header, stream directory, system info, one thread entry, the module list,
//! an exception stream placeholder, a context slot and one reserved
//! stack-memory range. The signal handler then overwrites only the exception
//! stream, the thread id, the register context and (where the platform can
//! read it safely) the stack memory range and its MemoryListStream count with
//! `pwrite` before renaming the file into place. Without stack capture the
//! MemoryListStream count stays 0.
//!
//! The format is the normal MDMP stream layout, so `--crash-summary` and
//! external minidump readers can inspect Unix crash dumps the same way as the
//! Windows ones.

pub const X64_CONTEXT_SIZE: usize = 0x4d0;
pub const ARM64_CONTEXT_SIZE: usize = 0x390;
pub const EXCEPTION_STREAM_SIZE: usize = 168;
pub const THREAD_LIST_SIZE: usize = 4 + 48;
pub const MEMORY_DESCRIPTOR_SIZE: usize = 16;
pub const MEMORY_LIST_SIZE: usize = 4 + MEMORY_DESCRIPTOR_SIZE;
/// Reserved stack snapshot range in the pre-built dump template.
pub const STACK_MEMORY_BYTES: usize = 64 * 1024;
const SYSTEM_INFO_SIZE: usize = 56;
const MODULE_ENTRY_SIZE: usize = 108;
const HEADER_SIZE: usize = 32;
const DIRECTORY_ENTRY_SIZE: usize = 12;
const STREAM_COUNT: usize = 5;
const STREAM_THREAD_LIST: u32 = 3;
const STREAM_MODULE_LIST: u32 = 4;
const STREAM_MEMORY_LIST: u32 = 5;
const STREAM_EXCEPTION: u32 = 6;
const STREAM_SYSTEM_INFO: u32 = 7;
const MDMP_SIGNATURE: u32 = 0x504d_444d;
const MINIDUMP_VERSION: u32 = 0xa793;
const MODULE_NAME_CHARS: usize = 512;
const CONTEXT_AMD64_FULL: u32 = 0x0010_000b;
const CONTEXT_ARM64_FULL: u32 = 0x0040_0007;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Architecture {
    X64,
    Arm64,
    Other,
}

impl Architecture {
    pub fn processor_architecture(self) -> u16 {
        match self {
            Self::X64 => 9,
            Self::Arm64 => 12,
            Self::Other => 0,
        }
    }

    pub fn context_size(self) -> u32 {
        match self {
            Self::X64 => X64_CONTEXT_SIZE as u32,
            Self::Arm64 => ARM64_CONTEXT_SIZE as u32,
            Self::Other => 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DumpModule {
    pub base: u64,
    pub size: u64,
    pub name: String,
}

/// Pre-built dump bytes and the patch offsets the signal handler needs.
#[derive(Clone, Debug)]
pub struct DumpLayout {
    pub bytes: Vec<u8>,
    pub exception_rva: u32,
    pub thread_entry_rva: u32,
    pub context_rva: u32,
    pub context_size: u32,
    pub architecture: Architecture,
    /// The single reserved memory descriptor in the MemoryListStream
    /// (start/size are written by the signal handler once the stack snapshot
    /// is captured, followed by count 1 at `memory_descriptor_rva - 4`).
    pub memory_descriptor_rva: u32,
    pub memory_data_rva: u32,
    pub memory_data_size: u32,
}

pub fn build_template(
    architecture: Architecture,
    modules: &[DumpModule],
    timestamp: u32,
) -> DumpLayout {
    let mut bytes = vec![0u8; HEADER_SIZE + STREAM_COUNT * DIRECTORY_ENTRY_SIZE];
    let mut directory = [(0u32, 0u32, 0u32); STREAM_COUNT];

    let system_info_rva = align_to(&mut bytes, 4);
    let system_info_size = SYSTEM_INFO_SIZE;
    bytes.resize(bytes.len() + system_info_size, 0);
    write_u16(
        &mut bytes,
        system_info_rva as usize,
        architecture.processor_architecture(),
    );
    write_u16(&mut bytes, system_info_rva as usize + 2, 6);
    write_u8(&mut bytes, system_info_rva as usize + 6, 1);
    write_u32(&mut bytes, system_info_rva as usize + 8, 10);
    write_u32(&mut bytes, system_info_rva as usize + 20, 2);
    directory[0] = (STREAM_SYSTEM_INFO, system_info_size as u32, system_info_rva);

    let thread_list_rva = align_to(&mut bytes, 4);
    bytes.resize(bytes.len() + THREAD_LIST_SIZE, 0);
    write_u32(&mut bytes, thread_list_rva as usize, 1);
    let thread_entry_rva = thread_list_rva + 4;
    directory[1] = (STREAM_THREAD_LIST, THREAD_LIST_SIZE as u32, thread_list_rva);

    let module_list_rva = align_to(&mut bytes, 4);
    let module_stream = build_module_stream(module_list_rva, modules);
    bytes.extend_from_slice(&module_stream);
    directory[2] = (
        STREAM_MODULE_LIST,
        module_stream.len() as u32,
        module_list_rva,
    );

    let exception_rva = align_to(&mut bytes, 4);
    bytes.resize(bytes.len() + EXCEPTION_STREAM_SIZE, 0);
    directory[3] = (
        STREAM_EXCEPTION,
        EXCEPTION_STREAM_SIZE as u32,
        exception_rva,
    );

    let memory_list_rva = align_to(&mut bytes, 4);
    bytes.resize(bytes.len() + MEMORY_LIST_SIZE, 0);
    // Count stays 0 until the handler publishes a captured stack range.
    let memory_descriptor_rva = memory_list_rva + 4;
    let memory_data_rva = align_to(&mut bytes, 16);
    write_u32(
        &mut bytes,
        memory_descriptor_rva as usize + 12,
        memory_data_rva,
    );
    bytes.resize(bytes.len() + STACK_MEMORY_BYTES, 0);
    directory[4] = (STREAM_MEMORY_LIST, MEMORY_LIST_SIZE as u32, memory_list_rva);

    let context_size = architecture.context_size();
    let context_rva = if context_size > 0 {
        let rva = align_to(&mut bytes, 16);
        bytes.resize(bytes.len() + context_size as usize, 0);
        rva
    } else {
        write_u32(&mut bytes, exception_rva as usize + 160, 0);
        write_u32(&mut bytes, exception_rva as usize + 164, 0);
        0
    };
    if context_size > 0 {
        let entry = thread_entry_rva as usize;
        write_u32(&mut bytes, entry + 40, context_size);
        write_u32(&mut bytes, entry + 44, context_rva);
        write_u32(&mut bytes, exception_rva as usize + 160, context_size);
        write_u32(&mut bytes, exception_rva as usize + 164, context_rva);
    }

    write_u32(&mut bytes, 0, MDMP_SIGNATURE);
    write_u32(&mut bytes, 4, MINIDUMP_VERSION);
    write_u32(&mut bytes, 8, STREAM_COUNT as u32);
    write_u32(&mut bytes, 12, HEADER_SIZE as u32);
    write_u32(&mut bytes, 20, timestamp);
    write_u64(&mut bytes, 24, 0x201020);
    for (index, &(stream_type, size, rva)) in directory.iter().enumerate() {
        let entry = HEADER_SIZE + index * DIRECTORY_ENTRY_SIZE;
        write_u32(&mut bytes, entry, stream_type);
        write_u32(&mut bytes, entry + 4, size);
        write_u32(&mut bytes, entry + 8, rva);
    }

    DumpLayout {
        bytes,
        exception_rva,
        thread_entry_rva,
        context_rva,
        context_size,
        architecture,
        memory_descriptor_rva,
        memory_data_rva,
        memory_data_size: STACK_MEMORY_BYTES as u32,
    }
}

/// One entry for MemoryListStream: captured stack range start, bytes actually
/// written, and the reserved file offset holding those bytes.
pub fn memory_descriptor(start: u64, size: u32, data_rva: u32) -> [u8; MEMORY_DESCRIPTOR_SIZE] {
    let mut out = [0u8; MEMORY_DESCRIPTOR_SIZE];
    write_u64(&mut out, 0, start);
    write_u32(&mut out, 8, size);
    write_u32(&mut out, 12, data_rva);
    out
}

fn build_module_stream(stream_rva: u32, modules: &[DumpModule]) -> Vec<u8> {
    let count = modules.len().min(u16::MAX as usize);
    let mut stream = Vec::new();
    stream.extend_from_slice(&(count as u32).to_le_bytes());
    let entries_start = stream.len();
    stream.resize(entries_start + count * MODULE_ENTRY_SIZE, 0);
    for (index, module) in modules.iter().take(count).enumerate() {
        let entry = entries_start + index * MODULE_ENTRY_SIZE;
        write_u64(&mut stream, entry, module.base);
        write_u32(
            &mut stream,
            entry + 8,
            module.size.min(u32::MAX as u64) as u32,
        );
        let name_rva = stream_rva + stream.len() as u32;
        write_u32(&mut stream, entry + 20, name_rva);
        let capped: String = module.name.chars().take(MODULE_NAME_CHARS).collect();
        let units: Vec<u16> = capped.encode_utf16().collect();
        stream.extend_from_slice(&((units.len() * 2) as u32).to_le_bytes());
        for unit in units {
            stream.extend_from_slice(&unit.to_le_bytes());
        }
        while stream.len() % 4 != 0 {
            stream.push(0);
        }
    }
    stream
}

/// Build the exception stream for one fatal fault. `context_size == 0` leaves
/// the thread context descriptor empty.
pub fn exception_stream(
    thread_id: u32,
    exception_code: u32,
    exception_address: u64,
    context_size: u32,
    context_rva: u32,
) -> [u8; EXCEPTION_STREAM_SIZE] {
    let mut out = [0u8; EXCEPTION_STREAM_SIZE];
    write_u32(&mut out, 0, thread_id);
    write_u32(&mut out, 8, exception_code);
    write_u64(&mut out, 24, exception_address);
    write_u32(&mut out, 160, context_size);
    write_u32(&mut out, 164, context_rva);
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct X64Registers {
    pub rax: u64,
    pub rbx: u64,
    pub rcx: u64,
    pub rdx: u64,
    pub rsi: u64,
    pub rdi: u64,
    pub rbp: u64,
    pub rsp: u64,
    pub r8: u64,
    pub r9: u64,
    pub r10: u64,
    pub r11: u64,
    pub r12: u64,
    pub r13: u64,
    pub r14: u64,
    pub r15: u64,
    pub rip: u64,
    pub eflags: u64,
    pub cs: u16,
}

pub fn x64_context(registers: &X64Registers) -> [u8; X64_CONTEXT_SIZE] {
    let mut out = [0u8; X64_CONTEXT_SIZE];
    write_u32(&mut out, 0x30, CONTEXT_AMD64_FULL);
    write_u32(&mut out, 0x34, 0x1f80);
    write_u16(&mut out, 0x38, registers.cs);
    write_u32(&mut out, 0x44, registers.eflags as u32);
    write_u64(&mut out, 0x78, registers.rax);
    write_u64(&mut out, 0x80, registers.rcx);
    write_u64(&mut out, 0x88, registers.rdx);
    write_u64(&mut out, 0x90, registers.rbx);
    write_u64(&mut out, 0x98, registers.rsp);
    write_u64(&mut out, 0xa0, registers.rbp);
    write_u64(&mut out, 0xa8, registers.rsi);
    write_u64(&mut out, 0xb0, registers.rdi);
    write_u64(&mut out, 0xb8, registers.r8);
    write_u64(&mut out, 0xc0, registers.r9);
    write_u64(&mut out, 0xc8, registers.r10);
    write_u64(&mut out, 0xd0, registers.r11);
    write_u64(&mut out, 0xd8, registers.r12);
    write_u64(&mut out, 0xe0, registers.r13);
    write_u64(&mut out, 0xe8, registers.r14);
    write_u64(&mut out, 0xf0, registers.r15);
    write_u64(&mut out, 0xf8, registers.rip);
    out
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Arm64Registers {
    pub x: [u64; 29],
    pub fp: u64,
    pub lr: u64,
    pub sp: u64,
    pub pc: u64,
    pub pstate: u64,
}

pub fn arm64_context(registers: &Arm64Registers) -> [u8; ARM64_CONTEXT_SIZE] {
    let mut out = [0u8; ARM64_CONTEXT_SIZE];
    write_u32(&mut out, 0, CONTEXT_ARM64_FULL);
    write_u32(&mut out, 4, registers.pstate as u32);
    for (index, value) in registers.x.iter().enumerate() {
        write_u64(&mut out, 8 + index * 8, *value);
    }
    write_u64(&mut out, 0xf0, registers.fp);
    write_u64(&mut out, 0xf8, registers.lr);
    write_u64(&mut out, 0x100, registers.sp);
    write_u64(&mut out, 0x108, registers.pc);
    out
}

fn align_to(bytes: &mut Vec<u8>, alignment: usize) -> u32 {
    let mask = alignment.saturating_sub(1);
    while bytes.len() & mask != 0 {
        bytes.push(0);
    }
    bytes.len() as u32
}

fn write_u16(bytes: &mut [u8], offset: usize, value: u16) {
    bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
}

fn write_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn write_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn write_u8(bytes: &mut [u8], offset: usize, value: u8) {
    bytes[offset] = value;
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    use crate::util::crash::analysis::summarize_dump_bytes;

    fn module(base: u64, size: u64, name: &str) -> DumpModule {
        DumpModule {
            base,
            size,
            name: name.to_owned(),
        }
    }

    #[test]
    fn x64_template_becomes_a_valid_crash_dump_after_handler_patches() {
        let layout = build_template(
            Architecture::X64,
            &[module(0x400000, 0x100000, "/opt/vera20k/vera20k")],
            1234,
        );
        let mut bytes = layout.bytes.clone();
        write_u32(&mut bytes, layout.thread_entry_rva as usize, 77);
        let exception = exception_stream(
            77,
            0xc000_0005,
            0x401234,
            layout.context_size,
            layout.context_rva,
        );
        bytes[layout.exception_rva as usize..layout.exception_rva as usize + EXCEPTION_STREAM_SIZE]
            .copy_from_slice(&exception);
        let context = x64_context(&X64Registers {
            rip: 0x401234,
            rsp: 0x7fff_1234,
            rbp: 0x7fff_5678,
            rax: 7,
            cs: 0x33,
            eflags: 0x246,
            ..Default::default()
        });
        bytes[layout.context_rva as usize..layout.context_rva as usize + X64_CONTEXT_SIZE]
            .copy_from_slice(&context);
        let memory = memory_descriptor(0x7fff_0000, 64, layout.memory_data_rva);
        bytes[layout.memory_descriptor_rva as usize
            ..layout.memory_descriptor_rva as usize + MEMORY_DESCRIPTOR_SIZE]
            .copy_from_slice(&memory);
        bytes[layout.memory_data_rva as usize..layout.memory_data_rva as usize + 64].fill(0xaa);
        write_u32(&mut bytes, layout.memory_descriptor_rva as usize - 4, 1);

        let summary = summarize_dump_bytes(&bytes).expect("summary");
        assert!(summary.contains("architecture: x86_64"));
        assert!(summary.contains("exception: code=0xC0000005 address=0x401234 tid=77"));
        assert!(summary.contains("registers: rip=0x401234 rsp=0x7FFF1234 rbp=0x7FFF5678"));
        assert!(summary.contains("modules: 1"));
        assert!(summary.contains("memory: 64 bytes in 1 range(s) (first at 0x7FFF0000, 64 bytes)"));
        assert!(summary.contains("crash_location: vera20k+0x1234"));
    }

    #[test]
    fn arm64_template_reports_pc_sp_lr_and_module_offset() {
        let layout = build_template(
            Architecture::Arm64,
            &[module(0x1_0000_0000, 0x20_0000, "C:\\game\\vera20k.exe")],
            55,
        );
        let mut bytes = layout.bytes.clone();
        let mut x = [0u64; 29];
        x[0] = 0x1234;
        let exception = exception_stream(
            9,
            0xc000_001d,
            0x1_0000_0088,
            layout.context_size,
            layout.context_rva,
        );
        bytes[layout.exception_rva as usize..layout.exception_rva as usize + EXCEPTION_STREAM_SIZE]
            .copy_from_slice(&exception);
        let context = arm64_context(&Arm64Registers {
            x,
            fp: 0x100,
            lr: 0x1000,
            sp: 0x2000,
            pc: 0x1_0000_0088,
            pstate: 0x6000_0000,
        });
        assert_eq!(
            u32::from_le_bytes(context[0..4].try_into().unwrap()),
            0x0040_0007,
            "Windows SDK CONTEXT_FULL_ARM64 is Control|Integer|FloatingPoint"
        );
        bytes[layout.context_rva as usize..layout.context_rva as usize + ARM64_CONTEXT_SIZE]
            .copy_from_slice(&context);

        let summary = summarize_dump_bytes(&bytes).expect("summary");
        assert!(summary.contains("architecture: arm64"));
        assert!(summary.contains("exception: code=0xC000001D address=0x100000088 tid=9"));
        assert!(summary.contains("registers: pc=0x100000088 sp=0x2000 lr=0x1000 fp=0x100"));
        assert!(summary.contains("crash_location: vera20k.exe+0x88"));
        assert!(!summary.contains("memory:"));
    }
}

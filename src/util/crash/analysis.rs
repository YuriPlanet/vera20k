//! `--crash-summary`: local, read-only summary of a crash directory or a
//! minidump. Parses the dump header, system info, exception record, x64 or
//! arm64 context and the module list without external debugger helpers or
//! dependencies.

use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

use super::is_primary_crash_dump;

const MDMP_SIGNATURE: u32 = 0x504d_444d;
const STREAM_MODULE_LIST: u32 = 4;
const STREAM_MEMORY_LIST: u32 = 5;
const STREAM_EXCEPTION: u32 = 6;
const STREAM_SYSTEM_INFO: u32 = 7;
const PROCESSOR_ARCHITECTURE_AMD64: u16 = 9;
const PROCESSOR_ARCHITECTURE_ARM64: u16 = 12;
const CONTEXT_AMD64: u32 = 0x0010_0000;
const CONTEXT_ARM64: u32 = 0x0040_0000;
const MAX_MODULES: usize = 4096;
const MAX_MODULE_NAME_BYTES: usize = 4096;
const MAX_MEMORY_RANGES: usize = 4096;
const MAX_STREAMS: usize = 65_536;
const MAX_REPORT_BYTES: u64 = 256 * 1024;
const MODULE_ENTRY_BYTES: usize = 108;
const MEMORY_DESCRIPTOR_BYTES: usize = 16;

/// Entry point for `vera20k --crash-summary <crash-dir | dump-file>`.
pub fn try_cli(args: &[OsString]) -> Option<i32> {
    if !args.iter().any(|arg| arg == "--crash-summary") {
        return None;
    }
    match parse_cli(args).and_then(|path| summarize_path(&path)) {
        Ok(text) => {
            print!("{text}");
            Some(0)
        }
        Err(error) => {
            eprintln!("error: {error}");
            eprintln!("usage: vera20k --crash-summary <crash-dir | dump-file>");
            Some(2)
        }
    }
}

fn parse_cli(args: &[OsString]) -> Result<PathBuf, String> {
    let mut target = None;
    let mut saw = false;
    for raw in args {
        if raw == "--crash-summary" {
            if saw {
                return Err("--crash-summary was given more than once".to_owned());
            }
            saw = true;
            continue;
        }
        let Some(text) = raw.to_str() else {
            if target.is_some() {
                return Err("only one crash path may be given".to_owned());
            }
            target = Some(PathBuf::from(raw));
            continue;
        };
        if text.starts_with('-') {
            return Err(format!("unexpected option for --crash-summary: {text}"));
        }
        if target.is_some() {
            return Err("only one crash path may be given".to_owned());
        }
        target = Some(PathBuf::from(raw));
    }
    if !saw {
        return Err("--crash-summary was not given".to_owned());
    }
    target.ok_or_else(|| "--crash-summary needs a crash directory or dump file".to_owned())
}

/// Summarize a crash directory or a single `.dmp` file.
pub fn summarize_path(path: &Path) -> Result<String, String> {
    let metadata = match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(format!("crash path does not exist: {}", path.display()));
        }
        Err(error) => {
            return Err(format!("could not inspect {}: {error}", path.display()));
        }
    };
    if super::is_plain_dir_metadata(&metadata) {
        summarize_directory(path)
    } else if super::is_plain_file_metadata(&metadata) {
        let mut out = format!("crash path: {}\n", path.display());
        out.push_str(&summarize_dump_file(path)?);
        Ok(out)
    } else {
        Err(format!(
            "crash path is not a regular directory or file (symbolic links are not followed): {}",
            path.display()
        ))
    }
}

fn summarize_directory(dir: &Path) -> Result<String, String> {
    let entries = std::fs::read_dir(dir)
        .map_err(|error| format!("could not read crash directory {}: {error}", dir.display()))?;
    let mut files: Vec<(String, PathBuf, u64)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if !super::is_plain_file_metadata(&meta) {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        files.push((name, path, meta.len()));
    }
    files.sort_by(|left, right| left.0.cmp(&right.0));

    let mut out = format!("crash directory: {}\n", dir.display());
    if files.is_empty() {
        out.push_str("files: none\n");
        return Ok(out);
    }
    out.push_str("files:\n");
    for (name, _, size) in &files {
        out.push_str(&format!("  {name} ({size} bytes)\n"));
    }

    let mut report_fault = None;
    for (name, path, _) in &files {
        if name == "report.txt" || (name.starts_with("hang-") && name.ends_with(".txt")) {
            out.push_str(&format!("\n{name}:\n"));
            let text = read_text_preview(path);
            if name == "report.txt" {
                report_fault = parse_report_fault(&text);
            }
            let mut printed = 0usize;
            for line in text.lines() {
                let key = line.split_once('=').map(|(key, _)| key).unwrap_or("");
                if matches!(
                    key,
                    "status"
                        | "event"
                        | "system_collection"
                        | "time"
                        | "run_id"
                        | "log_name"
                        | "kind"
                        | "stalled_s"
                        | "stall"
                        | "dump_status"
                        | "dump_file"
                        | "write_status"
                        | "durability_status"
                        | "breadcrumb"
                ) || line.starts_with("event=native-crash")
                    || line.starts_with("code=")
                    || line.starts_with("addr=")
                    || line.starts_with("tid=")
                {
                    out.push_str(&format!("  {line}\n"));
                    printed += 1;
                }
            }
            if printed == 0 {
                out.push_str("  (no recognized status lines)\n");
            }
        }
    }

    let mut dumps: Vec<(String, PathBuf)> = files
        .into_iter()
        .filter(|(name, _, _)| name.ends_with(".dmp"))
        .map(|(name, path, _)| (name, path))
        .collect();
    dumps.sort_by_key(|(name, _)| {
        let rank = if is_primary_crash_dump(name) {
            0
        } else if name.starts_with("hang-") {
            1
        } else {
            2
        };
        (rank, name.clone())
    });
    if dumps.is_empty() {
        out.push_str("\ndmps: none\n");
    }
    for (name, path) in dumps {
        out.push_str(&format!("\ndmp: {name}\n"));
        let result = read_dump_file(&path).and_then(|data| {
            let hint = if is_primary_crash_dump(&name) {
                report_fault.as_ref()
            } else {
                None
            };
            summarize_dump_bytes_with_hint(&data, hint)
        });
        match result {
            Ok(summary) => {
                for line in summary.lines() {
                    out.push_str(&format!("  {line}\n"));
                }
            }
            Err(error) => out.push_str(&format!("  unreadable: {error}\n")),
        }
    }
    Ok(out)
}

/// The exception details `report.txt` records for a crash whose helper-written
/// minidump has no exception stream.
#[derive(Debug)]
struct ReportFault {
    code: String,
    address: u64,
    thread_id: Option<u32>,
}

fn parse_report_fault(text: &str) -> Option<ReportFault> {
    let line = text.lines().find(|line| {
        let line = line.trim_start();
        line.starts_with("event=native-crash")
            || line.starts_with("event=native-fastfail")
            || line.starts_with("event=native-abrupt-exit")
    })?;
    let mut code = None;
    let mut address = None;
    let mut thread_id = None;
    for token in line.split_whitespace() {
        if let Some(value) = token.strip_prefix("code=") {
            if !value.is_empty() {
                code = Some(value.to_owned());
            }
        } else if let Some(value) = token.strip_prefix("addr=") {
            address = parse_hex_u64(value);
        } else if let Some(value) = token.strip_prefix("tid=") {
            thread_id = value.parse::<u32>().ok();
        }
    }
    Some(ReportFault {
        code: code?,
        address: address?,
        thread_id,
    })
}

fn parse_hex_u64(value: &str) -> Option<u64> {
    let digits = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
        .unwrap_or(value);
    u64::from_str_radix(digits, 16).ok()
}

fn read_text_preview(path: &Path) -> String {
    let Ok(file) = crate::util::file_system::anchored_regular_file(path) else {
        return String::new();
    };
    let mut text = String::new();
    let mut reader = file.take(MAX_REPORT_BYTES);
    let mut bytes = Vec::new();
    if reader.read_to_end(&mut bytes).is_ok() {
        text = String::from_utf8_lossy(&bytes).into_owned();
    }
    text
}

/// Read a minidump without following links and without exceeding the same
/// 64 MiB budget the crash and hang writers enforce. The size is checked on
/// the directory entry first and the bounded read catches growth afterwards.
fn read_dump_file(path: &Path) -> Result<Vec<u8>, String> {
    let metadata = std::fs::symlink_metadata(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    if !super::is_plain_file_metadata(&metadata) {
        return Err(format!("{} is not a regular file", path.display()));
    }
    if metadata.len() > super::MAX_MINIDUMP_BYTES {
        return Err(format!(
            "minidump is too large ({} bytes; limit {} bytes)",
            metadata.len(),
            super::MAX_MINIDUMP_BYTES
        ));
    }
    let file = crate::util::file_system::anchored_regular_file(path)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    let mut data = Vec::new();
    file.take(super::MAX_MINIDUMP_BYTES + 1)
        .read_to_end(&mut data)
        .map_err(|error| format!("could not read {}: {error}", path.display()))?;
    if data.len() as u64 > super::MAX_MINIDUMP_BYTES {
        return Err(format!(
            "minidump is too large (limit {} bytes)",
            super::MAX_MINIDUMP_BYTES
        ));
    }
    Ok(data)
}

fn summarize_dump_file(path: &Path) -> Result<String, String> {
    let data = read_dump_file(path)?;
    summarize_dump_bytes(&data)
}

fn summarize_dump_bytes_with_hint(
    data: &[u8],
    report_fault: Option<&ReportFault>,
) -> Result<String, String> {
    let dump = parse_minidump(data)?;
    let mut out = String::new();
    out.push_str(&format!(
        "minidump: streams={} flags=0x{:X} timestamp={}\n",
        dump.stream_count, dump.flags, dump.timestamp
    ));
    if let Some(architecture) = dump.processor_arch {
        out.push_str(&format!(
            "architecture: {}\n",
            architecture_name(architecture)
        ));
    }
    if let Some(exception) = &dump.exception {
        out.push_str(&format!(
            "exception: code=0x{:08X} address=0x{:X} tid={}\n",
            exception.code, exception.address, exception.thread_id
        ));
        match &exception.registers {
            Some(Registers::X64(registers)) => out.push_str(&format!(
                "registers: rip=0x{:X} rsp=0x{:X} rbp=0x{:X}\n",
                registers.rip, registers.rsp, registers.rbp
            )),
            Some(Registers::Arm64(registers)) => out.push_str(&format!(
                "registers: pc=0x{:X} sp=0x{:X} lr=0x{:X} fp=0x{:X}\n",
                registers.pc, registers.sp, registers.lr, registers.fp
            )),
            None => {}
        }
    } else if let Some(fault) = report_fault {
        let tid_suffix = fault
            .thread_id
            .map(|thread_id| format!(" tid={thread_id}"))
            .unwrap_or_default();
        out.push_str(&format!(
            "exception: code={} address=0x{:X}{tid_suffix} (from report.txt; dump has no exception stream)\n",
            fault.code, fault.address
        ));
    } else {
        out.push_str("exception: none (live process dump or missing exception stream)\n");
    }
    out.push_str(&format!("modules: {}\n", dump.modules.len()));
    if let Some(error) = &dump.memory_error {
        out.push_str(&format!("memory: unreadable ({error})\n"));
    } else if !dump.memory.is_empty() {
        let total: u64 = dump.memory.iter().map(|range| u64::from(range.size)).sum();
        let first = dump.memory[0];
        out.push_str(&format!(
            "memory: {total} bytes in {} range(s) (first at 0x{:X}, {} bytes)\n",
            dump.memory.len(),
            first.start,
            first.size
        ));
    }
    let fault_address = dump
        .exception
        .as_ref()
        .map(|exception| exception.address)
        .or_else(|| report_fault.map(|fault| fault.address));
    if let Some(address) = fault_address {
        match dump.modules.iter().find(|module| module.contains(address)) {
            Some(module) => out.push_str(&format!(
                "crash_location: {}+0x{:X} (base=0x{:X}, size=0x{:X})\n",
                module.name,
                address - module.base,
                module.base,
                module.size
            )),
            None => out.push_str(&format!(
                "crash_location: unknown (address 0x{address:X} is outside the module list)\n"
            )),
        }
    }
    Ok(out)
}

/// Pure summary over dump bytes so malformed files return an error instead of
/// panicking.
pub fn summarize_dump_bytes(data: &[u8]) -> Result<String, String> {
    summarize_dump_bytes_with_hint(data, None)
}

fn architecture_name(architecture: u16) -> String {
    match architecture {
        PROCESSOR_ARCHITECTURE_AMD64 => "x86_64".to_owned(),
        PROCESSOR_ARCHITECTURE_ARM64 => "arm64".to_owned(),
        0 => "unknown".to_owned(),
        other => format!("unknown ({other})"),
    }
}

#[derive(Debug)]
struct MinidumpSummary {
    stream_count: u32,
    flags: u64,
    timestamp: u32,
    processor_arch: Option<u16>,
    modules: Vec<ModuleInfo>,
    exception: Option<ExceptionInfo>,
    memory: Vec<MemoryInfo>,
    memory_error: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct MemoryInfo {
    start: u64,
    size: u32,
}

#[derive(Debug)]
struct ModuleInfo {
    base: u64,
    size: u64,
    name: String,
}

impl ModuleInfo {
    fn contains(&self, address: u64) -> bool {
        address >= self.base && address - self.base < self.size
    }
}

#[derive(Debug)]
struct ExceptionInfo {
    code: u32,
    address: u64,
    thread_id: u32,
    registers: Option<Registers>,
}

#[derive(Debug)]
enum Registers {
    X64(X64Registers),
    Arm64(Arm64Registers),
}

#[derive(Debug)]
struct X64Registers {
    rip: u64,
    rsp: u64,
    rbp: u64,
}

#[derive(Debug)]
struct Arm64Registers {
    pc: u64,
    sp: u64,
    lr: u64,
    fp: u64,
}

fn parse_minidump(data: &[u8]) -> Result<MinidumpSummary, String> {
    if data.len() < 32 {
        return Err("minidump is too small for a header".to_owned());
    }
    let signature = read_u32(data, 0).ok_or_else(|| "missing minidump signature".to_owned())?;
    if signature != MDMP_SIGNATURE {
        return Err("not a Windows minidump (missing MDMP signature)".to_owned());
    }
    let stream_count = read_u32(data, 8).ok_or_else(|| "missing stream count".to_owned())?;
    let stream_count_usize =
        usize::try_from(stream_count).map_err(|_| "stream count does not fit usize".to_owned())?;
    if stream_count_usize > MAX_STREAMS {
        return Err(format!(
            "stream count {stream_count_usize} exceeds limit {MAX_STREAMS}"
        ));
    }
    let directory_rva = read_u32(data, 12).ok_or_else(|| "missing directory offset".to_owned())?;
    let timestamp = read_u32(data, 20).ok_or_else(|| "missing timestamp".to_owned())?;
    let flags = read_u64(data, 24).ok_or_else(|| "missing flags".to_owned())?;
    let directory_len = stream_count_usize
        .checked_mul(12)
        .ok_or_else(|| "stream directory size overflows".to_owned())?;
    let directory_start = usize::try_from(directory_rva)
        .map_err(|_| "stream directory offset overflows".to_owned())?;
    let directory = slice_at(data, directory_start, directory_len)
        .ok_or_else(|| "stream directory is truncated".to_owned())?;

    let mut modules_rva = None;
    let mut exception_rva = None;
    let mut system_info_rva = None;
    let mut memory_rva = None;
    for index in 0..stream_count_usize {
        let entry = slice_at(directory, index * 12, 12)
            .ok_or_else(|| "stream directory entry is truncated".to_owned())?;
        let stream_type = read_u32(entry, 0).unwrap_or(0);
        let rva = read_u32(entry, 8).unwrap_or(0);
        if stream_type == STREAM_MODULE_LIST && modules_rva.is_none() {
            modules_rva = Some(rva);
        } else if stream_type == STREAM_EXCEPTION && exception_rva.is_none() {
            exception_rva = Some(rva);
        } else if stream_type == STREAM_SYSTEM_INFO && system_info_rva.is_none() {
            system_info_rva = Some(rva);
        } else if stream_type == STREAM_MEMORY_LIST && memory_rva.is_none() {
            memory_rva = Some(rva);
        }
    }

    let processor_arch = system_info_rva.and_then(|rva| {
        let start = usize::try_from(rva).ok()?;
        read_u16(data, start)
    });
    let modules = match modules_rva {
        Some(rva) => parse_modules(data, rva)?,
        None => Vec::new(),
    };
    let exception = match exception_rva {
        Some(rva) => parse_exception(data, rva, processor_arch),
        None => None,
    };
    let (memory, memory_error) = match memory_rva {
        Some(rva) => match parse_memory_ranges(data, rva) {
            Ok(ranges) => (ranges, None),
            Err(error) => (Vec::new(), Some(error)),
        },
        None => (Vec::new(), None),
    };
    Ok(MinidumpSummary {
        stream_count,
        flags,
        timestamp,
        processor_arch,
        modules,
        exception,
        memory,
        memory_error,
    })
}

fn parse_memory_ranges(data: &[u8], list_rva: u32) -> Result<Vec<MemoryInfo>, String> {
    let start = usize::try_from(list_rva).map_err(|_| "memory list offset overflows".to_owned())?;
    let count =
        read_u32(data, start).ok_or_else(|| "memory list header is truncated".to_owned())? as usize;
    if count > MAX_MEMORY_RANGES {
        return Err(format!("memory list has implausible count {count}"));
    }
    let entries_len = count
        .checked_mul(MEMORY_DESCRIPTOR_BYTES)
        .ok_or_else(|| "memory list size overflows".to_owned())?;
    let entries_start = start
        .checked_add(4)
        .ok_or_else(|| "memory list offset overflows".to_owned())?;
    let entries = slice_at(data, entries_start, entries_len)
        .ok_or_else(|| "memory list is truncated".to_owned())?;
    let mut ranges = Vec::with_capacity(count.min(64));
    for index in 0..count {
        let entry =
            &entries[index * MEMORY_DESCRIPTOR_BYTES..(index + 1) * MEMORY_DESCRIPTOR_BYTES];
        let range_start = read_u64(entry, 0).unwrap_or(0);
        let size = read_u32(entry, 8).unwrap_or(0);
        let rva = read_u32(entry, 12).unwrap_or(0);
        if size == 0 {
            continue;
        }
        let range_rva =
            usize::try_from(rva).map_err(|_| "memory range offset overflows".to_owned())?;
        slice_at(data, range_rva, size as usize)
            .ok_or_else(|| "memory range data is truncated".to_owned())?;
        ranges.push(MemoryInfo {
            start: range_start,
            size,
        });
    }
    Ok(ranges)
}

fn parse_modules(data: &[u8], list_rva: u32) -> Result<Vec<ModuleInfo>, String> {
    let start = usize::try_from(list_rva).map_err(|_| "module list offset overflows".to_owned())?;
    let count =
        read_u32(data, start).ok_or_else(|| "module list header is truncated".to_owned())? as usize;
    if count > MAX_MODULES {
        return Err(format!("module list has implausible count {count}"));
    }
    let entries_len = count
        .checked_mul(MODULE_ENTRY_BYTES)
        .ok_or_else(|| "module list size overflows".to_owned())?;
    let entries_start = start
        .checked_add(4)
        .ok_or_else(|| "module list offset overflows".to_owned())?;
    let entries = slice_at(data, entries_start, entries_len)
        .ok_or_else(|| "module list is truncated".to_owned())?;
    let mut modules = Vec::with_capacity(count.min(1024));
    for index in 0..count {
        let entry = &entries[index * MODULE_ENTRY_BYTES..(index + 1) * MODULE_ENTRY_BYTES];
        let base = read_u64(entry, 0).unwrap_or(0);
        let size = u64::from(read_u32(entry, 8).unwrap_or(0));
        let name_rva = read_u32(entry, 20).unwrap_or(0);
        let name =
            read_module_name(data, name_rva).unwrap_or_else(|| "<invalid module name>".to_owned());
        modules.push(ModuleInfo { base, size, name });
    }
    Ok(modules)
}

fn read_module_name(data: &[u8], string_rva: u32) -> Option<String> {
    let start = usize::try_from(string_rva).ok()?;
    let byte_len = usize::try_from(read_u32(data, start)?).ok()?;
    if byte_len == 0 || byte_len > MAX_MODULE_NAME_BYTES || byte_len % 2 != 0 {
        return None;
    }
    let bytes = slice_at(data, start.checked_add(4)?, byte_len)?;
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    let full = String::from_utf16_lossy(&units);
    let name = full.rsplit(['\\', '/']).next().unwrap_or(&full);
    Some(name.to_owned())
}

fn parse_exception(
    data: &[u8],
    stream_rva: u32,
    processor_arch: Option<u16>,
) -> Option<ExceptionInfo> {
    let start = usize::try_from(stream_rva).ok()?;
    let stream = slice_at(data, start, 168)?;
    let thread_id = read_u32(stream, 0)?;
    let code = read_u32(stream, 8)?;
    let address = read_u64(stream, 24)?;
    let context_size = usize::try_from(read_u32(stream, 160)?).ok()?;
    let context_rva = usize::try_from(read_u32(stream, 164)?).ok()?;
    let context = slice_at(data, context_rva, context_size)?;
    let registers = parse_context_registers(context, processor_arch);
    Some(ExceptionInfo {
        code,
        address,
        thread_id,
        registers,
    })
}

fn parse_context_registers(context: &[u8], processor_arch: Option<u16>) -> Option<Registers> {
    let arm64 = processor_arch == Some(PROCESSOR_ARCHITECTURE_ARM64)
        || (processor_arch.is_none()
            && read_u32(context, 0).is_some_and(|flags| flags & CONTEXT_ARM64 != 0));
    if arm64 {
        if context.len() < 0x110 {
            return None;
        }
        return Some(Registers::Arm64(Arm64Registers {
            fp: read_u64(context, 0xf0)?,
            lr: read_u64(context, 0xf8)?,
            sp: read_u64(context, 0x100)?,
            pc: read_u64(context, 0x108)?,
        }));
    }
    if processor_arch.is_some_and(|arch| arch != PROCESSOR_ARCHITECTURE_AMD64) {
        return None;
    }
    if context.len() < 0x100
        || read_u32(context, 0x30).is_none_or(|flags| flags & CONTEXT_AMD64 == 0)
    {
        return None;
    }
    Some(Registers::X64(X64Registers {
        rsp: read_u64(context, 0x98)?,
        rbp: read_u64(context, 0xa0)?,
        rip: read_u64(context, 0xf8)?,
    }))
}

fn slice_at(data: &[u8], offset: usize, len: usize) -> Option<&[u8]> {
    let end = offset.checked_add(len)?;
    data.get(offset..end)
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    let bytes = slice_at(data, offset, 2)?;
    Some(u16::from_le_bytes([bytes[0], bytes[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    let bytes = slice_at(data, offset, 4)?;
    Some(u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]))
}

fn read_u64(data: &[u8], offset: usize) -> Option<u64> {
    let bytes = slice_at(data, offset, 8)?;
    Some(u64::from_le_bytes([
        bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
    ]))
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    fn push_u32(data: &mut Vec<u8>, value: u32) {
        data.extend_from_slice(&value.to_le_bytes());
    }

    fn push_u64(data: &mut Vec<u8>, value: u64) {
        data.extend_from_slice(&value.to_le_bytes());
    }

    fn put_u32(data: &mut [u8], offset: usize, value: u32) {
        data[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn put_u64(data: &mut [u8], offset: usize, value: u64) {
        data[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
    }

    fn synthetic_minidump(address: u64, code: u32, tid: u32) -> Vec<u8> {
        let mut data = vec![0u8; 32 + 3 * 12];
        put_u32(&mut data, 0, MDMP_SIGNATURE);
        put_u32(&mut data, 4, 0xa793);
        put_u32(&mut data, 8, 3);
        put_u32(&mut data, 12, 32);
        put_u32(&mut data, 20, 1234);
        put_u64(&mut data, 24, 0x1020);

        let module_list_rva = data.len() as u32;
        push_u32(&mut data, 1);
        let module_entry = data.len();
        data.extend_from_slice(&[0u8; MODULE_ENTRY_BYTES]);
        let module_name_rva = data.len() as u32;
        let name: Vec<u16> = "C:\\game\\vera20k.exe".encode_utf16().collect();
        push_u32(&mut data, (name.len() * 2) as u32);
        for unit in name {
            data.extend_from_slice(&unit.to_le_bytes());
        }
        put_u64(&mut data, module_entry, 0x1_4000_0000);
        put_u32(&mut data, module_entry + 8, 0x10000);
        put_u32(&mut data, module_entry + 20, module_name_rva);
        let module_list_size = data.len() - module_list_rva as usize;

        let exception_rva = data.len() as u32;
        data.extend_from_slice(&[0u8; 168]);
        let context_rva = data.len() as u32;
        data.extend_from_slice(&[0u8; 0x100]);
        put_u32(&mut data, exception_rva as usize, tid);
        put_u32(&mut data, exception_rva as usize + 8, code);
        put_u64(&mut data, exception_rva as usize + 24, address);
        put_u32(&mut data, exception_rva as usize + 160, 0x100);
        put_u32(&mut data, exception_rva as usize + 164, context_rva);
        put_u32(&mut data, context_rva as usize + 0x30, CONTEXT_AMD64);
        put_u64(&mut data, context_rva as usize + 0x98, 0x7ff_1234);
        put_u64(&mut data, context_rva as usize + 0xa0, 0x7ff_5678);
        put_u64(&mut data, context_rva as usize + 0xf8, address);

        let directory = 32;
        put_u32(&mut data, directory, STREAM_MODULE_LIST);
        put_u32(&mut data, directory + 4, module_list_size as u32);
        put_u32(&mut data, directory + 8, module_list_rva);
        put_u32(&mut data, directory + 12, STREAM_EXCEPTION);
        put_u32(&mut data, directory + 16, 168);
        put_u32(&mut data, directory + 20, exception_rva);
        data
    }

    #[test]
    fn summarizes_an_x64_crash_dump_with_module_offset() {
        let data = synthetic_minidump(0x1_4000_1234, 0xc000_0005, 42);
        let summary = summarize_dump_bytes(&data).expect("summary");
        assert!(summary.contains("streams=3 flags=0x1020 timestamp=1234"));
        assert!(summary.contains("exception: code=0xC0000005 address=0x140001234 tid=42"));
        assert!(summary.contains("registers: rip=0x140001234 rsp=0x7FF1234 rbp=0x7FF5678"));
        assert!(summary.contains("modules: 1"));
        assert!(summary.contains("crash_location: vera20k.exe+0x1234"));
    }

    #[test]
    fn malformed_memory_list_keeps_the_exception_and_module_summary() {
        let mut data = synthetic_minidump(0x1_4000_1234, 0xc000_0005, 42);
        let memory_list_rva = data.len() as u32;
        push_u32(&mut data, 5000);
        let entry = 32 + 2 * 12;
        put_u32(&mut data, entry, STREAM_MEMORY_LIST);
        put_u32(&mut data, entry + 4, 4);
        put_u32(&mut data, entry + 8, memory_list_rva);

        let summary = summarize_dump_bytes(&data).expect("summary");
        assert!(summary.contains("exception: code=0xC0000005 address=0x140001234 tid=42"));
        assert!(summary.contains("modules: 1"));
        assert!(summary.contains("crash_location: vera20k.exe+0x1234"));
        assert!(summary.contains("memory: unreadable (memory list has implausible count 5000)"));
        assert!(!summary.contains("\n  unreadable:"));
    }

    #[test]
    fn rejects_non_minidump_and_truncated_dumps_without_panicking() {
        assert!(
            summarize_dump_bytes(b"MDMP")
                .unwrap_err()
                .contains("too small")
        );
        assert!(
            summarize_dump_bytes(b"not a dump at all and long enough to read the header")
                .unwrap_err()
                .contains("MDMP")
        );
        let mut data = synthetic_minidump(0x1_4000_1234, 0xc000_0005, 42);
        data.truncate(40);
        assert!(summarize_dump_bytes(&data).is_err());
    }

    #[test]
    fn summarizes_a_crash_directory_and_hang_report() {
        let temp = tempfile::tempdir().expect("temp dir");
        std::fs::write(
            temp.path().join("report.txt"),
            "status=crash\nevent=native-crash code=0xc0000005 addr=0x140001234 tid=42\ndump_status=ok\nwrite_status=failed (report evidence may be incomplete)\nheartbeat=large-json\n",
        )
        .unwrap();
        std::fs::write(
            temp.path().join("hang-1.txt"),
            "status=hang\nevent=main-loop-stall\nkind=main-loop/other\nstalled_s=10.897\ndump_status=ok (helper)\n",
        )
        .unwrap();
        let mut helper_dump = synthetic_minidump(0x1_4000_1234, 0xc000_0005, 42);
        // Helper-written crash dumps have no exception stream; report.txt
        // supplies the exception and the module list supplies the offset.
        put_u32(&mut helper_dump, 8, 1);
        std::fs::write(temp.path().join("minidump.dmp"), helper_dump).unwrap();
        let summary = summarize_path(temp.path()).expect("directory summary");
        assert!(summary.contains("report.txt"));
        assert!(summary.contains("status=crash"));
        assert!(summary.contains("write_status=failed (report evidence may be incomplete)"));
        assert!(summary.contains("kind=main-loop/other"));
        assert!(summary.contains("stalled_s=10.897"));
        assert!(summary.contains("minidump.dmp"));
        assert!(summary.contains("from report.txt; dump has no exception stream"));
        assert!(summary.contains("address=0x140001234 tid=42"));
        assert!(summary.contains("crash_location: vera20k.exe+0x1234"));
        assert!(!summary.contains("heartbeat=large-json"));
    }

    #[test]
    fn fallback_dump_summary_uses_the_report_fault() {
        let temp = tempfile::tempdir().expect("temp dir");
        std::fs::write(
            temp.path().join("report.txt"),
            "status=crash\nevent=native-crash code=0xc0000005 addr=0x140001234 tid=42\ndump_status=ok (in-process best-effort fallback; helper timeout, dump_file=minidump-fallback.dmp)\n",
        )
        .unwrap();
        let mut fallback_dump = synthetic_minidump(0x1_4000_1234, 0xc000_0005, 42);
        // In-process fallback dumps also pass no exception pointers.
        put_u32(&mut fallback_dump, 8, 1);
        std::fs::write(temp.path().join("minidump-fallback.dmp"), fallback_dump).unwrap();
        let summary = summarize_path(temp.path()).expect("directory summary");
        assert!(summary.contains("minidump-fallback.dmp"));
        assert!(summary.contains("from report.txt; dump has no exception stream"));
        assert!(summary.contains("address=0x140001234 tid=42"));
        assert!(summary.contains("crash_location: vera20k.exe+0x1234"));
    }

    #[test]
    fn oversized_dump_is_refused_for_a_single_path_and_in_a_directory() {
        let temp = tempfile::tempdir().expect("temp dir");
        let dump = temp.path().join("minidump.dmp");
        let file = std::fs::File::create(&dump).unwrap();
        // A sparse file reports an oversized length without occupying 64 MiB.
        file.set_len(super::super::MAX_MINIDUMP_BYTES + 1).unwrap();
        drop(file);

        let error = summarize_path(&dump).unwrap_err();
        assert!(error.contains("too large"), "{error}");
        let summary = summarize_path(temp.path()).expect("directory summary");
        assert!(
            summary.contains("unreadable: minidump is too large"),
            "{summary}"
        );
        assert!(!summary.contains("exception:"), "{summary}");
    }

    #[test]
    fn minidump_stream_count_has_an_independent_limit() {
        let mut dump = synthetic_minidump(0x1_4000_1234, 0xc000_0005, 42);
        put_u32(&mut dump, 8, (MAX_STREAMS as u32).saturating_add(1));
        let error = parse_minidump(&dump).unwrap_err();
        assert!(error.contains("stream count"), "{error}");
    }

    #[cfg(unix)]
    #[test]
    fn summary_does_not_follow_symbolic_links() {
        let temp = tempfile::tempdir().expect("temp dir");
        let real = temp.path().join("real");
        std::fs::create_dir_all(&real).unwrap();
        let dump = synthetic_minidump(0x1_4000_1234, 0xc000_0005, 42);
        std::fs::write(real.join("minidump.dmp"), &dump).unwrap();
        let outside = temp.path().join("outside.dmp");
        std::fs::write(&outside, &dump).unwrap();

        let linked_dir = temp.path().join("linked-dir");
        std::os::unix::fs::symlink(&real, &linked_dir).unwrap();
        let error = summarize_path(&linked_dir).unwrap_err();
        assert!(error.contains("not a regular directory or file"), "{error}");

        let linked_dump = temp.path().join("linked.dmp");
        std::os::unix::fs::symlink(&outside, &linked_dump).unwrap();
        let error = summarize_path(&linked_dump).unwrap_err();
        assert!(error.contains("not a regular directory or file"), "{error}");

        // Files inside a real crash directory that are links are skipped too.
        std::os::unix::fs::symlink(&outside, real.join("linked.dmp")).unwrap();
        let summary = summarize_path(&real).expect("directory summary");
        assert!(summary.contains("minidump.dmp"));
        assert!(!summary.contains("linked.dmp"), "{summary}");
    }

    #[test]
    fn cli_parser_accepts_one_dump_or_directory_and_rejects_extra_args() {
        let args = [
            OsString::from("--crash-summary"),
            OsString::from("logs/crashes/run"),
        ];
        assert_eq!(parse_cli(&args).unwrap(), PathBuf::from("logs/crashes/run"));
        let missing = [OsString::from("--crash-summary")];
        assert!(parse_cli(&missing).is_err());
        let extra = [
            OsString::from("--crash-summary"),
            OsString::from("a"),
            OsString::from("b"),
        ];
        assert!(parse_cli(&extra).is_err());
        assert!(try_cli(&[OsString::from("vera20k.exe")]).is_none());
    }
}

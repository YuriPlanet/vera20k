# Logs and crash diagnostics

VERA20k writes one live log per run. On desktop and Android it lives in the
VERA20k folder (the working directory, or the app's data folder on Android):

- `logs/ra2.log` — the current run. Previous runs are gzipped to
  `logs/ra2-<UTC>.log.gz` at startup; a live log past 10 MB is sliced the same
  way during play. The 20 newest slices are kept.
- `logs/ra2-emergency.log` — only created when a log queue overflowed or the
  log writer thread failed. Records here were written directly, bypassing the
  writer. It starts fresh on each launch and stops at 1 MiB per run; records
  that do not fit go to stderr and are reported in the crash report.
- `logs/map-picture-<UTC>-<pid>.log`,
  `logs/map-picture-<UTC>-<pid>-emergency.log` and
  `logs/map-picture-<UTC>-<pid>-session.json` — the hidden `--map-picture` helper
  writes its own per-run live log, emergency log and session marker, isolated
  from the main game and from parallel helpers. Each helper run also writes its
  own `logs/crashes/<run>/` directory, so parallel services never share a log,
  rotate or prune each other's files, share a session, mark each other's runs as
  crashed, or prune `logs/crashes/`; helper crash directories do not count
  against the main game's crash retention slots, and the main game owns global
  crash retention and previous-run recovery. The helper resolves diagnostic mode
  and installs native crash handlers; desktop helpers go through the shared
  startup path and do start the watchdog, while the Android helper initializes
  logging itself without starting it. `map-picture-*` logs, emergency logs,
  archives and session markers older than seven days (including the old fixed
  `map-picture.log`, `map-picture-emergency.log` and `map-picture-session.json`)
  are removed by any later launch; expired `map-picture-*` crash directories are
  removed by a later main-game or capture launch.
- `logs/capture-<UTC>-<pid>.log`, `logs/capture-<UTC>-<pid>-emergency.log` and
  `logs/capture-<UTC>-<pid>-session.json` — capture harnesses (`--shell-capture`,
  `--tactical-capture`, `--replay-video`) use a fresh stream, emergency file and
  session per run, so parallel captures never rotate, truncate or prune
  `ra2.log` or its session. Capture runs never prune the main game's crash
  directories; `capture-*` and `map-picture-*` crash directories do not count
  against the main game's retention slots, and the main game owns global crash
  retention. Capture log files older than seven days are removed by any later
  launch; expired `capture-*` and `map-picture-*` crash directories are removed
  by a later main-game or capture launch.
- `logs/session.json` and `logs/crashes/<run>/` — the current session marker
  and crash reports (`report.txt`, `meta.json`, `ra2-tail.log`, `minidump.dmp`
  where available, `minidump-fallback.dmp` when a helper-timeout crash used the
  in-process fallback, plus `hang-<n>.txt` and a Windows `hang-<n>.dmp` after a
  hang). A session that did not exit cleanly is reported on the next start. Its
  `run_id` must be a single plain directory name below `logs/crashes/`; path
  separators, drive prefixes, `.` and Windows device names are refused with a
  warning instead of creating or writing a crash directory. Crash, session,
  `system.txt`/`report.txt`, `replay.txt`, tail-mirror and crash-handler/helper
  files (`signal.txt`, `report.txt`, minidump and hang dump targets) reject
  symlinks and other reparse points: existing targets open without following a
  final link, new files and temporary names are created exclusively, previous
  session records are read through the same no-follow check, and
  `--crash-history` ignores symlinked crash files. The live `ra2.log` and
  capture logs, their emergency logs, the root `except.txt`, panic log appends
  and log-archive rotation use the same no-follow rule: a symlinked target is
  rejected instead of truncated or appended to, archive names occupied by any
  existing entry (including a dangling link) are skipped, and a non-regular
  live log is left in place rather than renamed into an archive.
  `--crash-summary` likewise refuses symlinked or reparse-point paths and
  ignores linked entries inside a crash directory.
  Only directories with real crash evidence count toward crash retention and
  diagnostics export: a non-empty `signal.txt`, a non-zero `.dmp`, a `hang-*`
  or `panic-*` file, or a `report.txt` containing `status=crash`, `status=panic`
  or `status=unclean`, or a crash event (`native-crash`, `native-signal`,
  `native-fastfail`, `native-abrupt-exit`, `panic`). Normal clean-run
  directories are removed on a later main launch, so routine launches cannot
  evict real crash history.

## Native crash capture

On Windows, fatal hardware faults (access violation, illegal instruction, stack
overflow, integer divide-by-zero) are caught on the main thread by the MSVC
UCRT's top-level `_seh_filter_exe`, which runs only after inner SEH frames
decline the exception, so exceptions recovered by SEH are not captured. Worker
threads do not reach that filter; a vectored exception handler installed at the
end of the vectored list captures their fatal faults. It runs after front
handlers installed by wasmtime and other libraries for exceptions they handle,
and it accepts only fatal exception codes. The handler reserves main-thread
stack space for the stack-overflow report path, while Rust panics go through
the panic hook. Both entry points share one capture state, so only one path
writes the report. The pre-started `--crash-helper` process writes
`logs/crashes/<run>/minidump.dmp` and updates `signal.txt`/`report.txt`. If the
helper does not finish within 10 seconds, the crashing process writes a separate
`logs/crashes/<run>/minidump-fallback.dmp` with `dump_file=minidump-fallback.dmp`
in the report, so a late helper rename cannot overwrite it. For an
interactive player launch the helper then shows a native crash window listing
the error type, crash address, thread id, crash dump and crash folder, with
Close, Open crash folder and Export diagnostics actions; a Project homepage link
in the bottom-left corner opens the repository in the default browser without
uploading anything; export builds the
`.zip` archive on a worker thread, showing an exporting message while the
window stays responsive, and the same window then shows the archive path and
size instead of opening a second message box. Captures, `-SPAWN` and
other automation launches do not show it. The helper shows the window after
signalling the crashing game, so the exception handler never waits on a click,
and it reads the system language because it starts before the settings
folder's language is loaded. A normal launch creates its crash session and installs the panic hook, native
handlers and watchdog before config loading, the worker pool or the event loop;
the session is ready before `ra2.log` is rotated, so crashes during early
startup also get a report and dump. On Windows the C runtime's `abort()` reaches
the same capture path through UCRT's `SIGABRT` dispatch and writes a minidump.
Rust's `std::process::abort()` goes straight to fast-fail, which bypasses
user-mode exception handlers: the helper sees the parent exit with a fatal
status such as `0xC0000409` / `0xC0000602`, appends `event=native-fastfail`
(other fatal exit codes use `event=native-abrupt-exit`) and
`dump_status=unavailable` to `signal.txt` and `report.txt`, and an interactive
launch still shows the crash window. Process memory is already gone at that
point, so no minidump can be written for this kind of fast-fail. The
`panic_notified=` line in `report.txt` records whether a panic dialog was
actually shown: a main-thread panic (or a worker panic re-raised on the main
thread) sets it after its box, so the helper skips duplicating the report and
window; a worker panic that only wrote `event=panic` without a box still gets
`event=native-fastfail` / `event=native-abrupt-exit` and the native crash
window if the process later exits with a fatal status.

Pre-crash breadcrumbs live in a fixed 32-slot in-memory ring. They record
low-frequency `startup/*`, `lifecycle/*`, `screen/*`, `loading/*`, `save/*` and
`load/*` checkpoints (ASCII labels up to 32 bytes, integer `detail`).
`report.txt`, `hang-<n>.txt`, panic reports and native crash lines include up
to the newest 16 lines as
`breadcrumb={"age_ms":...,"label":"...","detail":...}`; signal and exception
handlers only copy from the fixed buffer without allocating. A fatal wgpu
uncaptured error adds a `gpu/oom` or `gpu/error` breadcrumb.

A fatal wgpu error before its panic appends a bounded `gpu_memory_snapshot:`
block to the log and to the panic message (so it reaches `panic-*.txt` and
the crash dialog): the wgpu error and its source, adapter identity, device
limits, the wgpu allocator report summary when the backend provides one
(total allocated and reserved bytes, allocation and block counts, and the
eight largest allocations), and every HD picture stream's pages, bytes,
budget, resident/decoding/wanted frame counts and stopped state. `frame`
is the hook clock when the page/byte counters were published;
`counts_frame` is the clock of the last periodic summary the frame counts
come from. An out-of-memory while creating an HD picture page is caught in
a wgpu `OutOfMemory` error scope: that stream releases its HD pages
(replacing them with a 1x1 placeholder so atlas page indices stay valid),
keeps drawing game-pixel pictures, records `gpu/hd_oom_fallback` and does
not end the game. If placeholder creation fails too, the log says the old
pages stay bound instead of claiming they were released; the stream still
stops. A one-time silent in-match message tells the player that high-definition
picture detail ran out of GPU memory and this session uses game-pixel
pictures. The per-stream and combined HD picture budgets
(`VERA_PICTURE_HD_BUDGET_MB`) are documented in
[picture-model-art.md](picture-model-art.md). A fatal wgpu out-of-memory
also requests the current-run OS GPU event query.

A hang raises no exception, so the watchdog records it separately. When the
main loop has no heartbeat for more than 10 seconds (60 seconds while loading,
or 30 seconds during a `sim_expected_long` simulation) and has not recovered,
the watchdog writes `hang-<n>.txt` into this run's crash directory with the
stall kind, duration, heartbeat snapshot and `stall=` line, and asks the same
pre-started helper to write an all-thread dump `hang-<n>.dmp` of the still
running game. A hand-off job outstanding past the threshold, or a simulation
job with no fresh `sim_progress` past the threshold, is classified as
`gpu-handoff` / `sim-tick` independently of main-loop progress (the log line
starts `worker stalled ...`), so a stuck worker is still reported while the
event loop keeps servicing window messages. The Loading and
`sim_expected_long` thresholds and the modal, sleeping and shutdown
suppressions apply to these worker stalls as well. Each continuous stall is captured once; a later stall after
recovery gets a new sequence number. A run keeps at most 3 hang dumps and starts
a new one only when the existing hang dumps plus the 64 MB per-dump limit stay
within 128 MB; beyond that it writes only `hang-<n>.txt` with
`dump_status=skipped_run_limit`. The helper continues serving later crash
requests after writing the hang dump. When the helper is unavailable or reports
a failure the game tries an in-process dump; when the helper times out, the
current request is not raced in-process and later hang requests use the
in-process fallback instead of reusing the helper's hang channel. Dump
failures, timeouts and size-limit skips are recorded in `dump_status=` in
`hang-<n>.txt`. On an interactive Windows launch, after the helper finishes
`hang-<n>.txt` and `hang-<n>.dmp` it opens the same native dialog style as the
crash window, headed "VERA20k is not responding", showing the stall kind,
duration, hang report and dump details, with buttons to keep waiting, open the
crash folder, or export diagnostics. The window runs on its own thread in the
helper so the helper keeps serving later dump and crash requests. Hang capture
never ends the game. Non-interactive launches and platforms without the
helper show no window: Linux, macOS and Android write only `hang-<n>.txt` and
no dump. Modal dialogs, sleeping and normal shutdown do not trigger hang
capture.

On Linux, macOS and Android, `SIGSEGV`, `SIGBUS`, `SIGILL`, `SIGFPE` and
`SIGABRT` are recorded by a signal handler in
`logs/crashes/<run>/signal.txt` (signal number, `si_code`, address and thread
id), then the process exits non-zero. At startup the handler arms a pre-built
minidump template (`minidump.tmp`) with the system info, module list (from
`/proc/self/maps` on Linux/Android or dyld on macOS) and one thread entry. On
a fatal signal the handler first writes the signal line and breadcrumbs to
`signal.txt` and appends `status=crash` with the same event and breadcrumbs to
`report.txt`, before touching the dump; it then patches only the exception
stream, thread id and x64 or arm64 register context in the template with
`pwrite`, syncs the file and renames it to `logs/crashes/<run>/minidump.dmp`.
It finally appends `dump_status=ok (minidump.dmp)` to `report.txt`, or
`failed` / `unavailable` if arming, writing or renaming failed, and syncs both
descriptors. Both the Unix fatal-signal path and the Windows native-crash path
finish `report.txt` with `write_status=ok` when the signal line, report
event/breadcrumbs and dump status were written completely, or
`write_status=failed (...)` naming the incomplete signal, report or general
crash evidence. A slow or blocked dump therefore cannot hide the signal and
report evidence. A separate `durability_status=ok|failed` records whether the
final `fsync`/`FlushFileBuffers` completed; it is intentionally separate from
`write_status` because a successful write can still fail to reach storage.
This durability line is appended after the flush and is itself best-effort, so
a failed flush may leave it missing or not persisted.
Signals map to Windows exception codes (`0xC0000005`
access violation, `0xC0000006` in-page error, `0xC000001D` illegal instruction,
`0xC0000094` integer divide by zero, `0xC0000409` fail-fast). The template
reserves a 64 KiB stack range on Linux/Android; on a fatal signal the handler
reads up to 64 KiB from the page-aligned stack pointer through
`/proc/self/mem`, writes it into the dump's MemoryList stream and patches the
memory descriptor. macOS has no equivalent file interface, so its dump still
holds only the register context and module list. A clean exit removes the
unused `minidump.tmp`. Unix dumps on every platform omit other threads' stacks;
use an external debugger (for example `gdb` catching the signal and running
`gcore`) when a full memory dump is needed. `signal.txt` also records
the x64 or arm64 registers, and on Linux the main executable's `image_bias`:
subtract `image_bias` from `rip` before passing it to `addr2line` or
`llvm-symbolizer` on a PIE build. After recording the report the handler exits
directly with `128 + signal`, so these caught signals do not go through the
system's default core-dump path.

On Windows, a fatal error (including a Rust panic) or startup failure uses the
same self-drawn window layout as the native crash dialog: the first message
paragraph as the subtitle, the remaining details wrapped in the panel, the crash
folder row with Copy and Open crash folder when a crash folder exists, Export
diagnostics and Close buttons, and the Project homepage link. The window keeps
the same fixed size as the native crash dialog; a message taller than the panel
scrolls with the mouse wheel, arrow keys, or Page Up/Page Down instead of being
cut off.
Choosing export shows the archive path and size in the same window. On other
platforms, or when
the Windows window cannot be created, an error dialog shows the log and crash
directory paths and asks whether to export a diagnostics package now; choosing
export shows where the package was saved. The command-line export below is
always available as well.

## Line format

```text
[2026-12-22T21:24:31.482Z +8493.412 I main f=234772 t=119252 vera_ai] message
```

- `2026-12-22T21:24:31.482Z`: wall-clock time in UTC, with milliseconds.
- `+8493.412`: seconds since this process started, on the same monotonic clock
  the watchdog heartbeat uses. Use it to match a log line to a watchdog report
  even if the system clock changed.
- `I`: level (`E` error, `W` warning, `I` info, `D` debug, `T` trace).
- `main`: thread name. Named VERA20k threads include `main`, `sim`, `handoff`,
  `audio`, `log-writer` and `watchdog`; unnamed threads from other libraries
  show `unnamed`.
- `f=234772 t=119252`: optional render-frame and simulation-tick counters. They
  appear once a frame or tick has run; startup records omit them.
- `vera_ai`: log target. Split-crate names are mapped to the stable targets used
  before the crate split, so existing `RUST_LOG` rules still match.
- Everything after `] ` is the message.

## Filtering with `RUST_LOG`

The file log defaults to `info,wgpu_hal=error`. Set `RUST_LOG` before starting
to change it. The syntax is the same as `env_logger`:

- `RUST_LOG=debug` — all debug records.
- `RUST_LOG=warn,vera_ai=debug` — warnings everywhere, VERA AI detail from the
  `vera_ai` target.
- `RUST_LOG=vera20k_core::sim=trace,wgpu_hal=error` — the longest matching
  target prefix wins.
- `RUST_LOG=info/desync` — only messages containing `desync` (filter by message
  text).

VERA AI decision lines (`vera_ai`) are debug detail and are hidden at the
default level; team coordinator posture changes remain info milestones.
Dependency HTTP/WebSocket clients (`ureq`, `tungstenite`) are capped at info so
credentials are never logged even under `trace`.

## Diagnostic mode

Set `VERA_DIAGNOSTIC=1` or start the game with `--diagnostic` for a bounded
high-frequency session: the watchdog writes a `heartbeat` INFO line (target
`diagnostic`) once a second, and renderer pass summaries drop from 60 seconds
to 5 seconds while the mode is active. Combine it with `RUST_LOG` when a
specific module needs more detail.

The mode turns itself off after 600 seconds or 10 MB of new log output,
whichever comes first. `VERA_DIAGNOSTIC_TTL=<seconds>` overrides the time limit
and is clamped to 30–3600 seconds. The log records
`diagnostic mode auto-disabled after <N>s` when it expires; `session.json`,
`meta.json`, crash reports and exported packages record whether the mode is
still active (`"diagnostic"` / `diagnostic_mode=`). It does not change gameplay
or online traffic.

## System events (`system.txt`)

When the previous session did not exit cleanly, the next start spawns a
background `diagnostics-<run>` thread that queries the OS for GPU/display
events around the crash window: from 60 seconds before the previous log's last
write to 30 seconds after startup. A GPU device loss during the current session
triggers the same collection for that run. Each query attempt waits at most
10 seconds; after the command exits, collecting stdout/stderr waits at most
0.5 seconds each in case a grandchild keeps a pipe open. A fallback attempt
gets its own 10-second budget (about 22 seconds worst case). Collection keeps at most 200
matching events and never blocks startup or opens a console window.

- **Windows:** the Event Log API (`EvtQuery`/`EvtRender`) is preferred, with
  `wevtutil ... /f:xml` as a fallback. Providers include `nvlddmkm`, `Display`,
  `dxgkrnl`, `WHEA-Logger` and `Kernel-Power`.
- **Linux:** `journalctl -k --since @<epoch> --until @<epoch>` (UTC) with
  `/var/log/kern.log` as a fallback, filtered for NVRM/Xid, amdgpu, i915, DRM,
  Wayland and PipeWire lines.
- **macOS:** `log show` for IOAccelerator/GPU/Metal/NVRM messages, preferring
  `--timezone utc`; when that is unavailable the fallback converts the query
  window to local time and marks the report `time_zone=local`.

`logs/crashes/<run>/system.txt` always starts with the UTC query window, source,
event timestamp time zone (`time_zone=UTC|local`) and status; local-time
fallbacks describe the timestamp handling in `note=`. It contains matching
events, an explicit `no matching events in the query window`, or
`status=unavailable` with
the reason (for example permission denied). An empty file is evidence too: some
driver freezes leave no Xid or TDR event, so pair it with the watchdog lines and
GPU driver version.

## Exporting a diagnostics package

Run the game executable from the VERA20k folder:

```text
vera20k --export-diagnostics [ARCHIVE] [--quiet] [--include-replay] [--no-dumps]
```

Without `ARCHIVE`, the package is written to `logs/diagnostics-<UTC>.zip`. A
destination without a `.zip` suffix gets one appended; an existing directory
receives the default filename inside it. On success stdout is exactly one JSON
line:

```json
{"exported_to":".../logs/diagnostics-<UTC>.zip","files":["logs/ra2.log","..."],"size_bytes":12345}
```

`exported_to` is the absolute path of the ZIP archive and `size_bytes` is the
archive file size. A human-readable summary goes to stderr; `--quiet` suppresses
only that summary. Errors exit non-zero, print to stderr and leave stdout empty.
Export collects files in a temporary directory beside the destination, writes
the ZIP to another temporary file in the same directory, and only then replaces
the destination; a failure removes the temporary file without deleting or
truncating an existing archive. Export refuses symlinked log directories, log
and session files, crash-directory entries, `replay.txt` references and
`VERA.INI`.
Input files are opened through a directory-handle anchored no-follow chain, so
renaming a `logs/`, `crashes/` or `replays/` parent to a symlink/reparse point
during export cannot redirect the read. On Unix only root-managed first-level
system links (such as macOS `/var` and `/tmp`) are resolved first; other parent
symlinks remain rejected. On every platform, paths containing `..` are rejected
instead of being normalized lexically. Diagnostics staging files use the same
final-handle checks.

The package collects the current run's live log (`ra2.log`, an active
`map-picture-<UTC>-<pid>.log` or `capture-<UTC>-<pid>.log`), other fixed log
streams when present (`ra2.log` and legacy `map-picture.log`), up to four recent
`map-picture-*` streams and up to four recent `capture-*` streams found in
`logs/` (so a standalone `--export-diagnostics` run also includes recent helper
and capture logs), their emergency logs when present, up to five recent
`.log.gz` archives in total
(unpacked as redacted text; archives larger than 8 MiB keep their newest 8 MiB
tail starting at a log-line boundary; compressed archives over 64 MiB or over
64 MiB of decoded work are omitted), `session.json`/`*-session.json`, up to three
recent main crash directories (the current run first) and up to two
helper/capture crash directories (including minidumps), environment information,
selected graphics/audio/network fields from `VERA.INI`, and a `README.txt`
describing each item. The payload is capped at 256 MiB; files that would
exceed the cap are omitted and listed in `README.txt` (text evidence is kept
ahead of minidumps). Live `.log` files larger than 8 MiB keep their newest
8 MiB tail (starting at a log-line boundary when possible and preceded by a
`[diagnostics log head truncated]` marker); other text files larger than 8 MiB
keep their first 8 MiB followed by a `[diagnostics text truncated]` marker.
When the game saves a replay it records its path relative
to the game root in `logs/replay.txt` and the current crash directory's
`replay.txt` (for example `replays/replay_tick123_1760000000.vrep`; older
`.json`, `.json.gz` and `.rep` references are still accepted), and appends `replay=recorded (see replay.txt)` to
the live run's `report.txt` as a status line; export reads the referenced path
from the separate `replay.txt`, not from `report.txt`. Replay files are copied only
with `--include-replay`, must be at most 64 MiB each, and count toward the same
total cap; larger replays are omitted and listed in `README.txt`. Otherwise
only that reference is kept. Export resolves
references only inside the game's own `replays/` directory and refuses absolute
paths, `..`, symlinks and non-replay extensions. `--no-dumps`
omits binary minidumps and hang dumps while keeping text reports, the crash
directory file list and a README note that each omitted dump was skipped by
request. Clicking **Export diagnostics** in the native crash or hang window
uses the dialog preset: replay files and binary dumps are both included
within the same cap. Home-directory prefixes are rewritten as `~`;
`Authorization`/`Bearer` values, launch tickets, relay grants and
token/password fields become `<redacted>`. OS event text may still contain
hostnames, addresses, process names or hardware identifiers; review `system.txt`
and binary minidumps before sharing the package. Nothing is uploaded
automatically.

## Summarizing a local crash

```text
vera20k --crash-summary <crash-dir | dump-file>
```

`--crash-summary` prints a local, read-only report to stdout and exits non-zero
with a message on stderr for a missing path, bad option or malformed dump. For
a crash directory it lists the files, the key `report.txt` / `hang-<n>.txt`
status lines (`status`, `event`, `kind`, `stalled_s`, `dump_status`,
`write_status`, `durability_status`, crash `code`/`addr`/`tid`) and a summary of every `.dmp` in it. For a minidump
(Windows or Unix) it reads the MDMP header, system architecture, exception
stream, x64 or arm64 register context and module list without a debugger, then
reports the exception code, address, thread id and `crash_location` as
`module.dll+0xOFFSET`; a dump with a MemoryList stream also prints a
`memory: <bytes> in <ranges> range(s) ...` summary. Helper-written crash dumps
and in-process timeout fallback dumps may have no exception stream; in
directory mode the summary then takes
`code`/`addr`/`tid` from `report.txt`'s `event=native-crash` (or
`event=native-fastfail` / `event=native-abrupt-exit`) line, notes that source,
and still resolves the address against the dump's modules. A hang dump has no
exception stream and is labeled as a live-process dump. Malformed or truncated
dumps are rejected instead of panicking; nothing is uploaded or modified.
Symlinked or reparse-point paths and linked entries inside a crash directory
are refused or ignored, and a dump larger than the 64 MB writer limit is
rejected from its file size without reading it into memory. Pass the reported
address or module offset to the local symbolizer listed below for source
lines.

## Local crash history

```text
vera20k --crash-history [--limit N] [--dir <logs/crashes>] [--json]
```

`--crash-history` lists recent crash, hang, panic and unclean-session records
in `logs/crashes/` (or the directory given with `--dir`). It shows the newest
10 by default; `--limit` accepts 1–100. Each record prints one summary line
(time, kind, `event`/`code`/`addr`/`tid`, hang count, dump file and size, run
ID, plus non-`ok` `write_status`/`durability_status` fields when present) plus its crash directory path;
`--json` prints the same fields in a machine-readable form, including
`write_status` and `durability_status` fields (`null` when absent). A hang record takes `event` from its newest
`hang-<n>.txt` instead of the session's initial `event=running` or later
`clean-exit`. Clean sessions without hang records are omitted.

## Release symbols

Release builds made by `.github/workflows/release.yml` keep function names and
line tables (`-Cdebuginfo=1`) in the final `shipping` PGO pass, then archive
the debug information separately and strip it from the shipped program:

| Platform | Archived symbols | Symbolication |
|---|---|---|
| Windows | `vera20k.pdb` | `llvm-symbolizer --obj=vera20k.exe --pdb=vera20k.pdb 0xADDRESS` |
| macOS | `vera20k.dSYM` | `atos -o vera20k.dSYM/Contents/Resources/DWARF/vera20k -arch arm64 -l LOAD_ADDRESS 0xADDRESS` |
| Linux | `vera20k.debug` (from `objcopy --only-keep-debug`) | `addr2line -e vera20k.debug -f -C 0xADDRESS` |

On Linux x64 the final pass also sets `-Cstrip=none`, because Cargo would
otherwise strip the line tables while it links the game. The release build fails
if that archive has no line tables for the game, or if the shipped program still
contains any. Linux ARM64 archives give function names without line numbers:
with line tables, its 16 GB build runner most likely ran out of memory.

The archive is uploaded as the workflow artifact
`symbols-vera20k-<version>-<platform>-<stamp>-<sha>` and kept for 90 days.
Workflow artifacts follow the repository's access; in this public repository
they are downloadable workflow artifacts, so do not attach them to a release or
issue. `metadata.json` records the target, version, build
stamp, commit, program and symbol SHA-256 values, plus the native identity
(PDB GUID/age, Mach-O UUID, or ELF build-id) for the pre-signing build.
Platform code-signing steps can change the executable bytes after collection;
match symbols by their debug identifiers (PDB GUID/age, Mach-O UUID, or ELF
build-id), which signing preserves. `README.txt` lists the matching commands.
Installers never contain PDB, dSYM or `.debug` files. Symbols can expose source
paths and internal names; treat them as optional build artifacts rather than
shipped files.

## Queue, flush and overflow

Records enter a bounded queue of 8192 lines and are written on the `log-writer`
thread in batches, flushed at least every 50 ms; errors flush immediately.
`Error` and `Fatal` records use a separate 64-line priority queue. If the normal
queue is full, `Info`, `Debug`, `Warning` and `Trace` records are dropped and the
next batch writes `dropped N log records (log queue full)`. If the priority
queue is full, the error is appended directly to `logs/ra2-emergency.log` and the
log later notes `error queue overflowed`; crash reports then carry
`log_incomplete=true`, `log_dropped_records` and `log_error_overflow`. When
the emergency file reaches its 1 MiB cap, further overflow records are written
to stderr and the report sets `log_emergency_capped=true`.

Failed log file writes increment `log_write_failures` and
`log_lost_write_lines`; failed flushes increment `log_write_failures`. Either
makes `log_incomplete=true`. A flush waits for the normal and priority queues
separately, so priority errors written after the request cannot acknowledge
earlier normal records that are still queued. If the writer thread panics, or
the emergency log cannot be written at all, the report sets
`log_writer_panicked=true` or `log_emergency_failed=true` and
`log_incomplete=true`. The watchdog also writes an emergency alert when
the log writer is stuck in a flush for more than two seconds, even if the queue
is empty.

On normal shutdown a flush waits at most two seconds; the panic hook waits up to
five seconds per flush. A media failure or a stuck disk therefore cannot stop
the game or crash reporting forever.

## Browser build

The browser has no local log files, session files or crash directory, and it
does not start the watchdog or log-writer threads. Its logger writes to the
browser console and a fixed in-memory ring (at most 256 KiB and 4096 lines).
The page footer's **Copy diagnostics** includes the engine log, and **Download
log** saves the ring as `vera20k-browser-log.txt`. The same ring receives panic
lines from the page's panic hook. Reloading the page clears it.

## First things to check in a report

1. Search `logs/ra2.log` for `watchdog` (which component stalled and for how
   long) and for `dropped`, `error queue overflowed` or
   `diagnostic mode auto-disabled`.
2. Check `logs/crashes/<latest>/report.txt`: `event`, `dump_status`, `diagnostic`,
   heartbeat JSON and whether the log was incomplete. The header starts with
   `status=running`; a later `status=` line (`crash`, `panic`, `clean` or
   `unclean`) is the run's final state.
3. Open `logs/crashes/<latest>/system.txt` and read its UTC window, source and
   matched GPU/display events (or the explicit no-match/unavailable reason).
   Then compare the GPU driver version with the vendor's fixes or known Xid/TDR
   reports.
4. Look for the last lines before the freeze or exit in `logs/ra2.log` and
   `ra2-tail.log`. For an issue report, include `logs/ra2.log`,
   `logs/session.json`, `logs/crashes/<run>/report.txt` and `system.txt`, or
   attach the local `--export-diagnostics` package instead of uploading
   anything automatically.

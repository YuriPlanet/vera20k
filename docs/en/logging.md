# Logs and crash diagnostics

VERA20k writes one live log per run. On desktop and Android it lives in the
VERA20k folder (the working directory, or the app's data folder on Android):

- `logs/ra2.log` — the current run. Previous runs are gzipped to
  `logs/ra2-<UTC>.log.gz` at startup; a live log past 10 MB is sliced the same
  way during play. The 20 newest slices are kept.
- `logs/ra2-emergency.log` — only created when a log queue overflowed or the
  log writer thread failed. Records here were written directly, bypassing the
  writer.
- `logs/session.json` and `logs/crashes/<run>/` — the current session marker
  and crash reports (`report.txt`, `meta.json`, `ra2-tail.log`, minidump on
  Windows where available). A session that did not exit cleanly is reported on
  the next start.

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

`VERA_DIAGNOSTIC=1` is reserved for the planned diagnostic mode (high-frequency
heartbeat/renderer statistics with a bounded duration); this build does not read
it yet.

## Queue, flush and overflow

Records enter a bounded queue of 8192 lines and are written on the `log-writer`
thread in batches, flushed at least every 50 ms; errors flush immediately.
`Error` and `Fatal` records use a separate 64-line priority queue. If the normal
queue is full, `Info`, `Debug`, `Warning` and `Trace` records are dropped and the
next batch writes `dropped N log records (log queue full)`. If the priority
queue is full, the error is appended directly to `logs/ra2-emergency.log` and the
log later notes `error queue overflowed`; crash reports then carry
`log_incomplete=true`, `log_dropped_records` and `log_error_overflow`.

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
   long) and for `dropped` or `error queue overflowed`.
2. Check `logs/crashes/<latest>/report.txt`: `event`, `dump_status`, heartbeat
   JSON and whether the log was incomplete.
3. Look for the last lines before the freeze or exit in `logs/ra2.log` and
   `ra2-tail.log`; send those files with your report.
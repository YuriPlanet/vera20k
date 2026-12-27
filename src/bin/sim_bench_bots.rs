//! sim-bench's bot seats (`--bot N=FILE`, skirmish): bot modules (RFC 0001
//! 6j) on computer seats, seated through the launch as a game seats them,
//! and what each did over the run.
//!
//! The bots' folder becomes the Bots folder the launch reads them from, as
//! `vera20k-play --bot` does, so every file must be in one folder. After
//! each frame, outside the timed advance, the run prints the modules' log
//! lines (`module_log`), so none is lost to the kept log's
//! [`LOG_KEPT`] lines, and samples each running bot's `on_frame`
//! operations. At the end it prints one `bot` and one `bot_audit` line per
//! seat ([`BotWatch::report`]).

use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use vera20k_core::sim::ext_state::{BotHelp, LOG_KEPT, ModuleSource};
use vera20k_core::sim::world::Simulation;
use vera20k_core::skirmish_launch::{
    BotSeat, BotSeatPolicy, MAX_BOT_FILE_NAME, SkirmishLaunchSession, computer_house_name,
    valid_bot_file_name,
};

/// `--bot`'s value: (computer seat from 1, the bot file).
pub(super) fn parse(value: &str, seated: &[(usize, PathBuf)]) -> Result<(usize, PathBuf), String> {
    let (seat, file) = value
        .split_once('=')
        .and_then(|(seat, file)| Some((seat.parse::<usize>().ok()?, file)))
        .filter(|(seat, file)| *seat > 0 && !file.is_empty())
        .ok_or("--bot must be N=FILE with N a computer seat from 1")?;
    if seated.iter().any(|(listed, _)| *listed == seat) {
        return Err(format!("--bot {seat}: the seat already has a bot"));
    }
    Ok((seat, file.into()))
}

/// Seats `bots` on `session`'s computers (`Computer<seat>`): the files'
/// folder becomes the Bots folder, and each seat gets its file's name and
/// digest. Without bots it changes nothing.
pub(super) fn seat(
    session: &mut SkirmishLaunchSession,
    bots: &[(usize, PathBuf)],
    standard: &[usize],
) -> Result<(), String> {
    if bots.is_empty() {
        return Ok(());
    }
    let mut folder = None;
    let mut seats = Vec::new();
    for (seat, path) in bots {
        let (dir, file) = bot_file(*seat, path)?;
        if folder.get_or_insert_with(|| dir.clone()) != &dir {
            return Err("every --bot file must be in one folder".into());
        }
        let computer = session.opponents.get(seat - 1).ok_or_else(|| {
            format!(
                "--bot {seat}: the match seats {} computer houses",
                session.opponents.len()
            )
        })?;
        seats.push((computer.raw_slot_index, file));
    }
    vera20k_core::bot_files::set_bots_dir(folder);
    let seats = seats
        .into_iter()
        .zip(bots)
        .map(|((raw_slot_index, file), (seat, _))| {
            let sha256 = vera20k_core::bot_files::digest_of(&file)
                .map_err(|error| format!("--bot {seat}: {error}"))?;
            Ok(BotSeat {
                raw_slot_index,
                file,
                sha256,
                policy: if standard.contains(seat) {
                    BotSeatPolicy::StandardPlayer
                } else {
                    BotSeatPolicy::Compatibility
                },
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    session.set_bot_seats(seats)
}

/// The folder and file name of seat `seat`'s bot file `path`.
fn bot_file(seat: usize, path: &Path) -> Result<(PathBuf, String), String> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("--bot {seat}={}: no file name", path.display()))?;
    if !valid_bot_file_name(name) {
        return Err(format!(
            "--bot {seat}={}: a bot file name ends in .wasm and has at most {MAX_BOT_FILE_NAME} \
             ASCII letters, digits, '-', '_', '.' or spaces, starting with a letter or digit",
            path.display()
        ));
    }
    let dir = std::path::absolute(path)
        .map_err(|error| format!("--bot {seat}={}: {error}", path.display()))?
        .parent()
        .map(PathBuf::from)
        .unwrap_or_default();
    Ok((dir, name.to_owned()))
}

/// One bot seat and what its bot did so far.
struct Watched {
    /// The computer seat, from 1 (`--bot`'s N).
    seat: usize,
    /// The seat's `raw_slot_index`: the bot's [`ModuleSource::Bot`], and,
    /// plus one, the seat the game's notices name ("on seat 2").
    raw_slot_index: u8,
    file: String,
    sha256: String,
    /// `on_frame` operations of every frame the bot ran.
    ops: Operations,
    /// The frame it stopped in, counted from 1, and why.
    stopped: Option<(u64, String)>,
    /// Every `ControlDomains` bit its house had after any frame.
    domains_seen: i64,
}

/// The run's bot seats ([`seat`]), watched frame by frame.
pub(super) struct BotWatch {
    seats: Vec<Watched>,
}

impl BotWatch {
    /// The bot seats `session` launched, `None` without any.
    pub(super) fn new(session: &SkirmishLaunchSession) -> Option<Self> {
        let seats: Vec<Watched> = session
            .bot_seats()
            .iter()
            .filter_map(|bot| {
                let seat = session
                    .opponents
                    .iter()
                    .position(|computer| computer.raw_slot_index == bot.raw_slot_index)?;
                Some(Watched {
                    seat: seat + 1,
                    raw_slot_index: bot.raw_slot_index,
                    file: bot.file.clone(),
                    sha256: bot.sha256.clone(),
                    ops: Operations::default(),
                    stopped: None,
                    domains_seen: 0,
                })
            })
            .collect();
        (!seats.is_empty()).then_some(Self { seats })
    }

    /// Writes the modules' log lines kept since the last call to `out`,
    /// one `module_log` line each, as logged during frame `frame`. The
    /// engine keeps [`LOG_KEPT`] lines; when a frame filled them, a line
    /// says older ones may be lost.
    pub(super) fn drain_log(
        &self,
        sim: &mut Simulation,
        frame: u64,
        out: &mut impl Write,
    ) -> std::io::Result<()> {
        let lines = sim.ext_modules_mut().take_log();
        if lines.len() >= LOG_KEPT {
            writeln!(
                out,
                "module_log tick={frame} (the log is full: older lines of this frame may be lost)"
            )?;
        }
        for line in lines {
            writeln!(
                out,
                "module_log tick={frame} {}",
                line.replace('\r', "\\r").replace('\n', "\\n")
            )?;
        }
        Ok(())
    }

    /// How the game's messages number the bot seats: "--bot 1 is seat 2".
    pub(super) fn seat_names(&self) -> String {
        self.seats
            .iter()
            .map(|watched| {
                format!(
                    "--bot {} is seat {}",
                    watched.seat,
                    u16::from(watched.raw_slot_index) + 1
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// After frame `frame` (counted from 1; 0 for the load): writes the
    /// modules' new log lines to `out`, then samples each running bot.
    pub(super) fn observe(
        &mut self,
        sim: &mut Simulation,
        frame: u64,
        out: &mut impl Write,
    ) -> std::io::Result<()> {
        self.drain_log(sim, frame, out)?;
        if frame == 0 {
            return Ok(());
        }
        let modules = sim.ext_modules();
        let status = modules.status();
        let ops = modules.last_frame_ops();
        for watched in &mut self.seats {
            if let Some(house) = modules.claims().bot_house(watched.raw_slot_index) {
                watched.domains_seen |= modules.claims().mask(house);
            }
            if watched.stopped.is_some() {
                continue;
            }
            let source = ModuleSource::Bot(watched.raw_slot_index);
            let Some(slot) = status.iter().position(|(listed, _)| *listed == source) else {
                continue;
            };
            match &status[slot].1 {
                Some(reason) => watched.stopped = Some((frame, reason.clone())),
                None => watched.ops.push(ops.get(slot).copied().unwrap_or(0)),
            }
        }
        Ok(())
    }

    /// One `bot` line and one `bot_audit` line per seat, in seat order.
    pub(super) fn report(&self, sim: &Simulation, out: &mut impl Write) -> std::io::Result<()> {
        let modules = sim.ext_modules();
        let help = modules.bot_help();
        for watched in &self.seats {
            let ops = &watched.ops;
            let house = modules.claims().bot_house(watched.raw_slot_index);
            let domains = house.map_or(0, |house| modules.claims().mask(house));
            let (stopped, stop_tick, reason) = match &watched.stopped {
                Some((frame, reason)) => (
                    "yes",
                    frame.to_string(),
                    serde_json::to_string(reason).unwrap_or_default(),
                ),
                None => ("no", "-".to_owned(), "-".to_owned()),
            };
            writeln!(
                out,
                "bot seat={} house={} launch_seat={} file={} sha256={} stopped={stopped} \
                 stop_tick={stop_tick} frames={} ops_p50={} ops_p99={} ops_max={} \
                 domains=0x{domains:x} domains_seen=0x{:x} reason={reason}",
                watched.seat,
                computer_house_name(watched.seat - 1),
                u16::from(watched.raw_slot_index) + 1,
                watched.file,
                watched.sha256,
                ops.frames,
                ops.percentile(0.50),
                ops.percentile(0.99),
                ops.max,
                watched.domains_seen,
            )?;
            let source = ModuleSource::Bot(watched.raw_slot_index);
            let counts = help
                .iter()
                .find(|(listed, _)| *listed == source)
                .map_or(BotHelp::default(), |(_, counts)| *counts);
            let controls = house
                .and_then(|house| u32::try_from(house).ok())
                .map(|house| modules.held().house_controls(house))
                .unwrap_or_default();
            writeln!(
                out,
                "bot_audit seat={} add_money={} add_money_credits={} ignore_prerequisites={} \
                 instant_production={} ignore_prerequisites_end={} instant_production_end=0x{:x}",
                watched.seat,
                counts.add_money,
                counts.add_money_credits,
                counts.ignore_prerequisites,
                counts.instant_production,
                u8::from(controls.ignore_prerequisites),
                controls.instant_production,
            )?;
        }
        Ok(())
    }
}

/// A successful bot frame can spend at most BOT_FRAME_BUDGET operations.
/// Count exact values in pages of 256, allocating only the pages a bot hits.
/// A page with many distinct samples stays small until one value repeats
/// more than 255 times. No per-frame history or sorted copy is needed.
#[derive(Default)]
struct Operations {
    pages: BTreeMap<u64, Page>,
    frames: u64,
    max: u64,
}

enum Page {
    Small(Box<[u8; 256]>),
    Wide(Box<[u64; 256]>),
}

impl Operations {
    fn push(&mut self, value: u64) {
        self.frames += 1;
        self.max = self.max.max(value);
        let page = self
            .pages
            .entry(value / 256)
            .or_insert_with(|| Page::Small(Box::new([0; 256])));
        let bin = (value % 256) as usize;
        if let Page::Small(counts) = page {
            if counts[bin] < u8::MAX {
                counts[bin] += 1;
                return;
            }
            *page = Page::Wide(Box::new(counts.map(u64::from)));
        }
        if let Page::Wide(counts) = page {
            counts[bin] += 1;
        }
    }

    fn percentile(&self, fraction: f64) -> u64 {
        let mut rank = super::percentile_rank(self.frames, fraction);
        for (&page, counts) in &self.pages {
            for bin in 0..256 {
                let n = match counts {
                    Page::Small(v) => u64::from(v[bin]),
                    Page::Wide(v) => v[bin],
                };
                if rank < n {
                    return page * 256 + bin as u64;
                }
                rank -= n;
            }
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vera20k_core::sim::ext_state::BOT_FRAME_BUDGET;

    #[test]
    fn bot_statistics_match_sorting_across_page_and_counter_boundaries() {
        let mut ops = Operations::default();
        let mut sorted = Vec::new();
        for batch in [
            vec![],
            vec![256],
            vec![0, 255, 257, BOT_FRAME_BUDGET, 256],
            vec![255; 254],
            vec![255; 1],
            vec![255; 100_000],
        ] {
            for value in batch {
                ops.push(value);
                sorted.push(value);
            }
            sorted.sort_unstable();
            assert_eq!(ops.frames, sorted.len() as u64);
            assert_eq!(ops.max, sorted.last().copied().unwrap_or(0));
            for p in [0.0, 0.50, 0.99, 1.0] {
                let index = ((sorted.len() as f64 - 1.0) * p).round() as usize;
                assert_eq!(ops.percentile(p), sorted.get(index).copied().unwrap_or(0));
            }
        }
        assert_eq!(ops.pages.len(), 3);
    }

    #[test]
    fn a_million_bot_frames_only_allocate_the_operation_range() {
        let mut ops = Operations::default();
        for _ in 0..2 {
            for value in (0..BOT_FRAME_BUDGET).rev() {
                ops.push(value);
            }
            assert_eq!(ops.pages.len() as u64, BOT_FRAME_BUDGET.div_ceil(256));
            assert!(
                ops.pages
                    .values()
                    .all(|page| matches!(page, Page::Small(_)))
            );
        }
        assert_eq!(ops.frames, 2 * BOT_FRAME_BUDGET);
        assert_eq!(ops.percentile(0.5), BOT_FRAME_BUDGET / 2);
        assert_eq!(ops.percentile(0.99), BOT_FRAME_BUDGET * 99 / 100 - 1);
        assert_eq!(ops.max, BOT_FRAME_BUDGET - 1);
    }
}

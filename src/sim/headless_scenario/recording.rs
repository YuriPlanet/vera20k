//! Plays a CnCNet client's recording (`.yrrp`) from its settings and orders,
//! by the rules of the client that made it.
//!
//! A recording holds no game state, so whatever cannot be reproduced exactly
//! is refused by name before the match starts, never guessed.

mod objects;

use std::path::Path;

use anyhow::{Context, Result, anyhow, ensure};

use super::{HeadlessLaunch, HeadlessScenario, SIM_TICK_MS, ScenarioPlugins, load_map_with_inputs};
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::map::ext_module_pack;
use crate::map::map_file::MapFile;
use crate::map::source::{LoadedMap, LoadedMapSource};
use crate::rules::personal_rules::PersonalRules;
use crate::rules::recording_rules::RecordingRules;
use crate::sim::command::{
    CommandEnvelope, CommandRecord, OPTIONS_OPCODE, PRODUCE_OPCODE, RECORDED_CHAT_DRAWS_OPCODE,
};
use crate::sim::native_identity::FRESH_SCENARIO_NATIVE_ID_SEED;
use crate::sim::replay::yrrp::{RecordedEvent, RecordedFrame, RecordedPlayer, Recording, archives};
use crate::sim::rng::SimRng;
use crate::sim::scenario_bootstrap::MatchLaunchDescriptor;
use crate::sim::scenario_session::{ScenarioGameMode, TiberiumFlags};
use crate::skirmish_launch::{
    LaunchCountry, LaunchStartPosition, SkirmishHumanSlot, SkirmishLaunchMode,
    SkirmishLaunchSession, battle_session,
};
use crate::util::ini_roots::IniRoots;
use crate::util::phobos_launch::PhobosSetting;
use objects::{Named, RecordedObjects};

/// The client's name for the map it embeds.
const MAP_FILE: &str = "spawnmap.ini";
const BATTLE: i32 = 1;
/// How far ahead of the match the client sends its orders. The recorded frames
/// already hold every order's delay; only the wait before the score reads it.
const MAX_AHEAD: i32 = 10;

/// The original's SAVEGAME event.
const SAVE_GAME_EVENT: u8 = 0x1d;

/// `RuleSet::client_opening_ids` was measured on matches of two. With more
/// players the first objects could have other IDs.
const PLAYERS: usize = 2;

/// How long an order that misses its object still points to a wrong start: in
/// every recording tried, all orders of these frames found theirs. Later, and
/// sooner in a match without bases, the two matches may just have drifted
/// apart, which [`RecordingRun`] counts.
const OPENING_FRAMES: u32 = 400;

/// What a played recording did.
#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize)]
pub struct RecordingRun {
    pub client: &'static str,
    /// False when the recording was cut off, and so played only up to there.
    pub complete: bool,
    /// The recorded frames, all of them played.
    pub frames: u32,
    pub orders: u32,
    /// Orders that name an object.
    pub object_orders: u32,
    /// The ones left out because this match does not have the object.
    pub unknown_objects: u32,
    /// The ones given to an object that is not the player's in this match.
    pub foreign_objects: u32,
    /// Recorded checksums compared with the match's own.
    pub checksums: u32,
    /// The first frame whose checksum is another one. Before it no difference
    /// shows in the checksum, which leaves out money, health, production and
    /// missions. What comes after says nothing.
    pub first_difference: Option<ChecksumDifference>,
}

/// A frame's two checksums, of which a recording keeps the low 16 bits.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct ChecksumDifference {
    pub frame: u32,
    pub recorded: u16,
    pub played: u16,
}

impl RecordingRun {
    /// Whether every order found its player's object. Many that do not show
    /// that this match is no longer the recorded one. A few prove nothing: a
    /// unit can die or change hands between the click and the order's frame.
    pub fn orders_fit(&self) -> bool {
        self.unknown_objects == 0 && self.foreign_objects == 0
    }

    /// Whether every frame has a recorded checksum and the match had the same.
    pub fn checksums_agree(&self) -> bool {
        self.checksums == self.frames && self.first_difference.is_none()
    }

    fn compare(&mut self, frame: u32, recorded: u16, played: u32) {
        let played = played as u16;
        self.checksums += 1;
        if recorded != played && self.first_difference.is_none() {
            self.first_difference = Some(ChecksumDifference {
                frame,
                recorded,
                played,
            });
        }
    }
}

/// Plays `recording` with the player's own game in `retail_dir` and the
/// client's archives from there or from `client_dir`.
pub fn play_recording(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    client_dir: Option<&Path>,
    recording: &Recording,
) -> Result<RecordingRun> {
    let mut scenario = load_recording(plugins, retail_dir, client_dir, recording)?;
    let mut playback = RecordingPlayback::new(recording);
    while playback.advance(&mut scenario)? {}
    Ok(playback.run)
}

/// The match as it stands before the recording's first frame.
fn load_recording(
    plugins: &dyn ScenarioPlugins,
    retail_dir: &Path,
    client_dir: Option<&Path>,
    recording: &Recording,
) -> Result<HeadlessScenario> {
    let launch = launch(recording)?;
    let map = map(recording)?;
    ensure!(
        crate::util::ra2_launch::enabled() == recording.settings.ra2_mode
            && !crate::util::ra2_launch::original_program(),
        "the game was started in the other Red Alert 2 mode"
    );
    let folders: Vec<&Path> = [Some(retail_dir), client_dir]
        .into_iter()
        .flatten()
        .collect();
    let client = archives::open(recording, &folders)?;
    let mut assets =
        AssetManager::with_client_archives(retail_dir, MediaArchiveMode::STOCK_DIGITAL, client)?
            .with_selected_ini_roots(if recording.settings.ra2_mode {
                IniRoots::client_ra2()
            } else {
                IniRoots::default()
            });
    // The clients always run Phobos.
    assets.set_phobos_setting(PhobosSetting::On);
    let mut scenario = load_map_with_inputs(
        plugins,
        map,
        MAP_FILE,
        recording.seed as u32,
        HeadlessLaunch::Slots(&launch),
        &mut assets,
        ScenarioGameMode::Lan,
        None,
        None,
        None,
        // The client starts the match without the lobby, which is what would
        // have made the ore grow faster (`0x00687C1E`).
        Some(TiberiumFlags::COLD),
        crate::sim::smudge_grid::MapSmudgePlacement::Authored,
    )
    .map_err(|error| anyhow!("start the recorded match: {error}"))?;
    scenario
        .runtime
        .simulation
        .install_network_timing(MAX_AHEAD);
    Ok(scenario)
}

/// The map as the recording holds it. An `[#include]` or `$Include=` in it is
/// not followed: the other file's text is not in the recording.
fn map(recording: &Recording) -> Result<LoadedMap> {
    let map = MapFile::from_bytes(&recording.map).context("read the recording's map")?;
    // Only VERA runs these, so the recorded match went on without them.
    if let Some(section) = [
        ext_module_pack::SECTION,
        ext_module_pack::RULES_PACK,
        ext_module_pack::UI_PACK,
    ]
    .into_iter()
    .find(|section| map.ini.section(section).is_some())
    {
        anyhow::bail!(
            "the recording's map has [{section}], a VERA extension module, \
             which the CnCNet client did not run"
        );
    }
    Ok(LoadedMap {
        map,
        source: LoadedMapSource::Loose {
            path: MAP_FILE.into(),
            payload_len: recording.map.len(),
            source_sha256: crate::util::sha256::sha256_hex(&recording.map),
            cache_lease: Default::default(),
        },
    })
}

/// The recorded settings as a launch, or the reason they cannot be played.
fn launch(recording: &Recording) -> Result<MatchLaunchDescriptor> {
    let settings = &recording.settings;
    let fresh = SimRng::new(u64::from(recording.seed as u32)).logical_state();
    ensure!(
        recording.next_object_id as u32 == FRESH_SCENARIO_NATIVE_ID_SEED
            && [fresh.index_a, fresh.index_b] == recording.rng.indices.map(|index| index as i32)
            && fresh.words[..] == recording.rng.words[..],
        "the recording starts in the middle of a match"
    );
    frames(recording)?;
    if let Some(frame) = recording
        .frames
        .iter()
        .find(|frame| !frame.selection_triggers.is_empty())
    {
        anyhow::bail!(
            "in frame {} selecting an object sprang a map trigger, which playback does not support",
            frame.frame
        );
    }
    // The recording states the speed again after the start. No client is known
    // to change it.
    let changed = |frame: &&RecordedFrame| {
        frame
            .speed
            .is_some_and(|speed| u32::from(speed) != recording.game_speed)
    };
    if let Some(frame) = recording.frames.iter().find(changed) {
        anyhow::bail!(
            "in frame {} the game speed changes, which playback does not support",
            frame.frame
        );
    }
    let mode = settings.game_mode.trim();
    ensure!(
        mode.eq_ignore_ascii_case("Battle") || mode == "1",
        "the game mode {mode} is not supported"
    );
    let players = &settings.players;
    ensure!(
        players.len() == PLAYERS,
        "the recording has {} players; only matches of two are supported",
        players.len()
    );
    let mut launch = battle_session(MAP_FILE, &[]);
    if settings.ra2_mode {
        launch.mode =
            SkirmishLaunchMode::stock_ra2(BATTLE).context("no Red Alert 2 battle mode")?;
    }
    launch.humans = players
        .iter()
        .enumerate()
        .map(|(seat, player)| human(&launch, seat, player))
        .collect::<Result<_>>()?;
    launch.local_player_index = players
        .iter()
        .position(|player| player.recorder)
        .context("the recording does not say who made it")?;
    options(&mut launch, recording);
    let mut launch = MatchLaunchDescriptor::from_resolved(launch)
        .map_err(|error| anyhow!("the recorded settings: {error}"))?;
    launch.set_personal_rules(PersonalRules::for_recording(
        RecordingRules::new(recording.client).with_ra2_mode(settings.ra2_mode),
    ));
    Ok(launch)
}

/// The client writes a record for every frame, and only players act in one.
fn frames(recording: &Recording) -> Result<()> {
    let players = recording.settings.players.len();
    ensure!(!recording.frames.is_empty(), "the recording has no frames");
    for (record, frame) in recording.frames.iter().zip(0u32..) {
        ensure!(record.frame == frame, "the recording has no frame {frame}");
        let orders = record.events.iter().map(|event| match event {
            RecordedEvent::Order(order) => usize::try_from(order.house_id()).ok(),
            RecordedEvent::ChatFingerprint { house, .. } => Some(usize::from(*house)),
        });
        let dropped = record
            .dropped
            .iter()
            .map(|dropped| usize::try_from(dropped.house).ok());
        ensure!(
            orders
                .chain(dropped)
                .all(|house| house.is_some_and(|house| house < players)),
            "frame {frame} names a player the recording does not have"
        );
    }
    Ok(())
}

fn human(
    launch: &SkirmishLaunchSession,
    seat: usize,
    player: &RecordedPlayer,
) -> Result<SkirmishHumanSlot> {
    let mut human = launch.humans.first().context("no player row")?.clone();
    let country = player
        .country
        .context("a player's country was left to chance")?;
    human.raw_slot_index = Some(u8::try_from(seat)?);
    human.name = player.name.clone();
    human.slot.country = LaunchCountry::from_country_index(country.into());
    human.slot.color_index = player.color;
    // The original chooses a start left open, and draws random numbers for it.
    human.slot.start_position = player
        .start
        .map_or(LaunchStartPosition::Auto, LaunchStartPosition::Position);
    Ok(human)
}

fn options(launch: &mut SkirmishLaunchSession, recording: &Recording) {
    let settings = &recording.settings;
    let options = &mut launch.options;
    options.starting_credits = settings.credits;
    options.unit_count = settings.unit_count;
    options.tech_level = settings.tech_level;
    options.game_speed = recording.game_speed as i32;
    options.short_game = settings.short_game;
    options.bases = settings.bases;
    options.bridges_destroyable = settings.bridges_destroyable;
    options.super_weapons = settings.super_weapons;
    options.build_off_ally = settings.build_off_ally;
    options.crates = settings.crates;
    options.mcv_redeploy = settings.mcv_redeploy;
    options.fog_of_war = settings.fog_of_war;
    options.multi_engineer = settings.multi_engineer;
    options.harvester_truce = settings.harvester_truce;
    options.ally_change_allowed = settings.allies_allowed;
}

/// Hands the match each recorded frame's orders.
struct RecordingPlayback<'a> {
    frames: std::slice::Iter<'a, RecordedFrame>,
    objects: RecordedObjects,
    opening: Opening,
    run: RecordingRun,
}

/// The orders whose object must be there and be the player's: in the first
/// [`OPENING_FRAMES`], all before the first production and each player's first.
/// If one misses, most likely the start was wrong. A start whose IDs are off
/// by a few would otherwise give them to some other object.
#[derive(Default)]
struct Opening {
    produced: bool,
    seen: Vec<i8>,
}

impl Opening {
    fn covers(&mut self, frame: u32, house: i8) -> bool {
        let first = !self.seen.contains(&house);
        if first {
            self.seen.push(house);
        }
        frame < OPENING_FRAMES && (first || !self.produced)
    }
}

impl<'a> RecordingPlayback<'a> {
    fn new(recording: &'a Recording) -> Self {
        Self {
            frames: recording.frames.iter(),
            objects: RecordedObjects::default(),
            opening: Opening::default(),
            run: RecordingRun {
                client: recording.client.version(),
                complete: recording.complete,
                ..RecordingRun::default()
            },
        }
    }

    /// Plays one frame. False once the recording has no more.
    fn advance(&mut self, scenario: &mut HeadlessScenario) -> Result<bool> {
        let Some(record) = self.frames.next() else {
            return Ok(false);
        };
        let frame = record.frame;
        let sim = &mut scenario.runtime.simulation;
        self.objects.observe(sim);
        // A lost player's house is flagged before the houses' turn.
        for dropped in &record.dropped {
            let house = sim
                .houses()
                .order()
                .get(dropped.house as usize)
                .copied()
                .with_context(|| format!("frame {frame} drops an unknown player"))?;
            sim.flag_house_to_die(house);
        }
        let due = orders(record, &self.objects, &mut self.opening, &mut self.run)?;
        let due = sim.take_due_replay_commands(due);
        let played = scenario
            .runtime
            .advance_frame_for_tooling(&due, SIM_TICK_MS)
            .with_context(|| format!("play frame {frame}"))?;
        if let Some(recorded) = record.checksum {
            let played = played.with_context(|| format!("frame {frame} has no checksum"))?;
            self.run.compare(frame, recorded, played);
        }
        self.run.frames += 1;
        Ok(true)
    }
}

/// The match's own orders for a frame's recorded events.
fn orders(
    record: &RecordedFrame,
    objects: &RecordedObjects,
    opening: &mut Opening,
    run: &mut RecordingRun,
) -> Result<Vec<CommandEnvelope>> {
    let frame = record.frame;
    let mut orders = Vec::new();
    for event in &record.events {
        // A player's own options menu and saved game leave the match as it is.
        if matches!(event, RecordedEvent::Order(order)
            if matches!(order.opcode(), OPTIONS_OPCODE | SAVE_GAME_EVENT))
        {
            continue;
        }
        run.orders += 1;
        let mut order = order(event, frame)?;
        opening.produced |= order.opcode() == PRODUCE_OPCODE;
        let house = order.house_id();
        let named = objects.resolve(&mut order);
        if named != Named::Nothing {
            run.object_orders += 1;
            if opening.covers(frame, house) {
                let wrong = match named {
                    Named::Unknown => Some("an object this match does not have"),
                    Named::Foreign => Some("an object of another player in this match"),
                    Named::Nothing | Named::Own => None,
                };
                if let Some(wrong) = wrong {
                    anyhow::bail!(
                        "the match most likely did not start as the recorded one: \
                         in frame {frame} player {house} orders {wrong}"
                    );
                }
            }
        }
        run.unknown_objects += u32::from(named == Named::Unknown);
        run.foreign_objects += u32::from(named == Named::Foreign);
        if named != Named::Unknown {
            orders.push(CommandEnvelope::synchronized(order, u64::from(frame)));
        }
    }
    Ok(orders)
}

/// The match's own order for a recorded event, with the original's object IDs.
fn order(event: &RecordedEvent, frame: u32) -> Result<CommandRecord> {
    match event {
        RecordedEvent::Order(record) => {
            let mut record = record.clone();
            record.set_frame_stamp(frame as i32);
            Ok(record)
        }
        RecordedEvent::ChatFingerprint { house, draws } => CommandRecord::encode(
            RECORDED_CHAT_DRAWS_OPCODE,
            i32::from(*house),
            frame as i32,
            &[*draws],
        )
        .map_err(|error| anyhow!("frame {frame}: {error:?}")),
    }
}

#[cfg(all(test, tests_scenario))]
mod tests;

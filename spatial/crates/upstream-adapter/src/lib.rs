//! Adapter for the existing GPU-free native session. No alternate gameplay,
//! command decoder, asset loader or authority. This is a diagnostic-session
//! boundary, not a production multiplayer host or an independent region Tick.
#![forbid(unsafe_code)]
use std::io::{BufRead, Write};
use std::path::PathBuf;
use vera20k_play_cli::play_cli::{protocol, Event, Session, SessionOptions};
pub use vera20k_play_cli::play_cli::{
    CheckedExpandedRoster, ComputeMode, DEFAULT_SPATIAL_TILE_SIDE, ExpandedRosterV1,
    load_expanded_roster_file, parse_expanded_roster_json, parse_spatial_mode,
    parse_spatial_tile, resolve_spatial_options,
};
use vera20k_skirmish_launch::skirmish_launch::{AiDifficulty, LaunchCountry};

/// Server-owned input values, not a copy of the engine's AI implementation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Difficulty { Easy, Normal, Hard, Vera }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opponent {
    /// Native country registry index; native launch validates the loaded rules.
    pub country_index: u16,
    pub difficulty: Difficulty,
}

impl Opponent {
    fn into_native(self) -> (LaunchCountry, AiDifficulty) {
        let difficulty = match self.difficulty {
            Difficulty::Easy => AiDifficulty::Easy,
            Difficulty::Normal => AiDifficulty::Normal,
            Difficulty::Hard => AiDifficulty::Hard,
            Difficulty::Vera => AiDifficulty::Vera,
        };
        (LaunchCountry::from_country_index(u32::from(self.country_index)), difficulty)
    }
}

/// Native diagnostic default opponent order, without a duplicate country-ID table.
pub fn default_opponents(count: usize, difficulty: Difficulty) -> Result<Vec<Opponent>, String> {
    let countries = [LaunchCountry::Russia, LaunchCountry::Cuba, LaunchCountry::Libya,
        LaunchCountry::France, LaunchCountry::Germany, LaunchCountry::Korea, LaunchCountry::Iraq];
    let selected = countries.get(..count).ok_or("--opponents must be between 0 and 7")?;
    Ok(selected.iter().map(|country| Opponent { country_index: country.raw_index(), difficulty }).collect())
}

pub const GAME_STACK_BYTES: usize = vera20k_util::util::GAME_STACK_BYTES;

pub fn init_stderr_logging() -> Result<(), String> {
    vera20k_util::util::logging::init_stderr_logger("info").map_err(|error| error.to_string())
}

/// Explicit directory, environment, then original engine configuration.
pub fn resolve_retail_dir(explicit: Option<PathBuf>) -> Result<PathBuf, String> {
    if let Some(path) = explicit.or_else(|| std::env::var_os("RA2_DIR")
        .filter(|value| !value.is_empty()).map(PathBuf::from)) { return Ok(path); }
    vera20k_util::util::config::GameConfig::load().map(|config| config.paths.ra2_dir)
        .map_err(|error| error.to_string())
}

/// Set the existing native process-wide Bots folder, before starting any
/// sessions. The caller must not change it while another launch reads it.
pub fn configure_process_bots_dir(directory: Option<PathBuf>) {
    vera20k_skirmish_launch::bot_files::set_bots_dir(directory);
}

/// Server-owned options. Translation of native options stays in this crate.
#[derive(Debug, Clone)]
pub struct NativeOptions {
    pub retail_dir: PathBuf,
    pub map: String,
    pub seed: u32,
    pub opponents: Vec<Opponent>,
    pub max_ticks: Option<u64>,
    pub spectate: bool,
    pub bots: Vec<(usize, String)>,
    /// Opt-in checked expanded roster (1 human + 0..=119 AI). When present,
    /// `opponents`, `spectate` and `bots` must stay empty/off.
    pub expanded_roster: Option<CheckedExpandedRoster>,
    /// Per-session spatial execution opt-in; Ordinary is the classic path.
    pub spatial_mode: ComputeMode,
    /// Tile side for Serial/Parallel (8..=512); ignored for Ordinary.
    pub spatial_tile: u16,
}

impl NativeOptions {
    fn into_native(self) -> Result<SessionOptions, String> {
        if self.expanded_roster.is_some() {
            if !self.opponents.is_empty() {
                return Err("expanded roster cannot be combined with legacy opponents".into());
            }
            if self.spectate {
                return Err("expanded roster cannot be combined with --spectate".into());
            }
            if !self.bots.is_empty() {
                return Err("expanded roster cannot be combined with --bot".into());
            }
            if let Some(roster) = &self.expanded_roster {
                roster.validate()?;
            }
        } else if self.opponents.len()
            > vera20k_skirmish_launch::skirmish_launch::SKIRMISH_AI_SLOT_COUNT
        {
            return Err(
                "--opponents must be between 0 and 7; use --roster-file for an expanded roster"
                    .into(),
            );
        }
        if self.spatial_mode != ComputeMode::Ordinary
            && !(8..=512).contains(&self.spatial_tile)
        {
            return Err("--spatial-tile must be between 8 and 512".into());
        }
        Ok(SessionOptions {
            retail_dir: self.retail_dir,
            map: self.map,
            seed: self.seed,
            opponents: self.opponents.into_iter().map(Opponent::into_native).collect(),
            max_ticks: self.max_ticks,
            spectate: self.spectate,
            bots: self.bots,
            expanded_roster: self.expanded_roster,
            spatial_mode: self.spatial_mode,
            spatial_tile: self.spatial_tile,
        })
    }
}

/// Owns exactly one native session and its matching initial observation.
/// The session is consumed by the diagnostic stream, so it cannot be reused
/// after quit, EOF, fatal protocol errors or failed writes.
pub struct NativeSession {
    session: Session,
    ready: Event,
}

impl NativeSession {
    pub fn start(options: NativeOptions) -> Result<Self, String> {
        let (session, ready) = Session::start(options.into_native()?)?;
        Ok(Self { session, ready })
    }

    pub fn run(mut self, input: impl BufRead, mut output: impl Write) -> Result<(), String> {
        protocol::write_event(&mut output, &self.ready)?;
        drop(self.ready);
        match protocol::run(&mut self.session, input, output)? {
            protocol::Outcome::Finished => Ok(()),
            protocol::Outcome::Failed(message) => Err(message),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use vera20k_play_cli::play_cli::Request;
    use vera20k_sim_runtime::sim::{runtime::SimRuntime, world::Simulation};

    fn options() -> NativeOptions {
        NativeOptions { retail_dir: PathBuf::new(), map: "fixture".into(), seed: 17,
            opponents: vec![Opponent { country_index: 8, difficulty: Difficulty::Hard }],
            max_ticks: Some(9), spectate: false, bots: vec![],
            expanded_roster: None, spatial_mode: ComputeMode::Ordinary,
            spatial_tile: DEFAULT_SPATIAL_TILE_SIDE }
    }

    fn roster_json(ai_count: usize) -> String {
        let mut out = String::from(
            "{\"version\":1,\"human\":{\"seat\":\"human\",\"controller\":\"human\",\"country\":\"America\",\"start\":0},\"ai\":[",
        );
        for index in 0..ai_count {
            if index > 0 {
                out.push(',');
            }
            out.push_str(&format!(
                "{{\"seat\":\"ai-{}\",\"controller\":\"ai\",\"difficulty\":\"normal\",\"country\":{},\"start\":{}}}",
                index + 1,
                index % 10,
                index + 1
            ));
        }
        out.push_str("]}");
        out
    }

    fn native_error(options: NativeOptions) -> String {
        options.into_native().err().expect("options must be refused")
    }

    #[test]
    fn spatial_adapter_preserves_native_options() {
        let o = options();
        let native = o.clone().into_native().unwrap();
        assert_eq!(native.retail_dir, o.retail_dir);
        assert_eq!(native.map, o.map);
        assert_eq!(native.seed, o.seed);
        assert_eq!(native.opponents, vec![(LaunchCountry::Russia, AiDifficulty::Hard)]);
        for (difficulty, native_difficulty) in [(Difficulty::Easy,AiDifficulty::Easy),
                (Difficulty::Normal,AiDifficulty::Normal),(Difficulty::Hard,AiDifficulty::Hard),
                (Difficulty::Vera,AiDifficulty::Vera)] {
            let (country, result) = Opponent { country_index: 65535, difficulty }.into_native();
            assert_eq!(country.raw_index(),65535);
            assert_eq!(result,native_difficulty);
        }
        assert_eq!(native.max_ticks, o.max_ticks);
        assert_eq!(native.spectate, o.spectate);
        assert_eq!(native.bots, o.bots);
        assert!(native.expanded_roster.is_none());
        assert_eq!(native.spatial_mode, ComputeMode::Ordinary);
        assert_eq!(native.spatial_tile, DEFAULT_SPATIAL_TILE_SIDE);
    }

    #[test]
    fn spatial_adapter_default_opponents_and_explicit_retail() {
        let opponents = default_opponents(7, Difficulty::Hard).unwrap();
        assert_eq!(opponents[0].into_native(), (LaunchCountry::Russia, AiDifficulty::Hard));
        assert_eq!(opponents[6].into_native(), (LaunchCountry::Iraq, AiDifficulty::Hard));
        assert!(default_opponents(8, Difficulty::Normal).is_err());
        assert!(default_opponents(0, Difficulty::Normal).unwrap().is_empty());
        assert_eq!(resolve_retail_dir(Some(PathBuf::from("explicit"))).unwrap(), PathBuf::from("explicit"));
    }

    #[test]
    fn spatial_adapter_accepts_checked_expanded_roster_but_keeps_legacy_limits() {
        let roster = parse_expanded_roster_json(&roster_json(119)).unwrap();
        assert_eq!(roster.len(), 120);
        let mapped = roster.to_launch_session("wide.map").unwrap();
        assert_eq!(mapped.opponents.len(), 119);
        assert_eq!(mapped.opponents[118].raw_slot_index, 119);
        assert_eq!(mapped.pre_fill_house_roster().created_house_count(), 122);
        assert_eq!(mapped.required_start_count(), 120);

        let mut o = options();
        o.opponents.clear();
        o.expanded_roster = Some(roster);
        let native = o.into_native().unwrap();
        assert!(native.expanded_roster.is_some());
        assert!(native.opponents.is_empty());

        // Legacy paths still refuse >7 opponents and mixing the two paths.
        let mut legacy = options();
        legacy.opponents = default_opponents(7, Difficulty::Normal).unwrap();
        legacy.opponents.push(Opponent { country_index: 0, difficulty: Difficulty::Normal });
        assert!(legacy.clone().into_native().is_err());

        let roster = parse_expanded_roster_json(&roster_json(1)).unwrap();
        let mut conflict = options();
        conflict.expanded_roster = Some(roster.clone());
        assert!(native_error(conflict).contains("legacy opponents"));

        let mut conflict = options();
        conflict.opponents.clear();
        conflict.spectate = true;
        conflict.expanded_roster = Some(roster.clone());
        assert!(native_error(conflict).contains("--spectate"));

        let mut conflict = options();
        conflict.opponents.clear();
        conflict.bots.push((0, "bot.wasm".into()));
        conflict.expanded_roster = Some(roster.clone());
        assert!(native_error(conflict).contains("--bot"));

        let mut tampered = roster;
        tampered.seats[1].native_house_index = 0;
        let mut invalid = options();
        invalid.opponents.clear();
        invalid.expanded_roster = Some(tampered);
        assert!(native_error(invalid).contains("duplicate native House index"));

        // Malformed/over-cap roster files are refused at the adapter boundary too.
        assert!(parse_expanded_roster_json(&roster_json(120)).is_err());
        assert!(parse_expanded_roster_json(&roster_json(1).replace("\"start\":1", "\"start\":120")).is_err());
        assert!(parse_expanded_roster_json(&roster_json(1).replace("\"country\":0", "\"country\":10")).is_err());
    }

    #[test]
    fn spatial_adapter_maps_spatial_mode_and_tile_options() {
        let mut o = options();
        o.spatial_mode = ComputeMode::Parallel;
        o.spatial_tile = 16;
        let native = o.into_native().unwrap();
        assert_eq!(native.spatial_mode, ComputeMode::Parallel);
        assert_eq!(native.spatial_tile, 16);

        let mut bad = options();
        bad.spatial_mode = ComputeMode::Serial;
        bad.spatial_tile = 7;
        assert!(native_error(bad).contains("spatial-tile"));
        let mut bad = options();
        bad.spatial_mode = ComputeMode::Parallel;
        bad.spatial_tile = 513;
        assert!(native_error(bad).contains("spatial-tile"));
        assert_eq!(parse_spatial_mode("classic").unwrap(), ComputeMode::Ordinary);
        assert_eq!(parse_spatial_mode("ordinary").unwrap(), ComputeMode::Ordinary);
        assert_eq!(parse_spatial_mode("serial").unwrap(), ComputeMode::Serial);
        assert_eq!(parse_spatial_mode("parallel").unwrap(), ComputeMode::Parallel);
        assert!(parse_spatial_mode("bogus").is_err());
        assert!(parse_spatial_tile("7").is_err());
        assert!(parse_spatial_tile("8").is_ok());
        assert!(parse_spatial_tile("512").is_ok());
        assert!(parse_spatial_tile("513").is_err());
        assert!(resolve_spatial_options(ComputeMode::Ordinary, Some(16)).is_err());
        assert_eq!(
            resolve_spatial_options(ComputeMode::Serial, None).unwrap(),
            (ComputeMode::Serial, DEFAULT_SPATIAL_TILE_SIDE)
        );
    }

    fn fixture() -> NativeSession {
        let mut sim = Simulation::new();
        let house = sim.interner_mut_for_test().intern("Player");
        let mut session = Session::from_runtime(SimRuntime::from_simulation(sim), house, None);
        let Event::State { observation } = session.handle(Request::State) else {
            panic!("native state fixture");
        };
        let ready = Event::Ready { schema: "vera20k.play.v1", map: "fixture".into(),
            seed: 17, observation };
        NativeSession { session, ready }
    }

    #[test]
    fn spatial_adapter_native_stream_matches_direct_protocol() {
        let input = b"{\"cmd\":\"state\"}\n{\"cmd\":\"nope\"}\n{\"cmd\":\"quit\"}\n";
        let mut reference = fixture();
        let mut expected = Vec::new();
        protocol::write_event(&mut expected, &reference.ready).unwrap();
        assert_eq!(protocol::run(&mut reference.session, Cursor::new(input), &mut expected).unwrap(),
            protocol::Outcome::Finished);
        let mut actual = Vec::new();
        fixture().run(Cursor::new(input), &mut actual).unwrap();
        assert_eq!(actual, expected);
    }

    #[test]
    fn spatial_adapter_refuses_invalid_spectator_and_fatal_stream() {
        let mut o = options();
        o.spectate = true;
        assert!(matches!(NativeSession::start(o), Err(e) if e.contains("two opponents")));
        let mut output = Vec::new();
        let input = vec![b'x'; protocol::MAX_LINE_BYTES + 1];
        assert!(matches!(fixture().run(Cursor::new(input), &mut output), Err(e) if e.contains("request exceeds")));
        assert!(String::from_utf8(output).unwrap().contains("\"fatal\":true"));
    }
}

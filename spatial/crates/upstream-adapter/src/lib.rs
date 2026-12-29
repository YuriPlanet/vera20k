//! Adapter for the existing GPU-free native session. No alternate gameplay,
//! command decoder, asset loader or authority. This is a diagnostic-session
//! boundary, not a production multiplayer host or an independent region Tick.
#![forbid(unsafe_code)]
use std::io::{BufRead, Write};
use std::path::PathBuf;
use vera20k_play_cli::play_cli::{protocol, Event, Session, SessionOptions};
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
}

impl NativeOptions {
    fn into_native(self) -> SessionOptions {
        SessionOptions { retail_dir: self.retail_dir, map: self.map, seed: self.seed,
            opponents: self.opponents.into_iter().map(Opponent::into_native).collect(),
            max_ticks: self.max_ticks, spectate: self.spectate, bots: self.bots }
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
        let (session, ready) = Session::start(options.into_native())?;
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
            max_ticks: Some(9), spectate: false, bots: vec![] }
    }

    #[test]
    fn spatial_adapter_preserves_native_options() {
        let o = options();
        let native = o.clone().into_native();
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

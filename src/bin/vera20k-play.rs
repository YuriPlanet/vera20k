//! Drive one headless skirmish over standard input and output. See `src/play_cli/README.md`.

use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::ExitCode;

use vera20k_core::play_cli::protocol::{self, Outcome};
use vera20k_core::play_cli::{
    ComputeMode, DEFAULT_SPATIAL_TILE_SIDE, Session, SessionOptions, load_expanded_roster_file,
    parse_spatial_mode, parse_spatial_tile, resolve_spatial_options,
};
use vera20k_core::skirmish_launch::{AiDifficulty, LaunchCountry};
use vera20k_core::util::config::GameConfig;

const COUNTRIES: [LaunchCountry; 7] = [
    LaunchCountry::Russia,
    LaunchCountry::Cuba,
    LaunchCountry::Libya,
    LaunchCountry::France,
    LaunchCountry::Germany,
    LaunchCountry::Korea,
    LaunchCountry::Iraq,
];
const USAGE: &str = "\
Usage: vera20k-play [--ra2-dir DIR] [--map NAME_OR_PATH] [--script FILE]
                    [--opponents 0..7] [--difficulty easy|normal|hard|vera]
                    [--seed NUMBER] [--max-ticks NUMBER] [--spectate]
                    [--bot N=FILE]... [--roster-file FILE]
                    [--spatial-mode classic|ordinary|serial|parallel]
                    [--spatial-tile 8..512]

Play a headless skirmish over JSON Lines. See src/play_cli/README.md.
Defaults: Dustbowl.mmx, one normal opponent, seed 0, standard input.
--spectate watches two or more opponents play each other.
--bot N=FILE has bot module FILE (a .wasm file) play opponent N (1..7);
every bot file must be in one folder.
--roster-file FILE starts a checked version-1 JSON expanded roster (1 human +
0..119 AI, at most 120 seats); it cannot be combined with --opponents,
--difficulty, --spectate or --bot.
--spatial-mode/--spatial-tile opt into per-session spatial compute
(serial or parallel, tile 8..512); classic/ordinary is the unchanged default.
Retail files: --ra2-dir, RA2_DIR, or [Paths] GameDir in VERA.INI.
";

struct Args {
    retail_dir: Option<PathBuf>,
    map: String,
    opponents: usize,
    difficulty: AiDifficulty,
    seed: u32,
    script: Option<PathBuf>,
    max_ticks: Option<u64>,
    spectate: bool,
    /// (opponent index, bot file path).
    bots: Vec<(usize, PathBuf)>,
    roster_file: Option<PathBuf>,
    spatial_mode: ComputeMode,
    spatial_tile: u16,
}

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    match parse_args(&args).and_then(run) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("vera20k-play: {error}");
            ExitCode::FAILURE
        }
    }
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut options = Args {
        retail_dir: None,
        map: "Dustbowl.mmx".into(),
        opponents: 1,
        difficulty: AiDifficulty::Normal,
        seed: 0,
        script: None,
        max_ticks: None,
        spectate: false,
        bots: Vec::new(),
        roster_file: None,
        spatial_mode: ComputeMode::Ordinary,
        spatial_tile: DEFAULT_SPATIAL_TILE_SIDE,
    };
    let mut opponents_seen = false;
    let mut difficulty_seen = false;
    let mut spatial_tile: Option<u16> = None;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let mut next_value = || {
            args.next()
                .ok_or_else(|| format!("{flag} needs a value. Use --help for options."))
        };
        match flag.as_str() {
            "--ra2-dir" => options.retail_dir = Some(next_value()?.into()),
            "--spectate" => options.spectate = true,
            "--roster-file" => {
                let value = next_value()?;
                if value.is_empty() {
                    return Err("--roster-file must not be empty".into());
                }
                options.roster_file = Some(value.into());
            }
            "--spatial-mode" => options.spatial_mode = parse_spatial_mode(next_value()?)?,
            "--spatial-tile" => spatial_tile = Some(parse_spatial_tile(next_value()?)?),
            "--bot" => {
                let value = next_value()?;
                let (opponent, file) = value
                    .split_once('=')
                    .and_then(|(n, file)| Some((n.parse::<usize>().ok()?, file)))
                    .filter(|(n, file)| (1..=COUNTRIES.len()).contains(n) && !file.is_empty())
                    .ok_or("--bot must be N=FILE with N between 1 and 7")?;
                options.bots.push((opponent - 1, file.into()));
            }
            "--map" => options.map = next_value()?.clone(),
            "--script" => options.script = Some(next_value()?.into()),
            "--opponents" => {
                opponents_seen = true;
                options.opponents = next_value()?
                    .parse()
                    .ok()
                    .filter(|count| *count <= COUNTRIES.len())
                    .ok_or("--opponents must be between 0 and 7")?;
            }
            "--difficulty" => {
                difficulty_seen = true;
                options.difficulty = match next_value()?.as_str() {
                    "easy" => AiDifficulty::Easy,
                    "normal" => AiDifficulty::Normal,
                    "hard" => AiDifficulty::Hard,
                    "vera" => AiDifficulty::Vera,
                    _ => return Err("--difficulty must be easy, normal, hard or vera".into()),
                }
            }
            "--seed" => {
                let value = next_value()?;
                options.seed = match value
                    .strip_prefix("0x")
                    .or_else(|| value.strip_prefix("0X"))
                {
                    Some(hex) => u32::from_str_radix(hex, 16),
                    None => value.parse(),
                }
                .map_err(|_| "--seed must be a 32-bit unsigned number")?;
            }
            "--max-ticks" => {
                options.max_ticks = Some(
                    next_value()?
                        .parse()
                        .ok()
                        .filter(|limit| *limit > 0)
                        .ok_or("--max-ticks must be a positive integer")?,
                );
            }
            _ => return Err(format!("unknown option {flag}. Use --help for options.")),
        }
    }
    if options.roster_file.is_some() {
        if opponents_seen {
            return Err("--roster-file cannot be combined with --opponents".into());
        }
        if difficulty_seen {
            return Err("--roster-file cannot be combined with --difficulty".into());
        }
        if options.spectate {
            return Err("--roster-file cannot be combined with --spectate".into());
        }
        if !options.bots.is_empty() {
            return Err("--roster-file cannot be combined with --bot".into());
        }
    }
    let (spatial_mode, spatial_tile) =
        resolve_spatial_options(options.spatial_mode, spatial_tile)?;
    options.spatial_mode = spatial_mode;
    options.spatial_tile = spatial_tile;
    Ok(options)
}

fn run(args: Args) -> Result<bool, String> {
    let retail_dir = match args.retail_dir.or_else(|| {
        std::env::var_os("RA2_DIR")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }) {
        Some(path) => path,
        None => {
            GameConfig::load()
                .map_err(|error| error.to_string())?
                .paths
                .ra2_dir
        }
    };
    let stdin = io::stdin();
    let input: Box<dyn BufRead> = match args.script {
        Some(path) => {
            let file = std::fs::File::open(&path)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            Box::new(BufReader::new(file))
        }
        None => Box::new(stdin.lock()),
    };
    // The bots' folder is the Bots folder the launch reads them from.
    let mut bots = Vec::new();
    let mut folder = None;
    for (opponent, path) in &args.bots {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format!("--bot {}: no file name", path.display()))?;
        let dir = std::path::absolute(path)
            .map_err(|error| format!("{}: {error}", path.display()))?
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default();
        if folder.get_or_insert_with(|| dir.clone()) != &dir {
            return Err("every --bot file must be in one folder".into());
        }
        bots.push((*opponent, name.to_owned()));
    }
    vera20k_core::bot_files::set_bots_dir(folder);
    let expanded_roster = match &args.roster_file {
        Some(path) => Some(load_expanded_roster_file(path)?),
        None => None,
    };
    let opponents = if expanded_roster.is_some() {
        Vec::new()
    } else {
        COUNTRIES[..args.opponents]
            .iter()
            .map(|&country| (country, args.difficulty))
            .collect()
    };
    let (mut session, ready) = Session::start(SessionOptions {
        retail_dir,
        map: args.map,
        seed: args.seed,
        opponents,
        max_ticks: args.max_ticks,
        spectate: args.spectate,
        bots,
        expanded_roster,
        spatial_mode: args.spatial_mode,
        spatial_tile: args.spatial_tile,
    })?;
    let stdout = io::stdout();
    let mut output = stdout.lock();
    protocol::write_event(&mut output, &ready)?;
    drop(ready);
    match protocol::run(&mut session, input, &mut output)? {
        Outcome::Finished => Ok(true),
        Outcome::Failed(message) => {
            eprintln!("vera20k-play: {message}");
            Ok(false)
        }
    }
}

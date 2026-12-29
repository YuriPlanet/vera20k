//! Independent single-session authority host. Native JSONL remains the wire
//! contract; the existing diagnostic gateway owns wall-clock stepping.
#![forbid(unsafe_code)]
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::ExitCode;
use vera20k_spatial_upstream_adapter::{
    self as native, ComputeMode, DEFAULT_SPATIAL_TILE_SIDE, Difficulty, NativeOptions,
    NativeSession,
};

const USAGE: &str = "Usage: vera20k-spatial-server [--ra2-dir DIR] [--map NAME_OR_PATH]\n\
 [--seed N] [--opponents 0..7] [--difficulty easy|normal|hard|vera]\n\
 [--max-ticks N] [--spectate] [--script FILE] [--bot N=FILE]...\n\
 [--roster-file FILE] [--spatial-mode classic|ordinary|serial|parallel]\n\
 [--spatial-tile 8..512]\n\
 One native JSONL authority session on stdin/stdout; diagnostics on stderr.\n\
 --roster-file is the opt-in version-1 JSON expanded roster (1 human + 0..119\n\
 AI, at most 120 seats); it cannot be combined with legacy --opponents,\n\
 --difficulty, --spectate or --bot. Defaults remain legacy --opponents 1 and\n\
 classic spatial mode.\n\
 Spatial mode is selected by native VERA20K_SPATIAL_* launch environment,\n\
 per-session --spatial-mode/--spatial-tile flags, or both.\n\
 No public listener or independent regional Tick is enabled.";

#[derive(Debug)]
struct Args {
    retail_dir: Option<PathBuf>, map: String, seed: u32, opponents: usize,
    difficulty: Difficulty, max_ticks: Option<u64>, spectate: bool,
    script: Option<PathBuf>, bots: Vec<(usize, PathBuf)>,
    roster_file: Option<PathBuf>,
    spatial_mode: ComputeMode, spatial_tile: u16,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut result = Args { retail_dir: None, map: "Dustbowl.mmx".into(), seed: 0,
        opponents: 1, difficulty: Difficulty::Normal, max_ticks: None, spectate: false,
        script: None, bots: Vec::new(), roster_file: None,
        spatial_mode: ComputeMode::Ordinary, spatial_tile: DEFAULT_SPATIAL_TILE_SIDE };
    let mut opponents_seen = false;
    let mut difficulty_seen = false;
    let mut spatial_tile: Option<u16> = None;
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--ra2-dir" => result.retail_dir = Some(PathBuf::from(value()?)),
            "--map" => result.map = value()?.clone(),
            "--script" => result.script = Some(PathBuf::from(value()?)),
            "--roster-file" => {
                let path = value()?;
                if path.is_empty() { return Err("--roster-file must not be empty".into()); }
                result.roster_file = Some(PathBuf::from(path));
            }
            "--spatial-mode" => result.spatial_mode = native::parse_spatial_mode(value()?)?,
            "--spatial-tile" => spatial_tile = Some(native::parse_spatial_tile(value()?)?),
            "--seed" => {
                let text = value()?;
                result.seed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                    Some(hex) => u32::from_str_radix(hex,16), None => text.parse(),
                }.map_err(|_| "--seed must be a u32")?;
            }
            "--opponents" => {
                opponents_seen = true;
                result.opponents = value()?.parse::<usize>().ok()
                    .filter(|n| *n <= 7).ok_or("--opponents must be between 0 and 7")?;
            }
            "--difficulty" => {
                difficulty_seen = true;
                result.difficulty = match value()?.as_str() {
                    "easy" => Difficulty::Easy, "normal" => Difficulty::Normal,
                    "hard" => Difficulty::Hard, "vera" => Difficulty::Vera,
                    _ => return Err("invalid --difficulty".into()),
                };
            }
            "--max-ticks" => result.max_ticks = Some(value()?.parse::<u64>().ok()
                .filter(|n| *n > 0).ok_or("--max-ticks must be positive")?),
            "--spectate" => result.spectate = true,
            "--bot" => {
                let (n,file) = value()?.split_once('=').ok_or("--bot must be N=FILE")?;
                let n = n.parse::<usize>().ok().filter(|n| (1..=7).contains(n))
                    .ok_or("--bot seat must be between 1 and 7")?;
                if file.is_empty() || result.bots.iter().any(|(seat,_)| *seat == n-1) {
                    return Err("empty bot filename or duplicate bot seat".into());
                }
                result.bots.push((n-1, PathBuf::from(file)));
            }
            _ => return Err(format!("unknown option {flag}")),
        }
    }
    if result.roster_file.is_some() {
        if opponents_seen { return Err("--roster-file cannot be combined with --opponents".into()); }
        if difficulty_seen { return Err("--roster-file cannot be combined with --difficulty".into()); }
        if result.spectate { return Err("--roster-file cannot be combined with --spectate".into()); }
        if !result.bots.is_empty() { return Err("--roster-file cannot be combined with --bot".into()); }
    } else {
        if result.spectate && result.opponents < 2 { return Err("--spectate needs two opponents or more".into()); }
        if result.bots.iter().any(|(seat,_)| *seat >= result.opponents) { return Err("bot seat not present".into()); }
    }
    let (spatial_mode, spatial_tile) =
        native::resolve_spatial_options(result.spatial_mode, spatial_tile)?;
    result.spatial_mode = spatial_mode;
    result.spatial_tile = spatial_tile;
    if result.map.is_empty() { return Err("empty --map".into()); }
    Ok(result)
}

fn build_options(
    args: &Args,
    retail_dir: PathBuf,
    bots: Vec<(usize, String)>,
) -> Result<NativeOptions, String> {
    let expanded_roster = match &args.roster_file {
        Some(path) => Some(native::load_expanded_roster_file(path)?),
        None => None,
    };
    let opponents = if expanded_roster.is_some() {
        Vec::new()
    } else {
        native::default_opponents(args.opponents, args.difficulty)?
    };
    Ok(NativeOptions {
        retail_dir,
        map: args.map.clone(),
        seed: args.seed,
        opponents,
        max_ticks: args.max_ticks,
        spectate: args.spectate,
        bots,
        expanded_roster,
        spatial_mode: args.spatial_mode,
        spatial_tile: args.spatial_tile,
    })
}

fn run(args: Args) -> Result<(), String> {
    let retail_dir = native::resolve_retail_dir(args.retail_dir.clone())?;
    let stdin = io::stdin();
    let input: Box<dyn BufRead> = match args.script.clone() {
        Some(path) => Box::new(BufReader::new(std::fs::File::open(&path)
            .map_err(|e| format!("{}: {e}",path.display()))?)),
        None => Box::new(stdin.lock()),
    };
    let mut folder = None;
    let mut bots = Vec::new();
    for (seat,path) in &args.bots {
        let name = path.file_name().and_then(|s| s.to_str()).ok_or("invalid bot filename")?.to_owned();
        let absolute = std::path::absolute(path).map_err(|e| e.to_string())?;
        let dir = absolute.parent().ok_or("bot directory missing")?.to_owned();
        if folder.get_or_insert_with(|| dir.clone()) != &dir { return Err("bots must share one folder".into()); }
        bots.push((*seat,name));
    }
    native::configure_process_bots_dir(folder);
    let options = build_options(&args, retail_dir, bots)?;
    NativeSession::start(options)?.run(input, io::stdout().lock())
}

fn main() -> ExitCode {
    let args: Result<Vec<_>,_> = std::env::args_os().skip(1).map(|a| a.into_string()).collect();
    let result = args.map_err(|_| "arguments must be UTF-8".to_owned()).and_then(|args| {
        if args.iter().any(|a| a == "--help" || a == "-h") { println!("{USAGE}"); return Ok(()); }
        if args.len() == 1 && args[0] == "--version" { println!("vera20k-spatial-server {}",env!("CARGO_PKG_VERSION")); return Ok(()); }
        let options = parse_args(&args)?;
        native::init_stderr_logging()?;
        // Match the engine's game-thread stack, including on Windows. All native
        // session state and stdin/stdout locks are created inside this thread.
        std::thread::Builder::new().name("spatial-authority".into()).stack_size(native::GAME_STACK_BYTES)
            .spawn(move || run(options)).map_err(|e| e.to_string())?.join()
            .map_err(|_| "native authority thread panicked".to_owned())?
    });
    match result { Ok(()) => ExitCode::SUCCESS, Err(e) => { eprintln!("vera20k-spatial-server: {e}"); ExitCode::FAILURE } }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parse(args: &[&str]) -> Result<Args,String> { parse_args(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>()) }

    fn roster_json(ai_count: usize) -> String {
        let mut out = String::from(
            "{\"version\":1,\"human\":{\"seat\":\"human\",\"controller\":\"human\",\"country\":\"America\",\"start\":0},\"ai\":[",
        );
        for index in 0..ai_count {
            if index > 0 { out.push(','); }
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

    fn temp_path(label: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "vera20k-seat-expanded-{label}-{}-{}.json",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn spatial_server_gateway_launch_options() {
        let options = parse(&["--ra2-dir","retail","--map","fixture","--seed","0xffffffff","--opponents","3","--difficulty","hard","--max-ticks","12"]).unwrap();
        assert_eq!(options.retail_dir,Some(PathBuf::from("retail")));
        assert_eq!((options.map.clone(),options.seed,options.opponents,options.difficulty,options.max_ticks),
            ("fixture".into(),u32::MAX,3,Difficulty::Hard,Some(12)));
        assert!(options.roster_file.is_none());
        assert_eq!(options.spatial_mode, ComputeMode::Ordinary);
        assert_eq!(options.spatial_tile, DEFAULT_SPATIAL_TILE_SIDE);
    }

    #[test]
    fn spatial_server_refuses_invalid_options() {
        for args in [&["--map"][..], &["--map", ""], &["--seed","4294967296"], &["--opponents","8"],
            &["--max-ticks","0"], &["--spectate"], &["--bot","2=bot.wasm"],
            &["--bot","1=a","--bot","1=b"], &["--unknown"],
            &["--spatial-mode","bogus"], &["--spatial-tile","7"], &["--spatial-tile","513"],
            &["--spatial-tile","16"], &["--roster-file",""],
            &["--roster-file","r.json","--opponents","1"],
            &["--roster-file","r.json","--difficulty","normal"],
            &["--roster-file","r.json","--spectate"],
            &["--roster-file","r.json","--bot","1=bot.wasm"]] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }

    #[test]
    fn spatial_server_accepts_opt_in_expanded_roster_and_spatial_flags() {
        let options = parse(&["--roster-file","wide.json","--map","wide.map",
            "--spatial-mode","parallel","--spatial-tile","16"]).unwrap();
        assert_eq!(options.roster_file, Some(PathBuf::from("wide.json")));
        assert_eq!(options.opponents, 1, "legacy default stays untouched internally");
        assert_eq!(options.spatial_mode, ComputeMode::Parallel);
        assert_eq!(options.spatial_tile, 16);
        let classic = parse(&["--spatial-mode","classic"]).unwrap();
        assert_eq!(classic.spatial_mode, ComputeMode::Ordinary);
        let ordinary = parse(&["--spatial-mode","ordinary"]).unwrap();
        assert_eq!(ordinary.spatial_mode, ComputeMode::Ordinary);
        let serial = parse(&["--spatial-mode","serial"]).unwrap();
        assert_eq!((serial.spatial_mode, serial.spatial_tile), (ComputeMode::Serial, DEFAULT_SPATIAL_TILE_SIDE));
        assert!(parse(&["--spatial-mode","parallel","--spatial-tile","8"]).is_ok());
        assert!(parse(&["--spatial-mode","parallel","--spatial-tile","512"]).is_ok());
    }

    #[test]
    fn spatial_server_builds_expanded_native_options_from_roster_file() {
        let path = temp_path("roster");
        std::fs::write(&path, roster_json(119)).unwrap();
        let path_text = path.to_string_lossy().into_owned();
        let args = parse(&["--roster-file",&path_text,"--map","wide.map","--seed","0x5eed",
            "--spatial-mode","parallel","--spatial-tile","16"]).unwrap();
        let options = build_options(&args, PathBuf::from("retail"), Vec::new()).unwrap();
        let roster = options.expanded_roster.as_ref().expect("checked roster loaded");
        assert_eq!(roster.len(), 120);
        assert!(options.opponents.is_empty());
        assert_eq!(options.spatial_mode, ComputeMode::Parallel);
        assert_eq!(options.spatial_tile, 16);
        let launch = roster.to_launch_session("wide.map").unwrap();
        assert_eq!(launch.humans.len(), 1);
        assert_eq!(launch.opponents.len(), 119);
        assert_eq!(launch.opponents.last().unwrap().raw_slot_index, 119);
        drop(options);

        std::fs::write(&path, roster_json(120)).unwrap();
        assert!(build_options(&args, PathBuf::from("retail"), Vec::new())
            .unwrap_err()
            .contains("at most 119 AI seats"));
        std::fs::write(&path, "{not json").unwrap();
        assert!(build_options(&args, PathBuf::from("retail"), Vec::new()).is_err());
        let _ = std::fs::remove_file(&path);
    }
}

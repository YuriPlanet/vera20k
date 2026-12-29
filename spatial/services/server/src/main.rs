//! Independent single-session authority host. Native JSONL remains the wire
//! contract; the existing diagnostic gateway owns wall-clock stepping.
#![forbid(unsafe_code)]
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::ExitCode;
use vera20k_spatial_upstream_adapter::{self as native, Difficulty, NativeOptions, NativeSession};

const USAGE: &str = "Usage: vera20k-spatial-server [--ra2-dir DIR] [--map NAME_OR_PATH]\n\
 [--seed N] [--opponents 0..7] [--difficulty easy|normal|hard|vera]\n\
 [--max-ticks N] [--spectate] [--script FILE] [--bot N=FILE]...\n\
 One native JSONL authority session on stdin/stdout; diagnostics on stderr.\n\
 Spatial mode is selected by native VERA20K_SPATIAL_* launch environment.\n\
 No public listener or independent regional Tick is enabled.";

#[derive(Debug)]
struct Args {
    retail_dir: Option<PathBuf>, map: String, seed: u32, opponents: usize,
    difficulty: Difficulty, max_ticks: Option<u64>, spectate: bool,
    script: Option<PathBuf>, bots: Vec<(usize, PathBuf)>,
}

fn parse_args(args: &[String]) -> Result<Args, String> {
    let mut result = Args { retail_dir: None, map: "Dustbowl.mmx".into(), seed: 0,
        opponents: 1, difficulty: Difficulty::Normal, max_ticks: None, spectate: false,
        script: None, bots: Vec::new() };
    let mut args = args.iter();
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--ra2-dir" => result.retail_dir = Some(PathBuf::from(value()?)),
            "--map" => result.map = value()?.clone(),
            "--script" => result.script = Some(PathBuf::from(value()?)),
            "--seed" => {
                let text = value()?;
                result.seed = match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
                    Some(hex) => u32::from_str_radix(hex,16), None => text.parse(),
                }.map_err(|_| "--seed must be a u32")?;
            }
            "--opponents" => result.opponents = value()?.parse::<usize>().ok()
                .filter(|n| *n <= 7).ok_or("--opponents must be between 0 and 7")?,
            "--difficulty" => result.difficulty = match value()?.as_str() {
                "easy" => Difficulty::Easy, "normal" => Difficulty::Normal,
                "hard" => Difficulty::Hard, "vera" => Difficulty::Vera,
                _ => return Err("invalid --difficulty".into()),
            },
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
    if result.spectate && result.opponents < 2 { return Err("--spectate needs two opponents or more".into()); }
    if result.bots.iter().any(|(seat,_)| *seat >= result.opponents) { return Err("bot seat not present".into()); }
    if result.map.is_empty() { return Err("empty --map".into()); }
    Ok(result)
}

fn run(args: Args) -> Result<(), String> {
    let retail_dir = native::resolve_retail_dir(args.retail_dir)?;
    let stdin = io::stdin();
    let input: Box<dyn BufRead> = match args.script {
        Some(path) => Box::new(BufReader::new(std::fs::File::open(&path)
            .map_err(|e| format!("{}: {e}",path.display()))?)),
        None => Box::new(stdin.lock()),
    };
    let mut folder = None;
    let mut bots = Vec::new();
    for (seat,path) in args.bots {
        let name = path.file_name().and_then(|s| s.to_str()).ok_or("invalid bot filename")?.to_owned();
        let absolute = std::path::absolute(&path).map_err(|e| e.to_string())?;
        let dir = absolute.parent().ok_or("bot directory missing")?.to_owned();
        if folder.get_or_insert_with(|| dir.clone()) != &dir { return Err("bots must share one folder".into()); }
        bots.push((seat,name));
    }
    native::configure_process_bots_dir(folder);
    let options = NativeOptions { retail_dir, map: args.map, seed: args.seed,
        opponents: native::default_opponents(args.opponents,args.difficulty)?,
        max_ticks: args.max_ticks, spectate: args.spectate, bots };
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
    #[test]
    fn spatial_server_gateway_launch_options() {
        let options = parse(&["--ra2-dir","retail","--map","fixture","--seed","0xffffffff","--opponents","3","--difficulty","hard","--max-ticks","12"]).unwrap();
        assert_eq!(options.retail_dir,Some(PathBuf::from("retail")));
        assert_eq!((options.map,options.seed,options.opponents,options.difficulty,options.max_ticks),
            ("fixture".into(),u32::MAX,3,Difficulty::Hard,Some(12)));
    }
    #[test]
    fn spatial_server_refuses_invalid_options() {
        for args in [&["--map"][..], &["--map", ""], &["--seed","4294967296"], &["--opponents","8"],
            &["--max-ticks","0"], &["--spectate"], &["--bot","2=bot.wasm"],
            &["--bot","1=a","--bot","1=b"], &["--unknown"]] {
            assert!(parse(args).is_err(), "{args:?}");
        }
    }
}

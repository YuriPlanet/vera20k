//! Compare two computer profiles using the same map, seeds and mirrored seats.
//! Each match gets a fresh sim-bench process and a private report directory.

use super::ai_report::MatchSummary;
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Experiment {
    map: String,
    seeds: Vec<u32>,
    contestants: BTreeMap<String, Vec<String>>,
    ra2_dir: Option<PathBuf>,
    computers: Option<u32>,
    ticks: Option<u64>,
    sample_every: Option<u64>,
    swap_seats: Option<bool>,
    jobs: Option<usize>,
    #[serde(default)]
    base_args: Vec<String>,
    #[serde(default)]
    extra_args: Vec<String>,
}

#[derive(Serialize)]
struct Match {
    id: String,
    seed: u32,
    assignments: BTreeMap<String, Vec<u32>>,
    args: Vec<String>,
}

fn path_arg(root: &Path, path: &str) -> Result<String> {
    ensure!(!path.is_empty(), "missing file name");
    root.join(path)
        .into_os_string()
        .into_string()
        .map_err(|_| anyhow::anyhow!("non-UTF-8 path"))
}

// An experiment may tune participants, but never select an executable,
// change the match identity, start another batch or redirect the output.
fn append_options(
    out: &mut Vec<String>,
    root: &Path,
    options: &[String],
    seats: &[u32],
) -> Result<()> {
    let mut args = options.iter();
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--serial-paths" | "--serial-scans" | "--client-timing" if seats.is_empty() => {
                out.push(flag.clone());
                continue;
            }
            "--difficulty" | "--teams" | "--countries" | "--country" | "--threads"
            | "--vera-ai-ini" | "--watchers"
                if seats.is_empty() => {}
            "--original-ai" | "--previous-vera" | "--legacy-commander" | "--income-cut"
            | "--seat-vera-ai-ini" | "--bot" => {}
            _ => bail!("unsupported batch option {flag}"),
        }
        let raw = args
            .next()
            .with_context(|| format!("missing value for {flag}"))?;
        ensure!(!raw.starts_with("--"), "missing value for {flag}");
        if flag == "--watchers" {
            ensure!(raw == "1", "comparisons use one observer");
            continue;
        }
        let slot = match flag.as_str() {
            "--bot" => raw.split('=').next(),
            "--seat-vera-ai-ini" | "--income-cut" => raw.split(':').next(),
            _ => Some(raw.as_str()),
        };
        if seats.is_empty() {
            ensure!(
                !raw.contains("{seat}"),
                "seat placeholders belong in contestant arguments"
            );
        } else {
            ensure!(
                slot == Some("{seat}"),
                "{flag} must target the assigned seat"
            );
        }
        for &seat in if seats.is_empty() { &[0][..] } else { seats } {
            let value = raw.replace("{seat}", &seat.to_string());
            let value = match flag.as_str() {
                "--vera-ai-ini" => path_arg(root, &value)?,
                "--seat-vera-ai-ini" => {
                    let (who, path) = value.split_once(':').context("expected seat:path")?;
                    format!("{who}:{}", path_arg(root, path)?)
                }
                _ => value,
            };
            out.extend([flag.clone(), value]);
        }
    }
    Ok(())
}

impl Experiment {
    fn plan(&self, root: &Path) -> Result<Vec<Match>> {
        let count = self.computers.unwrap_or(2);
        ensure!(
            count >= 2
                && count < crate::skirmish_launch::NETWORK_PLAYER_SLOT_COUNT as u32
                && count % 2 == 0,
            "need an even number of computer seats and room for one observer"
        );
        ensure!(
            self.contestants.len() == 2
                && self
                    .contestants
                    .keys()
                    .all(|s| !s.trim().is_empty() && !s.contains(['|', '\n', '\r'])),
            "expected two named contestants"
        );
        ensure!(
            !self.seeds.is_empty()
                && self.seeds.iter().collect::<BTreeSet<_>>().len() == self.seeds.len(),
            "provide distinct seeds"
        );
        let ticks = self.ticks.unwrap_or(9000);
        ensure!(
            ticks > 0 && self.sample_every != Some(0),
            "ticks and sampling interval must be positive"
        );
        let mut common = vec![
            "--scenario".into(),
            "skirmish".into(),
            "--map".into(),
            self.map.clone(),
            "--computers".into(),
            count.to_string(),
            "--ticks".into(),
            ticks.to_string(),
            "--watchers".into(),
            "1".into(),
        ];
        if let Some(path) = &self.ra2_dir {
            common.extend([
                "--ra2-dir".into(),
                path_arg(root, path.to_str().context("non-UTF-8 game path")?)?,
            ]);
        }
        if let Some(every) = self.sample_every {
            common.extend(["--ai-sample-every".into(), every.to_string()]);
        }
        append_options(&mut common, root, &self.base_args, &[])?;
        let mut plan = Vec::new();
        for &seed in &self.seeds {
            for mirror in 0..=usize::from(self.swap_seats.unwrap_or(true)) {
                let mut args = common.clone();
                args.extend(["--seed".into(), seed.to_string()]);
                let mut assignments = BTreeMap::new();
                for (i, (name, template)) in self.contestants.iter().enumerate() {
                    let start = (i ^ mirror) as u32 * (count / 2) + 1;
                    let seats: Vec<_> = (start..start + count / 2).collect();
                    append_options(&mut args, root, template, &seats)?;
                    assignments.insert(name.clone(), seats);
                }
                append_options(&mut args, root, &self.extra_args, &[])?;
                plan.push(Match {
                    id: format!("seed-{seed}-{mirror}"),
                    seed,
                    assignments,
                    args,
                });
            }
        }
        Ok(plan)
    }
}

#[derive(Serialize, Default)]
struct Score {
    matches: usize,
    wins: usize,
    losses: usize,
    draws: usize,
    timeouts: usize,
    errors: usize,
    win_rate: Option<f64>,
    average_duration_s: Option<f64>,
    average_metrics: BTreeMap<&'static str, f64>,
    reason_events: BTreeMap<String, u64>,
}

impl Score {
    fn average(&mut self) {
        let n = self.matches - self.errors;
        if n > 0 {
            self.win_rate = Some(self.wins as f64 / n as f64);
            self.average_duration_s = self.average_duration_s.map(|t| t / n as f64);
            for value in self.average_metrics.values_mut() {
                *value /= n as f64;
            }
        }
    }
}

fn score_match(
    game: &Match,
    report: &MatchSummary,
    totals: &mut BTreeMap<String, Score>,
) -> Result<Value> {
    ensure!(
        report.completed && report.error.is_none() && report.seed == game.seed,
        "incomplete or mismatched report"
    );
    let expected: BTreeSet<_> = game.assignments.values().flatten().copied().collect();
    let actual: BTreeSet<_> = report.houses.iter().filter_map(|h| h.seat).collect();
    ensure!(
        expected == actual
            && expected.len() == report.houses.len()
            && report.houses.iter().all(|h| h.final_sample.is_some()),
        "incomplete computer roster"
    );
    ensure!(
        report.winner_seats.iter().all(|s| expected.contains(s)),
        "unexpected winning seat"
    );
    let winners: Vec<_> = game
        .assignments
        .iter()
        .filter(|(_, seats)| seats.iter().any(|s| report.winner_seats.contains(s)))
        .map(|(name, _)| name)
        .collect();
    let result = if !report.decided {
        "timeout"
    } else if winners.len() == 1 {
        "decided"
    } else {
        "draw"
    };
    let mut metrics = BTreeMap::new();
    for (name, seats) in &game.assignments {
        let score = totals.get_mut(name).expect("planned contestant");
        match result {
            "timeout" => score.timeouts += 1,
            "draw" => score.draws += 1,
            _ if winners[0] == name => score.wins += 1,
            _ => score.losses += 1,
        }
        *score.average_duration_s.get_or_insert(0.) += report.duration_s;
        let mut values = BTreeMap::new();
        let mut reasons = BTreeMap::new();
        let mut defeated = 0usize;
        for h in &report.houses {
            if !h.seat.is_some_and(|s| seats.contains(&s)) {
                continue;
            }
            let sample = h.final_sample.as_ref().expect("checked roster");
            defeated += usize::from(h.defeated);
            for (key, value) in [
                ("credits", f64::from(sample.credits)),
                ("spent", f64::from(sample.spent)),
                ("units", f64::from(sample.counts.unit)),
                ("structures", f64::from(sample.counts.structure)),
                ("peak_units", f64::from(h.peak_units)),
                ("built", f64::from(sample.built)),
                ("units_lost", f64::from(sample.units_lost)),
                ("buildings_lost", f64::from(sample.buildings_lost)),
            ] {
                *values.entry(key).or_insert(0.) += value / seats.len() as f64;
            }
            for (key, &count) in &h.reason_events {
                *reasons.entry(key.clone()).or_insert(0u64) += u64::from(count);
            }
        }
        for (&key, value) in &values {
            *score.average_metrics.entry(key).or_default() += value;
        }
        for (key, count) in &reasons {
            *score.reason_events.entry(key.clone()).or_default() += count;
        }
        metrics.insert(name, json!({"metrics":values,"reason_events":reasons,"houses_defeated":defeated,"seats":seats}));
    }
    Ok(
        json!({"result":result, "winners":winners, "ticks_completed":report.ticks_completed,
        "duration_s":report.duration_s, "per_contestant":metrics}),
    )
}

/// Run each plan entry once and keep the report in plan order, even with
/// multiple workers. The CLI supplies the launcher for this same binary.
pub fn run(
    config_path: &Path,
    out: &Path,
    dry_run: bool,
    jobs: Option<usize>,
    seeds: Option<Vec<u32>>,
    launch: impl Fn(&[String], &Path) -> Result<()> + Sync,
) -> Result<()> {
    let config_path = config_path.canonicalize()?;
    let root = config_path.parent().context("missing config directory")?;
    let data = fs::read(&config_path)?;
    let mut config: Experiment = serde_json::from_slice(&data)?;
    if let Some(seeds) = seeds {
        config.seeds = seeds;
    }
    let plan = config.plan(root)?;
    let jobs = jobs.or(config.jobs).unwrap_or(1);
    ensure!((1..=32).contains(&jobs), "jobs must be between 1 and 32");
    // Never reuse earlier match summaries or overwrite a previous experiment.
    if let Some(parent) = out.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::create_dir(out)
        .with_context(|| format!("choose a new output directory: {}", out.display()))?;
    let out = out.canonicalize()?;
    fs::write(out.join("config.json"), data)?;
    let matches = out.join("matches");
    fs::create_dir(&matches)?;
    let run_one = |game: &Match| -> Result<()> {
        let dir = matches.join(&game.id);
        fs::create_dir(&dir)?;
        let mut args = game.args.clone();
        args.extend([
            "--ai-report-dir".to_owned(),
            dir.to_str()
                .context("non-UTF-8 output directory")?
                .to_owned(),
        ]);
        launch(&args, &dir)
    };
    let mut status = Vec::new();
    if !dry_run {
        status = std::thread::scope(|scope| -> Result<Vec<_>> {
            let workers = jobs.min(plan.len());
            let mut handles = Vec::new();
            for first in 0..workers {
                let assigned = plan.iter().enumerate().skip(first).step_by(workers);
                let execute = &run_one;
                handles.push(std::thread::Builder::new().spawn_scoped(scope, move || {
                    assigned
                        .map(|(i, game)| (i, execute(game)))
                        .collect::<Vec<_>>()
                })?);
            }
            let mut results = Vec::new();
            for handle in handles {
                results.extend(
                    handle
                        .join()
                        .map_err(|_| anyhow::anyhow!("batch worker panicked"))?,
                );
            }
            results.sort_by_key(|(i, _)| *i);
            Ok(results)
        })?;
    }
    let mut totals: BTreeMap<String, Score> = config
        .contestants
        .keys()
        .map(|name| (name.clone(), Score::default()))
        .collect();
    let mut records = Vec::new();
    let mut rows = String::new();
    let mut failed = 0;
    let mut status = status.into_iter();
    for game in &plan {
        let mut entry = serde_json::to_value(game)?;
        let outcome = if dry_run {
            json!({"result":"dry-run"})
        } else {
            for score in totals.values_mut() {
                score.matches += 1;
            }
            let (_, result) = status.next().context("missing match result")?;
            match result.and_then(|()| {
                let path = matches.join(&game.id).join("summary.json");
                let summary: MatchSummary = serde_json::from_slice(&fs::read(path)?)?;
                score_match(game, &summary, &mut totals)
            }) {
                Ok(outcome) => outcome,
                Err(error) => {
                    failed += 1;
                    for score in totals.values_mut() {
                        score.errors += 1;
                    }
                    json!({"result":"error", "error":error.to_string()})
                }
            }
        };
        let result = outcome["result"].as_str().unwrap_or("error");
        let winner = outcome["winners"][0]
            .as_str()
            .filter(|_| result == "decided")
            .unwrap_or("-");
        let label = if matches!(result, "timeout" | "draw" | "decided") {
            format!("[{}](matches/{}/digest.md)", game.id, game.id)
        } else {
            game.id.clone()
        };
        writeln!(rows, "| {label} | {} | {result} | {winner} |", game.seed)?;
        entry["outcome"] = outcome;
        records.push(entry);
    }
    let mut md = String::from(
        "# Headless AI comparison\n\n| Contestant | Matches | Wins | Losses | Draws | Timeouts | Errors | Win rate | Avg units | Avg structures | Avg credits | Avg spent |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n",
    );
    let mut codes = BTreeSet::new();
    for (name, score) in &mut totals {
        score.average();
        codes.extend(score.reason_events.keys().cloned());
        let fmt = |v: Option<f64>| v.map(|n| format!("{n:.2}")).unwrap_or_else(|| "-".into());
        write!(
            md,
            "| {name} | {} | {} | {} | {} | {} | {} | {} |",
            score.matches,
            score.wins,
            score.losses,
            score.draws,
            score.timeouts,
            score.errors,
            fmt(score.win_rate)
        )?;
        for metric in ["units", "structures", "credits", "spent"] {
            write!(md, " {} |", fmt(score.average_metrics.get(metric).copied()))?;
        }
        md.push('\n');
    }
    write!(
        md,
        "\n## Matches\n\n| Match | Seed | Result | Winner |\n|---|---:|---|---|\n{rows}"
    )?;
    if !codes.is_empty() {
        let names = totals.keys().cloned().collect::<Vec<_>>().join(" | ");
        writeln!(
            md,
            "\n## Decision counts\n\n| Reason | {names} |\n|---|---:|---:|"
        )?;
        for code in codes {
            write!(md, "| {code} |")?;
            for score in totals.values() {
                write!(md, " {} |", score.reason_events.get(&code).unwrap_or(&0))?;
            }
            md.push('\n');
        }
    }
    let summary = json!({"schema_version":1, "map":config.map, "dry_run":dry_run,
        "jobs":jobs, "contestants":totals, "matches":records});
    fs::write(
        out.join("batch_summary.json"),
        serde_json::to_vec_pretty(&summary)?,
    )?;
    fs::write(out.join("batch_report.md"), md)?;
    ensure!(
        failed == 0,
        "{failed} matches failed, see batch_summary.json"
    );
    Ok(())
}

#[cfg(all(test, tests_vera_ai, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    fn example() -> Value {
        json!({"map":"arena.map","computers":4,"seeds":[17,9],"base_args":["--difficulty","vera"],
            "contestants":{"baseline":[],"candidate":["--seat-vera-ai-ini","{seat}:test.ini"]}})
    }

    #[test]
    fn mirrored_seats_keep_the_same_seed_and_resolve_relative_ini_names() {
        let config: Experiment = serde_json::from_value(example()).unwrap();
        let plan = config.plan(Path::new("experiment")).unwrap();
        assert_eq!(plan.len(), 4);
        assert_eq!(plan[0].seed, plan[1].seed);
        assert_eq!(plan[0].assignments["candidate"], [3, 4]);
        assert_eq!(plan[1].assignments["candidate"], [1, 2]);
        for seat in [1, 2] {
            assert!(plan[1].args.contains(&format!(
                "{seat}:{}",
                Path::new("experiment").join("test.ini").display()
            )));
        }
    }

    #[test]
    fn a_swapped_winner_and_metrics_follow_the_contestant() {
        let mut config: Experiment = serde_json::from_value(example()).unwrap();
        config.computers = Some(2);
        let games = config.plan(Path::new(".")).unwrap();
        let mut totals: BTreeMap<String, Score> = config
            .contestants
            .keys()
            .map(|n| (n.clone(), Score::default()))
            .collect();
        let house = |seat: u32| {
            json!({
                "name":format!("Computer{seat}"), "seat":seat, "ai_kind":"vera", "is_human":false,
                "passive":false, "defeated":seat==2,
                "final_sample":{"name":format!("Computer{seat}"),"seat":seat, "ai_kind":"vera",
                    "is_human":false,"passive":false,"defeated":seat==2, "credits":seat*50,
                    "spent":0,"score":0,"power_output":0,"power_drain":0,"low_power":false,
                    "built":0,"units_lost":0,"buildings_lost":0,
                    "counts":{"unit":seat,"infantry":0,"aircraft":0,"structure":0},
                    "roster":[],"production":[],"squads":[],"base_plan":[]},
                "peak_units":seat,"peak_infantry":0,"peak_aircraft":0,"peak_structures":0,
                "peak_squads":0,"max_under_strength":0,"peak_credits":100,"min_credits":0,
                "avg_credits":50.0,"sample_count":1,"reason_events":{"building.selected":seat}
            })
        };
        let mut summary: MatchSummary = serde_json::from_value(json!({
            "schema_version":1,"map":"arena.map","seed":17,"scenario":"skirmish",
            "tick_ms":66,"ticks_requested":9000,"ticks_completed":100,"final_tick":100,
            "duration_s":6.6,"completed":true,"decided":true,"winners":["Computer1"],
            "winner_seats":[1],"houses":[house(1),house(2)],"reason_events":{},"reason_events_dropped":0
        })).unwrap();
        score_match(&games[1], &summary, &mut totals).unwrap();
        assert_eq!(totals["candidate"].wins, 1);
        assert_eq!(totals["baseline"].losses, 1);
        assert_eq!(totals["candidate"].average_metrics["credits"], 50.);
        assert_eq!(totals["baseline"].reason_events["building.selected"], 2);
        summary.decided = false;
        summary.winner_seats.clear();
        score_match(&games[1], &summary, &mut totals).unwrap();
        assert_eq!(
            (totals["candidate"].timeouts, totals["candidate"].draws),
            (1, 0)
        );
    }

    #[test]
    fn observed_match_scores_the_surviving_computer_in_both_seat_orders() {
        use crate::headless_scenario::ai_report::{AiMatchRecorder, HouseMeta, MatchMeta};
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::{
            house_state::HouseState, scenario_session::ScenarioGameMode, world::Simulation,
        };
        let root = tempfile::tempdir().unwrap();
        let input = root.path().join("config.json");
        let out = root.path().join("comparison");
        let mut config = example();
        config["computers"] = json!(2);
        config["seeds"] = json!([17]);
        fs::write(&input, config.to_string()).unwrap();
        run(&input, &out, false, Some(1), None, |_, dir| {
            let mut sim = Simulation::new();
            crate::headless_scenario::attach_sim_drivers(&mut sim);
            sim.session_mut_for_test()
                .set_game_mode(ScenarioGameMode::Lan);
            let observer = sim.intern("Observer");
            let mut spectator = HouseState::new(observer, 0, None, true, 0, 10);
            spectator.set_is_defeated_for_test(true);
            sim.houses_mut_for_test().register(spectator);
            sim.session_mut_for_test()
                .install_multiplayer_house_identity(
                    crate::skirmish_modes::MpModeClass::Battle,
                    vec![observer],
                );
            let mut houses = Vec::new();
            for seat in 1..=2 {
                let owner = sim.intern(&format!("Computer{seat}"));
                sim.houses_mut_for_test()
                    .register(HouseState::new(owner, 0, None, false, 500, 10));
                houses
                    .push(HouseMeta::from_sim(&sim, owner, Some(seat), "computer".into()).unwrap());
            }
            assert!(sim.network_match_winners().is_none());
            let loser = sim.intern("Computer2");
            sim.houses_mut_for_test()
                .get_mut(&loser)
                .unwrap()
                .set_is_defeated_for_test(true);
            assert_eq!(sim.network_match_winners(), Some(Vec::new()));
            let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
            let meta = MatchMeta::new(
                "arena.map".into(),
                17,
                "skirmish".into(),
                66,
                9000,
                1,
                houses,
                json!({}),
            );
            let recorder = AiMatchRecorder::create(dir, meta, 66, 1).map_err(anyhow::Error::msg)?;
            recorder
                .finalize(&sim, &rules, None, 0, None)
                .map_err(anyhow::Error::msg)?;
            Ok(())
        })
        .unwrap();
        let report: Value =
            serde_json::from_slice(&fs::read(out.join("batch_summary.json")).unwrap()).unwrap();
        for name in ["baseline", "candidate"] {
            assert_eq!(report["contestants"][name]["wins"], 1);
            assert_eq!(report["contestants"][name]["losses"], 1);
            assert_eq!(report["contestants"][name]["draws"], 0);
        }
    }

    #[test]
    fn invalid_plans_cannot_pick_programs_redirect_output_or_alias_runs() {
        let mut doc = example();
        doc["engine"] = json!("other");
        assert!(serde_json::from_value::<Experiment>(doc).is_err());
        let mut config: Experiment = serde_json::from_value(example()).unwrap();
        config.extra_args = vec!["--ai-report-dir".into(), "other".into()];
        assert!(config.plan(Path::new(".")).is_err());
        config.extra_args.clear();
        config.seeds = vec![8, 8];
        assert!(config.plan(Path::new(".")).is_err());
    }

    #[test]
    fn dry_runs_skip_launch_and_failed_matches_return_a_failure_and_preserve_results() {
        let dir = tempfile::tempdir().unwrap();
        let input = dir.path().join("experiment.json");
        fs::write(&input, example().to_string()).unwrap();
        let preview = dir.path().join("preview");
        run(&input, &preview, true, None, None, |_, _| {
            panic!("dry run started a match")
        })
        .unwrap();
        assert!(run(&input, &preview, true, None, None, |_, _| Ok(())).is_err());
        let out = dir.path().join("batch");
        assert!(run(&input, &out, false, Some(2), None, |_, _| bail!("no map")).is_err());
        let data: Value =
            serde_json::from_slice(&fs::read(out.join("batch_summary.json")).unwrap()).unwrap();
        assert_eq!(data["contestants"]["baseline"]["errors"], 4);
        assert!(data["contestants"]["baseline"]["win_rate"].is_null());
        assert_eq!(data["matches"][0]["outcome"]["error"], "no map");
    }
}

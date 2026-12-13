//! Replay an authored skirmish and stream vehicle state for the movement inspector.
//! Samples are taken after a committed tick, without any hooks in movement.
use anyhow::{Context, Result, ensure};
use serde_json::json;
use std::{
    collections::BTreeMap,
    env,
    hash::{DefaultHasher, Hash, Hasher},
    io::{self, BufWriter, Write},
    path::Path,
    sync::Arc,
};
use vera20k_core::{
    headless_scenario,
    map::entities::EntityCategory,
    sim::{
        components::NavTargetRef,
        movement::{
            ground_pose::position_world_xy, path_batch::MovementWait, track_process::TrackFamily,
        },
        replay::{ReplayLog, ReplayPlayback, prepare_authored_replay_world},
        world::FrameEffects,
    },
};

fn main() -> Result<()> {
    let args: Vec<_> = env::args().collect();
    ensure!(
        args.len() == 3,
        "usage: movement-trace <recording.json> <asset directory>"
    );
    let log = Arc::new(ReplayLog::load(Path::new(&args[1]))?);
    let start = log.standalone_startup()?;
    let map = &log.header.map_name;
    let mut scene = headless_scenario::load_with_launch_and_ini(
        Path::new(&args[2]),
        map,
        start.seed(),
        start.launch_descriptor(map)?,
        &Default::default(),
        start.recorded_game_mode(),
        Some(start.native_id_prefix()?),
        None,
    )
    .map_err(anyhow::Error::msg)?;
    prepare_authored_replay_world(&mut scene.runtime.simulation);
    let mut playback = ReplayPlayback::prepare(
        &mut scene.runtime,
        Arc::clone(&log),
        &scene.source,
        scene.map.ini.content_hash(),
    )?;
    let mut out = BufWriter::new(io::stdout().lock());
    let grid = scene.sim().path_grid().context("missing path grid")?;
    let mut terrain = Vec::new();
    for y in 0..grid.height() {
        let mut row = String::new();
        for x in 0..grid.width() {
            row.push(
                if grid
                    .cell(x, y)
                    .is_some_and(|c| c.has_structural_bridge() && c.bridge_walkable)
                {
                    '='
                } else if grid.is_walkable(x, y) {
                    '.'
                } else {
                    '#'
                },
            );
        }
        terrain.push(row);
    }
    let mut inputs = DefaultHasher::new();
    serde_json::to_vec(&log.initial_scenario_services)?.hash(&mut inputs);
    for frame in &log.ticks {
        serde_json::to_vec(&(&frame.commands, &frame.scenario_services))?.hash(&mut inputs);
    }
    writeln!(
        out,
        "{}",
        json!({
            "map": map,
            "map_sha256": start.map_sha256(),
            "terrain": terrain,
            "ticks": log.ticks.len(),
            "tick_hz": log.header.tick_hz,
            "inputs": format!("{:016x}", inputs.finish()),
            "seed": start.seed(),
            "rules": log.header.rules_hash,
        })
    )?;
    let mut tick = 0;
    loop {
        let sim = scene.sim();
        let waits: BTreeMap<_, _> = sim.movement_waits().collect();
        let mut units = BTreeMap::new();
        for (id, actor, core) in sim.entities().iter_with_core() {
            if actor.category() != EntityCategory::Unit
                || !core.is_alive()
                || core.status().in_limbo()
                || !sim
                    .houses()
                    .get(&actor.owner())
                    .is_some_and(|h| h.is_human())
            {
                continue;
            }
            let Some(loco) = actor.locomotor.as_ref() else {
                continue;
            };
            let Some(family) = TrackFamily::from_kind(loco.active_kind()) else {
                continue;
            };
            let [x, y] = position_world_xy(&actor.position);
            let goal = match actor.navigation.nav_com() {
                Some(NavTargetRef::Cell { rx, ry }) => Some([rx, ry]),
                _ => None,
            };
            let head = loco
                .track_head(family)
                .filter(|_| {
                    loco.track_progress(family)
                        .is_some_and(|v| v.turn_index() >= 0)
                })
                .map(|h| [h.x, h.y]);
            let path = actor.navigation.path_replay();
            let runtime = actor.navigation.path_runtime();
            let waiting = match waits.get(&id) {
                Some(MovementWait::Merge) => "merge",
                Some(MovementWait::EmptyPath) => "path",
                Some(MovementWait::Traffic { urgency: 2 }) => "urgent",
                Some(MovementWait::Traffic { .. }) => "traffic",
                Some(MovementWait::RefusedStep) => "retry",
                Some(MovementWait::Reentry) => "reentry",
                None => "",
            };
            let unit = sim.interner().resolve(actor.type_ref());
            units.insert(
                id,
                json!([
                    unit,
                    x,
                    y,
                    core.body_facing().current(sim.session().binary_frame()),
                    core.status().on_bridge(),
                    goal,
                    head,
                    path.remaining_directions(),
                    waiting,
                    runtime.path_blocked(),
                    runtime
                        .movement_timer()
                        .remaining(sim.session().binary_frame() as i32)
                ]),
            );
        }
        writeln!(out, "{}", json!({"tick":tick,"units":units}))?;
        if !playback.can_advance() {
            break;
        }
        let result = playback
            .advance(&mut scene.runtime, &mut FrameEffects::empty())?
            .context("no committed frame")?;
        tick = result.tick.tick;
    }
    let report = playback.verification(&scene.runtime)?;
    writeln!(
        out,
        "{}",
        json!({"verified":report.checked_hashes,"final_hash":format!("{:016x}",report.final_state_hash)})
    )?;
    out.flush()?;
    Ok(())
}

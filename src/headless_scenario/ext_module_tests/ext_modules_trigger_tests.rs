//! Module triggers on a retail map: a real hit raises `TakeDamage`, the
//! record reaches `on_events` byte for byte, a filter clause holds one back,
//! queued records survive a save, and a removed trigger delivers nothing.

use std::hash::Hasher;

use vera20k_wasm_ext::EventRecord;
use vera20k_wasm_ext::triggers::{ACTION_MODULE, ACTION_SET_VAR, EVENT_TAKE_DAMAGE};

use super::{ExtModulesSlotExt, SimExtModulesExt};
use super::{Host, ModuleSource, house_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::world::FrameEffects;

const MAP: &str = "XMP03T4.MAP";
const SEED: u32 = 0x1269;
/// The module action's dispatch key, and the local variable its `SetVar`
/// action sets.
const KEY: i32 = 7;
const LOCAL: u32 = 9;

pub(super) fn scenario() -> Option<HeadlessScenario> {
    let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
    Some(crate::headless_scenario::load(&retail, MAP, SEED).expect("retail scenario loads"))
}

/// A `TriggerDef`: house 0, repeating, every difficulty, one `TakeDamage`
/// event with `clauses` (16 bytes each), then a `Module` action (key
/// [`KEY`]) and a `SetVar` of local [`LOCAL`].
fn trigger_def(clauses: &[[u8; 16]]) -> Vec<u8> {
    trigger_def_setting(LOCAL as i32, clauses)
}

/// [`trigger_def`] whose `SetVar` (target `Subject`) writes 1 to `var`.
fn trigger_def_setting(var: i32, clauses: &[[u8; 16]]) -> Vec<u8> {
    let i32s = |values: &[i32]| {
        values
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect::<Vec<_>>()
    };
    let mut out = 0i64.to_le_bytes().to_vec();
    out.extend(i32s(&[2, 7, 0, -1, 1, 2]));
    out.extend(i32s(&[EVENT_TAKE_DAMAGE, 0, 0, -1]));
    out.extend(0i64.to_le_bytes());
    out.extend(i32s(&[clauses.len() as i32, 0]));
    out.extend(clauses.concat());
    for (kind, id, value) in [(ACTION_MODULE, KEY, 0), (ACTION_SET_VAR, var, 1i64)] {
        out.extend(i32s(&[kind, 0, id, 0, 0, 0]));
        out.extend(value.to_le_bytes());
        out.extend([0; 72 - 24]);
    }
    out
}

/// Creates the trigger in `on_scenario_start` and binds it to `target`
/// (handle at 64, statuses at 72 and 76); `on_events` copies the first
/// record it ever gets to 512 and counts records at 80. Its delivery area is
/// eight records at 1024. `sections` adds custom sections in WAT.
fn module(def: &[u8], target: u64, sections: &str) -> Vec<u8> {
    let bytes = |b: &[u8]| b.iter().map(|b| format!("\\{b:02x}")).collect::<String>();
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "trigger_create" (func $create (param i32 i32 i32) (result i32)))
  (import "vera:sim@1.0" "trigger_bind" (func $bind (param i64 i64) (result i32)))
  (@custom "vera.delivery" "\01\00\04\00\00\80\03\00\00")
  {sections}
  (memory (export "memory") 1)
  (data (i32.const 2048) "{def}")
  (func (export "on_scenario_start")
    (i32.store (i32.const 76) (call $create (i32.const 2048) (i32.const {len}) (i32.const 64)))
    (i32.store (i32.const 72) (call $bind (i64.load (i32.const 64)) (i64.const {target}))))
  (func (export "on_events") (param $ptr i32) (param $count i32)
    (if (i32.eqz (i32.load (i32.const 80)))
      (then (memory.copy (i32.const 512) (local.get $ptr) (i32.const 120))))
    (i32.store (i32.const 80) (i32.add (i32.load (i32.const 80)) (local.get $count)))))"#,
        def = bytes(def),
        len = def.len(),
    ))
    .expect("test module parses")
}

/// The map's first object on the map with more than 100 Strength left.
pub(super) fn sturdy_object(scene: &HeadlessScenario) -> u64 {
    let entities = scene.sim().entities();
    entities
        .iter_with_hot()
        .find(|&(_, _, hot)| hot.health().current() > 100 && !hot.status().in_limbo())
        .map(|(id, _, _)| id)
        .expect("the map has a sturdy object")
}

/// A scene whose module bound `def` to [`sturdy_object`], after the frame
/// that ran `on_scenario_start`.
fn bound_scene(def: &[u8]) -> Option<(HeadlessScenario, u64)> {
    bound_scene_with(def, "")
}

/// [`bound_scene`] for a module that also has `sections` (WAT).
fn bound_scene_with(def: &[u8], sections: &str) -> Option<(HeadlessScenario, u64)> {
    let mut scene = scenario()?;
    let victim = sturdy_object(&scene);
    scene
        .runtime
        .simulation
        .install_ext_module(
            &scene.runtime.resources.rules,
            ModuleSource::Map,
            &module(def, victim, sections),
        )
        .expect("module installs");
    scene.tick();
    let memory = memory(&scene);
    assert_eq!(&memory[72..80], &[0; 8], "create and bind answer Ok");
    Some((scene, victim))
}

pub(super) fn memory(scene: &HeadlessScenario) -> Vec<u8> {
    scene.sim().ext_modules().slot_memory_for_test(0).to_vec()
}

pub(super) fn received(scene: &HeadlessScenario) -> i32 {
    i32::from_le_bytes(memory(scene)[80..84].try_into().expect("4 bytes"))
}

/// One direct hit of `damage` with the `SA` warhead and no attacker.
pub(super) fn hit(scene: &mut HeadlessScenario, victim: u64, damage: i32) {
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    let warhead = runtime.simulation.interner_mut_for_test().intern("SA");
    let event = EntityDamageEvent::direct_receiver(
        victim,
        damage,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: true,
            arg6: false,
        },
    );
    runtime.simulation.commit_direct_damage_receiver(
        rules,
        Some(rules.overlay_registry()),
        event,
        &mut FrameEffects::default(),
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_hit_fires_the_bound_trigger_and_on_events_gets_its_record() {
    let Some((mut scene, victim)) = bound_scene(&trigger_def(&[])) else {
        return;
    };
    let handle = i64::from_le_bytes(memory(&scene)[64..72].try_into().expect("8 bytes"));
    let frame = scene.sim().session().binary_frame();
    let health = scene
        .sim()
        .entities()
        .health(victim)
        .expect("victim")
        .current();
    hit(&mut scene, victim, 10);
    // SetVar ran at the hit; the module action waits for the module phase.
    assert!(scene.sim().trigger_runtime().local_variable_is_set(LOCAL));
    assert_eq!(received(&scene), 0);
    let sim = scene.sim();
    let (entity, entity_hot) = sim.entities().get_with_hot(victim).expect("victim lives");
    assert_eq!(entity_hot.health().current(), health - 10);
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
    let z = crate::sim::movement::ground_pose::object_world_z_leptons(
        entity,
        sim.entities().on_bridge(victim),
        sim.resolved_terrain(),
    );
    let owner = sim.houses().index_of(entity.owner()).expect("owner house");
    let expected = EventRecord {
        key: KEY,
        trigger: handle,
        holder: victim as i64,
        subject: victim as i64,
        house: house_ref(owner),
        value: 10,
        id: scene
            .runtime
            .resources
            .rules
            .warhead_index("SA")
            .expect("SA") as i32,
        frame: frame as i32,
        x,
        y,
        z,
        ..EventRecord::empty(EVENT_TAKE_DAMAGE)
    };
    scene.tick();
    assert_eq!(received(&scene), 1);
    assert_eq!(&memory(&scene)[512..632], &expected.to_bytes());
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
}

#[test]
#[ignore = "slow; CI runs it"]
fn on_frame_has_a_whole_budget_after_events_spend_from_it() {
    let line = "Frame work ".repeat(64);
    let on_frame = format!(
        r#"(import "vera:sim@1.0" "log" (func $log (param i32 i32)))
  (data (i32.const 4096) "{line}")
  (func (export "on_frame")
    (call $log (i32.const 4096) (i32.const {len}))
    (i32.store (i32.const 88) (i32.add (i32.load (i32.const 88)) (i32.const 1))))"#,
        len = line.len(),
    );
    let Some((mut scene, victim)) = bound_scene_with(&trigger_def(&[]), &on_frame) else {
        return;
    };
    let completed = |scene: &HeadlessScenario| {
        i32::from_le_bytes(memory(scene)[88..92].try_into().expect("4 bytes"))
    };
    assert_eq!(completed(&scene), 1);

    // The configured cap can pay for on_frame by itself, and what the
    // damage callback spent does not shorten it.
    let on_frame_cost = scene.sim().ext_modules().last_frame_ops()[0];
    scene
        .runtime
        .simulation
        .ext_modules_mut()
        .set_slot_frame_budget_for_test(0, on_frame_cost + 1);
    hit(&mut scene, victim, 10);
    scene.tick();

    assert_eq!(received(&scene), 1);
    assert_eq!(
        completed(&scene),
        2,
        "on_frame was cut short: {:?}",
        scene.sim().ext_modules().status(),
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_spent_frame_budget_still_delivers_one_batch() {
    let Some((mut scene, victim)) = bound_scene(&trigger_def(&[])) else {
        return;
    };
    hit(&mut scene, victim, 10);
    // ProductionAllowed spent the frame's budget before the module phase.
    let frame = scene.sim().session().binary_frame();
    let budget = scene
        .runtime
        .simulation
        .ext_modules()
        .slot_frame_budget_for_test(0);
    scene
        .runtime
        .simulation
        .ext_modules_mut()
        .charge_slot_frame_ops_for_test(0, frame, budget);
    scene.tick();
    assert_eq!(received(&scene), 1);
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
}

#[test]
fn a_queued_record_is_hashed_and_survives_a_save() {
    use crate::sim::snapshot::GameSnapshot;
    let Some((mut live, victim)) = bound_scene(&trigger_def(&[])) else {
        return;
    };
    let triggers_hash = |scene: &HeadlessScenario| {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        scene.sim().trigger_runtime().hash_state(&mut hasher);
        hasher.finish()
    };
    let before = triggers_hash(&live);
    hit(&mut live, victim, 10);
    assert_ne!(triggers_hash(&live), before, "the queued record is hashed");
    let rules = &live.runtime.resources.rules;
    let bytes = GameSnapshot::save_validated(
        live.sim(),
        0,
        rules.simulation_config_hash(),
        "module triggers",
        0,
    );
    let mut loaded = GameSnapshot::load(&bytes).expect("save loads").sim;
    crate::headless_scenario::attach_sim_drivers(&mut loaded);
    loaded
        .restore_after_snapshot_load()
        .expect("modules restore");
    loaded.rebuild_caches_after_load(
        live.sim().resolved_terrain().expect("terrain").clone(),
        Default::default(),
        rules,
    );
    loaded
        .restore_map_authority_after_snapshot_load(rules, rules.overlay_registry(), None)
        .expect("map authority restores");
    loaded.resolve_type_handles(rules);
    let mut resumed = scenario().expect("second load");
    resumed.runtime.simulation = loaded;
    assert_eq!(triggers_hash(&resumed), triggers_hash(&live));
    live.tick();
    resumed.tick();
    assert_eq!(received(&resumed), 1);
    assert_eq!(memory(&resumed)[512..632], memory(&live)[512..632]);
    assert_eq!(triggers_hash(&resumed), triggers_hash(&live));
}

#[test]
#[ignore = "slow; CI runs it"]
fn trigger_creation_refuses_a_full_module_until_a_trigger_is_removed() {
    use vera20k_wasm_ext::{Status, triggers::TriggerDef};

    let Some(mut scene) = scenario() else { return };
    let def = TriggerDef::parse(&trigger_def(&[])).expect("test trigger parses");
    let runtime = &mut scene.runtime;
    let mut rng = crate::sim::rng::SimRng::new(0);
    let mut effects = FrameEffects::empty();
    let mut orders = Vec::new();
    let mut host = Host {
        sim: &mut runtime.simulation,
        rules: &runtime.resources.rules,
        overlay_registry: None,
        frame_effects: &mut effects,
        rng: &mut rng,
        source: ModuleSource::Map,
        name: None,
        orders: &mut orders,
        rules_ini: None,
        read_batch: None,
    };
    let (first, status) = host.create_trigger(&def).expect("valid trigger");
    assert_eq!(status, Status::Ok);
    for _ in 1..256 {
        assert_eq!(
            host.create_trigger(&def).expect("valid trigger").1,
            Status::Ok
        );
    }
    assert_eq!(host.create_trigger(&def), Ok((0, Status::Refused)));
    assert_eq!(host.remove_trigger(first), Ok(Status::Ok));
    assert_eq!(
        host.create_trigger(&def).expect("reclaimed slot").1,
        Status::Ok
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn an_overfilled_event_queue_stops_its_module_without_growing() {
    use crate::sim::trigger_runtime::MAX_QUEUED_RECORDS;

    let Some((mut scene, victim)) = bound_scene(&trigger_def(&[])) else {
        return;
    };
    let handle = i64::from_le_bytes(memory(&scene)[64..72].try_into().expect("8 bytes"));
    let queue = scene.runtime.simulation.module_triggers_mut();
    let record = EventRecord {
        key: KEY,
        trigger: handle,
        subject: victim as i64,
        ..EventRecord::empty(EVENT_TAKE_DAMAGE)
    };
    for _ in 0..MAX_QUEUED_RECORDS {
        queue.enqueue(ModuleSource::Map, record);
    }
    assert_eq!(queue.queued(ModuleSource::Map), MAX_QUEUED_RECORDS);
    queue.enqueue(ModuleSource::Map, record);
    assert_eq!(queue.queued(ModuleSource::Map), MAX_QUEUED_RECORDS);

    scene.tick();
    assert_eq!(received(&scene), 0);
    let reason = scene.sim().ext_modules().status().remove(0).1;
    assert!(
        reason
            .as_deref()
            .is_some_and(|reason| reason.contains("cannot keep up")),
        "{reason:?}"
    );
}

/// Runs the SDK's trigger example when `VERA20K_TEST_TRIGGERS_WASM` names
/// its build (`wasm-sdk/examples/rust/panic-triggers`): it binds a `TakeDamage`
/// trigger to every TechnoType and, through `on_events`, sets local
/// variable 7 once a record arrives for the hit object.
#[test]
fn a_rust_built_trigger_module_receives_its_records() {
    let Some(path) = std::env::var_os("VERA20K_TEST_TRIGGERS_WASM") else {
        return;
    };
    let Some(mut scene) = scenario() else { return };
    let bytes = std::fs::read(&path).expect("module file reads");
    scene
        .runtime
        .simulation
        .install_ext_module(&scene.runtime.resources.rules, ModuleSource::Mod, &bytes)
        .expect("module installs");
    scene.tick();
    let victim = sturdy_object(&scene);
    hit(&mut scene, victim, 10);
    scene.tick();
    let status = scene.sim().ext_modules().status();
    assert_eq!(status[0].1, None, "the module is still running");
    assert!(scene.sim().trigger_runtime().local_variable_is_set(7));
    let log = scene.runtime.simulation.ext_modules_mut().take_log();
    assert!(
        log.iter().any(|l| l == "panic-triggers: hit for 10"),
        "{log:?}"
    );
}

/// Trigger and modifier handles take no object serial (RFC 0001 appendix
/// "References"): making a trigger, removing it, making another and adding
/// a modifier leave the serial the next object gets as it was. Each handle
/// is new, carries the module bit over its frame and names what it was
/// made for.
#[test]
#[ignore = "slow; CI runs it"]
fn module_handles_take_no_object_serial() {
    use vera20k_wasm_ext::{SimHost, Status, triggers::TriggerDef};

    use super::tests::prop;

    let Some(mut scene) = scenario() else { return };
    let victim = sturdy_object(&scene) as i64;
    let def = TriggerDef::parse(&trigger_def(&[])).expect("test trigger parses");
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    let sim = &mut runtime.simulation;
    let frame = u64::from(sim.session().binary_frame());
    let serial = sim.allocate_stable_id();
    let handles = sim.with_module_host(rules, ModuleSource::Map, |host| {
        let (first, status) = host.create_trigger(&def).expect("valid trigger");
        assert_eq!(status, Status::Ok);
        assert_eq!(host.remove_trigger(first), Ok(Status::Ok));
        let (second, status) = host.create_trigger(&def).expect("valid trigger");
        assert_eq!(status, Status::Ok);
        assert_eq!(host.trigger_bind(second, victim), Ok(Status::Ok));
        let firepower = prop("FirepowerMultiplier");
        let (modifier, status) = host
            .modify(victim, firepower, 1, 1 << 15, -1, 0, 0)
            .expect("valid modifier");
        assert_eq!(status, Status::Ok);
        assert_eq!(
            host.get(modifier, prop("Remaining")),
            Ok((-1, Status::Ok)),
            "the handle names the modifier"
        );
        [first, second, modifier]
    });
    assert_eq!(
        sim.allocate_stable_id(),
        serial + 1,
        "making triggers and modifiers drew no object serial"
    );
    assert!(
        handles.windows(2).all(|pair| pair[0] < pair[1]),
        "each handle is new and later than the one before: {handles:x?}"
    );
    let band = (super::MODULE_HANDLE_BIT | frame << 16) >> 16;
    for handle in handles {
        assert_eq!(handle as u64 >> 16, band, "{handle:#x} of frame {frame}");
    }
}

/// A module that only watches deaths plays the duel as it goes without it.
/// Its `Killed` trigger, bound to the GIs' type and filtered on the
/// victim's owner as a bot's autopsy is, gets the kill. Every frame, the
/// parts of the state hash outside the modules and their triggers match the
/// duel beside an idle module, and at the end so does the serial the next
/// object gets. Before trigger handles left the object counter, the watch
/// renumbered every object made after it (an object's turn draws are keyed
/// by its serial), and a bot's whole match changed.
#[test]
#[ignore = "slow; CI runs it"]
fn a_killed_watch_leaves_the_duel_as_it_plays() {
    use vera20k_wasm_ext::NAME_TECHNO_TYPE;
    use vera20k_wasm_ext::triggers::EVENT_KILLED;

    use super::event_tests::{first_record, module as event_module};
    use super::tests::{gi_duel, prop};
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::mission::MissionType;

    /// The parts of `state_hash` that hold the modules and their triggers.
    /// The object counter has a part of its own, compared every frame.
    const MODULE_PARTS: [&str; 2] = ["ext_modules", "trigger_live"];
    const IDLE: &str = r#"(module
  (memory (export "memory") 1)
  (func (export "on_scenario_start")))"#;

    let duel = |watch: bool| {
        let (mut scene, attacker, target) = gi_duel()?;
        let module = if watch {
            let sim = scene.sim();
            let rules = &scene.runtime.resources.rules;
            let russians = sim.interner().get("Russians").expect("Russians");
            let owner = house_ref(sim.houses().index_of(russians).expect("house index"));
            // Owner == the victim's house, as `where_prop` writes it.
            let mut clause = [0u8; 16];
            clause[4..8].copy_from_slice(&prop("Owner").to_le_bytes());
            clause[8..16].copy_from_slice(&owner.to_le_bytes());
            let i32s = |values: &[i32]| -> Vec<u8> {
                values.iter().flat_map(|v| v.to_le_bytes()).collect()
            };
            let mut def = 0i64.to_le_bytes().to_vec();
            def.extend(i32s(&[2, 7, 0, -1, 1, 1]));
            def.extend(i32s(&[EVENT_KILLED, 0, 0, -1]));
            def.extend(0i64.to_le_bytes());
            def.extend(i32s(&[1, 0]));
            def.extend(clause);
            def.extend(i32s(&[ACTION_MODULE, 0, KEY, 0, 0, 0]));
            def.extend(0i64.to_le_bytes());
            def.extend([0; 72 - 24]);
            let gi = rules.type_handle("E1").expect("the GI's type").0;
            event_module(&def, super::type_ref(NAME_TECHNO_TYPE, gi), "")
        } else {
            wat::parse_str(IDLE).expect("idle module parses")
        };
        super::tests::install(&mut scene, ModuleSource::Map, &module);
        scene.tick();
        Some((scene, attacker, target))
    };
    let Some((mut watched, attacker, target)) = duel(true) else {
        return;
    };
    let (mut plain, ..) = duel(false).expect("the duel loads again");
    // The Russian GI is down to 5 Strength of 125, so the American's first
    // shot kills him whichever GI fires first.
    for scene in [&mut watched, &mut plain] {
        hit(scene, target, 120);
    }
    assert_eq!(
        &memory(&watched)[72..80],
        &[0; 8],
        "create and bind answer Ok"
    );

    let order = {
        let sim = watched.sim();
        CommandEnvelope::new(
            sim.interner().get("Americans").expect("Americans house"),
            sim.session().tick() + 1,
            Command::clicked_mission(
                attacker,
                MissionType::Attack,
                crate::sim::combat::TargetKind::Entity(target),
            ),
        )
    };
    let mut orders = vec![order];
    let mut after_death = None;
    for frame in 0..600 {
        let sent = std::mem::take(&mut orders);
        for scene in [&mut watched, &mut plain] {
            scene
                .runtime
                .advance_frame(
                    &sent,
                    crate::headless_scenario::SIM_TICK_MS,
                    crate::sim::world::TickLane::Ordinary,
                    &mut FrameEffects::default(),
                )
                .expect("frame advances");
        }
        let differing: Vec<&str> = watched
            .sim()
            .state_hash_owners()
            .iter()
            .zip(plain.sim().state_hash_owners().iter())
            .filter(|((name, a), (_, b))| !MODULE_PARTS.contains(name) && a != b)
            .map(|((name, _), _)| *name)
            .collect();
        assert!(differing.is_empty(), "frame {frame}: {differing:?} differ");
        let dead = !watched.sim().entities().is_object_alive(target);
        if dead && after_death.is_none() {
            after_death = Some(frame);
        }
        if after_death.is_some_and(|died| frame >= died + 30) {
            break;
        }
    }
    assert!(after_death.is_some(), "the Russian GI never died");
    assert_eq!(received(&watched), 1, "the watch got the kill");
    let (kind, subject, ..) = first_record(&watched);
    assert_eq!((kind, subject), (EVENT_KILLED, target as i64));
    assert_eq!(
        watched.runtime.simulation.allocate_stable_id(),
        plain.runtime.simulation.allocate_stable_id(),
        "the watch drew no object serial"
    );
}

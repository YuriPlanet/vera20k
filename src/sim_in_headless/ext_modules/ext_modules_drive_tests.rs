//! The read surface for driving a house (RFC 0001 section 6i) on the retail
//! XMP03T4: object, cell and global reads, `Visible` and `Engage` for a
//! query's viewpoint, factories and superweapons, and the sight map a
//! house keeps while a module plays it.

use super::SimExtModulesExt;
use super::tests::{
    computer_tank, gi_duel, install, mem_i32, mem_i64, params_wat, prop, query_wat,
    saved_and_loaded, scenario_with_computer,
};
use super::{ModuleSource, house_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::map::entities::EntityCategory;
use crate::sim::world::selected_weapon_fire_error;
use vera20k_wasm_ext::Status;

/// `find` calls of the queries at `1024 + 256q` with `clauses[q]` clauses,
/// as WAT: status `q` at `256 + 4q`, the result at `64 + 16q`, references
/// at `4096 + 512q`.
fn find_calls(clauses: &[usize]) -> String {
    clauses
        .iter()
        .enumerate()
        .map(|(q, clauses)| {
            format!(
                "(i32.store (i32.const {}) (call $find (i32.const {}) (i32.const {}) (i32.const {}) (i32.const 64) (i32.const {})))\n",
                256 + q * 4,
                1024 + q * 256,
                64 + 16 * clauses,
                4096 + q * 512,
                64 + q * 16
            )
        })
        .collect()
}

/// A module that runs `body` once, with `get`, `set`, `find` and `action`.
fn once_module(body: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.0" "set" (func $set (param i64 i32 i64) (result i32)))
  (import "vera:sim@1.0" "find" (func $find (param i32 i32 i32 i32 i32) (result i32)))
  (import "vera:sim@1.0" "action" (func $action (param i32 i64 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_scenario_start")
    {body}))"#
    ))
    .expect("test module parses")
}

fn found(scene: &HeadlessScenario, q: usize) -> Vec<i64> {
    let count = mem_i32(scene, 0, 64 + q * 16);
    (0..count as usize)
        .map(|i| mem_i64(scene, 0, 4096 + q * 512 + i * 8))
        .collect()
}

/// `Visible` reads the viewpoint house's sight: the computer sees its own
/// tank, the player, who has not scouted the computer's base, does not.
#[test]
#[ignore = "slow; CI runs it"]
fn visible_differs_between_the_owner_and_an_unscouted_house() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (computer, _, (x, y)) = computer_tank(&mut scene);
    let human = {
        let sim = scene.sim();
        let human = sim
            .houses
            .order()
            .iter()
            .position(|id| sim.houses[id].is_human())
            .expect("the battle has a player");
        let viewer = sim.houses.order()[human];
        assert!(
            !sim.fog.is_cell_revealed(viewer, x, y),
            "the player has not scouted the computer's base"
        );
        human
    };
    let cell = Some(super::cell_ref(x, y));
    let queries = [
        query_wat(1024, 0, cell, 0, house_ref(computer), &[("Visible", 1)]),
        query_wat(1280, 0, cell, 0, house_ref(human), &[("Visible", 1)]),
        query_wat(1536, 0, cell, 0, house_ref(human), &[("Visible", 0)]),
    ];
    install(
        &mut scene,
        ModuleSource::Map,
        &once_module(&(queries.concat() + &find_calls(&[1, 1, 1]))),
    );
    scene.tick();
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
    let statuses: Vec<i32> = (0..3).map(|q| mem_i32(&scene, 0, 256 + q * 4)).collect();
    assert_eq!(statuses, [0; 3]);
    let counts: Vec<i32> = (0..3).map(|q| mem_i32(&scene, 0, 64 + q * 16)).collect();
    assert_eq!(counts, [1, 0, 1]);
}

/// `Factory.<Kind>.*` follow the house's factory: two GIs queued show the
/// first in production and two entries, then the finished one ready.
#[test]
#[ignore = "slow; CI runs it"]
fn factory_properties_follow_a_queued_production() {
    use crate::sim::production::ProductionCategory;
    let Some((mut scene, _, _)) = gi_duel() else {
        return;
    };
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    let rules = &resources.rules;
    let americans = sim.interner.get("Americans").expect("Americans");
    let house = house_ref(sim.houses.index_of(americans).expect("index"));
    let e1 = sim.interner.intern("E1");
    let factories = sim.production.factories_mut();
    assert!(factories.test_enqueue_kernel(americans, ProductionCategory::Infantry, e1, 0, 200));
    factories.test_enqueue_kernel(americans, ProductionCategory::Infantry, e1, 1, 200);
    let gi = super::type_ref(
        vera20k_wasm_ext::NAME_TECHNO_TYPE,
        rules.type_handle("E1").expect("E1").0,
    );
    let read = |sim: &mut crate::sim::world::Simulation, name: &str| {
        sim.with_module_host(rules, ModuleSource::Map, |host| {
            host.reader().read(house, prop(name))
        })
        .expect("a valid read")
    };
    let names = [
        "Factory.Infantry.Type",
        "Factory.Infantry.Progress",
        "Factory.Infantry.Ready",
        "Factory.Infantry.Queued",
        "Factory.Vehicle.Type",
        "Factory.Vehicle.Queued",
    ];
    let queued: Vec<_> = names.iter().map(|name| read(sim, name)).collect();
    let ok = |value| (value, Status::Ok);
    assert_eq!(queued, [ok(gi), ok(0), ok(0), ok(2), ok(0), ok(0)]);
    assert!(
        sim.production
            .factories_mut()
            .test_arm_ready(americans, ProductionCategory::Infantry)
    );
    let ready: Vec<_> = names[..4].iter().map(|name| read(sim, name)).collect();
    assert_eq!(ready, [ok(gi), ok(100), ok(1), ok(2)]);
}

/// `find(SuperWeapons)` lists the granted Supers by house, then type; an
/// owner narrows it. A Super reads its type, owner and readiness, and a
/// `ChargePercent` write runs stock action 129.
#[test]
#[ignore = "slow; CI runs it"]
fn find_super_weapons_lists_the_houses_granted_supers() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (a, b, nuke, storm) = {
        let rules = &scene.runtime.resources.rules;
        let sim = scene.sim();
        let mut houses = sim
            .houses
            .order()
            .iter()
            .enumerate()
            .filter(|(_, id)| {
                sim.super_weapons.get(id).is_some()
                    && sim.houses.get(id).is_some_and(|h| !h.multiplay_passive())
            })
            .map(|(index, _)| index);
        let a = houses.next().expect("a house with Supers");
        let b = houses.next().expect("a second house with Supers");
        (
            a,
            b,
            rules
                .super_weapon_index("NukeSpecial")
                .expect("NukeSpecial"),
            rules
                .super_weapon_index("LightningStormSpecial")
                .expect("LightningStormSpecial"),
        )
    };
    let all = query_wat(1024, 8, None, 0, 0, &[]);
    let of_b = query_wat(1280, 8, None, house_ref(b), 0, &[]);
    let first = "(i64.load (i32.const 4096))";
    let reads: String = ["Type", "Owner", "Ready", "ChargePercent"]
        .iter()
        .enumerate()
        .map(|(i, name)| {
            format!(
                "(i32.store (i32.const {}) (call $get {first} (i32.const {}) (i32.const {})))\n",
                600 + i * 4,
                prop(name),
                640 + i * 8
            )
        })
        .collect();
    let body = format!(
        "{grant_a} {grant_b}
    (i32.store (i32.const 0) (call $action (i32.const 34) (i64.const {house_a}) (i32.const 128) (i32.const 72) (i32.const 3000)))
    (i32.store (i32.const 4) (call $action (i32.const 34) (i64.const {house_b}) (i32.const 384) (i32.const 72) (i32.const 3008)))
    {all} {of_b} {finds} {reads}
    (i32.store (i32.const 8) (call $set {first} (i32.const {charge}) (i64.const 50)))
    (i32.store (i32.const 12) (call $get {first} (i32.const {charge}) (i32.const 680)))",
        grant_a = params_wat(128, nuke as i32, 0, 0, 0),
        grant_b = params_wat(384, storm as i32, 0, 0, 0),
        house_a = house_ref(a),
        house_b = house_ref(b),
        finds = find_calls(&[0, 0]),
        charge = prop("ChargePercent"),
    );
    install(&mut scene, ModuleSource::Map, &once_module(&body));
    scene.tick();
    assert_eq!(scene.sim().ext_modules().status()[0].1, None);
    let statuses: Vec<i32> = [0, 4, 256, 260, 600, 604, 608, 612, 8, 12]
        .iter()
        .map(|&at| mem_i32(&scene, 0, at))
        .collect();
    assert_eq!(statuses, [0; 10]);
    let (nuke_ref, storm_ref) = (super::super_ref(a, nuke), super::super_ref(b, storm));
    let granted: Vec<i64> = {
        let rules = &scene.runtime.resources.rules;
        let sim = scene.sim();
        (0..sim.houses.order().len())
            .flat_map(|house| (0..rules.super_weapon_order.len()).map(move |i| (house, i)))
            .filter(|&(house, i)| {
                let owner = sim.houses.order()[house];
                sim.interner
                    .get(&rules.super_weapon_order[i])
                    .and_then(|ty| sim.super_weapons.get(&owner)?.get(&ty))
                    .is_some_and(|instance| instance.is_active())
            })
            .map(|(house, i)| super::super_ref(house, i))
            .collect()
    };
    assert!(granted.contains(&nuke_ref) && granted.contains(&storm_ref));
    assert_eq!(found(&scene, 0), granted);
    assert_eq!(found(&scene, 1), [storm_ref]);
    let first = found(&scene, 0)[0];
    let (house, index) = ((first >> 16) as usize & 0xFFFF, first as usize & 0xFFFF);
    assert_eq!(
        mem_i64(&scene, 0, 640),
        super::type_ref(vera20k_wasm_ext::NAME_SUPER_WEAPON, index as u32)
    );
    assert_eq!(mem_i64(&scene, 0, 648), house_ref(house));
    assert!((0..=1).contains(&mem_i64(&scene, 0, 656)));
    assert!((0..=100).contains(&mem_i64(&scene, 0, 664)));
    // SetPercentage's f32 0.01 leaves 50% one frame short of half.
    assert!((49..=50).contains(&mem_i64(&scene, 0, 680)));
}

/// A host read of `name` on `reference`, without a viewpoint.
fn host_read(scene: &mut HeadlessScenario, reference: i64, name: &str) -> (i64, Status) {
    let runtime = &mut scene.runtime;
    runtime
        .simulation
        .with_module_host(&runtime.resources.rules, ModuleSource::Map, |host| {
            host.reader().read(reference, prop(name))
        })
        .expect("a valid read")
}

/// `NearbyEnemyCount` counts the enemy GIs within the GI's `Sight=`, not a
/// friend beside it or an enemy far off. `TargetInRange` and
/// `CanFireAtTarget` read 0 without a target and against the far enemy;
/// against the near one InRange holds and `CanFireAtTarget` is
/// GetFireError's Ok. A GI is not cloaked and has no door or working body
/// mode.
#[test]
#[ignore = "slow; CI runs it"]
fn a_gi_reads_its_nearby_enemies_and_its_target() {
    use crate::sim::combat::TargetKind;
    use crate::sim::combat::fire_error::FireError;
    let Some((mut scene, attacker, target)) = gi_duel() else {
        return;
    };
    let far = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scene.runtime;
        let rules = &resources.rules;
        let (x, y) = sim
            .entities()
            .get(attacker)
            .map(|e| (e.position.rx(), e.position.ry()))
            .expect("attacker");
        sim.spawn_object("E1", "Russians", x + 1, y + 1, 0, rules)
            .expect("a second near enemy");
        sim.spawn_object("E1", "Americans", x, y + 1, 0, rules)
            .expect("a friend");
        let far = (x + 30..x + 90)
            .find_map(|fx| sim.spawn_object("E1", "Russians", fx, y, 0, rules))
            .expect("a far enemy");
        sim.resolve_type_handles(rules);
        far
    };
    let ok = |value| (value, Status::Ok);
    let me = attacker as i64;
    assert_eq!(host_read(&mut scene, me, "NearbyEnemyCount"), ok(2));
    assert_eq!(host_read(&mut scene, me, "TargetInRange"), ok(0));
    assert_eq!(host_read(&mut scene, me, "CanFireAtTarget"), ok(0));
    let aim = |scene: &mut HeadlessScenario, at: u64| {
        scene
            .runtime
            .simulation
            .substrate
            .entities
            .get_mut(attacker)
            .expect("attacker")
            .attack_target
            .set_for_test(Some(TargetKind::Entity(at)));
    };
    aim(&mut scene, far);
    assert_eq!(host_read(&mut scene, me, "TargetInRange"), ok(0));
    assert_eq!(host_read(&mut scene, me, "CanFireAtTarget"), ok(0));
    aim(&mut scene, target);
    let error = {
        let runtime = &scene.runtime;
        selected_weapon_fire_error(
            &runtime.simulation.substrate.occupancy,
            &runtime.simulation.substrate.entities,
            &runtime.simulation.bombs,
            &runtime.simulation.substrate.voxel_anims,
            &runtime.simulation.interner,
            &runtime.simulation.terrain_objects,
            &runtime.simulation.session,
            &runtime.simulation.fog,
            &runtime.simulation.house_alliances,
            &runtime.simulation.active_wave_links,
            &runtime.simulation.houses,
            runtime.simulation.map.resolved_terrain.as_ref(),
            runtime.simulation.map.overlay_grid.as_ref(),
            &runtime.simulation.power_states,
            &runtime.resources.rules,
            attacker,
            TargetKind::Entity(target),
            true,
        )
    };
    assert_ne!(error, FireError::Range, "two cells off is in range");
    assert_eq!(host_read(&mut scene, me, "TargetInRange"), ok(1));
    assert_eq!(
        host_read(&mut scene, me, "CanFireAtTarget"),
        ok(i64::from(error == FireError::Ok))
    );
    assert_eq!(host_read(&mut scene, me, "Cloaked"), ok(0));
    let unsupported = (0, Status::Unsupported);
    assert_eq!(host_read(&mut scene, me, "DoorOpen"), unsupported);
    assert_eq!(host_read(&mut scene, me, "Animating"), unsupported);
}

/// `DoorOpen` reads a war factory's door: closed as placed, open once it
/// opens; a power plant has no door. Neither building is in its working
/// body mode (`Animating` 0).
#[test]
#[ignore = "slow; CI runs it"]
fn a_war_factory_reads_its_door() {
    let Some((mut scene, attacker, _)) = gi_duel() else {
        return;
    };
    let (factory, plant) = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut scene.runtime;
        let rules = &resources.rules;
        let americans = sim.interner.get("Americans").expect("Americans");
        let plant = sim
            .entities()
            .iter_sorted()
            .find(|(_, e)| e.category() == EntityCategory::Structure && e.owner() == americans)
            .map(|(id, _)| id)
            .expect("the American power plant");
        let (x, y) = sim
            .entities()
            .get(attacker)
            .map(|e| (e.position.rx(), e.position.ry()))
            .expect("attacker");
        let factory = (20..120_u16)
            .flat_map(|fy| (20..120_u16).map(move |fx| (fx, fy)))
            .filter(|&(fx, fy)| fx.abs_diff(x).max(fy.abs_diff(y)) >= 8)
            .find_map(|(fx, fy)| sim.spawn_object("GAWEAP", "Americans", fx, fy, 0, rules))
            .expect("a war factory");
        sim.resolve_type_handles(rules);
        (factory, plant)
    };
    let ok = |value| (value, Status::Ok);
    let unsupported = (0, Status::Unsupported);
    assert_eq!(host_read(&mut scene, factory as i64, "DoorOpen"), ok(0));
    assert_eq!(host_read(&mut scene, plant as i64, "DoorOpen"), unsupported);
    assert_eq!(host_read(&mut scene, factory as i64, "Animating"), ok(0));
    assert_eq!(host_read(&mut scene, plant as i64, "Animating"), ok(0));
    let frame = scene.sim().session.binary_frame();
    scene
        .runtime
        .simulation
        .substrate
        .entities
        .get_mut(factory)
        .expect("factory")
        .open_door(10, frame);
    assert_eq!(host_read(&mut scene, factory as i64, "DoorOpen"), ok(1));
    // A write holds how the door is drawn and leaves the door alone; -1
    // lets it go. A power plant has no door to hold.
    let write = |scene: &mut HeadlessScenario, reference: u64, value: i64| {
        let runtime = &mut scene.runtime;
        runtime
            .simulation
            .with_module_host(&runtime.resources.rules, ModuleSource::Map, |host| {
                vera20k_wasm_ext::SimHost::set(host, reference as i64, prop("DoorOpen"), value)
            })
            .expect("a valid write")
    };
    assert_eq!(write(&mut scene, factory, 0), Status::Ok);
    assert_eq!(scene.sim().ext_module_door(factory), Some(false));
    assert_eq!(
        host_read(&mut scene, factory as i64, "DoorOpen"),
        ok(1),
        "the door runs on"
    );
    assert_eq!(write(&mut scene, plant, 1), Status::Unsupported);
    assert_eq!(write(&mut scene, factory, -1), Status::Ok);
    assert_eq!(scene.sim().ext_module_door(factory), None);
}

/// A type's `Name` is a string ID of its rules ID, which `get` adds and
/// every later read repeats, and a filter read finds only once held;
/// TechnoType `Points` is the rules' value. The global `GameMode` names the
/// session's multiplayer mode class. `find(Types)` lists every TechnoType
/// for a wildcard, one for a specific type, and with a `Buildable` clause
/// the types `buildable_by_player` allows the viewpoint house; a plain
/// `Buildable` read has no viewpoint (`Unsupported`), and a Types query
/// without a type is invalid.
#[test]
#[ignore = "slow; CI runs it"]
fn types_read_their_names_points_and_buildability() {
    use vera20k_wasm_ext::{
        Area, Clause, ClauseSubject, MAX_SCAN, NAME_STRING, NAME_TECHNO_TYPE, Op, Query,
        SCOPE_TYPES, SimHost,
    };
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scene.runtime;
    let rules = &resources.rules;
    let techno = |name: &str| {
        super::type_ref(
            NAME_TECHNO_TYPE,
            rules.type_handle(name).expect("a TechnoType").0,
        )
    };
    let (mtnk, htnk) = (techno("MTNK"), techno("HTNK"));
    let points = rules.object("MTNK").expect("MTNK").points;
    let mode = sim
        .session
        .multiplayer_mode_class()
        .map_or("", crate::skirmish_modes::MpModeClass::section)
        .to_owned();
    let total = rules.all_objects().count();
    let shared: &crate::sim::world::Simulation = sim;
    let expected: Vec<Vec<i64>> = shared
        .houses
        .order()
        .iter()
        .map(|&house| {
            rules
                .all_objects()
                .enumerate()
                .filter(|(_, object)| {
                    crate::sim::production::buildable_by_player(
                        &shared.substrate.entities,
                        &shared.interner,
                        &shared.type_tech_levels,
                        &shared.production,
                        &shared.session,
                        &shared.debug_tools,
                        &shared.houses,
                        &shared.trigger_runtime,
                        &shared.ext_modules,
                        rules,
                        house,
                        object,
                    )
                })
                .map(|(id, _)| super::type_ref(NAME_TECHNO_TYPE, id as u32))
                .collect()
        })
        .collect();
    let query = |viewpoint: i64, type_ref: i64, buildable: Option<i64>| Query {
        scope: SCOPE_TYPES,
        area: Area::Map,
        type_ref,
        owner: 0,
        viewpoint,
        after: 0,
        clauses: buildable
            .map(|value| Clause {
                subject: ClauseSubject::Property(prop("Buildable")),
                op: Op::Eq,
                value,
            })
            .into_iter()
            .collect(),
        max_scan: MAX_SCAN,
    };
    let refs = |page: &vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    let any = super::type_ref(NAME_TECHNO_TYPE, u32::MAX);
    sim.with_module_host(rules, ModuleSource::Map, |host| {
        let name = prop("Name");
        assert_eq!(
            host.reader().read(htnk, name).expect("read"),
            (0, Status::NotFound),
            "no get has held HTNK"
        );
        let (id, status) = host.get(mtnk, name).expect("get");
        assert_eq!(status, Status::Ok);
        assert!(id > 0, "a string ID");
        assert_eq!(
            host.name_of(NAME_STRING, id as i32).expect("name_of"),
            ("MTNK".to_owned(), Status::Ok)
        );
        assert_eq!(host.get(mtnk, name).expect("get"), (id, Status::Ok));
        assert_eq!(
            host.reader().read(mtnk, name).expect("read"),
            (id, Status::Ok)
        );
        assert_eq!(
            host.get(mtnk, prop("Points")).expect("get"),
            (i64::from(points), Status::Ok)
        );
        let (mode_id, status) = host.get(4 << 48, prop("GameMode")).expect("get");
        let text = if mode_id == 0 {
            String::new()
        } else {
            host.name_of(NAME_STRING, mode_id as i32)
                .expect("name_of")
                .0
        };
        assert_eq!((text, status), (mode, Status::Ok));
        let (all, status) = host.find(&query(0, any, None), 4096).expect("find");
        assert_eq!((all.found.len(), status), (total, Status::Ok));
        let (one, _) = host.find(&query(0, mtnk, None), 16).expect("find");
        assert_eq!(refs(&one), [mtnk]);
        for (index, expected) in expected.iter().enumerate() {
            let view = house_ref(index);
            let (yes, _) = host.find(&query(view, any, Some(1)), 4096).expect("find");
            let (no, _) = host.find(&query(view, any, Some(0)), 4096).expect("find");
            assert_eq!(&refs(&yes), expected, "house {index}");
            assert_eq!(yes.found.len() + no.found.len(), total);
        }
        assert_eq!(
            host.reader().read(mtnk, prop("Buildable")).expect("read"),
            (0, Status::Unsupported)
        );
        assert!(host.find(&query(0, 0, None), 16).is_err());
    });
}

/// `Points=` parses into TechnoType `Points`, 0 when absent.
#[test]
fn techno_type_points_read_the_rules_key() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use vera20k_wasm_ext::NAME_TECHNO_TYPE;
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=SCORED\n1=PLAIN\n[SCORED]\nPoints=37\n[PLAIN]\nStrength=100\n",
    ))
    .expect("rules parse");
    let points = |name: &str| {
        let id = rules.type_handle(name).expect("a TechnoType").0;
        super::type_property(&rules, NAME_TECHNO_TYPE, id, "Points").expect("a valid read")
    };
    assert_eq!(points("SCORED"), (37, Status::Ok));
    assert_eq!(points("PLAIN"), (0, Status::Ok));
}

/// (the first computer house's index, the player's house index).
fn seat_and_player(scene: &HeadlessScenario) -> (usize, usize) {
    let sim = scene.sim();
    let index = |human: bool| {
        sim.houses
            .order()
            .iter()
            .position(|id| {
                let house = &sim.houses[id];
                house.is_human() == human && (human || house.base_center().is_some())
            })
            .expect("the battle has a player and a computer")
    };
    (index(false), index(true))
}

/// Spawns a Grizzly for house `owner` on the free cell nearest `centre`.
fn tank_near(scene: &mut HeadlessScenario, owner: usize, centre: (u16, u16)) -> (u16, u16) {
    let rules = &scene.runtime.resources.rules;
    let sim = &mut scene.runtime.simulation;
    let name = sim.interner.resolve(sim.houses.order()[owner]).to_string();
    for radius in 1i32..12 {
        for dy in -radius..=radius {
            for dx in -radius..=radius {
                if dx.abs().max(dy.abs()) != radius {
                    continue;
                }
                let (Ok(rx), Ok(ry)) = (
                    u16::try_from(i32::from(centre.0) + dx),
                    u16::try_from(i32::from(centre.1) + dy),
                ) else {
                    continue;
                };
                let open = sim
                    .path_grid()
                    .is_some_and(|grid| grid.is_walkable_for_infantry(rx, ry))
                    && sim.occupancy().get(rx, ry).is_none_or(|cell| {
                        cell.is_empty_on(crate::sim::movement::locomotor::MovementLayer::Ground)
                    });
                if !open {
                    continue;
                }
                let z = crate::sim::world::terrain_cell_level(
                    sim.map.resolved_terrain.as_ref(),
                    rx,
                    ry,
                )
                .unwrap_or(0);
                if sim
                    .spawn_object_at_height("MTNK", name.as_str(), rx, ry, 0, z, rules)
                    .is_some()
                {
                    sim.resolve_type_handles(rules);
                    return (rx, ry);
                }
            }
        }
    }
    panic!("no free cell near {centre:?}");
}

/// Where house `index` starts: its base centre, else its first unit.
fn start_cell(scene: &HeadlessScenario, index: usize) -> (u16, u16) {
    let sim = scene.sim();
    let owner = sim.houses.order()[index];
    sim.houses[&owner].base_center().unwrap_or_else(|| {
        sim.entities()
            .iter_sorted()
            .find(|(_, e)| e.owner() == owner && e.lifecycle.object_alive())
            .map(|(_, e)| (e.position.rx(), e.position.ry()))
            .expect("the house has an object")
    })
}

/// A module that claims house `seat`'s `SuperWeapons` in
/// `on_scenario_start` (status at 0), so its native AI keeps playing, and
/// runs `queries` with `find` every frame.
fn seat_module(seat: usize, queries: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "set" (func $set (param i64 i32 i64) (result i32)))
  (import "vera:sim@1.0" "find" (func $find (param i32 i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_scenario_start")
    (i32.store (i32.const 0) (call $set (i64.const {}) (i32.const {}) (i64.const {}))))
  (func (export "on_frame")
    {queries}))"#,
        house_ref(seat),
        prop("ControlDomains"),
        vera20k_wasm_ext::DOMAIN_SUPER_WEAPONS,
    ))
    .expect("test module parses")
}

/// RFC 0001 6i "Reads": a house a module plays keeps a sight map as a
/// player's. With its `SuperWeapons` claimed, the computer's `Visible`
/// finds the player's tank beside its base but not the one at the
/// player's unscouted start, and `Revealed` holds around its base only.
/// Without the map both read 0 for a computer house.
#[test]
#[ignore = "slow; CI runs it"]
fn a_seat_sees_what_its_own_sight_shows() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (seat, player) = seat_and_player(&scene);
    let (seat_start, player_start) = (start_cell(&scene, seat), start_cell(&scene, player));
    let near = tank_near(&mut scene, player, seat_start);
    let far = tank_near(&mut scene, player, player_start);
    let view = house_ref(seat);
    let queries = [
        query_wat(
            1024,
            0,
            Some(super::cell_ref(near.0, near.1)),
            0,
            view,
            &[("Visible", 1)],
        ),
        query_wat(
            1280,
            0,
            Some(super::cell_ref(far.0, far.1)),
            0,
            view,
            &[("Visible", 1)],
        ),
        query_wat(
            1536,
            2,
            Some(super::cell_ref(near.0, near.1)),
            0,
            view,
            &[("Revealed", 1)],
        ),
        query_wat(
            1792,
            2,
            Some(super::cell_ref(far.0, far.1)),
            0,
            view,
            &[("Revealed", 1)],
        ),
    ];
    install(
        &mut scene,
        ModuleSource::Map,
        &seat_module(seat, &(queries.concat() + &find_calls(&[1, 1, 1, 1]))),
    );
    scene.tick();
    scene.tick();
    let log = scene.runtime.simulation.ext_modules_mut().take_log();
    assert_eq!(scene.sim().ext_modules().status()[0].1, None, "{log:?}");
    assert_eq!(mem_i32(&scene, 0, 0), Status::Ok as i32, "the claim holds");
    let sim = scene.sim();
    let owner = sim.houses.order()[seat];
    assert_eq!(sim.houses.module_seats(), [owner]);
    let statuses: Vec<i32> = (0..4).map(|q| mem_i32(&scene, 0, 256 + q * 4)).collect();
    assert_eq!(statuses, [0; 4]);
    let counts: Vec<i32> = (0..4).map(|q| mem_i32(&scene, 0, 64 + q * 16)).collect();
    assert_eq!(counts[0], 1, "the tank beside the base is seen");
    assert_eq!(counts[1], 0, "the tank at the unscouted start is not");
    assert!(counts[2] > 0, "the ground around the base is revealed");
    assert_eq!(counts[3], 0, "the player's start is not");
    assert!(sim.fog.is_cell_revealed(owner, near.0, near.1));
    assert!(!sim.fog.is_cell_revealed(owner, far.0, far.1));
    // Its map notifies nothing, even admitted as the notification viewer
    // (fire disclosure and RevealToAll admit their own house offline).
    assert!(!crate::sim::world::reveal_notifies_viewer(
        &sim.session,
        &sim.houses,
        owner,
        Some(owner)
    ));
}

/// A house claimed during the match takes its map at once: in the same
/// host call that claims it, `Revealed` holds around its base, where the
/// frame before it read 0.
#[test]
#[ignore = "slow; CI runs it"]
fn a_house_claimed_during_the_match_sees_at_once() {
    let Some(mut scene) = scenario_with_computer() else {
        return;
    };
    let (seat, _) = seat_and_player(&scene);
    let base = start_cell(&scene, seat);
    let view = house_ref(seat);
    let cell = Some(super::cell_ref(base.0, base.1));
    // Frame 5 reads before claiming (query 0), frame 6 claims, then reads
    // (query 1).
    let module = wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "set" (func $set (param i64 i32 i64) (result i32)))
  (import "vera:sim@1.0" "find" (func $find (param i32 i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "on_frame")
    {}{}
    (i32.store (i32.const 16) (i32.add (i32.load (i32.const 16)) (i32.const 1)))
    (if (i32.eq (i32.load (i32.const 16)) (i32.const 5))
      (then (i32.store (i32.const 256) (call $find (i32.const 1024) (i32.const 80) (i32.const 4096) (i32.const 64) (i32.const 64)))))
    (if (i32.eq (i32.load (i32.const 16)) (i32.const 6))
      (then
        (i32.store (i32.const 0) (call $set (i64.const {view}) (i32.const {}) (i64.const {})))
        (i32.store (i32.const 260) (call $find (i32.const 1280) (i32.const 80) (i32.const 4608) (i32.const 64) (i32.const 80)))))))"#,
        query_wat(1024, 2, cell, 0, view, &[("Revealed", 1)]),
        query_wat(1280, 2, cell, 0, view, &[("Revealed", 1)]),
        prop("ControlDomains"),
        vera20k_wasm_ext::DOMAIN_SUPER_WEAPONS,
    ))
    .expect("test module parses");
    install(&mut scene, ModuleSource::Map, &module);
    for _ in 0..5 {
        assert!(scene.sim().houses.module_seats().is_empty());
        scene.tick();
    }
    scene.tick();
    let log = scene.runtime.simulation.ext_modules_mut().take_log();
    assert_eq!(scene.sim().ext_modules().status()[0].1, None, "{log:?}");
    assert_eq!(mem_i32(&scene, 0, 0), Status::Ok as i32, "the claim holds");
    assert_eq!([mem_i32(&scene, 0, 256), mem_i32(&scene, 0, 260)], [0, 0]);
    assert_eq!(mem_i32(&scene, 0, 64), 0, "no map before the claim");
    assert!(
        mem_i32(&scene, 0, 80) > 0,
        "the base is revealed at the claim"
    );
}

/// The seat's map changes nothing else: a run without the claim (no
/// module runs, so the claim itself is not hashed, and its `SuperWeapons`
/// domain decides nothing this early) plays the same frames, every state
/// hash owner but the fog equal, through a fight in which the player's
/// tanks attack the seat's nearest object, while the seat's map follows its sight.
/// A save keeps the seat and its map, and the loaded match's fog plays on
/// as the live one's.
#[test]
#[ignore = "slow; CI runs it"]
fn a_seat_map_changes_only_the_fog_and_survives_a_save() {
    use crate::sim::command::{Command, CommandEnvelope};
    let Some(mut seen) = scenario_with_computer() else {
        return;
    };
    let mut blind = scenario_with_computer().expect("second load");
    let (seat, player) = seat_and_player(&seen);
    let (owner, player_house) = {
        let sim = seen.sim();
        (sim.houses.order()[seat], sim.houses.order()[player])
    };
    let (seat_start, player_start) = (start_cell(&seen, seat), start_cell(&seen, player));
    // Eight cells from the seat's start toward the player's.
    let staging = {
        let step = |from: u16, to: u16| {
            let d = i32::from(to) - i32::from(from);
            (i32::from(from) + 8 * d.signum()) as u16
        };
        (
            step(seat_start.0, player_start.0),
            step(seat_start.1, player_start.1),
        )
    };
    let bits = vera20k_wasm_ext::DOMAIN_SUPER_WEAPONS as u8;
    {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut seen.runtime;
        let name = sim.interner.resolve(owner).to_string();
        let status = super::claims::claim_for_test(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.miners,
            &sim.interner,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.ext_modules,
            sim.session.binary_frame(),
            &name,
            bits,
            &resources.rules,
        );
        assert_eq!(status, Status::Ok);
        sim.admit_module_seat_sight(owner, &resources.rules);
    }
    assert_eq!(seen.sim().houses.module_seats(), [owner]);
    assert!(blind.sim().houses.module_seats().is_empty());
    // The player's tanks, and their attack on the seat's nearest object.
    let mut orders = Vec::new();
    for scene in [&mut seen, &mut blind] {
        let tanks: Vec<u64> = (0..4)
            .map(|_| {
                let cell = tank_near(scene, player, staging);
                scene
                    .sim()
                    .entities()
                    .iter_sorted()
                    .find(|(_, e)| {
                        e.owner() == player_house && (e.position.rx(), e.position.ry()) == cell
                    })
                    .map(|(id, _)| id)
                    .expect("the tank")
            })
            .collect();
        let sim = scene.sim();
        let target = sim
            .entities()
            .iter_sorted()
            .filter(|(_, e)| {
                e.owner() == owner && e.lifecycle.object_alive() && !e.lifecycle.in_limbo()
            })
            .min_by_key(|(_, e)| {
                let (dx, dy) = (
                    i32::from(e.position.rx()) - i32::from(staging.0),
                    i32::from(e.position.ry()) - i32::from(staging.1),
                );
                dx * dx + dy * dy
            })
            .map(|(id, _)| id)
            .expect("a seat object");
        orders.push(
            tanks
                .into_iter()
                .map(|tank| {
                    CommandEnvelope::new(
                        player_house,
                        sim.session.tick() + 1,
                        Command::clicked_mission(
                            tank,
                            crate::sim::mission::MissionType::Attack,
                            crate::sim::combat::TargetKind::Entity(target),
                        ),
                    )
                })
                .collect::<Vec<_>>(),
        );
    }
    let revealed = |scene: &HeadlessScenario| {
        let fog = &scene.sim().fog;
        (0..fog.width())
            .flat_map(|x| (0..fog.height()).map(move |y| (x, y)))
            .filter(|&(x, y)| fog.is_cell_revealed(owner, x, y))
            .count()
    };
    let first = revealed(&seen);
    assert!(first > 0, "the claim gave the seat its map");
    let others = |scene: &HeadlessScenario| -> Vec<(&'static str, u64)> {
        scene
            .sim()
            .state_hash_owners()
            .into_iter()
            .filter(|(name, _)| *name != "fog_alliances")
            .collect()
    };
    let mut orders = orders.into_iter();
    for scene in [&mut seen, &mut blind] {
        scene
            .runtime
            .advance_frame(
                &orders.next().expect("the orders"),
                crate::headless_scenario::SIM_TICK_MS,
                crate::sim::world::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("frame advances");
    }
    for frame in 2..=1800 {
        seen.tick();
        blind.tick();
        if frame % 60 == 0 {
            assert_eq!(others(&seen), others(&blind), "frame {frame}");
        }
    }
    assert!(
        revealed(&seen) > first,
        "the seat's map grew with its sight"
    );
    assert_eq!(revealed(&blind), 0, "the reference run keeps no map for it");
    let seat_losses = |scene: &HeadlessScenario| {
        scene.sim().houses[&owner].stats().units_lost()
            + scene.sim().houses[&owner].stats().buildings_lost()
    };
    let player_losses =
        |scene: &HeadlessScenario| scene.sim().houses[&player_house].stats().units_lost();
    assert!(
        seat_losses(&seen) + player_losses(&seen) > 0,
        "the fight took place"
    );

    // The load restores the seat and its map. This harness resumes the
    // world without the battle's own run state (its random streams and
    // AI setup differ at once), so only the fog is compared as both play
    // on: the seat's map keeps following its sight.
    let fog = |scene: &HeadlessScenario| {
        scene
            .sim()
            .state_hash_owners()
            .into_iter()
            .find(|(name, _)| *name == "fog_alliances")
            .expect("the fog owner")
            .1
    };
    let mut loaded = saved_and_loaded(&seen);
    assert_eq!(loaded.sim().houses.module_seats(), [owner]);
    assert_eq!(fog(&seen), fog(&loaded));
    for _ in 0..120 {
        seen.tick();
        loaded.tick();
    }
    assert_eq!(fog(&seen), fog(&loaded));
}

/// A save written before seat sight (RFC 0001 0.4.1) holds a claim but no
/// seat and no map for the claimed house. Its load admits the map
/// (`Simulation::admit_unmapped_module_seats`): the loaded seat's map holds
/// its base, the same fog as admitting the claimed house live.
#[test]
#[ignore = "slow; CI runs it"]
fn an_old_save_with_a_claim_gives_the_seat_its_map_on_load() {
    use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
    let Some(mut old) = scenario_with_computer() else {
        return;
    };
    let (seat, _) = seat_and_player(&old);
    let base = start_cell(&old, seat);
    let owner = old.sim().houses.order()[seat];
    {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut old.runtime;
        let name = sim.interner.resolve(owner).to_string();
        let status = super::claims::claim_for_test(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.substrate.miners,
            &sim.interner,
            &mut sim.houses,
            sim.map.resolved_terrain.as_ref(),
            &mut sim.ext_modules,
            sim.session.binary_frame(),
            &name,
            vera20k_wasm_ext::DOMAIN_SUPER_WEAPONS as u8,
            &resources.rules,
        );
        assert_eq!(status, Status::Ok);
        // Before seat sight a claim made no seat.
        assert!(sim.houses.seat_module_houses(std::iter::empty()).is_empty());
    }
    assert!(!old.sim().fog.by_owner().contains_key(&owner));
    let bytes = GameSnapshot::save_validated(
        old.sim(),
        0,
        old.runtime.resources.rules.simulation_config_hash(),
        "a claim before seat sight",
        0,
    );
    let resumed = scenario_with_computer().expect("second load");
    let mut snapshot = GameSnapshot::load(&bytes).expect("save loads");
    crate::headless_scenario::attach_snapshot_drivers(&mut snapshot);
    let (loaded, _) = snapshot
        .restore_player_world(
            crate::sim::world::SnapshotProcessState::Live(old.sim()),
            &resumed.runtime.resources.rules,
            resumed.sim().resolved_terrain().expect("terrain").clone(),
            *resumed.sim().terrain_speed_config(),
            PlayerSaveCells::FixtureBaseline,
        )
        .expect("player world restores");
    assert_eq!(loaded.houses.module_seats(), [owner]);
    assert!(loaded.fog.is_cell_revealed(owner, base.0, base.1));
    // The live match admitting the same house.
    {
        let sim = &mut old.runtime.simulation;
        assert_eq!(sim.houses.seat_module_houses([seat]), [owner]);
        sim.admit_module_seat_sight(owner, &old.runtime.resources.rules);
    }
    let fog = |sim: &crate::sim::world::Simulation| {
        sim.state_hash_owners()
            .into_iter()
            .find(|(name, _)| *name == "fog_alliances")
            .expect("the fog owner")
            .1
    };
    assert_eq!(fog(&loaded), fog(old.sim()));
}

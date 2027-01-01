//! The combat entries of RFC 0001 0.6.14 on a retail map: `HitByWarhead` and
//! `HitTarget`, then `CreateProjectile`, `DetonateProjectile`,
//! `RemoveProjectile`, `ProjectileIncoming`, `find` over projectiles and the
//! write to a projectile's `Target`; then the weapon, target, order and turret
//! modifiers, the write to `TurretFacing` and `TargetChanged`'s decision form.

use vera20k_wasm_ext::decide::ProjectileSpec;
use vera20k_wasm_ext::triggers::{
    EVENT_DETONATED, EVENT_HIT_BY_WARHEAD, EVENT_HIT_TARGET, EVENT_PROJECTILE_INCOMING,
    EVENT_TARGET_CHANGED,
};
use vera20k_wasm_ext::{ActionParams, Area, NAME_PROJECTILE, Query, SimHost, Status};

use super::actions::{DETONATE_PROJECTILE, REMOVE_PROJECTILE};
use super::decide_tests::{module as decider, module_answering};
use super::event_tests::{Ev, def, first_record, installed, module};
use super::tests::{first_hit, gi_duel, prop, saved_and_loaded};
use super::trigger_tests::{hit, memory, received, scenario, sturdy_object};
use super::{Host, ModuleSource, SimExtModulesExt, cell_ref, type_ref};
use crate::headless_scenario::HeadlessScenario;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandRefusal, CommandSender};
use crate::sim::world::FrameEffects;

/// A guided missile's weapon.
const WEAPON: &str = "MammothTusk";

fn record_i64(scene: &HeadlessScenario, at: usize) -> i64 {
    let memory = memory(scene);
    i64::from_le_bytes(memory[512 + at..520 + at].try_into().expect("8 bytes"))
}

fn listening(scene: HeadlessScenario, kind: i32, target: u64) -> HeadlessScenario {
    let trigger = def(0, 2, &[Ev::on(kind)], &[]);
    installed(scene, &module(&trigger, target as i64, ""))
}

/// Runs `f` on the host a map module's imports reach.
fn on_host<R>(scene: &mut HeadlessScenario, f: impl FnOnce(&mut Host<'_, '_>) -> R) -> R {
    let runtime = &mut scene.runtime;
    runtime
        .simulation
        .with_module_host(&runtime.resources.rules, ModuleSource::Map, f)
}

fn health(scene: &HeadlessScenario, id: u64) -> i32 {
    let health = scene.sim().entities().health(id);
    health.expect("the object lives").current()
}

fn missile(scene: &HeadlessScenario, target: i64) -> ProjectileSpec {
    let rules = &scene.runtime.resources.rules;
    let weapon = rules.weapon(WEAPON).expect("weapon");
    let projectile = weapon.projectile.as_deref().expect("projectile");
    ProjectileSpec {
        projectile_type: rules.projectile_index(projectile).expect("type") as i32,
        weapon: rules.weapon_index(WEAPON).expect("weapon") as i32,
        target,
        ..ProjectileSpec::default()
    }
}

fn create(
    scene: &mut HeadlessScenario,
    origin: i64,
    source: u64,
    speed: i64,
    spec: &ProjectileSpec,
) -> (i64, Status) {
    let params = ActionParams {
        other: source as i64,
        value: speed,
        ..ActionParams::default()
    };
    on_host(scene, |host| host.create_projectile(origin, &params, spec)).expect("valid arguments")
}

fn act(scene: &mut HeadlessScenario, kind: i32, target: i64) -> Status {
    on_host(scene, |host| {
        host.action(kind, target, &ActionParams::default(), "")
    })
    .expect("valid arguments")
    .1
}

fn read(scene: &mut HeadlessScenario, id: i64, name: &str) -> (i64, Status) {
    on_host(scene, |host| host.get(id, prop(name))).expect("a valid read")
}

fn found(scene: &mut HeadlessScenario, type_ref: i64, owner: i64, area: Area) -> Vec<i64> {
    let query = Query {
        scope: vera20k_wasm_ext::SCOPE_PROJECTILES,
        area,
        type_ref,
        owner,
        viewpoint: 0,
        after: 0,
        clauses: Vec::new(),
        max_scan: 4096,
    };
    let (page, status) = on_host(scene, |host| host.find(&query, 16)).expect("a valid query");
    assert_eq!(status, Status::Ok);
    page.found.iter().map(|&(_, reference)| reference).collect()
}

/// Damage raises its amount, healing a negative one, each with the warhead.
#[test]
#[ignore = "slow; CI runs it"]
fn hit_by_warhead_reports_damage_and_healing() {
    for (damage, value) in [(10, 10), (-5, -5)] {
        let Some(mut scene) = scenario() else { return };
        let victim = sturdy_object(&scene);
        hit(&mut scene, victim, 20);
        let mut scene = listening(scene, EVENT_HIT_BY_WARHEAD, victim);
        hit(&mut scene, victim, damage);
        scene.tick();
        assert_eq!(received(&scene), 1);
        let warhead = scene.runtime.resources.rules.warhead_index("SA");
        let (kind, subject, _, amount, id) = first_record(&scene);
        assert_eq!((kind, subject), (EVENT_HIT_BY_WARHEAD, victim as i64));
        assert_eq!((amount, id), (value, warhead.expect("SA") as i32));
    }
}

/// A GI's shot raises `HitTarget` on the GI, naming what it hit, the damage
/// and its weapon.
#[test]
#[ignore = "slow; CI runs it"]
fn hit_target_names_the_struck_object_and_the_weapon() {
    let Some((scene, attacker, target)) = gi_duel() else {
        return;
    };
    let mut scene = listening(scene, EVENT_HIT_TARGET, attacker);
    let loss = first_hit(&mut scene, attacker, target, |_| {});
    scene.tick();
    let (kind, subject, _, value, weapon) = first_record(&scene);
    assert_eq!((kind, subject), (EVENT_HIT_TARGET, attacker as i64));
    assert_eq!(record_i64(&scene, 32), target as i64, "other");
    assert_eq!(value, i64::from(loss));
    let rules = &scene.runtime.resources.rules;
    let name = rules.object("E1").and_then(|gi| gi.primary());
    let expected = rules.weapon_index(name.expect("the GI has a weapon"));
    assert_eq!(weapon, expected.expect("a weapon") as i32);
}

/// A created missile is announced to its target, is found by type, owner and
/// place, flies there and hits it for its source.
#[test]
#[ignore = "slow; CI runs it"]
fn a_created_projectile_is_announced_found_and_hits() {
    let Some((scene, source, target)) = gi_duel() else {
        return;
    };
    let mut scene = listening(scene, EVENT_PROJECTILE_INCOMING, target);
    let full = health(&scene, target);
    let mut spec = missile(&scene, target as i64);
    spec.origin = [0, 0, 512];
    spec.data[0] = 9;
    let (bullet, status) = create(&mut scene, source as i64, source, 0, &spec);
    assert_eq!(status, Status::Ok);
    assert_eq!(
        read(&mut scene, bullet, "Target"),
        (target as i64, Status::Ok)
    );
    assert_eq!(
        read(&mut scene, bullet, "Source"),
        (source as i64, Status::Ok)
    );
    assert_eq!(read(&mut scene, bullet, "Data0"), (9, Status::Ok));

    let kind = type_ref(NAME_PROJECTILE, spec.projectile_type as u32);
    let owner = read(&mut scene, source as i64, "Owner").0;
    let enemy = read(&mut scene, target as i64, "Owner").0;
    let cell = read(&mut scene, source as i64, "Cell").0;
    let near = Area::Circle { cell, radius: 256 };
    let far = Area::Circle {
        cell: cell_ref(1, 1),
        radius: 256,
    };
    assert_eq!(found(&mut scene, 0, 0, Area::Map), [bullet]);
    assert_eq!(found(&mut scene, kind, owner, near), [bullet]);
    assert!(found(&mut scene, 0, enemy, Area::Map).is_empty());
    assert!(found(&mut scene, 0, 0, far).is_empty());

    scene.tick();
    assert_eq!(received(&scene), 1);
    assert_eq!(first_record(&scene).0, EVENT_PROJECTILE_INCOMING);
    assert_eq!(record_i64(&scene, 32), source as i64, "other");
    assert_eq!(record_i64(&scene, 48), bullet, "projectile");
    for _ in 0..200 {
        let hit = scene.sim().entities().health(target);
        if hit.is_none_or(|health| health.current() < full) {
            assert_eq!(read(&mut scene, bullet, "Target").1, Status::Gone);
            return;
        }
        scene.tick();
    }
    panic!("the missile never hit");
}

/// `RemoveProjectile` ends a flight without an impact, `DetonateProjectile`
/// ends it with one; neither acts on a projectile that is gone.
#[test]
#[ignore = "slow; CI runs it"]
fn removing_is_silent_and_detonating_is_an_impact() {
    let Some((scene, source, target)) = gi_duel() else {
        return;
    };
    let mut scene = listening(scene, EVENT_DETONATED, source);
    let full = health(&scene, target);
    let spec = missile(&scene, target as i64);

    let (removed, _) = create(&mut scene, source as i64, source, 0, &spec);
    assert_eq!(act(&mut scene, REMOVE_PROJECTILE, removed), Status::Ok);
    assert!(found(&mut scene, 0, 0, Area::Map).is_empty());
    assert_eq!(act(&mut scene, REMOVE_PROJECTILE, removed), Status::Gone);
    assert_eq!(act(&mut scene, DETONATE_PROJECTILE, removed), Status::Gone);
    scene.tick();
    assert_eq!((received(&scene), health(&scene, target)), (0, full));

    // On the target's own spot, so its warhead reaches it.
    let (bullet, _) = create(&mut scene, target as i64, source, 0, &spec);
    assert_eq!(act(&mut scene, DETONATE_PROJECTILE, bullet), Status::Ok);
    let left = scene.sim().entities().health(target);
    assert!(left.is_none_or(|health| health.current() < full));
    assert_eq!(act(&mut scene, DETONATE_PROJECTILE, bullet), Status::Gone);
    scene.tick();
    assert_eq!(received(&scene), 1);
    assert_eq!(record_i64(&scene, 48), bullet, "projectile");
}

/// A projectile without a weapon needs a speed, harms nothing and still
/// raises `Detonated`.
#[test]
#[ignore = "slow; CI runs it"]
fn a_projectile_without_a_weapon_only_raises_detonated() {
    let Some((scene, source, target)) = gi_duel() else {
        return;
    };
    let mut scene = listening(scene, EVENT_DETONATED, source);
    let full = health(&scene, target);
    let spec = ProjectileSpec {
        weapon: -1,
        ..missile(&scene, target as i64)
    };
    assert_eq!(
        create(&mut scene, target as i64, source, 0, &spec),
        (0, Status::Refused)
    );
    let (bullet, status) = create(&mut scene, target as i64, source, 40, &spec);
    assert_eq!(status, Status::Ok);
    assert_eq!(act(&mut scene, DETONATE_PROJECTILE, bullet), Status::Ok);
    scene.tick();
    assert_eq!((received(&scene), health(&scene, target)), (1, full));
    assert_eq!(first_record(&scene).4, -1, "no warhead");
}

/// `set` of `Target` sends a guided missile elsewhere: it bursts at the new
/// cell and leaves the old target alone.
#[test]
#[ignore = "slow; CI runs it"]
fn a_retargeted_missile_flies_to_its_new_target() {
    let Some((scene, source, target)) = gi_duel() else {
        return;
    };
    let mut scene = listening(scene, EVENT_DETONATED, source);
    let full = health(&scene, target);
    let sim = scene.sim();
    let at = &sim.entities().get(source).expect("source").position;
    let (x, y) = (at.rx() - 8, at.ry());
    let mut spec = missile(&scene, target as i64);
    spec.origin = [0, 0, 1024];
    let (bullet, _) = create(&mut scene, source as i64, source, 0, &spec);
    let write = |scene: &mut HeadlessScenario, value: i64| {
        on_host(scene, |host| host.set(bullet, prop("Target"), value)).expect("a valid write")
    };
    assert_eq!(
        write(&mut scene, 0),
        Status::Refused,
        "aim at a cell instead"
    );
    assert_eq!(write(&mut scene, cell_ref(x, y)), Status::Ok);
    assert_eq!(
        read(&mut scene, bullet, "Target"),
        (cell_ref(x, y), Status::Ok)
    );
    for _ in 0..300 {
        if received(&scene) > 0 {
            break;
        }
        scene.tick();
    }
    assert_eq!(received(&scene), 1, "it burst");
    assert_eq!(health(&scene, target), full);
    let burst = memory(&scene);
    let axis = |at: usize| i32::from_le_bytes(burst[at..at + 4].try_into().expect("4 bytes"));
    let (bx, by) = (axis(512 + 96) / 256, axis(512 + 100) / 256);
    assert!(
        (bx - i32::from(x)).abs() <= 1 && (by - i32::from(y)).abs() <= 1,
        "burst at {bx},{by}, sent to {x},{y}"
    );
    assert_eq!(write(&mut scene, target as i64), Status::Gone);
}

/// Overrides `name` on `id` without a time limit; the modifier's handle.
fn modify(scene: &mut HeadlessScenario, id: u64, name: &str, value: i64) -> (i64, Status) {
    on_host(scene, |host| {
        host.modify(id as i64, prop(name), 2, value, -1, 0, 0)
    })
    .expect("valid arguments")
}

fn modified(scene: &mut HeadlessScenario, id: u64, name: &str, value: i64) -> i64 {
    let (handle, status) = modify(scene, id, name, value);
    assert_eq!(status, Status::Ok, "{name}");
    handle
}

fn unmodify(scene: &mut HeadlessScenario, handle: i64) {
    let status = on_host(scene, |host| host.unmodify(handle));
    assert_eq!(status.expect("a handle"), Status::Ok);
}

fn target_of(scene: &HeadlessScenario, id: u64) -> Option<TargetKind> {
    scene.sim().entities().attack_target_of(id)
}

/// Runs the class setter `Assign_Target` on `id`.
fn assign(scene: &mut HeadlessScenario, id: u64, target: TargetKind) {
    let runtime = &mut scene.runtime;
    runtime
        .simulation
        .assign_target_represented(
            id,
            Some(target),
            &runtime.resources.rules,
            &mut FrameEffects::default(),
        )
        .expect("the setter runs");
}

/// A Grizzly of the attacker's house next to it, holding its fire.
fn tank(scene: &mut HeadlessScenario, beside: u64) -> u64 {
    let runtime = &mut scene.runtime;
    let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
    let at = &sim.entities().get(beside).expect("lives").position;
    let (x, y) = (at.rx(), at.ry() + 1);
    let tank = sim
        .spawn_object("MTNK", "Americans", x, y, 0, rules)
        .expect("a tank");
    sim.resolve_type_handles(rules);
    modified(scene, tank, "DisableTargeting", 1);
    tank
}

/// The turret's and the hull's direction, 0..=255.
fn facings(scene: &mut HeadlessScenario, id: u64) -> (i64, i64) {
    let turret = read(scene, id as i64, "TurretFacing");
    let hull = read(scene, id as i64, "Facing");
    assert_eq!((turret.1, hull.1), (Status::Ok, Status::Ok));
    (turret.0, hull.0)
}

/// The angle from the hull to the turret, -128..=127.
fn off(scene: &mut HeadlessScenario, id: u64) -> i64 {
    let (turret, hull) = facings(scene, id);
    i64::from((turret - hull) as u8 as i8)
}

/// `PrimaryWeapon` fires the other weapon and reads it back, until the
/// modifier ends; an unknown weapon is refused. It survives a save.
#[test]
#[ignore = "slow; CI runs it"]
fn a_replaced_primary_weapon_fires_and_survives_a_save() {
    let Some((mut scene, attacker, target)) = gi_duel() else {
        return;
    };
    // A save needs the duel's houses named.
    let sim = &mut scene.runtime.simulation;
    for name in ["Americans", "Russians"] {
        let house = sim.interner().get(name).expect("house");
        let state = sim.houses_mut_for_test().get_mut(&house).expect("house");
        if state.native_scenario_name().is_none() {
            state.initialize_scenario_name(name);
        }
    }
    let own = read(&mut scene, attacker as i64, "PrimaryWeapon");
    let rules = &scene.runtime.resources.rules;
    let other = rules.weapon_index("Vulcan").expect("weapon") as i64;
    assert_ne!(own, (other, Status::Ok));
    assert_eq!(
        modify(&mut scene, attacker, "PrimaryWeapon", 1 << 20),
        (0, Status::NotFound)
    );
    let handle = modified(&mut scene, attacker, "PrimaryWeapon", other);
    let flag = modified(&mut scene, target, "Targetable", 0);
    let limit = modified(&mut scene, target, "TurretTurnLimit", 32);
    let mut resumed = saved_and_loaded(&scene);
    for scene in [&mut scene, &mut resumed] {
        assert_eq!(
            read(scene, attacker as i64, "PrimaryWeapon"),
            (other, Status::Ok)
        );
        let target = target as i64;
        assert_eq!(read(scene, target, "Targetable"), (0, Status::Ok));
        assert_eq!(read(scene, target, "TurretTurnLimit"), (32, Status::Ok));
    }
    unmodify(&mut scene, flag);
    unmodify(&mut scene, limit);
    let mut fired = listening(scene, EVENT_HIT_TARGET, attacker);
    first_hit(&mut fired, attacker, target, |_| {});
    fired.tick();
    assert_eq!(i64::from(first_record(&fired).4), other);
    unmodify(&mut fired, handle);
    assert_eq!(read(&mut fired, attacker as i64, "PrimaryWeapon"), own);
}

/// Every weapon of the rules in both slots of a `shooter`, special ones that
/// need a manager it lacks among them, leaves the game running.
fn every_weapon_in(shooter: &str) {
    let Some((mut scene, attacker, _)) = gi_duel() else {
        return;
    };
    let at = &scene.sim().entities().get(attacker).expect("GI").position;
    let (x, y) = (at.rx(), at.ry());
    let weapons = (0..)
        .take_while(|&index| scene.runtime.resources.rules.weapon_at(index).is_some())
        .count();
    assert!(weapons > 100);
    let mut spawned: Vec<u64> = Vec::new();
    let mut fought = 0;
    for weapon in 0..weapons as i64 {
        let runtime = &mut scene.runtime;
        let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
        for id in spawned.drain(..) {
            if sim.entities().get(id).is_some() {
                sim.uninit_with_rules(id, rules);
            }
        }
        let from = sim.spawn_object(shooter, "Americans", x, y + 1, 0, rules);
        let victim = sim.spawn_object("E1", "Russians", x + 2, y + 1, 0, rules);
        sim.resolve_type_handles(rules);
        spawned.extend(from.iter().chain(&victim));
        let (Some(from), Some(victim)) = (from, victim) else {
            continue;
        };
        fought += 1;
        modified(&mut scene, from, "PrimaryWeapon", weapon);
        modified(&mut scene, from, "SecondaryWeapon", weapon);
        modified(&mut scene, victim, "DisableTargeting", 1);
        assign(&mut scene, from, TargetKind::Entity(victim));
        for _ in 0..12 {
            scene.tick();
        }
    }
    assert!(fought > 100, "{fought} of {weapons} weapons were tried");
}

#[test]
#[ignore = "slow; CI runs it"]
fn any_weapon_can_replace_an_infantryman_s() {
    every_weapon_in("E1");
}

#[test]
#[ignore = "slow; CI runs it"]
fn any_weapon_can_replace_a_tank_s() {
    every_weapon_in("MTNK");
}

/// `victim` takes a scratch from `attacker`, to which it may return fire.
fn provoke(scene: &mut HeadlessScenario, victim: u64, attacker: u64) {
    use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
    let runtime = &mut scene.runtime;
    let (sim, rules) = (&mut runtime.simulation, &runtime.resources.rules);
    let warhead = sim.interner_mut_for_test().intern("SA");
    let house = sim.interner().get("Russians");
    let flags = ReceiverCallFlags {
        ignore_defenses: true,
        arg6: false,
    };
    let event = EntityDamageEvent::direct_receiver(victim, 1, 0, attacker, house, warhead, flags);
    sim.commit_direct_damage_receiver(
        rules,
        Some(rules.overlay_registry()),
        event,
        &mut FrameEffects::default(),
    );
}

/// An object with `DisableTargeting` neither picks a target nor returns
/// fire; one whose `Targetable` is 0 is neither picked nor fired back at.
#[test]
#[ignore = "slow; CI runs it"]
fn untargetable_and_disabled_objects_are_not_fought() {
    use crate::sim::combat::fire_error::FireError;
    for (on_target, name, value) in [(false, "DisableTargeting", 1), (true, "Targetable", 0)] {
        let Some((mut scene, attacker, target)) = gi_duel() else {
            return;
        };
        // The other side holds its fire in both cases.
        modified(&mut scene, target, "DisableTargeting", 1);
        let subject = if on_target { target } else { attacker };
        let handle = modified(&mut scene, subject, name, value);
        let enemy = TargetKind::Entity(target);
        let rules = &scene.runtime.resources.rules;
        let code = scene
            .sim()
            .selected_weapon_fire_error(rules, attacker, enemy, true);
        assert_eq!(code == FireError::Illegal, on_target, "{code:?}");
        let full = health(&scene, target);
        provoke(&mut scene, attacker, target);
        for _ in 0..60 {
            assert_eq!(target_of(&scene, attacker), None, "{name}");
            scene.tick();
        }
        assert_eq!(health(&scene, target), full, "{name}");
        unmodify(&mut scene, handle);
        provoke(&mut scene, attacker, target);
        assert_eq!(target_of(&scene, attacker), Some(enemy), "without {name}");
    }
}

/// `Selectable` 0 deselects the object and keeps it from being selected.
#[test]
#[ignore = "slow; CI runs it"]
fn an_unselectable_object_drops_out_of_the_selection() {
    let Some((mut scene, attacker, _)) = gi_duel() else {
        return;
    };
    let entities = scene.runtime.simulation.entities_mut_for_test();
    entities.set_selected_for_test(attacker, true);
    let handle = modified(&mut scene, attacker, "Selectable", 0);
    assert_eq!(read(&mut scene, attacker as i64, "Selected").0, 0);
    let rules = &scene.runtime.resources.rules;
    assert!(!scene.sim().can_select_object(attacker, rules));
    // A newer modifier lets it be selected; the older one applies again.
    let newer = modified(&mut scene, attacker, "Selectable", 1);
    let rules = &scene.runtime.resources.rules;
    assert!(scene.sim().can_select_object(attacker, rules));
    let entities = scene.runtime.simulation.entities_mut_for_test();
    entities.set_selected_for_test(attacker, true);
    unmodify(&mut scene, newer);
    assert_eq!(read(&mut scene, attacker as i64, "Selected").0, 0);
    unmodify(&mut scene, handle);
    let rules = &scene.runtime.resources.rules;
    assert!(scene.sim().can_select_object(attacker, rules));
}

/// `command` from the Americans' player.
fn order(scene: &mut HeadlessScenario, command: &Command) -> Result<(), CommandRefusal> {
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    runtime.simulation.apply_command_with_overlays(
        CommandSender::Player(None),
        "Americans",
        command,
        rules,
        Some(rules.overlay_registry()),
        &mut FrameEffects::default(),
    )
}

/// A player's order to an object with `IgnoreOrders` is refused, whether or
/// not the command has a number (a click's mission has none), and works again
/// once the modifier ends.
#[test]
#[ignore = "slow; CI runs it"]
fn an_object_that_ignores_orders_refuses_them() {
    let Some((mut scene, attacker, target)) = gi_duel() else {
        return;
    };
    let enemy = TargetKind::Entity(target);
    let attack = Command::Attack {
        attacker_id: attacker,
        target_id: target,
    };
    let click = Command::clicked_mission(attacker, crate::sim::mission::MissionType::Attack, enemy);
    let stop = Command::Stop {
        entity_id: attacker,
    };
    let handle = modified(&mut scene, attacker, "IgnoreOrders", 1);
    for command in [&attack, &click, &stop] {
        assert_eq!(
            order(&mut scene, command),
            Err(CommandRefusal::IgnoresOrders)
        );
    }
    assert_eq!(target_of(&scene, attacker), None);
    unmodify(&mut scene, handle);
    assert_eq!(order(&mut scene, &attack), Ok(()));
    assert_eq!(target_of(&scene, attacker), Some(enemy));
}

/// `TargetChanged`'s decision form: another target replaces the new one, 0
/// sets none, and an answer that names nothing leaves it.
#[test]
#[ignore = "slow; CI runs it"]
fn a_target_decision_replaces_refuses_or_keeps_the_target() {
    let Some((mut scene, attacker, target)) = gi_duel() else {
        return;
    };
    for id in [attacker, target] {
        modified(&mut scene, id, "DisableTargeting", 1);
    }
    let position = &scene.sim().entities().get(target).expect("lives").position;
    let cell = TargetKind::Cell(position.rx(), position.ry() + 1);
    let kind = EVENT_TARGET_CHANGED;
    let me = attacker as i64;
    let enemy = TargetKind::Entity(target);
    for (module, expected) in [
        (module_answering(kind, me, target as i64), Some(enemy)),
        (decider(kind, super::decide_tests::REFUSE, me), None),
        (module_answering(kind, me, 1 << 40), Some(cell)),
        (decider(kind, super::decide_tests::IGNORE, me), Some(cell)),
    ] {
        let Some((fresh, ..)) = gi_duel() else { return };
        let mut scene = installed(fresh, &module);
        for id in [attacker, target] {
            modified(&mut scene, id, "DisableTargeting", 1);
        }
        assign(&mut scene, attacker, cell);
        assert_eq!(target_of(&scene, attacker), expected);
    }
}

/// `TurretFacing` turns the turret at its own rate, `TurretIdleFacing` is
/// where it comes to rest, and `TurretTurnLimit` bounds both.
#[test]
#[ignore = "slow; CI runs it"]
fn a_turret_turns_rests_and_stays_within_its_limit() {
    let Some((mut scene, gi, target)) = gi_duel() else {
        return;
    };
    for id in [gi, target] {
        modified(&mut scene, id, "DisableTargeting", 1);
    }
    let tank = tank(&mut scene, gi);
    let write = |scene: &mut HeadlessScenario, id: u64, value: i64| {
        on_host(scene, |host| {
            host.set(id as i64, prop("TurretFacing"), value)
        })
    };
    assert_eq!(
        write(&mut scene, gi, 0).expect("in range"),
        Status::Unsupported
    );
    assert!(write(&mut scene, tank, 256).is_err());

    let (start, hull) = facings(&mut scene, tank);
    let aside = (hull + 64) % 256;
    assert_eq!(write(&mut scene, tank, aside).expect("ok"), Status::Ok);
    scene.tick();
    let turning = facings(&mut scene, tank).0;
    assert!(turning != start && turning != aside, "turning, not there");

    let read_rest = |scene: &mut HeadlessScenario| read(scene, tank as i64, "TurretIdleFacing");
    assert_eq!(read_rest(&mut scene), (-1, Status::Ok));
    let rest = modified(&mut scene, tank, "TurretIdleFacing", 64);
    assert_eq!(read_rest(&mut scene), (64, Status::Ok));
    for _ in 0..80 {
        scene.tick();
    }
    assert_eq!(off(&mut scene, tank), 64);
    let limit = modified(&mut scene, tank, "TurretTurnLimit", 32);
    scene.tick();
    assert_eq!(off(&mut scene, tank), 32);
    assert_eq!(
        write(&mut scene, tank, (hull + 128) % 256).expect("ok"),
        Status::Ok
    );
    for _ in 0..80 {
        scene.tick();
        assert!(off(&mut scene, tank).abs() <= 32);
    }
    // From one edge to the other the short way is through the rear, which
    // the limit bars.
    let wide = modified(&mut scene, tank, "TurretTurnLimit", 100);
    for edge in [100, -100] {
        let facing = (hull + edge).rem_euclid(256);
        let mut reached = false;
        for _ in 0..80 {
            let off = off(&mut scene, tank);
            assert!(off.abs() <= 100);
            reached |= off == edge;
            if reached {
                break;
            }
            assert_eq!(write(&mut scene, tank, facing).expect("ok"), Status::Ok);
            scene.tick();
        }
        assert!(reached, "the turret reached {edge}");
    }
    unmodify(&mut scene, wide);
    unmodify(&mut scene, rest);
    unmodify(&mut scene, limit);
    for _ in 0..80 {
        scene.tick();
    }
    assert_eq!(off(&mut scene, tank), 0, "back to the native rest");
}

/// A standing tank turns its hull to bring a target inside its turret's
/// limit, and hits it.
#[test]
#[ignore = "slow; CI runs it"]
fn a_limited_turret_turns_the_hull_to_its_target() {
    let Some((mut scene, gi, target)) = gi_duel() else {
        return;
    };
    for id in [gi, target] {
        modified(&mut scene, id, "DisableTargeting", 1);
    }
    let tank = tank(&mut scene, gi);
    modified(&mut scene, tank, "TurretTurnLimit", 0);
    let (_, before) = facings(&mut scene, tank);
    let full = health(&scene, target);
    assign(&mut scene, tank, TargetKind::Entity(target));
    for _ in 0..200 {
        scene.tick();
        assert_eq!(off(&mut scene, tank), 0);
        let left = scene.sim().entities().health(target);
        if left.is_none_or(|health| health.current() < full) {
            assert_ne!(facings(&mut scene, tank).1, before, "the hull turned");
            return;
        }
    }
    panic!("the tank never hit");
}

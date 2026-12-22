//! The combat entries of RFC 0001 0.6.11 on a retail map: `HitByWarhead` and
//! `HitTarget`, then `CreateProjectile`, `DetonateProjectile`,
//! `RemoveProjectile`, `ProjectileIncoming`, `find` over projectiles and the
//! write to a projectile's `Target`.

use vera20k_wasm_ext::decide::ProjectileSpec;
use vera20k_wasm_ext::triggers::{
    EVENT_DETONATED, EVENT_HIT_BY_WARHEAD, EVENT_HIT_TARGET, EVENT_PROJECTILE_INCOMING,
};
use vera20k_wasm_ext::{ActionParams, Area, NAME_PROJECTILE, Query, SimHost, Status};

use super::actions::{DETONATE_PROJECTILE, REMOVE_PROJECTILE};
use super::event_tests::{Ev, def, first_record, installed, module};
use super::tests::{first_hit, gi_duel, prop};
use super::trigger_tests::{hit, memory, received, scenario, sturdy_object};
use super::{Host, ModuleSource, SimExtModulesExt, cell_ref, type_ref};
use crate::headless_scenario::HeadlessScenario;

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

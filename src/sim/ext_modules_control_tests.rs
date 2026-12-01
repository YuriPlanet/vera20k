//! The RFC 0001 0.0.22 control points and the step-one gaps on a retail
//! map: what `has_kind` lists, `FatalDamage` and `ExperienceGained` on a
//! kill without a damage commit, `TargetChanged` at the class setter,
//! `Promoted` at the rank sample, `Detonated` after a GI's shot, stock
//! `SpiedBy`/`ThievedBy` and the garrison exit events at their raises, the
//! `DamageIncoming`, `DestinationSet` and `FireAllowed` decisions, the
//! Jumpjet speed factor, an `ImmunityFlags` override at the radiation gate,
//! a standing GI's `DeployAllowed` refusal, `Crushed` and a `CrushAllowed`
//! refusal, the `Retaliate` request and its refusal, `Cloaked`/`Decloaked`
//! through the cloak modifiers, and Fly's and Rocket's speed factor.

use vera20k_wasm_ext::triggers::{EVENT_FATAL_DAMAGE, EVENT_TARGET_CHANGED};

use super::decide_tests::ground_unit;
use super::event_tests::{Ev, def, first_record, installed, module};
use super::trigger_tests::{memory, received, scenario, sturdy_object};
use crate::headless_scenario::HeadlessScenario;
use crate::sim::anim_class::destroy_anim_with_context;
use crate::sim::combat::{KillCallback, KillSource, TargetKind};
use crate::sim::ext_modules::held::ext_module_image;
use crate::sim::ext_modules::held::maintain_ext_module_anims;
use crate::sim::world::{FrameEffects, UninitContext};

/// The first delivered record's `other`.
fn first_other(scene: &HeadlessScenario) -> i64 {
    let m = memory(scene);
    i64::from_le_bytes(m[512 + 32..512 + 40].try_into().expect("8 bytes"))
}

fn health(scene: &HeadlessScenario, id: u64) -> i32 {
    scene
        .sim()
        .entities()
        .get(id)
        .expect("object lives")
        .health
        .current()
}

/// A kill recorded without a damage commit (as a crush or a Temporal erase
/// records it) raises `FatalDamage` with the Strength left.
#[test]
#[ignore = "slow; CI runs it"]
fn a_kill_without_a_damage_commit_raises_fatal_damage() {
    let Some(scene) = scenario() else { return };
    let victim = sturdy_object(&scene);
    let fatal = def(0, 2, &[Ev::on(EVENT_FATAL_DAMAGE)], &[]);
    let mut scene = installed(scene, &module(&fatal, victim as i64, ""));
    let left = health(&scene, victim);
    let runtime = &mut scene.runtime;
    runtime.simulation.record_the_kill(
        victim,
        KillSource::Techno(None),
        KillCallback::Terminal,
        UninitContext::new(&runtime.resources.rules),
    );
    scene.tick();
    assert_eq!(received(&scene), 1);
    let (kind, subject, _, value, id) = first_record(&scene);
    assert_eq!(
        (kind, subject, value, id),
        (EVENT_FATAL_DAMAGE, victim as i64, i64::from(left), -1)
    );
}

/// The class setter's store raises `TargetChanged` with the new cell
/// target (`other` 0, `cell` the cell).
#[test]
#[ignore = "slow; CI runs it"]
fn the_target_setter_raises_target_changed() {
    let Some(scene) = scenario() else { return };
    let (unit, _) = ground_unit(&scene);
    let changed = def(0, 2, &[Ev::on(EVENT_TARGET_CHANGED)], &[]);
    let mut scene = installed(scene, &module(&changed, unit as i64, ""));
    let entity = scene.sim().entities().get(unit).expect("unit");
    let cell = (entity.position.rx().saturating_add(1), entity.position.ry());
    let assign = |scene: &mut HeadlessScenario| {
        let runtime = &mut scene.runtime;
        runtime
            .simulation
            .assign_target_represented(
                unit,
                Some(TargetKind::Cell(cell.0, cell.1)),
                &runtime.resources.rules,
                &mut FrameEffects::default(),
            )
            .expect("the unit takes a target");
    };
    assign(&mut scene);
    // The unit's own AI may change the target again in the frame; the first
    // record is the setter's.
    scene.tick();
    assert!(received(&scene) >= 1);
    let (kind, subject, _, _, _) = first_record(&scene);
    assert_eq!((kind, subject), (EVENT_TARGET_CHANGED, unit as i64));
    assert_eq!(first_other(&scene), 0);
    let m = memory(&scene);
    let record_cell = i64::from_le_bytes(m[512 + 64..512 + 72].try_into().expect("8 bytes"));
    assert_eq!(record_cell, super::cell_ref(cell.0, cell.1));
}

/// A Wasm module `SpeedMultiplier` scales `JumpjetSpeed=` for the flight;
/// 1.0 leaves it.
#[test]
fn the_jumpjet_speed_factor_scales_its_speed() {
    use crate::sim::movement::jumpjet_movement::jumpjet_flight::JumpjetFlightParams;
    let params = JumpjetFlightParams::default();
    assert_eq!(params.with_speed_factor(1.0), params);
    assert_eq!(
        params.with_speed_factor(0.5).speed(),
        (f64::from(params.speed()) * 0.5) as i32
    );
}

/// `AttachAnim` with a frame count keeps its animation looping on the GI
/// until the module phase of the frame the count runs out, putting back one
/// the engine destroyed; with a negative count until `DetachAnim` of this
/// origin takes it.
#[test]
#[ignore = "slow; CI runs it"]
fn attach_anim_holds_for_its_frames_or_until_detached() {
    use super::actions::{ATTACH_ANIM, ActionContext, DETACH_ANIM, run_action};
    let Some((mut scene, _, gi)) = super::tests::gi_duel() else {
        return;
    };
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    let sim = &mut runtime.simulation;
    let owned = |sim: &crate::sim::world::Simulation| {
        sim.substrate
            .anims
            .iter()
            .filter(|(_, anim)| anim.owner_entity() == Some(gi))
            .count()
    };
    let act = |sim: &mut crate::sim::world::Simulation, kind: i32, id: i32, value2: i64| {
        let params = vera20k_wasm_ext::ActionParams {
            id,
            value2,
            ..Default::default()
        };
        let ctx = ActionContext {
            rules,
            overlay_registry: Some(rules.overlay_registry()),
            frame_effects: &mut FrameEffects::default(),
            text: "",
            trigger_house: None,
            source: super::ModuleSource::Map,
        };
        run_action(sim, kind, gi as i64, &params, ctx).expect("valid action")
    };
    // The first animation that constructs on the GI.
    let Some(anim) = (0..64).find(|&index| {
        let before = owned(sim);
        rules.anim_type_runtime_key_by_index(index).is_some()
            && act(sim, ATTACH_ANIM, index, 3).1 == vera20k_wasm_ext::Status::Ok
            && owned(sim) > before
    }) else {
        panic!("no animation constructs on the GI");
    };
    let frame = sim.session.binary_frame();
    let held = owned(sim);
    // One the engine destroyed while its object shows is put back.
    let first = sim
        .substrate
        .anims
        .iter()
        .find(|(_, anim)| anim.owner_entity() == Some(gi))
        .map(|(id, _)| *id)
        .expect("the kept animation");
    destroy_anim_with_context(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        first,
        rules,
    );
    assert_eq!(owned(sim), held - 1);
    sim.session.set_binary_frame_for_test(frame + 1);
    maintain_ext_module_anims(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        &mut sim.ext_modules,
        rules,
    );
    assert_eq!(owned(sim), held, "put back while the GI shows");
    sim.session.set_binary_frame_for_test(frame + 2);
    maintain_ext_module_anims(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        &mut sim.ext_modules,
        rules,
    );
    assert_eq!(owned(sim), held, "kept before its time is up");
    sim.session.set_binary_frame_for_test(frame + 3);
    maintain_ext_module_anims(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        &mut sim.ext_modules,
        rules,
    );
    assert_eq!(owned(sim), held - 1, "destroyed when its time is up");
    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    cloak.establish_unlimbo_fully_cloaked();
    sim.substrate
        .entities
        .get_mut(gi)
        .expect("GI")
        .install_cloak(Some(Box::new(cloak)));
    assert_eq!(
        act(sim, ATTACH_ANIM, anim, -1).1,
        vera20k_wasm_ext::Status::Ok
    );
    assert_eq!(
        owned(sim),
        held - 1,
        "attaching to a cloaked object must not reveal it"
    );
    sim.substrate
        .entities
        .get_mut(gi)
        .expect("GI")
        .set_cloak_for_test(None);
    sim.session.set_binary_frame_for_test(frame + 10_000);
    maintain_ext_module_anims(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.expiry_listeners,
        &mut sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        &mut sim.map.overlay_grid,
        &mut sim.map.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        &mut sim.ext_modules,
        rules,
    );
    assert_eq!(owned(sim), held, "kept until detached");
    assert_eq!(act(sim, DETACH_ANIM, -1, 0).1, vera20k_wasm_ext::Status::Ok);
    assert_eq!(owned(sim), held - 1, "detached");
}

/// The module tint (appendix 7.2): `TintColor` takes only an override of
/// `0xRRGGBB` and `TintIntensity` only additions; the newest colour wins,
/// intensities sum, and both read back as properties.
#[test]
#[ignore = "slow; CI runs it"]
fn tint_modifiers_compose_into_the_module_tint() {
    use super::modifiers::{Modifier, ModifierOp, Stat};
    assert!(!Stat::TintColor.admits(ModifierOp::Add, 0xFF));
    assert!(!Stat::TintColor.admits(ModifierOp::Override, 0x100_0000));
    assert!(Stat::TintColor.admits(ModifierOp::Override, 0xFF_8000));
    assert!(!Stat::TintIntensity.admits(ModifierOp::Override, 1 << 16));
    assert!(Stat::TintIntensity.admits(ModifierOp::Add, -(1 << 15)));
    let Some((mut scene, _, target)) = super::tests::gi_duel() else {
        return;
    };
    let sim = &mut scene.runtime.simulation;
    assert_eq!(sim.entities().get(target).expect("GI").module_tint(), None);
    for (stat, op, value) in [
        (Stat::TintColor, ModifierOp::Override, 0x00_00FF),
        (Stat::TintColor, ModifierOp::Override, 0xFF_8000),
        (Stat::TintIntensity, ModifierOp::Add, 1 << 15),
        (Stat::TintIntensity, ModifierOp::Add, 1 << 14),
    ] {
        let handle = sim.substrate.allocate_stable_id();
        let modifier = Modifier {
            target,
            stat,
            op,
            value,
            expires: None,
            source: 0,
            group: 0,
            origin: super::ModuleSource::Map,
        };
        sim.ext_modules
            .modifiers
            .insert(
                &mut sim.substrate.entities,
                &mut sim.houses,
                handle,
                modifier,
            )
            .expect("the modifier fits");
    }
    let entity = sim.entities().get(target).expect("GI");
    assert_eq!(entity.module_tint(), Some(([0xFF, 0x80, 0x00], 0.75)));
    assert_eq!(entity.effective_stat(Stat::TintColor), 0xFF_8000);
    assert_eq!(entity.effective_stat(Stat::TintIntensity), 3 << 14);
}

/// `ImageOverride` draws a GI as another infantry type and reads back; a
/// vehicle type is another category and refused; 0 draws it as itself.
#[test]
#[ignore = "slow; CI runs it"]
fn image_override_takes_a_type_of_the_objects_category() {
    use vera20k_wasm_ext::{NAME_TECHNO_TYPE, SimHost, Status, property_id};
    let Some((mut scene, _, gi)) = super::tests::gi_duel() else {
        return;
    };
    let runtime = &mut scene.runtime;
    let rules = &runtime.resources.rules;
    let mut rng = crate::sim::rng::SimRng::new(0);
    let mut effects = FrameEffects::empty();
    let mut host = super::Host {
        sim: &mut runtime.simulation,
        rules,
        overlay_registry: None,
        frame_effects: &mut effects,
        rng: &mut rng,
        source: super::ModuleSource::Map,
        orders: &mut Vec::new(),
        rules_ini: None,
    };
    let prop = property_id("ImageOverride").expect("a property");
    let kind = |name: &str| {
        super::type_ref(
            NAME_TECHNO_TYPE,
            rules.type_handle(name).expect("retail type").0,
        )
    };
    assert_eq!(host.set(gi as i64, prop, kind("E2")), Ok(Status::Ok));
    assert_eq!(host.get(gi as i64, prop), Ok((kind("E2"), Status::Ok)));
    assert_eq!(host.set(gi as i64, prop, kind("MTNK")), Ok(Status::Refused));
    assert_eq!(ext_module_image(&host.sim.ext_modules, gi), Some("E2"));
    assert_eq!(host.set(gi as i64, prop, 0), Ok(Status::Ok));
    assert_eq!(host.get(gi as i64, prop), Ok((0, Status::Ok)));
}

/// A copy of the world for drawing keeps the variable declarations (the
/// status templates name variables by them) but no value.
#[test]
fn a_world_copy_keeps_the_variable_declarations() {
    use vera20k_wasm_ext::{VarDecl, VarScope, Visibility};
    let mut modules = super::ExtModules::default();
    let decl = VarDecl {
        name: "Level".into(),
        scope: VarScope::Object,
        visibility: Visibility::Public,
        default: 0,
    };
    modules.vars.declare(std::iter::once((
        super::ModuleSource::Mod,
        std::slice::from_ref(&decl),
    )));
    let var = modules
        .vars
        .find(super::ModuleSource::Mod, "Level")
        .expect("declared");
    modules.vars.set(var, super::vars::Holder::Object(7), 3);
    let copy = modules.clone();
    assert_eq!(copy.vars.find(super::ModuleSource::Mod, "Level"), Some(var));
    assert_eq!(copy.vars.object_values(7).count(), 0);
}

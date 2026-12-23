use super::common_body::allied_target_drop_step;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::entity_store::HotRow;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::world::Simulation;

fn rules(allow_ai_attack_friendlies: Option<&str>) -> RuleSet {
    let combat = allow_ai_attack_friendlies.map_or_else(String::new, |value| {
        format!("[CombatDamage]\nAllowAIAttackFriendlies={value}\n")
    });
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nSight=10\nPrimary=105mm\n\
         [WeaponTypes]\n0=105mm\n\
         [105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\
         [Warheads]\n0=AP\n\
         [AP]\nVerses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n{combat}"
    )))
    .expect("allied-target test rules parse")
}

fn insert_unit(sim: &mut Simulation, id: u64, owner: &str, type_id: &str) {
    let owner = sim.interner.intern(owner);
    let type_ref = sim.interner.intern(type_id);
    let (mut entity, hot): (GameEntity, HotRow) = GameEntity::new_at_frame_zero_for_test(
        id,
        5,
        5,
        0,
        0,
        owner,
        Health::new(300),
        type_ref,
        EntityCategory::Unit,
        0,
        10,
        true,
    );
    entity.set_category_for_test(EntityCategory::Unit);
    sim.substrate.entities.insert_with_hot_for_test(entity, hot);
}

/// A computer house with its `MTNK` already targeting an ally: after the
/// `TechnoClass::AI_Update` allied-target drop step, returns that target.
fn target_after_allied_drop_step(
    allow_ai_attack_friendlies: Option<&str>,
    human: bool,
) -> Option<TargetKind> {
    let rules = rules(allow_ai_attack_friendlies);
    let mut sim = Simulation::new();
    insert_unit(&mut sim, 1, "Soviet", "MTNK");
    insert_unit(&mut sim, 2, "Soviet", "MTNK");
    let soviet = sim.interner.intern("Soviet");
    sim.houses
        .register(HouseState::new(soviet, 0, None, human, 0, 10));
    let (_, mut hot) = sim
        .substrate
        .entities
        .hot_slot_mut_for_test(1)
        .expect("the attacker exists");
    hot.attack_target_mut()
        .set_for_test(Some(TargetKind::Entity(2)));

    let bounds = sim.playfield_bounds();
    allied_target_drop_step(
        bounds,
        &sim.substrate.entities,
        &mut sim.substrate.call_follow_ups,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.terrain_objects,
        &sim.session,
        &sim.house_alliances,
        &sim.houses,
        &sim.ext_modules,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        1,
        &rules,
    );
    sim.apply_call_follow_ups_for_test(&rules);
    sim.substrate.entities.attack_target_of(1)
}

#[test]
fn kratos_allow_ai_attack_friendlies_keeps_a_computer_allied_target() {
    let stock = target_after_allied_drop_step(None, false);
    assert_eq!(stock, None, "stock drops a computer house's allied target");
    assert_eq!(
        target_after_allied_drop_step(Some("no"), false),
        None,
        "AllowAIAttackFriendlies=no keeps the stock drop"
    );
    assert_eq!(
        target_after_allied_drop_step(Some("yes"), false),
        Some(TargetKind::Entity(2)),
        "AllowAIAttackFriendlies=yes skips 0x6FA45D's Assign_Target(NULL)"
    );
}

#[test]
fn kratos_allow_ai_attack_friendlies_leaves_a_human_target_alone() {
    for allow in [None, Some("yes")] {
        assert_eq!(
            target_after_allied_drop_step(allow, true),
            Some(TargetKind::Entity(2)),
            "a human house keeps its allied target regardless of the switch: {allow:?}"
        );
    }
}

//! Phobos `FireUp=` for turretless SHP vehicles.
//!
//! Phobos hooks `UnitClass::UpdateFiring` (`0x736F61`, `Ext/Unit/Hooks.Firing.cpp`)
//! so a SHP unit waits until its firing animation reaches the configured `FireUp`
//! frame before launching a shot. The countdown is the existing native
//! `UnitClass+6C0` firing frame counter: `frames = 2 * FiringFrames - 1` and
//! the animation frame is `(frames - counter) / 2`. `Burst.FireWithinSequence`
//! shifts the firing frame by the cumulative `Burst.Delays` of the current
//! burst index and forces a full rearm when the projected next shot would
//! leave the firing animation (`Ext/WeaponType/Body.cpp:121-122`).

use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::weapon_type::WeaponType;
use crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::SpeedRules;
use crate::sim::rng::SimRng;
use crate::sim::world::Simulation;

/// Result of the firing-animation gate for this shot visit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct FireUpDecision {
    /// The firing animation has not reached the shot's frame: skip this visit.
    pub(crate) block: bool,
    /// Phobos `ForceFullRearmDelay`: this shot starts a full rearm and clears
    /// the burst index after firing.
    pub(crate) force_full_rearm: bool,
}

impl FireUpDecision {
    const ALLOW: Self = Self {
        block: false,
        force_full_rearm: false,
    };

    const BLOCK: Self = Self {
        block: true,
        force_full_rearm: false,
    };
}

/// Whether this unit type is governed by Phobos `FireUp=`.
fn fire_up_type(
    rules: &RuleSet,
    interner: &StringInterner,
    type_id: InternedId,
    category: EntityCategory,
) -> Option<(i32, i8)> {
    if !rules.phobos() || category != EntityCategory::Unit {
        return None;
    }
    let obj = interner.object_type(type_id, rules)?;
    let fire_up = obj.fire_up();
    if fire_up < 0 || obj.has_turret || obj.voxel_image_load().is_some() {
        return None;
    }
    let state = rules.unit_shp_read_state_of(obj)?;
    (state.firing_frames() > 0).then_some((fire_up, state.firing_frames()))
}

fn moving_now(
    entity: &GameEntity,
    snap: &AttackerSnapshot,
    rules: &RuleSet,
    interner: &StringInterner,
    houses: &Houses,
    binary_frame: u32,
) -> bool {
    crate::sim::movement::motion_query::is_really_moving_now(
        entity,
        snap.hull_facing,
        SpeedRules::new(rules, interner, houses),
        binary_frame,
    )
}

pub(crate) fn controls_firing_counter(
    rules: &RuleSet,
    interner: &StringInterner,
    type_id: InternedId,
) -> bool {
    fire_up_type(rules, interner, type_id, EntityCategory::Unit).is_some()
}

/// `Ext/Unit/Hooks.Firing.cpp:67-84`: cumulative delay of burst indices
/// `0..=current_burst_index` and the projected delay after this shot. Each
/// missing `Burst.Delays` entry draws `RandomRanged(3, 5)` in index order;
/// entries after index 0 are clamped to at least one frame.
fn burst_delays(
    weapon: Option<&WeaponType>,
    current_burst_index: i32,
    rng: &mut SimRng,
) -> (i32, i32) {
    let mut cumulative = 0i32;
    let mut projected = 0i32;
    for i in 0..=current_burst_index {
        let burst_delay = weapon.map_or(-1, |weapon| weapon.burst_delay(i));
        let mut delay = if burst_delay > -1 {
            burst_delay
        } else {
            rng.next_range_u32_inclusive(3, 5) as i32
        };
        if i != 0 {
            delay = delay.max(1);
        }
        cumulative = cumulative.saturating_add(delay);
        if i == current_burst_index {
            projected = cumulative.saturating_add(delay);
        }
    }
    (cumulative, projected)
}

/// Called before a Unit fire visit is admitted. Returns whether the shot must
/// wait for the firing animation and whether it forces a full rearm. The
/// counter is seeded on first use.
pub(crate) fn blocks_shot(
    world: &mut Simulation,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: Option<&WeaponType>,
) -> FireUpDecision {
    let Some((fire_up, firing_frames)) =
        fire_up_type(rules, &world.interner, snap.type_id, snap.category)
    else {
        return FireUpDecision::ALLOW;
    };
    let binary_frame = world.session.binary_frame();
    let obj_opportunity_fire = world
        .interner
        .object_type(snap.type_id, rules)
        .is_some_and(|obj| obj.opportunity_fire);
    if !obj_opportunity_fire {
        let moving = world
            .substrate
            .entities
            .get(snap.stable_id)
            .is_some_and(|entity| {
                moving_now(
                    entity,
                    snap,
                    rules,
                    &world.interner,
                    &world.houses,
                    binary_frame,
                )
            });
        if moving {
            if let Some(counter) = world
                .substrate
                .entities
                .unit_firing_counter_mut(snap.stable_id)
            {
                counter.reset();
            }
            return FireUpDecision::BLOCK;
        }
    }
    let allow_burst =
        rules.phobos() && weapon.is_some_and(|weapon| weapon.burst_fire_within_sequence(true));
    let current_burst_index = world
        .substrate
        .entities
        .get(snap.stable_id)
        .map_or(0, |entity| entity.seldom.weapon_burst.index());
    let (cumulative_delay, projected_delay) = if allow_burst {
        burst_delays(weapon, current_burst_index, &mut world.scenario_rng)
    } else {
        (0, 0)
    };
    let frames = 2 * i32::from(firing_frames) - 1;
    let Some(counter) = world
        .substrate
        .entities
        .unit_firing_counter_mut(snap.stable_id)
    else {
        return FireUpDecision::ALLOW;
    };
    if counter.get() < 0 {
        counter.seed(firing_frames);
    }
    let frame = (frames - counter.get()) / 2;
    let firing_frame = fire_up.saturating_add(cumulative_delay);
    if frame != firing_frame {
        return FireUpDecision::BLOCK;
    }
    let force_full_rearm = allow_burst && fire_up.saturating_add(projected_delay) > frames;
    FireUpDecision {
        block: false,
        force_full_rearm,
    }
}

/// After a target assignment, Phobos `TechnoClass_SetTarget_After`
/// (`Ext/Techno/Hooks.cpp`, `0x6FCF3E`) cancels the firing counter of a
/// turretless Unit only for a non-null target when `FireUp.ResetInRetarget`
/// is set or the target is outside the selected weapon's reach. It tests
/// `!Type->Turret` without requiring a `FireUp=` value or an SHP image.
pub(crate) fn reset_on_retarget(sim: &mut Simulation, rules: &RuleSet, receiver: u64) {
    if !rules.phobos() {
        return;
    }
    let Some(target) = sim.substrate.entities.attack_target_of(receiver) else {
        return;
    };
    let Some(actor) = sim.substrate.entities.get(receiver) else {
        return;
    };
    if actor.category() != EntityCategory::Unit {
        return;
    }
    let Some(obj) = sim.interner.object_type(actor.type_ref(), rules) else {
        return;
    };
    if obj.has_turret {
        return;
    }
    if !obj.fire_up_reset_in_retarget() {
        let selection_world = WeaponSelectionWorld {
            houses: &sim.houses,
            bombs: &sim.bombs,
            occupancy: Some(&sim.substrate.occupancy),
        };
        let close_enough = crate::sim::combat::in_range::techno_can_fire_at_target_with_world(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            receiver,
            target,
            rules,
            Some(rules.overlay_registry()),
            Some(&selection_world),
        );
        if close_enough {
            return;
        }
    }
    if let Some(counter) = sim.substrate.entities.unit_firing_counter_mut(receiver) {
        counter.reset();
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    fn rules_with_weapon(weapon: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\nPhobos=yes\n[VehicleTypes]\n0=VEH\n[VEH]\nStrength=100\nPrimary=GUN\n\
             [WeaponTypes]\n0=GUN\n[GUN]\nDamage=1\nRange=3\nROF=10\nSpeed=100\n\
             Burst=4\nProjectile=P\nWarhead=W\n{weapon}\
             [Projectiles]\n0=P\n[P]\nInviso=yes\n\
             [Warheads]\n0=W\n[W]\nVerses=100%\n"
        ));
        RuleSet::from_ini(&ini).expect("rules")
    }

    #[test]
    fn burst_delays_use_configured_entries_and_clamp_later_ones() {
        let rules = rules_with_weapon("Burst.Delays=4, 0\nBurst.FireWithinSequence=yes\n");
        let weapon = rules.weapon("GUN").unwrap();
        let mut rng = SimRng::new(31);
        let before = rng.native_state_hex();
        // Index 0 has no delay; index 1 reads the first entry; index 2 reads
        // the second entry clamped from 0 to 1 frame.
        assert_eq!(burst_delays(Some(weapon), 0, &mut rng), (0, 0));
        assert_eq!(burst_delays(Some(weapon), 1, &mut rng), (4, 8));
        assert_eq!(burst_delays(Some(weapon), 2, &mut rng), (5, 6));
        assert_eq!(rng.native_state_hex(), before);
    }

    #[test]
    fn missing_burst_delays_draw_native_random_delays_in_index_order() {
        let rules = rules_with_weapon("Burst.FireWithinSequence=yes\n");
        let weapon = rules.weapon("GUN").unwrap();
        let mut rng = SimRng::new(31);
        let mut expected = SimRng::new(31);
        let first = expected.next_range_u32_inclusive(3, 5) as i32;
        let second = expected.next_range_u32_inclusive(3, 5) as i32;
        assert_eq!(
            burst_delays(Some(weapon), 2, &mut rng),
            (first + second, first + second + second)
        );
        assert_eq!(rng.native_state_hex(), expected.native_state_hex());
    }

    fn reset_fixture(art_extra: &str) -> (Simulation, RuleSet, u64, u64, u64) {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n[Countries]\n0=Americans\n1=Russians\n\
             [VehicleTypes]\n0=TEST\n\
             [TEST]\nStrength=300\nArmor=none\nSpeed=20\nSpeedType=Track\nPrimary=GUN\n\
             [WeaponTypes]\n0=GUN\n\
             [GUN]\nDamage=10\nRange=3\nROF=20\nWarhead=W\n\
             [Warheads]\n0=W\n\
             [W]\nCellSpread=0\n",
        );
        let art = IniFile::from_str(&format!("[TEST]\nTurret=no\n{art_extra}"));
        let rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).expect("rules with art");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x5A_AA_1E);
        crate::sim::world::sim_construction::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let attacker = sim
            .spawn_object("TEST", "Americans", 10, 10, 0, &rules)
            .expect("attacker");
        let near = sim
            .spawn_object("TEST", "Russians", 12, 10, 0, &rules)
            .expect("near target");
        let far = sim
            .spawn_object("TEST", "Russians", 30, 10, 0, &rules)
            .expect("far target");
        (sim, rules, attacker, near, far)
    }

    fn set_firing_counter(sim: &mut Simulation, id: u64, value: i32) {
        sim.substrate
            .entities
            .unit_firing_counter_mut(id)
            .expect("unit firing counter")
            .set_for_test(value);
    }

    fn firing_counter(sim: &Simulation, id: u64) -> i32 {
        sim.substrate
            .entities
            .hot_of(id)
            .expect("unit hot state")
            .unit_firing_counter()
            .get()
    }

    fn assign_target(sim: &mut Simulation, rules: &RuleSet, id: u64, target: Option<TargetKind>) {
        sim.assign_target_represented(
            id,
            target,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("target assignment");
    }

    #[test]
    fn fire_up_reset_in_retarget_matches_phobos_null_and_range_branches() {
        let (mut sim, rules, attacker, near, far) =
            reset_fixture("FireUp=0\nFireUp.ResetInRetarget=no\n");
        set_firing_counter(&mut sim, attacker, 7);
        assign_target(&mut sim, &rules, attacker, Some(TargetKind::Entity(near)));
        assert_eq!(
            firing_counter(&sim, attacker),
            7,
            "an in-range target keeps the animation when ResetInRetarget=no"
        );

        set_firing_counter(&mut sim, attacker, 7);
        assign_target(&mut sim, &rules, attacker, Some(TargetKind::Entity(far)));
        assert_eq!(
            firing_counter(&sim, attacker),
            -1,
            "an out-of-range target resets even when ResetInRetarget=no"
        );

        set_firing_counter(&mut sim, attacker, 7);
        assign_target(&mut sim, &rules, attacker, None);
        assert_eq!(
            firing_counter(&sim, attacker),
            7,
            "a null target does not reset the firing counter"
        );
    }

    #[test]
    fn fire_up_reset_in_retarget_covers_stock_turretless_shp_and_skips_null_target() {
        let (mut sim, rules, attacker, near, _far) = reset_fixture("");
        set_firing_counter(&mut sim, attacker, 7);
        assign_target(&mut sim, &rules, attacker, Some(TargetKind::Entity(near)));
        assert_eq!(
            firing_counter(&sim, attacker),
            -1,
            "Phobos resets any turretless Unit, even without FireUp="
        );

        set_firing_counter(&mut sim, attacker, 7);
        assign_target(&mut sim, &rules, attacker, None);
        assert_eq!(firing_counter(&sim, attacker), 7);
    }
}

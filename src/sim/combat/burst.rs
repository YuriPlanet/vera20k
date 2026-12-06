//! Retained TechnoClass firing indices, independent of Target and its orders.

use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

/// Techno+3B8: ctor6F2F01 initializes zero; FireAt6FF274 increments before
/// GetROF and6FF2C5 stores the signed remainder afterwards. Target assignment
/// to another non-null target does not reset it. Assign_Target6FCF5B clears
/// it on a changed assignment to null (the same-target early exit does not).
/// A spawn manager's missile launch whose GetWeapon(0) has `Burst > 1` sets
/// it to the slot's parity around its GetFLH and stores 0 after the child's
/// Unlimbo (`0x006B73F6`, `0x006B7585`).
/// Unit ReceiveGunner/RemoveGunner increment the receiving owner's index
/// before GetROF without applying a remainder (`0x00746493`, `0x0074656C`).
/// This owner replaces the old target-owned remaining-shot count. FLH and
/// the next GetROF branch both read this retained index.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
pub struct WeaponBurst {
    index: i32,
    /// Techno+43C: constructor6F3046 initializes zero. FireAt6FEADA reads
    /// this independent fan position, then6FEBC5..6FEBDC increments/wraps
    /// it. Assign_Target and the ordinary burst's remainder do not reset it.
    #[serde(default)]
    radial_index: i32,
}

impl Hash for WeaponBurst {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.index.hash(state);
        // Preserve established hashes when the additional retained state is
        // zero; no fan history then distinguishes this object.
        if self.radial_index != 0 {
            b"radial-fire-index".hash(state);
            self.radial_index.hash(state);
        }
    }
}

impl WeaponBurst {
    pub(crate) fn index(self) -> i32 {
        self.index
    }

    pub(crate) fn next_index(self) -> i32 {
        self.index.wrapping_add(1)
    }

    /// Store the signed INC before GetROF. Gunner handover keeps this value;
    /// a completed FireAt also applies its weapon's remainder below.
    pub(crate) fn advance(&mut self) -> i32 {
        self.index = self.next_index();
        self.index
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn radial_index(self) -> i32 {
        self.radial_index
    }

    /// Consume the positive RadialFireSegments fan at6FEAC5..6FEBE6. This
    /// occurs before pitch/launch can fail, independently of complete_shot.
    /// Preserve signed INC and CMP, including out-of-range loaded counters.
    pub(crate) fn take_radial_index(&mut self, segments: i32) -> i32 {
        let index = self.radial_index;
        if segments > 0 {
            let next = index.wrapping_add(1);
            self.radial_index = if next >= segments { 0 } else { next };
        }
        index
    }

    /// Store 0: Assign_Target's null arm (`0x006FCF5B`) and a missile launch
    /// that set the index to its slot's parity (`SpawnManagerClass::AI`,
    /// `0x006B7585`).
    pub(crate) fn reset(&mut self) {
        self.index = 0;
    }

    pub(crate) fn complete_shot(&mut self, burst: i32) {
        // Native faults on Burst=0. Aircraft never calls FireAt for that
        // value; the ordinary caller retains its existing max(1) policy.
        self.index = self.advance().wrapping_rem(burst);
    }
}

/// VERA improvement (`[General] AlternateSingleBurstUnitSides=`, default true)
/// and NPatch bug-fix item 43 (#2949): a Unit's `Burst=1` direct shot consumes
/// a two-slot parity, so the FLH lateral mirror alternates launch sides. Native
/// wrapped the single-slot burst to 0 and fired from one side forever. Under
/// NPatch every Unit `Burst=1` shot alternates; under VERA's default switch
/// only shots with a non-zero lateral FLH alternate (so single-barrel units
/// like `MTNK` keep native `index == 0`). Other classes keep the native
/// remainder — the DESO and SHK are infantry — and a multi-slot burst is
/// unchanged.
pub(crate) fn burst_slots_for_shot(
    burst: i32,
    category: crate::map::entities::EntityCategory,
    npatch_fixes: bool,
    alternate_single_burst: bool,
) -> i32 {
    if (npatch_fixes || alternate_single_burst)
        && category == crate::map::entities::EntityCategory::Unit
        && burst == 1
    {
        2
    } else {
        burst.max(1)
    }
}

/// NPatch bug-fix item 43 (#2949) entry point retained for existing unit tests.
#[cfg(all(test, tests_sim_combat_a_c))]
pub(crate) fn npatch_burst_slots(
    burst: i32,
    category: crate::map::entities::EntityCategory,
    npatch_fixes: bool,
) -> i32 {
    burst_slots_for_shot(burst, category, npatch_fixes, false)
}

#[cfg(all(test, tests_sim_combat_a_c))]
mod tests {
    use super::*;
    use crate::sim::combat::TargetKind;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::mission::concrete_effects::represented_assign_target;

    #[test]
    fn radial_index_matches_original_signed_increment_without_changing_burst() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/radial_launch.json",
        ))
        .unwrap();
        for row in rows {
            let index = row["radial_index"].as_i64().unwrap() as i32;
            let mut state = WeaponBurst {
                index: 7,
                radial_index: index,
            };
            assert_eq!(
                state.take_radial_index(row["radial_segments"].as_i64().unwrap() as i32),
                index
            );
            assert_eq!(
                state.radial_index(),
                row["radial_next"].as_i64().unwrap() as i32
            );
            assert_eq!(state.index(), 7);
        }
    }

    #[test]
    fn burst_index_matches_original_signed_increment_and_remainder() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/techno_burst_index.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 54);
        for row in rows {
            let mut burst = WeaponBurst {
                index: row["index"].as_i64().unwrap() as i32,
                ..Default::default()
            };
            assert_eq!(
                burst.next_index(),
                row["get_rof_indices"][0].as_i64().unwrap() as i32
            );
            burst.complete_shot(row["burst"].as_i64().unwrap() as i32);
            assert_eq!(
                burst.index(),
                row["next_index"].as_i64().unwrap() as i32,
                "{row}"
            );
        }
    }

    /// NPATCH (NPExt bug-fix changelog item 54, issue #2945): the resumed
    /// burst completes and wraps, so a Burst weapon cannot cycle fresh
    /// bursts through a mid-burst cancellation.
    #[test]
    fn npatch_an_interrupted_burst_resumes_instead_of_reloading_free() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::command::Command;
        use crate::sim::pathfinding::PathGrid;
        use crate::sim::world::Simulation;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Animations]\n0=VEHCHUTE\n\
             [General]\nNPatch=yes\nVehicleParachute=VEHCHUTE\n\
             [VehicleTypes]\n0=TANK\n[TANK]\nStrength=200\nSpeed=6\nPrimary=Gun\n\
             [Gun]\nDamage=10\nROF=100\nRange=8\nBurst=2\n",
        ))
        .unwrap();
        assert!(rules.npatch(), "VehicleParachute turns NPatch on");
        let grid = PathGrid::new(32, 32);
        let mut sim = Simulation::with_seed(0);
        crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
        let id = sim
            .spawn_object("TANK", "Americans", 4, 4, 64, &rules)
            .unwrap();
        let (entity, passive_scan) = sim
            .substrate
            .entities
            .get_mut_with_passive_scan(id)
            .unwrap();
        represented_assign_target(
            entity,
            passive_scan,
            Some(TargetKind::Cell(5, 4)),
            rules.ares_form(),
            rules.npatch_fixes(),
        );
        entity.seldom.weapon_burst.complete_shot(2);
        assert_eq!(entity.seldom.weapon_burst.index(), 1, "mid-burst");
        assert!(sim.apply_command("Americans", &Command::Stop { entity_id: id }, Some(&rules)));
        assert_eq!(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .seldom
                .weapon_burst
                .index(),
            1,
            "the interruption keeps the burst slot"
        );
        // The resumed burst completes: the next shot wraps back to 0.
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.seldom.weapon_burst.complete_shot(2);
        assert_eq!(entity.seldom.weapon_burst.index(), 0, "the burst wrapped");
    }

    /// VERA's Fix Original Gameplay Bugs plays NPATCH's resumed burst
    /// (issue #2945) without NPatch: a Stop mid-burst keeps the burst slot,
    /// so the cancellation cannot skip the reload. Off, the original resets
    /// it (`0x006FCF5B`) and the next attack starts a fresh burst.
    #[test]
    fn fix_original_bugs_resumes_an_interrupted_burst() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::command::Command;
        use crate::sim::pathfinding::PathGrid;
        use crate::sim::world::Simulation;

        for (fix, kept) in [(false, 0), (true, 1)] {
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nFixOriginalBugs={}\n\
                 [VehicleTypes]\n0=TANK\n[TANK]\nStrength=200\nSpeed=6\nPrimary=Gun\n\
                 [Gun]\nDamage=10\nROF=100\nRange=8\nBurst=2\n",
                if fix { "yes" } else { "no" }
            )))
            .unwrap();
            assert!(!rules.npatch_fixes() && !rules.ares_form());
            assert_eq!(rules.keeps_interrupted_burst(), fix);
            let grid = PathGrid::new(32, 32);
            let mut sim = Simulation::with_seed(0);
            crate::sim::world::install_fixture_path_grid(&mut sim.map.path_grid, Some(&grid));
            let id = sim
                .spawn_object("TANK", "Americans", 4, 4, 64, &rules)
                .unwrap();
            let (entity, passive_scan) = sim
                .substrate
                .entities
                .get_mut_with_passive_scan(id)
                .unwrap();
            represented_assign_target(
                entity,
                passive_scan,
                Some(TargetKind::Cell(5, 4)),
                rules.ares_form(),
                rules.keeps_interrupted_burst(),
            );
            entity.seldom.weapon_burst.complete_shot(2);
            assert_eq!(entity.seldom.weapon_burst.index(), 1, "mid-burst");
            assert!(sim.apply_command("Americans", &Command::Stop { entity_id: id }, Some(&rules)));
            assert_eq!(
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .seldom
                    .weapon_burst
                    .index(),
                kept,
                "fix={fix}"
            );
        }
    }

    /// The Guard key between the two shots of a burst, then Attack again,
    /// with the elite Rhino's weapon (`120mmE`, `Burst=2`, `ROF=65`) on a
    /// rookie so `VeteranROF=` leaves the ROF as written: Guard's Area Guard
    /// order first clears the target (`Assign_Target(NULL)`, whose
    /// `0x006FCF5B` resets the burst index), so natively each shot after it
    /// is a burst's first and GetROF (`0x006FD05A`) answers the mid-burst
    /// `RandomRanged(3, 5)`: a unit given G and Attack between shots fires
    /// every 3 to 5 frames. Under Fix Original Gameplay Bugs the index
    /// survives (as NPatch's #2945), so the shot after the interruption ends
    /// the burst and the full `ROF=` follows. The order is the payload the G
    /// key sends (`area_guard_key_command`: Guard on the unit's navigation
    /// cell), built here, as this fixture has no house to control it.
    #[test]
    fn fix_original_bugs_keeps_the_burst_across_the_guard_key() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::command::Command;
        use crate::sim::movement::FacingClass;
        use crate::sim::world::Simulation;

        /// The frames on which the Rhino fires its first three shots, with
        /// Guard and a new Attack after each of the first two.
        fn shots(fix: bool) -> Vec<u64> {
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nFixOriginalBugs={}\n\
                 [VehicleTypes]\n0=HTNK\n[InfantryTypes]\n[AircraftTypes]\n\
                 [BuildingTypes]\n0=GAPILE\n\
                 [HTNK]\nStrength=400\nArmor=heavy\nSpeed=5\nPrimary=120mmE\nROT=100\nTurret=yes\n\
                 [GAPILE]\nStrength=100000\nArmor=heavy\n\
                 [120mmE]\nDamage=1\nROF=65\nRange=6\nBurst=2\nWarhead=AP\n\
                 [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
                if fix { "yes" } else { "no" }
            )))
            .unwrap();
            assert_eq!(rules.keeps_interrupted_burst(), fix);
            let mut sim = Simulation::new();
            let mut rhino = GameEntity::test_default(1, "HTNK", "Americans", 5, 5);
            rhino.barrel_facing = Some(FacingClass::new(0, 100));
            sim.substrate.entities.insert(rhino);
            sim.substrate
                .entities
                .insert(GameEntity::test_default(2, "GAPILE", "Soviet", 5, 8));
            *sim.interner = crate::sim::intern::test_interner();
            for id in [1, 2] {
                assert!(matches!(
                    sim.reveal(id),
                    crate::sim::world::RevealOutcome::Revealed { .. }
                ));
            }
            let attack = Command::Attack {
                attacker_id: 1,
                target_id: 2,
            };
            assert!(sim.apply_command("Americans", &attack, Some(&rules)));
            let mut fired = Vec::new();
            for _ in 0..300 {
                sim.advance_tick(&[], Some(&rules), None, None, 67);
                if sim.fire_events.take_for_test().is_empty() {
                    continue;
                }
                fired.push(sim.session.tick());
                if fired.len() == 3 {
                    break;
                }
                // G, then Attack, before the next frame.
                let index = sim
                    .substrate
                    .entities
                    .get(1)
                    .unwrap()
                    .seldom
                    .weapon_burst
                    .index();
                let guard = Command::Guard {
                    entity_id: 1,
                    target: Some(TargetKind::Cell(5, 5)),
                };
                assert!(sim.apply_command("Americans", &guard, Some(&rules)));
                assert_eq!(
                    sim.substrate
                        .entities
                        .get(1)
                        .unwrap()
                        .seldom
                        .weapon_burst
                        .index(),
                    if fix { index } else { 0 },
                    "fix={fix}: Guard after a shot that left index {index}"
                );
                assert!(sim.apply_command("Americans", &attack, Some(&rules)));
            }
            assert_eq!(fired.len(), 3, "fix={fix}: {fired:?}");
            fired
        }

        let original = shots(false);
        for gap in original.windows(2).map(|pair| pair[1] - pair[0]) {
            assert!(
                (3..=5).contains(&gap),
                "every shot a burst's first: {original:?}"
            );
        }
        let fixed = shots(true);
        let gaps: Vec<u64> = fixed.windows(2).map(|pair| pair[1] - pair[0]).collect();
        assert!(
            (3..=5).contains(&gaps[0]),
            "the burst's second shot: {fixed:?}"
        );
        assert!(gaps[1] >= 65, "the full ROF after the burst: {fixed:?}");
    }

    #[test]
    fn target_burst_reset_matches_original_setter_and_callers() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/techno_target_burst.json",
        ))
        .unwrap();
        assert_eq!(rows.len(), 108);
        let target = |value: &serde_json::Value| match value.as_u64().unwrap() {
            0 => None,
            1 => Some(TargetKind::Cell(5, 4)),
            2 => Some(TargetKind::Cell(6, 4)),
            other => panic!("unexpected native target {other}"),
        };
        // The setter takes the game's answer; this bare entity has no Rules,
        // so each native row runs both ways.
        for (row, ares) in rows.iter().flat_map(|row| [(row, false), (row, true)]) {
            let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 4, 4);
            let mut passive_scan = crate::sim::world::PassiveScan::default();
            represented_assign_target(
                &mut entity,
                &mut passive_scan,
                target(&row["previous"]),
                ares,
                false,
            );
            entity.seldom.weapon_burst.index = row["index"].as_i64().unwrap() as i32;
            passive_scan
                .set_passively_acquired_target_for_test(row["passive"].as_u64().unwrap() != 0);
            represented_assign_target(
                &mut entity,
                &mut passive_scan,
                target(&row["requested"]),
                ares,
                false,
            );
            // Ares 0x6FCF53 (1005D320) keeps the index on every assignment.
            let next_index = if ares {
                &row["index"]
            } else {
                &row["next_index"]
            };
            assert_eq!(
                entity.seldom.weapon_burst.index(),
                next_index.as_i64().unwrap() as i32,
                "{row} ares={ares}"
            );
            assert_eq!(
                passive_scan.acquired(),
                row["next_passive"].as_u64().unwrap() != 0,
                "{row}"
            );
            assert_eq!(
                entity.attack_target.target(),
                target(&row["target"]),
                "{row}"
            );
        }
    }
}

/// NPatch item 43 (#2949): a Unit's Burst=1 shot uses two parity slots, so
/// the FLH side alternates and the stored index stays 0/1. Infantry (DESO,
/// SHK), other classes, multi-slot bursts and stock keep the native slot.
#[cfg(all(test, tests_sim_combat_a_c))]
mod npatch_burst_tests {
    use super::*;

    #[test]
    fn npatch_a_unit_burst_one_shot_alternates_and_stays_bounded() {
        use crate::map::entities::EntityCategory;
        assert_eq!(npatch_burst_slots(1, EntityCategory::Unit, true), 2);
        let mut state = WeaponBurst::default();
        for expected in [1, 0, 1, 0] {
            state.complete_shot(npatch_burst_slots(1, EntityCategory::Unit, true));
            assert_eq!(state.index(), expected);
        }
        for (burst, category, fixes, expected) in [
            (1, EntityCategory::Infantry, true, 1),
            (1, EntityCategory::Unit, false, 1),
            (2, EntityCategory::Unit, true, 2),
            (1, EntityCategory::Structure, true, 1),
        ] {
            assert_eq!(
                npatch_burst_slots(burst, category, fixes),
                expected,
                "{category:?} burst {burst} fixes {fixes}"
            );
        }
    }

    #[test]
    fn vera_burst_slots_for_shot_alternates_only_when_enabled_for_unit_burst_one() {
        use crate::map::entities::EntityCategory;
        assert_eq!(burst_slots_for_shot(1, EntityCategory::Unit, false, true), 2);
        assert_eq!(
            burst_slots_for_shot(1, EntityCategory::Unit, false, false),
            1
        );
        assert_eq!(burst_slots_for_shot(1, EntityCategory::Unit, true, false), 2);
        assert_eq!(
            burst_slots_for_shot(2, EntityCategory::Unit, false, true),
            2
        );
        assert_eq!(
            burst_slots_for_shot(1, EntityCategory::Infantry, false, true),
            1
        );
        assert_eq!(
            burst_slots_for_shot(1, EntityCategory::Structure, false, true),
            1
        );
    }
}

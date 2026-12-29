//! IFlyControl's landing queries: the live landing base in leptons
//! (`0x0041B6A0`) and the landing direction (`0x0041B760`).

#[cfg(test)]
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};

/// Fly callers obtain this through Aircraft's auxiliary interface. Other Foot
/// categories fail that query and use zero, even with a Carryall rules field.
/// Cargo, sparse contacts and effective Mission remain their existing owners;
/// this value is recomputed, never stored as an independent altitude target.
/// Native comparisons: tools/spatial_oracle/fly_landing_base.{py,json}.
pub(crate) fn landing_base(
    entity: &GameEntity,
    entities: &EntityStore,
    rules_context: Option<(&RuleSet, &StringInterner)>,
) -> i32 {
    if !entity.category().is_aircraft() {
        return 0;
    }
    let Some((rules, interner)) = rules_context else {
        return 0;
    };
    if !interner
        .object_type_in_category(entity.type_ref(), entity.category().into(), rules)
        .is_some_and(|object| object.carryall)
    {
        return 0;
    }
    let loaded = entity
        .passenger_role()
        .cargo()
        .is_some_and(|cargo| cargo.count() != 0);
    if !loaded
        && entities
            .mission(entity.stable_id())
            .is_some_and(|mission| mission.effective() == MissionId::from_known(MissionType::Enter))
    {
        //65AD40 reads raw slot0, not the first live contact. A hole must not
        // promote another dock to this special ground-level landing case.
        let docking_at_ground = entity
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|id| entities.get(id))
            .filter(|contact| contact.category().is_structure())
            .and_then(|contact| {
                interner.object_type_in_category(
                    contact.type_ref(),
                    contact.category().into(),
                    rules,
                )
            })
            .is_some_and(|object| object.unit_repair || object.helipad);
        if docking_at_ground {
            return 0;
        }
    }
    //65AE30 scans every slot. It does not require the contact to be a building.
    if loaded || !entity.seldom.radio_contacts.is_empty() {
        100
    } else {
        0
    }
}

/// What Phobos `AircraftExt::GetLandingDir` takes from a building dock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PhobosDockDirection {
    /// A per-slot or slot-0 `AircraftDockingDir*` byte wins.
    Override(u8),
    /// No explicit direction and `AircraftDockingDir.DefaultToPoseDir` is off:
    /// a non-production landing uses the building's current facing.
    BuildingFacing,
    /// Fall through to the aircraft's `LandingDir`, `PoseDir` or
    /// `PoseDir.Production`.
    Fallback,
}

impl PhobosDockDirection {
    /// The explicit `AircraftDockingDir*` byte, if one applies.
    pub(crate) fn override_dir(self) -> Option<u8> {
        match self {
            Self::Override(dir) => Some(dir),
            Self::BuildingFacing | Self::Fallback => None,
        }
    }
}

/// The building-side half of Phobos `AircraftExt::GetLandingDir`
/// (`src/Ext/Aircraft/Body.cpp:128-193`): an `AircraftDockingDir(N)` override
/// for the aircraft's dock slot or its slot-0 fallback. With no explicit
/// direction, a false effective `AircraftDockingDir.DefaultToPoseDir` returns
/// the building's current facing for a non-production query; the
/// `isProduction` flag skips that branch exactly as Phobos does, so the
/// production and Grand Opening hooks still reach `PoseDir.Production`.
/// The caller reads the building facing; this helper only names the branch.
pub(crate) fn phobos_dock_direction(
    building: &GameEntity,
    aircraft_id: Option<u64>,
    is_production: bool,
    rules: &RuleSet,
    interner: &StringInterner,
) -> PhobosDockDirection {
    if !rules.phobos() || !building.category().is_structure() {
        return PhobosDockDirection::Fallback;
    }
    let Some(object) =
        interner.object_type_in_category(building.type_ref(), building.category().into(), rules)
    else {
        return PhobosDockDirection::Fallback;
    };
    let slot = aircraft_id.and_then(|id| building.seldom.radio_contacts.find_slot(id));
    if let Some(dir) = object.phobos_aircraft_docking_dir(slot) {
        return PhobosDockDirection::Override(dir);
    }
    if !is_production
        && !object.phobos_aircraft_docking_dir_default_to_pose_dir(
            rules.general.aircraft_docking_dir_default_to_pose_dir,
        )
    {
        return PhobosDockDirection::BuildingFacing;
    }
    PhobosDockDirection::Fallback
}

/// `AircraftClass::Landing_Direction @ 0x0041B760` (IFlyControl `+0x10`):
/// the heading an aircraft lands facing, as a 16-bit word. In stock radio
/// contact (`0x0065AE30`) it is the slot-0 contact's (`0x0065AD40`)
/// PrimaryFacing (`+0x388`) current value rounded to eight directions and
/// shifted by 13; with passengers (`+0x118`) the aircraft's own Secondary
/// (`+0x3A0`) rounded the same way; otherwise Rules PoseDir (`+0x44`), shifted
/// by 13 from its raw small integer.
///
/// With Phobos on, this is the stock `Landing_Direction` plus
/// `AircraftExt::GetLandingDir` at the flight-update hook `0x4CF31C`:
/// a spawned aircraft faces as its spawner does. Otherwise a building link's
/// `AircraftDockingDir(N)` (slot 0 when the linked slot has no override)
/// wins. With no docking override, a false effective
/// `AircraftDockingDir.DefaultToPoseDir` uses the building's current
/// `PrimaryFacing`; true falls through to the aircraft's `LandingDir`. A
/// negative `LandingDir` on an `AirportBound=false` aircraft returns the
/// current body heading. A dock or link landing defaults to PoseDir as a
/// 256-way byte (`byte << 8`); a field landing defaults to `PoseDir.Field`,
/// whose default is 32 × PoseDir so the stock eight-way field heading is
/// preserved.
///
/// A contact in a later slot with slot 0 empty would make native read a
/// facing at address `0x388`; aircraft radios hold one slot, so VERA reads
/// that case as no contact.
pub(crate) fn landing_direction(
    entity: &GameEntity,
    entities: &EntityStore,
    frame: u32,
    pose_dir: i32,
    rules: &RuleSet,
    interner: &StringInterner,
) -> u16 {
    let dir8 = |facing: u16| u16::from(crate::util::direction_tables::dir_from_facing16(facing));
    let contact = entity
        .seldom
        .radio_contacts
        .slot(0)
        .and_then(|id| entities.get(id));
    let stock = || -> u16 {
        if let Some(contact) = contact {
            return dir8(entities.body_facing_current(contact.stable_id(), frame).expect("live contact")).wrapping_shl(13);
        }
        if entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| cargo.count() != 0)
        {
            return entity
                .barrel_facing
                .as_ref()
                .map_or(0, |facing| dir8(facing.current(frame)))
                .wrapping_shl(13);
        }
        pose_dir.wrapping_shl(13) as u16
    };
    if !rules.phobos() {
        return stock();
    }
    let older = rules.lands_as_older_phobos();
    // `0x1005C2D5` in the clients' Phobos.dll: a carrier's plane first.
    if older
        && let Some(carrier) = entity.seldom.spawn_owner_id.owner()
        && let Some(facing) = entities.body_facing_current(carrier, frame)
    {
        return facing & 0xFF00;
    }

    let Some(object) =
        interner.object_type_in_category(entity.type_ref(), entity.category().into(), rules)
    else {
        return stock();
    };
    let airport_bound = object.airport_bound;

    // `AircraftExt::GetLandingDir` asks for the spawner (`SpawnOwner`,
    // `+0x2D4`) first: its current PrimaryFacing as a `DirType`, whatever dock
    // or `LandingDir` says.
    if let Some(facing) = entity
        .seldom
        .spawn_owner_id
        .owner()
        .and_then(|owner| entities.body_facing_current(owner, frame))
    {
        return facing & 0xFF00;
    }

    if let Some(contact) = contact {
        if contact.category().is_structure() {
            match phobos_dock_direction(contact, Some(entity.stable_id()), false, rules, interner) {
                PhobosDockDirection::Override(dir) => return u16::from(dir) << 8,
                PhobosDockDirection::BuildingFacing if !older => {
                    return entities
                        .body_facing_current(contact.stable_id(), frame)
                        .expect("live contact")
                        & 0xFF00;
                }
                PhobosDockDirection::BuildingFacing | PhobosDockDirection::Fallback => {}
            }
        }
        // Phobos returns the link's facing for a non-building link on an
        // AirportBound=false aircraft before consulting LandingDir. Its
        // `DirType` is the high byte of the 16-bit facing, not stock's
        // three-bit octant.
        if !contact.category().is_structure() && !airport_bound {
            return entities.body_facing_current(contact.stable_id(), frame).expect("live contact") & 0xFF00;
        }
    }

    if let Some(dir) = object.phobos_landing_dir {
        if dir >= 0 || airport_bound {
            // DirStruct(DirType) is a 256-way byte, not stock's 8-way index.
            return u16::from(dir as u8) << 8;
        }
        // AirportBound=false and LandingDir < 0: land on the current heading.
        // `GetDir()` quantizes PrimaryFacing to its direction byte; the raw
        // 16-bit word can carry lower bits, so mask it like the DirType cast.
        return entities.body_facing_current(entity.stable_id(), frame).expect("live aircraft") & 0xFF00;
    }

    // Phobos `GetLandingDir` has two defaults. A field landing (no dock or
    // link) reads `PoseDir.Field` (`rules.pose_dir_field()`), whose default is
    // 32 * `[AudioVisual] PoseDir` so the stock eight-way field heading is
    // preserved. A dock or link landing reaches the shared `poseDir` byte
    // instead.
    // The clients' Phobos reads that byte for both.
    if contact.is_none() && !older {
        return u16::from(rules.pose_dir_field()) << 8;
    }
    u16::from(pose_dir as u8) << 8
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::object_type::ObjectType;
    use crate::sim::movement::FacingClass;
    use crate::sim::world::Simulation;

    fn rules_with_audio(
        pose_dir: i32,
        audio_visual: &str,
        aircraft: &str,
        building: &str,
    ) -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[AudioVisual]\nPoseDir={pose_dir}\n{audio_visual}\
             [AircraftTypes]\n0=PLANE\n[BuildingTypes]\n0=PAD\n\
             [PLANE]\nStrength=100\n{aircraft}\
             [PAD]\nStrength=100\n{building}"
        )))
        .unwrap()
    }

    fn rules(pose_dir: i32, aircraft: &str, building: &str) -> RuleSet {
        rules_with_audio(pose_dir, "", aircraft, building)
    }

    fn scene(body_facing: u16) -> Simulation {
        let mut sim = Simulation::with_seed(0);
        let plane_ref = sim.interner.intern("PLANE");
        let pad_ref = sim.interner.intern("PAD");
        let mut plane = GameEntity::test_default_of_category(
            1,
            "PLANE",
            "Americans",
            5,
            5,
            EntityCategory::Aircraft,
        );
        plane.set_type_ref_for_test(plane_ref);
        plane.seldom.radio_contacts.set_capacity(1);
        let mut pad = GameEntity::test_default_of_category(
            2,
            "PAD",
            "Americans",
            5,
            5,
            EntityCategory::Structure,
        );
        pad.set_type_ref_for_test(pad_ref);
        pad.seldom.radio_contacts.set_capacity(2);
        sim.substrate.entities.insert(plane);
        *sim.substrate.entities.body_facing_mut_for_test(1).unwrap() = FacingClass::new(body_facing, 4);
        sim.substrate.entities.insert(pad);
        sim
    }

    fn direction(sim: &Simulation, rules: &RuleSet, frame: u32) -> u16 {
        let plane = sim.substrate.entities.get(1).unwrap();
        landing_direction(
            plane,
            &sim.substrate.entities,
            frame,
            rules.general.pose_dir,
            rules,
            &sim.interner,
        )
    }

    fn object<'a>(rules: &'a RuleSet, id: &str) -> &'a ObjectType {
        rules.object(id).unwrap()
    }

    #[test]
    fn phobos_reads_docking_default_to_pose_dir() {
        let defaults = rules(7, "", "");
        assert!(defaults.general.aircraft_docking_dir_default_to_pose_dir);
        assert!(
            object(&defaults, "PAD").phobos_aircraft_docking_dir_default_to_pose_dir(true),
            "an absent ART override inherits the global true default"
        );

        let mut rules = rules_with_audio(
            7,
            "AircraftDockingDir.DefaultToPoseDir=no\n",
            "",
            "NumberOfDocks=1\n",
        );
        assert!(
            rules.phobos(),
            "the global docking default is a Phobos input"
        );
        assert!(!rules.general.aircraft_docking_dir_default_to_pose_dir);
        assert!(
            !object(&rules, "PAD").phobos_aircraft_docking_dir_default_to_pose_dir(false)
        );
        rules.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
            "[PAD]\nAircraftDockingDir.DefaultToPoseDir=yes\n",
        )));
        assert!(
            object(&rules, "PAD").phobos_aircraft_docking_dir_default_to_pose_dir(false),
            "the BuildingType ART key overrides the global value"
        );
    }

    #[test]
    fn docking_default_false_uses_the_building_facing_before_landing_dir() {
        let rules = rules_with_audio(
            3,
            "AircraftDockingDir.DefaultToPoseDir=no\n",
            "AirportBound=yes\nLandingDir=17\n",
            "NumberOfDocks=2\n",
        );
        assert!(rules.phobos());
        let mut sim = scene(0);
        *sim.substrate
            .entities
            .body_facing_mut_for_test(2)
            .expect("pad") = FacingClass::new(0x4000, 4);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 1);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 2);
        assert_eq!(
            direction(&sim, &rules, 0),
            0x4000,
            "false uses the building's current facing, not LandingDir or PoseDir"
        );
    }

    #[test]
    fn building_art_docking_default_can_override_the_global_value() {
        let mut disabled = rules(3, "AirportBound=yes\nLandingDir=17\n", "NumberOfDocks=2\n");
        disabled.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
            "[PAD]\nAircraftDockingDir.DefaultToPoseDir=no\n",
        )));
        let mut sim = scene(0);
        *sim.substrate
            .entities
            .body_facing_mut_for_test(2)
            .expect("pad") = FacingClass::new(0x4000, 4);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 1);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 2);
        assert!(disabled.general.aircraft_docking_dir_default_to_pose_dir);
        assert_eq!(
            direction(&sim, &disabled, 0),
            0x4000,
            "an ART no overrides the global true default"
        );

        let mut enabled = rules_with_audio(
            3,
            "AircraftDockingDir.DefaultToPoseDir=no\n",
            "",
            "NumberOfDocks=2\n",
        );
        enabled.install_art_data(ArtRegistry::from_ini(&IniFile::from_str(
            "[PAD]\nAircraftDockingDir.DefaultToPoseDir=yes\n",
        )));
        assert!(!enabled.general.aircraft_docking_dir_default_to_pose_dir);
        assert_eq!(
            direction(&sim, &enabled, 0),
            3u16 << 8,
            "an ART yes overrides the global false default"
        );
    }

    #[test]
    fn explicit_docking_dir_wins_over_default_false() {
        let rules = rules_with_audio(
            3,
            "AircraftDockingDir.DefaultToPoseDir=no\n",
            "AirportBound=yes\nLandingDir=17\n",
            "NumberOfDocks=2\nAircraftDockingDir=33\n",
        );
        let mut sim = scene(0);
        *sim.substrate
            .entities
            .body_facing_mut_for_test(2)
            .expect("pad") = FacingClass::new(0x4000, 4);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 1);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 2);
        assert_eq!(
            direction(&sim, &rules, 0),
            33u16 << 8,
            "the explicit docking byte remains highest priority"
        );
    }

    #[test]
    fn phobos_reads_landing_and_docking_directions() {
        let rules = rules(
            7,
            "AirportBound=yes\nLandingDir=17\n",
            "NumberOfDocks=3\nAircraftDockingDir=5\nAircraftDockingDir0=9\nAircraftDockingDir1=44\nAircraftDockingDir2=300\n",
        );
        assert!(rules.phobos());
        let plane = object(&rules, "PLANE");
        assert_eq!(plane.phobos_landing_dir, Some(17));
        assert!(plane.airport_bound);
        let pad = object(&rules, "PAD");
        assert_eq!(
            pad.phobos_aircraft_docking_dirs,
            vec![Some(9), Some(44), None],
            "slot 0 is AircraftDockingDir0, an invalid 300 is ignored"
        );
        assert_eq!(pad.phobos_aircraft_docking_dir(Some(1)), Some(44));
        assert_eq!(pad.phobos_aircraft_docking_dir(Some(2)), Some(9));
        assert_eq!(pad.phobos_aircraft_docking_dir(None), Some(9));
    }

    #[test]
    fn nonpositive_docks_leave_no_docking_direction() {
        let rules = rules(7, "", "NumberOfDocks=0\nAircraftDockingDir=9\n");
        assert!(
            object(&rules, "PAD")
                .phobos_aircraft_docking_dirs
                .is_empty()
        );
        assert_eq!(
            object(&rules, "PAD").phobos_aircraft_docking_dir(Some(0)),
            None
        );
    }

    /// The spawner's facing comes before a dock's direction and `LandingDir`,
    /// follows a turning spawner, and is not read without Phobos.
    #[test]
    fn a_spawned_aircraft_lands_facing_as_its_spawner_does() {
        for phobos in [true, false] {
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nPhobos={phobos}\n[AudioVisual]\nPoseDir=1\n\
                 [AircraftTypes]\n0=PLANE\n[BuildingTypes]\n0=PAD\n\
                 [PLANE]\nStrength=100\nLandingDir=17\n\
                 [PAD]\nStrength=100\nNumberOfDocks=2\nAircraftDockingDir=33\n"
            )))
            .unwrap();
            assert_eq!(rules.phobos(), phobos);
            let mut sim = scene(0);
            let mut spawner = GameEntity::test_default_of_category(
                3,
                "PAD",
                "Americans",
                6,
                6,
                EntityCategory::Unit,
            );
            spawner.set_type_ref_for_test(sim.interner.intern("PAD"));
            sim.substrate.entities.insert(spawner);
            let entities = &mut sim.substrate.entities;
            *entities.body_facing_mut_for_test(3).unwrap() = FacingClass::new(0xC0FF, 4);
            // PoseDir=1 is north-east as a stock octant.
            let stock = 0x2000;
            let unspawned = direction(&sim, &rules, 0);
            assert_eq!(unspawned, if phobos { 17 << 8 } else { stock });

            let plane = sim.substrate.entities.get_mut(1).unwrap();
            plane.seldom.spawn_owner_id.set_for_test(Some(3));
            assert_eq!(
                direction(&sim, &rules, 0),
                if phobos { 0xC000 } else { stock },
                "the direction byte of the spawner's facing"
            );

            let entities = &mut sim.substrate.entities;
            for (id, contact) in [(2, 1), (1, 2)] {
                let entity = entities.get_mut(id).unwrap();
                entity.seldom.radio_contacts.set_slot(0, contact);
            }
            let spawner = entities.body_facing_mut_for_test(3).unwrap();
            spawner.snap(0x6000, 0);
            assert_eq!(
                direction(&sim, &rules, 0),
                // Stock faces as the contact, whose heading here is 0.
                if phobos { 0x6000 } else { 0 },
            );

            // With ROT=4 the carrier takes 16 frames for this quarter turn.
            // Sample both halves while the aircraft still has a dock contact.
            let spawner = sim.substrate.entities.body_facing_mut_for_test(3).unwrap();
            assert!(spawner.set(0xA000, 10));
            for (frame, heading) in [(14, 0x7000), (22, 0x9000)] {
                assert_eq!(
                    direction(&sim, &rules, frame),
                    if phobos { heading } else { 0 },
                    "carrier still turning at frame {frame}"
                );
            }
        }
    }

    #[test]
    fn building_slot_direction_overrides_the_aircraft_landing_dir() {
        let rules = rules(
            1,
            "AirportBound=yes\nLandingDir=17\n",
            "NumberOfDocks=2\nAircraftDockingDir0=33\n",
        );
        let mut sim = scene(0);
        // Link the aircraft in building slot 1; slot 1 has no own key and
        // must fall back to AircraftDockingDir0.
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(1, 1);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 2);
        assert_eq!(direction(&sim, &rules, 0), 33u16 << 8);
    }

    #[test]
    fn aircraft_docking_dir_alone_is_slot_zero() {
        let rules = rules(
            1,
            "AirportBound=yes\nLandingDir=17\n",
            "NumberOfDocks=2\nAircraftDockingDir=33\n",
        );
        let mut sim = scene(0);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 1);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 2);
        let pad = object(&rules, "PAD");
        assert_eq!(pad.phobos_aircraft_docking_dirs, vec![Some(33), None]);
        assert_eq!(pad.phobos_aircraft_docking_dir(Some(1)), Some(33));
        assert_eq!(direction(&sim, &rules, 0), 33u16 << 8);
    }

    #[test]
    fn aircraft_landing_dir_is_a_256_way_heading() {
        let rules = rules(1, "AirportBound=yes\nLandingDir=17\n", "");
        let sim = scene(0);
        assert!(rules.phobos());
        assert_eq!(direction(&sim, &rules, 0), 17u16 << 8);
    }

    #[test]
    fn positive_landing_dir_applies_to_non_airport_bound_aircraft() {
        let rules = rules(1, "AirportBound=no\nLandingDir=64\n", "");
        let sim = scene(0x2000);
        assert_eq!(direction(&sim, &rules, 0), 64u16 << 8);
    }

    #[test]
    fn negative_landing_dir_on_a_non_airport_bound_aircraft_keeps_current_heading() {
        let rules = rules(1, "AirportBound=no\nLandingDir=-1\n", "");
        let sim = scene(0x21AB);
        assert_eq!(direction(&sim, &rules, 0), 0x2100);
    }

    #[test]
    fn phobos_dock_default_is_pose_dir_as_a_256_way_byte() {
        let rules = rules(3, "", "NumberOfDocks=2\nAircraftDockingDir1=5\n");
        let mut sim = scene(0);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 2);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .set_slot(0, 1);
        assert!(rules.phobos());
        assert_eq!(direction(&sim, &rules, 0), 3u16 << 8);
    }

    #[test]
    fn phobos_field_default_scales_pose_dir_by_32() {
        let rules = rules(3, "", "AircraftDockingDir=0\n");
        let sim = scene(0);
        assert!(rules.phobos());
        assert_eq!(direction(&sim, &rules, 0), (3u16 * 32) << 8);
    }

    #[test]
    fn stock_landing_direction_keeps_the_eight_way_pose_shift() {
        let rules = rules(3, "", "");
        let sim = scene(0);
        assert!(!rules.phobos());
        assert_eq!(direction(&sim, &rules, 0), 3u16 << 13);
    }

    #[test]
    fn carryall_reader_matches_original() {
        let vectors: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/fly_landing_base.json",
        ))
        .unwrap();
        let rows = vectors["rules"].as_array().unwrap();
        assert_eq!(rows.len(), 9);
        for row in rows {
            let field = row["raw"]
                .as_str()
                .map_or(String::new(), |raw| format!("Carryall={raw}\n"));
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[AircraftTypes]\n0=TEST\n[TEST]\nStrength=100\n{field}"
            )))
            .unwrap();
            assert_eq!(
                rules.object("TEST").unwrap().carryall,
                row["carryall"].as_bool().unwrap(),
                "{row}"
            );
        }
    }

    /// Phobos 0.4.0.2: `PoseDir=` is the direction byte in the field and on a
    /// pad, the pad's own facing never counts, and a carrier's plane lands
    /// along its carrier.
    #[test]
    fn a_recorded_aircraft_lands_as_older_phobos_has_it() {
        use crate::rules::{cncnet_client::CncnetClient, recording_rules::RecordingRules};
        let mut rules = rules_with_audio(
            3,
            "AircraftDockingDir.DefaultToPoseDir=no\n",
            "",
            "NumberOfDocks=2\n",
        );
        rules.set_phobos_for_test(true);
        let mut field = scene(0x5678);
        *field
            .substrate
            .entities
            .body_facing_mut_for_test(2)
            .unwrap() = FacingClass::new(0x9ABC, 4);
        for client in [None, Some(CncnetClient::V9_5_3), Some(CncnetClient::V9_5_4)] {
            rules.set_recording_for_test(client.map(RecordingRules::new));
            let older = client.is_some();
            let mut land = |carrier: Option<u64>, docked: bool| {
                let entities = &mut field.substrate.entities;
                let pad = &mut entities.get_mut(2).unwrap().seldom.radio_contacts;
                pad.set_capacity(2);
                if docked {
                    pad.set_slot(0, 1);
                }
                let plane = &mut entities.get_mut(1).unwrap().seldom;
                plane.spawn_owner_id.set_for_test(carrier);
                plane.radio_contacts.set_capacity(1);
                if docked {
                    plane.radio_contacts.set_slot(0, 2);
                }
                direction(&field, &rules, 0)
            };
            assert_eq!(land(None, false), if older { 0x0300 } else { 0x6000 });
            if older {
                assert_eq!(land(Some(2), false), 0x9A00);
            }
            assert_eq!(land(None, true), if older { 0x0300 } else { 0x9A00 });
        }
    }
}

//! Sounds and EVA from combat: die and damage sounds, voice feedback, fatal
//! sound draws, and under-attack and unit-lost events.

use super::*;

fn selected_death_sounds_for(
    rules: &RuleSet,
    owner_is_human: bool,
    main_rng: &mut SimRng,
) -> Vec<String> {
    selected_campaign_death_sounds(rules, owner_is_human, owner_is_human, main_rng)
}

/// The Techno death block in the fixture's campaign session, for an owner
/// with the given `IsHuman` (`+0x1EC`) and `PlayerControl` (`+0x1ED`) bytes.
fn selected_campaign_death_sounds(
    rules: &RuleSet,
    is_human: bool,
    player_control: bool,
    main_rng: &mut SimRng,
) -> Vec<String> {
    let mut entities = EntityStore::new();
    insert_live(
        &mut entities,
        make_entity_owned(2, "E1", 8, 5, 1, "Americans"),
    );
    let mut interner = test_interner();
    let owner = test_intern("Americans");
    let mut house = HouseState::new(owner, 0, Some(owner), is_human, 5_000, 10);
    house.set_player_control_for_test(player_control);
    let mut houses = [house].into_iter().collect::<crate::sim::houses::Houses>();
    let mut scenario_rng = SimRng::new(0);
    let mut handled_deaths = Vec::new();
    let handles = crate::sim::type_handle_table::ResolvedRuleHandles::resolve(rules, &mut interner);
    let effects = handle_entity_deaths(
        &mut entities,
        &mut OccupancyGrid::new(),
        rules,
        &mut interner,
        Some(handles),
        &mut houses,
        &HouseAllianceMap::new(),
        main_rng,
        &mut scenario_rng,
        &mut handled_deaths,
        &[2],
        &[],
        None,
        None,
        None,
        &mut None,
        false,
        0,
        &mut None,
        &mut None,
    );

    effects
        .death_sounds
        .into_iter()
        .map(|(sound, _)| sound.name_in(rules).to_string())
        .collect()
}

/// Authored receiver inputs for the building damage-sound tests: one
/// `commit_damage_events` transaction with MTNK hitting entity 2. These
/// health values and coordinates are not claimed as executed native goldens.
fn plain_warhead_strike(
    rules: &RuleSet,
    coordinate: crate::sim::components::DriveCoord,
    victim_type: &str,
    victim_category: EntityCategory,
    damage: i32,
    ignore_defenses: bool,
) -> (Vec<SimSoundEvent>, i32) {
    // `GameEntity::test_default` interns through the thread-local test
    // interner, and `test_interner()` snapshots it — so the entities must
    // exist before the snapshot or their type ids resolve to whatever the
    // clone happens to hold at that index.
    let mut entities = EntityStore::new();
    let attacker = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
    insert_live(&mut entities, attacker);
    entities
        .status_mut_for_test(1)
        .unwrap()
        .set_in_playfield_for_test(true);
    let mut victim = GameEntity::test_default(2, victim_type, "Soviet", 4, 7);
    victim.set_category_for_test(victim_category);
    victim.position.put_location(coordinate);
    insert_live(&mut entities, victim);
    entities
        .status_mut_for_test(2)
        .unwrap()
        .set_in_playfield_for_test(true);

    let mut interner = test_interner();
    let allies = interner.intern("Americans");
    let soviet = interner.intern("Soviet");
    let warhead_ref = interner.intern("PlainWH");

    let mut houses = computer_houses(&[soviet, allies]);
    let mut occupancy = OccupancyGrid::new();
    let mut main_rng = SimRng::new(11);
    let mut scenario_rng = SimRng::new(13);
    let mut handled_deaths = Vec::new();
    let mut hooks = None;
    let mut collected: Vec<SimSoundEvent> = Vec::new();
    let mut sound_sink: Option<&mut Vec<SimSoundEvent>> = Some(&mut collected);

    let records = [EntityDamageEvent::direct_receiver(
        2,
        damage,
        0,
        1,
        Some(allies),
        warhead_ref,
        ReceiverCallFlags {
            ignore_defenses,
            arg6: false,
        },
    )];
    let _ = commit_damage_events(
        &records,
        &mut entities,
        None,
        &mut occupancy,
        rules,
        &mut interner,
        &mut houses,
        &HouseAllianceMap::new(),
        &mut main_rng,
        &mut scenario_rng,
        &mut handled_deaths,
        None,
        None,
        None,
        100,
        &mut hooks,
        &mut sound_sink,
    );
    let hp = entities.health(2).map_or(0, Health::current);
    (collected, hp)
}

fn sounds_named_at(
    rules: &RuleSet,
    sounds: &[SimSoundEvent],
    name: &str,
) -> Vec<crate::sim::components::DriveCoord> {
    sounds
        .iter()
        .filter_map(|sound| match sound {
            SimSoundEvent::VocAtCoord {
                sound_id,
                coordinate,
                flags: 0,
            } if sound_id.name_in(rules) == name => Some(*coordinate),
            _ => None,
        })
        .collect()
}

/// `BuildingClass::DestructionEffects`: a dying building whose type has no
/// `DieSound=` of its own falls back to `[AudioVisual] BuildingDieSound`
/// (`0x0044173F` reads the type's `DieSound` vector count at `+0x520`,
/// `0x0044174A CMP ECX,EBX ; JNZ` skips the global when it is non-zero, and
/// `0x00441773`/`0x00441779` play `Rules+0x6E8` at the building's coordinate).
/// The fallback is not owner-gated and draws no RNG.
#[test]
fn a_building_with_no_die_sound_falls_back_to_the_global_building_die_sound() {
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
        "\
[General]\nFlightLevel=500\n\n\
[AudioVisual]\nBuildingDieSound=BuildingGenericDie\n\n\
[InfantryTypes]\n0=E1\n\n\
[VehicleTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=GAPOWR\n1=GATECH\n\n\
[E1]\nStrength=1\nArmor=none\nDieSound=DieA\n\n\
[GAPOWR]\nStrength=750\nArmor=wood\n\n\
[GATECH]\nStrength=750\nArmor=wood\nDieSound=OwnCrumble\n",
    ))
    .expect("building die-sound rules parse");

    for (kind, global, expected) in [
        ("GAPOWR", Some("BuildingGenericDie"), true),
        ("GATECH", Some("BuildingGenericDie"), false),
        ("GAPOWR", None, false),
    ] {
        let mut rules = rules.clone();
        rules.general.building_die_sound = global.map(str::to_owned);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 11);
        let building = sim
            .spawn_object(kind, "Americans", 12, 12, 0, &rules)
            .unwrap();
        let (entity, status) = sim.entities().get_with_status(building).unwrap();
        let location = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        );
        sim.take_sound_events_for_test();
        let before = sim.main_rng.state();
        sim.building_destruction_effects(
            &rules,
            building,
            false,
            &mut Vec::new(),
            |world, _| {
                assert_eq!(
                    world.sound_events().len(),
                    usize::from(expected),
                    "the global request precedes the centre mark"
                );
            },
            &mut crate::sim::world::FrameEffects::empty(),
        );
        assert_eq!(
            sim.main_rng.state(),
            before,
            "the global cue selects no list item"
        );
        if expected {
            assert!(
                matches!(sim.sound_events(), [crate::sim::world::SimSoundEvent::VocAtCoord {
                sound_id, coordinate, flags: 0,
            }] if sound_id.name_in(&rules) == "BuildingGenericDie" && *coordinate == location)
            );
        } else {
            assert!(
                sim.sound_events().is_empty(),
                "own DieSound or absent global contributes no global cue"
            );
        }
    }
}

/// `BuildingClass::ReceiveDamage @ 0x00442230`: the global
/// `[AudioVisual] BuildingDamageSound` (`Rules+0x714`) is a **damage-state**
/// cue, not a per-hit one.
///
/// `0x00442476 JMP [EAX*4 + 0x00442C18]` indexes the four-entry table
/// `{0x004426AC, 0x004426C8, 0x004424A2, 0x0044247D}` with `result - 2`;
/// entry 0 (result 2, the `Strength >> 1` crossing) falls through into entry 1
/// (result 3, the `Strength * Rules+0x1708` crossing) and both reach
/// `0x004426D2 CMP [type+0x538],-1`, so a type with its own `DamageSound=`
/// takes `JNZ 0x0044270B` and the global never plays. Results 1 (no crossing)
/// and 4 (dead) leave the arm unvisited, and `0x0044242C MOV AL,[ESI+0x90]`
/// (`ObjectClass::IsAlive`) skips the whole dispatch for a corpse.
#[test]
fn a_struck_building_sounds_the_global_damage_cue_only_on_a_state_crossing() {
    let ini = IniFile::from_str(
        "\
[General]\nFlightLevel=500\n\n\
[AudioVisual]\nBuildingDamageSound=BuildingDamaged\nConditionRed=25%\n\n\
[InfantryTypes]\n0=E1\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=GAPOWR\n1=GAWEAP\n2=CABAD\n3=CADIS\n4=CAWAR\n\n\
[E1]\nStrength=100\nArmor=none\n\n\
[MTNK]\nStrength=300\nArmor=none\nSpeed=6\nPrimary=Plain\n\n\
[GAPOWR]\nStrength=100\nArmor=none\n\n\
[GAWEAP]\nStrength=100\nArmor=none\nDamageSound=BuildingMetalDamaged\n\n\
[CABAD]\nStrength=100\nArmor=none\nDamageSound=UnknownDamage\n\n\
[CADIS]\nStrength=100\nArmor=none\nDamageSound=BuildingMetalDamaged\nDisableDamageSound=yes\n\n\
[CAWAR]\nStrength=100\nArmor=none\nDisableDamageSound=yes\n\n\
[Plain]\nDamage=10\nROF=20\nRange=6\nWarhead=PlainWH\n\n\
[PlainWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut rules = RuleSet::from_ini(&ini).expect("building damage-sound rules parse");
    rules.bind_type_sound_references(
        &ini,
        &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=BuildingDamaged\n1=BuildingMetalDamaged\n",
        )),
    );
    // Authored receiver inputs exercise the integration; these health values
    // and coordinates are not claimed as executed native receiver goldens.
    let coordinate = crate::sim::components::DriveCoord {
        x: 1057,
        y: 1859,
        z: 42,
    };

    // `victim_type`/`victim_category` shape the receiver.
    let hit = |victim_type: &str,
               victim_category: EntityCategory,
               damage: i32,
               ignore_defenses: bool|
     -> (Vec<SimSoundEvent>, i32) {
        plain_warhead_strike(
            &rules,
            coordinate,
            victim_type,
            victim_category,
            damage,
            ignore_defenses,
        )
    };

    let damage_cues = |sounds: &[SimSoundEvent]| -> Vec<crate::sim::components::DriveCoord> {
        sounds_named_at(&rules, sounds, "BuildingDamaged")
    };
    let type_cues = |sounds: &[SimSoundEvent]| -> Vec<crate::sim::components::DriveCoord> {
        sounds_named_at(&rules, sounds, "BuildingMetalDamaged")
    };

    // 100 -> 40 crosses `Strength >> 1` = 50: result 2, entry 0 of the table,
    // and the cue retains direct Location+9C, including subcell X/Y and Z.
    let (sounds, hp) = hit("GAPOWR", EntityCategory::Structure, 60, false);
    assert_eq!(hp, 40);
    assert_eq!(damage_cues(&sounds), [coordinate]);

    // A crossing straight into red selects result3 and the same global slot.
    let (sounds, hp) = hit("GAPOWR", EntityCategory::Structure, 80, false);
    assert_eq!(hp, 20);
    assert_eq!(damage_cues(&sounds), [coordinate]);

    // 100 -> 80 crosses nothing: result 1, which the `CMP EAX,3 ; JA` bound at
    // `0x0044246D` rejects, so the damage-sound arm is never entered.
    let (sounds, hp) = hit("GAPOWR", EntityCategory::Structure, 20, false);
    assert_eq!(hp, 80);
    assert!(damage_cues(&sounds).is_empty());

    // Result1 has two distinct retained-coordinate requests for a resolved
    // type sound; it neither substitutes the global nor collapses duplicates.
    let (sounds, hp) = hit("GAWEAP", EntityCategory::Structure, 20, false);
    assert_eq!(hp, 80);
    assert_eq!(type_cues(&sounds), [coordinate, coordinate]);
    assert!(damage_cues(&sounds).is_empty());

    // 100 -> 0 is result 4: entry 2 of the table (`0x004424A2`), which never
    // reaches `0x004426D2`. A dying building gets its crumble cue instead.
    let (sounds, _) = hit("GAPOWR", EntityCategory::Structure, 100, false);
    assert!(damage_cues(&sounds).is_empty());

    // `[GAWEAP] DamageSound=` is the `0x004426D2` gate: the type's own cue
    // wins and the global is skipped.
    let (sounds, hp) = hit("GAWEAP", EntityCategory::Structure, 60, false);
    assert_eq!(hp, 40);
    assert!(damage_cues(&sounds).is_empty());
    assert!(type_cues(&sounds).is_empty());

    // Unknown cold names resolve to -1 and therefore permit the global.
    let (sounds, hp) = hit("CABAD", EntityCategory::Structure, 60, false);
    assert_eq!(hp, 40);
    assert_eq!(damage_cues(&sounds), [coordinate]);

    // Phobos `DisableDamageSound`: a crossing hit skips the global cue, and a
    // result-1 hit skips the type's own two requests as well.
    let (sounds, hp) = hit("CADIS", EntityCategory::Structure, 60, false);
    assert_eq!(hp, 40);
    assert!(damage_cues(&sounds).is_empty());
    assert!(type_cues(&sounds).is_empty());
    let (sounds, hp) = hit("CADIS", EntityCategory::Structure, 20, false);
    assert_eq!(hp, 80);
    assert!(type_cues(&sounds).is_empty());
    assert!(damage_cues(&sounds).is_empty());

    // CAWAR authors no `DamageSound=`, so a crossing hit can reach the global
    // request; only the `DisableDamageSound` gate keeps it quiet.
    let (sounds, hp) = hit("CAWAR", EntityCategory::Structure, 60, false);
    assert_eq!(hp, 40);
    assert!(damage_cues(&sounds).is_empty());

    // With the data master switch off, the same authored key leaves both the
    // global fallback and the building's own cue stock.
    let mut stock_rules = rules.clone();
    stock_rules.set_phobos_for_test(false);
    assert!(!stock_rules.phobos());
    let (sounds, hp) = plain_warhead_strike(
        &stock_rules,
        coordinate,
        "CAWAR",
        EntityCategory::Structure,
        60,
        false,
    );
    assert_eq!(hp, 40);
    assert_eq!(
        sounds_named_at(&stock_rules, &sounds, "BuildingDamaged"),
        [coordinate]
    );
    let (sounds, hp) = plain_warhead_strike(
        &stock_rules,
        coordinate,
        "CADIS",
        EntityCategory::Structure,
        20,
        false,
    );
    assert_eq!(hp, 80);
    assert_eq!(
        sounds_named_at(&stock_rules, &sounds, "BuildingMetalDamaged"),
        [coordinate, coordinate]
    );

    // Original7019D8 raises defended zero to1 before Object's Verses kernel.
    // The executed retail AP/concrete control reduces that1 back to0; this
    // authored PlainWH100% fixture does not. Use the executed raw-zero entry
    // (ignoreDefenses) here; the joined corpus compares defended retail zero.
    let (sounds, hp) = hit("GAWEAP", EntityCategory::Structure, 0, true);
    assert_eq!(hp, 100);
    assert!(type_cues(&sounds).is_empty());
    assert!(damage_cues(&sounds).is_empty());

    for damage in [-20, 80, 100] {
        let (sounds, _) = hit("GAWEAP", EntityCategory::Structure, damage, false);
        assert!(type_cues(&sounds).is_empty(), "packet={damage}");
        assert!(damage_cues(&sounds).is_empty(), "packet={damage}");
    }

    // The arm is BuildingClass-only — an infantryman crossing the same
    // threshold returns through `TechnoClass::ReceiveDamage`, never
    // `0x00442476`.
    let (sounds, hp) = hit("E1", EntityCategory::Infantry, 60, false);
    assert_eq!(hp, 40);
    assert!(damage_cues(&sounds).is_empty());
}

/// `DisableDamageSound` belongs to `BuildingTypeExt`; a same-named key on a
/// unit type is not read and must not decide the Phobos switch.
#[test]
fn a_non_building_disable_damage_sound_key_is_ignored() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=100\nArmor=none\nDisableDamageSound=yes\n",
    ))
    .expect("non-building damage-sound rules parse");
    assert!(!rules.phobos());
    assert!(
        !rules
            .object("MTNK")
            .expect("MTNK parsed")
            .disable_damage_sound()
    );
}

/// `TechnoClass::ReceiveDamage @ 0x00701900` arm `0x00702695` — index 2 of the
/// switch table at `0x00702D24`, i.e. damage result 2 only. Unlike the
/// BuildingClass cue this is a Techno-level arm, so every category reaches it;
/// and unlike it, result 3 does NOT (index 3 is `0x007027F7`, the tail).
#[test]
fn a_techno_speaks_its_voice_feedback_only_on_the_half_strength_crossing() {
    let ini = IniFile::from_str(
        "\
[General]\nFlightLevel=500\n\n\
[AudioVisual]\nBuildingDamageSound=BuildingDamaged\nConditionRed=25%\n\n\
[InfantryTypes]\n0=E1\n1=E2\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n0=GAPOWR\n\n\
[E1]\nStrength=100\nArmor=none\nVoiceFeedback=GIFear\n\n\
[E2]\nStrength=100\nArmor=none\n\n\
[MTNK]\nStrength=300\nArmor=none\nSpeed=6\nPrimary=Plain\n\n\
[GAPOWR]\nStrength=100\nArmor=none\nVoiceFeedback=StructureFear\n\n\
[Plain]\nDamage=10\nROF=20\nRange=6\nWarhead=PlainWH\n\n\
[PlainWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    );
    let mut rules = RuleSet::from_ini(&ini).expect("voice-feedback rules parse");
    rules.bind_type_sound_references(
        &ini,
        &crate::rules::sound_ini::SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=BuildingDamaged\n1=GIFear\n2=StructureFear\n",
        )),
    );

    let hit = |victim_type: &str,
               victim_category: EntityCategory,
               damage: i32|
     -> (Vec<SimSoundEvent>, i32) {
        let mut entities = EntityStore::new();
        let attacker = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
        insert_live(&mut entities, attacker);
        entities
            .status_mut_for_test(1)
            .unwrap()
            .set_in_playfield_for_test(true);
        let mut victim = GameEntity::test_default(2, victim_type, "Soviet", 4, 7);
        victim.set_category_for_test(victim_category);
        insert_live(&mut entities, victim);
        entities
            .status_mut_for_test(2)
            .unwrap()
            .set_in_playfield_for_test(true);

        let mut interner = test_interner();
        let allies = interner.intern("Americans");
        let soviet = interner.intern("Soviet");
        let warhead_ref = interner.intern("PlainWH");

        let mut houses = [
            HouseState::new(soviet, 0, None, true, 0, 10),
            HouseState::new(allies, 1, None, false, 0, 10),
        ]
        .into_iter()
        .collect::<crate::sim::houses::Houses>();
        let mut occupancy = OccupancyGrid::new();
        // Original Random65C7E0 seed2 returns 18 for (0,99), so the
        // result-2 arm reaches its one-entry raw list draw. Native feedback
        // block replay is retained in input_oracle/unit_voice_playback.
        let mut main_rng = SimRng::new(2);
        let mut scenario_rng = SimRng::new(13);
        let mut handled_deaths = Vec::new();
        let mut hooks = None;
        let mut collected: Vec<SimSoundEvent> = Vec::new();
        let mut sound_sink: Option<&mut Vec<SimSoundEvent>> = Some(&mut collected);

        let records = [EntityDamageEvent::area(
            2,
            damage,
            0,
            1,
            Some(allies),
            warhead_ref,
        )];
        let scenario_before = scenario_rng.state();
        let main_before = main_rng.state();
        let _ = commit_damage_events(
            &records,
            &mut entities,
            None,
            &mut occupancy,
            &rules,
            &mut interner,
            &mut houses,
            &HouseAllianceMap::new(),
            &mut main_rng,
            &mut scenario_rng,
            &mut handled_deaths,
            None,
            None,
            None,
            100,
            &mut hooks,
            &mut sound_sink,
        );
        // Feedback advances the one process Main stream inside the damage
        // receiver even without an audio device; Scenario remains untouched.
        assert_eq!(
            scenario_rng.state(),
            scenario_before,
            "the damage voice must not spend a scenario draw"
        );
        if damage == 60 && victim_type != "E2" {
            assert_ne!(
                main_rng.state(),
                main_before,
                "the admitted list consumes Main"
            );
        } else {
            assert_eq!(
                main_rng.state(),
                main_before,
                "other damage results and empty lists are silent"
            );
        }
        let hp = entities.health(2).map_or(0, Health::current);
        (collected, hp)
    };

    let voices = |sounds: &[SimSoundEvent]| -> Vec<(u16, u16)> {
        sounds
            .iter()
            .filter_map(|sound| match sound {
                SimSoundEvent::VocAt {
                    sound_id, rx, ry, ..
                } if matches!(sound_id.name_in(&rules), "GIFear" | "StructureFear") => {
                    Some((*rx, *ry))
                }
                _ => None,
            })
            .collect()
    };

    // 100 -> 40 crosses `Strength >> 1` = 50 without reaching ConditionRed
    // (25): result 2, index 2 of `0x00702D24`, spoken at the object's own cell
    // (`0x00702702 CALL [EDX+0x48]`).
    let (sounds, hp) = hit("E1", EntityCategory::Infantry, 60);
    assert_eq!(hp, 40);
    assert_eq!(voices(&sounds), [(4, 7)]);

    // 100 -> 80 crosses nothing: result 1, index 1 — the per-type
    // `DamageSound=` arm, never the voice.
    let (sounds, hp) = hit("E1", EntityCategory::Infantry, 20);
    assert_eq!(hp, 80);
    assert!(voices(&sounds).is_empty());

    // 100 -> 20 crosses BOTH thresholds, and `ObjectClass::ReceiveDamage @
    // 0x005F5390` lets 3 override 2. Index 3 is `0x007027F7`, the shared tail,
    // so a hit that drops a unit straight into the red says nothing.
    let (sounds, hp) = hit("E1", EntityCategory::Infantry, 80);
    assert_eq!(hp, 20);
    assert!(voices(&sounds).is_empty());

    // 100 -> 0 is forced to index 4 by `0x00702035 MOV EDI,0x4`.
    let (sounds, _) = hit("E1", EntityCategory::Infantry, 100);
    assert!(voices(&sounds).is_empty());

    // `0x007026A1 MOV EAX,[EDI+0x4E8]` / `0x007026A9 JLE`: an empty list
    // returns before the roll, so a type with no `VoiceFeedback=` is silent.
    let (sounds, hp) = hit("E2", EntityCategory::Infantry, 60);
    assert_eq!(hp, 40);
    assert!(voices(&sounds).is_empty());

    // The arm is TechnoClass-level, so a building speaks too — and the voice
    // is emitted first, because native runs it inside
    // `TechnoClass::ReceiveDamage`, which `BuildingClass::ReceiveDamage` only
    // resumes after at `0x00442425`.
    let (sounds, hp) = hit("GAPOWR", EntityCategory::Structure, 60);
    assert_eq!(hp, 40);
    assert_eq!(voices(&sounds), [(4, 7)]);
    let order: Vec<&str> = sounds
        .iter()
        .filter_map(|sound| match sound {
            SimSoundEvent::VocAt { sound_id, .. }
                if sound_id.name_in(&rules) == "StructureFear" =>
            {
                Some("voice")
            }
            SimSoundEvent::VocAtCoord { sound_id, .. }
                if sound_id.name_in(&rules) == "BuildingDamaged" =>
            {
                Some("building")
            }
            _ => None,
        })
        .collect();
    assert_eq!(order, ["voice", "building"]);
}

// Phobos `ROF.RandomDelay` (`0x006FD0B5`) redraws the full-rearm jitter, so
// this stock golden only holds without the capability.
#[cfg(not(feature = "phobos"))]
#[test]
fn fatal_sound_selection_uses_human_voice_then_die_sound_main_draws() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[InfantryTypes]\n0=E1\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[E1]\nStrength=1\nArmor=none\nVoiceDie=VoiceA,VoiceB,VoiceC\nDieSound=DieA,DieB\n\n\
[MTNK]\nStrength=100\nArmor=heavy\nPrimary=Gun\n\n\
[Gun]\nDamage=10\nROF=1\nRange=5\nWarhead=WH\n\n\
[WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("death-sound rules parse");

    let mut entities = EntityStore::new();
    insert_live(
        &mut entities,
        make_entity_owned(1, "MTNK", 5, 5, 100, "Soviet"),
    );
    insert_live(
        &mut entities,
        make_entity_owned(2, "E1", 8, 5, 1, "Americans"),
    );
    const HERE: crate::sim::anim_class::AnimWorldCoord = crate::sim::anim_class::AnimWorldCoord {
        x: 2176,
        y: 1408,
        z: 0,
    };
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut entities, 1, 2);
    let owner = test_intern("Americans");
    let mut houses = [HouseState::new(owner, 0, Some(owner), true, 5_000, 10)]
        .into_iter()
        .collect::<crate::sim::houses::Houses>();
    let mut sounds = Vec::new();
    let mut scenario_rng = SimRng::new(73);
    // The one attacker fires this tick, so the scenario stream advances by its
    // `GetROF` reload jitter (`RandomRanged(0, 2)` @ `0x006FD0B0`) and nothing
    // else — the death-sound choices themselves still draw only on the human
    // and main streams.
    let scenario_before = {
        let mut expected = scenario_rng.clone();
        expected.next_range_u32_inclusive(0, 2);
        expected.state()
    };
    let mut human_rng = SimRng::new(1);
    let handles =
        crate::sim::type_handle_table::ResolvedRuleHandles::resolve(&rules, &mut interner);
    align_attackers_to_targets(&mut entities);
    tick_combat_with_fog_and_main_rng(
        &mut entities,
        &mut OccupancyGrid::new(),
        &rules,
        &mut interner,
        Some(handles),
        None,
        &BTreeMap::new(),
        &mut houses,
        &HouseAllianceMap::new(),
        Some(&mut sounds),
        None,
        None,
        None,
        0,
        100,
        0,
        &[1, 2],
        &[],
        None,
        &mut scenario_rng,
        &mut human_rng,
        None,
    );
    assert_eq!(
        sounds
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::EntityDied {
                    die_sound_id,
                    world,
                } => Some((die_sound_id.name_in(&rules), *world)),
                _ => None,
            })
            .collect::<Vec<_>>(),
        // Both play at the victim's Location (`[ESI+0x9C..0xA4]`), cell (8, 5).
        [("VoiceC", HERE), ("DieA", HERE)]
    );
    assert_eq!(
        scenario_rng.state(),
        scenario_before,
        "death-sound choices must not consume Scenario RNG beyond the shot's own draws"
    );
    let mut two_draw_reference = SimRng::new(1);
    two_draw_reference.next_u32();
    two_draw_reference.next_u32();
    assert_eq!(human_rng.state(), two_draw_reference.state());

    let mut ai_rng = SimRng::new(1);
    assert_eq!(
        selected_death_sounds_for(&rules, false, &mut ai_rng),
        ["DieB"]
    );
    let mut one_draw_reference = SimRng::new(1);
    one_draw_reference.next_u32();
    assert_eq!(ai_rng.state(), one_draw_reference.state());
}

/// `0x00702130..0x00702136` gates VoiceDie on `HouseClass::IsHumanPlayer @
/// 0x0050B6F0`, whose campaign arm also admits `PlayerControl` (`+0x1ED`,
/// `0x0050B703`) without `IsHuman`: retail ALL01UMD and ALL03UMD give
/// Alliance, and SOV04DMD Germans, `PlayerControl=yes`.
#[test]
fn campaign_player_controlled_house_hears_voice_die() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[InfantryTypes]\n0=E1\n\n\
[VehicleTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[E1]\nStrength=1\nArmor=none\nVoiceDie=OnlyVoice\nDieSound=OnlyDie\n",
    ))
    .expect("death-sound rules parse");
    let mut rng = SimRng::new(1);
    assert_eq!(
        selected_campaign_death_sounds(&rules, false, true, &mut rng),
        ["OnlyVoice", "OnlyDie"]
    );
}

#[test]
fn fatal_sound_empty_lists_skip_draws_but_single_choices_still_draw() {
    let empty_rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[InfantryTypes]\n0=E1\n\n\
[VehicleTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[E1]\nStrength=1\nArmor=none\nVoiceDie= , \nDieSound=\n",
    ))
    .expect("empty death-sound rules parse");
    let mut empty_rng = SimRng::new(1);
    let empty_before = empty_rng.state();
    assert!(selected_death_sounds_for(&empty_rules, true, &mut empty_rng).is_empty());
    assert_eq!(empty_rng.state(), empty_before);

    let single_rules = RuleSet::from_ini(&IniFile::from_str(
        "\
[InfantryTypes]\n0=E1\n\n\
[VehicleTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[E1]\nStrength=1\nArmor=none\nVoiceDie=OnlyVoice\nDieSound=OnlyDie\n",
    ))
    .expect("single death-sound rules parse");
    let mut single_rng = SimRng::new(1);
    assert_eq!(
        selected_death_sounds_for(&single_rules, true, &mut single_rng),
        ["OnlyVoice", "OnlyDie"]
    );
    let mut two_draw_reference = SimRng::new(1);
    two_draw_reference.next_u32();
    two_draw_reference.next_u32();
    assert_eq!(single_rng.state(), two_draw_reference.state());
}

/// `TechnoClass::Death_Announcement @ 0x004D98C0` inputs: a damage kill of a
/// non-building emits one `UnitLostEvent`; a `Spawned=` type (`0x004D98DD`)
/// and a building (no `+0x3B8` caller in `BuildingClass`) emit none.
#[test]
fn unit_lost_events_come_from_damage_kills_of_unspawned_non_buildings() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=E1\n\n\
         [VehicleTypes]\n0=MTNK\n\n\
         [AircraftTypes]\n0=HORNET\n\n\
         [BuildingTypes]\n0=CAGAS\n\n\
         [CAGAS]\nStrength=10\nArmor=wood\n\n\
         [MTNK]\nStrength=10\nArmor=heavy\nSpeed=4\n\n\
         [HORNET]\nStrength=10\nArmor=light\nSpeed=4\nSpawned=yes\n\n\
         [E1]\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=M60\n\n\
         [M60]\nDamage=250\nROF=20\nRange=5\nWarhead=SA\n\n\
         [SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("rules parse");

    let mut main_rng = SimRng::new(1);
    let mut run_kill = |victim: TestEntity| -> CombatTickResult {
        let mut store = EntityStore::new();
        insert_live(&mut store, victim);
        let mut attacker = make_infantry_entity(1, "E1", 5, 5, 125);
        attacker.set_owner_for_test(test_intern("Attacker"));
        insert_live(&mut store, attacker);
        let mut interner = test_interner();
        install_entity_attack_target_for_test(&mut store, 1, 10);
        tick(&mut store, &rules, &mut interner, 0, &mut main_rng)
    };

    let tank = make_entity_owned(10, "MTNK", 8, 5, 10, "Defender");
    let result = run_kill(tank);
    assert_eq!(
        result.consequences.effects().unit_lost_events.len(),
        1,
        "vehicle kill announces"
    );
    assert_eq!(
        result.consequences.effects().unit_lost_events[0].owner,
        test_intern("Defender")
    );
    assert_eq!(
        result.consequences.effects().unit_lost_events[0].type_id,
        test_intern("MTNK"),
        "the loss carries the dead techno's own type, not a coordinate guess"
    );
    assert_eq!(
        (
            result.consequences.effects().unit_lost_events[0].rx,
            result.consequences.effects().unit_lost_events[0].ry
        ),
        (8, 5)
    );

    let mut hornet = make_entity_owned(10, "HORNET", 8, 5, 10, "Defender");
    hornet.set_category_for_test(EntityCategory::Aircraft);
    let result = run_kill(hornet);
    assert!(
        result.consequences.effects().unit_lost_events.is_empty(),
        "Spawned= types are silent"
    );

    let mut shack = make_entity_owned(10, "CAGAS", 8, 5, 10, "Defender");
    shack.set_category_for_test(EntityCategory::Structure);
    let result = run_kill(shack);
    assert!(
        result.consequences.effects().unit_lost_events.is_empty(),
        "buildings have no Death_Announcement caller"
    );
}

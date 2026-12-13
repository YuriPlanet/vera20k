//! Production DecloakToFire gate acceptance for stock Boomer-shaped units.

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::test_interner;

fn boomer_rules() -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(
        "[General]\nCloakingStages=9\n\
         [AudioVisual]\nCloakSound=NavalUnitEmerge\n\
         [VehicleTypes]\n0=BSUB\n1=TGTWOOD\n2=TGTLIGHT\n\
         [BSUB]\nStrength=2000\nArmor=heavy\nSpeed=4\nCloakable=yes\nCloakingSpeed=1\n\
         Primary=BoomerTorpedo\nSecondary=CruiseLauncher\n\
         [TGTWOOD]\nStrength=500\nArmor=wood\n\
         [TGTLIGHT]\nStrength=500\nArmor=light\n\
         [BoomerTorpedo]\nDamage=40\nROF=20\nRange=8\nWarhead=BoomWH\nDecloakToFire=no\n\
         [CruiseLauncher]\nDamage=25\nROF=20\nRange=8\nWarhead=CruiseWH\n\
         [BoomWH]\nVerses=100%,100%,100%,100%,100%,100%,0%,0%,0%,0%,0%\n\
         [CruiseWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n",
    ))
    .expect("Boomer cloak-fire fixture")
}

fn entities(target_type: &str) -> EntityStore {
    let mut store = EntityStore::new();
    let mut bsub = GameEntity::test_default(1, "BSUB", "Soviet", 10, 10);
    // `BSUB` authors no `Turret=`, so the native body gate
    // (`UnitClass::GetFireError @ 0x00740FD0` step 17) compares its HULL
    // `+0x388` against the target. Face it east at the target one cell away so
    // this fixture exercises the DecloakToFire arm rather than turn-to-fire.
    let mut cloak = CloakRuntime::new(0);
    cloak.establish_unlimbo_fully_cloaked();
    bsub.install_cloak(Some(Box::new(cloak)));
    store.insert(bsub);
    store.body_facing_mut_for_test(1).unwrap().snap(0x4000, 0);
    store
        .attack_target_mut_for_test(1)
        .unwrap()
        .set_for_test(Some(TargetKind::Entity(2)));
    // On the map: GetFireError refuses a target in limbo (T12, `0x006FC1BE`).
    let target = GameEntity::test_default(2, target_type, "Americans", 11, 10);
    store.insert(target);
    store
        .status_mut_for_test(2)
        .unwrap()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    store
}

fn resolve_once(
    entities: &mut EntityStore,
    rules: &RuleSet,
    interner: &mut StringInterner,
    sounds: &mut Vec<SimSoundEvent>,
    out: &mut CombatEmit,
) {
    let attacker = entities.get(1).unwrap();
    let attack = entities.attack_target_of(1).unwrap();
    let snap = build_attacker_snapshot(
        attacker,
        entities.body_facing(1).unwrap(),
        entities.mission(1).unwrap(),
        attack,
        None,
    );
    let mut rng = SimRng::new(0xC10A_F1AE);
    let mut hooks: Option<&mut FixtureTrace> = None;
    resolve_attacker_fire(
        &snap,
        entities,
        rules,
        interner,
        None,
        None,
        &OccupancyGrid::new(),
        None,
        None,
        None,
        None,
        None,
        false,
        77,
        67,
        false,
        &mut rng,
        Some(sounds),
        &mut hooks,
        out,
    );
}

#[test]
fn bsub_cruise_launcher_uncloaks_without_same_tick_fire_then_retry_fires() {
    let rules = boomer_rules();
    let mut entities = entities("TGTWOOD");
    let rearm_before = entities.rearm_timer(1).unwrap().timer();
    let mut interner = test_interner();
    let mut sounds = Vec::new();
    let mut blocked = CombatEmit::default();

    resolve_once(
        &mut entities,
        &rules,
        &mut interner,
        &mut sounds,
        &mut blocked,
    );

    assert_eq!(
        entities.get(1).unwrap().cloak().unwrap().state(),
        3,
        "0x736DF0 case 9 calls StartUncloaking"
    );
    assert!(
        entities.attack_target_of(1).is_some(),
        "target is retained for retry"
    );
    assert!(blocked.fire_events.is_empty());
    assert!(blocked.damage_events.is_empty());
    assert_eq!(
        entities.rearm_timer(1).unwrap().timer(),
        rearm_before,
        "no ROF/burst write on the surfacing visit"
    );
    assert!(matches!(
        sounds.as_slice(),
        [SimSoundEvent::CloakSound {
            sound_id,
            rx: 10,
            ry: 10,
            sub_x,
            sub_y,
            world_z_leptons: 0,
        }] if sound_id.name_in(&rules) == "NavalUnitEmerge"
            && *sub_x == crate::util::lepton::CELL_CENTER_LEPTON
            && *sub_y == crate::util::lepton::CELL_CENTER_LEPTON
    ));
    assert_eq!(
        interner.get("NavalUnitEmerge"),
        None,
        "the presentation-only cue must not enter serialized Simulation interner state"
    );

    let mut repeated = CombatEmit::default();
    resolve_once(
        &mut entities,
        &rules,
        &mut interner,
        &mut sounds,
        &mut repeated,
    );
    assert_eq!(
        sounds.len(),
        1,
        "state 3 rejects repeated StartUncloaking sound"
    );
    assert!(
        repeated.fire_events.is_empty(),
        "the deferred visit remains shot-free"
    );

    // Represent completion of StartUncloaking's ordinary state-3 progression.
    let cloak = entities.get_mut(1).unwrap().cloak_mut_for_test().unwrap();
    cloak.set_state_for_test(0);
    let mut retry = CombatEmit::default();
    resolve_once(
        &mut entities,
        &rules,
        &mut interner,
        &mut sounds,
        &mut retry,
    );
    assert_eq!(retry.fire_events.len(), 1);
    assert_eq!(
        interner.resolve(retry.fire_events[0].weapon_id),
        "CruiseLauncher"
    );
    assert_eq!(retry.fire_events[0].weapon_slot, WeaponSlot::Secondary);
    assert!(
        entities.rearm_timer(1).unwrap().duration() > 0,
        "normal retry owns rearm state"
    );
    assert_eq!(
        sounds.len(),
        1,
        "retry fire does not replay the transition cue"
    );
}

#[test]
fn bsub_boomer_torpedo_explicit_no_fires_while_fully_cloaked() {
    let rules = boomer_rules();
    let mut entities = entities("TGTLIGHT");
    let mut interner = test_interner();
    let mut sounds = Vec::new();
    let mut out = CombatEmit::default();

    resolve_once(&mut entities, &rules, &mut interner, &mut sounds, &mut out);

    assert_eq!(entities.get(1).unwrap().cloak().unwrap().state(), 2);
    assert_eq!(out.fire_events.len(), 1);
    assert_eq!(
        interner.resolve(out.fire_events[0].weapon_id),
        "BoomerTorpedo"
    );
    assert_eq!(out.fire_events[0].weapon_slot, WeaponSlot::Primary);
    assert!(
        sounds.is_empty(),
        "DecloakToFire=no never enters StartUncloaking"
    );
}

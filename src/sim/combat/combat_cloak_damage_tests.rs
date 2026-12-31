//! The `ReceiveDamage` decloak and the damage outcomes that never reach it.
//!
//! `TechnoClass::ReceiveDamage @ 0x00701900` calls virtual `+0xFC`
//! (`StartUncloaking(0) @ 0x00703850`) at `0x0070281D`. Two native conditions
//! keep receivers away from it, and these tests pin both negative halves:
//!
//! 1. Every defensive gate returns ABOVE the `uVar7 =
//!    ObjectClass__ReceiveDamage(this)` join — the `TypeImmune`
//!    (`type+0xC8C`) same-type/same-owner arm, `vt+0x160` (IronCurtain /
//!    ForceShield), `vt+0x1D4` (warping in), the `AffectsAllies=no`
//!    (`warhead+0x179`) allied arm, and the accepted Psychedelic arm.
//! 2. After the join, `Health == 0` overwrites the switch selector with 4
//!    (`0x00702035`) and the jump table at `0x00702D24` sends case 4 to the
//!    death handler at `0x00702050`, which returns without reaching
//!    `0x0070281D` — so a corpse never surfaces, whatever ObjectClass
//!    returned.
//!
//! `[DLPH] TypeImmune=yes` in `rulesmd.ini` and DLPH is one of the four stock
//! `Cloakable=yes` types, so a player's own Dolphins splashing each other is
//! the ordinary trigger for (1); a multi-record blast on an already-killed
//! Dolphin is the trigger for (2).

use super::*;
use crate::map::houses::HouseAllianceMap;
use crate::rules::ini_parser::IniFile;
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::test_interner;
use crate::sim::shield::ShieldState;

const TICK: u64 = 100;

fn dolphin_rules() -> RuleSet {
    dolphin_rules_with("")
}

fn phobos_dolphin_rules() -> RuleSet {
    dolphin_rules_with("Phobos=yes\n")
}

fn dolphin_rules_text(general_extra: &str) -> String {
    format!(
        "[General]\n{general_extra}CloakingStages=9\n\
         [AudioVisual]\nCloakSound=NavalUnitEmerge\n\
         [Warheads]\n0=SonicWH\n1=AllyBlindWH\n2=NoDecloakWH\n\
         [VehicleTypes]\n0=DLPH\n1=DEST\n\
         [DLPH]\nStrength=600\nArmor=none\nSpeed=4\nCloakable=yes\nCloakingSpeed=1\n\
         TypeImmune=yes\nPrimary=SonicZap\n\
         [DEST]\nStrength=600\nArmor=none\nSpeed=6\nPrimary=SonicZap\n\
         Secondary=AllyBlindZap\n\
         [SonicZap]\nDamage=40\nROF=20\nRange=8\nWarhead=SonicWH\n\
         [AllyBlindZap]\nDamage=40\nROF=20\nRange=8\nWarhead=AllyBlindWH\n\
         [SonicWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [NoDecloakWH]\nDecloakDamagedTargets=no\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [AllyBlindWH]\nAffectsAllies=no\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )
}

fn dolphin_rules_with(general_extra: &str) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&dolphin_rules_text(general_extra)))
        .expect("dolphin damage fixture")
}

/// The same scenario with a Phobos shield on the victim. The shield absorbs
/// the 40-point `SonicWH` hit completely.
fn shielded_dolphin_rules(general_extra: &str) -> RuleSet {
    let text = dolphin_rules_text(general_extra).replace(
        "[DLPH]\nStrength=600",
        "[DLPH]\nShieldType=TestShield\nStrength=600",
    ) + "[ShieldTypes]\n0=TestShield\n\
           [TestShield]\nStrength=100\nInitialStrength=100\n";
    RuleSet::from_ini(&IniFile::from_str(&text)).expect("shielded dolphin fixture")
}

fn insert_live(store: &mut EntityStore, entity: GameEntity) {
    let id = store.insert(entity);
    let status = store.status_mut_for_test(id).unwrap();
    status.lifecycle_mut_for_test().set_in_limbo_for_test(false);
    status.set_in_playfield_for_test(true);
}

/// Entity 1 is the attacker (`attacker_type`), entity 2 a fully cloaked DLPH
/// one cell east. Both belong to `attacker_owner` / `Soviet` respectively.
fn store(attacker_type: &str, attacker_owner: &str) -> EntityStore {
    let mut store = EntityStore::new();
    insert_live(
        &mut store,
        GameEntity::test_default(1, attacker_type, attacker_owner, 10, 10),
    );
    let mut victim = GameEntity::test_default(2, "DLPH", "Soviet", 11, 10);
    let mut cloak = CloakRuntime::new(0);
    cloak.establish_unlimbo_fully_cloaked();
    victim.install_cloak(Some(Box::new(cloak)));
    insert_live(&mut store, victim);
    store
}

fn store_with_shield(attacker_type: &str, attacker_owner: &str) -> EntityStore {
    let mut store = store(attacker_type, attacker_owner);
    let (_, victim_health) = store.get_mut_with_health(2).expect("victim");
    victim_health.set_for_test(600);
    store.set_shield_for_test(
        2,
        Some(Box::new(ShieldState::new(
            "TestShield".to_owned(),
            100,
            100,
        ))),
    );
    store
}

struct Landed {
    cloak_state: i32,
    sounds: Vec<SimSoundEvent>,
    victim_hp: i32,
}

/// One `commit_damage_events` transaction: entity 1 hits entity 2 for 40 with
/// `warhead`, at the ordinary area distance zero.
fn hit(
    entities: &mut EntityStore,
    rules: &RuleSet,
    warhead: &str,
    alliances: &HouseAllianceMap,
) -> Landed {
    hit_records(entities, rules, warhead, alliances, &[40])
}

/// One `commit_damage_events` transaction carrying `damages.len()` ordered
/// records against entity 2 — the same shape Apply_area_damage produces for a
/// multi-record blast, and the shape a `DeathWeapon` cascade produces when a
/// later record lands on a receiver an earlier one already drove to zero.
fn hit_records(
    entities: &mut EntityStore,
    rules: &RuleSet,
    warhead: &str,
    alliances: &HouseAllianceMap,
    damages: &[i32],
) -> Landed {
    let mut interner = test_interner();
    let soviet = interner.intern("Soviet");
    let allies = interner.intern("Americans");
    let warhead_ref = interner.intern(warhead);
    let attacker_owner = entities.get(1).map(|attacker| attacker.owner());

    let mut houses = [
        HouseState::new(soviet, 0, None, false, 0, 10),
        HouseState::new(allies, 1, None, false, 0, 10),
    ]
    .into_iter()
    .collect::<crate::sim::houses::Houses>();
    let mut occupancy = OccupancyGrid::new();
    let mut main_rng = SimRng::new(11);
    let mut scenario_rng = SimRng::new(13);
    let mut handled_deaths = Vec::new();
    let mut hooks = None;
    let mut collected: Vec<SimSoundEvent> = Vec::new();
    let mut sound_sink: Option<&mut Vec<SimSoundEvent>> = Some(&mut collected);

    let records: Vec<EntityDamageEvent> = damages
        .iter()
        .map(|damage| EntityDamageEvent::area(2, *damage, 0, 1, attacker_owner, warhead_ref))
        .collect();

    let _ = commit_damage_events(
        &records,
        entities,
        &mut occupancy,
        rules,
        &mut interner,
        &mut houses,
        alliances,
        &mut main_rng,
        &mut scenario_rng,
        &mut handled_deaths,
        None,
        None,
        None,
        TICK,
        &mut hooks,
        &mut sound_sink,
    );

    let (victim, victim_core) = entities
        .get_with_core(2)
        .expect("victim survives the fixture");
    Landed {
        cloak_state: victim.cloak().map_or(-1, |cloak| cloak.state()),
        sounds: collected,
        victim_hp: victim_core.health().current(),
    }
}

fn cloak_sounds(sounds: &[SimSoundEvent]) -> Vec<&SimSoundEvent> {
    sounds
        .iter()
        .filter(|sound| matches!(sound, SimSoundEvent::CloakSound { .. }))
        .collect()
}

/// The same rule with the death machinery out of the way: a receiver that is
/// already a corpse when the transaction opens. `receive_damage` returns
/// `reached_survivor_postlude: true` with `Unaffected` here (native does reach
/// the join — `ObjectClass::ReceiveDamage` returns 0), so only the post-join
/// health test at `0x00702031` keeps `+0xFC` away from it.
#[test]
fn a_hit_on_an_already_dead_cloaked_dolphin_never_reaches_the_uncloak() {
    let rules = dolphin_rules();
    let mut entities = store("DEST", "Americans");
    entities
        .health_mut_for_test(2)
        .expect("victim present")
        .set_for_test(0);
    let landed = hit(&mut entities, &rules, "SonicWH", &HouseAllianceMap::new());

    assert_eq!(landed.victim_hp, 0, "the kernel is skipped for a corpse");
    assert_eq!(
        landed.cloak_state, 2,
        "native takes the death branch, not the surviving tail"
    );
    assert!(
        cloak_sounds(&landed.sounds).is_empty(),
        "no CloakSound: {:?}",
        landed.sounds
    );
}

/// Phobos `TechnoClass_ReceiveDamage_Decloak @ 0x00702819`: the warhead's
/// `DecloakDamagedTargets` value replaces the retail unconditional
/// `StartUncloaking(0)`.
#[test]
fn phobos_decloak_damaged_targets_no_keeps_a_surviving_cloaked_victim_hidden() {
    let rules = phobos_dolphin_rules();
    let mut entities = store("DEST", "Americans");
    entities
        .health_mut_for_test(2)
        .expect("victim present")
        .set_for_test(600);

    let hidden = hit(
        &mut entities,
        &rules,
        "NoDecloakWH",
        &HouseAllianceMap::new(),
    );
    assert_eq!(hidden.victim_hp, 560);
    assert_eq!(hidden.cloak_state, 2, "the key suppresses StartUncloaking");
    assert!(
        cloak_sounds(&hidden.sounds).is_empty(),
        "no CloakSound: {:?}",
        hidden.sounds
    );

    let surfaced = hit(&mut entities, &rules, "SonicWH", &HouseAllianceMap::new());
    assert_eq!(
        surfaced.cloak_state, 3,
        "the default warhead still starts uncloaking"
    );
    assert_eq!(cloak_sounds(&surfaced.sounds).len(), 1);
}

/// A warhead that leaves the key unset reads `[General]
/// DecloakDamagedTargets=no`; the global key both opens the Phobos switch and
/// keeps the victim hidden.
#[test]
fn phobos_global_decloak_no_keeps_a_surviving_cloaked_victim_hidden() {
    let rules = dolphin_rules_with("DecloakDamagedTargets=no\n");
    let mut entities = store("DEST", "Americans");
    entities
        .health_mut_for_test(2)
        .expect("victim present")
        .set_for_test(600);

    let hidden = hit(&mut entities, &rules, "SonicWH", &HouseAllianceMap::new());
    assert_eq!(hidden.victim_hp, 560);
    assert_eq!(hidden.cloak_state, 2, "the global key suppresses the call");
    assert!(
        cloak_sounds(&hidden.sounds).is_empty(),
        "no CloakSound: {:?}",
        hidden.sounds
    );
}

/// `[General] Phobos=no` is the data master switch: it keeps the Phobos key's
/// value out of the native slot, so retail's unconditional uncloak remains.
#[test]
fn stock_damage_still_uncloaks_against_a_phobos_no_warhead() {
    let rules = dolphin_rules_with("Phobos=no\n");
    let mut entities = store("DEST", "Americans");
    entities
        .health_mut_for_test(2)
        .expect("victim present")
        .set_for_test(600);

    let surfaced = hit(
        &mut entities,
        &rules,
        "NoDecloakWH",
        &HouseAllianceMap::new(),
    );
    assert_eq!(
        surfaced.cloak_state, 3,
        "the switch-off game keeps the native uncloak"
    );
    assert_eq!(cloak_sounds(&surfaced.sounds).len(), 1);
}

/// A shield-absorbed hit still surfaces the owner through
/// `ShieldClass::ReceiveDamage`. Ares skips the later native uncloak for the
/// fully absorbed `Unaffected` hit, so only the shield path can transition.
#[test]
fn phobos_shield_absorbed_hit_uncloaks_when_ares_skips_the_native_call() {
    let rules = shielded_dolphin_rules("Phobos=yes\nAres=yes\n");
    let mut entities = store_with_shield("DEST", "Americans");

    let surfaced = hit(&mut entities, &rules, "SonicWH", &HouseAllianceMap::new());
    assert_eq!(surfaced.victim_hp, 600, "the shield absorbs the whole hit");
    assert_eq!(
        surfaced.cloak_state, 3,
        "the shield path starts the uncloak"
    );
    assert_eq!(cloak_sounds(&surfaced.sounds).len(), 1);
}

/// The shield path reads the same per-warhead value: an absorbed hit with
/// `DecloakDamagedTargets=no` leaves the owner cloaked even when Ares skips
/// the native call.
#[test]
fn phobos_shield_absorbed_no_warhead_stays_hidden() {
    let rules = shielded_dolphin_rules("Phobos=yes\nAres=yes\n");
    let mut entities = store_with_shield("DEST", "Americans");

    let hidden = hit(
        &mut entities,
        &rules,
        "NoDecloakWH",
        &HouseAllianceMap::new(),
    );
    assert_eq!(hidden.victim_hp, 600, "the shield absorbs the whole hit");
    assert_eq!(hidden.cloak_state, 2, "the shield key suppresses the call");
    assert!(
        cloak_sounds(&hidden.sounds).is_empty(),
        "no CloakSound: {:?}",
        hidden.sounds
    );
}

//! Focused regression tests for the Phobos transport/passenger keys:
//! `Passengers.SyncOwner*`, `OpenTopped.*` / `OpenTransport.*`, shared ammo
//! and `ReloadInTransport`.

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon::weapon_range;
use crate::sim::house_state::HouseState;
use crate::sim::passenger::{
    BoardingArm, DepartureFailure, DepartureRoute, board_passenger, depart_cargo_head,
    depart_cargo_head_at_for_test,
};
use crate::sim::transport_reloaders::start_reloading_ammo_with_shared;
use crate::sim::world::entry_test_fixture::fixture_with_rules;
use crate::sim::world::{FrameEffects, Simulation};

const TRANSPORT_RULES: &str = r#"
[Countries]
0=Americans
1=Russians
[Sides]
GDI=Americans
Nod=Russians
[Americans]
Side=GDI
[Russians]
Side=Nod
[InfantryTypes]
2=GI
3=AUX
4=GI_MULT
5=GI_OTW
6=GI_NF
7=GI_DRAIN
[VehicleTypes]
0=APC
1=APC_NOR
2=APC_IGNORE
3=APC_MULT
4=TANK
5=TANK_NO_MF
6=DRAINEE
7=APC_DECLOAK
8=TANK_WEB
[Weapons]
0=CARBINE
1=LONGGUN
2=MIDGUN
3=SHORTGUN
4=DRAIN
5=WEBGUN
[Warheads]
2=WEBHEAD
[CARBINE]
Damage=10
ROF=20
Range=4
Warhead=SA
[LONGGUN]
Damage=10
ROF=20
Range=8
Warhead=SA
[MIDGUN]
Damage=10
ROF=20
Range=6
Warhead=SA
[SHORTGUN]
Damage=10
ROF=20
Range=2
FireInTransport=no
Warhead=SA
[DRAIN]
Damage=10
ROF=20
Range=6
DrainWeapon=yes
Warhead=SA
[WEBGUN]
Damage=10
ROF=20
Range=4
Warhead=WEBHEAD
[WEBHEAD]
Webby=yes
WebDuration=100
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[GI]
Strength=125
Armor=none
Speed=4
Size=1
Primary=CARBINE
Ammo=5
Reload=100
EmptyReload=100
Ammo.Shared=yes
Ammo.Shared.Group=1
ReloadInTransport=yes
[AUX]
Strength=100
Armor=none
Speed=4
Size=1
Primary=CARBINE
Ammo=5
Reload=100
EmptyReload=100
Ammo.Shared=yes
Ammo.Shared.Group=2
[APC]
Strength=500
Armor=heavy
Speed=6
Size=3
Passengers=2
SizeLimit=2
OpenTopped=yes
Primary=LONGGUN
Ammo=5
Reload=100
EmptyReload=100
Ammo.Shared=yes
Ammo.Shared.Group=1
Passengers.SyncOwner=yes
Passengers.SyncOwner.RevertOnExit=yes
OpenTopped.IgnoreRangefinding=no
[APC_DECLOAK]
Strength=500
Armor=heavy
Speed=6
Size=3
Passengers=2
SizeLimit=2
OpenTopped=yes
Cloakable=yes
CloakingSpeed=1
OpenTopped.DecloakToFire=yes
Primary=LONGGUN
[APC_NOR]
Strength=500
Armor=heavy
Speed=6
Size=3
Passengers=2
SizeLimit=2
OpenTopped=yes
Ammo.Shared=no
Passengers.SyncOwner=yes
Passengers.SyncOwner.RevertOnExit=no
[APC_IGNORE]
Strength=500
Armor=heavy
Speed=6
Size=3
Passengers=2
SizeLimit=2
OpenTopped=yes
Primary=LONGGUN
OpenTopped.IgnoreRangefinding=yes
[APC_MULT]
Strength=500
Armor=heavy
Speed=6
Size=3
Passengers=2
SizeLimit=2
OpenTopped=yes
Primary=LONGGUN
OpenTopped.DamageMultiplier=2.0
[GI_MULT]
Strength=125
Armor=none
Speed=4
Size=1
Primary=CARBINE
Ammo=5
Reload=100
EmptyReload=100
OpenTransport.DamageMultiplier=1.5
[GI_OTW]
Strength=125
Armor=none
Speed=4
Size=1
Primary=CARBINE
Secondary=DRAIN
OpenTransportWeapon=1
Ammo=5
Reload=100
EmptyReload=100
[GI_NF]
Strength=125
Armor=none
Speed=4
Size=1
Primary=SHORTGUN
Ammo=5
Reload=100
EmptyReload=100
[GI_DRAIN]
Strength=125
Armor=none
Speed=4
Size=1
Primary=CARBINE
Secondary=DRAIN
Ammo=5
Reload=100
EmptyReload=100
[TANK]
Strength=200
Armor=heavy
Speed=6
Size=2
Primary=CARBINE
Ammo=5
Reload=100
EmptyReload=100
ReloadInTransport=yes
MobileFire=yes
[TANK_NO_MF]
Strength=200
Armor=heavy
Speed=6
Size=2
Primary=CARBINE
Ammo=5
Reload=100
EmptyReload=100
ReloadInTransport=yes
MobileFire=no
[TANK_WEB]
Strength=200
Armor=heavy
Speed=6
Size=2
Primary=WEBGUN
Secondary=WEBGUN
Ammo=5
Reload=100
EmptyReload=100
ReloadInTransport=yes
[DRAINEE]
Strength=100
Armor=heavy
Speed=0
Size=2
Drainable=yes
[BuildingTypes]
0=HOSP
[HOSP]
Strength=500
Passengers=2
Passengers.SyncOwner=yes
Passengers.SyncOwner.RevertOnExit=yes
"#;

fn scene(extra: &str) -> (Simulation, RuleSet, OverlayTypeRegistry) {
    let text = format!("{TRANSPORT_RULES}\n{extra}");
    let (mut sim, rules, overlays) = fixture_with_rules(&text);
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, side, None, false, 0, 10));
    }
    (sim, rules, overlays)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, x: u16, y: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, x, y, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn board(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlays: &OverlayTypeRegistry,
    passenger: u64,
    transport: u64,
) -> bool {
    board_with_arm(
        sim,
        rules,
        overlays,
        passenger,
        transport,
        BoardingArm::InfantryTransport,
    )
}

fn board_with_arm(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlays: &OverlayTypeRegistry,
    passenger: u64,
    transport: u64,
    arm: BoardingArm,
) -> bool {
    board_passenger(
        sim,
        rules,
        passenger,
        transport,
        arm,
        Some(overlays),
        &mut FrameEffects::default(),
    )
}

fn owner_id(sim: &mut Simulation, name: &str) -> crate::sim::intern::InternedId {
    sim.interner.intern(name)
}

fn ammo_of(sim: &Simulation, id: u64) -> i32 {
    sim.substrate
        .entities
        .get(id)
        .unwrap()
        .ammo()
        .unwrap()
        .current()
}

fn set_ammo(sim: &mut Simulation, id: u64, current: i32) {
    let entity = sim.substrate.entities.get_mut(id).unwrap();
    let ammo = entity.ammo_mut().unwrap();
    ammo.add(current - ammo.current());
}

#[test]
fn sync_owner_follows_transport_owner_and_reverts_on_exit() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));

    let americans = owner_id(&mut sim, "Americans");
    let russians = owner_id(&mut sim, "Russians");
    assert_eq!(
        sim.substrate.entities.get(passenger).unwrap().owner(),
        americans
    );

    sim.change_owner_with_rules(
        transport,
        russians,
        &rules,
        Some(&overlays),
        &mut FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate.entities.get(transport).unwrap().owner(),
        russians
    );
    assert_eq!(
        sim.substrate.entities.get(passenger).unwrap().owner(),
        russians,
        "a SyncOwner transport carries its passenger's owner"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(passenger)
            .unwrap()
            .seldom
            .original_passenger_owner,
        Some(americans),
        "the original owner is saved for RevertOnExit"
    );

    depart_cargo_head_at_for_test(
        &mut sim,
        &rules,
        transport,
        DepartureRoute::Vehicle,
        16,
        15,
        0,
    )
    .expect("passenger exits");
    assert_eq!(
        sim.substrate.entities.get(passenger).unwrap().owner(),
        americans,
        "RevertOnExit restores the original owner"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(passenger)
            .unwrap()
            .seldom
            .original_passenger_owner,
        Some(americans),
        "the original owner remains stored as Phobos leaves it"
    );
}

#[test]
fn sync_owner_without_revert_keeps_the_new_owner_on_exit() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC_NOR", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));

    let russians = owner_id(&mut sim, "Russians");
    sim.change_owner_with_rules(
        transport,
        russians,
        &rules,
        Some(&overlays),
        &mut FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate.entities.get(passenger).unwrap().owner(),
        russians
    );
    depart_cargo_head_at_for_test(
        &mut sim,
        &rules,
        transport,
        DepartureRoute::Vehicle,
        16,
        15,
        0,
    )
    .expect("passenger exits");
    assert_eq!(
        sim.substrate.entities.get(passenger).unwrap().owner(),
        russians,
        "RevertOnExit=no leaves the synchronized owner in place"
    );
}

#[test]
fn open_topped_ignore_rangefinding_uses_the_transport_range() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    let transport_entity = sim.substrate.entities.get(transport).unwrap();
    let transport_obj = rules.object("APC").unwrap();
    let range = weapon_range(
        transport_entity,
        transport_obj,
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(
        range,
        4 * 256,
        "default OpenTopped range finding is capped by the passenger weapon"
    );

    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC_IGNORE", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    let transport_entity = sim.substrate.entities.get(transport).unwrap();
    let transport_obj = rules.object("APC_IGNORE").unwrap();
    let range = weapon_range(
        transport_entity,
        transport_obj,
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(
        range,
        8 * 256,
        "OpenTopped.IgnoreRangefinding=yes keeps the transport's own range"
    );
}

#[test]
fn shared_ammo_transfers_one_round_per_matching_group_passenger() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let matching = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    let other_group = spawn(&mut sim, &rules, "AUX", "Americans", 17, 15);
    assert!(board(&mut sim, &rules, &overlays, matching, transport));
    assert!(board(&mut sim, &rules, &overlays, other_group, transport));

    set_ammo(&mut sim, transport, 4);
    set_ammo(&mut sim, matching, 3);
    set_ammo(&mut sim, other_group, 3);
    start_reloading_ammo_with_shared(
        &mut sim.substrate.entities,
        &sim.interner,
        &rules,
        transport,
        0,
    );
    assert_eq!(
        ammo_of(&sim, transport),
        3,
        "one round leaves the transport"
    );
    assert_eq!(
        ammo_of(&sim, matching),
        4,
        "the matching Ammo.Shared.Group passenger receives one round"
    );
    assert_eq!(
        ammo_of(&sim, other_group),
        3,
        "a different Ammo.Shared.Group does not share ammo"
    );

    set_ammo(&mut sim, transport, 4);
    set_ammo(&mut sim, matching, 5);
    start_reloading_ammo_with_shared(
        &mut sim.substrate.entities,
        &sim.interner,
        &rules,
        transport,
        0,
    );
    assert_eq!(ammo_of(&sim, transport), 4, "full passengers take nothing");
    assert_eq!(ammo_of(&sim, matching), 5);
}

#[test]
fn shared_ammo_skips_a_passenger_without_an_ammo_component() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));

    set_ammo(&mut sim, transport, 4);
    sim.substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .clear_ammo_for_test();
    start_reloading_ammo_with_shared(
        &mut sim.substrate.entities,
        &sim.interner,
        &rules,
        transport,
        0,
    );
    assert_eq!(
        ammo_of(&sim, transport),
        4,
        "a passenger without an ammo component must not debit the transport"
    );
}

#[test]
fn open_topped_passenger_silently_decloaks_transport_before_webbed_target_drop() {
    let (mut sim, rules, overlays) = scene("[AudioVisual]\nCloakSound=NavalUnitEmerge");
    let transport = spawn(&mut sim, &rules, "APC_DECLOAK", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "TANK_WEB", "Americans", 16, 15);
    assert!(board_with_arm(
        &mut sim,
        &rules,
        &overlays,
        passenger,
        transport,
        BoardingArm::UnitTransport
    ));
    {
        let p = sim.substrate.entities.get(passenger).unwrap();
        assert!(
            p.passenger_role().in_open_transport(),
            "passenger is a rider"
        );
        assert_eq!(p.passenger_role().transporter(), Some(transport));
        let transport_obj = sim
            .object_type(
                sim.substrate.entities.get(transport).unwrap().type_ref(),
                &rules,
            )
            .unwrap();
        assert_eq!(transport_obj.open_topped_decloak_to_fire(), Some(true));
    }

    let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
    cloak.establish_unlimbo_fully_cloaked();
    sim.substrate
        .entities
        .get_mut(transport)
        .unwrap()
        .install_cloak(Some(Box::new(cloak)));
    let target = spawn(&mut sim, &rules, "GI", "Russians", 18, 15);
    sim.substrate
        .entities
        .get_mut(target)
        .unwrap()
        .renew_web(0, 100);
    sim.substrate
        .entities
        .attack_target_mut_for_test(passenger)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target)));
    sim.substrate
        .entities
        .body_facing_mut_for_test(passenger)
        .unwrap()
        .hold(0x4000, 0);
    if let Some(barrel) = sim
        .substrate
        .entities
        .get_mut(passenger)
        .unwrap()
        .barrel_facing
        .as_mut()
    {
        barrel.hold(0x4000, 0);
    }
    assert!(
        crate::sim::combat::world_fire::unit_fire_visit_admitted(
            &sim.substrate.entities,
            passenger
        ),
        "unit fire visit admitted"
    );
    assert!(
        sim.substrate
            .entities
            .attack_target(passenger)
            .unwrap()
            .target()
            .is_some(),
        "passenger holds a target"
    );
    assert!(rules.weapon("WEBGUN").is_some());
    assert!(rules.warhead("WEBHEAD").unwrap().webby().is_some());
    let mut effects = FrameEffects::default();
    let _ = sim.commit_fire_visit(
        crate::sim::combat::world_fire::FireVisit::UnitTarget(passenger),
        &rules,
        Some(&overlays),
        &mut effects,
    );

    assert_eq!(
        sim.substrate
            .entities
            .get(transport)
            .unwrap()
            .cloak()
            .unwrap()
            .state(),
        3,
        "Phobos 0x6FCD1D calls Transporter->Uncloak(true) before webbed-target dropping"
    );
    assert!(
        !sim.sound_events
            .iter()
            .any(|event| matches!(event, crate::sim::world::SimSoundEvent::CloakSound { .. })),
        "Uncloak(true) suppresses the configured CloakSound"
    );
}

#[test]
fn reload_in_transport_registers_lists_reloads_and_removes_on_exit() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    let aux = spawn(&mut sim, &rules, "AUX", "Americans", 17, 15);
    assert_eq!(sim.transport_reloaders.ids(), &[] as &[u64]);

    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    assert_eq!(
        sim.transport_reloaders.ids(),
        &[passenger],
        "ReloadInTransport=yes with Ammo>0 registers on boarding"
    );
    assert!(board(&mut sim, &rules, &overlays, aux, transport));
    assert_eq!(
        sim.transport_reloaders.ids(),
        &[passenger],
        "a passenger without ReloadInTransport is not registered"
    );

    set_ammo(&mut sim, passenger, 2);
    set_ammo(&mut sim, aux, 2);
    sim.update_transport_reloaders(&rules);
    assert_eq!(
        ammo_of(&sim, passenger),
        3,
        "the in-logic transport reloads its registered passenger"
    );
    assert_eq!(
        ammo_of(&sim, aux),
        2,
        "an unregistered passenger does not reload in the transport"
    );

    // The cargo head is the last passenger boarded (AUX); unloading it
    // must not remove GI's reloader entry.
    depart_cargo_head_at_for_test(
        &mut sim,
        &rules,
        transport,
        DepartureRoute::Vehicle,
        16,
        15,
        0,
    )
    .expect("AUX exits");
    assert!(
        sim.transport_reloaders.ids().contains(&passenger),
        "unloading another passenger leaves GI's reloader entry"
    );
    depart_cargo_head_at_for_test(
        &mut sim,
        &rules,
        transport,
        DepartureRoute::Vehicle,
        17,
        15,
        0,
    )
    .expect("GI exits");
    assert!(
        !sim.transport_reloaders.ids().contains(&passenger),
        "leaving the transport removes the reloader entry"
    );
    set_ammo(&mut sim, passenger, 1);
    sim.update_transport_reloaders(&rules);
    assert_eq!(
        ammo_of(&sim, passenger),
        1,
        "the removed passenger no longer reloads from the transport update"
    );
}

#[test]
fn failed_departure_retry_does_not_restore_the_transport_reloader() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    assert_eq!(sim.transport_reloaders.ids(), &[passenger]);

    let mut effects = FrameEffects::default();
    let result = depart_cargo_head(
        &mut sim,
        &rules,
        transport,
        DepartureRoute::Vehicle,
        |_, _, _| Err(DepartureFailure::Placement),
        &mut effects,
    );
    assert_eq!(result, Err(DepartureFailure::Placement));
    assert_eq!(
        sim.substrate
            .entities
            .get(transport)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .passengers()
            .to_vec(),
        vec![passenger],
        "a failed exit reattaches the passenger through CargoClass::AddPassenger 0x4733A0"
    );
    assert!(
        sim.transport_reloaders.ids().is_empty(),
        "the 0x4733A0 retry bypasses the EnterTransport hook at 0x71067B"
    );
    set_ammo(&mut sim, passenger, 2);
    sim.update_transport_reloaders(&rules);
    assert_eq!(
        ammo_of(&sim, passenger),
        2,
        "a failed-exit passenger stays out of the transport reload list"
    );
}

#[test]
fn sync_owner_reverts_passengers_in_the_dying_cargo_hook() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));

    let americans = owner_id(&mut sim, "Americans");
    let russians = owner_id(&mut sim, "Russians");
    sim.change_owner_with_rules(
        transport,
        russians,
        &rules,
        Some(&overlays),
        &mut FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate.entities.get(passenger).unwrap().owner(),
        russians
    );

    // `UnitClass::ReceiveDamage` hook 0x737F80 runs this before passengers
    // escape or a survivor hook sees their owner.
    sim.revert_sync_owner_passengers(
        transport,
        &rules,
        Some(&overlays),
        &mut FrameEffects::default(),
    );
    assert_eq!(
        sim.substrate.entities.get(passenger).unwrap().owner(),
        americans,
        "the dying-cargo hook restores the saved owner"
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(passenger)
            .unwrap()
            .seldom
            .original_passenger_owner,
        Some(americans),
        "the hook does not clear the saved owner"
    );
}

fn open_topped_fireat_damage(
    sim: &Simulation,
    rules: &RuleSet,
    firer: u64,
    kind: &str,
    weapon: &str,
    target: u64,
) -> i32 {
    let snap = crate::sim::combat::build_attacker_snapshot(
        sim.substrate.entities.get(firer).unwrap(),
        sim.substrate.entities.body_facing(firer).unwrap(),
        sim.substrate.entities.mission(firer).unwrap(),
        crate::sim::combat::TargetKind::Entity(target),
        None,
    );
    crate::sim::combat::world_fire::fireat_damage(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        rules,
        &snap,
        rules.object(kind).unwrap(),
        rules.weapon(weapon).unwrap(),
        false,
    )
}

#[test]
fn open_topped_damage_and_range_options_stay_stock_when_phobos_is_off() {
    let stock = "[General]\nPhobos=no";
    let (mut sim, rules, overlays) = scene(stock);
    assert!(!rules.phobos());
    let transport = spawn(&mut sim, &rules, "APC_MULT", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI_MULT", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    assert_eq!(
        open_topped_fireat_damage(&sim, &rules, passenger, "GI_MULT", "CARBINE", transport),
        10,
        "Phobos=no ignores the type OpenTopped/OpenTransport damage multipliers"
    );

    let (mut sim, rules, overlays) = scene("");
    assert!(rules.phobos());
    let transport = spawn(&mut sim, &rules, "APC_MULT", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI_MULT", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    assert_eq!(
        open_topped_fireat_damage(&sim, &rules, passenger, "GI_MULT", "CARBINE", transport),
        30,
        "Phobos FireAt multiplies transport 2.0 * passenger 1.5"
    );

    let (mut sim, rules, overlays) = scene(stock);
    let transport = spawn(&mut sim, &rules, "APC_IGNORE", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    let range = weapon_range(
        sim.substrate.entities.get(transport).unwrap(),
        rules.object("APC_IGNORE").unwrap(),
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(
        range,
        4 * 256,
        "Phobos=no ignores OpenTopped.IgnoreRangefinding and keeps stock cargo range"
    );
}

#[test]
fn phobos_open_topped_weapon_range_uses_cargo_selection_and_fire_in_transport() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI_NF", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    let range = weapon_range(
        sim.substrate.entities.get(transport).unwrap(),
        rules.object("APC").unwrap(),
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(
        range,
        8 * 256,
        "a FireInTransport=no passenger weapon does not cap Phobos GetWeaponRange"
    );
    let (mut sim, rules, overlays) = scene("[General]\nPhobos=no");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI_NF", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    let range = weapon_range(
        sim.substrate.entities.get(transport).unwrap(),
        rules.object("APC").unwrap(),
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(
        range,
        2 * 256,
        "stock GetWeaponRange keeps the passenger's current weapon without the filter"
    );

    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI_OTW", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    let range = weapon_range(
        sim.substrate.entities.get(transport).unwrap(),
        rules.object("APC").unwrap(),
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(
        range,
        6 * 256,
        "OpenTransportWeapon=1 selects the passenger's secondary weapon"
    );

    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI_DRAIN", "Americans", 16, 15);
    assert!(board(&mut sim, &rules, &overlays, passenger, transport));
    let target = spawn(&mut sim, &rules, "DRAINEE", "Russians", 18, 15);
    sim.substrate
        .entities
        .attack_target_mut_for_test(transport)
        .unwrap()
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(target)));
    let range = weapon_range(
        sim.substrate.entities.get(transport).unwrap(),
        rules.object("APC").unwrap(),
        0,
        &sim.substrate.entities,
        &rules,
        &sim.interner,
    );
    assert_eq!(
        range,
        6 * 256,
        "OpenTransportWeapon=-1 selects against the transport's target"
    );
}

#[test]
fn unit_transport_reloaders_use_the_unit_reload_path() {
    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let tank = spawn(&mut sim, &rules, "TANK", "Americans", 16, 15);
    assert!(board_with_arm(
        &mut sim,
        &rules,
        &overlays,
        tank,
        transport,
        BoardingArm::UnitTransport
    ));
    assert_eq!(sim.transport_reloaders.ids(), &[tank]);
    set_ammo(&mut sim, tank, 2);
    sim.update_transport_reloaders(&rules);
    assert_eq!(
        ammo_of(&sim, tank),
        3,
        "a unit reloader reloads through UnitClass::Reload (MobileFire=yes)"
    );

    let (mut sim, rules, overlays) = scene("");
    let transport = spawn(&mut sim, &rules, "APC", "Americans", 15, 15);
    let tank = spawn(&mut sim, &rules, "TANK_NO_MF", "Americans", 16, 15);
    assert!(board_with_arm(
        &mut sim,
        &rules,
        &overlays,
        tank,
        transport,
        BoardingArm::UnitTransport
    ));
    let now = sim.session.binary_frame() as i32;
    set_ammo(&mut sim, tank, 2);
    {
        let entity = sim.substrate.entities.get_mut(tank).unwrap();
        entity.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
        let locomotor = entity.locomotor.as_mut().expect("unit locomotor");
        assert!(locomotor.ensure_installed_track_state());
        assert!(locomotor.store_track_destination(
            crate::sim::movement::track_process::TrackFamily::Drive,
            Some(crate::sim::components::DriveCoord {
                x: 20 * 256,
                y: 15 * 256,
                z: 0,
            }),
        ));
        entity.start_reloading_ammo(rules.object("TANK_NO_MF").unwrap(), now);
    }
    assert_eq!(
        crate::sim::movement::motion_query::is_moving(sim.substrate.entities.get(tank).unwrap()),
        Some(true)
    );
    sim.update_transport_reloaders(&rules);
    assert_eq!(ammo_of(&sim, tank), 2);
    assert_eq!(
        sim.substrate
            .entities
            .get(tank)
            .unwrap()
            .ammo_reload_timer()
            .remaining(now),
        101,
        "UnitClass::Reload re-anchors a moving MobileFire=no reload clock by one frame"
    );
}

#[test]
fn building_departure_does_not_run_the_foot_transport_hook() {
    let (mut sim, rules, overlays) = scene("");
    let hospital = spawn(&mut sim, &rules, "HOSP", "Americans", 15, 15);
    let passenger = spawn(&mut sim, &rules, "GI", "Americans", 16, 15);
    assert!(board_with_arm(
        &mut sim,
        &rules,
        &overlays,
        passenger,
        hospital,
        BoardingArm::InfantryBuilding,
    ));
    let americans = owner_id(&mut sim, "Americans");
    let russians = owner_id(&mut sim, "Russians");
    {
        let entity = sim.substrate.entities.get_mut(passenger).unwrap();
        entity.set_owner_for_test(russians);
        entity.seldom.original_passenger_owner = Some(americans);
    }
    sim.transport_reloaders.register(passenger);
    let mut effects = FrameEffects::default();
    depart_cargo_head(
        &mut sim,
        &rules,
        hospital,
        DepartureRoute::Hospital,
        |_, _, _| Ok(()),
        &mut effects,
    )
    .expect("hospital releases the passenger");
    assert_eq!(
        sim.substrate.entities.get(passenger).unwrap().owner(),
        russians,
        "FootClass_LeaveTransport 0x4DE722 is not a building cargo path"
    );
    assert_eq!(
        sim.transport_reloaders.ids(),
        &[passenger],
        "the building departure does not erase a foot-carrier reloader entry"
    );
}

//! Damage retaliation: ShouldRetaliate gates, the receiver-synchronous
//! retaliation order, grudges and the managers that block it.

use super::*;
use crate::sim::anim_class::present_effect_anims;
use crate::sim::game_entity::GameEntityFixtures;

/// One hit from `source` (an unarmed tank `source_cells` west of the victim)
/// on a VICTIM tank, through the production receiver. Returns whether the
/// victim turned on the source (`ShouldRetaliate 0x007087C0`, then
/// `ReceiveDamage`'s reach gate `0x00702A58..0x00702B2F`).
struct RetaliationCase {
    human: bool,
    mission: MissionType,
    source_cells: u16,
    /// The source's lepton offset inside its cell (128 is the centre).
    source_sub_x: i32,
    /// The source's health, of Strength=200.
    source_health: i32,
    range_cells: &'static str,
    sight: i32,
    damage: i32,
    verses: &'static str,
    player_return_fire: bool,
    /// The source rides an open-topped transport (id 3, type SOURCE) in its
    /// cell; the victim must then turn on whichever of the two the hook
    /// under test names.
    rider: bool,
}

impl Default for RetaliationCase {
    fn default() -> Self {
        Self {
            human: true,
            mission: MissionType::Guard,
            source_cells: 2,
            source_sub_x: 128,
            source_health: 200,
            range_cells: "8",
            sight: 8,
            damage: 1,
            verses: "100%",
            player_return_fire: false,
            rider: false,
        }
    }
}

fn retaliates(case: RetaliationCase) -> bool {
    let ini = IniFile::from_str(&format!(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=SOURCE\n1=VICTIM\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=IncomingWH\n1=ReturnWH\n\
         [General]\nFixtureOnly=1\n\
         [CombatDamage]\nPlayerReturnFire={}\n\
         [SOURCE]\nStrength=200\nArmor=heavy\n\
         [VICTIM]\nStrength=100\nArmor=heavy\nSpeed=6\nSight={}\nPrimary=ReturnGun\nCanRetaliate=yes\n\
         [ReturnGun]\nDamage={}\nROF=50\nRange={}\nWarhead=ReturnWH\n\
         [IncomingWH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [ReturnWH]\nCellSpread=0\nVerses={v},{v},{v},{v},{v},{v},{v},{v},{v},{v},{v}\n",
        if case.player_return_fire { "yes" } else { "no" },
        case.sight,
        case.damage,
        case.range_cells,
        v = case.verses,
    ));
    let rules = RuleSet::from_ini(&ini).expect("retaliation gate fixture");
    let mut interner = test_interner();
    let source_owner = interner.intern("SourceHouse");
    let victim_owner = interner.intern("VictimHouse");
    let incoming_wh = interner.intern("IncomingWH");
    let incoming_weapon = interner.intern("IncomingGun");
    let (source_rx, victim_rx) = (20 - case.source_cells, 20);

    let mut entities = EntityStore::new();
    let mut source = make_entity(1, "SOURCE", source_rx, 5, case.source_health);
    source.set_owner_for_test(source_owner);
    source.set_type_ref_for_test(interner.intern("SOURCE"));
    source
        .position
        .set_sub_x_for_test(crate::util::fixed_math::SimFixed::from_num(
            case.source_sub_x,
        ));
    if case.rider {
        source.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::boarded_for_test(
            3, true,
        ));
        let mut transport = make_entity(3, "SOURCE", source_rx, 5, case.source_health);
        transport.set_owner_for_test(source_owner);
        transport.set_type_ref_for_test(interner.intern("SOURCE"));
        insert_marked(&mut entities, transport);
    }
    insert_marked(&mut entities, source);
    let mut victim = make_entity(2, "VICTIM", victim_rx, 5, 100);
    victim.set_owner_for_test(victim_owner);
    victim.set_type_ref_for_test(interner.intern("VICTIM"));
    set_mission(
        victim.hot.mission_mut_for_test(),
        case.mission,
        MissionId::NONE,
    );
    insert_marked(&mut entities, victim);
    entities
        .body_facing_mut_for_test(2)
        .unwrap()
        .snap(0xC000, 0);

    let mut occupancy = OccupancyGrid::new();
    for (id, rx) in [(1, source_rx), (2, victim_rx)] {
        occupancy.add(
            rx,
            5,
            id,
            crate::sim::movement::locomotor::MovementLayer::Ground,
            None,
            crate::sim::occupancy::CellListInsertion::PrependNonBuilding,
        );
    }
    let detonation = ProjectileDetonation {
        projectile_id: 77,
        source_id: 1,
        target: ProjectileTarget::Entity(2),
        impact: ProjectileCoord::new(i32::from(victim_rx) * 256 + 128, 5 * 256 + 128, 0),
        payload: payload_from_weapon(10, incoming_wh, incoming_weapon, &rules, &mut interner),
        reason: ProjectileDetonationReason::ReachedTarget,
    };
    let mut houses = crate::sim::houses::Houses::default();
    houses.register(HouseState::new(victim_owner, 0, None, case.human, 0, 10));
    houses.register(HouseState::new(source_owner, 1, None, false, 0, 10));
    tick_detonations(
        &mut entities,
        &mut occupancy,
        &rules,
        &mut interner,
        &mut houses,
        &HouseAllianceMap::new(),
        0,
        &[2],
        &[detonation],
        &mut SimRng::new(11),
        &mut SimRng::new(13),
    );
    let source = if case.rider { 3 } else { 1 };
    entities
        .attack_target_of(2)
        .is_some_and(|attack| attack == TargetKind::Entity(source))
}

/// Ares 3.0 TechnoClass_ReceiveDamage_OpenTopped (1004AD10, hook 0x702A38):
/// a hit from a rider of an open-topped transport makes the victim
/// retaliate against the transport.
#[test]
fn ares_retaliation_turns_on_an_open_topped_riders_transport() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    assert!(retaliates(RetaliationCase {
        rider: true,
        ..Default::default()
    }));
}

const GATE_SOURCE: u64 = 1;
const GATE_VICTIM: u64 = 2;

/// A world for [`combat_targeting::should_retaliate`] alone: `source_type`
/// (house Source, a computer) two cells west of `victim_type` (house Victim,
/// on Guard).
fn retaliation_gate_world(
    victim_type: &str,
    victim_category: EntityCategory,
    source_type: &str,
    source_category: EntityCategory,
    human: bool,
) -> (crate::sim::world::Simulation, RuleSet) {
    retaliation_gate_world_with(
        "",
        victim_type,
        victim_category,
        source_type,
        source_category,
        human,
    )
}

/// [`retaliation_gate_world`] with `general` (whole `Key=value` lines)
/// added to the rules' `[General]`.
fn retaliation_gate_world_with(
    general: &str,
    victim_type: &str,
    victim_category: EntityCategory,
    source_type: &str,
    source_category: EntityCategory,
    human: bool,
) -> (crate::sim::world::Simulation, RuleSet) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n0=C4GUY\n1=E1\n\
         [VehicleTypes]\n0=SOURCE\n1=VICTIM\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=SRCBLDG\n1=EMPBLDG\n2=CAGAS\n\
         [Warheads]\n0=ReturnWH\n\
         [General]\nFixtureOnly=1\n{general}\
         [SOURCE]\nStrength=200\nArmor=heavy\n\
         [SRCBLDG]\nStrength=200\nArmor=concrete\n\
         [VICTIM]\nStrength=100\nArmor=heavy\nSpeed=6\nSight=8\nPrimary=ReturnGun\n\
         [C4GUY]\nStrength=100\nArmor=none\nSpeed=4\nSight=8\nPrimary=ReturnGun\nC4=yes\n\
         [E1]\nStrength=125\nArmor=flak\nSpeed=4\nPrimary=ReturnGun\nOccupyWeapon=ReturnGun\n\
         [EMPBLDG]\nStrength=100\nArmor=concrete\nPrimary=ReturnGun\nEMPulseCannon=yes\n\
         [CAGAS]\nStrength=800\nArmor=wood\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=5\n\
         [ReturnGun]\nDamage=1\nROF=50\nRange=8\nWarhead=ReturnWH\n\
         [ReturnWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    )))
    .expect("retaliation gate fixture");
    let mut sim = crate::sim::world::Simulation::new();
    let victim_owner = sim.interner.intern("Victim");
    let source_owner = sim.interner.intern("Source");
    sim.houses
        .register(HouseState::new(victim_owner, 0, None, human, 0, 10));
    sim.houses
        .register(HouseState::new(source_owner, 1, None, false, 0, 10));
    for (id, type_name, category, owner, rx, health) in [
        (
            GATE_SOURCE,
            source_type,
            source_category,
            source_owner,
            18,
            200,
        ),
        (
            GATE_VICTIM,
            victim_type,
            victim_category,
            victim_owner,
            20,
            100,
        ),
    ] {
        let mut entity = make_entity(id, type_name, rx, 5, health);
        entity.set_owner_for_test(owner);
        entity.set_type_ref_for_test(sim.interner.intern(type_name));
        entity.set_category_for_test(category);
        set_mission(
            entity.hot.mission_mut_for_test(),
            MissionType::Guard,
            MissionId::NONE,
        );
        insert_marked(&mut sim.substrate.entities, entity);
    }
    (sim, rules)
}

/// A garrisoned building fights back with its occupant's weapon: GetWeapon
/// (`BuildingClass::GetWeapon @ 0x004526F0`) answers the occupant's
/// `OccupyWeapon=` for every slot, so `GetWeaponDamageValue(-1)`, SelectWeapon,
/// GetFireError and the Verses test all read it. An empty civilian building
/// has no weapon and does not.
#[test]
fn gsi_04_07_a_garrison_retaliates_with_its_occupants_weapon() {
    let (mut sim, rules) = retaliation_gate_world(
        "CAGAS",
        EntityCategory::Structure,
        "SOURCE",
        EntityCategory::Unit,
        false,
    );
    assert!(!combat_targeting::should_retaliate(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &rules,
        GATE_VICTIM,
        GATE_SOURCE
    ));
    let occupant_id = 3;
    let mut occupant = GameEntity::test_default(occupant_id, "E1", "Test", 20, 5);
    occupant.set_owner_for_test(sim.substrate.entities.get(GATE_VICTIM).unwrap().owner());
    occupant.set_type_ref_for_test(sim.interner.intern("E1"));
    occupant.set_category_for_test(EntityCategory::Infantry);
    occupant.set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(
        GATE_VICTIM,
        false,
    ));
    sim.substrate.entities.insert(occupant);
    sim.substrate
        .entities
        .get_mut(GATE_VICTIM)
        .unwrap()
        .passenger_role_mut_for_test()
        .occupants_mut()
        .add_for_test(occupant_id);
    assert!(combat_targeting::should_retaliate(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.substrate.slave_managers,
        &sim.substrate.spawn_managers,
        &sim.bombs,
        &sim.substrate.voxel_anims,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.active_wave_links,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        &rules,
        GATE_VICTIM,
        GATE_SOURCE
    ));
}

#[test]
fn gsi_04_07_damage_retaliation_peek_rejects_limbo_attacker() {
    fn run(attacker_in_limbo: bool) -> (i32, bool, MissionId, MissionId, Option<TargetKind>) {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n\
             [VehicleTypes]\n0=SOURCE\n1=VICTIM\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [Warheads]\n0=HitWH\n1=ReturnWH\n\
             [SOURCE]\nStrength=200\nArmor=heavy\n\
             [VICTIM]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ReturnGun\nCanRetaliate=yes\n\
             [ReturnGun]\nDamage=1\nRange=8\nWarhead=ReturnWH\n\
             [HitWH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [ReturnWH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .expect("retaliation peek fixture");
        let mut interner = test_interner();
        let source_owner = interner.intern("SourceHouse");
        let victim_owner = interner.intern("VictimHouse");
        let source_type = interner.intern("SOURCE");
        let victim_type = interner.intern("VICTIM");
        let hit_wh = interner.intern("HitWH");

        let mut entities = EntityStore::new();
        let mut source = make_entity(1, "SOURCE", 6, 5, 200);
        source.set_owner_for_test(source_owner);
        source.set_type_ref_for_test(source_type);
        entities.insert_pair(source.into_pair());
        let source_status = entities.status_mut_for_test(1).unwrap();
        source_status
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(attacker_in_limbo);
        source_status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(!attacker_in_limbo);

        let mut victim = marked_entity(2, "VICTIM", 8, 5, 100, victim_owner, victim_type);
        set_mission(
            victim.hot.mission_mut_for_test(),
            MissionType::Guard,
            MissionId::NONE,
        );
        insert_marked(&mut entities, victim);

        let event = EntityDamageEvent::area(2, 10, 0, 1, Some(source_owner), hit_wh);
        commit_hits(
            &[event],
            &mut entities,
            &rules,
            &mut interner,
            &mut crate::sim::houses::Houses::default(),
            0,
            None,
        );
        let (victim, victim_hot) = entities.get_with_hot(2).expect("victim survives");
        (
            victim_hot.health().current(),
            victim.seldom.ai_sell_repair.was_attacked_by_enemy(),
            victim_hot.mission().current(),
            victim_hot.mission().suspended(),
            victim_hot.attack_target().target(),
        )
    }

    let illegal = run(true);
    assert_eq!(illegal.0, 90, "ReceiveDamage still commits before the peek");
    assert!(illegal.1, "the surviving hostile-hit postlude still runs");
    assert_eq!(illegal.2, MissionId::from_known(MissionType::Guard));
    assert_eq!(illegal.3, MissionId::NONE);
    assert_eq!(illegal.4, None, "FIRE_ILLEGAL suppresses Override");

    let legal = run(false);
    assert_eq!(legal.0, 90);
    assert!(legal.1);
    assert_eq!(legal.2, MissionId::from_known(MissionType::Attack));
    assert_eq!(legal.3, MissionId::from_known(MissionType::Guard));
    assert_eq!(legal.4, Some(TargetKind::Entity(1)));
}

#[test]
fn gsi_04_07_damage_invulnerability_impact_precedes_warping_and_postlude() {
    use crate::sim::movement::teleport_movement::{TeleportPhase, TeleportState};
    use crate::sim::superweapon::invulnerability::{InvulnKind, InvulnerabilityState};

    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=SOURCE\n1=VICTIM\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n\
         [Warheads]\n0=HitWH\n\
         [SOURCE]\nStrength=100\nArmor=heavy\nSpeed=6\n\
         [VICTIM]\nStrength=100\nArmor=heavy\nSpeed=6\n\
         [HitWH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("invulnerability impact fixture");
    let mut sim = crate::sim::world::Simulation::new();
    let source_id = sim
        .spawn_object("SOURCE", "SourceHouse", 6, 5, 0, &rules)
        .expect("source spawns");
    let source_owner = sim.substrate.entities.get(source_id).unwrap().owner();
    let protected = [
        (8, InvulnKind::IronCurtain, false),
        (9, InvulnKind::ForceShield, false),
        (10, InvulnKind::IronCurtain, true),
    ]
    .map(|(rx, kind, warping)| {
        let id = sim
            .spawn_object("VICTIM", "VictimHouse", rx, 5, 0, &rules)
            .expect("protected victim spawns");
        sim.substrate.entities.set_invulnerability(
            id,
            Some(InvulnerabilityState::new(
                crate::sim::timer::CdTimer::started(0, 100),
                kind,
            )),
        );
        let victim = sim.substrate.entities.get_mut(id).unwrap();
        if warping {
            victim.install_teleport_state_for_test(Some(TeleportState::for_test(
                TeleportPhase::Relocate,
                20,
                20,
                1,
            )));
        }
        id
    });
    let healing_id = sim
        .spawn_object("VICTIM", "VictimHouse", 11, 5, 0, &rules)
        .expect("healing control spawns");
    let ignored_id = sim
        .spawn_object("VICTIM", "VictimHouse", 12, 5, 0, &rules)
        .expect("ignore-defenses control spawns");
    for id in [healing_id, ignored_id] {
        sim.substrate.entities.set_invulnerability(
            id,
            Some(InvulnerabilityState::new(
                crate::sim::timer::CdTimer::started(0, 100),
                InvulnKind::IronCurtain,
            )),
        );
    }
    sim.substrate
        .entities
        .health_mut_for_test(healing_id)
        .unwrap()
        .set_for_test(90);
    let hit_wh = sim.interner.intern("HitWH");
    let hits = vec![
        EntityDamageEvent::area(protected[0], 10, 0, source_id, Some(source_owner), hit_wh),
        EntityDamageEvent::area(protected[1], 20, 0, source_id, Some(source_owner), hit_wh),
        EntityDamageEvent::area(protected[2], 30, 0, source_id, Some(source_owner), hit_wh),
        EntityDamageEvent::area(healing_id, -10, 0, source_id, Some(source_owner), hit_wh),
        EntityDamageEvent::direct_receiver(
            ignored_id,
            10,
            0,
            source_id,
            Some(source_owner),
            hit_wh,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
    ];

    sim.commit_noncombat_aoe_hits(
        &rules,
        None,
        &hits,
        &mut crate::sim::world::FrameEffects::default(),
    );

    for id in protected {
        let (victim, victim_core) = sim.substrate.entities.get_with_core(id).unwrap();
        assert_eq!(victim_core.health().current(), 100);
        assert!(!victim.seldom.ai_sell_repair.was_attacked_by_enemy());
        assert_eq!(victim.seldom.damage_smoke_system_id.system(), None);
    }
    assert_eq!(
        sim.substrate.entities.health(healing_id).unwrap().current(),
        100,
        "negative healing bypasses IC without an impact"
    );
    assert_eq!(
        sim.substrate.entities.health(ignored_id).unwrap().current(),
        90,
        "ignoreDefenses bypasses IC without an impact"
    );

    let effects = &sim.combat_light_requests;
    assert_eq!(effects.len(), 3);
    for (index, effect) in effects.iter().enumerate() {
        let CombatLightRequest::Impact {
            target_id,
            damage,
            warhead_ref,
            coord,
            force_create,
            flags,
        } = effect
        else {
            panic!("receiver must produce an impact light");
        };
        assert_eq!(*target_id, Some(protected[index]), "receiver order");
        assert_eq!(*damage, [20, 40, 60][index]);
        assert_eq!(*flags, [1, 6, 1][index], "IC versus ForceShield");
        assert_eq!(*warhead_ref, hit_wh);
        assert!(*force_create);
        assert_eq!(
            *coord,
            ProjectileCoord::new((8 + index as i32) * 256 + 128, 5 * 256 + 128, 0),
            "the helper receives the protected target coordinate, not source/impact"
        );
    }
}

/// In a match (`Simulation::present_effect_anims`), a tank at 180 of 300
/// whose `DamageParticleSystems=` smoke's particle has `particle_keys`, and an
/// unarmed source: the rules, the world, the source and the tank. `HOTMTNK`
/// is that tank with a smoke whose particle damages.
fn smoke_receiver(particle_keys: &str) -> (RuleSet, crate::sim::world::Simulation, u64, u64) {
    let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
        "[InfantryTypes]\n[VehicleTypes]\n0=SOURCE\n1=MTNK\n2=HOTMTNK\n[AircraftTypes]\n\
         [BuildingTypes]\n[Warheads]\n0=HitWH\n[Particles]\n0=GreySmoke\n1=HotSmoke\n\
         [ParticleSystems]\n0=SmallGreySSys\n1=HotSys\n2=GreyAlt\n\
         [SOURCE]\nStrength=200\nArmor=heavy\n\
         [MTNK]\nStrength=300\nArmor=heavy\nDamageParticleSystems=SmallGreySSys,GreyAlt\n\
         [HOTMTNK]\nStrength=300\nArmor=heavy\nDamageParticleSystems=HotSys\n\
         [HitWH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [SmallGreySSys]\nBehavesLike=Smoke\nHoldsWhat=GreySmoke\n\
         [GreyAlt]\nBehavesLike=Smoke\nHoldsWhat=GreySmoke\n\
         [GreySmoke]\nBehavesLike=Smoke\n{particle_keys}\
         [HotSys]\nBehavesLike=Smoke\nHoldsWhat=HotSmoke\n\
         [HotSmoke]\nBehavesLike=Smoke\nDamage=5\n\
         [AudioVisual]\nConditionYellow=50%\nConditionRed=25%\n",
    )))
    .expect("damage-Smoke receiver fixture");
    let mut sim = crate::sim::world::Simulation::new();
    present_effect_anims(&mut sim.effect_anims);
    sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(16, 16));
    sim.install_resolved_terrain_for_new_map(crate::map::resolved_terrain::test_flat_ground_grid(
        16,
    ));
    let source = sim
        .spawn_object("SOURCE", "SourceHouse", 6, 5, 0, &rules)
        .unwrap();
    let victim = sim
        .spawn_object("MTNK", "VictimHouse", 8, 5, 0, &rules)
        .unwrap();
    let owners = [source, victim].map(|id| sim.substrate.entities.get(id).unwrap().owner());
    register_computer_houses(&mut sim.houses, &owners);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    *sim.substrate.entities.health_mut_for_test(victim).unwrap() = Health::new(180);
    (rules, sim, source, victim)
}

/// One `damage` hit from `source` on `victim` through the production receiver.
fn smoke_hit(
    rules: &RuleSet,
    sim: &mut crate::sim::world::Simulation,
    source: u64,
    victim: u64,
    damage: i32,
) {
    let owner = sim.substrate.entities.get(source).unwrap().owner();
    let warhead = sim.interner.intern("HitWH");
    sim.commit_noncombat_aoe_hits(
        rules,
        None,
        &[EntityDamageEvent::area(
            victim,
            damage,
            0,
            source,
            Some(owner),
            warhead,
        )],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

/// A save keeps no presentation smoke (docs/en/scale-benchmark.md), but a
/// player load rebuilds it from the loaded health: a yellow or red object
/// smokes again without another hit. The rebuilt system stays presentation
/// only, so the simulation hash and the Scenario RNG stream do not change.
#[test]
fn a_player_load_rebuilds_a_presentation_smoke_without_another_hit() {
    use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells};
    for (damage, was_cloaked, label) in [
        (60, false, "yellow"),
        (110, false, "red"),
        (60, true, "uncloaking"),
    ] {
        let (rules, mut sim, source, victim) = smoke_receiver("");
        if was_cloaked {
            let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
            cloak.set_state_for_test(2);
            sim.substrate.entities.install_cloak_record(victim, cloak);
        }
        smoke_hit(&rules, &mut sim, source, victim, damage);
        assert_eq!(
            sim.entities().health(victim).unwrap().current(),
            180 - damage,
            "{label}"
        );
        assert!(
            sim.particle_systems()
                .presented_damage_smoke(victim)
                .is_some(),
            "{label}: the hit starts presentation smoke"
        );

        let bytes = GameSnapshot::save(&sim, 0, 0, "test_map", 0);
        let terrain = sim.map.resolved_terrain.as_ref().expect("terrain").clone();
        let mut loaded = GameSnapshot::load(&bytes)
            .expect("load")
            .restore_player_world(
                crate::sim::world::SnapshotProcessState::Live(&sim),
                &rules,
                terrain,
                Default::default(),
                PlayerSaveCells::FixtureBaseline,
            )
            .expect("player world restores")
            .0;
        if was_cloaked {
            assert_eq!(loaded.substrate.entities.cloak(victim).unwrap().state(), 3);
        }
        let systems = loaded.particle_systems();
        assert!(
            systems.is_empty(),
            "{label}: the save keeps no shared smoke"
        );
        assert_eq!(
            systems.presented_systems().count(),
            1,
            "{label}: the load rebuilds one presentation smoke"
        );
        let smoke = systems
            .presented_damage_smoke(victim)
            .unwrap_or_else(|| panic!("{label}: the loaded object smokes without a hit"));
        assert_eq!(systems.get(smoke).unwrap().owner_entity(), Some(victim));
        assert_eq!(
            loaded
                .substrate
                .entities
                .get(victim)
                .unwrap()
                .seldom
                .damage_smoke_system_id
                .system(),
            None,
            "{label}: the shared slot stays empty"
        );

        // Retire the rebuilt picture and rebuild it again to show the
        // construction itself changes neither the hash nor the Scenario RNG.
        loaded.substrate.particle_systems.retire_presented(smoke);
        let hash = loaded.state_hash();
        let rng = crate::util::save_codec::serialize(&loaded.scenario_rng).expect("rng bytes");
        let visual_rng = loaded
            .substrate
            .particle_systems
            .presented_rng()
            .logical_state();
        loaded.restore_presented_damage_smoke_after_load(&rules);
        assert_ne!(
            loaded
                .substrate
                .particle_systems
                .presented_rng()
                .logical_state(),
            visual_rng,
            "choosing between two smoke systems draws from the presentation stream"
        );
        assert!(
            loaded
                .particle_systems()
                .presented_damage_smoke(victim)
                .is_some(),
            "{label}: the rebuild is repeatable"
        );
        assert_eq!(
            loaded.state_hash(),
            hash,
            "{label}: presentation smoke is not hashed"
        );
        assert_eq!(
            crate::util::save_codec::serialize(&loaded.scenario_rng).expect("rng bytes"),
            rng,
            "{label}: presentation smoke draws from its own RNG stream"
        );
    }
}

#[test]
fn a_visual_link_cannot_suppress_damaging_smoke_after_type_conversion() {
    let run = |rebuild: bool| {
        let (rules, mut sim, source, victim) = smoke_receiver("");
        // Landing exactly at half health does not cross the damage threshold.
        smoke_hit(&rules, &mut sim, source, victim, 30);
        if rebuild {
            sim.restore_presented_damage_smoke_after_load(&rules);
        }
        assert_eq!(
            sim.particle_systems()
                .presented_damage_smoke(victim)
                .is_some(),
            rebuild
        );
        let target = crate::rules::superweapon_type::DeliveryType {
            category: crate::rules::object_type::ObjectCategory::Vehicle,
            id: "HOTMTNK".to_owned(),
        };
        assert!(sim.convert_techno_type(
            victim,
            &target,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        smoke_hit(&rules, &mut sim, source, victim, 90);
        let shared = sim
            .entities()
            .get(victim)
            .unwrap()
            .seldom
            .damage_smoke_system_id
            .system()
            .expect("damaging smoke uses the shared slot");
        assert_eq!(sim.particle_systems().presented_damage_smoke(victim), None);
        assert_eq!(
            sim.particle_systems().get(shared).unwrap().owner_entity(),
            Some(victim)
        );
        let hash = sim.state_hash();
        sim.restore_presented_damage_smoke_after_load(&rules);
        assert_eq!(sim.particle_systems().presented_damage_smoke(victim), None);
        assert_eq!(sim.state_hash(), hash);
        (shared, hash, sim.scenario_rng.logical_state())
    };
    assert_eq!(run(false), run(true));
}

#[test]
fn rebuilding_smoke_at_the_map_edge_preserves_the_shared_fallback_cell() {
    let (rules, mut sim, _, victim) = smoke_receiver("");
    sim.substrate
        .entities
        .health_mut_for_test(victim)
        .unwrap()
        .set_for_test(120);
    // A height lookup beyond this 16-cell grid uses the fallback cell.
    let position = &mut sim.substrate.entities.get_mut(victim).unwrap().position;
    position.set_ry_for_test(20);
    position.set_exact_z_leptons_for_test(Some(32));
    let cell = sim.effective_shared_cell_dummy();
    cell.stamp_coord(-2, 7);
    let before = cell.state_words();

    sim.restore_presented_damage_smoke_after_load(&rules);

    assert_eq!(cell.state_words(), before);
    assert!(
        sim.particle_systems()
            .presented_damage_smoke(victim)
            .is_some()
    );
}

#[test]
fn gsi_04_07_damage_full_capture_manager_blocks_retaliation() {
    struct Outcome {
        health: i32,
        mission: MissionId,
        suspended: MissionId,
        target: Option<TargetKind>,
        links: Vec<u64>,
    }

    fn run(link_count: usize) -> Outcome {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n\
             [VehicleTypes]\n0=SOURCE\n1=LINK\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n0=YAPSYT\n\
             [Warheads]\n0=HitWH\n1=Controller\n\
             [SOURCE]\nStrength=100\nArmor=heavy\n\
             [LINK]\nStrength=100\nArmor=heavy\n\
             [YAPSYT]\nStrength=100\nArmor=heavy\nPrimary=MultipleMindControlTower\n\
             [MultipleMindControlTower]\nDamage=3\nRange=7\nWarhead=Controller\n\
             [Controller]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [HitWH]\nCellSpread=0\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("Psychic Tower manager fixture");
        let mut interner = test_interner();
        let source_owner = interner.intern("SourceHouse");
        let victim_owner = interner.intern("VictimHouse");
        let source_type = interner.intern("SOURCE");
        let victim_type = interner.intern("YAPSYT");
        let link_type = interner.intern("LINK");
        let hit_wh = interner.intern("HitWH");

        let mut entities = EntityStore::new();
        let source = marked_entity(1, "SOURCE", 6, 5, 100, source_owner, source_type);
        insert_marked(&mut entities, source);

        let mut victim = make_structure_entity(2, "YAPSYT", 8, 5, 100, 100);
        victim.set_owner_for_test(victim_owner);
        victim.set_type_ref_for_test(victim_type);
        set_mission(
            victim.hot.mission_mut_for_test(),
            MissionType::Guard,
            MissionId::NONE,
        );
        let links: Vec<u64> = (0..link_count).map(|offset| 10 + offset as u64).collect();
        for (offset, &id) in links.iter().enumerate() {
            let mut controlled = make_entity(id, "LINK", 10 + offset as u16, 5, 100);
            controlled.set_owner_for_test(victim_owner);
            controlled.set_type_ref_for_test(link_type);
            *controlled.seldom.mind_control =
                crate::sim::capture_manager::MindControlLink::controlled_by_for_test(2);
            insert_marked(&mut entities, controlled);
        }
        // The stock tower's link limit (`[MultipleMindControlTower] Damage=3`).
        victim.install_capture_manager(Box::new(
            crate::sim::capture_manager::CaptureManagerState::with_victims_for_test(
                3, false, &links,
            ),
        ));
        insert_marked(&mut entities, victim);

        let event = EntityDamageEvent::area(2, 1, 0, 1, Some(source_owner), hit_wh);
        commit_hits(
            &[event],
            &mut entities,
            &rules,
            &mut interner,
            &mut crate::sim::houses::Houses::default(),
            0,
            None,
        );

        let (victim, victim_hot) = entities.get_with_hot(2).expect("tower survives");
        Outcome {
            health: victim_hot.health().current(),
            mission: victim_hot.mission().current(),
            suspended: victim_hot.mission().suspended(),
            target: victim_hot.attack_target().target(),
            links: victim
                .capture_manager()
                .expect("manager retained")
                .victims()
                .collect(),
        }
    }

    let full = run(3);
    assert_eq!(full.health, 99, "receiver still commits the hostile hit");
    // The full manager rejects the Override: the mission stays Guard.
    assert_eq!(full.mission, MissionId::from_known(MissionType::Guard));
    assert_eq!(full.suspended, MissionId::NONE);
    // BuildingClass::ReceiveDamage's retaliation block then offers the
    // computer's tower the in-range source (`0x00442A39`).
    assert_eq!(full.target, Some(TargetKind::Entity(1)));
    assert_eq!(full.links, vec![10, 11, 12]);

    let below_capacity = run(2);
    assert_eq!(below_capacity.health, 99);
    assert_eq!(
        below_capacity.mission,
        MissionId::from_known(MissionType::Attack)
    );
    assert_eq!(
        below_capacity.suspended,
        MissionId::from_known(MissionType::Guard)
    );
    assert_eq!(below_capacity.target, Some(TargetKind::Entity(1)));
    assert_eq!(below_capacity.links, vec![10, 11]);
}

#[test]
fn gsi_04_07_damage_receiver_updates_grudge_before_retaliation() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nConditionRed=25%\n\
         [VehicleTypes]\n0=TARGET\n1=ZERO\n2=SOURCE\n\
         [Warheads]\n0=HitWH\n1=ZeroWH\n2=ReturnWH\n\
         [TARGET]\nStrength=1000\nCost=700\nArmor=heavy\nPrimary=ReturnGun\nCanRetaliate=yes\n\
         [ZERO]\nStrength=1000\nCost=700\nArmor=heavy\nPrimary=ReturnGun\nCanRetaliate=yes\n\
         [SOURCE]\nStrength=1000\nCost=300\nArmor=heavy\n\
         [HitWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [ZeroWH]\nVerses=100%,100%,100%,100%,100%,0%,100%,100%,100%,100%,100%\n\
         [ReturnGun]\nDamage=1\nROF=1\nRange=8\nWarhead=ReturnWH\n\
         [ReturnWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Guard]\nRetaliate=yes\n",
    ))
    .expect("anger feedback rules parse");
    let mut entities = EntityStore::new();
    let source = make_entity_owned(1, "SOURCE", 7, 5, 1000, "B");
    insert_live(&mut entities, source);
    let damaged = make_entity_owned(2, "TARGET", 5, 5, 1000, "A");
    insert_live(&mut entities, damaged);
    let zero = make_entity_owned(3, "ZERO", 6, 5, 1000, "A");
    insert_live(&mut entities, zero);

    // `GameEntity::test_default` interns through the thread-local test
    // registry. Clone it only after constructing the fixture so every entity
    // type/owner ID resolves through the receiver's local registry too.
    let mut interner = test_interner();
    let victim_house = interner.intern("A");
    let source_house = interner.intern("B");
    let hit_wh = interner.intern("HitWH");
    let zero_wh = interner.intern("ZeroWH");

    let mut houses = computer_houses(&[victim_house, source_house]);
    let threat_persistence = |houses: &crate::sim::houses::Houses| {
        let victim = &houses[&victim_house];
        let snapshot =
            save_codec::serialize(&(victim.grudge_scores().clone(), victim.enemy_house()))
                .expect("threat state serializes");
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        std::hash::Hash::hash(&victim.grudge_scores().len(), &mut hasher);
        for (other, score) in victim.grudge_scores() {
            std::hash::Hash::hash(other, &mut hasher);
            std::hash::Hash::hash(score, &mut hasher);
        }
        std::hash::Hash::hash(&victim.enemy_house(), &mut hasher);
        (snapshot, std::hash::Hasher::finish(&hasher))
    };
    let mut occupancy = OccupancyGrid::new();
    let mut main_rng = SimRng::new(5);
    let mut scenario_rng = SimRng::new(7);
    let mut handled_deaths = Vec::new();
    let mut fatal_lifecycle = None;
    let mut sound_sink = None;
    let threat_before_zero = threat_persistence(&houses);
    let (zero_death, _) = commit_damage_events(
        &[EntityDamageEvent::area(
            3,
            500,
            0,
            1,
            Some(source_house),
            zero_wh,
        )],
        &mut entities,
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
        0,
        &mut fatal_lifecycle,
        &mut sound_sink,
    );
    assert_eq!(entities.health(3).unwrap().current(), 1000);
    assert_eq!(threat_persistence(&houses), threat_before_zero);
    let victim = &houses[&victim_house];
    assert!(!victim.grudge_scores().contains_key(&source_house));
    assert_eq!(victim.enemy_house(), None);
    assert_eq!(
        zero_death.receiver_stage_trace,
        [
            ReceiverStageTrace::HouseThreat {
                target_id: 3,
                delta: 0,
            },
            ReceiverStageTrace::ShouldRetaliate { target_id: 3 },
        ],
        "fresh zero feedback rescans before retaliation without materializing a sparse node"
    );

    let (death, _) = commit_damage_events(
        &[EntityDamageEvent::area(
            2,
            500,
            0,
            1,
            Some(source_house),
            hit_wh,
        )],
        &mut entities,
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
        0,
        &mut fatal_lifecycle,
        &mut sound_sink,
    );
    assert_eq!(entities.health(2).unwrap().current(), 500);
    let victim = &houses[&victim_house];
    assert_eq!(victim.grudge_scores().get(&source_house), Some(&350));
    assert_eq!(victim.enemy_house(), Some(source_house));
    assert_eq!(
        death.receiver_stage_trace,
        [
            ReceiverStageTrace::HouseThreat {
                target_id: 2,
                delta: 350,
            },
            ReceiverStageTrace::ShouldRetaliate { target_id: 2 },
        ],
        "the first nonzero feedback materializes its sparse node before retaliation"
    );
}

/// A computer house's unit attacking one tank, hit by another of the same
/// type and distance: `0x00708A9F..0x00708AA8` refuses only an attacker
/// that scores lower than the current target, so at the same health it
/// turns on the new one, and on the next equal attacker after that. Fix
/// Original Gameplay Bugs refuses an equal score too (Phobos's
/// `TechnoClass_CanRetaliate_CheckThreat`, hook `0x708A81`), so it keeps
/// its target. With retail's `TargetStrengthCoefficientDefault=-200` a
/// damaged object scores higher: a damaged attacker still draws it, and a
/// damaged target is still kept, with the fix or without.
#[test]
fn fix_original_bugs_keeps_the_target_against_an_equal_threat() {
    const CURRENT: u64 = 3;
    let retaliates = |fix: bool, current_health: i32, source_health: i32| {
        let (mut sim, mut rules) = retaliation_gate_world_with(
            "TargetStrengthCoefficientDefault=-200\n",
            "VICTIM",
            EntityCategory::Unit,
            "SOURCE",
            EntityCategory::Unit,
            false,
        );
        rules.general.fix_original_bugs = fix;
        sim.substrate
            .entities
            .health_mut_for_test(GATE_SOURCE)
            .unwrap()
            .set_for_test(source_health);
        let source = sim.substrate.entities.get(GATE_SOURCE).unwrap();
        let (owner, type_ref) = (source.owner(), source.type_ref());
        // Two cells east of the victim, as the source is two cells west.
        let mut current = GameEntity::test_default(CURRENT, "SOURCE", "Test", 22, 5);
        current.set_owner_for_test(owner);
        current.set_type_ref_for_test(type_ref);
        current.set_category_for_test(EntityCategory::Unit);
        sim.substrate.entities.insert(current);
        sim.substrate
            .entities
            .health_mut_for_test(CURRENT)
            .unwrap()
            .set_for_test(current_health);
        let lifecycle = sim
            .substrate
            .entities
            .status_mut_for_test(CURRENT)
            .unwrap()
            .lifecycle_mut_for_test();
        lifecycle.set_in_limbo_for_test(false);
        lifecycle.set_cell_marked_for_test(true);
        sim.substrate
            .entities
            .attack_target_mut_for_test(GATE_VICTIM)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(CURRENT)));
        combat_targeting::should_retaliate(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.slave_managers,
            &sim.substrate.spawn_managers,
            &sim.bombs,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            GATE_VICTIM,
            GATE_SOURCE,
        )
    };
    assert!(
        retaliates(false, 200, 200),
        "off: an equal attacker draws it"
    );
    assert!(!retaliates(true, 200, 200), "on: it keeps its equal target");
    assert!(
        retaliates(false, 200, 20) && retaliates(true, 200, 20),
        "a damaged, higher-scoring attacker draws it either way"
    );
    assert!(
        !retaliates(false, 20, 200) && !retaliates(true, 20, 200),
        "a damaged, higher-scoring target is kept either way"
    );
}

/// Phobos `MindControl.ThreatDelay=` (hook `0x7089E8`): a victim whose
/// original owner is allied to the retaliator does not retaliate against its
/// captor until `BeControlledThreatFrame`; a non-allied retaliator or a
/// berserk retaliator is not delayed.
#[test]
fn phobos_mind_control_threat_delay_blocks_retaliation_until_expiry() {
    let (mut sim, mut rules) = retaliation_gate_world_with(
        "",
        "VICTIM",
        EntityCategory::Unit,
        "SOURCE",
        EntityCategory::Unit,
        false,
    );
    rules.set_phobos_for_test(true);
    let controller_owner = sim.interner.intern("Controller");
    sim.houses
        .register(HouseState::new(controller_owner, 2, None, false, 0, 10));
    let source_type = sim.interner.intern("SOURCE");
    let mut controller = GameEntity::test_default(3, "SOURCE", "Test", 16, 5);
    controller.set_owner_for_test(controller_owner);
    controller.set_type_ref_for_test(source_type);
    controller.set_category_for_test(EntityCategory::Unit);
    controller.set_capture_manager_for_test(Box::new(
        crate::sim::capture_manager::CaptureManagerState::with_victims_for_test(1, false, &[]),
    ));
    insert_marked(&mut sim.substrate.entities, controller);
    assert!(sim.capture_unit_with_ring(
        3,
        GATE_SOURCE,
        None,
        120,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ));
    assert_eq!(
        sim.substrate.entities.get(GATE_SOURCE).unwrap().owner(),
        controller_owner,
        "capture transfers ownership to the controller"
    );
    let mut alliances = crate::map::houses::HouseAllianceMap::new();
    alliances.insert(
        "VICTIM".to_owned(),
        std::collections::BTreeSet::from(["SOURCE".to_owned()]),
    );
    sim.install_house_alliances(
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(alliances),
        &rules,
    );
    let retaliates = |sim: &mut Simulation| {
        combat_targeting::should_retaliate(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.substrate.slave_managers,
            &sim.substrate.spawn_managers,
            &sim.bombs,
            &sim.substrate.voxel_anims,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.active_wave_links,
            &*sim.team_script_vm,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            &rules,
            GATE_VICTIM,
            GATE_SOURCE,
        )
    };
    assert!(
        !retaliates(&mut sim),
        "allied original owner waits for the threat delay"
    );
    sim.session.set_binary_frame_for_test(120);
    assert!(retaliates(&mut sim), "the delay expires on frame 120");

    sim.session.set_binary_frame_for_test(0);
    sim.substrate.entities.set_berserk_for_test(
        GATE_VICTIM,
        crate::sim::combat::BerserkState::for_test(true, 0),
    );
    assert!(
        retaliates(&mut sim),
        "a berserk retaliator ignores the delay"
    );

    sim.substrate.entities.set_berserk_for_test(
        GATE_VICTIM,
        crate::sim::combat::BerserkState::for_test(false, 0),
    );
    sim.install_house_alliances(
        crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(
            crate::map::houses::HouseAllianceMap::new(),
        ),
        &rules,
    );
    assert!(
        retaliates(&mut sim),
        "a retaliator not allied to the original owner ignores the delay"
    );
}

#[test]
fn commander_air_strike_keeps_a_building_under_fire() {
    use crate::sim::scenario_session::ScenarioGameMode;
    let (mut sim, mut rules) = retaliation_gate_world(
        "VICTIM", EntityCategory::Unit, "SOURCE", EntityCategory::Unit, false,
    );
    let mode = ScenarioGameMode::from_legacy_nonzero(true);
    sim.install_session_admission(mode, None, mode.stock_rule_policy(None));
    let source = sim.substrate.entities.get(GATE_SOURCE).unwrap().owner();
    let mut building = make_entity(3, "SRCBLDG", 22, 5, 200);
    building.set_owner_for_test(source);
    building.set_type_ref_for_test(sim.interner.intern("SRCBLDG"));
    building.set_category_for_test(EntityCategory::Structure);
    insert_marked(&mut sim.substrate.entities, building);
    let victim = sim.substrate.entities.get_mut(GATE_VICTIM).unwrap();
    let owner = victim.owner();
    victim.position.set_exact_z_leptons_for_test(Some(512));
    sim.substrate.entities.mission_mut_for_test(GATE_VICTIM).unwrap()
        .set_current_for_test(MissionId::from_known(MissionType::Attack), 0);
    sim.substrate.entities.attack_target_mut_for_test(GATE_VICTIM).unwrap()
        .set_for_test(Some(TargetKind::Entity(3)));
    let reacts = |sim: &crate::sim::world::Simulation, rules: &RuleSet| {
        combat_targeting::should_retaliate_from_substrate(
            &sim.substrate, &sim.bombs, &sim.interner, &sim.terrain_objects, &sim.session,
            &sim.fog, &sim.house_alliances, &sim.active_wave_links, &*sim.team_script_vm,
            &sim.houses, &sim.map, &sim.power_states, rules, GATE_VICTIM, GATE_SOURCE,
        )
    };
    assert!(reacts(&sim, &rules), "ordinary computer");
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(crate::sim::house_state::HouseDifficulty::Hard);
    house.play_ai_profile(crate::rules::vera_ai::AiProfile::Adaptive, &rules, 0, 0);
    assert!(!reacts(&sim, &rules), "live commander");
    sim.houses.get_mut(&owner).unwrap().use_recorded_commander(false);
    assert!(!reacts(&sim, &rules), "recorded commander");
    rules.general.player_return_fire = true;
    assert!(reacts(&sim, &rules), "explicit return fire");
    rules.general.player_return_fire = false;
    sim.substrate.entities.get_mut(GATE_VICTIM).unwrap().position.set_exact_z_leptons_for_test(Some(0));
    assert!(reacts(&sim, &rules), "on the ground");
}

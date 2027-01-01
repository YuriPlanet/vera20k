//! Serialization of a live match's ordinary ground units: no rare state
//! takes attachment storage through movement and combat.

use crate::sim::entity_store::{EntityStore, HotRow};
use crate::sim::game_entity::{GameEntity, GameEntityWire, GameEntityWireRef};
use crate::util::save_codec;
use crate::util::sparse::Sparse;

fn round_trip_bytes(entity: &GameEntity) -> (Vec<u8>, GameEntity) {
    let hot = HotRow::constructed(0, 100);
    let encode = |e: &GameEntity| {
        save_codec::serialize(&GameEntityWireRef::from_parts(
            e,
            hot,
            None,
            &Sparse::EMPTY,
            None,
            None,
            crate::sim::combat::BerserkState::CALM,
            None,
            &Sparse::EMPTY,
            None,
            &Sparse::EMPTY,
            None,
            None,
            &crate::sim::combat::parasite_state::FootParasite::UNLINKED,
            0,
            false,
            crate::sim::building_entry_state::BuildingEntryLatches::default(),
        ))
        .unwrap()
    };
    let bytes = encode(entity);
    let restored: GameEntityWire = save_codec::deserialize(&bytes).unwrap();
    let (loaded, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _, _) =
        restored.into_parts();
    assert_eq!(encode(&loaded), bytes);
    (bytes, loaded)
}

#[test]
fn ordinary_ground_units_keep_attachments_none_through_movement_and_combat() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::arena_fixture::{clear_ground_ini, discover, own, rival_arena};
    use crate::sim::combat::BerserkState;
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::movement::fly_height::FlightAttitude;
    use crate::sim::world::SinkingState;

    let ini: IniFile = clear_ground_ini(
        "[InfantryTypes]\n0=E1\n1=E2\n\
         [VehicleTypes]\n0=MTNK\n1=HTNK\n2=FV\n\
         [Warheads]\n0=PlainWH\n\
         [PlainWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [PlainBullet]\nInviso=yes\n\
         [PlainRifle]\nDamage=10\nROF=10\nRange=6\nProjectile=PlainBullet\nWarhead=PlainWH\n\
         [PlainCannon]\nDamage=20\nROF=12\nRange=6\nProjectile=PlainBullet\nWarhead=PlainWH\n\
         [E1]\nStrength=200\nArmor=none\nSpeed=4\nSight=6\nPrimary=PlainRifle\n\
         [E2]\nStrength=200\nArmor=none\nSpeed=4\nSight=6\nPrimary=PlainRifle\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=7\nSight=8\nTurret=yes\nPrimary=PlainCannon\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
         [HTNK]\nStrength=400\nArmor=heavy\nSpeed=6\nSight=8\nTurret=yes\nPrimary=PlainCannon\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
         [FV]\nStrength=200\nArmor=light\nSpeed=10\nSight=8\nTurret=yes\nPassengers=1\nPrimary=PlainRifle\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("ordinary ground unit rules");
    let mut sim = rival_arena(&rules, 7);
    let allies = sim.intern("Americans");
    let soviets = sim.intern("Russians");

    let gi = sim
        .spawn_object("E1", "Americans", 8, 10, 0, &rules)
        .expect("GI");
    let grizzly = sim
        .spawn_object("MTNK", "Americans", 8, 12, 0, &rules)
        .expect("Grizzly");
    let ifv = sim
        .spawn_object("FV", "Americans", 8, 14, 0, &rules)
        .expect("IFV");
    let conscript = sim
        .spawn_object("E2", "Russians", 13, 10, 0, &rules)
        .expect("Conscript");
    let rhino = sim
        .spawn_object("HTNK", "Russians", 13, 12, 0, &rules)
        .expect("Rhino");

    for id in [gi, grizzly, ifv] {
        own(&mut sim, id);
        discover(&mut sim, id);
    }
    for id in [conscript, rhino] {
        discover(&mut sim, id);
    }

    let assert_moved_states_unstored =
        |entity: &GameEntity, entities: &EntityStore, label: &str| {
            assert!(
                entities.parasite(entity.stable_id()).is_unlinked(),
                "{label}: parasite unlinked"
            );
            assert!(
                entities.invulnerability(entity.stable_id()).is_none(),
                "{label}: invulnerability none"
            );
            assert_eq!(
                entities.berserk(entity.stable_id()),
                BerserkState::CALM,
                "{label}: berserk calm"
            );
            assert_eq!(
                *entity.flight_attitude(),
                FlightAttitude::LEVEL,
                "{label}: flight level"
            );
            assert_eq!(entity.sinking(), SinkingState::AFLOAT, "{label}: afloat");
            assert!(!entity.is_falling_down(), "{label}: not falling");
            assert!(
                !entity.attachments().lift_is_stored_for_test(),
                "{label}: lift unstored"
            );
            assert!(
                !entities.gattling_is_stored(entity.stable_id()),
                "{label}: gattling unstored"
            );
            assert!(
                entities.low_bridge_tube_state(entity.stable_id()).is_none(),
                "{label}: tube none"
            );
            assert!(!entity.temporal_is_stored(), "{label}: temporal unstored");
            assert!(
                !entities.damage_fires_is_stored(entity.stable_id()),
                "{label}: damage_fires unstored"
            );
            assert!(
                entities.rocking(entity.stable_id()).is_none(),
                "{label}: rocking none"
            );
        };

    // Immediately after construction: non-transport ground units allocate no Attachments.
    for (label, id) in [
        ("GI", gi),
        ("Grizzly", grizzly),
        ("Conscript", conscript),
        ("Rhino", rhino),
    ] {
        let entity = sim.substrate.entities.get(id).expect("spawned unit");
        assert!(
            !entity.has_attachments(),
            "{label} must not allocate Attachments on construction"
        );
        assert_moved_states_unstored(entity, &sim.substrate.entities, label);
    }
    // IFV allocates Attachments only for its cargo hold; all 12 moved rare states stay unstored.
    assert_moved_states_unstored(
        sim.substrate.entities.get(ifv).expect("IFV"),
        &sim.substrate.entities,
        "IFV",
    );

    let grizzly_start = sim.substrate.entities.get(grizzly).unwrap().position;
    let rhino_start_hp = sim.substrate.entities.health(rhino).unwrap().current();
    let orders = [
        CommandEnvelope::new(
            allies,
            0,
            Command::Move {
                entity_id: grizzly,
                target_rx: 10,
                target_ry: 12,
            },
        ),
        CommandEnvelope::new(
            allies,
            0,
            Command::Attack {
                attacker_id: gi,
                target_id: conscript,
            },
        ),
        CommandEnvelope::new(
            allies,
            0,
            Command::Attack {
                attacker_id: ifv,
                target_id: rhino,
            },
        ),
        CommandEnvelope::new(
            soviets,
            0,
            Command::Attack {
                attacker_id: rhino,
                target_id: grizzly,
            },
        ),
    ];
    sim.advance_tick(&orders, Some(&rules), None, None, 67);
    for _ in 0..25 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
    }

    // Confirm real movement and combat actually occurred during those ticks.
    let grizzly_end = sim.substrate.entities.get(grizzly).unwrap().position;
    assert_ne!(
        (
            grizzly_start.rx(),
            grizzly_start.ry(),
            grizzly_start.sub_x(),
            grizzly_start.sub_y()
        ),
        (
            grizzly_end.rx(),
            grizzly_end.ry(),
            grizzly_end.sub_x(),
            grizzly_end.sub_y()
        ),
        "Grizzly should have moved during ticks"
    );
    let rhino_end_hp = sim.substrate.entities.health(rhino).unwrap().current();
    assert!(
        rhino_end_hp < rhino_start_hp,
        "Rhino should have taken combat damage ({rhino_end_hp} vs {rhino_start_hp})"
    );

    // After movement and combat: ordinary ground units still hold attachments == None.
    for (label, id) in [
        ("GI", gi),
        ("Grizzly", grizzly),
        ("Conscript", conscript),
        ("Rhino", rhino),
    ] {
        if let Some(entity) = sim.substrate.entities.get(id) {
            assert!(
                !entity.has_attachments(),
                "{label} must keep Attachments == None during normal movement and combat"
            );
            assert_moved_states_unstored(entity, &sim.substrate.entities, label);
            let (_, loaded) = round_trip_bytes(entity);
            assert!(
                !loaded.has_attachments(),
                "{label} stays None after wire round-trip"
            );
        }
    }
    if let Some(entity) = sim.substrate.entities.get(ifv) {
        assert_moved_states_unstored(entity, &sim.substrate.entities, "IFV after combat");
    }
}

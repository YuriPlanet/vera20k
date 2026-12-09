//! The decidable `Fire`'s shot plan ([`super::fire_plan`]) after Fire
//! refused an entry's bullet.

use vera20k_wasm_ext_abi::decide::ProjectileSpec;

use super::fire_plan::{NativeShot, launch_fire_plan};
use super::{FiredBullet, TargetKind};
use crate::sim::house_state::HouseState;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::projectile::{
    ProjectileCoord, ProjectilePayload, ProjectileTarget, ProjectileVelocity,
};
use crate::sim::world::FrameEffects;

/// An Ares firestorm wall of another House between the firer and its
/// target burns the plan's first `Inviso=` bullet (Ares `1001A940`, hook
/// `0x4688BD`). Its UnInit leaves the bullet, and so the shot's id, stored
/// until the frame's late delete (`0x00725C70`). The next entry, launched
/// from past the wall, takes an id of its own.
#[test]
fn an_entry_after_a_burnt_first_bullet_takes_its_own_id() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let (mut sim, rules, _overlays) = crate::sim::world::entry_test_fixture::fixture_with_rules(
        "[Countries]\n0=Americans\n1=Russians\n[InfantryTypes]\n2=SHOOTER\n\
         [BuildingTypes]\n1=FWALL\n\
         [SHOOTER]\nStrength=100\nSpeedType=Foot\nPrimary=GUN\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [FWALL]\nStrength=100\nFoundation=1x1\nFirestorm.Wall=yes\n\
         [GUN]\nDamage=10\nRange=10\nSpeed=100\nProjectile=INVISO\nWarhead=SA\n\
         [INVISO]\nInviso=yes\n",
    );
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let owner = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(owner, side, Some(owner), false, 0, 10));
    }
    let shooter = sim
        .spawn_object_at_height("SHOOTER", "Americans", 10, 16, 0, 0, &rules)
        .unwrap();
    sim.spawn_object_at_height("FWALL", "Russians", 13, 16, 0, 0, &rules)
        .unwrap();
    let russians = sim.interner.intern("Russians");
    sim.ares_set_firestorm_state(russians, true, &rules, None, &mut FrameEffects::default());

    let cell = |x: i32| ProjectileCoord::new(x * 256 + 128, 16 * 256 + 128, 0);
    let bullet_id = sim.substrate.allocate_stable_id();
    let shot = NativeShot {
        shooter,
        target: TargetKind::Cell(17, 16),
        target_cell: (17, 16),
        slot: 0,
        weapon: rules.weapon("GUN").unwrap(),
        weapon_name: "GUN",
        bullet_id,
        bullet: FiredBullet {
            native_unique_id: next_native_runtime_id(&mut sim.native_unique_ids),
            source_id: shooter,
            target: ProjectileTarget::looked_up_cell(sim.map.resolved_terrain.as_ref(), 17, 16),
            target_position: cell(17),
            payload: ProjectilePayload::new(
                10,
                sim.interner.intern("SA"),
                Some(sim.interner.intern("INVISO")),
                false,
            ),
            max_speed: 100,
            origin: cell(10),
            velocity: ProjectileVelocity::new(0, 0, 0),
            speed: 100,
            target_on_bridge: false,
            ares_nuke_sw: None,
        },
    };
    let native = ProjectileSpec {
        projectile_type: rules.projectile_index("INVISO").unwrap() as i32,
        weapon: -1,
        ..ProjectileSpec::default()
    };
    // Five cells east of the firer: past the wall.
    let past_wall = ProjectileSpec {
        origin: [5 * 256, 0, 0],
        ..native
    };

    let launched = launch_fire_plan(&mut sim, &rules, &shot, &[native, past_wall]);

    assert!(
        sim.projectiles.get(bullet_id).is_some(),
        "the burnt first bullet still holds the shot's id"
    );
    let [(id, 0)] = launched[..] else {
        panic!("one bullet, at the cell: {launched:?}");
    };
    assert_ne!(id, bullet_id);
}

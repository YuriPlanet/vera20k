//! Where a torpedo that runs into the shore bursts, with the Phobos switch
//! off and on (hook `0x00468C86`).

use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::arena_fixture::{clear_ground_ini, flood, rival_arena_with_size};
use crate::sim::command::Command;

const SIZE: u16 = 32;
/// The spit of land between the submarine and its target.
const SPIT: u16 = 15;
const WATER_SET: i32 = 500;

/// The torpedo's X after each frame of its run, the last one where it bursts.
fn torpedo_run(phobos: bool) -> Vec<i32> {
    let mut rules = RuleSet::from_ini(&clear_ground_ini(
        "[Water]\nBuildable=no\nFoot=0%\nTrack=0%\nFloat=100%\nHover=100%\n\
         [VehicleTypes]\n0=SUBM\n1=SHIP\n\
         [SUBM]\nStrength=600\nArmor=heavy\nSpeed=4\nROT=2\nNaval=yes\nSight=10\n\
         Primary=SubTorpedo\nSpeedType=Float\nMovementZone=Water\n\
         Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n\
         [SHIP]\nStrength=600\nArmor=heavy\nSpeed=4\nROT=2\nNaval=yes\nSight=1\n\
         SpeedType=Float\nMovementZone=Water\n\
         Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n\
         [SubTorpedo]\nDamage=100\nROF=120\nRange=9\nSpeed=25\nProjectile=Torpedo\nWarhead=Blast\n\
         [Torpedo]\nArm=2\nRanged=yes\nROT=12\nAG=yes\nAA=no\nLevel=yes\n\
         [Animations]\n0=BURST\n[Warheads]\n0=Blast\n[Blast]\nAnimList=BURST\nConventional=yes\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .unwrap();
    rules.set_phobos_for_test(phobos);
    rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[BURST]\nEnd=10\nRate=100\n",
    )));
    rules.bind_anim_frame_count_for_test("BURST", 10);
    let mut sim = rival_arena_with_size(&rules, 5, SIZE);
    let water = |x: u16| x != SPIT;
    flood(
        &mut sim,
        &rules,
        SIZE,
        (0..SIZE).flat_map(|y| (0..SIZE).filter(|&x| water(x)).map(move |x| (x, y))),
    );
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    terrain.set_projectile_water_set_base(WATER_SET);
    for y in 0..SIZE {
        for x in (0..SIZE).filter(|&x| water(x)) {
            terrain.cell_mut_for_test(x, y).unwrap().final_tile_index = WATER_SET;
        }
    }
    crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let submarine = sim
        .spawn_object("SUBM", "Americans", 12, 16, 64, &rules)
        .unwrap();
    let ship = sim
        .spawn_object("SHIP", "Russians", 19, 16, 64, &rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: submarine,
            target_id: ship,
        },
        Some(&rules),
    ));
    let mut run = Vec::new();
    for _ in 0..300 {
        let result = sim.advance_tick(&[], Some(&rules), None, None, 67);
        assert!(result.frame_committed, "{result:?}");
        if let Some((_, torpedo)) = sim.projectiles.iter().next() {
            run.push(torpedo.position_for_test().x);
        } else if !run.is_empty() {
            let (_, burst) = sim.anim_absolute_coords().next().expect("it bursts");
            assert_eq!(burst.y, 16 * 256 + 128);
            run.push(burst.x);
            break;
        }
    }
    assert_eq!(sim.substrate.entities.health(ship).unwrap().current(), 600);
    run
}

/// The original bursts it on its first step onto the land, Phobos on the next.
#[test]
fn a_torpedo_goes_one_step_further_onto_the_shore_with_phobos() {
    let on_land = |x: &&i32| **x / 256 == i32::from(SPIT);
    let original = torpedo_run(false);
    let phobos = torpedo_run(true);
    assert_eq!(original.iter().filter(on_land).count(), 1, "{original:?}");
    assert_eq!(phobos.iter().filter(on_land).count(), 2, "{phobos:?}");
    assert_eq!(phobos[..original.len()], original, "the same run");
}

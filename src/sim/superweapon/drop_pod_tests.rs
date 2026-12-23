//! Ares `Type=DropPod` through the ordered Rules reader, the launch command
//! and the DropPod locomotor (`superweapon::drop_pod`).

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::RulesLayerStack;
use crate::sim::components::DriveCoord;
use crate::sim::house_state::HouseState;
use crate::sim::world::intern_rule_type_ids;

const RULES: &str = "[General]\nDropPodAngle=0.79\n[Countries]\n0=Americans\n1=Russians\n\
 [Sides]\nAllied=Americans\nSoviet=Russians\n\
 [VehicleTypes]\n0=MTNK\n\
 [MTNK]\nStrength=300\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
 Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
 [SuperWeaponTypes]\n0=Drop\n[Drop]\nType=DropPod\nRechargeTime=1\nIsPowered=no\n\
 DropPod.Minimum=2\nDropPod.Maximum=2\nDropPod.Types=MTNK\n";

fn rules(extra: &str) -> RuleSet {
    rules_with_art(extra, "")
}

fn rules_with_art(extra: &str, art: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
    ini.merge(&IniFile::from_str(extra));
    let art = IniFile::from_str(art);
    let processed = RulesLayerStack::new(ini)
        .process_with_fixed_art(&art)
        .unwrap();
    RuleSet::from_processed_rules(&processed).unwrap()
}

fn world(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(0);
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    for (name, human) in [("Americans", true), ("Russians", false)] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, 0, Some(id), human, 2000, 10));
        construct_house_supers(
            &mut sim.interner,
            &mut sim.native_unique_ids,
            &mut sim.super_weapons,
            sim.session.binary_frame(),
            rules,
            id,
            false,
        );
    }
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    // The pod force has no base while its units are landing.
    sim.session.game_options_mut_for_test().short_game = false;
    sim.session.game_options_mut_for_test().super_weapons = true;
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    sim
}

/// `owner`'s DropPod granted and charged.
fn charge(sim: &mut Simulation, rules: &RuleSet, owner: &str) -> InternedId {
    let owner = sim.interner.get(owner).unwrap();
    let sw = sim.interner.get("Drop").unwrap();
    assert!(trigger_grant_super(
        &sim.interner,
        &sim.session,
        &mut sim.substrate,
        &sim.houses,
        &mut sim.super_weapons,
        rules,
        owner,
        sw,
        false
    ));
    let instance = sim
        .super_weapons
        .map_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&sw)
        .unwrap();
    instance.is_ready = true;
    instance.charge_start_tick = sim.session.binary_frame() as i32;
    instance.charge_duration = 1;
    sw
}

fn pods(sim: &Simulation, owner: &str) -> Vec<u64> {
    sim.substrate
        .entities
        .values()
        .filter(|entity| sim.interner.resolve(entity.owner()) == owner)
        .filter(|entity| sim.interner.resolve(entity.type_ref()) == "MTNK")
        .map(|entity| entity.stable_id())
        .collect()
}

/// Ares PickTarget (10038640, case 0x13): a computer House with an enemy
/// aims its DropPod at the nearby Foot cell of House501AC0's random cell in
/// a random zone (`RandomRanged(1, 4)`) around its base. With the radius at
/// its 0x300 floor that cell lies 0x300..0x600 leptons off the base, two to
/// six cells, and the first unit's pod is sent there. Without the arm the
/// AI finds no target and drops nothing.
#[test]
fn drop_pod_ai_targets_a_cell_in_a_zone_around_its_base() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("");
    let mut sim = world(&rules);
    let russians = sim.interner.get("Russians").unwrap();
    let americans = sim.interner.get("Americans").unwrap();
    let house = sim.houses.get_mut(&russians).unwrap();
    house.retain_base_geometry(Some((16, 16)), 0x300);
    house.set_enemy_house_for_test(Some(americans));
    charge(&mut sim, &rules, "Russians");
    super::ai_fire::try_fire(
        &mut sim,
        &rules,
        russians,
        None,
        &mut FrameEffects::default(),
    );
    let ids = pods(&sim, "Russians");
    assert_eq!(ids.len(), 2);
    assert!(ids.iter().any(|&id| {
        let landing = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.ares_drop_pod())
            .and_then(|pod| pod.destination())
            .unwrap();
        let cell = ((landing.x / 256) as u16, (landing.y / 256) as u16);
        (2..=6).contains(&cell.0.abs_diff(16).max(cell.1.abs_diff(16)))
    }));
}

/// `owner`'s charged DropPod fired at `cell`.
fn fire(sim: &mut Simulation, rules: &RuleSet, cell: (u16, u16)) {
    let sw = charge(sim, rules, "Americans");
    assert!(
        sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &crate::sim::command::Command::LaunchSuperWeapon {
                sw_type_id: sw,
                target_rx: cell.0,
                target_ry: cell.1,
            },
            rules,
            None,
            &mut FrameEffects::default(),
        )
        .is_ok()
    );
}

/// Phobos `DroppodTypeClass`: the per-type `DropPod.*` overrides read from
/// the type's own section fall back to the Ares/stock globals only where the
/// key is absent, and `none` clears a nullable entry.
#[test]
fn drop_pod_type_overrides_resolve_over_the_globals() {
    let rules = rules_with_art(
        "[MTNK]\nDropPod.Height=600\nDropPod.Angle=0.7853981633974483\n\
         DropPod.Speed=20\nDropPod.GroundAnim=PodGround,PodGround\n\
         DropPod.Puff=none\nDropPod.Trailer=PodTrail\n\
         DropPod.Trailer.SpawnDelay=4\nDropPod.Trailer.Attached=yes\n\
         DropPod.AirImage=PODCUSTOM\nDropPod.Weapon=none\n\
         DropPod.Weapon.HitLandOnly=yes\n",
        "[PodGround]\nRate=450\nLoopCount=1\n\
         [PodTrail]\nRate=450\nLoopCount=1\n",
    );
    let object = rules.object("MTNK").expect("the dropped type");
    let resolved = object.phobos_drop_pod().resolve(rules.ares_drop_pod());
    assert_eq!(resolved.height, 600);
    assert_eq!(
        f64::from_bits(resolved.angle.bits()) as f32,
        0.7853981633974483_f32
    );
    assert_eq!(resolved.speed, 20);
    assert_eq!(resolved.ground_anim, [Some("PodGround"), Some("PodGround")]);
    assert_eq!(resolved.puff, None);
    assert_eq!(resolved.trailer, Some(Some("PodTrail")));
    assert_eq!(resolved.trailer_spawn_delay, 4);
    assert!(resolved.trailer_attached);
    assert_eq!(object.phobos_drop_pod().air_image(), Some("PODCUSTOM"));
    assert_eq!(resolved.weapon, None);
    assert!(resolved.weapon_hit_land_only);
}

/// `<default>` resets a nullable key to the Ares/stock global; only `none`
/// clears it. A single `Some(None)` for both would suppress `POD`, the
/// global trailer/puff and `AtmosphereEntry` instead of falling back.
#[test]
fn drop_pod_defaults_fall_back_to_the_globals() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules_with_art(
        "[General]\nDropPodTrailer=PodTrail\n\
         [AudioVisual]\nDropPodPuff=PodPuff\nAtmosphereEntry=PodEntry\n\
         [Animations]\n0=PodTrail\n1=PodPuff\n2=PodEntry\n\
         [MTNK]\nDropPod.AirImage=<default>\nDropPod.Puff=<default>\n\
         DropPod.Trailer=<default>\nDropPod.AtmosphereEntry=<default>\n",
        "[PodTrail]\nRate=450\nLoopCount=1\n\
         [PodPuff]\nRate=450\nLoopCount=1\n\
         [PodEntry]\nRate=450\nLoopCount=1\n",
    );
    let object = rules.object("MTNK").expect("the dropped type");
    let resolved = object.phobos_drop_pod().resolve(rules.ares_drop_pod());
    assert_eq!(object.phobos_drop_pod().air_image(), Some("POD"));
    assert_eq!(resolved.puff, Some("PodPuff"));
    assert_eq!(resolved.trailer, Some(Some("PodTrail")));
    assert_eq!(resolved.atmosphere_entry, Some("PodEntry"));
}

/// Phobos' Move_To tests the landing cell, so a near-edge landing whose +X
/// entry point leaves the playfield stays a normal entry. Stock gamemd tests
/// the entry point instead and marks the same pod OutOfMap; both answers are
/// covered here so the Phobos branch does not leak into stock play.
#[test]
fn drop_pod_entry_uses_the_landing_cell_for_out_of_map() {
    let rules = rules("");
    let sim = world(&rules);
    let landing = DriveCoord {
        x: 31 * 256 + 128,
        y: 16 * 256 + 128,
        z: 0,
    };
    let angle = crate::util::native_x87::NativeF64Bits::from_bits(0.4_f64.to_bits());
    let (start, out_of_map) = super::drop_pod::drop_pod_entry(
        landing,
        100_000,
        angle,
        true,
        sim.playfield_bounds(),
        sim.resolved_terrain(),
    )
    .expect("a 0.4 radian entry has a run");
    assert!(!out_of_map);
    assert!(
        start.x > landing.x,
        "entry {} should stay on the +X side of landing {}",
        start.x,
        landing.x
    );
    let (stock_start, stock_out_of_map) = super::drop_pod::drop_pod_entry(
        landing,
        100_000,
        angle,
        false,
        sim.playfield_bounds(),
        sim.resolved_terrain(),
    )
    .expect("a 0.4 radian entry has a run");
    assert!(stock_out_of_map);
    assert!(stock_start.x < landing.x);
}

/// `DropPod.AirImage=none` is an explicit clear, distinct from the unset
/// `POD` default.
#[test]
fn drop_pod_air_image_none_clears_the_default() {
    let rules = rules("[MTNK]\nDropPod.AirImage=none\n");
    let object = rules.object("MTNK").expect("the dropped type");
    assert_eq!(object.phobos_drop_pod().air_image(), None);
}

/// `DropPod.Height=` and `DropPod.Angle=` drive Move_To's entry point: 600
/// leptons above the landing cell and 600 leptons toward +X for a 45-degree
/// run, instead of the global 1500 and near-vertical pi/2.
#[test]
fn drop_pod_height_and_angle_move_the_entry_point() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules("[MTNK]\nDropPod.Height=600\nDropPod.Angle=0.7853981633974483\n");
    let mut sim = world(&rules);
    fire(&mut sim, &rules, (12, 10));
    let ids = pods(&sim, "Americans");
    assert_eq!(ids.len(), 2);
    for &id in &ids {
        let entity = sim.substrate.entities.get(id).unwrap();
        let landing = entity
            .ares_drop_pod()
            .and_then(|pod| pod.destination())
            .expect("a pod with a destination");
        assert_eq!(
            crate::sim::movement::air_movement::current_fly_height(
                entity,
                false,
                sim.resolved_terrain()
            ),
            600
        );
        let start_x =
            i32::from(entity.position.rx()) * 256 + entity.position.sub_x().to_num::<i32>();
        assert!(
            (500..=700).contains(&(start_x - landing.x)),
            "entry run {}",
            start_x - landing.x
        );
    }
}

#[test]
fn phobos_drop_pod_trailer_spawn_delay_one_and_zero_spawn_trailers() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    for delay in [1, 0] {
        let art_text = "[PodTrail]\nRate=1\nLoopCount=4\n";
        let mut rules = rules_with_art(
            &format!(
                "[General]\nPhobos=yes\n\
                 [Animations]\n0=PodTrail\n\
                 [MTNK]\nDropPod.Trailer=PodTrail\nDropPod.Trailer.SpawnDelay={delay}\n"
            ),
            art_text,
        );
        let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(art_text));
        art.bind_anim_frame_count_for_test("PodTrail", 16);
        rules.install_art_data(art);
        assert!(rules.phobos());
        let mut sim = world(&rules);
        fire(&mut sim, &rules, (12, 10));
        let mut max_trailers = 0usize;
        for _ in 0..4 {
            let _ = sim.advance_tick(&[], Some(&rules), None, None, 67);
            let count = sim
                .anims()
                .filter(|(_, anim)| {
                    sim.interner
                        .resolve(anim.type_id())
                        .eq_ignore_ascii_case("PodTrail")
                })
                .count();
            max_trailers = max_trailers.max(count);
        }
        assert!(
            max_trailers > 0,
            "DropPod.Trailer.SpawnDelay={delay} must spawn PodTrail anims while descending"
        );
    }
}

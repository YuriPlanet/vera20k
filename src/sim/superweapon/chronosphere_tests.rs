//! The Chronosphere and the Chrono Warp on retail rules through production
//! frames: Launch cases 3 and 4 (`chronosphere`), the Teleport's
//! Chronosphere states (`movement::teleport_chrono`) and the end of the
//! piggyback.
//!
//! The frame-by-frame states, owner bytes, timers and the end frame are
//! pinned against `tools/superweapon_oracle.json` `chrono_process`, where
//! `TeleportLocomotionClass::Process @ 0x007192F0`, its TimerCheck
//! (`0x00719BF0`) and Is_Ok_To_End (`0x00719F30`) run in Unicorn through
//! the class AI's frame flow (the prologue's extra Process, the frozen
//! return, FootClass::AI's Process and its end of the piggyback). VERA runs
//! commands at the frame's tail, so the warp's first Process frame is the
//! one after the destination click.

use crate::map::resolved_terrain::test_grid;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::components::DriveCoord;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::movement::ChronoAnswer;
use crate::sim::movement::chrono_place;
use crate::sim::movement::chrono_update_position;
use crate::sim::superweapon::cell_receiver_tests::test_terrain_cell;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;

pub const SOURCE: (u16, u16) = (21, 21);
const TARGET: (u16, u16) = (40, 40);

fn retail_rules() -> Option<RuleSet> {
    retail_rules_binding(&[
        ("CHRONOAR", 20),
        ("CHRONOTG", 20),
        ("CHRONOFD", 20),
        ("WARPOUT", 20),
        ("CHRONOSK", 20),
    ])
}

/// Retail rules with `anims`' SHP frame counts bound: the lib suite loads no
/// SHP.
pub(crate) fn retail_rules_binding(anims: &[(&str, i32)]) -> Option<RuleSet> {
    let mut rules = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()?;
    for &(name, frames) in anims {
        rules.bind_anim_frame_count_for_test(name, frames);
    }
    Some(rules)
}

/// Retail rules and a flat 64x64 map ([`world_with`]).
pub fn retail_world() -> Option<(RuleSet, Simulation, InternedId)> {
    Some(world_with(retail_rules()?, 64, &[]))
}

/// `rules` and a `size`-square map, flat but for `levels`, with its zones,
/// Map Size and path grid: Americans (human) and Russians, in a
/// campaign-mode session (no multiplayer defeat gate: neither house holds a
/// building).
pub(crate) fn world_with(
    rules: RuleSet,
    size: u16,
    levels: &[((u16, u16), u8)],
) -> (RuleSet, Simulation, InternedId) {
    world_with_cells(rules, size, ("flat", levels.to_vec()), |x, y| {
        crate::map::resolved_terrain::ResolvedTerrainCell {
            level: levels
                .iter()
                .find(|(at, _)| *at == (x, y))
                .map_or(0, |&(_, level)| level),
            ..test_terrain_cell(x, y)
        }
    })
}

/// [`world_with`] over the cells `cell` builds, which `terrain_key` names.
fn world_with_cells(
    rules: RuleSet,
    size: u16,
    terrain_key: (&'static str, Vec<((u16, u16), u8)>),
    cell: impl FnMut(u16, u16) -> crate::map::resolved_terrain::ResolvedTerrainCell,
) -> (RuleSet, Simulation, InternedId) {
    let mut sim = Simulation::with_seed(17);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    for (id, side, human) in [(americans, 0, true), (russians, 1, false)] {
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
        // The native scenario constructs every stock Super for each House
        // before its map objects; provider passes never construct lazily.
        for name in &rules.super_weapon_order {
            let type_id = sim.interner.intern(name);
            sim.super_weapons
                .map_mut_for_test()
                .entry(id)
                .or_default()
                .insert(type_id, super::SuperWeaponInstance::new(type_id, id, 0));
        }
    }
    sim.session.game_options_mut_for_test().super_weapons = true;
    sim.session.set_map_width_for_test(size);
    sim.session.set_map_height_for_test(size);
    sim.install_resolved_terrain_for_new_map(test_grid(size, size, cell));
    crate::sim::arena_fixture::supply_native_map_keyed(
        &mut sim,
        ("chronosphere world", size, terrain_key),
    );
    (rules, sim, americans)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, at: (u16, u16)) -> u64 {
    sim.spawn_object_at_height(kind, owner, at.0, at.1, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} stands at {at:?}"))
}

pub fn step(sim: &mut Simulation, rules: &RuleSet) {
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), None, None, 33);
}

/// A charged Chronosphere for `owner`: its recharge timer has run out.
pub fn charge_chronosphere(sim: &mut Simulation, owner: InternedId) -> InternedId {
    charge_super(sim, owner, "ChronoSphereSpecial")
}

/// Constructs `kind` for the Americans on `cell`'s ground or bridge list at
/// `level` (a deck object 416 leptons over the ground), holding the
/// Chronosphere's warp latch when `latch` (on its Teleport), and reveals it.
pub(crate) fn place(
    sim: &mut Simulation,
    rules: &RuleSet,
    kind: &str,
    (x, y): (u16, u16),
    level: u8,
    bridge: bool,
    latch: bool,
) -> u64 {
    let deck = if bridge { 4 } else { 0 };
    let id = sim
        .construct_object_limbo_at_height(
            kind,
            "Americans",
            x,
            y,
            0,
            level + deck,
            rules,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap_or_else(|| panic!("{kind} constructs at {x},{y}"));
    let frame = sim.session.binary_frame();
    let (entity, status) = sim
        .substrate
        .entities
        .get_mut_with_status_for_test(id)
        .unwrap();
    entity.position.put_location(DriveCoord {
        x: i32::from(x) * 256 + 128,
        y: i32::from(y) * 256 + 128,
        z: i32::from(level + deck) * 104,
    });
    entity.position.set_z_for_test(level + deck);
    status.set_on_bridge_for_test(bridge);
    if latch {
        let owner = entity.owner();
        entity
            .seldom
            .drop_credit
            .set_warped_by_house_for_test(Some(owner));
        entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.teleport_runtime_mut())
            .expect("a latched Foot on its Teleport")
            .arm_chrono(crate::sim::movement::teleport_movement::ChronoWarp::new(
                DriveCoord { x: 0, y: 0, z: 0 },
                frame,
            ));
    }
    assert!(matches!(
        sim.reveal_entity_with_rules(id, rules),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
    assert_eq!(
        sim.substrate.entities.get(id).unwrap().chrono_warp_latch(),
        latch
    );
    id
}

pub(crate) use super::chronosphere::charge_super_for_test as charge_super;

/// One click as its SPECIAL_PLACE event, run at the next frame's tail.
pub fn click(sim: &mut Simulation, rules: &RuleSet, owner: InternedId, name: &str, at: (u16, u16)) {
    let sw_type_id = sim.interner.intern(name);
    sim.queue_command(CommandEnvelope::new(
        owner,
        sim.session.tick() + 1,
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx: at.0,
            target_ry: at.1,
        },
    ));
    step(sim, rules);
}

fn cell(sim: &Simulation, id: u64) -> (u16, u16) {
    let entity = sim.substrate.entities.get(id).expect("alive");
    (entity.position.rx(), entity.position.ry())
}

fn locomotors(sim: &Simulation, id: u64) -> (LocomotorKind, Option<LocomotorKind>) {
    let locomotor = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref())
        .expect("a locomotor");
    (
        locomotor.active_kind(),
        locomotor
            .piggyback()
            .as_ref()
            .map(|stash| stash.active_kind()),
    )
}

fn dead(sim: &Simulation, id: u64) -> bool {
    sim.substrate
        .entities
        .core_of(id)
        .is_none_or(|core| core.health().current() == 0 || core.status().is_dying())
}

/// The keys the chain reads, through the production reader on the retail
/// INIs.
#[cfg(tests_sim_superweapon)]
#[test]
fn retail_chrono_rules() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let sphere = rules.super_weapon("ChronoSphereSpecial").unwrap();
    assert_eq!(
        (sphere.kind, sphere.pre_click, sphere.post_click),
        (SuperWeaponKind::ChronoSphere, true, false)
    );
    let warp = rules.super_weapon("ChronoWarpSpecial").unwrap();
    // Ares LoadFromINIFile (10033370's tail) writes -1 for a handled type;
    // Fire_SW pairs it with the House's last Super (hook 4FAE72).
    let pre_dependent = if rules.ares() { -1 } else { 3 };
    assert_eq!(
        (
            warp.kind,
            warp.pre_click,
            warp.post_click,
            warp.pre_dependent
        ),
        (SuperWeaponKind::ChronoWarp, false, true, pre_dependent)
    );
    assert_eq!(rules.super_weapon_order[3], "ChronoSphereSpecial");
    assert_eq!(
        rules.super_weapon_order[super::CHRONO_WARP_SELECTION_INDEX],
        "ChronoWarpSpecial"
    );
    let general = &rules.general;
    assert_eq!(general.chrono_delay, 60);
    assert_eq!(
        (
            general.chrono_placement_anim.as_str(),
            general.chrono_blast_anim.as_str(),
            general.chrono_blast_dest_anim.as_str(),
            general.warp_out.name.as_str()
        ),
        ("CHRONOAR", "CHRONOFD", "CHRONOTG", "WARPOUT")
    );
    assert_eq!(rules.bridge_warheads.c4_name, "Super");
    // Organic Infantry unless a type says otherwise; the Chrono infantry are
    // Teleporters.
    assert!(rules.object("E1").unwrap().organic);
    let cleg = rules.object("CLEG").unwrap();
    assert!(cleg.organic && cleg.teleporter);
    assert!(!rules.object("MTNK").unwrap().organic);
}

/// A landed Harrier warped onto land gets its Fly back from the warp's END
/// and flies at its next order: FootClass::AI calls the active locomotor's
/// Process with no layer test (`0x004DA806..0x004DA877`), so the Fly
/// Process (`0x004CCB40`) takes it off although the warp left it on the
/// ground plane.
#[cfg(tests_sim_superweapon)]
#[test]
fn retail_chrono_warped_harrier_takes_off_at_its_next_order() {
    use crate::sim::movement::air_movement::current_fly_height;
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let harrier = spawn(&mut sim, &rules, "ORCA", "Americans", SOURCE);
    let height = |sim: &Simulation| {
        let (entity, status) = sim
            .substrate
            .entities
            .get_with_status(harrier)
            .expect("alive");
        current_fly_height(
            entity,
            status.on_bridge(),
            sim.map.resolved_terrain.as_ref(),
        )
    };
    assert_eq!(height(&sim), 0);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    step(&mut sim, &rules);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    assert_eq!(
        locomotors(&sim, harrier),
        (LocomotorKind::Teleport, Some(LocomotorKind::Fly))
    );
    for _ in 0..70 {
        step(&mut sim, &rules);
    }
    let entity = sim.substrate.entities.get(harrier).expect("alive");
    assert!(entity.chrono_warp().is_none());
    assert_eq!(locomotors(&sim, harrier), (LocomotorKind::Fly, None));
    assert_eq!((cell(&sim, harrier), height(&sim)), (TARGET, 0));

    let command = Command::Move {
        entity_id: harrier,
        target_rx: TARGET.0 + 8,
        target_ry: TARGET.1,
    };
    assert!(
        (sim.apply_command_with_overlays(
            crate::sim::command::CommandSender::Player(None),
            "Americans",
            &command,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ))
        .is_ok()
    );
    let mut flew = false;
    for _ in 0..30 {
        step(&mut sim, &rules);
        flew |= height(&sim) > 0;
    }
    assert!(flew, "the warped Harrier takes off");
}

/// A tank warped while on a move stays where it lands: the warp ends the
/// move, and the group's memory of its slot with it.
#[cfg(tests_sim_superweapon)]
#[test]
fn a_chrono_warp_ends_the_move_a_tank_was_on() {
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    assert!(rules.general.astar_corridor);
    sim.batch_path_searches();
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
    assert!(sim.apply_command(
        "Americans",
        &Command::Move {
            entity_id: tank,
            target_rx: 21,
            target_ry: 60,
        },
        Some(&rules),
    ));
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    step(&mut sim, &rules);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    for _ in 0..70 {
        step(&mut sim, &rules);
    }
    let landed = cell(&sim, tank);
    assert!(landed.0.abs_diff(TARGET.0).max(landed.1.abs_diff(TARGET.1)) <= 1);
    for _ in 0..300 {
        step(&mut sim, &rules);
    }
    assert_eq!(cell(&sim, tank), landed);
}

/// The locomotor chain from the active object down.
fn chain(sim: &Simulation, id: u64) -> Vec<LocomotorKind> {
    let mut kinds = Vec::new();
    let mut at = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.locomotor.as_ref());
    while let Some(locomotor) = at {
        kinds.push(locomotor.active_kind());
        at = locomotor.piggyback().as_deref();
    }
    kinds
}

/// A Chrono Miner on its own Teleport warps on a tank's frames. Arming
/// drops its NavCom (the warp's Teleport has no Marked coordinate), so the
/// NULL destinations of states 5 and 7 return before the Unit setter's
/// Teleporter arm (`0x00741A80..0x00741A9C`), and no Drive comes between.
/// The tank's frames are the native `chrono_process` rows'
/// (`retail_chrono_warp_frames_match_native_process`).
#[cfg(tests_sim_superweapon)]
#[test]
fn retail_chrono_warp_runs_an_idle_chrono_miner_on_a_tanks_frames() {
    use LocomotorKind::Teleport;
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let miner = spawn(&mut sim, &rules, "CMIN", "Americans", SOURCE);
    let beside = (SOURCE.0 + 1, SOURCE.1);
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", beside);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    let state = |sim: &Simulation, id| {
        let entity = sim.substrate.entities.get(id).unwrap();
        entity.chrono_warp().map(|warp| warp.state())
    };
    let mut ended = false;
    for frame in 1..=80 {
        step(&mut sim, &rules);
        let tank_state = state(&sim, tank);
        assert_eq!(state(&sim, miner), tank_state, "frame {frame}");
        let entity = sim.substrate.entities.get(miner).unwrap();
        assert!(entity.navigation.nav_com().is_none(), "frame {frame}");
        let expected = if tank_state.is_some() {
            vec![Teleport, Teleport]
        } else {
            vec![Teleport]
        };
        assert_eq!(chain(&sim, miner), expected, "frame {frame}");
        ended |= tank_state.is_none();
    }
    assert!(ended);
}

/// A Foot standing on the destination is killed when the warp tests the
/// cell (Update_Position `0x007183C8`), and the warp lands there.
#[cfg(tests_sim_superweapon)]
#[test]
fn retail_chrono_warp_telefrags_the_unit_at_the_destination() {
    let Some((rules, mut sim, americans)) = retail_world() else {
        return;
    };
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
    let victim = spawn(&mut sim, &rules, "HTNK", "Russians", TARGET);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
    for _ in 0..61 {
        step(&mut sim, &rules);
    }
    assert!(!dead(&sim, victim));
    step(&mut sim, &rules);
    assert!(dead(&sim, victim), "killed on the landing frame");
    assert_eq!(cell(&sim, tank), TARGET);
}

#[cfg(tests_sim_superweapon)]
#[test]
fn chronosphere_provider_loss_preserves_one_destination_for_a_map_grant() {
    let (mut rules, mut sim, owner) = world_with(chrono_edge_rules(false), 64, &[]);
    rules.general.fix_original_bugs = true;
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
    let sphere = sim.interner.get("ChronoSphereSpecial").unwrap();
    assert!(sim.trigger_grant_super_for_test(&rules, owner, sphere, true));
    click(&mut sim, &rules, owner, "ChronoSphereSpecial", SOURCE);
    assert!(!sim.super_weapons[&owner][&sphere].is_active());
    click(&mut sim, &rules, owner, "ChronoWarpSpecial", TARGET);
    assert!(sim.entities().get(tank).unwrap().chrono_warp_latch());
    assert!(!sim.super_weapons[&owner][&sphere].is_one_time());
    assert!(!sim.super_weapons[&owner][&sphere].is_active());
    let second = spawn(&mut sim, &rules, "MTNK", "Americans", (20, 21));
    click(&mut sim, &rules, owner, "ChronoWarpSpecial", (35, 35));
    assert!(!sim.entities().get(second).unwrap().chrono_warp_latch());
}

#[cfg(tests_sim_superweapon)]
#[test]
fn chronosphere_provider_loss_only_blocks_a_pending_warp_with_the_fix() {
    for fix in [false, true] {
        let Some((mut rules, mut sim, owner)) = retail_world() else {
            return;
        };
        rules.general.fix_original_bugs = fix;
        let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
        let sphere = charge_chronosphere(&mut sim, owner);
        click(&mut sim, &rules, owner, "ChronoSphereSpecial", SOURCE);
        assert_eq!(sim.super_weapons[&owner][&sphere].chrono_cell(), SOURCE);
        super::update_owned_supers(&mut sim, &rules, owner, &mut Default::default());
        let source = &sim.super_weapons[&owner][&sphere];
        assert!(!source.is_active() && !source.is_suspended());
        let warp = sim.interner.get("ChronoWarpSpecial").unwrap();
        let cancelled = sim.sound_events.iter().any(|event| {
            matches!(event, crate::sim::world::SimSoundEvent::SuperWeaponStatusChanged {
                owner: house, sw_type
            } if *house == owner && *sw_type == warp)
        });
        assert_eq!(cancelled, fix);
        if fix {
            assert!(source.placement_anim().is_none());
        }
        click(&mut sim, &rules, owner, "ChronoWarpSpecial", TARGET);
        assert_eq!(sim.entities().get(tank).unwrap().chrono_warp_latch(), !fix);
        assert_eq!(
            sim.super_weapons[&owner][&warp].chrono_cell(),
            if fix { (0, 0) } else { SOURCE }
        );
    }
}

#[cfg(tests_sim_superweapon)]
#[test]
fn chronosphere_provider_loss_with_a_second_provider() {
    let Some((mut rules, mut sim, owner)) = retail_world() else {
        return;
    };
    rules.general.fix_original_bugs = true;
    sim.power_states.map_mut_for_test().entry(owner).or_default();
    let first = sim
        .spawn_object("GACSPH", "Americans", 10, 10, 0, &rules)
        .unwrap();
    let other = sim
        .spawn_object("GACSPH", "Americans", 30, 30, 0, &rules)
        .unwrap();
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
    let sphere = charge_chronosphere(&mut sim, owner);
    click(&mut sim, &rules, owner, "ChronoSphereSpecial", SOURCE);
    sim.uninit_with_rules(first, &rules);
    sim.process_pending_delete_with(&rules, &mut Default::default(), 1, false);
    assert!(!sim.entities().contains(first));
    assert!(sim.entities().contains(other));
    assert!(sim.super_weapons[&owner][&sphere].is_active());
    click(&mut sim, &rules, owner, "ChronoWarpSpecial", TARGET);
    assert!(sim.entities().get(tank).unwrap().chrono_warp_latch());
}

/// A unit warped onto an Iron-Curtained one is killed by it (Update_Position
/// `0x0071840F`), and Update_Position's tail still puts its raw occupation
/// down (`0x0071872C..0x00718789`) after the kill's UnInit took it off the
/// map, so its vehicle bit stays behind with nobody to clear it: an
/// invisible obstacle. Under Fix Original Gameplay Bugs the tail skips the
/// put for a dead owner, as Phobos's
/// `TeleportLocomotionClass_MakeRoom_OccupationFix` (hook `0x71872C`).
#[cfg(tests_sim_superweapon)]
#[test]
fn fix_original_bugs_a_chrono_warp_killed_by_the_iron_curtain_leaves_no_mark() {
    for fix in [false, true] {
        let Some(mut rules) = retail_rules() else {
            return;
        };
        rules.general.fix_original_bugs = fix;
        assert_eq!(rules.chrono_walk_skips_dead_owner_mark(), fix);
        let (rules, mut sim, americans) = world_with(rules, 64, &[]);
        let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
        let victim = spawn(&mut sim, &rules, "HTNK", "Russians", TARGET);
        let frame = sim.session.binary_frame();
        crate::sim::superweapon::invulnerability::apply_invulnerability(
            sim.substrate.entities.get_mut(victim).unwrap(),
            frame,
            10_000,
            crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
        );
        charge_chronosphere(&mut sim, americans);
        click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
        click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
        for _ in 0..90 {
            step(&mut sim, &rules);
        }
        assert!(dead(&sim, tank), "the Iron Curtain kills the warped tank");
        assert!(!dead(&sim, victim));
        // The tail puts the mark at the coordinate the tank left: off, its
        // vehicle bit stays there with no one on the cell.
        assert_eq!(
            sim.substrate
                .raw_cell_occupation
                .ground_bits(SOURCE.0, SOURCE.1),
            if fix { 0 } else { 0x20 },
            "fix {fix}"
        );
    }
}

/// A tank warped onto a building that fills the island it stands on: the
/// original looks for a free cell in the zone the tank leaves and lands it
/// there, on the wrong side of the water. The 9.5.4 client looks on the island
/// and, when it has no room, leaves the tank where it was.
#[cfg(tests_sim_superweapon)]
#[test]
fn a_recorded_client_warps_to_the_landing_zone_or_not_at_all() {
    use crate::rules::cncnet_client::CncnetClient;
    use crate::rules::recording_rules::RecordingRules;
    let land = |client: Option<CncnetClient>, shore: u16| {
        let mut rules = retail_rules()?;
        rules.set_recording_for_test(client.map(RecordingRules::new));
        let island = TARGET.0 - shore..=TARGET.0 + shore;
        let (rules, mut sim, americans) =
            world_with_cells(rules, 64, ("island", vec![((shore, 0), 0)]), |x, y| {
                let mut cell = test_terrain_cell(x, y);
                let moat = TARGET.0 - 12..=TARGET.0 + 12;
                let on_island = island.contains(&x) && island.contains(&y);
                if moat.contains(&x) && moat.contains(&y) && !on_island {
                    let water = crate::rules::terrain_rules::LandType::Water.as_index();
                    cell.land_type = water;
                    cell.base_land_type = water;
                    cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
                    cell.ground_walk_blocked = true;
                    cell.base_ground_walk_blocked = true;
                }
                cell
            });
        let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
        spawn(&mut sim, &rules, "GAPILL", "Russians", TARGET);
        charge_chronosphere(&mut sim, americans);
        click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
        click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
        // Two states run in a frame: a refused owner asks again in state 3
        // before it lands in 4, one that stays goes straight on from 2.
        let mut states = Vec::new();
        for _ in 0..200 {
            step(&mut sim, &rules);
            let warp = sim.substrate.entities.get(tank).unwrap().chrono_warp();
            states.extend(warp.map(|warp| warp.state()));
        }
        assert!(!dead(&sim, tank));
        assert_eq!(locomotors(&sim, tank), (LocomotorKind::Drive, None));
        let (x, y) = cell(&sim, tank);
        let asked = states.iter().rposition(|&state| state == 2).unwrap();
        assert_eq!(states[asked + 1], if (x, y) == SOURCE { 5 } else { 4 });
        Some(if (x, y) == SOURCE {
            "stays"
        } else if island.contains(&x) && island.contains(&y) {
            "island"
        } else {
            "mainland"
        })
    };
    for (client, shore, expected) in [
        (None, 2, "mainland"),
        (None, 0, "mainland"),
        (Some(CncnetClient::V9_5_3), 2, "mainland"),
        (Some(CncnetClient::V9_5_3), 0, "mainland"),
        (Some(CncnetClient::V9_5_4), 2, "island"),
        (Some(CncnetClient::V9_5_4), 0, "stays"),
    ] {
        let Some(landed) = land(client, shore) else {
            return;
        };
        assert_eq!(landed, expected, "{client:?}, shore {shore}");
    }
}

/// Two Foots on the destination: vanilla reads each object's successor
/// after its kill (`0x0071842F`), which the first one's UnInit has cleared,
/// so the walk ends and the second lives. Ares's MakeRoom (`1004B980`) read
/// it before the kill and kills both.
#[cfg(tests_sim_superweapon)]
#[test]
fn ares_make_room_reads_each_successor_before_the_kill() {
    const RULES: &str = "\
[CombatDamage]\nC4Warhead=Super\n\
[VehicleTypes]\n0=MTNK\n\
[Warheads]\n0=Super\n\
[Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n";
    for ares in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares);
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(RULES))
            .expect("make-room rules");
        assert_eq!(rules.ares(), ares);
        let (rules, mut sim, _) = world_with(rules, 64, &[]);
        let owner = place(&mut sim, &rules, "MTNK", SOURCE, 0, false, false);
        for _ in 0..2 {
            place(&mut sim, &rules, "MTNK", TARGET, 0, false, false);
        }
        let listed: Vec<_> = sim
            .cell_objects(
                TARGET,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            )
            .collect();
        let [
            crate::sim::occupancy::CellObjectMember::Entity(first),
            crate::sim::occupancy::CellObjectMember::Entity(second),
        ] = listed[..]
        else {
            panic!("two Foots on the destination: {listed:?}");
        };
        let coord = DriveCoord {
            x: i32::from(TARGET.0) * 256 + 128,
            y: i32::from(TARGET.1) * 256 + 128,
            z: 0,
        };
        chrono_update_position(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.terrain_objects,
            &sim.map,
            sim.session.binary_frame(),
            owner,
            coord,
            ChronoAnswer::WarpOut,
            &rules,
        );
        assert!(
            !sim.substrate.call_follow_ups.is_empty(),
            "the first kill's notes stop the walk"
        );
        sim.apply_call_follow_ups_for_test(&rules);
        assert!(dead(&sim, first));
        assert_eq!(dead(&sim, second), ares, "Ares {ares}");
    }
}

/// The Teleport's Chronosphere states frame by frame against the native
/// `chrono_process` rows: from the first frame after Launch case 4, each
/// frame's state, owner bytes (`+0x270`, `+0x271`, `+0x27C`), timer and
/// ChronoDelay (`+0x284`), the landing frame (Update_Position's placement)
/// and the frame the piggyback ends. A building on the destination makes
/// one blocked Update_Position; the oracle's twice-blocked row needs a
/// nearby cell that blocks too, which this map cannot build.
#[cfg(tests_sim_superweapon)]
#[test]
fn retail_chrono_warp_frames_match_native_process() {
    if retail_rules().is_none() {
        return;
    }
    let oracle: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/superweapon_oracle.json")).unwrap();
    let int = |value: &serde_json::Value| value.as_i64().unwrap();
    let mut replayed = 0;
    for row in oracle["chrono_process"].as_array().unwrap() {
        let blocks = int(&row["blocks"]);
        if blocks > 1 {
            continue;
        }
        let (mut rules, mut sim, americans) = retail_world().unwrap();
        rules.general.chrono_delay = int(&row["chrono_delay"]) as i32;
        let tank = spawn(&mut sim, &rules, "MTNK", "Americans", SOURCE);
        if blocks == 1 {
            spawn(&mut sim, &rules, "GAPOWR", "Russians", TARGET);
        }
        sim.substrate
            .entities
            .get_mut(tank)
            .unwrap()
            .set_chrono_warp_delay(int(&row["stale_delay"]) as i32);
        charge_chronosphere(&mut sim, americans);
        click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
        click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
        let origin = sim.session.binary_frame() as i64;
        let frames = row["frames"].as_array().unwrap();
        let landing = frames
            .iter()
            .find(|frame| {
                frame["calls"].as_array().unwrap().iter().any(|call| {
                    call[3]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|event| event[0] == "set_location")
                })
            })
            .map(|frame| int(&frame["frame"]))
            .unwrap();
        let ended = int(&row["ended"]);
        let mut expected = &frames[0];
        let mut landed = None;
        for frame in 0..=ended {
            step(&mut sim, &rules);
            if let Some(next) = frames.iter().find(|row| int(&row["frame"]) == frame) {
                expected = next;
            }
            let (entity, status) = sim.substrate.entities.get_with_status(tank).unwrap();
            if landed.is_none() && cell(&sim, tank) != SOURCE {
                landed = Some(frame);
            }
            if frame == ended {
                assert!(entity.chrono_warp().is_none(), "{row}: ended at {frame}");
                break;
            }
            let warp = entity.chrono_warp().expect("still warping");
            let timer = warp.timer();
            let actual = serde_json::json!({
                "state": warp.state(),
                "warped_out": u8::from(status.is_warped_out()),
                "warping_in": u8::from(entity.is_warping_in()),
                "latched": u8::from(entity.chrono_warp_latch()),
                "timer": [i64::from(timer.start_frame()) - origin, timer.duration()],
                "delay": entity.chrono_warp_delay(),
            });
            for key in [
                "state",
                "warped_out",
                "warping_in",
                "latched",
                "timer",
                "delay",
            ] {
                assert_eq!(
                    actual[key], expected[key],
                    "{key} at frame {frame} of {row}"
                );
            }
        }
        assert_eq!(landed, Some(landing), "{row}");
        replayed += 1;
    }
    assert_eq!(replayed, 4);
}

/// Update_Position (`chrono_update_position` and `chrono_place`) against the
/// native `chrono_update_position` rows, each rebuilt on the retail map: the
/// owner armed by the two clicks, the row's levels, bridge flags, victims, Iron
/// Curtain, OnBridge, Marked and `+0x288`; then the answer, who died, the new
/// `+0x288`, Marked and OnBridge. A blocked row's nearby cell is the one VERA's
/// search picks in that world on this frame (the search draws from its pool by
/// frame), which the oracle's stub answers. Rows this map cannot build are left
/// out: an object on the bridge list, two objects in one cell, a blocked bridge
/// cell's search, and the MovementZone remap (the search's input).
#[cfg(tests_sim_superweapon)]
#[test]
#[ignore = "slow; run when changing what it covers"]
fn retail_chrono_update_position_matches_native_rows() {
    if retail_rules().is_none() {
        return;
    }
    let oracle: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/superweapon_oracle.json")).unwrap();
    let int = |value: &serde_json::Value| value.as_i64().unwrap() as i32;
    let coord = |value: &serde_json::Value| DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    };
    let mut replayed = 0;
    for row in oracle["chrono_update_position"].as_array().unwrap() {
        let place = row["place"].as_bool().unwrap();
        let objects = row["objects"].as_array().unwrap();
        let cells = row["cells"].as_array().unwrap();
        let mut occupied = std::collections::BTreeSet::new();
        let buildable = int(&row["mz"]) == 0
            && objects.iter().all(|object| object[2] == "ground")
            && objects
                .iter()
                .all(|object| occupied.insert(object[1].to_string()))
            && (place || cells.iter().all(|cell| int(&cell[3]) == 0));
        if !buildable {
            continue;
        }
        let (rules, mut sim, americans) = retail_world().unwrap();
        if let Some(terrain) = sim.map.resolved_terrain.as_mut() {
            for cell in cells {
                let index = terrain
                    .index(int(&cell[0]) as u16, int(&cell[1]) as u16)
                    .unwrap();
                terrain.cells_mut_for_test()[index].level = int(&cell[2]) as u8;
                terrain.cells_mut_for_test()[index].bridge_facts.raw_flags = int(&cell[3]) as u32;
            }
        }
        sim.map.zone_grid = None;
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let owner_type = if row["owner"] == "infantry" {
            "CLEG"
        } else {
            "MTNK"
        };
        let owner = spawn(&mut sim, &rules, owner_type, "Americans", SOURCE);
        let mut victims = Vec::new();
        for object in objects {
            let name = object[0].as_str().unwrap();
            let at = (int(&object[1][0]) as u16, int(&object[1][1]) as u16);
            let id = spawn(&mut sim, &rules, name, "Russians", at);
            // Only an infantryman's coordinate enters the test.
            if int(&object[3]) == 0xF {
                let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
                assert_eq!(
                    crate::sim::movement::ground_pose::object_get_coords(
                        entity,
                        status.on_bridge(),
                        sim.map.resolved_terrain.as_ref()
                    ),
                    coord(&object[6]),
                    "{name} of {row}"
                );
            }
            if object[5].as_bool().unwrap() {
                let frame = sim.session.binary_frame();
                crate::sim::superweapon::invulnerability::apply_invulnerability(
                    sim.substrate.entities.get_mut(id).unwrap(),
                    frame,
                    10_000,
                    crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
                );
            }
            victims.push((name, id));
        }
        charge_chronosphere(&mut sim, americans);
        click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
        click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
        let target = coord(&row["coord"]);
        let (entity, status) = sim
            .substrate
            .entities
            .get_mut_with_status_for_test(owner)
            .unwrap();
        status.set_on_bridge_for_test(row["on_bridge"].as_bool().unwrap());
        let runtime = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.teleport_runtime_mut())
            .unwrap();
        runtime.chrono_mut().unwrap().set_destination(target);
        if !row["marked"].is_null() {
            runtime.set_resolved_destination(coord(&row["marked"]));
        }

        let answer = if place {
            chrono_place(&mut sim.substrate, &sim.map, owner, target, &rules);
            true
        } else {
            chrono_update_position(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &mut sim.substrate,
                &mut sim.interner,
                &sim.terrain_objects,
                &sim.map,
                sim.session.binary_frame(),
                owner,
                target,
                ChronoAnswer::WarpOut,
                &rules,
            );
            sim.apply_call_follow_ups_for_test(&rules);
            // State 2's arm takes the answer, inline or behind a kill's
            // notes (`0x0071991D`): state 4 when the owner landed, else 3.
            let warp = sim
                .substrate
                .entities
                .get(owner)
                .and_then(|entity| entity.chrono_warp());
            warp.expect("the owner's warp").state() == 4
        };

        assert_eq!(u8::from(answer), int(&row["result"]) as u8, "{row}");
        let killed: Vec<&str> = row["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|event| event[0] == "damage")
            .map(|event| event[1].as_str().unwrap())
            .collect();
        assert_eq!(
            dead(&sim, owner),
            killed.contains(&"owner"),
            "owner of {row}"
        );
        for (name, id) in victims {
            assert_eq!(dead(&sim, id), killed.contains(&name), "{name} of {row}");
        }
        let (entity, status) = sim.substrate.entities.get_with_status(owner).unwrap();
        let runtime = entity
            .locomotor
            .as_ref()
            .and_then(|locomotor| locomotor.teleport_runtime())
            .unwrap();
        assert_eq!(
            runtime.chrono().unwrap().destination(),
            coord(&row["destination_after"]),
            "+0x288 of {row}"
        );
        assert_eq!(
            runtime
                .resolved_destination()
                .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 }),
            coord(&row["marked_after"]),
            "Marked of {row}"
        );
        assert_eq!(
            u8::from(status.on_bridge()),
            int(&row["on_bridge_after"]) as u8,
            "OnBridge of {row}"
        );
        replayed += 1;
    }
    assert_eq!(replayed, 14);
}

/// Launch case 4's destination (`+0x288`) against the native
/// `chrono_destination` rows: a Grizzly (Unit) or a Chrono Legionnaire in
/// the source block, on the row's levels and bridge flags, warped from
/// (21, 21) to (40, 40).
// Stock Launch case 4's arming (0x006CC91D..0x006CCCA8); installed Ares
// replaces it with SW_ChronoWarp's lambda 1006F4D0, which forces every Foot's
// track to its own coordinates and moves those by the cell offset. Ares
// coverage: `ares_stock_types_tests`.
#[cfg(tests_sim_superweapon)]
#[test]
#[ignore = "slow; CI runs it"]
fn retail_chrono_warp_destinations_match_native_rows() {
    if retail_rules().is_none() {
        return;
    }
    let oracle: serde_json::Value =
        serde_json::from_str(crate::test_fixture::text("tools/superweapon_oracle.json")).unwrap();
    let int = |value: &serde_json::Value| value.as_i64().unwrap() as i32;
    let coord = |value: &serde_json::Value| DriveCoord {
        x: int(&value[0]),
        y: int(&value[1]),
        z: int(&value[2]),
    };
    let rows = oracle["chrono_destination"].as_array().unwrap();
    for row in rows {
        assert_eq!(
            (int(&row["src"][0]), int(&row["src"][1])),
            (i32::from(SOURCE.0), i32::from(SOURCE.1))
        );
        assert_eq!(
            (int(&row["target"][0]), int(&row["target"][1])),
            (i32::from(TARGET.0), i32::from(TARGET.1))
        );
        let (rules, mut sim, americans) = retail_world().unwrap();
        if let Some(terrain) = sim.map.resolved_terrain.as_mut() {
            for cell in row["cells"].as_array().unwrap() {
                let index = terrain
                    .index(int(&cell[0]) as u16, int(&cell[1]) as u16)
                    .unwrap();
                terrain.cells_mut_for_test()[index].level = int(&cell[2]) as u8;
                terrain.cells_mut_for_test()[index].bridge_facts.raw_flags = int(&cell[3]) as u32;
            }
        }
        sim.map.zone_grid = None;
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let infantry = int(&row["what"]) == 0xF;
        let at = (
            (i32::from(SOURCE.0) + int(&row["offset"][0])) as u16,
            (i32::from(SOURCE.1) + int(&row["offset"][1])) as u16,
        );
        let id = spawn(
            &mut sim,
            &rules,
            if infantry { "CLEG" } else { "MTNK" },
            "Americans",
            at,
        );
        // Only a non-Unit's own coordinate enters the destination.
        if infantry {
            let (entity, status) = sim.substrate.entities.get_with_status(id).unwrap();
            assert_eq!(
                crate::sim::movement::ground_pose::object_get_coords(
                    entity,
                    status.on_bridge(),
                    sim.map.resolved_terrain.as_ref()
                ),
                coord(&row["coords"]),
                "{row}"
            );
        }
        charge_chronosphere(&mut sim, americans);
        click(&mut sim, &rules, americans, "ChronoSphereSpecial", SOURCE);
        click(&mut sim, &rules, americans, "ChronoWarpSpecial", TARGET);
        let warp = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.chrono_warp())
            .unwrap_or_else(|| panic!("warping: {row}"));
        assert_eq!(warp.destination(), coord(&row["destination"]), "{row}");
    }
    assert_eq!(rows.len(), 8);
}

/// Minimal self-contained Chronosphere, tank and Chrono Legionnaire rules so
/// edge-bounds regression tests always run without needing extracted retail
/// `ini/` files.
fn chrono_edge_rules(ares: bool) -> RuleSet {
    chrono_rules_with(ares, "")
}

/// [`chrono_edge_rules`] with the `extra` sections.
fn chrono_rules_with(ares: bool, extra: &str) -> RuleSet {
    const RULES: &str = "\
[General]\nChronoDelay=4\n\
[CombatDamage]\nC4Warhead=Super\n\
[SuperWeaponTypes]\n\
0=NukeSpecial\n\
1=IronCurtainSpecial\n\
2=LightningStormSpecial\n\
3=ChronoSphereSpecial\n\
4=ChronoWarpSpecial\n\
[ChronoSphereSpecial]\n\
Type=ChronoSphere\nAction=ChronoSphere\nPreClick=yes\nIsPowered=no\nRechargeTime=1\n\
[ChronoWarpSpecial]\n\
Type=ChronoWarp\nAction=ChronoWarp\nPostClick=yes\nPreDependent=ChronoSphere\nIsPowered=no\nRechargeTime=1\n\
[InfantryTypes]\n0=CLEG\n\
[VehicleTypes]\n0=MTNK\n\
[Warheads]\n0=Super\n\
[Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nROT=5\nSelectable=yes\nSpeedType=Track\nMovementZone=Normal\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[CLEG]\nStrength=125\nArmor=none\nSpeed=4\nSelectable=yes\nTeleporter=yes\nOrganic=yes\n\
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n";
    let _ares = crate::rules::ares_switch::read_ares_way(ares);
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&format!(
        "{RULES}{extra}"
    )))
    .expect("chrono edge rules");
    assert_eq!(rules.ares(), ares);
    rules
}

/// Build a 64x64 flat world with a realistic isometric PlayfieldBounds whose
/// edges leave visible margin cells outside all four borders of the diamond
/// (`low = 36`, `high = 86`, `left = 28`, `right = 28` at level 0).
fn edge_playfield_world(
    ares: bool,
    levels: &[((u16, u16), u8)],
) -> (
    RuleSet,
    Simulation,
    InternedId,
    crate::sim::cell_rect::PlayfieldBounds,
) {
    let rules = chrono_edge_rules(ares);
    let (rules, mut sim, americans) = world_with(rules, 64, levels);
    let bounds =
        crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(32, 2, 2, 28, 24);
    sim.set_playfield_bounds_for_test(Some(bounds));
    let terrain = sim.map.resolved_terrain.as_ref().unwrap();
    let grid = crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain);
    sim.map.zone_grid = Some(
        crate::sim::pathfinding::zone_map::ZoneGrid::build_with_native_map_context(
            &grid,
            terrain,
            &[],
            Some((32, 32)),
            Some(bounds),
        )
        .into(),
    );
    (rules, sim, americans, bounds)
}

#[cfg(tests_sim_superweapon)]
#[test]
fn chrono_warp_at_top_right_corner_and_bottom_edge_keeps_all_rows_in_playfield_and_movable() {
    use crate::sim::cell_rect::cell_is_in_playfield_height_aware;
    use std::collections::BTreeSet;

    // Source center well inside the diamond: sum = 60 in (36, 86], diff = 0 in (-28, 28).
    let source = (30u16, 30u16);
    // Two rows of 5 tanks (top row + middle row), matching the bug report layout.
    let offsets: [(i16, i16); 5] = [(-1, -1), (0, -1), (-1, 0), (0, 0), (1, 0)];

    // Cases where naive `target + offset` spills outside PlayfieldBounds:
    // 1. Top-right corner inside playfield: (32, 5) has sum=37, diff=27; top row spills past top/right.
    // 2. Top margin outside playfield (camera headroom): (20, 14) has sum=34 <= 36.
    // 3. Bottom edge inside playfield with bottom row: (43, 43) has sum=86; bottom row spills past high=86.
    let scenarios: &[(&str, (u16, u16), &[(i16, i16)], (u16, u16))] = &[
        ("top-right corner", (32, 5), &offsets, (30, 15)),
        ("top off-playfield margin", (20, 14), &offsets, (26, 22)),
        (
            "bottom edge",
            (43, 43),
            &[(-1, 0), (0, 0), (1, 0), (0, 1), (1, 1)],
            (35, 35),
        ),
    ];

    for ares in [false, true] {
        for &(label, target, unit_offsets, move_goal) in scenarios {
            let (rules, mut sim, americans, bounds) = edge_playfield_world(ares, &[]);
            let tanks: Vec<u64> = unit_offsets
                .iter()
                .map(|&(ox, oy)| {
                    spawn(
                        &mut sim,
                        &rules,
                        "MTNK",
                        "Americans",
                        ((source.0 as i16 + ox) as u16, (source.1 as i16 + oy) as u16),
                    )
                })
                .collect();
            for &id in &tanks {
                assert!(
                    sim.substrate.entities.in_playfield(id),
                    "{label} (ares={ares}): spawned tank starts in playfield"
                );
            }

            charge_chronosphere(&mut sim, americans);
            click(&mut sim, &rules, americans, "ChronoSphereSpecial", source);
            step(&mut sim, &rules);
            click(&mut sim, &rules, americans, "ChronoWarpSpecial", target);
            // Warp-out is 60 frames plus short ChronoDelay (4) plus settle frames.
            for _ in 0..85 {
                step(&mut sim, &rules);
            }

            let mut landed_cells = BTreeSet::new();
            let mut relative_positions = Vec::new();
            let anchor = cell(&sim, tanks[0]);
            for &id in &tanks {
                assert!(
                    !dead(&sim, id),
                    "{label} (ares={ares}): tank {id} must survive warp without self-telefrag"
                );
                let (entity, status) = sim.substrate.entities.get_with_status(id).expect("alive");
                assert!(
                    entity.chrono_warp().is_none(),
                    "{label} (ares={ares}): warp finished for tank {id}"
                );
                let at = (entity.position.rx(), entity.position.ry());
                assert!(
                    (i32::from(at.0) - i32::from(source.0)).abs() > 3
                        || (i32::from(at.1) - i32::from(source.1)).abs() > 3,
                    "{label} (ares={ares}): tank {id} must actually warp near {target:?}, still at {at:?}"
                );
                assert!(
                    cell_is_in_playfield_height_aware(
                        (i32::from(at.0), i32::from(at.1)),
                        Some(bounds),
                        sim.map.resolved_terrain.as_ref(),
                    ),
                    "{label} (ares={ares}): tank {id} landed outside playfield at {at:?}"
                );
                assert!(
                    status.in_playfield(),
                    "{label} (ares={ares}): tank {id} lost in_playfield (would be unselectable) at {at:?}"
                );
                assert!(
                    landed_cells.insert(at),
                    "{label} (ares={ares}): duplicate landing cell {at:?}"
                );
                relative_positions.push((
                    i32::from(at.0) - i32::from(anchor.0),
                    i32::from(at.1) - i32::from(anchor.1),
                ));
            }
            let expected_relative: Vec<(i32, i32)> = unit_offsets
                .iter()
                .map(|&(ox, oy)| {
                    (
                        i32::from(ox) - i32::from(unit_offsets[0].0),
                        i32::from(oy) - i32::from(unit_offsets[0].1),
                    )
                })
                .collect();
            assert_eq!(
                relative_positions, expected_relative,
                "{label} (ares={ares}): formation preserved"
            );

            // Issue Move orders to every tank and confirm none are stuck.
            let before_cells: Vec<(u16, u16)> = tanks.iter().map(|&id| cell(&sim, id)).collect();
            for &id in &tanks {
                let cmd = Command::Move {
                    entity_id: id,
                    target_rx: move_goal.0,
                    target_ry: move_goal.1,
                };
                assert!(
                    sim.apply_command_with_overlays(
                        crate::sim::command::CommandSender::Player(None),
                        "Americans",
                        &cmd,
                        &rules,
                        None,
                        &mut crate::sim::world::FrameEffects::default(),
                    )
                    .is_ok(),
                    "{label} (ares={ares}): move order accepted for tank {id}"
                );
            }
            for _ in 0..180 {
                step(&mut sim, &rules);
            }
            for (&id, &before) in tanks.iter().zip(&before_cells) {
                let after = cell(&sim, id);
                let (entity, hot) = sim.substrate.entities.get_with_hot(id).unwrap();
                let status = hot.status();
                assert_ne!(
                    after,
                    before,
                    "{label} (ares={ares}): tank {id} stuck at {before:?} (in_playfield={}, nav_com={:?}, mission={:?}, all_after={:?})",
                    status.in_playfield(),
                    entity.navigation.nav_com(),
                    hot.mission().effective(),
                    tanks.iter().map(|&t| cell(&sim, t)).collect::<Vec<_>>(),
                );
                assert!(
                    status.in_playfield(),
                    "{label} (ares={ares}): tank {id} remained in playfield after moving"
                );
            }
        }
    }
}

#[cfg(tests_sim_superweapon)]
#[test]
fn chrono_warp_respects_height_aware_top_edge_and_leaves_interior_targets_unshifted() {
    use crate::sim::cell_rect::cell_is_in_playfield_height_aware;

    // Raise a plateau around the top edge (x in 15..25, y in 15..25) to level 4,
    // which shifts `low` from 36 to 40 (requiring `x + y >= 41`).
    let mut raised = Vec::new();
    for x in 15..=25u16 {
        for y in 15..=25u16 {
            raised.push(((x, y), 4u8));
        }
    }
    let (rules, mut sim, americans, bounds) = edge_playfield_world(false, &raised);
    let source = (30u16, 30u16);
    let top_tank = spawn(&mut sim, &rules, "MTNK", "Americans", (29, 29));
    let mid_tank = spawn(&mut sim, &rules, "MTNK", "Americans", (30, 30));

    // Target (20, 20) has sum=40: inside at level 0, but OUTSIDE at level 4!
    let target = (20u16, 20u16);
    assert!(
        !cell_is_in_playfield_height_aware(
            (i32::from(target.0), i32::from(target.1)),
            Some(bounds),
            sim.map.resolved_terrain.as_ref(),
        ),
        "raised plateau cell is outside height-aware playfield"
    );
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", source);
    step(&mut sim, &rules);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", target);
    for _ in 0..85 {
        step(&mut sim, &rules);
    }
    for id in [top_tank, mid_tank] {
        let (entity, status) = sim.substrate.entities.get_with_status(id).expect("alive");
        let at = (entity.position.rx(), entity.position.ry());
        assert!(
            cell_is_in_playfield_height_aware(
                (i32::from(at.0), i32::from(at.1)),
                Some(bounds),
                sim.map.resolved_terrain.as_ref(),
            ),
            "tank {id} landed outside height-aware playfield at {at:?}"
        );
        assert!(status.in_playfield(), "tank {id} stayed in_playfield");
    }

    // Interior target well inside PlayfieldBounds: zero shift, exact offset preserved.
    let (rules, mut sim, americans, _) = edge_playfield_world(false, &[]);
    let tank_a = spawn(&mut sim, &rules, "MTNK", "Americans", (29, 29));
    let tank_b = spawn(&mut sim, &rules, "MTNK", "Americans", (30, 30));
    let interior = (35u16, 35u16);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", source);
    step(&mut sim, &rules);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", interior);
    for _ in 0..85 {
        step(&mut sim, &rules);
    }
    assert_eq!(cell(&sim, tank_a), (34, 34));
    assert_eq!(cell(&sim, tank_b), (35, 35));
}

#[cfg(tests_sim_superweapon)]
#[test]
fn chrono_warp_onto_lower_ground_takes_the_nearest_shift() {
    // The top margin (x + y <= 36) stands at level 4 and the playfield below
    // it at level 0. The analytic estimate reads the margin's own height and
    // asks for x + y >= 41, but a level-0 cell needs only x + y >= 37, so the
    // nearest shift that brings (17, 17) inside is (1, 2), not (2, 3).
    let mut raised = Vec::new();
    for x in 0..64u16 {
        for y in 0..64u16 {
            if x + y <= 36 {
                raised.push(((x, y), 4u8));
            }
        }
    }
    let (rules, mut sim, americans, _) = edge_playfield_world(false, &raised);
    let source = (30u16, 30u16);
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", source);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", source);
    step(&mut sim, &rules);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", (17, 17));
    for _ in 0..85 {
        step(&mut sim, &rules);
    }
    assert_eq!(cell(&sim, tank), (18, 19));
    assert!(
        sim.substrate
            .entities
            .status(tank)
            .expect("alive")
            .in_playfield()
    );
}

#[cfg(tests_sim_superweapon)]
#[test]
fn chrono_clamp_takes_the_nearest_cell_no_other_foot_lands_on() {
    use std::collections::BTreeSet;

    let (_, sim, _, bounds) = edge_playfield_world(false, &[]);
    let terrain = sim.map.resolved_terrain.as_ref();
    let clamp = |cell: (i32, i32), claimed: &BTreeSet<(i32, i32)>| {
        super::chronosphere::clamp_unit_cell_into_playfield(Some(bounds), terrain, cell, claimed)
    };
    // (17, 17) has x + y = 34 and the playfield starts at 37.
    assert_eq!(clamp((17, 17), &BTreeSet::new()), Some((18, 19)));
    // A Foot that lands on (18, 19) where it was sent keeps that cell.
    assert_eq!(clamp((17, 17), &BTreeSet::from([(18, 19)])), Some((19, 18)));
    // A cell already inside is left alone.
    assert_eq!(clamp((30, 30), &BTreeSet::new()), None);
    // The walk's first claimed cells: the shifted destinations inside.
    assert_eq!(
        super::chronosphere::destinations_in_playfield(
            Some(bounds),
            terrain,
            (17, 17),
            (18, 19),
            &[(16, 16), (17, 17), (2, 2)],
        ),
        BTreeSet::from([(18, 19)])
    );
}

#[cfg(tests_sim_superweapon)]
#[test]
fn chrono_warp_predicts_a_negative_coordinate_by_its_floor_cell() {
    // Target (0, 33): the Legionnaire one cell left of the source lands left
    // of x = 0, in cell -1 by floor but 0 by truncation. The playfield needs
    // x + y >= 37 and x - y >= -27 (`edge_playfield_world`), so for
    // (-1, 33) and the tank's (0, 33) the nearest shift is (6, -1).
    // Truncation would pick (5, -1) and leave the Legionnaire on (4, 32),
    // outside.
    let (rules, mut sim, americans, _) = edge_playfield_world(false, &[]);
    let source = (30u16, 30u16);
    let legionnaire = spawn(&mut sim, &rules, "CLEG", "Americans", (29, 30));
    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", source);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", source);
    step(&mut sim, &rules);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", (0, 33));
    for _ in 0..85 {
        step(&mut sim, &rules);
    }
    assert_eq!(cell(&sim, legionnaire), (5, 32));
    assert_eq!(cell(&sim, tank), (6, 32));
    for id in [legionnaire, tank] {
        assert!(
            sim.substrate
                .entities
                .status(id)
                .expect("alive")
                .in_playfield()
        );
    }
}

fn recording() -> Option<crate::rules::recording_rules::RecordingRules> {
    Some(crate::rules::recording_rules::RecordingRules::new(
        crate::rules::cncnet_client::CncnetClient::V9_5_3,
    ))
}

/// Units warped to the top margin, outside the playfield, land there in a
/// recorded match, each at its own offset, and stop counting as inside.
#[cfg(tests_sim_superweapon)]
#[test]
fn a_recorded_chrono_warp_may_land_outside_the_playfield() {
    let (source, target) = ((30, 30), (20, 14));
    for ares in [false, true] {
        for recorded in [false, true] {
            let (mut rules, mut sim, americans, _) = edge_playfield_world(ares, &[]);
            if recorded {
                rules.set_recording_for_test(recording());
            }
            let units = [("MTNK", (30, 30)), ("MTNK", (29, 30)), ("CLEG", (30, 31))]
                .map(|(kind, at)| spawn(&mut sim, &rules, kind, "Americans", at));
            charge_chronosphere(&mut sim, americans);
            click(&mut sim, &rules, americans, "ChronoSphereSpecial", source);
            step(&mut sim, &rules);
            click(&mut sim, &rules, americans, "ChronoWarpSpecial", target);
            for _ in 0..85 {
                step(&mut sim, &rules);
            }
            let landed = units.map(|id| cell(&sim, id));
            let inside = units.map(|id| sim.substrate.entities.in_playfield(id));
            if recorded {
                assert_eq!(landed, [(20, 14), (19, 14), (20, 15)], "ares={ares}");
                assert_eq!(inside, [false; 3], "ares={ares}");
            } else {
                assert_eq!(inside, [true; 3], "ares={ares}");
            }
        }
    }
}

/// A tank warped onto a building on an island more than 32 cells from any
/// ground of its own zone finds no cell nearby, so the search answers cell
/// (0, 0), off the map (`0x007185D5`). PostWarpValidation (`0x007187A0`)
/// then asks the shared Dummy, whose Clear land admits it: in a recorded
/// match the tank is not killed, and stays there off the playfield.
#[cfg(tests_sim_superweapon)]
#[test]
fn a_tank_warped_onto_an_island_building_survives_off_the_map_when_recorded() {
    for recorded in [false, true] {
        tank_warped_onto_an_island_building(recorded);
    }
}

#[cfg(tests_sim_superweapon)]
fn tank_warped_onto_an_island_building(recorded: bool) {
    use crate::rules::terrain_rules::LandType;
    use crate::sim::world::SimSoundEvent;

    const SIZE: u16 = 121;
    const MAINLAND: (u16, u16) = (38, 38);
    const ISLAND: (u16, u16) = (78, 78);
    let mut rules = chrono_rules_with(
        false,
        "[BuildingTypes]\n0=HUT\n[HUT]\nStrength=500\nArmor=wood\nFoundation=1x1\n\
         [Clear]\nTrack=100%\nBuildable=yes\n[Water]\nTrack=0%\n",
    );
    if recorded {
        rules.set_recording_for_test(recording());
    }
    let water = rules
        .terrain_rules
        .semantics_for_land_type(LandType::Water.as_index())
        .unwrap()
        .speed_costs;
    let (rules, mut sim, americans) =
        world_with_cells(rules, SIZE, ("strait", Vec::new()), |x, y| {
            let mut cell = test_terrain_cell(x, y);
            if (84..137).contains(&(x + y)) {
                cell.land_type = LandType::Water.as_index();
                cell.base_land_type = cell.land_type;
                cell.speed_costs = water;
                cell.base_speed_costs = water;
                cell.ground_walk_blocked = true;
                cell.base_ground_walk_blocked = true;
                cell.zone_type = crate::map::resolved_terrain::recalc_zone_type(
                    false,
                    None,
                    cell.land_type,
                    water.wheel,
                    None,
                );
            }
            cell
        });
    // The isometric map's own cells: the array's corner (0, 0) holds none.
    let allocated: Vec<_> = (0..SIZE)
        .flat_map(|y| (0..SIZE).map(move |x| (x, y)))
        .filter(|&(x, y)| (61..=180).contains(&(x + y)) && x.abs_diff(y) < 60)
        .collect();
    let terrain = sim.map.resolved_terrain.as_mut().unwrap();
    terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
    terrain.test_set_native_allocated_cells(&allocated);
    sim.set_playfield_bounds_for_test(Some(
        crate::sim::cell_rect::PlayfieldBounds::from_normalized_local_size(60, 2, 2, 56, 52),
    ));

    let tank = spawn(&mut sim, &rules, "MTNK", "Americans", MAINLAND);
    let hut = spawn(&mut sim, &rules, "HUT", "Russians", ISLAND);
    charge_chronosphere(&mut sim, americans);
    click(&mut sim, &rules, americans, "ChronoSphereSpecial", MAINLAND);
    step(&mut sim, &rules);
    click(&mut sim, &rules, americans, "ChronoWarpSpecial", ISLAND);
    let mut lost = false;
    for _ in 0..85 {
        step(&mut sim, &rules);
        lost |= sim
            .sound_events
            .iter()
            .any(|event| matches!(event, SimSoundEvent::UnitLost { .. }));
    }
    assert!(!dead(&sim, hut));
    assert_eq!(dead(&sim, tank), !recorded, "recorded: {recorded}");
    assert_eq!(lost, !recorded, "recorded: {recorded}");
    if !recorded {
        return;
    }
    let (entity, hot) = sim.substrate.entities.get_with_hot(tank).unwrap();
    assert!(entity.chrono_warp().is_none(), "the warp ended");
    assert_eq!(hot.health().current(), 300);
    assert!(!hot.status().in_playfield());
    assert_eq!(cell(&sim, tank), (0, 0));
}

//! ParasiteClass through the live frame: LimboLaunch, the Parasite detonation
//! (AttachTo), the bite in the victim's own turn (ParasiteClass AI), and the
//! releases (PointerExpired, ExitUnit). Rust regression coverage; the fixture
//! copies retail `rulesmd.ini` values for every key these chains read.

use crate::map::entities::EntityCategory;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::combat::parasite::ParasiteRelease;
use crate::sim::combat::parasite::parasite_can_infect;
use crate::sim::combat::parasite::parasite_can_place_at_victim;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::game_entity::GameEntityFixtures;
use crate::sim::pathfinding::PathGrid;
use crate::sim::world::Simulation;
use crate::sim::world::path_grid_snapshot;

const RULES: &str = "\
[General]\nRepairPercent=15%\nRepairStep=8\n\
[Clear]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\nHover=50%\nAmphibious=80%\nFloatBeach=0%\n\
Buildable=yes\n\
[Tiberium]\nFoot=90%\nTrack=70%\nWheel=50%\nFloat=0%\nFloatBeach=0%\nHover=50%\nAmphibious=50%\n\
Buildable=no\n\
[CombatDamage]\nC4Warhead=Super\nIronCurtainDuration=750\n\
[InfantryTypes]\n0=DOG\n1=E1\n\
[VehicleTypes]\n0=DRON\n1=MTNK\n2=DLPH\n3=MCV\n4=TRAN\n\
[AircraftTypes]\n[BuildingTypes]\n0=YARD\n\
[DOG]\nPrimary=BadTeeth\nStrength=100\nArmor=none\nSpeed=8\nSight=9\n\
ReselectIfLimboed=yes\nRejoinTeamIfLimboed=yes\nMovementZone=Infantry\n\
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
[E1]\nPrimary=M60\nStrength=125\nArmor=none\nSpeed=4\nSight=5\n\
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
[DRON]\nPrimary=DroneJump\nStrength=100\nSuppressionThreshold=5\nArmor=special_1\nSight=4\n\
ReselectIfLimboed=yes\nSpeed=10\nROT=40\nTurret=no\nCrusher=no\nCrewed=no\n\
Parasiteable=no\nMovementZone=Destroyer\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[MTNK]\nPrimary=105mm\nStrength=300\nArmor=heavy\nSpeed=7\nROT=5\nTurret=yes\nSight=8\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[DLPH]\nStrength=200\nArmor=light\nSpeed=8\nSight=4\nOrganic=yes\nNaval=yes\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[BadTeeth]\nDamage=30\nROF=30\nRange=1.5\nProjectile=DOGJUMP\nSpeed=30\n\
Warhead=ParasiteDog\nLimboLaunch=yes\n\
[DroneJump]\nDamage=50\nROF=60\nRange=1.83\nProjectile=JUMP\nSpeed=30\n\
Warhead=Parasite\nLimboLaunch=yes\n\
[M60]\nDamage=15\nROF=20\nRange=4\nProjectile=Invisible\nSpeed=100\nWarhead=SA\n\
[105mm]\nDamage=65\nROF=50\nRange=5.75\nProjectile=Invisible\nSpeed=100\nWarhead=AP\n\
[DOGJUMP]\nAA=no\nArm=2\nROT=8\nProximity=yes\nRanged=yes\nSubjectToCliffs=no\n\
SubjectToElevation=no\nSubjectToWalls=yes\n\
[JUMP]\nAA=no\nArm=2\nROT=8\nProximity=yes\nRanged=yes\nSubjectToCliffs=no\n\
SubjectToElevation=no\nSubjectToWalls=yes\n\
[Invisible]\nInviso=yes\n\
[Warheads]\n0=ParasiteDog\n1=Parasite\n2=SA\n3=AP\n4=Super\n5=SonicWarhead\n\
[ParasiteDog]\nVerses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\nParasite=yes\nInfDeath=1\nRocker=yes\n\
[Parasite]\nVerses=100%,100%,100%,100%,100%,100%,0%,0%,0%,0%,0%\nParasite=yes\nInfDeath=1\nRocker=yes\n\
[SA]\nVerses=100%,80%,80%,50%,25%,25%,75%,50%,25%,100%,100%\n\
[AP]\nVerses=25%,25%,25%,75%,100%,100%,65%,65%,35%,100%,100%\n\
[Super]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
[SonicWarhead]\nVerses=100%,100%,100%,100%,80%,80%,100%,60%,60%,100%,100%\nSonic=yes\n\
[MCV]\nDeploysInto=YARD\nStrength=1000\nArmor=heavy\nSpeed=4\nSight=4\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[YARD]\nFoundation=4x4\nConstructionYard=yes\nStrength=1000\nArmor=wood\n\
[TRAN]\nPassengers=3\nSizeLimit=100\nStrength=300\nArmor=heavy\nSpeed=6\nSight=4\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n";

fn rules() -> RuleSet {
    rules_with_ini(&IniFile::from_str(RULES))
}

fn rules_with_ini(ini: &IniFile) -> RuleSet {
    // Retail `[DRON] PrimaryFireFLH=`: a jump from ground height would
    // detonate on its first AI (`0x00466DB1`, old height <= 0).
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        ini,
        &IniFile::from_str("[DRON]\nPrimaryFireFLH=0,0,30\n"),
    )
    .expect("parasite fixture rules");
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str("[DRON]\nPrimaryFireFLH=0,0,30\n"),
    ));
    rules
}

/// A Squid-versus-Dolphin fixture with a custom `Wake.Grapple` on the victim.
/// The base fixture is `RULES`; these replacements keep one section per key so
/// the ordered reader sees the same physical layout as a hand-written INI.
fn rules_with_grapple_wake() -> RuleSet {
    let text = RULES
        .replace(
            "[VehicleTypes]\n0=DRON\n1=MTNK\n2=DLPH\n3=MCV\n4=TRAN\n",
            "[VehicleTypes]\n0=DRON\n1=MTNK\n2=DLPH\n3=MCV\n4=TRAN\n5=SQD\n",
        )
        .replace(
            "[DLPH]\nStrength=200",
            "[DLPH]\nWake.Grapple=GRAPPLE_WAKE\nStrength=200",
        )
        + "\n[SQD]\nStrength=300\nArmor=heavy\nSpeed=8\nSight=4\nNaval=yes\nOrganic=yes\n\
           MovementZone=Water\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
           Primary=SquidGrab\n\
           [SquidGrab]\nDamage=50\nROF=60\nRange=1.5\nProjectile=Invisible\nSpeed=30\n\
           Warhead=Parasite\nLimboLaunch=yes\n\
           Anim=SQDG_N\n[Animations]\n0=GRAPPLE_WAKE\n1=SQDG_N\n2=SQDG\n";
    let art = "[DRON]\nPrimaryFireFLH=0,0,30\n[GRAPPLE_WAKE]\nEnd=10\nRate=100\n\
               [SQDG_N]\nEnd=30\nRate=600\nLoopStart=9\nLoopEnd=19\nLoopCount=8\n\
               [SQDG]\nEnd=240\nRate=100\nAltPalette=yes\n";
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str(art),
    )
    .expect("grapple wake rules");
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str(art),
    ));
    rules.bind_anim_frame_count_for_test("GRAPPLE_WAKE", 10);
    rules.bind_anim_frame_count_for_test("SQDG_N", 30);
    rules.bind_anim_frame_count_for_test("SQDG", 240);
    rules
}

struct Arena {
    sim: Simulation,
    grid: PathGrid,
}

impl Arena {
    /// A flat 32x32 clear map with its playfield, zones and path grid.
    fn new(rules: &RuleSet) -> Self {
        const SIZE: u16 = 32;
        let mut sim = Simulation::with_seed(7);
        sim.set_input_delay_ticks(0);
        sim.session.set_map_width_for_test(SIZE);
        sim.session.set_map_height_for_test(SIZE);
        // Retail [Clear]: Foot/Track/Wheel 100%, Hover 50%, Amphibious 80%.
        let clear = crate::rules::terrain_rules::SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
            track: Some(crate::util::native_x87::NativeF32Bits::ONE),
            wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
            float: None,
            amphibious: Some(crate::rules::terrain_rules::test_speed_percent(80)),
            float_beach: None,
            hover: Some(crate::util::native_x87::NativeF32Bits::from_bits(
                0x3f00_0000,
            )),
            winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
        };
        let cell = |x, y| {
            let mut cell = crate::map::resolved_terrain::test_flat_cell(x, y);
            cell.speed_costs = clear;
            cell.base_speed_costs = clear;
            cell
        };
        sim.install_resolved_terrain_for_new_map(
            crate::map::resolved_terrain::ResolvedTerrainGrid::from_cells(
                SIZE,
                SIZE,
                (0..SIZE)
                    .flat_map(|y| (0..SIZE).map(move |x| cell(x, y)))
                    .collect(),
            ),
        );
        sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 20,
            off_fc: -128,
            off_100: -128,
            off_104: 256,
            off_108: 256,
        }));
        sim.set_playfield_size_height_for_test(Some(20));
        assert!(sim.rebuild_dynamic_navigation(rules));
        let grid = path_grid_snapshot(&sim.map.path_grid)
            .map(|grid| (*grid).clone())
            .expect("navigation grid");
        Self { sim, grid }
    }

    fn spawn(&mut self, rules: &RuleSet, kind: &str, owner: &str, cell: (u16, u16)) -> u64 {
        self.sim
            .spawn_object_at_height(kind, owner, cell.0, cell.1, 0, 0, rules)
            .unwrap_or_else(|| panic!("spawn {kind}"))
    }

    fn attack(&mut self, attacker: u64, target: u64) {
        let owner = self.sim.substrate.entities.get(attacker).unwrap().owner();
        let tick = self.sim.session.tick() + 1;
        self.sim.queue_command(CommandEnvelope::new(
            owner,
            tick,
            Command::Attack {
                attacker_id: attacker,
                target_id: target,
            },
        ));
    }

    fn step(&mut self, rules: &RuleSet) {
        let commands = self.sim.take_due_commands();
        let _ = self
            .sim
            .advance_tick(&commands, Some(rules), Some(&self.grid), None, 33);
    }

    fn frame(&self) -> u32 {
        self.sim.session.binary_frame()
    }

    /// Step until `done` holds; panics after `limit` frames.
    fn until(&mut self, rules: &RuleSet, limit: u32, mut done: impl FnMut(&Simulation) -> bool) {
        for _ in 0..limit {
            if done(&self.sim) {
                return;
            }
            self.step(rules);
        }
        assert!(done(&self.sim), "condition not reached in {limit} frames");
    }

    fn eater_of(&self, victim: u64) -> Option<u64> {
        self.sim.substrate.entities.parasite(victim).eater()
    }

    fn in_limbo(&self, id: u64) -> bool {
        self.sim.substrate.entities.in_limbo(id)
    }

    /// One direct ReceiveDamage call at distance zero.
    fn hit(
        &mut self,
        rules: &RuleSet,
        victim: u64,
        source: Option<u64>,
        damage: i32,
        warhead: &str,
    ) {
        let warhead = self.sim.interner.intern(warhead);
        let house = source
            .and_then(|id| self.sim.substrate.entities.get(id))
            .map(|e| e.owner());
        let event = EntityDamageEvent::direct_receiver(
            victim,
            damage,
            0,
            source.unwrap_or(RAD_NO_ATTACKER),
            house,
            warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        self.sim.commit_direct_damage_receiver(
            rules,
            None,
            event,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }

    fn cell(&self, id: u64) -> (u16, u16) {
        let e = self.sim.substrate.entities.get(id).unwrap();
        (e.position.rx(), e.position.ry())
    }

    /// Infect `victim` through a real launch and detonation.
    fn infect(&mut self, rules: &RuleSet, owner: u64, victim: u64) {
        self.attack(owner, victim);
        self.until(rules, 200, |sim| {
            sim.substrate.entities.parasite(victim).eater() == Some(owner)
        });
    }
}

fn squid_arena(rules: &RuleSet) -> Arena {
    let mut arena = Arena::new(rules);
    for (x, y) in [(10, 10), (11, 10)] {
        let cell = arena
            .sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(x, y)
            .expect("water cell");
        cell.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
        cell.base_land_type = crate::rules::terrain_rules::LandType::Water.as_index();
        cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
        cell.ground_walk_blocked = true;
        cell.base_ground_walk_blocked = true;
        cell.final_tile_index = 0;
    }

    arena
}

#[test]
fn squid_launch_art_ends_when_the_squid_leaves_the_map_for_its_grapple() {
    let rules = rules_with_grapple_wake();
    assert_eq!(rules.weapon("SquidGrab").unwrap().anim, ["SQDG_N"]);
    assert!(rules.art().anim_presentation_only("SQDG_N"));
    let mut arena = squid_arena(&rules);
    arena.sim.present_effect_anims();
    let squid = arena.spawn(&rules, "SQD", "Russians", (10, 10));
    let target = arena.spawn(&rules, "DLPH", "Americans", (11, 10));
    arena.infect(&rules, squid, target);
    assert!(arena.in_limbo(squid));
    arena.until(&rules, 10, |sim| {
        sim.anims().any(|(_, anim)| {
            sim.interner.resolve(anim.type_id()) == "SQDG" && anim.owner_entity() == Some(target)
        })
    });
    assert!(arena.sim.presentation_anims().all(|(id, _)| {
        arena
            .sim
            .interner
            .resolve(arena.sim.anim(id).unwrap().type_id())
            != "SQDG_N"
    }));
}

#[test]
fn squid_grapple_wake_uses_the_victim_type_animation() {
    let rules = rules_with_grapple_wake();
    let mut arena = squid_arena(&rules);
    let squid = arena.spawn(&rules, "SQD", "Russians", (10, 10));
    let dolphin = arena.spawn(&rules, "DLPH", "Americans", (11, 10));
    arena.infect(&rules, squid, dolphin);
    arena.until(&rules, 300, |sim| {
        sim.anims()
            .any(|(_, anim)| sim.interner.resolve(anim.type_id()) == "GRAPPLE_WAKE")
    });
}

/// `RULES` with Phobos parasite overrides inserted and the two empty
/// particle systems the bite's spark lookup needs.
fn rules_with_parasite_particle(general: &str, combat_damage: &str, warhead: &str) -> RuleSet {
    let text = RULES
        .replace("[General]\n", &format!("[General]\n{general}\n"))
        .replace(
            "[CombatDamage]\n",
            &format!("[CombatDamage]\n{combat_damage}\n"),
        )
        .replace("[Parasite]\n", &format!("[Parasite]\n{warhead}\n"))
        + "\n[ParticleSystems]\n0=SPARKS\n1=CUSTOM\n[SPARKS]\n[CUSTOM]\n";
    rules_with_ini(&IniFile::from_str(&text))
}

/// `RULES` plus a squid, its grapple weapon and three registered grapple
/// animations with bound frame counts.
fn rules_with_parasite_anim(general: &str, audio: &str, warhead: &str) -> RuleSet {
    let text = RULES
        .replace(
            "[VehicleTypes]\n0=DRON\n1=MTNK\n2=DLPH\n3=MCV\n4=TRAN\n",
            "[VehicleTypes]\n0=DRON\n1=MTNK\n2=DLPH\n3=MCV\n4=TRAN\n5=SQD\n",
        )
        .replace("[General]\n", &format!("[General]\n{general}\n"))
        .replace("[Parasite]\n", &format!("[Parasite]\n{warhead}\n"))
        + &format!(
            "\n[AudioVisual]\n{audio}\n\
             [SQD]\nStrength=300\nArmor=heavy\nSpeed=8\nSight=4\nNaval=yes\nOrganic=yes\n\
             MovementZone=Water\nLocomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\n\
             Primary=SquidGrab\n\
             [SquidGrab]\nDamage=50\nROF=60\nRange=1.5\nProjectile=Invisible\nSpeed=30\n\
             Warhead=Parasite\nLimboLaunch=yes\n\
             [Animations]\n0=SQDG\n1=GLOBAL_G\n2=WH_G\n"
        );
    let art = "[DRON]\nPrimaryFireFLH=0,0,30\n\
               [SQDG]\nEnd=240\nRate=100\nAltPalette=yes\n\
               [GLOBAL_G]\nEnd=30\nRate=100\n[WH_G]\nEnd=30\nRate=100\n";
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(&text),
        &IniFile::from_str(art),
    )
    .expect("parasite animation rules");
    rules.replace_art_registry_for_test(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str(art),
    ));
    rules.bind_anim_frame_count_for_test("SQDG", 240);
    rules.bind_anim_frame_count_for_test("GLOBAL_G", 30);
    rules.bind_anim_frame_count_for_test("WH_G", 30);
    rules
}

/// Run one real drone-versus-tank bite and return the particle systems left
/// alive in the simulation fixture (their lifetime is infinite by default).
fn parasite_bite_particles(rules: &RuleSet) -> Vec<String> {
    let mut arena = Arena::new(rules);
    let drone = arena.spawn(rules, "DRON", "Russians", (10, 10));
    let tank = arena.spawn(rules, "MTNK", "Americans", (11, 10));
    arena.infect(rules, drone, tank);
    arena.until(rules, 90, |sim| {
        sim.substrate
            .entities
            .health(tank)
            .is_none_or(|health| health.current() < 300)
    });
    arena
        .sim
        .particle_systems()
        .iter()
        .map(|(_, system)| rules.particle_system_type(system.type_id()).name.clone())
        .collect()
}

/// Run a squid grapple and return the grapple animation type name chosen for
/// the dolphin, after the grapple phase has started.
fn parasite_grapple_anim_name(rules: &RuleSet) -> Option<String> {
    let mut arena = squid_arena(rules);
    let squid = arena.spawn(rules, "SQD", "Russians", (10, 10));
    let dolphin = arena.spawn(rules, "DLPH", "Americans", (11, 10));
    arena.infect(rules, squid, dolphin);
    arena.until(rules, 20, |sim| {
        sim.substrate
            .entities
            .parasite(squid)
            .class()
            .is_some_and(|class| class.grapple().phase() != 0)
    });
    let anim = arena
        .sim
        .substrate
        .entities
        .parasite(squid)
        .class()
        .and_then(|class| class.grapple().anim());
    anim.map(|id| {
        arena
            .sim
            .interner
            .resolve(arena.sim.anim(id).expect("grapple anim is live").type_id())
            .to_string()
    })
}

/// Phobos `Parasite.CullingTarget`: widening to `units` culls a tank on the
/// first bite, `none` leaves an infantry victim on normal damage, and
/// `[General] Phobos=no` restores the stock Infantry culling.
#[test]
fn parasite_culling_target_culls_units_and_none_spares_infantry() {
    let rules = rules_with_parasite_particle(
        "Phobos=yes",
        "DefaultSparkSystem=SPARKS",
        "Parasite.CullingTarget=units",
    );
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let tank = arena.spawn(&rules, "MTNK", "Americans", (11, 10));
    arena.infect(&rules, drone, tank);
    arena.until(&rules, 90, |sim| {
        sim.substrate
            .entities
            .health(tank)
            .is_none_or(|health| health.current() == 0)
    });

    let rules = rules_with_parasite_particle(
        "Phobos=yes",
        "DefaultSparkSystem=SPARKS",
        "Parasite.CullingTarget=none",
    );
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let gi = arena.spawn(&rules, "E1", "Americans", (11, 10));
    arena.infect(&rules, drone, gi);
    let mut hp = arena
        .sim
        .substrate
        .entities
        .health(gi)
        .map(|health| health.current());
    if hp == Some(125) {
        // The bite takes its non-culling branch without advancing the world
        // tick; the arena fixture has no native house for surviving infantry
        // fear on the following frame.
        arena.sim.parasite_ai_for_victim(
            gi,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        hp = arena
            .sim
            .substrate
            .entities
            .health(gi)
            .map(|health| health.current());
    }
    assert_eq!(
        hp,
        Some(75),
        "without culling the infantry victim takes DroneJump's 50 damage"
    );

    let rules = rules_with_parasite_particle(
        "Phobos=no",
        "DefaultSparkSystem=SPARKS",
        "Parasite.CullingTarget=units",
    );
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let tank = arena.spawn(&rules, "MTNK", "Americans", (11, 10));
    arena.infect(&rules, drone, tank);
    arena.until(&rules, 90, |sim| {
        sim.substrate
            .entities
            .health(tank)
            .is_some_and(|health| health.current() < 300)
    });
    assert_eq!(
        arena
            .sim
            .substrate
            .entities
            .health(tank)
            .map(|health| health.current()),
        Some(250),
        "[General] Phobos=no ignores the custom culling target"
    );
}

/// Phobos `Parasite.ParticleSystem` and `Parasite.DisableParticleSystem`:
/// warhead overrides, the global `[CombatDamage]` disable and the Phobos
/// switch all select whether and which spark system the bite creates.
#[test]
fn parasite_particle_overrides_follow_warhead_global_and_phobos_switch() {
    let names = [String::from("SPARKS")];
    let custom = [String::from("CUSTOM")];
    let none: [String; 0] = [];

    let rules = rules_with_parasite_particle(
        "Phobos=yes",
        "DefaultSparkSystem=SPARKS",
        "Parasite.ParticleSystem=CUSTOM",
    );
    assert_eq!(parasite_bite_particles(&rules), custom);

    let rules = rules_with_parasite_particle(
        "Phobos=yes",
        "DefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes",
        "Parasite.DisableParticleSystem=no",
    );
    assert_eq!(parasite_bite_particles(&rules), names);

    let rules = rules_with_parasite_particle(
        "Phobos=yes",
        "DefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes",
        "",
    );
    assert_eq!(parasite_bite_particles(&rules), none);

    let rules = rules_with_parasite_particle(
        "Phobos=yes",
        "DefaultSparkSystem=SPARKS",
        "Parasite.ParticleSystem=MISSING",
    );
    assert_eq!(parasite_bite_particles(&rules), names);

    let rules = rules_with_parasite_particle(
        "Phobos=yes",
        "DefaultSparkSystem=SPARKS",
        "Parasite.ParticleSystem=none",
    );
    assert_eq!(parasite_bite_particles(&rules), names);

    let rules = rules_with_parasite_particle(
        "Phobos=no",
        "DefaultSparkSystem=SPARKS",
        "Parasite.ParticleSystem=CUSTOM",
    );
    assert_eq!(parasite_bite_particles(&rules), names);
}

/// Phobos `Parasite.GrappleAnim`: warhead override, `[AudioVisual]` fallback,
/// explicit `none`, unknown-value retention and the stock `SQDG` default.
#[test]
fn parasite_grapple_anim_priority_and_phobos_switch() {
    let rules = rules_with_parasite_anim(
        "Phobos=yes",
        "Parasite.GrappleAnim=GLOBAL_G",
        "Parasite.GrappleAnim=WH_G",
    );
    assert_eq!(parasite_grapple_anim_name(&rules).as_deref(), Some("WH_G"));

    let rules = rules_with_parasite_anim("Phobos=yes", "Parasite.GrappleAnim=GLOBAL_G", "");
    assert_eq!(
        parasite_grapple_anim_name(&rules).as_deref(),
        Some("GLOBAL_G")
    );

    let rules = rules_with_parasite_anim(
        "Phobos=yes",
        "Parasite.GrappleAnim=GLOBAL_G",
        "Parasite.GrappleAnim=MISSING\nParasite.GrappleAnim=<default>",
    );
    assert_eq!(
        parasite_grapple_anim_name(&rules).as_deref(),
        Some("GLOBAL_G"),
        "an unknown name and <default> leave the global animation in force"
    );

    let rules = rules_with_parasite_anim(
        "Phobos=yes",
        "Parasite.GrappleAnim=GLOBAL_G",
        "Parasite.GrappleAnim=none",
    );
    assert_eq!(parasite_grapple_anim_name(&rules), None);

    let rules = rules_with_parasite_anim("Phobos=yes", "", "");
    assert_eq!(parasite_grapple_anim_name(&rules).as_deref(), Some("SQDG"));

    let rules = rules_with_parasite_anim("Phobos=no", "Parasite.GrappleAnim=GLOBAL_G", "");
    assert_eq!(
        parasite_grapple_anim_name(&rules).as_deref(),
        Some("SQDG"),
        "[General] Phobos=no keeps the stock SQDG animation"
    );
}

#[test]
fn dog_bite_kills_the_infantry_and_releases_the_dog_where_it_stood() {
    let rules = rules();
    let mut arena = Arena::new(&rules);
    let dog = arena.spawn(&rules, "DOG", "Russians", (10, 10));
    let gi = arena.spawn(&rules, "E1", "Americans", (11, 10));
    arena.attack(dog, gi);

    arena.until(&rules, 100, |sim| sim.substrate.entities.in_limbo(dog));
    // TechnoClass::Fire LimboLaunch: the dog rides its bullet.
    assert!(arena.in_limbo(dog));

    arena.until(&rules, 100, |sim| {
        sim.substrate
            .entities
            .health(gi)
            .is_none_or(|h| h.current() == 0)
    });
    let death_frame = arena.frame();

    arena.until(&rules, 100, |sim| {
        sim.substrate
            .entities
            .status(dog)
            .is_some_and(|s| !s.in_limbo())
    });
    let (dog_entity, dog_core) = arena.sim.substrate.entities.get_with_core(dog).unwrap();
    assert!(dog_core.health().current() > 0, "the dog survives its kill");
    assert_eq!(
        (dog_entity.position.rx(), dog_entity.position.ry()),
        (11, 10),
        "PointerExpired unlimboes the dog at the victim's cell"
    );
    assert!(
        arena
            .sim
            .substrate
            .entities
            .parasite(dog)
            .class()
            .unwrap()
            .victim()
            .is_none(),
        "the ParasiteClass forgets its victim"
    );
    assert!(
        !arena
            .sim
            .substrate
            .entities
            .parasite(dog)
            .is_paralyzed(arena.frame()),
        "PointerExpired release does not paralyze"
    );
    // ObjectClass::ReceiveDamage's exact-zero Destroy (0x005F57AF) runs
    // Detach_All(1) inside the killing bite, so the dog is out on that frame.
    assert_eq!(arena.frame(), death_frame);
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_drone_fire_frames_survive_launch_parasitism_and_release() {
    let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
        return;
    };
    let Some(art) = crate::rules::retail_ini_fixture::retail_ini("artmd.ini") else {
        return;
    };
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    // The ordered reader above retains UnitType's native frame layout. Install
    // its immutable ART metadata too, as the normal asset binding does.
    rules.install_art_fixture(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (8, 8));
    let tank = arena.spawn(&rules, "MTNK", "Americans", (9, 8));
    arena.infect(&rules, drone, tank);
    assert_eq!(
        arena
            .sim
            .entities()
            .unit_firing_counter(drone)
            .unwrap()
            .get(),
        7
    );
    for _ in 0..12 {
        arena.step(&rules);
    }
    assert!(arena.in_limbo(drone));
    assert_eq!(
        arena
            .sim
            .entities()
            .unit_firing_counter(drone)
            .unwrap()
            .get(),
        7
    );
    arena.hit(&rules, tank, None, 4, "SonicWarhead");
    let blocks_landing = arena.sim.substrate.entities.flight_attitude(drone).blocks_landing();
    let (actor, actor_status) = arena.sim.substrate.entities.get_with_status(drone).unwrap();
    assert!(actor_status.is_object_alive() && !actor_status.in_limbo());
    let facing = arena
        .sim
        .substrate
        .entities
        .body_facing_byte(drone, arena.frame())
        .unwrap();
    let native = crate::test_fixture::json("tools/spatial_oracle/unit_shp_fire_frames.json");
    let expected = u16::try_from(
        native["first_by_facing"][usize::from(facing)]
            .as_u64()
            .unwrap(),
    )
    .unwrap();
    let hot = arena.sim.substrate.entities.hot_of(drone).unwrap();
    let frame = crate::sim::animation::resolve_shp_vehicle_body_frame(
        rules.animation_sequence("DRON").unwrap(),
        crate::sim::animation::shp_vehicle_facing_slot(8, u16::from(facing) << 8, false, false),
        hot.body_frame_counter().get(),
        hot.unit_firing_counter().get(),
        hot.unit_death_counter().get(),
        crate::sim::movement::motion_query::is_moving(actor, blocks_landing) == Some(true),
        hot.foot_occupation_enabled().get(),
    );
    // Original Unit741340 -> Bullet4666E0 -> Attach62A980 -> Exit62A4A0
    // retains +6C0=7 through limbo. Draw73C62B..73C725 selects the fire
    // block for the actual facing, not the standing block. The original
    // counter resumes in Unit7363C9.
    assert_eq!(frame, Some(expected), "post-release DRON facing {facing}");

    // Stop interrupts the attack without restarting/consuming a separate
    // presentation clock. Match the actual original Unit AI countdown.
    let owner = actor.owner();
    arena.sim.queue_command(CommandEnvelope::new(
        owner,
        arena.sim.session.tick() + 1,
        Command::Stop { entity_id: drone },
    ));
    let history = crate::test_fixture::json("tools/spatial_oracle/unit_shp_fire_history.json");
    for row in history["history"]["recovery"].as_array().unwrap() {
        arena.step(&rules);
        let blocks_landing = arena.sim.entities().flight_attitude(drone).blocks_landing();
        let actor = arena.sim.entities().get(drone).unwrap();
        let hot = arena.sim.entities().hot_of(drone).unwrap();
        let counter = hot.unit_firing_counter().get();
        assert_eq!(
            i64::from(counter),
            row["source"]["counter"].as_i64().unwrap()
        );
        let image = crate::sim::animation::resolve_shp_vehicle_body_frame(
            rules.animation_sequence("DRON").unwrap(),
            crate::sim::animation::shp_vehicle_facing_slot(
                8,
                u16::from(hot.body_facing_byte(arena.frame())) << 8,
                false,
                false,
            ),
            hot.body_frame_counter().get(),
            counter,
            -1,
            crate::sim::movement::motion_query::is_moving(actor, blocks_landing) == Some(true),
            hot.foot_occupation_enabled().get(),
        )
        .unwrap();
        assert_eq!((56..88).contains(&image), counter >= 0);
    }
}

#[test]
fn a_teleport_warp_drops_the_drone_onto_ore() {
    // ExitUnit's Unlimbo (0x0062A5E8..0x0062A61F) asks the drone's own
    // Can_Enter_Cell, whose overlay arm reads the match's OverlayTypeClass
    // table: a Chrono Miner warping off an ore field drops its drone on ore.
    use crate::sim::tiberium::test_support::{
        bales_at, overlay_registry, place_tiberium_on_map, tiberium_rules_text,
    };
    // The ore's overlay types are the match's: they come with the rules.
    let rules = rules_with_ini(&IniFile::from_str(&format!(
        "{RULES}{}",
        tiberium_rules_text()
    )));
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let tank = arena.spawn(&rules, "MTNK", "Americans", (11, 10));
    arena.infect(&rules, drone, tank);
    // The overlay grid matches the arena's 32x32 map.
    arena.sim.map.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    for y in 9..=11 {
        for x in 10..=12 {
            place_tiberium_on_map(
                &mut arena.sim,
                (x, y),
                crate::sim::miner::ResourceType::Ore,
                5,
            );
        }
    }
    assert!(arena.sim.rebuild_dynamic_navigation(&rules));
    arena.grid = (*path_grid_snapshot(&arena.sim.map.path_grid).unwrap()).clone();
    let host = arena.sim.substrate.entities.get_mut(tank).unwrap();
    host.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Teleport,
        ),
    );
    host.install_teleport_state_for_test(Some(
        crate::sim::movement::teleport_movement::TeleportState::for_test(
            crate::sim::movement::teleport_movement::TeleportPhase::Relocate,
            20,
            20,
            0,
        ),
    ));
    let commands = arena.sim.take_due_commands();
    let _ = arena.sim.advance_tick(
        &commands,
        Some(&rules),
        Some(&arena.grid),
        Some(overlay_registry()),
        33,
    );

    assert_eq!(arena.cell(tank), (20, 20));
    let released_status = arena.sim.substrate.entities.status(drone).unwrap();
    assert!(!released_status.in_limbo() && released_status.is_object_alive());
    let (rx, ry) = arena.cell(drone);
    assert!(
        bales_at(&arena.sim, rx, ry) > 0,
        "released onto ore at ({rx},{ry})"
    );
}

#[test]
fn the_reselect_memo_stays_out_of_the_peer_hash() {
    // TechnoClass::Fire 0x006FF763..0x006FF79C writes Techno+432 only for the
    // local player's selected firer; two peers must still hash alike.
    let rules = rules();
    let run = |local: &str, selected: bool| {
        let mut arena = Arena::new(&rules);
        // Ordinary unit survival keeps the GI alive without a base.
        arena.sim.session.game_options_mut_for_test().short_game = false;
        // Both replicas have the same two human clients. Only the local
        // current House/selection differs, not the logical sight-client roster.
        for (name, side) in [("Russians", 1), ("Americans", 0)] {
            let owner = arena.sim.intern(name);
            let mut house =
                crate::sim::house_state::HouseState::new(owner, side, None, true, 0, 10);
            // Start after each client's empty initial sight pass. House4F9353
            // clears +24B; Map4ADCD0 has no Techno callbacks in an empty world.
            // The memo test then varies only PlayerPtr and local selection.
            assert!(house.take_initial_sight_refresh());
            arena.sim.houses.register(house);
        }
        let dog = arena.spawn(&rules, "DOG", "Russians", (10, 10));
        let gi = arena.spawn(&rules, "E1", "Americans", (11, 10));
        // Limbo removes the dog's active count; its House still owns a unit.
        arena.spawn(&rules, "MCV", "Russians", (6, 15));
        // Nonzero mode: IsHumanPlayer (`0x0050B6F0`) is the local player.
        arena.sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        arena
            .sim
            .session
            .set_current_house_for_test(Some(arena.sim.interner.intern(local)));
        arena
            .sim
            .substrate
            .entities
            .set_selected_for_test(dog, selected);
        arena.attack(dog, gi);
        arena.until(&rules, 100, |sim| sim.substrate.entities.in_limbo(dog));
        let memo = arena.sim.substrate.entities.parasite(dog).limbo_reselect();
        (memo, arena.sim.state_hash())
    };
    let (local_memo, local_hash) = run("Russians", true);
    let (peer_memo, peer_hash) = run("Americans", false);
    assert!(local_memo && !peer_memo);
    assert_eq!(local_hash, peer_hash);
}

/// CanPlaceAtVictim (`0x0062AB40`) refuses only a victim in the air: it asks
/// the victim's vt+0x54 (`0x0062AB52`), IsInAir (`0x005F6B90`), which needs a
/// height of at least 208. A paratrooper still falling below that takes the
/// drone at its own cell.
#[test]
fn a_parasite_is_placed_at_a_falling_victim_below_the_air_line() {
    let rules = rules();
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let victim = arena.spawn(&rules, "E1", "Americans", (11, 10));
    let mut place_at_height = |height: i32| {
        arena
            .sim
            .substrate
            .entities
            .get_mut(victim)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(height));
        parasite_can_place_at_victim(
            &arena.sim.substrate.occupancy,
            &arena.sim.substrate.entities,
            &arena.sim.interner,
            &arena.sim.terrain_objects,
            arena.sim.map.resolved_terrain.as_ref(),
            arena.sim.map.overlay_grid.as_ref(),
            drone,
            victim,
            &rules,
        )
    };
    assert!(
        place_at_height(207),
        "below 208 the victim is not in the air"
    );
    assert!(!place_at_height(208), "at 208 the victim is in the air");
}

/// `tools/spatial_oracle/parasite_water_gate.json`: the original CanInfect
/// with a Naval, a land or no owner, and the victim on a tile around the
/// theater's WaterSet base or on the shared dummy. VERA's grid has no NULL
/// slot inside its bounds, so both dummy rows put the victim past the grid.
#[test]
fn naval_owner_water_gate_matches_original_can_infect() {
    let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/parasite_water_gate.json",
    ))
    .unwrap();
    let rules = rules();
    let rows = corpus["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 14);
    for row in rows {
        let name = row["name"].as_str().unwrap();
        let mut arena = Arena::new(&rules);
        let victim = arena.spawn(&rules, "MTNK", "Americans", (5, 2));
        // The owner's type supplies only `Naval=`; an id with no object is
        // the parasite without an owner.
        let owner = match (
            row["owner"].as_bool().unwrap(),
            row["naval"].as_bool().unwrap(),
        ) {
            (true, true) => arena.spawn(&rules, "DLPH", "Russians", (9, 9)),
            (true, false) => arena.spawn(&rules, "DRON", "Russians", (9, 9)),
            (false, _) => u64::MAX,
        };
        let terrain = arena.sim.map.resolved_terrain.as_mut().unwrap();
        terrain.set_projectile_water_set_base(row["water_set"].as_i64().unwrap() as i32);
        terrain.cell_mut_for_test(5, 2).unwrap().final_tile_index =
            row["tile"].as_i64().unwrap() as i32;
        if row["victim_cell"] != serde_json::json!([5, 2]) {
            arena
                .sim
                .substrate
                .entities
                .get_mut(victim)
                .unwrap()
                .position
                .set_rx_for_test(200);
        }
        assert_eq!(
            parasite_can_infect(
                &arena.sim.substrate.entities,
                &arena.sim.interner,
                arena.sim.map.resolved_terrain.as_ref(),
                owner,
                Some(victim),
                &rules
            ),
            row["admits"].as_bool().unwrap(),
            "{name}"
        );
    }
}

/// Ares FootClass_PointerGotInvalid_Parasite10048280 (hook4D99AA) and
/// ParasiteClass_PointerGotInvalid_Cloak100482D0 (hook62A283): the host's
/// cloak Detach_All(false) keeps the drone attached; only a removal ejects.
#[test]
fn ares_a_cloaking_host_keeps_its_drone() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let tank = arena.spawn(&rules, "MTNK", "Americans", (11, 10));
    arena.infect(&rules, drone, tank);
    arena
        .sim
        .detach_all(tank, false, crate::sim::world::UninitContext::new(&rules));
    assert_eq!(arena.eater_of(tank), Some(drone));
}

/// NPatch NPExt item 26 (#2957): a drone whose aircraft host is killed in
/// flight releases at the host's air coordinate and crashes there; stock
/// snaps it to the ground cell under the kill.
fn npatch_a_drone_ejected_in_flight_stays_at_the_air_position_and_crashes_with(
    npatch: bool,
    fix: bool,
) {
    let mut rules = rules();
    rules.set_npatch_fixes_for_test(npatch);
    rules.general.fix_original_bugs = fix;
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    // The fixture has no AircraftTypes entry: a flier reclassified as an
    // aircraft stands in for the host, hovering over a free land cell.
    let plane = arena.spawn(&rules, "DRON", "Americans", (20, 20));
    {
        let entity = arena.sim.substrate.entities.get_mut(plane).unwrap();
        entity.set_category_for_test(EntityCategory::Aircraft);
        entity.position.set_exact_z_leptons_for_test(Some(3000));
    }
    // The drone rides inside the victim: limboed, like the native host ride.
    {
        let status = arena
            .sim
            .substrate
            .entities
            .status_mut_for_test(drone)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(false);
    }
    // Attach the drone by hand: the eject (PointerExpired) path is what the
    // fix changes, not the capture admission.
    let frame = arena.frame();
    arena
        .sim
        .substrate
        .entities
        .parasite_mut(drone)
        .unwrap()
        .allocate_class(frame);
    arena
        .sim
        .substrate
        .entities
        .parasite_class_mut(drone)
        .unwrap()
        .set_victim_for_test(Some(plane));
    arena
        .sim
        .substrate
        .entities
        .set_eater_for_test(plane, Some(drone));
    arena
        .sim
        .substrate
        .entities
        .health_mut_for_test(plane)
        .unwrap()
        .set_for_test(0);
    arena.sim.parasite_release(
        drone,
        ParasiteRelease::VictimExpired(plane),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let (released, released_status) = arena.sim.substrate.entities.get_with_status(drone).unwrap();
    assert!(
        !released_status.in_limbo() && released_status.is_object_alive(),
        "the drone ejected alive"
    );
    assert!(
        released.crash.is_crashing(),
        "the drone crashes instead of standing under the kill"
    );
    assert_eq!(arena.cell(drone), (20, 20), "at the victim's cell");
    let z = crate::sim::movement::ground_pose::position_world_coord(&released.position).z;
    assert!(z > 1000, "kept the victim's air height, got Z {z}");
}

#[test]
fn npatch_a_drone_ejected_in_flight_stays_at_the_air_position_and_crashes() {
    npatch_a_drone_ejected_in_flight_stays_at_the_air_position_and_crashes_with(true, false);
}

/// Fix Original Gameplay Bugs plays the same fix without NPatch.
#[test]
fn fix_original_bugs_a_drone_ejected_in_flight_stays_at_the_air_position_and_crashes() {
    npatch_a_drone_ejected_in_flight_stays_at_the_air_position_and_crashes_with(false, true);
}

#[test]
fn stock_keeps_the_in_flight_eject_on_the_ground() {
    let rules = rules();
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let plane = arena.spawn(&rules, "DRON", "Americans", (20, 20));
    {
        let entity = arena.sim.substrate.entities.get_mut(plane).unwrap();
        entity.set_category_for_test(EntityCategory::Aircraft);
        entity.position.set_exact_z_leptons_for_test(Some(3000));
    }
    {
        let status = arena
            .sim
            .substrate
            .entities
            .status_mut_for_test(drone)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(false);
    }
    let frame = arena.frame();
    arena
        .sim
        .substrate
        .entities
        .parasite_mut(drone)
        .unwrap()
        .allocate_class(frame);
    arena
        .sim
        .substrate
        .entities
        .parasite_class_mut(drone)
        .unwrap()
        .set_victim_for_test(Some(plane));
    arena
        .sim
        .substrate
        .entities
        .set_eater_for_test(plane, Some(drone));
    arena
        .sim
        .substrate
        .entities
        .health_mut_for_test(plane)
        .unwrap()
        .set_for_test(0);
    arena.sim.parasite_release(
        drone,
        ParasiteRelease::VictimExpired(plane),
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let (released, released_status) = arena.sim.substrate.entities.get_with_status(drone).unwrap();
    assert!(
        !released_status.in_limbo() && released_status.is_object_alive(),
        "the drone ejected alive"
    );
    assert!(
        !released.crash.is_crashing(),
        "stock releases it standing, not crashing"
    );
    let z = crate::sim::movement::ground_pose::position_world_coord(&released.position).z;
    assert!(z < 1000, "stock snaps to the ground, got Z {z}");
}

/// Turn the given cells into open water, as the retail theater's WaterSet
/// tiles do for a ship.
fn water_cells(arena: &mut Arena, cells: &[(u16, u16)]) {
    for &(x, y) in cells {
        let cell = arena
            .sim
            .map
            .resolved_terrain
            .as_mut()
            .unwrap()
            .cell_mut_for_test(x, y)
            .expect("water cell");
        cell.land_type = crate::rules::terrain_rules::LandType::Water.as_index();
        cell.base_land_type = crate::rules::terrain_rules::LandType::Water.as_index();
        cell.zone_type = crate::map::resolved_terrain::zone_class::WATER;
        cell.ground_walk_blocked = true;
        cell.base_ground_walk_blocked = true;
        cell.final_tile_index = 0;
    }
}

/// The base fixture with the Phobos master keys in `[General]` and an optional
/// `[DRON]` key.
fn rules_with_water_exit(general: &str, drone_key: &str) -> RuleSet {
    let text = RULES
        .replace(
            "[General]\nRepairPercent=15%",
            &format!("[General]\n{general}RepairPercent=15%"),
        )
        .replace(
            "[DRON]\nPrimary=DroneJump",
            &format!("[DRON]\n{drone_key}Primary=DroneJump"),
        );
    rules_with_ini(&IniFile::from_str(&text))
}

/// The Squid fixture, which carries a Naval+Organic parasite (`[SQD]`).
fn rules_with_squid_water_exit(general: &str) -> RuleSet {
    let text = RULES
        .replace(
            "[VehicleTypes]\n0=DRON\n1=MTNK\n2=DLPH\n3=MCV\n4=TRAN\n",
            "[VehicleTypes]\n0=DRON\n1=MTNK\n2=DLPH\n3=MCV\n4=TRAN\n5=SQD\n",
        )
        .replace(
            "[General]\nRepairPercent=15%",
            &format!("[General]\n{general}RepairPercent=15%"),
        )
        + "\n[SQD]\nStrength=300\nArmor=heavy\nSpeed=8\nSight=4\nNaval=yes\nOrganic=yes\n\
           MovementZone=Water\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
           Primary=SquidGrab\n\
           [SquidGrab]\nDamage=50\nROF=60\nRange=1.5\nProjectile=Invisible\nSpeed=30\n\
           Warhead=Parasite\nLimboLaunch=yes\n";
    rules_with_ini(&IniFile::from_str(&text))
}

/// A 5x3 block of open water around the release cell, so every adjacent fallback cell is water too.
fn open_water(arena: &mut Arena) {
    let cells: Vec<(u16, u16)> = (9..=13)
        .flat_map(|x| (9..=11).map(move |y| (x, y)))
        .collect();
    water_cells(arena, &cells);
}

fn owner_is_gone(arena: &Arena, owner: u64) -> bool {
    arena
        .sim
        .substrate
        .entities
        .get_with_core(owner)
        .is_none_or(|(_, core)| !core.status().is_object_alive() || core.health().current() == 0)
}

#[test]
fn water_kill_without_the_key_keeps_the_original_naval_rule() {
    let rules = rules();
    let mut arena = Arena::new(&rules);
    open_water(&mut arena);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let dolphin = arena.spawn(&rules, "DLPH", "Americans", (11, 10));
    arena.infect(&rules, drone, dolphin);
    arena.hit(&rules, dolphin, Some(drone), 1000, "Super");
    assert!(
        owner_is_gone(&arena, drone),
        "a Naval=no parasite cannot exit over open water"
    );
}

#[test]
fn the_global_yes_releases_a_land_parasite_in_water() {
    let rules = rules_with_water_exit("Phobos=yes\nParasite.AllowWaterExit=yes\n", "");
    assert!(rules.phobos());
    let mut arena = Arena::new(&rules);
    open_water(&mut arena);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let dolphin = arena.spawn(&rules, "DLPH", "Americans", (11, 10));
    arena.infect(&rules, drone, dolphin);
    arena.hit(&rules, dolphin, Some(drone), 1000, "Super");

    let (released, status) = arena.sim.substrate.entities.get_with_status(drone).unwrap();
    assert!(status.is_object_alive());
    assert!(!status.in_limbo());
    assert_eq!(
        (released.position.rx(), released.position.ry()),
        (11, 10),
        "the release keeps the victim's cell over water"
    );
}

#[test]
fn a_type_no_overrides_the_global_yes() {
    let rules = rules_with_water_exit(
        "Phobos=yes\nParasite.AllowWaterExit=yes\n",
        "Parasite.AllowWaterExit=no\n",
    );
    let mut arena = Arena::new(&rules);
    open_water(&mut arena);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let dolphin = arena.spawn(&rules, "DLPH", "Americans", (11, 10));
    arena.infect(&rules, drone, dolphin);
    arena.hit(&rules, dolphin, Some(drone), 1000, "Super");
    assert!(owner_is_gone(&arena, drone));
}

#[test]
fn a_type_yes_overrides_the_global_no() {
    let rules = rules_with_water_exit(
        "Phobos=yes\nParasite.AllowWaterExit=no\n",
        "Parasite.AllowWaterExit=yes\n",
    );
    let mut arena = Arena::new(&rules);
    open_water(&mut arena);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let dolphin = arena.spawn(&rules, "DLPH", "Americans", (11, 10));
    arena.infect(&rules, drone, dolphin);
    arena.hit(&rules, dolphin, Some(drone), 1000, "Super");
    let (released, status) = arena.sim.substrate.entities.get_with_status(drone).unwrap();
    assert!(status.is_object_alive());
    assert!(!status.in_limbo());
    assert_eq!((released.position.rx(), released.position.ry()), (11, 10));
}

#[test]
fn a_naval_parasite_honours_the_no_answer() {
    let rules = rules_with_squid_water_exit("Phobos=yes\nParasite.AllowWaterExit=no\n");
    let mut arena = Arena::new(&rules);
    open_water(&mut arena);
    let squid = arena.spawn(&rules, "SQD", "Russians", (10, 10));
    let dolphin = arena.spawn(&rules, "DLPH", "Americans", (11, 10));
    arena.infect(&rules, squid, dolphin);
    arena.hit(&rules, dolphin, Some(squid), 1000, "Super");
    assert!(
        owner_is_gone(&arena, squid),
        "Naval=yes cannot exit over water when the key says no"
    );
}

#[test]
fn allow_water_exit_keeps_the_building_check() {
    let rules = rules_with_water_exit("Phobos=yes\nParasite.AllowWaterExit=yes\n", "");
    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Americans", (12, 12));
    let dolphin = arena.spawn(&rules, "DLPH", "Americans", (12, 10));
    // The final `CellClass::GetBuilding 0x0047C520` test at `0x0062AC0F`
    // stays on the SkipChecks path. The victim's cell holds a building whose
    // footprint covers it; the victim's own coordinate is what the check reads.
    let yard = arena
        .sim
        .spawn_object_at_height("YARD", "Americans", 11, 10, 0, 0, &rules)
        .expect("yard");
    assert!(yard != 0);
    {
        let victim = arena.sim.substrate.entities.get_mut(dolphin).unwrap();
        victim.position.set_rx_for_test(11);
        victim.position.set_ry_for_test(10);
    }
    let allowed = parasite_can_place_at_victim(
        &arena.sim.substrate.occupancy,
        &arena.sim.substrate.entities,
        &arena.sim.interner,
        &arena.sim.terrain_objects,
        arena.sim.map.resolved_terrain.as_ref(),
        arena.sim.map.overlay_grid.as_ref(),
        drone,
        dolphin,
        &rules,
    );
    assert!(
        !allowed,
        "AllowWaterExit=yes does not skip the cell's building check"
    );
}

/// A `kind` in the air at a soldier it can no longer bite: he dies while it
/// jumps, and `blocked` puts a tank on the cell it jumped from. Returns the
/// arena and the jumper once the jump has ended.
fn missed_jump(rules: &RuleSet, kind: &str, blocked: bool) -> (Arena, u64) {
    let mut arena = Arena::new(rules);
    let jumper = missed_jump_in(&mut arena, rules, kind, blocked);
    (arena, jumper)
}

fn missed_jump_in(arena: &mut Arena, rules: &RuleSet, kind: &str, blocked: bool) -> u64 {
    let jumper = arena.spawn(rules, kind, "Russians", (10, 10));
    let soldier = arena.spawn(rules, "E1", "Americans", (11, 10));
    arena.attack(jumper, soldier);
    arena.until(rules, 200, |sim| sim.substrate.entities.in_limbo(jumper));
    let launch = arena.sim.substrate.entities.get(jumper).unwrap();
    assert_eq!(launch.navigation.neighbor_state().cell(), (10, 10));
    assert_eq!(arena.eater_of(soldier), None, "{kind} is still in the air");
    arena.hit(rules, soldier, None, 1000, "Super");
    if blocked {
        arena.spawn(rules, "MTNK", "Russians", (10, 10));
    }
    arena.until(rules, 60, |sim| {
        !sim.substrate
            .entities
            .status(jumper)
            .is_some_and(|status| status.is_object_alive() && status.in_limbo())
    });
    jumper
}

#[test]
fn a_missed_jump_onto_a_taken_cell_lands_nearby_with_phobos() {
    for kind in ["DRON", "DOG"] {
        for phobos in [false, true] {
            let mut rules = rules();
            rules.set_phobos_for_test(phobos);

            let (arena, jumper) = missed_jump(&rules, kind, false);
            assert!(!owner_is_gone(&arena, jumper), "{kind} {phobos}");
            assert_eq!(arena.cell(jumper), (10, 10), "{kind} {phobos}");

            let (mut arena, jumper) = missed_jump(&rules, kind, true);
            assert_eq!(owner_is_gone(&arena, jumper), !phobos, "{kind} {phobos}");
            if !phobos {
                continue;
            }
            let (x, y) = arena.cell(jumper);
            assert_eq!(
                x.abs_diff(10).max(y.abs_diff(10)),
                1,
                "{kind} at ({x}, {y})"
            );
            // It is back in play: it obeys the next attack order.
            let next = arena.spawn(&rules, "E1", "Americans", (15, 10));
            arena.attack(jumper, next);
            arena.until(&rules, 300, |sim| {
                !sim.substrate
                    .entities
                    .status(next)
                    .is_some_and(|status| status.is_object_alive())
                    || sim.substrate.entities.parasite(next).eater() == Some(jumper)
            });
        }
    }
}

/// Phobos gives the second Unlimbo a height of 0. A dog lands on the ground
/// either way, but only on level 0 does it take one of the cell's spots.
#[test]
fn a_missed_jump_onto_raised_ground_ends_at_the_cell_centre() {
    let mut rules = rules();
    rules.set_phobos_for_test(true);
    for level in [0, 3] {
        let mut arena = Arena::new(&rules);
        let terrain = arena.sim.map.resolved_terrain.as_mut().unwrap();
        for (x, y) in (5..16).flat_map(|x| (5..16).map(move |y| (x, y))) {
            terrain.cell_mut_for_test(x, y).unwrap().level = level;
        }
        let dog = missed_jump_in(&mut arena, &rules, "DOG", true);
        assert!(!owner_is_gone(&arena, dog), "level {level}");
        let dog = arena.sim.substrate.entities.get(dog).unwrap();
        let at = crate::sim::movement::ground_pose::position_world_coord(&dog.position);
        let centred = [at.x, at.y].map(|at| at.rem_euclid(256)) == [128, 128];
        assert_eq!(centred, level > 0, "level {level}: {at:?}");
        assert_eq!(at.z, i32::from(level) * 104);
    }
}

/// Cell, height and OnBridge.
type Stand = ((u16, u16), i32, bool);

/// The deck of a high bridge covers rows 9 to 12, with open ground north of
/// it. A Terror Drone in `row` jumps at a soldier beside it, who dies before
/// it lands: at x 10 and 11. Meanwhile tanks move onto the `taken` cells; the
/// ground of the `shut` cells takes no unit. Where it lands, and where it
/// stands after an order to drive to `goal`; `None` once it is gone.
fn missed_jump_at_a_bridge(
    phobos: bool,
    row: u16,
    taken: &[(u16, u16)],
    shut: &[(u16, u16)],
    goal: (u16, u16),
) -> (Option<Stand>, Option<Stand>) {
    use crate::map::entities::{EntityCategory, MapEntity};
    let mut rules = rules();
    rules.set_phobos_for_test(phobos);
    let mut arena = Arena::new(&rules);
    let terrain = arena.sim.map.resolved_terrain.as_mut().unwrap();
    for (x, y) in (4..20).flat_map(|x| (9..=12).map(move |y| (x, y))) {
        let cell = terrain.cell_mut_for_test(x, y).unwrap();
        cell.bridge_facts.raw_flags = if y == 12 { 0x100 } else { 0x300 };
        cell.has_bridge_deck = true;
        cell.bridge_walkable = true;
        cell.bridge_transition = y != 12;
        cell.bridge_deck_level = 4;
    }
    for &(x, y) in shut {
        let cell = terrain.cell_mut_for_test(x, y).unwrap();
        cell.speed_costs = Default::default();
        cell.ground_walk_blocked = true;
    }
    assert!(arena.sim.rebuild_dynamic_navigation(&rules));
    let place = |arena: &mut Arena, kind: &str, owner: &str, (cell_x, cell_y), category| {
        let terrain = arena.sim.map.resolved_terrain.clone();
        let entity = MapEntity {
            owner: owner.to_string(),
            type_id: kind.to_string(),
            health: 256,
            cell_x,
            cell_y,
            facing: 64,
            category,
            sub_cell: 0,
            veterancy: Some(0),
            high: cell_y >= 9,
            mission: None,
            recruitable_a: true,
            recruitable_b: true,
            group: -1,
            follows: None,
            structure_columns: Default::default(),
            structure_ai_sellable: false,
            structure_ai_repairable: false,
            structure_online: true,
            trigger_tag: None,
        };
        let count =
            arena
                .sim
                .spawn_from_map_with_resolved(&[entity], Some(&rules), terrain.as_ref());
        assert_eq!(count, 1, "{kind} beside the bridge");
        let entities = &arena.sim.substrate.entities;
        entities.values().map(|e| e.stable_id()).max().unwrap()
    };
    let stand = |arena: &Arena, id: u64| {
        let (entity, status) = arena.sim.substrate.entities.get_with_status(id)?;
        let at = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        assert!(status.is_object_alive() && !status.in_limbo());
        Some((arena.cell(id), at.z, status.on_bridge()))
    };
    let jumper = place(
        &mut arena,
        "DRON",
        "Russians",
        (10, row),
        EntityCategory::Unit,
    );
    let soldier = place(
        &mut arena,
        "E1",
        "Americans",
        (11, row),
        EntityCategory::Infantry,
    );
    let launch = if row >= 9 { (416, true) } else { (0, false) };
    assert_eq!(stand(&arena, jumper), Some(((10, row), launch.0, launch.1)));
    arena.attack(jumper, soldier);
    arena.until(&rules, 200, |sim| sim.substrate.entities.in_limbo(jumper));
    arena.hit(&rules, soldier, None, 1000, "Super");
    for &cell in taken {
        place(&mut arena, "MTNK", "Russians", cell, EntityCategory::Unit);
    }
    arena.until(&rules, 60, |sim| !sim.substrate.entities.in_limbo(jumper));
    let landed = stand(&arena, jumper);
    if landed.is_none() {
        return (None, None);
    }
    let order = Command::Move {
        entity_id: jumper,
        target_rx: goal.0,
        target_ry: goal.1,
    };
    assert!(arena.sim.apply_command("Russians", &order, Some(&rules)));
    for _ in 0..300 {
        arena.step(&rules);
    }
    (landed, stand(&arena, jumper))
}

/// The second place is as low as the original's own return to a free launch
/// cell: the ground under the deck (`CellClass::GetCoords @ 0x00480A30`), with
/// OnBridge kept. The next drive brings the jumper back up.
#[test]
fn a_jumper_that_misses_on_a_high_bridge_lands_beside_its_launch_cell_with_phobos() {
    let jump = |phobos, taken: &[_]| missed_jump_at_a_bridge(phobos, 10, taken, &[], (16, 11));
    let gone = (None, None);
    let driven = Some(((16, 11), 416, true));
    let free = (Some(((10, 10), 0, true)), driven);
    assert_eq!(jump(false, &[]), free);
    assert_eq!(jump(true, &[]), free);
    assert_eq!(jump(false, &[(10, 10)]), gone);
    let beside = (Some(((10, 11), 0, true)), driven);
    assert_eq!(jump(true, &[(10, 10)]), beside);
}

/// The second search takes deck and ground alike, so it can leave a crowded
/// deck. On open ground the jumper is off the bridge: one still counted as on
/// it falls to its death at the next cell without a deck (`0x004D8D44`).
#[test]
fn a_jumper_that_misses_at_the_edge_of_a_bridge_can_stand_on_the_ground_with_phobos() {
    let taken = [(9, 9), (10, 9), (11, 9), (9, 10), (10, 10), (11, 10)];
    let jump = |phobos| missed_jump_at_a_bridge(phobos, 9, &taken, &[], (16, 5));
    assert_eq!(jump(false), (None, None));
    let ground = (Some(((11, 8), 0, false)), Some(((16, 5), 0, false)));
    assert_eq!(jump(true), ground);
}

/// The other way round: no ground is free, and the search takes the deck
/// beside the launch cell whatever lies below it.
#[test]
fn a_jumper_that_misses_beside_a_bridge_can_stand_on_the_deck_with_phobos() {
    let taken = [(10, 8), (11, 8)];
    let shut: Vec<_> = (0..32)
        .flat_map(|x| (0..32).map(move |y| (x, y)))
        .filter(|cell| !taken.contains(cell))
        .collect();
    let jump = |phobos| missed_jump_at_a_bridge(phobos, 8, &taken, &shut, (16, 10));
    assert_eq!(jump(false), (None, None));
    let deck = (Some(((11, 9), 0, true)), Some(((16, 10), 416, true)));
    assert_eq!(jump(true), deck);
}

/// Phobos retries only the AttachTo refusal, and only once: a jumper with no
/// cell to stand on, and a parasite thrown out of its host where nothing
/// takes it, are deleted as in the original.
#[test]
fn the_nearby_retry_serves_only_a_missed_jump() {
    let mut rules = rules();
    rules.set_phobos_for_test(true);
    let limbo = |arena: &mut Arena, id: u64| {
        let status = arena
            .sim
            .substrate
            .entities
            .status_mut_for_test(id)
            .unwrap();
        status.lifecycle_mut_for_test().set_in_limbo_for_test(true);
        status
            .lifecycle_mut_for_test()
            .set_cell_marked_for_test(false);
    };
    let release = |arena: &mut Arena, drone: u64, cause: ParasiteRelease| {
        arena.sim.parasite_release(
            drone,
            cause,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
    };

    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    limbo(&mut arena, drone);
    for (x, y) in (0..32).flat_map(|x| (0..32).map(move |y| (x, y))) {
        let terrain = arena.sim.map.resolved_terrain.as_mut().unwrap();
        let cell = terrain.cell_mut_for_test(x, y).unwrap();
        cell.speed_costs = Default::default();
        cell.ground_walk_blocked = true;
    }
    release(&mut arena, drone, ParasiteRelease::Refused);
    assert!(owner_is_gone(&arena, drone), "no cell takes it");

    let mut arena = Arena::new(&rules);
    let drone = arena.spawn(&rules, "DRON", "Russians", (10, 10));
    let tank = arena.spawn(&rules, "MTNK", "Americans", (20, 20));
    limbo(&mut arena, drone);
    let frame = arena.frame();
    arena
        .sim
        .substrate
        .entities
        .parasite_mut(drone)
        .unwrap()
        .allocate_class(frame);
    arena
        .sim
        .substrate
        .entities
        .parasite_class_mut(drone)
        .unwrap()
        .set_victim_for_test(Some(tank));
    arena
        .sim
        .substrate
        .entities
        .set_eater_for_test(tank, Some(drone));
    water_cells(&mut arena, &[(20, 20)]);
    release(&mut arena, drone, ParasiteRelease::Exit);
    assert!(owner_is_gone(&arena, drone), "an ExitUnit is not retried");
}

/// Phobos `RemoveParasite`: negative damage releases by default, `no` keeps
/// the parasite, `yes` releases it for positive damage too, and the
/// Allow/Disallow lists filter by the parasite type.
#[test]
fn warhead_remove_parasite_controls_parasite_release_and_type_lists() {
    for (warhead_extra, damage, expected_removed, case) in [
        ("", 10, false, "default positive damage keeps the parasite"),
        (
            "",
            -10,
            true,
            "default negative damage removes the parasite",
        ),
        (
            "RemoveParasite=no\n",
            -10,
            false,
            "RemoveParasite=no keeps it on negative damage",
        ),
        (
            "RemoveParasite=yes\n",
            10,
            true,
            "RemoveParasite=yes removes it on positive damage",
        ),
        (
            "RemoveParasite=yes\nRemoveParasite.Disallow=DRON\n",
            10,
            false,
            "Disallow matching the parasite type keeps it",
        ),
        (
            "RemoveParasite=yes\nRemoveParasite.Allow=E1\n",
            10,
            false,
            "Allow not listing the parasite type keeps it",
        ),
        (
            "RemoveParasite=yes\nRemoveParasite.Allow=DRON\n",
            10,
            true,
            "Allow listing the parasite type removes it",
        ),
    ] {
        let ini = IniFile::from_str(&RULES.replace("[AP]\n", &format!("[AP]\n{warhead_extra}")));
        let rules = rules_with_ini(&ini);
        let mut arena = Arena::new(&rules);
        let drone = arena.spawn(&rules, "DRON", "Russians", (8, 8));
        let tank = arena.spawn(&rules, "MTNK", "Americans", (9, 8));
        arena.infect(&rules, drone, tank);
        assert_eq!(arena.eater_of(tank), Some(drone), "{case}: infected");

        arena.hit(&rules, tank, Some(drone), damage, "AP");

        assert_eq!(
            arena.eater_of(tank).is_none(),
            expected_removed,
            "{case}: eater after hit"
        );
    }
}

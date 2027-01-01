// A world with units in it: a mind controller holding an enemy vehicle, and a
// cloakable tank with an Attack order. Their manager records, weapons and
// orders are inputs to the historical writer.
fn write_units(path: &std::path::Path) {
    fn find(world: &sim::world::Simulation, name: &str) -> u64 {
        world
            .entities()
            .iter_sorted()
            .find_map(|(id, object)| {
                (world.interner().resolve(object.type_ref()) == name).then_some(id)
            })
            .unwrap()
    }
    let scenario = writer::Scenario {
        ini: "[Map]\nTheater=TEMPERATE\n[Basic]\nName=Compatibility\n\
              [Countries]\n0=Americans\n1=Russians\n[Russians]\nSide=Nod\n\
              [InfantryTypes]\n0=MIND\n[MIND]\nStrength=100\nSpeed=4\nPrimary=CONTROL\n\
              [VehicleTypes]\n0=APC\n1=TANK\n2=RIG\n\
              [TANK]\nStrength=300\nSpeed=4\nPrimary=GUN\nCloakable=yes\nCloakingSpeed=5\n\
              [RIG]\nStrength=5000\nSpeed=4\n\
              [CONTROL]\nDamage=3\nRange=5\nROF=200\nProjectile=INVIS\nWarhead=MINDWH\n\
              [GUN]\nDamage=8\nRange=5\nROF=50\nProjectile=INVIS\nWarhead=SHOT\n\
              [INVIS]\nInviso=yes\n[Warheads]\n0=MINDWH\n1=SHOT\n[MINDWH]\nMindControl=yes\n\
              [Units]\n0=Russians,APC,256,1,0,0,Sleep,None,0,-1,0,-1,1,1\n\
              1=Americans,TANK,256,2,1,0,Sleep,None,0,-1,0,-1,1,1\n\
              2=Russians,RIG,256,2,2,0,Sleep,None,0,-1,0,-1,1,1\n\
              [Infantry]\n0=Americans,MIND,256,0,1,2,Sleep,0,None,0,-1,0,1,1\n",
        populate: |world, rules, ini| {
            // Both Houses stay in the match through the saved turn.
            world
                .session_mut_for_test()
                .game_options_mut_for_test()
                .short_game = false;
            let enemy = world.intern("Russians");
            world.register_house(sim::house_state::HouseState::new(
                enemy, 1, None, false, 1000, 10,
            ));
            let rows = map::entities::parse_map_entities(ini, 4);
            assert_eq!(world.spawn_from_map(&rows, Some(rules)), 4);
            let (mind, victim) = (find(world, "MIND"), find(world, "APC"));
            assert!(world.capture_unit_for_test(
                mind,
                victim,
                rules,
                Some(rules.overlay_registry()),
                &mut Default::default(),
            ));
            assert!(world.apply_command(
                "Americans",
                &sim::command::Command::Attack {
                    attacker_id: find(world, "TANK"),
                    target_id: find(world, "RIG"),
                },
                Some(rules)
            ));
        },
        verify: |world, _| {
            let object = |name| world.entities().get(find(world, name)).unwrap();
            let held = world.entities().capture_manager(find(world, "MIND")).unwrap();
            assert!(held.victims_for_test().eq([find(world, "APC")]));
            assert_eq!(world.interner().resolve(object("APC").owner()), "Americans");
            assert_eq!(world.interner().resolve(object("RIG").owner()), "Russians");
            assert!(object("TANK").cloak().is_some());
            assert!(object("TANK").attack_target.target().is_some());
        },
    };
    writer::write(path, false, scenario);
}

//! Carrier classification and crew planning for Ares transports.
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::vera_commander::{army, crew_plan, model, view};

#[test]
fn ares_no_manual_enter_excludes_aircraft_from_transports_and_lifts_but_keeps_rider_part() {
    let ini = "\
         [AircraftTypes]\n0=SHAD\n\
         [SHAD]\nStrength=200\nArmor=light\nCost=1000\nSpeed=14\nSizeLimit=2\n\
         PreventAttackMove=yes\nCanPassiveAquire=no\nOpenTopped=yes\nPassengers=2\nNoManualEnter=yes\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Cannon]\n\
         [InfantryTypes]\n0=GGI\n\
         [GGI]\nCost=400\nStrength=130\nArmor=flak\nSpeed=4\nSight=5\nSize=1\nPrimary=M60\n\
         [M60]\nDamage=15\nROF=20\nRange=5\nProjectile=Cannon\nWarhead=AP\n";
    let mut rules = {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        RuleSet::from_ini(&IniFile::from_str(ini)).unwrap()
    };
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in ["SHAD", "GGI"] {
        interner.intern(name);
    }
    let id = |name: &str| interner.get(name).unwrap();

    // Stock YR (Ares off): NoManualEnter is ignored, so SHAD remains a flying transport.
    rules.set_ares_for_test(false);
    let stock_profiles = model::Profiles::new(&interner, &rules);
    let stock_shad = stock_profiles.get(id("SHAD")).unwrap();
    assert!(!stock_shad.no_manual_enter);
    assert_eq!(stock_shad.kind, model::Kind::Transport);
    assert!(stock_profiles.lifts().any(|(ty, _)| ty == id("SHAD")));

    // Ares on: NoManualEnter=yes excludes SHAD from Transport/lifts while keeping
    // its OpenTopped rider profile so InitialPayload crews can still be evaluated.
    rules.set_ares_for_test(true);
    let ares_profiles = model::Profiles::new(&interner, &rules);
    let ares_shad = ares_profiles.get(id("SHAD")).unwrap();
    assert!(ares_shad.no_manual_enter);
    assert_ne!(ares_shad.kind, model::Kind::Transport);
    assert!(!ares_profiles.lifts().any(|(ty, _)| ty == id("SHAD")));
    assert!(
        ares_profiles
            .part(model::Part::Rider(id("SHAD"), id("GGI")))
            .is_some(),
        "preloaded OpenTopped crew profile must remain available"
    );

    assert_eq!(ares_shad.field_kind(&ares_profiles, id("SHAD"), &[]), model::Kind::Other);
    assert_eq!(
        ares_shad.field_kind(&ares_profiles, id("SHAD"), &[id("GGI")]),
        model::Kind::Air,
        "a preloaded fighting crew puts the helicopter in the field army"
    );

    // Ares on with NoManualEnter=no: SHAD remains a flying transport.
    let allow_ini = ini.replace("NoManualEnter=yes", "NoManualEnter=no");
    let mut allow_rules = {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        RuleSet::from_ini(&IniFile::from_str(&allow_ini)).unwrap()
    };
    allow_rules.set_ares_for_test(true);
    let allow_profiles = model::Profiles::new(&interner, &allow_rules);
    let allow_shad = allow_profiles.get(id("SHAD")).unwrap();
    assert!(!allow_shad.no_manual_enter);
    assert_eq!(allow_shad.kind, model::Kind::Transport);
    assert!(allow_profiles.lifts().any(|(ty, _)| ty == id("SHAD")));

    // crew_plan::board refuses NoManualEnter=yes OpenTopped carriers while allowing NoManualEnter=no.
    let mut ares_force = model::Force::default();
    let ggi_profile = ares_profiles.get(id("GGI")).unwrap();
    ares_force.add(id("GGI"), ggi_profile, ggi_profile.hp);
    ares_force.add(id("SHAD"), ares_shad, ares_shad.hp);
    assert!(
        !crew_plan::board(
            &mut ares_force,
            &ares_profiles,
            id("GGI"),
            ggi_profile.hp,
            id("SHAD"),
            ares_shad.hp,
        ),
        "crew_plan must not board a NoManualEnter=yes OpenTopped carrier"
    );

    let mut allow_force = model::Force::default();
    let allow_ggi = allow_profiles.get(id("GGI")).unwrap();
    allow_force.add(id("GGI"), allow_ggi, allow_ggi.hp);
    allow_force.add(id("SHAD"), allow_shad, allow_shad.hp);
    assert!(
        crew_plan::board(
            &mut allow_force,
            &allow_profiles,
            id("GGI"),
            allow_ggi.hp,
            id("SHAD"),
            allow_shad.hp,
        ),
        "crew_plan still boards an OpenTopped carrier when NoManualEnter=no"
    );
}

#[test]
fn ares_no_manual_enter_excludes_gunner_carriers_from_repair_kit_and_free_seats() {
    let ini = "\
[VehicleTypes]\n0=LOCKEDFV\n1=FV\n\
[InfantryTypes]\n0=ENGINEER\n\
[LOCKEDFV]\nCost=600\nStrength=200\nArmor=light\nSpeed=10\nSight=8\nPassengers=1\nSizeLimit=1\nGunner=yes\nTurretCount=2\nWeaponCount=2\nWeapon1=M60\nWeapon2=RepairBullet\nNoManualEnter=yes\n\
[FV]\nCost=600\nStrength=200\nArmor=light\nSpeed=10\nSight=8\nPassengers=1\nSizeLimit=1\nGunner=yes\nTurretCount=2\nWeaponCount=2\nWeapon1=M60\nWeapon2=RepairBullet\n\
[ENGINEER]\nCost=500\nStrength=75\nArmor=none\nSpeed=4\nSight=4\nSize=1\nEngineer=yes\nIFVMode=1\n\
[M60]\nDamage=15\nROF=20\nRange=5\nProjectile=InvisibleLow\nWarhead=SA\n\
[RepairBullet]\nDamage=-25\nROF=20\nRange=2\nProjectile=InvisibleLow\nWarhead=MechRepair\n\
[InvisibleLow]\n\
[SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
[MechRepair]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let mut rules = {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        RuleSet::from_ini(&IniFile::from_str(ini)).unwrap()
    };
    rules.set_ares_for_test(true);
    let mut interner = crate::sim::intern::StringInterner::new();
    for name in ["LOCKEDFV", "FV", "ENGINEER"] {
        interner.intern(name);
    }
    let owner = interner.intern("Americans");
    let id = |name: &str| interner.get(name).unwrap();
    let profiles = model::Profiles::new(&interner, &rules);

    // LOCKEDFV interns before FV, so without the NoManualEnter check it would
    // be selected as the repair kit and mask the real repair IFV.
    assert!(profiles.get(id("LOCKEDFV")).unwrap().no_manual_enter);
    assert_eq!(
        profiles.repair_kit().map(|(carrier, _, _)| carrier),
        Some(id("FV")),
        "repair_kit must skip NoManualEnter=yes Gunner carriers and select FV"
    );

    // army::free_seats must report no gunner seat for LOCKEDFV, only for FV.
    let locked_unit = view::Own {
        id: 1,
        type_id: id("LOCKEDFV"),
        kind: model::Kind::Vehicle,
        cell: (10, 10),
        hp: 200,
        mission: None,
        in_team: false,
        category: crate::map::entities::EntityCategory::Unit,
        ammo_full: true,
        airborne: false,
        on_bridge: false,
        passengers: 0,
        cargo: Vec::new(),
        docked: false,
        deployed: false,
        deploy_transitioning: false,
        disguised_as_enemy: false,
        invulnerable: false,
    };
    let mut open_unit = locked_unit.clone();
    open_unit.id = 2;
    open_unit.type_id = id("FV");
    let view = view::View {
        frame: 0,
        owner,
        enemies: Vec::new(),
        own: vec![locked_unit, open_unit],
        allies: Vec::new(),
        seen: Vec::new(),
        formation: Default::default(),
        base_center: (10, 10),
        starts: vec![(10, 10)],
        map_size: (64, 64),
        tech: Vec::new(),
        huts: Vec::new(),
        neutral_garrisons: Vec::new(),
    };
    let seats = army::free_seats(&view, &profiles, &BrainTuning::default(), &army::ArmyState::default());
    assert_eq!(
        seats.gunners,
        vec![(2, id("FV"))],
        "free_seats must exclude NoManualEnter=yes Gunner carriers"
    );
}

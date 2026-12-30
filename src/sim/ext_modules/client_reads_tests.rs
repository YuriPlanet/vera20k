//! Client reads (RFC 0001 section 10): what this player's interface may
//! show, and above all what it may not (fog, shroud, cloak, disguise,
//! allies' details, spectators).
//!
//! The arena: Americans (the player), British (its mutual ally) and
//! Russians (the enemy). The player has explored the columns x < 16.

use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::CloakRuntime;
use crate::sim::ext_modules::cell_ref;
use crate::sim::house_state::HouseState;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::sim::world::intern_rule_type_ids;
use vera20k_wasm_ext::{Area, MAX_SCAN, NAME_VARIABLE, SCOPE_HOUSES, VarDecl, VarScope};

const DRIVE: &str = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";

fn rules() -> RuleSet {
    let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
        "[Countries]\n0=Americans\n1=Russians\n2=British\n\
         [InfantryTypes]\n0=E1\n1=SPY\n\
         [E1]\nStrength=125\n\
         [SPY]\nStrength=100\n\
         [VehicleTypes]\n0=MTNK\n1=STLTNK\n\
         [MTNK]\nStrength=300\nSpeed=4\n{DRIVE}\
         [STLTNK]\nStrength=200\nSpeed=4\nInvisible=yes\n{DRIVE}"
    ));
    RuleSet::from_ini(&ini).expect("test rules")
}

/// The explored columns of the player.
const EXPLORED: u16 = 16;

struct Scene {
    runtime: SimRuntime,
    americans: usize,
    russians: usize,
    british: usize,
    own_tank: u64,
    own_gi: u64,
    /// A British tank in unexplored ground: allies are always shown.
    ally_tank: u64,
    /// An enemy tank in explored ground.
    seen_tank: u64,
    /// An enemy tank in unexplored ground.
    fogged_tank: u64,
    /// An enemy `Invisible=yes` tank in explored ground.
    stealth_tank: u64,
    /// An enemy spy in explored ground wearing the player's GI.
    spy: u64,
    /// An enemy tank in explored ground, fully cloaked.
    cloaked_tank: u64,
}

fn scene() -> Scene {
    let rules = rules();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x10C1);
    let british = sim.intern("British");
    sim.houses_mut_for_test()
        .register(HouseState::new(british, 0, None, true, 10_000, 10));
    for (from, to) in [("AMERICANS", "BRITISH"), ("BRITISH", "AMERICANS")] {
        sim.house_alliances_mut_for_test()
            .entry(from.into())
            .or_default()
            .insert(to.into());
    }
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let mut spawn = |kind: &str, house: &str, x: u16, y: u16| {
        sim.spawn_object(kind, house, x, y, 0, &rules)
            .unwrap_or_else(|| panic!("{kind} at ({x}, {y})"))
    };
    let own_tank = spawn("MTNK", "Americans", 4, 4);
    let own_gi = spawn("E1", "Americans", 4, 8);
    let ally_tank = spawn("MTNK", "British", 26, 26);
    let seen_tank = spawn("MTNK", "Russians", 10, 10);
    let fogged_tank = spawn("MTNK", "Russians", 26, 10);
    let stealth_tank = spawn("STLTNK", "Russians", 10, 14);
    let spy = spawn("SPY", "Russians", 12, 6);
    let cloaked_tank = spawn("MTNK", "Russians", 8, 20);
    sim.resolve_type_handles(&rules);
    let index = |sim: &crate::sim::world::Simulation, name: &str| {
        let id = sim.interner().get(name).expect("house");
        sim.houses().index_of(id).expect("registered")
    };
    let (americans, russians, british) = (
        index(&sim, "Americans"),
        index(&sim, "Russians"),
        index(&sim, "British"),
    );
    let player = sim.interner().get("Americans").expect("player");
    // The arena starts without a fog map; the scene's is its 32x32 cells.
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    sim.fog_mut_for_test().reveal_cells_for_owner(
        player,
        (0..32_u16).flat_map(|y| (0..EXPLORED).map(move |x| (x, y))),
    );
    let gi = sim.interner().get("E1").expect("E1");
    sim.entity_mut_for_test(spy)
        .expect("spy")
        .disguise_mut_for_test()
        .acquire(0, Some(gi), Some(player));
    let mut cloak = CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    sim.entity_mut_for_test(cloaked_tank)
        .expect("tank")
        .install_cloak(Some(Box::new(cloak)));
    Scene {
        runtime: SimRuntime {
            simulation: sim,
            resources: std::sync::Arc::new(SimResources::new(rules)),
        },
        americans,
        russians,
        british,
        own_tank,
        own_gi,
        ally_tank,
        seen_tank,
        fogged_tank,
        stealth_tank,
        spy,
        cloaked_tank,
    }
}

impl Scene {
    fn player(&self) -> ClientView<'_> {
        self.view(Viewer {
            house: house_ref(self.americans),
            spectator: false,
            sees_whole_map: false,
        })
    }

    fn view(&self, viewer: Viewer) -> ClientView<'_> {
        ClientView {
            runtime: &self.runtime,
            viewer,
            local: LocalFacts::default(),
            source: Source::Mod,
            rules_ini: None,
            rules_gate: None,
        }
    }

    fn sim_mut(&mut self) -> &mut crate::sim::world::Simulation {
        &mut self.runtime.simulation
    }

    fn sim(&self) -> &crate::sim::world::Simulation {
        &self.runtime.simulation
    }

    fn techno(&self, name: &str) -> i64 {
        let handle = self.runtime.resources.rules.type_handle(name).expect(name);
        type_ref(NAME_TECHNO_TYPE, handle.0)
    }
}

fn prop(name: &str) -> i32 {
    property_id(name).unwrap_or_else(|| panic!("property {name}"))
}

fn read(view: &ClientView<'_>, reference: i64, name: &str) -> (i64, Status) {
    get(view, reference, prop(name)).expect("a valid read")
}

fn status(view: &ClientView<'_>, reference: i64, name: &str) -> Status {
    read(view, reference, name).1
}

fn query(scope: i32) -> Query {
    Query {
        scope,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: Vec::new(),
        max_scan: MAX_SCAN,
    }
}

fn clause_query(clauses: &[(&str, Op, i64)]) -> Query {
    let mut query = query(SCOPE_OBJECTS);
    query
        .clauses
        .extend(clauses.iter().map(|&(name, op, value)| Clause {
            subject: ClauseSubject::Property(prop(name)),
            op,
            value,
        }));
    query
}

fn found(view: &ClientView<'_>, query: &Query) -> Vec<i64> {
    let (page, status) = find(view, query, 64).expect("a valid find");
    assert_eq!(status, Status::Ok);
    page.found
        .into_iter()
        .map(|(_, reference)| reference)
        .collect()
}

fn objects(ids: &[u64]) -> Vec<i64> {
    ids.iter().map(|&id| id as i64).collect()
}

#[test]
fn under_fog_of_war_explored_ground_out_of_sight_hides_enemies() {
    let mut scene = scene();
    scene
        .sim_mut()
        .session_mut_for_test()
        .game_options_mut_for_test()
        .fog_of_war = true;
    let view = scene.player();
    // Explored, but nothing of the player's sees it now.
    assert!(!sees_object(&view, scene.seen_tank as i64));
    assert_eq!(status(&view, scene.seen_tank as i64, "Type"), Status::Gone);
    // Cells out of sight keep their public facts only.
    let cell = cell_ref(10, 10);
    assert_eq!(status(&view, cell, "LandType"), Status::Ok);
    assert_eq!(read(&view, cell, "Ore"), (0, Status::Refused));
    // The player's own and allied objects stay.
    assert!(sees_object(&view, scene.own_tank as i64));
    assert!(sees_object(&view, scene.ally_tank as i64));
}

#[test]
fn local_fog_sight_shows_the_tank_to_the_interface_only() {
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::vision::SightAdmission;

    for mode in [
        ScenarioGameMode::Skirmish,
        ScenarioGameMode::Lan,
        ScenarioGameMode::Wol,
    ] {
        let mut scene = scene();
        let scout = scene.own_tank;
        let target = scene.seen_tank as i64;
        let sim = scene.sim_mut();
        let viewer = sim.intern("Americans");
        sim.session_mut_for_test().set_game_mode(mode);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        // (10, 10) is more than eight but less than ten cells from (4, 4).
        sim.fog_mut_for_test().retain_sight_admission(
            scout,
            viewer,
            SightAdmission {
                latched: true,
                owner: viewer,
                origin: (4, 4, 0),
                radius: 8,
                cells: vec![(4, 4)],
            },
            false,
        );
        let visible = |view: &ClientView<'_>| {
            view.reader()
                .read_in(target, prop("Visible"), view.own_view())
                .unwrap()
        };
        assert!(!sees_object(&scene.player(), target));
        assert_eq!(visible(&scene.player()), (0, Status::Ok));
        scene
            .runtime
            .simulation
            .prepare_match_fog_view("Americans", &scene.runtime.resources.rules);
        let local = scene.player();
        assert!(sees_object(&local, target));
        assert_eq!(status(&local, target, "Type"), Status::Ok);
        assert_eq!(visible(&local), (0, Status::Ok));
    }
}

#[test]
fn an_allys_objects_show_like_any_seen_object() {
    let scene = scene();
    let view = scene.player();
    let tank = scene.ally_tank as i64;
    // Outside the explored ground, yet shown: allies always are.
    assert!(sees_object(&view, tank));
    assert_eq!(
        read(&view, tank, "Owner"),
        (house_ref(scene.british), Status::Ok)
    );
    assert_eq!(read(&view, tank, "Health"), (300, Status::Ok));
    for name in ["Mission", "Target", "Ammo", "Visible"] {
        assert_eq!(read(&view, tank, name), (0, Status::Refused), "{name}");
    }
}

#[test]
fn invisible_and_cloaked_enemies_do_not_exist_unless_detected() {
    let mut scene = scene();
    {
        let view = scene.player();
        for tank in [scene.stealth_tank, scene.cloaked_tank] {
            assert!(!sees_object(&view, tank as i64));
            assert_eq!(read(&view, tank as i64, "Type"), (0, Status::Gone));
        }
    }
    // A sensor of the player's over the cloaked tank detects it.
    let player = scene.sim_mut().interner().get("Americans").expect("player");
    scene
        .sim_mut()
        .fog_mut_for_test()
        .sensors_add_at(player, (8, 20), 2);
    let view = scene.player();
    assert!(sees_object(&view, scene.cloaked_tank as i64));
    assert_eq!(
        read(&view, scene.cloaked_tank as i64, "Type"),
        (scene.techno("MTNK"), Status::Ok)
    );
    assert!(!sees_object(&view, scene.stealth_tank as i64));
}

#[test]
fn find_lists_only_what_the_player_sees() {
    let scene = scene();
    let view = scene.player();
    let listed = found(&view, &query(SCOPE_OBJECTS));
    for id in [
        scene.own_tank,
        scene.own_gi,
        scene.ally_tank,
        scene.seen_tank,
        scene.spy,
    ] {
        assert!(listed.contains(&(id as i64)), "{id} listed");
    }
    for id in [scene.fogged_tank, scene.stealth_tank, scene.cloaked_tank] {
        assert!(!listed.contains(&(id as i64)), "{id} not listed");
    }
}

#[test]
fn find_clauses_read_through_the_gate() {
    let scene = scene();
    let view = scene.player();
    // `Mission` is the owner's: no other object passes a clause on it.
    let mut missions = query(SCOPE_OBJECTS);
    missions.clauses.push(Clause {
        subject: ClauseSubject::Property(prop("Mission")),
        op: Op::Ge,
        value: 0,
    });
    assert_eq!(
        found(&view, &missions),
        objects(&[scene.own_tank, scene.own_gi])
    );
    // A viewpoint other than the player's own house is not honoured.
    let mut relation = query(SCOPE_HOUSES);
    relation.viewpoint = house_ref(scene.russians);
    relation.clauses.push(Clause {
        subject: ClauseSubject::Property(prop("Relation")),
        op: Op::Eq,
        value: 0,
    });
    assert_eq!(found(&view, &relation), vec![house_ref(scene.americans)]);
    // Houses are listed, money only for the own one.
    let mut money = query(SCOPE_HOUSES);
    money.clauses.push(Clause {
        subject: ClauseSubject::Property(prop("Money")),
        op: Op::Ge,
        value: 0,
    });
    assert_eq!(found(&view, &money), vec![house_ref(scene.americans)]);
    assert_eq!(found(&view, &query(SCOPE_HOUSES)).len(), 3);
}

/// Declared variables 1000.. in order: house private, house allies, object
/// in sight, global public, global private, object private.
fn declare_vars(scene: &mut Scene) {
    let decl = |name: &str, scope, visibility, default| VarDecl {
        name: name.to_owned(),
        scope,
        visibility,
        default,
    };
    let decls = [
        decl("HousePrivate", VarScope::House, Visibility::Private, 7),
        decl("HouseAllies", VarScope::House, Visibility::Allies, 8),
        decl("ObjectInSight", VarScope::Object, Visibility::InSight, 9),
        decl("GlobalPublic", VarScope::Global, Visibility::Public, 10),
        decl("GlobalPrivate", VarScope::Global, Visibility::Private, 11),
        decl("ObjectPrivate", VarScope::Object, Visibility::Private, 12),
    ];
    scene
        .sim_mut()
        .ext_modules_mut()
        .declare_vars(std::iter::once((ModuleSource::Mod, decls.as_slice())));
}

#[test]
fn lookup_and_name_of_answer_the_simulations_names() {
    let mut scene = scene();
    declare_vars(&mut scene);
    let view = scene.player();
    assert_eq!(
        lookup(&view, NAME_VARIABLE, "HouseAllies").expect("valid"),
        (1001, Status::Ok)
    );
    assert_eq!(
        lookup(&view, NAME_VARIABLE, "map.HouseAllies").expect("valid"),
        (-1, Status::NotFound)
    );
    assert_eq!(
        lookup(&view, NAME_PROPERTY, "Money").expect("valid"),
        (prop("Money"), Status::Ok)
    );
    let mtnk = lookup(&view, NAME_TECHNO_TYPE, "MTNK").expect("valid");
    assert_eq!(mtnk.1, Status::Ok);
    assert_eq!(
        name_of(&view, NAME_TECHNO_TYPE, mtnk.0).expect("valid"),
        ("MTNK".to_owned(), Status::Ok)
    );
    assert_eq!(
        name_of(&view, NAME_VARIABLE, 1003).expect("valid"),
        ("GlobalPublic".to_owned(), Status::Ok)
    );
    // The glue's name kinds, and kinds past the table.
    assert_eq!(
        lookup(&view, NAME_NOTIFY, "x").expect("valid").1,
        Status::Unsupported
    );
    assert_eq!(
        lookup(&view, NAME_HOTKEY, "x").expect("valid").1,
        Status::Unsupported
    );
    assert!(lookup(&view, NAME_KINDS, "x").is_err());
    assert!(name_of(&view, -1, 0).is_err());
}

#[test]
fn has_kind_adds_the_client_tables() {
    let scene = scene();
    let view = scene.player();
    assert!(has_kind(&view, TABLE_PROPERTY, prop("Selected")));
    assert!(has_kind(&view, TABLE_PROPERTY, prop("Money")));
    let node_properties = [
        "ArtFrame",
        "ArtFrames",
        "ArtSpeed",
        "ArtLoop",
        "Draggable",
        "ArtFit",
    ];
    for name in node_properties {
        assert!(has_kind(&view, TABLE_PROPERTY, prop(name)), "{name}");
    }
    assert!(has_kind(&view, TABLE_NAME_KIND, NAME_NOTIFY));
    assert!(has_kind(&view, TABLE_NAME_KIND, NAME_HOTKEY));
    assert!(has_kind(&view, TABLE_NODE_KIND, node_kind::BAR));
    assert!(!has_kind(&view, TABLE_NODE_KIND, node_kind::BAR + 1));
    assert!(has_kind(&view, TABLE_CLIENT_EVENT, client_event::SIM_EVENT));
    assert!(has_kind(&view, TABLE_CLIENT_EVENT, client_event::ART_ENDED));
    assert!(has_kind(&view, TABLE_CLIENT_EVENT, client_event::DRAG_ENDED));
    assert!(!has_kind(
        &view,
        TABLE_CLIENT_EVENT,
        client_event::DRAG_ENDED + 1
    ));
    assert!(has_kind(
        &view,
        TABLE_CLIENT_ACTION,
        client_action::REGISTER_HOTKEY
    ));
    assert!(!has_kind(
        &view,
        TABLE_CLIENT_ACTION,
        client_action::HOME_CAMERA
    ));
}

/// A house's `Difficulty` is public; the `Bot*` properties are the
/// simulation's only, the own house's too. A computer's native row counts
/// hardest first, while a house a player controls holds the campaign menu
/// row itself: both read 0 for easy and 2 for hard.
#[test]
fn house_difficulty_is_public_and_bot_properties_are_the_simulations() {
    use crate::sim::house_state::HouseDifficulty;
    let mut scene = scene();
    for house in [scene.americans, scene.british, scene.russians] {
        assert_eq!(
            read(&scene.player(), house_ref(house), "Difficulty"),
            (1, Status::Ok),
            "house {house} plays the normal row"
        );
    }
    // An Easy campaign: the player's row 0, the computer's row 2.
    for (name, row) in [("Americans", HouseDifficulty::Hard), ("Russians", HouseDifficulty::Easy)] {
        let id = scene.runtime.simulation.interner().get(name).expect("house");
        scene
            .sim_mut()
            .houses_mut_for_test()
            .get_mut(&id)
            .expect("registered")
            .set_difficulty_for_test(row);
    }
    let view = scene.player();
    assert_eq!(read(&view, house_ref(scene.americans), "Difficulty"), (0, Status::Ok));
    assert_eq!(read(&view, house_ref(scene.russians), "Difficulty"), (0, Status::Ok));
    for house in [scene.americans, scene.british, scene.russians] {
        for name in ["BotStatus", "BotSeat", "BotFile", "BotDigest", "BotFrameOps"] {
            assert_eq!(
                read(&view, house_ref(house), name),
                (0, Status::Refused),
                "house {house} {name}"
            );
        }
    }
}

#[test]
fn house_money_property_includes_ares_stored_ore() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = crate::sim::arena_fixture::clear_ground_ini(
        "[General]\nAIVirtualPurifiers=0,0,0\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=AREFN\n\
         [AREFN]\nStrength=500\nRefinery=yes\nStorage=30\nRefinery.UseStorage=yes\n\
         [Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("ares rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x10C2);
    intern_rule_type_ids(sim.interner_mut_for_test(), &rules);
    sim.resolve_type_handles(&rules);
    let refinery = sim
        .spawn_object("AREFN", "Americans", 8, 8, 0, &rules)
        .expect("refinery placed");
    let americans = sim.interner().get("Americans").expect("Americans");
    let house_index = sim.houses().index_of(americans).expect("registered");
    let cash_before = sim.houses()[&americans].economy().credits();
    sim.pay_refinery_owner_for_test(&rules, refinery, 0, 20);
    let economy = sim.houses()[&americans].economy();
    assert_eq!(economy.credits(), cash_before, "Ares deposits to storage");
    assert_eq!(economy.available_money(), cash_before + 500);

    let runtime = SimRuntime {
        simulation: sim,
        resources: std::sync::Arc::new(SimResources::new(rules)),
    };
    let view = ClientView {
        runtime: &runtime,
        viewer: Viewer {
            house: house_ref(house_index),
            spectator: false,
            sees_whole_map: false,
        },
        local: LocalFacts::default(),
        source: Source::Mod,
        rules_ini: None,
        rules_gate: None,
    };
    assert_eq!(
        get(&view, house_ref(house_index), prop("Money")).expect("valid"),
        (i64::from(cash_before + 500), Status::Ok),
    );
}

#[test]
fn client_rules_get_reads_merged_rules_and_hides_scenario_and_house_state() {
    use crate::map::ext_module_pack::{RULES_PACK, UI_PACK, pack_lines};
    use crate::rules::ini_parser::IniFile;

    let mut scene = scene();
    let rules_pack_lines = pack_lines(b"\0asm\x01\x00\x00\x00dummy-rules-wasm")
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");
    let ui_pack_lines = pack_lines(b"\0asm\x01\x00\x00\x00dummy-ui-wasm")
        .iter()
        .map(|(k, v)| format!("{k}={v}"))
        .collect::<Vec<_>>()
        .join("\n");
    let base = IniFile::from_str(
        "[General]\nBuildSpeed=.7\n\
         [AI]\nBuildPower=GAPOWR,NAPOWR,YAPOWR\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\nCostUnitsMult=0.9\n\
         [MTNK]\nPrerequisite=GAWEAP\nHarvester=no\n\
         [CustomModSection]\nMode=Coop\n",
    );
    let map_patch = IniFile::from_str(&format!(
        "[Houses]\n0=Americans\n1=USSR\n2=HouseNameLongerThanTwentyChars\n\
         [Americans]\nCredits=2500\nNodeCount=1\n000=GAPOWR,10,10\nAllies=Americans\n\
         PlayerControl=yes\nRatioTeamAircraft=0.2\nRatioTeamInfantry=0.3\n\
         RatioTeamUnits=0.5\nRatioAITriggerTeam=0.4\nDegrades=no\n\
         [USSR]\nSide=Nod\nCredits=9999\nNodeCount=2\n000=NAPOWR,20,20\n\
         [HouseNameLongerThan]\nCredits=777\n\
         [Units]\n0=USSR,MTNK,256,40,40,0,Guard\n\
         [Structures]\n0=USSR,NAPOWR,256,42,42\n\
         [VeraDerelicts]\n0=yes\n\
         [Triggers]\n01000000=USSR,<none>,Ambush,0,1,1,1,0\n\
         [TeamTypes]\n0=01000001-G\n1=VeryLongTeamIdentifier123456\n2=GhostTeamNoBody\n\
         [01000001-G]\nName=SecretAmbush\nHouse=USSR\n\
         [VeryLongTeamIdentifier12]\nName=TruncatedTeam\n\
         [TaskForces]\n0=01000002-G\n\
         [01000002-G]\n0=5,APOC\n\
         [ScriptTypes]\n0=01000003-G\n\
         [01000003-G]\n0=0,12\n\
         [Waypoints]\n0=12345\n\
         [IsoMapPack5]\n1=AAAA\n\
         [{RULES_PACK}]\n{rules_pack_lines}\n\
         [{UI_PACK}]\n{ui_pack_lines}\n"
    ));
    // Exercise merged (projection/exact-lookup) INI mode as production uses.
    let mut merged = base;
    merged.merge(&map_patch);
    let gate = ClientRulesGate::from_ini(&merged);

    // Without rules_ini anywhere, client_rules_get answers Unsupported.
    let empty_view = scene.player();
    assert_eq!(
        rules_get(&empty_view, "MTNK", "Prerequisite").unwrap(),
        (None, Status::Unsupported)
    );

    // Works through ClientView.rules_ini + precomputed O(1) ClientRulesGate
    // with NO simulation modules installed.
    assert!(scene.runtime.simulation.ext_modules().is_empty());
    let view = ClientView {
        rules_ini: Some(&merged),
        rules_gate: Some(&gate),
        ..scene.player()
    };
    assert_eq!(
        rules_get(&view, "MTNK", "Prerequisite").unwrap(),
        (Some("GAWEAP".into()), Status::Ok)
    );
    assert_eq!(
        rules_get(&view, "AI", "BuildPower").unwrap(),
        (Some("GAPOWR,NAPOWR,YAPOWR".into()), Status::Ok)
    );
    assert_eq!(
        rules_get(&view, "CustomModSection", "Mode").unwrap(),
        (Some("Coop".into()), Status::Ok)
    );
    assert_eq!(
        rules_get(&view, "MTNK", "NoSuchKey").unwrap(),
        (None, Status::Ok)
    );
    // An unlisted or bodyless team ID returns NotFound (no membership oracle).
    assert_eq!(
        rules_get(&view, "GhostTeamNoBody", "Name").unwrap(),
        (None, Status::Ok)
    );

    // Country rules stay readable even when a House shares the Country name,
    // while scenario-house keys, team ratios, base nodes and NUL-padded keys are refused.
    assert_eq!(
        rules_get(&view, "Americans", "Side").unwrap(),
        (Some("GDI".into()), Status::Ok)
    );
    assert_eq!(
        rules_get(&view, "Americans", "CostUnitsMult").unwrap(),
        (Some("0.9".into()), Status::Ok)
    );
    for hidden_key in [
        "Credits",
        "credits",
        "Credits\0x",
        "NodeCount",
        "000",
        "Allies",
        "PlayerControl",
        "RatioTeamAircraft",
        "RatioTeamInfantry",
        "RatioTeamUnits",
        "RatioAITriggerTeam",
        "Degrades",
    ] {
        assert_eq!(
            rules_get(&view, "Americans", hidden_key).unwrap(),
            (None, Status::Refused),
            "Americans.{hidden_key} must be refused"
        );
    }

    // Pure scenario house (including 20-char native truncation), team/taskforce/script
    // bodies (including 24-char truncated team ID), embedded module packs, VeraDerelicts,
    // and map-scenario sections are refused for both players and sees_whole_map spectators.
    let spectator_view = ClientView {
        rules_ini: Some(&merged),
        rules_gate: Some(&gate),
        ..scene.view(Viewer {
            house: 0,
            spectator: true,
            sees_whole_map: true,
        })
    };
    for (sec, key) in [
        ("Units", "0"),
        ("units", "999"),
        ("Structures", "0"),
        ("VeraDerelicts", "0"),
        ("Infantry", "0"),
        ("Aircraft", "0"),
        ("Terrain", "0"),
        ("Smudge", "0"),
        ("IsoMapPack5", "1"),
        ("OverlayPack", "1"),
        ("OverlayDataPack", "1"),
        ("Triggers", "01000000"),
        ("Events", "01000000"),
        ("Actions", "01000000"),
        ("Tags", "01000000"),
        ("CellTags", "0"),
        ("TeamTypes", "0"),
        ("01000001-G", "Name"),
        ("VeryLongTeamIdentifier12", "Name"),
        ("TaskForces", "0"),
        ("01000002-G", "0"),
        ("ScriptTypes", "0"),
        ("01000003-G", "0"),
        ("AITriggerTypes", "0"),
        ("AITriggerTypesEnable", "0"),
        ("VariableNames", "0"),
        ("Houses", "0"),
        ("USSR", "Credits"),
        ("USSR", "Side"),
        ("HouseNameLongerThan", "Credits"),
        ("Waypoints", "0"),
        ("Digest", "1"),
        (RULES_PACK, "1"),
        (UI_PACK, "1"),
    ] {
        assert_eq!(
            rules_get(&view, sec, key).unwrap(),
            (None, Status::Refused),
            "player read of [{sec}] {key} must be refused"
        );
        assert_eq!(
            rules_get(&spectator_view, sec, key).unwrap(),
            (None, Status::Refused),
            "spectator read of [{sec}] {key} must be refused"
        );
    }

    // Also verify fresh-mode INI (CRC key lookup) blocks NUL-padded house keys.
    let fresh_view = ClientView {
        rules_ini: Some(&map_patch),
        rules_gate: None,
        ..scene.player()
    };
    assert_eq!(
        rules_get(&fresh_view, "Americans", "Credits\0x").unwrap(),
        (None, Status::Refused)
    );
    assert_eq!(
        rules_get(&fresh_view, RULES_PACK, "1").unwrap(),
        (None, Status::Refused)
    );

    // Fallback to Simulation::ext_modules().rules_ini() when ClientView.rules_ini is None.
    scene.sim_mut().ext_modules_mut().keep_rules_ini(merged);
    let fallback_view = scene.player();
    assert_eq!(
        rules_get(&fallback_view, "General", "BuildSpeed").unwrap(),
        (Some(".7".into()), Status::Ok)
    );
    assert_eq!(
        rules_get(&fallback_view, RULES_PACK, "1").unwrap(),
        (None, Status::Refused)
    );
}

#[test]
fn dynamic_weapon_and_occupant_reach_are_not_foreign_client_facts() {
    let scene = scene();
    let view = scene.player();
    for id in [scene.spy, scene.seen_tank, scene.ally_tank] {
        assert!(sees_object(&view, id as i64));
        for name in ["ActiveWeapon", "OccupiedReach"] {
            assert_eq!(
                read(&view, id as i64, name),
                (0, Status::Refused),
                "{id} {name}"
            );
        }
    }
}

#[test]
fn client_pending_delete_own_rows_are_gone_and_not_listed() {
    let mut scene = scene();
    let own = scene.own_tank;
    let live = scene.own_gi;
    let seen = scene.seen_tank;
    let fogged = scene.fogged_tank;
    {
        let view = scene.player();
        assert_eq!(read(&view, own as i64, "Type").1, Status::Ok);
        assert!(found(&view, &query(SCOPE_OBJECTS)).contains(&(own as i64)));
    }
    assert!(scene.sim_mut().entities_mut_for_test().begin_uninit(own));
    assert!(scene.sim_mut().entities().get(own).is_some(), "raw row remains pending delete");
    let view = scene.player();
    for name in ["Type", "Owner", "Health", "OnMap"] {
        assert_eq!(
            read(&view, own as i64, name),
            (0, Status::Gone),
            "own pending-delete {name} answers Gone"
        );
    }
    assert!(!found(&view, &query(SCOPE_OBJECTS)).contains(&(own as i64)));
    // Live own and visible enemy rows keep working; fogged enemy stays Gone.
    assert_eq!(read(&view, live as i64, "Type").1, Status::Ok);
    assert_eq!(read(&view, seen as i64, "Type").1, Status::Ok);
    assert_eq!(read(&view, fogged as i64, "Type"), (0, Status::Gone));
}

#[test]
fn disguise_reports_worn_house_and_relation_not_real_owner() {
    let mut scene = scene();
    let spy_id = scene.spy;
    let spy = spy_id as i64;
    {
        let view = scene.player();
        assert!(sees_object(&view, spy));
        assert_eq!(
            read(&view, spy, "Owner"),
            (house_ref(scene.americans), Status::Ok)
        );
        assert_eq!(read(&view, spy, "Type"), (scene.techno("E1"), Status::Ok));
        assert_eq!(
            read(&view, spy, "Relation"),
            (0, Status::Ok),
            "worn house is this viewer, not the real Russian owner"
        );
        for name in [
            "Mission",
            "Target",
            "Ammo",
            "Visible",
            "ActiveWeapon",
            "OccupiedReach",
        ] {
            assert_eq!(
                read(&view, spy, name),
                (0, Status::Refused),
                "{name} stays refused on a seen disguise"
            );
        }
        assert_eq!(
            found(&view, &clause_query(&[("Relation", Op::Eq, 2)])),
            objects(&[scene.seen_tank]),
            "disguised spy is not listed as an enemy"
        );
        assert_eq!(
            found(
                &view,
                &clause_query(&[("Visible", Op::Eq, 1), ("Relation", Op::Eq, 2)])
            ),
            objects(&[scene.seen_tank])
        );
    }
    // Wearing the allied house reports ally and hides the Russian owner.
    let british = scene.sim().interner().get("British").expect("British");
    let gi = scene.sim().interner().get("E1").expect("E1");
    scene
        .sim_mut()
        .entities_mut_for_test()
        .get_mut(spy_id)
        .expect("spy")
        .disguise_mut_for_test()
        .acquire(0, Some(gi), Some(british));
    {
        let view = scene.player();
        assert_eq!(
            read(&view, spy, "Owner"),
            (house_ref(scene.british), Status::Ok)
        );
        assert_eq!(read(&view, spy, "Relation"), (1, Status::Ok));
        assert_eq!(
            found(&view, &clause_query(&[("Relation", Op::Eq, 1)])),
            objects(&[scene.ally_tank, scene.spy])
        );
        assert_eq!(
            found(&view, &clause_query(&[("Relation", Op::Eq, 2)])),
            objects(&[scene.seen_tank])
        );
    }
    // Clearing the disguise reveals the real Russian owner and enemy relation.
    assert!(scene.sim_mut().clear_disguise(spy_id));
    let view = scene.player();
    assert_eq!(
        read(&view, spy, "Owner"),
        (house_ref(scene.russians), Status::Ok)
    );
    assert_eq!(read(&view, spy, "Type"), (scene.techno("SPY"), Status::Ok));
    assert_eq!(read(&view, spy, "Relation"), (2, Status::Ok));
    assert_eq!(
        found(&view, &clause_query(&[("Relation", Op::Eq, 2)])),
        objects(&[scene.seen_tank, scene.spy])
    );
    assert_eq!(read(&view, spy, "Visible"), (0, Status::Refused));
}

#[test]
fn invalid_disguise_house_fails_closed_never_real_owner() {
    let scene = scene();
    let view = scene.player();
    let (entity, status) = scene
        .sim()
        .entities()
        .get_with_status(scene.spy)
        .expect("spy");
    let real_owner = entity.owner();
    let americans = scene.sim().interner().get("Americans").expect("Americans");
    assert_eq!(
        real_owner,
        scene.sim().interner().get("Russians").expect("Russians")
    );
    let registered = scene.sim().houses().order().len();
    for house in [registered, usize::MAX] {
        let broken = Sight::Disguised {
            worn: Some(0),
            house,
        };
        assert_eq!(broken.disguised_house(&view), None, "no house at {house}");
        assert_eq!(
            broken.normalized(&view),
            Sight::Unseen,
            "invalid disguise house {house} is unseen"
        );
        assert_eq!(sight_owner(&view, entity, broken), None);
        assert_ne!(
            sight_owner(&view, entity, broken),
            Some(real_owner),
            "invalid disguise house {house} must not fall back to the real owner"
        );
    }
    // A valid disguise owner and an ordinary sight still resolve as before.
    let valid = sight(&view, entity, status);
    assert!(matches!(valid, Sight::Disguised { .. }));
    assert_eq!(sight_owner(&view, entity, valid), Some(americans));
    let (tank, _) = scene
        .sim()
        .entities()
        .get_with_status(scene.seen_tank)
        .expect("tank");
    assert_eq!(
        sight_owner(&view, tank, Sight::AsItself),
        Some(tank.owner())
    );
    assert_eq!(sight_owner(&view, tank, Sight::Unseen), None);
}

#[test]
fn visible_clause_and_direct_reads_cover_own_limbo_seen_and_unseen() {
    let mut scene = scene();
    let own_tank = scene.own_tank;
    let own = scene.own_tank as i64;
    let seen = scene.seen_tank as i64;
    let fogged = scene.fogged_tank as i64;
    let all_listed = objects(&[
        scene.own_tank,
        scene.own_gi,
        scene.ally_tank,
        scene.seen_tank,
        scene.spy,
    ]);
    {
        let view = scene.player();
        // Own on-map object: native Visible 1 and direct reads agree.
        assert_eq!(read(&view, own, "OnMap"), (1, Status::Ok));
        assert_eq!(read(&view, own, "Visible"), (1, Status::Ok));
        assert_eq!(read(&view, own, "Relation"), (0, Status::Ok));
        assert_eq!(found(&view, &query(SCOPE_OBJECTS)), all_listed);
        assert_eq!(
            found(&view, &clause_query(&[("Visible", Op::Eq, 1)])),
            all_listed
        );
        assert!(found(&view, &clause_query(&[("Visible", Op::Eq, 0)])).is_empty());
        // Seen foreign object: direct Visible stays refused; the clause reads 1.
        assert_eq!(read(&view, seen, "Visible"), (0, Status::Refused));
        assert_eq!(read(&view, seen, "OnMap"), (1, Status::Ok));
        assert_eq!(read(&view, seen, "Relation"), (2, Status::Ok));
        assert_eq!(
            found(
                &view,
                &clause_query(&[("Visible", Op::Eq, 1), ("Relation", Op::Eq, 2)])
            ),
            objects(&[scene.seen_tank])
        );
        assert!(found(&view, &clause_query(&[("Visible", Op::Ge, 1)])).contains(&seen));
        // Unseen object: direct reads are Gone; neither Visible clause lists it.
        assert!(!sees_object(&view, fogged));
        assert_eq!(read(&view, fogged, "Type"), (0, Status::Gone));
        assert_eq!(read(&view, fogged, "Owner"), (0, Status::Gone));
        assert_eq!(read(&view, fogged, "Relation"), (0, Status::Gone));
        assert!(!found(&view, &clause_query(&[("Visible", Op::Eq, 0)])).contains(&fogged));
        assert!(!found(&view, &clause_query(&[("Visible", Op::Eq, 1)])).contains(&fogged));
    }
    // Own object kept off the map (limbo): identity stays with OnMap=0 and
    // native Visible=0; Visible clauses answer truthfully instead of guessing.
    scene
        .sim_mut()
        .entities_mut_for_test()
        .status_mut_for_test(own_tank)
        .expect("status")
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    {
        let view = scene.player();
        assert!(sees_object(&view, own));
        assert_eq!(read(&view, own, "Type"), (scene.techno("MTNK"), Status::Ok));
        assert_eq!(read(&view, own, "OnMap"), (0, Status::Ok));
        assert_eq!(read(&view, own, "Visible"), (0, Status::Ok));
        assert_eq!(read(&view, own, "Relation"), (0, Status::Ok));
        assert!(found(&view, &query(SCOPE_OBJECTS)).contains(&own));
        let visible = found(&view, &clause_query(&[("Visible", Op::Eq, 1)]));
        assert!(!visible.contains(&own));
        assert_eq!(
            visible,
            objects(&[scene.own_gi, scene.ally_tank, scene.seen_tank, scene.spy])
        );
        assert_eq!(
            found(&view, &clause_query(&[("Visible", Op::Eq, 0)])),
            objects(&[scene.own_tank])
        );
        assert_eq!(
            found(&view, &clause_query(&[("Visible", Op::Ne, 1)])),
            objects(&[scene.own_tank])
        );
    }
    // Back on the map, the same object is Visible=1 again.
    scene
        .sim_mut()
        .entities_mut_for_test()
        .status_mut_for_test(own_tank)
        .expect("status")
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    let view = scene.player();
    assert_eq!(read(&view, own, "OnMap"), (1, Status::Ok));
    assert_eq!(read(&view, own, "Visible"), (1, Status::Ok));
    assert!(found(&view, &clause_query(&[("Visible", Op::Eq, 1)])).contains(&own));
    assert!(found(&view, &clause_query(&[("Visible", Op::Eq, 0)])).is_empty());
}

#[test]
fn relation_tracks_alliance_graph_and_owner_changes() {
    let mut scene = scene();
    let rules = scene.runtime.resources.rules.clone();
    let extra_ally = scene
        .sim_mut()
        .spawn_object("MTNK", "British", 14, 14, 0, &rules)
        .expect("allied tank in explored ground");
    let extra = extra_ally as i64;
    let seen_id = scene.seen_tank;
    let seen = seen_id as i64;
    let ally = scene.ally_tank as i64;
    let enemy_query = clause_query(&[("Relation", Op::Eq, 2)]);
    let ally_query = clause_query(&[("Relation", Op::Eq, 1)]);
    {
        let view = scene.player();
        assert_eq!(read(&view, extra, "Relation"), (1, Status::Ok));
        assert_eq!(read(&view, ally, "Relation"), (1, Status::Ok));
        assert_eq!(read(&view, seen, "Relation"), (2, Status::Ok));
        assert_eq!(
            read(&view, scene.own_gi as i64, "Relation"),
            (0, Status::Ok)
        );
        assert_eq!(
            found(&view, &ally_query),
            objects(&[scene.ally_tank, extra_ally])
        );
        assert_eq!(found(&view, &enemy_query), objects(&[scene.seen_tank]));
    }
    // Dropping the alliance turns the in-sight ally into an enemy in reads
    // and Find, and hides the out-of-sight former ally.
    scene
        .sim_mut()
        .house_alliances_mut_for_test()
        .get_mut("AMERICANS")
        .expect("Americans")
        .remove("BRITISH");
    {
        let view = scene.player();
        assert_eq!(read(&view, extra, "Relation"), (2, Status::Ok));
        assert_eq!(read(&view, ally, "Relation"), (0, Status::Gone));
        assert_eq!(read(&view, ally, "Owner"), (0, Status::Gone));
        assert_eq!(
            found(&view, &enemy_query),
            objects(&[scene.seen_tank, extra_ally])
        );
        assert!(found(&view, &ally_query).is_empty());
        assert!(!found(&view, &query(SCOPE_OBJECTS)).contains(&ally));
    }
    // Restoring the alliance brings both back as allies.
    scene
        .sim_mut()
        .house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("BRITISH".into());
    {
        let view = scene.player();
        assert_eq!(read(&view, extra, "Relation"), (1, Status::Ok));
        assert_eq!(read(&view, ally, "Relation"), (1, Status::Ok));
        assert_eq!(
            found(&view, &ally_query),
            objects(&[scene.ally_tank, extra_ally])
        );
        assert_eq!(found(&view, &enemy_query), objects(&[scene.seen_tank]));
    }
    // Owner changes are reflected in Owner, Relation and readable properties.
    let british = scene.sim().interner().get("British").expect("British");
    let americans = scene.sim().interner().get("Americans").expect("Americans");
    let russians = scene.sim().interner().get("Russians").expect("Russians");
    scene.sim_mut().change_owner(seen_id, british);
    {
        let view = scene.player();
        assert_eq!(
            read(&view, seen, "Owner"),
            (house_ref(scene.british), Status::Ok)
        );
        assert_eq!(read(&view, seen, "Relation"), (1, Status::Ok));
        assert_eq!(
            found(&view, &ally_query),
            objects(&[scene.ally_tank, scene.seen_tank, extra_ally])
        );
    }
    scene.sim_mut().change_owner(seen_id, americans);
    {
        let view = scene.player();
        assert_eq!(
            read(&view, seen, "Owner"),
            (house_ref(scene.americans), Status::Ok)
        );
        assert_eq!(read(&view, seen, "Relation"), (0, Status::Ok));
        assert_eq!(read(&view, seen, "Mission").1, Status::Ok);
        assert_eq!(read(&view, seen, "Visible"), (1, Status::Ok));
    }
    scene.sim_mut().change_owner(seen_id, russians);
    {
        let view = scene.player();
        assert_eq!(
            read(&view, seen, "Owner"),
            (house_ref(scene.russians), Status::Ok)
        );
        assert_eq!(read(&view, seen, "Relation"), (2, Status::Ok));
        assert_eq!(read(&view, seen, "Mission"), (0, Status::Refused));
    }
}

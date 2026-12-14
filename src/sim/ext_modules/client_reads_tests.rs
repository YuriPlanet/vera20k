//! Client reads (RFC 0001 section 10): what this player's interface may
//! show, and above all what it may not (fog, shroud, cloak, disguise,
//! allies' details, spectators).
//!
//! The arena: Americans (the player), British (its mutual ally) and
//! Russians (the enemy). The player has explored the columns x < 16.

use super::*;
use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::{CloakRuntime, DisguiseRuntime};
use crate::sim::ext_modules::cell_ref;
use crate::sim::house_state::HouseState;
use crate::sim::runtime::{SimResources, SimRuntime};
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
        .seldom
        .disguise
        .get_or_insert_with(|| DisguiseRuntime::new(0))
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
        }
    }

    fn sim_mut(&mut self) -> &mut crate::sim::world::Simulation {
        &mut self.runtime.simulation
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
    for name in ["ArtFrame", "ArtFrames", "ArtSpeed", "ArtLoop"] {
        assert!(has_kind(&view, TABLE_PROPERTY, prop(name)), "{name}");
    }
    assert!(has_kind(&view, TABLE_NAME_KIND, NAME_NOTIFY));
    assert!(has_kind(&view, TABLE_NAME_KIND, NAME_HOTKEY));
    assert!(has_kind(&view, TABLE_NODE_KIND, node_kind::BAR));
    assert!(!has_kind(&view, TABLE_NODE_KIND, node_kind::BAR + 1));
    assert!(has_kind(&view, TABLE_CLIENT_EVENT, client_event::SIM_EVENT));
    assert!(has_kind(&view, TABLE_CLIENT_EVENT, client_event::ART_ENDED));
    assert!(!has_kind(
        &view,
        TABLE_CLIENT_EVENT,
        client_event::ART_ENDED + 1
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
    };
    assert_eq!(
        get(&view, house_ref(house_index), prop("Money")).expect("valid"),
        (i64::from(cash_before + 500), Status::Ok),
    );
}

//! Host-seat policy adversarial checks for `StandardPlayer`.

use super::*;
use super::super::orders::SimExtOrders;
use crate::rules::ini_parser::IniFile;
use crate::sim::arena_fixture::clear_ground_ini;
use crate::sim::command::{Command, CommandEnvelope, CommandSender};
use crate::sim::ext_modules::{
    ExtModulesSlotExt, REF_GLOBAL, REF_KIND_SHIFT, SimExtModulesExt, SimExtRuntime, cell_ref,
};
use crate::sim::ext_state::{ModuleSource, super_ref};
use crate::sim::vision::FogState;
use crate::sim::vision_fixtures::FogStateFixtures;
use crate::skirmish_launch::BotSeatPolicy;
use vera20k_wasm_ext::{
    ActionParams, Area, Clause, ClauseSubject, DOMAIN_ALL, Op, Order, Query, NAME_STRING,
    NAME_TEAM_TYPE, NAME_TECHNO_TYPE, SCOPE_CELLS, SCOPE_HOUSES, SCOPE_OBJECTS, SimHost, Status,
    property_id,
};
use vera20k_wasm_ext::triggers::{
    ACTION_MODULE, ActionDef, ActionTarget, EVENT_COMMANDED, EVENT_ORDER_REFUSED,
    EVENT_ORDER_SUCCEEDED, EVENT_TIMER, EVENT_TRANSPORT_ENTERED, EVENT_TRANSPORT_EXITED, EventDef,
    Repeat,
};

fn rules_ini() -> IniFile { rules_ini_with_extra("") }
fn rules_ini_with_extra(extra: &str) -> IniFile {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n1=MCV\n[BuildingTypes]\n0=YARD\n\
         [MTNK]\nStrength=300\nSpeed=4\n{drive}\
         [MCV]\nStrength=300\nSpeed=4\nDeploysInto=YARD\n{drive}\
         [YARD]\nStrength=300\nConstructionYard=yes\n{extra}"
    ))
}

fn rules() -> crate::rules::ruleset::RuleSet {
    crate::rules::ruleset::RuleSet::from_ini(&rules_ini()).expect("test rules")
}

struct Arena {
    sim: Simulation,
    rules: crate::rules::ruleset::RuleSet,
    own: u64,
    hidden_enemy: u64,
    visible_enemy: u64,
}

fn arena(policy: BotSeatPolicy) -> Arena {
    arena_with_overlay(policy, false)
}

/// Only the full-map roundtrip needs serialized overlay authority.
/// Install it before spawning units so native neighbor counts can be
/// recorded from their first placement. Keep component-only arenas intact.
fn arena_with_overlay(policy: BotSeatPolicy, install_overlay: bool) -> Arena {
    arena_with_rules(policy, install_overlay, rules())
}
fn arena_with_rules(policy: BotSeatPolicy, install_overlay: bool,
    rules: crate::rules::ruleset::RuleSet) -> Arena {
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x51A7);
    if install_overlay {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        let (width, height) = (terrain.width(), terrain.height());
        *sim.overlay_grid_mut_for_test() =
            Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    }
    let own = sim
        .spawn_object("MTNK", "Russians", 4, 4, 0, &rules)
        .expect("own tank");
    let hidden_enemy = sim
        .spawn_object("MTNK", "Americans", 10, 10, 0, &rules)
        .expect("hidden enemy");
    let visible_enemy = sim
        .spawn_object("MTNK", "Americans", 6, 6, 0, &rules)
        .expect("visible enemy");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let mut fog = FogState::new(32, 32);
    fog.mark_visible_for_owner(russians, 4, 4);
    fog.mark_visible_for_owner(russians, 6, 6);
    *sim.fog_mut_for_test() = fog;
    assert!(
        sim.ext_modules_mut()
            .claims_mut_for_test()
            .seat_bot_with_policy_for_test(0, 0, policy)
    );
    Arena {
        sim,
        rules,
        own,
        hidden_enemy,
        visible_enemy,
    }
}

fn two_standard_arena() -> Arena {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    assert!(
        scene
            .sim
            .ext_modules_mut()
            .claims_mut_for_test()
            .seat_bot_with_policy_for_test(1, 1, BotSeatPolicy::StandardPlayer),
        "second house is seated to StandardPlayer"
    );
    scene
}

/// The engine's own estimate of a stock strike's hit on `building`.
fn stock_strike_damage(
    sim: &Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    building: u64,
    damage: i32,
    warhead: &str,
) -> Option<i32> {
    crate::sim::combat::stock_strike_damage_on_building(
        sim.entities(),
        sim.interner(),
        sim.houses(),
        sim.house_alliances(),
        sim.session(),
        sim.resolved_terrain(),
        rules,
        building,
        damage,
        warhead,
    )
}

fn ext_policy_hash(sim: &Simulation) -> u64 {
    use std::hash::{DefaultHasher, Hasher};
    let mut hasher = DefaultHasher::new();
    sim.ext_modules().hash_state(&mut hasher);
    hasher.finish()
}

/// The engine's snapshot save/load and extension restore path for this arena.
/// The minimal arena has no overlay map authority to rebuild; claims and
/// loaded modules are what this fixture restores.
fn restored_arena(scene: &Arena) -> Simulation {
    use crate::sim::drivers::SimDrivers;
    use crate::sim::snapshot::GameSnapshot;
    let rules = &scene.rules;
    let bytes = GameSnapshot::save_validated(
        &scene.sim,
        0,
        rules.simulation_config_hash(),
        "standard policy roundtrip",
        0,
    );
    let mut snapshot = GameSnapshot::load(&bytes).expect("snapshot loads");
    snapshot.attach_drivers(SimDrivers {
        ext: Some(crate::sim::ext_modules::driver()),
        ..SimDrivers::NONE
    });
    // Real player loads and checkpoints walk IDs before restoring modules.
    let mut loaded = snapshot.sim;
    assert!(loaded.ext_modules().has_pending_slots());
    crate::sim::snapshot_restore::saved_ids::check_saved_interned_ids(
        &loaded,
        loaded.interner().len(),
    ).expect("decoded slots must be walkable before restore");
    let early = GameSnapshot::save_validated_with_presentation(
        &loaded, 0, rules.simulation_config_hash(), "before restore", 0,
        &[], &[], None, None, None, None,
    ).unwrap_err();
    assert!(early.to_string().contains("extension slots must be restored"));
    loaded
        .restore_after_snapshot_load()
        .expect("snapshot modules restore");
    assert!(!loaded.ext_modules().has_pending_slots());
    loaded.resolve_type_handles(rules);
    loaded
}

fn type_of(id: u64) -> i32 {
    let _ = id;
    property_id("Type").expect("Type")
}

fn object_query() -> Query {
    Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: Vec::new(),
        max_scan: 1024,
    }
}

fn visible_query() -> Query {
    let mut query = object_query();
    query.clauses.push(Clause {
        subject: ClauseSubject::Property(property_id("Visible").expect("Visible")),
        op: Op::Eq,
        value: 1,
    });
    query
}

fn relation_visible_query() -> Query {
    let mut query = object_query();
    for (name, op, value) in [
        ("OnMap", Op::Eq, 1),
        ("Visible", Op::Eq, 1),
        ("Relation", Op::Eq, 2),
        ("HealthPercent", Op::Gt, 0),
    ] {
        query.clauses.push(Clause {
            subject: ClauseSubject::Property(property_id(name).expect(name)),
            op,
            value,
        });
    }
    query
}

fn unrevealed_cell_query(cell: i64) -> Query {
    Query {
        scope: SCOPE_CELLS,
        area: Area::Rect {
            cell,
            width: 1,
            height: 1,
        },
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(property_id("Revealed").expect("Revealed")),
            op: Op::Eq,
            value: 0,
        }],
        max_scan: 1024,
    }
}

fn trigger(house: i64, event_kind: i32) -> vera20k_wasm_ext::TriggerDef {
    vera20k_wasm_ext::TriggerDef {
        house,
        repeat: Repeat::Repeating,
        difficulty: 7,
        flags: 0,
        decide_key: -1,
        events: vec![EventDef {
            kind: event_kind,
            op: 0,
            interval: 0,
            id: 0,
            value: 0,
            clauses: Vec::new(),
        }],
        actions: Vec::new(),
    }
}

/// A trigger that queues a module record under `key` when it fires.
fn recording_trigger(house: i64, event_kind: i32, key: i32) -> vera20k_wasm_ext::TriggerDef {
    let mut def = trigger(house, event_kind);
    def.actions.push(ActionDef {
        kind: ACTION_MODULE,
        target: ActionTarget::Subject,
        params: ActionParams {
            id: key,
            ..ActionParams::default()
        },
        text: String::new(),
    });
    def
}

#[test]
fn standard_seat_blocks_hidden_reads_but_open_seat_keeps_them() {
    let mut open = arena(BotSeatPolicy::Compatibility);
    let mut standard = arena(BotSeatPolicy::StandardPlayer);
    let run = |scene: &mut Arena| {
        let own = scene.own;
        let hidden = scene.hidden_enemy;
        let visible = scene.visible_enemy;
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                let page = host.find(&object_query(), 64).expect("find").0;
                let listed = |id: u64| {
                    page.found
                        .iter()
                        .any(|&(_, reference)| reference == id as i64)
                };
                (
                    host.get(own as i64, type_of(own)).expect("own read"),
                    host.get(hidden as i64, type_of(hidden)).expect("hidden read"),
                    host.get(house_ref(0), property_id("Money").expect("Money"))
                        .expect("own house"),
                    host.get(house_ref(1), property_id("Money").expect("Money"))
                        .expect("other house"),
                    host.get(house_ref(0), property_id("BotSeat").expect("BotSeat"))
                        .expect("bot metadata"),
                    host.get(
                        REF_GLOBAL << REF_KIND_SHIFT,
                        property_id("SeatHouse").expect("SeatHouse"),
                    )
                        .expect("seat house"),
                    listed(own),
                    listed(visible),
                    listed(hidden),
                )
            })
    };
    let (open_own, open_hidden, open_own_money, open_other_money, open_bot, open_seat, open_own_found, open_visible_found, open_hidden_found) =
        run(&mut open);
    let (std_own, std_hidden, std_own_money, std_other_money, std_bot, std_seat, std_own_found, std_visible_found, std_hidden_found) =
        run(&mut standard);
    assert_eq!(open_own.1, Status::Ok);
    assert_eq!(open_hidden.1, Status::Ok, "open bot reads hidden Type");
    assert_eq!(open_own_money.1, Status::Ok);
    assert_eq!(open_other_money.1, Status::Ok, "open bot reads other Money");
    assert_eq!(open_bot.1, Status::Ok, "open bot reads own BotSeat");
    assert_eq!(open_seat, (house_ref(0), Status::Ok));
    assert!(open_own_found && open_visible_found && open_hidden_found);
    assert_eq!(std_own.1, Status::Ok, "standard bot keeps own Type");
    assert_eq!(std_hidden.1, Status::Gone, "hidden object must not leak Type");
    assert_eq!(std_own_money.1, Status::Ok, "standard bot keeps own Money");
    assert_eq!(std_other_money, HIDDEN, "standard bot hides other Money");
    assert_eq!(std_bot, HIDDEN, "standard bot hides simulated BotSeat");
    assert_eq!(std_seat, (house_ref(0), Status::Ok), "own seat identity remains");
    assert!(std_own_found, "standard find lists own object");
    assert!(std_visible_found, "standard find lists currently visible enemy");
    assert!(!std_hidden_found, "standard find skips hidden enemy");
}

#[test]
fn standard_public_object_vars_do_not_reveal_hidden_holders() {
    use crate::sim::ext_state::vars::Holder;
    use vera20k_wasm_ext::{VarDecl, VarScope, Visibility};

    let run = |policy| {
        let mut scene = arena(policy);
        let decl = |name: &str, scope, default| VarDecl {
            name: name.to_owned(),
            scope,
            visibility: Visibility::Public,
            default,
        };
        let decls = [
            decl("ObjectPublic", VarScope::Object, 7),
            decl("HousePublic", VarScope::House, 8),
            decl("GlobalPublic", VarScope::Global, 9),
        ];
        scene
            .sim
            .ext_modules_mut()
            .declare_vars(std::iter::once((ModuleSource::Mod, decls.as_slice())));
        let (own, visible, hidden) = (scene.own, scene.visible_enemy, scene.hidden_enemy);
        let missing = 1_000_000_u64;
        assert!(scene.sim.entities().get(missing).is_none());
        scene.sim.set_module_var(1000, Holder::Object(hidden), 42);
        scene.sim.set_module_var(1000, Holder::Object(visible), 42);
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                let mut query = object_query();
                query.clauses.push(Clause {
                    subject: ClauseSubject::Var { var: 1000, subject: true },
                    op: Op::Eq,
                    value: 42,
                });
                let (page, status) = host.find(&query, 64).expect("find by public variable");
                assert_eq!(status, Status::Ok);
                let listed = |id: u64| {
                    page.found
                        .iter()
                        .any(|&(_, reference)| reference == id as i64)
                };
                (
                    host.var_get(own as i64, 1000).expect("own default"),
                    host.var_get(visible as i64, 1000).expect("visible value"),
                    host.var_get(hidden as i64, 1000).expect("hidden value"),
                    host.var_get(missing as i64, 1000).expect("missing object"),
                    host.var_get(house_ref(1), 1001).expect("public house"),
                    host.var_get(0, 1002).expect("public global"),
                    listed(visible),
                    listed(hidden),
                )
            })
    };

    let open = run(BotSeatPolicy::Compatibility);
    let standard = run(BotSeatPolicy::StandardPlayer);
    assert_eq!(open.0, (7, Status::Ok));
    assert_eq!(open.1, (42, Status::Ok));
    assert_eq!(open.2, (42, Status::Ok));
    assert_eq!(open.3, (0, Status::Gone));
    assert_eq!(standard.0, open.0, "own default remains readable");
    assert_eq!(standard.1, open.1, "visible public value remains readable");
    assert_eq!(standard.2, standard.3, "hidden holder must look absent");
    assert_eq!(standard.3, (0, Status::Gone));
    assert_eq!(standard.4, open.4);
    assert_eq!(standard.5, open.5);
    assert_eq!(standard.4, (8, Status::Ok));
    assert_eq!(standard.5, (9, Status::Ok));
    assert!(open.6 && open.7);
    assert!(standard.6 && !standard.7);
}

#[test]
fn standard_seat_refuses_privileged_writes_and_keeps_ordinary_orders() {
    let mut open = arena(BotSeatPolicy::Compatibility);
    let mut standard = arena(BotSeatPolicy::StandardPlayer);
    let run = |scene: &mut Arena| {
        let own = scene.own;
        let hidden = scene.hidden_enemy;
        let move_order = Order {
            kind: 0,
            target: cell_ref(5, 5),
            value: 0,
            units: vec![own as i64],
        };
        let hidden_order = Order {
            kind: 3,
            target: hidden as i64,
            value: 0,
            units: vec![own as i64],
        };
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                let set = host
                    .set(
                        house_ref(0),
                        property_id("InstantProduction").expect("InstantProduction"),
                        1,
                    )
                    .expect("set");
                let ordinary = host.order(house_ref(0), &move_order).expect("order");
                let hidden_target = host.order(house_ref(0), &hidden_order).expect("order");
                (set, ordinary, hidden_target)
            })
    };
    let (open_set, open_move, open_hidden) = run(&mut open);
    let (std_set, std_move, std_hidden) = run(&mut standard);
    assert_eq!(open_set, Status::Ok, "open bot keeps privileged set");
    assert_eq!(std_set, Status::Refused, "standard bot cannot set house controls");
    assert_eq!(open_move, Status::Ok, "open bot own move order");
    assert_eq!(std_move, Status::Ok, "standard bot own move order");
    assert_eq!(open_hidden, Status::Ok, "open bot hidden object attack order");
    assert_eq!(std_hidden, Status::Gone, "standard hidden object target looks gone");
}

#[test]
fn standard_seat_filters_rules_and_raw_string_names() {
    let mut open = arena(BotSeatPolicy::Compatibility);
    let mut standard = arena(BotSeatPolicy::StandardPlayer);
    let run = |scene: &mut Arena| {
        let ini: &'static IniFile =
            Box::leak(Box::new(IniFile::from_str(
                "[Houses]\n0=Americans\n[VeraStandardTest]\nValue=7\n",
            )));
        let secret = scene
            .sim
            .ext_modules_mut()
            .ini_mut()
            .intern("other-seat-bot.wasm");
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                host.rules_ini = Some(ini);
                let house = host.rules_get("Houses", "0").expect("rules");
                let public = host.rules_get("VeraStandardTest", "Value").expect("rules");
                let string_name = host.name_of(NAME_STRING, secret).expect("name_of");
                let string_lookup = host
                    .lookup(NAME_STRING, "other-seat-bot.wasm")
                    .expect("string lookup");
                let missing_string_lookup = host
                    .lookup(NAME_STRING, "missing-seat-bot.wasm")
                    .expect("missing string lookup");
                let public_type = host
                    .lookup(NAME_TECHNO_TYPE, "MTNK")
                    .expect("public type lookup");
                (
                    house,
                    public,
                    string_name,
                    string_lookup,
                    missing_string_lookup,
                    public_type,
                )
            })
    };
    let open = run(&mut open);
    let standard = run(&mut standard);
    assert_eq!(open.0 .1, Status::Ok, "open bot sees hidden rules section");
    assert_eq!(open.0 .0.as_deref(), Some("Americans"));
    assert_eq!(standard.0 .1, Status::Refused, "standard bot hides scenario houses");
    assert_eq!(standard.1 .1, Status::Ok, "standard bot keeps public static rules");
    assert_eq!(standard.1 .0.as_deref(), Some("7"));
    assert_eq!(open.2 .1, Status::Ok, "open bot resolves raw string");
    assert_eq!(open.2 .0, "other-seat-bot.wasm");
    assert_eq!(standard.2 .1, Status::Refused, "standard bot hides raw strings");
    assert_eq!(open.3.1, Status::Ok, "open bot resolves the existing raw string");
    assert!(open.3.0 > 0, "open bot gets the existing raw string id");
    assert_eq!(
        standard.3,
        (-1, Status::Refused),
        "standard bot hides raw string lookup"
    );
    assert_eq!(
        open.4,
        (-1, Status::NotFound),
        "open bot reports a missing raw string as not found"
    );
    assert_eq!(
        standard.4,
        (-1, Status::Refused),
        "standard missing raw string lookup is also refused, not not-found"
    );
    assert_eq!(
        open.5.1,
        Status::Ok,
        "open bot keeps public static type lookups"
    );
    assert_eq!(
        standard.5, open.5,
        "standard bot keeps public static type lookups"
    );
}

#[test]
fn standard_seat_hides_map_team_type_name_lookups() {
    let mut open = arena(BotSeatPolicy::Compatibility);
    let mut standard = arena(BotSeatPolicy::StandardPlayer);
    for scene in [&mut open, &mut standard] {
        scene
            .sim
            .trigger_runtime_mut_for_test()
            .set_team_types_for_test(
                vec!["06175EFC-G".to_owned(), "0CE4CEFC-G".to_owned()],
                vec![None, None],
            );
    }
    let run = |scene: &mut Arena| {
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                let team = host
                    .lookup(NAME_TEAM_TYPE, "06175EFC-G")
                    .expect("team lookup");
                let missing_team = host
                    .lookup(NAME_TEAM_TYPE, "NO-SUCH-TEAM")
                    .expect("missing team lookup");
                let team_name = host.name_of(NAME_TEAM_TYPE, 0).expect("team name_of");
                let missing_team_name = host.name_of(NAME_TEAM_TYPE, 99).ok();
                let public_id = host
                    .lookup(NAME_TECHNO_TYPE, "MTNK")
                    .expect("public type lookup");
                let public_name = host
                    .name_of(NAME_TECHNO_TYPE, public_id.0)
                    .expect("public type name_of");
                (
                    team,
                    missing_team,
                    team_name,
                    missing_team_name,
                    public_id,
                    public_name,
                )
            })
    };
    let open = run(&mut open);
    let standard = run(&mut standard);
    assert_eq!(
        open.0,
        (0, Status::Ok),
        "compatibility team name lookup still succeeds"
    );
    assert_eq!(
        open.2,
        ("06175EFC-G".to_owned(), Status::Ok),
        "compatibility team name_of still succeeds"
    );
    assert_eq!(
        standard.0,
        (-1, Status::Refused),
        "standard team name lookup is refused"
    );
    assert_eq!(
        standard.1,
        (-1, Status::Refused),
        "missing standard team lookup is also refused, not NotFound"
    );
    assert_eq!(
        standard.2,
        (String::new(), Status::Refused),
        "standard team name_of is refused"
    );
    assert_eq!(
        standard.3,
        Some((String::new(), Status::Refused)),
        "missing standard team name_of is also refused, not NotFound"
    );
    assert_eq!(open.4, standard.4, "public static type lookup unchanged");
    assert_eq!(open.5, standard.5, "public static type name_of unchanged");
    assert_eq!(
        standard.4 .1,
        Status::Ok,
        "public static type lookup still works"
    );
    assert_eq!(
        standard.5,
        ("MTNK".to_owned(), Status::Ok),
        "public static type name_of still works"
    );
}

#[test]
fn standard_seat_keeps_only_own_house_command_subscriptions() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let own = scene.own;
    let hidden = scene.hidden_enemy;
    let mtnk = scene.sim.interner().get("MTNK").expect("MTNK");
    let type_ok = type_ref(
        NAME_TECHNO_TYPE,
        scene
            .sim
            .interner()
            .type_handle(mtnk, &scene.rules)
            .expect("MTNK handle")
            .0,
    );
    let (unbind, own_bind, type_bind, hidden_bind) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let commanded = host
                .trigger_create(&trigger(house_ref(0), EVENT_COMMANDED))
                .expect("commanded create");
            let refused = host
                .trigger_create(&trigger(house_ref(0), EVENT_ORDER_REFUSED))
                .expect("refused create");
            let timer = host
                .trigger_create(&trigger(house_ref(0), EVENT_TIMER))
                .expect("timer create");
            let other_house = host
                .trigger_create(&trigger(house_ref(1), EVENT_ORDER_REFUSED))
                .expect("other house create");
            assert_eq!(commanded.1, Status::Ok, "COMMANDED own-house trigger");
            assert_eq!(refused.1, Status::Ok, "ORDER_REFUSED own-house trigger");
            assert_eq!(timer.1, Status::Refused, "TIMER subscription is not the safe subset");
            assert_eq!(other_house.1, Status::Refused, "other-house trigger is refused");
            let handle = commanded.0;
            let own_bind = host.trigger_bind(handle, own as i64).expect("own bind");
            let type_bind = host.trigger_bind(handle, type_ok).expect("type bind");
            let hidden_bind = host
                .trigger_bind(handle, hidden as i64)
                .expect("hidden bind");
            (
                host.trigger_unbind(handle, type_ok).expect("type unbind"),
                own_bind,
                type_bind,
                hidden_bind,
            )
        });
    assert_eq!(own_bind, Status::Ok, "own object binding");
    assert_eq!(type_bind, Status::Ok, "public TechnoType binding");
    assert_eq!(hidden_bind, Status::Refused, "hidden object binding is refused");
    assert_eq!(unbind, Status::Ok, "type unbind");
}

#[test]
fn standard_commanded_house_trigger_receives_only_own_actor_commands() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::EVENT_COMMANDED as KIND;
    let mut scene = entry_arena(BotSeatPolicy::StandardPlayer);
    let (actor, enemy) = (scene.actor, scene.other);
    let source = ModuleSource::Bot(0);
    scene
        .sim
        .install_ext_module(&scene.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(
            host.trigger_create(&recording_trigger(house_ref(0), KIND, 931)).unwrap().1,
            Status::Ok
        );
        assert_eq!(
            host.trigger_create(&recording_trigger(house_ref(1), KIND, 932)).unwrap().1,
            Status::Refused
        );
    });
    let mut effects = crate::sim::world::FrameEffects::empty();
    scene.sim.raise_module_event(&scene.rules, &mut effects, ModuleEvent {
        value: 6, value2: 3, id: vera20k_wasm_ext::command_issuer::SIM_MODULE,
        ..ModuleEvent::new(KIND, actor)
    });
    scene.sim.raise_module_event(&scene.rules, &mut effects, ModuleEvent {
        value: 6, value2: 4, id: vera20k_wasm_ext::command_issuer::SIM_MODULE,
        ..ModuleEvent::new(KIND, enemy)
    });
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    let records = scene.sim.module_triggers_mut().take(source, count);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        (records[0].kind, records[0].subject, records[0].house, records[0].value, records[0].id),
        (KIND, actor as i64, house_ref(0), 6, vera20k_wasm_ext::command_issuer::SIM_MODULE)
    );
}

#[test]
fn standard_seat_filters_order_succeeded_by_issuing_house() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let mtnk = scene.sim.interner().get("MTNK").expect("MTNK");
    let source = ModuleSource::Bot(0);
    let (own, global, other) = scene.sim.with_module_host(&scene.rules, source, |host| {
        let own = host
            .trigger_create(&recording_trigger(
                house_ref(0),
                EVENT_ORDER_SUCCEEDED,
                0x150,
            ))
            .expect("own-house success create");
        let global = host
            .trigger_create(&recording_trigger(0, EVENT_ORDER_SUCCEEDED, 0x151))
            .expect("unbound success create");
        let other = host
            .trigger_create(&recording_trigger(
                house_ref(1),
                EVENT_ORDER_SUCCEEDED,
                0x152,
            ))
            .expect("other-house success create");
        (own, global, other)
    });
    assert_eq!(own.1, Status::Ok, "own-house OrderSucceeded is admitted");
    assert_eq!(
        global.1,
        Status::Ok,
        "global OrderSucceeded subscription is admitted"
    );
    assert_eq!(
        other.1,
        Status::Refused,
        "another house's OrderSucceeded subscription is refused"
    );

    let houses = scene.sim.houses().order();
    assert!(houses.len() >= 2, "two arena houses");
    let (own_house, other_house) = (houses[0], houses[1]);
    let mut effects = crate::sim::world::FrameEffects::default();
    let own_command =
        CommandEnvelope::new(own_house, 0, Command::QueueProduction { type_id: mtnk });
    scene.sim.raise_module_command_outcome_impl(
        &scene.rules,
        &mut effects,
        CommandSender::ModuleOrder,
        &own_command,
        Ok(()),
    );
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    let got = scene.sim.module_triggers_mut().take(source, count);
    assert_eq!(
        got.len(),
        2,
        "own-house and global triggers receive: {got:?}"
    );
    assert!(
        got.iter().all(|record| {
            record.kind == EVENT_ORDER_SUCCEEDED
                && record.subject == 0
                && record.house == house_ref(0)
                && record.value == 9
                && record.id == vera20k_wasm_ext::command_issuer::SIM_MODULE
        }),
        "{got:?}"
    );
    assert!(got.iter().all(|record| record.trigger != other.0));
    let serial = got[0].value2;
    assert_ne!(serial, 0);
    assert!(got.iter().all(|record| record.value2 == serial));

    let other_command =
        CommandEnvelope::new(other_house, 0, Command::QueueProduction { type_id: mtnk });
    scene.sim.raise_module_command_outcome_impl(
        &scene.rules,
        &mut effects,
        CommandSender::ModuleOrder,
        &other_command,
        Ok(()),
    );
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    assert_eq!(
        count, 0,
        "another house's OrderSucceeded is not delivered to this StandardPlayer"
    );
    assert!(
        scene
            .sim
            .module_triggers_mut()
            .take(source, count)
            .is_empty()
    );
}

#[test]
fn standard_seat_answers_visible_for_seen_enemy_and_excludes_hidden() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let (own, visible, hidden) = (scene.own, scene.visible_enemy, scene.hidden_enemy);
    let (own_visible, visible_visible, hidden_visible, page) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let prop = property_id("Visible").expect("Visible");
            (
                host.get(own as i64, prop).expect("own Visible"),
                host.get(visible as i64, prop).expect("seen Visible"),
                host.get(hidden as i64, prop).expect("hidden Visible"),
                host.find(&visible_query(), 64).expect("Visible query").0,
            )
        });
    assert_eq!(own_visible, (1, Status::Ok), "own object is visible to its seat");
    assert_eq!(visible_visible, (1, Status::Ok), "seen enemy answers Visible");
    assert_eq!(hidden_visible, (0, Status::Gone), "fogged enemy stays absent");
    let listed = |id: u64| {
        page.found
            .iter()
            .any(|&(_, reference)| reference == id as i64)
    };
    assert!(listed(own), "Visible query keeps own object");
    assert!(listed(visible), "Visible query keeps seen enemy");
    assert!(!listed(hidden), "Visible query drops fogged enemy");
}

#[test]
fn standard_seat_answers_relation_for_seen_enemy_and_keeps_other_props_hidden() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let (visible, hidden) = (scene.visible_enemy, scene.hidden_enemy);
    let (visible_relation, hidden_relation, visible_ammo, page) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let relation = property_id("Relation").expect("Relation");
            let ammo = property_id("Ammo").expect("Ammo");
            (
                host.get(visible as i64, relation).expect("seen Relation"),
                host.get(hidden as i64, relation).expect("hidden Relation"),
                host.get(visible as i64, ammo).expect("seen Ammo"),
                host.find(&relation_visible_query(), 64)
                    .expect("Relation query")
                    .0,
            )
        });
    assert_eq!(visible_relation, (2, Status::Ok), "visible enemy Relation is Enemy");
    assert_eq!(hidden_relation, (0, Status::Gone), "fogged enemy Relation is Gone");
    assert_eq!(visible_ammo, HIDDEN, "non-allowlisted Ammo stays hidden on seen enemy");
    let listed = |id: u64| {
        page.found
            .iter()
            .any(|&(_, reference)| reference == id as i64)
    };
    assert!(listed(visible), "combined Relation/Visible query lists seen enemy");
    assert!(!listed(hidden), "combined query excludes fogged enemy");
}

#[test]
fn standard_seat_lists_unrevealed_cells_but_hides_dynamic_cell_props() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let cell = cell_ref(20, 20);
    let (revealed, ore, cell_tag, page, status) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let (page, status) = host
                .find(&unrevealed_cell_query(cell), 64)
                .expect("Revealed=0 cell query");
            (
                host.get(cell, property_id("Revealed").expect("Revealed"))
                    .expect("Revealed read"),
                host.get(cell, property_id("Ore").expect("Ore"))
                    .expect("Ore read"),
                host.get(cell, property_id("CellTag").expect("CellTag"))
                    .expect("CellTag read"),
                page,
                status,
            )
        });
    assert_eq!(revealed, (0, Status::Ok), "fogged cell is unrevealed, not Gone");
    assert_eq!(ore, HIDDEN, "dynamic Ore cell property stays hidden out of sight");
    assert_eq!(cell_tag, HIDDEN, "sim CellTag stays hidden out of sight");
    assert_eq!(status, Status::Ok, "Revealed=0 cell query succeeds");
    assert!(
        page.found
            .iter()
            .any(|&(_, reference)| reference == cell),
        "unexplored cell is listed by Revealed=0"
    );
}

/// Exercise the same ID walk, module installation and map restoration as
/// a player load. Include a writer from before bot policies were saved.
#[test]
fn player_load_restores_module_slots_and_resaves_them() {
    use crate::sim::drivers::SimDrivers;
    use crate::sim::snapshot::saved_local_view::SavedLocalView;
    use crate::sim::snapshot::scenario_resources::{SavedMapMetadata, SavedScenarioResourcesRef};
    use crate::sim::snapshot::{GameSnapshot, PlayerSaveCells, migration};
    use crate::sim::world::SnapshotProcessState;

    vera20k_util::test_fixture::on_game_stack(|| {
        let guest = wat::parse_str(r#"(module
            (memory (export "memory") 1)
            (func (export "vera_init") (i32.store (i32.const 0) (i32.const 17)))
            (func (export "on_frame")
              (i32.store (i32.const 0) (i32.add (i32.load (i32.const 0)) (i32.const 1)))))"#)
            .unwrap();
        for (source, policy) in [
            (None, BotSeatPolicy::Compatibility),
            (Some(ModuleSource::Map), BotSeatPolicy::Compatibility),
            (Some(ModuleSource::Mod), BotSeatPolicy::Compatibility),
            (Some(ModuleSource::Bot(1)), BotSeatPolicy::Compatibility),
            (Some(ModuleSource::Bot(1)), BotSeatPolicy::StandardPlayer),
        ] {
            // A skirmish with real processed rules and a saved terrain template.
            let (owner, rules, mut sim, _) = match_cheat::match_cheat_b1_world(false);
            if let Some(source) = source {
                if let ModuleSource::Bot(seat) = source {
                    assert!(sim.ext_modules_mut().claims_mut_for_test()
                        .seat_bot_with_policy_for_test(1, seat, policy));
                }
                sim.install_ext_module(&rules, source, &guest).unwrap();
                sim.run_ext_module_phase_impl(&rules, None, &mut Default::default());
                assert_eq!(sim.ext_modules().slot_memory_for_test(0)[0], 18);
            }
            let terrain = sim.resolved_terrain().unwrap().clone();
            let mut resources = crate::sim::runtime::SimResources::new(rules);
            resources.terrain_template = Some(terrain.clone());
            let rules = &resources.rules;
            let map = crate::map::source::LoadedMapSource::Loose {
                cache_lease: Default::default(),
                path: "module-load.map".into(),
                payload_len: 7,
                source_sha256: "module-load-fixture".into(),
            };
            let saved = SavedScenarioResourcesRef::capture(
                &resources, owner.saved_scenario_rules().unwrap(), owner.fixed_art().content_hash(),
                terrain.capture_saved_template().unwrap(),
                SavedMapMetadata::capture(1, &map, &Default::default(), &Default::default(),
                    &Default::default(), &[], &Default::default(), &Default::default(),
                    &Default::default(), 0, None, [-1, -1], false),
            );
            let local_view = SavedLocalView::new(
                [[0, 0]; 4], Vec::new(), false, None, Default::default(),
            ).unwrap();
            let save = |world: &Simulation| {
                GameSnapshot::save_validated_with_presentation(
                    world, 1, rules.simulation_config_hash(), "module load", 0,
                    &[], &[], None, None, Some(&local_view), Some(&saved),
                ).unwrap()
            };
            let bytes = save(&sim);
            let mut saves = vec![bytes];
            let decoded = GameSnapshot::load_with_resources(&saves[0]).unwrap();
            // Writers on the commander branch have no bot policy. The
            // bot branch and its merges already store restricted seats.
            for (layout, has_policy) in [
                (0x8FD1_415D, false),
                (0x8BDD_67F2, false),
                (0xAD06_FA87, false),
                (0x8C18_31BE, false),
                (0xA26B_8549, true),
                (0xC2A9_75C3, true),
                (0xDE37_F0BB, true),
            ] {
                if !has_policy && policy != BotSeatPolicy::Compatibility {
                    continue;
                }
                let missing: &[(_, &[_])] = if has_policy {
                    &[]
                } else {
                    &[("HouseClaim", &["bot_policy"])]
                };
                let mut old = decoded
                    .serialize_previous_for_test(layout, missing)
                    .unwrap()
                    .expect("historical bot save layout");
                migration::migrate(&mut old).expect("upgrade bot save");
                saves.push(old);
            }
            for bytes in saves {
                let mut snapshot = GameSnapshot::load_with_resources(&bytes).unwrap();
                assert_eq!(snapshot.sim.ext_modules().has_pending_slots(), source.is_some());
                snapshot.attach_drivers(SimDrivers {
                    ext: Some(crate::sim::ext_modules::driver()), ..SimDrivers::NONE
                });
                let (mut restored, _) = snapshot.restore_player_world(
                    SnapshotProcessState::Live(&sim), rules, terrain.clone(),
                    *sim.terrain_speed_config(), PlayerSaveCells::FixtureBaseline,
                ).unwrap();
                assert!(!restored.ext_modules().has_pending_slots());
                if let Some(ModuleSource::Bot(seat)) = source {
                    assert_eq!(restored.ext_modules().claims().bot_policy_of_seat(seat), Some(policy));
                }
                if source.is_some() {
                    assert_eq!(restored.ext_modules().slot_memory_for_test(0)[0], 18);
                    restored.run_ext_module_phase_impl(rules, None, &mut Default::default());
                    assert_eq!(restored.ext_modules().slot_memory_for_test(0)[0], 19);
                }
                let saved_again = GameSnapshot::load_with_resources(&save(&restored)).unwrap();
                assert_eq!(saved_again.sim.ext_modules().has_pending_slots(), source.is_some());
            }
        }
    });
}

#[test]
fn standard_policy_survives_engine_snapshot_and_keeps_gate() {
    let mut compat = arena(BotSeatPolicy::Compatibility);
    let mut standard = arena(BotSeatPolicy::StandardPlayer);
    let quiet = wat::parse_str(
        r#"(module
  (memory (export "memory") 1)
  (func (export "on_frame")
    (i32.store (i32.const 0)
      (i32.add (i32.load (i32.const 0)) (i32.const 1)))))"#,
    )
    .expect("quiet module parses");
    for (scene, source) in [
        (&mut compat, ModuleSource::Bot(0)),
        (&mut standard, ModuleSource::Bot(0)),
    ] {
        scene
            .sim
            .install_ext_module(&scene.rules, source, &quiet)
            .expect("snapshot module installs");
    }
    for scene in [&mut compat, &mut standard] {
        let mut effects = crate::sim::world::FrameEffects::default();
        scene
            .sim
            .run_ext_module_phase_impl(&scene.rules, None, &mut effects);
    }
    let (compat_hash, standard_hash) = (
        ext_policy_hash(&compat.sim),
        ext_policy_hash(&standard.sim),
    );
    assert_ne!(
        compat_hash, standard_hash,
        "the StandardPlayer claim hash is distinct from the default"
    );

    let mut loaded_standard = restored_arena(&standard);
    assert_eq!(
        loaded_standard
            .ext_modules()
            .claims()
            .bot_policy_of_seat(0),
        Some(BotSeatPolicy::StandardPlayer),
        "save/restore keeps the selected policy"
    );
    assert_eq!(
        compat
            .sim
            .ext_modules()
            .claims()
            .bot_policy_of_seat(0),
        Some(BotSeatPolicy::Compatibility),
        "Compatibility stays the default policy"
    );
    assert_eq!(
        ext_policy_hash(&loaded_standard),
        standard_hash,
        "restored StandardPlayer state hash equals the saved state"
    );

    let (own, hidden) = (standard.own, standard.hidden_enemy);
    let (std_own, std_hidden, std_other_money) = loaded_standard.with_module_host(
        &standard.rules,
        ModuleSource::Bot(0),
        |host| {
            (
                host.get(own as i64, type_of(own)).expect("restored own Type"),
                host.get(hidden as i64, type_of(hidden))
                    .expect("restored hidden Type"),
                host.get(house_ref(1), property_id("Money").expect("Money"))
                    .expect("restored other house Money"),
            )
        },
    );
    assert_eq!(std_own.1, Status::Ok, "restored S seat still reads its own object");
    assert_eq!(std_hidden.1, Status::Gone, "restored S seat still hides fogged enemy Type");
    assert_eq!(std_other_money, HIDDEN, "restored S seat still hides other house Money");

    let compat_hidden = compat
        .sim
        .with_module_host(&compat.rules, ModuleSource::Bot(0), |host| {
            host.get(hidden as i64, type_of(hidden))
                .expect("compat hidden Type")
        });
    assert_eq!(compat_hidden.1, Status::Ok, "Compatibility seat stays open");
}

#[test]
fn compatibility_policy_survives_engine_snapshot_as_the_open_default() {
    let mut compat = arena(BotSeatPolicy::Compatibility);
    let quiet = wat::parse_str(
        r#"(module
  (memory (export "memory") 1)
  (func (export "on_frame")
    (i32.store (i32.const 0)
      (i32.add (i32.load (i32.const 0)) (i32.const 1)))))"#,
    )
    .expect("quiet module parses");
    compat
        .sim
        .install_ext_module(&compat.rules, ModuleSource::Bot(0), &quiet)
        .expect("snapshot module installs");
    let mut effects = crate::sim::world::FrameEffects::default();
    compat
        .sim
        .run_ext_module_phase_impl(&compat.rules, None, &mut effects);
    let saved_hash = ext_policy_hash(&compat.sim);
    let mut loaded = restored_arena(&compat);
    assert_eq!(
        loaded.ext_modules().claims().bot_policy_of_seat(0),
        Some(BotSeatPolicy::Compatibility),
        "old/default seats remain Compatibility after restore"
    );
    assert_eq!(ext_policy_hash(&loaded), saved_hash);
    let hidden = compat.hidden_enemy;
    let hidden_type = loaded.with_module_host(&compat.rules, ModuleSource::Bot(0), |host| {
        host.get(hidden as i64, type_of(hidden))
            .expect("restored hidden Type")
    });
    assert_eq!(hidden_type.1, Status::Ok, "restored Compatibility seat keeps its open view");
}

#[test]
fn standard_policy_survives_trap_takeover_and_other_seat_continues() {
    let mut scene = two_standard_arena();
    let quiet = wat::parse_str(
        r#"(module
  (memory (export "memory") 1)
  (func (export "on_frame")
    (i32.store (i32.const 0)
      (i32.add (i32.load (i32.const 0)) (i32.const 1)))))"#,
    )
    .expect("quiet module parses");
    let trapping = wat::parse_str(
        r#"(module
  (memory (export "memory") 1)
  (func (export "on_frame")
    (if (i32.eq (i32.load (i32.const 0)) (i32.const 2))
      (then unreachable))
    (i32.store (i32.const 0)
      (i32.add (i32.load (i32.const 0)) (i32.const 1)))))"#,
    )
    .expect("trapping module parses");
    scene
        .sim
        .install_ext_module(&scene.rules, ModuleSource::Bot(0), &quiet)
        .expect("seat 0 module installs");
    scene
        .sim
        .install_ext_module(&scene.rules, ModuleSource::Bot(1), &trapping)
        .expect("seat 1 module installs");
    let counter = |sim: &Simulation, slot: usize| -> i32 {
        let memory = sim.ext_modules().slot_memory_for_test(slot);
        i32::from_le_bytes(memory[0..4].try_into().expect("counter in memory"))
    };

    let mut effects = crate::sim::world::FrameEffects::default();
    scene
        .sim
        .run_ext_module_phase_impl(&scene.rules, None, &mut effects);
    assert_eq!((counter(&scene.sim, 0), counter(&scene.sim, 1)), (1, 1));

    let mut resumed = restored_arena(&scene);
    assert_eq!(
        resumed.ext_modules().claims().bot_policy_of_seat(0),
        Some(BotSeatPolicy::StandardPlayer)
    );
    assert_eq!(
        resumed.ext_modules().claims().bot_policy_of_seat(1),
        Some(BotSeatPolicy::StandardPlayer)
    );
    assert_eq!((counter(&resumed, 0), counter(&resumed, 1)), (1, 1));

    for _ in 0..2 {
        resumed.run_ext_module_phase_impl(&scene.rules, None, &mut effects);
    }
    assert_eq!(
        (counter(&resumed, 0), counter(&resumed, 1)),
        (3, 2),
        "other seat runs after reload, then the trapping seat stops"
    );
    let status = resumed.ext_modules().status();
    assert!(status[0].1.is_none(), "seat 0 keeps running");
    assert!(
        status[1]
            .1
            .as_deref()
            .is_some_and(|reason| reason.contains("on_frame") && reason.contains("unreachable")),
        "seat 1 stopped in on_frame from its trap: {status:?}"
    );
    let claims = resumed.ext_modules().claims();
    assert_eq!(claims.mask(1), 0, "trapped seat's domains return to the native AI");
    assert_eq!(claims.mask(0), DOMAIN_ALL, "other seat keeps its domains");
    assert_eq!(claims.bot_house(1), Some(1), "trapped seat stays reserved");
    assert_eq!(
        claims.bot_policy_of_seat(1),
        Some(BotSeatPolicy::StandardPlayer),
        "trapped seat keeps StandardPlayer"
    );
    let owners = resumed.houses().order().to_vec();
    assert_eq!(
        resumed.write_module_claim(
            owners[1],
            1,
            ModuleSource::Map,
            DOMAIN_ALL as u8,
            &scene.rules
        ),
        Status::Refused,
        "a map module cannot claim the stopped Standard seat"
    );

    resumed.run_ext_module_phase_impl(&scene.rules, None, &mut effects);
    assert_eq!(
        (counter(&resumed, 0), counter(&resumed, 1)),
        (4, 2),
        "the faulted slot makes no further calls while the other seat continues"
    );
    let (own, hidden) = (scene.own, scene.hidden_enemy);
    let (own_type, hidden_type, other_money) = resumed.with_module_host(
        &scene.rules,
        ModuleSource::Bot(0),
        |host| {
            (
                host.get(own as i64, type_of(own)).expect("survivor own Type"),
                host.get(hidden as i64, type_of(hidden))
                    .expect("survivor hidden Type"),
                host.get(house_ref(1), property_id("Money").expect("Money"))
                    .expect("survivor other house Money"),
            )
        },
    );
    assert_eq!(own_type.1, Status::Ok, "surviving Standard seat reads its own");
    assert_eq!(hidden_type.1, Status::Gone, "surviving Standard seat still hides the other seat");
    assert_eq!(other_money, HIDDEN, "surviving Standard seat still hides other house Money");
}

#[test]
fn released_standard_domains_with_live_slot_keep_the_gate_not_the_revocation_path() {
    // This is a characterization of an engine-internal state. A Standard
    // guest cannot write ControlDomains, and the normal stop path disables the
    // slot before release; no supported host call produces this alone.
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let quiet = wat::parse_str(
        r#"(module
  (memory (export "memory") 1)
  (func (export "on_frame")
    (i32.store (i32.const 0)
      (i32.add (i32.load (i32.const 0)) (i32.const 1)))))"#,
    )
    .expect("quiet module parses");
    scene
        .sim
        .install_ext_module(&scene.rules, ModuleSource::Bot(0), &quiet)
        .expect("module installs");
    let owner = scene.sim.houses().order()[0];
    assert_eq!(
        scene
            .sim
            .write_module_claim(owner, 0, ModuleSource::Bot(0), 0, &scene.rules),
        Status::Ok,
        "the engine can release a bot's own domain bits directly"
    );
    assert_eq!(scene.sim.ext_modules().claims().mask(0), 0);
    assert_eq!(scene.sim.ext_modules().claims().bot_house(0), Some(0));
    assert_eq!(
        scene.sim.ext_modules().claims().bot_policy_of_seat(0),
        Some(BotSeatPolicy::StandardPlayer)
    );

    let mut effects = crate::sim::world::FrameEffects::default();
    scene
        .sim
        .run_ext_module_phase_impl(&scene.rules, None, &mut effects);
    let memory = scene.sim.ext_modules().slot_memory_for_test(0);
    assert_eq!(
        i32::from_le_bytes(memory[0..4].try_into().expect("counter")),
        1,
        "a non-disabled slot still runs after its domain bits are released"
    );

    let (hidden, other_money, control_write, order) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let hidden = host
                .get(scene.hidden_enemy as i64, type_of(scene.hidden_enemy))
                .expect("hidden Type");
            let other_money = host
                .get(house_ref(1), property_id("Money").expect("Money"))
                .expect("other house Money");
            let control_write = host
                .set(
                    house_ref(0),
                    property_id("ControlDomains").expect("ControlDomains"),
                    0,
                )
                .expect("ControlDomains set");
            let order = host
                .order(
                    house_ref(0),
                    &Order {
                        kind: 0,
                        target: cell_ref(5, 5),
                        value: 0,
                        units: vec![scene.own as i64],
                    },
                )
                .expect("own move order");
            (hidden, other_money, control_write, order)
        });
    assert_eq!(hidden.1, Status::Gone, "released claims do not weaken the Standard read gate");
    assert_eq!(other_money, HIDDEN, "released claims still hide other-house state");
    assert_eq!(
        control_write,
        Status::Refused,
        "the Standard guest cannot re-acquire or write control domains"
    );
    assert_eq!(
        order,
        Status::Ok,
        "seat assignment, not the temporal domain bits, still authorizes a live bot's own order"
    );
}

#[test]
fn standard_seat_reads_own_control_domains_grant_but_not_foreign_or_bot_metadata() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let expected = scene.sim.ext_modules().claims().mask(0);
    let (own, foreign, bot_seat) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let own = host.get(
                house_ref(0),
                property_id("ControlDomains").expect("ControlDomains"),
            ).expect("own ControlDomains");
            let foreign = host.get(
                house_ref(1),
                property_id("ControlDomains").expect("ControlDomains"),
            ).expect("foreign ControlDomains");
            let bot_seat = host.get(
                house_ref(0),
                property_id("BotSeat").expect("BotSeat"),
            ).expect("own BotSeat");
            (own, foreign, bot_seat)
        });
    assert_eq!(own, (expected, Status::Ok), "own seat grant is readable");
    assert_eq!(foreign, HIDDEN, "foreign grant stays hidden");
    assert_eq!(bot_seat, HIDDEN, "BotSeat metadata stays hidden");
}

#[test]
fn standard_seat_orders_stop_when_house_control_is_lost() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let owner = scene.sim.houses().order()[0];
    let move_order = Order {
        kind: 0,
        target: cell_ref(5, 5),
        value: 0,
        units: vec![scene.own as i64],
    };
    let order = |scene: &mut Arena| {
        scene
            .sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                host.order(house_ref(0), &move_order).expect("move order")
            })
    };
    assert_eq!(order(&mut scene), Status::Ok, "computer seat can order its own unit");
    scene
        .sim
        .houses_mut_for_test()
        .get_mut(&owner)
        .expect("own house")
        .set_player_control_for_test(true);
    assert_eq!(order(&mut scene), Status::Refused, "player control loss stops new orders");
    scene
        .sim
        .houses_mut_for_test()
        .get_mut(&owner)
        .expect("own house")
        .set_player_control_for_test(false);
    scene
        .sim
        .houses_mut_for_test()
        .get_mut(&owner)
        .expect("own house")
        .set_is_human_for_test(true);
    assert_eq!(order(&mut scene), Status::Refused, "human control stops new orders");
    scene
        .sim
        .houses_mut_for_test()
        .get_mut(&owner)
        .expect("own house")
        .set_is_human_for_test(false);
    scene
        .sim
        .houses_mut_for_test()
        .get_mut(&owner)
        .expect("own house")
        .set_is_defeated_for_test(true);
    assert_eq!(order(&mut scene), Status::Refused, "defeat stops new orders");
    scene
        .sim
        .houses_mut_for_test()
        .get_mut(&owner)
        .expect("own house")
        .set_is_defeated_for_test(false);
    assert_eq!(order(&mut scene), Status::Ok, "restored computer control allows orders again");
}

#[test]
fn queued_module_orders_recheck_house_authority_at_drain() {
    use super::super::orders::take_due_orders;
    use crate::sim::ext_state::{DueModuleOrder, ExtModules};
    use crate::sim::houses::Houses;

    // Exercise the real queue, not the temporary Host used without a slot.
    // The second seat stays healthy and must keep its command in every run.
    for policy in [BotSeatPolicy::StandardPlayer, BotSeatPolicy::Compatibility] {
        for loss in 0..5 {
            let mut scene = arena(policy);
            assert!(
                scene.sim.ext_modules_mut().claims_mut_for_test()
                    .seat_bot_with_policy_for_test(1, 1, policy)
            );
            // The generic rival fixture starts the second house as human.
            let second = scene.sim.houses().order()[1];
            let second_house = scene.sim.houses_mut_for_test().get_mut(&second)
                .expect("second house");
            second_house.set_is_human_for_test(false);
            second_house.set_player_control_for_test(false);
            let quiet = wat::parse_str(
                r#"(module (memory (export "memory") 1) (func (export "on_frame")))"#,
            )
            .expect("quiet module");
            for seat in 0..2 {
                scene.sim.install_ext_module(&scene.rules, ModuleSource::Bot(seat), &quiet)
                    .expect("module installs");
            }
            let actors = [scene.own, scene.visible_enemy];
            for (seat, actor) in actors.into_iter().enumerate() {
                let result = scene.sim.with_module_host(
                    &scene.rules, ModuleSource::Bot(seat as u8), |host| {
                        host.order(house_ref(seat), &Order {
                            kind: 0, target: cell_ref(5, 5), value: 0,
                            units: vec![actor as i64],
                        }).expect("move order")
                    },
                );
                assert_eq!(result, Status::Ok, "live seat queues its order");
            }

            let owner = scene.sim.houses().order()[0];
            // Take the actual module queues out, and use a copy of the
            // current houses to model changes between acceptance and drain.
            let mut ext = std::mem::take(scene.sim.ext_modules_mut());
            let mut houses = scene.sim.houses().clone();
            let house = houses.get_mut(&owner).expect("first house");
            match loss {
                0 => {} // no control change
                1 => house.set_player_control_for_test(true),
                2 => house.set_is_human_for_test(true),
                3 => house.set_is_defeated_for_test(true),
                4 => {
                    // Fault-injected inconsistent restored state. Normal
                    // disable_ext_module already clears the queue.
                    super::super::ext_slots_mut(&mut ext)[0].disabled =
                        Some("test-only stopped slot".into());
                }
                _ => unreachable!(),
            }
            let frame = scene.sim.session().binary_frame() as i32;
            let drain = |ext: &mut ExtModules, houses: &mut Houses| {
                take_due_orders(
                    scene.sim.entities(), scene.sim.interner(), scene.sim.session(),
                    houses, ext, frame.wrapping_add(1) as u32, scene.sim.session().tick(), &scene.rules,
                )
            };
            let groups = drain(&mut ext, &mut houses);
            let ready: Vec<_> = groups.iter().filter_map(|group| match group {
                DueModuleOrder::Ready(commands) => Some(commands),
                _ => None,
            }).collect();
            let refused: Vec<_> = groups.iter().filter_map(|group| match group {
                DueModuleOrder::Refused(commands, reason) => Some((commands, reason)),
                _ => None,
            }).collect();
            // An ordinary bot's accepted order runs unless its house fell.
            let kept = loss == 0 || (policy == BotSeatPolicy::Compatibility && matches!(loss, 1 | 2));
            let expected = if kept { 2 } else { 1 };
            assert_eq!(ready.len(), expected, "policy={policy:?} loss={loss}");
            assert!(ready.iter().all(|group| group.len() == 1));
            assert_eq!(
                ready.iter().flat_map(|group| group.iter()).filter(|c| c.owner == owner).count(),
                usize::from(kept),
            );
            assert_eq!(ready.last().expect("healthy seat order")[0].owner, houses.order()[1]);
            let expected_refusals = policy == BotSeatPolicy::StandardPlayer && matches!(loss, 1..=3);
            assert_eq!(refused.len(), if expected_refusals { 1 } else { 0 });
            if let Some((commands, reason)) = refused.first() {
                assert_eq!(commands.len(), 1);
                assert_eq!(commands[0].owner, owner);
                assert_eq!(**reason, crate::sim::command::CommandRefusal::Other);
            }
            assert!(drain(&mut ext, &mut houses).is_empty(), "due orders drain once");
        }
    }
}

#[test]
fn standard_lost_actor_and_house_orders_produce_issuer_refusals() {
    use super::super::orders::take_due_orders;
    use crate::sim::command::CommandRefusal;
    use crate::sim::ext_state::DueModuleOrder;

    for lose_house in [false, true] {
        let mut scene = two_standard_arena();
        let source = ModuleSource::Bot(0);
        let quiet = wat::parse_str(
            r#"(module (memory (export "memory") 1) (func (export "on_frame")))"#,
        )
        .expect("quiet module");
        scene.sim.install_ext_module(&scene.rules, source, &quiet).expect("module installs");

        let retained = scene.sim.spawn_object("MTNK", "Russians", 5, 4, 0, &scene.rules)
            .expect("second own actor");
        let lost = scene.own;
        let (owner, new_owner) = (scene.sim.houses().order()[0], scene.sim.houses().order()[1]);
        let issue = |host: &mut super::super::Host<'_, '_>| {
            assert_eq!(host.trigger_create(&recording_trigger(
                house_ref(0), EVENT_ORDER_REFUSED, 0x310,
            )).expect("own refusal subscription").1, Status::Ok);
            assert_eq!(host.order(house_ref(0), &Order {
                kind: 0, target: cell_ref(5, 5), value: 0,
                units: vec![lost as i64, retained as i64],
            }).expect("move order"), Status::Ok);
            let (ty, status) = host.lookup(NAME_TECHNO_TYPE, "MTNK").expect("type lookup");
            assert_eq!(status, Status::Ok);
            assert_eq!(host.order(house_ref(0), &Order {
                kind: 11, target: 0, value: type_ref(NAME_TECHNO_TYPE, ty as u32),
                units: Vec::new(),
            }).expect("cancel order"), Status::Ok);
        };
        scene.sim.with_module_host(&scene.rules, source, issue);
        assert_eq!(
            scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(1), |host| {
                host.trigger_create(&recording_trigger(
                    house_ref(1), EVENT_ORDER_REFUSED, 0x311,
                )).expect("other refusal subscription").1
            }),
            Status::Ok,
        );
        if lose_house {
            scene.sim.houses_mut_for_test().get_mut(&owner)
                .expect("house").set_player_control_for_test(true);
        } else {
            scene.sim.change_owner(lost, new_owner);
            assert_eq!(scene.sim.entities().get(lost).expect("transferred actor").owner(), new_owner);
        }
        let _ = scene.sim.take_client_outbox();
        let mut ext = std::mem::take(scene.sim.ext_modules_mut());
        let mut houses = scene.sim.houses().clone();
        let frame = scene.sim.session().binary_frame();
        let groups = take_due_orders(
            scene.sim.entities(), scene.sim.interner(), scene.sim.session(),
            &mut houses, &mut ext, frame.wrapping_add(1), scene.sim.session().tick(), &scene.rules,
        );
        *scene.sim.ext_modules_mut() = ext;

        let mut effects = crate::sim::world::FrameEffects::default();
        let mut ready = Vec::new();
        let mut rejected = Vec::new();
        for group in groups {
            match group {
                DueModuleOrder::Ready(commands) => ready.extend(commands),
                DueModuleOrder::ContextEntry { .. } => panic!("not a context test"),
                DueModuleOrder::ReceiptBegin(_) | DueModuleOrder::ReceiptEnd => {},
                DueModuleOrder::Refused(commands, reason) => {
                    assert_eq!(reason, CommandRefusal::Other);
                    for command in commands {
                        assert_eq!(command.owner, owner);
                        // Exercise the same receipt emitter the command step
                        // calls for this group, without executing its payload.
                        scene.sim.raise_module_command_outcome_impl(
                            &scene.rules, &mut effects, CommandSender::ModuleOrder,
                            &command, Err(reason),
                        );
                        rejected.push(command);
                    }
                }
            }
        }
        let count = scene.sim.module_triggers_mut().prepare_delivery(source);
        let receipts = scene.sim.module_triggers_mut().take(source, count);
        assert_eq!(receipts.len(), if lose_house { 3 } else { 1 });
        assert!(receipts.iter().all(|r| r.kind == EVENT_ORDER_REFUSED
            && r.house == house_ref(0) && r.value2 == CommandRefusal::Other as i64));
        assert!(receipts.iter().any(|r| r.subject == lost as i64 && r.value == 0));

        let outbox = scene.sim.take_client_outbox();
        assert_eq!(outbox.sim_events.len(), receipts.len());
        assert!(outbox.sim_events.iter().all(|event| event.house == house_ref(0)),
            "refusal belongs to issuer, not the actor's new owner");
        assert_eq!(scene.sim.module_triggers_mut().prepare_delivery(ModuleSource::Bot(1)), 0);
        if lose_house {
            assert!(ready.is_empty());
            assert_eq!(rejected.len(), 3);
            assert!(receipts.iter().any(|r| r.subject == 0 && r.value == 11));
        } else {
            assert_eq!(rejected.len(), 1);
            assert_eq!(ready.len(), 2);
            assert!(ready.iter().any(|c| matches!(
                &c.payload, Command::Move { entity_id, .. } if *entity_id == retained
            )));
            assert!(ready.iter().any(|c| matches!(&c.payload, Command::CancelProductionByType { .. })));
        }
    }
}

#[test]
fn standard_seat_does_not_reveal_sim_only_handles() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let (trigger_handle, trigger_status) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(1), |host| {
            let mut def = trigger(0, EVENT_TIMER);
            def.events[0].interval = 15;
            host.trigger_create(&def)
                .expect("other-seat trigger create")
        });
    assert_eq!(
        trigger_status,
        Status::Ok,
        "another module source creates an existing trigger handle"
    );
    let (modifier_handle, modifier_status) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Mod, |host| {
            host.modify(
                house_ref(0),
                property_id("BuildTimeMultiplier").expect("BuildTimeMultiplier"),
                1,
                1 << 15,
                -1,
                0,
                0,
            )
            .expect("modifier create")
        });
    assert_eq!(
        modifier_status,
        Status::Ok,
        "another module source creates an existing modifier handle"
    );
    assert!(
        scene
            .sim
            .trigger_runtime()
            .module_triggers()
            .get(trigger_handle as u64)
            .is_some(),
        "the trigger handle exists in the module trigger store"
    );
    assert!(
        scene
            .sim
            .ext_modules()
            .modifiers()
            .get(modifier_handle as u64)
            .is_some(),
        "the modifier handle exists in the modifier store"
    );
    let missing_handle = scene
        .sim
        .allocate_module_handle()
        .expect("handle allocation")
        as i64;
    assert!(
        scene
            .sim
            .trigger_runtime()
            .module_triggers()
            .get(missing_handle as u64)
            .is_none()
            && scene
                .sim
                .ext_modules()
                .modifiers()
                .get(missing_handle as u64)
                .is_none(),
        "the comparison handle is in neither sim-only store"
    );
    let (trigger_read, modifier_read, missing_read) = scene
        .sim
        .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            let prop = type_of(0);
            (
                host.get(trigger_handle, prop).expect("trigger handle get"),
                host.get(modifier_handle, prop)
                    .expect("modifier handle get"),
                host.get(missing_handle, prop).expect("missing handle get"),
            )
        });
    assert_eq!(
        trigger_read, missing_read,
        "existing trigger handle is indistinguishable from an unused handle"
    );
    assert_eq!(
        modifier_read, missing_read,
        "existing modifier handle is indistinguishable from an unused handle"
    );
    assert_eq!(
        trigger_read,
        (0, Status::Gone),
        "existing trigger handle is absent, not HIDDEN"
    );
    assert_eq!(
        modifier_read,
        (0, Status::Gone),
        "existing modifier handle is absent, not HIDDEN"
    );
}

/// H07/H08: a real guest drives the ordinary queue/command/production path.
/// Guest status is admission only; the independent oracle is native factory
/// state, native money, and deferred event records delivered back to Wasm.
#[test]
fn standard_guest_queue_paid_cancel_and_duplicate_refusal() {
    paid_cancel_with_match_profile(false);
}

#[test]
fn match_cheat_b1_paid_cancel_unchanged() {
    paid_cancel_with_match_profile(true);
    eprintln!("R26-B1 native paid cancel: income profile 2x; exact original refund and duplicate refusal");
}

fn paid_cancel_with_match_profile(cheat: bool) {
    use crate::sim::production::ProductionCategory;

    let ini = clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBEUNIT\n\
         [BuildingTypes]\n0=PROBEFACTORY\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=540\nStrength=300\nSpeed=4\nTechLevel=1\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
         [PROBEFACTORY]\nOwner=Russians\nFactory=UnitType\nStrength=1000\nFoundation=1x1\n",
    );
    let rules = if cheat {
        let personal = crate::rules::personal_rules::PersonalRules::default().with_match_cheat(crate::rules::personal_rules::MatchCheatProfile::approve(
            0, "Russians".into(), 2, 0, 1).unwrap());
        let (_, rules) = match_cheat::match_cheat_rules(ini, personal);
        assert_eq!(rules.match_cheat().unwrap().income(), 2);
        rules
    } else {
        crate::rules::ruleset::RuleSet::from_ini(&ini).expect("synthetic production rules")
    };
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x607_008);
    if cheat {
        sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        sim.session_mut_for_test().game_options_mut_for_test().short_game = false;
    }
    sim.spawn_object("PROBEFACTORY", "Russians", 10, 10, 0, &rules)
        .expect("own factory");
    sim.spawn_object("PROBEUNIT", "Americans", 22, 22, 0, &rules)
        .expect("opposing actor");
    sim.resolve_type_handles(&rules);
    let owner = sim.houses().order()[0];
    let opening_money = 2_000;
    sim.houses_mut_for_test().get_mut(&owner).expect("own house")
        .economy_mut_for_test().set_credits_for_test(opening_money);
    assert!(sim.ext_modules_mut().claims_mut_for_test()
        .seat_bot_with_policy_for_test(0, 0, BotSeatPolicy::StandardPlayer));
    let house = house_ref(0);
    let ty = type_ref(NAME_TECHNO_TYPE, rules.type_handle("PROBEUNIT").expect("type").0);
    let progress = property_id("Factory.Vehicle.Progress").expect("progress");
    let queued = property_id("Factory.Vehicle.Queued").expect("queued");

    // Memory: stage at 0; three admission statuses at 4/8/12; read
    // output at 24; order buffer at 256; receipt count at 80, log at 16384.
    // Wait on the observed factory state rather than a guessed tick number.
    let guest = wat::parse_str(format!(
        r#"(module
  (import "vera:sim@1.0" "order" (func $order (param i64 i32 i32) (result i32)))
  (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
  (@custom "vera.delivery" "\01\00\20\00\00\00\10\00\00")
  (memory (export "memory") 1)
  (func $send (param $kind i32) (param $status i32)
    (i32.store (i32.const 256) (local.get $kind))
    (i32.store (i32.const 260) (i32.const 0))
    (i64.store (i32.const 264) (i64.const 0))
    (i64.store (i32.const 272) (i64.const {ty}))
    (i32.store (local.get $status)
      (call $order (i64.const {house}) (i32.const 256) (i32.const 24))))
  (func (export "on_frame") (local $stage i32)
    (local.set $stage (i32.load (i32.const 0)))
    (if (i32.eqz (local.get $stage))
      (then
        (call $send (i32.const 9) (i32.const 4))
        (i32.store (i32.const 0) (i32.const 1))
        (return)))
    (if (i32.eq (local.get $stage) (i32.const 1))
      (then
        (if (i32.ne
              (call $get (i64.const {house}) (i32.const {progress}) (i32.const 24))
              (i32.const 0)) (then unreachable))
        (if (i64.gt_s (i64.load (i32.const 24)) (i64.const 0))
          (then
            (call $send (i32.const 11) (i32.const 8))
            (i32.store (i32.const 0) (i32.const 2))))
        (return)))
    (if (i32.eq (local.get $stage) (i32.const 2))
      (then
        (if (i32.ne
              (call $get (i64.const {house}) (i32.const {queued}) (i32.const 24))
              (i32.const 0)) (then unreachable))
        (if (i64.eqz (i64.load (i32.const 24)))
          (then
            (call $send (i32.const 11) (i32.const 12))
            (i32.store (i32.const 0) (i32.const 3)))))))
  (func (export "on_events") (param $ptr i32) (param $count i32)
        (local $i i32) (local $n i32)
    (block $done
      (loop $next
        (br_if $done (i32.ge_u (local.get $i) (local.get $count)))
        (local.set $n (i32.load (i32.const 80)))
        (if (i32.ge_u (local.get $n) (i32.const 32)) (then unreachable))
        (memory.copy
          (i32.add (i32.const 16384) (i32.mul (local.get $n) (i32.const 120)))
          (i32.add (local.get $ptr) (i32.mul (local.get $i) (i32.const 120)))
          (i32.const 120))
        (i32.store (i32.const 80) (i32.add (local.get $n) (i32.const 1)))
        (local.set $i (i32.add (local.get $i) (i32.const 1)))
        (br $next)))))"#
    )).expect("production guest WAT");
    let source = ModuleSource::Bot(0);
    sim.install_ext_module(&rules, source, &guest).expect("install guest");
    sim.with_module_host(&rules, source, |host| {
        for (kind, key) in [(EVENT_ORDER_SUCCEEDED, 0x701), (EVENT_ORDER_REFUSED, 0x702)] {
            assert_eq!(host.trigger_create(&recording_trigger(house, kind, key))
                .expect("receipt subscription").1, Status::Ok);
        }
    });

    let mut saw_held = false;
    let mut saw_payment = false;
    let mut complete = false;
    let read_i32 = |memory: &[u8], at: usize| {
        i32::from_le_bytes(memory[at..at + 4].try_into().expect("i32"))
    };
    let read_i64 = |memory: &[u8], at: usize| {
        i64::from_le_bytes(memory[at..at + 8].try_into().expect("i64"))
    };
    for _ in 0..2400 {
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 67);
        assert_eq!(sim.ext_modules().status()[0].1, None, "guest remains live");
        let money = sim.houses()[&owner].economy().available_money();
        let view = sim.production().factories().owner_view(owner, ProductionCategory::Vehicle);
        if let Some(view) = view {
            if let Some(object) = view.object {
                assert_eq!(sim.interner().resolve(object.type_id), "PROBEUNIT");
                saw_held = true;
                if view.progress > 0 && money < opening_money {
                    saw_payment = true;
                    assert!(view.complete_object().is_none(), "cancel before completion");
                }
            }
        }
        let memory = sim.ext_modules().slot_memory_for_test(0);
        if read_i32(&memory, 0) == 3 && read_i32(&memory, 80) >= 3 {
            complete = true;
            break;
        }
    }
    assert!(complete, "bounded guest did not deliver all three outcomes");
    assert!(saw_held && saw_payment, "native oracle saw real partial production and payment");
    assert_eq!(sim.houses()[&owner].economy().available_money(), opening_money,
        "actual refund restores the unchanged-cost fixture balance");
    assert!(sim.production().factories().owner_view(owner, ProductionCategory::Vehicle)
        .is_none_or(|view| view.object.is_none() && view.queue.is_empty()));
    let memory = sim.ext_modules().slot_memory_for_test(0);
    assert_eq!([read_i32(&memory, 4), read_i32(&memory, 8), read_i32(&memory, 12)],
        [Status::Ok as i32; 3], "admission succeeds even for subsequent native refusal");
    assert_eq!(read_i32(&memory, 80), 3, "exactly one outcome per house-wide command");
    for (i, (kind, order)) in [
        (EVENT_ORDER_SUCCEEDED, 9),
        (EVENT_ORDER_SUCCEEDED, 11),
        (EVENT_ORDER_REFUSED, 11),
    ].into_iter().enumerate() {
        let at = 16384 + 120 * i;
        assert_eq!(read_i32(&memory, at + 4), kind);
        assert_eq!(read_i64(&memory, at + 24), 0, "house-wide receipt");
        assert_eq!(read_i64(&memory, at + 40), house, "issuer");
        assert_eq!(read_i64(&memory, at + 72), order);
    }
    assert_eq!(read_i64(&memory, 16384 + 2 * 120 + 80),
        crate::sim::command::CommandRefusal::Other as i64);
}

/// Original synthetic fixture for the native own-carrier context slice.
struct EntryArena {
    sim: Simulation,
    rules: crate::rules::ruleset::RuleSet,
    actor: u64,
    carrier: u64,
    other: u64,
}

fn entry_arena(policy: BotSeatPolicy) -> EntryArena {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=PROBEWALKER\n\
         [VehicleTypes]\n0=PROBECARRIER\n\
         [PROBEWALKER]\nStrength=100\nSpeed=4\nSize=1\nSpeedType=Foot\n\
         Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [PROBECARRIER]\nStrength=300\nSpeed=4\nPassengers=2\nSizeLimit=2\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n",
    )).expect("entry fixture rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x10_001);
    let actor = sim.spawn_object("PROBEWALKER", "Russians", 4, 4, 0, &rules)
        .expect("own walker");
    let carrier = sim.spawn_object("PROBECARRIER", "Russians", 6, 4, 0, &rules)
        .expect("own carrier");
    let other = sim.spawn_object("PROBECARRIER", "Americans", 12, 12, 0, &rules)
        .expect("other carrier");
    sim.resolve_type_handles(&rules);
    assert!(sim.ext_modules_mut().claims_mut_for_test()
        .seat_bot_with_policy_for_test(0, 0, policy));
    EntryArena { sim, rules, actor, carrier, other }
}

/// The objects `viewpoint` may enter, as the seat's `find` lists them.
fn enterable(sim: &mut Simulation, rules: &crate::rules::ruleset::RuleSet, viewpoint: u64) -> Vec<i64> {
    let prop = property_id("CanEnter").expect("entry property");
    sim.with_module_host(rules, ModuleSource::Bot(0), |host| {
        let mut query = object_query();
        query.viewpoint = viewpoint as i64;
        query.clauses.push(Clause { subject: ClauseSubject::Property(prop), op: Op::Eq, value: 1 });
        let (page, status) = host.find(&query, 64).expect("entry filter");
        assert_eq!(status, Status::Ok);
        page.found.iter().map(|&(_, id)| id).collect()
    })
}

#[test]
fn standard_can_enter_reads_own_carriers_for_an_own_viewpoint_object() {
    let mut scene = entry_arena(BotSeatPolicy::StandardPlayer);
    let (actor, carrier, other) = (scene.actor, scene.carrier, scene.other);
    let own = scene.sim.houses().order()[0];
    assert_eq!(scene.sim.module_entry_context(own, actor, carrier, &scene.rules), Some(true),
        "native own-carrier Select entry is available");
    assert_eq!(enterable(&mut scene.sim, &scene.rules, actor), [carrier as i64]);
    assert_eq!(enterable(&mut scene.sim, &scene.rules, carrier), [0i64; 0]);
    // A foreign or absent viewpoint is not one, and tells nothing apart.
    for viewpoint in [other, 0x1111_1111] {
        assert_eq!(enterable(&mut scene.sim, &scene.rules, viewpoint), [0i64; 0]);
    }
    let prop = property_id("CanEnter").unwrap();
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(carrier as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_enter_order_rechecks_at_dispatch_and_boards_only_when_valid() {
    let source = ModuleSource::Bot(0);
    for transfer in [false, true] {
        let mut scene = entry_arena(BotSeatPolicy::StandardPlayer);
        let (actor, carrier) = (scene.actor, scene.carrier);
        scene.sim.install_ext_module(&scene.rules, source, &wat::parse_str("(module)").unwrap())
            .expect("guest installs");
        scene.sim.with_module_host(&scene.rules, source, |host| {
            assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), EVENT_ORDER_REFUSED, 0x711))
                .expect("refusal subscription").1, Status::Ok);
            assert_eq!(host.order(house_ref(0), &Order {
                kind: 25, target: carrier as i64, value: 0, units: vec![actor as i64],
            }).expect("entry order"), Status::Ok, "deferred admission");
        });
        // The command has not run yet: change target owner between acceptance
        // and command-step dispatch, rather than at submit.
        assert_eq!(scene.sim.entities().get(actor).unwrap().passenger_role().inside_transport_id(), None);
        if transfer {
            let other = scene.sim.houses().order()[1];
            scene.sim.change_owner(carrier, other);
        }
        let _ = scene.sim.take_client_outbox();
        let mut refused = 0;
        let mut boarded = false;
        for _ in 0..360 {
            scene.sim.advance_tick(&[], Some(&scene.rules), None, Some(scene.rules.overlay_registry()), 67);
            assert_eq!(scene.sim.ext_modules().status()[0].1, None);
            for event in scene.sim.take_client_outbox().sim_events {
                let bytes = &event.record;
                let kind = i32::from_le_bytes(bytes[4..8].try_into().unwrap());
                let subject = i64::from_le_bytes(bytes[24..32].try_into().unwrap());
                let value = i64::from_le_bytes(bytes[72..80].try_into().unwrap());
                if kind == EVENT_ORDER_REFUSED && subject == actor as i64 && value == 25 {
                    assert_eq!(event.house, house_ref(0));
                    refused += 1;
                }
            }
            boarded = scene.sim.entities().get(actor)
                .is_some_and(|entity| entity.passenger_role().inside_transport_id() == Some(carrier));
            if boarded || (transfer && refused > 0) {
                break;
            }
        }
        assert_eq!((boarded, refused), if transfer { (false, 1) } else { (true, 0) },
            "a stale entry gets one refusal; a valid one boards");
    }
}

#[test]
fn standard_factory_properties_distinguish_exact_holders_and_effective_routing() {
    use crate::sim::production::{Demand, FactoryHolder, ProductionCategory};
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nPerFactoryQueues=yes\n[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBEUNIT\n[BuildingTypes]\n0=PROBEFACTORY\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=540\nStrength=300\nSpeed=4\nTechLevel=1\n\
         [PROBEFACTORY]\nOwner=Russians,Americans\nFactory=UnitType\nStrength=900\nFoundation=1x1\n",
    )).expect("factory read fixture");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x12_001);
    let a = sim.spawn_object("PROBEFACTORY", "Russians", 4, 4, 0, &rules).expect("a");
    let b = sim.spawn_object("PROBEFACTORY", "Russians", 6, 4, 0, &rules).expect("b");
    let foreign = sim.spawn_object("PROBEFACTORY", "Americans", 12, 12, 0, &rules).expect("foreign");
    sim.spawn_object("PROBEUNIT", "Russians", 4, 6, 0, &rules).expect("interner type");
    sim.resolve_type_handles(&rules);
    let owner = sim.houses().order()[0];
    let rival = sim.houses().order()[1];
    let ty = sim.interner().get("PROBEUNIT").expect("interned product");
    let cat = ProductionCategory::Vehicle;
    // Deliberate registry fixture, not a simulated production run: put
    // distinct balances in actual holder keys to prove there is no alias.
    for (holder, house, cost) in [
        (FactoryHolder::House(owner, cat), owner, 540),
        (FactoryHolder::PlayerBuilding(a, cat), owner, 300),
        (FactoryHolder::PlayerBuilding(b, cat), owner, 700),
        (FactoryHolder::PlayerBuilding(foreign, cat), rival, 999),
    ] {
        let _ = sim.production_mut_for_test().enqueue_at(
            holder, house, cat, ty, cost, 20, false, false,
        );
    }
    sim.production_mut_for_test().factories_mut().create_building_factory_for_test(
        a, owner, cat, ty, 100, 810,
    );
    let production = sim.production_mut_for_test();
    for (scope, order) in [(&[a][..], 1001), (&[a, b][..], 1002), (&[][..], 1003)] {
        production.demand_mut().push(Demand::new(owner, cat, ty, scope, order));
    }
    production.mark_primary_factory(a);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer,
    ));
    let source = ModuleSource::Bot(0);
    let names = ["PerFactoryQueues", "UsesPerFactoryQueues", "IsPrimaryFactory",
        "Factory.Vehicle.BalanceOwed", "NativeFactory.BalanceOwed"];
    sim.with_module_host(&rules, source, |host| {
        let mut get = |holder, name: &str| host.get(holder, property_id(name).expect(name)).expect(name);
        assert_eq!(get(house_ref(0), "PerFactoryQueues"), (1, Status::Ok));
        assert_eq!(get(house_ref(0), "UsesPerFactoryQueues"), (0, Status::Ok),
            "a rule flag does not change the actual bot command route");
        assert_eq!(get(house_ref(0), "Factory.Vehicle.BalanceOwed"), (540, Status::Ok));
        assert_eq!(get(house_ref(0), "Factory.Vehicle.Queued"), (1, Status::Ok));
        // Registry-only fixture has no materialized entity: never invent one.
        assert_eq!(get(house_ref(0), "Factory.Vehicle.ProductEntity"), (0, Status::NotFound));
        assert_eq!(get(house_ref(1), "Factory.Vehicle.ProductEntity").1, Status::Refused);
        assert_eq!(get(b as i64, "NativeFactory.ProductEntity"), (0, Status::NotFound));
        assert_eq!(get(a as i64, "Factory.Vehicle.BalanceOwed"), (300, Status::Ok));
        assert_eq!(get(b as i64, "Factory.Vehicle.BalanceOwed"), (700, Status::Ok));
        assert_eq!(get(a as i64, "NativeFactory.BalanceOwed"), (810, Status::Ok));
        assert_eq!(get(b as i64, "NativeFactory.Exists"), (0, Status::Ok));
        assert_eq!(get(b as i64, "NativeFactory.BalanceOwed"), (0, Status::NotFound));
        assert_eq!(get(a as i64, "Factory.Infantry.Exists"), (0, Status::Ok));
        assert_eq!(get(a as i64, "Factory.Vehicle.Queued"), (1, Status::Ok));
        assert_eq!(get(a as i64, "Factory.Vehicle.Waiting"), (1, Status::Ok));
        assert_eq!(get(b as i64, "Factory.Vehicle.Waiting"), (0, Status::Ok));
        assert_eq!(get(a as i64, "IsPrimaryFactory"), (1, Status::Ok));
        assert_eq!(get(foreign as i64, "Factory.Vehicle.Exists"), (0, Status::Gone));
        assert_eq!(get(0x1111_1111, "Factory.Vehicle.Exists"), (0, Status::Gone));
        assert_eq!(get(house_ref(1), "Factory.Vehicle.BalanceOwed").1, Status::Refused);
        assert_eq!(get(a as i64, "Factory.Vehicle.Type"),
            (type_ref(NAME_TECHNO_TYPE, rules.type_handle("PROBEUNIT").unwrap().0), Status::Ok));
        for name in names {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, property_id(name).unwrap()));
        }
    });
    // A second standard seat has only the independent building holder.
    // The legacy owner_view still reports its product, whereas exact house
    // fields correctly report absence. A guest must not join these tuples.
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        1, 1, BotSeatPolicy::StandardPlayer,
    ));
    // Claim writers mirror the bot seats into HouseState before admission.
    sim.houses_mut_for_test().mark_bot_seats([0, 1]);
    sim.with_module_host(&rules, ModuleSource::Bot(1), |host| {
        let mut get = |name: &str| host.get(house_ref(1), property_id(name).expect(name)).expect(name);
        assert_eq!(get("UsesPerFactoryQueues"), (0, Status::Ok));
        assert_eq!(get("Factory.Vehicle.Exists"), (0, Status::Ok));
        assert_eq!(get("Factory.Vehicle.Type"),
            (type_ref(NAME_TECHNO_TYPE, rules.type_handle("PROBEUNIT").unwrap().0), Status::Ok));
        assert_eq!(get("Factory.Vehicle.Queued"), (1, Status::Ok));
        assert_eq!(get("Factory.Vehicle.Generation"), (0, Status::NotFound));
        assert_eq!(get("Factory.Vehicle.BalanceOwed"), (0, Status::NotFound));
    });
    // For every other module these properties do not exist.
    let mut ordinary = arena(BotSeatPolicy::Compatibility);
    let own = ordinary.own as i64;
    ordinary.sim.with_module_host(&ordinary.rules, source, |host| {
        for name in names.into_iter().chain(["CanEnter"]) {
            let prop = property_id(name).unwrap();
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            for holder in [house_ref(0), own] {
                assert_eq!(host.get(holder, prop).unwrap(), (0, Status::Unsupported), "{name}");
            }
        }
    });
}
#[test]
fn standard_attachment_uses_carrier_sight_and_exact_seat_sample() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let (own, visible, hidden) = (scene.own, scene.visible_enemy, scene.hidden_enemy);
    let (owner, rival) = (scene.sim.houses().order()[0], scene.sim.houses().order()[1]);
    // The fixture uses the native attachment registry and visibility update,
    // not guest writes or fabricated visibility flags.
    scene.sim.plant_bomb_for_test(own, rival, 0, 1000, false);
    scene.sim.plant_bomb_for_test(visible, owner, 0, 1000, false);
    scene.sim.plant_bomb_for_test(hidden, owner, 0, 1000, false);
    for _ in 0..46 {
        scene.sim.sample_bomb_sight_for_test(&scene.rules);
    }
    let seen = |sim: &Simulation, id, house| crate::sim::bomb::bomb_seen_by(
        sim.entities(), sim.bombs(), sim.houses(), id, house,
    );
    assert!(seen(&scene.sim, own, rival));
    assert!(!seen(&scene.sim, own, owner), "a private attachment is not visible merely because its carrier is owned");
    assert!(seen(&scene.sim, visible, owner));
    assert!(seen(&scene.sim, hidden, owner));
    let prop = property_id("VisibleBombAttachment").expect("attachment property");
    let source = ModuleSource::Bot(0);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(own as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(0x1111_1111, prop).unwrap(), (0, Status::Gone));
        let mut query = object_query();
        query.clauses.push(Clause { subject: ClauseSubject::Property(prop), op: Op::Eq, value: 1 });
        let (page, status) = host.find(&query, 64).expect("attachment filter");
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found.iter().map(|&(_, id)| id).collect::<Vec<_>>(), vec![visible as i64]);
    });
    // A disguised foreign carrier hides even a visible attachment sample.
    let mtnk_type = scene.sim.interner().get("MTNK").expect("MTNK");
    scene.sim.entities_mut_for_test()
        .get_mut(visible)
        .expect("visible carrier")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk_type), Some(owner));
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN);
        let mut query = object_query();
        query.clauses.push(Clause { subject: ClauseSubject::Property(prop), op: Op::Eq, value: 1 });
        let (page, status) = host.find(&query, 64).expect("disguised attachment filter");
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty(), "disguised carrier must not expose bomb attachment");
    });
    scene.sim.entities_mut_for_test()
        .get_mut(visible)
        .expect("visible carrier")
        .existing_disguise_for_test()
        .clear_unit();
    scene.sim.bomb_defuse_for_test(visible);
    assert!(!scene.sim.bomb_carriers().contains(&visible), "native owner removed the record");
    assert_eq!(scene.sim.with_module_host(&scene.rules, source, |host| {
        host.get(visible as i64, prop).unwrap()
    }), (0, Status::Ok));
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_build_cost_quotes_native_own_price_in_get_and_find() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PRODUCT\n[BuildingTypes]\n0=PRICEPLANT\n\
         [PRODUCT]\nOwner=Russians\nStrength=100\nSpeed=4\nCost=1000\nTechLevel=1\n\
         [PRICEPLANT]\nStrength=900\nFoundation=1x1\nFactoryPlant=yes\nUnitsCostBonus=.75\n",
    )).expect("native price fixture");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x13_001);
    let owner = sim.houses().order()[0];
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer,
    ));
    let reference = type_ref(NAME_TECHNO_TYPE, rules.type_handle("PRODUCT").unwrap().0);
    let product = rules.object("PRODUCT").expect("product");
    let prop = property_id("BuildCost").expect("cost property");
    let source = ModuleSource::Bot(0);
    let check = |sim: &mut Simulation, expected: i64| {
        assert_eq!(i64::from(sim.cost_of(owner, product, &rules)), expected);
        sim.with_module_host(&rules, source, |host| {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(reference, prop).expect("native cost quote"), (expected, Status::Ok));
            assert_eq!(host.get(reference, property_id("Cost").unwrap()).expect("base cost"), (1000, Status::Ok));
            let mut query = object_query();
            query.scope = vera20k_wasm_ext::SCOPE_TYPES;
            query.type_ref = reference;
            query.clauses.push(Clause { subject: ClauseSubject::Property(prop), op: Op::Eq, value: expected });
            let (page, status) = host.find(&query, 16).expect("native cost filter");
            assert_eq!(status, Status::Ok);
            assert_eq!(page.found.len(), 1);
            assert_eq!(page.found[0].1, reference);
        });
    };
    check(&mut sim, 1000);
    sim.spawn_object("PRICEPLANT", "Russians", 6, 6, 0, &rules).expect("cost adjustment plant");
    sim.resolve_type_handles(&rules);
    check(&mut sim, 750);
}

#[test]
fn standard_detached_snapshot_is_stable_and_seat_filtered() {
    use super::super::snapshot_view::capture_standard_snapshot;
    use vera20k_wasm_ext_abi::snapshot_v1 as wire;
    let mut scene = two_standard_arena();
    let capture = |sim: &Simulation, seat| {
        capture_standard_snapshot(sim, &scene.rules, seat).expect("capture call").expect("standard snapshot")
    };
    let before = capture(&scene.sim, 0);
    let bytes = before.encode();
    assert!(before.object(scene.own as i64).is_some());
    assert!(before.object(scene.visible_enemy as i64).is_some());
    assert!(before.object(scene.hidden_enemy as i64).is_none());
    let foreign = capture(&scene.sim, 1);
    assert_ne!(foreign.seat(), before.seat());
    assert!(foreign.object(scene.hidden_enemy as i64).is_some());
    assert_eq!(before.page(0, 1).unwrap().len(), 1);
    assert!(before.page(before.objects().len() + 1, 1).is_none());
    let visible = before.object(scene.visible_enemy as i64).unwrap();
    let private = wire::OBJECT_FIELDS.iter().position(|&name| name == "Storage").unwrap();
    assert_eq!(visible.fields[private].status, Status::Refused);
    assert_eq!(visible.fields[private].value, 0);
    let gate = StandardSeatView::new(&scene.sim, &scene.rules, 0).unwrap();
    for row in before.objects() {
        for (index, name) in wire::OBJECT_FIELDS.iter().enumerate() {
            let (value, status) = gate.get(row.reference, property_id(name).unwrap()).unwrap();
            assert_eq!(row.fields[index].status, status);
            assert_eq!(row.fields[index].value, if status == Status::Ok { value } else { 0 });
        }
    }
    // The detached Arc can be held as the sim advances and visibility changes.
    scene.sim.advance_tick(&[], Some(&scene.rules), None, Some(scene.rules.overlay_registry()), 67);
    let owner = scene.sim.houses().order()[0];
    let mut fog = FogState::new(32, 32);
    fog.mark_visible_for_owner(owner, 10, 10);
    *scene.sim.fog_mut_for_test() = fog;
    let after = capture(&scene.sim, 0);
    assert_ne!(before.frame(), after.frame());
    assert!(after.object(scene.hidden_enemy as i64).is_some());
    assert_eq!(before.encode(), bytes);
    assert!(before.object(scene.hidden_enemy as i64).is_none());
    assert_eq!(bytes.len(), before.wire_bytes());

    let mut compat = arena(BotSeatPolicy::Compatibility);
    assert_eq!(compat.sim.with_module_host(&compat.rules, ModuleSource::Bot(0), |host| host.snapshot_capture().unwrap()),
        (std::sync::Arc::from([]), Status::Unsupported));
}

#[test]
fn standard_snapshot_guest_short_buffer_and_atomic_copy() {
    use vera20k_wasm_ext_abi::snapshot_v1 as wire;
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let actor = scene.own;
    let wat = wat::parse_str(r#"(module
      (import "vera:copilot@1.0" "snapshot_capture" (func $snapshot (param i32 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (func (export "on_frame")
        (i32.store (i32.const 128) (i32.const 999))
        (i32.store (i32.const 0) (call $snapshot (i32.const 128) (i32.const 4) (i32.const 8)))
        (i32.store (i32.const 4) (call $snapshot (i32.const 256) (i32.const 8192) (i32.const 12)))))"#).unwrap();
    scene.sim.install_ext_module(&scene.rules, ModuleSource::Bot(0), &wat).unwrap();
    scene.sim.run_ext_module_phase_impl(&scene.rules, None, &mut crate::sim::world::FrameEffects::default());
    let memory = scene.sim.ext_modules().slot_memory_for_test(0);
    let i32_at = |p| i32::from_le_bytes(memory[p..p+4].try_into().unwrap());
    assert_eq!(i32_at(0), Status::Refused as i32);
    assert_eq!(i32_at(4), Status::Ok as i32);
    assert_eq!(i32_at(128), 999);
    assert_eq!(i32_at(8), i32_at(12));
    assert_eq!(i32_at(256), wire::VERSION as i32);
    assert_eq!(i32_at(272), 2);
    let size = i32_at(12) as usize;
    assert_eq!(size, wire::HEADER_BYTES + 2 * wire::ROW_BYTES);
    let refs: Vec<_> = memory[256+wire::HEADER_BYTES..256+size].chunks_exact(wire::ROW_BYTES)
        .map(|row| i64::from_le_bytes(row[..8].try_into().unwrap())).collect();
    assert!(refs.contains(&(actor as i64)));
    assert!(!refs.contains(&(scene.hidden_enemy as i64)));
}

#[test]
fn standard_snapshot_is_taken_once_per_frame() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let take = |scene: &mut Arena| {
        let (bytes, status) = scene.sim
            .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| host.snapshot_capture())
            .unwrap();
        assert_eq!(status, Status::Ok);
        bytes
    };
    let first = take(&mut scene);
    assert!(std::sync::Arc::ptr_eq(&first, &take(&mut scene)));
    let frame = scene.sim.session().binary_frame();
    scene.sim.session_mut_for_test().set_binary_frame_for_test(frame + 1);
    assert!(!std::sync::Arc::ptr_eq(&first, &take(&mut scene)));
}

#[test]
fn standard_order_at_deduplicates_current_frame_and_reports_backpressure() {
    use vera20k_wasm_ext_abi::ingress_v1 as c;
    use super::super::MAX_ORDERS_PER_FRAME;
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let actor = scene.own;
    let frame = scene.sim.session().binary_frame();
    let source = ModuleSource::Bot(0);
    let quiet = wat::parse_str(r#"(module (memory (export "memory") 1) (func (export "on_frame")))"#).unwrap();
    scene.sim.install_ext_module(&scene.rules, source, &quiet).unwrap();
    let order = Order { kind: 0, target: cell_ref(5, 5), value: 0, units: vec![actor as i64] };
    let mut conflict = order.clone();
    conflict.target = cell_ref(7, 7);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.order_at(frame.wrapping_sub(1), 0, &order).unwrap(), (c::STALE_FRAME, Status::Ok));
        assert_eq!(host.order_at(frame, 1, &order).unwrap(), (c::SEQUENCE_GAP, Status::Ok));
        assert_eq!(host.order_at(frame, 0, &order).unwrap(), (c::QUEUED, Status::Ok));
        assert_eq!(host.order_at(frame, 0, &order).unwrap(), (c::DUPLICATE, Status::Ok));
        assert_eq!(host.order_at(frame, 0, &conflict).unwrap(), (c::CONFLICT, Status::Ok));
        assert_eq!(host.orders.len(), 1);
        for ordinal in 1..MAX_ORDERS_PER_FRAME {
            assert_eq!(host.order_at(frame, ordinal as u32, &order).unwrap(), (c::QUEUED, Status::Ok));
        }
        assert_eq!(host.order_at(frame, MAX_ORDERS_PER_FRAME as u32, &order).unwrap(), (c::BACKPRESSURE, Status::Ok));
        assert_eq!(host.order_at(frame, 0, &order).unwrap(), (c::DUPLICATE, Status::Ok));
        assert_eq!(host.orders.len(), MAX_ORDERS_PER_FRAME);
    });
    let owner = scene.sim.houses().order()[0];
    scene.sim.houses_mut_for_test().get_mut(&owner).unwrap().set_player_control_for_test(true);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.order_at(frame, 0, &order).unwrap(), (0, Status::Refused));
        assert_eq!(host.orders.len(), MAX_ORDERS_PER_FRAME);
    });
}

#[test]
fn standard_order_at_rejection_leaves_the_ordinal_available() {
    use vera20k_wasm_ext_abi::ingress_v1 as c;
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let source = ModuleSource::Bot(0);
    let quiet = wat::parse_str(r#"(module (memory (export "memory") 1)
        (func (export "on_frame")))"#).unwrap();
    scene.sim.install_ext_module(&scene.rules, source, &quiet).unwrap();
    let frame = scene.sim.session().binary_frame();
    let ordinary = Order {
        kind: 0, target: cell_ref(5, 5), value: 0,
        units: vec![scene.own as i64],
    };
    let mixed = Order {
        units: vec![scene.own as i64, scene.visible_enemy as i64],
        ..ordinary.clone()
    };
    let hidden = Order {
        kind: 3, target: scene.hidden_enemy as i64, value: 0,
        units: ordinary.units.clone(),
    };
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.order_at(frame, 0, &mixed).unwrap(), (0, Status::Refused));
        assert!(host.orders.is_empty(), "must not silently accept the own subset");
        assert_eq!(host.order_at(frame, 0, &hidden).unwrap(), (0, Status::Gone));
        assert!(host.orders.is_empty(), "hidden target must not be queued");
        assert_eq!(host.order_at(frame, 0, &ordinary).unwrap(), (c::QUEUED, Status::Ok));
        assert_eq!(host.orders.len(), 1, "rejection never consumes the ordinal");
    });
}

#[test]
fn compatibility_order_at_is_unsupported_without_changing_legacy_orders() {
    let mut scene = arena(BotSeatPolicy::Compatibility);
    let source = ModuleSource::Bot(0);
    let quiet = wat::parse_str(r#"(module (memory (export "memory") 1)
        (func (export "on_frame")))"#).unwrap();
    scene.sim.install_ext_module(&scene.rules, source, &quiet).unwrap();
    let frame = scene.sim.session().binary_frame();
    let order = Order {
        kind: 0, target: cell_ref(5, 5), value: 0, units: vec![scene.own as i64],
    };
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.order_at(frame, 0, &order).unwrap(), (0, Status::Unsupported));
        assert!(host.orders.is_empty());
        assert_eq!(host.order(house_ref(0), &order).unwrap(), Status::Ok);
        assert_eq!(host.orders.len(), 1);
    });
}

#[test]
fn standard_order_at_guest_uses_existing_pending_queue() {
    use vera20k_wasm_ext_abi::ingress_v1 as c;
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let actor = scene.own;
    let target = cell_ref(5, 5);
    let source = ModuleSource::Bot(0);
    let guest = wat::parse_str(format!(r#"(module
      (import "vera:sim@1.0" "frame" (func $frame (result i32)))
      (import "vera:copilot@1.0" "order_at" (func $order (param i32 i32 i32 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (func (export "on_frame")
        (i32.store (i32.const 256) (i32.const 0))
        (i32.store (i32.const 260) (i32.const 1))
        (i64.store (i32.const 264) (i64.const {target}))
        (i64.store (i32.const 280) (i64.const {actor}))
        (i32.store (i32.const 0) (call $order (call $frame) (i32.const 0) (i32.const 256) (i32.const 32) (i32.const 16)))
        (i32.store (i32.const 4) (call $order (call $frame) (i32.const 0) (i32.const 256) (i32.const 32) (i32.const 24)))
        (i32.store (i32.const 8) (call $order (i32.sub (call $frame) (i32.const 1)) (i32.const 0) (i32.const 256) (i32.const 32) (i32.const 32)))))"#)).unwrap();
    scene.sim.install_ext_module(&scene.rules, source, &guest).unwrap();
    scene.sim.run_ext_module_phase_impl(&scene.rules, None, &mut crate::sim::world::FrameEffects::default());
    let memory = scene.sim.ext_modules().slot_memory_for_test(0);
    for offset in [0, 4, 8] {
        assert_eq!(i32::from_le_bytes(memory[offset..offset+4].try_into().unwrap()), Status::Ok as i32);
    }
    for (offset, code) in [(16, c::QUEUED), (24, c::DUPLICATE), (32, c::STALE_FRAME)] {
        assert_eq!(i64::from_le_bytes(memory[offset..offset+8].try_into().unwrap()), code);
    }
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.orders.len(), 1);
    });
    // The existing saved queue is the accepted-order journal. Its ordinal
    // can be acknowledged after restore without normalizing new work.
    let mut loaded = restored_arena(&scene);
    let frame = loaded.session().binary_frame();
    let order = Order { kind: 0, target, value: 0, units: vec![actor as i64] };
    loaded.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.order_at(frame, 0, &order).unwrap(), (c::DUPLICATE, Status::Ok));
        assert_eq!(host.orders.len(), 1);
    });
}

#[test]
fn standard_rally_receipts_count_producers_across_ownership_changes() {
    use super::super::ingress::recent_receipts;
    use crate::sim::ext_state::DispatchState;
    use vera20k_wasm_ext_abi::ingress_v1 as c;

    for lost in 0..=2 {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        let source = ModuleSource::Bot(0);
        let quiet = wat::parse_str(r#"(module (memory (export "memory") 1)
            (func (export "on_frame")))"#).unwrap();
        scene.sim.install_ext_module(&scene.rules, source, &quiet).unwrap();
        let producers = [7, 11].map(|x| {
            scene.sim.spawn_object("YARD", "Russians", x, 4, 0, &scene.rules).unwrap()
        });
        scene.sim.resolve_type_handles(&scene.rules);
        let frame = scene.sim.session().binary_frame();
        let rally = Order {
            kind: 8,
            target: cell_ref(5, 5),
            value: 0,
            units: producers.iter().map(|&id| id as i64).collect(),
        };
        scene.sim.with_module_host(&scene.rules, source, |host| {
            assert_eq!(host.order_at(frame, 0, &rally).unwrap(), (c::QUEUED, Status::Ok));
        });
        let other = scene.sim.houses().order()[1];
        for &id in &producers[..lost] {
            scene.sim.change_owner(id, other);
            assert_eq!(scene.sim.entities().get(id).unwrap().owner(), other);
        }
        for _ in 0..3 {
            scene.sim.advance_tick(&[], Some(&scene.rules), None, Some(scene.rules.overlay_registry()), 67);
            if !recent_receipts(&scene.sim, 0, 0, 1).unwrap().receipts.is_empty() {
                break;
            }
        }
        let page = recent_receipts(&scene.sim, 0, 0, 2).unwrap();
        assert_eq!(page.receipts.len(), 1);
        let receipt = page.receipts[0].receipt;
        assert_eq!(receipt.state, DispatchState::ReceiverResults);
        assert_eq!((receipt.requested, receipt.applied, receipt.refused), (2, 2 - lost, lost));
    }
}

#[test]
fn standard_dispatch_receipt_delivery_is_exact_seat_scoped_and_partial() {
    use super::super::ingress::recent_receipts;
    use vera20k_wasm_ext_abi::{ingress_v1 as c, triggers::EVENT_ORDER_DISPATCHED as KIND};
    let mut scene = two_standard_arena();
    let guest = wat::parse_str(r#"(module
      (@custom "vera.delivery" "\01\00\20\00\00\00\10\00\00")
      (memory (export "memory") 1)
      (func (export "on_frame"))
      (func (export "on_events") (param $ptr i32) (param $count i32)
        (local $i i32) (local $n i32)
        (block $done
          (loop $next
            (br_if $done (i32.ge_u (local.get $i) (local.get $count)))
            (local.set $n (i32.load (i32.const 0)))
            (if (i32.ge_u (local.get $n) (i32.const 8)) (then unreachable))
            (memory.copy
              (i32.add (i32.const 256) (i32.mul (local.get $n) (i32.const 120)))
              (i32.add (local.get $ptr) (i32.mul (local.get $i) (i32.const 120)))
              (i32.const 120))
            (i32.store (i32.const 0) (i32.add (local.get $n) (i32.const 1)))
            (local.set $i (i32.add (local.get $i) (i32.const 1)))
            (br $next)))))"#).unwrap();
    for seat in 0..=1 {
        let source = ModuleSource::Bot(seat);
        let house = house_ref(seat as usize);
        scene.sim.install_ext_module(&scene.rules, source, &guest).unwrap();
        scene.sim.with_module_host(&scene.rules, source, |host| {
            assert!(host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, KIND));
            assert_eq!(host.trigger_create(&recording_trigger(house, KIND, 0x712)).unwrap().1, Status::Ok);
            assert_eq!(host.trigger_create(&recording_trigger(
                house_ref(1 - seat as usize), KIND, 0x713)).unwrap().1, Status::Refused);
        });
    }
    let producers = [7, 11].map(|x| scene.sim.spawn_object(
        "YARD", "Russians", x, 4, 0, &scene.rules).unwrap());
    scene.sim.resolve_type_handles(&scene.rules);
    let frame = scene.sim.session().binary_frame();
    let source = ModuleSource::Bot(0);
    let rally = Order {
        kind: 8, target: cell_ref(5, 5), value: 0,
        units: producers.into_iter().map(|id| id as i64).collect(),
    };
    let movement = Order { kind: 0, target: cell_ref(5, 5), value: 0, units: vec![scene.own as i64] };
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.order_at(frame, 0, &rally).unwrap(), (c::QUEUED, Status::Ok));
        assert_eq!(host.order_at(frame, 0, &rally).unwrap(), (c::DUPLICATE, Status::Ok));
        assert_eq!(host.order_at(frame, 1, &movement).unwrap(), (c::QUEUED, Status::Ok));
    });
    let rival = scene.sim.houses().order()[1];
    scene.sim.change_owner(producers[1], rival);
    let read_i32 = |m: &[u8], at: usize| i32::from_le_bytes(m[at..at+4].try_into().unwrap());
    let read_i64 = |m: &[u8], at: usize| i64::from_le_bytes(m[at..at+8].try_into().unwrap());
    for _ in 0..8 {
        scene.sim.advance_tick(&[], Some(&scene.rules), None, Some(scene.rules.overlay_registry()), 67);
    }
    let own = scene.sim.ext_modules().slot_memory_for_test(0);
    let other = scene.sim.ext_modules().slot_memory_for_test(1);
    assert!(scene.sim.ext_modules().status().iter().all(|(_, stopped)| stopped.is_none()));
    assert_eq!(read_i32(&own, 0), 2, "two drains; duplicate admission created no event");
    assert_eq!(read_i32(&other, 0), 0, "foreign seat must not hear the receipt");
    let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
    assert_eq!(page.receipts.len(), 2);
    let result = page.receipts[0].receipt;
    assert_eq!((result.requested, result.applied, result.refused), (2, 1, 1));
    assert_eq!(read_i32(&own, 256), 0x712);
    assert_eq!(read_i32(&own, 260), KIND);
    assert_eq!(read_i64(&own, 296), house_ref(0));
    assert_eq!(read_i64(&own, 328) as u64, u64::from(frame) << 32);
    assert_eq!(read_i64(&own, 336), 2 | (1 << 16) | (1i64 << 32));
    assert_eq!(read_i32(&own, 344), 1);
    assert_eq!(read_i32(&own, 348) as u32, result.dispatch_frame);
    let result = page.receipts[1].receipt;
    assert_eq!((result.requested, result.applied, result.refused), (1, 1, 0));
    assert_eq!(read_i32(&own, 380), KIND);
    assert_eq!(read_i64(&own, 448) as u64, (u64::from(frame) << 32) | 1);
    assert_eq!(read_i64(&own, 456), 1 | (1 << 16));
    assert_eq!(read_i32(&own, 468) as u32, result.dispatch_frame);

    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, KIND));
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), KIND, 0x712)).unwrap().1,
            Status::Unsupported);
    });
}

#[test]
fn standard_native_order_receipts_correlate_actual_dispatch_and_rejection() {
    use super::super::ingress::recent_receipts;
    use crate::sim::ext_state::DispatchState;
    use vera20k_wasm_ext_abi::ingress_v1 as c;
    for revoke in [false, true] {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        let frame = scene.sim.session().binary_frame();
        let source = ModuleSource::Bot(0);
        let quiet = wat::parse_str(r#"(module (memory (export "memory") 1) (func (export "on_frame")))"#).unwrap();
        scene.sim.install_ext_module(&scene.rules, source, &quiet).unwrap();
        let order = Order { kind: 0, target: cell_ref(5, 5), value: 0, units: vec![scene.own as i64] };
        scene.sim.with_module_host(&scene.rules, source, |host| {
            assert_eq!(host.order_at(frame, 0, &order).unwrap(), (c::QUEUED, Status::Ok));
            assert_eq!(host.order_at(frame, 0, &order).unwrap(), (c::DUPLICATE, Status::Ok));
        });
        let owner = scene.sim.houses().order()[0];
        if revoke {
            scene.sim.houses_mut_for_test().get_mut(&owner).unwrap().set_player_control_for_test(true);
        }
        assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
        for _ in 0..3 {
            scene.sim.advance_tick(&[], Some(&scene.rules), None, Some(scene.rules.overlay_registry()), 67);
            if !recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty() { break; }
        }
        let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
        assert!(!page.gap);
        assert_eq!(page.receipts.len(), 1, "one accepted token, one result");
        let receipt = page.receipts[0].receipt;
        assert_eq!(receipt.ticket.frame, frame);
        assert_eq!(receipt.ticket.ordinal, 0);
        assert_eq!(receipt.requested, 1);
        assert_eq!(receipt.state, DispatchState::ReceiverResults);
        assert_eq!((receipt.applied, receipt.refused), if revoke { (0, 1) } else { (1, 0) });
        assert!(recent_receipts(&scene.sim, 0, page.next, 16).unwrap().receipts.is_empty());
        assert!(recent_receipts(&scene.sim, 1, 0, 16).is_none());
    }
}

#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
#[path = "offline_async_tests.rs"]
mod offline_async_tests;


#[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
#[path = "player_proxy_tests.rs"]
mod player_proxy_tests;

#[path = "match_cheat_tests.rs"]
mod match_cheat;

#[test]
fn standard_numbered_queue_witness_matches_native_held_entity_not_appended_copy() {
    use crate::sim::production::{FactoryHolder, ProductionCategory};
    use vera20k_wasm_ext_abi::{ingress_v1 as c, triggers::EVENT_ORDER_DISPATCHED as KIND};
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBEUNIT\n[BuildingTypes]\n0=PROBEFACTORY\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=540\nStrength=300\nSpeed=4\nTechLevel=1\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n\
         [PROBEFACTORY]\nOwner=Russians\nFactory=UnitType\nStrength=1000\nFoundation=1x1\n",
    )).expect("production witness rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x607_009);
    sim.spawn_object("PROBEFACTORY", "Russians", 10, 10, 0, &rules).unwrap();
    sim.spawn_object("PROBEUNIT", "Americans", 22, 22, 0, &rules).unwrap();
    sim.resolve_type_handles(&rules);
    let owner = sim.houses().order()[0];
    sim.houses_mut_for_test().get_mut(&owner).unwrap()
        .economy_mut_for_test().set_credits_for_test(2_000);
    assert!(sim.ext_modules_mut().claims_mut_for_test()
        .seat_bot_with_policy_for_test(0, 0, BotSeatPolicy::StandardPlayer));
    let source = ModuleSource::Bot(0);
    let guest = wat::parse_str(r#"(module
      (@custom "vera.delivery" "\01\00\20\00\00\00\10\00\00")
      (memory (export "memory") 1)
      (func (export "on_frame"))
      (func (export "on_events") (param $ptr i32) (param $count i32)
        (local $i i32) (local $n i32)
        (block $done (loop $next
          (br_if $done (i32.ge_u (local.get $i) (local.get $count)))
          (local.set $n (i32.load (i32.const 0)))
          (if (i32.ge_u (local.get $n) (i32.const 8)) (then unreachable))
          (memory.copy
            (i32.add (i32.const 256) (i32.mul (local.get $n) (i32.const 120)))
            (i32.add (local.get $ptr) (i32.mul (local.get $i) (i32.const 120)))
            (i32.const 120))
          (i32.store (i32.const 0) (i32.add (local.get $n) (i32.const 1)))
          (local.set $i (i32.add (local.get $i) (i32.const 1)))
          (br $next)))))"#).unwrap();
    sim.install_ext_module(&rules, source, &guest).unwrap();
    let ty = type_ref(NAME_TECHNO_TYPE, rules.type_handle("PROBEUNIT").unwrap().0);
    let frame = sim.session().binary_frame();
    let order = Order { kind: 9, target: 0, value: ty, units: vec![] };
    sim.with_module_host(&rules, source, |host| {
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), KIND, 0x714)).unwrap().1, Status::Ok);
        assert_eq!(host.order_at(frame, 0, &order).unwrap(), (c::QUEUED, Status::Ok));
        assert_eq!(host.order_at(frame, 1, &order).unwrap(), (c::QUEUED, Status::Ok));
    });
    let read_i32 = |m: &[u8], at: usize| i32::from_le_bytes(m[at..at+4].try_into().unwrap());
    let read_i64 = |m: &[u8], at: usize| i64::from_le_bytes(m[at..at+8].try_into().unwrap());
    for _ in 0..8 {
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 67);
    }
    let native = sim.production().factories().factory(FactoryHolder::House(owner, ProductionCategory::Vehicle))
        .expect("shared vehicle holder");
    let entity = native.view().object.unwrap().entity_id.expect("native held entity");
    assert!(sim.entities().in_limbo(entity));
    let running_product=if native.view().is_running() && !native.on_hold()
        && native.view().progress < crate::sim::production::PRODUCTION_STEPS {
        entity as i64
    }else{0};
    let mem = sim.ext_modules().slot_memory_for_test(0);
    assert_eq!(read_i32(&mem, 0), 2);
    assert_eq!(read_i64(&mem, 256+32), entity as i64, "first actual receiver started this entity");
    assert_eq!(read_i64(&mem, 256+72), (u64::from(frame)<<32) as i64);
    assert_eq!(read_i64(&mem, 376+32), 0, "second command must not claim the existing held entity");
    assert_eq!(read_i64(&mem, 376+72), ((u64::from(frame)<<32)|1) as i64);
    sim.with_module_host(&rules, source, |host| {
        assert_eq!(host.get(house_ref(0), property_id("Factory.Vehicle.ProductEntity").unwrap()).unwrap(),
            (entity as i64, Status::Ok));
        assert_eq!(host.get(house_ref(1), property_id("Factory.Vehicle.ProductEntity").unwrap()).unwrap().1,
            Status::Refused);
        let prop=property_id("Factory.Vehicle.RunningProduct").unwrap();
        assert_eq!(host.get(house_ref(0),prop).unwrap(),(running_product,Status::Ok));
        assert_eq!(host.get(house_ref(1),prop).unwrap().1,Status::Refused);
    });
}

#[test]
fn standard_ore_stock_is_current_sight_only_and_never_a_compatibility_property() {
    let prop = property_id("OreStock").expect("OreStock ABI");
    let mut scene = arena_with_overlay(BotSeatPolicy::StandardPlayer, true);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(cell_ref(4, 4), prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(20, 20), prop).unwrap(), HIDDEN);
    });
    let mut scene = arena_with_overlay(BotSeatPolicy::Compatibility, true);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(cell_ref(4, 4), prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_ore_stock_preserves_stage_zero_and_gem_units() {
    let extra = crate::sim::tiberium::test_support::tiberium_rules_text();
    let rules = crate::rules::ruleset::RuleSet::from_ini(&rules_ini_with_extra(&extra))
        .expect("mineral fixture rules");
    let mut scene = arena_with_rules(BotSeatPolicy::StandardPlayer, true, rules);
    let ore = scene.rules.overlay_registry().id_for_name("TIB01").unwrap();
    let gem = scene.rules.overlay_registry().id_for_name("GEM01").unwrap();
    let grid = scene.sim.overlay_grid_mut_for_test().as_mut().unwrap();
    grid.place_overlay(4, 4, ore, 0);
    grid.place_overlay(6, 6, gem, 5);
    grid.place_overlay(20, 20, ore, 11);
    let prop = property_id("OreStock").unwrap();
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(4, 4), prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(6, 6), prop).unwrap(), (6, Status::Ok));
        assert_eq!(host.get(cell_ref(20, 20), prop).unwrap(), HIDDEN);
    });
}

#[test]
fn standard_investment_house_facts_are_native_and_seat_private() {
    let mut scene = two_standard_arena();
    let owner = scene.sim.houses().order()[0];
    scene.sim.houses_mut_for_test().get_mut(&owner).unwrap()
        .economy_mut().set_spent_for_test(37);
    let frame = scene.sim.session().binary_frame();
    scene.sim.power_states_mut_for_test().entry(owner).or_default()
        .start_blackout(frame, 90);
    for (seat, other) in [(0usize,1usize),(1,0)] {
        let house=house_ref(seat);
        let foreign=house_ref(other);
        scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(seat as u8), |host| {
            for (name,expected) in [
                ("PowerBlackout",if seat==0 {1} else {0}),
                ("SpentCredits",if seat==0 {37} else {0}),
            ] {
                let prop=property_id(name).unwrap();
                assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY,prop));
                assert_eq!(host.get(house,prop).unwrap(),(expected,Status::Ok));
                assert_eq!(host.get(foreign,prop).unwrap(),HIDDEN);
            }
        });
    }
    let mut scene=arena(BotSeatPolicy::Compatibility);
    scene.sim.with_module_host(&scene.rules,ModuleSource::Bot(0),|host|{
        for name in ["PowerBlackout","SpentCredits","BuildDuration","ExtraFactoryDuration"] {
            let prop=property_id(name).unwrap();
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY,prop));
            assert_eq!(host.get(house_ref(0),prop).unwrap(),(0,Status::Unsupported));
        }
    });
}

#[test]
fn standard_shared_duration_quotes_use_native_factory_count() {
    let rules=crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PRODUCT\n[BuildingTypes]\n0=PLANT\n\
         [PRODUCT]\nOwner=Russians\nStrength=100\nSpeed=4\nCost=1000\nTechLevel=1\n\
         [PLANT]\nStrength=900\nFoundation=1x1\nOwner=Russians\nFactory=UnitType\nTechLevel=1\n"
    )).expect("factory fixture rules");
    let mut sim=crate::sim::arena_fixture::rival_arena(&rules,0x13007);
    let owner=sim.houses().order()[0];
    assert!(sim.ext_modules_mut().claims_mut_for_test()
        .seat_bot_with_policy_for_test(0,0,BotSeatPolicy::StandardPlayer));
    sim.spawn_object("PLANT","Russians",6,6,0,&rules).expect("factory contributor");
    sim.resolve_type_handles(&rules);
    let product=rules.object("PRODUCT").unwrap();
    let reference=type_ref(NAME_TECHNO_TYPE,rules.type_handle("PRODUCT").unwrap().0);
    let (before,after)=crate::sim::production::extra_factory_duration(&sim,&rules,owner,product)
        .expect("existing shared factory contributor");
    assert!(before>0&&after>0);
    sim.with_module_host(&rules,ModuleSource::Bot(0),|host|{
        for (name,expected) in [("BuildDuration",before),("ExtraFactoryDuration",after)] {
            let prop=property_id(name).unwrap();
            assert_eq!(host.get(reference,prop).unwrap(),(i64::from(expected),Status::Ok));
        }
    });
}

#[test]
fn round11_service_link_clear_is_own_active_state_only() {
    let prop=property_id("ServiceLinkClear").unwrap();
    let mut scene=arena(BotSeatPolicy::StandardPlayer);
    let own=scene.own;
    let foreign=scene.visible_enemy;
    let expected=scene.sim.entities().get_with_hot(own).map(|(entity,hot)|
        entity.seldom.radio_contacts.is_empty()
            &&entity.seldom.tether.partner().is_none()
            &&hot.mission().queued()==crate::sim::mission::MissionId::NONE).unwrap();
    scene.sim.with_module_host(&scene.rules,ModuleSource::Bot(0),|host|{
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY,prop));
        assert_eq!(host.get(own as i64,prop).unwrap(),(i64::from(expected),Status::Ok));
        assert_eq!(host.get(foreign as i64,prop).unwrap(),HIDDEN);
    });
    // The fixture models an occupied radio slot; the property reveals
    // only its lack of clearance, never the contact's identity.
    assert!(scene.sim.entities_mut_for_test().get_mut(own).unwrap()
        .seldom.radio_contacts.insert(foreign).is_some());
    scene.sim.with_module_host(&scene.rules,ModuleSource::Bot(0),|host|{
        assert_eq!(host.get(own as i64,prop).unwrap(),(0,Status::Ok));
    });
    let mut scene=arena(BotSeatPolicy::Compatibility);
    let own=scene.own;
    scene.sim.with_module_host(&scene.rules,ModuleSource::Bot(0),|host|{
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY,prop));
        assert_eq!(host.get(own as i64,prop).unwrap(),(0,Status::Unsupported));
    });
}


#[test]
fn standard_lifecycle_feed_is_own_only_and_hides_killer() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::{EVENT_KILLED, EVENT_TRANSPORT_ENTERED, EVENT_TRANSPORT_EXITED};
    let mut scene = entry_arena(BotSeatPolicy::StandardPlayer);
    let (actor, carrier, enemy) = (scene.actor, scene.carrier, scene.other);
    let source = ModuleSource::Bot(0);
    scene.sim.install_ext_module(&scene.rules, source, &wat::parse_str("(module)").unwrap()).expect("guest installs");
    scene.sim.with_module_host(&scene.rules, source, |host| {
        for (kind, key) in [(EVENT_KILLED, 801), (EVENT_TRANSPORT_ENTERED, 802),
            (EVENT_TRANSPORT_EXITED, 803)] {
            assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), kind, key)).unwrap().1,
                Status::Ok);
            assert_eq!(host.trigger_create(&recording_trigger(house_ref(1), kind, key)).unwrap().1,
                Status::Refused);
        }
    });
    let mut effects = crate::sim::world::FrameEffects::empty();
    for event in [
        ModuleEvent { other: enemy, id: 123, at_subject: true,
            ..ModuleEvent::new(EVENT_KILLED, actor) },
        ModuleEvent { other: actor, ..ModuleEvent::new(EVENT_KILLED, enemy) },
        ModuleEvent { other: carrier, value: 1, value2: 0, ..ModuleEvent::new(EVENT_TRANSPORT_ENTERED, actor) },
        ModuleEvent { other: carrier, value: 1, value2: 0, ..ModuleEvent::new(EVENT_TRANSPORT_EXITED, actor) },
        ModuleEvent { other: enemy, value: 1, value2: 0, ..ModuleEvent::new(EVENT_TRANSPORT_ENTERED, actor) },
        ModuleEvent { other: carrier, value: 1, value2: 1,
            ..ModuleEvent::new(EVENT_TRANSPORT_ENTERED, actor) },
    ] {
        scene.sim.raise_module_event(&scene.rules, &mut effects, event);
    }
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    let records = scene.sim.module_triggers_mut().take(source, count);
    // Three admitted events: own death, own cargo entry and own cargo exit.
    // The garrison-form entry is also own and admitted (fourth record). The
    // foreign cargo entry and the foreign death are rejected.
    assert_eq!(records.len(), 4, "{records:?}");
    assert!(records.iter().all(|r| r.house == house_ref(0) && r.subject == actor as i64));
    let killed = records.iter().find(|r| r.kind == EVENT_KILLED).unwrap();
    assert_eq!(killed.other, 0);
    assert_eq!((killed.x, killed.y, killed.z), (-1, -1, -1));
    assert_ne!(killed.id, 123);
    let cargo: Vec<_> = records
        .iter()
        .filter(|r| r.kind != EVENT_KILLED && r.value2 == 0)
        .collect();
    assert_eq!(cargo.len(), 2);
    assert!(cargo.iter().all(|r| r.other == carrier as i64 && r.value == 1));
    let garrison = records
        .iter()
        .find(|r| r.value2 == 1)
        .expect("own garrison entry is admitted with its form flag");
    assert_eq!(
        (garrison.kind, garrison.other, garrison.value),
        (EVENT_TRANSPORT_ENTERED, carrier as i64, 1)
    );
}


#[test]
fn standard_spy_super_and_garrison_events_are_own_only() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::EVENT_SUPER_WEAPON_LAUNCHED;
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let (own, enemy) = (scene.own, scene.hidden_enemy);
    let source = ModuleSource::Bot(0);
    scene.sim.install_ext_module(&scene.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    let keys = [(2, 911), (EVENT_SUPER_WEAPON_LAUNCHED, 912),
        (EVENT_TRANSPORT_ENTERED, 913), (EVENT_TRANSPORT_EXITED, 914)];
    scene.sim.with_module_host(&scene.rules, source, |host| {
        for (kind, key) in keys {
            assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), kind, key))
                .expect("event subscription").1, Status::Ok, "kind {kind}");
        }
    });
    let mut effects = crate::sim::world::FrameEffects::empty();
    // Our own spy infiltrates a target: subject is the building, other our spy.
    scene.sim.raise_module_event(&scene.rules, &mut effects,
        ModuleEvent::infiltration_for_test(2, enemy, own).expect("stock spy event"));
    // A foreign spy must not expose its identity or target to our seat.
    scene.sim.raise_module_event(&scene.rules, &mut effects,
        ModuleEvent::infiltration_for_test(2, own, enemy).expect("stock spy event"));
    // Our own superweapon launch, with its id and lawful target cell.
    scene.sim.raise_module_event(&scene.rules, &mut effects, ModuleEvent {
        id: 4, cell: Some((7, 8)), house: Some(0),
        ..ModuleEvent::new(EVENT_SUPER_WEAPON_LAUNCHED, 0)
    });
    // Another house's launch is not ours.
    scene.sim.raise_module_event(&scene.rules, &mut effects, ModuleEvent {
        id: 5, cell: Some((9, 9)), house: Some(1),
        ..ModuleEvent::new(EVENT_SUPER_WEAPON_LAUNCHED, 0)
    });
    // Our own garrison entry carries its form flag value2=1 and occupant count.
    scene.sim.raise_module_event(&scene.rules, &mut effects, ModuleEvent {
        other: enemy, value: 1, value2: 1,
        ..ModuleEvent::new(EVENT_TRANSPORT_ENTERED, own)
    });
    // A foreign occupier's garrison event stays hidden.
    scene.sim.raise_module_event(&scene.rules, &mut effects, ModuleEvent {
        other: own, value: 1, value2: 1,
        ..ModuleEvent::new(EVENT_TRANSPORT_ENTERED, enemy)
    });
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    let records = scene.sim.module_triggers_mut().take(source, count);
    assert_eq!(records.len(), 3, "{records:?}");
    assert!(records.iter().all(|r| r.house == house_ref(0)));
    let spy = records.iter().find(|r| r.kind == 2).expect("own spy event");
    assert_eq!((spy.subject, spy.other), (enemy as i64, own as i64));
    let launch = records.iter().find(|r| r.kind == EVENT_SUPER_WEAPON_LAUNCHED)
        .expect("own superweapon event");
    assert_eq!((launch.id, launch.cell), (4, cell_ref(7, 8)));
    let garrison = records.iter().find(|r| r.kind == EVENT_TRANSPORT_ENTERED)
        .expect("own garrison event");
    assert_eq!((garrison.subject, garrison.other, garrison.value, garrison.value2),
        (own as i64, enemy as i64, 1, 1));
}

#[test]
fn standard_extended_lifecycle_feed_is_own_only_and_normalized() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::{
        EVENT_BIRTH, EVENT_DEPLOYED, EVENT_HOUSE_TRANSFERRED, EVENT_PASSENGER_ADDED,
        EVENT_PASSENGER_REMOVED,
    };
    let mut scene = entry_arena(BotSeatPolicy::StandardPlayer);
    let (actor, carrier, other) = (scene.actor, scene.carrier, scene.other);
    let rival = scene.sim.houses().order()[1];
    let own_house = scene.sim.houses().order()[0];
    let own2 = scene
        .sim
        .spawn_object("PROBEWALKER", "Russians", 2, 4, 0, &scene.rules)
        .expect("second own walker");
    let foreign = scene
        .sim
        .spawn_object("PROBEWALKER", "Americans", 14, 14, 0, &scene.rules)
        .expect("foreign walker");
    scene.sim.resolve_type_handles(&scene.rules);
    // Change ownership before the triggers exist: the real ChangeOwner raise
    // is not under test here; the manual raises below exercise both admit
    // directions and the foreign-to-foreign negative deterministically.
    scene.sim.change_owner(other, own_house);
    scene.sim.change_owner(own2, rival);
    let source = ModuleSource::Bot(0);
    scene
        .sim
        .install_ext_module(&scene.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    let keys = [
        (EVENT_HOUSE_TRANSFERRED, 921),
        (EVENT_DEPLOYED, 922),
        (EVENT_BIRTH, 923),
        (EVENT_PASSENGER_ADDED, 924),
        (EVENT_PASSENGER_REMOVED, 925),
    ];
    scene.sim.with_module_host(&scene.rules, source, |host| {
        for (kind, key) in keys {
            assert_eq!(
                host.trigger_create(&recording_trigger(house_ref(0), kind, key))
                    .expect("event subscription")
                    .1,
                Status::Ok,
                "kind {kind} must be a house-wide StandardPlayer subscription"
            );
            assert_eq!(
                host.trigger_create(&recording_trigger(house_ref(1), kind, key))
                    .unwrap()
                    .1,
                Status::Refused,
                "a foreign house trigger must be refused for kind {kind}"
            );
        }
    });
    // Gained: our capture brought `other` from the rival to us. Lost: our
    // walker `own2` changed owner to the rival with a mind-control transfer.
    let mut effects = crate::sim::world::FrameEffects::empty();
    for event in [
        // Gained own object: old owner rival, current owner ours.
        ModuleEvent { house: Some(1), value: 0, ..ModuleEvent::new(EVENT_HOUSE_TRANSFERRED, other) },
        // Lost own object: old owner ours, current owner rival, mind control.
        ModuleEvent { house: Some(0), value: 1, ..ModuleEvent::new(EVENT_HOUSE_TRANSFERRED, own2) },
        // Foreign-to-foreign transfer stays hidden.
        ModuleEvent { house: Some(1), ..ModuleEvent::new(EVENT_HOUSE_TRANSFERRED, foreign) },
        // Own deploy: a captured/foreign became object is normalized to 0.
        ModuleEvent { other: own2, value: 1, ..ModuleEvent::new(EVENT_DEPLOYED, actor) },
        ModuleEvent { other: actor, value: 0, ..ModuleEvent::new(EVENT_DEPLOYED, carrier) },
        // Foreign deploy is rejected.
        ModuleEvent { other: foreign, value: 1, ..ModuleEvent::new(EVENT_DEPLOYED, foreign) },
        // Own birth: producer kept only when ours, otherwise normalized to 0.
        ModuleEvent::birth(actor, Some(carrier)),
        ModuleEvent::birth(carrier, Some(foreign)),
        ModuleEvent::birth(foreign, Some(actor)),
        // Carrier-side passenger events: both endpoints must be ours.
        ModuleEvent { other: actor, value: 1, value2: 0, ..ModuleEvent::new(EVENT_PASSENGER_ADDED, carrier) },
        ModuleEvent { other: actor, value: 1, value2: 0, ..ModuleEvent::new(EVENT_PASSENGER_REMOVED, carrier) },
        ModuleEvent { other: foreign, value: 1, value2: 0, ..ModuleEvent::new(EVENT_PASSENGER_ADDED, carrier) },
        ModuleEvent { other: actor, value: 1, value2: 0, ..ModuleEvent::new(EVENT_PASSENGER_ADDED, foreign) },
    ] {
        scene.sim.raise_module_event(&scene.rules, &mut effects, event);
    }
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    let records = scene.sim.module_triggers_mut().take(source, count);
    // 2 transfers + 2 deploys + 2 births + 1 passenger added + 1 removed.
    assert_eq!(records.len(), 8, "{records:?}");
    assert!(records.iter().all(|r| r.house == house_ref(0)));
    assert!(records.iter().all(|r| r.subject != foreign as i64));
    let transferred: Vec<_> = records
        .iter()
        .filter(|r| r.kind == EVENT_HOUSE_TRANSFERRED)
        .collect();
    assert_eq!(transferred.len(), 2, "{transferred:?}");
    let gained = transferred
        .iter()
        .find(|r| r.subject == other as i64)
        .expect("gained object transfer");
    assert_eq!((gained.value, gained.other, gained.house), (0, 0, house_ref(0)));
    let lost = transferred
        .iter()
        .find(|r| r.subject == own2 as i64)
        .expect("lost own object transfer");
    assert_eq!((lost.value, lost.other, lost.house), (1, 0, house_ref(0)));
    let deployed: Vec<_> = records
        .iter()
        .filter(|r| r.kind == EVENT_DEPLOYED)
        .collect();
    assert_eq!(deployed.len(), 2, "{deployed:?}");
    let deployed_actor = deployed
        .iter()
        .find(|r| r.subject == actor as i64)
        .expect("own deploy");
    assert_eq!((deployed_actor.other, deployed_actor.value), (0, 1));
    let undeployed = deployed
        .iter()
        .find(|r| r.subject == carrier as i64)
        .expect("own undeploy");
    assert_eq!((undeployed.other, undeployed.value), (actor as i64, 0));
    let births: Vec<_> = records.iter().filter(|r| r.kind == EVENT_BIRTH).collect();
    assert_eq!(births.len(), 2, "{births:?}");
    assert_eq!(
        (births[0].subject, births[0].other),
        (actor as i64, carrier as i64)
    );
    assert_eq!((births[1].subject, births[1].other), (carrier as i64, 0));
    let added = records
        .iter()
        .find(|r| r.kind == EVENT_PASSENGER_ADDED)
        .expect("own passenger added");
    assert_eq!(
        (added.subject, added.other, added.value, added.value2),
        (carrier as i64, actor as i64, 1, 0)
    );
    let removed = records
        .iter()
        .find(|r| r.kind == EVENT_PASSENGER_REMOVED)
        .expect("own passenger removed");
    assert_eq!(
        (removed.subject, removed.other, removed.value, removed.value2),
        (carrier as i64, actor as i64, 1, 0)
    );
    // Compatibility modules keep the ordinary object/type scope: the native
    // delivered kind is still a valid object-scope trigger there.
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.install_ext_module(&legacy.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        let def = trigger(house_ref(0), EVENT_DEPLOYED);
        assert_eq!(host.trigger_create(&def).unwrap().1, Status::Ok);
    });
}
#[test]
fn standard_abandoned_product_feed_is_own_house_only() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::EVENT_FACTORY_PRODUCT_ABANDONED as KIND;
    let mut scene=arena(BotSeatPolicy::StandardPlayer);
    let source=ModuleSource::Bot(0);
    scene.sim.install_ext_module(&scene.rules,source,&wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    scene.sim.with_module_host(&scene.rules,source,|host|{
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0),KIND,901)).unwrap().1,Status::Ok);
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(1),KIND,902)).unwrap().1,Status::Refused);
    });
    let mut effects=crate::sim::world::FrameEffects::empty();
    for (raw,owner) in [(999_001,0),(999_002,1)] {
        scene.sim.raise_module_event(&scene.rules,&mut effects,ModuleEvent{
            house:Some(owner),..ModuleEvent::new(KIND,raw)
        });
    }
    let count=scene.sim.module_triggers_mut().prepare_delivery(source);
    let records=scene.sim.module_triggers_mut().take(source,count);
    assert_eq!(records.len(),1);
    assert_eq!(records[0].kind,KIND);
    assert_eq!(records[0].subject,999_001);
    assert_eq!(records[0].house,house_ref(0));
    assert_eq!(records[0].other,0);
    let mut open=arena(BotSeatPolicy::Compatibility);
    open.sim.with_module_host(&open.rules,source,|host|{
        assert_ne!(host.trigger_create(&recording_trigger(house_ref(0),KIND,903)).unwrap().1,Status::Ok);
    });
}


#[test]
fn standard_native_abandon_publishes_discarded_held_product() {
    use crate::sim::production::{enqueue_by_type,cancel_production_for_owner,
        ProductionCancellation,ProductionCategory};
    use vera20k_wasm_ext::triggers::EVENT_FACTORY_PRODUCT_ABANDONED as KIND;
    let rules=crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBEUNIT\n[BuildingTypes]\n0=PROBEFACTORY\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=540\nStrength=300\nSpeed=4\nTechLevel=1\n\
         [PROBEFACTORY]\nOwner=Russians,Americans\nFactory=UnitType\nStrength=900\nFoundation=1x1\n",
    )).expect("shared factory rules");
    let mut sim=crate::sim::arena_fixture::rival_arena(&rules,0x15_001);
    sim.spawn_object("PROBEFACTORY","Russians",4,4,0,&rules).expect("own factory");
    sim.resolve_type_handles(&rules);
    let owner=sim.houses().order()[0];
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0,0,BotSeatPolicy::StandardPlayer));
    let source=ModuleSource::Bot(0);
    sim.install_ext_module(&rules,source,&wat::parse_str("(module)").unwrap()).expect("guest installs");
    sim.with_module_host(&rules,source,|host|{
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0),KIND,904)).unwrap().1,Status::Ok);
    });
    let mut effects=crate::sim::world::FrameEffects::empty();
    enqueue_by_type(&mut sim,&rules,"Russians","PROBEUNIT",&mut effects,false).expect("native queue");
    let raw=sim.production().factories().view(owner,ProductionCategory::Vehicle)
        .expect("shared factory").object.expect("held product").entity_id.expect("exact serial");
    assert!(sim.entities().contains(raw));
    assert_eq!(sim.module_triggers_mut().prepare_delivery(source),0);
    assert!(cancel_production_for_owner(&mut sim,&rules,"Russians",
        ProductionCancellation::Type{type_id:"PROBEUNIT".into(),naval:false},false,&mut effects));
    assert!(!sim.entities().contains(raw));
    let count=sim.module_triggers_mut().prepare_delivery(source);
    let records=sim.module_triggers_mut().take(source,count);
    assert_eq!(records.len(),1);
    assert_eq!((records[0].kind,records[0].subject,records[0].house),(KIND,raw as i64,house_ref(0)));
}

#[test]
fn standard_economic_events_are_own_house_exact_and_reject_illegal_payloads() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::{
        EVENT_PRODUCTION_CANCELLED as CANCEL, EVENT_SALE_REFUND as REFUND, EVENT_SOLD as SOLD,
    };
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let source = ModuleSource::Bot(0);
    scene
        .sim
        .install_ext_module(&scene.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    scene.sim.with_module_host(&scene.rules, source, |host| {
        for (kind, key) in [(CANCEL, 911), (SOLD, 912), (REFUND, 913)] {
            assert!(host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, kind));
            assert_eq!(
                host.trigger_create(&recording_trigger(house_ref(0), kind, key)).unwrap().1,
                Status::Ok
            );
            assert_eq!(
                host.trigger_create(&recording_trigger(house_ref(1), kind, key + 10)).unwrap().1,
                Status::Refused
            );
        }
    });
    let mut effects = crate::sim::world::FrameEffects::empty();
    for event in [
        // Own exact facts; foreign payload fields must be normalized away.
        ModuleEvent {
            house: Some(0), value: 125, value2: 40, id: 3,
            cell: Some((3, 4)), projectile: 7, weapon: 5,
            ..ModuleEvent::new(CANCEL, 501)
        },
        ModuleEvent {
            house: Some(0), value: 300, value2: 0, id: 4, cell: Some((3, 4)),
            ..ModuleEvent::new(SOLD, 502)
        },
        ModuleEvent {
            house: Some(0), value: 300, value2: 1, id: 4, projectile: 7,
            ..ModuleEvent::new(REFUND, 503)
        },
        // Foreign owner: never delivered to this seat.
        ModuleEvent { house: Some(1), value: 125, value2: 40, id: 3, ..ModuleEvent::new(CANCEL, 601) },
        ModuleEvent { house: Some(1), value: 300, value2: 0, id: 4, ..ModuleEvent::new(SOLD, 602) },
        ModuleEvent { house: Some(1), value: 300, value2: 0, id: 4, ..ModuleEvent::new(REFUND, 603) },
        // Illegal payloads: negative balance, unknown type, zero serial,
        // foreign other, out-of-i32 refund, bad reason, unknown type sale.
        ModuleEvent { house: Some(0), value: 125, value2: -1, id: 3, ..ModuleEvent::new(CANCEL, 604) },
        ModuleEvent { house: Some(0), value: 125, value2: 40, id: -1, ..ModuleEvent::new(CANCEL, 605) },
        ModuleEvent { house: Some(0), value: 125, value2: 40, id: 3, ..ModuleEvent::new(CANCEL, 0) },
        ModuleEvent { house: Some(0), value: 125, value2: 40, id: 3, other: 9, ..ModuleEvent::new(CANCEL, 607) },
        ModuleEvent { house: Some(0), value: 1i64 << 40, value2: 40, id: 3, ..ModuleEvent::new(CANCEL, 608) },
        ModuleEvent { house: Some(0), value: 300, value2: 2, id: 4, ..ModuleEvent::new(SOLD, 609) },
        ModuleEvent { house: Some(0), value: 300, value2: -1, id: 4, ..ModuleEvent::new(REFUND, 610) },
        ModuleEvent { house: Some(0), value: 300, value2: 0, id: -1, ..ModuleEvent::new(SOLD, 611) },
        ModuleEvent { house: Some(0), value: 300, value2: 0, id: 4, other: 2, ..ModuleEvent::new(REFUND, 612) },
    ] {
        scene.sim.raise_module_event(&scene.rules, &mut effects, event);
    }
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    let records = scene.sim.module_triggers_mut().take(source, count);
    assert_eq!(records.len(), 3, "{records:?}");
    let cancel = records.iter().find(|r| r.kind == CANCEL).expect("cancel");
    assert_eq!((cancel.subject, cancel.house, cancel.value, cancel.value2, cancel.id),
        (501, house_ref(0), 125, 40, 3));
    assert_eq!((cancel.other, cancel.cell, cancel.projectile, cancel.modifier), (0, 0, 0, 0));
    let sold = records.iter().find(|r| r.kind == SOLD).expect("sold");
    assert_eq!((sold.subject, sold.house, sold.value, sold.value2, sold.id, sold.other),
        (502, house_ref(0), 300, 0, 4, 0));
    let refund = records.iter().find(|r| r.kind == REFUND).expect("refund");
    assert_eq!((refund.subject, refund.house, refund.value, refund.value2, refund.id, refund.other),
        (503, house_ref(0), 300, 1, 4, 0));
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy
        .sim
        .install_ext_module(&legacy.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("legacy guest installs");
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        for (kind, key) in [(CANCEL, 921), (SOLD, 922), (REFUND, 923)] {
            assert!(!host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, kind));
            assert_eq!(
                host.trigger_create(&recording_trigger(house_ref(0), kind, key)).unwrap().1,
                Status::Unsupported
            );
        }
    });
}

#[test]
fn standard_native_cancel_emits_exact_refund_fact() {
    use crate::sim::production::{
        FactoryHolder, ProductionCancellation, ProductionCategory, cancel_production_for_owner,
        enqueue_by_type,
    };
    use vera20k_wasm_ext::triggers::{EVENT_FACTORY_PRODUCT_ABANDONED, EVENT_PRODUCTION_CANCELLED};
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBEUNIT\n[BuildingTypes]\n0=PROBEFACTORY\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=540\nStrength=300\nSpeed=4\nTechLevel=1\n\
         [PROBEFACTORY]\nOwner=Russians,Americans\nFactory=UnitType\nStrength=900\nFoundation=1x1\n",
    ))
    .expect("shared factory rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_002);
    sim.spawn_object("PROBEFACTORY", "Russians", 4, 4, 0, &rules).expect("own factory");
    sim.resolve_type_handles(&rules);
    let owner = sim.houses().order()[0];
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let source = ModuleSource::Bot(0);
    sim.install_ext_module(&rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    sim.with_module_host(&rules, source, |host| {
        assert_eq!(
            host.trigger_create(&recording_trigger(house_ref(0), EVENT_PRODUCTION_CANCELLED, 920))
                .unwrap().1, Status::Ok);
        assert_eq!(
            host.trigger_create(&recording_trigger(house_ref(0), EVENT_FACTORY_PRODUCT_ABANDONED, 921))
                .unwrap().1, Status::Ok);
    });
    let mut effects = crate::sim::world::FrameEffects::empty();
    enqueue_by_type(&mut sim, &rules, "Russians", "PROBEUNIT", &mut effects, false)
        .expect("native queue");
    let raw = sim
        .production()
        .factories()
        .view(owner, ProductionCategory::Vehicle)
        .expect("shared factory")
        .object.expect("held product").entity_id.expect("exact serial");
    crate::sim::credit_income::add_credits(sim.houses_mut_for_test(), owner, 10_000);
    for _ in 0..2000 {
        let progress = sim
            .production()
            .factories()
            .factory(FactoryHolder::House(owner, ProductionCategory::Vehicle))
            .is_some_and(|factory| factory.progress() > 0);
        if progress { break; }
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 67);
    }
    let (progress, balance) = {
        let factory = sim
            .production()
            .factories()
            .factory(FactoryHolder::House(owner, ProductionCategory::Vehicle))
            .expect("factory");
        (factory.progress(), factory.balance())
    };
    assert!(progress > 0 && balance < 540, "progress={progress} balance={balance}");
    let type_id = i32::try_from(rules.type_handle("PROBEUNIT").expect("type").0).expect("i32");
    let before = sim.houses()[&owner].economy().credits();
    let cancels = |sim: &mut crate::sim::world::Simulation, source: ModuleSource| {
        let count = sim.module_triggers_mut().prepare_delivery(source);
        sim.module_triggers_mut().take(source, count)
    };
    assert!(cancels(&mut sim, source).is_empty());
    assert!(cancel_production_for_owner(
        &mut sim, &rules, "Russians",
        ProductionCancellation::Type { type_id: "PROBEUNIT".into(), naval: false },
        false, &mut effects));
    let after = sim.houses()[&owner].economy().credits();
    let refund = after - before;
    assert!(refund > 0, "refund={refund}");
    assert!(!sim.entities().contains(raw));
    let records = cancels(&mut sim, source);
    assert_eq!(records.len(), 2, "{records:?}");
    let cancel = records.iter().find(|r| r.kind == EVENT_PRODUCTION_CANCELLED).expect("cancel");
    assert_eq!((cancel.subject, cancel.house, cancel.value, cancel.value2, cancel.id, cancel.other),
        (raw as i64, house_ref(0), i64::from(refund), i64::from(balance), type_id, 0));
    let abandoned = records.iter().find(|r| r.kind == EVENT_FACTORY_PRODUCT_ABANDONED).expect("abandon");
    assert_eq!((abandoned.subject, abandoned.house), (raw as i64, house_ref(0)));
    // A second cancel finds no active product: no refund and no event.
    assert!(!cancel_production_for_owner(
        &mut sim, &rules, "Russians",
        ProductionCancellation::Type { type_id: "PROBEUNIT".into(), naval: false },
        false, &mut effects));
    assert!(cancels(&mut sim, source).is_empty());
}

#[test]
fn standard_native_building_sale_emits_sold_and_exact_refund() {
    use vera20k_wasm_ext::triggers::{EVENT_SALE_REFUND, EVENT_SOLD};
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nRefundPercent=50%\n[Countries]\n0=Russians\n1=Americans\n\
         [BuildingTypes]\n0=SALEHOUSE\n\
         [SALEHOUSE]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nFoundation=1x1\n",
    ))
    .expect("sale rules");
    rules.set_buildup_control_for_test("SALEHOUSE", [0, 4, 1]);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_003);
    let building = sim.spawn_object("SALEHOUSE", "Russians", 5, 5, 0, &rules).expect("sale building");
    sim.resolve_type_handles(&rules);
    let owner = sim.houses().order()[0];
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let source = ModuleSource::Bot(0);
    sim.install_ext_module(&rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    sim.with_module_host(&rules, source, |host| {
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), EVENT_SOLD, 930)).unwrap().1, Status::Ok);
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), EVENT_SALE_REFUND, 931)).unwrap().1, Status::Ok);
    });
    let type_id = i32::try_from(rules.type_handle("SALEHOUSE").expect("type").0).expect("i32");
    let before = sim.houses()[&owner].economy().credits();
    assert!(crate::sim::production::sell_building_now_for_test(&mut sim, &rules, building));
    let after = sim.houses()[&owner].economy().credits();
    let refund = after - before;
    assert!(refund > 0, "refund={refund}");
    let count = sim.module_triggers_mut().prepare_delivery(source);
    let records = sim.module_triggers_mut().take(source, count);
    assert_eq!(records.len(), 2, "{records:?}");
    let sold = records.iter().find(|r| r.kind == EVENT_SOLD).expect("sold");
    assert_eq!((sold.subject, sold.house, sold.value, sold.value2, sold.id, sold.other),
        (building as i64, house_ref(0), i64::from(refund), 0, type_id, 0));
    let refund_event = records.iter().find(|r| r.kind == EVENT_SALE_REFUND).expect("refund");
    assert_eq!((refund_event.subject, refund_event.house, refund_event.value,
        refund_event.value2, refund_event.id, refund_event.other),
        (building as i64, house_ref(0), i64::from(refund), 0, type_id, 0));
}

#[test]
fn standard_repair_toggled_event_is_exact_own_switch_only() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::EVENT_REPAIR_TOGGLED as KIND;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n[BuildingTypes]\n0=REPAIRABLE\n\
         [REPAIRABLE]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nFoundation=1x1\n",
    ))
    .expect("repair rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_004);
    let building = sim
        .spawn_object("REPAIRABLE", "Russians", 5, 5, 0, &rules)
        .expect("own repairable building");
    sim.resolve_type_handles(&rules);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let source = ModuleSource::Bot(0);
    sim.install_ext_module(&rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    sim.with_module_host(&rules, source, |host| {
        assert!(host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, KIND));
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), KIND, 940)).unwrap().1, Status::Ok);
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(1), KIND, 941)).unwrap().1, Status::Refused);
    });
    let type_id = i32::try_from(rules.type_handle("REPAIRABLE").expect("type").0).expect("i32");
    let drain = |sim: &mut crate::sim::world::Simulation| {
        let count = sim.module_triggers_mut().prepare_delivery(source);
        sim.module_triggers_mut().take(source, count)
    };
    assert!(sim.apply_command(
        "Russians",
        &Command::ToggleRepair { entity_id: building },
        Some(&rules),
    ));
    assert!(sim.entities().get(building).expect("building").building.repairing.is_on());
    let records = drain(&mut sim);
    assert_eq!(records.len(), 1, "{records:?}");
    let record = &records[0];
    assert_eq!((record.kind, record.subject, record.house, record.value, record.value2,
        record.id, record.other),
        (KIND, building as i64, house_ref(0), 1, 0, type_id, 0));
    assert!(sim.apply_command(
        "Russians",
        &Command::ToggleRepair { entity_id: building },
        Some(&rules),
    ));
    assert!(!sim.entities().get(building).expect("building").building.repairing.is_on());
    let records = drain(&mut sim);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!((records[0].value, records[0].value2, records[0].subject), (0, 1, building as i64));
    // Illegal raw payloads and foreign houses are refused.
    let mut effects = crate::sim::world::FrameEffects::empty();
    for event in [
        ModuleEvent { house: Some(1), value: 1, value2: 0, id: type_id, ..ModuleEvent::new(KIND, building) },
        ModuleEvent { house: Some(0), value: 1, value2: 1, id: type_id, ..ModuleEvent::new(KIND, building) },
        ModuleEvent { house: Some(0), value: 2, value2: 0, id: type_id, ..ModuleEvent::new(KIND, building) },
        ModuleEvent { house: Some(0), value: 1, value2: 0, id: type_id, ..ModuleEvent::new(KIND, 0) },
        ModuleEvent { house: Some(0), value: 1, value2: 0, id: type_id, other: 6, ..ModuleEvent::new(KIND, building) },
        ModuleEvent { house: Some(0), value: 1, value2: 0, id: -1, ..ModuleEvent::new(KIND, building) },
    ] {
        sim.raise_module_event(&rules, &mut effects, event);
    }
    assert!(drain(&mut sim).is_empty());
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.install_ext_module(&legacy.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("legacy guest installs");
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, KIND));
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), KIND, 942)).unwrap().1, Status::Unsupported);
    });
}

#[test]
fn standard_repair_toggled_covers_automatic_start_stop_capture_and_no_change() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::EVENT_REPAIR_TOGGLED as KIND;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nRepairStep=10\nRepairRate=1\nRepairPercent=15%\n\
         [AI]\nCreditReserve=0\n[IQ]\nRepairSell=1\nSellBack=2\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [BuildingTypes]\n0=REPAIRABLE\n\
         [REPAIRABLE]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\n\
         Foundation=1x1\nClickRepairable=yes\nRepairable=yes\n",
    ))
    .expect("automatic repair rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_020);
    let building = sim
        .spawn_object("REPAIRABLE", "Russians", 5, 5, 0, &rules)
        .expect("own repairable building");
    let captured = sim
        .spawn_object("REPAIRABLE", "Americans", 8, 8, 0, &rules)
        .expect("future captured building");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    {
        let house = sim.houses_mut_for_test()
            .get_mut(&russians)
            .expect("Russian house");
        house.set_current_iq_for_test(2);
        house.economy_mut_for_test().set_credits_for_test(10_000);
    }
    {
        let entity = sim.entities_mut_for_test().get_mut(building).expect("building");
        entity.seldom.ai_sell_repair.set_ai_repairable_for_test(true);
    }
    sim.entities_mut_for_test()
        .health_mut_for_test(building)
        .expect("building health")
        .set_for_test(900);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let source = ModuleSource::Bot(0);
    sim.install_ext_module(&rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    sim.with_module_host(&rules, source, |host| {
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), KIND, 950)).unwrap().1, Status::Ok);
    });
    let type_id = i32::try_from(rules.type_handle("REPAIRABLE").expect("type").0).expect("i32");
    let drain = |sim: &mut crate::sim::world::Simulation| {
        let count = sim.module_triggers_mut().prepare_delivery(source);
        sim.module_triggers_mut().take(source, count)
    };
    let mut effects = crate::sim::world::FrameEffects::default();
    // Frame 1 is not a repair-step frame (period 45): only automatic start.
    sim.session_mut_for_test().set_binary_frame_for_test(1);
    sim.update_repair_and_power(&rules, building, None, &mut effects);
    assert!(sim.entities().get(building).expect("building").building.repairing.is_on());
    let records = drain(&mut sim);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        (records[0].kind, records[0].subject, records[0].house, records[0].value,
         records[0].value2, records[0].id, records[0].other),
        (KIND, building as i64, house_ref(0), 1, 0, type_id, 1)
    );
    // Already on and not due: no second start and no event.
    sim.update_repair_and_power(&rules, building, None, &mut effects);
    assert!(drain(&mut sim).is_empty());
    // Due step heals but does not reach Strength: byte stays on, no event.
    sim.session_mut_for_test().set_binary_frame_for_test(0);
    sim.update_repair_and_power(&rules, building, None, &mut effects);
    assert_eq!(
        sim.entities().hot_of(building).expect("hot").health().current(),
        910
    );
    assert!(sim.entities().get(building).expect("building").building.repairing.is_on());
    assert!(drain(&mut sim).is_empty());
    // The due step reaching Strength switches the byte off: automatic stop.
    sim.entities_mut_for_test()
        .health_mut_for_test(building)
        .expect("building health")
        .set_for_test(995);
    sim.update_repair_and_power(&rules, building, None, &mut effects);
    assert!(!sim.entities().get(building).expect("building").building.repairing.is_on());
    let records = drain(&mut sim);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        (records[0].subject, records[0].house, records[0].value, records[0].value2,
         records[0].id, records[0].other),
        (building as i64, house_ref(0), 0, 1, type_id, 1)
    );
    // Command toggles still raise exactly once through the same transition queue.
    assert!(sim.apply_command(
        "Russians",
        &Command::ToggleRepair { entity_id: building },
        Some(&rules),
    ));
    let records = drain(&mut sim);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!((records[0].value, records[0].value2, records[0].subject, records[0].other), (1, 0, building as i64, 0));
    assert!(sim.apply_command(
        "Russians",
        &Command::ToggleRepair { entity_id: building },
        Some(&rules),
    ));
    let records = drain(&mut sim);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!((records[0].value, records[0].value2, records[0].subject, records[0].other), (0, 1, building as i64, 0));
    // Capture (`ChangeOwner` stop) is a real 1->0 switch and raises after the
    // owner swap: the new owner (Russians, house 0) is the event house.
    sim.entities_mut_for_test()
        .get_mut(captured)
        .expect("captured building")
        .building
        .repairing
        .set_for_test(true);
    sim.change_owner_with_rules(captured, russians, &rules, None, &mut effects);
    assert!(!sim.entities().get(captured).expect("captured building").building.repairing.is_on());
    let records = drain(&mut sim);
    assert_eq!(records.len(), 1, "{records:?}");
    assert_eq!(
        (records[0].subject, records[0].house, records[0].value, records[0].value2,
         records[0].id, records[0].other),
        (captured as i64, house_ref(0), 0, 1, type_id, 3)
    );
}

#[test]
fn standard_grinder_refund_is_exact_own_quote_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nRefundPercent=50%\n[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBEUNIT\n1=SOYLENTUNIT\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=600\nStrength=300\nSpeed=4\n{drive}\
         [SOYLENTUNIT]\nOwner=Russians,Americans\nCost=900\nSoylent=275\nStrength=300\nSpeed=4\n{drive}\n",
    )))
    .expect("grinder quote rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_005);
    let own = sim.spawn_object("PROBEUNIT", "Russians", 4, 4, 0, &rules).expect("own unit");
    let soylent = sim
        .spawn_object("SOYLENTUNIT", "Russians", 6, 4, 0, &rules)
        .expect("own soylent unit");
    let visible = sim
        .spawn_object("PROBEUNIT", "Americans", 20, 4, 0, &rules)
        .expect("visible foreign unit");
    let hidden = sim
        .spawn_object("PROBEUNIT", "Americans", 20, 20, 0, &rules)
        .expect("hidden foreign unit");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 4);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let quote = |id| {
        crate::sim::production::techno_refund(
            sim.entities(), sim.interner(), sim.session(), sim.houses(), &rules, id,
        )
    };
    let own_expected = quote(own).expect("own quote");
    let soylent_expected = quote(soylent).expect("soylent quote");
    assert_eq!(soylent_expected, 275, "Soylent path, not RefundPercent");
    let prop = property_id("GrinderRefund").expect("GrinderRefund ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(
            host.get(own as i64, prop).unwrap(),
            (i64::from(own_expected), Status::Ok)
        );
        assert_eq!(
            host.get(soylent as i64, prop).unwrap(),
            (i64::from(soylent_expected), Status::Ok)
        );
        assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    // Compatibility modules do not see the standard-only property.
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(
            host.get(legacy_own as i64, prop).unwrap(),
            (0, Status::Unsupported)
        );
    });
}

#[test]
fn standard_repair_quote_cost_is_exact_own_building_quote_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nRepairStep=100\n[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBEUNIT\n[BuildingTypes]\n0=REPAIRABLE\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=600\nStrength=300\nSpeed=4\n\
         [REPAIRABLE]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nRepairable=yes\nFoundation=1x1\n",
    ))
    .expect("repair quote rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_006);
    let building = sim
        .spawn_object("REPAIRABLE", "Russians", 5, 5, 0, &rules)
        .expect("own building");
    let unit = sim
        .spawn_object("PROBEUNIT", "Russians", 4, 4, 0, &rules)
        .expect("own unit");
    let visible = sim
        .spawn_object("REPAIRABLE", "Americans", 20, 4, 0, &rules)
        .expect("visible foreign building");
    let hidden = sim
        .spawn_object("REPAIRABLE", "Americans", 20, 20, 0, &rules)
        .expect("hidden foreign building");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 4);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("RepairQuoteCost").expect("RepairQuoteCost ABI");
    // Full health own building has no possible new repair quote.
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(building as i64, prop).unwrap(), (0, Status::NotFound));
        assert_eq!(host.get(unit as i64, prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    // 500 missing health at RepairStep=100 is five steps of the native cost.
    sim.entities_mut_for_test()
        .health_mut_for_test(building)
        .unwrap()
        .set_for_test(500);
    let object = rules.object("REPAIRABLE").expect("building type");
    let step = rules.general.repair_step;
    assert_eq!(step, 100);
    let expected = ((1000 - 500 - 1) / step + 1)
        * crate::sim::production::repair_step_cost(&rules, object);
    assert!(expected > 0);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(building as i64, prop).unwrap(), (i64::from(expected), Status::Ok));
        assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_authority_facts_are_own_only_and_legal() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n[VehicleTypes]\n0=PROBEUNIT\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=600\nStrength=300\nSpeed=4\n{drive}\n",
    )))
    .expect("authority rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_007);
    let own = sim.spawn_object("PROBEUNIT", "Russians", 4, 4, 0, &rules).expect("own unit");
    let visible = sim
        .spawn_object("PROBEUNIT", "Americans", 20, 4, 0, &rules)
        .expect("visible foreign unit");
    let hidden = sim
        .spawn_object("PROBEUNIT", "Americans", 20, 20, 0, &rules)
        .expect("hidden foreign unit");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 4);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let team = property_id("TeamScriptMember").expect("TeamScriptMember ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, team));
        assert_eq!(host.get(own as i64, team).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible as i64, team).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, team).unwrap(), (0, Status::Gone));
    });
    // Compatibility modules do not see the standard-only authority fact.
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, team));
        assert_eq!(host.get(legacy_own as i64, team).unwrap(), (0, Status::Unsupported));
    });
}

/// Every machine of a network game runs the bots, and each holds only its own
/// player's selection and control groups. A seat that could read either would
/// act differently on each machine.
#[test]
fn no_module_reads_the_local_players_selection_or_control_groups() {
    let reserved = ["OwnSelected", "OwnControlGroup"].map(|name| property_id(name).expect(name));
    let read = |scene: &mut Arena, source: ModuleSource| {
        let objects = [scene.own, scene.visible_enemy];
        scene.sim.with_module_host(&scene.rules, source, |host| {
            reserved.map(|prop| {
                assert!(
                    !host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop),
                    "prop {prop}"
                );
                objects.map(|id| host.get(id as i64, prop).unwrap())
            })
        })
    };
    let select_and_group = |scene: &mut Arena| {
        for (id, group) in [(scene.own, 5), (scene.visible_enemy, 7)] {
            let entities = scene.sim.entities_mut_for_test();
            entities.set_selected_for_test(id, true);
            entities
                .get_mut(id)
                .unwrap()
                .assign_local_control_group(group);
        }
    };
    let unsupported = (0, Status::Unsupported);
    // Each seat owns one of the tanks. The first sees the second's; the
    // second does not see the first's.
    let mut standard = two_standard_arena();
    for _ in 0..2 {
        assert_eq!(
            read(&mut standard, ModuleSource::Bot(0)),
            [[unsupported, HIDDEN]; 2]
        );
        assert_eq!(
            read(&mut standard, ModuleSource::Bot(1)),
            [[(0, Status::Gone), unsupported]; 2],
        );
        select_and_group(&mut standard);
    }
    let mut open = arena(BotSeatPolicy::Compatibility);
    for _ in 0..2 {
        for source in [ModuleSource::Bot(0), ModuleSource::Map, ModuleSource::Mod] {
            assert_eq!(read(&mut open, source), [[unsupported; 2]; 2]);
        }
        select_and_group(&mut open);
    }
}

#[test]
fn standard_w02_economy_geometry_and_repack_facts_are_legal() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MCV\n\
         [BuildingTypes]\n0=SITE\n\
         [MCV]\nOwner=Russians,Americans\nCost=3000\nStrength=1000\nSpeed=4\n\
         [SITE]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nFoundation=1x1\nUndeploysInto=MCV\n",
    ))
    .expect("W02 facts rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_008);
    let own = sim.spawn_object("SITE", "Russians", 5, 5, 0, &rules).expect("own site");
    let visible = sim
        .spawn_object("SITE", "Americans", 20, 4, 0, &rules)
        .expect("visible foreign site");
    let hidden = sim
        .spawn_object("SITE", "Americans", 20, 20, 0, &rules)
        .expect("hidden foreign site");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 4);
    crate::sim::credit_income::add_credits(sim.houses_mut_for_test(), russians, 1234);
    let expected_earned = {
        let economy = sim.houses()[&russians].economy();
        economy.credits().wrapping_add(economy.spent_credits())
    };
    let expected_width = sim.fog().width();
    let expected_height = sim.fog().height();
    let expected_grid = sim.path_grid().is_some();
    let expected_playfield = sim.playfield_bounds().map(|bounds| {
        (u16::try_from(bounds.off_104).expect("width"), u16::try_from(bounds.off_108).expect("height"))
    });
    let expected_inside = crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (5, 5), sim.playfield_bounds(), sim.resolved_terrain());
    let expected_outside = crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (200, 200), sim.playfield_bounds(), sim.resolved_terrain());
    assert!(expected_inside && !expected_outside);
    let expected_repack = crate::sim::world::can_undeploy_building_runtime(
        sim.entities(), sim.interner(), sim.session(), sim.houses(), own, false, &rules);
    assert!(expected_repack);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let source = ModuleSource::Bot(0);
    sim.with_module_host(&rules, source, |host| {
        let earned = property_id("Earned").expect("Earned ABI");
        let in_playfield = property_id("InPlayfield").expect("InPlayfield ABI");
        let has_grid = property_id("HasGroundGrid").expect("HasGroundGrid ABI");
        let width = property_id("MapWidth").expect("MapWidth ABI");
        let height = property_id("MapHeight").expect("MapHeight ABI");
        let playfield_width = property_id("PlayfieldWidth").expect("PlayfieldWidth ABI");
        let playfield_height = property_id("PlayfieldHeight").expect("PlayfieldHeight ABI");
        let repack = property_id("CanRepackYard").expect("CanRepackYard ABI");
        for prop in [earned, in_playfield, has_grid, width, height, playfield_width, playfield_height, repack] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        assert_eq!(host.get(house_ref(0), earned).unwrap(), (i64::from(expected_earned), Status::Ok));
        assert_eq!(host.get(house_ref(1), earned).unwrap(), HIDDEN);
        assert_eq!(host.get(cell_ref(5, 5), in_playfield).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(200, 200), in_playfield).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, has_grid).unwrap(), (i64::from(expected_grid), Status::Ok));
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, width).unwrap(), (i64::from(expected_width), Status::Ok));
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, height).unwrap(), (i64::from(expected_height), Status::Ok));
        match expected_playfield {
            Some((w, h)) => {
                assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, playfield_width).unwrap(), (i64::from(w), Status::Ok));
                assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, playfield_height).unwrap(), (i64::from(h), Status::Ok));
            }
            None => {
                assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, playfield_width).unwrap().1, Status::Unsupported);
                assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, playfield_height).unwrap().1, Status::Unsupported);
            }
        }
        assert_eq!(host.get(own as i64, repack).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(visible as i64, repack).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, repack).unwrap(), (0, Status::Gone));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for name in [
            "Earned", "InPlayfield", "HasGroundGrid", "MapWidth", "MapHeight",
            "PlayfieldWidth", "PlayfieldHeight", "CanRepackYard",
        ] {
            let prop = property_id(name).expect(name);
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop), "{name}");
        }
        let repack = property_id("CanRepackYard").expect("CanRepackYard");
        assert_eq!(host.get(legacy_own as i64, repack).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_rules_version_facts_are_complete_only() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let source = ModuleSource::Bot(0);
    scene
        .sim
        .install_ext_module(&scene.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    let expected = scene.rules.simulation_config_hash();
    let complete = property_id("RulesComplete").expect("RulesComplete ABI");
    let digest = property_id("RulesDigest").expect("RulesDigest ABI");
    scene.sim.with_module_host(&scene.rules, source, |host| {
        for prop in [complete, digest] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, complete).unwrap(), (1, Status::Ok));
        assert!(host.read_batch.is_none(), "native direct host is not immutable");
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, digest).unwrap(), (expected as i64, Status::Ok));
    });
    let empty = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(""))
        .expect("empty rules parse");
    assert!(empty.object_list.is_empty());
    scene.sim.with_module_host(&empty, source, |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, complete));
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, complete).unwrap(), (0, Status::Ok));
        // A partial/empty ruleset never yields a Ready digest.
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, digest).unwrap(), (0, Status::Unsupported));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for name in ["RulesDigest", "RulesComplete"] {
            let prop = property_id(name).expect(name);
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop), "{name}");
            assert_ne!(host.get(REF_GLOBAL << REF_KIND_SHIFT, prop).unwrap().1, Status::Ok);
        }
    });
}

#[test]
fn standard_air_sortie_dock_is_own_only_and_dock_compatible() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [AircraftTypes]\n0=PLANE\n[BuildingTypes]\n0=PAD\n1=OTHERPAD\n\
         [PLANE]\nOwner=Russians,Americans\nStrength=200\nCost=1000\nSpeed=8\nDock=PAD\n\
         [PAD]\nOwner=Russians,Americans\nStrength=800\nCost=800\nFoundation=1x1\n\
         [OTHERPAD]\nOwner=Russians,Americans\nStrength=800\nCost=800\nFoundation=1x1\n",
    ))
    .expect("air sortie rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_009);
    let plane = sim.spawn_object("PLANE", "Russians", 4, 4, 0, &rules).expect("own plane");
    let pad = sim.spawn_object("PAD", "Russians", 8, 8, 0, &rules).expect("own pad");
    let other = sim.spawn_object("OTHERPAD", "Russians", 5, 5, 0, &rules).expect("other pad");
    let visible = sim.spawn_object("PLANE", "Americans", 20, 4, 0, &rules).expect("visible foreign plane");
    let hidden = sim.spawn_object("PLANE", "Americans", 20, 20, 0, &rules).expect("hidden foreign plane");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 4);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("AirSortieDock").expect("AirSortieDock ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // The nearer OTHERPAD is not in Dock=PAD; the compatible own PAD wins.
        assert_eq!(host.get(plane as i64, prop).unwrap(), (pad as i64, Status::Ok));
        assert_eq!(host.get(other as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
    });
}

#[test]
fn standard_parasite_and_tank_bunker_facts_are_own_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBEUNIT\n[BuildingTypes]\n0=PAD\n\
         [PROBEUNIT]\nOwner=Russians,Americans\nCost=600\nStrength=300\nSpeed=4\n\
         [PAD]\nOwner=Russians,Americans\nStrength=800\nCost=800\nFoundation=1x1\n",
    ))
    .expect("parasite/bunker rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_00a);
    let unit = sim.spawn_object("PROBEUNIT", "Russians", 4, 4, 0, &rules).expect("own unit");
    let unit2 = sim.spawn_object("PROBEUNIT", "Russians", 6, 4, 0, &rules).expect("own unit 2");
    let pad = sim.spawn_object("PAD", "Russians", 8, 8, 0, &rules).expect("own pad");
    let visible = sim
        .spawn_object("PROBEUNIT", "Americans", 20, 4, 0, &rules)
        .expect("visible foreign unit");
    let hidden = sim
        .spawn_object("PROBEUNIT", "Americans", 20, 20, 0, &rules)
        .expect("hidden foreign unit");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 4);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    sim.install_bunker_link_for_test(pad, unit, &rules);
    sim.entities_mut_for_test()
        .parasite_mut(unit)
        .unwrap()
        .set_eater_for_test(Some(999_999));
    let parasite = property_id("HasParasite").expect("HasParasite ABI");
    let tank_bunker = property_id("TankBunker").expect("TankBunker ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [parasite, tank_bunker] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        assert_eq!(host.get(unit as i64, parasite).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(unit2 as i64, parasite).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(unit as i64, tank_bunker).unwrap(), (pad as i64, Status::Ok));
        assert_eq!(host.get(pad as i64, tank_bunker).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(unit2 as i64, tank_bunker).unwrap(), (0, Status::Ok));
        for prop in [parasite, tank_bunker] {
            assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN, "prop {prop}");
            assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone), "prop {prop}");
        }
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [parasite, tank_bunker] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_public_superweapon_warning_projection_is_visible_cell_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nLightningCellSpread=10\nLightningWarhead=AP\nDominatorWarhead=AP\nDominatorCaptureRange=2\n\
         [Countries]\n0=Russians\n1=Americans\n[Warheads]\n0=AP\n\
         [AP]\nCellSpread=2\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("strike warning rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_00b);
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let americans = sim.interner().get("Americans").expect("Americans");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 6, 6);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 5, 5);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let kind = property_id("StrikeKind").expect("StrikeKind ABI");
    let radius = property_id("StrikeRadius").expect("StrikeRadius ABI");
    let spread = |name: &str| {
        rules.warhead(name).map_or(0, |w| w.cell_spread_f64.ceil().clamp(0.0, 64.0) as i32)
    };
    let lightning_radius = (rules.general.lightning_cell_spread / 2).clamp(0, 64)
        + spread(&rules.general.lightning_warhead) + 2;
    let dominator_radius = spread(&rules.general.dominator_warhead)
        .max(rules.general.dominator_capture_range.clamp(0, 64)) + 1;
    assert_eq!((lightning_radius, dominator_radius), (9, 3));
    // Active hostile lightning storm over a currently visible cell.
    *sim.lightning_storm_mut_for_test() = crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
        americans, (6, 6));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, kind));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, radius));
        assert_eq!(host.get(cell_ref(6, 6), kind).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(cell_ref(6, 6), radius).unwrap(), (i64::from(lightning_radius), Status::Ok));
        assert_eq!(host.get(cell_ref(5, 5), kind).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(5, 5), radius).unwrap(), (0, Status::Ok));
    });
    // Same-house storm is friendly, not hostile danger.
    *sim.lightning_storm_mut_for_test() = crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
        russians, (6, 6));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), kind).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(6, 6), radius).unwrap(), (0, Status::Ok));
    });
    // Fogged target cell: never expose the warning through fog.
    *sim.lightning_storm_mut_for_test() = crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
        americans, (10, 10));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(10, 10), kind).unwrap(), HIDDEN);
        assert_eq!(host.get(cell_ref(10, 10), radius).unwrap(), HIDDEN);
    });
    // Announced Dominator only before impact (Started/Rising), visible only.
    *sim.lightning_storm_mut_for_test() = Default::default();
    *sim.psychic_dominator_mut_for_test() = crate::sim::superweapon::psychic_dominator::PsychicDominatorState::for_test(
        1, (6, 6), Some(americans), Some(1));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), kind).unwrap(), (4, Status::Ok));
        assert_eq!(host.get(cell_ref(6, 6), radius).unwrap(), (i64::from(dominator_radius), Status::Ok));
    });
    *sim.psychic_dominator_mut_for_test() = crate::sim::superweapon::psychic_dominator::PsychicDominatorState::for_test(
        3, (6, 6), Some(americans), Some(1));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), kind).unwrap(), (0, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [kind, radius] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
    });
}

#[test]
fn standard_own_sellable_and_broad_weapon_ranges_are_legal() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Warheads]\n0=AP\n1=MC\n[Weapons]\n0=Cannon\n1=MindGun\n\
         [Projectiles]\n0=Shell\n[Shell]\nInviso=yes\nAG=yes\nAA=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [MC]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Cannon]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [MindGun]\nDamage=1\nROF=30\nRange=3\nWarhead=MC\nProjectile=Shell\n\
         [VehicleTypes]\n0=GUNIT\n1=MGUNIT\n[BuildingTypes]\n0=SELLABLE\n1=NOBUILDUP\n\
         [GUNIT]\nOwner=Russians,Americans\nStrength=300\nCost=600\nSpeed=4\nPrimary=Cannon\n{drive}\
         [MGUNIT]\nOwner=Russians,Americans\nStrength=300\nCost=600\nSpeed=4\nPrimary=MindGun\n{drive}\
         [SELLABLE]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nFoundation=1x1\n\
         [NOBUILDUP]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nFoundation=1x1\n",
    )))
    .expect("sell/range rules");
    rules.set_buildup_control_for_test("SELLABLE", [0, 4, 1]);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_00c);
    let sellable = sim.spawn_object("SELLABLE", "Russians", 5, 5, 0, &rules).expect("own sellable");
    let stubborn = sim.spawn_object("NOBUILDUP", "Russians", 7, 5, 0, &rules).expect("own unsellable");
    let gun = sim.spawn_object("GUNIT", "Russians", 4, 4, 0, &rules).expect("own gun");
    let mc = sim.spawn_object("MGUNIT", "Russians", 6, 4, 0, &rules).expect("own mc");
    let visible = sim.spawn_object("GUNIT", "Americans", 22, 4, 0, &rules).expect("visible foreign gun");
    let hidden = sim.spawn_object("GUNIT", "Americans", 20, 20, 0, &rules).expect("hidden foreign gun");
    let visible_house = sim.spawn_object("SELLABLE", "Americans", 22, 8, 0, &rules).expect("visible foreign building");
    let hidden_house = sim.spawn_object("SELLABLE", "Americans", 23, 23, 0, &rules).expect("hidden foreign building");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 22, 4);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 22, 8);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let sell_prop = property_id("OwnSellable").expect("OwnSellable ABI");
    let range_prop = property_id("ObservedWeaponRange").expect("ObservedWeaponRange ABI");
    let mc_prop = property_id("ObservedMindControlRange").expect("ObservedMindControlRange ABI");
    let cells = |name: &str| {
        let w = rules.weapon(name).expect(name);
        i64::from(w.range_leptons.max(0).saturating_add(255) / 256)
    };
    let (cannon, mind) = (cells("Cannon"), cells("MindGun"));
    assert!(cannon > 0 && mind > 0);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [sell_prop, range_prop, mc_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        assert_eq!(host.get(sellable as i64, sell_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(stubborn as i64, sell_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(gun as i64, sell_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible_house as i64, sell_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden_house as i64, sell_prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(gun as i64, range_prop).unwrap(), (cannon, Status::Ok));
        assert_eq!(host.get(gun as i64, mc_prop).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(mc as i64, range_prop).unwrap(), (mind, Status::Ok));
        assert_eq!(host.get(mc as i64, mc_prop).unwrap(), (mind, Status::Ok));
        // Critic F1: 352/353 are own-only; a merely visible enemy gunner
        // unit never exposes selected/static weapon or mind-control reach.
        assert_eq!(host.get(visible as i64, range_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(visible as i64, mc_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, range_prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(hidden as i64, mc_prop).unwrap(), (0, Status::Gone));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [sell_prop, range_prop, mc_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_foreign_garrison_gunner_and_armed_upgrade_ranges_stay_hidden() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Warheads]\n0=AP\n1=MC\n[Weapons]\n0=Cannon\n1=OccupyGun\n2=MindGun\n\
         [Projectiles]\n0=Shell\n[Shell]\nInviso=yes\nAG=yes\nAA=no\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [MC]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Cannon]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [OccupyGun]\nDamage=20\nROF=30\nRange=4\nWarhead=AP\nProjectile=Shell\n\
         [MindGun]\nDamage=1\nROF=30\nRange=3\nWarhead=MC\nProjectile=Shell\n\
         [VehicleTypes]\n0=IFV\n1=MGUNIT\n\
         [IFV]\nOwner=Russians,Americans\nStrength=300\nCost=600\nSpeed=4\nGunner=yes\nPrimary=Cannon\n{drive}\
         [MGUNIT]\nOwner=Russians,Americans\nStrength=300\nCost=600\nSpeed=4\nPrimary=MindGun\n{drive}\
         [BuildingTypes]\n0=GARR\n1=ARMEDHOST\n2=ARMEDUP\n\
         [GARR]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=5\nPrimary=OccupyGun\n\
         [ARMEDHOST]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nUpgrades=3\nPrimary=Cannon\n\
         [ARMEDUP]\nOwner=Russians,Americans\nStrength=100\nFoundation=1x1\nPrimary=MindGun\nPowersUpBuilding=ARMEDHOST\n",
    )))
    .expect("foreign weapon source rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_00d);
    let garrison = sim.spawn_object("GARR", "Americans", 22, 4, 0, &rules).expect("foreign garrison");
    let gunner = sim.spawn_object("IFV", "Americans", 22, 6, 0, &rules).expect("foreign gunner");
    let armed = sim.spawn_object("ARMEDHOST", "Americans", 22, 10, 0, &rules).expect("foreign armed building");
    let mind_occupant = sim.spawn_object("MGUNIT", "Americans", 22, 8, 0, &rules).expect("mind-control occupant");
    let hidden = sim.spawn_object("IFV", "Americans", 20, 20, 0, &rules).expect("hidden foreign gunner");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(22, 4), (22, 6), (22, 10)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    let upgrade = sim.interner_mut_for_test().intern("ARMEDUP");
    sim.entities_mut_for_test()
        .get_mut(armed)
        .expect("armed host")
        .set_building_upgrades_for_test(1, [Some(upgrade), None, None]);
    {
        let row = sim.entities_mut_for_test().hot_slot_mut_for_test(garrison).expect("garrison row").0;
        row.passenger_role_mut_for_test().occupants_mut().add_for_test(mind_occupant);
    }
    {
        let row = sim.entities_mut_for_test().hot_slot_mut_for_test(gunner).expect("gunner row").0;
        row.passenger_role_mut_for_test().occupants_mut().add_for_test(mind_occupant);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let range = property_id("ObservedWeaponRange").expect("ObservedWeaponRange");
    let control = property_id("ObservedMindControlRange").expect("ObservedMindControlRange");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [range, control] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            // Even a visible enemy garrison/IFV holding a mind-control
            // occupant and a visible enemy building with an armed upgrade
            // answer the own-only refusal: never their occupant/upgrade
            // firing range or a non--1 mind-control reach.
            assert_eq!(host.get(garrison as i64, prop).unwrap(), HIDDEN);
            assert_eq!(host.get(gunner as i64, prop).unwrap(), HIDDEN);
            assert_eq!(host.get(armed as i64, prop).unwrap(), HIDDEN);
            assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
        }
    });
}

#[test]
fn standard_public_strike_building_damage_is_center_hit_and_visible_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nLightningCellSpread=10\nLightningDamage=100\nLightningWarhead=LWH\n\
         DominatorDamage=70\nDominatorWarhead=DWH\nDominatorCaptureRange=2\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [Warheads]\n0=AP\n1=NUKE\n2=LWH\n3=DWH\n\
         [AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [NUKE]\nCellSpread=2\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [LWH]\nCellSpread=2\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [DWH]\nCellSpread=1\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Weapons]\n0=NukePayload\n1=Cannon\n\
         [NukePayload]\nDamage=300\nROF=50\nRange=10\nWarhead=NUKE\nProjectile=Shell\n\
         [Cannon]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [Projectiles]\n0=Shell\n[Shell]\nInviso=yes\nAG=yes\nAA=no\n\
         [BuildingTypes]\n0=TARG\n1=UPG\n\
         [TARG]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nFoundation=1x1\n\
         [UPG]\nOwner=Russians,Americans\nStrength=200\nCost=200\nFoundation=1x1\nPrimary=Cannon\n",
    ))
    .expect("strike damage rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_00e);
    let own = sim.spawn_object("TARG", "Russians", 5, 5, 0, &rules).expect("own target");
    let own_center = sim.spawn_object("TARG", "Russians", 6, 6, 0, &rules).expect("own warned target");
    let foreign = sim.spawn_object("TARG", "Americans", 7, 7, 0, &rules).expect("visible foreign target");
    let foreign_armed = sim.spawn_object("TARG", "Americans", 8, 8, 0, &rules).expect("upgraded foreign target");
    let shielded = sim.spawn_object("TARG", "Americans", 9, 9, 0, &rules).expect("invulnerable foreign target");
    let hidden = sim.spawn_object("TARG", "Americans", 10, 10, 0, &rules).expect("hidden target");
    sim.resolve_type_handles(&rules);
    let americans = sim.interner().get("Americans").expect("Americans");
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(5, 5), (6, 6), (7, 7), (8, 8), (9, 9)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    // A visible enemy armed upgrade and invulnerability must not change any
    // observable strike-damage response (N6: foreign is refused first).
    let upgrade = sim.interner_mut_for_test().intern("UPG");
    sim.entities_mut_for_test()
        .get_mut(foreign_armed)
        .expect("upgraded target")
        .set_building_upgrades_for_test(1, [Some(upgrade), None, None]);
    let frame = sim.session().binary_frame() as i32;
    sim.entities_mut_for_test()
        .set_invulnerability(shielded, Some(
            crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
                crate::sim::timer::CdTimer::started(frame, 1000),
                crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
            ),
        ));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let nuclear = property_id("StrikeNuclearDamage").expect("StrikeNuclearDamage ABI");
    let lightning = property_id("StrikeLightningDamage").expect("StrikeLightningDamage ABI");
    let dominator = property_id("StrikeDominatorDamage").expect("StrikeDominatorDamage ABI");
    let forecast = property_id("StrikeSaleForecast").expect("StrikeSaleForecast ABI");
    let expected_lightning = stock_strike_damage(
        &sim, &rules, own_center, rules.general.lightning_damage, &rules.general.lightning_warhead,
    )
    .expect("stock lightning receiver");
    assert!(expected_lightning > 0);
    *sim.lightning_storm_mut_for_test() = crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
        americans, (6, 6));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [nuclear, lightning, dominator, forecast] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        // Own building at the warned centre gets the exact stock estimate;
        // other kinds are no-warning (-1) on this own cell.
        assert_eq!(host.get(own_center as i64, lightning).unwrap(), (i64::from(expected_lightning), Status::Ok));
        assert_eq!(host.get(own_center as i64, nuclear).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(own_center as i64, dominator).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(own as i64, lightning).unwrap(), (-1, Status::Ok));
        // N6/AUTH-05: 354..356 and 357 are own-only. Every visible enemy
        // building (plain, armed-upgrade, or invulnerable) answers HIDDEN
        // before any invulnerability/receiver/modifier read; unseen Gone.
        for building_id in [foreign, foreign_armed, shielded] {
            for prop in [nuclear, lightning, dominator, forecast] {
                assert_eq!(host.get(building_id as i64, prop).unwrap(), HIDDEN, "foreign {building_id} prop {prop}");
            }
        }
        for prop in [nuclear, lightning, dominator, forecast] {
            assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone), "hidden prop {prop}");
        }
        // Provisional 357 is reserved, not a guest strategic oracle.
        assert_eq!(host.get(own_center as i64, forecast).unwrap(), (0, Status::Unsupported));
    });
    // A visible enemy building under its own hostile strike with an armed
    // upgrade: the public warning cell still reports StrikeKind=2, but the
    // enemy damage property must stay HIDDEN (never 0 or an upgrade-dependent
    // damage difference).
    *sim.lightning_storm_mut_for_test() = crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
        americans, (8, 8));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(8, 8), property_id("StrikeKind").unwrap()).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(foreign_armed as i64, lightning).unwrap(), HIDDEN);
        assert_eq!(host.get(foreign_armed as i64, nuclear).unwrap(), HIDDEN);
        assert_eq!(host.get(foreign_armed as i64, dominator).unwrap(), HIDDEN);
        assert_eq!(host.get(foreign_armed as i64, forecast).unwrap(), HIDDEN);
    });
    // A visible invulnerable enemy under the same hostile strike answers
    // HIDDEN, not 0: invulnerability state never crosses the seat boundary.
    *sim.lightning_storm_mut_for_test() = crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
        americans, (9, 9));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(9, 9), property_id("StrikeKind").unwrap()).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(shielded as i64, lightning).unwrap(), HIDDEN);
    });
    // Own building at another warned centre gets its exact stock estimate;
    // the visible foreign building stays HIDDEN even with no warning on it.
    let expected_own = stock_strike_damage(
        &sim, &rules, own, rules.general.lightning_damage, &rules.general.lightning_warhead,
    )
    .expect("stock own receiver");
    *sim.lightning_storm_mut_for_test() = crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
        americans, (5, 5));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, lightning).unwrap(), (i64::from(expected_own), Status::Ok));
        assert_eq!(host.get(own as i64, dominator).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(foreign as i64, lightning).unwrap(), HIDDEN);
        assert_eq!(host.get(foreign as i64, forecast).unwrap(), HIDDEN);
        assert_eq!(host.get(own as i64, forecast).unwrap(), (0, Status::Unsupported));
    });
    // Announced stock Dominator on an OWN building: only the Dominator
    // estimate appears; every visible enemy building stays HIDDEN.
    *sim.lightning_storm_mut_for_test() = Default::default();
    *sim.psychic_dominator_mut_for_test() = crate::sim::superweapon::psychic_dominator::PsychicDominatorState::for_test(
        1, (6, 6), Some(americans), Some(1));
    let expected_dominator = stock_strike_damage(
        &sim, &rules, own_center, rules.general.dominator_damage, &rules.general.dominator_warhead,
    )
    .expect("stock dominator receiver");
    assert!(expected_dominator > 0);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own_center as i64, dominator).unwrap(), (i64::from(expected_dominator), Status::Ok));
        assert_eq!(host.get(own_center as i64, lightning).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(own_center as i64, nuclear).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(foreign as i64, dominator).unwrap(), HIDDEN);
        assert_eq!(host.get(foreign as i64, forecast).unwrap(), HIDDEN);
    });
    let mut unknown_rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nLightningCellSpread=10\nLightningDamage=100\nLightningWarhead=NOPE\n\
         [Countries]\n0=Russians\n1=Americans\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [BuildingTypes]\n0=TARG\n\
         [TARG]\nOwner=Russians,Americans\nStrength=1000\nCost=1000\nFoundation=1x1\n",
    ))
    .expect("unknown payload rules");
    // A General warhead reference is allocation-driven in the projected rules
    // registry, so NOPE above would become a registered default warhead. Force
    // a genuinely unregistered name to exercise the Unknown payload path.
    unknown_rules.general.lightning_warhead = "UNREGISTERED_STRIKE_WARHEAD".to_owned();
    let mut unsupported = crate::sim::arena_fixture::rival_arena(&unknown_rules, 0x15_00f);
    let target = unsupported
        .spawn_object("TARG", "Russians", 6, 6, 0, &unknown_rules)
        .expect("unsupported target");
    unsupported.resolve_type_handles(&unknown_rules);
    let unknown_russians = unsupported.interner().get("Russians").expect("Russians");
    let unknown_americans = unsupported.interner().get("Americans").expect("Americans");
    unsupported
        .fog_mut_for_test()
        .mark_visible_for_owner(unknown_russians, 6, 6);
    assert!(unsupported.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    *unsupported.lightning_storm_mut_for_test() =
        crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(
            unknown_americans, (6, 6));
    unsupported.with_module_host(&unknown_rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(target as i64, lightning).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(target as i64, forecast).unwrap(), (0, Status::Unsupported));
    });
    // Compatibility modules cannot see the standard-only estimates.
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [nuclear, lightning, dominator, forecast] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_visible_enemy_spyable_building_is_a_queryable_public_target() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [BuildingTypes]\n0=SPYHOST\n1=NOSPY\n\
         [SPYHOST]\nOwner=Russians,Americans\nStrength=800\nCost=800\nFoundation=1x1\nSpyable=yes\n\
         [NOSPY]\nOwner=Russians,Americans\nStrength=800\nCost=800\nFoundation=1x1\n",
    ))
    .expect("spyable rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_010);
    let own = sim.spawn_object("SPYHOST", "Russians", 5, 5, 0, &rules).expect("own spyable");
    let visible = sim.spawn_object("SPYHOST", "Americans", 6, 6, 0, &rules).expect("visible spyable");
    let non_spy = sim.spawn_object("NOSPY", "Americans", 7, 7, 0, &rules).expect("visible non-spyable");
    let hidden = sim.spawn_object("SPYHOST", "Americans", 10, 10, 0, &rules).expect("hidden spyable");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 6, 6);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 7, 7);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let spyable = property_id("Spyable").expect("Spyable ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, spyable));
        // Own and non-Spyable buildings answer 0; an unseen enemy building is
        // Gone; only a currently visible hostile Spyable= building answers 1.
        assert_eq!(host.get(own as i64, spyable).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible as i64, spyable).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(non_spy as i64, spyable).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden as i64, spyable).unwrap(), (0, Status::Gone));
        // The append-only filter works through the standard seat query: the
        // legal spy-target list contains only the visible hostile Spyable=.
        let query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(spyable),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert!(ids.contains(&(visible as i64)));
        assert!(!ids.contains(&(own as i64)));
        assert!(!ids.contains(&(non_spy as i64)));
        assert!(!ids.contains(&(hidden as i64)));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, spyable));
        assert_eq!(host.get(legacy_own as i64, spyable).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_liberation_target_is_visible_victim_and_controller_only() {
    use crate::sim::capture_manager::CaptureManagerState;
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n[VehicleTypes]\n0=MTNK\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nCost=600\nSpeed=4\n{drive}\n",
    )))
    .expect("liberation rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_023);
    let victim = sim.spawn_object("MTNK", "Americans", 6, 6, 0, &rules).expect("visible victim");
    let controller = sim.spawn_object("MTNK", "Americans", 7, 7, 0, &rules).expect("visible controller");
    let hidden_controller = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("hidden controller");
    let hidden_victim = sim.spawn_object("MTNK", "Americans", 20, 21, 0, &rules).expect("visible victim hidden controller");
    let foreign_origin = sim.spawn_object("MTNK", "Americans", 11, 11, 0, &rules).expect("foreign origin victim");
    let foreign_controller = sim.spawn_object("MTNK", "Americans", 10, 10, 0, &rules).expect("foreign origin controller");
    let own = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("own unit");
    let hidden = sim.spawn_object("MTNK", "Americans", 25, 25, 0, &rules).expect("hidden victim");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let americans = sim.interner().get("Americans").expect("Americans");
    for (x, y) in [(6, 6), (7, 7), (20, 21), (10, 10), (11, 11)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    let link = |sim: &mut crate::sim::world::Simulation, controller_id: u64, victim_id: u64, original: crate::sim::intern::InternedId| {
        let manager = CaptureManagerState::with_nodes_for_test(&[(victim_id, original)]);
        sim.entities_mut_for_test()
            .get_mut(controller_id)
            .expect("controller")
            .install_capture_manager(Box::new(manager));
        sim.entities_mut_for_test()
            .get_mut(victim_id)
            .expect("victim")
            .seldom
            .mind_control
            .set_controller_for_test(Some(controller_id));
    };
    link(&mut sim, controller, victim, russians);
    link(&mut sim, hidden_controller, hidden_victim, russians);
    link(&mut sim, foreign_controller, foreign_origin, americans);
    sim.entities_mut_for_test()
        .get_mut(own)
        .expect("own")
        .seldom
        .mind_control
        .set_controller_for_test(Some(controller));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("LiberationTarget").expect("LiberationTarget ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // Both the visible hostile victim and its visible hostile controller
        // must be in current sight and the victim originally belonged to us.
        assert_eq!(host.get(victim as i64, prop).unwrap(), (controller as i64, Status::Ok));
        assert_eq!(host.get(foreign_origin as i64, prop).unwrap(), (0, Status::Ok));
        // Victim visible but its controller hidden: never reveal controller.
        assert_eq!(host.get(hidden_victim as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_repair_bay_available_is_own_actor_existential_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=BAY\n1=NOBAY\n\
         [BAY]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nUnitRepair=yes\n\
         [NOBAY]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\n",
    )))
    .expect("repair bay rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_030);
    let actor = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("own actor");
    let other = sim.spawn_object("MTNK", "Russians", 5, 5, 0, &rules).expect("other own actor");
    let bay = sim.spawn_object("BAY", "Russians", 10, 10, 0, &rules).expect("own repair bay");
    let _non_bay = sim.spawn_object("NOBAY", "Russians", 13, 10, 0, &rules).expect("non-bay");
    let foreign = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("visible foreign");
    let hidden = sim.spawn_object("MTNK", "Americans", 20, 21, 0, &rules).expect("hidden foreign");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("RepairBayAvailable").expect("RepairBayAvailable ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // Free bay serves either own actor; foreign actor HIDDEN/unseen Gone.
        assert_eq!(host.get(actor as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(other as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(foreign as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    // Bay slot 0 assigned to `other`: only that actor is admitted; `actor` is not.
    let _ = sim
        .entities_mut_for_test()
        .get_mut(bay)
        .expect("bay")
        .seldom
        .radio_contacts
        .insert(other);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(actor as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(other as i64, prop).unwrap(), (1, Status::Ok));
    });
    let _ = sim
        .entities_mut_for_test()
        .get_mut(bay)
        .expect("bay")
        .seldom
        .radio_contacts
        .remove(other);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(actor as i64, prop).unwrap(), (1, Status::Ok));
    });
    // A non-UnitRepair structure alone never makes a bay available.
    let mut no_bay = crate::sim::arena_fixture::rival_arena(&rules, 0x15_031);
    let solo = no_bay.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("solo actor");
    no_bay.spawn_object("NOBAY", "Russians", 10, 10, 0, &rules).expect("non-bay");
    no_bay.resolve_type_handles(&rules);
    assert!(no_bay.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    no_bay.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(solo as i64, prop).unwrap(), (0, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_undeploy_origin_is_own_native_foundation_origin_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let ini = clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MCV\n[MCV]\nOwner=Russians,Americans\nStrength=1000\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=BIGSITE\n1=SMALLSITE\n2=PLAIN\n\
         [BIGSITE]\nOwner=Russians,Americans\nStrength=1000\nUndeploysInto=MCV\n\
         [SMALLSITE]\nOwner=Russians,Americans\nStrength=1000\nUndeploysInto=MCV\n\
         [PLAIN]\nOwner=Russians,Americans\nStrength=1000\n",
    ));
    let art = crate::rules::ini_parser::IniFile::from_str(
        "[BIGSITE]\nFoundation=3x3\n[SMALLSITE]\nFoundation=2x2\n[PLAIN]\nFoundation=1x1\n",
    );
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&ini, &art)
        .expect("undeploy origin rules");
    assert_eq!(rules.object("BIGSITE").unwrap().foundation.dimensions(), (3, 3));
    assert_eq!(rules.object("SMALLSITE").unwrap().foundation.dimensions(), (2, 2));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_032);
    let big = sim.spawn_object("BIGSITE", "Russians", 5, 5, 0, &rules).expect("big site");
    let small = sim.spawn_object("SMALLSITE", "Russians", 9, 9, 0, &rules).expect("small site");
    let plain = sim.spawn_object("PLAIN", "Russians", 12, 12, 0, &rules).expect("plain");
    let foreign = sim.spawn_object("BIGSITE", "Americans", 20, 20, 0, &rules).expect("visible foreign");
    let hidden = sim.spawn_object("BIGSITE", "Americans", 20, 26, 0, &rules).expect("hidden foreign");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("UndeployOrigin").expect("UndeployOrigin ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // Foundation >2 in either axis shifts the origin by +1,+1; 2x2/1x1
        // keep the building cell; non-UndeploysInto types answer 0.
        assert_eq!(host.get(big as i64, prop).unwrap(), (cell_ref(6, 6), Status::Ok));
        assert_eq!(host.get(small as i64, prop).unwrap(), (cell_ref(9, 9), Status::Ok));
        assert_eq!(host.get(plain as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(foreign as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_visible_crate_is_current_visible_live_overlay_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [OverlayTypes]\n0=WOOD\n[WOOD]\nCrate=yes\n",
    ))
    .expect("crate rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_033);
    let russians = sim.interner().get("Russians").expect("Russians");
    let crate_overlay = rules.overlay_registry().id_for_name("WOOD").expect("crate overlay");
    sim.overlay_cell_mut_for_test(6, 6).overlay_id = Some(crate_overlay);
    sim.overlay_cell_mut_for_test(10, 10).overlay_id = Some(crate_overlay);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 6, 6);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 7, 7);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("VisibleCrate").expect("VisibleCrate ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // Visible crate overlay = 1; visible empty cell = 0; a crate behind
        // fog is HIDDEN, never a remembered/zero answer.
        assert_eq!(host.get(cell_ref(6, 6), prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(7, 7), prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), prop).unwrap(), HIDDEN);
        assert_eq!(host.get(cell_ref(10, 11), prop).unwrap(), HIDDEN);
    });
    // Removing the live overlay makes the visible cell empty on the next read.
    sim.overlay_cell_mut_for_test(6, 6).overlay_id = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), prop).unwrap(), (0, Status::Ok));
    });
    // Compatibility modules cannot see the standard-only crate property.
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_russians = legacy.sim.interner().get("Russians").expect("Russians");
    legacy.sim.fog_mut_for_test().mark_visible_for_owner(legacy_russians, 6, 6);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(cell_ref(6, 6), prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_repair_bay_visit_available_is_own_grounded_actor_existential_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=BAY\n1=PLAIN\n\
         [BAY]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nUnitRepair=yes\n\
         [PLAIN]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\n",
    )))
    .expect("repair bay visit rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_034);
    let bay = sim.spawn_object("BAY", "Russians", 10, 10, 0, &rules).expect("own repair bay");
    // The native CanLoad Roger gate checks that the actor's current cell is
    // the repair bay, so the positive actor stands on the pad cell.
    let actor = sim.spawn_object("MTNK", "Russians", 5, 5, 0, &rules).expect("own actor");
    {
        let entity = sim.entities_mut_for_test().get_mut(actor).expect("actor");
        entity.position.set_rx_for_test(10);
        entity.position.set_ry_for_test(10);
    }
    let other = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("off-bay own actor");
    let plain = sim.spawn_object("PLAIN", "Russians", 12, 12, 0, &rules).expect("own building actor");
    let foreign = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("visible foreign");
    let hidden = sim.spawn_object("MTNK", "Americans", 20, 21, 0, &rules).expect("hidden foreign");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("RepairBayVisitAvailable").expect("RepairBayVisitAvailable ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(actor as i64, prop).unwrap(), (1, Status::Ok));
        // Off-bay actor fails the native CanLoad Roger cell check; a building
        // is never a visit actor; foreign/unseen refused by own-only gate.
        assert_eq!(host.get(other as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(plain as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(foreign as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    // Bay radio slot 0 owned by another actor: the own predicate refuses.
    let _ = sim
        .entities_mut_for_test()
        .get_mut(bay)
        .expect("bay")
        .seldom
        .radio_contacts
        .insert(other);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(actor as i64, prop).unwrap(), (0, Status::Ok));
    });
    let _ = sim
        .entities_mut_for_test()
        .get_mut(bay)
        .expect("bay")
        .seldom
        .radio_contacts
        .remove(other);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(actor as i64, prop).unwrap(), (1, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_visible_crate_find_cells_query_omits_fogged_crates() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [OverlayTypes]\n0=WOOD\n[WOOD]\nCrate=yes\n",
    ))
    .expect("crate query rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_035);
    let russians = sim.interner().get("Russians").expect("Russians");
    let crate_overlay = rules.overlay_registry().id_for_name("WOOD").expect("crate overlay");
    sim.overlay_cell_mut_for_test(6, 6).overlay_id = Some(crate_overlay);
    sim.overlay_cell_mut_for_test(10, 10).overlay_id = Some(crate_overlay);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 6, 6);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 7, 7);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("VisibleCrate").expect("VisibleCrate ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        let query = |prop: i32, after: i64| Query {
            scope: SCOPE_CELLS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(prop),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 4096,
        };
        let (page, status) = host.find(&query(prop, 0), 256).unwrap();
        assert_eq!(status, Status::Ok);
        let refs: Vec<i64> = page.found.iter().map(|&(_, reference)| reference).collect();
        // Only the currently visible live crate cell is returned; the visible
        // empty cell and the crate behind fog never appear (no memory peek).
        assert_eq!(refs, vec![cell_ref(6, 6)]);
        assert!(page.found.iter().any(|&(key, _)| key == ((6i64 << 16) | 6)));
        assert!(page.found.iter().all(|&(_, reference)| reference != cell_ref(10, 10)));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_russians = legacy.sim.interner().get("Russians").expect("Russians");
    legacy.sim.fog_mut_for_test().mark_visible_for_owner(legacy_russians, 6, 6);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        let query = Query {
            scope: SCOPE_CELLS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(prop),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 4096,
        };
        let (page, status) = host.find(&query, 256).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
}

#[test]
fn standard_bunker_entry_available_is_own_actor_existential_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Weapons]\n0=Cannon\n[Cannon]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [Projectiles]\n0=Shell\n[Shell]\nInviso=yes\nAG=yes\nAA=no\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nTurret=yes\nPrimary=Cannon\nBunkerable=yes\n{drive}\
         [BuildingTypes]\n0=BUNKER\n[BUNKER]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nBunker=yes\n",
    )))
    .expect("bunker entry rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_036);
    let bunker = sim.spawn_object("BUNKER", "Russians", 10, 10, 0, &rules).expect("own bunker");
    // The native CanLoad Roger gate checks the actor cell is the bunker sender.
    // Spawn on a free cell, then move the actor onto the occupied bunker cell
    // (the fixture tests the native occupant/sender position, not spawning
    // into a blocked footprint).
    let actor = sim.spawn_object("MTNK", "Russians", 5, 5, 0, &rules).expect("own actor");
    {
        let entity = sim.entities_mut_for_test().get_mut(actor).expect("actor");
        entity.position.set_rx_for_test(10);
        entity.position.set_ry_for_test(10);
    }
    let other = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("off-bunker own actor");
    let foreign = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("visible foreign");
    let hidden = sim.spawn_object("MTNK", "Americans", 20, 21, 0, &rules).expect("hidden foreign");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("BunkerEntryAvailable").expect("BunkerEntryAvailable ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(actor as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(other as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(foreign as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    // Occupied bunker refuses; clearing the occupant restores admission.
    sim.entities_mut_for_test()
        .get_mut(bunker)
        .expect("bunker")
        .bunker
        .set_bunker_occupant_for_test(Some(other));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(actor as i64, prop).unwrap(), (0, Status::Ok));
    });
    sim.entities_mut_for_test()
        .get_mut(bunker)
        .expect("bunker")
        .bunker
        .set_bunker_occupant_for_test(None);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(actor as i64, prop).unwrap(), (1, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_own_garrison_available_is_own_infantry_existential_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=GI\n[GI]\nOwner=Russians,Americans\nStrength=100\nSpeed=4\nSize=1\nSpeedType=Foot\nLocomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\nOccupier=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=GARR\n[GARR]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=5\n",
    )))
    .expect("garrison admission rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_037);
    let gi = sim.spawn_object("GI", "Russians", 4, 4, 0, &rules).expect("own GI");
    let other_gi = sim.spawn_object("GI", "Russians", 5, 5, 0, &rules).expect("other own GI");
    let tank = sim.spawn_object("MTNK", "Russians", 6, 6, 0, &rules).expect("own tank");
    let garrison = sim.spawn_object("GARR", "Russians", 10, 10, 0, &rules).expect("own garrison");
    let foreign = sim.spawn_object("GI", "Americans", 20, 20, 0, &rules).expect("visible foreign");
    let hidden = sim.spawn_object("GI", "Americans", 20, 21, 0, &rules).expect("hidden foreign");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("OwnGarrisonAvailable").expect("OwnGarrisonAvailable ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(gi as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(other_gi as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(tank as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(foreign as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    // An at-or-below-red own garrison is refused by CanBeOccupiedBy.
    sim.entities_mut_for_test()
        .health_mut_for_test(garrison)
        .expect("garrison health")
        .set_for_test(0);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(gi as i64, prop).unwrap(), (0, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_visible_bridge_needs_repair_is_visible_hut_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [BuildingTypes]\n0=HUT\n1=PLAIN\n\
         [HUT]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nBridgeRepairHut=yes\n\
         [PLAIN]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\n",
    ))
    .expect("bridge repair rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_038);
    let own_hut = sim.spawn_object("HUT", "Russians", 10, 10, 0, &rules).expect("own hut");
    let own_plain = sim.spawn_object("PLAIN", "Russians", 4, 4, 0, &rules).expect("own plain");
    let foreign_hut = sim.spawn_object("HUT", "Americans", 20, 20, 0, &rules).expect("visible foreign hut");
    let hidden_hut = sim.spawn_object("HUT", "Americans", 20, 21, 0, &rules).expect("hidden hut");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(10, 10), (4, 4), (20, 20)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("VisibleBridgeNeedsRepair").expect("VisibleBridgeNeedsRepair ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // No damaged bridge exists in this arena, so a visible hut answers 0;
        // a visible non-hut and an unseen hut never disclose more than 0/Gone.
        assert_eq!(host.get(own_hut as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_plain as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(foreign_hut as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden_hut as i64, prop).unwrap(), (0, Status::Gone));
        let query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(prop),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_engineer_rules_are_immutable_and_legacy_policy_is_reserved() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=ENGINEER\n1=GI\n[ENGINEER]\nOwner=Russians,Americans\nStrength=75\nSpeed=4\nEngineer=yes\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n[GI]\nOwner=Russians,Americans\nStrength=100\nSpeed=4\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n         [BuildingTypes]\n0=GARR\n1=HUT\n2=PLAIN\n\
         [GARR]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nCanBeOccupied=yes\nMaxNumberOccupants=5\nCapturable=yes\nRepairable=yes\n\
         [HUT]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nBridgeRepairHut=yes\n\
         [PLAIN]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nCapturable=yes\nRepairable=yes\n",
    ))
    .expect("engineering site rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_039);
    let neutral = sim.interner_mut_for_test().intern("Neutral");
    let mut neutral_house = crate::sim::house_state::HouseState::new(neutral, 0, None, false, 0, 10);
    neutral_house.set_multiplay_passive_for_test(true);
    sim.houses_mut_for_test().register(neutral_house);
    let alliance = sim.interner_mut_for_test().intern("Alliance");
    sim.houses_mut_for_test().register(crate::sim::house_state::HouseState::new(alliance, 0, None, false, 0, 10));
    let damaged_own = sim.spawn_object("GARR", "Russians", 10, 10, 0, &rules).expect("own damaged repair site");
    let healthy_own = sim.spawn_object("GARR", "Russians", 5, 5, 0, &rules).expect("own healthy garr");
    let visible_enemy = sim.spawn_object("PLAIN", "Americans", 20, 20, 0, &rules).expect("visible enemy capture");
    let visible_hut = sim.spawn_object("HUT", "Americans", 20, 22, 0, &rules).expect("visible enemy hut");
    let hidden_enemy = sim.spawn_object("PLAIN", "Americans", 20, 21, 0, &rules).expect("hidden enemy");
    let passive_repair = sim.spawn_object("GARR", "Neutral", 24, 24, 0, &rules).expect("passive damaged repair");
    let passive_healthy = sim.spawn_object("GARR", "Neutral", 24, 26, 0, &rules).expect("passive healthy garr");
    let allied_capture = sim.spawn_object("PLAIN", "Alliance", 26, 26, 0, &rules).expect("allied capturable");
    let engineer = sim.spawn_object("ENGINEER", "Russians", 3, 3, 0, &rules).unwrap();
    let gi = sim.spawn_object("GI", "Russians", 4, 3, 0, &rules).unwrap();
    let foreign = sim.spawn_object("ENGINEER", "Americans", 21, 20, 0, &rules).unwrap();
    sim.resolve_type_handles(&rules);
    let red_cutoff = (1000.0 * rules.general.condition_red) as i32;
    assert!(red_cutoff > 0 && red_cutoff < 1000, "ConditionRed must bound repair band");
    for (id, health) in [(damaged_own, red_cutoff), (passive_repair, 100)] {
        sim.entities_mut_for_test()
            .health_mut_for_test(id)
            .expect("engineering site health")
            .set_for_test(health);
    }
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(10, 10), (5, 5), (20, 20), (20, 22), (24, 24), (24, 26), (26, 26)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    // Only the asker's one-way ally set is consulted by native engineering_sites.
    sim.house_alliances_mut_for_test()
        .entry("RUSSIANS".into())
        .or_default()
        .insert("ALLIANCE".into());
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let legacy_site = property_id("EngineeringSite").unwrap();
    let legacy_easy = property_id("EasyCaptureCandidate").unwrap();
    let flags = property_id("EngineerTargetFlags").unwrap();
    let red = property_id("ConditionRedBits").unwrap();
    let capture = property_id("EngineerCaptureLevelBits").unwrap();
    let repair_pair = property_id("EngineerRepairsBuildingBy").unwrap();
    let cursor_pair = property_id("PairCanTakeBuilding").unwrap();
    let query = |viewpoint: u64, prop: i32, value:i64| Query {
        scope: SCOPE_OBJECTS, area: Area::Map, type_ref: 0, owner: 0,
        viewpoint: viewpoint as i64, after: 0,
        clauses: vec![Clause {subject: ClauseSubject::Property(prop), op: Op::Eq, value}],
        max_scan: 1024,
    };
    let garr = type_ref(NAME_TECHNO_TYPE, rules.type_handle("GARR").unwrap().0);
    let plain = type_ref(NAME_TECHNO_TYPE, rules.type_handle("PLAIN").unwrap().0);
    let hut = type_ref(NAME_TECHNO_TYPE, rules.type_handle("HUT").unwrap().0);
    let global = REF_GLOBAL << REF_KIND_SHIFT;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for p in [legacy_site, legacy_easy, flags, red, capture, repair_pair] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, p));
        }
        // Rules facts have no actor, owner, HP or selection dependence.
        assert_eq!(host.get(garr, flags).unwrap(), (1 | 2 | 16 | 32, Status::Ok));
        assert_eq!(host.get(plain, flags).unwrap(), (1 | 2 | 32, Status::Ok));
        assert_eq!(host.get(hut, flags).unwrap().0 & 8, 8);
        assert_eq!(host.get(global, red).unwrap(), (rules.general.condition_red.to_bits() as i64, Status::Ok));
        assert_eq!(host.get(global, capture).unwrap(), (i64::from(rules.general.engineer_capture_level.bits()), Status::Ok));
        for p in [legacy_site, legacy_easy] {
            for id in [damaged_own, healthy_own, visible_enemy, visible_hut,
                passive_repair, passive_healthy, allied_capture] {
                assert_eq!(host.get(id as i64, p).unwrap(), (0, Status::Unsupported));
            }
            assert_eq!(host.get(hidden_enemy as i64, p).unwrap(), (0, Status::Gone));
        }
    });
    sim.entities_mut_for_test().health_mut_for_test(damaged_own).unwrap().set_for_test(red_cutoff + 1);
    sim.entities_mut_for_test().health_mut_for_test(passive_repair).unwrap().set_for_test(red_cutoff + 1);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(garr, flags).unwrap(), (1 | 2 | 16 | 32, Status::Ok));
        assert_eq!(host.get(damaged_own as i64, legacy_site).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(passive_repair as i64, legacy_site).unwrap(), (0, Status::Unsupported));
    });
    for warped in [false, true] {
        sim.entities_mut_for_test().status_mut(passive_repair).unwrap().set_warped_out_for_test(warped);
        sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
            let (page, status) = host.find(&query(engineer, repair_pair, 1), 64).unwrap();
            assert_eq!(status, Status::Ok);
            let ids: Vec<_> = page.found.iter().map(|&(key, _)| key).collect();
            // Both damaged buildings are above the Guest red threshold,
            // proving this raw native property is not the selection policy.
            assert!(ids.contains(&(damaged_own as i64)));
            assert!(ids.contains(&(passive_repair as i64)));
            for id in [passive_healthy, healthy_own, hidden_enemy, visible_enemy, visible_hut] {
                assert!(!ids.contains(&(id as i64)));
            }
            for actor in [gi, foreign] {
                assert!(host.find(&query(actor, repair_pair, 1), 64).unwrap().0.found.is_empty());
            }
            // Cursor property's positive and negative predicates must both
            // withhold the hidden-warp-dependent passive foreign answer.
            for value in [0,1] {
                let (page, _) = host.find(&query(engineer, cursor_pair, value), 64).unwrap();
                assert!(!page.found.iter().any(|&(key,_)|key==passive_repair as i64));
            }
            assert_eq!(host.get(passive_repair as i64, repair_pair).unwrap(), (0, Status::Unsupported));
        });
    }
    let mut ares = rules.clone();
    ares.set_ares_for_test(true);
    sim.with_module_host(&ares, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(global, capture).unwrap(), (0, Status::Unsupported));
        for value in [0,1] {
            let (page, _) = host.find(&query(engineer, repair_pair, value), 64).unwrap();
            assert!(page.found.is_empty());
        }
        assert_eq!(host.get(global, red).unwrap(), (ares.general.condition_red.to_bits() as i64, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for p in [legacy_site, legacy_easy, flags, red, capture, repair_pair] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, p));
            assert_eq!(host.get(legacy_own as i64, p).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_visible_crate_query_honors_area_scan_budget_and_resume() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [OverlayTypes]\n0=WOOD\n[WOOD]\nCrate=yes\n",
    ))
    .expect("crate budget rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_040);
    let russians = sim.interner().get("Russians").expect("Russians");
    let crate_overlay = rules.overlay_registry().id_for_name("WOOD").expect("crate overlay");
    for (x, y) in [(6u16, 6u16), (7, 7), (30, 30)] {
        sim.overlay_cell_mut_for_test(x, y).overlay_id = Some(crate_overlay);
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("VisibleCrate").expect("VisibleCrate ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let query = |area: Area, after: i64, max_scan: u64| Query {
            scope: SCOPE_CELLS,
            area,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(prop),
                op: Op::Eq,
                value: 1,
            }],
            max_scan,
        };
        // Area::Rect bounds the scan: the visible crate at (30,30) is outside.
        let rect = Area::Rect { cell: cell_ref(0, 0), width: 10, height: 10 };
        let (page, status) = host.find(&query(rect, 0, 4096), 256).unwrap();
        assert_eq!(status, Status::Ok);
        let refs: Vec<i64> = page.found.iter().map(|&(_, reference)| reference).collect();
        assert_eq!(refs, vec![cell_ref(6, 6), cell_ref(7, 7)]);
        assert_eq!(page.resume, None);
        // Budget: max_scan=1 stops at the next visible cell with resume set;
        // resume/after continues from there; exhausted page has no resume.
        let (first, status) = host.find(&query(Area::Map, 0, 1), 256).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(first.scanned, 1);
        assert_eq!(first.found, vec![(((6i64) << 16) | 6, cell_ref(6, 6))]);
        let next_key = ((7i64) << 16) | 7;
        assert_eq!(first.resume, Some(next_key));
        let (second, status) = host.find(&query(Area::Map, next_key, 1), 256).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(second.scanned, 1);
        assert_eq!(second.found, vec![(((7i64) << 16) | 7, cell_ref(7, 7))]);
        let third_key = ((30i64) << 16) | 30;
        assert_eq!(second.resume, Some(third_key));
        let (third, status) = host.find(&query(Area::Map, third_key, 1), 256).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(third.found, vec![(((30i64) << 16) | 30, cell_ref(30, 30))]);
        assert_eq!(third.resume, None);
    });
}

#[test]
fn standard_visible_bridge_needs_repair_positive_after_real_collapse() {
    use crate::sim::bridge_state::ramp_repair::Family;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::FrameEffects;
    use crate::sim::world::bridge_orchestrator::BridgeDamageDrivers;
    let mut extra = String::from(
        "[VehicleTypes]\n0=MTNK\n1=BSUB\n\
         [MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [BSUB]\nStrength=300\nArmor=heavy\nNaval=yes\nSpeed=4\nSpeedType=Float\n\
         MovementZone=Water\nLocomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n\
         [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\nBuildable=no\n\
         [Road]\nFoot=100%\nTrack=100%\nWheel=100%\nFloat=0%\nBuildable=no\n",
    );
    for id in 74..=99 {
        extra.push_str(&format!("[O{id}]\nLand=Road\nNoUseTileLandType=yes\n"));
    }
    extra.push_str("[O100]\nLand=Clear\nNoUseTileLandType=no\n");
    let (mut sim, rules, _registry) = crate::sim::world::entry_test_fixture::fixture_with_rules(&extra);
    let americans = sim.interner_mut_for_test().intern("Americans");
    let mut house = HouseState::new(americans, 0, None, false, 0, 0);
    house.set_player_control_for_test(true);
    sim.houses_mut_for_test().register(house);
    let soviets = sim.interner_mut_for_test().intern("Soviets");
    sim.houses_mut_for_test().register(HouseState::new(soviets, 1, None, false, 0, 0));
    sim.session_mut_for_test().set_current_house_for_test(Some(americans));
    *sim.fog_mut_for_test() = FogState::new(33, 33);
    sim.fog_mut_for_test().reveal_all_for_owner(americans);
    // The own hut is in sight with Fog of War on or off.
    sim.fog_mut_for_test().mark_visible_for_owner(americans, 12, 14);
    {
        use crate::map::resolved_terrain::zone_class;
        use crate::rules::terrain_rules::LandType;
        let mut grid = sim.overlay_grid_mut_for_test().take().expect("arena overlays");
        let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        crate::map::resolved_terrain::install_water_repair_test_catalog_with_rules(
            terrain,
            &rules.terrain_rules,
        );
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        let water_costs = terrain.land_speed_costs(i32::from(LandType::Water.as_index()));
        let road_costs = terrain.land_speed_costs(i32::from(LandType::Road.as_index()));
        for y in 0..33u16 {
            for x in 15..=17u16 {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.final_tile_index = 1;
                cell.final_sub_tile = 0;
                cell.land_type = LandType::Water.as_index();
                cell.base_land_type = LandType::Water.as_index();
                cell.speed_costs = water_costs;
                cell.base_speed_costs = water_costs;
                cell.zone_type = zone_class::WATER;
                cell.ground_walk_blocked = true;
            }
        }
        for x in 12..=20u16 {
            let overlay = match x {
                12 => 92u16,
                20 => 94,
                _ => 74,
            };
            for y in 15..=17u16 {
                grid.place_overlay(x, y, overlay, 0);
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.final_tile_index = if (13..=19).contains(&x) { 1 } else { 0 };
                cell.final_sub_tile = 0;
                cell.land_type = LandType::Road.as_index();
                cell.speed_costs = road_costs;
                cell.zone_type = zone_class::GROUND;
                cell.ground_walk_blocked = false;
            }
        }
        *sim.overlay_grid_mut_for_test() = Some(grid);
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let hut = sim
        .spawn_object("CABHUT", "Americans", 12, 14, 0, &rules)
        .expect("visible bridge repair hut");
    sim.resolve_type_handles(&rules);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("VisibleBridgeNeedsRepair").expect("VisibleBridgeNeedsRepair ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(hut as i64, prop).unwrap(), (0, Status::Ok));
    });
    let mut effects = FrameEffects::default();
    for cell in [(13, 16), (13, 16), (19, 16), (19, 16)] {
        let _ = BridgeDamageDrivers {
            sim: &mut sim,
            rules: &rules,
            collapsed: false,
            frame_effects: effects.reborrow(),
        }
        .publication()
        .damage_ordinary(cell, Family::Low)
        .expect("bridge collapse drives");
    }
    assert!(crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(&sim, (12, 14)));
    assert!(sim.entities().is_alive(hut));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(hut as i64, prop).unwrap(), (1, Status::Ok));
        let query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(prop),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.iter().any(|&(key, _)| key == hut as i64));
    });
}

#[test]
fn standard_factory_queued_cost_sums_own_queue_cost_of_only() {
    use crate::sim::production::{FactoryHolder, ProductionCategory};
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=ALPHA\n1=BETA\n\
         [ALPHA]\nOwner=Russians,Americans\nCost=540\nStrength=300\nSpeed=4\nTechLevel=1\n\
         [BETA]\nOwner=Russians,Americans\nCost=100\nStrength=300\nSpeed=4\nTechLevel=1\n\
         [BuildingTypes]\n0=FACTORY\n[FACTORY]\nOwner=Russians,Americans\nFactory=UnitType\nStrength=900\nFoundation=1x1\n",
    ))
    .expect("queued cost rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_041);
    let factory_a = sim.spawn_object("FACTORY", "Russians", 4, 4, 0, &rules).expect("own factory");
    let foreign_factory = sim.spawn_object("FACTORY", "Americans", 12, 12, 0, &rules).expect("foreign factory");
    sim.spawn_object("ALPHA", "Russians", 4, 6, 0, &rules).expect("intern alpha");
    sim.spawn_object("BETA", "Russians", 5, 6, 0, &rules).expect("intern beta");
    sim.resolve_type_handles(&rules);
    let owner = sim.houses().order()[0];
    let alpha = sim.interner().get("ALPHA").expect("ALPHA");
    let beta = sim.interner().get("BETA").expect("BETA");
    let cat = ProductionCategory::Vehicle;
    // House queue: active ALPHA, queued BETA + ALPHA (queue cost = 100 + 540).
    let registry = sim.production_mut_for_test().factories_mut();
    assert!(registry.test_enqueue_kernel(owner, cat, alpha, 0, 0));
    assert!(!registry.test_enqueue_kernel(owner, cat, beta, 0, 0));
    assert!(!registry.test_enqueue_kernel(owner, cat, alpha, 0, 0));
    // Building queue: active ALPHA, queued BETA (queue cost = 100).
    let prod = sim.production_mut_for_test();
    prod.enqueue_at(FactoryHolder::PlayerBuilding(factory_a, cat), owner, cat, alpha, 0, i32::MAX, false, false);
    prod.enqueue_at(FactoryHolder::PlayerBuilding(factory_a, cat), owner, cat, beta, 0, i32::MAX, false, false);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let mut get = |holder, name: &str| host.get(holder, property_id(name).expect(name)).expect(name);
        assert_eq!(get(house_ref(0), "Factory.Vehicle.Queued"), (3, Status::Ok));
        assert_eq!(get(house_ref(0), "Factory.Vehicle.QueuedCost"), (640, Status::Ok));
        assert_eq!(get(house_ref(0), "Factory.Building.QueuedCost"), (0, Status::NotFound));
        assert_eq!(get(factory_a as i64, "Factory.Vehicle.QueuedCost"), (100, Status::Ok));
        assert_eq!(get(foreign_factory as i64, "Factory.Vehicle.QueuedCost").1, Status::Gone);
        assert_eq!(get(house_ref(1), "Factory.Vehicle.QueuedCost").1, Status::Refused);
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_rules = legacy.rules.clone();
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy_rules, ModuleSource::Bot(0), |host| {
        let prop = property_id("Factory.Vehicle.QueuedCost").expect("QueuedCost ABI");
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_mind_control_and_visible_enemy_invulnerable_are_legal() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n[VehicleTypes]\n0=MTNK\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nCost=600\nSpeed=4\n{drive}\n",
    )))
    .expect("mind-control rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_042);
    let own = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("own");
    let own_controller = sim.spawn_object("MTNK", "Russians", 5, 5, 0, &rules).expect("own controller");
    let own_invuln = sim.spawn_object("MTNK", "Russians", 6, 6, 0, &rules).expect("own invulnerable");
    let visible_controller = sim.spawn_object("MTNK", "Americans", 7, 7, 0, &rules).expect("visible controller");
    let visible_invuln = sim.spawn_object("MTNK", "Americans", 10, 10, 0, &rules).expect("visible invulnerable");
    let visible_plain = sim.spawn_object("MTNK", "Americans", 10, 11, 0, &rules).expect("visible plain");
    let hidden_controller = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("hidden controller");
    let hidden_invuln = sim.spawn_object("MTNK", "Americans", 20, 21, 0, &rules).expect("hidden invulnerable");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(4, 4), (5, 5), (6, 6), (7, 7), (10, 10), (10, 11)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    let frame = sim.session().binary_frame() as i32;
    for id in [own_invuln, visible_invuln, hidden_invuln] {
        sim.entities_mut_for_test()
            .set_invulnerability(id, Some(
                crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
                    crate::sim::timer::CdTimer::started(frame, 1000),
                    crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
                ),
            ));
    }
    sim.entities_mut_for_test()
        .get_mut(own)
        .expect("own")
        .seldom
        .mind_control
        .set_controller_for_test(Some(hidden_controller));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let foreign_prop = property_id("ControlledByForeign").expect("ControlledByForeign ABI");
    let own_lib = property_id("OwnLiberationController").expect("OwnLiberationController ABI");
    let enemy_inv = property_id("VisibleEnemyInvulnerable").expect("VisibleEnemyInvulnerable ABI");
    let own_ctrl = property_id("ControlledByOwn").expect("ControlledByOwn ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [foreign_prop, own_lib, enemy_inv] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        // A hidden foreign controller is acknowledged as foreign control but
        // never named; a visible controller is returned only via the separate
        // visible-safe own liberation fact.
        assert_eq!(host.get(own as i64, foreign_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, own_lib).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, own_ctrl).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_controller as i64, foreign_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_controller as i64, own_lib).unwrap(), (0, Status::Ok));
        // Seen foreign own-only properties are HIDDEN, unseen ones Gone.
        assert_eq!(host.get(visible_controller as i64, foreign_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(visible_controller as i64, own_lib).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden_controller as i64, foreign_prop).unwrap(), (0, Status::Gone));
        // Visible enemy invulnerability is a boolean visible fact: own object
        // answers 0, visible enemy invulnerable 1, visible plain 0, unseen Gone.
        assert_eq!(host.get(own_invuln as i64, enemy_inv).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible_invuln as i64, enemy_inv).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(visible_plain as i64, enemy_inv).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden_invuln as i64, enemy_inv).unwrap(), (0, Status::Gone));
        let query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(enemy_inv),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![visible_invuln as i64]);
    });
    sim.entities_mut_for_test()
        .get_mut(own)
        .expect("own")
        .seldom
        .mind_control
        .set_controller_for_test(Some(visible_controller));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, foreign_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, own_lib).unwrap(), (visible_controller as i64, Status::Ok));
        assert_eq!(host.get(own as i64, own_ctrl).unwrap(), (0, Status::Ok));
    });
    sim.entities_mut_for_test()
        .get_mut(own)
        .expect("own")
        .seldom
        .mind_control
        .set_controller_for_test(Some(own_controller));
    let controller_prop = property_id("Controller").expect("Controller ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, foreign_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, own_lib).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, own_ctrl).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, controller_prop).unwrap(), (own_controller as i64, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [foreign_prop, own_lib, enemy_inv] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_grinder_enter_available_is_own_actor_existential_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nRefundPercent=50%\n[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nCost=500\n{drive}\
         [BuildingTypes]\n0=GRINDER\n1=PLAIN\n\
         [GRINDER]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nGrinding=yes\n\
         [PLAIN]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\n",
    )))
    .expect("grinder admission rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_043);
    let actor = sim.spawn_object("MTNK", "Russians", 10, 10, 0, &rules).expect("own actor");
    let grinder = sim.spawn_object("GRINDER", "Russians", 14, 14, 0, &rules).expect("own grinder");
    let plain = sim.spawn_object("PLAIN", "Russians", 4, 4, 0, &rules).expect("own plain");
    let foreign_actor = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("visible foreign actor");
    let hidden_actor = sim.spawn_object("MTNK", "Americans", 20, 21, 0, &rules).expect("hidden foreign actor");
    let foreign_grinder = sim.spawn_object("GRINDER", "Americans", 22, 22, 0, &rules).expect("foreign grinder");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(10, 10), (14, 14), (20, 20), (22, 22)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("GrinderEnterAvailable").expect("GrinderEnterAvailable ABI");
    let accept = property_id("GrinderAcceptBy").expect("GrinderAcceptBy ABI");
    let accept_query = |viewpoint: u64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: viewpoint as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(accept),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    let event_kind = vera20k_wasm_ext::triggers::EVENT_GRINDER_REFUND;
    assert_eq!(event_kind, 1069);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, accept));
        assert!(host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, event_kind));
        let (page, status) = host.find(&accept_query(actor), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![grinder as i64]);
        assert_eq!(host.get(grinder as i64, accept).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(actor as i64, prop).unwrap(), (1, Status::Ok));
        // A structure is not a grinder entry actor; plain building is no site.
        assert_eq!(host.get(grinder as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(plain as i64, prop).unwrap(), (0, Status::Ok));
        // Own-only: seen foreign is HIDDEN, unseen foreign Gone.
        assert_eq!(host.get(foreign_actor as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden_actor as i64, prop).unwrap(), (0, Status::Gone));
        let (_, status) = host.trigger_create(&recording_trigger(house_ref(0), event_kind, 950)).unwrap();
        assert_eq!(status, Status::Ok);
    });
    // Destroying the own grinder leaves only a foreign grinder: no own entry.
    sim.entities_mut_for_test()
        .health_mut_for_test(grinder)
        .expect("grinder health")
        .set_for_test(0);
    let _ = foreign_grinder;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(actor as i64, prop).unwrap(), (0, Status::Ok));
        let (page, status) = host.find(&accept_query(actor), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, accept));
        assert!(!host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, event_kind));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(legacy_own as i64, accept).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_pair_can_take_building_and_can_garrison_by_are_viewpoint_queries() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=ENGINEER\n1=GI\n\
         [ENGINEER]\nOwner=Russians,Americans\nStrength=75\nSpeed=4\nEngineer=yes\nSpeedType=Foot\nLocomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
         [GI]\nOwner=Russians,Americans\nStrength=100\nSpeed=4\nOccupier=yes\nSpeedType=Foot\nLocomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=GARR\n1=PLAIN\n\
         [GARR]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=5\nRepairable=yes\nCapturable=yes\n\
         [PLAIN]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nCapturable=yes\nRepairable=yes\n",
    )))
    .expect("pair query rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_044);
    let engineer = sim.spawn_object("ENGINEER", "Russians", 4, 4, 0, &rules).expect("own engineer");
    let gi = sim.spawn_object("GI", "Russians", 5, 5, 0, &rules).expect("own infantry");
    let damaged_garr = sim.spawn_object("GARR", "Russians", 10, 10, 0, &rules).expect("own damaged garr");
    let healthy_garr = sim.spawn_object("GARR", "Russians", 12, 12, 0, &rules).expect("own healthy garr");
    let enemy_plain = sim.spawn_object("PLAIN", "Americans", 20, 20, 0, &rules).expect("visible enemy plain");
    let hidden_plain = sim.spawn_object("PLAIN", "Americans", 20, 21, 0, &rules).expect("hidden enemy plain");
    sim.resolve_type_handles(&rules);
    sim.entities_mut_for_test()
        .health_mut_for_test(damaged_garr)
        .expect("garr health")
        .set_for_test(100);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let take = property_id("PairCanTakeBuilding").expect("PairCanTakeBuilding ABI");
    let garrison = property_id("CanGarrisonBy").expect("CanGarrisonBy ABI");
    let object_query = |viewpoint: u64, prop: i32| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: viewpoint as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, take));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, garrison));
        // Engineer viewpoint: visible enemy Capturable building and the own
        // damaged occupiable GARR (Repair(true)) admit; a healthy full GARR
        // engineer Repair(false) does not; unseen target never matches.
        let (page, status) = host.find(&object_query(engineer, take), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert!(ids.contains(&(damaged_garr as i64)));
        assert!(ids.contains(&(enemy_plain as i64)));
        assert!(!ids.contains(&(healthy_garr as i64)));
        assert!(!ids.contains(&(hidden_plain as i64)));
        // Garrison viewpoint: own healthy GARR admits own Occupier infantry;
        // foreign/visible target is HIDDEN (not a match) and unseen is Gone.
        let (page, status) = host.find(&object_query(gi, garrison), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert!(ids.contains(&(healthy_garr as i64)));
        assert!(!ids.contains(&(enemy_plain as i64)));
        assert!(!ids.contains(&(hidden_plain as i64)));
        // Without a viewpoint object, pair properties are Unsupported (direct
        // get has no actor), never silently false.
        assert_eq!(host.get(enemy_plain as i64, take).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(healthy_garr as i64, garrison).unwrap(), (0, Status::Unsupported));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, take));
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, garrison));
        assert_eq!(host.get(legacy_own as i64, take).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(legacy_own as i64, garrison).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_can_reach_by_is_static_map_zone_query_only() {
    use crate::map::resolved_terrain::zone_class;
    use crate::rules::terrain_rules::LandType;
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n[VehicleTypes]\n0=MTNK\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\n",
    )))
    .expect("reach rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_045);
    // Carve a north-south water barrier at x=16 after the arena fixture.
    {
        let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        crate::map::resolved_terrain::install_water_repair_test_catalog_with_rules(
            terrain,
            &rules.terrain_rules,
        );
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        let water_costs = terrain.land_speed_costs(i32::from(LandType::Water.as_index()));
        for y in 0..32u16 {
            let cell = terrain.cell_mut_for_test(16, y).unwrap();
            cell.final_tile_index = 1;
            cell.final_sub_tile = 0;
            cell.land_type = LandType::Water.as_index();
            cell.base_land_type = LandType::Water.as_index();
            cell.speed_costs = water_costs;
            cell.base_speed_costs = water_costs;
            cell.zone_type = zone_class::WATER;
            cell.ground_walk_blocked = true;
        }
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let actor = sim.spawn_object("MTNK", "Russians", 10, 10, 0, &rules).expect("own actor");
    let hidden_enemy = sim.spawn_object("MTNK", "Americans", 12, 12, 0, &rules).expect("hidden enemy");
    sim.resolve_type_handles(&rules);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("CanReachBy").expect("CanReachBy ABI");
    let cell_query = |viewpoint: u64, cell: i64, op: Op, value: i64| Query {
        scope: SCOPE_CELLS,
        area: Area::Rect { cell, width: 1, height: 1 },
        type_ref: 0,
        owner: 0,
        viewpoint: viewpoint as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op,
            value,
        }],
        max_scan: 256,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // Reachable west cell (and a west cell holding a hidden enemy: static
        // ZoneGrid ignores entity occupancy) match Eq 1.
        let (page, status) = host.find(&cell_query(actor, cell_ref(11, 10), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found.len(), 1);
        let (page, status) = host.find(&cell_query(actor, cell_ref(12, 12), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found.len(), 1);
        // East of the water barrier is explicitly Unreachable (0), not Unknown.
        let (page, status) = host.find(&cell_query(actor, cell_ref(20, 10), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
        let (page, status) = host.find(&cell_query(actor, cell_ref(20, 10), Op::Eq, 0), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found.len(), 1);
        // No own viewpoint (or foreign viewpoint, which the seat gate replaces
        // by house) answers Unsupported/Unknown, never a reachability claim.
        let (page, status) = host.find(&cell_query(0, cell_ref(11, 10), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Unsupported);
        assert!(page.found.is_empty());
        let (page, status) = host.find(&cell_query(hidden_enemy, cell_ref(11, 10), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Unsupported);
        assert!(page.found.is_empty());
        // Direct cell get without viewpoint is Unsupported as well.
        assert_eq!(host.get(cell_ref(11, 10), prop).unwrap(), (0, Status::Unsupported));
    });
    // Missing zone grid is Unknown (Unsupported), never Unreachable.
    let saved_zone = sim.zone_grid_mut_for_test().take();
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (_, status) = host.find(&cell_query(actor, cell_ref(11, 10), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Unsupported);
    });
    *sim.zone_grid_mut_for_test() = saved_zone;
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        let q = cell_query(legacy_own, cell_ref(4, 4), Op::Eq, 1);
        let (page, _status) = host.find(&q, 64).unwrap();
        assert!(page.found.is_empty(), "legacy host has no standard-only property rows");
    });
}

#[test]
fn standard_shore_reach_by_is_static_water_zone_query_only() {
    use crate::map::resolved_terrain::zone_class;
    use crate::rules::terrain_rules::LandType;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=DEST\n\
         [DEST]\nOwner=Russians,Americans\nStrength=600\nNaval=yes\nSpeed=6\nSpeedType=Float\nMovementZone=Water\n\
         Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}\n\
         [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\nBuildable=no\n",
    ))
    .expect("shore rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_046);
    {
        let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        crate::map::resolved_terrain::install_water_repair_test_catalog_with_rules(
            terrain,
            &rules.terrain_rules,
        );
        terrain.set_land_speed_rules_for_test(&rules.terrain_rules);
        let water_costs = terrain.land_speed_costs(i32::from(LandType::Water.as_index()));
        for y in 5..=10u16 {
            for x in 5..=10u16 {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.final_tile_index = 1;
                cell.final_sub_tile = 0;
                cell.land_type = LandType::Water.as_index();
                cell.base_land_type = LandType::Water.as_index();
                cell.speed_costs = water_costs;
                cell.base_speed_costs = water_costs;
                cell.zone_type = zone_class::WATER;
                cell.ground_walk_blocked = true;
            }
        }
    }
    assert!(sim.rebuild_dynamic_navigation(&rules));
    let actor = sim.spawn_object("DEST", "Russians", 8, 8, 0, &rules).expect("own afloat actor");
    let foreign = sim.spawn_object("DEST", "Americans", 9, 9, 0, &rules).expect("foreign afloat actor");
    sim.resolve_type_handles(&rules);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("ShoreReachBy").expect("ShoreReachBy ABI");
    let cell_query = |viewpoint: u64, cell: i64, op: Op, value: i64| Query {
        scope: SCOPE_CELLS,
        area: Area::Rect { cell, width: 1, height: 1 },
        type_ref: 0,
        owner: 0,
        viewpoint: viewpoint as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op,
            value,
        }],
        max_scan: 256,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // Front cell (13,13) has an open-water long-ring post at (9,9), in the
        // same static Water zone as the own actor at (8,8): Reachable 1.
        let (page, status) = host.find(&cell_query(actor, cell_ref(13, 13), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found.len(), 1);
        // Far land cell (28,28) has no same-zone water post in any ring: 0.
        let (page, status) = host.find(&cell_query(actor, cell_ref(28, 28), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
        let (page, status) = host.find(&cell_query(actor, cell_ref(28, 28), Op::Eq, 0), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found.len(), 1);
        // No own viewpoint / foreign viewpoint -> Unknown (Unsupported).
        let (page, status) = host.find(&cell_query(0, cell_ref(13, 13), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Unsupported);
        assert!(page.found.is_empty());
        let (page, status) = host.find(&cell_query(foreign, cell_ref(13, 13), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Unsupported);
        assert!(page.found.is_empty());
        assert_eq!(host.get(cell_ref(13, 13), prop).unwrap(), (0, Status::Unsupported));
    });
    let saved_zone = sim.zone_grid_mut_for_test().take();
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (_, status) = host.find(&cell_query(actor, cell_ref(13, 13), Op::Eq, 1), 64).unwrap();
        assert_eq!(status, Status::Unsupported);
    });
    *sim.zone_grid_mut_for_test() = saved_zone;
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        let q = cell_query(legacy_own, cell_ref(4, 4), Op::Eq, 1);
        let (page, _status) = host.find(&q, 64).unwrap();
        assert!(page.found.is_empty(), "legacy host has no standard-only property rows");
    });
}

#[test]
fn standard_can_control_neutral_by_pair_uses_public_mind_control_gate() {
    use crate::sim::capture_manager::CaptureManagerState;
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n2=Neutral\n[Neutral]\nMultiplayPassive=yes\n\
         [VehicleTypes]\n0=YURI\n1=CIV\n2=CIVGUN\n\
         [YURI]\nOwner=Russians,Americans\nStrength=200\nSpeed=4\nPrimary=MindControl\n{drive}\
         [CIV]\nOwner=Neutral\nStrength=200\nSoylent=100\nSpeed=4\n{drive}\
         [CIVGUN]\nOwner=Neutral\nStrength=200\nSoylent=100\nSpeed=4\nPrimary=Gun\n{drive}\
         [Weapons]\n0=MindControl\n1=Gun\n\
         [MindControl]\nDamage=1\nROF=100\nRange=6\nWarhead=MC\nProjectile=Psi\n\
         [Gun]\nDamage=10\nROF=30\nRange=5\nWarhead=MC\nProjectile=Psi\n\
         [Warheads]\n0=MC\n[MC]\nMindControl=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Projectiles]\n0=Psi\n[Psi]\nInviso=yes\nAG=yes\nAA=no\n",
    )))
    .expect("neutral control rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_047);
    let neutral = sim.interner_mut_for_test().intern("Neutral");
    let mut neutral_house = crate::sim::house_state::HouseState::new(neutral, 0, None, false, 0, 10);
    neutral_house.set_multiplay_passive_for_test(true);
    sim.houses_mut_for_test().register(neutral_house);
    let controller = sim.spawn_object("YURI", "Russians", 10, 10, 0, &rules).expect("own controller");
    let target = sim.spawn_object("CIV", "Neutral", 12, 12, 0, &rules).expect("visible neutral civilian");
    let armed = sim.spawn_object("CIVGUN", "Neutral", 14, 14, 0, &rules).expect("visible neutral with gun");
    let enemy = sim.spawn_object("CIV", "Americans", 16, 16, 0, &rules).expect("visible non-passive vehicle");
    let hidden = sim.spawn_object("CIV", "Neutral", 20, 20, 0, &rules).expect("hidden neutral");
    sim.resolve_type_handles(&rules);
    sim.entities_mut_for_test()
        .get_mut(controller)
        .expect("controller")
        .install_capture_manager(Box::new(CaptureManagerState::with_victims_for_test(1, false, &[])));
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(10, 10), (12, 12), (14, 14), (16, 16)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("CanControlNeutralBy").expect("CanControlNeutralBy ABI");
    let query = |viewpoint: u64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: viewpoint as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        let (page, status) = host.find(&query(controller), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![target as i64]);
        assert!(!ids.contains(&(armed as i64)));
        assert!(!ids.contains(&(enemy as i64)));
        assert_eq!(host.get(target as i64, prop).unwrap(), (0, Status::Unsupported));
        let (page, status) = host.find(&query(hidden), 64).unwrap();
        assert_eq!(status, Status::Unsupported);
        assert!(page.found.is_empty());
    });
    // An already controlled neutral is no longer an eligible candidate.
    sim.entities_mut_for_test()
        .get_mut(target)
        .expect("target")
        .seldom
        .mind_control
        .set_controller_for_test(Some(controller));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query(controller), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_is_campaign_and_visible_passive_structure_are_public_safe() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n2=Neutral\n[Neutral]\nMultiplayPassive=yes\n\
         [BuildingTypes]\n0=HUT\n[HUT]\nStrength=500\nFoundation=1x1\n\
         [VehicleTypes]\n0=CIV\n[CIV]\nStrength=200\nSpeed=4\n",
    ))
    .expect("campaign/passive rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_048);
    let neutral = sim.interner_mut_for_test().intern("Neutral");
    let mut neutral_house = crate::sim::house_state::HouseState::new(neutral, 0, None, false, 0, 10);
    neutral_house.set_multiplay_passive_for_test(true);
    sim.houses_mut_for_test().register(neutral_house);
    let neutral_hut = sim.spawn_object("HUT", "Neutral", 20, 20, 0, &rules).expect("visible passive");
    let hidden_hut = sim.spawn_object("HUT", "Neutral", 20, 21, 0, &rules).expect("hidden passive");
    let own_hut = sim.spawn_object("HUT", "Russians", 4, 4, 0, &rules).expect("own hut");
    let enemy_hut = sim.spawn_object("HUT", "Americans", 20, 22, 0, &rules).expect("visible enemy hut");
    let neutral_vehicle = sim.spawn_object("CIV", "Neutral", 20, 24, 0, &rules).expect("visible passive vehicle");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(20, 20), (20, 22), (20, 24)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.session_mut_for_test().set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let campaign = property_id("IsCampaign").expect("IsCampaign ABI");
    let passive = property_id("VisiblePassiveStructure").expect("VisiblePassiveStructure ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, campaign));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, passive));
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, campaign).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(neutral_hut as i64, passive).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_hut as i64, passive).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(enemy_hut as i64, passive).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(neutral_vehicle as i64, passive).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden_hut as i64, passive).unwrap(), (0, Status::Gone));
        let query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(passive),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![neutral_hut as i64]);
    });
    sim.session_mut_for_test().set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Campaign);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, campaign).unwrap(), (1, Status::Ok));
    });
    // A mission played cooperatively over a network is still a campaign's.
    sim.session_mut_for_test().initialize_campaign_for_test(
        0,
        1,
        crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED,
    );
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(
            host.get(REF_GLOBAL << REF_KIND_SHIFT, campaign).unwrap(),
            (1, Status::Ok)
        );
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, campaign));
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, passive));
        assert_eq!(host.get(REF_GLOBAL << REF_KIND_SHIFT, campaign).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(legacy_own as i64, passive).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_wall_at_and_owner_are_visible_cell_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [OverlayTypes]\n0=WALL\n[WALL]\nWall=yes\n",
    ))
    .expect("wall rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_049);
    let wall = rules.overlay_registry().id_for_name("WALL").expect("wall overlay");
    let russians = sim.interner().get("Russians").expect("Russians");
    {
        let cell = sim.overlay_cell_mut_for_test(6, 6);
        cell.overlay_id = Some(wall);
        cell.wall_owner = Some(russians);
    }
    {
        let cell = sim.overlay_cell_mut_for_test(10, 10);
        cell.overlay_id = Some(wall);
        cell.wall_owner = Some(russians);
    }
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 6, 6);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 7, 7);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let wall_at = property_id("WallAt").expect("WallAt ABI");
    let wall_owner = property_id("WallOwnerAt").expect("WallOwnerAt ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, wall_at));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, wall_owner));
        assert_eq!(host.get(cell_ref(6, 6), wall_at).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(7, 7), wall_at).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), wall_at).unwrap(), HIDDEN);
        assert_eq!(host.get(cell_ref(6, 6), wall_owner).unwrap(), (house_ref(0), Status::Ok));
        assert_eq!(host.get(cell_ref(7, 7), wall_owner).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), wall_owner).unwrap(), HIDDEN);
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, wall_at));
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, wall_owner));
        assert_eq!(host.get(cell_ref(6, 6), wall_at).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(cell_ref(6, 6), wall_owner).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_can_disarm_and_own_rearm_start_are_own_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=ENGINEER\n[ENGINEER]\nOwner=Russians,Americans\nStrength=75\nSpeed=4\nEngineer=yes\nPrimary=Disarm\nSpeedType=Foot\nLocomotor={{4A582744-9839-11d1-B709-00A024DDAFD1}}\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [Weapons]\n0=Disarm\n[Disarm]\nDamage=1\nROF=100\nRange=2\nWarhead=DisarmWH\nProjectile=InvisoShot\n\
         [Warheads]\n0=DisarmWH\n[DisarmWH]\nBombDisarm=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Projectiles]\n0=InvisoShot\n[InvisoShot]\nInviso=yes\nAG=yes\nAA=no\n",
    )))
    .expect("disarm rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_050);
    let engineer = sim.spawn_object("ENGINEER", "Russians", 4, 4, 0, &rules).expect("own engineer");
    let target = sim.spawn_object("MTNK", "Russians", 8, 8, 0, &rules).expect("own bomb carrier");
    let foreign = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("visible foreign");
    let hidden = sim.spawn_object("MTNK", "Americans", 20, 21, 0, &rules).expect("hidden foreign");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    // Native bomb registry + visibility sample; planter is the seat house so
    // the seat sees the bomb on its own carrier (bomb_seen_by).
    sim.plant_bomb_for_test(target, russians, 0, 1000, false);
    for _ in 0..46 {
        sim.sample_bomb_sight_for_test(&rules);
    }
    assert!(crate::sim::bomb::bomb_seen_by(
        sim.entities(),
        sim.bombs(),
        sim.houses(),
        target,
        russians,
    ));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let disarm = property_id("CanDisarmOwnBombBy").expect("CanDisarmOwnBombBy ABI");
    let rearm = property_id("OwnRearmStart").expect("OwnRearmStart ABI");
    let disarm_query = |viewpoint: u64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: viewpoint as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(disarm),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, disarm));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, rearm));
        let (page, status) = host.find(&disarm_query(engineer), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![target as i64]);
        assert_eq!(host.get(target as i64, disarm).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(foreign as i64, disarm).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, disarm).unwrap(), (0, Status::Gone));
        // OwnRearmStart is own-only: foreign visible HIDDEN, unseen Gone.
        assert!(matches!(host.get(engineer as i64, rearm).unwrap(), (_, Status::Ok)));
        assert_eq!(host.get(foreign as i64, rearm).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, rearm).unwrap(), (0, Status::Gone));
    });
    sim.entities_mut_for_test()
        .rearm_timer_mut_for_test(target)
        .expect("target rearm timer")
        .set_for_test(crate::sim::timer::CdTimer::started(123, 100));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(target as i64, rearm).unwrap(), (123, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, disarm));
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, rearm));
        assert_eq!(host.get(legacy_own as i64, disarm).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(legacy_own as i64, rearm).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_easy_capture_naval_visible_and_spy_uniform_are_visible_safe() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[General]\nEngineerCaptureLevel=0.25\n\
         [Countries]\n0=Russians\n1=Americans\n2=Neutral\n[Neutral]\nMultiplayPassive=yes\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans,Neutral\nStrength=300\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=HUT\n[HUT]\nOwner=Russians,Americans,Neutral\nStrength=1000\nFoundation=1x1\nCapturable=yes\nRepairable=yes\n",
    )))
    .expect("visible safe rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_051);
    let neutral = sim.interner_mut_for_test().intern("Neutral");
    let mut neutral_house = crate::sim::house_state::HouseState::new(neutral, 0, None, false, 0, 10);
    neutral_house.set_multiplay_passive_for_test(true);
    sim.houses_mut_for_test().register(neutral_house);
    let easy = sim.spawn_object("HUT", "Neutral", 20, 20, 0, &rules).expect("easy capture target");
    let hidden_easy = sim.spawn_object("HUT", "Neutral", 20, 21, 0, &rules).expect("hidden capture target");
    let hard = sim.spawn_object("HUT", "Neutral", 20, 22, 0, &rules).expect("above capture threshold");
    let own_hut = sim.spawn_object("HUT", "Russians", 4, 4, 0, &rules).expect("own hut");
    let own_actor = sim.spawn_object("MTNK", "Russians", 6, 6, 0, &rules).expect("own actor");
    let enemy = sim.spawn_object("MTNK", "Americans", 12, 12, 0, &rules).expect("visible enemy observer");
    let neutral_vehicle = sim.spawn_object("MTNK", "Neutral", 22, 22, 0, &rules).expect("visible neutral vehicle");
    let hidden_enemy = sim.spawn_object("MTNK", "Americans", 20, 23, 0, &rules).expect("hidden enemy");
    sim.resolve_type_handles(&rules);
    sim.entities_mut_for_test()
        .health_mut_for_test(easy)
        .expect("easy health")
        .set_for_test(200);
    sim.entities_mut_for_test()
        .health_mut_for_test(hard)
        .expect("hard health")
        .set_for_test(300);
    let russians = sim.interner().get("Russians").expect("Russians");
    let americans = sim.interner().get("Americans").expect("Americans");
    for (x, y) in [(20, 20), (20, 22), (12, 12), (22, 22), (6, 6)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    let mtnk_type = sim.interner().get("MTNK").expect("MTNK");
    sim.entities_mut_for_test()
        .get_mut(own_actor)
        .expect("own actor")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk_type), Some(americans));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let easy_prop = property_id("EasyCaptureCandidate").expect("EasyCaptureCandidate ABI");
    let naval_prop = property_id("NavalContactVisible").expect("NavalContactVisible ABI");
    let sensed_prop = property_id("NavalContactSensedAt").expect("NavalContactSensedAt ABI");
    let spy_prop = property_id("SpyUniformMatchesVisibleEnemyBy").expect("SpyUniformMatchesVisibleEnemyBy ABI");
    let intel_prop = property_id("IntelligenceContact").expect("IntelligenceContact ABI");
    let observable_prop = property_id("SuperActorObservable").expect("SuperActorObservable ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [easy_prop, naval_prop, sensed_prop, spy_prop, intel_prop, observable_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        // Easy capture candidate: public type/health/owner passive facts only.
        assert_eq!(host.get(easy as i64, easy_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(hard as i64, easy_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(own_hut as i64, easy_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(hidden_easy as i64, easy_prop).unwrap(), (0, Status::Gone));
        // Visible hostile foreign contact: enemy=1, own/neutral=0, hidden Gone.
        assert_eq!(host.get(enemy as i64, naval_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_actor as i64, naval_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(neutral_vehicle as i64, naval_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden_enemy as i64, naval_prop).unwrap(), (0, Status::Gone));
        // IntelligenceContact: only visible non-disguised hostile foreign object.
        assert_eq!(host.get(enemy as i64, intel_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_actor as i64, intel_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(neutral_vehicle as i64, intel_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden_enemy as i64, intel_prop).unwrap(), (0, Status::Gone));
        // SuperActorObservable: own or visible non-disguised live object.
        assert_eq!(host.get(own_actor as i64, observable_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_hut as i64, observable_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(enemy as i64, observable_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(neutral_vehicle as i64, observable_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(hidden_enemy as i64, observable_prop).unwrap(), (0, Status::Gone));
        let observable_query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(observable_prop),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (observable_page, status) = host.find(&observable_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let observable_ids: Vec<i64> = observable_page.found.iter().map(|&(key, _)| key).collect();
        assert!(observable_ids.contains(&(own_actor as i64)));
        assert!(observable_ids.contains(&(enemy as i64)));
        assert!(observable_ids.contains(&(neutral_vehicle as i64)));
        assert!(!observable_ids.contains(&(hidden_enemy as i64)));
        // Sensed-at: visible cell without sensor 0; fogged cell HIDDEN.
        assert_eq!(host.get(cell_ref(6, 6), sensed_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(20, 21), sensed_prop).unwrap(), HIDDEN);
        // Spy uniform match: own disguised actor viewed against visible enemy
        // observer matches; no viewpoint direct get Unsupported.
        let query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: own_actor as i64,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(spy_prop),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert!(ids.contains(&(enemy as i64)));
        assert!(!ids.contains(&(neutral_vehicle as i64)));
        assert_eq!(host.get(enemy as i64, spy_prop).unwrap(), (0, Status::Unsupported));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [easy_prop, naval_prop, sensed_prop, spy_prop, intel_prop, observable_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_own_bunker_contact_pair_is_bidirectional_and_own_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=BUNKER\n[BUNKER]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\n",
    )))
    .expect("bunker contact rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_052);
    let actor = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("own actor");
    let site = sim.spawn_object("BUNKER", "Russians", 10, 10, 0, &rules).expect("own bunker site");
    let foreign = sim.spawn_object("BUNKER", "Americans", 20, 20, 0, &rules).expect("visible foreign site");
    let hidden = sim.spawn_object("BUNKER", "Americans", 20, 21, 0, &rules).expect("hidden foreign site");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert_eq!(
        sim.entities_mut_for_test().get_mut(actor).unwrap().seldom.radio_contacts.insert(site),
        Some(0),
    );
    assert_eq!(
        sim.entities_mut_for_test().get_mut(site).unwrap().seldom.radio_contacts.insert(actor),
        Some(0),
    );
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("OwnBunkerContact").expect("OwnBunkerContact ABI");
    let query = Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: actor as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![site as i64]);
        assert_eq!(host.get(site as i64, prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(foreign as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
    });
    // One-way contact is not enough: clearing the site side breaks the pair.
    assert_eq!(
        sim.entities_mut_for_test().get_mut(site).unwrap().seldom.radio_contacts.remove(actor),
        Some(0),
    );
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_own_superweapon_facts_are_own_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [SuperWeaponTypes]\n0=SPHERE\n1=MANUAL\n2=DRAIN\n\
         [SPHERE]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\n\
         [MANUAL]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\nManualControl=yes\n\
         [DRAIN]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\nUseChargeDrain=yes\n",
    )))
    .expect("superweapon facts rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_053);
    let actor = sim.spawn_object("MTNK", "Russians", 6, 6, 0, &rules).expect("own chrono actor");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let sphere = sim.interner_mut_for_test().intern("SPHERE");
    let manual = sim.interner_mut_for_test().intern("MANUAL");
    let drain = sim.interner_mut_for_test().intern("DRAIN");
    sim.construct_house_supers_for_test(&rules, russians);
    assert!(sim.trigger_grant_super_for_test(&rules, russians, sphere, false));
    assert!(sim.trigger_grant_super_for_test(&rules, russians, manual, false));
    assert!(sim.trigger_grant_super_for_test(&rules, russians, drain, false));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let eta_prop = property_id("OwnSuperEta").expect("OwnSuperEta ABI");
    let source_prop = property_id("ChronoSourceCell").expect("ChronoSourceCell ABI");
    let eligible_prop = property_id("OwnChronoEligible").expect("OwnChronoEligible ABI");
    let sw_ref = crate::sim::ext_state::super_ref(0, 0);
    let manual_ref = crate::sim::ext_state::super_ref(0, 1);
    let drain_ref = crate::sim::ext_state::super_ref(0, 2);
    let foreign_sw = crate::sim::ext_state::super_ref(1, 0);
    let query = Query {
        scope: vera20k_wasm_ext::SCOPE_SUPER_WEAPONS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: actor as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(eligible_prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [eta_prop, source_prop, eligible_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        // Granted, not yet ready: non-negative ETA (0 if ready else frames left).
        match host.get(sw_ref, eta_prop).unwrap() {
            (value, Status::Ok) => assert!(value >= 0, "eta {value}"),
            other => panic!("unexpected eta {other:?}"),
        }
        assert_eq!(host.get(sw_ref, source_prop).unwrap(), (cell_ref(0, 0), Status::Ok));
        assert_eq!(host.get(sw_ref, eligible_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(manual_ref, eligible_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(foreign_sw, eta_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(foreign_sw, source_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(foreign_sw, eligible_prop).unwrap(), HIDDEN);
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.iter().any(|&(_, reference)| reference == sw_ref));
        assert!(page.found.iter().all(|&(_, reference)| reference != foreign_sw));
    });
    // Nonzero ChronoSourceCell (SuperClass+0x62 fixture).
    sim.super_weapons_mut_for_test()
        .get_mut(&russians)
        .expect("house supers")
        .get_mut(&sphere)
        .expect("sphere instance")
        .set_chrono_cell_for_test((12, 34));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, source_prop).unwrap(), (cell_ref(12, 34), Status::Ok));
    });
    // Suspended: no ETA (-1) even when active and not ready.
    {
        let instance = sim.super_weapons_mut_for_test()
            .get_mut(&russians)
            .expect("house supers")
            .get_mut(&sphere)
            .expect("sphere instance");
        instance.set_is_active_for_test(true);
        instance.set_is_ready_for_test(false);
        instance.set_is_suspended_for_test(true);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, eta_prop).unwrap(), (-1, Status::Ok));
    });
    // ManualControl: active, unsuspended, not ready => no ETA (-1).
    {
        let instance = sim.super_weapons_mut_for_test()
            .get_mut(&russians)
            .expect("house supers")
            .get_mut(&sphere)
            .expect("sphere instance");
        instance.set_is_suspended_for_test(false);
        instance.set_is_ready_for_test(false);
        let instance = sim.super_weapons_mut_for_test()
            .get_mut(&russians)
            .expect("house supers")
            .get_mut(&manual)
            .expect("manual instance");
        instance.set_is_active_for_test(true);
        instance.set_is_suspended_for_test(false);
        instance.set_is_ready_for_test(false);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(manual_ref, eta_prop).unwrap(), (-1, Status::Ok));
    });
    // UseChargeDrain: ready iff active, unsuspended and drain state != 0;
    // zero drain state with no positive charge remaining is -1.
    let frame = sim.session().binary_frame() as i32;
    {
        let instance = sim.super_weapons_mut_for_test()
            .get_mut(&russians)
            .expect("house supers")
            .get_mut(&drain)
            .expect("drain instance");
        instance.set_is_active_for_test(true);
        instance.set_is_suspended_for_test(false);
        instance.set_is_ready_for_test(false);
        instance.set_charge_start_tick_for_test(frame);
        instance.set_charge_duration_for_test(0);
        instance.set_charge_drain_state_for_test(0);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(drain_ref, eta_prop).unwrap(), (-1, Status::Ok));
    });
    sim.super_weapons_mut_for_test()
        .get_mut(&russians)
        .expect("house supers")
        .get_mut(&drain)
        .expect("drain instance")
        .set_charge_drain_state_for_test(1);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(drain_ref, eta_prop).unwrap(), (0, Status::Ok));
    });
    // Sphere becomes ready => ETA 0.
    sim.super_weapons_mut_for_test()
        .get_mut(&russians)
        .expect("house supers")
        .get_mut(&sphere)
        .expect("sphere instance")
        .set_is_ready_for_test(true);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, eta_prop).unwrap(), (0, Status::Ok));
    });
    // OwnChronoEligible negatives: invulnerable actor and actor inside a
    // transport both drop the actor; restoring exits the clause.
    let frame = sim.session().binary_frame() as i32;
    sim.entities_mut_for_test()
        .set_invulnerability(actor, Some(
            crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
                crate::sim::timer::CdTimer::started(frame, 1000),
                crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
            ),
        ));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty(), "invulnerable actor must not be chrono eligible");
    });
    sim.entities_mut_for_test()
        .set_invulnerability(actor, None);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.iter().any(|&(_, reference)| reference == sw_ref));
    });
    sim.entities_mut_for_test()
        .get_mut(actor)
        .expect("own chrono actor")
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::inside_for_test(999, false));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty(), "inside-transport actor must not be chrono eligible");
    });
    sim.entities_mut_for_test()
        .get_mut(actor)
        .expect("own chrono actor")
        .set_passenger_role_for_test(crate::sim::passenger::PassengerRole::default());
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.iter().any(|&(_, reference)| reference == sw_ref));
    });
    // Ares form is Unsupported: clause cannot match Ok=1 (no fake eligible).
    let mut ares_rules = rules.clone();
    ares_rules.set_ares_for_test(true);
    sim.with_module_host(&ares_rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty(), "Ares form must remain Unsupported/Unknown");
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [eta_prop, source_prop, eligible_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(foreign_sw, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_own_primary_factory_facts_and_same_group_pair_are_own_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PROBE\n[PROBE]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=WARFACT\n1=OTHERFACT\n\
         [WARFACT]\nOwner=Russians,Americans\nFactory=UnitType\nStrength=900\nFoundation=1x1\n\
         [OTHERFACT]\nOwner=Russians,Americans\nFactory=InfantryType\nStrength=800\nFoundation=1x1\n",
    )))
    .expect("primary factory rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_054);
    let a = sim.spawn_object("WARFACT", "Russians", 4, 4, 0, &rules).expect("own primary factory");
    let b = sim.spawn_object("WARFACT", "Russians", 6, 4, 0, &rules).expect("own selectable factory");
    let other = sim.spawn_object("OTHERFACT", "Russians", 8, 4, 0, &rules).expect("other factory group");
    let foreign = sim.spawn_object("WARFACT", "Americans", 12, 12, 0, &rules).expect("visible foreign factory");
    let hidden_foreign = sim.spawn_object("WARFACT", "Americans", 12, 13, 0, &rules).expect("hidden foreign factory");
    sim.spawn_object("PROBE", "Russians", 4, 6, 0, &rules).expect("interned product");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 12, 12);
    for id in [a, b, other, foreign, hidden_foreign] {
        sim.production_mut_for_test().clear_primary_factory(id);
    }
    sim.production_mut_for_test().mark_primary_factory(a);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let factory_prop = property_id("OwnPrimaryFactory").expect("OwnPrimaryFactory ABI");
    let selectable_prop = property_id("OwnPrimarySelectable").expect("OwnPrimarySelectable ABI");
    let group_prop = property_id("OwnPrimarySameGroupBy").expect("OwnPrimarySameGroupBy ABI");
    let group_query = Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: b as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(group_prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [factory_prop, selectable_prop, group_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        assert_eq!(host.get(a as i64, factory_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(b as i64, factory_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(other as i64, factory_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(foreign as i64, factory_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden_foreign as i64, factory_prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(a as i64, selectable_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(b as i64, selectable_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(other as i64, selectable_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(foreign as i64, selectable_prop).unwrap(), HIDDEN);
        // Pair needs an own viewpoint; direct get has none.
        assert_eq!(host.get(a as i64, group_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(foreign as i64, group_prop).unwrap(), HIDDEN);
        let (page, status) = host.find(&group_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![a as i64], "same UnitType group primary peer only");
        assert!(!ids.contains(&(other as i64)), "InfantryType is another group");
        // A foreign viewpoint never establishes an own pair.
        let mut foreign_query = group_query.clone();
        foreign_query.viewpoint = foreign as i64;
        let (foreign_page, foreign_status) = host.find(&foreign_query, 64).unwrap();
        assert_ne!(foreign_status, Status::Unsupported);
        assert!(foreign_page.found.is_empty());
    });
    // Manual hold is Guest-owned state: Host selectable does not consume it,
    // and the SDK docs require the consumer to AND own_hand_control.
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [factory_prop, selectable_prop, group_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_contact_cloak_sensor_and_disguise_are_not_leaked() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}",
    )))
    .expect("contact boundary rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_055);
    let own_actor = sim.spawn_object("MTNK", "Russians", 6, 6, 0, &rules).expect("own actor");
    let cloak_enemy = sim.spawn_object("MTNK", "Americans", 24, 24, 0, &rules).expect("cloaked enemy");
    let disguise_enemy = sim.spawn_object("MTNK", "Americans", 26, 26, 0, &rules).expect("disguised enemy");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let americans = sim.interner().get("Americans").expect("Americans");
    let mtnk_type = sim.interner().get("MTNK").expect("MTNK");
    for (x, y) in [(24, 24), (26, 26), (6, 6)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    {
        let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
        cloak.set_state_for_test(2);
        sim.entities_mut_for_test()
            .set_cloak_for_test(cloak_enemy, Some(cloak));
    }
    sim.entities_mut_for_test()
        .get_mut(disguise_enemy)
        .expect("disguised enemy")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk_type), Some(russians));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let intel_prop = property_id("IntelligenceContact").expect("IntelligenceContact ABI");
    let naval_prop = property_id("NavalContactVisible").expect("NavalContactVisible ABI");
    let sensed_prop = property_id("NavalContactSensedAt").expect("NavalContactSensedAt ABI");
    let observable_prop = property_id("SuperActorObservable").expect("SuperActorObservable ABI");
    let spy_prop = property_id("SpyUniformMatchesVisibleEnemyBy").expect("SpyUniformMatchesVisibleEnemyBy ABI");
    let spy_query = Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: own_actor as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(spy_prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        // Fully cloaked without a covering sensor: unseen (Gone), never contact.
        assert_eq!(host.get(cloak_enemy as i64, intel_prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(cloak_enemy as i64, naval_prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(cloak_enemy as i64, observable_prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(cell_ref(24, 24), sensed_prop).unwrap(), (0, Status::Ok));
        // Disguised visible foreign object: show uniform only, never contact.
        assert_eq!(host.get(disguise_enemy as i64, intel_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(disguise_enemy as i64, naval_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(disguise_enemy as i64, observable_prop).unwrap(), HIDDEN);
        // Undisguised own actor matches no visible enemy uniform.
        let (page, status) = host.find(&spy_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    // Own sensor makes the fully cloaked object observable; sensed-at also 1.
    sim.fog_mut_for_test().increment_sensor_at(russians, 24, 24);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(24, 24), sensed_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cloak_enemy as i64, intel_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cloak_enemy as i64, naval_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cloak_enemy as i64, observable_prop).unwrap(), (1, Status::Ok));
        // Still no spy-uniform match for an undisguised own actor.
        let (page, status) = host.find(&spy_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    // Allied enemy and disguised own actor: no hostile intelligence and no
    // spy-uniform match even though the observer is visible.
    sim.house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("RUSSIANS".into());
    sim.house_alliances_mut_for_test()
        .entry("RUSSIANS".into())
        .or_default()
        .insert("AMERICANS".into());
    sim.entities_mut_for_test()
        .get_mut(own_actor)
        .expect("own actor")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk_type), Some(americans));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cloak_enemy as i64, intel_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cloak_enemy as i64, naval_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cloak_enemy as i64, observable_prop).unwrap(), (1, Status::Ok));
        let (page, status) = host.find(&spy_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty(), "allied observer must not match spy uniform");
    });
}

#[test]
fn standard_cell_visible_is_live_seat_sight_not_revealed_memory() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n",
    ))
    .expect("cell visible rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x20_001);
    let russians = sim.interner().get("Russians").expect("Russians");
    let americans = sim.interner().get("Americans").expect("Americans");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 6, 6);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 8, 8);
    sim.fog_mut_for_test().mark_visible_for_owner(americans, 10, 10);
    // Clear current sight for Russians while keeping their revealed memory.
    sim.fog_mut_for_test()
        .by_owner_mut_for_test()
        .get_mut(&russians)
        .expect("Russian fog plane")
        .clear_all_visible();
    // (6,6): currently visible and revealed. (8,8): revealed only.
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 6, 6);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        1, 1, BotSeatPolicy::StandardPlayer));
    let visible_prop = property_id("CellVisible").expect("CellVisible ABI");
    let revealed_prop = property_id("Revealed").expect("Revealed ABI");
    let visible_query = Query {
        scope: SCOPE_CELLS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(visible_prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, visible_prop));
        // Live sight vs revealed memory.
        assert_eq!(host.get(cell_ref(6, 6), visible_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(8, 8), visible_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(8, 8), revealed_prop).unwrap(), (1, Status::Ok));
        // Another seat's visible cell is not this seat's current sight.
        assert_eq!(host.get(cell_ref(10, 10), visible_prop).unwrap(), (0, Status::Ok));
        // Off-map is NotFound, not a fake invisible cell.
        assert_eq!(host.get(cell_ref(99, 99), visible_prop).unwrap(), (0, Status::NotFound));
        // Find over cells selects only current live-visible cells.
        let (page, status) = host.find(&visible_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let keys: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(keys, vec![(6i64 << 16) | 6]);
        // A foreign-house viewpoint does not switch the seat gate.
        let mut other_view = visible_query.clone();
        other_view.viewpoint = house_ref(1);
        let (page, status) = host.find(&other_view, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let keys: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(keys, vec![(6i64 << 16) | 6]);
        // Cells queries still refuse an owner selector.
        let mut owner_query = visible_query.clone();
        owner_query.owner = house_ref(0);
        let (page, status) = host.find(&owner_query, 64).unwrap();
        assert_eq!(status, Status::Unsupported);
        assert!(page.found.is_empty());
    });
    sim.with_module_host(&rules, ModuleSource::Bot(1), |host| {
        assert_eq!(host.get(cell_ref(10, 10), visible_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(6, 6), visible_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(8, 8), visible_prop).unwrap(), (0, Status::Ok));
    });
    // No allocated fog buffer: Unsupported (Unknown), never all invisible.
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(0, 0);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), visible_prop).unwrap(), (0, Status::Unsupported));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, visible_prop));
        assert_eq!(host.get(cell_ref(6, 6), visible_prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_ground_walkable_is_visible_in_playfield_and_current_grid_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n",
    ))
    .expect("ground walkable rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x20_002);
    sim.session_mut_for_test().game_options_mut_for_test().fog_of_war = true;
    let mut grid = crate::sim::pathfinding::PathGrid::from_resolved_terrain(
        sim.resolved_terrain().expect("arena terrain"),
    );
    grid.set_blocked(8, 8, true);
    *sim.path_grid_mut_for_test() = Some(std::sync::Arc::new(grid));
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 14, 14);
    sim.fog_mut_for_test()
        .by_owner_mut_for_test()
        .get_mut(&russians)
        .expect("Russian fog plane")
        .clear_all_visible();
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 6, 6);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 8, 8);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let ground_prop = property_id("GroundWalkable").expect("GroundWalkable ABI");
    let visible_prop = property_id("CellVisible").expect("CellVisible ABI");
    let revealed_prop = property_id("Revealed").expect("Revealed ABI");
    let walkable_query = Query {
        scope: SCOPE_CELLS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(ground_prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, ground_prop));
        // Visible in-playfield cells: current PathGrid passability.
        assert_eq!(host.get(cell_ref(6, 6), ground_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(8, 8), ground_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(6, 6), visible_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(8, 8), visible_prop).unwrap(), (1, Status::Ok));
        // Fogged/unseen cell is HIDDEN.
        assert_eq!(host.get(cell_ref(20, 20), ground_prop).unwrap(), HIDDEN);
        // With Fog of War on, explored ground out of sight is HIDDEN too.
        assert_eq!(host.get(cell_ref(14, 14), revealed_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(14, 14), ground_prop).unwrap(), HIDDEN);
        // Off-map cell is NotFound.
        assert_eq!(host.get(cell_ref(99, 99), ground_prop).unwrap(), (0, Status::NotFound));
        // Find Eq1 yields only the visible walkable cell.
        let (page, status) = host.find(&walkable_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let keys: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(keys, vec![(6i64 << 16) | 6]);
    });
    // Missing ground grid: visible cell is Unsupported (Unknown), while a
    // fogged cell still answers HIDDEN before reading any grid.
    *sim.path_grid_mut_for_test() = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), ground_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(cell_ref(20, 20), ground_prop).unwrap(), HIDDEN);
    });
    // Missing terrain also answers Unsupported (Unknown); no fog returns
    // Unsupported for CellVisible.
    *sim.resolved_terrain_mut_for_test() = None;
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(0, 0);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), ground_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(cell_ref(6, 6), visible_prop).unwrap(), (0, Status::Unsupported));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, ground_prop));
        assert_eq!(host.get(cell_ref(6, 6), ground_prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_bunker_entry_by_selects_exact_own_site_and_is_own_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Weapons]\n0=Cannon\n[Cannon]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [Projectiles]\n0=Shell\n[Shell]\nInviso=yes\nAG=yes\nAA=no\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nTurret=yes\nPrimary=Cannon\nBunkerable=yes\n{drive}\
         [BuildingTypes]\n0=BUNKER\n[BUNKER]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nBunker=yes\n",
    )))
    .expect("bunker pair rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x21_001);
    let site_a = sim.spawn_object("BUNKER", "Russians", 10, 10, 0, &rules).expect("own site a");
    let actor_a = sim.spawn_object("MTNK", "Russians", 5, 5, 0, &rules).expect("own actor a");
    {
        let entity = sim.entities_mut_for_test().get_mut(actor_a).expect("actor a");
        entity.position.set_rx_for_test(10);
        entity.position.set_ry_for_test(10);
    }
    let site_b = sim.spawn_object("BUNKER", "Russians", 14, 10, 0, &rules).expect("own site b");
    let actor_b = sim.spawn_object("MTNK", "Russians", 8, 8, 0, &rules).expect("own actor b");
    {
        let entity = sim.entities_mut_for_test().get_mut(actor_b).expect("actor b");
        entity.position.set_rx_for_test(14);
        entity.position.set_ry_for_test(10);
    }
    let other_actor = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("off-bunker own actor");
    let foreign_site = sim.spawn_object("BUNKER", "Americans", 20, 20, 0, &rules).expect("visible foreign site");
    let hidden_site = sim.spawn_object("BUNKER", "Americans", 20, 22, 0, &rules).expect("hidden foreign site");
    let foreign_actor = sim.spawn_object("MTNK", "Americans", 20, 25, 0, &rules).expect("visible foreign actor");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 25);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let pair_prop = property_id("BunkerEntryBy").expect("BunkerEntryBy ABI");
    let existential_prop = property_id("BunkerEntryAvailable").expect("BunkerEntryAvailable ABI");
    let query_for = |actor: u64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: actor as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(pair_prop),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, pair_prop));
        // No viewpoint: Unsupported; foreign target: HIDDEN; hidden target: Gone.
        assert_eq!(host.get(site_a as i64, pair_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(foreign_site as i64, pair_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden_site as i64, pair_prop).unwrap(), (0, Status::Gone));
        // 364 remains existential for both actors; 405 selects one exact site.
        assert_eq!(host.get(actor_a as i64, existential_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(actor_b as i64, existential_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(other_actor as i64, existential_prop).unwrap(), (0, Status::Ok));
        let (page, status) = host.find(&query_for(actor_a), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![site_a as i64]);
        let (page, status) = host.find(&query_for(actor_b), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![site_b as i64]);
        // Wrong site and off-bunker actor match nothing.
        let (page, status) = host.find(&query_for(other_actor), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
        // Foreign actor viewpoint is refused by the seat gate (no site leaked).
        let (page, status) = host.find(&query_for(foreign_actor), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    // An occupied site refuses pair entry; the other site stays available.
    sim.entities_mut_for_test()
        .get_mut(site_a)
        .expect("site a")
        .bunker
        .set_bunker_occupant_for_test(Some(actor_a));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query_for(actor_a), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty(), "occupied bunker must refuse entry");
        let (page, status) = host.find(&query_for(actor_b), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![site_b as i64]);
    });
    sim.entities_mut_for_test()
        .get_mut(site_a)
        .expect("site a")
        .bunker
        .set_bunker_occupant_for_test(None);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query_for(actor_a), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![site_a as i64]);
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, pair_prop));
        assert_eq!(host.get(legacy_own as i64, pair_prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_regional_production_facts_cover_current_producer_and_pending_commands() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PRODUCT\n[BuildingTypes]\n0=PLANT\n\
         [PRODUCT]\nOwner=Russians\nStrength=100\nSpeed=4\nCost=1000\nTechLevel=1\n\
         [PLANT]\nStrength=900\nFoundation=1x1\nOwner=Russians\nFactory=UnitType\nTechLevel=1\n",
    ))
    .expect("regional production fixture rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x21_002);
    let a = sim.spawn_object("PLANT", "Russians", 6, 6, 0, &rules).expect("plant a");
    let b = sim.spawn_object("PLANT", "Russians", 10, 6, 0, &rules).expect("plant b");
    sim.resolve_type_handles(&rules);
    sim.intern_rule_type_ids(&rules);
    let owner = sim.houses().order()[0];
    let other_house = sim.houses().order()[1];
    for id in [a, b] {
        sim.production_mut_for_test().clear_primary_factory(id);
    }
    sim.production_mut_for_test().mark_primary_factory(a);
    let product = rules.object("PRODUCT").expect("PRODUCT rules");
    let expected = sim.find_factory(&rules, owner, product, false, true, true);
    assert_eq!(expected, Some(a), "primary eligible plant is current producer");
    let product_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("PRODUCT").unwrap().0);
    let plant_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("PLANT").unwrap().0);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let producer_prop = property_id("CurrentProducer").expect("CurrentProducer ABI");
    let pending_prod_prop = property_id("PendingProductionCommands").expect("PendingProductionCommands ABI");
    let pending_prim_prop = property_id("PendingPrimaryCommands").expect("PendingPrimaryCommands ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [producer_prop, pending_prod_prop, pending_prim_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        assert_eq!(host.get(product_ref, producer_prop).unwrap(), (a as i64, Status::Ok));
        // A building type without a Building factory has no producer (0, not error).
        assert_eq!(host.get(plant_ref, producer_prop).unwrap(), (0, Status::Ok));
        // Pending flags start clear for own house; foreign house is HIDDEN.
        assert_eq!(host.get(house_ref(0), pending_prod_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(house_ref(0), pending_prim_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(house_ref(1), pending_prod_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(house_ref(1), pending_prim_prop).unwrap(), HIDDEN);
    });
    // Primary selection change is reflected by CurrentProducer.
    sim.production_mut_for_test().clear_primary_factory(a);
    sim.production_mut_for_test().mark_primary_factory(b);
    assert_eq!(sim.find_factory(&rules, owner, product, false, true, true), Some(b));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(product_ref, producer_prop).unwrap(), (b as i64, Status::Ok));
    });
    // Queued production input sets only PendingProductionCommands for its house.
    let product_id = sim.interner().get("PRODUCT").expect("PRODUCT interned");
    sim.queue_command(CommandEnvelope::new(owner, 0, Command::QueueProduction { type_id: product_id }));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(house_ref(0), pending_prod_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(house_ref(0), pending_prim_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(house_ref(1), pending_prod_prop).unwrap(), HIDDEN);
    });
    // A queued TogglePrimaryFactory sets PendingPrimaryCommands as well.
    sim.queue_command(CommandEnvelope::new(owner, 0, Command::TogglePrimaryFactory { entity_id: a }));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(house_ref(0), pending_prod_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(house_ref(0), pending_prim_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(house_ref(1), pending_prim_prop).unwrap(), HIDDEN);
    });
    // The other house's pending command does not set this seat's flags.
    sim.queue_command(CommandEnvelope::new(other_house, 0, Command::TogglePrimaryFactory { entity_id: b }));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(house_ref(0), pending_prim_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(house_ref(1), pending_prim_prop).unwrap(), HIDDEN);
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_product = type_ref(NAME_TECHNO_TYPE, legacy.rules.type_handle("MTNK").unwrap().0);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [producer_prop, pending_prod_prop, pending_prim_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        assert_eq!(host.get(legacy_product, producer_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(house_ref(0), pending_prod_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(house_ref(0), pending_prim_prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_spy_class_effect_mask_is_own_permanent_gains_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n",
    ))
    .expect("spy mask rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x22_001);
    let owner = sim.houses().order()[0];
    let foreign = sim.houses().order()[1];
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("SpyClassEffectMask").expect("SpyClassEffectMask ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(house_ref(0), prop).unwrap(), (0, Status::Ok));
        // Foreign house gains are never readable through this seat.
        assert_eq!(host.get(house_ref(1), prop).unwrap(), HIDDEN);
    });
    {
        let house = sim.houses_mut_for_test().get_mut(&owner).expect("own house");
        house.grant_veteran_infantry();
        house.grant_veteran_units();
        house.steal_tech_for_test(0);
        house.steal_tech_for_test(1);
        house.steal_tech_for_test(2);
    }
    // Foreign gains must not leak into the seat mask either.
    sim.houses_mut_for_test()
        .get_mut(&foreign)
        .expect("foreign house")
        .grant_veteran_infantry();
    assert_eq!((1i64 << 1) | (1i64 << 2) | (1i64 << 3) | (1i64 << 4) | (1i64 << 5), 62);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(house_ref(0), prop).unwrap(), (62, Status::Ok));
        assert_eq!(host.get(house_ref(1), prop).unwrap(), HIDDEN);
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(house_ref(0), prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_engineer_takes_in_one_is_exact_own_engineer_capture_pair() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]\nEngineerCaptureLevel=0.25\n[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=ENGINEER\n1=GI\n\
         [ENGINEER]\nOwner=Russians,Americans\nStrength=75\nSpeed=4\nEngineer=yes\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [GI]\nOwner=Russians,Americans\nStrength=100\nSpeed=4\nOccupier=yes\nSpeedType=Foot\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=MCV\n[MCV]\nOwner=Russians,Americans\nStrength=1000\nSpeed=4\nSpeedType=Track\n\
         [BuildingTypes]\n0=PLAIN\n1=UNCAPPABLE\n2=MCVHULK\n\
         [PLAIN]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nCapturable=yes\nRepairable=yes\nCanBeOccupied=yes\n\
         [UNCAPPABLE]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nCapturable=no\nRepairable=yes\n\
         [MCVHULK]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\nCapturable=yes\nRepairable=yes\nUndeploysInto=MCV\n",
    ))
    .expect("engineer pair rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x22_002);
    let engineer = sim.spawn_object("ENGINEER", "Russians", 4, 4, 0, &rules).expect("own engineer");
    let gi = sim.spawn_object("GI", "Russians", 5, 5, 0, &rules).expect("own GI");
    let own_plain = sim.spawn_object("PLAIN", "Russians", 10, 10, 0, &rules).expect("own plain");
    let enemy_plain = sim.spawn_object("PLAIN", "Americans", 20, 20, 0, &rules).expect("visible capture target");
    let enemy_full = sim.spawn_object("PLAIN", "Americans", 20, 22, 0, &rules).expect("visible full health target");
    let enemy_uncap = sim.spawn_object("UNCAPPABLE", "Americans", 20, 24, 0, &rules).expect("visible uncapturable target");
    let enemy_mcvhulk = sim.spawn_object("MCVHULK", "Americans", 20, 26, 0, &rules).expect("visible MCV hulk target");
    let enemy_constructing = sim.spawn_object("PLAIN", "Americans", 20, 30, 0, &rules).expect("visible constructing target");
    let hidden_plain = sim.spawn_object("PLAIN", "Americans", 20, 28, 0, &rules).expect("hidden target");
    let disguised_gi = sim.spawn_object("GI", "Americans", 24, 20, 0, &rules).expect("disguised target");
    let foreign_actor = sim.spawn_object("GI", "Americans", 24, 22, 0, &rules).expect("visible foreign actor");
    sim.resolve_type_handles(&rules);
    sim.entities_mut_for_test().health_mut_for_test(enemy_plain).expect("enemy plain health").set_for_test(100);
    sim.entities_mut_for_test().health_mut_for_test(enemy_uncap).expect("uncap health").set_for_test(100);
    sim.entities_mut_for_test().health_mut_for_test(enemy_mcvhulk).expect("hulk health").set_for_test(100);
    if let Some((_, mut hot)) = sim.entities_mut_for_test().hot_slot_mut_for_test(enemy_constructing) {
        hot.mission_mut().assign_transition(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Construction),
            0,
        );
    }
    let russians = sim.interner().get("Russians").expect("Russians");
    let gi_type = sim.interner().get("GI").expect("GI");
    for (x, y) in [(20, 20), (20, 22), (20, 24), (20, 26), (20, 30), (24, 20), (24, 22)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.entities_mut_for_test()
        .get_mut(disguised_gi)
        .expect("disguised GI")
        .existing_disguise_for_test()
        .acquire(1, Some(gi_type), Some(russians));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("EngineerTakesInOne").expect("EngineerTakesInOne ABI");
    let query_for = |actor: u64, value: i64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: actor as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(own_plain as i64, prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(enemy_plain as i64, prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(hidden_plain as i64, prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(disguised_gi as i64, prop).unwrap(), HIDDEN);
        let (page, status) = host.find(&query_for(engineer, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert_eq!(ids, vec![enemy_plain as i64]);
        // Only Capture counts: own repairs, full-health Damage, uncapturable,
        // MCV-type 1x1 undeploy hulk, constructing full-health and hidden or
        // disguised targets never match; non-engineer and foreign actors do not.
        let (page, status) = host.find(&query_for(gi, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
        let (page, status) = host.find(&query_for(foreign_actor, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    // Passive occupied foreign building: native capture-vs-repair branch reads
    // own-only Warping (hidden), so EngineerTakesInOne is Unknown before and
    // after toggling hidden warped-out state (absent from Eq1 and Eq0).
    let americans = sim.interner().get("Americans").expect("Americans");
    sim.houses_mut_for_test()
        .get_mut(&americans)
        .expect("American house")
        .set_multiplay_passive_for_test(true);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for value in [1, 0] {
            let (page, status) = host.find(&query_for(engineer, value), 64).unwrap();
            assert_eq!(status, Status::Ok);
            let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
            assert!(!ids.contains(&(enemy_plain as i64)));
            if value == 0 {
                assert!(ids.contains(&(own_plain as i64)));
            }
        }
    });
    sim.entities_mut_for_test()
        .status_mut(enemy_plain)
        .expect("enemy plain status")
        .set_warped_out_for_test(true);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for value in [1, 0] {
            let (page, status) = host.find(&query_for(engineer, value), 64).unwrap();
            assert_eq!(status, Status::Ok);
            let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
            assert!(!ids.contains(&(enemy_plain as i64)));
        }
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_parasite_reach_against_is_visible_parasite_compatibility_pair() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=DRONE\n[DRONE]\nOwner=Russians,Americans\nStrength=100\nSpeed=4\nSpeedType=Foot\nParasiteable=no\nPrimary=Bite\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=MTNK\n1=NOHOST\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nArmor=heavy\nParasiteable=yes\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [NOHOST]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nArmor=heavy\nParasiteable=no\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n0=HUT\n[HUT]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\n\
         [Weapons]\n0=Bite\n[Bite]\nDamage=50\nROF=60\nRange=3\nProjectile=Invisible\nSpeed=30\nWarhead=PARA\nLimboLaunch=yes\n\
         [Projectiles]\n0=Invisible\n[Invisible]\nInviso=yes\nAG=yes\nAA=yes\n\
         [Warheads]\n0=PARA\n[PARA]\nParasite=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("parasite reach rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x22_003);
    let attacker = sim.spawn_object("DRONE", "Russians", 4, 4, 0, &rules).expect("own parasite attacker");
    let own_victim = sim.spawn_object("MTNK", "Russians", 6, 4, 0, &rules).expect("own parasite victim");
    let enemy_victim = sim.spawn_object("MTNK", "Americans", 10, 10, 0, &rules).expect("visible enemy victim");
    let hidden_victim = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("hidden enemy victim");
    let nohost_victim = sim.spawn_object("NOHOST", "Americans", 20, 22, 0, &rules).expect("visible non-parasiteable victim");
    let building_victim = sim.spawn_object("HUT", "Americans", 20, 24, 0, &rules).expect("visible building victim");
    let disguised_victim = sim.spawn_object("MTNK", "Americans", 20, 26, 0, &rules).expect("visible disguised victim");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let mtnk_type = sim.interner().get("MTNK").expect("MTNK");
    for (x, y) in [(10, 10), (20, 22), (20, 24), (20, 26)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.entities_mut_for_test()
        .get_mut(disguised_victim)
        .expect("disguised victim")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk_type), Some(russians));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("ParasiteReachAgainst").expect("ParasiteReachAgainst ABI");
    let query = |value: i64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: attacker as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 1024,
    };
    let ids = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(key, _)| key).collect()
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(enemy_victim as i64, prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(hidden_victim as i64, prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(disguised_victim as i64, prop).unwrap(), HIDDEN);
        let (page1, status1) = host.find(&query(1), 64).unwrap();
        let (page0, status0) = host.find(&query(0), 64).unwrap();
        assert_eq!(status1, Status::Ok);
        assert_eq!(status0, Status::Ok);
        let (eq1, eq0) = (ids(page1), ids(page0));
        // Visible foreign victims are Unknown for both Eq1 and Eq0 (no 0/1 oracle).
        for foreign in [enemy_victim, nohost_victim, building_victim] {
            assert!(!eq1.contains(&(foreign as i64)));
            assert!(!eq0.contains(&(foreign as i64)));
        }
        // Own victim state is legally observable and still yields 0 or 1.
        assert!(eq1.contains(&(own_victim as i64)) || eq0.contains(&(own_victim as i64)));
    });
    // Hidden infection state on a visible foreign victim must not change the pair
    // answer: still Unknown (absent from both Eq1 and Eq0).
    sim.entities_mut_for_test()
        .parasite_mut(enemy_victim)
        .unwrap()
        .set_eater_for_test(Some(attacker));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (p1, s1) = host.find(&query(1), 64).unwrap();
        let (p0, s0) = host.find(&query(0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        let (eq1, eq0) = (ids(p1), ids(p0));
        assert!(!eq1.contains(&(enemy_victim as i64)));
        assert!(!eq0.contains(&(enemy_victim as i64)));
        assert!(eq1.contains(&(own_victim as i64)) || eq0.contains(&(own_victim as i64)));
    });
    // Hidden tank-bunker installation state must likewise leave the pair Unknown.
    sim.entities_mut_for_test()
        .parasite_mut(enemy_victim)
        .unwrap()
        .set_eater_for_test(None);
    sim.entities_mut_for_test()
        .get_mut(enemy_victim)
        .expect("visible enemy victim")
        .bunker
        .set_bunker_link_for_test(
            crate::sim::docking::bunker_link::BunkerLink::Installed(999_999),
        );
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for value in [1, 0] {
            let (page, status) = host.find(&query(value), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(!ids(page).contains(&(enemy_victim as i64)));
        }
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_can_engage_by_and_c4_plantable_by_are_own_visible_pairs() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=SEAL\n1=RIFLE\n2=TERROR\n\
         [SEAL]\nOwner=Russians,Americans\nStrength=200\nSpeed=4\nSpeedType=Foot\nC4=yes\nPrimary=Pistol\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [RIFLE]\nOwner=Russians,Americans\nStrength=100\nSpeed=4\nSpeedType=Foot\nPrimary=Pistol\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [TERROR]\nOwner=Russians,Americans\nStrength=150\nSpeed=4\nSpeedType=Foot\nPrimary=Demo\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=MTNK\n1=SHORT\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nArmor=heavy\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [SHORT]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nArmor=heavy\nPrimary=ShortGun\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n0=POWER\n1=SAFE\n2=INVIS\n\
         [POWER]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\nCanC4=yes\n\
         [SAFE]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\nCanC4=no\n\
         [INVIS]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\nCanC4=yes\nInvisibleInGame=yes\n\
         [Weapons]\n0=Pistol\n1=Demo\n2=ShortGun\n\
         [Pistol]\nDamage=50\nROF=20\nRange=4\nProjectile=Bullet\nWarhead=SA\n\
         [Demo]\nDamage=500\nROF=60\nRange=2\nProjectile=Bullet\nWarhead=SA\nSuicide=yes\n\
         [ShortGun]\nDamage=50\nROF=20\nRange=1\nProjectile=Bullet\nWarhead=SA\n\
         [Projectiles]\n0=Bullet\n[Bullet]\nInviso=yes\nAG=yes\nAA=yes\n\
         [Warheads]\n0=SA\n[SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("F3 pair facts rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x23_001);
    let seal = sim.spawn_object("SEAL", "Russians", 4, 4, 0, &rules).expect("own SEAL");
    let rifle = sim.spawn_object("RIFLE", "Russians", 5, 4, 0, &rules).expect("own rifle");
    let terror = sim.spawn_object("TERROR", "Russians", 6, 4, 0, &rules).expect("own suicide unit");
    let short = sim.spawn_object("SHORT", "Russians", 4, 6, 0, &rules).expect("own short-range tank");
    let own_power = sim.spawn_object("POWER", "Russians", 10, 10, 0, &rules).expect("own power");
    let own_invis = sim.spawn_object("INVIS", "Russians", 12, 12, 0, &rules).expect("own invisible-in-game");
    let enemy_power = sim.spawn_object("POWER", "Americans", 20, 20, 0, &rules).expect("visible enemy power");
    let enemy_safe = sim.spawn_object("SAFE", "Americans", 20, 22, 0, &rules).expect("visible CanC4=no power");
    let enemy_invis = sim.spawn_object("INVIS", "Americans", 20, 24, 0, &rules).expect("visible enemy invisible-in-game");
    let enemy_invuln = sim.spawn_object("POWER", "Americans", 20, 26, 0, &rules).expect("visible invulnerable power");
    let hidden_power = sim.spawn_object("POWER", "Americans", 20, 28, 0, &rules).expect("hidden power");
    let enemy_mtnk = sim.spawn_object("MTNK", "Americans", 22, 20, 0, &rules).expect("visible enemy tank");
    let hidden_mtnk = sim.spawn_object("MTNK", "Americans", 22, 22, 0, &rules).expect("hidden enemy tank");
    let disguised_rifle = sim.spawn_object("RIFLE", "Americans", 24, 20, 0, &rules).expect("disguised enemy rifle");
    let foreign_seal = sim.spawn_object("SEAL", "Americans", 24, 22, 0, &rules).expect("visible foreign SEAL");
    sim.resolve_type_handles(&rules);
    let frame = sim.session().binary_frame() as i32;
    sim.entities_mut_for_test()
        .set_invulnerability(enemy_invuln, Some(
            crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
                crate::sim::timer::CdTimer::started(frame, 1000),
                crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
            ),
        ));
    let russians = sim.interner().get("Russians").expect("Russians");
    let rifle_type = sim.interner().get("RIFLE").expect("RIFLE");
    for (x, y) in [(20, 20), (20, 22), (20, 24), (20, 26), (22, 20), (24, 20), (24, 22)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.entities_mut_for_test()
        .get_mut(disguised_rifle)
        .expect("disguised rifle")
        .existing_disguise_for_test()
        .acquire(1, Some(rifle_type), Some(russians));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let engage_prop = property_id("CanEngageBy").expect("CanEngageBy ABI");
    let c4_prop = property_id("C4PlantableBy").expect("C4PlantableBy ABI");
    let pair_query = |actor: u64, prop: i32, value: i64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: actor as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 1024,
    };
    let ids = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(key, _)| key).collect()
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [engage_prop, c4_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        // No viewpoint / unseen target / disguised target gates.
        assert_eq!(host.get(enemy_power as i64, engage_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(enemy_power as i64, c4_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(hidden_mtnk as i64, engage_prop).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(disguised_rifle as i64, engage_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(disguised_rifle as i64, c4_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden_power as i64, c4_prop).unwrap(), (0, Status::Gone));
        // CanEngageBy: ordinary visible foreign targets get public-safe 0/1
        // (no native fire_error call / no hidden infection/bunker read).
        let (p1, s1) = host.find(&pair_query(seal, engage_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(seal, engage_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        let (eq1, eq0) = (ids(p1), ids(p0));
        assert!(eq1.contains(&(enemy_power as i64)));
        assert!(eq1.contains(&(enemy_mtnk as i64)));
        assert!(!eq1.contains(&(hidden_mtnk as i64)));
        assert!(!eq1.contains(&(disguised_rifle as i64)));
        assert!(!eq1.contains(&(hidden_power as i64)));
        assert!(!eq1.contains(&(enemy_invis as i64)));
        assert!(eq0.contains(&(enemy_invuln as i64)));
        assert!(!eq0.contains(&(enemy_mtnk as i64)));
        assert!(!eq0.contains(&(hidden_mtnk as i64)));
        assert!(!eq0.contains(&(disguised_rifle as i64)));
        assert!(eq1.contains(&(own_power as i64)) || eq0.contains(&(own_power as i64)));
        let (p1, s1) = host.find(&pair_query(terror, engage_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(terror, engage_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        let (eq1, eq0) = (ids(p1), ids(p0));
        assert!(eq1.contains(&(enemy_power as i64)));
        assert!(eq1.contains(&(enemy_mtnk as i64)));
        assert!(!eq1.contains(&(hidden_mtnk as i64)));
        assert!(!eq1.contains(&(disguised_rifle as i64)));
        // Short-range (<384) gun on a foreign Unit: hidden infection/bunker
        // could change native T24/T50, so Unknown (absent from Eq1 and Eq0).
        // Building target has no such hidden dependency (public 1).
        let (p1, s1) = host.find(&pair_query(short, engage_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(short, engage_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        let (short_eq1, short_eq0) = (ids(p1), ids(p0));
        assert!(short_eq1.contains(&(enemy_power as i64)));
        assert!(!short_eq1.contains(&(enemy_mtnk as i64)));
        assert!(!short_eq0.contains(&(enemy_mtnk as i64)));
        // C4PlantableBy: own and visible enemy CanC4 targets; side effects/gates refuse.
        let (page, status) = host.find(&pair_query(seal, c4_prop, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let mut ids_c4 = ids(page);
        ids_c4.sort_unstable();
        let mut expected = vec![own_power as i64, enemy_power as i64];
        expected.sort_unstable();
        assert_eq!(ids_c4, expected);
        for actor in [rifle, foreign_seal] {
            let (page, status) = host.find(&pair_query(actor, c4_prop, 1), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(page.found.is_empty());
        }
        let _ = (enemy_safe, own_invis, enemy_invis, enemy_invuln);
    });
    // Hidden infection on a visible foreign Unit must not change the pair answer:
    // ordinary long-range non-parasitic Pistol stays public 1; short-range gun
    // stays Unknown (absent from Eq1 and Eq0).
    sim.entities_mut_for_test()
        .parasite_mut(enemy_mtnk)
        .unwrap()
        .set_eater_for_test(Some(seal));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (p1, s1) = host.find(&pair_query(seal, engage_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(seal, engage_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        assert!(ids(p1).contains(&(enemy_mtnk as i64)));
        assert!(!ids(p0).contains(&(enemy_mtnk as i64)));
        for value in [1, 0] {
            let (page, status) = host.find(&pair_query(short, engage_prop, value), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(!ids(page).contains(&(enemy_mtnk as i64)));
        }
    });
    sim.entities_mut_for_test()
        .parasite_mut(enemy_mtnk)
        .unwrap()
        .set_eater_for_test(None);
    sim.entities_mut_for_test()
        .get_mut(enemy_mtnk)
        .expect("visible enemy tank")
        .bunker
        .set_bunker_link_for_test(
            crate::sim::docking::bunker_link::BunkerLink::Installed(999_999),
        );
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (p1, s1) = host.find(&pair_query(seal, engage_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(seal, engage_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        assert!(ids(p1).contains(&(enemy_mtnk as i64)));
        assert!(!ids(p0).contains(&(enemy_mtnk as i64)));
        for value in [1, 0] {
            let (page, status) = host.find(&pair_query(short, engage_prop, value), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(!ids(page).contains(&(enemy_mtnk as i64)));
        }
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [engage_prop, c4_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_target_destination_deployed_are_own_only_and_new_pairs_visible_safe() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [InfantryTypes]\n0=RIFLE\n[RIFLE]\nOwner=Russians,Americans\nStrength=100\nSpeed=4\nSpeedType=Foot\nPrimary=Pistol\nLocomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
         [VehicleTypes]\n0=MTNK\n1=MCV\n2=SHORT\n3=JETTANK\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nPrimary=Pistol\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [JETTANK]\nOwner=Russians,Americans\nStrength=300\nSpeed=6\nPrimary=Pistol\nJumpJet=yes\nLocomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\nMovementZone=Fly\n\
         [MCV]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nDeploysInto=YARD\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [SHORT]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nPrimary=ShortGun\nLocomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n0=TURRET\n[TURRET]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\nPrimary=Pistol\nPower=0\n\
         [Weapons]\n0=Pistol\n1=ShortGun\n[Pistol]\nDamage=50\nROF=20\nRange=100\nProjectile=Bullet\nWarhead=SA\n\
         [ShortGun]\nDamage=50\nROF=20\nRange=1\nProjectile=Bullet\nWarhead=SA\n\
         [Projectiles]\n0=Bullet\n[Bullet]\nInviso=yes\nAG=yes\nAA=yes\n\
         [Warheads]\n0=SA\n[SA]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("target facts rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x24_001);
    let tank = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("own tank");
    let turret = sim.spawn_object("TURRET", "Russians", 10, 10, 0, &rules).expect("own armed turret");
    let short = sim.spawn_object("SHORT", "Russians", 4, 6, 0, &rules).expect("own short-range unit");
    let enemy_visible = sim.spawn_object("MTNK", "Americans", 22, 20, 0, &rules).expect("visible enemy");
    let enemy_hidden = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules).expect("hidden enemy");
    let enemy_disguised = sim.spawn_object("RIFLE", "Americans", 24, 20, 0, &rules).expect("disguised enemy");
    let foreign_actor = sim.spawn_object("RIFLE", "Americans", 24, 22, 0, &rules).expect("visible foreign actor");
    let enemy_jet = sim.spawn_object("JETTANK", "Americans", 18, 20, 0, &rules).expect("visible foreign jumpjet");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let mtnk_type = sim.interner().get("MTNK").expect("MTNK");
    for (x, y) in [(18, 20), (22, 20), (24, 20), (24, 22)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.entities_mut_for_test()
        .get_mut(enemy_disguised)
        .expect("disguised enemy")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk_type), Some(russians));
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(tank)
        .expect("tank attack target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(enemy_visible)));
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(turret)
        .expect("turret attack target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(enemy_visible)));
    sim.entities_mut_for_test()
        .get_mut(tank)
        .expect("own tank")
        .navigation
        .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::cell(15, 16)));
    sim.entities_mut_for_test()
        .get_mut(tank)
        .expect("own tank")
        .set_unit_simple_deploy_for_test(true, false, false);
    if let Some((_, mut hot)) = sim.entities_mut_for_test().hot_slot_mut_for_test(tank) {
        hot.mission_mut().assign_transition(
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
        );
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let mission_prop = property_id("Mission").expect("Mission ABI");
    let target_prop = property_id("Target").expect("Target ABI");
    let destination_prop = property_id("Destination").expect("Destination ABI");
    let deployed_prop = property_id("Deployed").expect("Deployed ABI");
    let in_range_prop = property_id("TargetInRange").expect("TargetInRange ABI");
    let can_fire_prop = property_id("CanFireAtTarget").expect("CanFireAtTarget ABI");
    let hurt_prop = property_id("CanHurtBy").expect("CanHurtBy ABI");
    let fire_by_prop = property_id("CanFireAtBy").expect("CanFireAtBy ABI");
    let guard_raw = crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard).raw();
    let expected_mission = if guard_raw == -1 { 255 } else { i64::from(guard_raw) };
    let pair_query = |actor: u64, prop: i32, value: i64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: actor as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 1024,
    };
    let ids = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(key, _)| key).collect()
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [mission_prop, target_prop, destination_prop, deployed_prop, in_range_prop, can_fire_prop, hurt_prop, fire_by_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        // Own object facts are readable and exact.
        assert_eq!(host.get(tank as i64, mission_prop).unwrap(), (expected_mission, Status::Ok));
        assert_eq!(host.get(tank as i64, target_prop).unwrap(), (enemy_visible as i64, Status::Ok));
        assert_eq!(host.get(tank as i64, destination_prop).unwrap(), (cell_ref(15, 16), Status::Ok));
        assert_eq!(host.get(tank as i64, deployed_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(turret as i64, target_prop).unwrap(), (enemy_visible as i64, Status::Ok));
        assert_eq!(host.get(turret as i64, in_range_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(turret as i64, can_fire_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(tank as i64, in_range_prop).unwrap().1, Status::Ok);
        assert_eq!(host.get(tank as i64, can_fire_prop).unwrap().1, Status::Ok);
        // Foreign visible Mission/Target/TargetInRange/CanFireAtTarget/Destination/Deployed
        // are HIDDEN; hidden enemies are Gone; disguised enemies HIDDEN. No hidden
        // target/destination ID or internal state crosses the seat boundary.
        for prop in [mission_prop, target_prop, destination_prop, deployed_prop, in_range_prop, can_fire_prop] {
            assert_eq!(host.get(enemy_visible as i64, prop).unwrap(), HIDDEN);
            assert_eq!(host.get(enemy_hidden as i64, prop).unwrap(), (0, Status::Gone));
            assert_eq!(host.get(enemy_disguised as i64, prop).unwrap(), HIDDEN);
        }
        // New safe pairs: ordinary visible foreign target gets public-safe 0/1
        // for CanFireAtBy (long-range non-parasitic Pistol); short-range gun on a
        // foreign Unit is Unknown because hidden infection/bunker could affect T24/T50.
        for prop in [hurt_prop, fire_by_prop] {
            assert_eq!(host.get(enemy_visible as i64, prop).unwrap(), (0, Status::Unsupported));
            assert_eq!(host.get(enemy_hidden as i64, prop).unwrap(), (0, Status::Gone));
            assert_eq!(host.get(enemy_disguised as i64, prop).unwrap(), HIDDEN);
        }
        let (page, status) = host.find(&pair_query(tank, hurt_prop, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let hurt_ids = ids(page);
        assert!(hurt_ids.contains(&(enemy_visible as i64)));
        assert!(!hurt_ids.contains(&(enemy_hidden as i64)));
        assert!(!hurt_ids.contains(&(enemy_disguised as i64)));
        let (page, status) = host.find(&pair_query(turret, hurt_prop, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(ids(page).contains(&(enemy_visible as i64)));
        // Foreign jumpjet target: own-only Deployed must not be read; CanHurtBy is Unknown.
        let (p1, s1) = host.find(&pair_query(tank, hurt_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(tank, hurt_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        assert!(!ids(p1).contains(&(enemy_jet as i64)));
        assert!(!ids(p0).contains(&(enemy_jet as i64)));
        let (p1, s1) = host.find(&pair_query(turret, fire_by_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(turret, fire_by_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        let (eq1, eq0) = (ids(p1), ids(p0));
        assert!(eq1.contains(&(enemy_visible as i64)));
        assert!(!eq0.contains(&(enemy_visible as i64)));
        assert!(!eq1.contains(&(enemy_hidden as i64)) && !eq1.contains(&(enemy_disguised as i64)));
        assert!(!eq0.contains(&(enemy_hidden as i64)) && !eq0.contains(&(enemy_disguised as i64)));
        // Own target (tank) is classified 0 or 1, not Unknown.
        assert!(eq1.contains(&(tank as i64)) || eq0.contains(&(tank as i64)));
        let (p1, s1) = host.find(&pair_query(short, fire_by_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(short, fire_by_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        assert!(!ids(p1).contains(&(enemy_visible as i64)));
        assert!(!ids(p0).contains(&(enemy_visible as i64)));
        for prop in [hurt_prop, fire_by_prop] {
            let (page, status) = host.find(&pair_query(foreign_actor, prop, 1), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(page.found.is_empty());
        }
    });
    // Hidden infection / tank-bunker state on a visible foreign Unit must not
    // change the pair answer: long-range Pistol stays public 1; short-range gun
    // stays Unknown (absent from Eq1 and Eq0).
    sim.entities_mut_for_test()
        .parasite_mut(enemy_visible)
        .unwrap()
        .set_eater_for_test(Some(tank));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (p1, s1) = host.find(&pair_query(turret, fire_by_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(turret, fire_by_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        assert!(ids(p1).contains(&(enemy_visible as i64)));
        assert!(!ids(p0).contains(&(enemy_visible as i64)));
        for value in [1, 0] {
            let (page, status) = host.find(&pair_query(short, fire_by_prop, value), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(!ids(page).contains(&(enemy_visible as i64)));
        }
    });
    sim.entities_mut_for_test()
        .parasite_mut(enemy_visible)
        .unwrap()
        .set_eater_for_test(None);
    sim.entities_mut_for_test()
        .get_mut(enemy_visible)
        .expect("visible enemy")
        .bunker
        .set_bunker_link_for_test(
            crate::sim::docking::bunker_link::BunkerLink::Installed(999_999),
        );
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (p1, s1) = host.find(&pair_query(turret, fire_by_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(turret, fire_by_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        assert!(ids(p1).contains(&(enemy_visible as i64)));
        assert!(!ids(p0).contains(&(enemy_visible as i64)));
        for value in [1, 0] {
            let (page, status) = host.find(&pair_query(short, fire_by_prop, value), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(!ids(page).contains(&(enemy_visible as i64)));
        }
        let (page, status) = host.find(&pair_query(tank, hurt_prop, 1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(ids(page).contains(&(enemy_visible as i64)));
    });
    // Toggle the hidden own-only Deployed state of the foreign jumpjet; the pair
    // response must be identical (Unknown, absent from Eq1 and Eq0).
    sim.entities_mut_for_test()
        .get_mut(enemy_jet)
        .expect("visible foreign jumpjet")
        .set_unit_simple_deploy_for_test(true, false, false);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (p1, s1) = host.find(&pair_query(tank, hurt_prop, 1), 64).unwrap();
        let (p0, s0) = host.find(&pair_query(tank, hurt_prop, 0), 64).unwrap();
        assert_eq!((s1, s0), (Status::Ok, Status::Ok));
        assert!(!ids(p1).contains(&(enemy_jet as i64)));
        assert!(!ids(p0).contains(&(enemy_jet as i64)));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [mission_prop, target_prop, destination_prop, deployed_prop, in_range_prop, can_fire_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap().1, Status::Ok);
        }
        for prop in [hurt_prop, fire_by_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_known_placeable_and_old_placeable_are_fog_and_occupancy_safe() {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules_ini = clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[BuildingTypes]\n0=YARD\n1=GAPOWR\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [YARD]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nConstructionYard=yes\nBaseNormal=yes\n\
         [GAPOWR]\nOwner=Russians,Americans\nStrength=750\nFoundation=2x2\nAdjacent=20\n",
    ));
    let art = IniFile::from_str("[YARD]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n");
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art)
        .expect("placement preview rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x25_001);
    sim.session_mut_for_test().game_options_mut_for_test().fog_of_war = true;
    let (width, height, mut grid) = {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        (
            terrain.width(),
            terrain.height(),
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain),
        )
    };
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    // C footprint: visible non-walkable ground.
    grid.set_blocked(21, 10, true);
    *sim.path_grid_mut_for_test() = Some(std::sync::Arc::new(grid));
    let _yard = sim.spawn_object("YARD", "Russians", 10, 10, 0, &rules).expect("own yard");
    let _blocker = sim.spawn_object("MTNK", "Americans", 18, 10, 0, &rules)
        .expect("visible enemy blocker on B footprint");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let americans = sim.interner().get("Americans").expect("Americans");
    // A = placeable (13..14,10..11); B = visible blocker (17..18,10..11);
    // C = visible non-walkable (21..22,10..11); D = revealed-only empty/hidden
    // building (26..27,10..11); E = partial footprint fog corner (29..30,10..11).
    let all_fog_cells = [
        (13, 10), (14, 10), (13, 11), (14, 11),
        (17, 10), (18, 10), (17, 11), (18, 11),
        (21, 10), (22, 10), (21, 11), (22, 11),
        (26, 10), (27, 10), (26, 11), (27, 11),
        (29, 10), (30, 10), (29, 11), (30, 11),
    ];
    for &(x, y) in &all_fog_cells {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.fog_mut_for_test()
        .by_owner_mut_for_test()
        .get_mut(&russians)
        .expect("Russian fog plane")
        .clear_all_visible();
    let current_visible = [
        (13, 10), (14, 10), (13, 11), (14, 11),
        (17, 10), (18, 10), (17, 11), (18, 11),
        (21, 10), (22, 10), (21, 11), (22, 11),
        (29, 10), (30, 10), (29, 11),
    ];
    for &(x, y) in &current_visible {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        1, 1, BotSeatPolicy::StandardPlayer));
    let old_prop = property_id("Placeable").expect("Placeable ABI");
    let known_prop = property_id("KnownPlaceable").expect("KnownPlaceable ABI");
    let revealed_prop = property_id("Revealed").expect("Revealed ABI");
    let visible_prop = property_id("CellVisible").expect("CellVisible ABI");
    let gapowr_ref = type_ref(
        NAME_TECHNO_TYPE,
        rules.type_handle("GAPOWR").expect("GAPOWR type handle").0,
    );
    let query = |prop: i32, value: i64, area: Area| Query {
        scope: SCOPE_CELLS,
        area,
        type_ref: gapowr_ref,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 2048,
    };
    let refs = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    let rect = |cell| Area::Rect { cell, width: 1, height: 1 };
    let d_cell = cell_ref(26, 10);
    let e_cell = cell_ref(29, 10);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [old_prop, known_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            // Direct get has no query type/placing: Unknown, never a full-world answer.
            assert_eq!(host.get(cell_ref(13, 10), prop).unwrap(), (0, Status::Unsupported));
            assert_eq!(host.get(d_cell, prop).unwrap(), (0, Status::Unsupported));
            let (page, status) = host.find(&query(prop, 1, Area::Map), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![cell_ref(13, 10)]);
            let (page, status) = host.find(&query(prop, 0, Area::Map), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![cell_ref(17, 10), cell_ref(21, 10)]);
            // Revealed-only D and partial-fog E origins are omitted for both Eq1 and Eq0.
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, rect(d_cell)), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
                let (page, status) = host.find(&query(prop, value, rect(e_cell)), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
            // A foreign viewpoint in the query never switches the seat house.
            let mut spoof = query(prop, 1, Area::Map);
            spoof.viewpoint = house_ref(1);
            let (page, status) = host.find(&spoof, 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![cell_ref(13, 10)]);
        }
        assert_eq!(host.get(d_cell, revealed_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(d_cell, visible_prop).unwrap(), (0, Status::Ok));
    });
    // Different seat: Americans see A footprint but have no own/visible base area there.
    for (x, y) in [(13, 10), (14, 10), (13, 11), (14, 11)] {
        sim.fog_mut_for_test().mark_visible_for_owner(americans, x, y);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(1), |host| {
        for prop in [old_prop, known_prop] {
            let (page, status) = host.find(&query(prop, 1, Area::Map), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
            let (page, status) = host.find(&query(prop, 0, Area::Map), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![cell_ref(13, 10)]);
        }
    });
    // Hidden enemy building inside revealed-only fog: both properties answer the same
    // (omitted from Eq1 and Eq0) before and after spawning it.
    let _hidden_site = sim.spawn_object("GAPOWR", "Americans", 26, 10, 0, &rules)
        .expect("hidden enemy building");
    sim.resolve_type_handles(&rules);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [old_prop, known_prop] {
            let (page, status) = host.find(&query(prop, 1, Area::Map), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![cell_ref(13, 10)]);
            let (page, status) = host.find(&query(prop, 0, Area::Map), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![cell_ref(17, 10), cell_ref(21, 10)]);
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, rect(d_cell)), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
    });
    // Reveal D: the enemy building becomes a visible known blocker and only then 0.
    for (x, y) in [(26, 10), (27, 10), (26, 11), (27, 11)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [old_prop, known_prop] {
            let (page, status) = host.find(&query(prop, 1, rect(d_cell)), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
            let (page, status) = host.find(&query(prop, 0, rect(d_cell)), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![d_cell]);
            let (page, status) = host.find(&query(prop, 0, Area::Map), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![cell_ref(17, 10), cell_ref(21, 10), d_cell]);
        }
    });
    // Missing authority is Unknown (omitted from both Eq1 and Eq0), never 0.
    *sim.overlay_grid_mut_for_test() = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [old_prop, known_prop] {
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, Area::Map), 64).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
    });
    let (width, height) = {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        (terrain.width(), terrain.height())
    };
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    *sim.path_grid_mut_for_test() = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [old_prop, known_prop] {
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, Area::Map), 64).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
    });
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(0, 0);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(13, 10), visible_prop).unwrap(), (0, Status::Unsupported));
        for prop in [old_prop, known_prop] {
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, Area::Map), 64).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
    });
    // Old Host / Compatibility lacks KnownPlaceable and answers Unsupported.
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, known_prop));
        assert_eq!(host.get(cell_ref(13, 10), known_prop).unwrap(), (0, Status::Unsupported));
    });
}

/// With Fog of War on, each machine gives the house it draws for a longer
/// sight over explored ground (`prepare_match_fog_view`). The other machines
/// of the match do not have it, so a module that read it would act
/// differently on each and put the match out of sync.
#[test]
fn module_sight_is_the_same_on_every_machine_and_follows_fog_of_war() {
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::vision::SightAdmission;

    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules_ini = clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[BuildingTypes]\n0=YARD\n1=GAPOWR\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [YARD]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nConstructionYard=yes\nBaseNormal=yes\n\
         [GAPOWR]\nOwner=Russians,Americans\nStrength=750\nFoundation=2x2\nAdjacent=20\n",
    ));
    let art = IniFile::from_str("[YARD]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n");
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art)
        .expect("module sight rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x25_002);
    sim.session_mut_for_test().set_game_mode(ScenarioGameMode::Lan);
    sim.session_mut_for_test().game_options_mut_for_test().fog_of_war = true;
    let (overlays, grid) = {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        (
            crate::sim::overlay_grid::OverlayGrid::new(terrain.width(), terrain.height()),
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain),
        )
    };
    *sim.overlay_grid_mut_for_test() = Some(overlays);
    *sim.path_grid_mut_for_test() = Some(std::sync::Arc::new(grid));
    let _yard = sim.spawn_object("YARD", "Russians", 10, 10, 0, &rules).expect("own yard");
    let scout = sim.spawn_object("MTNK", "Russians", 13, 14, 0, &rules).expect("own scout");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    // The site is explored, but the house does not see it now.
    *sim.fog_mut_for_test() = FogState::new(32, 32);
    for (x, y) in [(16, 10), (17, 10), (16, 11), (17, 11)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.fog_mut_for_test()
        .by_owner_mut_for_test()
        .get_mut(&russians)
        .expect("Russian fog plane")
        .clear_all_visible();
    sim.fog_mut_for_test().retain_sight_admission(
        scout,
        russians,
        SightAdmission {
            latched: true,
            owner: russians,
            origin: (13, 14, 0),
            radius: 8,
            cells: vec![(13, 14)],
        },
        false,
    );
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let pid = |name: &str| property_id(name).unwrap_or_else(|| panic!("{name} ABI"));
    let gapowr = type_ref(NAME_TECHNO_TYPE, rules.type_handle("GAPOWR").expect("GAPOWR").0);
    let site = cell_ref(16, 10);
    let query = |name: &str, value: i64, viewpoint: i64| Query {
        scope: SCOPE_CELLS,
        area: Area::Rect { cell: site, width: 1, height: 1 },
        type_ref: gapowr,
        owner: 0,
        viewpoint,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(pid(name)),
            op: Op::Eq,
            value,
        }],
        max_scan: 64,
    };
    let previews = ["Placeable", "KnownPlaceable", "PlacementAdmits", "WallSiteAdmits", "ClearForDeploy"];
    for drawn_here in [false, true] {
        if drawn_here {
            sim.prepare_match_fog_view("Russians", &rules);
        }
        assert_eq!(sim.fog().is_cell_visible(russians, 16, 10), drawn_here);
        sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
            assert_eq!(host.get(site, pid("CellVisible")).unwrap(), (0, Status::Ok));
            assert_eq!(host.get(site, pid("GroundWalkable")).unwrap(), HIDDEN);
            for name in previews {
                for value in [1, 0] {
                    let (page, status) = host.find(&query(name, value, 0), 4).unwrap();
                    assert_eq!(status, Status::Ok);
                    assert!(page.found.is_empty(), "{name} = {value}, drawn here: {drawn_here}");
                }
            }
        });
        // A map asks for the whole map, whatever the house sees.
        sim.with_module_host(&rules, ModuleSource::Map, |host| {
            let (page, status) = host.find(&query("Placeable", 1, house_ref(0)), 4).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(page.found.len(), 1, "drawn here: {drawn_here}");
        });
    }
    // Without Fog of War a player sees explored ground, and so does a bot.
    sim.session_mut_for_test().game_options_mut_for_test().fog_of_war = false;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(site, pid("CellVisible")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(site, pid("GroundWalkable")).unwrap(), (1, Status::Ok));
        for name in previews {
            let (page, status) = host.find(&query(name, 1, 0), 4).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(page.found.len(), 1, "{name} without Fog of War");
        }
    });
}

#[test]
fn standard_gap_abi_building_perimeter_rows_is_own_visible_ring_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [BuildingTypes]\n0=GAPILE\n1=GAPOWR\n\
         [GAPILE]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\n\
         [GAPOWR]\nOwner=Russians,Americans\nStrength=750\nFoundation=2x2\n",
    ), &IniFile::from_str("[GAPILE]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n"))
    .expect("perimeter rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x20_417);
    sim.session_mut_for_test().game_options_mut_for_test().fog_of_war = true;
    let (width, height, mut grid) = {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        (
            terrain.width(),
            terrain.height(),
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain),
        )
    };
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    grid.set_blocked(5, 5, true);
    *sim.path_grid_mut_for_test() = Some(std::sync::Arc::new(grid));
    let own = sim.spawn_object("GAPILE", "Russians", 6, 6, 0, &rules).expect("own perimeter building");
    let foreign = sim.spawn_object("GAPOWR", "Americans", 20, 20, 0, &rules)
        .expect("foreign building");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    // Building at (6,6), 2x2: perimeter ring x=5..8, y=5..8 minus interior
    // x=6..7,y=6..7. (8,8) is remembered/revealed-only, (5,5) is currently
    // visible but non-walkable, interior/outside cells are currently visible.
    let revealed_perimeter: [(u16, u16); 1] = [(8, 8)];
    let current_visible: [(u16, u16); 16] = [
        (5, 5), (6, 5), (7, 5), (8, 5),
        (5, 6), (8, 6),
        (5, 7), (8, 7),
        (5, 8), (6, 8), (7, 8),
        (6, 6), (7, 6), (6, 7), (7, 7),
        (4, 4),
    ];
    for &(x, y) in revealed_perimeter.iter().chain(current_visible.iter()) {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.fog_mut_for_test()
        .by_owner_mut_for_test()
        .get_mut(&russians)
        .expect("Russian fog plane")
        .clear_all_visible();
    for &(x, y) in &current_visible {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let perim_prop = property_id("BuildingPerimeterRows").expect("BuildingPerimeterRows ABI");
    let occ_prop = property_id("OccupiableBuildings").expect("OccupiableBuildings ABI");
    let revealed_prop = property_id("Revealed").expect("Revealed ABI");
    let visible_prop = property_id("CellVisible").expect("CellVisible ABI");
    let query = |prop: i32, value: i64, area: Area, viewpoint: i64| Query {
        scope: SCOPE_CELLS,
        area,
        type_ref: 0,
        owner: 0,
        viewpoint,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 2048,
    };
    let refs = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    let rect = |cell| Area::Rect { cell, width: 1, height: 1 };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, perim_prop));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, occ_prop));
        // Direct get has no own-building viewpoint object: Unknown.
        assert_eq!(host.get(cell_ref(6, 5), perim_prop).unwrap(), (0, Status::Unsupported));
        let (page, status) = host.find(&query(perim_prop, 1, Area::Map, own as i64), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(
            refs(page),
            vec![
                cell_ref(6, 5), cell_ref(7, 5), cell_ref(8, 5),
                cell_ref(5, 6), cell_ref(8, 6),
                cell_ref(5, 7), cell_ref(8, 7),
                cell_ref(5, 8), cell_ref(6, 8), cell_ref(7, 8),
            ]
        );
        let (page, status) = host.find(&query(perim_prop, 0, Area::Map, own as i64), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(
            refs(page),
            vec![
                cell_ref(4, 4), cell_ref(5, 5),
                cell_ref(6, 6), cell_ref(7, 6),
                cell_ref(6, 7), cell_ref(7, 7),
            ]
        );
        // Revealed-only perimeter cell is HIDDEN for both Eq1 and Eq0.
        assert_eq!(host.get(cell_ref(8, 8), revealed_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(8, 8), visible_prop).unwrap(), (0, Status::Ok));
        for value in [1, 0] {
            let (page, status) = host.find(&query(perim_prop, value, rect(cell_ref(8, 8)), own as i64), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
        }
        // A foreign house or foreign object viewpoint never reveals rows.
        for viewpoint in [house_ref(1), foreign as i64] {
            for value in [1, 0] {
                let (page, status) = host.find(&query(perim_prop, value, Area::Map, viewpoint), 64).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
    });
    // Missing ground grid authority is Unknown, never a false 0/1.
    *sim.path_grid_mut_for_test() = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for value in [1, 0] {
            let (page, status) = host.find(&query(perim_prop, value, Area::Map, own as i64), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
        }
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, perim_prop));
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, occ_prop));
        assert_eq!(host.get(cell_ref(6, 5), perim_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(legacy_own as i64, occ_prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_gap_abi_occupiable_buildings_is_own_room_only() {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [BuildingTypes]\n0=GARR\n1=GAZERO\n2=GAPLAIN\n\
         [GARR]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\nCanBeOccupied=yes\nMaxNumberOccupants=5\n\
         [GAZERO]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\nCanBeOccupied=yes\nMaxNumberOccupants=0\n\
         [GAPLAIN]\nOwner=Russians,Americans\nStrength=500\nFoundation=1x1\n",
    )))
    .expect("occupiable rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x20_420);
    let own_room = sim.spawn_object("GARR", "Russians", 10, 10, 0, &rules).expect("own occupiable");
    let own_zero = sim.spawn_object("GAZERO", "Russians", 4, 4, 0, &rules).expect("own zero-room");
    let own_plain = sim.spawn_object("GAPLAIN", "Russians", 5, 5, 0, &rules).expect("own plain");
    let own_tank = sim.spawn_object("MTNK", "Russians", 6, 6, 0, &rules).expect("own tank");
    let foreign_visible = sim.spawn_object("GARR", "Americans", 20, 20, 0, &rules)
        .expect("visible foreign occupiable");
    let foreign_hidden = sim.spawn_object("GARR", "Americans", 20, 21, 0, &rules)
        .expect("hidden foreign occupiable");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("OccupiableBuildings").expect("OccupiableBuildings ABI");
    let query = |value: i64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 1024,
    };
    let keys = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        let mut keys: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        keys.sort();
        keys
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(own_room as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_zero as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_plain as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_tank as i64, prop).unwrap(), (0, Status::Ok));
        // Foreign visible structures never expose occupancy/room; hidden ones are Gone.
        assert_eq!(host.get(foreign_visible as i64, prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(foreign_hidden as i64, prop).unwrap(), (0, Status::Gone));
        let (page, status) = host.find(&query(1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(keys(page), vec![own_room as i64]);
        let mut expected_zero = vec![own_zero as i64, own_plain as i64, own_tank as i64];
        expected_zero.sort();
        let (page, status) = host.find(&query(0), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(keys(page), expected_zero);
    });
    // A dead own structure is not occupiable (0, not Unknown).
    sim.entities_mut_for_test()
        .health_mut_for_test(own_room)
        .expect("occupiable health")
        .set_for_test(0);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own_room as i64, prop).unwrap(), (0, Status::Ok));
        let (page, status) = host.find(&query(1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(keys(page).is_empty());
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_gap_abi_clear_wall_placement_previews_are_visible_footprint_safe() {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules_ini = clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[BuildingTypes]\n0=YARD\n1=GAPOWR\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [YARD]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nConstructionYard=yes\nBaseNormal=yes\n\
         [GAPOWR]\nOwner=Russians,Americans\nStrength=750\nFoundation=2x2\nAdjacent=20\n",
    ));
    let art = IniFile::from_str("[YARD]\nFoundation=2x2\n[GAPOWR]\nFoundation=2x2\n");
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art)
        .expect("preview rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x20_418);
    sim.session_mut_for_test().game_options_mut_for_test().fog_of_war = true;
    let (width, height, mut grid) = {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        (
            terrain.width(),
            terrain.height(),
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain),
        )
    };
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    // C footprint: visible non-walkable ground.
    grid.set_blocked(21, 10, true);
    *sim.path_grid_mut_for_test() = Some(std::sync::Arc::new(grid));
    let _yard = sim.spawn_object("YARD", "Russians", 10, 10, 0, &rules).expect("own yard");
    let _blocker = sim.spawn_object("MTNK", "Americans", 18, 10, 0, &rules)
        .expect("visible enemy blocker");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let all_fog_cells: [(u16, u16); 20] = [
        (13, 10), (14, 10), (13, 11), (14, 11),
        (17, 10), (18, 10), (17, 11), (18, 11),
        (21, 10), (22, 10), (21, 11), (22, 11),
        (26, 10), (27, 10), (26, 11), (27, 11),
        (29, 10), (30, 10), (29, 11), (30, 11),
    ];
    for &(x, y) in &all_fog_cells {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.fog_mut_for_test()
        .by_owner_mut_for_test()
        .get_mut(&russians)
        .expect("Russian fog plane")
        .clear_all_visible();
    let current_visible: [(u16, u16); 15] = [
        (13, 10), (14, 10), (13, 11), (14, 11),
        (17, 10), (18, 10), (17, 11), (18, 11),
        (21, 10), (22, 10), (21, 11), (22, 11),
        (29, 10), (30, 10), (29, 11),
    ];
    for &(x, y) in &current_visible {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let perim_prop = property_id("BuildingPerimeterRows").expect("BuildingPerimeterRows ABI");
    let clear_prop = property_id("ClearForDeploy").expect("ClearForDeploy ABI");
    let wall_prop = property_id("WallSiteAdmits").expect("WallSiteAdmits ABI");
    let occ_prop = property_id("OccupiableBuildings").expect("OccupiableBuildings ABI");
    let place_prop = property_id("PlacementAdmits").expect("PlacementAdmits ABI");
    let revealed_prop = property_id("Revealed").expect("Revealed ABI");
    let visible_prop = property_id("CellVisible").expect("CellVisible ABI");
    let gapowr_ref = type_ref(
        NAME_TECHNO_TYPE,
        rules.type_handle("GAPOWR").expect("GAPOWR type handle").0,
    );
    let query = |prop: i32, value: i64, area: Area, viewpoint: i64| Query {
        scope: SCOPE_CELLS,
        area,
        type_ref: gapowr_ref,
        owner: 0,
        viewpoint,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 2048,
    };
    let refs = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    let rect = |cell| Area::Rect { cell, width: 1, height: 1 };
    let a_cell = cell_ref(13, 10);
    let d_cell = cell_ref(26, 10);
    let e_cell = cell_ref(29, 10);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [clear_prop, wall_prop, place_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            // Direct get has no query placing type: Unknown, never a preview.
            assert_eq!(host.get(a_cell, prop).unwrap(), (0, Status::Unsupported));
            assert_eq!(host.get(d_cell, prop).unwrap(), (0, Status::Unsupported));
            let (page, status) = host.find(&query(prop, 1, Area::Map, 0), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![a_cell]);
            let (page, status) = host.find(&query(prop, 0, Area::Map, 0), 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![cell_ref(17, 10), cell_ref(21, 10)]);
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, rect(d_cell), 0), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
                let (page, status) = host.find(&query(prop, value, rect(e_cell), 0), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
            // A foreign house viewpoint is normalized to the seat house and
            // never switches ownership; it returns the seat's own result.
            for (value, expected) in [
                (1, vec![a_cell]),
                (0, vec![cell_ref(17, 10), cell_ref(21, 10)]),
            ] {
                let (page, status) = host.find(&query(prop, value, Area::Map, house_ref(1)), 64).unwrap();
                assert_eq!(status, Status::Ok);
                assert_eq!(refs(page), expected);
            }
        }
        assert_eq!(host.get(d_cell, revealed_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(d_cell, visible_prop).unwrap(), (0, Status::Ok));
    });
    let saved_grid = sim.path_grid_mut_for_test().clone();
    // Missing overlay authority is Unknown (omitted from Eq1 and Eq0), never 0.
    *sim.overlay_grid_mut_for_test() = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [clear_prop, wall_prop, place_prop] {
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, rect(a_cell), 0), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
    });
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    *sim.path_grid_mut_for_test() = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [clear_prop, wall_prop, place_prop] {
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, rect(a_cell), 0), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
    });
    *sim.path_grid_mut_for_test() = saved_grid;
    // A cloaked enemy on an otherwise clear site blocks it as any unit does:
    // an answer of its own would tell the bot that the unit is there.
    let cloaked = sim.spawn_object("MTNK", "Americans", 13, 10, 0, &rules)
        .expect("cloaked occupant");
    {
        let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
        cloak.set_state_for_test(2);
        sim.entities_mut_for_test()
            .set_cloak_for_test(cloaked, Some(cloak));
    }
    sim.resolve_type_handles(&rules);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [clear_prop, wall_prop, place_prop] {
            for (value, expected) in [(1, vec![]), (0, vec![a_cell])] {
                let (page, status) = host.find(&query(prop, value, rect(a_cell), 0), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert_eq!(refs(page), expected);
            }
        }
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [perim_prop, clear_prop, wall_prop, place_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(a_cell, prop).unwrap(), (0, Status::Unsupported));
        }
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, occ_prop));
        assert_eq!(host.get(legacy_own as i64, occ_prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_gap_abi_clear_for_deploy_uses_native_shifted_origin() {
    let rules_ini = clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [BuildingTypes]\n0=GABIG\n1=GAPOWR\n\
         [GABIG]\nOwner=Russians,Americans\nStrength=1000\nFoundation=3x3\n\
         [GAPOWR]\nOwner=Russians,Americans\nStrength=750\nFoundation=2x2\n",
    );
    let art = IniFile::from_str("[GABIG]\nFoundation=3x3\n[GAPOWR]\nFoundation=2x2\n");
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art)
        .expect("deploy origin rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x20_419);
    let (width, height, grid) = {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        (
            terrain.width(),
            terrain.height(),
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain),
        )
    };
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    *sim.path_grid_mut_for_test() = Some(std::sync::Arc::new(grid));
    let russians = sim.interner().get("Russians").expect("Russians");
    // Visible 3x3 footprint at origin (12,9): queried unit cell (13,10) must
    // shift NW to (12,9) because the foundation is >2 in each axis. The
    // unshifted footprint (13..15,10..12) stays mostly fogged.
    let visible: [(u16, u16); 13] = [
        (12, 9), (13, 9), (14, 9),
        (12, 10), (13, 10), (14, 10),
        (12, 11), (13, 11), (14, 11),
        (20, 20), (21, 20), (20, 21), (21, 21),
    ];
    for &(x, y) in &visible {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("ClearForDeploy").expect("ClearForDeploy ABI");
    let big_ref = type_ref(
        NAME_TECHNO_TYPE,
        rules.type_handle("GABIG").expect("GABIG type handle").0,
    );
    let small_ref = type_ref(
        NAME_TECHNO_TYPE,
        rules.type_handle("GAPOWR").expect("GAPOWR type handle").0,
    );
    let query = |type_ref: i64, value: i64, cell: i64| Query {
        scope: SCOPE_CELLS,
        area: Area::Rect { cell, width: 1, height: 1 },
        type_ref,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 64,
    };
    let refs = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let shifted = cell_ref(13, 10);
        let (page, status) = host.find(&query(big_ref, 1, shifted), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![shifted]);
        let (page, status) = host.find(&query(big_ref, 0, shifted), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        // 2x2 foundation keeps the queried cell itself as origin.
        let small = cell_ref(20, 20);
        let (page, status) = host.find(&query(small_ref, 1, small), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![small]);
        let (page, status) = host.find(&query(small_ref, 0, small), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        // Partial-fog 2x2 footprint is HIDDEN, omitted from Eq1/Eq0.
        let partial = cell_ref(21, 21);
        for value in [1, 0] {
            let (page, status) = host.find(&query(small_ref, value, partial), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
        }
        // Native wrapping step at map origin lands off-map: safe 0, not Unknown.
        let origin = cell_ref(0, 0);
        let (page, status) = host.find(&query(big_ref, 0, origin), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![origin]);
        let (page, status) = host.find(&query(big_ref, 1, origin), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
    });
}

#[test]
fn standard_f3_errand_effect_events_are_own_seat_exact_and_acl_filtered() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::{
        EVENT_BOMB_EXPLODED as BOMB, EVENT_C4_EXPLODED as C4_E, EVENT_C4_PLANTED as C4_P,
        EVENT_SUICIDE_DETONATED as SUICIDE,
    };
    const KINDS: [(i32, i32); 4] = [(SUICIDE, 970), (BOMB, 971), (C4_P, 972), (C4_E, 973)];
    assert_eq!((SUICIDE, BOMB, C4_P, C4_E), (1070, 1071, 1072, 1073));
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let source = ModuleSource::Bot(0);
    scene
        .sim
        .install_ext_module(&scene.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("guest installs");
    scene.sim.with_module_host(&scene.rules, source, |host| {
        for (kind, key) in KINDS {
            assert!(host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, kind));
            assert_eq!(
                host.trigger_create(&recording_trigger(house_ref(0), kind, key)).unwrap().1,
                Status::Ok
            );
            assert_eq!(
                host.trigger_create(&recording_trigger(house_ref(1), kind, key + 10)).unwrap().1,
                Status::Refused
            );
        }
    });
    // Source-side target observability: own or current visible non-disguised only.
    assert!(scene.sim.errand_effect_observable_for_test(&scene.rules, scene.own, scene.own));
    assert!(scene.sim.errand_effect_observable_for_test(&scene.rules, scene.own, scene.visible_enemy));
    assert!(!scene.sim.errand_effect_observable_for_test(&scene.rules, scene.own, scene.hidden_enemy));
    let frame = scene.sim.session().binary_frame() as i32;
    let mtnk_id = scene.rules.type_handle("MTNK").expect("MTNK type").0 as i32;
    let mut effects = crate::sim::world::FrameEffects::empty();
    for (kind, _key) in KINDS {
        scene.sim.raise_module_event(
            &scene.rules,
            &mut effects,
            ModuleEvent {
                house: Some(0),
                other: scene.visible_enemy,
                id: mtnk_id,
                cell: Some((6, 6)),
                value: 0,
                value2: 0,
                ..ModuleEvent::new(kind, scene.own)
            },
        );
    }
    // Illegal payloads are filtered: foreign house, zero actor/target, bad type,
    // missing cell, nonzero reserved values, and a non-errand event kind.
    let bad = [
        (SUICIDE, Some(1), scene.own, scene.visible_enemy, mtnk_id, Some((6, 6)), 0, 0),
        (BOMB, Some(0), 0, scene.visible_enemy, mtnk_id, Some((6, 6)), 0, 0),
        (C4_P, Some(0), scene.own, 0, mtnk_id, Some((6, 6)), 0, 0),
        (C4_E, Some(0), scene.own, scene.visible_enemy, -1, Some((6, 6)), 0, 0),
        (SUICIDE, Some(0), scene.own, scene.visible_enemy, mtnk_id, None, 0, 0),
        (BOMB, Some(0), scene.own, scene.visible_enemy, mtnk_id, Some((6, 6)), 1, 0),
        (C4_P, Some(0), scene.own, scene.visible_enemy, mtnk_id, Some((6, 6)), 0, -1),
        (1004, Some(0), scene.own, scene.visible_enemy, mtnk_id, Some((6, 6)), 0, 0),
    ];
    for (kind, house, subject, other, id, cell, value, value2) in bad {
        scene.sim.raise_module_event(
            &scene.rules,
            &mut effects,
            ModuleEvent {
                house,
                other,
                id,
                cell,
                value,
                value2,
                ..ModuleEvent::new(kind, subject)
            },
        );
    }
    let count = scene.sim.module_triggers_mut().prepare_delivery(source);
    let records = scene.sim.module_triggers_mut().take(source, count);
    assert_eq!(records.len(), 4, "{records:?}");
    for (kind, _key) in KINDS {
        let record = records.iter().find(|r| r.kind == kind).expect("errand record");
        assert_eq!(
            (record.subject, record.other, record.house, record.id, record.cell, record.value, record.value2, record.frame),
            (scene.own as i64, scene.visible_enemy as i64, house_ref(0), mtnk_id, cell_ref(6, 6), 0, 0, frame)
        );
        assert_eq!((record.projectile, record.modifier), (0, 0));
    }
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy
        .sim
        .install_ext_module(&legacy.rules, source, &wat::parse_str("(module)").unwrap())
        .expect("legacy guest installs");
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        for (kind, key) in KINDS {
            assert!(!host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT, kind));
            assert_eq!(
                host.trigger_create(&recording_trigger(house_ref(0), kind, key)).unwrap().1,
                Status::Unsupported
            );
        }
    });
}


#[test]
fn standard_engineer_repair_receipt_is_house_only_and_payload_checked() {
    use crate::sim::ext_modules::ModuleEvent;
    use vera20k_wasm_ext::triggers::EVENT_ENGINEER_REPAIRED as REPAIRED;
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let source = ModuleSource::Bot(0);
    scene.sim.install_ext_module(&scene.rules,source,&wat::parse_str("(module)").unwrap()).unwrap();
    let actor=scene.own;
    scene.sim.with_module_host(&scene.rules,source,|host| {
        let (trigger,status)=host.trigger_create(&recording_trigger(house_ref(0),REPAIRED,974)).unwrap();
        assert_eq!(status,Status::Ok);
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(1),REPAIRED,975)).unwrap().1,Status::Refused);
        // It is a receipt, not a subject-binding route; no last-unbind widening.
        assert_ne!(host.trigger_bind(trigger,actor as i64).unwrap(),Status::Ok);
    });
    let id = scene.rules.type_handle("MTNK").unwrap().0 as i32;
    let valid = ModuleEvent {house:Some(0),other:scene.visible_enemy,id,
        cell:Some((6,6)),value:i64::from(id),value2:house_ref(1),
        ..ModuleEvent::new(REPAIRED,scene.own)};
    let mut effects=crate::sim::world::FrameEffects::empty();
    // This fixture exercises routing/normalization only, not the native
    // producer, which is covered in the paid Walk arrival fixture.
    for event in [ModuleEvent {house:Some(1),..valid},ModuleEvent {other:0,..valid},
        ModuleEvent {subject:0,..valid},ModuleEvent {other:scene.own,..valid},
        ModuleEvent {value:-1,..valid},ModuleEvent {value2:1,..valid},
        ModuleEvent {cell:None,..valid},valid] {
        scene.sim.raise_module_event(&scene.rules,&mut effects,event);
    }
    let n=scene.sim.module_triggers_mut().prepare_delivery(source);
    let records=scene.sim.module_triggers_mut().take(source,n);
    assert_eq!(records.len(),1);
    let r=&records[0];
    assert_eq!((r.kind,r.subject,r.other,r.house,r.id,r.cell,r.value,r.value2),
        (REPAIRED,scene.own as i64,scene.visible_enemy as i64,house_ref(0),id,
         cell_ref(6,6),i64::from(id),house_ref(1)));
    let mut legacy=arena(BotSeatPolicy::Compatibility);
    legacy.sim.install_ext_module(&legacy.rules,source,&wat::parse_str("(module)").unwrap()).unwrap();
    legacy.sim.with_module_host(&legacy.rules,source,|host| {
        assert!(!host.has_kind(vera20k_wasm_ext::triggers::TABLE_EVENT,REPAIRED));
        assert_eq!(host.trigger_create(&recording_trigger(house_ref(0),REPAIRED,974)).unwrap().1,Status::Unsupported);
    });
}

fn observation_rules() -> crate::rules::ruleset::RuleSet {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Warheads]\n0=AP\n1=NukeCarrierWH\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n[NukeCarrierWH]\nNukeMaker=yes\n\
         [Weapons]\n0=Cannon\n1=OccupyGun\n\
         [Cannon]\nDamage=50\nROF=30\nRange=5\nWarhead=AP\nProjectile=Shell\n\
         [OccupyGun]\nDamage=20\nROF=30\nRange=6\nWarhead=AP\nProjectile=Shell\n\
         [Projectiles]\n0=Shell\n[Shell]\nInviso=yes\nAG=yes\nAA=no\n\
         [VehicleTypes]\n0=MTNK\n1=IMMUNE\n\
         [MTNK]\nStrength=300\nSpeed=4\nPrimary=Cannon\n{drive}\
         [IMMUNE]\nStrength=300\nSpeed=4\nPrimary=Cannon\nImmuneToPsionics=yes\n{drive}\
         [BuildingTypes]\n0=GARR\n1=WARFACT\n2=REPAIR\n\
         [GARR]\nStrength=500\nFoundation=1x1\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=5\nPrimary=OccupyGun\n\
         [WARFACT]\nStrength=1000\nFoundation=1x1\nWeaponsFactory=yes\n\
         [REPAIR]\nStrength=1000\nFoundation=2x2\nUnitRepair=yes\n"
    ))).expect("observation rules")
}

struct ObservedArena {
    sim: Simulation,
    rules: crate::rules::ruleset::RuleSet,
    own: u64,
    hidden_enemy: u64,
    visible_enemy: u64,
    immune: u64,
    factory: u64,
    repair: u64,
    garrison: u64,
}

fn observed_arena(policy: BotSeatPolicy) -> ObservedArena {
    let rules = observation_rules();
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x51A8);
    let own = sim.spawn_object("MTNK", "Russians", 4, 4, 0, &rules).expect("own tank");
    let hidden_enemy = sim.spawn_object("MTNK", "Americans", 10, 10, 0, &rules).expect("hidden enemy");
    let visible_enemy = sim.spawn_object("MTNK", "Americans", 6, 6, 0, &rules).expect("visible enemy");
    let immune = sim.spawn_object("IMMUNE", "Russians", 10, 4, 0, &rules).expect("immune tank");
    let factory = sim.spawn_object("WARFACT", "Russians", 14, 4, 0, &rules).expect("own war factory");
    let repair = sim.spawn_object("REPAIR", "Russians", 4, 12, 0, &rules).expect("own repair bay");
    let garrison = sim.spawn_object("GARR", "Russians", 14, 12, 0, &rules).expect("own garrison");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let mut fog = FogState::new(32, 32);
    fog.mark_visible_for_owner(russians, 4, 4);
    fog.mark_visible_for_owner(russians, 6, 6);
    *sim.fog_mut_for_test() = fog;
    assert!(sim.ext_modules_mut().claims_mut_for_test()
        .seat_bot_with_policy_for_test(0, 0, policy));
    ObservedArena { sim, rules, own, hidden_enemy, visible_enemy, immune, factory, repair, garrison }
}

#[test]
fn standard_public_weapon_and_garrison_observations_follow_seat_sight() {
    let mut scene = observed_arena(BotSeatPolicy::StandardPlayer);
    let (own, hidden, visible, garrison) =
        (scene.own, scene.hidden_enemy, scene.visible_enemy, scene.garrison);
    let source = ModuleSource::Bot(0);
    let weapon = scene.rules.weapon_index("Cannon").expect("Cannon") as i64;
    scene.sim.with_module_host(&scene.rules, source, |host| {
        let active = property_id("ActiveWeapon").expect("ActiveWeapon");
        let reach = property_id("OccupiedReach").expect("OccupiedReach");
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, active));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, reach));
        assert_eq!(host.get(own as i64, active).unwrap(), (weapon, Status::Ok));
        // Own-only contract (critic F1): a seen enemy never exposes its
        // selected weapon or occupant-derived garrison reach.
        assert_eq!(host.get(visible as i64, active).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, active).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(own as i64, reach).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible as i64, reach).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, reach).unwrap(), (0, Status::Gone));
    });
    // A real occupant container arms the own building; its reach is the
    // native garrison-gun reach, not a type-level guess or occupant list.
    {
        let building = scene
            .sim
            .entities_mut_for_test()
            .hot_slot_mut_for_test(garrison)
            .expect("garrison row")
            .0;
        building
            .passenger_role_mut_for_test()
            .occupants_mut()
            .add_for_test(own);
    }
    let expected = crate::sim::combat::combat_weapon::occupied_reach_cells(
        scene.rules.object("GARR").expect("GARR"),
        &scene.rules,
    ) as i64;
    assert!(expected > 0);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        let reach = property_id("OccupiedReach").expect("OccupiedReach");
        assert_eq!(host.get(garrison as i64, reach).unwrap(), (expected, Status::Ok));
    });
    // A seen enemy occupied garrison must not reveal its weapon or that it is
    // occupied: the own-only gate answers HIDDEN even when it is in sight.
    let foreign_garrison = scene
        .sim
        .spawn_object("GARR", "Americans", 20, 4, 0, &scene.rules)
        .expect("foreign garrison");
    scene.sim.resolve_type_handles(&scene.rules);
    let russians = scene.sim.interner().get("Russians").expect("Russians");
    scene.sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 4);
    let foreign_occupant = scene.visible_enemy;
    {
        let building = scene
            .sim
            .entities_mut_for_test()
            .hot_slot_mut_for_test(foreign_garrison)
            .expect("foreign garrison row")
            .0;
        building
            .passenger_role_mut_for_test()
            .occupants_mut()
            .add_for_test(foreign_occupant);
    }
    scene.sim.with_module_host(&scene.rules, source, |host| {
        let active = property_id("ActiveWeapon").expect("ActiveWeapon");
        let reach = property_id("OccupiedReach").expect("OccupiedReach");
        assert_eq!(host.get(foreign_garrison as i64, reach).unwrap(), HIDDEN);
        assert_eq!(host.get(foreign_garrison as i64, active).unwrap(), HIDDEN);
    });
    let mut legacy = observed_arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    let legacy_weapon = legacy.rules.weapon_index("Cannon").expect("Cannon") as i64;
    assert_eq!(weapon, legacy_weapon);
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        assert_eq!(
            host.get(legacy_own as i64, property_id("ActiveWeapon").expect("ActiveWeapon")).unwrap(),
            (legacy_weapon, Status::Ok),
        );
    });
}

#[test]
fn standard_own_control_and_service_observations_are_private() {
    let mut scene = observed_arena(BotSeatPolicy::StandardPlayer);
    let (own, hidden, visible, immune, factory, repair) = (
        scene.own,
        scene.hidden_enemy,
        scene.visible_enemy,
        scene.immune,
        scene.factory,
        scene.repair,
    );
    let source = ModuleSource::Bot(0);
    let own_only = [
        "Controller",
        "ControlledByOwn",
        "ControlImmune",
        "FactoryHandoff",
        "RepairBay",
        "Repairing",
        "Warping",
        "InvulnerabilityLeft",
    ];
    for name in own_only {
        let prop = property_id(name).expect(name);
        scene.sim.with_module_host(&scene.rules, source, |host| {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop), "{name}");
            assert_eq!(host.get(own as i64, prop).unwrap(), (0, Status::Ok), "{name} own default");
            assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone), "{name} hidden");
            assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN, "{name} seen foreign");
        });
    }
    // A foreign controller is never named and cannot claim own control.
    let (own_entity, _) = scene
        .sim
        .entities_mut_for_test()
        .hot_slot_mut_for_test(own)
        .expect("own row");
    own_entity.seldom.mind_control.set_controller_for_test(Some(hidden));
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, property_id("Controller").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("ControlledByOwn").unwrap()).unwrap(), (0, Status::Ok));
    });
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(own)
        .unwrap()
        .seldom
        .mind_control
        .set_controller_for_test(Some(factory));
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, property_id("Controller").unwrap()).unwrap(), (factory as i64, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("ControlledByOwn").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(immune as i64, property_id("ControlImmune").unwrap()).unwrap(), (1, Status::Ok));
    });
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(own)
        .unwrap()
        .seldom
        .mind_control
        .set_controller_for_test(None);
    // Factory handoff follows the live radio/tether producer, not a timer.
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, property_id("FactoryHandoff").unwrap()).unwrap(), (0, Status::Ok));
    });
    let slot = scene
        .sim
        .entities_mut_for_test()
        .get_mut(own)
        .unwrap()
        .seldom
        .radio_contacts
        .insert(factory);
    assert_eq!(slot, Some(0));
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, property_id("FactoryHandoff").unwrap()).unwrap(), (factory as i64, Status::Ok));
    });
    assert_eq!(
        scene.sim.entities_mut_for_test().get_mut(own).unwrap().seldom.radio_contacts.remove(factory),
        Some(0),
    );
    // Critic F3: a foreign/hidden war factory in the handoff contact slot is
    // never returned as a handle and must not lock ordinary own orders.
    let foreign_factory = scene
        .sim
        .spawn_object("WARFACT", "Americans", 20, 4, 0, &scene.rules)
        .expect("foreign war factory");
    scene.sim.resolve_type_handles(&scene.rules);
    assert_eq!(
        scene.sim.entities_mut_for_test().get_mut(own).unwrap().seldom.radio_contacts.insert(foreign_factory),
        Some(0),
    );
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, property_id("FactoryHandoff").unwrap()).unwrap(), (0, Status::Ok));
    });
    assert_eq!(
        scene.sim.entities_mut_for_test().get_mut(own).unwrap().seldom.radio_contacts.remove(foreign_factory),
        Some(0),
    );
    // Two-sided repair contact; only an effective Repair/Sleep mission is service.
    assert_eq!(
        scene.sim.entities_mut_for_test().get_mut(own).unwrap().seldom.radio_contacts.insert(repair),
        Some(0),
    );
    assert_eq!(
        scene.sim.entities_mut_for_test().get_mut(repair).unwrap().seldom.radio_contacts.insert(own),
        Some(0),
    );
    {
        let (_, mut hot) = scene.sim.entities_mut_for_test().hot_slot_mut_for_test(own).unwrap();
        use crate::sim::mission::{MissionId, MissionType};
        hot.mission_mut()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    }
    {
        let (_, mut hot) = scene.sim.entities_mut_for_test().hot_slot_mut_for_test(repair).unwrap();
        use crate::sim::mission::{MissionId, MissionType};
        hot.mission_mut()
            .set_current_for_test(MissionId::from_known(MissionType::Guard), 0);
    }
    scene.sim.with_module_host(&scene.rules, source, |host| {
        let bay = property_id("RepairBay").unwrap();
        let repairing = property_id("Repairing").unwrap();
        assert_eq!(host.get(own as i64, bay).unwrap(), (repair as i64, Status::Ok));
        assert_eq!(host.get(repair as i64, bay).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, repairing).unwrap(), (0, Status::Ok));
    });
    {
        let (_, mut hot) = scene.sim.entities_mut_for_test().hot_slot_mut_for_test(own).unwrap();
        use crate::sim::mission::{MissionId, MissionType};
        hot.mission_mut()
            .set_current_for_test(MissionId::from_known(MissionType::Sleep), 0);
    }
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, property_id("Repairing").unwrap()).unwrap(), (1, Status::Ok));
    });
    // Native Iron Curtain timer is exact own state and expires to zero.
    let frame = scene.sim.session().binary_frame();
    let object = scene.rules.object("MTNK").expect("MTNK");
    crate::sim::test_hooks::techno_iron_curtain_for_test(
        scene.sim.entities_mut_for_test(),
        own,
        Some(object),
        frame,
        120,
        crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
        false,
    );
    let expected = scene.sim.entities().ares_curtain_time_left(own, frame) as i64;
    assert!(expected > 0);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(
            host.get(own as i64, property_id("InvulnerabilityLeft").unwrap()).unwrap(),
            (expected, Status::Ok),
        );
        assert_eq!(host.get(visible as i64, property_id("InvulnerabilityLeft").unwrap()).unwrap(), HIDDEN);
    });
    let legacy = observed_arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    let mut legacy = legacy;
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        for name in own_only {
            let prop = property_id(name).expect(name);
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop), "{name}");
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported), "{name}");
        }
    });
}
#[test]
fn standard_building_repairing_is_own_structure_switch_only() {
    let mut scene = observed_arena(BotSeatPolicy::StandardPlayer);
    let (own, own_building) = (scene.own, scene.repair);
    let visible_foreign = scene
        .sim
        .spawn_object("WARFACT", "Americans", 20, 4, 0, &scene.rules)
        .expect("foreign visible building");
    let hidden_foreign = scene
        .sim
        .spawn_object("WARFACT", "Americans", 20, 20, 0, &scene.rules)
        .expect("foreign hidden building");
    scene.sim.resolve_type_handles(&scene.rules);
    let russians = scene.sim.interner().get("Russians").expect("Russians");
    scene
        .sim
        .fog_mut_for_test()
        .mark_visible_for_owner(russians, 20, 4);
    // Foreign switch is on too: it must remain hidden from this seat.
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(visible_foreign)
        .unwrap()
        .building
        .repairing
        .start();
    let prop = property_id("BuildingRepairing").expect("BuildingRepairing ABI");
    let source = ModuleSource::Bot(0);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(own_building as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(visible_foreign as i64, prop).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden_foreign as i64, prop).unwrap(), (0, Status::Gone));
    });
    // The real native repair byte drives the own answer (both directions),
    // independent of health and of the vehicle Repairing/RepairBay pair.
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(own_building)
        .unwrap()
        .building
        .repairing
        .start();
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own_building as i64, prop).unwrap(), (1, Status::Ok));
    });
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(own_building)
        .unwrap()
        .building
        .repairing
        .stop();
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own_building as i64, prop).unwrap(), (0, Status::Ok));
    });
    let mut legacy = observed_arena(BotSeatPolicy::Compatibility);
    let legacy_building = legacy.repair;
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_building as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_public_projectile_observations_are_visible_only() {
    use crate::sim::projectile::{
        ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload, ProjectileSpawn,
        ProjectileTarget, ProjectileTrajectory, ProjectileVelocity, ProjectileVisualState,
        TargetExpiryPolicy,
    };
    let mut scene = observed_arena(BotSeatPolicy::StandardPlayer);
    let (own, hidden) = (scene.own, scene.hidden_enemy);
    let warhead = scene.sim.interner_mut_for_test().intern("AP");
    let spawn = |sim: &mut Simulation, id: u64, source: u64, rx: u16, ry: u16, tx: u16, ty: u16, homing: bool| {
        let origin = ProjectileCoord::new(i32::from(rx) * 256 + 128, i32::from(ry) * 256 + 128, 300);
        sim.projectiles_mut_for_test().spawn(id, ProjectileSpawn {
            native_unique_id: 0,
            line_trail: None,
            flat: false,
            source_id: source,
            origin,
            target: ProjectileTarget::Cell { rx: tx, ry: ty },
            initial_target_position: ProjectileCoord::new(i32::from(tx) * 256, i32::from(ty) * 256, 0),
            payload: ProjectilePayload::new(30, warhead, None, false),
            speed_leptons_per_frame: 64,
            velocity: ProjectileVelocity::new(64, 0, 0),
            trajectory: ProjectileTrajectory::Straight,
            guidance: None,
            visual: ProjectileVisualState::new(0, 0, 0),
            arm_frames: 0,
            fuse_frames: None,
            ranged_fuse: false,
            tracks_target: homing,
            target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
            collision: ProjectileCollisionPolicy::NONE,
        });
        assert!(sim.register_projectile(id, false));
    };
    spawn(&mut scene.sim, 9_001, own, 6, 6, 20, 20, true);
    spawn(&mut scene.sim, 9_002, hidden, 6, 6, 20, 20, false);
    spawn(&mut scene.sim, 9_003, hidden, 20, 20, 20, 20, false);
    spawn(&mut scene.sim, 9_004, hidden, 6, 6, 6, 6, false);
    let source = ModuleSource::Bot(0);
    let impact = property_id("ImpactCell").expect("ImpactCell");
    let homing = property_id("Homing").expect("Homing");
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, impact));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, homing));
        assert_eq!(host.get(9_001, impact).unwrap(), (cell_ref(20, 20), Status::Ok));
        assert_eq!(host.get(9_001, homing).unwrap(), (1, Status::Ok));
        // Critic F7: a visible enemy bullet aimed into fog must not reveal
        // its hidden landing/target cell.
        assert_eq!(host.get(9_002, impact).unwrap(), HIDDEN);
        assert_eq!(host.get(9_002, homing).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(9_003, impact).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(9_003, homing).unwrap(), (0, Status::Gone));
        // A visible enemy bullet whose aimed cell is in current sight answers
        // that public cell (still not its source or target object).
        assert_eq!(host.get(9_004, impact).unwrap(), (cell_ref(6, 6), Status::Ok));
        assert_eq!(host.get(9_004, homing).unwrap(), (0, Status::Ok));
        // A seen enemy bullet still hides its source and target.
        assert_eq!(host.get(9_002, property_id("Source").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(9_002, property_id("Target").unwrap()).unwrap(), HIDDEN);
        let query = Query {
            scope: vera20k_wasm_ext::SCOPE_PROJECTILES,
            area: Area::Map, type_ref: 0, owner: 0, viewpoint: 0, after: 0,
            clauses: Vec::new(), max_scan: 1024,
        };
        let (page, status) = host.find(&query, 16).unwrap();
        assert_eq!(status, Status::Ok);
        let listed = |page: &FindPage, id| {
            page.found.iter().any(|&(_, reference)| reference == id)
        };
        assert!(listed(&page, 9_001));
        assert!(listed(&page, 9_002));
        assert!(!listed(&page, 9_003));
        assert!(listed(&page, 9_004));

        // An owner filter is not permission to inspect a hidden firer.
        let mut own_query = query.clone();
        own_query.owner = house_ref(0);
        let (own_page, status) = host.find(&own_query, 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(listed(&own_page, 9_001));
        assert!(!listed(&own_page, 9_002));

        let mut foreign_query = query;
        foreign_query.owner = house_ref(1);
        let (foreign_page, status) = host.find(&foreign_query, 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(!listed(&foreign_page, 9_002));
        assert!(!listed(&foreign_page, 9_004));
    });
    let mut legacy = observed_arena(BotSeatPolicy::Compatibility);
    assert_eq!(legacy.sim.interner_mut_for_test().intern("AP"), warhead);
    let legacy_own = legacy.own;
    spawn(&mut legacy.sim, 9_001, legacy_own, 6, 6, 20, 20, true);
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, impact));
        assert_eq!(host.get(9_001, impact).unwrap(), (0, Status::Unsupported));
        let query = Query {
            scope: vera20k_wasm_ext::SCOPE_PROJECTILES,
            area: Area::Map, type_ref: 0, owner: 0, viewpoint: 0, after: 0,
            clauses: Vec::new(), max_scan: 1024,
        };
        let (page, status) = host.find(&query, 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.iter().any(|&(_, reference)| reference == 9_001));
    });
}

#[test]
fn visible_nuke_carrier_does_not_disclose_unwarned_target_through_reads_or_filters() {
    use crate::sim::projectile::{
        ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload, ProjectileSpawn,
        ProjectileTarget, ProjectileTrajectory, ProjectileVelocity, ProjectileVisualState,
        TargetExpiryPolicy,
    };
    let scenario = |target: (u16, u16)| {
        let mut scene = observed_arena(BotSeatPolicy::StandardPlayer);
        let carrier_wh = scene.sim.interner_mut_for_test().intern("NukeCarrierWH");
        let ordinary_wh = scene.sim.interner_mut_for_test().intern("AP");
        assert!(scene.rules.warhead("NukeCarrierWH").unwrap().nuke_maker);
        let source = scene.visible_enemy;
        for (id, wh, cell, velocity) in [
            (9_101, carrier_wh, target, ProjectileVelocity::new(0, 0, 64)),
            (9_102, ordinary_wh, (4, 4), ProjectileVelocity::new(64, 0, 0)),
        ] {
            scene.sim.projectiles_mut_for_test().spawn(id, ProjectileSpawn {
                native_unique_id: 0,
                line_trail: None,
                flat: false,
                source_id: source,
                origin: ProjectileCoord::new(6 * 256 + 128, 6 * 256 + 128, 300),
                target: ProjectileTarget::Cell { rx: cell.0, ry: cell.1 },
                initial_target_position: ProjectileCoord::new(
                    i32::from(cell.0) * 256 + 128, i32::from(cell.1) * 256 + 128, 0,
                ),
                payload: ProjectilePayload::new(30, wh, None, false),
                speed_leptons_per_frame: 64,
                velocity,
                trajectory: ProjectileTrajectory::Straight,
                guidance: None,
                visual: ProjectileVisualState::new(0, 0, 0),
                arm_frames: 0,
                fuse_frames: None,
                ranged_fuse: false,
                tracks_target: false,
                target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
                collision: ProjectileCollisionPolicy::NONE,
            });
            assert!(scene.sim.register_projectile(id, false));
        }

        let impact = property_id("ImpactCell").unwrap();
        scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
            // Both destinations are in sight, and the carrier is visible.
            assert_eq!(host.get(9_101, impact).unwrap(), HIDDEN);
            assert_eq!(host.get(9_101, property_id("Target").unwrap()).unwrap(), HIDDEN);
            assert_eq!(host.get(9_102, impact).unwrap(), (cell_ref(4, 4), Status::Ok));
            let mut query = Query {
                scope: vera20k_wasm_ext::SCOPE_PROJECTILES,
                area: Area::Map, type_ref: 0, owner: 0, viewpoint: 0, after: 0,
                clauses: Vec::new(), max_scan: 1024,
            };
            let all = host.find(&query, 16).unwrap();
            assert_eq!(all.1, Status::Ok);
            assert_eq!(all.0.found, vec![(9_101, 9_101), (9_102, 9_102)]);
            let mut results = vec![all.0];
            for (cell, expected) in [(cell_ref(4, 4), vec![(9_102, 9_102)]), (cell_ref(6, 6), vec![])] {
                query.clauses = vec![vera20k_wasm_ext::Clause {
                    subject: vera20k_wasm_ext::ClauseSubject::Property(impact),
                    op: vera20k_wasm_ext::Op::Eq, value: cell,
                }];
                let (page, status) = host.find(&query, 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert_eq!(page.found, expected);
                results.push(page);
            }
            results
        })
    };
    // Same public scene, IDs, carrier trajectory and ordinary shell, with
    // only the unannounced private nuke destination changed.
    assert_eq!(scenario((4, 4)), scenario((6, 6)));
}

#[test]
fn standard_incoming_shot_observations_are_own_target_visible_projectiles_only() {
    use crate::sim::projectile::{
        ProjectileCollisionPolicy, ProjectileCoord, ProjectilePayload, ProjectileSpawn,
        ProjectileTarget, ProjectileTrajectory, ProjectileVelocity, ProjectileVisualState,
        TargetExpiryPolicy,
    };
    let mut scene = observed_arena(BotSeatPolicy::StandardPlayer);
    let (own, hidden, visible, immune) =
        (scene.own, scene.hidden_enemy, scene.visible_enemy, scene.immune);
    let warhead = scene.sim.interner_mut_for_test().intern("AP");
    let unknown_warhead = scene.sim.interner_mut_for_test().intern("NO_SUCH_WARHEAD");
    let ap_index = scene.rules.warhead_index("AP").expect("AP warhead");
    let spawn = |sim: &mut Simulation,
                 id: u64,
                 source: u64,
                 target: u64,
                 rx: u16,
                 ry: u16,
                 tx: u16,
                 ty: u16,
                 speed: u16,
                 homing: bool,
                 damage: i32,
                 warhead: crate::sim::intern::InternedId| {
        let origin = ProjectileCoord::new(
            i32::from(rx) * 256 + 128,
            i32::from(ry) * 256 + 128,
            300,
        );
        let aim = ProjectileCoord::new(
            i32::from(tx) * 256 + 128,
            i32::from(ty) * 256 + 128,
            300,
        );
        sim.projectiles_mut_for_test().spawn(
            id,
            ProjectileSpawn {
                native_unique_id: 0,
                line_trail: None,
                flat: false,
                source_id: source,
                origin,
                target: ProjectileTarget::Entity(target),
                initial_target_position: aim,
                payload: ProjectilePayload::new(damage, warhead, None, false),
                speed_leptons_per_frame: speed,
                velocity: ProjectileVelocity::new(i32::from(speed), 0, 0),
                trajectory: ProjectileTrajectory::Straight,
                guidance: None,
                visual: ProjectileVisualState::new(0, 0, 0),
                arm_frames: 0,
                fuse_frames: None,
                ranged_fuse: false,
                tracks_target: homing,
                target_expiry: TargetExpiryPolicy::DetonateAtLastKnown,
                collision: ProjectileCollisionPolicy::NONE,
            },
        );
    };
    let count = property_id("IncomingShotCount").expect("IncomingShotCount");
    let min_frames = property_id("IncomingShotMinFrames").expect("IncomingShotMinFrames");
    let damage = property_id("IncomingShotDamage").expect("IncomingShotDamage");
    let warhead_prop = property_id("IncomingShotWarhead").expect("IncomingShotWarhead");
    let impact = property_id("IncomingShotImpactCell").expect("IncomingShotImpactCell");
    let source_prop = property_id("IncomingShotSource").expect("IncomingShotSource");
    let proj_prop = property_id("IncomingShotProjectile").expect("IncomingShotProjectile");
    let homing_prop = property_id("IncomingShotHoming").expect("IncomingShotHoming");
    let all = [count, min_frames, damage, warhead_prop, impact, source_prop, proj_prop, homing_prop];
    let ap_ref = type_ref(vera20k_wasm_ext::NAME_WARHEAD, ap_index);
    // P1: own-source shot aimed at own tank from visible (6,6) to (4,4),
    // speed 64 -> floor(sqrt(512^2+512^2)) = 724, ceil(724/64) = 12 frames.
    spawn(&mut scene.sim, 9_201, own, own, 6, 6, 4, 4, 64, false, 30, warhead);
    let source = ModuleSource::Bot(0);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        for prop in all {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        assert_eq!(host.get(own as i64, count).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, min_frames).unwrap(), (12, Status::Ok));
        assert_eq!(host.get(own as i64, damage).unwrap(), (30, Status::Ok));
        assert_eq!(host.get(own as i64, warhead_prop).unwrap(), (ap_ref, Status::Ok));
        assert_eq!(host.get(own as i64, impact).unwrap(), (cell_ref(4, 4), Status::Ok));
        assert_eq!(host.get(own as i64, source_prop).unwrap(), (own as i64, Status::Ok));
        assert_eq!(host.get(own as i64, proj_prop).unwrap(), (9_201, Status::Ok));
        assert_eq!(host.get(own as i64, homing_prop).unwrap(), (0, Status::Ok));
        // No public incoming shot: explicit empty values, never forged facts.
        assert_eq!(host.get(immune as i64, count).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(immune as i64, min_frames).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(immune as i64, damage).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(immune as i64, warhead_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(immune as i64, impact).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(immune as i64, source_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(immune as i64, proj_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(immune as i64, homing_prop).unwrap(), (-1, Status::Ok));
    });
    // Same callback, different views/import-shaped reads: all fields share
    // the index. A changed seat cannot attach it, even at the same frame.
    {
        let batch = BatchReadIndex::default();
        assert_eq!(batch.initialized(), (false, false, false));
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).unwrap()
            .with_callback_batch(Some(&batch));
        assert_eq!(view.get(own as i64, count).unwrap(), (1, Status::Ok));
        assert_eq!(batch.initialized(), (true, false, false));
        let second = StandardSeatView::new(&scene.sim, &scene.rules, 0).unwrap()
            .with_callback_batch(Some(&batch));
        assert_eq!(second.get(own as i64, proj_prop).unwrap(), (9_201, Status::Ok));
        assert_eq!(second.get(own as i64, damage).unwrap(), (30, Status::Ok));
        let other = StandardSeatView::new(&scene.sim, &scene.rules, 1).unwrap()
            .with_callback_batch(Some(&batch));
        assert!(other.batch.is_none(), "index must not cross seats");
        let prop = property_id("RulesDigest").unwrap();
        let expected = scene.rules.simulation_config_hash() as i64;
        assert_eq!(view.get(REF_GLOBAL << REF_KIND_SHIFT, prop).unwrap(), (expected, Status::Ok));
        assert_eq!(second.get(REF_GLOBAL << REF_KIND_SHIFT, prop).unwrap(), (expected, Status::Ok));
        assert_eq!(batch.initialized(), (true, false, true));
    }
    // P2: visible enemy-source shot from visible (6,6) to (4,4), speed 128
    // -> ceil(724/128) = 6 frames; it becomes the earliest/primary shot.
    spawn(&mut scene.sim, 9_202, visible, own, 6, 6, 4, 4, 128, true, 40, warhead);
    // Hidden enemy bullet wholly in fog at (10,10): never counted or revealed.
    spawn(&mut scene.sim, 9_203, hidden, own, 10, 10, 4, 4, 64, false, 70, warhead);
    // Visible enemy bullet aimed into fog (20,20): aim cell hidden, skipped.
    spawn(&mut scene.sim, 9_204, visible, own, 6, 6, 20, 20, 64, false, 55, warhead);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, count).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(own as i64, min_frames).unwrap(), (6, Status::Ok));
        assert_eq!(host.get(own as i64, damage).unwrap(), (40, Status::Ok));
        assert_eq!(host.get(own as i64, warhead_prop).unwrap(), (ap_ref, Status::Ok));
        assert_eq!(host.get(own as i64, impact).unwrap(), (cell_ref(4, 4), Status::Ok));
        // Foreign source identity stays hidden even when its shot is public.
        assert_eq!(host.get(own as i64, source_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(own as i64, proj_prop).unwrap(), (9_202, Status::Ok));
        assert_eq!(host.get(own as i64, homing_prop).unwrap(), (1, Status::Ok));
        // Foreign visible target exposes no incoming-shot facts; hidden is Gone.
        for prop in all {
            assert_eq!(host.get(visible as i64, prop).unwrap(), (0, Status::Unsupported));
            assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
        }
        let query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(count),
                op: Op::Ge,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let mut keys: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        keys.sort();
        assert_eq!(keys, vec![own as i64]);
    });
    // P3: source entity missing (raw ID retained) and same-cell flight -> 0
    // frames; Source safely answers 0 (no forged or foreign handle).
    spawn(&mut scene.sim, 9_206, 999_999, own, 4, 4, 4, 4, 64, false, 5, warhead);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, count).unwrap(), (3, Status::Ok));
        assert_eq!(host.get(own as i64, min_frames).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, damage).unwrap(), (5, Status::Ok));
        assert_eq!(host.get(own as i64, warhead_prop).unwrap(), (ap_ref, Status::Ok));
        assert_eq!(host.get(own as i64, impact).unwrap(), (cell_ref(4, 4), Status::Ok));
        assert_eq!(host.get(own as i64, source_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, proj_prop).unwrap(), (9_206, Status::Ok));
        assert_eq!(host.get(own as i64, homing_prop).unwrap(), (0, Status::Ok));
    });
    // Same-frame insertion after an earlier read: equal ETA must choose the
    // lowest id, and the indexed clause path must agree with direct reads.
    spawn(&mut scene.sim, 9_205, own, own, 4, 4, 4, 4, 64, false, 8, warhead);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(own as i64, count).unwrap(), (4, Status::Ok));
        assert_eq!(host.get(own as i64, proj_prop).unwrap(), (9_205, Status::Ok));
        assert_eq!(host.get(own as i64, damage).unwrap(), (8, Status::Ok));
        let mut query = Query {
            scope: SCOPE_OBJECTS, area: Area::Map, type_ref: 0, owner: 0,
            viewpoint: 0, after: 0, max_scan: 1024,
            clauses: vec![
                Clause { subject: ClauseSubject::Property(count), op: Op::Eq, value: 4 },
                Clause { subject: ClauseSubject::Property(proj_prop), op: Op::Eq, value: 9_205 },
                Clause { subject: ClauseSubject::Property(damage), op: Op::Eq, value: 8 },
            ],
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found, vec![(own as i64, own as i64)]);
        query.clauses[1].value = 9_206;
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty());
    });
    // Unknown/mod warhead on the primary shot answers Unsupported, not a guess.
    spawn(&mut scene.sim, 9_207, immune, immune, 10, 4, 10, 4, 64, false, 7, unknown_warhead);
    scene.sim.with_module_host(&scene.rules, source, |host| {
        assert_eq!(host.get(immune as i64, count).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(immune as i64, min_frames).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(immune as i64, damage).unwrap(), (7, Status::Ok));
        assert_eq!(host.get(immune as i64, warhead_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(immune as i64, impact).unwrap(), (cell_ref(10, 4), Status::Ok));
        assert_eq!(host.get(immune as i64, source_prop).unwrap(), (immune as i64, Status::Ok));
        assert_eq!(host.get(immune as i64, proj_prop).unwrap(), (9_207, Status::Ok));
        assert_eq!(host.get(immune as i64, homing_prop).unwrap(), (0, Status::Ok));
    });
    // A disguised foreign target is HIDDEN for every incoming-shot property.
    let russians = scene.sim.interner().get("Russians").expect("Russians");
    let mtnk_type = scene.sim.interner().get("MTNK").expect("MTNK");
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(visible)
        .expect("visible enemy")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk_type), Some(russians));
    scene.sim.with_module_host(&scene.rules, source, |host| {
        for prop in all {
            assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN);
        }
    });
    let mut legacy = observed_arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, source, |host| {
        for prop in all {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}

#[test]
fn standard_eligible_factory_cells_follow_native_per_product_factories() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=PRODUCT\n[BuildingTypes]\n0=PLANT\n\
         [PRODUCT]\nOwner=Russians\nStrength=100\nSpeed=4\nCost=1000\nTechLevel=1\n\
         [PLANT]\nStrength=900\nFoundation=1x1\nOwner=Russians,Americans\nFactory=UnitType\nTechLevel=1\n",
    ))
    .expect("eligible factory rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x23_430);
    sim.session_mut_for_test().game_options_mut_for_test().fog_of_war = true;
    let a = sim.spawn_object("PLANT", "Russians", 6, 6, 0, &rules).expect("plant a");
    let b = sim.spawn_object("PLANT", "Russians", 10, 6, 0, &rules).expect("plant b");
    let c = sim.spawn_object("PLANT", "Russians", 14, 6, 0, &rules).expect("plant c revealed-only");
    let foreign = sim.spawn_object("PLANT", "Americans", 20, 20, 0, &rules)
        .expect("foreign plant");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let all_visible: [(u16, u16); 4] = [(6, 6), (10, 6), (14, 6), (20, 20)];
    for &(x, y) in &all_visible {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.fog_mut_for_test()
        .by_owner_mut_for_test()
        .get_mut(&russians)
        .expect("Russian fog plane")
        .clear_all_visible();
    let current_visible: [(u16, u16); 3] = [(6, 6), (20, 20), (10, 6)];
    for &(x, y) in &current_visible {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    let owner = sim.houses().order()[0];
    let product = rules.object("PRODUCT").expect("PRODUCT rules");
    let eligible = sim.eligible_factories(&rules, owner, product);
    assert!(eligible.contains(&a) && eligible.contains(&b) && eligible.contains(&c));
    assert!(!eligible.contains(&foreign));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("EligibleFactory").expect("EligibleFactory ABI");
    let product_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("PRODUCT").unwrap().0);
    let plant_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("PLANT").unwrap().0);
    let query = |type_ref: i64, value: i64, area: Area, viewpoint: i64| Query {
        scope: SCOPE_CELLS,
        area,
        type_ref,
        owner: 0,
        viewpoint,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 2048,
    };
    let refs = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    let rect = |cell| Area::Rect { cell, width: 1, height: 1 };
    let a_cell = cell_ref(6, 6);
    let b_cell = cell_ref(10, 6);
    let c_cell = cell_ref(14, 6);
    let foreign_cell = cell_ref(20, 20);
    let revealed_prop = property_id("Revealed").expect("Revealed ABI");
    let visible_prop = property_id("CellVisible").expect("CellVisible ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        // Direct get has no product TechnoType: Unknown.
        assert_eq!(host.get(a_cell, prop).unwrap(), (0, Status::Unsupported));
        let (page, status) = host.find(&query(product_ref, 1, Area::Map, 0), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![a_cell, b_cell]);
        // Revealed-only own factory cell is HIDDEN from Eq1/Eq0.
        assert_eq!(host.get(c_cell, revealed_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(c_cell, visible_prop).unwrap(), (0, Status::Ok));
        for value in [1, 0] {
            let (page, status) = host.find(&query(product_ref, value, rect(c_cell), 0), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
        }
        // Foreign plant anchor is a visible 0, never an eligible own factory.
        let (page, status) = host.find(&query(product_ref, 1, rect(foreign_cell), 0), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        let (page, status) = host.find(&query(product_ref, 0, rect(foreign_cell), 0), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![foreign_cell]);
        // A foreign viewpoint never switches the seat house.
        let (page, status) = host.find(&query(product_ref, 1, Area::Map, house_ref(1)), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![a_cell, b_cell]);
        // Building product PLANT has no Building factory: visible plant is 0.
        let (page, status) = host.find(&query(plant_ref, 1, Area::Map, 0), 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        let (page, status) = host.find(&query(plant_ref, 0, rect(a_cell), 0), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![a_cell]);
    });
    // Revealing the third cell makes it eligible (the earlier omission was fog only).
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 14, 6);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query(product_ref, 1, rect(c_cell), 0), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![c_cell]);
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(cell_ref(6, 6), prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_wall_upper_damage_is_visible_wall_nibble_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [OverlayTypes]\n0=WALL\n1=ORE\n[WALL]\nWall=yes\n[ORE]\nTiberium=yes\n",
    ))
    .expect("wall upper rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x23_431);
    let wall = rules.overlay_registry().id_for_name("WALL").expect("wall overlay");
    let ore = rules.overlay_registry().id_for_name("ORE").expect("ore overlay");
    let russians = sim.interner().get("Russians").expect("Russians");
    {
        let cell = sim.overlay_cell_mut_for_test(6, 6);
        cell.overlay_id = Some(wall);
        cell.wall_owner = Some(russians);
        cell.overlay_data = 0x20;
    }
    {
        let cell = sim.overlay_cell_mut_for_test(11, 11);
        cell.overlay_id = Some(wall);
        cell.wall_owner = Some(russians);
        cell.overlay_data = 0xF0;
    }
    {
        let cell = sim.overlay_cell_mut_for_test(8, 8);
        cell.overlay_id = Some(ore);
        cell.overlay_data = 0x30;
    }
    {
        let cell = sim.overlay_cell_mut_for_test(10, 10);
        cell.overlay_id = Some(wall);
        cell.wall_owner = Some(russians);
        cell.overlay_data = 0x70;
    }
    for (x, y) in [(6, 6), (7, 7), (8, 8), (11, 11)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("WallUpperDamage").expect("WallUpperDamage ABI");
    let wall_at = property_id("WallAt").expect("WallAt ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(cell_ref(6, 6), wall_at).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(6, 6), prop).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(cell_ref(11, 11), prop).unwrap(), (15, Status::Ok));
        assert_eq!(host.get(cell_ref(7, 7), prop).unwrap(), (0, Status::Ok));
        // Non-wall overlay high nibble (0x30) is not a wall damage stage.
        assert_eq!(host.get(cell_ref(8, 8), wall_at).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(8, 8), prop).unwrap(), (0, Status::Ok));
        // Fogged wall nibble (0x70) is HIDDEN, never revealed.
        assert_eq!(host.get(cell_ref(10, 10), prop).unwrap(), HIDDEN);
        assert_eq!(host.get(cell_ref(99, 99), prop).unwrap(), (0, Status::NotFound));
    });
    *sim.overlay_grid_mut_for_test() = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), prop).unwrap(), (0, Status::Unsupported));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(cell_ref(6, 6), prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_foreign_yard_uses_public_rules_masks_only() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Russians]\nParentCountry=Russians\n[Americans]\nParentCountry=Americans\n\
         [BuildingTypes]\n0=YARD_RUS\n1=YARD_AME\n2=PLAIN\n\
         [YARD_RUS]\nOwner=Russians\nStrength=1000\nFoundation=1x1\nConstructionYard=yes\n\
         [YARD_AME]\nOwner=Americans\nStrength=1000\nFoundation=1x1\nConstructionYard=yes\n\
         [PLAIN]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\n\
         [AI]\nBuildConst=YARD_RUS,YARD_AME,PLAIN\n",
    ))
    .expect("foreign yard rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x23_432);
    let own_rus = sim.spawn_object("YARD_RUS", "Russians", 6, 6, 0, &rules)
        .expect("own native yard");
    let own_ame = sim.spawn_object("YARD_AME", "Russians", 8, 6, 0, &rules)
        .expect("own foreign-type yard");
    let own_plain = sim.spawn_object("PLAIN", "Russians", 10, 6, 0, &rules)
        .expect("own plain building");
    let visible_enemy_ame = sim.spawn_object("YARD_AME", "Americans", 20, 20, 0, &rules)
        .expect("visible enemy foreign yard");
    let hidden_enemy_ame = sim.spawn_object("YARD_AME", "Americans", 20, 21, 0, &rules)
        .expect("hidden enemy foreign yard");
    let visible_enemy_rus = sim.spawn_object("YARD_RUS", "Americans", 20, 22, 0, &rules)
        .expect("visible enemy native-type yard");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.houses_mut_for_test()
        .get_mut(&russians)
        .expect("Russian house")
        .set_country_for_test(Some(russians));
    for &(x, y) in &[(6, 6), (8, 6), (10, 6), (20, 20), (20, 22)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let prop = property_id("ForeignYard").expect("ForeignYard ABI");
    let query = |value: i64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 1024,
    };
    let keys = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        let mut keys: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        keys.sort();
        keys
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(own_rus as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_ame as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_plain as i64, prop).unwrap(), (0, Status::Ok));
        // Visible foreign objects answer from their displayed public type.
        assert_eq!(host.get(visible_enemy_ame as i64, prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(visible_enemy_rus as i64, prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden_enemy_ame as i64, prop).unwrap(), (0, Status::Gone));
        let (page, status) = host.find(&query(1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let mut expected = vec![own_ame as i64, visible_enemy_ame as i64];
        expected.sort();
        assert_eq!(keys(page), expected);
        let (page, status) = host.find(&query(0), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let zero = keys(page);
        assert!(zero.contains(&(own_rus as i64)));
        assert!(zero.contains(&(own_plain as i64)));
        assert!(zero.contains(&(visible_enemy_rus as i64)));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_deploy_admits_cell_facts_are_own_visible_maker_only() {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MCV\n1=TANK\n[BuildingTypes]\n0=YARD\n\
         [MCV]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nDeploysInto=YARD\n{drive}\
         [TANK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [YARD]\nOwner=Russians,Americans\nStrength=1000\nFoundation=3x3\nConstructionYard=yes\nBaseNormal=yes\n",
    )), &IniFile::from_str("[YARD]\nFoundation=3x3\n"))
    .expect("deploy admits rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x24_433);
    let (width, height, mut grid) = {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        (
            terrain.width(),
            terrain.height(),
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain),
        )
    };
    // Native deploy_site_admits_at -> can_place_building_at -> is_clear_to_build
    // never consults PathGrid::is_walkable; path_grid is only LiftedUnit authority.
    // Blocking a buildable foundation corner in PathGrid must not refuse admission.
    grid.set_blocked(11, 11, true);
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    *sim.path_grid_mut_for_test() = Some(std::sync::Arc::new(grid));
    let mcv = sim.spawn_object("MCV", "Russians", 10, 10, 0, &rules).expect("own MCV");
    let tank = sim.spawn_object("TANK", "Russians", 20, 20, 0, &rules).expect("own tank");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    // 3x3 YARD from unit cell (10,10) has origin (9,9), footprint 9..11 x 9..11.
    let footprint: [(u16, u16); 9] = [
        (9, 9), (10, 9), (11, 9),
        (9, 10), (10, 10), (11, 10),
        (9, 11), (10, 11), (11, 11),
    ];
    for &(x, y) in &footprint {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 20, 20);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let admits_prop = property_id("DeployAdmitsAt").expect("DeployAdmitsAt ABI");
    let site_prop = property_id("DeploySiteAdmits").expect("DeploySiteAdmits ABI");
    let yard_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("YARD").unwrap().0);
    let tank_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("TANK").unwrap().0);
    let query = |prop: i32, value: i64, cell: i64, type_ref: i64, viewpoint: i64| Query {
        scope: SCOPE_CELLS,
        area: Area::Rect { cell, width: 1, height: 1 },
        type_ref,
        owner: 0,
        viewpoint,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 64,
    };
    let refs = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    let mcv_cell = cell_ref(10, 10);
    let other_cell = cell_ref(10, 9);
    let fogged_cell = cell_ref(20, 22);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, admits_prop));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, site_prop));
        // Direct get has neither yard type nor own maker viewpoint: Unknown.
        assert_eq!(host.get(mcv_cell, admits_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(mcv_cell, site_prop).unwrap(), (0, Status::Unsupported));
        let (page, status) = host.find(&query(admits_prop, 1, mcv_cell, yard_ref, mcv as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![mcv_cell]);
        let (page, status) = host.find(&query(admits_prop, 0, mcv_cell, yard_ref, mcv as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        let (page, status) = host.find(&query(site_prop, 1, mcv_cell, yard_ref, mcv as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![mcv_cell]);
        // DeploySiteAdmits is a cell membership fact: other visible cells are 0.
        let (page, status) = host.find(&query(site_prop, 1, other_cell, yard_ref, mcv as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        let (page, status) = host.find(&query(site_prop, 0, other_cell, yard_ref, mcv as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![other_cell]);
        // Fogged candidate or hidden/partial foundation cells are HIDDEN.
        for prop in [admits_prop, site_prop] {
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, fogged_cell, yard_ref, mcv as i64), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
        // A non-deployable own unit is not a valid maker (Unknown, no rows).
        for value in [1, 0] {
            let (page, status) = host.find(&query(admits_prop, value, mcv_cell, yard_ref, tank as i64), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
        }
        // Non-building product type is not a legal yard (Unknown, no rows).
        for value in [1, 0] {
            let (page, status) = host.find(&query(admits_prop, value, mcv_cell, tank_ref, mcv as i64), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
        }
        // Foreign house viewpoint is normalized to seat and has no own maker object.
        for value in [1, 0] {
            let (page, status) = host.find(&query(admits_prop, value, mcv_cell, yard_ref, house_ref(1)), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
        }
    });
    // A visible foreign blocker on the foundation makes the site a known 0.
    let _blocker = sim.spawn_object("MCV", "Americans", 11, 9, 0, &rules)
        .expect("visible enemy blocker");
    sim.resolve_type_handles(&rules);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [admits_prop, site_prop] {
            let (page, status) = host.find(&query(prop, 1, mcv_cell, yard_ref, mcv as i64), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
            let (page, status) = host.find(&query(prop, 0, mcv_cell, yard_ref, mcv as i64), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), vec![mcv_cell]);
        }
    });
    // Missing path-grid authority is Unknown (Eq1 AND Eq0 omitted), unlike blocker 0.
    let saved_grid = sim.path_grid_mut_for_test().clone();
    *sim.path_grid_mut_for_test() = None;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [admits_prop, site_prop] {
            for value in [1, 0] {
                let (page, status) = host.find(&query(prop, value, mcv_cell, yard_ref, mcv as i64), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
    });
    *sim.path_grid_mut_for_test() = saved_grid;
    // A cloaked enemy on the footprint keeps the answer a known 0.
    let cloaked = sim.spawn_object("TANK", "Americans", 9, 9, 0, &rules)
        .expect("cloaked enemy occupant");
    {
        let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
        cloak.set_state_for_test(2);
        sim.entities_mut_for_test()
            .set_cloak_for_test(cloaked, Some(cloak));
    }
    sim.resolve_type_handles(&rules);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [admits_prop, site_prop] {
            for (value, expected) in [(1, vec![]), (0, vec![mcv_cell])] {
                let (page, status) = host.find(&query(prop, value, mcv_cell, yard_ref, mcv as i64), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert_eq!(refs(page), expected);
            }
        }
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [admits_prop, site_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(cell_ref(10, 10), prop).unwrap(), (0, Status::Unsupported));
        }
    });
}


#[test]
fn standard_deploy_admits_native_origin_and_place_anywhere_acl() {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MCV2\n1=MCV4\n2=MCVPA\n3=TANK\n\
         [BuildingTypes]\n0=YARD2\n1=YARD4\n2=YARDPA\n\
         [TANK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [MCV2]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nDeploysInto=YARD2\n{drive}\
         [MCV4]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nDeploysInto=YARD4\n{drive}\
         [MCVPA]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nDeploysInto=YARDPA\n{drive}\
         [YARD2]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nConstructionYard=yes\nBaseNormal=yes\n\
         [YARD4]\nOwner=Russians,Americans\nStrength=1000\nFoundation=4x4\nConstructionYard=yes\nBaseNormal=yes\n\
         [YARDPA]\nOwner=Russians,Americans\nStrength=1000\nFoundation=2x2\nConstructionYard=yes\nBaseNormal=yes\nPlaceAnywhere=yes\n",
    )), &IniFile::from_str("[YARD2]\nFoundation=2x2\n[YARD4]\nFoundation=4x4\n[YARDPA]\nFoundation=2x2\n"))
    .expect("deploy origin rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x24_434);
    let (width, height, grid) = {
        let terrain = sim.resolved_terrain().expect("arena terrain");
        (
            terrain.width(),
            terrain.height(),
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain),
        )
    };
    *sim.overlay_grid_mut_for_test() =
        Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    *sim.path_grid_mut_for_test() = Some(std::sync::Arc::new(grid));
    let mcv2 = sim.spawn_object("MCV2", "Russians", 16, 16, 0, &rules)
        .expect("2x2 MCV");
    let mcv4 = sim.spawn_object("MCV4", "Russians", 24, 10, 0, &rules)
        .expect("4x4 MCV");
    let mcvpa = sim.spawn_object("MCVPA", "Russians", 28, 28, 0, &rules)
        .expect("PlaceAnywhere MCV");
    let mcv2_disguise = sim.spawn_object("MCV2", "Russians", 4, 4, 0, &rules)
        .expect("2x2 MCV disguise scene");
    let mcv2_zero = sim.spawn_object("MCV2", "Russians", 0, 0, 0, &rules)
        .expect("2x2 MCV at map origin");
    let mcv4_off = sim.spawn_object("MCV4", "Russians", 0, 28, 0, &rules)
        .expect("4x4 MCV off-map origin");
    let disguised = sim.spawn_object("TANK", "Americans", 5, 5, 0, &rules)
        .expect("disguised enemy occupant");
    let _pa_blocker = sim.spawn_object("TANK", "Americans", 29, 29, 0, &rules)
        .expect("PlaceAnywhere visible blocker");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let tank_type = sim.interner().get("TANK").expect("TANK");
    sim.entities_mut_for_test()
        .get_mut(disguised)
        .expect("disguised tank")
        .existing_disguise_for_test()
        .acquire(1, Some(tank_type), Some(russians));
    // 2x2 keeps the unit cell as origin (16..17 x 16..17); the NW-shifted
    // alternative 15..16 x 15..16 stays fogged so a wrong -1,-1 impl is HIDDEN.
    for (x, y) in [(16, 16), (17, 16), (16, 17), (17, 17)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    // 4x4 from unit cell (24,10) shifts NW to origin (23,9): 23..26 x 9..12.
    for y in 9..=12 {
        for x in 23..=26 {
            sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
        }
    }
    // Disguise scene 2x2 footprint 4..5 x 4..5 is fully visible.
    for (x, y) in [(4, 4), (5, 4), (4, 5), (5, 5)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    // PlaceAnywhere: initially only the candidate cell is visible; the rest of
    // its 2x2 footprint stays hidden until the second phase.
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 28, 28);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 0, 0);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 0, 28);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let admits_prop = property_id("DeployAdmitsAt").expect("DeployAdmitsAt ABI");
    let yard2_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("YARD2").unwrap().0);
    let yard4_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("YARD4").unwrap().0);
    let yardpa_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("YARDPA").unwrap().0);
    let query = |value: i64, cell: i64, type_ref: i64, viewpoint: i64| Query {
        scope: SCOPE_CELLS,
        area: Area::Rect { cell, width: 1, height: 1 },
        type_ref,
        owner: 0,
        viewpoint,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(admits_prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 64,
    };
    let refs = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        // 2x2 origin is the unit cell itself (no NW shift).
        let (page, status) = host.find(&query(1, cell_ref(16, 16), yard2_ref, mcv2 as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![cell_ref(16, 16)]);
        // 4x4 origin shifts NW to (23,9); the unit cell (24,10) is inside it.
        let (page, status) = host.find(&query(1, cell_ref(24, 10), yard4_ref, mcv4 as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![cell_ref(24, 10)]);
        // PlaceAnywhere must still be HIDDEN when any footprint cell is fogged.
        for value in [1, 0] {
            let (page, status) = host.find(&query(value, cell_ref(28, 28), yardpa_ref, mcvpa as i64), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(refs(page).is_empty());
        }
        // A disguised enemy, here the only occupant, blocks as any unit does:
        // an answer of its own would give the disguise away.
        for (value, expected) in [(1, vec![]), (0, vec![cell_ref(4, 4)])] {
            let (page, status) = host.find(&query(value, cell_ref(4, 4), yard2_ref, mcv2_disguise as i64), 16).unwrap();
            assert_eq!(status, Status::Ok);
            assert_eq!(refs(page), expected);
        }
        // Origin (0,0) for a 2x2 foundation is native can_place false -> 0.
        let (page, status) = host.find(&query(1, cell_ref(0, 0), yard2_ref, mcv2_zero as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        let (page, status) = host.find(&query(0, cell_ref(0, 0), yard2_ref, mcv2_zero as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![cell_ref(0, 0)]);
        // 4x4 from (0,28) wraps origin to (-1,27): off-map footprint is safe 0.
        let (page, status) = host.find(&query(1, cell_ref(0, 28), yard4_ref, mcv4_off as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        let (page, status) = host.find(&query(0, cell_ref(0, 28), yard4_ref, mcv4_off as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![cell_ref(0, 28)]);
    });
    // Reveal the remaining PlaceAnywhere footprint; the visible enemy blocker
    // on (29,29) is ignored by native PlaceAnywhere (returns 1 before occupancy).
    for (x, y) in [(29, 28), (28, 29), (29, 29)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query(1, cell_ref(28, 28), yardpa_ref, mcvpa as i64), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![cell_ref(28, 28)]);
    });
}


#[test]
fn standard_super_target_affected_and_capture_facts_are_public_acl_safe() {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n1=IMMUNE\n[BuildingTypes]\n0=PLANT\n\
         [MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [IMMUNE]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nImmuneToPsionics=yes\n{drive}\
         [PLANT]\nOwner=Russians,Americans\nStrength=1000\nFoundation=1x1\n\
         [SuperWeaponTypes]\n0=SPHERE\n\
         [SPHERE]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\n",
    )))
    .expect("super public rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x28_435);
    let own_tank = sim.spawn_object("MTNK", "Russians", 6, 6, 0, &rules)
        .expect("own tank");
    let own_immune = sim.spawn_object("IMMUNE", "Russians", 8, 8, 0, &rules)
        .expect("own immune tank");
    let own_plant = sim.spawn_object("PLANT", "Russians", 10, 10, 0, &rules)
        .expect("own plant");
    let visible_enemy = sim.spawn_object("MTNK", "Americans", 20, 20, 0, &rules)
        .expect("visible enemy tank");
    let hidden_enemy = sim.spawn_object("MTNK", "Americans", 20, 21, 0, &rules)
        .expect("hidden enemy tank");
    let disguised_enemy = sim.spawn_object("MTNK", "Americans", 20, 22, 0, &rules)
        .expect("disguised enemy tank");
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let _sphere = sim.interner_mut_for_test().intern("SPHERE");
    let mtnk_type = sim.interner().get("MTNK").expect("MTNK");
    sim.entities_mut_for_test()
        .get_mut(disguised_enemy)
        .expect("disguised enemy")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk_type), Some(russians));
    for (x, y) in [(6, 6), (8, 8), (10, 10), (12, 12), (20, 20), (20, 22)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let target_prop = property_id("SuperTargetAdmits").expect("SuperTargetAdmits ABI");
    let affected_prop = property_id("SuperAffected").expect("SuperAffected ABI");
    let capture_prop = property_id("SuperCaptureEligible").expect("SuperCaptureEligible ABI");
    let sw_ref = type_ref(vera20k_wasm_ext::NAME_SUPER_WEAPON, 0);
    let unknown_sw_ref = type_ref(vera20k_wasm_ext::NAME_SUPER_WEAPON, 99);
    let mtnk_ref = type_ref(NAME_TECHNO_TYPE, rules.type_handle("MTNK").unwrap().0);
    let cell_query = |prop: i32, value: i64, cell: i64, type_ref: i64| Query {
        scope: SCOPE_CELLS,
        area: Area::Rect { cell, width: 1, height: 1 },
        type_ref,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 64,
    };
    let obj_query = |prop: i32, value: i64, type_ref: i64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref,
        owner: 0,
        viewpoint: 0,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        }],
        max_scan: 1024,
    };
    let refs = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        page.found.iter().map(|&(_, reference)| reference).collect()
    };
    let keys = |page: vera20k_wasm_ext::FindPage| -> Vec<i64> {
        let mut keys: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        keys.sort();
        keys
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [target_prop, affected_prop, capture_prop] {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
        }
        // Cell property needs SuperWeapon TypeRef; direct get has none.
        assert_eq!(host.get(cell_ref(12, 12), target_prop).unwrap(), (0, Status::Unsupported));
        let (page, status) = host.find(&cell_query(target_prop, 1, cell_ref(12, 12), sw_ref), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(refs(page), vec![cell_ref(12, 12)]);
        let (page, status) = host.find(&cell_query(target_prop, 0, cell_ref(12, 12), sw_ref), 16).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(refs(page).is_empty());
        // Fogged cell is HIDDEN; unknown type is Unsupported; non-SW type gets no parameter.
        for type_ref in [sw_ref, unknown_sw_ref, mtnk_ref] {
            for value in [1, 0] {
                let (page, status) = host.find(&cell_query(target_prop, value, cell_ref(20, 21), type_ref), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
        for type_ref in [unknown_sw_ref, mtnk_ref] {
            for value in [1, 0] {
                let (page, status) = host.find(&cell_query(target_prop, value, cell_ref(12, 12), type_ref), 16).unwrap();
                assert_eq!(status, Status::Ok);
                assert!(refs(page).is_empty());
            }
        }
        // SuperWeapon type_ref does not reinterpret existing cell properties.
        let polluted_cell = cell_query(property_id("CellVisible").unwrap(), 1, cell_ref(12, 12), sw_ref);
        assert!(host.find(&polluted_cell, 16).is_err());
        // Objects: stock non-Ares SuperAffected is true for all observable actors.
        let (page, status) = host.find(&obj_query(affected_prop, 1, sw_ref), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let got_affected = keys(page);
        assert!(got_affected.contains(&(own_tank as i64)));
        assert!(got_affected.contains(&(own_immune as i64)));
        assert!(got_affected.contains(&(own_plant as i64)));
        assert!(got_affected.contains(&(visible_enemy as i64)));
        // Disguised enemy is HIDDEN and hidden enemy is Gone: never in affected rows.
        assert!(!got_affected.contains(&(disguised_enemy as i64)));
        assert!(!got_affected.contains(&(hidden_enemy as i64)));
        // Direct get has no SuperWeapon parameter.
        assert_eq!(host.get(own_tank as i64, affected_prop).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(own_tank as i64, capture_prop).unwrap(), (0, Status::Unsupported));
        // Object SuperWeapon query rejects unrelated property clauses (no semantic pollution).
        let polluted_obj = obj_query(property_id("Health").unwrap(), 1, sw_ref);
        assert!(host.find(&polluted_obj, 16).is_err());
        // Unknown SuperWeapon type -> Unsupported (not 0 and not an unfiltered scan).
        let (page, status) = host.find(&obj_query(affected_prop, 1, unknown_sw_ref), 16).unwrap();
        assert_eq!(status, Status::Unsupported);
        assert!(page.found.is_empty());
        // Stock non-Ares SuperCaptureEligible: observable + can_be_perma_mind_controlled.
        let (page, status) = host.find(&obj_query(capture_prop, 1, sw_ref), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let mut expected_capture = vec![own_tank as i64, visible_enemy as i64];
        expected_capture.sort();
        assert_eq!(keys(page), expected_capture);
        let (page, status) = host.find(&obj_query(capture_prop, 0, sw_ref), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let zero_capture = keys(page);
        assert!(zero_capture.contains(&(own_plant as i64)));
        assert!(zero_capture.contains(&(own_immune as i64)));
        assert!(!zero_capture.contains(&(hidden_enemy as i64)));
        assert!(!zero_capture.contains(&(disguised_enemy as i64)));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for prop in [target_prop, affected_prop, capture_prop] {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, prop));
            assert_eq!(host.get(legacy_own as i64, prop).unwrap(), (0, Status::Unsupported));
        }
    });
}


#[test]
fn standard_old_house_and_projectile_facts_are_acl_safe() {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n2=Neutral\n\
         [Sides]\nAllied=Americans\nSoviet=Russians\nCivilian=Neutral\n\
         [Projectiles]\n0=Shell\n1=Arc\n\
         [Shell]\nInaccurate=yes\nArcing=yes\nShadow=no\n\
         [Arc]\nInaccurate=no\nArcing=no\nShadow=yes\n\
         [Warheads]\n0=AP\n[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
         [Weapons]\n0=W0\n1=W1\n\
         [W0]\nDamage=10\nROF=20\nRange=1\nWarhead=AP\nProjectile=Shell\n\
         [W1]\nDamage=10\nROF=20\nRange=1\nWarhead=AP\nProjectile=Arc\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nPrimary=W0\nSecondary=W1\n{drive}",
    )))
    .expect("round29 house and projectile rules");
    let allied = i32::from(rules.side_index("Allied").expect("Allied").0);
    let soviet = i32::from(rules.side_index("Soviet").expect("Soviet").0);
    let civilian = i32::from(rules.side_index("Civilian").expect("Civilian").0);
    assert_eq!(
        rules.country_side_index("Russians").map(|side| i32::from(side.0)),
        Some(soviet),
    );
    assert_eq!(
        rules.country_side_index("Americans").map(|side| i32::from(side.0)),
        Some(allied),
    );
    assert_eq!(
        rules.country_side_index("Neutral").map(|side| i32::from(side.0)),
        Some(civilian),
    );
    let side_prop = property_id("Side").expect("Side ABI");
    let civilian_prop = property_id("IsCivilian").expect("IsCivilian ABI");
    let kills_prop = property_id("Kills").expect("Kills ABI");
    let losses_prop = property_id("Losses").expect("Losses ABI");
    let inaccurate_prop = property_id("Inaccurate").expect("Inaccurate ABI");
    let arcing_prop = property_id("Arcing").expect("Arcing ABI");
    let shadow_prop = property_id("Shadow").expect("Shadow ABI");
    let damage_prop = property_id("Damage").expect("Damage ABI");
    let shell_ref = type_ref(vera20k_wasm_ext::NAME_PROJECTILE, 0);
    let arc_ref = type_ref(vera20k_wasm_ext::NAME_PROJECTILE, 1);
    let unknown_projectile = type_ref(vera20k_wasm_ext::NAME_PROJECTILE, 99);

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x29_AB1);
    let russians = sim.interner().get("Russians").expect("Russians");
    let americans = sim.interner().get("Americans").expect("Americans");
    let neutral = sim.interner_mut_for_test().intern("Neutral");
    {
        let house = sim.houses_mut_for_test().get_mut(&russians).expect("Russians house");
        house.set_side_index_for_test(soviet);
        house.record_kill_for_test(crate::map::entities::EntityCategory::Unit);
        house.record_kill_for_test(crate::map::entities::EntityCategory::Structure);
        house.record_loss_for_test(crate::map::entities::EntityCategory::Infantry);
    }
    {
        let house = sim.houses_mut_for_test().get_mut(&americans).expect("Americans house");
        house.set_side_index_for_test(allied);
        for _ in 0..5 {
            house.record_kill_for_test(crate::map::entities::EntityCategory::Unit);
        }
        house.record_loss_for_test(crate::map::entities::EntityCategory::Structure);
    }
    sim.houses_mut_for_test().register(
        crate::sim::house_state::HouseState::new(neutral, civilian, None, false, 0, 10),
    );
    assert!(
        sim.ext_modules_mut()
            .claims_mut_for_test()
            .seat_bot_with_policy_for_test(0, 0, BotSeatPolicy::StandardPlayer)
    );
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(house_ref(0), side_prop).unwrap(), (i64::from(soviet), Status::Ok));
        assert_eq!(host.get(house_ref(0), civilian_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(house_ref(0), kills_prop).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(house_ref(0), losses_prop).unwrap(), (1, Status::Ok));
        // Side/IsCivilian are public for foreign houses; Kills/Losses are own-only.
        assert_eq!(host.get(house_ref(1), side_prop).unwrap(), (i64::from(allied), Status::Ok));
        assert_eq!(host.get(house_ref(1), civilian_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(house_ref(1), kills_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(house_ref(1), losses_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(house_ref(2), side_prop).unwrap(), (i64::from(civilian), Status::Ok));
        assert_eq!(host.get(house_ref(2), civilian_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(house_ref(2), kills_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(house_ref(2), losses_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(house_ref(3), side_prop).unwrap(), (0, Status::Gone));
        // Public projectile type flags (type IDs are rules data).
        assert_eq!(host.get(shell_ref, inaccurate_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(shell_ref, arcing_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(shell_ref, shadow_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(arc_ref, inaccurate_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(arc_ref, arcing_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(arc_ref, shadow_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(shell_ref, damage_prop).unwrap(), (0, Status::Unsupported));
        assert!(host.get(unknown_projectile, inaccurate_prop).is_err());
    });

    // Compatibility seats keep old non-standard-only properties unrestricted.
    let mut open = crate::sim::arena_fixture::rival_arena(&rules, 0x29_AB2);
    let open_americans = open.interner().get("Americans").expect("Americans");
    let open_neutral = open.interner_mut_for_test().intern("Neutral");
    {
        let house = open
            .houses_mut_for_test()
            .get_mut(&open_americans)
            .expect("Americans house");
        house.set_side_index_for_test(allied);
        house.record_kill_for_test(crate::map::entities::EntityCategory::Structure);
    }
    open.houses_mut_for_test().register(
        crate::sim::house_state::HouseState::new(open_neutral, civilian, None, false, 0, 10),
    );
    assert!(
        open.ext_modules_mut()
            .claims_mut_for_test()
            .seat_bot_with_policy_for_test(0, 0, BotSeatPolicy::Compatibility)
    );
    open.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(house_ref(1), kills_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(house_ref(1), losses_prop).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(house_ref(2), civilian_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(house_ref(1), side_prop).unwrap(), (i64::from(allied), Status::Ok));
        assert_eq!(host.get(shell_ref, inaccurate_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(shell_ref, arcing_prop).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(shell_ref, shadow_prop).unwrap(), (0, Status::Ok));
    });
}

#[test]
fn standard_old_trigger_tag_team_properties_are_acl_restricted() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let (trigger_handle, status) = scene.sim.with_module_host(
        &scene.rules,
        ModuleSource::Bot(1),
        |host| {
            let mut def = trigger(0, EVENT_TIMER);
            def.events[0].interval = 15;
            host.trigger_create(&def).expect("other-seat trigger create")
        },
    );
    assert_eq!(status, Status::Ok, "the trigger handle exists");
    let missing_handle = scene
        .sim
        .allocate_module_handle()
        .expect("handle allocation") as i64;
    let restricted = ["MapId", "Script", "Cursor", "Succeeded", "MemberCount"];
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        for name in restricted {
            let prop = property_id(name).expect("old ABI property");
            // ACL_RESTRICTED: StandardPlayer answers HIDDEN (0, Refused) for
            // these Trigger/Tag/Team properties uniformly on every object
            // reference, including an existing module-trigger handle and a
            // never-issued handle, so existence never leaks.
            assert_eq!(host.get(trigger_handle, prop).unwrap(), HIDDEN, "{name}");
            assert_eq!(host.get(missing_handle, prop).unwrap(), HIDDEN, "{name}");
            // All StandardPlayer writes are Refused, including Trigger/Tag/Team
            // properties that a private sim handle would own.
            assert_eq!(host.set(trigger_handle, prop, 1).unwrap(), Status::Refused, "{name}");
        }
        // Teams, Triggers and Tags scopes (4, 5, 6) are sim-only: the seat
        // query is Refused without scanning and returns no handles.
        for scope in [4, 5, 6] {
            let mut query = object_query();
            query.scope = scope;
            let (page, status) = host.find(&query, 64).unwrap();
            assert_eq!(status, Status::Refused, "scope {scope}");
            assert!(page.found.is_empty(), "scope {scope}");
        }
    });
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(1), |host| {
        // The module that owns the in-memory trigger handle still cannot
        // obtain a map trigger ID: module triggers carry none and MapId is
        // refused rather than invented. Team properties have no handler and
        // answer Unsupported instead of fabricating team state.
        let map_id = property_id("MapId").expect("MapId ABI");
        assert_eq!(host.get(trigger_handle, map_id).unwrap(), (0, Status::Refused));
        assert_eq!(
            host.get(trigger_handle, property_id("Enabled").expect("Enabled")).unwrap(),
            (1, Status::Ok),
        );
        assert_eq!(
            host.get(trigger_handle, property_id("Repeat").expect("Repeat")).unwrap(),
            (2, Status::Ok),
        );
        for name in ["Script", "Cursor", "Succeeded", "MemberCount"] {
            let prop = property_id(name).expect("old ABI property");
            assert_eq!(
                host.get(trigger_handle, prop).unwrap(),
                (0, Status::Unsupported),
                "{name}",
            );
        }
    });
}

#[test]
fn standard_old_super_recharge_time_is_own_only_and_read_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [SuperWeaponTypes]\n0=SPHERE\n\
         [SPHERE]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\n",
    )))
    .expect("round29 superweapon rules");
    let setup = |rules: &crate::rules::ruleset::RuleSet, seed: u64, policy: BotSeatPolicy| {
        let mut sim = crate::sim::arena_fixture::rival_arena(rules, seed);
        let russians = sim.interner().get("Russians").expect("Russians");
        let sphere = sim.interner_mut_for_test().intern("SPHERE");
        sim.construct_house_supers_for_test(rules, russians);
        assert!(sim.trigger_grant_super_for_test(rules, russians, sphere, false));
        assert!(
            sim.ext_modules_mut()
                .claims_mut_for_test()
                .seat_bot_with_policy_for_test(0, 0, policy)
        );
        (sim, russians, sphere)
    };
    let recharge_prop = property_id("RechargeTime").expect("RechargeTime ABI");
    let sw_ref = crate::sim::ext_state::super_ref(0, 0);
    let foreign_sw = crate::sim::ext_state::super_ref(1, 0);
    let missing_sw = crate::sim::ext_state::super_ref(0, 9);
    let (mut sim, russians, sphere) = setup(&rules, 0x29_AB3, BotSeatPolicy::StandardPlayer);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, recharge_prop).unwrap(), (900_000, Status::Ok));
        assert_eq!(host.get(foreign_sw, recharge_prop).unwrap(), HIDDEN);
        assert_eq!(host.get(missing_sw, recharge_prop).unwrap(), (0, Status::Gone));
        // RFC lists RechargeTime as W; StandardPlayer writes are always refused.
        assert_eq!(host.set(sw_ref, recharge_prop, 250).unwrap(), Status::Refused);
    });
    // Effective recharge time includes a custom Super+0x24 value.
    sim.super_weapons_mut_for_test()
        .get_mut(&russians)
        .expect("house supers")
        .get_mut(&sphere)
        .expect("sphere instance")
        .set_recharge_time_for_test(400);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, recharge_prop).unwrap(), (400, Status::Ok));
    });
    let (mut open, _, _) = setup(&rules, 0x29_AB4, BotSeatPolicy::Compatibility);
    open.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, recharge_prop).unwrap(), (900_000, Status::Ok));
        // Non-standard Host writes still have no action-132 handler here.
        // Bots may not write superweapon state; even a Mod gets Unsupported
        // below because this Host has no action-132 write handler.
        assert_eq!(host.set(sw_ref, recharge_prop, 250).unwrap(), Status::Refused);
    });
}

#[test]
fn round31_first_batch_contract_truthfulness_and_acl() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let own = scene.own;
    let visible = scene.visible_enemy;
    let hidden = scene.hidden_enemy;
    // Parasite(185) names the unit attached to an own object. This seat gets
    // the reference only for a unit it can see; HasParasite is the yes or no.
    {
        let prop = property_id("Parasite").expect("Parasite ABI");
        let attached = property_id("HasParasite").expect("HasParasite ABI");
        for (eater, named) in [
            (None, (0, Status::Ok)),
            (Some(visible), (visible as i64, Status::Ok)),
            (Some(hidden), HIDDEN),
            // A reference to no object, as a stale one would be.
            (Some(987_654_321), HIDDEN),
        ] {
            scene
                .sim
                .entities_mut_for_test()
                .parasite_mut(own)
                .unwrap()
                .set_eater_for_test(eater);
            scene
                .sim
                .with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
                    assert_eq!(host.get(own as i64, prop).unwrap(), named, "{eater:?}");
                    assert_eq!(
                        host.get(own as i64, attached).unwrap(),
                        (i64::from(eater.is_some()), Status::Ok),
                        "{eater:?}",
                    );
                    assert_eq!(host.get(visible as i64, prop).unwrap(), HIDDEN);
                    assert_eq!(host.get(hidden as i64, prop).unwrap(), (0, Status::Gone));
                });
        }
        // Maps, mods and compatibility bots read the reference itself.
        let mut open = arena(BotSeatPolicy::Compatibility);
        let (victim, eater) = (open.own, open.hidden_enemy);
        for (holder, named) in [(None, 0), (Some(eater), eater as i64)] {
            open.sim
                .entities_mut_for_test()
                .parasite_mut(victim)
                .unwrap()
                .set_eater_for_test(holder);
            for source in [ModuleSource::Bot(0), ModuleSource::Map, ModuleSource::Mod] {
                open.sim.with_module_host(&open.rules, source, |host| {
                    assert_eq!(
                        host.get(victim as i64, prop).unwrap(),
                        (named, Status::Ok),
                        "{source:?}"
                    );
                });
            }
        }
    }
    // House Name is a public string property (Type Name remains).
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        let prop = property_id("Name").expect("Name ABI");
        let (own_name, single) = host.get(house_ref(0), prop).unwrap();
        assert_eq!(single, Status::Ok);
        assert!(own_name > 0, "house name string id");
        let (_, foreign) = host.get(house_ref(1), prop).unwrap();
        assert_eq!(foreign, Status::Ok);
        assert_eq!(host.get(house_ref(99), prop).unwrap(), (0, Status::Gone));
    });
    // has_kind matches the 8 Round29 reads and stays false for the 7 unwired modifiers.
    let round29 = ["Side", "IsCivilian", "Kills", "Losses", "Inaccurate", "Arcing", "Shadow", "RechargeTime"];
    let unwired = ["TargetPriorityMultiplier", "DamageReceivedExtra", "ReflectDamagePercent", "RevengeWeapon", "PenetratesForceShield", "LaserTrailType", "PowerOutage"];
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        let table = vera20k_wasm_ext::TABLE_PROPERTY;
        for name in round29 {
            assert!(host.has_kind(table, property_id(name).expect(name)), "{name}");
        }
        for name in unwired {
            let prop = property_id(name).expect(name);
            assert!(!host.has_kind(table, prop), "{name}");
            assert_eq!(host.get(own as i64, prop).unwrap(), (0, Status::Unsupported), "{name}");
        }
        for name in ["RadiationLevel", "RadiationExposed", "VisibleGasCloud", "GasDensity", "BerserkActive", "BerserkRemaining", "TemporalTargeted", "TemporalWarpRemaining", "EmpActive", "EmpRemaining", "Operational", "OperationalReason", "EffectiveArmorMultiplier", "EffectiveFirepowerMultiplier", "EffectiveSpeedMultiplier", "EffectiveROFMultiplier", "EffectiveWeaponRangeMultiplier", "AttachEffectActive", "AttachEffectCount", "AttachEffectRemaining", "InvulnerabilityKind", "ForceShieldActive", "IronCurtainActive", "Prone", "Webbed", "WebRemaining", "FearLevel", "Psycho"] {
            assert!(host.has_kind(table, property_id(name).expect(name)), "{name}");
        }
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        let prop = property_id("Name").expect("Name ABI");
        assert_eq!(host.get(house_ref(0), prop).unwrap().1, Status::Ok);
        let table = vera20k_wasm_ext::TABLE_PROPERTY;
        for name in ["Side", "IsCivilian", "Kills", "Losses", "Inaccurate", "Arcing", "Shadow", "RechargeTime"] {
            assert!(host.has_kind(table, property_id(name).expect(name)), "{name}");
        }
        for name in ["RadiationLevel", "BerserkActive", "EmpActive", "Operational", "EffectiveArmorMultiplier", "AttachEffectActive", "InvulnerabilityKind", "Prone"] {
            assert!(!host.has_kind(table, property_id(name).expect(name)), "{name}");
        }
        let _ = legacy_own;
    });
}

#[test]
fn round31_state_properties_are_acl_safe() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let own = scene.own;
    let visible = scene.visible_enemy;
    let hidden = scene.hidden_enemy;
    // Cell radiation/gas visibility and unknown sentinels.
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(4, 4), property_id("RadiationLevel").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), property_id("RadiationLevel").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(cell_ref(99, 99), property_id("RadiationLevel").unwrap()).unwrap(), (0, Status::NotFound));
        assert_eq!(host.get(cell_ref(4, 4), property_id("VisibleGasCloud").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(4, 4), property_id("GasDensity").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), property_id("GasDensity").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(own as i64, property_id("RadiationExposed").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("RadiationExposed").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(hidden as i64, property_id("RadiationExposed").unwrap()).unwrap(), (0, Status::Gone));
    });
    // Berserk own/foreign bool vs own-only remaining.
    scene.sim.entities_mut_for_test().set_berserk_for_test(own, crate::sim::combat::BerserkState::for_test(true, 45));
    scene.sim.entities_mut_for_test().set_berserk_for_test(visible, crate::sim::combat::BerserkState::for_test(true, 20));
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("BerserkActive").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("BerserkRemaining").unwrap()).unwrap(), (45, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("BerserkActive").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("BerserkRemaining").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, property_id("BerserkActive").unwrap()).unwrap(), (0, Status::Gone));
    });
    // EMP own exact vs foreign bool.
    scene.sim.entities_mut_for_test().get_mut(own).unwrap().attachments_mut().emp_mut().run_for(30);
    scene.sim.entities_mut_for_test().get_mut(visible).unwrap().attachments_mut().emp_mut().run_for(20);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("EmpActive").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("EmpRemaining").unwrap()).unwrap(), (30, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("EmpActive").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("EmpRemaining").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, property_id("EmpActive").unwrap()).unwrap(), (0, Status::Gone));
    });
    // Operational own/visible bool, own reason; old Online value unchanged.
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("Operational").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("OperationalReason").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("OperationalReason").unwrap()).unwrap(), HIDDEN);
    });
    scene.sim.entities_mut_for_test().status_mut(own).unwrap().deactivated_mut_for_test().set_for_test(true);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("Operational").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("OperationalReason").unwrap()).unwrap(), (1, Status::Ok));
    });
    scene.sim.entities_mut_for_test().status_mut(own).unwrap().deactivated_mut_for_test().set_for_test(false);
    let structure = scene.sim.spawn_object("YARD", "Russians", 4, 5, 0, &scene.rules).expect("own structure");
    scene.sim.entities_mut_for_test().get_mut(structure).unwrap().set_building_online_for_test(false);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(structure as i64, property_id("Operational").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(structure as i64, property_id("OperationalReason").unwrap()).unwrap(), (3, Status::Ok));
        assert_eq!(host.get(structure as i64, property_id("Online").unwrap()).unwrap(), (0, Status::Ok));
    });
    // Temporal: attacker link remaining is own-exact; victim only targeted bool.
    scene.sim.entities_mut_for_test().get_mut(own).unwrap().temporal_mut().install_link(Box::new(
        crate::sim::temporal::TemporalLink::for_test(None, None, None, 45),
    ));
    scene.sim.entities_mut_for_test().get_mut(own).unwrap().temporal_mut().link_mut().unwrap().warp(visible);
    scene.sim.entities_mut_for_test().get_mut(visible).unwrap().temporal_mut().warp_under(own);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(visible as i64, property_id("TemporalTargeted").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("TemporalWarpRemaining").unwrap()).unwrap(), (45, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("TemporalWarpRemaining").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, property_id("TemporalTargeted").unwrap()).unwrap(), (0, Status::Gone));
    });
    // Targeted but unresolved head/link is Unknown (Unsupported), never a fake 0.
    scene.sim.entities_mut_for_test().get_mut(own).unwrap().temporal_mut().take_link();
    scene.sim.entities_mut_for_test().get_mut(own).unwrap().temporal_mut().warp_under(u64::MAX);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("TemporalTargeted").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("TemporalWarpRemaining").unwrap()).unwrap(), (0, Status::Unsupported));
    });
    // Effective fixed-point multipliers, AttachEffect and invulnerability.
    {
        let entity = scene.sim.entities_mut_for_test().get_mut(own).unwrap();
        entity.seldom.crate_multipliers.set_armor_multiplier_for_test(
            crate::util::native_x87::NativeF64Bits::from_bits(2.0_f64.to_bits()),
        );
        entity.seldom.crate_multipliers.set_firepower_multiplier_for_test(
            crate::util::native_x87::NativeF64Bits::from_bits(2.0_f64.to_bits()),
        );
        entity.seldom.crate_multipliers.set_level_for_test(crate::sim::crates::UpgradeKind::Range, 1);
        entity.seldom.crate_multipliers.set_level_for_test(crate::sim::crates::UpgradeKind::RateOfFire, 1);
    }
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("EffectiveArmorMultiplier").unwrap()).unwrap(), (131072, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("EffectiveFirepowerMultiplier").unwrap()).unwrap(), (131072, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("EffectiveSpeedMultiplier").unwrap()).unwrap(), (65536, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("EffectiveROFMultiplier").unwrap()).unwrap(), (52429, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("EffectiveWeaponRangeMultiplier").unwrap()).unwrap(), (81920, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("EffectiveArmorMultiplier").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(own as i64, property_id("AttachEffectActive").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("AttachEffectCount").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("AttachEffectRemaining").unwrap()).unwrap(), (0, Status::Ok));
    });
    let wh = scene.sim.interner_mut_for_test().intern("TESTWH");
    scene.sim.entities_mut_for_test().get_mut(own).unwrap().seldom.ares.attach_effects.attach(
        crate::sim::attach_effect::EffectOrigin::Warhead(wh),
        30,
        None,
    );
    scene.sim.entities_mut_for_test().get_mut(visible).unwrap().seldom.ares.attach_effects.attach(
        crate::sim::attach_effect::EffectOrigin::Warhead(wh),
        20,
        None,
    );
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("AttachEffectActive").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("AttachEffectCount").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("AttachEffectRemaining").unwrap()).unwrap(), (30, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("AttachEffectActive").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(visible as i64, property_id("AttachEffectCount").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(visible as i64, property_id("AttachEffectRemaining").unwrap()).unwrap(), HIDDEN);
    });
    let frame = scene.sim.session().binary_frame() as i32;
    scene.sim.entities_mut_for_test().set_invulnerability(own, Some(
        crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
            crate::sim::timer::CdTimer::started(frame, 100),
            crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
        ),
    ));
    scene.sim.entities_mut_for_test().set_invulnerability(visible, Some(
        crate::sim::superweapon::invulnerability::InvulnerabilityState::new(
            crate::sim::timer::CdTimer::started(frame, 100),
            crate::sim::superweapon::invulnerability::InvulnKind::ForceShield,
        ),
    ));
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("InvulnerabilityKind").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("IronCurtainActive").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("ForceShieldActive").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(visible as i64, property_id("InvulnerabilityKind").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(visible as i64, property_id("ForceShieldActive").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(visible as i64, property_id("IronCurtainActive").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden as i64, property_id("InvulnerabilityKind").unwrap()).unwrap(), (0, Status::Gone));
    });
}

#[test]
fn round31_strike_warning_delayed_channels_are_acl_safe() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let rules = scene.rules.clone();
    let americans = scene.sim.interner().get("Americans").expect("Americans");
    // Fogged cells: (10,10) hidden, (4,4)/(6,6) visible.
    // Dominator status Started without a real warning anim must not expose.
    *scene.sim.psychic_dominator_mut_for_test() = crate::sim::superweapon::psychic_dominator::PsychicDominatorState::for_test(
        1, (6, 6), Some(americans), None);
    scene.sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), property_id("StrikeKind").unwrap()).unwrap(), (0, Status::Ok));
    });
    // Actual anim option: announced warning appears only on the visible cell.
    *scene.sim.psychic_dominator_mut_for_test() = crate::sim::superweapon::psychic_dominator::PsychicDominatorState::for_test(
        1, (6, 6), Some(americans), Some(1));
    scene.sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), property_id("StrikeKind").unwrap()).unwrap(), (4, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), property_id("StrikeKind").unwrap()).unwrap(), HIDDEN);
    });
    *scene.sim.psychic_dominator_mut_for_test() = Default::default();
    // LightningStorm: every active instance (retail + more[]) is announced.
    let mut storm = crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(americans, (6, 6));
    storm.push_more_for_test(crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(americans, (4, 4)));
    *scene.sim.lightning_storm_mut_for_test() = storm;
    scene.sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), property_id("StrikeKind").unwrap()).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(cell_ref(4, 4), property_id("StrikeKind").unwrap()).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), property_id("StrikeKind").unwrap()).unwrap(), HIDDEN);
    });
    // Exact warning-only map query has stable sparse keys and never
    // enumerates an unannounced/fogged strike as a replacement hazard.
    let mut query = Query {
        scope: SCOPE_CELLS, area: Area::Map, type_ref: 0, owner: 0,
        viewpoint: 0, after: 0, max_scan: 32,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(property_id("StrikeKind").unwrap()),
            op: Op::Ne, value: 0,
        }],
    };
    scene.sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (first, status) = host.find(&query, 1).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(first.found, vec![((4 << 16) | 4, cell_ref(4, 4))]);
        query.after = first.resume.expect("next public warning");
        let (second, status) = host.find(&query, 1).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(second.found, vec![((6 << 16) | 6, cell_ref(6, 6))]);
        assert!(second.resume.is_none());
    });
    query.after = 0;
    // A remote visible warning must be included (not just a base-local
    // window), while an actual hidden concurrent storm must not change the
    // public result or examined row count. No native frame advancement.
    let russians = scene.sim.interner().get("Russians").expect("Russians");
    scene.sim.fog_mut_for_test().mark_visible_for_owner(russians, 14, 14);
    scene.sim.lightning_storm_mut_for_test().push_more_for_test(
        crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(americans, (14, 14)));
    scene.sim.lightning_storm_mut_for_test().push_more_for_test(
        crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(americans, (10, 10)));
    scene.sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query, 32).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found, vec![
            ((4 << 16) | 4, cell_ref(4, 4)),
            ((6 << 16) | 6, cell_ref(6, 6)),
            ((14 << 16) | 14, cell_ref(14, 14)),
        ]);
        assert_eq!(page.scanned, 3);
        assert!(page.resume.is_none());
        assert_eq!(host.get(cell_ref(10, 10), property_id("StrikeKind").unwrap()).unwrap(), HIDDEN);
    });
    *scene.sim.lightning_storm_mut_for_test() = Default::default();
    scene.sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let (page, status) = host.find(&query, 32).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(page.found.is_empty() && page.resume.is_none());
    });
    // Ares rules enable only Ares-specific deferred warnings; the stock
    // LightningStorm warning and its filter write stay public.
    let ares_yard = scene
        .sim
        .spawn_object("YARD", "Russians", 4, 5, 0, &rules)
        .expect("own structure for Ares strike checks");
    *scene.sim.lightning_storm_mut_for_test() =
        crate::sim::superweapon::lightning_storm::LightningStorm::raging_for_test(americans, (6, 6));
    let mut ares_rules = rules.clone();
    ares_rules.set_ares_for_test(true);
    scene.sim.with_module_host(&ares_rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(cell_ref(6, 6), property_id("StrikeKind").unwrap()).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(cell_ref(4, 4), property_id("StrikeKind").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), property_id("StrikeKind").unwrap()).unwrap(), HIDDEN);
        // Own building outside current sight remains HIDDEN under Ares.
        assert_eq!(host.get(ares_yard as i64, property_id("StrikeNuclearDamage").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(ares_yard as i64, property_id("StrikeSaleForecast").unwrap()).unwrap(), (0, Status::Unsupported));
        let (page, status) = host.find(&query, 32).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found, vec![((6 << 16) | 6, cell_ref(6, 6))]);
    });
    *scene.sim.lightning_storm_mut_for_test() = Default::default();
}

#[test]
fn standard_pending_delete_own_rows_are_gone_and_not_listed() {
    let scene = arena(BotSeatPolicy::StandardPlayer);
    let own = scene.own;
    let hidden = scene.hidden_enemy;
    let visible = scene.visible_enemy;
    let type_prop = property_id("Type").expect("Type");
    let owner_prop = property_id("Owner").expect("Owner");
    let health_prop = property_id("Health").expect("Health");
    let on_map = property_id("OnMap").expect("OnMap");
    let listed = |page: &FindPage, id: u64| page.found.iter().any(|&(_, r)| r == id as i64);
    let mut on_map_query = object_query();
    on_map_query.clauses.push(Clause {
        subject: ClauseSubject::Property(on_map),
        op: Op::Eq,
        value: 1,
    });
    let mut sim = scene.sim;
    let rules = scene.rules;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        let page = host.find(&object_query(), 64).unwrap().0;
        assert!(listed(&page, own), "live own object is listed");
        assert_eq!(host.get(own as i64, owner_prop).unwrap().1, Status::Ok);
    });
    // begin_uninit clears object_alive while the raw pending-delete row stays
    // resolvable until the frame-tail drain.
    assert!(sim.entities_mut_for_test().begin_uninit(own));
    assert!(sim.entities().get(own).is_some(), "raw row remains pending delete");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for prop in [type_prop, owner_prop, health_prop, on_map] {
            assert_eq!(
                host.get(own as i64, prop).unwrap(),
                (0, Status::Gone),
                "own pending-delete row answers Gone"
            );
        }
        assert!(!listed(&host.find(&object_query(), 64).unwrap().0, own));
        assert!(!listed(&host.find(&on_map_query, 64).unwrap().0, own));
        // Foreign gates are unchanged: visible enemy readable, hidden enemy Gone.
        assert_eq!(host.get(visible as i64, type_prop).unwrap().1, Status::Ok);
        assert_eq!(host.get(hidden as i64, type_prop).unwrap(), (0, Status::Gone));
    });
}

#[test]
fn standard_superweapon_ready_and_charge_percent_follow_native_admission() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [SuperWeaponTypes]\n0=SPHERE\n1=DRAIN\n\
         [SPHERE]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\n\
         [DRAIN]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\nUseChargeDrain=yes\n",
    )))
    .expect("superweapon admission rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_054);
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let sphere = sim.interner_mut_for_test().intern("SPHERE");
    let drain = sim.interner_mut_for_test().intern("DRAIN");
    sim.construct_house_supers_for_test(&rules, russians);
    assert!(sim.trigger_grant_super_for_test(&rules, russians, sphere, false));
    assert!(sim.trigger_grant_super_for_test(&rules, russians, drain, false));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let ready = property_id("Ready").expect("Ready");
    let charge = property_id("ChargePercent").expect("ChargePercent");
    let sw_ref = super_ref(0, 0);
    let drain_ref = super_ref(0, 1);
    let frame = sim.session().binary_frame() as i32;
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, ready).unwrap(), (0, Status::Ok));
    });
    // Charged then suspended: the stored charge flag survives, but the read
    // follows native CanFire (a held Super cannot fire).
    {
        let instance = sim.super_weapons_mut_for_test()
            .get_mut(&russians).unwrap().get_mut(&sphere).unwrap();
        instance.set_is_ready_for_test(true);
        instance.set_is_suspended_for_test(true);
        instance.set_charge_start_tick_for_test(frame);
        instance.set_charge_duration_for_test(0);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, ready).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(sw_ref, charge).unwrap(), (100, Status::Ok));
    });
    sim.super_weapons_mut_for_test()
        .get_mut(&russians).unwrap().get_mut(&sphere).unwrap()
        .set_is_suspended_for_test(false);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, ready).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(sw_ref, charge).unwrap(), (100, Status::Ok));
    });
    // UseChargeDrain: Ready follows the signed drain state, not is_ready.
    {
        let instance = sim.super_weapons_mut_for_test()
            .get_mut(&russians).unwrap().get_mut(&drain).unwrap();
        instance.set_is_active_for_test(true);
        instance.set_is_ready_for_test(true);
        instance.set_charge_start_tick_for_test(frame);
        instance.set_charge_duration_for_test(2_000_000);
        instance.set_charge_drain_state_for_test(0);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(drain_ref, ready).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(drain_ref, charge).unwrap(), (0, Status::Ok));
    });
    sim.super_weapons_mut_for_test()
        .get_mut(&russians).unwrap().get_mut(&drain).unwrap()
        .set_charge_drain_state_for_test(1);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(drain_ref, ready).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(drain_ref, charge).unwrap(), (100, Status::Ok));
    });
}

#[test]
fn standard_own_superweapon_and_house_outcome_props_are_own_only() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n[MTNK]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\n{drive}\
         [SuperWeaponTypes]\n0=SPHERE\n1=DRAIN\n\
         [SPHERE]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\n\
         [DRAIN]\nType=MultiMissile\nRechargeTime=1000\nIsPowered=no\nUseChargeDrain=yes\n",
    )))
    .expect("superweapon state rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_055);
    sim.resolve_type_handles(&rules);
    let russians = sim.interner().get("Russians").expect("Russians");
    let sphere = sim.interner_mut_for_test().intern("SPHERE");
    let drain = sim.interner_mut_for_test().intern("DRAIN");
    let actor = sim.spawn_object("MTNK", "Russians", 6, 6, 0, &rules).expect("own actor");
    assert_eq!(sim.houses().index_of(russians), Some(0));
    sim.construct_house_supers_for_test(&rules, russians);
    assert!(sim.trigger_grant_super_for_test(&rules, russians, sphere, false));
    assert!(sim.trigger_grant_super_for_test(&rules, russians, drain, true));
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let own_house = house_ref(0);
    let foreign_house = house_ref(1);
    let sw_ref = super_ref(0, 0);
    let drain_ref = super_ref(0, 1);
    let foreign_sw = super_ref(1, 0);
    let frame = sim.session().binary_frame() as i32;
    let super_state = [
        "SuperSuspended", "SuperChargeDrainState", "SuperOneTime", "SuperCanLose",
        "SuperChargeOwner", "SuperBuildingChargeCount",
    ];
    let house_target = [
        "SuperNukeTarget", "SuperEmpTarget", "SuperPreferredTarget",
        "SuperPreferredKind",
    ];
    // Reserved: a player is not told where a launched superweapon is aimed.
    let reserved = ["SuperDefenseCell", "SuperDefenseFrame"];
    let outcome_props = [
        "HouseHasWon", "HouseHasLost", "HouseOutcome", "HouseOutcomeTimerLeft",
        "HouseLeftGame", "HouseToDie", "HouseCiviliansEvacuated",
    ];
    let pid = |name: &str| property_id(name).unwrap_or_else(|| panic!("{name} ABI"));
    sim.houses_mut_for_test().get_mut(&russians).unwrap()
        .set_super_weapon_targets_for_test((3, 4), (5, 6), (7, 8), 2, (9, 10), 1234);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        for name in super_state.iter().chain(house_target.iter()).chain(outcome_props.iter()) {
            assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, pid(name)), "{name} available");
        }
        assert_eq!(host.get(own_house, pid("SuperNukeTarget")).unwrap(), (cell_ref(3, 4), Status::Ok));
        assert_eq!(host.get(own_house, pid("SuperEmpTarget")).unwrap(), (cell_ref(5, 6), Status::Ok));
        assert_eq!(host.get(own_house, pid("SuperPreferredTarget")).unwrap(), (cell_ref(7, 8), Status::Ok));
        assert_eq!(host.get(own_house, pid("SuperPreferredKind")).unwrap(), (2, Status::Ok));
        for name in reserved {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, pid(name)), "{name} reserved");
            assert_eq!(host.get(own_house, pid(name)).unwrap(), (0, Status::Unsupported), "{name} reserved");
        }
        assert_eq!(host.get(own_house, pid("HouseHasWon")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseHasLost")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseOutcome")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseOutcomeTimerLeft")).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseLeftGame")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseToDie")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseCiviliansEvacuated")).unwrap(), (0, Status::Ok));
        for name in house_target.iter().chain(outcome_props.iter()) {
            assert_eq!(host.get(foreign_house, pid(name)).unwrap(), HIDDEN, "{name} foreign house HIDDEN");
        }
        assert_eq!(host.get(sw_ref, pid("SuperSuspended")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(sw_ref, pid("SuperChargeDrainState")).unwrap(), (-1, Status::Ok));
        assert_eq!(host.get(sw_ref, pid("SuperOneTime")).unwrap(), (0, Status::Ok));
        // Trigger-granted repeating Super clears can_lose; one-time grant keeps it.
        assert_eq!(host.get(sw_ref, pid("SuperCanLose")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(drain_ref, pid("SuperCanLose")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(sw_ref, pid("SuperChargeOwner")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(sw_ref, pid("SuperBuildingChargeCount")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(drain_ref, pid("SuperOneTime")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(drain_ref, pid("SuperChargeDrainState")).unwrap(), (1, Status::Ok));
        for name in super_state {
            assert_eq!(host.get(foreign_sw, pid(name)).unwrap(), HIDDEN, "{name} foreign super HIDDEN");
        }
    });
    {
        let instance = sim.super_weapons_mut_for_test()
            .get_mut(&russians).unwrap().get_mut(&sphere).unwrap();
        instance.set_is_suspended_for_test(true);
        instance.set_charge_drain_state_for_test(2);
        instance.set_providers_for_test(&[actor, actor.wrapping_add(77)], 100, frame as u32);
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(sw_ref, pid("SuperSuspended")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(sw_ref, pid("SuperChargeDrainState")).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(sw_ref, pid("SuperChargeOwner")).unwrap(), (actor as i64, Status::Ok));
        assert_eq!(host.get(sw_ref, pid("SuperBuildingChargeCount")).unwrap(), (1, Status::Ok));
        let query = Query {
            scope: vera20k_wasm_ext::SCOPE_SUPER_WEAPONS,
            area: Area::Map,
            type_ref: 0,
            owner: own_house,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(pid("SuperSuspended")),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found, vec![(0, sw_ref)]);
    });
    {
        let house = sim.houses_mut_for_test().get_mut(&russians).unwrap();
        house.supply_result_flags_for_test(
            true, false, crate::sim::timer::CdTimer::started(frame, 100));
        house.mark_left_game_for_test();
        house.mark_civilians_evacuated_for_test();
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own_house, pid("HouseHasWon")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseHasLost")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseOutcome")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseOutcomeTimerLeft")).unwrap(), (100, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseLeftGame")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseCiviliansEvacuated")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseToDie")).unwrap(), (0, Status::Ok));
        let query = Query {
            scope: SCOPE_HOUSES,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(pid("HouseOutcome")),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 1024,
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found, vec![(0, own_house)]);
    });
    {
        let house = sim.houses_mut_for_test().get_mut(&russians).unwrap();
        house.supply_result_flags_for_test(false, true, crate::sim::timer::CdTimer::default());
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own_house, pid("HouseHasWon")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseHasLost")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseOutcome")).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseOutcomeTimerLeft")).unwrap(), (-1, Status::Ok));
    });
    {
        let house = sim.houses_mut_for_test().get_mut(&russians).unwrap();
        house.supply_result_flags_for_test(false, false, crate::sim::timer::CdTimer::default());
        assert!(house.flag_to_die_for_test(frame));
    }
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own_house, pid("HouseOutcome")).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseToDie")).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own_house, pid("HouseOutcomeTimerLeft")).unwrap(), (-1, Status::Ok));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        for name in super_state.iter().chain(house_target.iter()).chain(outcome_props.iter()) {
            assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, pid(name)), "{name} standard-only");
        }
    });
}

#[test]
fn round32_attach_effect_active_filtering_and_range_extra_unsupported() {
    let ini = rules_ini_with_extra(
        "[AttachEffectTypes]\n0=AEMULT\n1=AEEXTRA\n\
         [AEMULT]\nDuration=30\nWeaponRange.Multiplier=1.5\n\
         [AEEXTRA]\nDuration=40\nWeaponRange.ExtraRange=2\n",
    );
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("round32 phobos rules");
    rules.set_phobos_for_test(true);
    let effects = rules.attach_effect_types().types().to_vec();
    assert_eq!(effects.len(), 2, "AEMULT then AEEXTRA");
    let mut scene = arena_with_rules(BotSeatPolicy::StandardPlayer, false, rules);
    let own = scene.own;
    {
        let entity = scene.sim.entities_mut_for_test().get_mut(own).unwrap();
        let list = entity.phobos_attach_effects_mut();
        let _ = list.attach(
            0,
            crate::sim::attach_effect::AttachEffectParams {
                delay: -1,
                ..Default::default()
            },
            &effects[0],
            crate::sim::attach_effect::AttachPolicy::default(),
            None,
            &[],
            Default::default(),
        );
        let _ = list.attach(
            1,
            crate::sim::attach_effect::AttachEffectParams {
                delay: -1,
                ..Default::default()
            },
            &effects[1],
            crate::sim::attach_effect::AttachPolicy::default(),
            None,
            &[],
            Default::default(),
        );
        assert!(list.instance_mut(0).unwrap().initialize_undelayed());
        // Instance 1 is attached but still uninitialized/pending: must not
        // count as active even though its remaining duration is 40.
        assert!(!list.instances()[1].has_initialized());
    }
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(own)
        .unwrap()
        .recalculate_phobos_stat_multipliers(&effects);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        // Only AEMULT (30 frames, multiplier 1.5) is active; pending AEEXTRA
        // (40 frames, flat ExtraRange=2) is excluded.
        assert_eq!(host.get(own as i64, property_id("AttachEffectActive").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("AttachEffectCount").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("AttachEffectRemaining").unwrap()).unwrap(), (30, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("EffectiveWeaponRangeMultiplier").unwrap()).unwrap(), (98304, Status::Ok));
        // Operational is only power/offline/derelict: its true value does not
        // include EMP/Temporal, so consumers must combine these own/visible facts.
        assert_eq!(host.get(own as i64, property_id("Operational").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("EmpActive").unwrap()).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("TemporalTargeted").unwrap()).unwrap(), (0, Status::Ok));
    });
    // Make AEEXTRA active: it now counts, but its nonzero flat ExtraRange makes
    // a pure multiplier unrepresentable, so the read is Unknown (Unsupported).
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(own)
        .unwrap()
        .phobos_attach_effects_mut()
        .instance_mut(1)
        .unwrap()
        .initialize_undelayed();
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(own)
        .unwrap()
        .recalculate_phobos_stat_multipliers(&effects);
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(own as i64, property_id("AttachEffectCount").unwrap()).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("AttachEffectRemaining").unwrap()).unwrap(), (30, Status::Ok));
        assert_eq!(host.get(own as i64, property_id("EffectiveWeaponRangeMultiplier").unwrap()).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn round32_radiation_positive_exposure_and_fog_cell_are_current_sight() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let own = scene.own;
    let visible = scene.visible_enemy;
    let hidden = scene.hidden_enemy;
    // Real stock radiation site at our own tank cell, spread 10 covers (6,6)
    // and the fogged (10,10) cell; rad_level 100 is below Rules RadLevelMax.
    scene.sim.apply_radiation_detonation_for_test(
        crate::sim::radiation::RadDetonation {
            rx: 4,
            ry: 4,
            rad_level: 100,
            spread: 10,
            rad_type: None,
            firing_house: None,
            invoker: None,
        },
        "TEMPERATE",
        &scene.rules,
    );
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        let level = host
            .get(cell_ref(4, 4), property_id("RadiationLevel").unwrap())
            .unwrap();
        assert!(level.0 > 0 && level.1 == Status::Ok, "{level:?}");
        // A fogged cell with a real site contribution still answers HIDDEN.
        assert_eq!(
            host.get(cell_ref(10, 10), property_id("RadiationLevel").unwrap()).unwrap(),
            HIDDEN,
        );
        assert_eq!(
            host.get(own as i64, property_id("RadiationExposed").unwrap()).unwrap(),
            (1, Status::Ok),
        );
        assert_eq!(
            host.get(visible as i64, property_id("RadiationExposed").unwrap()).unwrap(),
            (1, Status::Ok),
        );
        assert_eq!(
            host.get(hidden as i64, property_id("RadiationExposed").unwrap()).unwrap(),
            (0, Status::Gone),
        );
    });
}

#[test]
fn round36_gas_cloud_positive_density_and_fog_hidden() {
    let ini = rules_ini_with_extra(
        "[Particles]\n0=GasP\n1=SmokeP\n[GasP]\nBehavesLike=Gas\nMaxEC=0\n[SmokeP]\nBehavesLike=Smoke\nMaxEC=0\n",
    );
    let rules = crate::rules::ruleset::RuleSet::from_ini(&ini).expect("gas rules");
    let mut scene = arena_with_rules(BotSeatPolicy::StandardPlayer, false, rules);
    let system = scene
        .sim
        .particle_systems_mut_for_test()
        .install_gas_cloud_for_test(&scene.rules, &[((4, 4), 4), ((6, 6), 2), ((10, 10), 2)])
        .expect("gas cloud fixture");
    assert_ne!(system, 0);
    assert!(scene.sim.particle_systems_mut_for_test()
        .push_non_gas_particle_for_test(&scene.rules, system, (4, 4)));
    assert!(scene.sim.particle_systems_mut_for_test()
        .mark_first_gas_fixture_particle_deleted(system));
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        // Current-sight cell reports live gas particle density; the same
        // cloud on a fogged cell stays HIDDEN, and off-map is NotFound.
        assert_eq!(host.get(cell_ref(4, 4), property_id("VisibleGasCloud").unwrap()).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(4, 4), property_id("GasDensity").unwrap()).unwrap(), (3, Status::Ok));
        assert_eq!(host.get(cell_ref(10, 10), property_id("VisibleGasCloud").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(cell_ref(10, 10), property_id("GasDensity").unwrap()).unwrap(), HIDDEN);
        assert_eq!(host.get(cell_ref(99, 99), property_id("GasDensity").unwrap()).unwrap(), (0, Status::NotFound));
        let mut query = Query {
            scope: SCOPE_CELLS, area: Area::Rect { cell: cell_ref(4, 4), width: 7, height: 7 },
            type_ref: 0, owner: 0, viewpoint: 0, after: 0, max_scan: 1024,
            clauses: vec![
                Clause { subject: ClauseSubject::Property(property_id("VisibleGasCloud").unwrap()),
                    op: Op::Eq, value: 1 },
                Clause { subject: ClauseSubject::Property(property_id("GasDensity").unwrap()),
                    op: Op::Ge, value: 2 },
            ],
        };
        let (whole, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let refs: Vec<_> = whole.found.iter().map(|&(_, reference)| reference).collect();
        assert_eq!(refs, vec![cell_ref(4, 4), cell_ref(6, 6)]);
        let (first, status) = host.find(&query, 1).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(first.found, whole.found[..1]);
        // The wire host uses last key + 1 for a full page with no
        // scan-limit resume (crates/wasm-ext/src/host.rs).
        query.after = first.resume.unwrap_or_else(|| first.found[0].0.saturating_add(1));
        let (rest, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(rest.found, whole.found[1..]);
    });
    {
        let batch = BatchReadIndex::default();
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).unwrap()
            .with_callback_batch(Some(&batch));
        let prop = property_id("GasDensity").unwrap();
        assert_eq!(view.get(cell_ref(4, 4), prop).unwrap(), (3, Status::Ok));
        assert_eq!(batch.initialized(), (false, true, false));
        let second = StandardSeatView::new(&scene.sim, &scene.rules, 0).unwrap()
            .with_callback_batch(Some(&batch));
        assert_eq!(second.get(cell_ref(6, 6), prop).unwrap(), (2, Status::Ok));
        assert_eq!(second.get(cell_ref(10, 10), prop).unwrap(), HIDDEN);
    }
    // No frame advancement: a native mutation between queries must not reuse
    // the earlier visibility or particle aggregate.
    scene.sim.particle_systems_mut_for_test()
        .install_gas_cloud_for_test(&scene.rules, &[((6, 6), 1)])
        .expect("replacement gas cloud");
    scene.sim.with_module_host(&scene.rules, ModuleSource::Bot(0), |host| {
        let prop = property_id("GasDensity").unwrap();
        assert_eq!(host.get(cell_ref(4, 4), prop).unwrap(), (0, Status::Ok));
        let query = Query {
            scope: SCOPE_CELLS, area: Area::Rect { cell: cell_ref(4, 4), width: 7, height: 7 },
            type_ref: 0, owner: 0, viewpoint: 0, after: 0, max_scan: 1024,
            clauses: vec![Clause { subject: ClauseSubject::Property(prop), op: Op::Gt, value: 0 }],
        };
        let (page, status) = host.find(&query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert_eq!(page.found.len(), 1);
        assert_eq!(page.found[0].1, cell_ref(6, 6));
    });
}



// Actual guest imports (source fixture only until the execution gate opens):
// direct get, get_many and a second get use one real callback index. A second
// callback at the same frame must begin with an entirely fresh index.
#[test]
fn standard_guest_read_index_is_callback_local_across_imports() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let source = ModuleSource::Bot(0);
    let actor = scene.own;
    let count = property_id("IncomingShotCount").unwrap();
    let frames = property_id("IncomingShotMinFrames").unwrap();
    let damage = property_id("IncomingShotDamage").unwrap();
    let digest = property_id("RulesDigest").unwrap();
    let expected = scene.rules.simulation_config_hash() as i64;
    let guest = wat::parse_str(format!(r#"(module
      (import "vera:sim@1.0" "get" (func $get (param i64 i32 i32) (result i32)))
      (import "vera:sim@1.0" "get_many" (func $many (param i32 i32 i32 i32 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (func (export "on_frame")
        (i64.store (i32.const 128) (i64.const {actor}))
        (i32.store (i32.const 136) (i32.const {count}))
        (i32.store (i32.const 140) (i32.const {frames}))
        (i32.store (i32.const 144) (i32.const {damage}))
        (i32.store (i32.const 0)
          (call $get (i64.const {actor}) (i32.const {count}) (i32.const 32)))
        (i32.store (i32.const 4)
          (call $many (i32.const 128) (i32.const 1) (i32.const 136)
            (i32.const 3) (i32.const 40) (i32.const 16)))
        (i32.store (i32.const 8)
          (call $get (i64.const {global}) (i32.const {digest}) (i32.const 64)))
        (i32.store (i32.const 12)
          (call $get (i64.const {global}) (i32.const {digest}) (i32.const 72)))
      ))"#, global=(REF_GLOBAL << REF_KIND_SHIFT))).unwrap();
    scene.sim.install_ext_module(&scene.rules, source, &guest).unwrap();
    for _ in 0..2 {
        scene.sim.with_ext_module(&scene.rules, None, &mut Default::default(), 0, |module, host| {
            assert_eq!(host.read_batch.as_ref().unwrap().initialized(), (false, false, false));
            module.call(vera20k_wasm_ext::Export::Frame, 300_000, host).unwrap();
            assert_eq!(host.read_batch.as_ref().unwrap().initialized(), (true, false, true));
            let query = Query {
                scope: SCOPE_OBJECTS, area: Area::Map, type_ref: 0, owner: 0,
                viewpoint: 0, after: 0, max_scan: 1024,
                clauses: vec![Clause { subject: ClauseSubject::Property(count), op: Op::Gt, value: 0 }],
            };
            let (page, status) = host.find(&query, 64).unwrap();
            assert_eq!(status, Status::Ok);
            assert!(page.found.is_empty());
            assert_eq!(host.read_batch.as_ref().unwrap().initialized(), (true, false, true));
        });
        let mem = scene.sim.ext_modules().slot_memory_for_test(0);
        for at in [0, 4, 8, 12] {
            assert_eq!(i32::from_le_bytes(mem[at..at+4].try_into().unwrap()), Status::Ok as i32);
        }
        assert_eq!(i32::from_le_bytes(mem[16..20].try_into().unwrap()), 3);
        let read = |at: usize| i64::from_le_bytes(mem[at..at+8].try_into().unwrap());
        assert_eq!((read(32), read(40), read(48), read(56)), (0, 0, -1, -1));
        assert_eq!((read(64), read(72)), (expected, expected));
    }
}

// UP-15: the submitting code below runs inside actual Wasm linear memory;
// the host harness only installs/seats it and observes native state.
#[test]
fn standard_guest_move_admission_dispatch_and_real_position() {
    use super::super::ingress::recent_receipts;
    use crate::sim::ext_state::DispatchState;
    use vera20k_wasm_ext_abi::ingress_v1 as c;
    for (revoke, restore) in [(false, false), (true, false), (false, true)] {
        let mut scene = two_standard_arena();
        let path = {
            let terrain = scene.sim.resolved_terrain().expect("guest move terrain");
            crate::sim::pathfinding::PathGrid::from_resolved_terrain(terrain)
        };
        let source = ModuleSource::Bot(0);
        let target = cell_ref(8, 4);
        let actor = scene.own;
        let foreign = scene.visible_enemy;
        let guest = wat::parse_str(format!(r#"(module
          (import "vera:sim@1.0" "frame" (func $frame (result i32)))
          (import "vera:copilot@1.0" "order_at" (func $order (param i32 i32 i32 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (func (export "on_frame")
            (if (i32.load (i32.const 96)) (then return))
            (i32.store (i32.const 96) (i32.const 1))
            (i32.store (i32.const 260) (i32.const 1))
            (i64.store (i32.const 264) (i64.const {target}))
            (i64.store (i32.const 280) (i64.const {foreign}))
            (i32.store (i32.const 0) (call $order (call $frame) (i32.const 0) (i32.const 256) (i32.const 32) (i32.const 32)))
            (i64.store (i32.const 280) (i64.const {actor}))
            (i32.store (i32.const 4) (call $order (call $frame) (i32.const 1) (i32.const 256) (i32.const 32) (i32.const 40)))
            (i32.store (i32.const 8) (call $order (call $frame) (i32.const 0) (i32.const 256) (i32.const 32) (i32.const 48)))
            (i32.store (i32.const 12) (call $order (call $frame) (i32.const 0) (i32.const 256) (i32.const 32) (i32.const 56)))
            (i32.store (i32.const 16) (call $order (i32.sub (call $frame) (i32.const 1)) (i32.const 0) (i32.const 256) (i32.const 32) (i32.const 64)))
            (i64.store (i32.const 264) (i64.const {alternate}))
            (i32.store (i32.const 20) (call $order (call $frame) (i32.const 0) (i32.const 256) (i32.const 32) (i32.const 72)))))"#,
            alternate = cell_ref(8, 5))).unwrap();
        scene.sim.install_ext_module(&scene.rules, source, &guest).unwrap();
        let frame = scene.sim.session().binary_frame();
        let cell = |sim: &Simulation| {
            let p = &sim.entities().get(actor).expect("tank survives").position;
            (p.rx(), p.ry())
        };
        assert_eq!(cell(&scene.sim), (4, 4));
        scene.sim.run_ext_module_phase_impl(&scene.rules, None, &mut Default::default());
        let memory = scene.sim.ext_modules().slot_memory_for_test(0);
        let status = |at: usize| i32::from_le_bytes(memory[at..at+4].try_into().unwrap());
        let result = |at: usize| i64::from_le_bytes(memory[at..at+8].try_into().unwrap());
        assert_eq!(status(0), Status::Refused as i32, "foreign actor cannot consume ordinal zero");
        for at in [4, 8, 12, 16, 20] { assert_eq!(status(at), Status::Ok as i32); }
        assert_eq!((result(40), result(48), result(56), result(64), result(72)),
            (c::SEQUENCE_GAP, c::QUEUED, c::DUPLICATE, c::STALE_FRAME, c::CONFLICT));
        assert_eq!(cell(&scene.sim), (4, 4), "admission is not movement");
        assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
        if restore {
            // The minimal snapshot fixture restores claims/modules only; carry
            // the arena map authority forward so the fixture frame's Foot
            // precheck can run on the restored simulation.
            let terrain = scene.sim.resolved_terrain().cloned();
            let zones = scene.sim.zone_grid().cloned();
            let saved_path = scene.sim.path_grid_snapshot();
            let bounds = scene.sim.playfield_bounds();
            scene.sim = restored_arena(&scene);
            *scene.sim.resolved_terrain_mut_for_test() = terrain;
            *scene.sim.zone_grid_mut_for_test() = zones;
            *scene.sim.path_grid_mut_for_test() = saved_path;
            scene.sim.set_playfield_bounds_for_test(bounds);
            assert_eq!(scene.sim.session().binary_frame(), frame);
            assert_eq!(cell(&scene.sim), (4, 4));
        }
        if revoke {
            let owner = scene.sim.houses().order()[0];
            scene.sim.houses_mut_for_test().get_mut(&owner).unwrap().set_player_control_for_test(true);
        }
        for _ in 0..600 {
            scene.sim.advance_tick(&[], Some(&scene.rules), Some(&path),
                Some(scene.rules.overlay_registry()), 67);
            let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
            if !page.receipts.is_empty() && (revoke || cell(&scene.sim) == (8, 4)) { break; }
        }
        let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
        assert!(!page.gap);
        assert_eq!(page.receipts.len(), 1);
        let receipt = page.receipts[0].receipt;
        assert_eq!((receipt.ticket.frame, receipt.ticket.ordinal, receipt.requested), (frame, 0, 1));
        assert_eq!(receipt.state, DispatchState::ReceiverResults);
        assert_eq!((receipt.applied, receipt.refused), if revoke { (0, 1) } else { (1, 0) });
        assert_eq!(cell(&scene.sim), if revoke { (4, 4) } else { (8, 4) });
        let foreign_page = recent_receipts(&scene.sim, 1, 0, 16).unwrap();
        assert!(foreign_page.receipts.is_empty(), "other seat cannot see private journal");
    }
}

// The report is private to this probe's linear memory, not an ABI. Locate the
// framed record for the dynamic seat and exact serial, never an engine-made
// expected record. Fail on ambiguity or missing decoded Guest evidence.
fn up15_sdk_report(sim: &Simulation, slot: usize, seat_house: i64, serial: u64) -> Option<[u64; 9]> {
    const HEAD: u64 = 0x4150_3032_3255_5031;
    const TAIL: u64 = 0x9b08_ac4a_db51_b5e4;
    let memory = sim.ext_modules().slot_memory_for_test(slot);
    let mut found = None;
    for (i, word) in memory.chunks_exact(8).enumerate() {
        if word != HEAD.to_le_bytes().as_slice() { continue; }
        let Some(bytes) = memory.get(i*8..i*8+9*8) else { continue; };
        if !bytes.ends_with(&TAIL.to_le_bytes()) { continue; }
        let words: [u64; 9] = std::array::from_fn(|i|
            u64::from_le_bytes(bytes[i*8..i*8+8].try_into().unwrap()));
        if words[1] != seat_house as u64 || words[2] != serial { continue; }
        if let Some(previous) = found { assert_eq!(previous, words, "ambiguous Guest proof"); }
        found = Some(words);
    }
    found
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Up15ProductionCase { Delivery, PaidCancel, LoseOne, LoseAll }

// Requires separately compiled, real Rust SDK consumer artifacts. Deliberately
// ignored while the source gate is closed. Missing artifacts are hard failures.
#[test]
#[ignore = "UP-15: requires authorized SDK guest artifacts; see takeover trace"]
fn standard_sdk_guest_production_delivery_and_paid_cancel() {
    up15_sdk_native_production(Up15ProductionCase::Delivery, "AP022_UP15_DELIVERY_WASM");
    up15_sdk_native_production(Up15ProductionCase::PaidCancel, "AP022_UP15_CANCEL_WASM");
}

#[test]
#[ignore = "UP-15: requires authorized factory-loss SDK guest artifact"]
fn standard_sdk_guest_factory_destruction_settlement() {
    up15_sdk_native_production(Up15ProductionCase::LoseOne, "AP022_UP15_FACTORY_LOSS_WASM");
    up15_sdk_native_production(Up15ProductionCase::LoseAll, "AP022_UP15_FACTORY_LOSS_WASM");
}

fn up15_sdk_native_production(case: Up15ProductionCase, variable: &str) {
    use super::super::ingress::recent_receipts;
    use crate::sim::production::{FactoryHolder, ProductionCategory};
    use crate::sim::ext_state::DispatchState;
    use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags, RAD_NO_ATTACKER};
    const START: u64 = 1;
    const BIRTH: u64 = 2;
    const REFUND: u64 = 4;
    const ABANDON: u64 = 8;
    const FOLLOW: u64 = 16;
    const REPEAT: u64 = 32;
    const GENERATION: u64 = 64;
    const RELEASED: u64 = 128;
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[General]
MaxDamage=10000
[Countries]
0=Russians
1=Americans
         [VehicleTypes]
0=PROBEUNIT
[BuildingTypes]
0=PROBEFACTORY
         [PROBEUNIT]
Owner=Russians,Americans
Cost=540
Strength=300
Speed=4
TechLevel=1
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
MovementZone=Normal
         [PROBEFACTORY]
Owner=Russians,Americans
Factory=UnitType
Strength=1000
Foundation=1x1
         TechLevel=1
WeaponsFactory=yes
ExitCoord=512,256,0
Crewed=no
Explodes=no
         [Warheads]
0=PROBEWH
[PROBEWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
",
    )).expect("UP15 fixture rules");
    let wasm = std::fs::read(std::env::var(variable).expect(variable)).expect("SDK wasm artifact");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15009);
    let producers = [8, 14].map(|x| sim.spawn_object("PROBEFACTORY", "Russians", x, 10, 0, &rules).unwrap());
    // Retain a live nonproducer so destroying the last factory does not
    // defeat the house or revoke the test's real StandardPlayer seat.
    let anchor = sim.spawn_object("PROBEUNIT", "Russians", 3, 3, 0, &rules).unwrap();
    sim.spawn_object("PROBEUNIT", "Americans", 22, 22, 0, &rules).unwrap();
    sim.resolve_type_handles(&rules);
    let owner = sim.houses().order()[0];
    let other = sim.houses().order()[1];
    sim.houses_mut_for_test().get_mut(&owner).unwrap().economy_mut_for_test().set_credits_for_test(10_000);
    sim.houses_mut_for_test().get_mut(&other).unwrap().set_is_human_for_test(false);
    sim.houses_mut_for_test().mark_bot_seats([0, 1]);
    for seat in 0..=1 {
        assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(u32::from(seat), seat, BotSeatPolicy::StandardPlayer));
        sim.install_ext_module(&rules, ModuleSource::Bot(seat), &wasm).unwrap();
    }
    let initial = sim.houses()[&owner].economy().credits();
    let holder = FactoryHolder::House(owner, ProductionCategory::Vehicle);
    let loss = matches!(case, Up15ProductionCase::LoseOne | Up15ProductionCase::LoseAll);
    let cancel = matches!(case, Up15ProductionCase::PaidCancel | Up15ProductionCase::LoseAll);
    let mut serial = None;
    let mut generation = None;
    let mut paid = false;
    let mut destroyed = Vec::new();
    let mut witnessed_after_loss = false;
    for _ in 0..6000 {
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 67);
        let statuses = sim.ext_modules().status();
        assert_eq!(statuses.len(), 2);
        assert!(statuses.iter().all(|(_, stopped)| stopped.is_none()), "SDK assertion or module trap: {case:?}");
        let mut damage_now = None;
        if let Some(factory) = sim.production().factories().factory(holder) {
            if let Some(id) = factory.view().object.and_then(|o| o.entity_id) {
                assert_eq!(*serial.get_or_insert(id), id, "one true held serial");
                assert_eq!(*generation.get_or_insert(factory.view().construction_order()), factory.view().construction_order());
                assert!(factory.queue().is_empty(), "no appended copy");
                assert_eq!(sim.entities().get(id).unwrap().owner(), owner);
                assert!(sim.entities().in_limbo(id));
                paid |= factory.balance() < 540;
                if !destroyed.is_empty() && case == Up15ProductionCase::LoseOne {
                    witnessed_after_loss |= !sim.entities().is_object_alive(destroyed[0]);
                }
                // Destroy the native selected producer only AFTER the real
                // Guest decoded the start AND observed a partially-paid
                // same-generation holder. No direct native queue/cancel call.
                if loss && destroyed.is_empty() && factory.balance() > 0 && factory.balance() < 540
                    && up15_sdk_report(&sim, 0, house_ref(0), id)
                        .is_some_and(|p| p[6] & (START | GENERATION) == (START | GENERATION)
                            && p[7] == factory.view().construction_order())
                {
                    let selected = sim.object_find_factory(&rules, id, false, true)
                        .expect("real current eligible producer");
                    assert!(producers.contains(&selected));
                    damage_now = Some(selected);
                }
            }
        }
        if let Some(selected) = damage_now {
            let wh = sim.interner_mut_for_test().intern("PROBEWH");
            let targets = if case == Up15ProductionCase::LoseAll {
                vec![selected, *producers.iter().find(|&&p| p != selected).unwrap()]
            } else { vec![selected] };
            for victim in targets {
                assert!(sim.entities().is_object_alive(victim));
                sim.commit_direct_damage_receiver(
                    &rules, Some(rules.overlay_registry()),
                    EntityDamageEvent::direct_receiver(victim, 10000, 0, RAD_NO_ATTACKER, None, wh,
                        ReceiverCallFlags { ignore_defenses: true, arg6: false }),
                    &mut crate::sim::world::FrameEffects::default(),
                );
                destroyed.push(victim);
            }
        }
        if let Some(id) = serial {
            let proof = up15_sdk_report(&sim, 0, house_ref(0), id);
            let settled = if cancel {
                !sim.entities().contains(id) && proof.is_some_and(|p|
                    p[6] & (START | REFUND | ABANDON | REPEAT | GENERATION)
                        == (START | REFUND | ABANDON | REPEAT | GENERATION))
            } else {
                sim.entities().contains(id) && !sim.entities().in_limbo(id)
                    && proof.is_some_and(|p| p[6] & (START | BIRTH | GENERATION | RELEASED)
                        == (START | BIRTH | GENERATION | RELEASED))
            };
            if settled && destroyed.iter().all(|p| !sim.entities().contains(*p)) { break; }
        }
    }
    // Deliver any outstanding receiver callback and detect duplicate events.
    for _ in 0..12 {
        sim.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 67);
    }
    let statuses = sim.ext_modules().status();
    assert_eq!(statuses.len(), 2);
    assert!(statuses.iter().all(|(_, stopped)| stopped.is_none()));
    let id = serial.expect("actual held product observed");
    let proof = up15_sdk_report(&sim, 0, house_ref(0), id).expect("dynamic Guest decode proof");
    assert_eq!(proof[7], generation.expect("real shared holder generation"));
    assert_eq!(proof[6] & (START | GENERATION), START | GENERATION);
    assert!(paid);
    assert!(sim.entities().is_object_alive(anchor), "seat remains alive independently of factories");
    assert_eq!(destroyed.len(), match case {
        Up15ProductionCase::LoseOne => 1, Up15ProductionCase::LoseAll => 2, _ => 0,
    });
    for producer in producers {
        assert_eq!(sim.entities().contains(producer), !destroyed.contains(&producer));
    }
    let observer = up15_sdk_report(&sim, 1, house_ref(1), 0).expect("observer Guest initialized");
    assert_eq!(&observer[2..8], &[0; 6], "no foreign private decode");
    let page = recent_receipts(&sim, 0, 0, 16).unwrap();
    assert!(!page.gap);
    let first = page.receipts.first().expect("native start receipt").receipt;
    assert_eq!(first.state, DispatchState::ReceiverResults);
    assert_eq!((first.ticket.ordinal, first.requested, first.applied, first.refused), (0, 1, 1, 0));
    assert!(recent_receipts(&sim, 1, 0, 16).unwrap().receipts.is_empty());
    if cancel {
        assert_eq!(proof[6], START | REFUND | ABANDON | REPEAT | GENERATION |
            (if case == Up15ProductionCase::PaidCancel { FOLLOW } else { 0 }));
        assert_eq!(page.receipts.len(), if case == Up15ProductionCase::PaidCancel { 3 } else { 2 });
        assert_eq!(proof[3], 0);
        assert!(proof[4] > 0 && proof[5] > 0);
        assert_eq!(proof[4] + proof[5], 540, "fixture cost is constant");
        assert!(!sim.entities().contains(id), "same held serial discarded");
        assert!(sim.production().factories().factory(holder).is_none_or(|f| f.view().object.is_none()));
        assert_eq!(sim.houses()[&owner].economy().credits(), initial,
            "paid debit and actual native refund net to zero; no repeat refund");
    } else {
        assert_eq!(proof[6] & !(FOLLOW), START | BIRTH | GENERATION | RELEASED);
        assert_eq!(page.receipts.len(), if proof[6] & FOLLOW != 0 { 2 } else { 1 });
        assert_eq!((proof[4], proof[5]), (0, 0));
        assert!(sim.entities().contains(id) && !sim.entities().in_limbo(id), "same serial actually delivered");
        assert_eq!(sim.entities().get(id).unwrap().owner(), owner);
        assert!(sim.order_actor_admits(id), "released product is an admitted actor");
        assert!(producers.contains(&proof[3]) && !destroyed.contains(&proof[3]),
            "Guest decoded the actual surviving producer, not the dead selected one");
        assert_eq!(initial - sim.houses()[&owner].economy().credits(), 540);
        if case == Up15ProductionCase::LoseOne {
            assert!(witnessed_after_loss, "same-generation paid holder survives real producer loss");
        }
    }
}

#[test]
fn standard_seat_disguise_relation_is_worn_house_and_invalid_house_fails_closed() {
    let mut scene = arena(BotSeatPolicy::StandardPlayer);
    let hidden = scene.hidden_enemy;
    let visible = scene.visible_enemy;
    let own = scene.own;
    let relation = property_id("Relation").expect("Relation");
    let owner_prop = property_id("Owner").expect("Owner");
    let visible_prop = property_id("Visible").expect("Visible");
    let russian = scene.sim.interner().get("Russians").expect("Russians");
    let american = scene.sim.interner().get("Americans").expect("Americans");
    let russian_index = scene.sim.houses().index_of(russian).expect("Russian index");
    let american_index = scene.sim.houses().index_of(american).expect("American index");
    let mtnk = scene.sim.interner().get("MTNK").expect("MTNK");
    {
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).expect("seat view");
        assert_eq!(view.get(visible as i64, relation).unwrap(), (2, Status::Ok));
        assert_eq!(
            view.get(visible as i64, owner_prop).unwrap(),
            (house_ref(american_index), Status::Ok)
        );
        assert_eq!(view.get(hidden as i64, relation).unwrap(), (0, Status::Gone));
    }
    // Make the visible American tank wear the Russian (viewer's) house.
    scene
        .sim
        .entities_mut_for_test()
        .get_mut(visible)
        .expect("visible enemy")
        .existing_disguise_for_test()
        .acquire(1, Some(mtnk), Some(russian));
    {
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).expect("seat view");
        assert_eq!(
            view.get(visible as i64, relation).unwrap(),
            (0, Status::Ok),
            "worn house is the viewer, not the real American owner"
        );
        assert_eq!(
            view.get(visible as i64, owner_prop).unwrap(),
            (house_ref(russian_index), Status::Ok)
        );
        assert_eq!(view.get(visible as i64, visible_prop).unwrap(), (1, Status::Ok));
        let mut enemy_query = object_query();
        enemy_query.clauses.push(Clause {
            subject: ClauseSubject::Property(relation),
            op: Op::Eq,
            value: 2,
        });
        let (page, status) = view.find(&enemy_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(
            page.found.is_empty(),
            "disguised object is not listed as an enemy"
        );
        let (entity, hot) = scene
            .sim
            .entities()
            .get_with_status(visible)
            .expect("visible enemy");
        let real_owner = entity.owner();
        assert_eq!(real_owner, american);
        let registered = scene.sim.houses().order().len();
        for house in [registered, usize::MAX] {
            let broken = Sight::Disguised {
                worn: Some(0),
                house,
            };
            assert_eq!(broken.disguised_house(&scene.sim), None, "no house at {house}");
            assert_eq!(
                broken.normalized(&scene.sim),
                Sight::Unseen,
                "invalid disguise house {house} is unseen"
            );
            assert_eq!(view.sight_owner(entity, broken), None);
            assert_ne!(
                view.sight_owner(entity, broken),
                Some(real_owner),
                "invalid disguise house {house} must not fall back to the real owner"
            );
        }
        let valid = view.sight(entity, hot);
        assert!(matches!(valid, Sight::Disguised { .. }));
        assert_eq!(view.sight_owner(entity, valid), Some(russian));
        assert_eq!(view.sight_owner(entity, Sight::Unseen), None);
    }
    // Clearing the disguise restores the real owner; relation then tracks
    // alliance graph and ownership changes.
    assert!(scene.sim.clear_disguise(visible));
    {
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).expect("seat view");
        assert_eq!(
            view.get(visible as i64, owner_prop).unwrap(),
            (house_ref(american_index), Status::Ok)
        );
        assert_eq!(view.get(visible as i64, relation).unwrap(), (2, Status::Ok));
    }
    scene
        .sim
        .house_alliances_mut_for_test()
        .entry("RUSSIANS".into())
        .or_default()
        .insert("AMERICANS".into());
    {
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).expect("seat view");
        assert_eq!(view.get(visible as i64, relation).unwrap(), (1, Status::Ok));
    }
    scene
        .sim
        .house_alliances_mut_for_test()
        .get_mut("RUSSIANS")
        .expect("Russians")
        .remove("AMERICANS");
    scene.sim.change_owner(visible, russian);
    {
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).expect("seat view");
        assert_eq!(view.get(visible as i64, relation).unwrap(), (0, Status::Ok));
        assert_eq!(
            view.get(visible as i64, owner_prop).unwrap(),
            (house_ref(russian_index), Status::Ok)
        );
    }
    scene.sim.change_owner(visible, american);
    {
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).expect("seat view");
        assert_eq!(view.get(visible as i64, relation).unwrap(), (2, Status::Ok));
    }
    // Own in-limbo keeps identity with native Visible=0 and is excluded
    // from Visible=1 queries.
    scene
        .sim
        .entities_mut_for_test()
        .status_mut_for_test(own)
        .expect("own status")
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(true);
    {
        let view = StandardSeatView::new(&scene.sim, &scene.rules, 0).expect("seat view");
        assert_eq!(view.get(own as i64, visible_prop).unwrap(), (0, Status::Ok));
        assert_eq!(view.get(own as i64, relation).unwrap(), (0, Status::Ok));
        let mut visible_query = object_query();
        visible_query.clauses.push(Clause {
            subject: ClauseSubject::Property(visible_prop),
            op: Op::Eq,
            value: 1,
        });
        let (page, status) = view.find(&visible_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        assert!(
            !page.found.iter().any(|&(_, reference)| reference == own as i64),
            "own limbo object is Visible=0"
        );
    }
}


#[test]
fn standard_neutral_garrison_occupancy_and_transport_counts_are_public_safe() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n2=Neutral\n[Neutral]\nMultiplayPassive=yes\n\
         [InfantryTypes]\n0=GI\n\
         [GI]\nOwner=Russians,Americans,Neutral\nStrength=100\nSpeed=4\nOccupier=yes\nSpeedType=Foot\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\n\
         [VehicleTypes]\n0=APC\n\
         [APC]\nOwner=Russians,Americans\nStrength=300\nSpeed=4\nPassengers=2\n{drive}\
         [BuildingTypes]\n0=GARR\n1=PLAIN\n\
         [GARR]\nOwner=Russians,Americans,Neutral\nStrength=1000\nFoundation=1x1\nCanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=2\n\
         [PLAIN]\nOwner=Russians,Americans,Neutral\nStrength=1000\nFoundation=1x1\n",
    )))
    .expect("neutral garrison rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_201);
    let neutral = sim.interner_mut_for_test().intern("Neutral");
    let mut neutral_house = crate::sim::house_state::HouseState::new(neutral, 0, None, false, 0, 10);
    neutral_house.set_multiplay_passive_for_test(true);
    sim.houses_mut_for_test().register(neutral_house);
    let gi = sim.spawn_object("GI", "Russians", 4, 4, 0, &rules).expect("own infantry");
    let occupant = sim.spawn_object("GI", "Russians", 10, 12, 0, &rules).expect("garrison occupant");
    let passenger = sim.spawn_object("GI", "Russians", 8, 9, 0, &rules).expect("transport passenger");
    let own_garrison = sim.spawn_object("GARR", "Russians", 6, 6, 0, &rules).expect("own garrison");
    let neutral_garrison = sim.spawn_object("GARR", "Neutral", 10, 10, 0, &rules).expect("visible neutral garrison");
    let hidden_garrison = sim.spawn_object("GARR", "Neutral", 10, 11, 0, &rules).expect("hidden neutral garrison");
    let enemy_plain = sim.spawn_object("PLAIN", "Americans", 14, 14, 0, &rules).expect("visible enemy building");
    let apc = sim.spawn_object("APC", "Russians", 8, 8, 0, &rules).expect("own transport");
    let enemy_apc = sim.spawn_object("APC", "Americans", 16, 16, 0, &rules).expect("visible enemy transport");
    sim.resolve_type_handles(&rules);
    assert!(crate::sim::passenger::add_garrison_occupant(
        &mut sim,
        &rules,
        occupant,
        neutral_garrison,
        None,
        &mut crate::sim::world::FrameEffects::empty(),
    )
    .expect("garrison occupant"));
    assert!(crate::sim::passenger::board_passenger(
        &mut sim,
        &rules,
        passenger,
        apc,
        crate::sim::passenger::BoardingArm::InfantryTransport,
        None,
        &mut crate::sim::world::FrameEffects::empty(),
    ));
    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(10, 10), (14, 14), (8, 8), (16, 16)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let occupy = property_id("CanOccupyBy").expect("CanOccupyBy ABI");
    let count = property_id("OccupantCount").expect("OccupantCount ABI");
    let capacity = property_id("OccupantCapacity").expect("OccupantCapacity ABI");
    let query = |viewpoint: u64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: viewpoint as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(occupy),
            op: Op::Eq,
            value: 1,
        }],
        max_scan: 1024,
    };
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, occupy));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, count));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, capacity));
        let (page, status) = host.find(&query(gi), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(key, _)| key).collect();
        assert!(ids.contains(&(own_garrison as i64)));
        assert!(ids.contains(&(neutral_garrison as i64)));
        assert!(!ids.contains(&(hidden_garrison as i64)));
        assert!(!ids.contains(&(enemy_plain as i64)));
        assert_eq!(host.get(neutral_garrison as i64, occupy).unwrap(), (0, Status::Unsupported));
        assert_eq!(host.get(neutral_garrison as i64, count).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(neutral_garrison as i64, capacity).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(own_garrison as i64, count).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_garrison as i64, capacity).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(apc as i64, count).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(apc as i64, capacity).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(enemy_apc as i64, count).unwrap(), HIDDEN);
        assert_eq!(host.get(enemy_apc as i64, capacity).unwrap(), HIDDEN);
        assert_eq!(host.get(hidden_garrison as i64, count).unwrap(), (0, Status::Gone));
        assert_eq!(host.get(hidden_garrison as i64, capacity).unwrap(), (0, Status::Gone));
    });
    let mut legacy = arena(BotSeatPolicy::Compatibility);
    let legacy_own = legacy.own;
    legacy.sim.with_module_host(&legacy.rules, ModuleSource::Bot(0), |host| {
        assert!(!host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, occupy));
        assert_eq!(host.get(legacy_own as i64, occupy).unwrap(), (0, Status::Unsupported));
    });
}

#[test]
fn standard_psychic_sensor_alerts_are_viewer_scoped() {
    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [BuildingTypes]\n0=NAPSIS\n1=POWR\n\
         [NAPSIS]\nOwner=Russians,Americans\nStrength=600\nFoundation=1x1\nPower=-50\nPsychicDetectionRadius=15\n\
         [POWR]\nOwner=Russians,Americans\nStrength=750\nFoundation=1x1\nPower=100\n\
         [VehicleTypes]\n0=HTNK\n\
         [HTNK]\nOwner=Russians,Americans\nStrength=400\nSpeed=4\n{drive}",
    )))
    .expect("psychic sensor rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_202);
    let _power = sim.spawn_object("POWR", "Russians", 10, 10, 0, &rules).expect("power");
    let _sensor = sim.spawn_object("NAPSIS", "Russians", 16, 16, 0, &rules).expect("psychic sensor");
    let tank = sim.spawn_object("HTNK", "Americans", 2, 2, 0, &rules).expect("enemy tank");
    let enemy_bldg = sim.spawn_object("POWR", "Americans", 4, 4, 0, &rules).expect("enemy structure");
    sim.resolve_type_handles(&rules);
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(&rules), None, None, 33);
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(tank)
        .expect("enemy target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Cell(18, 18)));
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(enemy_bldg)
        .expect("enemy structure target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Cell(18, 18)));
    let russians = sim.interner().get("Russians").expect("Russians");
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 2, 2);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 4, 4);
    sim.fog_mut_for_test().mark_visible_for_owner(russians, 16, 16);
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));
    let detected = property_id("PsychicDetected").expect("PsychicDetected ABI");
    let intent = property_id("PsychicIntentCell").expect("PsychicIntentCell ABI");
    let warning = property_id("PsychicWarning").expect("PsychicWarning ABI");
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, detected));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, intent));
        assert!(host.has_kind(vera20k_wasm_ext::TABLE_PROPERTY, warning));
        assert_eq!(host.get(tank as i64, detected).unwrap(), (1, Status::Ok));
        assert_eq!(
            host.get(tank as i64, intent).unwrap(),
            (cell_ref(18, 18), Status::Ok)
        );
        // Enemy structures never draw Psychic Sensor target lines and must not
        // expose their TarCom through PsychicDetected / PsychicIntentCell.
        assert_eq!(host.get(enemy_bldg as i64, detected).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(enemy_bldg as i64, intent).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(16, 16), warning).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(30, 30), warning).unwrap(), HIDDEN);
    });
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(tank)
        .expect("enemy target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Cell(30, 30)));
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(tank as i64, detected).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(tank as i64, intent).unwrap(), (0, Status::Ok));
    });
}

#[test]
fn abilities_claim_suppresses_passive_building_auto_target_across_scan_paths() {
    use crate::sim::combat::{ScanMission, TargetKind};
    use crate::sim::mission::{MissionId, MissionType};
    use crate::sim::scenario_session::ScenarioGameMode;

    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n2=Neutral\n[Neutral]\nMultiplayPassive=yes\n\
         [InfantryTypes]\n0=GI\n\
         [GI]\nOwner=Russians,Americans\nStrength=100\nSpeed=4\nSight=10\nGuardRange=8\n\
         Occupier=yes\nPrimary=RIFLE\n\
         SpeedType=Foot\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n0=GARR\n1=POWR\n\
         [GARR]\nOwner=Neutral\nStrength=1000\nFoundation=1x1\nCanBeOccupied=yes\n\
         CanOccupyFire=yes\nMaxNumberOccupants=2\nLegalTarget=yes\nPoints=50\nCost=500\n\
         [POWR]\nOwner=Russians,Americans\nStrength=750\nFoundation=1x1\n\
         [WeaponTypes]\n0=RIFLE\n\
         [RIFLE]\nDamage=15\nROF=30\nRange=8\nSpeed=100\nProjectile=SHOT\nWarhead=WH\n\
         [SHOT]\nAG=yes\nAA=no\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("abilities claim passive building scan rules");

    let acquired_garrison = |sim: &Simulation, gi: u64, garr: u64| {
        sim.entities().attack_target_of(gi) == Some(TargetKind::Entity(garr))
            || sim
                .entities()
                .mission(gi)
                .is_some_and(|m| m.current().known() == Some(MissionType::Enter))
            || sim
                .entities()
                .get(garr)
                .is_some_and(|b| b.passenger_role().occupants().count() > 0)
    };

    for claimed in [false, true] {
        let build_scene = || {
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_203);
            sim.session_mut_for_test()
                .set_game_mode(ScenarioGameMode::Skirmish);
            sim.session_mut_for_test()
                .game_options_mut_for_test()
                .short_game = false;
            let neutral = sim.interner_mut_for_test().intern("Neutral");
            let mut neutral_house =
                crate::sim::house_state::HouseState::new(neutral, 0, None, false, 0, 10);
            neutral_house.set_multiplay_passive_for_test(true);
            sim.houses_mut_for_test().register(neutral_house);
            let gi = sim
                .spawn_object("GI", "Russians", 10, 10, 0, &rules)
                .expect("computer infantry");
            let garr = sim
                .spawn_object("GARR", "Neutral", 13, 10, 0, &rules)
                .expect("passive neutral garrison");
            let _r_powr = sim
                .spawn_object("POWR", "Russians", 4, 4, 0, &rules)
                .expect("russian power");
            let _a_powr = sim
                .spawn_object("POWR", "Americans", 26, 26, 0, &rules)
                .expect("american power");
            sim.resolve_type_handles(&rules);
            let russians = sim.interner().get("Russians").expect("Russians");
            sim.fog_mut_for_test()
                .mark_visible_for_owner(russians, 13, 10);
            if claimed {
                assert_eq!(
                    sim.claim_for_test(
                        "Russians",
                        vera20k_wasm_ext_abi::DOMAIN_ABILITIES as u8,
                        &rules,
                    ),
                    Status::Ok
                );
            }
            (sim, gi, garr)
        };

        // 1. Direct scan (also used by team scripts and ScanCall::Direct fallback).
        let (mut direct, gi, garr) = build_scene();
        let direct_pick =
            direct.direct_greatest_threat_for_test(&rules, None, gi, ScanMission::Guard);
        assert_eq!(
            direct_pick,
            (!claimed).then_some(TargetKind::Entity(garr)),
            "direct_greatest_threat claimed={claimed}"
        );

        // 2. Guard tick (batched ScanCall::Turn + live WorldScan fallback).
        let (mut guard, gi, garr) = build_scene();
        let path = guard.path_grid().unwrap().clone();
        let mut guard_acquired = false;
        for _ in 0..90 {
            guard.advance_tick(&[], Some(&rules), Some(&path), None, 33);
            if acquired_garrison(&guard, gi, garr) {
                guard_acquired = true;
                break;
            }
        }
        assert_eq!(
            guard_acquired, !claimed,
            "MissionType::Guard claimed={claimed}"
        );

        // 3. Patrol tick (foot_patrol::scan).
        let (mut patrol, gi, garr) = build_scene();
        patrol
            .entities_mut_for_test()
            .mission_mut(gi)
            .expect("infantry mission")
            .set_current_for_test(MissionId::from_known(MissionType::Patrol), 0);
        let path = patrol.path_grid().unwrap().clone();
        let mut patrol_acquired = false;
        for _ in 0..90 {
            patrol.advance_tick(&[], Some(&rules), Some(&path), None, 33);
            if acquired_garrison(&patrol, gi, garr) {
                patrol_acquired = true;
                break;
            }
        }
        assert_eq!(
            patrol_acquired, !claimed,
            "MissionType::Patrol claimed={claimed}"
        );

        // 4. Batched Guard tick (ScanBatch ScanCall::Turn).
        let (mut batched, gi, garr) = build_scene();
        batched.batch_target_scans();
        let path = batched.path_grid().unwrap().clone();
        let mut batched_acquired = false;
        for _ in 0..90 {
            batched.advance_tick(&[], Some(&rules), Some(&path), None, 33);
            if acquired_garrison(&batched, gi, garr) {
                batched_acquired = true;
                break;
            }
        }
        assert_eq!(
            batched_acquired, !claimed,
            "batched ScanBatch MissionType::Guard claimed={claimed}"
        );
    }
}

#[test]
fn standard_psychic_sensor_multi_sensor_warnings_and_disguise_gates() {
    use crate::sim::anim_class::AnimWorldCoord;
    use crate::sim::components::{AnimClassSpawnDescriptor, NavTargetRef};
    use crate::util::fixed_math::SimFixed;

    let drive = "Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    let mut rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [Animations]\n0=PSIWARN\n\
         [PSIWARN]\n\
         [BuildingTypes]\n0=NAPSIS\n1=POWR\n\
         [NAPSIS]\nOwner=Russians,Americans\nStrength=600\nFoundation=1x1\nPower=-50\nPsychicDetectionRadius=6\n\
         [POWR]\nOwner=Russians,Americans\nStrength=750\nFoundation=1x1\nPower=200\n\
         [VehicleTypes]\n0=HTNK\n\
         [HTNK]\nOwner=Russians,Americans\nStrength=400\nSpeed=4\n{drive}",
    )))
    .expect("psychic multi-sensor rules");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
        &crate::rules::ini_parser::IniFile::from_str(
            "[PSIWARN]\nPsiWarning=yes\nStart=0\nEnd=10\nRate=450\n",
        ),
    ));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_204);
    let _power = sim.spawn_object("POWR", "Russians", 2, 2, 0, &rules).expect("power");
    // Sensor 1 sits near (6, 6); Sensor 2 sits near (24, 24).
    let _sensor1 = sim.spawn_object("NAPSIS", "Russians", 6, 6, 0, &rules).expect("sensor 1");
    let _sensor2 = sim.spawn_object("NAPSIS", "Russians", 24, 24, 0, &rules).expect("sensor 2");
    let own_tank = sim.spawn_object("HTNK", "Russians", 4, 4, 0, &rules).expect("own tank");
    let enemy_tank = sim.spawn_object("HTNK", "Americans", 14, 14, 0, &rules).expect("enemy tank");
    let disguised_enemy =
        sim.spawn_object("HTNK", "Americans", 15, 14, 0, &rules).expect("disguised enemy");
    let psiwarn = sim.interner_mut_for_test().intern("PSIWARN");
    sim.resolve_type_handles(&rules);
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(&rules), None, None, 33);

    let russians = sim.interner().get("Russians").expect("Russians");
    let americans = sim.interner().get("Americans").expect("Americans");
    let htnk_type = sim.interner().get("HTNK").expect("HTNK");

    // Enemy tank has movement NavCom inside Sensor 1 ((8, 6)) and attack TarCom
    // inside Sensor 2 ((22, 24)). Attack target must take priority across sensors.
    sim.entities_mut_for_test()
        .get_mut(enemy_tank)
        .expect("enemy tank")
        .navigation
        .set_nav_com_for_test(Some(NavTargetRef::cell(8, 6)));
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(enemy_tank)
        .expect("enemy tank target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Cell(22, 24)));

    // Disguised enemy also aims inside Sensor 1, and own tank aims inside Sensor 1.
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(disguised_enemy)
        .expect("disguised target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Cell(8, 6)));
    sim.entities_mut_for_test()
        .get_mut(disguised_enemy)
        .expect("disguised enemy")
        .existing_disguise_for_test()
        .acquire(1, Some(htnk_type), Some(russians));
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(own_tank)
        .expect("own tank target")
        .set_for_test(Some(crate::sim::combat::TargetKind::Cell(8, 6)));

    // Spawn PSIWARN anims: visible enemy (7, 6), fogged enemy (5, 6), own friendly (6, 7),
    // and out-of-range fogged enemy (20, 4).
    for (cell, owner) in [
        ((7u16, 6u16), americans),
        ((5u16, 6u16), americans),
        ((6u16, 7u16), russians),
        ((20u16, 4u16), americans),
    ] {
        let id = sim
            .spawn_anim_at_world(
                &rules,
                AnimClassSpawnDescriptor::new(psiwarn, cell.0, cell.1, SimFixed::ZERO, SimFixed::ZERO, 0),
                AnimWorldCoord {
                    x: i32::from(cell.0) * 256 + 128,
                    y: i32::from(cell.1) * 256 + 128,
                    z: 0,
                },
            )
            .expect("spawn PSIWARN");
        sim.anims_mut_for_test()
            .get_mut(id)
            .expect("PSIWARN anim")
            .set_phobos_palette_houses_for_test(Some(owner), None);
    }

    for (x, y) in [(14, 14), (15, 14), (7, 6), (6, 7)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));

    let detected = property_id("PsychicDetected").expect("PsychicDetected ABI");
    let intent = property_id("PsychicIntentCell").expect("PsychicIntentCell ABI");
    let warning = property_id("PsychicWarning").expect("PsychicWarning ABI");

    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        // Target sensed by Sensor 2 beats movement NavCom sensed by Sensor 1.
        assert_eq!(host.get(enemy_tank as i64, detected).unwrap(), (1, Status::Ok));
        assert_eq!(
            host.get(enemy_tank as i64, intent).unwrap(),
            (cell_ref(22, 24), Status::Ok)
        );
        // Disguised enemy stays HIDDEN; own unit answers 0.
        assert_eq!(host.get(disguised_enemy as i64, detected).unwrap(), HIDDEN);
        assert_eq!(host.get(disguised_enemy as i64, intent).unwrap(), HIDDEN);
        assert_eq!(host.get(own_tank as i64, detected).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(own_tank as i64, intent).unwrap(), (0, Status::Ok));

        // PsychicWarning reads: visible & fogged detected enemy warnings -> 1;
        // friendly warning -> 0; fogged out-of-range warning -> HIDDEN.
        assert_eq!(host.get(cell_ref(7, 6), warning).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(5, 6), warning).unwrap(), (1, Status::Ok));
        assert_eq!(host.get(cell_ref(6, 7), warning).unwrap(), (0, Status::Ok));
        assert_eq!(host.get(cell_ref(20, 4), warning).unwrap(), HIDDEN);

        // Find::cells() fast path matches exactly the two detected warning cells.
        let warn_query = Query {
            scope: vera20k_wasm_ext::SCOPE_CELLS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(warning),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 64,
        };
        let (page, status) = host.find(&warn_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let refs: Vec<i64> = page.found.iter().map(|&(_, r)| r).collect();
        assert_eq!(refs, vec![cell_ref(5, 6), cell_ref(7, 6)]);

        // Object Find using PsychicDetected exercises the BatchReadIndex site cache.
        let obj_query = Query {
            scope: SCOPE_OBJECTS,
            area: Area::Map,
            type_ref: 0,
            owner: 0,
            viewpoint: 0,
            after: 0,
            clauses: vec![Clause {
                subject: ClauseSubject::Property(detected),
                op: Op::Eq,
                value: 1,
            }],
            max_scan: 64,
        };
        let (page, status) = host.find(&obj_query, 64).unwrap();
        assert_eq!(status, Status::Ok);
        let ids: Vec<i64> = page.found.iter().map(|&(k, _)| k).collect();
        assert_eq!(ids, vec![enemy_tank as i64]);
    });

    // Clearing attack TarCom falls back to NavCom movement destination (8, 6).
    sim.entities_mut_for_test()
        .attack_target_mut_for_test(enemy_tank)
        .expect("enemy tank target")
        .set_for_test(None);
    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        assert_eq!(host.get(enemy_tank as i64, detected).unwrap(), (1, Status::Ok));
        assert_eq!(
            host.get(enemy_tank as i64, intent).unwrap(),
            (cell_ref(8, 6), Status::Ok)
        );
    });
}

#[test]
fn standard_neutral_occupancy_edge_cases_and_non_structure_gate() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&clear_ground_ini(
        "[Countries]\n0=Russians\n1=Americans\n2=Neutral\n[Neutral]\nMultiplayPassive=yes\n\
         [InfantryTypes]\n0=GI\n\
         [GI]\nOwner=Russians,Americans,Neutral\nStrength=100\nSpeed=4\nOccupier=yes\n\
         SpeedType=Foot\nLocomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
         [BuildingTypes]\n0=GARR\n\
         [GARR]\nOwner=Russians,Americans,Neutral\nStrength=1000\nFoundation=1x1\n\
         CanBeOccupied=yes\nCanOccupyFire=yes\nMaxNumberOccupants=2\n",
    ))
    .expect("neutral occupancy edge rules");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x15_205);
    let neutral = sim.interner_mut_for_test().intern("Neutral");
    let mut neutral_house =
        crate::sim::house_state::HouseState::new(neutral, 0, None, false, 0, 10);
    neutral_house.set_multiplay_passive_for_test(true);
    sim.houses_mut_for_test().register(neutral_house);

    let own_gi = sim.spawn_object("GI", "Russians", 4, 4, 0, &rules).expect("own gi");
    let neutral_gi = sim.spawn_object("GI", "Neutral", 8, 8, 0, &rules).expect("neutral gi");
    let full_neutral_garr =
        sim.spawn_object("GARR", "Neutral", 10, 10, 0, &rules).expect("full neutral garr");
    let occ1 = sim.spawn_object("GI", "Russians", 10, 11, 0, &rules).expect("occ1");
    let occ2 = sim.spawn_object("GI", "Russians", 10, 12, 0, &rules).expect("occ2");
    let enemy_garr =
        sim.spawn_object("GARR", "Americans", 14, 14, 0, &rules).expect("enemy garr");
    let enemy_occ = sim.spawn_object("GI", "Americans", 14, 15, 0, &rules).expect("enemy occ");
    sim.resolve_type_handles(&rules);

    for (unit, bldg) in [(occ1, full_neutral_garr), (occ2, full_neutral_garr), (enemy_occ, enemy_garr)] {
        assert!(crate::sim::passenger::add_garrison_occupant(
            &mut sim,
            &rules,
            unit,
            bldg,
            None,
            &mut crate::sim::world::FrameEffects::empty(),
        )
        .expect("add occupant"));
    }

    let russians = sim.interner().get("Russians").expect("Russians");
    for (x, y) in [(8, 8), (10, 10), (14, 14)] {
        sim.fog_mut_for_test().mark_visible_for_owner(russians, x, y);
    }
    assert!(sim.ext_modules_mut().claims_mut_for_test().seat_bot_with_policy_for_test(
        0, 0, BotSeatPolicy::StandardPlayer));

    let occupy = property_id("CanOccupyBy").expect("CanOccupyBy ABI");
    let count = property_id("OccupantCount").expect("OccupantCount ABI");
    let capacity = property_id("OccupantCapacity").expect("OccupantCapacity ABI");
    let occupy_query = |value: i64| Query {
        scope: SCOPE_OBJECTS,
        area: Area::Map,
        type_ref: 0,
        owner: 0,
        viewpoint: own_gi as i64,
        after: 0,
        clauses: vec![Clause {
            subject: ClauseSubject::Property(occupy),
            op: Op::Eq,
            value,
        }],
        max_scan: 1024,
    };

    sim.with_module_host(&rules, ModuleSource::Bot(0), |host| {
        // Enemy-owned garrison hides occupant count and capacity.
        assert_eq!(host.get(enemy_garr as i64, count).unwrap(), HIDDEN);
        assert_eq!(host.get(enemy_garr as i64, capacity).unwrap(), HIDDEN);
        // Full passive neutral garrison exposes 2/2 and refuses CanOccupyBy with (0, Ok).
        assert_eq!(host.get(full_neutral_garr as i64, count).unwrap(), (2, Status::Ok));
        assert_eq!(host.get(full_neutral_garr as i64, capacity).unwrap(), (2, Status::Ok));

        let (admitted, status) = host.find(&occupy_query(1), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let admitted_ids: Vec<i64> = admitted.found.iter().map(|&(k, _)| k).collect();
        assert!(!admitted_ids.contains(&(full_neutral_garr as i64)));
        assert!(!admitted_ids.contains(&(enemy_garr as i64)));
        assert!(!admitted_ids.contains(&(neutral_gi as i64)));

        // CanOccupyBy == 0 matches the full passive neutral structure (valid refusal),
        // but NOT the enemy building or passive neutral non-structure (both HIDDEN).
        let (refused, status) = host.find(&occupy_query(0), 64).unwrap();
        assert_eq!(status, Status::Ok);
        let refused_ids: Vec<i64> = refused.found.iter().map(|&(k, _)| k).collect();
        assert!(refused_ids.contains(&(full_neutral_garr as i64)));
        assert!(!refused_ids.contains(&(enemy_garr as i64)));
        assert!(!refused_ids.contains(&(neutral_gi as i64)));
    });
}

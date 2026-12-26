//! Host-seat policy adversarial checks for `StandardPlayer`.

use super::*;
use super::super::orders::SimExtOrders;
use crate::rules::ini_parser::IniFile;
use crate::sim::arena_fixture::clear_ground_ini;
use crate::sim::command::{Command, CommandEnvelope, CommandSender};
use crate::sim::ext_modules::{
    ExtModulesSlotExt, REF_GLOBAL, REF_KIND_SHIFT, SimExtModulesExt, SimExtRuntime, cell_ref,
};
use crate::sim::ext_state::ModuleSource;
use crate::sim::vision::FogState;
use crate::skirmish_launch::BotSeatPolicy;
use vera20k_wasm_ext::{
    ActionParams, Area, Clause, ClauseSubject, DOMAIN_ALL, Op, Order, Query, NAME_STRING,
    NAME_TEAM_TYPE, NAME_TECHNO_TYPE, SCOPE_CELLS, SCOPE_OBJECTS, SimHost, Status, property_id,
};
use vera20k_wasm_ext::triggers::{
    ACTION_MODULE, ActionDef, ActionTarget, EVENT_COMMANDED, EVENT_ORDER_REFUSED,
    EVENT_ORDER_SUCCEEDED, EVENT_TIMER, EventDef, Repeat,
};

fn rules_ini() -> IniFile {
    let drive = "Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n";
    clear_ground_ini(&format!(
        "[Countries]\n0=Russians\n1=Americans\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nSpeed=4\n{drive}"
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
    let rules = rules();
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
    let mut loaded = snapshot.sim;
    loaded
        .restore_after_snapshot_load()
        .expect("snapshot modules restore");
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
            let frame = scene.sim.session().binary_frame();
            let drain = |ext: &mut ExtModules, houses: &mut Houses| {
                take_due_orders(
                    scene.sim.entities(), scene.sim.interner(), scene.sim.session(),
                    houses, ext, frame.wrapping_add(1), scene.sim.session().tick(), &scene.rules,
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
        let mut personal = crate::rules::personal_rules::PersonalRules::default();
        personal.set_match_cheat(Some(crate::rules::personal_rules::MatchCheatProfile::approve(
            0, "Russians".into(), 2, 0, 1).unwrap()));
        let (_, rules) = match_cheat_rules(ini, personal);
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

#[test]
fn standard_native_entry_query_uses_own_seat_and_hides_foreign_handles() {
    let mut scene = entry_arena(BotSeatPolicy::StandardPlayer);
    let (actor, carrier, other) = (scene.actor, scene.carrier, scene.other);
    let source = ModuleSource::Bot(0);
    let own = scene.sim.houses().order()[0];
    assert_eq!(scene.sim.module_entry_context(own, actor, carrier, &scene.rules), Some(true),
        "native own-carrier Select entry is available");
    let query = |sim: &mut Simulation, actor, target| sim.with_module_host(
        &scene.rules, source, |host| host.query_entry(actor, target).expect("context query"),
    );
    assert_eq!(query(&mut scene.sim, actor as i64, carrier as i64), (1, Status::Ok));
    assert_eq!(query(&mut scene.sim, actor as i64, actor as i64), (0, Status::Ok));
    assert_eq!(query(&mut scene.sim, actor as i64, other as i64), (0, Status::Gone));
    assert_eq!(query(&mut scene.sim, actor as i64, 0x1111_1111), (0, Status::Gone));
    assert_eq!(query(&mut scene.sim, other as i64, carrier as i64), (0, Status::Gone));

    // Independent import invocation: verify sandbox status and little-endian
    // output, not just the Rust host method. Non-Ok clears the output.
    let wat = wat::parse_str(format!(r#"(module
      (import "vera:copilot@1.0" "query_entry" (func $query (param i64 i64 i32) (result i32)))
      (memory (export "memory") 1)
      (func (export "on_frame")
        (i32.store (i32.const 0) (call $query (i64.const {actor}) (i64.const {carrier}) (i32.const 16)))
        (i64.store (i32.const 24) (i64.const 99))
        (i32.store (i32.const 4) (call $query (i64.const {actor}) (i64.const {other}) (i32.const 24)))))"#))
        .expect("context guest");
    scene.sim.install_ext_module(&scene.rules, source, &wat).expect("install context guest");
    scene.sim.run_ext_module_phase_impl(&scene.rules, None, &mut crate::sim::world::FrameEffects::default());
    assert_eq!(scene.sim.ext_modules().status()[0].1, None);
    let memory = scene.sim.ext_modules().slot_memory_for_test(0);
    assert_eq!(i32::from_le_bytes(memory[0..4].try_into().unwrap()), Status::Ok as i32);
    assert_eq!(i64::from_le_bytes(memory[16..24].try_into().unwrap()), 1);
    assert_eq!(i32::from_le_bytes(memory[4..8].try_into().unwrap()), Status::Gone as i32);
    assert_eq!(i64::from_le_bytes(memory[24..32].try_into().unwrap()), 0);

    let mut compatibility = entry_arena(BotSeatPolicy::Compatibility);
    let (a, c) = (compatibility.actor, compatibility.carrier);
    assert_eq!(compatibility.sim.with_module_host(&compatibility.rules, source, |host| {
        host.query_entry(a as i64, c as i64).expect("compat context")
    }), (0, Status::Unsupported));
}

#[test]
fn standard_context_entry_guest_rechecks_at_dispatch_and_boards_only_when_valid() {
    let source = ModuleSource::Bot(0);
    for transfer in [false, true] {
        let mut scene = entry_arena(BotSeatPolicy::StandardPlayer);
        let (actor, carrier) = (scene.actor, scene.carrier);
        // The guest queries and submits exactly once. No raw action, set or
        // test-only native enqueue is used.
        let guest = wat::parse_str(format!(r#"(module
          (import "vera:copilot@1.0" "query_entry" (func $query (param i64 i64 i32) (result i32)))
          (import "vera:copilot@1.0" "submit_entry" (func $submit (param i64 i64) (result i32)))
          (memory (export "memory") 1)
          (func (export "on_frame")
            (if (i32.eqz (i32.load (i32.const 0)))
              (then
                (i32.store (i32.const 4)
                    (call $query (i64.const {actor}) (i64.const {carrier}) (i32.const 16)))
                (i32.store (i32.const 8)
                    (call $submit (i64.const {actor}) (i64.const {carrier})))
                (i32.store (i32.const 0) (i32.const 1))))))"#))
            .expect("entry submit guest");
        scene.sim.install_ext_module(&scene.rules, source, &guest).expect("guest installs");
        scene.sim.with_module_host(&scene.rules, source, |host| {
            assert_eq!(host.trigger_create(&recording_trigger(house_ref(0), EVENT_ORDER_REFUSED, 0x711))
                .expect("refusal subscription").1, Status::Ok);
            assert_eq!(host.submit_entry(actor as i64, actor as i64).expect("self entry"), Status::Refused);
        });
        let tick = |sim: &mut Simulation| {
            sim.advance_tick(&[], Some(&scene.rules), None, Some(scene.rules.overlay_registry()), 67);
        };
        tick(&mut scene.sim);
        let memory = scene.sim.ext_modules().slot_memory_for_test(0);
        let i32_at = |at| i32::from_le_bytes(memory[at..at + 4].try_into().unwrap());
        assert_eq!(i32_at(0), 1, "guest issued in first module phase");
        assert_eq!(i32_at(4), Status::Ok as i32);
        assert_eq!(i64::from_le_bytes(memory[16..24].try_into().unwrap()), 1);
        assert_eq!(i32_at(8), Status::Ok as i32, "deferred admission");
        // The command has not run yet: change target owner between query
        // / acceptance and command-step dispatch, rather than at submit.
        assert_eq!(scene.sim.entities().get(actor).unwrap().passenger_role().inside_transport_id(), None);
        if transfer {
            let other = scene.sim.houses().order()[1];
            scene.sim.change_owner(carrier, other);
        }
        let _ = scene.sim.take_client_outbox();
        let mut refused = 0;
        let mut boarded = false;
        for _ in 0..360 {
            tick(&mut scene.sim);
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
        if transfer {
            assert!(!boarded, "stale context cannot enter transferred carrier");
            assert_eq!(refused, 1, "exactly one issuer refusal for rejected context");
        } else {
            assert!(boarded, "real receiver and transport owner board the walker");
            assert_eq!(refused, 0);
        }
    }
}

#[test]
fn standard_factory_query_distinguishes_exact_holders_and_effective_routing() {
    use crate::sim::production::{Demand, FactoryHolder, ProductionCategory};
    use vera20k_wasm_ext::factory_query as q;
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
    sim.with_module_host(&rules, source, |host| {
        let mut get = |holder, scope, field| host.query_factory(holder, scope, 3, field).expect("query factory");
        assert_eq!(get(house_ref(0), q::HOUSE, q::RULE_INDEPENDENT), (1, Status::Ok));
        assert_eq!(get(house_ref(0), q::HOUSE, q::EFFECTIVE_INDEPENDENT), (0, Status::Ok),
            "a rule flag does not change the actual bot command route");
        assert_eq!(get(house_ref(0), q::HOUSE, q::BALANCE_OWED), (540, Status::Ok));
        assert_eq!(get(a as i64, q::PLAYER_BUILDING, q::BALANCE_OWED), (300, Status::Ok));
        assert_eq!(get(b as i64, q::PLAYER_BUILDING, q::BALANCE_OWED), (700, Status::Ok));
        assert_eq!(get(a as i64, q::NATIVE_BUILDING, q::BALANCE_OWED), (810, Status::Ok));
        assert_eq!(get(b as i64, q::NATIVE_BUILDING, q::EXISTS), (0, Status::Ok));
        assert_eq!(get(b as i64, q::NATIVE_BUILDING, q::BALANCE_OWED), (0, Status::NotFound));
        assert_eq!(get(a as i64, q::PLAYER_BUILDING, q::QUEUED), (1, Status::Ok));
        assert_eq!(get(a as i64, q::PLAYER_BUILDING, q::EXACT_WAITING), (1, Status::Ok));
        assert_eq!(get(b as i64, q::PLAYER_BUILDING, q::EXACT_WAITING), (0, Status::Ok));
        assert_eq!(get(a as i64, q::PLAYER_BUILDING, q::PRIMARY), (1, Status::Ok));
        assert_eq!(get(foreign as i64, q::PLAYER_BUILDING, q::EXISTS), (0, Status::Gone));
        assert_eq!(get(0x1111_1111, q::PLAYER_BUILDING, q::EXISTS), (0, Status::Gone));
        assert_eq!(get(house_ref(1), q::HOUSE, q::BALANCE_OWED), (0, Status::Gone));
        assert_eq!(get(a as i64, q::PLAYER_BUILDING, q::PRODUCT_TYPE),
            (type_ref(NAME_TECHNO_TYPE, rules.type_handle("PROBEUNIT").unwrap().0), Status::Ok));
    });
    let guest = wat::parse_str(format!(r#"(module
      (import "vera:copilot@1.0" "query_factory" (func $query (param i64 i32 i32 i32 i32) (result i32)))
      (memory (export "memory") 1)
      (func (export "on_frame")
        (i32.store (i32.const 0) (call $query (i64.const {a}) (i32.const 2) (i32.const 3) (i32.const 6) (i32.const 16)))
        (i32.store (i32.const 4) (call $query (i64.const {foreign}) (i32.const 2) (i32.const 3) (i32.const 6) (i32.const 24)))))"#))
        .expect("factory guest");
    sim.install_ext_module(&rules, source, &guest).expect("install factory guest");
    sim.run_ext_module_phase_impl(&rules, None, &mut crate::sim::world::FrameEffects::default());
    let memory = sim.ext_modules().slot_memory_for_test(0);
    assert_eq!(i32::from_le_bytes(memory[0..4].try_into().unwrap()), Status::Ok as i32);
    assert_eq!(i64::from_le_bytes(memory[16..24].try_into().unwrap()), 300);
    assert_eq!(i32::from_le_bytes(memory[4..8].try_into().unwrap()), Status::Gone as i32);
    assert_eq!(i64::from_le_bytes(memory[24..32].try_into().unwrap()), 0);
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
mod offline_async_tests {
    use super::*;
    use crate::sim::ext_modules::{offline_async as worker, ingress::recent_receipts, house_ref};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::ext_state::DispatchState;
    use std::time::{Duration, Instant};

    fn tick(scene: &mut Arena) {
        scene.sim.advance_tick(&[], Some(&scene.rules), None, Some(scene.rules.overlay_registry()), 67);
    }
    fn offline(scene: &mut Arena) {
        scene.sim.install_session_mode(ScenarioGameMode::Skirmish);
        // This arena has ordinary MTNK vehicles but no buildings or BaseUnit.
        // The default Short Game would legitimately eliminate both houses
        // at the first eligible House update, revoking the async seat.
        // Use normal elimination rules for these vehicle-only gameplay probes.
        scene.sim.session_mut_for_test().game_options_mut_for_test().short_game = false;
    }

    fn live_diagnostics(scene: &Arena, seat: u8) -> worker::Diagnostics {
        worker::diagnostics(&scene.sim, seat).unwrap_or_else(|| {
            let status = scene.sim.ext_modules().status();
            let houses: Vec<_> = scene.sim.houses().order().iter()
                .map(|owner| {
                    let house = scene.sim.houses().get(owner).unwrap();
                    (house.is_defeated(), house.is_human(), house.player_control())
                })
                .collect();
            panic!("async seat {seat} missing at frame {}; module status={status:?}; short_game={}; houses (defeated,human,player_control)={houses:?}",
                scene.sim.session().binary_frame(), scene.sim.session().game_options().short_game);
        })
    }
    fn config() -> worker::Config {
        worker::Config { snapshot_interval: 1, max_observation_lag: 600,
            mailbox_capacity: 8 }
    }
    fn quiet() -> Vec<u8> {
        wat::parse_str(r#"(module (memory (export "memory") 1) (func (export "on_frame")))"#).unwrap()
    }
    // This real Wasm guest checks the detached wire header and its implicit
    // seat/frame, submits exactly one Move (retry on Busy), then polls and
    // acknowledges only the expected terminal receipt. It never uses the
    // synchronous order API or the native diagnostic receipt journal.
    pub(super) fn mover(actor: u64, seat: usize, target: i64, terminal_code: i64) -> Vec<u8> {
        mover_count(actor,seat,target,terminal_code,1)
    }
    pub(super) fn mover_count(actor:u64,seat:usize,target:i64,terminal_code:i64,count:u32)->Vec<u8> {
        let expected_seat = house_ref(seat);
        wat::parse_str(format!(r#"(module
          (import "vera:sim@1.0" "frame" (func $frame (result i32)))
          (import "vera:copilot@1.0" "snapshot_capture" (func $snap (param i32 i32 i32) (result i32)))
          (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
          (import "vera:copilot@1.0" "async_receipt" (func $receipt (param i64 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (global $ticket (mut i64) (i64.const 0))
          (global $done (mut i32) (i32.const 0))
          (func (export "on_frame")
            (if (i32.ge_u (global.get $done) (i32.const {count})) (then (return)))
            (if (call $snap (i32.const 1024) (i32.const 64000) (i32.const 0)) (then unreachable))
            (if (i32.ne (i32.load (i32.const 1024)) (i32.const 1)) (then unreachable))
            (if (i32.ne (i32.load (i32.const 1028)) (call $frame)) (then unreachable))
            (if (i64.ne (i64.load (i32.const 1032)) (i64.const {expected_seat})) (then unreachable))
            (if (i64.eqz (global.get $ticket))
              (then
                (i32.store (i32.const 256) (i32.const 0))
                (i32.store (i32.const 260) (i32.const 1))
                (i64.store (i32.const 264) (i64.const {target}))
                (i64.store (i32.const 272) (i64.const 0))
                (i64.store (i32.const 280) (i64.const {actor}))
                (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
                (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
                  (then (global.set $ticket (i64.load (i32.const 8))))))
              (else
                (if (call $receipt (global.get $ticket) (i32.const 0) (i32.const 16)) (then unreachable))
                (if (i64.ge_s (i64.load (i32.const 16)) (i64.const 4))
                  (then
                    (if (i64.ne (i64.load (i32.const 16)) (i64.const {terminal_code})) (then unreachable))
                    (if (call $receipt (global.get $ticket) (i32.const 1) (i32.const 24)) (then unreachable))
                    (if (i64.eq (i64.load (i32.const 24)) (i64.const {terminal_code}))
                      (then
                        (global.set $done (i32.add (global.get $done) (i32.const 1)))
                        (global.set $ticket (i64.const 0))))))))))"#)).unwrap()
    }
    fn wait_until(mut predicate: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !predicate() {
            assert!(Instant::now() < deadline, "worker did not reach expected state");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    fn drive_until_ack(scene: &mut Arena, seats: &[u8]) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !seats.iter().all(|&seat| worker::diagnostics(&scene.sim, seat)
            .is_some_and(|d| d.acknowledged == 1))
        {
            for &seat in seats {
                let _ = live_diagnostics(scene, seat);
            }
            assert!(Instant::now() < deadline, "worker command/receipt not completed; module status={:?}",
                scene.sim.ext_modules().status());
            tick(scene);
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    #[test]
    fn async_idle_stalled_worker_does_not_block_simulation_and_real_move_receipt() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        let guest = mover(scene.own, 0, cell_ref(5, 5), 4);
        worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
        // No safe point, no snapshot and no on_frame. The worker stays idle.
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Idle));
        assert_eq!(live_diagnostics(&scene, 0).callbacks, 0);
        worker::pause_for_test(&scene.sim, 0, true);
        tick(&mut scene);
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Thinking));
        let before = scene.sim.session().binary_frame();
        for _ in 0..5 {
            tick(&mut scene);
            let _ = live_diagnostics(&scene, 0);
            let owner = scene.sim.houses().order()[0];
            assert!(!scene.sim.houses().get(&owner).unwrap().is_defeated(),
                "vehicle-only arena must survive normal elimination while worker is stalled");
        }
        assert_eq!(scene.sim.session().binary_frame().wrapping_sub(before), 5);
        let d = live_diagnostics(&scene, 0);
        assert_eq!(d.callbacks, 0);
        assert!(d.published >= 5 && d.replaced >= 3);
        assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
        worker::pause_for_test(&scene.sim, 0, false);
        drive_until_ack(&mut scene, &[0]);
        let d = live_diagnostics(&scene, 0);
        assert_eq!((d.submitted, d.native_queued, d.completed, d.acknowledged), (1, 1, 1, 1));
        let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
        assert_eq!(page.receipts.len(), 1);
        let receipt = page.receipts[0].receipt;
        assert_eq!(receipt.state, DispatchState::ReceiverResults);
        assert_eq!((receipt.applied, receipt.refused), (1, 0));
        assert!(worker::stop(&mut scene.sim, 0));
        assert!(!worker::stop(&mut scene.sim, 0));
        assert!(worker::diagnostics(&scene.sim, 0).is_none());
    }
    #[test]
    fn async_finite_wasm_compute_then_real_move() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        let actor = scene.own;
        let target = cell_ref(5, 5);
        let guest = wat::parse_str(format!(r#"(module
            (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (global $sent (mut i32) (i32.const 0))
            (func (export "on_frame") (local $i i32) (local $acc i32)
              (if (global.get $sent) (then (return)))
              (local.set $i (i32.const 1000000))
              (loop $compute
                (local.set $acc (i32.xor (i32.mul (local.get $acc) (i32.const 1664525)) (local.get $i)))
                (local.set $i (i32.sub (local.get $i) (i32.const 1)))
                (br_if $compute (local.get $i)))
              (i32.store (i32.const 48) (local.get $acc))
              (i32.store (i32.const 256) (i32.const 0))
              (i32.store (i32.const 260) (i32.const 1))
              (i64.store (i32.const 264) (i64.const {target}))
              (i64.store (i32.const 280) (i64.const {actor}))
              (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
              (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
                (then (global.set $sent (i32.const 1))))))"#)).unwrap();
        worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
        let start = scene.sim.session().binary_frame();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(Instant::now() < deadline, "compute+move did not complete");
            tick(&mut scene);
            let _ = live_diagnostics(&scene, 0);
            let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
            if let Some(r) = page.receipts.first() {
                assert_eq!((r.receipt.applied, r.receipt.refused), (1, 0));
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(scene.sim.session().binary_frame().wrapping_sub(start) >= 2);
        // No platform-independent latency assertion. This is functional,
        // not a performance comparison against a normal game workload.
        let d = live_diagnostics(&scene, 0);
        assert_eq!(d.submitted, 1);
        eprintln!("compute probe: {d:?}");
    }

    #[test]
    fn async_two_seats_have_separate_snapshots_and_native_receipts() {
        let mut scene = two_standard_arena();
        offline(&mut scene);
        let owner = scene.sim.houses().order()[1];
        let house = scene.sim.houses_mut_for_test().get_mut(&owner).unwrap();
        house.set_is_human_for_test(false);
        house.set_player_control_for_test(false);
        let a = mover(scene.own, 0, cell_ref(5, 5), 4);
        let b = mover(scene.visible_enemy, 1, cell_ref(7, 7), 4);
        worker::install(&mut scene.sim, &scene.rules, 0, &a, config()).unwrap();
        worker::install(&mut scene.sim, &scene.rules, 1, &b, config()).unwrap();
        drive_until_ack(&mut scene, &[0, 1]);
        for seat in 0..=1 {
            let d = live_diagnostics(&scene, seat);
            assert_eq!((d.submitted, d.native_queued, d.completed, d.acknowledged), (1, 1, 1, 1));
            let page = recent_receipts(&scene.sim, seat, 0, 16).unwrap();
            assert_eq!(page.receipts.len(), 1);
            let r = page.receipts[0].receipt;
            assert_eq!(r.ticket.source, ModuleSource::Bot(seat));
            assert_eq!(r.ticket.house, usize::from(seat));
            assert_eq!((r.applied, r.refused), (1, 0));
        }
    }
    #[test]
    fn async_foreign_actor_refused_before_native_dispatch() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        let guest = mover(scene.visible_enemy, 0, cell_ref(5, 5), 5);
        worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
        drive_until_ack(&mut scene, &[0]);
        let d = live_diagnostics(&scene, 0);
        assert_eq!((d.submitted, d.native_queued, d.native_refused, d.completed), (1, 0, 1, 1));
        assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
    }
    #[test]
    fn async_checkpoint_busy_refuses_save_and_resume_keeps_worker() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Idle));
        worker::pause_for_test(&scene.sim, 0, true);
        tick(&mut scene);
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Thinking));
        let request = worker::request_checkpoint(&mut scene.sim, 0).unwrap();
        assert_eq!(worker::request_checkpoint(&mut scene.sim, 0).unwrap(), request);
        let frame = scene.sim.session().binary_frame();
        for _ in 0..3 { tick(&mut scene); }
        assert_eq!(scene.sim.session().binary_frame().wrapping_sub(frame), 3);
        assert_eq!(worker::checkpoint_status(&scene.sim, 0).unwrap(), worker::CheckpointStatus::Waiting);
        assert!(crate::util::save_codec::serialize(scene.sim.ext_modules()).is_err());
        let save_error = crate::sim::snapshot::GameSnapshot::save_validated_with_presentation(
            &scene.sim, 0, scene.rules.simulation_config_hash(), "busy async checkpoint", 0,
            &[], &[], None, None, None, None).unwrap_err();
        assert!(save_error.to_string().contains("settled checkpoint"), "{save_error}");
        assert!(worker::resume_checkpoint(&mut scene.sim, 0));
        worker::pause_for_test(&scene.sim, 0, false);
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.callbacks > 0));
        let request2 = worker::request_checkpoint(&mut scene.sim, 0).unwrap();
        assert!(request2 > request);
        wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
            Ok(worker::CheckpointStatus::Ready { next_sequence: 0, .. })));
        assert!(crate::util::save_codec::serialize(scene.sim.ext_modules()).is_ok());
        assert!(worker::resume_checkpoint(&mut scene.sim, 0));
        assert_eq!(worker::checkpoint_status(&scene.sim, 0).unwrap(), worker::CheckpointStatus::Running);
        assert!(worker::stop(&mut scene.sim, 0));
    }

    // Two native moves with an explicit guest-side sequence and init
    // sentinel. Save after first ack, before phase 1 can submit. After load
    // the guest must not rerun Init or reissue ticket 1.
    fn checkpoint_mover(actor: u64, second_frame: u32) -> Vec<u8> {
        let target1 = cell_ref(5, 5);
        let target2 = cell_ref(7, 7);
        wat::parse_str(format!(r#"(module
          (import "vera:sim@1.0" "frame" (func $frame (result i32)))
          (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
          (import "vera:copilot@1.0" "async_receipt" (func $receipt (param i64 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (global $phase (mut i32) (i32.const 0))
          (global $ticket (mut i64) (i64.const 0))
          (func (export "vera_init")
            (i32.store (i32.const 64) (i32.add (i32.load (i32.const 64)) (i32.const 1))))
          (func (export "on_frame")
            (if (i32.ne (i32.load (i32.const 64)) (i32.const 1)) (then unreachable))
            (if (i32.ge_u (global.get $phase) (i32.const 2)) (then (return)))
            (if (i32.and (i32.eq (global.get $phase) (i32.const 1))
                         (i32.lt_u (call $frame) (i32.const {second_frame})))
                (then (return)))
            (if (i64.eqz (global.get $ticket))
              (then
                (i32.store (i32.const 256) (i32.const 0))
                (i32.store (i32.const 260) (i32.const 1))
                (i64.store (i32.const 264)
                    (select (i64.const {target1}) (i64.const {target2}) (i32.eqz (global.get $phase))))
                (i64.store (i32.const 272) (i64.const 0))
                (i64.store (i32.const 280) (i64.const {actor}))
                (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
                (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
                  (then
                    (if (i64.ne (i64.load (i32.const 8))
                           (i64.add (i64.extend_i32_u (global.get $phase)) (i64.const 1)))
                        (then unreachable))
                    (global.set $ticket (i64.load (i32.const 8))))))
              (else
                (if (call $receipt (global.get $ticket) (i32.const 0) (i32.const 16)) (then unreachable))
                (if (i64.ge_s (i64.load (i32.const 16)) (i64.const 4))
                  (then
                    (if (i64.ne (i64.load (i32.const 16)) (i64.const 4)) (then unreachable))
                    (if (call $receipt (global.get $ticket) (i32.const 1) (i32.const 24)) (then unreachable))
                    (if (i64.eq (i64.load (i32.const 24)) (i64.const 4))
                      (then
                        (global.set $phase (i32.add (global.get $phase) (i32.const 1)))
                        (global.set $ticket (i64.const 0))))))))))"#)).unwrap()
    }

    #[test]
    fn async_checkpoint_roundtrip_restores_guest_and_next_native_ticket() {
        let mut scene = arena_with_overlay(BotSeatPolicy::StandardPlayer, true);
        offline(&mut scene);
        // Keep the second proposal well after the explicit save barrier.
        let second_frame = scene.sim.session().binary_frame().saturating_add(100);
        let guest = checkpoint_mover(scene.own, second_frame);
        worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
        drive_until_ack(&mut scene, &[0]);
        worker::request_checkpoint(&mut scene.sim, 0).unwrap();
        wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
            Ok(worker::CheckpointStatus::Ready { next_sequence: 1, generation: 1, .. })));
        assert!(scene.sim.session().binary_frame() < second_frame);
        let original = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
        assert_eq!(original.receipts.len(), 1);
        assert_eq!((original.receipts[0].receipt.applied, original.receipts[0].receipt.refused), (1, 0));
        use crate::sim::{drivers::SimDrivers, snapshot::GameSnapshot};
        let terrain = scene.sim.resolved_terrain().unwrap().clone();
        let speed = scene.sim.terrain_speed_config().clone();
        // The overlay authority is serialized, not reconstructed from the
        // external terrain template. Check it on both sides of the codec.
        let expected_overlay_size = (terrain.width(), terrain.height());
        let expected_cells = usize::from(terrain.width()) * usize::from(terrain.height());
        let check_overlay = |sim: &Simulation| {
            let grid = sim.overlay_grid().expect("roundtrip fixture must carry OverlayGrid");
            assert_eq!((grid.width(), grid.height()), expected_overlay_size);
            assert_eq!(grid.cell_storage_len(), expected_cells);
            assert_eq!(grid.retained_neighbor_counts().len(), expected_cells);
        };
        check_overlay(&scene.sim);
        let bytes = GameSnapshot::save_validated(&scene.sim, 0, scene.rules.simulation_config_hash(),
            "settled async checkpoint", 0);
        let mut snapshot = GameSnapshot::load(&bytes).unwrap();
        check_overlay(&snapshot.sim);
        snapshot.attach_drivers(SimDrivers { ext: Some(crate::sim::ext_modules::driver()), ..SimDrivers::NONE });
        scene.sim = snapshot.restore_checkpoint_map_for_test(
            &scene.rules, scene.rules.overlay_registry(), terrain, speed)
            .expect("restore complete map authority and async checkpoint");
        check_overlay(&scene.sim);
        scene.sim.resolve_type_handles(&scene.rules);
        let restored = live_diagnostics(&scene, 0);
        assert_eq!((restored.generation, restored.submitted, restored.acknowledged), (2, 1, 1));
        assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
        let deadline = Instant::now() + Duration::from_secs(10);
        while live_diagnostics(&scene, 0).acknowledged != 2 {
            assert!(Instant::now() < deadline, "restored guest did not complete ticket 2");
            tick(&mut scene);
            std::thread::sleep(Duration::from_millis(2));
        }
        let d = live_diagnostics(&scene, 0);
        assert_eq!((d.submitted, d.acknowledged, d.native_queued, d.completed), (2, 2, 1, 1));
        let after = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
        assert_eq!(after.receipts.len(), 1, "only the second proposal can enter the restored native receiver");
        assert_eq!((after.receipts[0].receipt.applied, after.receipts[0].receipt.refused), (1, 0));
        worker::request_checkpoint(&mut scene.sim, 0).unwrap();
        wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
            Ok(worker::CheckpointStatus::Ready { next_sequence: 2, generation: 2, .. })));
    }

    #[test]
    fn async_checkpoint_unacked_native_receipt_blocks_save_and_fault_falls_back() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        let actor = scene.own;
        let target = cell_ref(5, 5);
        let trap_frame = scene.sim.session().binary_frame().saturating_add(80);
        let guest = wat::parse_str(format!(r#"(module
            (import "vera:sim@1.0" "frame" (func $frame (result i32)))
            (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
            (memory (export "memory") 1)
            (global $sent (mut i32) (i32.const 0))
            (func (export "on_frame")
              (if (i32.ge_u (call $frame) (i32.const {trap_frame})) (then unreachable))
              (if (global.get $sent) (then (return)))
              (i32.store (i32.const 256) (i32.const 0))
              (i32.store (i32.const 260) (i32.const 1))
              (i64.store (i32.const 264) (i64.const {target}))
              (i64.store (i32.const 272) (i64.const 0))
              (i64.store (i32.const 280) (i64.const {actor}))
              (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
              (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
                (then (global.set $sent (i32.const 1))))))"#)).unwrap();
        worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while live_diagnostics(&scene, 0).completed != 1 {
            assert!(Instant::now() < deadline);
            tick(&mut scene);
            std::thread::sleep(Duration::from_millis(2));
        }
        worker::request_checkpoint(&mut scene.sim, 0).unwrap();
        assert_eq!(worker::checkpoint_status(&scene.sim, 0).unwrap(), worker::CheckpointStatus::Waiting);
        assert!(crate::util::save_codec::serialize(scene.sim.ext_modules()).is_err());
        assert_eq!(live_diagnostics(&scene, 0).acknowledged, 0);
        while worker::diagnostics(&scene.sim, 0).is_some() {
            assert!(Instant::now() < deadline, "worker with a possibly executed command must fall back");
            tick(&mut scene);
            std::thread::sleep(Duration::from_millis(2));
        }
        let page = recent_receipts(&scene.sim, 0, 0, 16).unwrap();
        assert_eq!(page.receipts.len(), 1);
        assert_eq!((page.receipts[0].receipt.applied, page.receipts[0].receipt.refused), (1, 0));
        assert!(scene.sim.ext_modules().status().iter().any(|(source, reason)| *source == ModuleSource::Bot(0)
            && reason.as_deref().is_some_and(|s| s.contains("generation 1") && s.contains("unreachable"))));
    }

    #[test]
    fn async_checkpoint_recovery_uses_new_epoch_and_retained_guest_state() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        let trap_start = scene.sim.session().binary_frame().saturating_add(16);
        let trap_end = trap_start + 16;
        let guest = wat::parse_str(format!(r#"(module
            (import "vera:sim@1.0" "frame" (func $frame (result i32)))
            (memory (export "memory") 1)
            (global $count (mut i32) (i32.const 0))
            (func (export "vera_init") (i32.store (i32.const 64) (i32.const 42)))
            (func (export "on_frame")
              (if (i32.ne (i32.load (i32.const 64)) (i32.const 42)) (then unreachable))
              (if (i32.and (i32.ge_u (call $frame) (i32.const {trap_start}))
                           (i32.lt_u (call $frame) (i32.const {trap_end}))) (then unreachable))
              (if (i32.ge_u (call $frame) (i32.const {trap_end}))
                (then (if (i32.eqz (global.get $count)) (then unreachable))))
              (global.set $count (i32.add (global.get $count) (i32.const 1)))))"#)).unwrap();
        worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
        tick(&mut scene);
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.callbacks > 0));
        worker::request_checkpoint(&mut scene.sim, 0).unwrap();
        wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
            Ok(worker::CheckpointStatus::Ready { next_sequence: 0, .. })));
        assert!(worker::resume_checkpoint(&mut scene.sim, 0));
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Idle));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let before = live_diagnostics(&scene, 0);
            if before.phase == worker::WorkerPhase::Faulted { break; }
            assert!(Instant::now() < deadline, "expected real guest trap");
            tick(&mut scene);
            // Observe each published callback's completion or fault before
            // the next owner tick could consume the fault and restart.
            if live_diagnostics(&scene, 0).published > before.published {
                wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d|
                    d.phase == worker::WorkerPhase::Faulted || d.callbacks > before.callbacks));
            }
        }
        // The next owner safe point is after the transient bad frame range.
        // This fixture advances the binary clock; the trap itself and the
        // restored guest callback are both actual Wasm execution.
        scene.sim.session_mut_for_test().set_binary_frame_for_test(trap_end + 1);
        tick(&mut scene);
        let replacement = live_diagnostics(&scene, 0);
        assert_eq!((replacement.generation, replacement.restart_attempts), (2, 1));
        tick(&mut scene);
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.callbacks > 0));
        assert!(scene.sim.ext_modules().status().iter().any(|(source, reason)|
            *source == ModuleSource::Bot(0) && reason.is_none()));
        assert!(recent_receipts(&scene.sim, 0, 0, 16).unwrap().receipts.is_empty());
    }

    #[test]
    fn async_stopped_marker_roundtrip_keeps_native_fallback() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
        assert!(worker::stop(&mut scene.sim, 0));
        let loaded = restored_arena(&scene);
        assert!(worker::diagnostics(&loaded, 0).is_none());
        assert!(loaded.ext_modules().status().iter().any(|(source, reason)|
            *source == ModuleSource::Bot(0) && reason.as_deref().is_some_and(|r| r.contains("offline async AI stopped"))));
    }

    #[test]
    fn async_checkpoint_restore_rejects_wrong_version_and_grant() {
        use crate::sim::ext_modules::{ExtRuntimeBackend, ext_runtime};
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
        worker::request_checkpoint(&mut scene.sim, 0).unwrap();
        wait_until(|| matches!(worker::checkpoint_status(&scene.sim, 0),
            Ok(worker::CheckpointStatus::Ready { .. })));
        let mut saved = ExtRuntimeBackend::snapshot_slots(ext_runtime(scene.sim.ext_modules()).unwrap()).unwrap().remove(0);
        let version = b"VERA.ASYNC.CP".len();
        saved.bytes[version] = 255;
        assert!(worker::restore_controller(scene.sim.session(), scene.sim.houses(),
            scene.sim.ext_modules().claims(), &saved).is_err());
        saved.bytes[version] = 1;
        saved.source = ModuleSource::Bot(1);
        assert!(worker::restore_controller(scene.sim.session(), scene.sim.houses(),
            scene.sim.ext_modules().claims(), &saved).is_err());
        saved.source = ModuleSource::Bot(0);
        scene.sim.install_session_mode(ScenarioGameMode::Lan);
        assert!(worker::restore_controller(scene.sim.session(), scene.sim.houses(),
            scene.sim.ext_modules().claims(), &saved).is_err());
    }

    #[test]
    fn async_short_game_elimination_revokes_vehicle_only_seat() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        scene.sim.session_mut_for_test().game_options_mut_for_test().short_game = true;
        let owner = scene.sim.houses().order()[0];
        assert!(!scene.sim.houses().get(&owner).unwrap().is_defeated());
        worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
        // The actual House update and owner safe point must revoke a defeated
        // seat. Do not simulate defeat or remove the controller in the test.
        for _ in 0..6 {
            tick(&mut scene);
            if scene.sim.houses().get(&owner).unwrap().is_defeated()
                && worker::diagnostics(&scene.sim, 0).is_none()
            {
                break;
            }
        }
        assert!(scene.sim.houses().get(&owner).unwrap().is_defeated(),
            "Short Game must eliminate this base-less vehicle-only house");
        assert!(worker::diagnostics(&scene.sim, 0).is_none());
        let status = scene.sim.ext_modules().status();
        assert!(status.iter().any(|(source, reason)| *source == ModuleSource::Bot(0)
            && reason.as_deref().is_some_and(|s| s.contains("async seat authority revoked"))),
            "expected authority revocation after actual defeat; status={status:?}");
    }
    #[test]
    fn async_network_rejected_and_revocation_fails_closed() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        scene.sim.install_session_mode(ScenarioGameMode::Lan);
        assert!(worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).is_err());
        offline(&mut scene);
        worker::install(&mut scene.sim, &scene.rules, 0, &quiet(), config()).unwrap();
        let owner = scene.sim.houses().order()[0];
        scene.sim.houses_mut_for_test().get_mut(&owner).unwrap().set_player_control_for_test(true);
        // run the actual module phase without the rest of the game changing
        // player-control flags as part of scenario initialization.
        scene.sim.run_ext_module_phase_impl(&scene.rules, None, &mut crate::sim::world::FrameEffects::default());
        assert!(worker::diagnostics(&scene.sim, 0).is_none());
        assert!(crate::sim::ext_modules::ext_slots(scene.sim.ext_modules()).iter()
            .any(|s| s.source == ModuleSource::Bot(0) && s.disabled.is_some()));
    }
    #[test]
    fn async_trap_falls_back_and_save_marker_refuses_resume() {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        offline(&mut scene);
        let guest = wat::parse_str(r#"(module (memory (export "memory") 1)
            (func (export "on_frame") unreachable))"#).unwrap();
        worker::install(&mut scene.sim, &scene.rules, 0, &guest, config()).unwrap();
        let error = crate::util::save_codec::serialize(scene.sim.ext_modules()).unwrap_err();
        assert!(error.to_string().contains("settled checkpoint"), "{error}");
        tick(&mut scene);
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Faulted));
        tick(&mut scene);
        let replacement = live_diagnostics(&scene, 0);
        assert_eq!((replacement.generation, replacement.restart_attempts), (2, 1));
        tick(&mut scene);
        wait_until(|| worker::diagnostics(&scene.sim, 0).is_some_and(|d| d.phase == worker::WorkerPhase::Faulted));
        tick(&mut scene);
        assert!(worker::diagnostics(&scene.sim, 0).is_none());
        assert!(crate::sim::ext_modules::ext_slots(scene.sim.ext_modules()).iter()
            .any(|s| s.source == ModuleSource::Bot(0) && s.disabled.is_some()));
    }
}


mod player_proxy_tests {
    use super::*;
    use crate::sim::ext_modules::player_proxy::{PlayerAuthority, Policy, Refusal};
    use crate::sim::scenario_session::ScenarioGameMode;

    fn local_scene(network: bool) -> Arena {
        let mut scene = arena(BotSeatPolicy::StandardPlayer);
        scene.sim.install_session_mode(if network { ScenarioGameMode::Lan } else { ScenarioGameMode::Skirmish });
        let local = scene.sim.houses().order()[1];
        let session = scene.sim.session_mut_for_test();
        session.set_current_house_for_test(Some(local));
        session.game_options_mut_for_test().short_game = false;
        if network {
            session.install_network_timing(10);
            session.install_network_command_timing(1, std::num::NonZeroU8::new(1).unwrap(), [1]);
        }
        scene.sim.ext_modules_mut().set_automation_allowed_for_test(true);
        scene
    }

    fn movement(actor: u64) -> Command {
        Command::Move { entity_id: actor, target_rx: 12, target_ry: 10 }
    }

    /// "Allow automation" gates the Copilot as it gates `client_send_order`:
    /// off, no controller binds, and one that was bound can no longer order.
    #[test]
    fn player_proxy_needs_the_allow_automation_switch() {
        let mut scene = local_scene(false);
        let policy = Policy::OfflineOnly;
        let authority = PlayerAuthority::bind(&scene.sim, policy).unwrap();
        scene.sim.ext_modules_mut().set_automation_allowed_for_test(false);
        assert_eq!(PlayerAuthority::bind(&scene.sim, policy), Err(Refusal::AutomationNotAllowed));
        assert!(Copilot::new(&scene.sim, policy).is_err());
        let command = movement(scene.hidden_enemy);
        assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &command),
            Err(Refusal::AutomationNotAllowed)));
        assert_eq!(scene.sim.pending_local_command_count(), 0);
        // On a LAN every player accepted the module itself; that room's
        // switch stays off for every other module.
        let mut scene = local_scene(true);
        scene.sim.ext_modules_mut().set_automation_allowed_for_test(false);
        PlayerAuthority::bind(&scene.sim, Policy::RoomApprovedPlayer).unwrap();
    }

    #[test]
    fn player_proxy_manual_orders_hold_only_what_they_command() {
        let scene = local_scene(false);
        let actor = scene.hidden_enemy;
        let owner = scene.sim.houses().order()[1];
        let left = |payload: Command| {
            let mut pilot = enabled(&scene, Permissions::ALL, ForceScope::AllOwned);
            pilot.hold_manual_order(&scene.sim, &CommandEnvelope::new(owner, 0, payload)).unwrap();
            let kind = scene.sim.interner().get("MTNK").unwrap();
            let grant = pilot.generation();
            (pilot.stage(grant, 0, movement(actor)).is_ok(),
             pilot.stage(grant, 0, Command::QueueProduction { type_id: kind }).is_ok())
        };
        assert_eq!(left(Command::OpenOptions), (true, true), "the menu commands nothing");
        assert_eq!(left(Command::DeployMcv { entity_id: actor }), (false, true));
        assert_eq!(left(Command::DeployMcv { entity_id: scene.visible_enemy }), (true, true));
        assert_eq!(left(Command::ExitMatch), (false, false));
        let mut pilot = enabled(&scene, Permissions::ALL, ForceScope::AllOwned);
        for gone in 1_000_000..1_010_000 {
            let entry = CommandEnvelope::new(owner, 0, Command::Stop { entity_id: gone });
            pilot.hold_manual_order(&scene.sim, &entry).expect("dead units leave room");
        }
    }

    #[test]
    fn player_proxy_authority_refuses_unapproved_network_and_foreign_actor() {
        let mut scene = local_scene(true);
        assert!(matches!(PlayerAuthority::bind(&scene.sim, Policy::Disabled), Err(Refusal::Policy)));
        assert!(matches!(PlayerAuthority::bind(&scene.sim, Policy::OfflineOnly), Err(Refusal::Policy)));
        let authority = PlayerAuthority::bind(&scene.sim, Policy::RoomApprovedPlayer).unwrap();
        assert_eq!(authority.source(), 1);
        assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &movement(scene.own)), Err(Refusal::GoneOrForeign)));
        assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &Command::ExitMatch), Err(Refusal::Unsupported)));
        assert_eq!(scene.sim.pending_local_command_count(), 0);
        scene.sim.session_mut_for_test().set_current_house_for_test(None);
        assert!(matches!(authority.issue(&mut scene.sim, &scene.rules, &movement(scene.hidden_enemy)), Err(Refusal::Authority)));
        assert_eq!(scene.sim.pending_local_command_count(), 0);
    }

    #[test]
    fn player_proxy_native_outlist_uses_local_sender_and_existing_codec() {
        let mut scene = local_scene(true);
        let authority = PlayerAuthority::bind(&scene.sim, Policy::RoomApprovedPlayer).unwrap();
        let command = movement(scene.hidden_enemy);
        let record = authority.issue(&mut scene.sim, &scene.rules, &command).unwrap();
        assert_eq!(record.house_id(), 1);
        assert_eq!(record.opcode(), crate::sim::command::MEGAMISSION_OPCODE);
        let decoded = scene.sim.decode_native_command_record(&record, scene.sim.session().tick()).unwrap();
        assert_eq!(decoded.owner, scene.sim.houses().order()[1]);
        assert_eq!(decoded.payload, command);
        assert_eq!(scene.sim.pending_local_command_count(), 1);
        assert_eq!(scene.sim.pending_command_snapshot()[0].payload, command);
    }

    use crate::sim::ext_modules::player_proxy::{Admission, Copilot, Domain, ForceScope, Grant, Permissions};

    fn enabled(scene: &Arena, allowed: Permissions, scope: ForceScope) -> Copilot {
        let mut pilot = Copilot::new(&scene.sim, Policy::OfflineOnly).unwrap();
        pilot.configure(Grant { allowed, forces: scope, exclude_selected: true }).unwrap();
        pilot.autoplay(true).unwrap();
        pilot
    }

    #[test]
    fn player_proxy_manual_override_cancels_old_tickets_and_is_unit_scoped() {
        let mut scene = local_scene(false);
        let a = scene.hidden_enemy;
        let b = scene.visible_enemy;
        let frame = scene.sim.session().binary_frame();
        let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::Only([a,b].into_iter().collect()));
        let first = pilot.stage(pilot.generation(), frame, movement(a)).unwrap();
        let second = pilot.stage(pilot.generation(), frame, movement(b)).unwrap();
        pilot.hold_actor(a).unwrap();
        pilot.release_actor(a);
        let results = pilot.flush(&mut scene.sim, &scene.rules);
        assert_eq!(results.len(), 2);
        assert_eq!(results[0].ticket, first);
        assert!(matches!(&results[0].admission, Admission::Refused(Refusal::ManualPriority)));
        assert_eq!(results[1].ticket, second);
        assert!(matches!(&results[1].admission, Admission::Queued(_)));
        assert_eq!(scene.sim.pending_local_command_count(), 1);
        pilot.selected([a].into_iter().collect()).unwrap();
        assert_eq!(pilot.stage(pilot.generation(), frame, movement(a)), Err(Refusal::ManualPriority));
        pilot.selected(Default::default()).unwrap();
        assert_eq!(pilot.stage(pilot.generation(), frame, movement(scene.own)), Err(Refusal::Scope));
    }

    #[test]
    fn player_proxy_grant_epoch_rejects_old_proposals_and_autoplay_never_escalates() {
        let mut scene = local_scene(false);
        let frame = scene.sim.session().binary_frame();
        let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
        let generation = pilot.generation();
        let first = pilot.stage(generation, frame, movement(scene.hidden_enemy)).unwrap();
        assert_eq!(pilot.enable(Permissions::ALL), Err(Refusal::NotDelegated));
        pilot.autoplay(false).unwrap();
        pilot.autoplay(true).unwrap();
        assert_eq!(pilot.stage(generation, frame, movement(scene.hidden_enemy)), Err(Refusal::StaleGrant));
        let results = pilot.flush(&mut scene.sim, &scene.rules);
        assert_eq!(results[0].ticket, first);
        assert!(matches!(&results[0].admission, Admission::Refused(Refusal::StaleGrant)));
        let next = pilot.stage(pilot.generation(), frame, movement(scene.hidden_enemy)).unwrap();
        assert!(next.sequence > first.sequence);
        pilot.revoke();
        assert!(matches!(&pilot.flush(&mut scene.sim, &scene.rules)[0].admission, Admission::Refused(Refusal::Policy)));
        assert_eq!(pilot.autoplay(true), Err(Refusal::Policy));
        assert_eq!(scene.sim.pending_local_command_count(), 0);
    }

    #[test]
    fn player_proxy_existing_manual_native_order_precedes_staged_proposal() {
        let mut scene = local_scene(false);
        let frame = scene.sim.session().binary_frame();
        let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
        let a = scene.hidden_enemy;
        pilot.stage(pilot.generation(), frame, movement(a)).unwrap();
        let owner = scene.sim.houses().order()[1];
        let manual = scene.sim.encode_stop_record(owner, a).unwrap();
        let tick = scene.sim.session().tick();
        assert!(scene.sim.issue_local_command(CommandEnvelope::synchronized(manual, tick)));
        let results = pilot.flush(&mut scene.sim, &scene.rules);
        assert!(matches!(&results[0].admission, Admission::Refused(Refusal::ManualPriority)));
        assert_eq!(scene.sim.pending_local_command_count(), 1);
        pilot.hold_domain(Domain::Forces);
        assert_eq!(pilot.stage(pilot.generation(), frame, movement(a)), Err(Refusal::ManualPriority));
        pilot.release_domain(Domain::Forces);
        assert!(pilot.stage(pilot.generation(), frame, movement(a)).is_ok());
    }

    #[test]
    fn player_proxy_observation_and_beacon_hide_unknown_entities() {
        use crate::sim::ext_modules::player_proxy::{Beacon, BeaconKind, BeaconTarget};
        let mut scene = local_scene(false);
        let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
        let local = scene.sim.houses().order()[1];
        // Explicit legal view; the Russian is outside the human's shroud.
        *scene.sim.fog_mut_for_test() = FogState::new(32, 32);
        let before = pilot.observe(&scene.sim, &scene.rules).unwrap();
        assert!(before.object(scene.hidden_enemy as i64).is_some());
        assert!(before.object(scene.own as i64).is_none());
        let target = Beacon { kind: BeaconKind::Attack, target: BeaconTarget::Entity(scene.own), priority: 50 };
        assert_eq!(pilot.create_beacon(&scene.sim, &scene.rules, target), Err(Refusal::GoneOrForeign));
        let missing = Beacon { target: BeaconTarget::Entity(u64::MAX), ..target };
        assert_eq!(pilot.create_beacon(&scene.sim, &scene.rules, missing), Err(Refusal::GoneOrForeign));
        let frame = scene.sim.session().binary_frame();
        pilot.stage(pilot.generation(), frame, Command::Attack { attacker_id: scene.hidden_enemy, target_id: scene.own }).unwrap();
        assert!(matches!(&pilot.flush(&mut scene.sim, &scene.rules)[0].admission, Admission::Refused(Refusal::GoneOrForeign)));
        let mut fog = FogState::new(32, 32);
        fog.mark_visible_for_owner(local, 4, 4);
        *scene.sim.fog_mut_for_test() = fog;
        let after = pilot.observe(&scene.sim, &scene.rules).unwrap();
        assert!(after.object(scene.own as i64).is_some());
        assert!(before.object(scene.own as i64).is_none(), "retained image is immutable");
        let id = pilot.create_beacon(&scene.sim, &scene.rules, target).unwrap();
        let seen_intents=pilot.observe_with_intents(&scene.sim,&scene.rules).unwrap();
        let bytes=seen_intents.intent_bytes().unwrap();
        assert_eq!(u64::from_le_bytes(bytes[56..64].try_into().unwrap()),scene.own);
        assert_eq!(pilot.beacon_views(&scene.sim, &scene.rules).unwrap()[0].target, Some(target.target));
        *scene.sim.fog_mut_for_test() = FogState::new(32, 32);
        let views = pilot.beacon_views(&scene.sim, &scene.rules).unwrap();
        assert_eq!((views[0].id, views[0].target), (id, None));
        let hidden_intents=pilot.observe_with_intents(&scene.sim,&scene.rules).unwrap();
        let bytes=hidden_intents.intent_bytes().unwrap();
        assert_eq!(&bytes[48..52],&0u32.to_le_bytes());
        assert_eq!(&bytes[56..64],&0u64.to_le_bytes());
        assert_eq!(u64::from_le_bytes(seen_intents.intent_bytes().unwrap()[56..64].try_into().unwrap()),scene.own);
        eprintln!("I6 intent visibility: hidden target unavailable, payload zero; retained image immutable");
        let region = Beacon { kind: BeaconKind::ExpandClaim,
            target: BeaconTarget::Region { x: 5, y: 5, width: 3, height: 3 }, priority: 20 };
        pilot.update_beacon(&scene.sim, &scene.rules, id, region).unwrap();
        assert_eq!(pilot.beacon_views(&scene.sim, &scene.rules).unwrap()[0].id, id);
        assert!(pilot.cancel_beacon(id));
        let next = pilot.create_beacon(&scene.sim, &scene.rules, region).unwrap();
        assert!(next > id);
        pilot.revoke();
        assert!(pilot.observe(&scene.sim, &scene.rules).is_err());
        assert_eq!(pilot.beacon_views(&scene.sim, &scene.rules), Err(Refusal::Policy));
    }

    #[test]
    fn player_proxy_rechecks_transferred_actor_and_future_observation_at_flush() {
        let mut scene = local_scene(false);
        let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
        let actor = scene.hidden_enemy;
        let frame = scene.sim.session().binary_frame();
        pilot.stage(pilot.generation(), frame.saturating_add(1), movement(scene.visible_enemy)).unwrap();
        pilot.stage(pilot.generation(), frame, movement(actor)).unwrap();
        let foreign = scene.sim.houses().order()[0];
        scene.sim.change_owner(actor, foreign);
        let results = pilot.flush(&mut scene.sim, &scene.rules);
        assert!(matches!(&results[0].admission, Admission::Refused(Refusal::StaleObservation)));
        assert!(matches!(&results[1].admission, Admission::Refused(Refusal::GoneOrForeign)));
        assert_eq!(scene.sim.pending_local_command_count(), 0);
    }

    #[test]
    fn player_proxy_network_record_bytes_admit_on_second_replica() {
        use crate::sim::command::CommandRecord;
        let mut a = local_scene(true);
        let mut b = local_scene(true);
        let mut pilot = Copilot::new(&a.sim, Policy::RoomApprovedPlayer).unwrap();
        pilot.configure(Grant { allowed: Permissions::FORCES, forces: ForceScope::AllOwned, exclude_selected: true }).unwrap();
        pilot.autoplay(true).unwrap();
        let frame = a.sim.session().binary_frame();
        let ticket = pilot.stage(pilot.generation(), frame, movement(a.hidden_enemy)).unwrap();
        let mut results = pilot.flush(&mut a.sim, &a.rules);
        assert_eq!(results[0].ticket, ticket);
        let Admission::Queued(record) = results.remove(0).admission else { panic!("expected native OutList admission"); };
        let received = CommandRecord::decode_exact(record.as_bytes()).unwrap();
        assert_eq!(received.house_id(), 1);
        // Real native codec and receiver queue, not a second AI decision.
        // This is an in-process transport seam, not a socket/relay test.
        assert!(b.sim.admit_native_command_record(received));
        assert_eq!(a.sim.pending_command_snapshot()[0].payload, b.sim.pending_command_snapshot()[0].payload);
        assert_eq!(b.sim.pending_command_snapshot()[0].owner, b.sim.houses().order()[1]);
    }

    #[test]
    fn player_proxy_native_move_and_ordinary_input_converge_offline() {
        use crate::sim::command::{CommandRecord, MegaMissionRecord, MegaMissionOrder};
        use crate::sim::movement::ground_pose::position_world_xy;
        use crate::sim::world::{FrameEffects, TickLane};

        let mut a = local_scene(false);
        let mut b = local_scene(false);
        let actor = a.hidden_enemy;
        assert_eq!(actor, b.hidden_enemy);
        assert_eq!(a.sim.state_hash(), b.sim.state_hash());
        let mut pilot = enabled(&a, Permissions::FORCES, ForceScope::AllOwned);
        pilot.stage(pilot.generation(), a.sim.session().binary_frame(), movement(actor)).unwrap();
        let mut results = pilot.flush(&mut a.sim, &a.rules);
        assert_eq!(results.len(), 1);
        let Admission::Queued(proxy_record) = results.remove(0).admission else {
            panic!("expected proxy OutList admission");
        };
        let owner = b.sim.houses().order()[1];
        let ordinary = b.sim.encode_megamission_record(owner, &movement(actor)).unwrap();
        assert_eq!(proxy_record.as_bytes(), ordinary.as_bytes(), "native input bytes");
        let source = ordinary.house_id();
        let tick = b.sim.session().tick();
        assert!(b.sim.issue_local_command(CommandEnvelope::synchronized(ordinary, tick)));
        let start_cell = {
            let e = a.sim.entities().get(actor).unwrap();
            (e.position.rx(), e.position.ry())
        };
        let xy = |scene: &Arena| position_world_xy(&scene.sim.entities().get(actor)
            .expect("move actor remains alive").position);
        let start_xy = xy(&a);
        assert_eq!(start_xy, xy(&b));
        let mut receipts: [Vec<(u32, bool)>; 2] = Default::default();
        let mut first_motion = None;
        let mut first_crossing = None;
        // Speed=4 is ten whole leptons/frame before acceleration/braking.
        // A cell is 256 leptons; the 500-lepton slowdown distance and the
        // 0.3 speed floor make a 32-frame cell-crossing deadline invalid.
        // Keep 32 frames as a diagnostic point; require real receiver success,
        // physical movement and a cell crossing by a bounded later deadline.
        const FRAME_LIMIT: u32 = 256;
        for step in 1..=FRAME_LIMIT {
            for (scene, receipt) in [&mut a, &mut b].into_iter().zip(receipts.iter_mut()) {
                let mut observe = |sim: &Simulation, record: &CommandRecord, applied: bool| {
                    if let Some(move_record) = MegaMissionRecord::decode(record) {
                        if move_record.house_id == source && u64::try_from(move_record.source_id).ok() == Some(actor)
                            && matches!(move_record.order, MegaMissionOrder::Move { .. })
                        {
                            receipt.push((sim.session().binary_frame(), applied));
                        }
                    }
                };
                let out = scene.sim.advance_app_frame(&[], &scene.rules, 67, TickLane::Ordinary,
                    &mut FrameEffects::empty().with_command_applied(&mut observe)).unwrap();
                assert!(out.tick.frame_committed && out.network_failure.is_none(), "frame {step}");
            }
            assert_eq!(a.sim.state_hash(), b.sim.state_hash(), "frame {step}");
            assert_eq!(receipts[0], receipts[1], "native receiver results at frame {step}");
            assert!(receipts[0].len() <= 1, "native Move executed more than once");
            assert!(receipts[0].iter().all(|&(_, applied)| applied), "native Move refused");
            let pos = xy(&a);
            assert_eq!(pos, xy(&b), "physical XY at frame {step}");
            if pos != start_xy && first_motion.is_none() { first_motion = Some(step); }
            let e = a.sim.entities().get(actor).unwrap();
            if (e.position.rx(), e.position.ry()) != start_cell && first_crossing.is_none() {
                first_crossing = Some(step);
            }
            if step == 32 {
                eprintln!("proxy move at 32: start_xy={start_xy:?} xy={pos:?} cell=({},{}) receipts={:?} nav={:?}",
                    e.position.rx(), e.position.ry(), receipts[0], e.navigation.nav_com());
            }
            // Always run the original 32 frames; extend only if needed.
            if step >= 32 && first_crossing.is_some() { break; }
        }
        let end_xy = xy(&a);
        let e = a.sim.entities().get(actor).unwrap();
        eprintln!("proxy move result: receipts={:?} first_motion={first_motion:?} first_crossing={first_crossing:?} start_xy={start_xy:?} end_xy={end_xy:?} cell=({},{}) nav={:?}",
            receipts[0], e.position.rx(), e.position.ry(), e.navigation.nav_com());
        assert_eq!(receipts[0].len(), 1, "native receiver must apply exactly one Move");
        assert!(first_motion.is_some(), "native Move must produce physical lepton motion");
        assert!(first_crossing.is_some(), "native Move must cross a cell within {FRAME_LIMIT} frames");
        assert!(end_xy[0] > start_xy[0], "native Move must progress toward the east target");
        assert_ne!((e.position.rx(), e.position.ry()), start_cell, "native move must leave its starting cell");
    }

    #[test]
    fn sky02_v_fixed_target_goal_reached_after_move() {
        use crate::sim::command::{CommandRecord, MegaMissionRecord, MegaMissionOrder};
        use crate::sim::movement::ground_pose::position_world_xy;
        use crate::sim::world::{FrameEffects, TickLane};

        let mut scene = local_scene(false);
        let actor = scene.hidden_enemy;
        let xy = |scene: &Arena| position_world_xy(&scene.sim.entities().get(actor)
            .expect("move actor remains alive").position);
        let start_xy = xy(&scene);
        let target = crate::sim::movement::target_cell_coord(12, 10, None);
        let target_xy = [target.x, target.y];
        let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
        let frame = scene.sim.session().binary_frame();
        pilot.stage(pilot.generation(), frame, movement(actor)).unwrap();
        let mut results = pilot.flush(&mut scene.sim, &scene.rules);
        assert_eq!(results.len(), 1);
        let Admission::Queued(record) = results.remove(0).admission else {
            panic!("expected native OutList admission");
        };
        let mut observed = None;
        let mut first_motion = None;
        let mut reached_at = None;
        const LIMIT: u32 = 512;
        for step in 1..=LIMIT {
            let mut observer = |sim: &Simulation, candidate: &CommandRecord, applied: bool| {
                if candidate.house_id() == record.house_id() && candidate.opcode() == record.opcode()
                    && candidate.payload() == record.payload()
                    && MegaMissionRecord::decode(candidate).is_some_and(|m| {
                        m.house_id == record.house_id()
                            && u64::try_from(m.source_id).ok() == Some(actor)
                            && matches!(m.order, MegaMissionOrder::Move { .. })
                    })
                {
                    observed = Some((sim.session().binary_frame(), applied));
                }
            };
            let out = scene.sim.advance_app_frame(&[], &scene.rules, 67, TickLane::Ordinary,
                &mut FrameEffects::empty().with_command_applied(&mut observer)).unwrap();
            assert!(out.tick.frame_committed && out.network_failure.is_none(), "frame {step}");
            let now = xy(&scene);
            if now != start_xy && first_motion.is_none() { first_motion = Some(step); }
            let e = scene.sim.entities().get(actor).unwrap();
            if observed.is_some() && e.navigation.nav_com().is_none() {
                reached_at = Some(step);
                break;
            }
        }
        let e = scene.sim.entities().get(actor).unwrap();
        let final_xy = xy(&scene);
        eprintln!("SKY-02-V goal trace: start_xy={start_xy:?} target_xy={target_xy:?} final_xy={final_xy:?} target_cell=({},{}) final_cell=({},{}) observed={observed:?} first_motion={first_motion:?} reached_at={reached_at:?} nav={:?}",
            e.position.rx(), e.position.ry(), final_xy[0] / 256, final_xy[1] / 256,
            e.navigation.nav_com());
        assert!(first_motion.is_some(), "native Move must produce physical motion");
        assert!(matches!(observed, Some((_, true))), "native receiver must report Applied");
        assert!(reached_at.is_some(), "fixed target must actually be reached after Applied; final_xy={final_xy:?} final_cell=({},{}) nav={:?}",
            e.position.rx(), e.position.ry(), e.navigation.nav_com());
        assert_eq!(final_xy, target_xy, "final position must be the fixed target");
        assert_eq!(e.navigation.nav_com(), None, "native destination must clear on arrival");
    }

    #[test]
    fn sky02_v_revoke_after_admission_preserves_inflight_and_blocks_new() {
        use crate::sim::movement::ground_pose::position_world_xy;
        use crate::sim::world::{FrameEffects, TickLane};

        let mut scene = local_scene(false);
        let actor = scene.hidden_enemy;
        let xy = |scene: &Arena| position_world_xy(&scene.sim.entities().get(actor)
            .expect("move actor remains alive").position);
        let target = crate::sim::movement::target_cell_coord(12, 10, None);
        let target_xy = [target.x, target.y];
        let mut pilot = enabled(&scene, Permissions::FORCES, ForceScope::AllOwned);
        let frame = scene.sim.session().binary_frame();
        let ticket = pilot.stage(pilot.generation(), frame, movement(actor)).unwrap();
        let mut results = pilot.flush(&mut scene.sim, &scene.rules);
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].ticket, ticket);
        assert!(matches!(results.remove(0).admission, Admission::Queued(_)));
        assert_eq!(scene.sim.pending_local_command_count(), 1);
        pilot.revoke();
        assert_eq!(scene.sim.pending_local_command_count(), 1,
            "revocation must not retract an already admitted native command");
        assert_eq!(pilot.stage(pilot.generation(), frame, movement(actor)), Err(Refusal::Policy));
        let mut reached_at = None;
        for step in 1..=512 {
            let out = scene.sim.advance_app_frame(&[], &scene.rules, 67, TickLane::Ordinary,
                &mut FrameEffects::empty()).unwrap();
            assert!(out.tick.frame_committed && out.network_failure.is_none(), "frame {step}");
            let e = scene.sim.entities().get(actor).unwrap();
            if xy(&scene) == target_xy && e.navigation.nav_com().is_none() {
                reached_at = Some(step);
                break;
            }
        }
        let e = scene.sim.entities().get(actor).unwrap();
        let end = xy(&scene);
        eprintln!("SKY-02-V revoke trace: start=[2688, 2688] target={target_xy:?} final={end:?} final_cell=({},{}) reached_at={reached_at:?} nav={:?} pending={}",
            e.position.rx(), e.position.ry(), e.navigation.nav_com(), scene.sim.pending_local_command_count());
        assert!(reached_at.is_some(), "an admitted in-flight Move must remain effective after revocation");
        assert_eq!(end, target_xy, "revocation must not fabricate rollback of admitted movement");
        assert_eq!(e.navigation.nav_com(), None, "native destination must clear on arrival");
        assert_eq!(scene.sim.pending_local_command_count(), 0);
        assert_eq!(pilot.stage(pilot.generation(), frame, movement(actor)), Err(Refusal::Policy));
    }

    #[test]
    fn player_proxy_four_domains_are_independent_and_queue_is_bounded() {
        let mut scene = local_scene(false);
        let frame = scene.sim.session().binary_frame();
        let ty = scene.sim.interner().get("MTNK").unwrap();
        let mut pilot = enabled(&scene, Permissions::ALL, ForceScope::AllOwned);
        let commands = [
            (Permissions::PRODUCTION, Command::QueueProduction { type_id: ty }),
            (Permissions::PLACEMENT, Command::PlaceReadyBuilding { type_id: ty, rx: 6, ry: 6 }),
            (Permissions::FORCES, movement(scene.hidden_enemy)),
            (Permissions::ABILITIES, Command::LaunchSuperWeapon { sw_type_id: ty, target_rx: 6, target_ry: 6 }),
        ];
        // Only stage: the fixture deliberately has no factory or superweapon.
        // Native validation is a separate owner-side admission step.
        for (permission, _) in &commands {
            pilot.enable(*permission).unwrap();
            for (candidate, command) in &commands {
                let result = pilot.stage(pilot.generation(), frame, command.clone());
                assert_eq!(result.is_ok(), candidate == permission);
                if candidate != permission { assert_eq!(result, Err(Refusal::NotDelegated)); }
            }
            pilot.autoplay(false).unwrap();
            assert!(matches!(&pilot.flush(&mut scene.sim, &scene.rules)[0].admission, Admission::Refused(Refusal::StaleGrant)));
        }
        pilot.enable(Permissions::FORCES).unwrap();
        for _ in 0..64 {
            pilot.stage(pilot.generation(), frame, movement(scene.hidden_enemy)).unwrap();
        }
        assert_eq!(pilot.stage(pilot.generation(), frame, movement(scene.hidden_enemy)), Err(Refusal::Capacity));
        pilot.autoplay(false).unwrap();
        let results = pilot.flush(&mut scene.sim, &scene.rules);
        assert_eq!(results.len(), 64);
        assert!(results.iter().all(|r| matches!(&r.admission, Admission::Refused(Refusal::StaleGrant))));
        assert_eq!(scene.sim.pending_local_command_count(), 0);
    }

    #[test]
    fn player_proxy_revoked_native_network_source_cannot_admit_proposals() {
        let mut scene = local_scene(true);
        let mut pilot = Copilot::new(&scene.sim, Policy::RoomApprovedPlayer).unwrap();
        pilot.configure(Grant { allowed: Permissions::FORCES, forces: ForceScope::AllOwned, exclude_selected: true }).unwrap();
        pilot.autoplay(true).unwrap();
        pilot.stage(pilot.generation(), scene.sim.session().binary_frame(), movement(scene.hidden_enemy)).unwrap();
        // A new roster no longer admits this process's local source.
        scene.sim.session_mut_for_test().install_network_command_timing(0, std::num::NonZeroU8::new(1).unwrap(), [0]);
        let results = pilot.flush(&mut scene.sim, &scene.rules);
        assert!(matches!(&results[0].admission, Admission::Refused(Refusal::Authority)));
        assert_eq!(scene.sim.pending_local_command_count(), 0);
    }

    #[cfg(any(target_os = "linux", target_os = "windows", target_os = "macos"))]
    fn intent_mover(count:u32,refused_first:bool)->Vec<u8> {
        let refused_first=u32::from(refused_first);
        wat::parse_str(format!(r#"(module
          (import "vera:sim@1.0" "frame" (func $frame (result i32)))
          (import "vera:copilot@1.0" "copilot_intents" (func $intent (param i32 i32 i32) (result i32)))
          (import "vera:copilot@1.0" "async_submit" (func $submit (param i32 i32 i32) (result i32)))
          (import "vera:copilot@1.0" "async_receipt" (func $receipt (param i64 i32 i32) (result i32)))
          (memory (export "memory") 1)
          (global $ticket (mut i64) (i64.const 0))
          (global $done (mut i32) (i32.const 0))
          (func (export "on_frame") (local $expected i64)
            (if (i32.ge_u (global.get $done) (i32.const {count})) (then (return)))
            (if (i64.eqz (global.get $ticket))
              (then
                (if (call $intent (i32.const 1024) (i32.const 36000) (i32.const 0)) (then unreachable))
                (if (i32.ne (i32.load (i32.const 1024)) (i32.const 1)) (then unreachable))
                (if (i32.ne (i32.load (i32.const 1028)) (call $frame)) (then unreachable))
                (if (i64.eqz (i64.load (i32.const 1032))) (then unreachable))
                (if (i32.ne (i32.load (i32.const 1040)) (i32.const 4)) (then (return)))
                (if (i32.ne (i32.load (i32.const 1044)) (i32.const 1)) (then (return)))
                (if (i32.ne (i32.load (i32.const 1048)) (i32.const 1)) (then (return)))
                (if (i32.ne (i32.load (i32.const 0)) (i32.const 72)) (then unreachable))
                (if (i32.ne (i32.load (i32.const 1064)) (i32.const 3)) (then unreachable))
                (if (i32.ne (i32.load (i32.const 1072)) (i32.const 2)) (then (return)))
                (i32.store (i32.const 256) (i32.const 0))
                (i32.store (i32.const 260) (i32.const 1))
                (i64.store (i32.const 264) (i64.load (i32.const 1080)))
                (i64.store (i32.const 272) (i64.const 0))
                (i64.store (i32.const 280) (i64.load (i32.const 1088)))
                (if (call $submit (i32.const 256) (i32.const 32) (i32.const 8)) (then unreachable))
                (if (i64.gt_s (i64.load (i32.const 8)) (i64.const 0))
                  (then (global.set $ticket (i64.load (i32.const 8))))))
              (else
                (if (call $receipt (global.get $ticket) (i32.const 0) (i32.const 16)) (then unreachable))
                (if (i64.ge_s (i64.load (i32.const 16)) (i64.const 4))
                  (then
                    (local.set $expected (i64.const 4))
                    (if (i32.lt_u (global.get $done) (i32.const {refused_first}))
                      (then (local.set $expected (i64.const 5))))
                    (if (i64.ne (i64.load (i32.const 16)) (local.get $expected)) (then unreachable))
                    (if (call $receipt (global.get $ticket) (i32.const 1) (i32.const 24)) (then unreachable))
                    (if (i64.eq (i64.load (i32.const 24)) (local.get $expected))
                      (then
                        (global.set $done (i32.add (global.get $done) (i32.const 1)))
                        (global.set $ticket (i64.const 0))))))))))"#)).unwrap()
    }

    mod worker_integration {
        use super::*;
        use crate::sim::ext_modules::offline_async::{Config, WorkerPhase, player_worker::PlayerWorker};
        use crate::sim::world::{FrameEffects, TickLane};
        use std::time::{Duration, Instant};

        fn config() -> Config { Config { snapshot_interval: 1, max_observation_lag: 600, mailbox_capacity: 8 } }
        fn mover(_scene: &Arena, actor: u64, result: i64) -> Vec<u8> {
            super::super::offline_async_tests::mover(actor, 1, cell_ref(12, 10), result)
        }
        fn step(scene: &mut Arena, worker: &mut PlayerWorker, selected: std::collections::BTreeSet<u64>, manual: bool) {
            worker.before_frame(&mut scene.sim, &scene.rules, selected, manual).unwrap();
            let mut observer = |sim: &Simulation, record: &crate::sim::command::CommandRecord, applied| {
                worker.observe_native(sim, record, applied);
            };
            let result = scene.sim.advance_app_frame(&[], &scene.rules, 67, TickLane::Ordinary,
                &mut FrameEffects::empty().with_command_applied(&mut observer)).unwrap();
            assert!(result.tick.frame_committed && result.network_failure.is_none());
            worker.finish_frame(result.tick.frame_committed);
        }
        fn wait(mut ready: impl FnMut() -> bool) {
            let end = Instant::now() + Duration::from_secs(5);
            while !ready() { assert!(Instant::now() < end); std::thread::sleep(Duration::from_millis(2)); }
        }
        fn drive(scene: &mut Arena, worker: &mut PlayerWorker, selected: std::collections::BTreeSet<u64>) {
            let end = Instant::now() + Duration::from_secs(5);
            while worker.diagnostics().acknowledged == 0 {
                assert!(Instant::now() < end, "Copilot diagnostics: {:?}", worker.diagnostics());
                step(scene, worker, selected.clone(), false);
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        #[test]
        fn player_worker_real_guest_applied_and_acknowledged() {
            let mut scene = local_scene(false);
            let actor = scene.hidden_enemy;
            let bytes = mover(&scene, actor, 4);
            let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
            let start = crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
            drive(&mut scene, &mut worker, Default::default());
            let d = worker.diagnostics();
            eprintln!("copilot actual receiver: {d:?}");
            assert_eq!((d.submitted, d.admitted, d.applied, d.acknowledged, d.indeterminate), (1,1,1,1,0));
            for _ in 0..256 {
                if crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position)[0] > start[0] { break; }
                step(&mut scene, &mut worker, Default::default(), false);
            }
            let end = crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
            eprintln!("copilot actual physical movement: {start:?} -> {end:?}");
            assert!(end[0] > start[0], "real guest Move must cause physical progress");
        }

        #[test]
        fn sky02_v_worker_fixed_target_goal_reached_after_move() {
            let mut scene = local_scene(false);
            let actor = scene.hidden_enemy;
            let bytes = mover(&scene, actor, 4);
            let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
            let xy = |scene: &Arena| crate::sim::movement::ground_pose::position_world_xy(
                &scene.sim.entities().get(actor).unwrap().position);
            let start = xy(&scene);
            drive(&mut scene, &mut worker, Default::default());
            let d = worker.diagnostics();
            let at_ack = xy(&scene);
            let target = crate::sim::movement::target_cell_coord(12, 10, None);
            let target_xy = [target.x, target.y];
            let mut reached_at = None;
            for step_no in 1..=256 {
                let e = scene.sim.entities().get(actor).unwrap();
                if xy(&scene) == target_xy && e.navigation.nav_com().is_none() {
                    reached_at = Some(step_no);
                    break;
                }
                step(&mut scene, &mut worker, Default::default(), false);
            }
            let e = scene.sim.entities().get(actor).unwrap();
            let end = xy(&scene);
            eprintln!("SKY-02-V worker goal trace: start={start:?} at_ack={at_ack:?} target={target_xy:?} final={end:?} final_cell=({},{}) reached_after_ack={reached_at:?} nav={:?} diagnostics={d:?}",
                e.position.rx(), e.position.ry(), e.navigation.nav_com());
            assert_eq!((d.submitted, d.admitted, d.applied, d.acknowledged, d.indeterminate), (1, 1, 1, 1, 0));
            assert_ne!(at_ack, target_xy, "Applied/ACK must not be treated as arrival");
            assert!(reached_at.is_some(), "worker-issued Move must reach the fixed target");
            assert_eq!(end, target_xy, "final position must be the fixed target");
            assert_eq!(e.navigation.nav_com(), None, "native destination must clear on arrival");
        }
        #[test]
        fn player_worker_foreign_actor_receives_refusal() {
            let mut scene = local_scene(false);
            let bytes = mover(&scene, scene.own, 5);
            let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
            drive(&mut scene, &mut worker, Default::default());
            let d = worker.diagnostics();
            eprintln!("copilot foreign refusal: {d:?}");
            assert_eq!((d.admitted,d.applied,d.refused,d.acknowledged),(0,0,1,1));
        }
        #[test]
        fn player_worker_manual_barrier_refuses_old_snapshot_after_release() {
            let mut scene = local_scene(false);
            let actor = scene.hidden_enemy;
            let bytes = mover(&scene, actor, 5);
            let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
            worker.pause_for_test(true);
            let deadline = Instant::now() + Duration::from_secs(5);
            while worker.diagnostics().phase != WorkerPhase::Thinking {
                assert!(Instant::now() < deadline, "Copilot did not consume snapshot: {:?}", worker.diagnostics());
                step(&mut scene, &mut worker, Default::default(), false);
                std::thread::sleep(Duration::from_millis(2));
            }
            let before = scene.sim.session().binary_frame();
            // Native manual Stop really enters OutList while Guest is thinking.
            let owner = scene.sim.houses().order()[1];
            let record = scene.sim.encode_stop_record(owner, actor).unwrap();
            let tick = scene.sim.session().tick();
            assert!(scene.sim.issue_local_command(CommandEnvelope::synchronized(record, tick)));
            step(&mut scene, &mut worker, [actor].into_iter().collect(), false);
            step(&mut scene, &mut worker, Default::default(), false);
            assert_eq!(scene.sim.session().binary_frame(), before + 2);
            worker.pause_for_test(false);
            drive(&mut scene, &mut worker, Default::default());
            let d = worker.diagnostics();
            eprintln!("copilot manual barrier: {d:?}");
            assert_eq!((d.admitted,d.applied,d.refused,d.acknowledged),(0,0,1,1));
            assert!(d.manual_barriers >= 2);
        }
        #[test]
        fn player_worker_manual_stop_holds_actor_on_fresh_observation() {
            let mut scene = local_scene(false);
            let actor = scene.hidden_enemy;
            let bytes = mover(&scene, actor, 5);
            let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
            let owner = scene.sim.houses().order()[1];
            let record = scene.sim.encode_stop_record(owner, actor).unwrap();
            let tick = scene.sim.session().tick();
            assert!(scene.sim.issue_local_command(CommandEnvelope::synchronized(record, tick)));
            step(&mut scene, &mut worker, Default::default(), false);
            assert_eq!(worker.diagnostics().published, 0, "manual event wins the frame");
            drive(&mut scene, &mut worker, Default::default());
            let d = worker.diagnostics();
            eprintln!("copilot persistent manual hold: {d:?}");
            assert_eq!((d.admitted, d.applied, d.refused, d.acknowledged), (0, 0, 1, 1));
        }
        #[test]
        fn player_worker_beacon_guest_reads_intents_and_moves() {
            use crate::sim::ext_modules::player_proxy::{Beacon,BeaconKind,BeaconTarget};
            let mut scene=local_scene(false);
            let actor=scene.hidden_enemy;
            let bytes=intent_mover(1,false);
            let mut worker=PlayerWorker::start(&scene.sim,&bytes,Permissions::FORCES,config()).unwrap();
            worker.delegate(&scene.sim,ForceScope::Only([actor].into_iter().collect()),Permissions::FORCES).unwrap();
            assert!(worker.delegate(&scene.sim,ForceScope::AllOwned,Permissions::PRODUCTION).is_err());
            assert!(worker.delegate(&scene.sim,ForceScope::Only([scene.own].into_iter().collect()),Permissions::FORCES).is_err());
            let initial=crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
            for _ in 0..5 { step(&mut scene,&mut worker,Default::default(),false); }
            assert_eq!(worker.diagnostics().submitted,0,"Guest cannot choose a target before intent exists");
            let id=worker.create_beacon(&scene.sim,&scene.rules,Beacon{kind:BeaconKind::AssistProtect,
                target:BeaconTarget::Cell(12,10),priority:75}).unwrap();
            drive(&mut scene,&mut worker,Default::default());
            let d=worker.diagnostics();
            assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged),(1,1,1,0,1));
            for _ in 0..256 {
                if crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position)[0]>initial[0] {break;}
                step(&mut scene,&mut worker,Default::default(),false);
            }
            let final_xy=crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
            assert!(final_xy[0]>initial[0]);
            worker.cancel_beacon(&scene.sim,id).unwrap();
            assert!(worker.beacon_views(&scene.sim,&scene.rules).unwrap().is_empty());
            eprintln!("I6 real beacon Guest: {d:?}; physical {initial:?} -> {final_xy:?}; intent canceled");
        }

        #[test]
        fn player_worker_stale_grant_refused_then_regrant_uses_updated_beacon() {
            use crate::sim::ext_modules::player_proxy::{Beacon,BeaconKind,BeaconTarget};
            let mut scene=local_scene(false);
            let actor=scene.hidden_enemy;
            let bytes=intent_mover(2,true);
            let mut worker=PlayerWorker::start(&scene.sim,&bytes,Permissions::FORCES,config()).unwrap();
            let scope=ForceScope::Only([actor].into_iter().collect());
            worker.delegate(&scene.sim,scope.clone(),Permissions::FORCES).unwrap();
            let mut beacon=Beacon{kind:BeaconKind::AssistProtect,target:BeaconTarget::Cell(8,10),priority:25};
            let id=worker.create_beacon(&scene.sim,&scene.rules,beacon).unwrap();
            worker.pause_for_test(true);
            let deadline=Instant::now()+Duration::from_secs(5);
            while worker.diagnostics().phase!=WorkerPhase::Thinking {
                assert!(Instant::now()<deadline);
                step(&mut scene,&mut worker,Default::default(),false);
                std::thread::sleep(Duration::from_millis(2));
            }
            let observed=worker.diagnostics().grant_generation;
            let start=crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
            worker.pause_delegation(&scene.sim).unwrap();
            beacon.target=BeaconTarget::Cell(12,10);beacon.priority=75;
            worker.update_beacon(&scene.sim,&scene.rules,id,beacon).unwrap();
            worker.delegate(&scene.sim,scope,Permissions::FORCES).unwrap();
            assert!(worker.diagnostics().grant_generation>observed);
            worker.pause_for_test(false);
            let deadline=Instant::now()+Duration::from_secs(5);
            while worker.diagnostics().acknowledged<2 {
                assert!(Instant::now()<deadline,"I6 diagnostics: {:?}",worker.diagnostics());
                step(&mut scene,&mut worker,Default::default(),false);
                std::thread::sleep(Duration::from_millis(2));
            }
            let d=worker.diagnostics();
            assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged,d.stale_grant_refused),(2,1,1,1,2,1));
            for _ in 0..256 {
                if crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position)[0]>start[0] {break;}
                step(&mut scene,&mut worker,Default::default(),false);
            }
            let end=crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(actor).unwrap().position);
            assert!(end[0]>start[0],"updated eastward beacon, never the old westward proposal");
            eprintln!("I6 stale grant refused: observed={observed} current={} {d:?}; physical {start:?} -> {end:?}",d.grant_generation);
        }

        #[test]
        fn player_worker_network_rejected_and_stop_does_not_join() {
            let mut scene = local_scene(false);
            let bytes = mover(&scene, scene.hidden_enemy, 4);
            let mut worker = PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).unwrap();
            worker.pause_for_test(true);
            let deadline = Instant::now() + Duration::from_secs(5);
            while worker.diagnostics().phase != WorkerPhase::Thinking {
                assert!(Instant::now() < deadline, "Copilot did not consume snapshot: {:?}", worker.diagnostics());
                step(&mut scene, &mut worker, Default::default(), false);
                std::thread::sleep(Duration::from_millis(2));
            }
            scene.sim.install_session_mode(ScenarioGameMode::Lan);
            assert!(worker.before_frame(&mut scene.sim, &scene.rules, Default::default(), false).is_err());
            let retired = worker.stop();
            wait(|| retired.finished());
            assert!(PlayerWorker::start(&scene.sim, &bytes, Permissions::FORCES, config()).is_err());
            assert_eq!(scene.sim.pending_local_command_count(), 0);
        }
    }

    mod external_bridge_integration {
        use super::*;
        use crate::sim::ext_modules::offline_async::{Config,WorkerPhase,player_worker::PlayerWorker};
        use crate::sim::ext_modules::player_proxy::{Beacon,BeaconKind,BeaconTarget};
        use crate::sim::world::{FrameEffects,TickLane};
        use std::{path::{Path,PathBuf},process::Command as ChildCommand,time::{Duration,Instant},
            sync::atomic::{AtomicU64,Ordering}};

        static TEMP_SERIAL:AtomicU64=AtomicU64::new(0);
        struct Scratch(PathBuf);
        impl Scratch {
            fn new()->Self {
                loop {
                    let p=std::env::temp_dir().join(format!("vera-r25-{}-{}",std::process::id(),
                        TEMP_SERIAL.fetch_add(1,Ordering::Relaxed)));
                    match std::fs::create_dir(&p) {
                        Ok(())=>return Self(p),
                        Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>continue,
                        Err(e)=>panic!("bridge test scratch: {e}"),
                    }
                }
            }
        }
        impl Drop for Scratch {fn drop(&mut self){let _=std::fs::remove_dir_all(&self.0);}}

        fn child(mode:&str,dir:&Path)->ChildCommand {
            let python=std::env::var_os("VERA20K_BRIDGE_TEST_PYTHON").unwrap_or_else(||
                if cfg!(windows) {"python".into()} else {"python3".into()});
            let script=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools/r25_external_probe.py");
            assert!(script.is_file(),"missing real external process probe: {script:?}");
            let mut command=ChildCommand::new(python);
            command.arg("-u").arg(script).args(["--mode",mode,"--directory"]).arg(dir);
            command
        }
        fn config()->Config{Config{snapshot_interval:1,max_observation_lag:600,mailbox_capacity:1}}
        fn step(scene:&mut Arena,worker:&mut PlayerWorker) {
            worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
            let mut observer=|sim:&Simulation,record:&crate::sim::command::CommandRecord,applied|
                worker.observe_native(sim,record,applied);
            let result=scene.sim.advance_app_frame(&[],&scene.rules,67,TickLane::Ordinary,
                &mut FrameEffects::empty().with_command_applied(&mut observer)).unwrap();
            assert!(result.tick.frame_committed && result.network_failure.is_none());
            worker.finish_frame(result.tick.frame_committed);
        }
        fn wait(mut ready:impl FnMut()->bool) {
            let deadline=Instant::now()+Duration::from_secs(15);
            while !ready(){assert!(Instant::now()<deadline,"bridge child/test timeout");std::thread::sleep(Duration::from_millis(3));}
        }
        fn marker(dir:&Path,name:&str)->String {
            let p=dir.join(name);
            wait(||p.is_file());
            std::fs::read_to_string(p).unwrap()
        }
        fn grant(scene:&Arena,worker:&mut PlayerWorker,x:u16)->u64 {
            worker.delegate(&scene.sim,ForceScope::Only([scene.hidden_enemy].into_iter().collect()),Permissions::FORCES).unwrap();
            worker.create_beacon(&scene.sim,&scene.rules,Beacon{kind:BeaconKind::AssistProtect,
                target:BeaconTarget::Cell(x,10),priority:75}).unwrap()
        }
        fn xy(scene:&Arena)->[i32;2] {
            crate::sim::movement::ground_pose::position_world_xy(&scene.sim.entities().get(scene.hidden_enemy).unwrap().position)
        }
        fn drive_done(scene:&mut Arena,worker:&mut PlayerWorker,dir:&Path){
            let deadline=Instant::now()+Duration::from_secs(15);
            while !dir.join("done").exists(){
                assert!(Instant::now()<deadline,"bridge diagnostics: {:?}",worker.diagnostics());
                step(scene,worker);
                std::thread::sleep(Duration::from_millis(4));
            }
        }

        #[test]
        fn external_bridge_real_process_observes_and_receives_native_move() {
            let dir=Scratch::new();
            let mut scene=local_scene(false);
            *scene.sim.fog_mut_for_test()=FogState::new(32,32);
            let mut program=child("positive",&dir.0);
            program.arg("--hidden").arg(scene.own.to_string());
            let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
            grant(&scene,&mut worker,12);
            assert!(worker.delegate(&scene.sim,ForceScope::AllOwned,Permissions::PRODUCTION).is_err());
            let start=xy(&scene);
            // Publish exactly the legal pre-tick view. Wait for the independent
            // child to prove duplicate/conflict/backpressure BEFORE admission.
            worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
            let submitted=marker(&dir.0,"submitted");
            assert!(submitted.contains("hidden_absent=1"));
            assert_eq!(worker.diagnostics().submitted,1);
            assert_eq!(worker.diagnostics().admitted,0);
            assert_eq!(xy(&scene),start);
            drive_done(&mut scene,&mut worker,&dir.0);
            let d=worker.diagnostics();
            assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged,d.indeterminate),(2,1,1,1,2,0));
            for _ in 0..256 {if xy(&scene)[0]>start[0]{break;}step(&mut scene,&mut worker);}
            let end=xy(&scene);assert!(end[0]>start[0]);
            let done=marker(&dir.0,"done");
            assert!(done.contains("ticket0=Applied ticket1=Refused"));
            eprintln!("R25 external actual receiver: {done}; {d:?}; physical {start:?} -> {end:?}");
            let retired=worker.stop();wait(||retired.finished());
        }

        #[test]
        fn external_bridge_stale_observation_refused_then_fresh_move() {
            let dir=Scratch::new();
            let mut scene=local_scene(false);
            let mut worker=PlayerWorker::start_external(&scene.sim,child("stale",&dir.0),config(),Duration::from_secs(30)).unwrap();
            let id=grant(&scene,&mut worker,8);
            worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
            let old:u64=marker(&dir.0,"observed").parse().unwrap();
            let start=xy(&scene);
            worker.pause_delegation(&scene.sim).unwrap();
            worker.update_beacon(&scene.sim,&scene.rules,id,Beacon{kind:BeaconKind::AssistProtect,
                target:BeaconTarget::Cell(12,10),priority:100}).unwrap();
            worker.delegate(&scene.sim,ForceScope::Only([scene.hidden_enemy].into_iter().collect()),Permissions::FORCES).unwrap();
            step(&mut scene,&mut worker);
            assert!(worker.diagnostics().grant_generation>old);
            std::fs::write(dir.0.join("release"),b"1").unwrap();
            drive_done(&mut scene,&mut worker,&dir.0);
            let d=worker.diagnostics();
            assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged,d.stale_grant_refused),(2,1,1,1,2,1));
            for _ in 0..256 {if xy(&scene)[0]>start[0]{break;}step(&mut scene,&mut worker);}
            let end=xy(&scene);assert!(end[0]>start[0]);
            eprintln!("R25 external stale grant: {}; {d:?}; physical {start:?} -> {end:?}",marker(&dir.0,"done"));
            let retired=worker.stop();wait(||retired.finished());
        }

        #[test]
        fn external_bridge_timeout_disconnect_and_fresh_session_fail_closed() {
            let dir=Scratch::new();
            let mut scene=local_scene(false);
            let network=local_scene(true);
            assert!(PlayerWorker::start_external(&network.sim,child("idle",&dir.0),config(),Duration::from_secs(3)).is_err());
            assert!(!dir.0.join("idle").exists());
            let mut worker=PlayerWorker::start_external(&scene.sim,child("idle",&dir.0),config(),Duration::from_secs(3)).unwrap();
            let old:u64=marker(&dir.0,"idle").parse().unwrap();
            let frame=scene.sim.session().binary_frame();
            for _ in 0..10 {step(&mut scene,&mut worker);}
            assert_eq!(scene.sim.session().binary_frame(),frame+10);
            assert_eq!(worker.diagnostics().submitted,0);
            wait(||matches!(worker.diagnostics().phase,WorkerPhase::Faulted|WorkerPhase::Stopped));
            assert!(worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).is_err());
            let retired=worker.stop();wait(||retired.finished());
            let mut program=child("disconnect",&dir.0);
            program.arg("--old-session").arg(old.to_string());
            let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
            let new:u64=marker(&dir.0,"disconnected").parse().unwrap();
            assert_ne!(old,new);
            wait(||matches!(worker.diagnostics().phase,WorkerPhase::Faulted|WorkerPhase::Stopped));
            assert!(worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).is_err());
            let retired=worker.stop();wait(||retired.finished());
            // Malformed oversized line is a bounded fail-closed input.
            let worker=PlayerWorker::start_external(&scene.sim,child("oversize",&dir.0),config(),Duration::from_secs(30)).unwrap();
            marker(&dir.0,"oversize");
            wait(||matches!(worker.diagnostics().phase,WorkerPhase::Faulted|WorkerPhase::Stopped));
            let retired=worker.stop();wait(||retired.finished());
            assert_eq!(scene.sim.pending_local_command_count(),0);
            eprintln!("R25 external lifecycle: idle child retired, 10 committed frames while child idle, old session {old} rejected by {new}, EOF/oversize retired, LAN denied");
        }

        fn python_script(name:&str)->ChildCommand {
            let python=std::env::var_os("VERA20K_BRIDGE_TEST_PYTHON").unwrap_or_else(||
                if cfg!(windows) {"python".into()} else {"python3".into()});
            let script=Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools").join(name);
            assert!(script.is_file(),"missing R26 script: {script:?}");
            let mut command=ChildCommand::new(python);
            command.arg("-u").arg(script);
            command
        }
        struct ModelService(std::process::Child);
        impl Drop for ModelService {fn drop(&mut self){let _=self.0.kill();let _=self.0.wait();}}
        fn model_child(dir:&Path,mode:&str,hidden:u64,attempts:u32,timeout:&str)->(ModelService,ChildCommand) {
            let mut service=python_script("r26_test_model_service.py");
            service.args(["--directory"]).arg(dir).args(["--mode",mode,"--hidden"]).arg(hidden.to_string())
                .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
            let service=ModelService(service.spawn().unwrap());
            let port:u16=marker(dir,"port").parse().unwrap();
            let mut adapter=python_script("r26_llm_adapter.py");
            adapter.args(["--directory"]).arg(dir).arg("--attempts").arg(attempts.to_string())
                .env("VERA20K_LLM_ENDPOINT",format!("http://127.0.0.1:{port}/decision"))
                .env("VERA20K_LLM_MODEL","deterministic-local-test")
                .env("VERA20K_LLM_TOKEN","local-test-only")
                .env("VERA20K_LLM_TIMEOUT",timeout).env("VERA20K_LLM_INTERVAL","0.1")
                .env_remove("VERA20K_LLM_ALLOW_REMOTE");
            (service,adapter)
        }
        fn wait_with_frames(scene:&mut Arena,worker:&mut PlayerWorker,dir:&Path,name:&str) {
            let deadline=Instant::now()+Duration::from_secs(15);
            while !dir.join(name).exists() {
                assert!(!dir.join("service-error").exists(),"model service rejected context");
                assert!(Instant::now()<deadline,"R26 wait {name}: {:?}",worker.diagnostics());
                *scene.sim.fog_mut_for_test()=FogState::new(32,32);
                step(scene,worker);
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        #[test]
        fn llm_bridge_real_http_model_native_receipts_and_history() {
            let dir=Scratch::new();let mut scene=local_scene(false);
            *scene.sim.fog_mut_for_test()=FogState::new(32,32);
            let (_service,program)=model_child(&dir.0,"positive",scene.own,2,"8");
            let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
            grant(&scene,&mut worker,12);
            let initial=xy(&scene);
            wait_with_frames(&mut scene,&mut worker,&dir.0,"done");
            let d=worker.diagnostics();
            assert_eq!((d.submitted,d.admitted,d.applied,d.acknowledged,d.refused,d.indeterminate),(2,2,2,2,0,0));
            let req1=marker(&dir.0,"request-1");let req2=marker(&dir.0,"request-2");
            let first:serde_json::Value=serde_json::from_str(&req1).unwrap();
            let second:serde_json::Value=serde_json::from_str(&req2).unwrap();
            assert_eq!(first["pid"],second["pid"]);
            assert_ne!(first["pid"].as_u64(),Some(u64::from(std::process::id())));
            assert_eq!(second["receipts"][0]["status"].as_i64(),Some(4));
            assert_eq!(second["hidden_absent"].as_bool(),Some(true));
            let decision:serde_json::Value=serde_json::from_str(&marker(&dir.0,"decision-2")).unwrap();
            assert_eq!(decision["target"],serde_json::json!([13,10]));
            assert_eq!(decision["status"].as_i64(),Some(4));
            for _ in 0..256 {if xy(&scene)[0]>initial[0]{break;}step(&mut scene,&mut worker);}
            let final_xy=xy(&scene);assert!(final_xy[0]>initial[0]);
            eprintln!("R26 real HTTP model: {req2}; {d:?}; physical {initial:?} -> {final_xy:?}");
            let retired=worker.stop();wait(||retired.finished());
        }

        #[test]
        fn llm_bridge_invalid_service_outputs_never_submit() {
            let dir=Scratch::new();let mut scene=local_scene(false);
            *scene.sim.fog_mut_for_test()=FogState::new(32,32);
            let (_service,program)=model_child(&dir.0,"faults",scene.own,7,"8");
            let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
            grant(&scene,&mut worker,12);
            let start=xy(&scene);
            wait_with_frames(&mut scene,&mut worker,&dir.0,"done");
            let d=worker.diagnostics();
            assert_eq!((d.submitted,d.admitted,d.applied,d.acknowledged),(0,0,0,0));
            assert_eq!(scene.sim.pending_local_command_count(),0);assert_eq!(xy(&scene),start);
            let reasons=["duplicate_key","decision_schema","actor_not_eligible","http_status",
                "response_budget","redirect_denied","cell_range"];
            for (i,reason) in reasons.iter().enumerate() {
                let text=marker(&dir.0,&format!("decision-{}",i+1));
                let record:serde_json::Value=serde_json::from_str(&text).unwrap();
                assert_eq!(record["result"].as_str(),Some("rejected"));
                assert_eq!(record["reason"].as_str(),Some(*reason));
            }
            eprintln!("R26 model failures: seven actual HTTP invalid/fault responses, zero proposals; {d:?}");
            let retired=worker.stop();wait(||retired.finished());
        }

        #[test]
        fn llm_bridge_delayed_old_grant_refused_and_new_decision_applied() {
            let dir=Scratch::new();let mut scene=local_scene(false);
            *scene.sim.fog_mut_for_test()=FogState::new(32,32);
            let (_service,program)=model_child(&dir.0,"stale",scene.own,2,"8");
            let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
            let id=grant(&scene,&mut worker,8);
            worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
            let old=marker(&dir.0,"request-1");
            let frame=scene.sim.session().binary_frame();
            for _ in 0..10 {step(&mut scene,&mut worker);}
            assert_eq!(scene.sim.session().binary_frame(),frame+10);
            assert_eq!(worker.diagnostics().submitted,0);
            let start=xy(&scene);
            worker.pause_delegation(&scene.sim).unwrap();
            worker.update_beacon(&scene.sim,&scene.rules,id,Beacon{kind:BeaconKind::AssistProtect,
                target:BeaconTarget::Cell(12,10),priority:100}).unwrap();
            worker.delegate(&scene.sim,ForceScope::Only([scene.hidden_enemy].into_iter().collect()),Permissions::FORCES).unwrap();
            step(&mut scene,&mut worker);
            std::fs::write(dir.0.join("release"),b"1").unwrap();
            wait_with_frames(&mut scene,&mut worker,&dir.0,"done");
            let d=worker.diagnostics();
            assert_eq!((d.submitted,d.admitted,d.applied,d.refused,d.acknowledged,d.stale_grant_refused),(2,1,1,1,2,1));
            let new=marker(&dir.0,"request-2");
            for _ in 0..256 {if xy(&scene)[0]>start[0]{break;}step(&mut scene,&mut worker);}
            let end=xy(&scene);assert!(end[0]>start[0]);
            eprintln!("R26 delayed model: old {old}; new {new}; ten committed frames while service waiting; {d:?}; physical {start:?} -> {end:?}");
            let retired=worker.stop();wait(||retired.finished());
        }

        #[test]
        fn llm_bridge_timeout_does_not_submit_late_response() {
            let dir=Scratch::new();let mut scene=local_scene(false);
            *scene.sim.fog_mut_for_test()=FogState::new(32,32);
            let (_service,program)=model_child(&dir.0,"timeout",scene.own,1,"0.5");
            let mut worker=PlayerWorker::start_external(&scene.sim,program,config(),Duration::from_secs(30)).unwrap();
            grant(&scene,&mut worker,12);
            worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
            marker(&dir.0,"request-1");
            let start=xy(&scene);let frame=scene.sim.session().binary_frame();
            // No game dependency on the model call; the provider may
            // reach socket timeout or the adapter's absolute deadline.
            for _ in 0..10 {step(&mut scene,&mut worker);}
            assert_eq!(scene.sim.session().binary_frame(),frame+10);
            let text=marker(&dir.0,"decision-1");
            let record:serde_json::Value=serde_json::from_str(&text).unwrap();
            assert_eq!(record["result"].as_str(),Some("rejected"));
            assert!(matches!(record["reason"].as_str(),Some("decision_timeout"|"provider_io")));
            std::thread::sleep(Duration::from_millis(2200)); // actual late service result
            let d=worker.diagnostics();assert_eq!((d.submitted,d.admitted,d.applied),(0,0,0));
            assert_eq!(xy(&scene),start);assert_eq!(scene.sim.pending_local_command_count(),0);
            assert!(!dir.0.join("service-error").exists());
            eprintln!("R26 model timeout: {text}; late response produced zero proposals; ten frames committed");
            let retired=worker.stop();wait(||retired.finished());
        }

        #[test]
        fn bridge_explicit_profiles_separate_observation_command_resource() {
            use crate::sim::ext_modules::bridge_policy::BridgeProfile;
            assert_eq!(BridgeProfile::parse("standard").unwrap(),BridgeProfile::default());
            for text in ["observation=hidden_positions",
                "observation=hidden_positions,command=move,resource=bonus",
                "observation=standard,command=placement_bypass,resource=none",
                "observation=standard,observation=standard,command=move,resource=none"] {
                assert!(BridgeProfile::parse(text).is_err(),"{text}");
            }
            for (obs,stop) in [(false,false),(true,false),(false,true),(true,true)] {
                let text=format!("observation={},command={},resource=none",
                    if obs{"hidden_positions"}else{"standard"},if stop{"move_stop"}else{"move"});
                let profile=BridgeProfile::parse(&text).unwrap();
                let dir=Scratch::new();let mut scene=local_scene(false);
                *scene.sim.fog_mut_for_test()=FogState::new(32,32);
                let network=local_scene(true);
                assert!(profile.check(&network.sim).is_err());
                let mut probe=python_script("r26_profile_probe.py");
                probe.arg("--directory").arg(&dir.0).arg("--hidden").arg(scene.own.to_string())
                    .arg("--observation").arg(if obs{"1"}else{"0"}).arg("--stop").arg(if stop{"1"}else{"0"});
                let mut worker=PlayerWorker::start_external_profile(&scene.sim,probe,config(),Duration::from_secs(30),profile).unwrap();
                grant(&scene,&mut worker,12);
                let house=scene.sim.houses().order()[1];
                let money=scene.sim.houses().get(&house).unwrap().economy().available_money();
                wait_with_frames(&mut scene,&mut worker,&dir.0,"done");
                let d=worker.diagnostics();
                let expected=if stop{1}else{0};
                assert_eq!((d.submitted,d.admitted,d.applied,d.acknowledged),(expected,expected,expected,expected));
                assert_eq!(scene.sim.houses().get(&house).unwrap().economy().available_money(),money);
                eprintln!("R26 profile isolation: {}; {}; {d:?}",profile.description(),marker(&dir.0,"done"));
                let retired=worker.stop();wait(||retired.finished());
            }
        }
    }

    mod network_guest_chain {
        use super::*;
        use crate::sim::ext_modules::offline_async::{Config,player_worker::PlayerWorker};
        use crate::sim::command::CommandRecord;
        use crate::sim::command_queue::{FrameChecksumState,FrameInfo};
        use crate::sim::world::{FrameEffects,NetworkCommandBoundary,NetworkCommandError,NetworkCommandQueues,
            NetworkQueueContext,NetworkQueuePass,SimFrameOutput,TickLane};
        use vera20k_net::net::{
            live_commands::{LiveCommandSession,LiveCommandMode,StartupAgreement,automation::AutomationPolicy},
            reliable::{LanConnectionConfig,LanConnections,RetryTiming},
            udp::{LanUdpTransport,UdpBindConfig},
            lan_messages::SessionScope,
        };
        use std::cell::{Cell,RefCell};
        use std::net::{Ipv4Addr,SocketAddrV4};
        use std::num::{NonZeroU8,NonZeroU32};
        use std::time::{Duration,Instant};

        fn scene(local:usize)->Arena {
            let rules=rules();
            let mut sim=crate::sim::arena_fixture::rival_arena(&rules,0x51A7);
            crate::sim::arena_fixture::supply_native_map(&mut sim);
            let own=sim.spawn_object("MTNK","Russians",4,4,0,&rules).unwrap();
            let hidden_enemy=sim.spawn_object("MTNK","Americans",10,10,0,&rules).unwrap();
            let visible_enemy=sim.spawn_object("MTNK","Americans",6,6,0,&rules).unwrap();
            sim.resolve_type_handles(&rules);
            let owners=sim.houses().order().to_vec();
            for &owner in &owners {
                let house=sim.houses_mut_for_test().get_mut(&owner).unwrap();
                house.set_is_human_for_test(true);
                house.set_current_iq_for_test(0);
            }
            sim.install_session_mode(ScenarioGameMode::Lan);
            let session=sim.session_mut_for_test();
            session.set_current_house_for_test(Some(owners[local]));
            session.game_options_mut_for_test().short_game=false;
            session.install_network_timing(10);
            session.install_network_command_timing(0,NonZeroU8::new(5).unwrap(),[0,1]);
            sim.ext_modules_mut().set_automation_allowed_for_test(true);
            Arena {sim,rules,own,hidden_enemy,visible_enemy}
        }

        fn socket()->LanUdpTransport {
            let bind=SocketAddrV4::new(Ipv4Addr::LOCALHOST,0);
            LanUdpTransport::bind(UdpBindConfig {primary:bind,alternate:bind},
                LanConnections::new(LanConnectionConfig::default(),RetryTiming {
                    retry_delta:0,max_retries:u32::MAX,timeout:u32::MAX,
                })).unwrap()
        }

        struct Boundary {
            live:RefCell<LiveCommandSession>,
            checksums:RefCell<FrameChecksumState>,
            now:Cell<u32>,
            applied:RefCell<Vec<(u32,CommandRecord,bool)>>,
        }
        impl Boundary {
            fn new(live:LiveCommandSession)->Self {
                Self {live:RefCell::new(live),checksums:RefCell::new(Default::default()),
                    now:Cell::new(1000),applied:RefCell::new(Vec::new())}
            }
        }
        impl NetworkCommandBoundary for &Boundary {
            fn exchange_commands(&mut self,context:NetworkQueueContext,queues:&mut NetworkCommandQueues<'_>)
                ->Result<Option<NetworkQueuePass>,NetworkCommandError> {
                let ahead=queues.max_ahead_frames().unwrap_or(10);
                self.live.borrow_mut().poll(queues,context,ahead,self.now.get(),
                    self.now.get().wrapping_mul(16),0).map(Some)
                    .map_err(|e|NetworkCommandError::Unavailable(e.to_string()))
            }
            fn record_frame_checksum(&mut self,frame:u32,checksum:u32) {
                self.checksums.borrow_mut().record_frame_checksum(frame,checksum);
            }
            fn compare_frame_info(&self,record:&CommandRecord,current_frame:i32)->Result<bool,NetworkCommandError> {
                self.checksums.borrow().compare_frame_info(FrameInfo::decode(record).unwrap(),current_frame)
                    .map_err(NetworkCommandError::Mismatch)
            }
        }
        fn frame(scene:&mut Arena,b:&Boundary,mut worker:Option<&mut PlayerWorker>)->SimFrameOutput {
            let mut observe=|sim:&Simulation,record:&CommandRecord,applied:bool| {
                b.applied.borrow_mut().push((sim.session().binary_frame(),record.clone(),applied));
                if let Some(worker)=worker.as_deref_mut() { worker.observe_native(sim,record,applied); }
            };
            let mut net=b;
            let mut effects=FrameEffects::empty().with_network_commands(&mut net).with_command_applied(&mut observe);
            let result=if scene.sim.pending_network_wait() {
                scene.sim.resume_network_wait(&scene.rules,&mut effects).unwrap()
            } else {
                scene.sim.advance_app_frame(&[],&scene.rules,33,TickLane::Ordinary,&mut effects).unwrap()
            };
            if let Some(worker)=worker { worker.finish_frame(result.tick.frame_committed); }
            result
        }
        fn pair_frame(scenes:&mut [Arena;2],b:&[Boundary;2],frame_no:u32,mut worker:Option<&mut PlayerWorker>)->bool {
            let mut complete=[false;2];
            let mut checksums=[None;2];
            let start=Instant::now();
            while !complete.iter().all(|done|*done) {
                for side in 0..2 {
                    if complete[side] { continue; }
                    let now=1000+frame_no*10+(start.elapsed().as_millis()/16) as u32;
                    b[side].now.set(b[side].now.get().max(now));
                    let output=frame(&mut scenes[side],&b[side],worker.as_deref_mut().filter(|_|side==1));
                    assert!(output.network_failure.is_none(),"LAN native failure at {frame_no}: {:?}",output.network_failure);
                    if let Some(sync)=output.multiplayer_checksum {
                        checksums[side]=Some(sync.checksum.expect("real multiplayer checksum").value);
                    }
                    complete[side]=output.tick.frame_committed;
                }
                assert!(start.elapsed()<Duration::from_secs(20),"LAN frame {frame_no} stalled");
                std::thread::yield_now();
            }
            assert_eq!(checksums[0],checksums[1],"LAN frame {frame_no} checksum");
            assert!(checksums[0].is_some(),"no checksum for committed LAN frame {frame_no}");
            true
        }

        #[test]
        fn network_guest_chain_real_lan_move_and_revoke() { drive_guest_chain(1,false); }
        #[test]
        fn network_guest_chain_multiple_moves_and_revoke() { drive_guest_chain(2,false); }
        #[test]
        fn network_guest_chain_beacon_pause_preserves_committed_move() { drive_guest_chain(2,true); }

        /// Both players accepted `bytes` for player 1; not the production lobby.
        fn certified_pair(scenes:&[Arena;2],bytes:&[u8])->[Boundary;2] {
            let policy=AutomationPolicy {
                room_nonce:[71;16],room_revision:1,authority_row:1,sender:1,
                guest_sha256:crate::util::sha256::sha256_bytes(bytes),
            };
            // Explicit test-room consent on both endpoints, not the production lobby.
            let agreed=StartupAgreement::new([(0,0),(1,1)],[0,1],0x51A7,10,30,
                NonZeroU32::new(5).unwrap(),scenes[0].sim.state_hash(),0,"i3b","").unwrap()
                .with_automation(policy).unwrap();
            let mut wires=[socket(),socket()];
            let addresses=wires.each_ref().map(|wire|wire.primary_addr().unwrap());
            for (i,wire) in wires.iter_mut().enumerate() {
                wire.set_lan_scope(SessionScope {epoch:policy.room_nonce,revision:policy.room_revision}).unwrap();
                wire.connections_mut().add_peer((1-i) as i32,addresses[1-i]).unwrap();
            }
            let [a,b]=wires;
            [
                Boundary::new(LiveCommandSession::new(agreed.clone(),a,0,0x51A7,
                    NonZeroU32::new(5).unwrap(),LiveCommandMode::Lan,None).unwrap()),
                Boundary::new(LiveCommandSession::new(agreed,b,1,0x51A7,
                    NonZeroU32::new(5).unwrap(),LiveCommandMode::Lan,None).unwrap()),
            ]
        }

        /// A match in which player 1's Copilot just queued its first Move.
        fn queued_move(receipt:i64)->([Arena;2],[Boundary;2],PlayerWorker,u32) {
            let mut scenes=[scene(0),scene(1)];
            let bytes=super::super::offline_async_tests::mover_count(scenes[1].hidden_enemy,1,cell_ref(12,10),receipt,1);
            let boundaries=certified_pair(&scenes,&bytes);
            pair_frame(&mut scenes,&boundaries,0,None);
            let mut worker=PlayerWorker::start_network(&scenes[1].sim,&mut boundaries[1].live.borrow_mut(),&bytes,
                Config {snapshot_interval:1,max_observation_lag:600,mailbox_capacity:8}).unwrap();
            for f in 1..=200 {
                let side=&mut scenes[1];
                worker.before_frame(&mut side.sim,&side.rules,Default::default(),false).unwrap();
                if worker.diagnostics().admitted==1 { return (scenes,boundaries,worker,f); }
                pair_frame(&mut scenes,&boundaries,f,Some(&mut worker));
                std::thread::sleep(Duration::from_millis(2));
            }
            panic!("no Move was queued: {:?}",worker.diagnostics());
        }

        fn copilot_moves(b:&Boundary,actor:u64)->Vec<bool> {
            b.applied.borrow().iter().filter(|(_,r,_)|crate::sim::command::MegaMissionRecord::decode(r)
                .is_some_and(|m|m.source_id==actor as i32 && matches!(m.order,
                    crate::sim::command::MegaMissionOrder::Move {target_x:12,target_y:10}))).map(|m|m.2).collect()
        }

        #[test]
        fn network_guest_chain_queued_move_survives_a_player_leaving() {
            let (mut scenes,boundaries,mut worker,first)=queued_move(4);
            let actor=scenes[1].hidden_enemy;
            let gone=scenes[1].sim.houses().order()[0];
            let side=&mut scenes[1];
            assert!(boundaries[1].live.borrow_mut().remove_peer(0));
            let local=side.sim.houses().order()[1];
            let removal=side.sim.encode_remove_player_record(local,0).unwrap();
            let tick=side.sim.session().tick();
            assert!(side.sim.issue_local_command(CommandEnvelope::synchronized(removal,tick)));
            assert!(worker.before_frame(&mut side.sim,&side.rules,Default::default(),false).is_err());
            let retired=worker.stop();
            let start=Instant::now();
            let mut f=first;
            while copilot_moves(&boundaries[1],actor).is_empty() {
                boundaries[1].now.set(1000+f*10+(start.elapsed().as_millis()/16) as u32);
                let output=frame(side,&boundaries[1],None);
                assert!(output.network_failure.is_none(),"{:?}",output.network_failure);
                if output.tick.frame_committed { f+=1; }
                assert!(start.elapsed()<Duration::from_secs(20),"the queued Move never ran");
            }
            assert_eq!(copilot_moves(&boundaries[1],actor),[true]);
            assert!(side.sim.houses().get(&gone).is_some());
            let deadline=Instant::now()+Duration::from_secs(5);
            while !retired.finished() { assert!(Instant::now()<deadline);std::thread::yield_now(); }
        }

        #[test]
        fn network_guest_chain_receipt_claims_only_what_it_can_prove() {
            // The player gives the very same order in the same frame, or
            // nobody saw the order run: neither is a success.
            for repeated in [true,false] {
                let (mut scenes,boundaries,mut worker,first)=queued_move(7);
                let actor=scenes[1].hidden_enemy;
                if repeated {
                    let side=&mut scenes[1];
                    let house=side.sim.houses().order()[1];
                    let same=side.sim.encode_megamission_record(house,&movement(actor)).unwrap();
                    let tick=side.sim.session().tick();
                    assert!(side.sim.issue_local_command(CommandEnvelope::synchronized(same,tick)));
                }
                for f in first..first+40 {
                    pair_frame(&mut scenes,&boundaries,f,Some(&mut worker).filter(|_|repeated));
                    let side=&mut scenes[1];
                    worker.before_frame(&mut side.sim,&side.rules,Default::default(),false).unwrap();
                    if worker.diagnostics().acknowledged==1 { break; }
                    std::thread::sleep(Duration::from_millis(2));
                }
                let d=worker.diagnostics();
                assert_eq!((d.applied,d.refused,d.indeterminate,d.acknowledged),(0,0,1,1),"repeated={repeated}");
                assert_eq!(copilot_moves(&boundaries[1],actor).len(),if repeated {2} else {1});
                assert_eq!(d.manual_barriers>0,repeated,"only the player's order is manual input");
                worker.stop();
            }
        }

        fn drive_guest_chain(count:u32,with_intents:bool) {
            let mut scenes=[scene(0),scene(1)];
            let actor=scenes[1].hidden_enemy;
            assert_eq!(actor,scenes[0].hidden_enemy);
            let bytes=if with_intents {intent_mover(count,false)} else {super::super::offline_async_tests::mover_count(actor,1,cell_ref(12,10),4,count)};
            let boundaries=certified_pair(&scenes,&bytes);
            let mut samples=u32::from(pair_frame(&mut scenes,&boundaries,0,None));
            assert!(boundaries.iter().all(|b|!b.live.borrow().startup_pending()));
            let config=Config {snapshot_interval:1,max_observation_lag:600,mailbox_capacity:8};
            assert!(PlayerWorker::start_network(&scenes[0].sim,&mut boundaries[0].live.borrow_mut(),&bytes,config).is_err());
            let mut worker=PlayerWorker::start_network(&scenes[1].sim,&mut boundaries[1].live.borrow_mut(),&bytes,config).unwrap();
            use crate::sim::ext_modules::player_proxy::{Beacon,BeaconKind,BeaconTarget};
            let mut intent_id=None;
            if with_intents {
                worker.delegate(&scenes[1].sim,ForceScope::Only([actor].into_iter().collect()),Permissions::FORCES).unwrap();
                assert!(worker.delegate(&scenes[1].sim,ForceScope::AllOwned,Permissions::PRODUCTION).is_err());
                intent_id=Some(worker.create_beacon(&scenes[1].sim,&scenes[1].rules,Beacon{kind:BeaconKind::AssistProtect,
                    target:BeaconTarget::Cell(12,10),priority:75}).unwrap());
            }
            let mut paused=false; let mut resumed=false;
            let xy=|scene:&Arena|crate::sim::movement::ground_pose::position_world_xy(
                &scene.sim.entities().get(actor).unwrap().position);
            let initial=xy(&scenes[1]);
            let mut finished=false;
            let mut last_frame=0;
            let mut admitted_at=None;
            for f in 1..=200 {
                let other=&mut scenes[0];
                let house=other.sim.houses().order()[0];
                let stop=other.sim.encode_stop_record(house,other.own).unwrap();
                let tick=other.sim.session().tick();
                assert!(other.sim.issue_local_command(CommandEnvelope::synchronized(stop,tick)));
                let scene=&mut scenes[1];
                worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).unwrap();
                if worker.diagnostics().admitted==1 && admitted_at.is_none() {
                    admitted_at=Some(scene.sim.session().binary_frame());
                }
                if with_intents && !paused && worker.diagnostics().admitted==1 {
                    worker.pause_delegation(&scene.sim).unwrap();
                    paused=true;
                    eprintln!("I6 LAN pause after native admission; committed ticket retained");
                }
                if with_intents && paused && !resumed && worker.diagnostics().acknowledged==1 {
                    assert_eq!(worker.diagnostics().admitted,1);
                    worker.update_beacon(&scene.sim,&scene.rules,intent_id.unwrap(),Beacon{kind:BeaconKind::AssistProtect,
                        target:BeaconTarget::Cell(13,10),priority:100}).unwrap();
                    worker.delegate(&scene.sim,ForceScope::Only([actor].into_iter().collect()),Permissions::FORCES).unwrap();
                    resumed=true;
                }
                samples+=u32::from(pair_frame(&mut scenes,&boundaries,f,Some(&mut worker)));
                assert_eq!(xy(&scenes[0]),xy(&scenes[1]),"LAN physical position at {f}");
                last_frame=f;
                if worker.diagnostics().acknowledged==u64::from(count) && xy(&scenes[1])[0]>initial[0] {
                    finished=true;break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            assert!(finished,"LAN guest did not settle and move: {:?}",worker.diagnostics());
            assert!(samples>0,"must compare real multiplayer checksum samples");
            if with_intents {assert!(paused && resumed,"actual pause and regrant");}
            let d=worker.diagnostics();
            let expected=u64::from(count);
            assert_eq!((d.submitted,d.admitted,d.applied,d.acknowledged,d.indeterminate),(expected,expected,expected,expected,0));
            assert_eq!(d.manual_barriers,0,"neither the other player's orders nor its own Move is manual input");
            // Actual native receiver records, not mock ledger callbacks.
            let mut executed=Vec::new();
            for b in &boundaries {
                let moves=b.applied.borrow();
                let moves=moves.iter().filter(|(_,r,_)|crate::sim::command::MegaMissionRecord::decode(r)
                    .is_some_and(|m| m.source_id==actor as i32 &&
                        matches!(m.order,crate::sim::command::MegaMissionOrder::Move { .. }))).collect::<Vec<_>>();
                assert_eq!(moves.len(),count as usize);
                assert!(moves[0].0>admitted_at.expect("actual OutList admission frame"),"the stream gave it a later frame");
                assert!(moves.windows(2).all(|pair|pair[0].0<pair[1].0));
                for (index,actual) in moves.iter().enumerate() {
                    if with_intents {
                        let decoded=crate::sim::command::MegaMissionRecord::decode(&actual.1).unwrap();
                        assert_eq!(decoded.order,crate::sim::command::MegaMissionOrder::Move {
                            target_x:12+index as i16,target_y:10 });
                    }
                    assert!(actual.2);
                }
                executed.push(moves.iter().map(|m|m.0).collect::<Vec<_>>());
            }
            assert_eq!(executed[0],executed[1],"both machines run each Move in the same frame");
            eprintln!("I3-B actual LAN Guest: {d:?}; admitted_at={admitted_at:?}; executed={:?}; samples={samples}; physical {initial:?} -> {:?}",executed[0],xy(&scenes[1]));
            if with_intents {
                eprintln!("I6 LAN intent Guest: committed first Move settled during pause; updated beacon issued second Move; {d:?}");
            }
            // Turning it off is local: the peer sees ordinary Moves end.
            boundaries[1].live.borrow_mut().retire_automation_authority();
            let scene=&mut scenes[1];
            assert!(worker.before_frame(&mut scene.sim,&scene.rules,Default::default(),false).is_err());
            let retired=worker.stop();
            for f in last_frame+1..=last_frame+20 { samples+=u32::from(pair_frame(&mut scenes,&boundaries,f,None)); }
            let deadline=Instant::now()+Duration::from_secs(5);
            while !retired.finished() {
                assert!(Instant::now()<deadline);std::thread::yield_now();
            }
            assert!(PlayerWorker::start_network(&scenes[1].sim,&mut boundaries[1].live.borrow_mut(),&bytes,config).is_err());
            eprintln!("I3-B retired; new lease refused; checksum samples={samples}");
        }
    }
}


// R26-B1: trusted launch -> native Rules owner -> actual House construction,
// native refinery settlement, power assessment and saved-resource restore.
fn match_cheat_rules(
    ini: crate::rules::ini_parser::IniFile,
    personal: crate::rules::personal_rules::PersonalRules,
) -> (crate::rules::process_owner::NativeRulesProcessOwner, crate::rules::ruleset::RuleSet) {
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        ini, None, crate::rules::ini_parser::IniFile::from_str(""),
        std::sync::Arc::default(), Default::default(),
    ).unwrap();
    owner.use_personal_rules(personal);
    let loaded = owner.load_scenario(
        NativeScenarioRulesPrefix::NonCampaign(None),
        &crate::rules::ini_parser::IniFile::from_str(""),
    ).expect("trusted fresh Rules");
    let (rules, _, _, _) = loaded.into_parts();
    (owner, rules)
}

fn match_cheat_b1_launch_fixture(cheat: bool)
    -> crate::sim::scenario_bootstrap::MatchLaunchDescriptor
{
    use crate::skirmish_launch::{battle_session, LaunchCountry, AiDifficulty};
    let mut launch = battle_session("cheat-fixture.map", &[
        (LaunchCountry::from_country_index(1), AiDifficulty::Normal)
    ]);
    launch.humans[0].slot.country = LaunchCountry::from_country_index(0);
    launch.options.starting_credits = 2000;
    launch.options.short_game = false;
    let mut descriptor = crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(launch)
        .expect("resolved fixture");
    if cheat {
        descriptor.approve_match_cheat(crate::rules::personal_rules::MatchCheatProfile::approve(
            0, "Player".into(), 2, 500, 3).unwrap()).unwrap();
    }
    descriptor
}

fn match_cheat_b1_world(cheat: bool) -> (
    crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet, Simulation, u64,
) {
    let descriptor = match_cheat_b1_launch_fixture(cheat);
    let (owner, rules) = match_cheat_rules(clear_ground_ini(
        "[Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=B1REF\n1=B1GEN\n2=B1DRAIN\n\
         [Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\n\
         [B1REF]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
         [B1GEN]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\nPower=100\n\
         [B1DRAIN]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\nPower=-150\n",
    ), descriptor.personal_rules().cloned().unwrap_or_default());
    descriptor.validate_countries(&rules).unwrap();
    let mut sim = Simulation::with_seed(0xB106);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let (width, height) = {
        let terrain = sim.resolved_terrain().unwrap();
        (terrain.width(), terrain.height())
    };
    *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(width, height));
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        &mut sim, &Default::default(), &rules, &descriptor);
    let refinery = sim.spawn_object("B1REF", "Player", 8, 8, 0, &rules).unwrap();
    sim.spawn_object("B1GEN", "Player", 12, 8, 0, &rules).unwrap();
    sim.spawn_object("B1DRAIN", "Player", 16, 8, 0, &rules).unwrap();
    sim.spawn_object("B1GEN", "Computer1", 22, 22, 0, &rules).unwrap();
    sim.resolve_type_handles(&rules);
    (owner, rules, sim, refinery)
}

#[test]
fn match_cheat_b1_native_economy_power_and_opening() {
    let (_, ordinary, mut control, control_ref) = match_cheat_b1_world(false);
    let (_, rules, mut approved, refinery) = match_cheat_b1_world(true);
    let own = approved.houses().order()[0];
    let normal = control.houses().order()[0];
    let rival = approved.houses().order()[1];
    let control_rival = control.houses().order()[1];
    assert_eq!(approved.houses()[&own].economy().credits(), 2500);
    assert_eq!(control.houses()[&normal].economy().credits(), 2000);
    assert_eq!(approved.houses()[&rival].economy().credits(),
        control.houses()[&control_rival].economy().credits());
    assert_ne!(rules.simulation_config_hash(), ordinary.simulation_config_hash());
    let before = approved.houses()[&own].economy().available_money();
    let baseline = control.houses()[&normal].economy().available_money();
    // Test seam invokes the very same settlement receiver as a native unload.
    approved.pay_refinery_owner_for_test(&rules, refinery, 0, 4);
    control.pay_refinery_owner_for_test(&ordinary, control_ref, 0, 4);
    let paid = approved.houses()[&own].economy().available_money() - before;
    let base_paid = control.houses()[&normal].economy().available_money() - baseline;
    assert!(base_paid > 0);
    assert_eq!(paid, base_paid * 2);
    for _ in 0..3 {
        approved.advance_tick(&[], Some(&rules), None, Some(rules.overlay_registry()), 67);
        control.advance_tick(&[], Some(&ordinary), None, Some(ordinary.overlay_registry()), 67);
    }
    let p = &approved.power_states()[&own];
    let n = &control.power_states()[&normal];
    assert!(n.total_output() > 0 && n.total_drain() > 0);
    assert_eq!(p.total_output(), n.total_output() * 3);
    assert_eq!(p.total_drain(), n.total_drain());
    assert_eq!(approved.power_states()[&rival].total_output(),
        control.power_states()[&control_rival].total_output());
    eprintln!("R26-B1 native economy/power: opening 2000->2500, ore {base_paid}->{paid}, generation {}->{}, unchanged drain {}",
        n.total_output(),p.total_output(),p.total_drain());
}

#[test]
fn match_cheat_b1_saved_rules_and_world_restore() {
    use crate::sim::{drivers::SimDrivers, snapshot::GameSnapshot};
    use crate::sim::snapshot::scenario_resources::{SavedScenarioResourcesRef, SavedMapMetadata};
    let (mut owner, rules, mut sim, refinery) = match_cheat_b1_world(true);
    let house = sim.houses().order()[0];
    sim.pay_refinery_owner_for_test(&rules, refinery, 0, 4);
    let balance = sim.houses()[&house].economy().available_money();
    let digest = rules.simulation_config_hash();
    let speed = sim.terrain_speed_config().clone();
    let terrain = sim.resolved_terrain().unwrap().clone();
    let mut resources = crate::sim::runtime::SimResources::new(rules);
    resources.terrain_template = Some(terrain.clone());
    let source = crate::map::source::LoadedMapSource::Loose {
        cache_lease: Default::default(),
        path: "/nonexistent/b1.map".into(), payload_len: 7,
        source_sha256: "b1-fixture".into(),
    };
    let saved = SavedScenarioResourcesRef::capture(
        &resources, owner.saved_scenario_rules().unwrap(), owner.fixed_art().content_hash(),
        terrain.capture_saved_template().unwrap(),
        SavedMapMetadata::capture(1, &source, &Default::default(), &Default::default(),
            &Default::default(), &[], &Default::default(), &Default::default(),
            &Default::default(), 0, None, [-1,-1], false),
    );
    // Player resource admission requires a saved local view even for this
    // headless fixture. Supply a valid empty view, not a weaker decoder.
    let local_view = crate::sim::snapshot::saved_local_view::SavedLocalView::new(
        [[0, 0]; 4], Vec::new(), false, None, Default::default(),
    ).expect("valid empty local view");
    let bytes = GameSnapshot::save_validated_with_presentation(
        &sim, 1, digest, "B1 saved profile", 0, &[], &[], None, None, Some(&local_view), Some(&saved),
    ).expect("production save envelope");
    let mut snapshot = GameSnapshot::load_with_resources(&bytes).expect("production resource decode");
    let saved = snapshot.take_scenario_resources().expect("retained Rules resources");
    owner.use_personal_rules(Default::default()); // cannot recover from the outgoing host profile
    let restored_rules = owner.project_saved_scenario_rules(saved.processed_rules()).unwrap();
    assert_eq!(restored_rules.simulation_config_hash(), digest);
    assert_eq!(restored_rules.match_cheat(), resources.rules.match_cheat());
    snapshot.attach_drivers(SimDrivers { ext: Some(crate::sim::ext_modules::driver()), ..SimDrivers::NONE });
    let mut restored = snapshot.restore_checkpoint_map_for_test(&restored_rules,
        restored_rules.overlay_registry(), terrain, speed).expect("actual full-map checkpoint restore");
    restored.resolve_type_handles(&restored_rules);
    assert_eq!(restored.houses()[&house].economy().available_money(), balance);
    let original_before = sim.houses()[&house].economy().available_money();
    sim.pay_refinery_owner_for_test(&resources.rules, refinery, 0, 4);
    restored.pay_refinery_owner_for_test(&restored_rules, refinery, 0, 4);
    assert!(sim.houses()[&house].economy().available_money() > original_before);
    assert_eq!(restored.houses()[&house].economy().available_money(),
        sim.houses()[&house].economy().available_money());
    eprintln!("R26-B1 saved resource/world restore: digest={digest:#x}, balance {balance}, no second bonus, continued native settlement");
}

#[test]
fn match_cheat_b1_launch_and_reserved_rules_reject_invalid() {
    use crate::rules::personal_rules::{PersonalRules, MatchCheatProfile};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    assert!(PersonalRules::default().match_cheat().is_none());
    assert!(MatchCheatProfile::approve(0, "Player".into(), 0, 0, 1).is_err());
    assert!(MatchCheatProfile::approve(0, "Neutral".into(), 2, 0, 1).is_err());
    let mut launch = match_cheat_b1_launch_fixture(false);
    assert!(launch.approve_match_cheat(MatchCheatProfile::approve(
        0, "Wrong".into(), 2, 0, 1).unwrap()).is_err());
    assert!(launch.approve_match_cheat(MatchCheatProfile::approve(
        1, "Computer1".into(), 2, 500, 1).unwrap()).is_err());
    let launch = match_cheat_b1_launch_fixture(true);
    assert!(launch.validate_match_cheat(ScenarioGameMode::Skirmish).is_ok());
    assert!(launch.validate_match_cheat(ScenarioGameMode::Lan).is_err());
    assert!(launch.validate_match_cheat(ScenarioGameMode::Wol).is_err());
    assert!(launch.validate_match_cheat(ScenarioGameMode::Campaign).is_err());
    let personal = launch.personal_rules().unwrap();
    let replay: PersonalRules = serde_json::from_str(&serde_json::to_string(personal).unwrap()).unwrap();
    assert_eq!(&replay, personal);
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        clear_ground_ini(""), None, crate::rules::ini_parser::IniFile::from_str(""),
        std::sync::Arc::default(), Default::default()).unwrap();
    let injection = crate::rules::ini_parser::IniFile::from_str(
        "[VERA20K.MatchCheat.v1]\nProfile=v1:0:Player:2:500:3\n");
    assert!(owner.load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &injection).is_err());
    eprintln!("R26-B1 profile gates: invalid seat, wrong mode, AI opening bonus and authored marker rejected; replay JSON retained");
}


// R26-B2a: approved stock land-vehicle clones, from real native paid
// production and delivery. No completed-slot fixture or instant spawn of
// the product. Factory buildings are authored arena setup only.
fn match_cheat_b2_world(clones: bool, independent: bool, limited: bool) -> (
    crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet, Simulation, u64, u64,
) {
    use crate::rules::personal_rules::{MatchCheatProfile, PersonalRules};
    let mut descriptor = match_cheat_b1_launch_fixture(false);
    if clones {
        descriptor.approve_match_cheat(MatchCheatProfile::approve_with_land_vehicle_clones(
            0, "Player".into(), 1, 0, 1, true).unwrap()).unwrap();
    }
    let mut personal:PersonalRules=descriptor.personal_rules().cloned().unwrap_or_default();
    personal.set_per_factory_queues(independent);
    descriptor.set_personal_rules(personal.clone());
    let limit=if limited {"BuildLimit=1\n"} else {""};
    let ini=clear_ground_ini(&format!(
        "[General]\nBuildSpeed=0.1\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=B2FACT\n1=B2YARD\n\
         [VehicleTypes]\n0=B2TANK\n\
         [B2FACT]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
         Factory=UnitType\nWeaponsFactory=yes\nTechLevel=1\n\
         [B2YARD]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
         Factory=UnitType\nWeaponsFactory=yes\nNaval=yes\nTechLevel=1\n\
         [B2TANK]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\n\
         Locomotor={{4A582741-9839-11d1-B709-00A024DDAFD1}}\nMovementZone=Normal\n{limit}"
    ));
    let (owner,rules)=match_cheat_rules(ini,personal);
    assert_eq!(rules.general.per_factory_queues,independent);
    descriptor.validate_countries(&rules).unwrap();
    let mut sim=Simulation::with_seed(0xB202);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
    let (w,h)={let terrain=sim.resolved_terrain().unwrap();(terrain.width(),terrain.height())};
    *sim.overlay_grid_mut_for_test()=Some(crate::sim::overlay_grid::OverlayGrid::new(w,h));
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        &mut sim,&Default::default(),&rules,&descriptor);
    let first=sim.spawn_object("B2FACT","Player",8,8,0,&rules).unwrap();
    let second=sim.spawn_object("B2FACT","Player",20,20,0,&rules).unwrap();
    sim.spawn_object("B2YARD","Player",8,20,0,&rules).unwrap();
    sim.spawn_object("B2FACT","Computer1",25,5,0,&rules).unwrap();
    sim.resolve_type_handles(&rules);
    (owner,rules,sim,first,second)
}
fn match_cheat_b2_tanks(sim:&Simulation)->Vec<u64> {
    use crate::map::entities::EntityCategory;
    let owner=sim.houses().order()[0];
    let mut ids:Vec<_>=sim.entities().ids_of_categories(|c|c==EntityCategory::Unit)
        .into_iter().filter(|&id|sim.entities().get_with_status(id).is_some_and(|(e,status)|
            e.owner()==owner && sim.interner().resolve(e.type_ref())=="B2TANK"
                && status.is_object_alive() && !status.in_limbo())).collect();
    ids.sort_unstable();ids
}
fn match_cheat_b2_tick(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet) {
    sim.advance_tick(&[],Some(rules),None,Some(rules.overlay_registry()),67);
}
fn match_cheat_b2_order(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet,scope:&[u64]) {
    use crate::sim::{production,world::FrameEffects};
    let owner=sim.houses().order()[0];
    if rules.general.per_factory_queues {
        production::queue_demand(sim,rules,owner,"B2TANK",scope,false,&mut FrameEffects::default()).unwrap();
    } else {
        production::enqueue_by_type(sim,rules,owner,"B2TANK",&mut FrameEffects::default(),false).unwrap();
    }
}
fn match_cheat_b2_deliver(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet) {
    use crate::sim::{production::{self,ProductionCategory,ProductionPlacement},world::FrameEffects};
    let owner=sim.houses().order()[0];
    for _ in 0..2400 {
        if !match_cheat_b2_tanks(sim).is_empty(){return;}
        if !rules.general.per_factory_queues && sim.production().factories()
            .owner_view(owner,ProductionCategory::Vehicle).is_some_and(|v|v.complete_object().is_some()) {
            // Real native PLACE receiver for the paid held object.
            production::place_production_with_overlays(sim,rules,owner,
                ProductionPlacement::Mobile{category:ProductionCategory::Vehicle},
                Some(rules.overlay_registry()),&mut FrameEffects::default()).unwrap();
            assert!(!match_cheat_b2_tanks(sim).is_empty());
            return;
        }
        match_cheat_b2_tick(sim,rules);
    }
    panic!("paid B2 production did not deliver");
}
fn match_cheat_b2_check_copies(sim:&Simulation,rules:&crate::rules::ruleset::RuleSet,expected:usize) {
    use crate::sim::production::techno_refund;
    let ids=match_cheat_b2_tanks(sim);
    assert_eq!(ids.len(),expected,"actual live paid/copy products");
    let copies:Vec<_>=ids.iter().copied().filter(|id|sim.entities().get(*id).unwrap().is_match_free_clone()).collect();
    assert_eq!(copies.len(),expected-1);
    for id in ids {
        let refund=techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),rules,id).unwrap();
        if sim.entities().get(id).unwrap().is_match_free_clone(){assert_eq!(refund,0);}
        else {assert!(refund>0);}
    }
}
#[test]
fn match_cheat_b2_shared_paid_completion_and_refund() {
    use crate::sim::{production::{self,ProductionCategory,ProductionPlacement},world::FrameEffects};
    let mut spent=Vec::new();
    for clones in [false,true] {
        let (_,rules,mut sim,first,second)=match_cheat_b2_world(clones,false,false);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2_order(&mut sim,&rules,&[]);
        match_cheat_b2_deliver(&mut sim,&rules);
        let count=if clones{2}else{1};
        match_cheat_b2_check_copies(&sim,&rules,count);
        let products=match_cheat_b2_tanks(&sim);
        let positions:Vec<_>=products.iter().map(|id|{
            let e=sim.entities().get(*id).unwrap();(e.position.rx(),e.position.ry())
        }).collect();
        if clones {
            for factory in [first,second] {
                let e=sim.entities().get(factory).unwrap();
                assert!(positions.iter().any(|&(x,y)|x.abs_diff(e.position.rx())<=6 && y.abs_diff(e.position.ry())<=6),
                    "actual product must leave each distinct factory door: {positions:?}");
            }
        }
        let after=sim.houses()[&owner].economy().available_money();
        assert!(after<before);
        spent.push(before-after);
        assert!(sim.production().factories().owner_view(owner,ProductionCategory::Vehicle)
            .is_none_or(|v|v.object.is_none() && v.queue.is_empty()));
        assert!(production::place_production_with_overlays(&mut sim,&rules,owner,
            ProductionPlacement::Mobile{category:ProductionCategory::Vehicle},
            Some(rules.overlay_registry()),&mut FrameEffects::default()).is_err());
        for _ in 0..20 {match_cheat_b2_tick(&mut sim,&rules);}
        match_cheat_b2_check_copies(&sim,&rules,count);
        assert_eq!(sim.houses()[&owner].economy().available_money(),after);
        eprintln!("R26-B2a shared paid completion: clones={clones} products={count} paid={} positions={positions:?} duplicate refused, copy refund zero",before-after);
    }
    assert_eq!(spent[0],spent[1],"clone does not create a second debt");
}
#[test]
fn match_cheat_b2_independent_queues_and_build_limit() {
    use crate::sim::production::ProductionCategory;
    for limited in [false,true] {
        let (_,rules,mut sim,first,second)=match_cheat_b2_world(true,true,limited);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2_order(&mut sim,&rules,&[first]);
        match_cheat_b2_deliver(&mut sim,&rules);
        let count=if limited{1}else{2};
        match_cheat_b2_check_copies(&sim,&rules,count);
        for id in [first,second] {
            assert!(sim.production().factories().player_building_view(id,ProductionCategory::Vehicle)
                .is_none_or(|v|v.object.is_none()&&v.queue.is_empty()));
        }
        assert!(sim.production().demands().is_empty());
        let paid=before-sim.houses()[&owner].economy().available_money();
        assert!(paid>0);
        eprintln!("R26-B2a independent paid completion: limited={limited} products={count} paid={paid}, no copy holder");
    }
}
#[test]
fn match_cheat_b2_cancel_before_completion_never_clones() {
    use crate::sim::{production::{self,ProductionCategory,ProductionCancellation},world::FrameEffects};
    let (_,rules,mut sim,_,_)=match_cheat_b2_world(true,false,false);
    let owner=sim.houses().order()[0];
    let before=sim.houses()[&owner].economy().available_money();
    match_cheat_b2_order(&mut sim,&rules,&[]);
    for _ in 0..2400 {
        match_cheat_b2_tick(&mut sim,&rules);
        if sim.houses()[&owner].economy().available_money()<before {break;}
    }
    assert!(sim.houses()[&owner].economy().available_money()<before);
    assert!(sim.production().factories().owner_view(owner,ProductionCategory::Vehicle)
        .is_some_and(|v|v.progress>0 && v.complete_object().is_none()));
    assert!(production::cancel_production_for_owner(&mut sim,&rules,owner,
        ProductionCancellation::Category(ProductionCategory::Vehicle),false,&mut FrameEffects::default()));
    assert_eq!(sim.houses()[&owner].economy().available_money(),before);
    assert!(match_cheat_b2_tanks(&sim).is_empty());
    assert!(!production::cancel_production_for_owner(&mut sim,&rules,owner,
        ProductionCancellation::Category(ProductionCategory::Vehicle),false,&mut FrameEffects::default()));
    eprintln!("R26-B2a cancel: paid part refunded once; no live clone");
}
fn match_cheat_b2_roundtrip(
    owner:&mut crate::rules::process_owner::NativeRulesProcessOwner,
    rules:crate::rules::ruleset::RuleSet,sim:&Simulation,
)->(crate::rules::ruleset::RuleSet,Simulation) {
    use crate::sim::{drivers::SimDrivers,snapshot::GameSnapshot};
    use crate::sim::snapshot::scenario_resources::{SavedScenarioResourcesRef,SavedMapMetadata};
    let digest=rules.simulation_config_hash();
    let speed=sim.terrain_speed_config().clone();
    let terrain=sim.resolved_terrain().unwrap().clone();
    let mut resources=crate::sim::runtime::SimResources::new(rules);
    resources.terrain_template=Some(terrain.clone());
    let source=crate::map::source::LoadedMapSource::Loose{
        cache_lease:Default::default(),path:"/nonexistent/b2.map".into(),payload_len:7,
        source_sha256:"b2-fixture".into(),
    };
    let saved=SavedScenarioResourcesRef::capture(
        &resources,owner.saved_scenario_rules().unwrap(),owner.fixed_art().content_hash(),
        terrain.capture_saved_template().unwrap(),
        SavedMapMetadata::capture(1,&source,&Default::default(),&Default::default(),
            &Default::default(),&[],&Default::default(),&Default::default(),
            &Default::default(),0,None,[-1,-1],false),
    );
    let local_view=crate::sim::snapshot::saved_local_view::SavedLocalView::new(
        [[0,0];4],Vec::new(),false,None,Default::default()).unwrap();
    let bytes=GameSnapshot::save_validated_with_presentation(
        sim,1,digest,"B2 native production checkpoint",0,&[],&[],None,None,Some(&local_view),Some(&saved)).unwrap();
    let mut snapshot=GameSnapshot::load_with_resources(&bytes).unwrap();
    let saved=snapshot.take_scenario_resources().unwrap();
    owner.use_personal_rules(Default::default());
    let restored_rules=owner.project_saved_scenario_rules(saved.processed_rules()).unwrap();
    assert_eq!(restored_rules.simulation_config_hash(),digest);
    assert!(restored_rules.match_cheat().unwrap().land_vehicle_clones());
    snapshot.attach_drivers(SimDrivers{ext:Some(crate::sim::ext_modules::driver()),..SimDrivers::NONE});
    let mut restored=snapshot.restore_checkpoint_map_for_test(&restored_rules,
        restored_rules.overlay_registry(),terrain,speed).unwrap();
    restored.resolve_type_handles(&restored_rules);
    (restored_rules,restored)
}

#[test]
fn match_cheat_b2_saved_delivered_copy_no_repeat() {
    // This fixture holds multiple complete worlds and Rules across save/load.
    // Use the game's existing stack contract, not libtest's default 2 MiB.
    vera20k_util::test_fixture::on_game_stack(match_cheat_b2_saved_delivered_copy_no_repeat_body);
}

fn match_cheat_b2_saved_delivered_copy_no_repeat_body() {
    use crate::sim::production::ProductionCategory;
    let (mut owner,rules,mut sim,_,_)=match_cheat_b2_world(true,false,false);
    let house=sim.houses().order()[0];
    match_cheat_b2_order(&mut sim,&rules,&[]);
    for _ in 0..12 {match_cheat_b2_tick(&mut sim,&rules);}
    assert!(match_cheat_b2_tanks(&sim).is_empty());
    let held=sim.production().factories().owner_view(house,ProductionCategory::Vehicle)
        .and_then(|v|v.object).and_then(|o|o.entity_id).expect("unsettled paid original");
    let before=sim.houses()[&house].economy().available_money();
    let (rules,mut restored)=match_cheat_b2_roundtrip(&mut owner,rules,&sim);
    assert_eq!(restored.houses()[&house].economy().available_money(),before);
    assert_eq!(restored.production().factories().owner_view(house,ProductionCategory::Vehicle)
        .and_then(|v|v.object).and_then(|o|o.entity_id),Some(held));
    match_cheat_b2_deliver(&mut sim,&rules);
    match_cheat_b2_deliver(&mut restored,&rules);
    match_cheat_b2_check_copies(&sim,&rules,2);
    match_cheat_b2_check_copies(&restored,&rules,2);
    let ids=match_cheat_b2_tanks(&sim);
    assert_eq!(match_cheat_b2_tanks(&restored),ids);
    let balance=sim.houses()[&house].economy().available_money();
    assert_eq!(restored.houses()[&house].economy().available_money(),balance);
    let digest=rules.simulation_config_hash();
    let (rules,mut restored)=match_cheat_b2_roundtrip(&mut owner,rules,&restored);
    assert_eq!(match_cheat_b2_tanks(&restored),ids);
    match_cheat_b2_check_copies(&restored,&rules,2);
    for _ in 0..20 {match_cheat_b2_tick(&mut restored,&rules);}
    assert_eq!(match_cheat_b2_tanks(&restored),ids);
    assert_eq!(restored.houses()[&house].economy().available_money(),balance);
    match_cheat_b2_check_copies(&restored,&rules,2);
    eprintln!("R26-B2a saved copy: digest={digest:#x} pending={held} ids={ids:?} money={balance} pre/post-delivery restore, no repeat, zero refund persisted");
}

#[test]
fn match_cheat_b2_profile_independent_and_legacy_identity() {
    use crate::rules::personal_rules::MatchCheatProfile;
    let profile=MatchCheatProfile::approve_with_land_vehicle_clones(0,"Player".into(),1,0,1,true).unwrap();
    assert_eq!((profile.income(),profile.opening_credits(),profile.power()),(1,0,1));
    assert_eq!(profile.audit(),"v2:0:Player:1:0:1:land_vehicle_clones");
    let decoded:MatchCheatProfile=serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap();
    assert_eq!(decoded,profile);
    let legacy:MatchCheatProfile=serde_json::from_str(r#"{"seat":0,"owner":"Player","income":2,"opening_credits":500,"power":3}"#).unwrap();
    assert!(!legacy.land_vehicle_clones());
    assert_eq!(legacy.audit(),"v1:0:Player:2:500:3");
    let (_,rules,_,_)=match_cheat_b1_world(true);
    assert_eq!(rules.simulation_config_hash(),0x2ee8d08d2d85e71);
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    assert!(descriptor.approve_match_cheat(MatchCheatProfile::approve_with_land_vehicle_clones(
        1,"Computer1".into(),1,0,1,true).unwrap()).is_err());
    descriptor.approve_match_cheat(profile).unwrap();
    assert!(descriptor.validate_match_cheat(crate::sim::scenario_session::ScenarioGameMode::Lan).is_err());
    eprintln!("R26-B2a profile: clone-only neutral economy/power; v1 digest retained; computer and LAN denied");
}

#[test]
fn match_cheat_b2_busy_independent_holder_is_not_replaced() {
    use crate::sim::production::ProductionCategory;
    let (_,rules,mut sim,first,second)=match_cheat_b2_world(true,true,false);
    match_cheat_b2_order(&mut sim,&rules,&[first]);
    // Stagger actual orders. Native construction requires at least 54 steps.
    for _ in 0..12 {match_cheat_b2_tick(&mut sim,&rules);}
    assert!(match_cheat_b2_tanks(&sim).is_empty());
    match_cheat_b2_order(&mut sim,&rules,&[second]);
    let held=sim.production().factories().player_building_view(second,ProductionCategory::Vehicle)
        .and_then(|v|v.object).and_then(|o|o.entity_id).expect("second paid product");
    match_cheat_b2_deliver(&mut sim,&rules);
    match_cheat_b2_check_copies(&sim,&rules,1);
    assert_eq!(sim.production().factories().player_building_view(second,ProductionCategory::Vehicle)
        .and_then(|v|v.object).and_then(|o|o.entity_id),Some(held));
    eprintln!("R26-B2a busy independent holder: first delivered, second paid identity={held} retained, no free copy");
}


// R26-B2b1: each new class is an independent trusted match bit. A
// fixture builds actual factories, then pays through the real queue and
// waits for native delivery; no product is spawned as a test shortcut.
fn match_cheat_b2b_fixture(
    category:crate::sim::production::ProductionCategory, mask:u8,
    independent:bool, count:usize, limit:Option<i32>, dry_exit:bool,
)->(crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet,Simulation,Vec<u64>) {
    use crate::rules::personal_rules::{MatchCheatProfile,PersonalRules};
    use crate::rules::process_owner::{NativeRulesProcessOwner,NativeScenarioRulesPrefix};
    use crate::sim::production::ProductionCategory as C;
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    if mask!=0 {
        descriptor.approve_match_cheat(MatchCheatProfile::approve_with_mobile_clones(
            0,"Player".into(),1,0,1,mask).unwrap()).unwrap();
    }
    let mut personal:PersonalRules=descriptor.personal_rules().cloned().unwrap_or_default();
    personal.set_per_factory_queues(independent);
    descriptor.set_personal_rules(personal.clone());
    let limit=limit.map(|n|format!("BuildLimit={n}\n")).unwrap_or_default();
    let ini=clear_ground_ini(&format!(
        "[General]\nBuildSpeed=0.1\nSeparateAircraft=yes\nPadAircraft=B2BPLANE\nRefundPercent=50%\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=B2BBAR\n1=B2BYARD\n2=B2BAIR\n3=B2BGRIND\n4=B2BDUMMY\n\
         [InfantryTypes]\n0=B2BSOLDIER\n[VehicleTypes]\n0=B2BBOAT\n[AircraftTypes]\n0=B2BPLANE\n\
         [B2BBAR]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=InfantryType\nGDIBarracks=yes\n\
         [B2BYARD]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=UnitType\nWeaponsFactory=yes\nNaval=yes\n\
         [B2BAIR]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=AircraftType\nHelipad=yes\nUnitReload=yes\nNumberOfDocks=1\n\
         [B2BGRIND]\nOwner=Americans,Russians\nStrength=1000\nGrinding=yes\n\
         [B2BDUMMY]\nOwner=Americans,Russians\nStrength=1000\n\
         [B2BSOLDIER]\nOwner=Americans,Russians\nStrength=100\nSpeed=4\nCost=540\nSoylent=270\nTechLevel=1\n\
         SpeedType=Foot\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Infantry\n{limit}\
         [B2BBOAT]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\nNaval=yes\n\
         SpeedType=Float\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Water\n\
         [B2BPLANE]\nOwner=Americans,Russians\nStrength=150\nSpeed=14\nCost=540\nTechLevel=1\nAmmo=1\n\
         Landable=yes\nAirportBound=yes\nFighter=yes\nPrimary=B2BGUN\nDock=B2BAIR\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [B2BGUN]\nDamage=10\nRange=6\nROF=60\nProjectile=B2BSHOT\nWarhead=B2BWH\n\
         [B2BSHOT]\nROT=0\n[B2BWH]\nVerses=100%\n"
    ));
    let art=IniFile::from_str("[B2BBAR]\nFoundation=1x1\n[B2BYARD]\nFoundation=1x1\n\
        [B2BAIR]\nFoundation=3x2\nDockingOffset0=0,-128,0\n\
        [B2BGRIND]\nFoundation=1x1\n[B2BDUMMY]\nFoundation=1x1\n");
    let mut owner=NativeRulesProcessOwner::from_cold_start_sources(
        ini,None,art,std::sync::Arc::default(),Default::default()).unwrap();
    owner.use_personal_rules(personal);
    let (rules,_,_,_)=owner.load_scenario(NativeScenarioRulesPrefix::NonCampaign(None),
        &IniFile::from_str("")).expect("trusted mobile Rules").into_parts();
    assert_eq!(rules.general.per_factory_queues,independent);
    descriptor.validate_countries(&rules).unwrap();
    let mut sim=Simulation::with_seed(0xB2B1);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
    let (w,h)={let terrain=sim.resolved_terrain().unwrap();(terrain.width(),terrain.height())};
    *sim.overlay_grid_mut_for_test()=Some(crate::sim::overlay_grid::OverlayGrid::new(w,h));
    if category==C::Ship {
        use crate::map::resolved_terrain::zone_class;
        use crate::rules::terrain_rules::LandType;
        let terrain=sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        // Dry variant has exactly one admissible Float cell: the paid
        // original occupies it, and the second yard has no water exit.
        for (cx,cy) in [(9u16,8u16),(21,20),(9,20)] {
            if dry_exit && (cx,cy)!=(9,8) {continue;}
            let cell=terrain.cell_mut_for_test(cx,cy).unwrap();
            cell.land_type=LandType::Water.as_index();
            cell.base_land_type=cell.land_type;
            cell.zone_type=zone_class::WATER;
            cell.ground_walk_blocked=true;
            cell.base_ground_walk_blocked=true;
            cell.speed_costs.foot=None;cell.speed_costs.track=None;cell.speed_costs.wheel=None;
            cell.speed_costs.float=Some(crate::util::native_x87::NativeF32Bits::ONE);
            cell.base_speed_costs=cell.speed_costs;
        }
        assert!(sim.rebuild_dynamic_navigation(&rules));
    }
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        &mut sim,&Default::default(),&rules,&descriptor);
    let factory=match category {C::Infantry=>"B2BBAR",C::Ship=>"B2BYARD",C::Aircraft=>"B2BAIR",_=>panic!("new mobile class")};
    let mut ids=Vec::new();
    // Unlike the naval/land exits, GetDockCellForObject first requires
    // MapClass::In_Bounds (Size diamond, not rectangular terrain storage).
    // The original (8,8) barracks and every stock fallback dock were outside
    // the arena's W=20 near diagonal. Keep only the infantry fixture inside.
    let origins=if category==C::Infantry {[(12,12),(20,20),(12,20)]}
        else {[(8,8),(20,20),(8,20)]};
    for (x,y) in origins.into_iter().take(count) {
        let id=sim.spawn_object(factory,"Player",x,y,0,&rules).expect("compatible factory");
        if category==C::Infantry {
            let entity=sim.entities().get(id).expect("authored barracks");
            let origin=(entity.position.rx() as i16,entity.position.ry() as i16);
            let preferred=(origin.0+1,origin.1+2);
            // 1x1 foundation, stock GDIBarracks preferred dock, no ExitCoord:
            // dock_exit_coordinate_and_facing moves each outside axis inward.
            let unlimbo=(origin.0,origin.1+1);
            assert_eq!(origin,(x as i16,y as i16));
            assert!(sim.map_cell_in_bounds(origin),"barracks outside native Size diamond");
            assert!(sim.map_cell_in_bounds(preferred),"preferred dock outside native Size diamond");
            assert!(sim.map_cell_in_bounds(unlimbo),"unlimbo outside native Size diamond");
            eprintln!("R26-B2b1-C1 infantry fixture: factory={id} origin={origin:?} preferred={preferred:?} expected_unlimbo={unlimbo:?} map_size={:?}",sim.map_size_diamond());
        }
        ids.push(id);
    }
    sim.spawn_object("B2BDUMMY","Computer1",25,5,0,&rules).unwrap();
    sim.resolve_type_handles(&rules);
    (owner,rules,sim,ids)
}
fn match_cheat_b2b_name(category:crate::sim::production::ProductionCategory)->&'static str {
    use crate::sim::production::ProductionCategory as C;
    match category {C::Infantry=>"B2BSOLDIER",C::Ship=>"B2BBOAT",C::Aircraft=>"B2BPLANE",_=>panic!("new mobile class")}
}
fn match_cheat_b2b_products(sim:&Simulation,category:crate::sim::production::ProductionCategory,
    include_limbo:bool)->Vec<u64> {
    let owner=sim.houses().order()[0];
    let mut ids:Vec<_>=sim.entities().ids_of_categories(|c|c==crate::map::entities::EntityCategory::from(category.object_category()))
        .into_iter().filter(|&id|sim.entities().get_with_status(id).is_some_and(|(e,status)|
            e.owner()==owner && sim.interner().resolve(e.type_ref())==match_cheat_b2b_name(category)
                && status.is_object_alive() && (include_limbo || !status.in_limbo()))).collect();
    ids.sort_unstable();ids
}
fn match_cheat_b2b_order(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,scope:&[u64]) {
    use crate::sim::{production,world::FrameEffects};
    let owner=sim.houses().order()[0];
    let name=match_cheat_b2b_name(category);
    if rules.general.per_factory_queues {
        production::queue_demand(sim,rules,owner,name,scope,false,&mut FrameEffects::default()).unwrap();
    } else {
        production::enqueue_by_type(sim,rules,owner,name,&mut FrameEffects::default(),false).unwrap();
    }
}
fn match_cheat_b2b_deliver(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,prior_count:usize) {
    use crate::sim::{production::{self,ProductionPlacement},world::FrameEffects};
    let owner=sim.houses().order()[0];
    for _ in 0..2400 {
        if match_cheat_b2b_products(sim,category,false).len()>prior_count {return;}
        if !rules.general.per_factory_queues && sim.production().factories()
            .owner_view(owner,category).is_some_and(|v|v.complete_object().is_some()) {
            production::place_production_with_overlays(sim,rules,owner,
                ProductionPlacement::Mobile{category},Some(rules.overlay_registry()),&mut FrameEffects::default()).unwrap();
            if match_cheat_b2b_products(sim,category,false).len()>prior_count {return;}
        }
        match_cheat_b2_tick(sim,rules);
    }
    panic!("native paid mobile production failed to deliver: {category:?}");
}
fn match_cheat_b2b_check(sim:&Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,expected:usize,free:usize)->Vec<u64> {
    let ids=match_cheat_b2b_products(sim,category,false);
    assert_eq!(ids.len(),expected);
    assert_eq!(match_cheat_b2b_products(sim,category,true),ids,"no orphan limbo product");
    let copies:Vec<_>=ids.iter().copied().filter(|id|sim.entities().get(*id).unwrap().is_match_free_clone()).collect();
    assert_eq!(copies.len(),free);
    for id in &ids {
        let refund=crate::sim::production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),rules,*id).unwrap();
        if copies.contains(id) {assert_eq!(refund,0);} else {assert!(refund>0);}
    }
    ids
}
#[test]
fn match_cheat_b2b_infantry_legacy_mask_and_stable_factory_order() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    for (mask,expected) in [(0,1),(P::CLONE_LAND,1),(P::CLONE_INFANTRY,2)] {
        let (_,rules,mut sim,factories)=match_cheat_b2b_fixture(C::Infantry,mask,false,3,Some(2),false);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2b_order(&mut sim,&rules,C::Infantry,&[]);
        match_cheat_b2b_deliver(&mut sim,&rules,C::Infantry,0);
        let ids=match_cheat_b2b_check(&sim,&rules,C::Infantry,expected,expected-1);
        let paid=before-sim.houses()[&owner].economy().available_money();
        assert_eq!(paid,540);
        if expected==2 {
            let copy=ids.iter().find(|id|sim.entities().get(**id).unwrap().is_match_free_clone()).unwrap();
            assert!(sim.entities().get(*copy).unwrap().has_live_contact_with(factories[1]),
                "the smaller compatible idle factory ID gets the last capacity");
            assert!(!sim.entities().get(*copy).unwrap().has_live_contact_with(factories[2]));
        }
        eprintln!("R26-B2b1 infantry: mask={mask} factories={factories:?} products={ids:?} paid={paid}, stable order and legacy isolation");
    }
}
#[test]
fn match_cheat_b2b_independent_infantry_native_completion() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    let (_,rules,mut sim,factories)=match_cheat_b2b_fixture(C::Infantry,P::CLONE_INFANTRY,true,2,None,false);
    let owner=sim.houses().order()[0];
    let before=sim.houses()[&owner].economy().available_money();
    match_cheat_b2b_order(&mut sim,&rules,C::Infantry,&[factories[0]]);
    match_cheat_b2b_deliver(&mut sim,&rules,C::Infantry,0);
    let ids=match_cheat_b2b_check(&sim,&rules,C::Infantry,2,1);
    assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
    for id in factories {
        assert!(sim.production().factories().player_building_view(id,C::Infantry)
            .is_none_or(|v|v.object.is_none()&&v.queue.is_empty()));
    }
    assert!(sim.production().demands().is_empty());
    eprintln!("R26-B2b1 independent infantry: products={ids:?} paid=540, no free holder");
}
#[test]
fn match_cheat_b2b_naval_water_and_refused_copy_cleanup() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::production::ProductionCategory as C;
    for dry in [false,true] {
        let (_,rules,mut sim,_)=match_cheat_b2b_fixture(C::Ship,P::CLONE_NAVAL,false,2,None,dry);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2b_order(&mut sim,&rules,C::Ship,&[]);
        let next=sim.next_stable_object_id();
        match_cheat_b2b_deliver(&mut sim,&rules,C::Ship,0);
        let expected=if dry{1}else{2};
        let ids=match_cheat_b2b_check(&sim,&rules,C::Ship,expected,expected-1);
        assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
        assert_eq!(sim.next_stable_object_id(),next+1,"one actual free constructor, even if exit refuses");
        let positions:Vec<_>=ids.iter().map(|id| {
            let e=sim.entities().get(*id).unwrap();
            let cell=sim.resolved_terrain().unwrap().cell(e.position.rx(),e.position.ry()).unwrap();
            assert_eq!(cell.land_type,LandType::Water.as_index());
            (e.position.rx(),e.position.ry())
        }).collect();
        if !dry {assert_ne!(positions[0],positions[1],"separate real naval exits");}
        if dry {assert!(sim.entities().get(next).is_none(),"failed limbo copy must be disposed");}
        for _ in 0..20 {match_cheat_b2_tick(&mut sim,&rules);}
        assert_eq!(sim.next_stable_object_id(),next+1,"no deferred repeat");
        assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
        eprintln!("R26-B2b1 naval: dry_exit={dry} products={ids:?} water_cells={positions:?} attempted_copy={next} paid=540, water only, no orphan/no repeat");
    }
}
#[test]
fn match_cheat_b2b_aircraft_native_docks_and_capacity() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    for independent in [false,true] {
        let (_,rules,mut sim,factories)=match_cheat_b2b_fixture(C::Aircraft,P::CLONE_AIRCRAFT,independent,2,None,false);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2b_order(&mut sim,&rules,C::Aircraft,&[factories[0]]);
        match_cheat_b2b_deliver(&mut sim,&rules,C::Aircraft,0);
        let ids=match_cheat_b2b_check(&sim,&rules,C::Aircraft,2,1);
        assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
        for factory in factories {
            let plane=ids.iter().find(|id|sim.entities().get(**id).unwrap().has_live_contact_with(factory))
                .expect("each real aircraft must have its own native radio dock");
            assert!(sim.entities().get(factory).unwrap().has_live_contact_with(*plane));
        }
        let third=if independent {
            production::queue_demand(&mut sim,&rules,owner,"B2BPLANE",&[],false,&mut FrameEffects::default())
        } else {
            production::enqueue_by_type(&mut sim,&rules,owner,"B2BPLANE",&mut FrameEffects::default(),false)
        };
        assert!(third.is_err(),"native PadAircraft capacity refuses a third paid order");
        eprintln!("R26-B2b1 aircraft: independent={independent} products={ids:?} paid=540, distinct docks, full capacity refuses");
    }
}
#[test]
fn match_cheat_b2b_profile_v3_and_old_v2_digest() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    let old=P::approve_with_land_vehicle_clones(0,"Player".into(),1,0,1,true).unwrap();
    assert_eq!(old.mobile_clone_mask(),P::CLONE_LAND);
    assert_eq!(old.audit(),"v2:0:Player:1:0:1:land_vehicle_clones");
    let (_,rules,_,_,_)=match_cheat_b2_world(true,false,false);
    assert_eq!(rules.simulation_config_hash(),0x85370524d20da193,"accepted B2a digest unchanged");
    let mask=P::CLONE_INFANTRY|P::CLONE_NAVAL|P::CLONE_AIRCRAFT;
    let profile=P::approve_with_mobile_clones(0,"Player".into(),1,0,1,mask).unwrap();
    assert_eq!(profile.audit(),"v3:0:Player:1:0:1:mobile_clones:14");
    assert!(!profile.land_vehicle_clones());
    let json=serde_json::to_string(&profile).unwrap();
    let decoded:P=serde_json::from_str(&json).unwrap();
    assert_eq!(decoded,profile);
    assert!(P::approve_with_mobile_clones(0,"Player".into(),1,0,1,16).is_err());
    assert!(serde_json::from_str::<P>(r#"{"seat":0,"owner":"Player","income":1,"opening_credits":0,"power":1,"additional_mobile_clones":1}"#).is_err());
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    assert!(descriptor.approve_match_cheat(P::approve_with_mobile_clones(1,"Computer1".into(),1,0,1,mask).unwrap()).is_err());
    descriptor.approve_match_cheat(profile).unwrap();
    assert!(descriptor.validate_match_cheat(crate::sim::scenario_session::ScenarioGameMode::Lan).is_err());
    eprintln!("R26-B2b1 profile: v2 digest retained; v3 mask={mask}; land not implied; unknown bits, computer and LAN denied");
}
#[test]
fn match_cheat_b2b_saved_mobile_profile_and_copy() {
    vera20k_util::test_fixture::on_game_stack(match_cheat_b2b_saved_mobile_profile_and_copy_body);
}
fn match_cheat_b2b_saved_mobile_profile_and_copy_body() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    for (category,mask) in [(C::Infantry,P::CLONE_INFANTRY),(C::Ship,P::CLONE_NAVAL),
        (C::Aircraft,P::CLONE_AIRCRAFT)] {
        let (mut owner,rules,mut sim,_)=match_cheat_b2b_fixture(category,mask,false,2,None,false);
        let house=sim.houses().order()[0];
        match_cheat_b2b_order(&mut sim,&rules,category,&[]);
        match_cheat_b2b_deliver(&mut sim,&rules,category,0);
        let ids=match_cheat_b2b_check(&sim,&rules,category,2,1);
        let money=sim.houses()[&house].economy().available_money();
        let digest=rules.simulation_config_hash();
        let (restored_rules,mut restored)=match_cheat_b2b_roundtrip(&mut owner,rules,&sim);
        assert_eq!(restored_rules.match_cheat().unwrap().mobile_clone_mask(),mask);
        assert_eq!(match_cheat_b2b_check(&restored,&restored_rules,category,2,1),ids);
        for _ in 0..20 {match_cheat_b2_tick(&mut restored,&restored_rules);}
        assert_eq!(match_cheat_b2b_check(&restored,&restored_rules,category,2,1),ids);
        assert_eq!(restored.houses()[&house].economy().available_money(),money);
        eprintln!("R26-B2b1 saved mobile: category={category:?} digest={digest:#x} products={ids:?} money={money}, v3 mask={mask} retained, no repeat");
    }
}

fn match_cheat_b2b_roundtrip(
    owner:&mut crate::rules::process_owner::NativeRulesProcessOwner,
    rules:crate::rules::ruleset::RuleSet,sim:&Simulation,
)->(crate::rules::ruleset::RuleSet,Simulation) {
    use crate::sim::{drivers::SimDrivers,snapshot::GameSnapshot};
    use crate::sim::snapshot::scenario_resources::{SavedScenarioResourcesRef,SavedMapMetadata};
    let digest=rules.simulation_config_hash();
    let speed=sim.terrain_speed_config().clone();
    let terrain=sim.resolved_terrain().unwrap().clone();
    let mut resources=crate::sim::runtime::SimResources::new(rules);
    resources.terrain_template=Some(terrain.clone());
    let source=crate::map::source::LoadedMapSource::Loose{
        cache_lease:Default::default(),path:"/nonexistent/b2.map".into(),payload_len:7,
        source_sha256:"b2-fixture".into(),
    };
    let saved=SavedScenarioResourcesRef::capture(
        &resources,owner.saved_scenario_rules().unwrap(),owner.fixed_art().content_hash(),
        terrain.capture_saved_template().unwrap(),
        SavedMapMetadata::capture(1,&source,&Default::default(),&Default::default(),
            &Default::default(),&[],&Default::default(),&Default::default(),
            &Default::default(),0,None,[-1,-1],false),
    );
    let local_view=crate::sim::snapshot::saved_local_view::SavedLocalView::new(
        [[0,0];4],Vec::new(),false,None,Default::default()).unwrap();
    let bytes=GameSnapshot::save_validated_with_presentation(
        sim,1,digest,"B2 native production checkpoint",0,&[],&[],None,None,Some(&local_view),Some(&saved)).unwrap();
    let mut snapshot=GameSnapshot::load_with_resources(&bytes).unwrap();
    let saved=snapshot.take_scenario_resources().unwrap();
    owner.use_personal_rules(Default::default());
    let restored_rules=owner.project_saved_scenario_rules(saved.processed_rules()).unwrap();
    assert_eq!(restored_rules.simulation_config_hash(),digest);
    assert!(restored_rules.match_cheat().unwrap().any_mobile_clones());
    snapshot.attach_drivers(SimDrivers{ext:Some(crate::sim::ext_modules::driver()),..SimDrivers::NONE});
    let mut restored=snapshot.restore_checkpoint_map_for_test(&restored_rules,
        restored_rules.overlay_registry(),terrain,speed).unwrap();
    restored.resolve_type_handles(&restored_rules);
    (restored_rules,restored)
}


#[test]
fn match_cheat_b2b_native_grinder_consumes_free_copy_without_credit() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    let (_,rules,mut sim,_)=match_cheat_b2b_fixture(C::Infantry,P::CLONE_INFANTRY,false,2,None,false);
    let owner=sim.houses().order()[0];
    let grinder=sim.spawn_object("B2BGRIND","Player",14,14,0,&rules).unwrap();
    sim.resolve_type_handles(&rules);
    match_cheat_b2b_order(&mut sim,&rules,C::Infantry,&[]);
    match_cheat_b2b_deliver(&mut sim,&rules,C::Infantry,0);
    let ids=match_cheat_b2b_check(&sim,&rules,C::Infantry,2,1);
    let free=*ids.iter().find(|id|sim.entities().get(**id).unwrap().is_match_free_clone()).unwrap();
    let original=*ids.iter().find(|id|**id!=free).unwrap();
    let quote=crate::sim::production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),&rules,original).unwrap();
    assert!(quote>0);
    for (id,refund) in [(free,0),(original,quote)] {
        let before=sim.houses()[&owner].economy().available_money();
        assert!(sim.foot_enter_grinder(id,&rules),"native grinder seek admitted");
        sim.apply_call_follow_ups_for_test(&rules);
        for _ in 0..2400 {
            if sim.entities().get(id).is_none(){break;}
            match_cheat_b2_tick(&mut sim,&rules);
        }
        assert!(sim.entities().get(id).is_none(),"native grinder must consume real product {id}");
        assert!(sim.entities().get(grinder).is_some());
        let credited=sim.houses()[&owner].economy().available_money()-before;
        assert_eq!(credited,refund);
        eprintln!("R26-B2b1 grinder: product={id} free={} credited={credited} consumed=true",id==free);
    }
}

#[test]
fn match_cheat_b2b_computer_explicit_native_factory_ai_completion() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production,world::FrameEffects};
    let profile=P::approve_with_computer_mobile_clones(1,"Computer1".into(),1,1,P::CLONE_LAND).unwrap();
    assert_eq!(profile.audit(),"v3:1:Computer1:1:0:1:computer_mobile_clones:1");
    let decoded:P=serde_json::from_str(&serde_json::to_string(&profile).unwrap()).unwrap();
    assert_eq!(decoded,profile);
    assert!(P::approve_with_computer_mobile_clones(1,"Computer1".into(),1,1,P::CLONE_INFANTRY).is_err());
    let mut invalid=match_cheat_b1_launch_fixture(false);
    assert!(invalid.approve_match_cheat(P::approve_with_computer_mobile_clones(
        0,"Player".into(),1,1,P::CLONE_LAND).unwrap()).is_err());

    let mut costs=Vec::new();
    for enabled in [false,true] {
        let mut descriptor=match_cheat_b1_launch_fixture(false);
        if enabled {descriptor.approve_match_cheat(profile.clone()).unwrap();}
        let ini=clear_ground_ini(
            "[General]\nBuildSpeed=0.1\n[IQ]\nProduction=100\n\
             [Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=B2AIFACT\n1=B2AIDUMMY\n\
             [VehicleTypes]\n0=B2AITANK\n\
             [B2AIFACT]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
             Factory=UnitType\nWeaponsFactory=yes\nTechLevel=1\n\
             [B2AIDUMMY]\nOwner=Americans,Russians\nStrength=1000\nFoundation=1x1\n\
             [B2AITANK]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\nMovementZone=Normal\n");
        let (_,rules)=match_cheat_rules(ini,descriptor.personal_rules().cloned().unwrap_or_default());
        descriptor.validate_countries(&rules).unwrap();
        let mut sim=Simulation::with_seed(0xB2B2);
        sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
        crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
        let (w,h)={let t=sim.resolved_terrain().unwrap();(t.width(),t.height())};
        *sim.overlay_grid_mut_for_test()=Some(crate::sim::overlay_grid::OverlayGrid::new(w,h));
        crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
            &mut sim,&Default::default(),&rules,&descriptor);
        sim.spawn_object("B2AIDUMMY","Player",25,5,0,&rules).unwrap();
        let first=sim.spawn_object("B2AIFACT","Computer1",8,8,0,&rules).unwrap();
        let second=sim.spawn_object("B2AIFACT","Computer1",20,20,0,&rules).unwrap();
        sim.resolve_type_handles(&rules);
        let owner=sim.houses().order()[1];
        let before=sim.houses()[&owner].economy().available_money();
        let held=production::start_one_stock_ai_vehicle_for_test(&mut sim,&rules,first,0,
            &mut FrameEffects::default()).expect("actual AI Factory_AI start");
        assert!(sim.entities().get_with_status(held).unwrap().1.in_limbo());
        let quote=sim.entities().get(held).unwrap().production_start_price();
        assert!(quote>0);
        assert_eq!(sim.production().factories().building_factory(first).unwrap().object().unwrap().entity_id,Some(held));
        for _ in 0..2400 {
            if sim.entities().get_with_status(held).is_some_and(|(_,status)|!status.in_limbo()) {break;}
            match_cheat_b2_tick(&mut sim,&rules);
        }
        let mut ids:Vec<_>=sim.entities().ids_of_categories(|c|c==crate::map::entities::EntityCategory::Unit)
            .into_iter().filter(|id|sim.entities().get_with_status(*id).is_some_and(|(e,status)|
                e.owner()==owner && sim.interner().resolve(e.type_ref())=="B2AITANK"
                    && status.is_object_alive() && !status.in_limbo())).collect();
        ids.sort_unstable();
        assert!(ids.contains(&held),"original native product actually exited");
        assert_eq!(ids.len(),if enabled{2}else{1});
        assert_eq!(ids.iter().filter(|id|sim.entities().get(**id).unwrap().is_match_free_clone()).count(),
            if enabled{1}else{0});
        if enabled {
            let copy=*ids.iter().find(|id|**id!=held).unwrap();
            assert!(sim.entities().get(copy).unwrap().has_live_contact_with(second));
            assert_eq!(production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),&rules,copy),Some(0));
        }
        let paid=before-sim.houses()[&owner].economy().available_money();
        assert_eq!(paid,quote);
        costs.push(paid);
        assert!(sim.production().factories().building_factory(first).is_none());
        assert!(sim.production().factories().building_factory(second).is_none());
        eprintln!("R26-B2b1 computer Factory_AI: enabled={enabled} held={held} products={ids:?} paid={paid}, no extra paid holder");
    }
    assert_eq!(costs[0],costs[1],"same native AI paid cost with clone OFF and ON");
}

fn match_cheat_b2b2_fixture(
    category:crate::sim::production::ProductionCategory, mask:u8,
    independent:bool, count:usize, computer:bool, docks:u8, vat:bool,
)->(crate::rules::process_owner::NativeRulesProcessOwner,
    crate::rules::ruleset::RuleSet,Simulation,Vec<u64>) {
    use crate::rules::personal_rules::{MatchCheatProfile,PersonalRules};
    use crate::rules::process_owner::{NativeRulesProcessOwner,NativeScenarioRulesPrefix};
    use crate::sim::production::ProductionCategory as C;
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    if mask!=0 {
        let profile=if computer {
            MatchCheatProfile::approve_with_computer_class_clones(1,"Computer1".into(),1,1,mask)
        } else {
            MatchCheatProfile::approve_with_mobile_clones(0,"Player".into(),1,0,1,mask)
        }.unwrap();
        descriptor.approve_match_cheat(profile).unwrap();
    }
    let mut personal:PersonalRules=descriptor.personal_rules().cloned().unwrap_or_default();
    personal.set_per_factory_queues(independent);
    descriptor.set_personal_rules(personal.clone());
    assert!(!computer || !independent);
    let house_name=if computer {"Computer1"} else {"Player"};
    let other_name=if computer {"Player"} else {"Computer1"};
    let mut ini=clear_ground_ini(&format!(
        "[General]\nBuildSpeed=0.1\nSeparateAircraft=yes\nPadAircraft=B2BPLANE\nRefundPercent=50%\nRepairStep=10\nRepairPercent=25%\n[IQ]\nProduction=100\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [BuildingTypes]\n0=B2BBAR\n1=B2BYARD\n2=B2BAIR\n3=B2BGRIND\n4=B2BDUMMY\n5=B2BVAT\n6=B2BLAND\n7=B2BDEPOT\n\
         [InfantryTypes]\n0=B2BSOLDIER\n[VehicleTypes]\n0=B2BBOAT\n1=B2BTANK\n[AircraftTypes]\n0=B2BPLANE\n\
         [B2BBAR]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=InfantryType\nGDIBarracks=yes\n\
         [B2BYARD]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=UnitType\nWeaponsFactory=yes\nNaval=yes\n\
         [B2BAIR]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=AircraftType\nHelipad=yes\nUnitReload=yes\nNumberOfDocks={docks}\n\
         [B2BGRIND]\nOwner=Americans,Russians\nStrength=1000\nGrinding=yes\n\
         [B2BDUMMY]\nOwner=Americans,Russians\nStrength=1000\n\
         [B2BSOLDIER]\nOwner=Americans,Russians\nStrength=100\nSpeed=4\nCost=540\nSoylent=270\nTechLevel=1\n\
         SpeedType=Foot\nLocomotor={{4A582744-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Infantry\n\
         [B2BVAT]\nOwner=Americans,Russians\nStrength=1000\nCloning=yes\n\
         [B2BLAND]\nOwner=Americans,Russians\nStrength=1000\nTechLevel=1\nFactory=UnitType\nWeaponsFactory=yes\n\
         [B2BDEPOT]\nOwner=Americans,Russians\nStrength=1000\nUnitRepair=yes\nNumberOfDocks=1\n\
         [B2BTANK]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\n\
         Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Normal\n\
         [B2BBOAT]\nOwner=Americans,Russians\nStrength=300\nSpeed=4\nCost=540\nTechLevel=1\nNaval=yes\n\
         SpeedType=Float\nLocomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\nMovementZone=Water\n\
         [B2BPLANE]\nOwner=Americans,Russians\nStrength=150\nSpeed=14\nCost=540\nTechLevel=1\nAmmo=1\n\
         Landable=yes\nAirportBound=yes\nFighter=yes\nPrimary=B2BGUN\nDock=B2BAIR\n\
         Locomotor={{4A582746-9839-11D1-B709-00A024DDAFD1}}\n\
         [B2BGUN]\nDamage=10\nRange=6\nROF=60\nProjectile=B2BSHOT\nWarhead=B2BWH\n\
         [B2BSHOT]\nROT=0\n[B2BWH]\nVerses=100%\n"
    ));
    let mut art=IniFile::from_str("[B2BBAR]\nFoundation=1x1\n[B2BYARD]\nFoundation=1x1\n\
        [B2BAIR]\nFoundation=3x2\nDockingOffset0=0,-128,0\nDockingOffset1=0,128,0\n\
        [B2BGRIND]\nFoundation=1x1\n[B2BDUMMY]\nFoundation=1x1\n[B2BVAT]\nFoundation=1x1\n[B2BLAND]\nFoundation=1x1\n[B2BDEPOT]\nFoundation=3x2\nDockingOffset0=0,0,0\n");
    // The depot test needs a stock odd-cell foundation: an even-height
    // 3x2 centre is 128 leptons from the nearest cell centre, outside the
    // ordinary Drive depot's <100 service radius. Match the stock GADEPT
    // 3x3 geometry; retain the other fixtures' original ART.
    let repair_scene=category==C::Vehicle && computer;
    if repair_scene {
        // Stock GADEPT and NADEPT use NumberImpassableRows=1 (see
        // building_repair.depot_waiters.json). The reader default -1
        // keeps the building occupant as a blocker even for UnitRepair.
        // Restore the native blocked first strip and open service strip.
        ini.merge(&IniFile::from_str("[B2BDEPOT]\nHasStupidGuardMode=false\nNumberImpassableRows=1\n[B2BLAND]\nExitCoord=512,256,0\n"));
        // Use the stock GAWEAP bay/Drive track geometry for this test
        // that needs products to actually leave their factories before
        // visiting a different structure. Other category tests need
        // only their own delivery witnesses.
        art.merge(&IniFile::from_str("[B2BDEPOT]\nFoundation=3x3\n[B2BLAND]\nFoundation=5x3\n"));
    }
    let mut owner=NativeRulesProcessOwner::from_cold_start_sources(
        ini,None,art.clone(),std::sync::Arc::default(),Default::default()).unwrap();
    owner.use_personal_rules(personal);
    let (mut rules,_,_,_)=owner.load_scenario(NativeScenarioRulesPrefix::NonCampaign(None),
        &IniFile::from_str("")).expect("trusted mobile Rules").into_parts();
    // Scenario processing owns Foundation, but the normal app/headless
    // asset-binding step owns the actual DockingOffset array. Without it
    // B2b2's declared offsets never reached the live rules (pads=[]).
    if (category==C::Aircraft && docks>1) || repair_scene {
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    }
    if category==C::Aircraft && docks>1 {
        let airfield=rules.object("B2BAIR").expect("resolved airfield");
        let pads:Vec<_>=airfield.pads.iter().map(|p|p.lepton_offset).collect();
        assert_eq!(pads,vec![(0,-128,0),(0,128,0)],"native ART pad projection");
        eprintln!("R26-B2b2-C2 bound airfield ART: pads={pads:?}");
    }
    if repair_scene {
        let depot=rules.object("B2BDEPOT").expect("resolved repair depot");
        let pads:Vec<_>=depot.pads.iter().map(|p|p.lepton_offset).collect();
        assert_eq!(pads,vec![(0,0,0)],"native depot ART pad projection");
        assert!(depot.unit_repair && !depot.has_stupid_guard_mode,
            "stock repair depot must execute its Guard service scan");
        assert_eq!(depot.foundation,"3x3");
        assert_eq!(depot.number_impassable_rows,1,"stock depot service strip");
        eprintln!("R26-B2b2-C5 depot entry rules: NumberImpassableRows={}",depot.number_impassable_rows);
        let factory=rules.object("B2BLAND").expect("resolved land factory");
        assert_eq!(factory.foundation,"5x3");
        assert_eq!(factory.exit_coord,Some((512,256,0)));
        eprintln!("R26-B2b2-C3 fixture: depot UnitRepair=true HasStupidGuardMode=false; factory foundation=5x3 ExitCoord={:?}",factory.exit_coord);
    }
    assert_eq!(rules.general.per_factory_queues,independent);
    descriptor.validate_countries(&rules).unwrap();
    let mut sim=Simulation::with_seed(0xB2B1);
    sim.install_session_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flat_ground(&mut sim,&rules);
    let (w,h)={let terrain=sim.resolved_terrain().unwrap();(terrain.width(),terrain.height())};
    *sim.overlay_grid_mut_for_test()=Some(crate::sim::overlay_grid::OverlayGrid::new(w,h));
    if category==C::Ship {
        use crate::map::resolved_terrain::zone_class;
        use crate::rules::terrain_rules::LandType;
        let terrain=sim.resolved_terrain_mut_for_test().as_mut().unwrap();
        // Native water exit cells for the two stock yards.
        for (cx,cy) in [(9u16,8u16),(21,20),(9,20)] {
            let cell=terrain.cell_mut_for_test(cx,cy).unwrap();
            cell.land_type=LandType::Water.as_index();
            cell.base_land_type=cell.land_type;
            cell.zone_type=zone_class::WATER;
            cell.ground_walk_blocked=true;
            cell.base_ground_walk_blocked=true;
            cell.speed_costs.foot=None;cell.speed_costs.track=None;cell.speed_costs.wheel=None;
            cell.speed_costs.float=Some(crate::util::native_x87::NativeF32Bits::ONE);
            cell.base_speed_costs=cell.speed_costs;
        }
        assert!(sim.rebuild_dynamic_navigation(&rules));
    }
    crate::sim::scenario_bootstrap::initialize_skirmish_launch_houses(
        &mut sim,&Default::default(),&rules,&descriptor);
    let factory=match category {C::Infantry=>"B2BBAR",C::Ship=>"B2BYARD",C::Aircraft=>"B2BAIR",C::Vehicle=>"B2BLAND",_=>panic!("new mobile class")};
    let mut ids=Vec::new();
    let origins=if matches!(category,C::Infantry|C::Vehicle) {[(12,12),(20,20),(12,20)]}
        else {[(8,8),(20,20),(8,20)]};
    for (x,y) in origins.into_iter().take(count) {
        let id=sim.spawn_object(factory,house_name,x,y,0,&rules).expect("compatible factory");
        if category==C::Infantry {
            assert!(sim.map_cell_in_bounds((x as i16+1,y as i16+2)));
        }
        ids.push(id);
    }
    sim.spawn_object("B2BDUMMY",other_name,25,5,0,&rules).unwrap();
    if vat {
        assert_eq!(category,C::Infantry);
        sim.spawn_object("B2BVAT",house_name,22,12,0,&rules).expect("stock cloning vat");
    }
    sim.resolve_type_handles(&rules);
    (owner,rules,sim,ids)
}

fn match_cheat_b2b2_products(sim:&Simulation,category:crate::sim::production::ProductionCategory,
    computer:bool,limbo:bool)->Vec<u64> {
    use crate::sim::production::ProductionCategory as C;
    let owner=sim.houses().order()[if computer{1}else{0}];
    let name=if category==C::Vehicle {"B2BTANK"} else {match_cheat_b2b_name(category)};
    let mut ids:Vec<_>=sim.entities().ids_of_categories(|c|c==crate::map::entities::EntityCategory::from(category.object_category()))
        .into_iter().filter(|id|sim.entities().get_with_status(*id).is_some_and(|(e,status)|
            e.owner()==owner && sim.interner().resolve(e.type_ref())==name
                && status.is_object_alive() && (limbo || !status.in_limbo()))).collect();
    ids.sort_unstable();ids
}

fn match_cheat_b2b2_check(sim:&Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,computer:bool,expected:usize,free:usize)->Vec<u64> {
    let ids=match_cheat_b2b2_products(sim,category,computer,false);
    assert_eq!(ids.len(),expected);
    assert_eq!(match_cheat_b2b2_products(sim,category,computer,true),ids,"no orphan held product");
    let copies:Vec<_>=ids.iter().copied().filter(|id|sim.entities().get(*id).unwrap().is_match_free_clone()).collect();
    assert_eq!(copies.len(),free);
    for id in ids.iter().copied() {
        let refund=crate::sim::production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),rules,id).unwrap();
        if copies.contains(&id) {assert_eq!(refund,0);} else {assert!(refund>0);}
    }
    ids
}

fn match_cheat_b2b2_ai_deliver(sim:&mut Simulation,rules:&crate::rules::ruleset::RuleSet,
    category:crate::sim::production::ProductionCategory,source:u64)->u64 {
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    let held=production::start_one_stock_ai_mobile_for_test(sim,rules,source,category,
        if category==C::Vehicle{1}else{0},&mut FrameEffects::default()).expect("native stock Factory_AI start");
    assert!(sim.entities().get_with_status(held).unwrap().1.in_limbo());
    assert_eq!(sim.production().factories().building_factory(source).unwrap().object().unwrap().entity_id,Some(held));
    for _ in 0..2400 {
        if sim.entities().get_with_status(held).is_some_and(|(_,status)|!status.in_limbo()) {break;}
        match_cheat_b2_tick(sim,rules);
    }
    assert!(sim.entities().get_with_status(held).is_some_and(|(_,status)|!status.in_limbo()&&status.is_object_alive()),
        "native paid stock product {held} did not deliver");
    assert!(sim.production().factories().building_factory(source).is_none());
    held
}

fn match_cheat_b2b2_ai_class(category:crate::sim::production::ProductionCategory,mask:u8) {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    for enabled in [false,true] {
        let (_,rules,mut sim,factories)=match_cheat_b2b2_fixture(category,if enabled{mask}else{0},false,2,true,1,false);
        let house=sim.houses().order()[1];
        let before=sim.houses()[&house].economy().available_money();
        let held=match_cheat_b2b2_ai_deliver(&mut sim,&rules,category,factories[0]);
        let ids=match_cheat_b2b2_check(&sim,&rules,category,true,if enabled{2}else{1},if enabled{1}else{0});
        assert!(ids.contains(&held));
        assert_eq!(before-sim.houses()[&house].economy().available_money(),540);
        assert!(sim.production().factories().building_factory(factories[1]).is_none());
        let positions:Vec<_>=ids.iter().map(|id|{
            let e=sim.entities().get(*id).unwrap();
            (e.position.rx(),e.position.ry())
        }).collect();
        if enabled {
            let copy=*ids.iter().find(|id|**id!=held).unwrap();
            if category==C::Ship {
                for (x,y) in &positions {
                    assert_eq!(sim.resolved_terrain().unwrap().cell(*x,*y).unwrap().land_type,
                        crate::rules::terrain_rules::LandType::Water.as_index());
                }
                assert_ne!(positions[0],positions[1]);
            } else {
                assert!(sim.entities().get(copy).unwrap().has_live_contact_with(factories[1]));
            }
        }
        if enabled {
            let profile=rules.match_cheat().unwrap();
            assert!(profile.computer_mobile_clones());
            assert_eq!(profile.mobile_clone_mask(),mask);
            assert_eq!(serde_json::from_str::<P>(&serde_json::to_string(profile).unwrap()).unwrap(),*profile);
        }
        eprintln!("R26-B2b2 stock computer: category={category:?} enabled={enabled} held={held} products={ids:?} positions={positions:?} paid=540 mask={mask}");
    }
}

#[test]
fn match_cheat_b2b2_computer_infantry_native_completion() {
    match_cheat_b2b2_ai_class(crate::sim::production::ProductionCategory::Infantry,
        crate::rules::personal_rules::MatchCheatProfile::CLONE_INFANTRY);
}
#[test]
fn match_cheat_b2b2_computer_naval_native_completion() {
    match_cheat_b2b2_ai_class(crate::sim::production::ProductionCategory::Ship,
        crate::rules::personal_rules::MatchCheatProfile::CLONE_NAVAL);
}
#[test]
fn match_cheat_b2b2_computer_aircraft_native_completion() {
    match_cheat_b2b2_ai_class(crate::sim::production::ProductionCategory::Aircraft,
        crate::rules::personal_rules::MatchCheatProfile::CLONE_AIRCRAFT);
}

#[test]
fn match_cheat_b2b2_partial_airfield_two_paid_completions() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    for independent in [false,true] {
        let (_,rules,mut sim,factories)=match_cheat_b2b2_fixture(C::Aircraft,P::CLONE_AIRCRAFT,independent,2,false,2,false);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        for n in 1..=2 {
            match_cheat_b2b_order(&mut sim,&rules,C::Aircraft,&[factories[0]]);
            match_cheat_b2b_deliver(&mut sim,&rules,C::Aircraft,(n-1)*2);
            let actual=match_cheat_b2b2_products(&sim,C::Aircraft,false,true);
            eprintln!("R26-B2b2-C1 docks: independent={independent} order={n} all_products={actual:?} live={:?}",
                match_cheat_b2b2_products(&sim,C::Aircraft,false,false));
            for &id in &actual {
                let (e,status)=sim.entities().get_with_status(id).unwrap();
                let p=crate::sim::movement::ground_pose::object_get_coords(e,status.on_bridge(),sim.resolved_terrain());
                let linked:Vec<_>=factories.iter().copied().filter(|f|e.has_live_contact_with(*f)).collect();
                eprintln!("R26-B2b2-C1 aircraft: id={id} free={} limbo={} xyz=({},{},{}) linked={linked:?}",
                    e.is_match_free_clone(),status.in_limbo(),p.x,p.y,p.z);
            }
            let ids=match_cheat_b2b2_check(&sim,&rules,C::Aircraft,false,n*2,n);
            assert_eq!(before-sim.houses()[&owner].economy().available_money(),540*n as i32);
            let mut coords=Vec::new();
            for &factory in &factories {
                let mut linked=Vec::new();
                for &id in &ids {
                    let e=sim.entities().get(id).unwrap();
                    if e.has_live_contact_with(factory) {
                        assert!(sim.entities().get(factory).unwrap().has_live_contact_with(id));
                        let p=crate::sim::movement::ground_pose::object_get_coords(e,false,sim.resolved_terrain());
                        coords.push((p.x,p.y));linked.push(id);
                    }
                }
                assert_eq!(linked.len(),n);
                eprintln!("R26-B2b2 docks: independent={independent} paid_orders={n} factory={factory} contacts={linked:?}");
            }
            coords.sort_unstable();coords.dedup();
            assert_eq!(coords.len(),n*2,"native pad positions do not overlap");
            eprintln!("R26-B2b2 docks: products={ids:?} distinct_xy={coords:?} total_paid={}",540*n);
        }
        let third=if independent {
            production::queue_demand(&mut sim,&rules,owner,"B2BPLANE",&[],false,&mut FrameEffects::default())
        } else {
            production::enqueue_by_type(&mut sim,&rules,owner,"B2BPLANE",&mut FrameEffects::default(),false)
        };
        assert!(third.is_err(),"all four native pads full");
    }
}

#[test]
fn match_cheat_b2b2_stock_vat_only_paid_original_triggers_native_copy() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    for enabled in [false,true] {
        let (_,rules,mut sim,_)=match_cheat_b2b2_fixture(C::Infantry,if enabled{P::CLONE_INFANTRY}else{0},false,2,false,1,true);
        let owner=sim.houses().order()[0];
        let before=sim.houses()[&owner].economy().available_money();
        match_cheat_b2b_order(&mut sim,&rules,C::Infantry,&[]);
        match_cheat_b2b_deliver(&mut sim,&rules,C::Infantry,0);
        let ids=match_cheat_b2b2_products(&sim,C::Infantry,false,false);
        assert_eq!(ids.len(),if enabled{3}else{2},"one native vat copy, not one per match copy");
        assert_eq!(match_cheat_b2b2_products(&sim,C::Infantry,false,true),ids);
        assert_eq!(ids.iter().filter(|id|sim.entities().get(**id).unwrap().is_match_free_clone()).count(),if enabled{1}else{0});
        assert_eq!(before-sim.houses()[&owner].economy().available_money(),540);
        for _ in 0..20 {match_cheat_b2_tick(&mut sim,&rules);}
        assert_eq!(match_cheat_b2b2_products(&sim,C::Infantry,false,false),ids);
        eprintln!("R26-B2b2 native vat: enabled={enabled} products={ids:?} paid=540 stock_vat_copies=1 no_recursive_copy");
    }
}

#[test]
fn match_cheat_b2b2_computer_profile_and_saved_mobile_products() {
    vera20k_util::test_fixture::on_game_stack(match_cheat_b2b2_computer_profile_and_saved_mobile_products_body);
}
fn match_cheat_b2b2_computer_profile_and_saved_mobile_products_body() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::production::ProductionCategory as C;
    let mask=P::CLONE_INFANTRY|P::CLONE_NAVAL|P::CLONE_AIRCRAFT;
    let profile=P::approve_with_computer_class_clones(1,"Computer1".into(),1,1,mask).unwrap();
    assert_eq!(profile.audit(),"v3:1:Computer1:1:0:1:computer_mobile_clones:14");
    assert!(!profile.land_vehicle_clones());
    assert!(P::approve_with_computer_class_clones(1,"Computer1".into(),1,1,0).is_err());
    assert!(P::approve_with_computer_class_clones(1,"Computer1".into(),1,1,16).is_err());
    let mut invalid=match_cheat_b1_launch_fixture(false);
    assert!(invalid.approve_match_cheat(P::approve_with_computer_class_clones(0,"Player".into(),1,1,mask).unwrap()).is_err());
    let mut descriptor=match_cheat_b1_launch_fixture(false);
    descriptor.approve_match_cheat(profile).unwrap();
    assert!(descriptor.validate_match_cheat(crate::sim::scenario_session::ScenarioGameMode::Lan).is_err());
    for (category,bit) in [(C::Infantry,P::CLONE_INFANTRY),(C::Ship,P::CLONE_NAVAL),(C::Aircraft,P::CLONE_AIRCRAFT)] {
        let (mut owner,rules,mut sim,factories)=match_cheat_b2b2_fixture(category,bit,false,2,true,1,false);
        let house=sim.houses().order()[1];
        match_cheat_b2b2_ai_deliver(&mut sim,&rules,category,factories[0]);
        let ids=match_cheat_b2b2_check(&sim,&rules,category,true,2,1);
        let money=sim.houses()[&house].economy().available_money();
        let digest=rules.simulation_config_hash();
        let (restored_rules,mut restored)=match_cheat_b2b_roundtrip(&mut owner,rules,&sim);
        let approved=restored_rules.match_cheat().unwrap();
        assert!(approved.computer_mobile_clones());
        assert_eq!(approved.mobile_clone_mask(),bit);
        for _ in 0..20 {match_cheat_b2_tick(&mut restored,&restored_rules);}
        assert_eq!(match_cheat_b2b2_check(&restored,&restored_rules,category,true,2,1),ids);
        assert_eq!(restored.houses()[&house].economy().available_money(),money);
        eprintln!("R26-B2b2 saved computer: category={category:?} digest={digest:#x} mask={bit} ids={ids:?} money={money} no repeat");
    }
}

#[test]
fn match_cheat_b2b2_computer_busy_infantry_holder_preserved() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    let (_,rules,mut sim,factories)=match_cheat_b2b2_fixture(C::Infantry,P::CLONE_INFANTRY,false,2,true,1,false);
    let first=production::start_one_stock_ai_mobile_for_test(&mut sim,&rules,factories[0],C::Infantry,0,&mut FrameEffects::default()).unwrap();
    for _ in 0..12 {match_cheat_b2_tick(&mut sim,&rules);}
    let second=production::start_one_stock_ai_mobile_for_test(&mut sim,&rules,factories[1],C::Infantry,0,&mut FrameEffects::default()).unwrap();
    assert_ne!(first,second);
    for _ in 0..2400 {
        if sim.entities().get_with_status(first).is_some_and(|(_,status)|!status.in_limbo()) {break;}
        match_cheat_b2_tick(&mut sim,&rules);
    }
    assert_eq!(match_cheat_b2b2_products(&sim,C::Infantry,true,false),vec![first]);
    assert_eq!(match_cheat_b2b2_products(&sim,C::Infantry,true,true),vec![first,second]);
    let retained=sim.production().factories().building_factory(factories[1]).unwrap();
    assert_eq!(retained.object().unwrap().entity_id,Some(second));
    assert!(sim.entities().get_with_status(second).unwrap().1.in_limbo());
    assert!(!sim.entities().get(first).unwrap().is_match_free_clone());
    eprintln!("R26-B2b2 busy computer: first={first} second_paid_holder={second} retained, no free product");
}

#[test]
fn match_cheat_b2b2_computer_repair_sale_actual_credit() {
    use crate::rules::personal_rules::MatchCheatProfile as P;
    use crate::sim::{production::{self,ProductionCategory as C},world::FrameEffects};
    use crate::sim::combat::{EntityDamageEvent,ReceiverCallFlags,TargetKind};
    use crate::sim::mission::MissionType;
    use crate::sim::movement::infantry_entry::{InfantryEntryArgs,EntryQueryMode};
    let (_,rules,mut sim,factories)=match_cheat_b2b2_fixture(C::Vehicle,P::CLONE_LAND,false,2,true,1,false);
    let owner=sim.houses().order()[1];
    let depot=sim.spawn_object("B2BDEPOT","Computer1",14,17,0,&rules).expect("stock repair depot");
    sim.resolve_type_handles(&rules);
    let pad=crate::sim::movement::building_dock_coordinate(sim.entities(),depot,None,
        sim.resolved_terrain(),&rules,sim.interner()).expect("native depot pad");
    assert_eq!((pad.x.rem_euclid(256),pad.y.rem_euclid(256)),(128,128),
        "stock Drive repair pad must be at a cell centre");
    assert!(sim.map_cell_in_bounds(((pad.x/256) as i16,(pad.y/256) as i16)));
    eprintln!("R26-B2b2-C2 depot pad: id={depot} xyz=({},{},{})",pad.x,pad.y,pad.z);
    let money_before_production=sim.houses()[&owner].economy().available_money();
    let original=match_cheat_b2b2_ai_deliver(&mut sim,&rules,C::Vehicle,factories[0]);
    assert_eq!(money_before_production-sim.houses()[&owner].economy().available_money(),540);
    let ids=match_cheat_b2b2_check(&sim,&rules,C::Vehicle,true,2,1);
    let copy=*ids.iter().find(|id|**id!=original).unwrap();
    // ExitObject::Placed proves Unlimbo, not that the factory door /
    // ForceTrack / radio clearance sequence has completed. A Repair
    // command during that sequence may be queued by the factory exit
    // arm or overwritten by Mission_Unload's initial Guard assignment.
    // Require actual native release and settled navigation before
    // damage or a new order; do not clear any contacts or force a move.
    let money_after_production=sim.houses()[&owner].economy().available_money();
    let initial_positions:Vec<_>=ids.iter().map(|&id|{
        let (e,status)=sim.entities().get_with_status(id).expect("delivered product");
        let p=crate::sim::movement::ground_pose::object_get_coords(e,status.on_bridge(),sim.resolved_terrain());
        (id,(p.x,p.y))
    }).collect();
    eprintln!("R26-B2b2-C4 identities: paid={original} free={copy} initial={initial_positions:?}");
    // MissionType::AreaGuard = 11 is a native stationary AI post, not
    // Unload (=16). The Foot idle selector keeps Guard OR AreaGuard,
    // and computer Find_Path fallback can also select AreaGuard. Neither
    // label alone establishes a successful exit. Require displacement,
    // actual locomotor stop, no destination/queued mission and both
    // radio/tether endpoints released; keep the factory Guard gate.
    let released=|sim:&Simulation| {
        initial_positions.iter().all(|&(id,initial)|sim.entities().get_with_hot(id).is_some_and(|(e,hot)| {
            let p=crate::sim::movement::ground_pose::object_get_coords(e,hot.status().on_bridge(),sim.resolved_terrain());
            hot.status().is_object_alive() && !hot.status().in_limbo()
                && (p.x,p.y)!=initial
                && e.seldom.radio_contacts.is_empty() && e.seldom.tether.partner().is_none()
                && e.navigation.nav_com().is_none()
                && crate::sim::movement::motion_query::is_moving(e)==Some(false)
                && matches!(hot.mission().current().known(),Some(MissionType::Guard|MissionType::AreaGuard))
                && hot.mission().queued()==crate::sim::mission::MissionId::NONE
        }))
        && factories.iter().all(|id|sim.entities().get_with_hot(*id).is_some_and(|(e,hot)|
            e.seldom.radio_contacts.is_empty() && e.seldom.tether.partner().is_none()
                && hot.mission().current().known()==Some(MissionType::Guard)
                && hot.mission().queued()==crate::sim::mission::MissionId::NONE))
    };
    for step in 0..2400 {
        if released(&sim) {break;}
        if step%100==0 {
            for &id in ids.iter().chain(factories.iter()) {
                let (e,hot)=sim.entities().get_with_hot(id).expect("native release actor");
                let p=crate::sim::movement::ground_pose::object_get_coords(e,hot.status().on_bridge(),sim.resolved_terrain());
                let contacts:Vec<_>=e.seldom.radio_contacts.iter_live().collect();
                eprintln!("R26-B2b2-C3 factory clearance: step={step} id={id} mission={} queued={} handler={} xyz=({},{},{}) contacts={contacts:?} tether={:?} nav={:?} moving={:?}",
                    hot.mission().current().raw(),hot.mission().queued().raw(),hot.mission().handler_state(),
                    p.x,p.y,p.z,e.seldom.tether.partner(),e.navigation.nav_com(),
                    crate::sim::movement::motion_query::is_moving(e));
            }
        }
        assert!(sim.advance_tick(&[],Some(&rules),None,Some(rules.overlay_registry()),67).frame_committed);
    }
    assert!(released(&sim),"both native factory exits must fully release their products before Repair");
    assert_eq!(match_cheat_b2b2_check(&sim,&rules,C::Vehicle,true,2,1),ids);
    assert_eq!(sim.houses()[&owner].economy().available_money(),money_after_production);
    eprintln!("R26-B2b2-C3 factory clearance complete: frame={} products={ids:?} factories={factories:?} money={money_after_production}",sim.session().binary_frame());
    for &(id,initial) in &initial_positions {
        let (e,hot)=sim.entities().get_with_hot(id).expect("released product");
        let p=crate::sim::movement::ground_pose::object_get_coords(e,hot.status().on_bridge(),sim.resolved_terrain());
        eprintln!("R26-B2b2-C4 released: id={id} free={} initial={initial:?} final=({},{}) mission={:?} moving={:?} contacts_empty={} tether={:?} nav={:?}",
            e.is_match_free_clone(),p.x,p.y,hot.mission().current().known(),
            crate::sim::movement::motion_query::is_moving(e),e.seldom.radio_contacts.is_empty(),
            e.seldom.tether.partner(),e.navigation.nav_com());
    }
    // Read the same native Can_Enter_Cell receiver used by path search.
    // Both probes refer to real in-bounds cells, not a supplied oracle
    // answer, and do not assign a destination or modify occupancy.
    let pad_cell=((pad.x/256) as i16,(pad.y/256) as i16);
    let depot_nw={
        let e=sim.entities().get(depot).expect("live depot");
        (e.position.rx() as i16,e.position.ry() as i16)
    };
    for id in [copy,original] {
        let entry=sim.entry_reads(&rules);
        let blocked=entry.mover_can_enter(id,depot_nw,InfantryEntryArgs::REPAIR,EntryQueryMode::CheckLocomotor);
        let pad_result=entry.mover_can_enter(id,pad_cell,InfantryEntryArgs::REPAIR,EntryQueryMode::CheckLocomotor);
        eprintln!("R26-B2b2-C5 depot entry: product={id} stage=before_order nw={depot_nw:?} result={blocked:?} pad={pad_cell:?} result={pad_result:?}");
        // The native depot sale's useless latch is the declared scene
        // input. This is not a claim that a tank naturally becomes a
        // useless harvester. Real damage, Repair order, contact, service,
        // On_Sold and removal/credit are required; no direct sale call.
        sim.entities_mut_for_test().get_mut(id).unwrap().set_useless(true);
        // Rules owns WarheadType allocation. The synthetic world's
        // intern_rule_type_ids only interns techno/superweapon names;
        // direct damage fixtures must intern a resolved warhead explicitly.
        assert!(rules.warhead("B2BWH").is_some(),"resolved damage warhead");
        let wh=sim.interner_mut_for_test().intern("B2BWH");
        assert_eq!(sim.interner().get("B2BWH"),Some(wh));
        eprintln!("R26-B2b2-C1 repair: product={id} warhead=B2BWH resolved/interned");
        sim.commit_direct_damage_receiver(&rules,Some(rules.overlay_registry()),
            EntityDamageEvent::direct_receiver(id,75,0,0,None,wh,
                ReceiverCallFlags{ignore_defenses:true,arg6:false}),
            &mut FrameEffects::default());
        assert!(sim.entities().health(id).unwrap().current()<300);
        let quote=production::techno_refund(sim.entities(),sim.interner(),sim.session(),sim.houses(),&rules,id).unwrap();
        if id==copy {assert_eq!(quote,0);} else {assert!(quote>0);}
        let before=sim.houses()[&owner].economy().credits();
        let spent_before=sim.houses()[&owner].economy().spent_credits();
        let command=Command::clicked_mission(id,MissionType::Repair,TargetKind::Entity(depot));
        let record=sim.encode_megamission_record(owner,&command).expect("native Repair record");
        let directed=sim.decode_native_command_record(&record,sim.session().tick())
            .expect("native Repair record decodes");
        assert!(sim.advance_tick(&[directed],Some(&rules),None,Some(rules.overlay_registry()),67).frame_committed);
        let mut contact_seen=false;
        let mut service_seen=false;
        let mut previous=None;
        for step in 0..2400 {
            contact_seen|=sim.entities().get(depot).is_some_and(|e|e.has_live_contact_with(id));
            let Some((e,status))=sim.entities().get_with_status(id) else{break;};
            let m=sim.entities().mission(id).unwrap();
            let dm=sim.entities().mission(depot).unwrap();
            let hp=sim.entities().health(id).unwrap().current();
            let p=crate::sim::movement::ground_pose::object_get_coords(e,status.on_bridge(),sim.resolved_terrain());
            let distance=crate::util::native_x87::distance_3d_leptons([p.x,p.z,p.y],[pad.x,pad.z,pad.y]);
            let service=dm.current().known()==Some(MissionType::Repair) && dm.handler_state()==1;
            service_seen|=service;
            let state=(m.current().raw(),m.queued().raw(),dm.current().raw(),dm.handler_state(),hp,e.is_useless(),contact_seen);
            // ArchiveTarget and pending-entry are read-only witnesses:
            // a nearby holding cell is not proof of a completed dock.
            if previous!=Some(state) || step%200==0 {
                let entry=sim.entry_reads(&rules);
                let pad_result=entry.mover_can_enter(id,pad_cell,InfantryEntryArgs::REPAIR,EntryQueryMode::CheckLocomotor);
                eprintln!("R26-B2b2-C5 depot entry: product={id} step={step} pad={pad_cell:?} result={pad_result:?}");
                eprintln!("R26-B2b2-C2 repair trace: product={id} step={step} state={state:?} xyz=({},{},{}) pad_distance={distance} nav={:?} archive={:?} pending={:?} linked={} reciprocal={}",
                    p.x,p.y,p.z,e.navigation.nav_com(),e.archive_target(),e.pending_entry(),e.has_live_contact_with(depot),
                    sim.entities().get(depot).unwrap().has_live_contact_with(id));
                previous=Some(state);
            }
            assert!(sim.advance_tick(&[],Some(&rules),None,Some(rules.overlay_registry()),67).frame_committed);
        }
        eprintln!("R26-B2b2-C2 repair end: product={id} contact_seen={contact_seen} service_seen={service_seen} removed={}",sim.entities().get(id).is_none());
        assert!(contact_seen,"actual depot contact required");
        assert!(service_seen,"actual depot Repair state 1 required");
        assert!(sim.entities().get(id).is_none(),"native depot must consume sold product");
        assert!(sim.entities().get(depot).is_some());
        let economy=sim.houses()[&owner].economy();
        let net=economy.credits()-before;
        let repair_spend=economy.spent_credits()-spent_before;
        assert!(repair_spend>=0);
        assert_eq!(net+repair_spend,quote,"native sale credit net of actual repair expense");
        eprintln!("R26-B2b2 repair sale: product={id} free={} quote={quote} net={net} repair_spend={repair_spend} removed=true",id==copy);
    }
}

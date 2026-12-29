// SPDX-License-Identifier: GPL-3.0-only
use super::*;
use serde_json::{Value, json};

fn expected() -> ExpectedWorld {
    ExpectedWorld { map_source_sha256: "a".repeat(64), rules_hash: "b".repeat(16), width: 512, height: 512 }
}
fn rect() -> Rect { Rect { x: 0, y: 0, width: 2, height: 2 } }
fn actor(id: &str, x: u16, health: i32) -> Value {
    json!({"id": id, "owner_key":"Multi1", "owner":"Home", "owned":true,
        "type_name":"AMCV", "category":"Unit", "x":x, "y":0, "world":[128,128,0],
        "level":0,"facing":0,"health":health})
}
fn cell(x: u16) -> Value {
    json!({"x":x,"y":0,"revealed":true,"visible":true,"level":0,"land_type":0,"overlay":null})
}
fn patch(rev: u64, baseline: Option<u64>, actors: Value, cells: Value) -> Value {
    json!({"schema":SCHEMA,"map_source_sha256":"a".repeat(64),"rules_hash":"b".repeat(16),
        "map_width":512,"map_height":512,"rect":rect(),"revision":rev,"baseline":baseline,
        "tick":rev*3,"binary_frame":rev*3,
        "house":{"name":"Home","credits":10000,"spent_credits":0,"power_output":0,"power_drain":0},
        "factories":[],"build_options":[],"actors":actors,"cells":cells})
}
fn apply(replica: &mut Replica, p: Value) -> Result<(), &'static str> {
    replica.apply(&expected(), rect(), serde_json::from_value(p).unwrap())
}
fn picture() -> Value {
    patch(1,None,json!({"upsert":[actor("18446744073709551615",0,100),actor("9007199254740993",1,50)],"remove":[]}),
        json!({"upsert":[cell(0),cell(1)],"remove":[]}))
}
fn delta() -> Value {
    patch(2,Some(1),json!({"upsert":[actor("18446744073709551615",1,80)],"remove":["9007199254740993"]}),
        json!({"upsert":[],"remove":["0,0"]}))
}
#[test]
fn exact_ids_and_atomic_delta() {
    let mut replica = Replica::default();
    apply(&mut replica,picture()).unwrap();
    assert_eq!(replica.actors().len(),2);
    assert_eq!(replica.actors()[&ActorId(u64::MAX)].health,100);
    apply(&mut replica,delta()).unwrap();
    assert_eq!(replica.baseline(),Some(2));
    assert_eq!(replica.actors().len(),1);
    assert_eq!(replica.actors()[&ActorId(u64::MAX)].health,80);
    assert_eq!(replica.cells().len(),1);
    assert_eq!(serde_json::to_value(Order::Deploy{unit:ActorId(u64::MAX)}).unwrap(),
        json!({"action":"deploy","unit":"18446744073709551615"}));
}
#[test]
fn malformed_late_rows_do_not_partially_apply_or_ack() {
    let mut replica = Replica::default();
    apply(&mut replica,picture()).unwrap();
    let old=replica.clone();
    let mut bad=delta(); bad["cells"]["remove"]=json!(["0,0","1,1"]);
    assert!(apply(&mut replica,bad).is_err()); assert_eq!(replica,old);
    let mut bad=delta(); bad["actors"]["upsert"]=json!([actor("9007199254740993",1,80)]);
    assert!(apply(&mut replica,bad).is_err()); assert_eq!(replica,old);
    let mut bad=delta(); bad["baseline"]=json!(99);
    assert!(apply(&mut replica,bad).is_err()); assert_eq!(replica,old);
    let mut bad=delta(); bad["map_source_sha256"]=json!("c".repeat(64));
    assert!(apply(&mut replica,bad).is_err()); assert_eq!(replica,old);
    let mut bad=delta(); bad["tick"]=json!(2);
    assert!(apply(&mut replica,bad).is_err()); assert_eq!(replica,old);
    apply(&mut replica,delta()).unwrap();
}
#[test]
fn fresh_view_replaces_previous_interest_and_rejects_replay() {
    let mut replica=Replica::default(); apply(&mut replica,picture()).unwrap();
    let mut fresh=patch(3,None,json!({"upsert":[actor("42",1,100)],"remove":[]}),json!({"upsert":[],"remove":[]}));
    let other=Rect{x:1,..rect()}; fresh["rect"]=json!(other);
    replica.apply(&expected(),other,serde_json::from_value(fresh.clone()).unwrap()).unwrap();
    assert_eq!(replica.actors().keys().copied().collect::<Vec<_>>(),vec![ActorId(42)]);
    assert!(replica.cells().is_empty());
    assert!(replica.apply(&expected(),other,serde_json::from_value(fresh).unwrap()).is_err());
}
#[test]
fn wire_rejects_numeric_and_noncanonical_ids_and_bounds() {
    for v in [json!(42),json!("042"),json!("+42"),json!("18446744073709551616")] {
        assert!(serde_json::from_value::<ActorId>(v).is_err());
    }
    assert!(!Rect{x:65535,y:0,width:2,height:2}.valid(65535,512));
    assert!(!Rect{x:0,y:0,width:65,height:64}.valid(512,512));
    let mut replica=Replica::default();
    let mut bad=picture(); bad["actors"]["upsert"]=json!([actor("42",2,100)]);
    assert!(apply(&mut replica,bad).is_err()); assert_eq!(replica,Replica::default());
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[test]
fn transport_does_not_retry_uncertain_deploy() {
    use super::super::spatial_connection::Connection;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    fn read_request(stream: &mut TcpStream) -> (String, Value) {
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(stream);
        let mut first = String::new(); reader.read_line(&mut first).unwrap();
        let mut length = None;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" { break; }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
            }
        }
        let mut bytes = vec![0; length.unwrap()]; reader.read_exact(&mut bytes).unwrap();
        (first, serde_json::from_slice(&bytes).unwrap())
    }
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let worker = std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let (first, body) = read_request(&mut socket);
        assert!(first.starts_with("POST /view ")); assert_eq!(body["baseline"], Value::Null);
        let bytes = serde_json::to_vec(&picture()).unwrap();
        write!(socket,"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len()).unwrap();
        socket.write_all(&bytes).unwrap(); drop(socket);
        let (mut socket, _) = listener.accept().unwrap();
        let (first, body) = read_request(&mut socket);
        assert!(first.starts_with("POST /request "));
        assert_eq!(body["order"]["unit"],json!("18446744073709551615"));
        // Simulate a server that received an order but lost its response.
        drop(socket);
    });
    let mut client = Connection::new(address, &"a".repeat(64), expected()).unwrap();
    let order = Order::Deploy { unit: ActorId(u64::MAX) };
    assert!(client.issue(&order).is_err()); assert!(!client.order_uncertain());
    client.poll(rect()).unwrap();
    assert!(client.issue(&order).is_err()); assert!(client.order_uncertain());
    assert!(client.issue(&order).unwrap_err().contains("previous order outcome"));
    worker.join().unwrap();
}

#[test]
fn native_orders_preserve_server_ids_and_reject_local_only_commands() {
    use crate::sim::command::Command;
    let order = order_from_command(&Command::Move { entity_id: u64::MAX, target_rx: 4, target_ry: 5 }, |_| None).unwrap();
    assert_eq!(serde_json::to_value(order).unwrap(), json!({"action":"move","unit":"18446744073709551615","x":4,"y":5}));
    assert!(order_from_command(&Command::Select { entity_ids: vec![1], additive: false }, |_| None).is_err());
    assert!(order_from_command(&Command::SetGameSpeed { speed: 3 }, |_| None).is_err());
}

#[test]
fn centered_interest_clamps_to_native_map_edges_and_budget() {
    let rect = Rect::centered(511, 0, 512, 512);
    assert_eq!(rect, Rect { x: 448, y: 0, width: 64, height: 64 });
    assert!(rect.valid(512, 512));
    let small = Rect::centered(u16::MAX, u16::MAX, 9, 23);
    assert_eq!(small, Rect { x: 0, y: 0, width: 9, height: 23 });
    assert!(small.valid(9, 23));
    assert!(!Rect::centered(0, 0, 0, 0).valid(0, 0));
}

#[test]
fn trace_outcomes_are_bounded_and_do_not_change_replica_authority() {
    let row = json!({
        "session_id": "s1", "trace_id": "t1", "evidence_mode": "native_gui",
        "client_order_id": "1", "actor_id": "18446744073709551615",
        "result_actor_id": "9007199254740993", "native_ticket": "n1",
        "admission_tick": "1", "receiver_tick": "2", "commit_tick": "3", "sequence": "1"
    });
    let mut first = picture();
    first["trace_outcomes"] = json!([row.clone()]);
    let mut replica = Replica::default();
    apply(&mut replica, first).unwrap();
    assert_eq!(replica.trace_outcomes().len(), 1);
    let mut bad = delta();
    let mut future = row.clone();
    future["commit_tick"] = json!("7");
    bad["trace_outcomes"] = json!([future]);
    apply(&mut replica, bad).unwrap();
    assert!(replica.trace_outcomes().is_empty());
    assert_eq!(replica.baseline(), Some(2));
}

#[test]
fn remote_sidebar_header_updates_without_actor_changes_and_builds_fail_closed() {
    let mut replica = Replica::default();
    let mut first = picture();
    first["build_options"] = json!([{"type_name":"GAPOWR","category":"Building","cost":800}]);
    apply(&mut replica, first).unwrap();
    let original = replica.header().unwrap().clone();
    let order = original.build_order("GAPOWR", ProductionCategory::Building).unwrap();
    assert_eq!(serde_json::to_value(order).unwrap(), json!({"action":"build","type_name":"GAPOWR"}));
    assert!(original.build_order("GAPOWR", ProductionCategory::Defense).is_err());
    assert!(original.build_order("UNKNOWN", ProductionCategory::Building).is_err());
    let mut next = patch(2,Some(1),json!({"upsert":[],"remove":[]}),json!({"upsert":[],"remove":[]}));
    next["build_options"] = json!([{"type_name":"GAPOWR","category":"Building","cost":800}]);
    next["house"]["credits"] = json!(9600);
    next["factories"] = json!([{"type_name":"GAPOWR","category":"Building","progress":27,"state":"Building","queue":[]}]);
    let mut malformed = next.clone();
    malformed["factories"][0]["progress"] = json!(55);
    assert!(apply(&mut replica, malformed).is_err());
    assert_eq!(replica.header().unwrap(), &original);
    let mut duplicate = next.clone();
    let slot = duplicate["factories"][0].clone();
    duplicate["factories"].as_array_mut().unwrap().push(slot);
    assert!(apply(&mut replica, duplicate).is_err());
    apply(&mut replica, next).unwrap();
    let new = replica.header().unwrap();
    assert_eq!(new.house.credits, 9600);
    assert_eq!(new.factories[0].progress, 27);
    assert!(!new.same_production(&original));
    assert!(new.build_order("GAPOWR", ProductionCategory::Building).is_err());
    assert_eq!(replica.actors().len(), 2);
}

#[test]
fn remote_ready_building_identity_is_exact_and_fail_closed() {
    let mut replica = Replica::default();
    let mut first = picture();
    first["factories"] = json!([{"type_name":"GAPOWR","category":"Building",
        "progress":54,"state":"Done","queue":[],"ready_product_id":"9007199254740995"}]);
    apply(&mut replica, first).unwrap();
    let header = replica.header().unwrap();
    assert_eq!(header.ready_building_product("GAPOWR", ProductionCategory::Building),
        Some(ActorId(9007199254740995)));
    assert_eq!(header.ready_building_product("GAPILE", ProductionCategory::Building), None);
    assert_eq!(header.ready_building_product("GAPOWR", ProductionCategory::Defense), None);
    let original = replica.clone();
    let mut next = patch(2,Some(1),json!({"upsert":[],"remove":[]}),json!({"upsert":[],"remove":[]}));
    next["factories"] = json!([{"type_name":"GAPOWR","category":"Building",
        "progress":54,"state":"Done","queue":[],"ready_product_id":"0"}]);
    for id in [json!("0"), json!("09007199254740995"), json!(9007199254740995_u64)] {
        next["factories"][0]["ready_product_id"] = id;
        let decoded = serde_json::from_value::<Patch>(next.clone());
        if let Ok(decoded) = decoded {
            assert!(replica.apply(&expected(), rect(), decoded).is_err());
        }
        assert_eq!(replica, original);
    }
    next["factories"][0]["ready_product_id"] = json!("9007199254740995");
    next["factories"][0]["state"] = json!("Building");
    next["factories"][0]["progress"] = json!(27);
    assert!(apply(&mut replica, next.clone()).is_err());
    assert_eq!(replica, original);
    next["factories"][0]["state"] = json!("Done");
    next["factories"][0]["progress"] = json!(54);
    let mut collision = next.clone();
    collision["factories"][0]["ready_product_id"] = json!("18446744073709551615");
    assert!(apply(&mut replica, collision).is_err());
    assert_eq!(replica, original);
    let mut duplicate = next.clone();
    let mut slot = duplicate["factories"][0].clone();
    slot["category"] = json!("Defense");
    duplicate["factories"].as_array_mut().unwrap().push(slot);
    assert!(apply(&mut replica, duplicate).is_err());
    assert_eq!(replica, original);
    next["factories"][0].as_object_mut().unwrap().remove("ready_product_id");
    apply(&mut replica, next).unwrap();
    assert_eq!(replica.header().unwrap().ready_building_product(
        "GAPOWR", ProductionCategory::Building), None);
}

#[test]
fn spatial_held_place_wire_preserves_exact_product_identity() {
    let order = Order::PlaceHeld {
        type_name: "GAPOWR".into(),
        product: ActorId(9007199254740995), x: 85, y: 28,
    };
    assert_eq!(serde_json::to_value(order).unwrap(), json!({
        "action":"place_held", "type_name":"GAPOWR",
        "product":"9007199254740995", "x":85, "y":28,
    }));
}

fn hover_key() -> HoverKey {
    HoverKey { type_name: "GAPOWR".into(), product: ActorId(9007199254740995),
        origin: (85,28), dimensions: (2,2),
        cells: vec![(85,28),(85,29),(86,28),(86,29)], revision: 7, tick: 514 }
}

fn hover_reply() -> Value {
    json!({"event":"placement_held","tick":515,"product":"9007199254740995",
        "type_name":"GAPOWR","x":85,"y":28,
        "preview":{"width":2,"height":2,"valid":true,"in_build_area":true,
            "foundation_visible":true,"reason":null,"cells":[
            {"x":85,"y":28,"level":1,"slope":0,"valid":true},
            {"x":86,"y":28,"level":2,"slope":1,"valid":true},
            {"x":85,"y":29,"level":1,"slope":0,"valid":true},
            {"x":86,"y":29,"level":2,"slope":1,"valid":true}
        ]}})
}

#[test]
fn spatial_held_hover_validates_exact_shape_identity_and_native_cell_fields() {
    let key = hover_key();
    let check = |value: Value| key.validate_reply(
        serde_json::from_value(value).unwrap(), (512,512));
    let preview = check(hover_reply()).unwrap().unwrap();
    assert_eq!((preview.rx, preview.ry), (85,28));
    assert_eq!(preview.cells[1].coord, (86,28));
    assert_eq!((preview.cells[1].level, preview.cells[1].slope), (2,1));
    let mut invalid = hover_reply();
    invalid["tick"] = json!(513);
    assert!(check(invalid).is_err());
    let mut invalid = hover_reply();
    invalid["product"] = json!("9007199254740996");
    assert!(check(invalid).is_err());
    let mut invalid = hover_reply();
    let duplicate = invalid["preview"]["cells"][0].clone();
    invalid["preview"]["cells"][1] = duplicate;
    assert!(check(invalid).is_err());
    let mut invalid = hover_reply();
    invalid["preview"]["cells"].as_array_mut().unwrap().pop();
    assert!(check(invalid).is_err());
    let mut invalid = hover_reply();
    invalid["preview"]["cells"][0]["x"] = json!(512);
    assert!(check(invalid).is_err());
    let mut invalid = hover_reply();
    invalid["preview"]["foundation_visible"] = json!(false);
    assert!(check(invalid).is_err());
    let mut hidden = hover_reply();
    hidden["preview"] = Value::Null;
    assert!(check(hidden).unwrap().is_none());
    let mut blocked = hover_reply();
    blocked["preview"]["valid"] = json!(false);
    blocked["preview"]["reason"] = json!("Blocked terrain");
    blocked["preview"]["cells"][0]["valid"] = json!(false);
    let blocked = check(blocked).unwrap().unwrap();
    assert!(!blocked.valid && !blocked.cells[0].valid);
}

#[test]
fn spatial_held_hover_coalesces_and_rejects_old_generation_even_after_return() {
    let mut mailbox = HoverState::default();
    let a = hover_key();
    let mut b = a.clone();
    b.origin.0 += 1;
    mailbox.desire(Some(a.clone()));
    let old = mailbox.next().unwrap();
    mailbox.desire(Some(b));
    mailbox.desire(Some(a.clone()));
    assert!(mailbox.next().is_none(), "at most one request per view revision");
    let preview = a.validate_reply(serde_json::from_value(hover_reply()).unwrap(),
        (512,512)).unwrap();
    assert!(!mailbox.complete(old, preview.clone()));
    assert!(mailbox.preview().is_none());
    let mut next_key = a;
    next_key.revision += 1;
    mailbox.desire(Some(next_key));
    let next = mailbox.next().unwrap();
    assert!(mailbox.complete(next, preview));
    assert!(mailbox.preview().is_some());
    assert!(mailbox.invalidate());
    assert!(mailbox.preview().is_none());
}

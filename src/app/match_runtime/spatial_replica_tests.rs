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

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
mod transport_v2_tests {
    use super::*;
    use super::super::super::spatial_connection::Connection;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    const SESSION: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

    fn roster_json() -> Value {
        json!([{"seat_index": 0, "house_key": "Home", "house_name": "Home",
            "controller": "human", "observer": false}])
    }

    fn seat_json() -> Value {
        json!({"house_key": "Home", "house_name": "Home", "observer": false, "can_issue_orders": true})
    }

    fn handshake_json() -> Value {
        json!({
            "schema": ATTACH_SCHEMA, "view_schema": VIEW_V2_SCHEMA, "session_id": SESSION,
            "map_source_sha256": "a".repeat(64), "rules_hash": "b".repeat(16),
            "map_width": 512, "map_height": 512,
            "committed_revision": "0", "committed_tick": "0",
            "roster": roster_json(), "seat": seat_json(),
        })
    }

    fn page_json(
        revision: u64, baseline: Option<u64>, pages: u32, page: u32, tick: u64,
        committed_revision: &str, committed_tick: &str, actors_upsert: Value,
        actors_remove: Value, include_header: bool,
    ) -> Value {
        let mut page = json!({
            "schema": VIEW_V2_SCHEMA, "session_id": SESSION,
            "revision": revision, "baseline": baseline, "page": page, "pages": pages,
            "committed_revision": committed_revision, "committed_tick": committed_tick,
            "tick": tick, "binary_frame": tick, "rect": rect(),
            "actors": {"upsert": actors_upsert, "remove": actors_remove},
            "cells": {"upsert": [], "remove": []},
        });
        if include_header {
            page["header"] = json!({
                "map_source_sha256": "a".repeat(64), "rules_hash": "b".repeat(16),
                "map_width": 512, "map_height": 512,
                "house": {"name": "Home", "credits": 10000, "spent_credits": 0,
                    "power_output": 0, "power_drain": 0},
                "factories": [], "build_options": [],
                "roster": roster_json(), "seat": seat_json(),
            });
        }
        page
    }

    fn read_request(stream: &mut TcpStream) -> (String, Value) {
        stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut reader = BufReader::new(stream);
        let mut first = String::new();
        reader.read_line(&mut first).unwrap();
        let mut length = None;
        let mut session = None;
        loop {
            let mut line = String::new();
            assert!(reader.read_line(&mut line).unwrap() > 0);
            if line == "\r\n" { break; }
            if let Some((name, value)) = line.split_once(':') {
                if name.eq_ignore_ascii_case("content-length") {
                    length = Some(value.trim().parse::<usize>().unwrap());
                }
                if name.eq_ignore_ascii_case("x-spatial-session") {
                    session = Some(value.trim().to_owned());
                }
            }
        }
        let mut bytes = vec![0; length.unwrap()];
        reader.read_exact(&mut bytes).unwrap();
        let body: Value = serde_json::from_slice(&bytes).unwrap();
        (format!("{first}\n{}", session.unwrap_or_default()), body)
    }

    fn respond(stream: &mut TcpStream, status: u16, body: &Value) {
        let bytes = serde_json::to_vec(body).unwrap();
        write!(stream, "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).unwrap();
        stream.write_all(&bytes).unwrap();
    }

    #[test]
    fn transport_binds_handshake_and_pages_and_never_retries_an_uncertain_order() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let (first, body) = read_request(&mut socket);
            assert!(first.starts_with("POST /handshake ")); assert_eq!(body, json!({}));
            respond(&mut socket, 200, &handshake_json()); drop(socket);
            let (mut socket, _) = listener.accept().unwrap();
            let (first, body) = read_request(&mut socket);
            assert!(first.starts_with("POST /view_v2 "));
            assert!(first.contains(SESSION), "view request must send the pinned session header");
            assert_eq!(body["rect"], json!(rect())); assert_eq!(body["baseline"], Value::Null);
            let page = page_json(1, None, 1, 0, 0, "0", "0",
                json!([actor("18446744073709551615", 0, 100)]), json!([]), true);
            respond(&mut socket, 200, &page); drop(socket);
            let (mut socket, _) = listener.accept().unwrap();
            let (first, body) = read_request(&mut socket);
            assert!(first.starts_with("POST /request_v2 "));
            assert!(first.contains(SESSION));
            assert_eq!(body["order"]["action"], "deploy");
            assert_eq!(body["order"]["unit"], "18446744073709551615");
            assert_eq!(body["client_order_id"], "1");
            assert_eq!(body["observed_tick"], "0");
            // Simulate a server that received an order but lost its response.
            drop(socket);
        });
        let mut client = Connection::new(address, &"a".repeat(64), expected()).unwrap();
        assert!(client.issue(&Order::Deploy { unit: ActorId(u64::MAX) }).is_err());
        assert!(!client.order_uncertain());
        client.poll(rect()).unwrap();
        assert_eq!(client.handshake().unwrap().session_id, SESSION);
        let order = Order::Deploy { unit: ActorId(u64::MAX) };
        assert!(client.issue_admitted(&order, None, OrderAdmission {
            client_order_id: 1, observed_tick: 0,
        }).is_err());
        assert!(client.order_uncertain());
        assert!(client.issue_admitted(&order, None, OrderAdmission {
            client_order_id: 2, observed_tick: 0,
        }).unwrap_err().contains("previous order outcome"));
        worker.join().unwrap();
    }

    #[test]
    fn lost_page_requests_one_keyframe_and_keeps_the_previous_picture_until_apply() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = read_request(&mut socket);
            respond(&mut socket, 200, &handshake_json()); drop(socket);
            let (mut socket, _) = listener.accept().unwrap();
            let (first, body) = read_request(&mut socket);
            assert!(first.starts_with("POST /view_v2 ")); assert_eq!(body["baseline"], Value::Null);
            let page = page_json(1, None, 1, 0, 0, "0", "0",
                json!([actor("1", 0, 100)]), json!([]), true);
            respond(&mut socket, 200, &page); drop(socket);
            let (mut socket, _) = listener.accept().unwrap();
            let (first, body) = read_request(&mut socket);
            assert!(first.starts_with("POST /view_v2 ")); assert_eq!(body["baseline"], 1);
            let page = page_json(2, Some(1), 2, 0, 0, "0", "0", json!([]), json!([]), true);
            respond(&mut socket, 200, &page); drop(socket);
            let (mut socket, _) = listener.accept().unwrap();
            let (first, body) = read_request(&mut socket);
            assert!(first.starts_with("POST /view_v2 "));
            assert_eq!(body["revision"], 2); assert_eq!(body["page"], 1);
            respond(&mut socket, 409, &json!({"error": "view snapshot expired; request keyframe"})); drop(socket);
            let (mut socket, _) = listener.accept().unwrap();
            let (first, body) = read_request(&mut socket);
            assert!(first.starts_with("POST /view_v2 ")); assert_eq!(body["baseline"], Value::Null);
            let page = page_json(3, None, 1, 0, 0, "0", "0",
                json!([actor("2", 1, 75)]), json!([]), true);
            respond(&mut socket, 200, &page); drop(socket);
        });
        let mut client = Connection::new(address, &"a".repeat(64), expected()).unwrap();
        client.poll(rect()).unwrap();
        assert!(client.replica().actors().contains_key(&ActorId(1)));
        client.poll(rect()).unwrap();
        assert_eq!(client.replica().baseline(), Some(3));
        assert!(client.replica().actors().contains_key(&ActorId(2)));
        assert!(!client.replica().actors().contains_key(&ActorId(1)));
        worker.join().unwrap();
    }

    fn handshake_probe(
        mut mutate: impl FnMut(&mut Value) + Send + 'static,
        configure: impl FnOnce(&mut Connection),
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let mut mutate = mutate;
            let (mut socket, _) = listener.accept().unwrap();
            let (_, _) = read_request(&mut socket);
            let mut hs = handshake_json();
            mutate(&mut hs);
            respond(&mut socket, 200, &hs); drop(socket);
        });
        let mut client = Connection::new(address, &"a".repeat(64), expected()).unwrap();
        configure(&mut client);
        let error = client.poll(rect()).unwrap_err();
        worker.join().unwrap();
        error
    }

    #[test]
    fn handshake_rejects_wrong_world_session_roster_and_missing_roster() {
        assert!(handshake_probe(|hs| { hs["map_source_sha256"] = json!("c".repeat(64)); }, |_| {})
            .contains("attach handshake"));
        assert!(handshake_probe(|hs| { hs["rules_hash"] = json!("c".repeat(16)); }, |_| {})
            .contains("attach handshake"));
        assert!(handshake_probe(|hs| { hs["map_width"] = json!(256); }, |_| {})
            .contains("attach handshake"));
        assert!(handshake_probe(|_| {}, |client| {
            client.require_session("cccccccccccccccccccccccccccccccc").unwrap();
        }).contains("attach handshake"));
        assert!(handshake_probe(|hs| { hs["roster"][0]["house_key"] = json!("Other"); }, |client| {
            let (roster, seat) = local_roster_from_names();
            client.require_local_roster(roster, seat).unwrap();
        }).contains("attach handshake"));
        assert!(handshake_probe(|hs| { hs["roster"] = json!([]); }, |_| {})
            .contains("attach handshake"));
        assert!(handshake_probe(|hs| { hs["seat"]["house_key"] = json!("Other"); }, |_| {})
            .contains("attach handshake"));
    }

    fn local_roster_from_names() -> (Vec<RosterEntry>, SeatCapability) {
        (vec![RosterEntry { seat_index: 0, house_key: "Home".into(), house_name: "Home".into(),
            controller: SeatController::Human, observer: false }],
         SeatCapability { house_key: "Home".into(), house_name: "Home".into(),
            observer: false, can_issue_orders: true })
    }

    #[test]
    fn observer_seat_handshake_is_read_only_and_rejects_orders_before_transport() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let worker = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let _ = read_request(&mut socket);
            let mut hs = handshake_json();
            hs["roster"][0]["controller"] = json!("observer");
            hs["roster"][0]["observer"] = json!(true);
            hs["seat"]["observer"] = json!(true);
            hs["seat"]["can_issue_orders"] = json!(false);
            respond(&mut socket, 200, &hs); drop(socket);
            let (mut socket, _) = listener.accept().unwrap();
            let _ = read_request(&mut socket);
            let page = page_json(1, None, 1, 0, 0, "0", "0", json!([]), json!([]), true);
            let mut page = page;
            page["header"]["roster"] = hs["roster"].clone();
            page["header"]["seat"] = hs["seat"].clone();
            respond(&mut socket, 200, &page); drop(socket);
        });
        let mut client = Connection::new(address, &"a".repeat(64), expected()).unwrap();
        client.poll(rect()).unwrap();
        let err = client.issue_admitted(&Order::Stop { unit: ActorId(1) }, None, OrderAdmission {
            client_order_id: 1, observed_tick: 0,
        }).unwrap_err();
        assert!(err.contains("viewer seat cannot issue orders"), "{err}");
        worker.join().unwrap();
    }
}

fn attached_patch(
    revision: u64, baseline: Option<u64>, tick: u64, committed_revision: &str,
    committed_tick: &str, actors_upsert: Value, cells_upsert: Value,
) -> Value {
    let mut value = patch(revision, baseline, actors_upsert, cells_upsert);
    value["tick"] = json!(tick);
    value["binary_frame"] = json!(tick);
    value["committed_revision"] = json!(committed_revision);
    value["committed_tick"] = json!(committed_tick);
    value["roster"] = json!([{"seat_index": 0, "house_key": "Home", "house_name": "Home",
        "controller": "human", "observer": false}]);
    value["seat"] = json!({"house_key": "Home", "house_name": "Home",
        "observer": false, "can_issue_orders": true});
    value
}

#[test]
fn attached_committed_revision_and_fog_invariants_fail_atomically() {
    let mut replica = Replica::default();
    apply(&mut replica, attached_patch(1, None, 2, "1", "2",
        json!({"upsert": [actor("9007199254740993", 0, 100)], "remove": []}),
        json!({"upsert": [cell(0)], "remove": []}))).unwrap();
    assert_eq!(replica.committed_revision(), Some(1));
    let old = replica.clone();
    let rect = rect();
    // Advancing tick without advancing committed revision is rejected.
    let bad = attached_patch(2, Some(1), 3, "1", "3",
        json!({"upsert": [], "remove": []}), json!({"upsert": [], "remove": []}));
    assert!(replica.apply(&expected(), rect, serde_json::from_value(bad).unwrap()).is_err());
    assert_eq!(replica, old);
    // Same tick with a changed committed revision is rejected.
    let bad = attached_patch(2, Some(1), 2, "2", "2",
        json!({"upsert": [], "remove": []}), json!({"upsert": [], "remove": []}));
    assert!(replica.apply(&expected(), rect, serde_json::from_value(bad).unwrap()).is_err());
    assert_eq!(replica, old);
    // Invalid roster/seat and fog leaks are rejected before any row changes.
    let mut bad = attached_patch(2, Some(1), 3, "2", "3",
        json!({"upsert": [actor("42", 0, 50)], "remove": []}), json!({"upsert": [], "remove": []}));
    bad["seat"]["house_key"] = json!("Other");
    assert!(replica.apply(&expected(), rect, serde_json::from_value(bad).unwrap()).is_err());
    assert_eq!(replica, old);
    let bad = attached_patch(2, Some(1), 3, "2", "3",
        json!({"upsert": [], "remove": []}),
        json!({"upsert": [{"x":1,"y":0,"revealed":false,"visible":true,"level":null,"land_type":null,"overlay":null}], "remove": []}));
    assert!(replica.apply(&expected(), rect, serde_json::from_value(bad).unwrap()).is_err());
    assert_eq!(replica, old);
    let bad = attached_patch(2, Some(1), 3, "2", "3",
        json!({"upsert": [], "remove": []}),
        json!({"upsert": [{"x":1,"y":0,"revealed":false,"visible":false,"level":1,"land_type":0,"overlay":null}], "remove": []}));
    assert!(replica.apply(&expected(), rect, serde_json::from_value(bad).unwrap()).is_err());
    assert_eq!(replica, old);
    let good = attached_patch(2, Some(1), 3, "2", "3",
        json!({"upsert": [], "remove": []}),
        json!({"upsert": [{"x":1,"y":0,"revealed":false,"visible":false,"level":null,"land_type":null,"overlay":null}], "remove": []}));
    apply(&mut replica, good).unwrap();
    assert_eq!(replica.committed_revision(), Some(2));
}

#[test]
fn dense_20k_roster_replica_apply_is_not_truncated_by_legacy_4096_limit() {
    let width = 128u16;
    let height = 128u16;
    let rect_big = Rect { x: 0, y: 0, width, height };
    let expected = ExpectedWorld { map_source_sha256: "a".repeat(64), rules_hash: "b".repeat(16), width, height };
    let mut rows = Vec::with_capacity(20_000);
    for i in 0..20_000u64 {
        let id = 9_007_199_254_740_993u64 + i;
        let x = ((i % 120) as u16) % width;
        rows.push(actor(&id.to_string(), x, 100));
    }
    let value = json!({
        "schema": SCHEMA, "map_source_sha256": "a".repeat(64), "rules_hash": "b".repeat(16),
        "map_width": width, "map_height": height, "rect": rect_big,
        "revision": 1, "baseline": null, "tick": 2, "binary_frame": 2,
        "committed_revision": "1", "committed_tick": "2",
        "roster": [{"seat_index": 0, "house_key": "Home", "house_name": "Home",
            "controller": "human", "observer": false}],
        "seat": {"house_key": "Home", "house_name": "Home", "observer": false, "can_issue_orders": true},
        "house": {"name": "Home", "credits": 10000, "spent_credits": 0, "power_output": 0, "power_drain": 0},
        "factories": [], "build_options": [],
        "actors": {"upsert": rows, "remove": []},
        "cells": {"upsert": [], "remove": []},
    });
    let mut replica = Replica::default();
    replica.apply(&expected, rect_big, serde_json::from_value(value).unwrap()).unwrap();
    assert_eq!(replica.actors().len(), 20_000);
    assert!(replica.actors().contains_key(&ActorId(9_007_199_254_740_993)));
    assert!(replica.actors().contains_key(&ActorId(9_007_199_254_740_993 + 19_999)));
}

#[test]
fn local_roster_driver_matches_the_view_projection_and_keeps_observer_read_only() {
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;
    let mut sim = Simulation::new();
    let alpha = sim.intern("Alpha");
    let bravo = sim.intern("Bravo");
    let observer = sim.intern("Observer");
    sim.register_house(HouseState::new(alpha, 0, None, true, 0, 10));
    sim.register_house(HouseState::new(bravo, 0, None, false, 0, 10));
    sim.register_house(HouseState::new(observer, 0, None, false, 0, 10));
    sim.session_mut_for_test().install_observer_houses_for_test(vec![observer]);
    let (roster, seat) = local_roster(&sim, alpha).unwrap();
    assert_eq!(roster.len(), 3);
    assert_eq!(roster[0].controller, SeatController::Human);
    assert_eq!(roster[1].controller, SeatController::Ai);
    assert_eq!(roster[2].controller, SeatController::Observer);
    assert!(roster[2].observer);
    assert_eq!(seat.house_key, "Alpha");
    assert!(seat.can_issue_orders);
    let (_, observer_seat) = local_roster(&sim, observer).unwrap();
    assert!(observer_seat.observer && !observer_seat.can_issue_orders);
    let unknown = sim.intern("Unknown");
    assert!(local_roster(&sim, unknown).is_err());
}

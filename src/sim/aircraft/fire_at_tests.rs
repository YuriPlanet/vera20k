//! Replays `tools/spatial_oracle/aircraft_fire_at.json`: the original
//! `0x00415EE0`, one call per row, through [`fire_at`].

use super::*;
use crate::sim::intern::InternedId;
use crate::sim::movement::air_movement::current_fly_speed;
use crate::sim::projectile::ProjectileVelocity;
use crate::sim::projectile::launch::{AircraftBulletCourse, aircraft_bullet_velocity};
use crate::sim::world::HumanPlayerClients;
use crate::util::native_x87::NativeF64Bits;
use serde_json::{Value, json};

fn int(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn coord(value: &Value) -> ProjectileCoord {
    ProjectileCoord::new(int(&value[0]), int(&value[1]), int(&value[2]))
}

fn velocity(value: &Value) -> ProjectileVelocity {
    ProjectileVelocity::from_native(std::array::from_fn(|i| {
        NativeF64Bits::from_bits(u64::from_str_radix(value[i].as_str().unwrap(), 16).unwrap())
    }))
}

fn bits(velocity: ProjectileVelocity) -> Value {
    json!(
        velocity
            .native()
            .map(|axis| format!("{:016x}", axis.bits()))
    )
}

/// The bullet TechnoClass::FireAt answered: its type's `ROT=` and `+0xE8`.
#[derive(Clone, Copy)]
struct AircraftShot {
    rot: i32,
    velocity: ProjectileVelocity,
}

/// What Fire_At asks and does, as a test answers it.
trait FireAtHost {
    fn carries_passenger(&mut self) -> bool;
    fn kicks_out_passengers(&mut self, _weapon_index: Option<i32>) -> bool {
        true
    }
    fn drop_payload(&mut self);
    fn techno_fire_at(&mut self) -> Option<AircraftShot>;
    fn apparent_speed(&mut self) -> i32;
    fn facing(&mut self) -> u16;
    fn coords(&mut self) -> ProjectileCoord;
    fn target_coords(&mut self) -> ProjectileCoord;
    fn weapon0_speed(&mut self) -> i32;
    fn set_velocity(&mut self, velocity: ProjectileVelocity);
    fn player_clients(&mut self) -> HumanPlayerClients;
    fn location(&mut self) -> ProjectileCoord;
    fn is_shrouded(&mut self, client: InternedId, point: ProjectileCoord) -> bool;
    fn reveal_area(&mut self, client: InternedId, final_pass: bool);
    fn seat_map_walk(&mut self, _client: InternedId) -> Option<DetachedRun> {
        None
    }
    fn destroy_after_firing(&mut self) -> bool;
    fn uninit(&mut self);
}

/// One Fire_At as the receiver runs it (`combat::aircraft_release::shoot`),
/// over `host`'s answers.
fn fire_at(host: &mut impl FireAtHost, weapon_index: Option<i32>) {
    let carries = host.carries_passenger();
    if drops_payload(weapon_index, carries, |index| {
        host.kicks_out_passengers(index)
    }) {
        host.drop_payload();
        return;
    }
    let shot = host.techno_fire_at();
    for act in fire_at_acts(shot.map(|shot| shot.rot)) {
        match act {
            FireAtAct::LevelCourse => {
                let course = AircraftBulletCourse::Level {
                    apparent_speed: host.apparent_speed(),
                    facing: host.facing(),
                };
                host.set_velocity(aircraft_bullet_velocity(shot.unwrap().velocity, course));
            }
            FireAtAct::TargetCourse => {
                let course = AircraftBulletCourse::AtTarget {
                    from: host.coords(),
                    to: host.target_coords(),
                    speed: host.weapon0_speed(),
                };
                host.set_velocity(aircraft_bullet_velocity(shot.unwrap().velocity, course));
            }
            FireAtAct::AskShroud => {
                for &client in host.player_clients().iter() {
                    let seat = host.seat_map_walk(client);
                    let location = host.location();
                    let host = std::cell::RefCell::new(&mut *host);
                    let shrouded = shrouded_client(
                        seat,
                        location,
                        || host.borrow_mut().target_coords(),
                        |point| host.borrow_mut().is_shrouded(client, point),
                    );
                    if let Some(_client_map) = shrouded {
                        for final_pass in ShroudedClient::PASSES {
                            host.borrow_mut().reveal_area(client, final_pass);
                        }
                    }
                }
            }
            FireAtAct::Expire => {
                if host.destroy_after_firing() {
                    host.uninit();
                }
            }
        }
    }
}

/// Answers each call from the row and logs it as the oracle logs the native
/// call it stands for. Apparent_Speed is VERA's Fly port
/// ([`current_fly_speed`]) over the row's type speed and CurrentSpeed, which
/// the log compares with the value the original returned.
struct Recorder {
    input: Value,
    velocity: ProjectileVelocity,
    shroud_calls: i64,
    calls: Vec<Value>,
}

impl FireAtHost for Recorder {
    fn carries_passenger(&mut self) -> bool {
        self.input["passenger"].as_bool().unwrap()
    }

    fn drop_payload(&mut self) {
        self.calls.push(json!(["drop_payload"]));
    }

    fn techno_fire_at(&mut self) -> Option<AircraftShot> {
        self.calls.push(json!(["techno_fire_at"]));
        self.input["bullet"]
            .as_bool()
            .unwrap()
            .then(|| AircraftShot {
                rot: int(&self.input["rot"]),
                velocity: self.velocity,
            })
    }

    fn apparent_speed(&mut self) -> i32 {
        let fraction =
            NativeF64Bits::from_bits(self.input["current_speed"].as_f64().unwrap().to_bits());
        let speed = current_fly_speed(int(&self.input["type_speed"]), fraction);
        self.calls.push(json!(["apparent_speed", speed]));
        speed
    }

    fn facing(&mut self) -> u16 {
        self.calls.push(json!(["facing"]));
        int(&self.input["facing"]) as u16
    }

    fn coords(&mut self) -> ProjectileCoord {
        coord(&self.input["location"])
    }

    fn target_coords(&mut self) -> ProjectileCoord {
        coord(&self.input["target_location"])
    }

    fn weapon0_speed(&mut self) -> i32 {
        self.calls.push(json!(["weapon0_speed"]));
        int(&self.input["weapon0_speed"])
    }

    fn set_velocity(&mut self, velocity: ProjectileVelocity) {
        self.velocity = velocity;
    }

    /// The row's one client: the owner's, when it is the player.
    fn player_clients(&mut self) -> HumanPlayerClients {
        self.calls.push(json!(["owner_is_player"]));
        if self.input["player"].as_bool().unwrap() {
            HumanPlayerClients::Own(crate::sim::intern::StringInterner::new().intern("Player"))
        } else {
            HumanPlayerClients::None
        }
    }

    fn location(&mut self) -> ProjectileCoord {
        coord(&self.input["location"])
    }

    fn is_shrouded(&mut self, _client: InternedId, point: ProjectileCoord) -> bool {
        self.calls
            .push(json!(["is_shrouded", [point.x, point.y, point.z]]));
        let shrouded = self.input["shrouded_at"].as_i64() == Some(self.shroud_calls);
        self.shroud_calls += 1;
        shrouded
    }

    fn reveal_area(&mut self, _client: InternedId, final_pass: bool) {
        self.calls.push(json!([
            "reveal_area",
            self.input["location"],
            self.input["sight_range"],
            i32::from(final_pass)
        ]));
    }

    fn destroy_after_firing(&mut self) -> bool {
        self.input["destroy"].as_bool().unwrap()
    }

    fn uninit(&mut self) {
        self.calls.push(json!(["uninit"]));
    }
}

/// Every row: the call log (Apparent_Speed's value included) and the
/// bullet's velocity afterwards, bit for bit: the passenger arm, a NULL
/// bullet, ROT 0 over speeds, CurrentSpeeds, facings and velocities (the
/// zero and vertical vectors the Vector3D guards seed among them), ROT 1
/// over velocities, target offsets (the Location itself among them) and
/// weapon speeds (0 included), other ROTs, each shroud probe and the
/// reveal pair, and `+0x6CA`.
#[test]
fn fire_at_matches_the_original() {
    let oracle: Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/aircraft_fire_at.json",
    ))
    .expect("aircraft_fire_at.json");
    let rows = oracle["fire_at"].as_array().unwrap();
    assert_eq!(rows.len(), 320);
    for row in rows {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let mut host = Recorder {
            input: input.clone(),
            velocity: velocity(&input["velocity"]),
            shroud_calls: 0,
            calls: Vec::new(),
        };
        fire_at(&mut host, None);
        assert_eq!(json!(host.calls), row["calls"], "{name}");
        assert_eq!(bits(host.velocity), row["velocity"], "{name}");
    }
}

/// Two clients, the second a Wasm module seat's map: each shroud probe
/// stamps the Dummy off the map, as `NativeCellQuery::lookup` does, and
/// nothing is shrouded, so every probe runs.
struct SeatProbes {
    dummy: crate::map::resolved_terrain::SharedCellDummy,
    player: InternedId,
    seat: InternedId,
    probes: Vec<(InternedId, ProjectileCoord)>,
    /// Each GetCoords of the target finds it one cell further on.
    target_calls: i32,
}

impl FireAtHost for SeatProbes {
    fn carries_passenger(&mut self) -> bool {
        false
    }
    fn drop_payload(&mut self) {}
    fn techno_fire_at(&mut self) -> Option<AircraftShot> {
        let zero = NativeF64Bits::from_bits(0);
        Some(AircraftShot {
            rot: 2,
            velocity: ProjectileVelocity::from_native([zero; 3]),
        })
    }
    fn apparent_speed(&mut self) -> i32 {
        0
    }
    fn facing(&mut self) -> u16 {
        0
    }
    fn coords(&mut self) -> ProjectileCoord {
        ProjectileCoord::new(0, 0, 0)
    }
    fn target_coords(&mut self) -> ProjectileCoord {
        self.target_calls += 1;
        ProjectileCoord::new(0x10000 + 0x100 * self.target_calls, 0x10000, 0)
    }
    fn weapon0_speed(&mut self) -> i32 {
        0
    }
    fn set_velocity(&mut self, _velocity: ProjectileVelocity) {}
    fn player_clients(&mut self) -> HumanPlayerClients {
        HumanPlayerClients::All([self.player, self.seat].into())
    }
    fn location(&mut self) -> ProjectileCoord {
        ProjectileCoord::new(0x8000, 0x8000, 0)
    }
    fn is_shrouded(&mut self, client: InternedId, point: ProjectileCoord) -> bool {
        self.dummy.stamp_coord(point.x / 256, point.y / 256);
        self.probes.push((client, point));
        false
    }
    fn reveal_area(&mut self, _client: InternedId, _final_pass: bool) {}
    fn seat_map_walk(&mut self, client: InternedId) -> Option<DetachedRun> {
        (client == self.seat).then(|| self.dummy.detach())
    }
    fn destroy_after_firing(&mut self) -> bool {
        false
    }
    fn uninit(&mut self) {}
}

/// A seat's map is a client of its own house's shots (`Own(seat)`), but its
/// shroud probes stamp a copy of the Dummy private to its walk
/// ([`shrouded_client`]): the shared Dummy keeps the player's last probe, its
/// target, where it would stand without the seat.
#[test]
fn a_seat_client_leaves_the_dummy_where_the_player_left_it() {
    let mut interner = crate::sim::intern::StringInterner::new();
    let mut host = SeatProbes {
        dummy: crate::map::resolved_terrain::SharedCellDummy::fresh(),
        player: interner.intern("Player"),
        seat: interner.intern("Seat"),
        probes: Vec::new(),
        target_calls: 0,
    };
    fire_at(&mut host, None);
    let per_client = SHROUD_PROBES.len() + 1;
    assert_eq!(host.probes.len(), 2 * per_client);
    assert!(
        host.probes[per_client..]
            .iter()
            .all(|&(client, _)| client == host.seat)
    );
    let [player_target, seat_target] = [per_client - 1, 2 * per_client - 1].map(|i| {
        let (_, point) = host.probes[i];
        (point.x / 256, point.y / 256)
    });
    assert_ne!(player_target, seat_target);
    assert_eq!(host.dummy.snapshot().coord, player_target);
}

/// Phobos `AircraftClass_Fire_KickOutPassengers @ 0x00415EEE`: a weapon that
/// keeps its passengers does not take Fire_At's passenger branch and fires.
#[test]
fn passenger_kickout_switch_lets_the_shoot_run() {
    struct Host {
        passenger: bool,
        kick: bool,
        calls: Vec<&'static str>,
        seen_weapon_index: Option<Option<i32>>,
    }

    impl FireAtHost for Host {
        fn carries_passenger(&mut self) -> bool {
            self.calls.push("carries");
            self.passenger
        }

        fn kicks_out_passengers(&mut self, weapon_index: Option<i32>) -> bool {
            self.seen_weapon_index = Some(weapon_index);
            self.calls.push("kick");
            self.kick
        }

        fn drop_payload(&mut self) {
            self.calls.push("drop");
        }

        fn techno_fire_at(&mut self) -> Option<AircraftShot> {
            self.calls.push("fire");
            None
        }

        fn apparent_speed(&mut self) -> i32 {
            unreachable!()
        }

        fn facing(&mut self) -> u16 {
            unreachable!()
        }

        fn coords(&mut self) -> ProjectileCoord {
            unreachable!()
        }

        fn target_coords(&mut self) -> ProjectileCoord {
            unreachable!()
        }

        fn weapon0_speed(&mut self) -> i32 {
            unreachable!()
        }

        fn set_velocity(&mut self, _velocity: ProjectileVelocity) {
            unreachable!()
        }

        fn player_clients(&mut self) -> HumanPlayerClients {
            HumanPlayerClients::None
        }

        fn location(&mut self) -> ProjectileCoord {
            unreachable!()
        }

        fn is_shrouded(&mut self, _client: InternedId, _point: ProjectileCoord) -> bool {
            unreachable!()
        }

        fn reveal_area(&mut self, _client: InternedId, _final_pass: bool) {
            unreachable!()
        }

        fn destroy_after_firing(&mut self) -> bool {
            false
        }

        fn uninit(&mut self) {
            unreachable!()
        }
    }

    let mut stock = Host {
        passenger: true,
        kick: true,
        calls: Vec::new(),
        seen_weapon_index: None,
    };
    fire_at(&mut stock, None);
    assert_eq!(stock.calls, ["carries", "kick", "drop"]);
    assert_eq!(stock.seen_weapon_index, Some(None));

    let mut held = Host {
        passenger: true,
        kick: false,
        calls: Vec::new(),
        seen_weapon_index: None,
    };
    fire_at(&mut held, Some(1));
    assert_eq!(held.calls, ["carries", "kick", "fire"]);
    assert_eq!(
        held.seen_weapon_index,
        Some(Some(1)),
        "the hook reads the shot's own SelectWeapon index"
    );

    let mut empty = Host {
        passenger: false,
        kick: false,
        calls: Vec::new(),
        seen_weapon_index: None,
    };
    fire_at(&mut empty, None);
    assert_eq!(empty.calls, ["carries", "fire"]);
    assert_eq!(empty.seen_weapon_index, None);
}

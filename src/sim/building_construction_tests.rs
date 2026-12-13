/// Test support: the native construction `route` rows
/// (`tools/spatial_oracle/building_construction.json`) and one visited frame's
/// comparison, shared by the route test and the production placement tests.
#[cfg(test)] // shared by test groups
pub(crate) mod native_route {
    use serde_json::Value;

    /// Compare the building after one frame's visit with that frame's row.
    /// Answers whether it has opened.
    pub(crate) fn assert_frame(
        entity: &crate::sim::game_entity::GameEntity,
        mission: crate::sim::mission::state::MissionCom,
        stage_value: i32,
        frame: &Value,
        context: &str,
    ) -> bool {
        assert_eq!(
            i64::from(mission.current().raw()),
            frame["mission"].as_i64().unwrap(),
            "{context}: mission"
        );
        assert_eq!(
            i64::from(mission.queued().raw()),
            frame["queue"].as_i64().unwrap(),
            "{context}: queue"
        );
        assert_eq!(
            u64::from(mission.handler_state()),
            frame["status"].as_u64().unwrap(),
            "{context}: status"
        );
        assert_eq!(
            entity.building_body_state().map(i64::from),
            frame["bstate"].as_i64(),
            "{context}: BState"
        );
        assert_eq!(
            entity.queued_building_body_state().map(i64::from),
            frame["queued_bstate"].as_i64(),
            "{context}: queued BState"
        );
        assert_eq!(
            entity.building_art.actually_placed(),
            frame["grand_opening"].as_bool().unwrap(),
            "{context}: opening is visible to the next object"
        );
        assert_eq!(
            u64::from(entity.building_ready_latch()),
            frame["done"].as_u64().unwrap(),
            "{context}: sole ready byte"
        );
        assert_eq!(
            i64::from(stage_value),
            frame["stage"].as_i64().unwrap(),
            "{context}: stage"
        );
        entity.building_art.actually_placed()
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use crate::map::entities::EntityCategory;
    use crate::sim::building_construction::*;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::game_options::GameOptions;
    use crate::sim::intern::test_intern;
    use crate::sim::stage::StageClass;
    use serde_json::Value;

    fn corpus() -> &'static Value {
        crate::test_fixture::json("tools/spatial_oracle/building_construction.json")
    }

    fn options(speed: i64) -> GameOptions {
        GameOptions {
            game_speed: speed as i32,
            ..GameOptions::default()
        }
    }

    fn control(input: &Value) -> [i32; 3] {
        serde_json::from_value(input["control"].clone()).unwrap()
    }

    /// Only the constructor clock and Building control receiver are exercised
    /// here. Type controls and subsequent expected fields come from the saved
    /// original rows, independently of this minimal actor's unrelated fields.
    fn actor(origin: i32) -> (GameEntity, crate::sim::entity_store::HotRow) {
        GameEntity::new_at_frame_for_test(
            1,
            0,
            0,
            0,
            0,
            test_intern("OracleOwner"),
            Health::new(100),
            test_intern("OracleBuilding"),
            EntityCategory::Structure,
            0,
            0,
            false,
            origin as u32,
        )
    }

    /// `Begin_Mode(0)` then `UpdateAnimation` frame by frame: the stage, its
    /// timer and rate, and `+0x6DD`, under Construction and Selling (with the
    /// archive-less UndeploysInto sale's stage-0x17 completion) and past the
    /// last frame (the wrap through SpeedNormalize).
    #[test]
    fn stepping_matches_the_original_update_animation() {
        let corpus = corpus();
        let mut compared = 0;
        for row in corpus["stepping"].as_array().unwrap() {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let options = options(row["game_speed"].as_i64().unwrap());
            let frames = row["frames"].as_array().unwrap();
            let origin = frames[0]["timer"][0].as_i64().unwrap() as i32;
            let mission = input["mission"].as_str().unwrap_or("construction");
            let archive_less_sale_length =
                (mission == "selling" && input["undeploys"] == true && input["archive"] != true)
                    .then_some(23);
            let mut body = BuildingBody::default();
            body.bind_control(control(input));
            let mut stage = StageClass::constructed(origin);
            body.begin(BuildingBodyMode::Construction, &mut stage, origin, false);
            let mut done = false;
            for frame in frames.iter().skip(1) {
                let now = origin + frame["frame"].as_i64().unwrap() as i32;
                // Only Construction and Selling gate the completion; the Guard
                // row's fixture building answers vt+0x3FC false, which opens
                // the same gate.
                if body.update(&mut stage, now, archive_less_sale_length, true, &options) {
                    done = true;
                }
                let context = format!("{name} frame {}", frame["frame"]);
                assert_eq!(
                    i64::from(stage.value()),
                    frame["stage"].as_i64().unwrap(),
                    "{context}: stage"
                );
                assert_eq!(
                    i64::from(stage.rate()),
                    frame["rate"].as_i64().unwrap(),
                    "{context}: rate"
                );
                assert_eq!(
                    [
                        i64::from(stage.timer().start_frame()),
                        i64::from(stage.timer().duration())
                    ],
                    [
                        frame["timer"][0].as_i64().unwrap(),
                        frame["timer"][1].as_i64().unwrap()
                    ],
                    "{context}: timer"
                );
                assert_eq!(
                    u64::from(done),
                    frame["done"].as_u64().unwrap(),
                    "{context}: +0x6DD"
                );
            }
            compared += 1;
        }
        assert_eq!(compared, 12);
    }

    /// An archive-less sale uses its Phobos `SellBuildupLength` as the exact
    /// stage that becomes ready; `None` keeps the ordinary end-of-sequence
    /// stage. The native compare is `0x4511D6` (`cmp [esi+F8], 0x17`), so the
    /// configured value is an equality, not a lower bound.
    #[test]
    fn archive_less_sale_completion_uses_the_configured_length() {
        let completion = |length: Option<i32>| {
            let mut body = BuildingBody::default();
            body.bind_control([0, 30, 1]);
            let mut stage = StageClass::constructed(0);
            body.begin(BuildingBodyMode::Construction, &mut stage, 0, false);
            let mut completed = None;
            for frame in 1..=30 {
                if body.update(&mut stage, frame, length, true, &options(0)) && completed.is_none()
                {
                    completed = Some(frame);
                }
            }
            completed
        };

        assert_eq!(completion(Some(10)), Some(10));
        assert_eq!(
            completion(Some(23)),
            Some(23),
            "23 is the stock Phobos default"
        );
        assert_eq!(
            completion(None),
            Some(29),
            "an ordinary sale keeps the end-of-sequence completion"
        );
    }

    fn int(frame: &Value, key: &str) -> i64 {
        frame[key].as_i64().unwrap()
    }

    /// A row's call of the broadcast (`0x0065ACE0`) with `message`: stage 0
    /// broadcasts RUN_AWAY (0x17), each stage-1 visit OVER_OUT (3).
    fn broadcast(call: &Value, message: i64) -> bool {
        call[0] == "radio" && call[1] == message
    }

    /// Replays one route row's Sell visits from the order at frame 0;
    /// `tethered` is the building's `+0x418` at each frame's stage-1 visit.
    fn replay_sell_visits(
        row: &Value,
        archive_less_sale_length: Option<i32>,
        tethered: impl Fn(i32) -> bool,
    ) {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let (mut actor, hot) = actor(0);
        let mission = hot.mission();
        let mut stage = crate::sim::stage::StageClass::constructed(0);
        // The recorded sale begins on the live idle control, without a
        // Begin_Mode(0) restart until the actual stage-one tail.
        actor.bind_building_construction_control(control(input));
        actor.begin_building_body(&mut stage, mission, BuildingBodyMode::Idle, 0);
        actor.install_building_down(BuildingDown::commenced(0, false));
        let mut status = 0;
        let mut completed = false;
        for frame in row["frames"].as_array().unwrap() {
            let now = int(frame, "frame") as i32;
            let context = format!("{name} frame {now}");
            // SELL was the command tail at0; no further object visit that
            //frame. The scheduler, not a second countdown, owns this fact.
            let step = if now == 0 {
                None
            } else {
                actor.advance_building_body(
                    &mut stage,
                    mission,
                    now,
                    archive_less_sale_length,
                    false,
                    &options(0),
                );
                Some(actor.advance_building_down(&mut status))
            };
            let calls = frame["calls"].as_array().unwrap();
            assert_eq!(
                step == Some(PackUpFrame::StageZero),
                calls.iter().any(|call| broadcast(call, 0x17)),
                "{context}: stage 0"
            );
            assert_eq!(
                step == Some(PackUpFrame::StageOne),
                calls.iter().any(|call| broadcast(call, 3)),
                "{context}: stage 1"
            );
            if step == Some(PackUpFrame::StageOne) && !tethered(now) {
                actor.begin_building_pack_up_stage_two(&mut stage, mission, &mut status, now);
            }
            assert_eq!(
                step == Some(PackUpFrame::Complete),
                frame["converts"] == true,
                "{context}: completes"
            );
            if step == Some(PackUpFrame::Complete) {
                completed = true;
                break;
            }
            assert_eq!(
                i64::from(status),
                int(frame, "status"),
                "{context}: Sell stage"
            );
            let construction = status >= 2;
            assert_eq!(
                i64::from(!construction),
                int(frame, "bstate"),
                "{context}: BState"
            );
            assert_eq!(
                i64::from(stage.value()),
                int(frame, "stage"),
                "{context}: stage"
            );
            assert_eq!(
                u64::from(actor.building_ready_latch()),
                frame["done"].as_u64().unwrap(),
                "{context}: +0x6DD"
            );
        }
        assert!(completed, "{name}: the row completes");
    }

    /// An UndeploysInto sale of an idle building, with and without an
    /// ArchiveTarget, frame by frame through Update's pieces and
    /// `BuildingClass::Mission_Selling`: its stage, BState, the stage, `+0x6DD`
    /// and the frame whose stage-2 visit finds `+0x6DD` (the conversion).
    #[test]
    fn undeploy_sales_match_the_original_sell_visits() {
        let corpus = corpus();
        let mut compared = 0;
        for row in corpus["route"].as_array().unwrap() {
            let input = &row["input"];
            if input["route"] != "sale" {
                continue;
            }
            replay_sell_visits(row, (input["archive"] != true).then_some(23), |_| false);
            compared += 1;
        }
        assert_eq!(compared, 8);
    }

    /// A sale of a building that does not undeploy, from the SELL event
    /// (`Sell_Back(-1)`) at frame 0: stage 0's RUN_AWAY (0x17), stage 1's
    /// OVER_OUT (3) on every visit while the building stays tethered
    /// (`+0x418`), then the stage-2 visit that finds `+0x6DD`
    /// (`tools/spatial_oracle/building_sale.json` `route` rows; the row whose
    /// type has no Buildup is Sell_Back's refusal, `production_sell`'s).
    #[test]
    fn sales_match_the_original_sell_visits() {
        let corpus: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/building_sale.json",
        ))
        .unwrap();
        let mut compared = 0;
        for row in corpus["route"].as_array().unwrap() {
            let input = &row["input"];
            if input["buildup"] == false {
                continue;
            }
            let tether_until = input["tether_until"].as_i64();
            replay_sell_visits(row, None, |now| {
                tether_until.is_some_and(|until| i64::from(now) < until)
            });
            compared += 1;
        }
        assert_eq!(compared, 9);
    }
}

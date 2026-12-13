//! Speed powerup's recipient effect, Cell482F4A..483098.
//!
//! Reads ObjectSubstrate's persistent Ground display vector. [`super::pickup`]
//! supplies the crate center after selection, removal and replacement, and
//! plays the arm's EVA line and sound.

use crate::map::entities::EntityCategory;
use crate::sim::components::DriveCoord;
use crate::sim::houses::Houses;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::world::ObjectSubstrate;
use crate::util::native_x87::{NativeF64Bits, distance_3d_leptons};

/// Returns the native local EVA latch: at least one changed recipient's house
/// has PlayerControl(+1ED). No owner-equality filter or RNG draw occurs here.
pub(crate) fn apply_speed_crate(
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    center: DriveCoord,
    radius: i32,
    multiplier: NativeF64Bits,
    limit: Option<u16>,
) -> bool {
    let ares = rules.ares_form();
    let mut announce = false;
    // This arm has no callback that changes the display vector. Coordinate
    // getters are retained XYZ; Ares writes the permanent Ext+90 and its
    // derived Foot+580 through the same attachment projection.
    for &id in substrate
        .display
        .members(crate::sim::world::display_layers::DisplayLayer::GROUND)
    {
        let Some(entity) = substrate.entities.get_mut(id) else {
            continue;
        };
        if !entity.category().is_foot() {
            continue;
        }
        let position = position_world_coord(&entity.position);
        if distance_3d_leptons(
            [center.x, center.y, center.z],
            [position.x, position.y, position.z],
        ) >= radius
        {
            continue;
        }
        // Ares Speed2@1005FA36 excludes WhatAmI3, not stock Aircraft2.
        // Original vtable+2C: Unit7F5C70->746E20 returns1,
        // Aircraft7E22A4->41C180 returns2, Infantry7EB058->523340 returns15.
        // RTTI3 is AircraftType7E2868->41CFB0, never a GameEntity/Foot.
        if !rules.ares() && entity.category() == EntityCategory::Aircraft {
            continue;
        }
        let accepted = match limit {
            None => entity.foot_speed.accept_speed_crate(multiplier),
            // VERA's Upgrade Crate Limit: below `limit` Speed crates, one
            // more stacks ([`super::effects::speed_level_ratio`]).
            Some(limit) => {
                let level = entity
                    .seldom
                    .crate_multipliers
                    .level(super::effects::UpgradeKind::Speed);
                // A stack at its cap takes no more crates.
                level < limit && super::effects::speed_crate_changes(multiplier, level) && {
                    entity
                        .foot_speed
                        .stack_speed_crate(super::effects::speed_level_ratio(multiplier, level));
                    entity
                        .seldom
                        .crate_multipliers
                        .bump(super::effects::UpgradeKind::Speed);
                    true
                }
            }
        };
        if accepted {
            // Installed Speed2 hook1005FA00 stores Ext+90, then calls
            //100460A0 before returning to the ordinary recipient loop.
            if ares {
                entity.recompute_ares_attached_stats(rules, interner);
            }
            announce |= houses
                .get(&entity.owner())
                .is_some_and(|house| house.player_control());
        }
    }
    announce
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
    use crate::sim::world::Simulation;
    use crate::sim::{combat::Health, game_entity::GameEntity, house_state::HouseState};
    use crate::util::fixed_math::SimFixed;

    #[test]
    fn lifecycle_ground_membership_controls_recipients_independently_of_logic() {
        use crate::sim::world::{PlacementEvidence, RevealPosition, RevealRequest};
        let mut sim = Simulation::new();
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nSpeed=4\n",
        ))
        .unwrap();
        let owner = sim.interner.intern("Americans");
        let type_id = sim.interner.intern("E1");
        for id in 1..=3 {
            assert_eq!(sim.substrate.allocate_stable_id(), id);
            let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                10,
                0,
                0,
                owner,
                Health::new(100),
                type_id,
                EntityCategory::Infantry,
                0,
                5,
                true,
            );
            entity.position.set_sub_x_for_test(SimFixed::from_num(128));
            entity.position.set_sub_y_for_test(SimFixed::from_num(128));
            sim.substrate.entities.insert_pair((entity, hot));
            if id != 3 {
                sim.try_reveal_entity(
                    id,
                    RevealRequest {
                        position: RevealPosition::new(
                            10,
                            10,
                            0,
                            None,
                            SimFixed::from_num(128),
                            SimFixed::from_num(128),
                        ),
                        placement: PlacementEvidence::MarkSucceeded,
                        logic_eligible: id == 2,
                    },
                );
            }
        }
        sim.object_conceal(2);
        assert!(sim.substrate.logic.as_slice().is_empty());
        let multiplier = NativeF64Bits::from_bits(1.2f64.to_bits());
        apply_speed_crate(
            &mut sim.substrate,
            &sim.houses,
            &rules,
            &sim.interner,
            DriveCoord {
                x: 2688,
                y: 2688,
                z: 0,
            },
            768,
            multiplier,
            None,
        );
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .foot_speed
                .crate_multiplier(),
            multiplier
        );
        for id in [2, 3] {
            assert_eq!(
                sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .foot_speed
                    .crate_multiplier(),
                NativeF64Bits::ONE
            );
        }
    }

    #[test]
    fn speed_crate_picker_and_recipient_use_profile_and_permanent_baseline() {
        use crate::rules::powerups::POWERUP_SPEED;
        use crate::rules::terrain_rules::LandType;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MOVER\n[InfantryTypes]\n0=SOLDIER\n[AircraftTypes]\n0=PLANE\n\
             [MOVER]\nStrength=100\nSpeed=4\n[SOLDIER]\nStrength=100\nSpeed=4\n[PLANE]\nStrength=100\nSpeed=4\n",
        )).unwrap();
        let factor = NativeF64Bits::from_bits(0x3ff3_3333_3333_3333);
        for (category, name) in [
            (EntityCategory::Unit, "MOVER"),
            (EntityCategory::Infantry, "SOLDIER"),
            (EntityCategory::Aircraft, "PLANE"),
        ] {
            for already_upgraded in [false, true] {
                let mut sim = Simulation::with_seed(17);
                let owner = sim.interner.intern("Americans");
                sim.houses
                    .register(HouseState::new(owner, 0, None, true, 0, 10));
                let id = sim.substrate.allocate_stable_id();
                let mut entity =
                    GameEntity::test_default_of_category(id, name, "Americans", 10, 10, category);
                entity.set_owner_for_test(owner);
                entity.set_type_ref_for_test(sim.interner.intern(name));
                entity.position.set_sub_x_for_test(SimFixed::from_num(128));
                entity.position.set_sub_y_for_test(SimFixed::from_num(128));
                if already_upgraded {
                    assert!(entity.foot_speed.accept_speed_crate(factor));
                }
                sim.substrate.entities.insert(entity);
                // Explicit ground-display recipient input, including Aircraft.
                // This checks class admission, not aircraft crate reachability
                // or a Fly/Jumpjet movement-speed equivalence claim.
                sim.substrate.display.submit(
                    id,
                    Some(crate::sim::world::display_layers::DisplayLayer::GROUND),
                );
                let expected =
                    !already_upgraded && (rules.ares() || category != EntityCategory::Aircraft);
                let slot = super::super::pickup::multiplayer_eligible_slot(
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.houses,
                    &rules,
                    id,
                    LandType::Clear.as_index(),
                    POWERUP_SPEED,
                    None,
                    false,
                );
                assert_eq!(
                    slot == POWERUP_SPEED,
                    expected,
                    "{category:?} prior={already_upgraded}"
                );
                let position = position_world_coord(&sim.entities().get(id).unwrap().position);
                let announced = apply_speed_crate(
                    &mut sim.substrate,
                    &sim.houses,
                    &rules,
                    &sim.interner,
                    DriveCoord {
                        x: position.x,
                        y: position.y,
                        z: position.z,
                    },
                    1,
                    factor,
                    None,
                );
                assert_eq!(announced, expected, "{category:?} prior={already_upgraded}");
                let state = &sim.entities().get(id).unwrap().foot_speed;
                assert_eq!(
                    state.crate_multiplier(),
                    if expected || already_upgraded {
                        factor
                    } else {
                        NativeF64Bits::ONE
                    }
                );
                assert!(!state.attached());
            }
        }
    }

    /// Offers a tank of `rules` `crates` Speed crates of `factor` under the
    /// Upgrade Crate Limit `limit`; returns each slot the pickup chose and the
    /// tank's crate speed after it.
    fn offer_speed_crates(
        rules: &RuleSet,
        factor: f64,
        limit: u16,
        crates: usize,
    ) -> Vec<(usize, f64)> {
        use crate::rules::powerups::POWERUP_SPEED;
        use crate::rules::terrain_rules::LandType;
        let mut sim = Simulation::with_seed(17);
        let owner = sim.interner.intern("Americans");
        sim.houses
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        let id = sim.substrate.allocate_stable_id();
        let mut entity = GameEntity::test_default_of_category(
            id,
            "MOVER",
            "Americans",
            10,
            10,
            EntityCategory::Unit,
        );
        entity.set_owner_for_test(owner);
        entity.set_type_ref_for_test(sim.interner.intern("MOVER"));
        sim.substrate.entities.insert(entity);
        sim.substrate.display.submit(
            id,
            Some(crate::sim::world::display_layers::DisplayLayer::GROUND),
        );
        let position = position_world_coord(&sim.entities().get(id).unwrap().position);
        let center = DriveCoord {
            x: position.x,
            y: position.y,
            z: position.z,
        };
        let factor = NativeF64Bits::from_bits(factor.to_bits());
        let mut multipliers = Vec::new();
        for _ in 0..crates {
            let slot = super::super::pickup::multiplayer_eligible_slot(
                &sim.substrate.entities,
                &sim.interner,
                &sim.houses,
                rules,
                id,
                LandType::Clear.as_index(),
                POWERUP_SPEED,
                Some(limit),
                false,
            );
            let taken = apply_speed_crate(
                &mut sim.substrate,
                &sim.houses,
                rules,
                &sim.interner,
                center,
                1,
                factor,
                Some(limit),
            );
            assert_eq!(slot == POWERUP_SPEED, taken);
            let speed = sim
                .entities()
                .get(id)
                .unwrap()
                .foot_speed
                .crate_multiplier();
            multipliers.push((slot, f64::from_bits(speed.bits())));
        }
        multipliers
    }

    /// VERA's Upgrade Crate Limit: a sped-up tank still takes Speed crates
    /// below the limit, each adding the first one's bonus (1.2, 1.4), and
    /// refuses the next.
    #[test]
    fn speed_crates_stack_up_to_the_upgrade_crate_limit() {
        use crate::rules::powerups::{POWERUP_MONEY, POWERUP_SPEED};
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Powerups]\nSpeed=10,SPEED,yes,1.2\n\
             [VehicleTypes]\n0=MOVER\n[MOVER]\nStrength=100\nSpeed=4\n",
        ))
        .unwrap();
        let multipliers = offer_speed_crates(&rules, 1.2, 2, 3);
        assert_eq!(multipliers[0].0, POWERUP_SPEED);
        assert!((multipliers[0].1 - 1.2).abs() < 1e-12, "{multipliers:?}");
        assert!((multipliers[1].1 - 1.4).abs() < 1e-12, "{multipliers:?}");
        assert_eq!(multipliers[2], (POWERUP_MONEY, multipliers[1].1));
    }

    /// Below a high limit, a stack at three times the speed refuses the next
    /// Speed crate: the slot re-rolls instead of using up a crate that does
    /// nothing.
    #[test]
    fn a_speed_stack_at_its_cap_rerolls_the_next_speed_crate() {
        use crate::rules::powerups::{POWERUP_MONEY, POWERUP_SPEED};
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Powerups]\nSpeed=10,SPEED,yes,1.2\n\
             [VehicleTypes]\n0=MOVER\n[MOVER]\nStrength=100\nSpeed=4\n",
        ))
        .unwrap();
        let multipliers = offer_speed_crates(&rules, 1.2, 64, 12);
        let taken = multipliers
            .iter()
            .take_while(|(slot, _)| *slot == POWERUP_SPEED)
            .count();
        assert_eq!(taken, 10, "{multipliers:?}");
        let capped = multipliers[taken - 1].1;
        assert!((capped - 3.0).abs() < 1e-9, "{multipliers:?}");
        assert!(
            multipliers[taken..]
                .iter()
                .all(|&(slot, speed)| slot == POWERUP_MONEY && speed == capped),
            "{multipliers:?}"
        );
    }

    #[test]
    fn overflowing_modded_speed_magnitude_caps_cleanly_without_nan() {
        use crate::rules::powerups::{POWERUP_MONEY, POWERUP_SPEED};
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Powerups]\nSpeed=10,SPEED,yes,1e309\n\
             [VehicleTypes]\n0=MOVER\n[MOVER]\nStrength=100\nSpeed=4\n",
        ))
        .unwrap();
        let multipliers = offer_speed_crates(&rules, f64::INFINITY, 4, 2);
        assert_eq!(multipliers[0], (POWERUP_SPEED, 3.0));
        assert_eq!(multipliers[1], (POWERUP_MONEY, 3.0));
    }

    #[test]
    fn original_speed_effect_updates_live_foot_speed_for_every_recipient() {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/crate_speed_effect.json",
        ))
        .unwrap();
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[InfantryTypes]\n0=E1\n[E1]\nSpeed=4\nStrength=100\n",
        ))
        .unwrap();
        let object = rules.object("E1").unwrap();
        assert_eq!(rows.len(), 23);
        for row in rows {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let mut sim = Simulation::new();
            let type_id = sim.interner.intern("E1");
            let mut members = Vec::new();
            for (index, actor) in input["actors"].as_array().unwrap().iter().enumerate() {
                if actor.is_null() {
                    members.push(0);
                    continue;
                }
                let id = index as u64 + 1;
                members.push(id);
                let owner = sim
                    .interner
                    .intern(&format!("H{}", actor["house"].as_u64().unwrap_or(0)));
                let house = sim.houses.get_or_register_for_test(owner, || {
                    HouseState::new(owner, 0, None, false, 0, 10)
                });
                house.set_player_control_for_test(
                    actor["player_controlled"].as_u64().unwrap_or(0) != 0,
                );
                let category = if actor["flags"].as_u64().unwrap_or(4) & 4 == 0 {
                    EntityCategory::Structure
                } else {
                    match actor["kind"].as_str().unwrap_or("infantry") {
                        "unit" => EntityCategory::Unit,
                        "aircraft" => EntityCategory::Aircraft,
                        _ => EntityCategory::Infantry,
                    }
                };
                let (mut entity, hot) = GameEntity::new_at_frame_zero_for_test(
                    id,
                    10,
                    10,
                    0,
                    0,
                    owner,
                    Health::new(100),
                    type_id,
                    category,
                    0,
                    5,
                    true,
                );
                let delta: [i32; 3] = input["actors"][index]["delta"]
                    .as_array()
                    .map_or([0; 3], |v| {
                        std::array::from_fn(|i| v[i].as_i64().unwrap() as i32)
                    });
                let x = 2688 + delta[0];
                let y = 2688 + delta[1];
                entity.position.set_rx_for_test(x.div_euclid(256) as u16);
                entity.position.set_ry_for_test(y.div_euclid(256) as u16);
                entity
                    .position
                    .set_sub_x_for_test(SimFixed::from_num(x.rem_euclid(256)));
                entity
                    .position
                    .set_sub_y_for_test(SimFixed::from_num(y.rem_euclid(256)));
                entity.position.set_exact_z_leptons_for_test(Some(delta[2]));
                // JSON's approximate f64 decoder can round the lower neighbor
                // of1.0 to1.0. Use the bytes observed before original execution.
                let factor = NativeF64Bits::from_bits(
                    u64::from_str_radix(row["initial_factors"][index].as_str().unwrap(), 16)
                        .unwrap(),
                );
                assert!(entity.foot_speed.accept_speed_crate(factor));
                sim.substrate.entities.insert_pair((entity, hot));
                // The effect corpus supplies membership independently of
                // GetLayer/Unlimbo. Display registration has its own corpus.
                sim.substrate.display.submit(
                    id,
                    Some(crate::sim::world::display_layers::DisplayLayer::GROUND),
                );
            }
            let center = DriveCoord {
                x: 2688,
                y: 2688,
                z: crate::util::lepton::ground_height_leptons(
                    input["level"].as_u64().unwrap_or(0) as u8,
                    input["slope"].as_u64().unwrap_or(0) as u8,
                    2688,
                    2688,
                )
                .unwrap(),
            };
            let rng_before = sim.scenario_rng.logical_state();
            let announce = apply_speed_crate(
                &mut sim.substrate,
                &sim.houses,
                &rules,
                &sim.interner,
                center,
                input["radius"].as_i64().unwrap_or(768) as i32,
                NativeF64Bits::from_bits(
                    u64::from_str_radix(row["multiplier_bits"].as_str().unwrap(), 16).unwrap(),
                ),
                None,
            );
            assert_eq!(announce, row["announce"].as_bool().unwrap(), "{name}");
            assert_eq!(sim.scenario_rng.logical_state(), rng_before, "{name}");
            for (index, id) in members.into_iter().enumerate() {
                if id == 0 {
                    continue;
                }
                let entity = sim.substrate.entities.get(id).unwrap();
                assert_eq!(
                    format!("{:016x}", entity.foot_speed.crate_multiplier().bits()),
                    row["factors"][index].as_str().unwrap(),
                    "{name} #{index}"
                );
                // The corpus supplies native TechnoType+678=10, which the
                // existing retail Speed=4 loader projection produces in Rust.
                let speed = crate::sim::combat::veterancy::entity_mover_speed_leptons_per_second(
                    entity,
                    Some(object),
                    4,
                    1.0,
                    crate::sim::movement::owner_speed_bonus(&sim.houses, entity, Some(object)),
                );
                assert_eq!(
                    (speed / SimFixed::from_num(15)).to_num::<i32>(),
                    row["foot_speeds"][index].as_i64().unwrap() as i32,
                    "{name} #{index}"
                );
            }
        }
    }
}

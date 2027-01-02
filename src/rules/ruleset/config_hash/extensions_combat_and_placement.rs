//! Phobos combat, movement, placement, and Kratos display/attitude extensions.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;

use crate::rules::object_type::{AircraftEdgeMode, ObjectCategory};
use crate::util::state_hasher::StateHasher;

use super::super::RuleSet;

impl RuleSet {
    pub(super) fn hash_combat_and_placement_extensions(&self, hasher: &mut StateHasher) {
        // Phobos curtain organics, extra tint and deploy carry change damage,
        // death and the converted object's invulnerability state. Hash the
        // globals while Phobos plays; a type override enters only when its
        // resolved tuple differs from the global tuple, so an explicit value
        // equal to the default does not split a room.
        if self.phobos() {
            b"phobos-invulnerability-v1".hash(hasher);
            let globals = &self.invulnerability_globals;
            let global_effective =
                |options: &crate::rules::invulnerability_rules::CurtainTypeOptions,
                 curtain: &crate::rules::invulnerability_rules::CurtainGlobals| {
                    (
                        options.kept_on_deploy.unwrap_or(curtain.kept_on_deploy),
                        options
                            .effect_on_organics
                            .unwrap_or(curtain.effect_on_organics),
                        options
                            .kill_warhead
                            .clone()
                            .or_else(|| curtain.kill_organics_warhead.clone()),
                    )
                };
            let global_curtains = (
                global_effective(&Default::default(), &globals.iron_curtain),
                global_effective(&Default::default(), &globals.force_shield),
            );
            let global = (
                global_curtains,
                globals.iron_curtain_extra_tint.to_bits(),
                globals.force_shield_extra_tint.to_bits(),
            );
            global.hash(hasher);
            let type_overrides = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let effective = (
                        global_effective(
                            &object.phobos_invulnerability.iron_curtain,
                            &globals.iron_curtain,
                        ),
                        global_effective(
                            &object.phobos_invulnerability.force_shield,
                            &globals.force_shield,
                        ),
                    );
                    (effective != global.0)
                        .then_some(((object.category, object.id.to_ascii_uppercase()), effective))
                })
                .collect::<BTreeMap<_, _>>();
            if !type_overrides.is_empty() {
                type_overrides.hash(hasher);
            }
        }
        // A warhead's shield overrides and the global decloak fallback change
        // damage and cloak outcomes. Hash each only when it leaves the stock
        // value, so a stock game keeps its original digest.
        let shield_warheads = Self::by_upper_id(
            self.warhead_entries()
                .filter(|(_, warhead)| {
                    warhead.shield != crate::rules::phobos_shields::ShieldWarheadRules::default()
                })
                .map(|(id, warhead)| (id, &warhead.shield)),
        );
        if !shield_warheads.is_empty() {
            b"phobos-shield-warheads-v1".hash(hasher);
            shield_warheads.hash(hasher);
        }
        if !self.general.decloak_damaged_targets {
            b"phobos-decloak-damaged-targets-v1".hash(hasher);
            false.hash(hasher);
        }
        // The targeting over-optimisation switch decides which target a walk
        // takes, so it is part of the match's identity — but only while Phobos
        // plays: with the switch off the key changes nothing, and a stock game
        // hashes nothing.
        if self.phobos && self.general.disable_overoptimization_in_targeting {
            b"phobos-disable-overoptimization-in-targeting-v1".hash(hasher);
            true.hash(hasher);
        }
        // The fixed precision changes what every repair tick charges, so a game
        // that switches it on is a different match. With the key off the hook's
        // own integer fallback plays, which the Phobos part already covers.
        if self.phobos && self.general.fix_repair_step_cost {
            b"phobos-fix-repair-step-cost-v1".hash(hasher);
            true.hash(hasher);
        }
        // `AllowDeployControlledMCV` admits deploy and repack orders for a
        // mind-controlled MCV or yard. Only an enabled key changes the match;
        // the default false leaves a stock game's hash and saves alone.
        if self.phobos && self.general.allow_deploy_controlled_mcv {
            b"phobos-allow-deploy-controlled-mcv-v1".hash(hasher);
            true.hash(hasher);
        }
        // Phobos' per-side and per-type targeting delays and its first-scan
        // distribution change when an object scans. Only authored values add
        // the tag, so a Phobos game that sets none of the keys keeps its
        // earlier digest and its saves.
        let targeting_delays = &self.general.targeting_delays;
        let typed_targeting_delays: BTreeMap<&str, _> = if self.phobos {
            self.object_list
                .iter()
                .filter(|object| object.targeting_delays.any_set())
                .map(|object| (object.id.as_str(), object.targeting_delays))
                .collect()
        } else {
            BTreeMap::new()
        };
        if self.phobos
            && (targeting_delays.delays.any_set()
                || targeting_delays.distribute_targeting_frame
                || !targeting_delays.distribute_targeting_frame_ai_only
                || !typed_targeting_delays.is_empty())
        {
            b"phobos-targeting-delay-v1".hash(hasher);
            targeting_delays.hash(hasher);
            typed_targeting_delays.hash(hasher);
        }
        // A BuildingType's ART `IsAnimDelayedBurst=false` changes when its
        // burst fires while Phobos is on. ART is parsed after the projection,
        // so `from_passes_with_art` carries its key into the switch; with the
        // switch off the retained ART answer changes no simulation behaviour.
        let instant_bursts: BTreeSet<&str> = self
            .object_list
            .iter()
            .filter(|object| {
                object.category == ObjectCategory::Building
                    && self
                        .art()
                        .resolve_metadata_entry(&object.id, &object.image)
                        .is_some_and(|art| art.is_anim_delayed_fire && !art.is_anim_delayed_burst)
            })
            .map(|object| object.id.as_str())
            .collect();
        if self.phobos && !instant_bursts.is_empty() {
            b"phobos-anim-delayed-burst-off-v1".hash(hasher);
            instant_bursts.hash(hasher);
        }
        // With Phobos playing the moving check defaults off, so both values
        // change who takes a mission in motion; tag the domain either way.
        if self.phobos {
            b"phobos-ready-to-next-mission-moving-check-v1".hash(hasher);
            self.general.ready_to_next_mission_moving_check.hash(hasher);
            // Tank-bunker admission and its install cadence change what a
            // match does; hash authored values only, so a Phobos game that
            // never uses the feature keeps its earlier digest.
            let has_bunker = self.object_list.iter().any(|object| object.bunker);
            let bunker_types: BTreeMap<(crate::rules::object_type::ObjectCategory, String), _> =
                if has_bunker {
                    self.object_list
                        .iter()
                        .filter(|object| {
                            object.bunkerable_anyway
                                || (object.bunker
                                    && object.bunker_state_update_delay.is_some_and(|delay| {
                                        delay != self.general.bunker_state_update_delay
                                    }))
                        })
                        .map(|object| {
                            (
                                (object.category, object.id.to_ascii_uppercase()),
                                (object.bunkerable_anyway, object.bunker_state_update_delay),
                            )
                        })
                        .collect()
                } else {
                    BTreeMap::new()
                };
            if (has_bunker && self.general.bunker_state_update_delay != 15)
                || !bunker_types.is_empty()
            {
                b"phobos-bunker-enhancement-v1".hash(hasher);
                self.general.bunker_state_update_delay.hash(hasher);
                bunker_types.hash(hasher);
            }
            // ApproachTarget.PursuitTarget and StopWhenInRange change where a
            // mover ends up and when it stops; hash only authored values so a
            // Phobos game without them keeps its earlier digest.
            let approach_targets: BTreeMap<(crate::rules::object_type::ObjectCategory, String), _> =
                self.object_list
                    .iter()
                    .filter(|object| {
                        object.approach_target_pursuit_target()
                            || object.approach_target_stop_when_in_range().is_some()
                    })
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.approach_target_pursuit_target(),
                                object.approach_target_stop_when_in_range(),
                            ),
                        )
                    })
                    .collect();
            if self.general.approach_target_stop_when_in_range || !approach_targets.is_empty() {
                b"phobos-approach-target-v1".hash(hasher);
                self.general.approach_target_stop_when_in_range.hash(hasher);
                approach_targets.hash(hasher);
            }
            // BuildingWaypoints admits Structures to planning; Cloning.Powered
            // changes when a Cloning=yes building produces copies. Each
            // changes a match only when it differs from its stock answer
            // (respectively false and true), so hash just those types plus
            // the global switch that names the first.
            if self.general.building_waypoints {
                b"phobos-building-waypoints-v1".hash(hasher);
                self.general.building_waypoints.hash(hasher);
            }
            let unpowered_clones: BTreeSet<&str> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.category == ObjectCategory::Building
                        && object.cloning
                        && !object.cloning_powered
                })
                .map(|object| object.id.as_str())
                .collect();
            if !unpowered_clones.is_empty() {
                b"phobos-cloning-powered-off-v1".hash(hasher);
                unpowered_clones.hash(hasher);
            }
            // KeepTargetOnMove changes whether a mover keeps firing at what it
            // already had; hash only types that author it.
            let keep_targets: BTreeMap<(crate::rules::object_type::ObjectCategory, String), _> =
                self.object_list
                    .iter()
                    .filter(|object| object.keep_target_on_move)
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.keep_target_on_move_weapon,
                                object.keep_target_on_move_no_more_pursuit,
                                object.keep_target_on_move_extra_distance,
                            ),
                        )
                    })
                    .collect();
            if !keep_targets.is_empty() {
                b"phobos-keep-target-on-move-v1".hash(hasher);
                keep_targets.hash(hasher);
            }
            // FiringForceScatter changes whether an aircraft's attack pushes
            // the target cell's units to move. The stock and global-true
            // answers add nothing; otherwise hash the global and the authored
            // aircraft values that resolve against it.
            let scatter_values: BTreeMap<(crate::rules::object_type::ObjectCategory, String), _> =
                self.object_list
                    .iter()
                    .filter(|object| {
                        object.category == crate::rules::object_type::ObjectCategory::Aircraft
                            && object.firing_force_scatter().is_some()
                    })
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            object.firing_force_scatter(),
                        )
                    })
                    .collect();
            if !self.aircraft_firing_force_scatter
                || scatter_values.values().any(|value| *value == Some(false))
            {
                b"phobos-firing-force-scatter-v1".hash(hasher);
                self.aircraft_firing_force_scatter.hash(hasher);
                scatter_values.hash(hasher);
            }
            // Grinding permissions and extras change which units a grinder
            // accepts, whether it plays their death sounds, and whether a
            // refund fires its weapon. A stock Phobos grinder adds no tag.
            let grinding_values: BTreeMap<(crate::rules::object_type::ObjectCategory, String), _> =
                self.object_list
                    .iter()
                    .filter(|object| {
                        object.category == crate::rules::object_type::ObjectCategory::Building
                            && (object.grinding_allow_allies
                                || !object.grinding_allow_owner
                                || !object.grinding_allow_types.is_empty()
                                || !object.grinding_disallow_types.is_empty()
                                || !object.grinding_play_die_sound
                                || object.grinding_sound.is_some()
                                || object.grinding_weapon.is_some()
                                || object.grinding_weapon_required_credits != 0)
                    })
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.grinding_allow_allies,
                                object.grinding_allow_owner,
                                object.grinding_allow_types.clone(),
                                object.grinding_disallow_types.clone(),
                                object.grinding_play_die_sound,
                                object.grinding_sound.clone(),
                                object.grinding_weapon.clone(),
                                object.grinding_weapon_required_credits,
                            ),
                        )
                    })
                    .collect();
            if !grinding_values.is_empty() {
                b"phobos-grinding-extras-v1".hash(hasher);
                grinding_values.hash(hasher);
            }
            // ConsideredVehicle replaces the stock `IsVehicle` answer for a
            // BuildingType, changing EVA, selection and unit-count decisions.
            // Hash authored values only; absent values keep the earlier digest.
            let considered_vehicle_values: BTreeMap<String, bool> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Building
                })
                .filter_map(|object| {
                    object
                        .phobos_considered_vehicle()
                        .map(|value| (object.id.to_ascii_uppercase(), value))
                })
                .collect();
            if !considered_vehicle_values.is_empty() {
                b"phobos-building-considered-vehicle-v1".hash(hasher);
                considered_vehicle_values.hash(hasher);
            }
            // IsALoaner replaces the stock Selectable/Landable/camera
            // determination for an AircraftType, so authored values change
            // multiplayer compatibility. Absent values keep the earlier digest.
            let loaner_values: BTreeMap<String, bool> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Aircraft
                })
                .filter_map(|object| {
                    object
                        .phobos_is_a_loaner()
                        .map(|value| (object.id.to_ascii_uppercase(), value))
                })
                .collect();
            if !loaner_values.is_empty() {
                b"phobos-aircraft-is-a-loaner-v1".hash(hasher);
                loaner_values.hash(hasher);
            }
            // CurleyShuffle changes whether an aircraft moves between attack
            // passes. The global alone already changes this, so hash only the
            // AircraftTypes that author the per-type override.
            let curley_shuffle_values: BTreeMap<String, bool> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Aircraft
                })
                .filter_map(|object| {
                    object
                        .curley_shuffle
                        .map(|value| (object.id.to_ascii_uppercase(), value))
                })
                .collect();
            if !curley_shuffle_values.is_empty() {
                b"phobos-aircraft-curley-shuffle-v1".hash(hasher);
                curley_shuffle_values.hash(hasher);
            }
        }
        // Ammo.AddOnDeploy changes a Vehicle's ammo on a completed simple
        // deploy or undeploy; hash only authored non-zero values so a Phobos
        // game without the key keeps its earlier digest.
        let deploy_ammo: BTreeMap<String, i32> = self
            .object_list
            .iter()
            .filter(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Vehicle
                    && object.ammo_add_on_deploy != 0
            })
            .map(|object| (object.id.to_ascii_uppercase(), object.ammo_add_on_deploy))
            .collect();
        if self.phobos && !deploy_ammo.is_empty() {
            b"phobos-ammo-add-on-deploy-v1".hash(hasher);
            deploy_ammo.hash(hasher);
        }
        // Phobos `FootExt::CannotMove`: `Speed=0` makes a Vehicle stationary.
        // Only a Phobos game reaches the behaviour, so a stock game keeps its
        // earlier digest even when a retail type happens to have Speed 0.
        let fixed_vehicles: BTreeSet<String> = self
            .object_list
            .iter()
            .filter(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Vehicle
                    && object.speed == 0
            })
            .map(|object| object.id.to_ascii_uppercase())
            .collect();
        if self.phobos && !fixed_vehicles.is_empty() {
            b"phobos-fixed-vehicles-v1".hash(hasher);
            fixed_vehicles.hash(hasher);
        }
        // Phobos `NoTurret.TrackTarget` is effective through the nullable
        // VehicleType override and the global. Hash only effective overrides,
        // and only while the extension switch is on.
        let track_target: BTreeMap<String, bool> = self
            .object_list
            .iter()
            .filter(|object| object.category == crate::rules::object_type::ObjectCategory::Vehicle)
            .filter_map(|object| {
                object
                    .no_turret_track_target
                    .map(|value| (object.id.to_ascii_uppercase(), value))
            })
            .collect();
        if self.phobos && (self.general.no_turret_track_target || !track_target.is_empty()) {
            b"phobos-no-turret-track-target-v1".hash(hasher);
            self.general.no_turret_track_target.hash(hasher);
            track_target.hash(hasher);
        }
        // Phobos `AircraftTypeExt::SpawnDistanceFromTarget` and `SpawnHeight`
        // move and raise reinforcement aircraft. Hash only authored values,
        // and only while the extension switch is on, so a stock game or a
        // Phobos game that authors neither key keeps its earlier digest.
        let reinforcement_aircraft: BTreeMap<String, (Option<i32>, Option<i32>)> = self
            .object_list
            .iter()
            .filter(|object| object.category == crate::rules::object_type::ObjectCategory::Aircraft)
            .filter(|object| {
                object.spawn_distance_from_target.is_some() || object.spawn_height.is_some()
            })
            .map(|object| {
                (
                    object.id.to_ascii_uppercase(),
                    (object.spawn_distance_from_target, object.spawn_height),
                )
            })
            .collect();
        if self.phobos && !reinforcement_aircraft.is_empty() {
            b"phobos-reinforcement-aircraft-spawn-v1".hash(hasher);
            reinforcement_aircraft.hash(hasher);
        }
        // Phobos `SpawnFromEdge` / `RetreatToEdge` select a different edge
        // without changing distance or height. Keep their block separate so a
        // game that authors only the older pair keeps its earlier digest.
        let aircraft_edge_modes: BTreeMap<
            String,
            (Option<AircraftEdgeMode>, Option<AircraftEdgeMode>),
        > = self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Aircraft)
            .filter(|object| object.spawn_from_edge.is_some() || object.retreat_to_edge.is_some())
            .map(|object| {
                (
                    object.id.to_ascii_uppercase(),
                    (object.spawn_from_edge, object.retreat_to_edge),
                )
            })
            .collect();
        let non_default_globals = self.general.aircraft_spawn_from_edge != AircraftEdgeMode::Owner
            || self.general.aircraft_retreat_to_edge != AircraftEdgeMode::Owner;
        if self.phobos && (!aircraft_edge_modes.is_empty() || non_default_globals) {
            b"phobos-reinforcement-aircraft-edge-v1".hash(hasher);
            self.general.aircraft_spawn_from_edge.hash(hasher);
            self.general.aircraft_retreat_to_edge.hash(hasher);
            aircraft_edge_modes.hash(hasher);
        }
        // Placement preview is drawing-only, but its authored rules are part
        // of the match's identity while Phobos plays. Keep a stock game out of
        // the digest: only hash a non-default global or a building that
        // authored one of the per-type keys.
        let placement_preview_changed = !self.placement_preview_globals.is_default()
            || self.object_list.iter().any(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Building
                    && (object.placement_preview() != true
                        || object.placement_preview_shape().is_some()
                        || object.placement_preview_shape_frame().is_some()
                        || object.placement_preview_offset() != [0, -15, 1]
                        || !object.placement_preview_remap()
                        || object.placement_preview_palette().is_some()
                        || object.placement_preview_translucency().is_some())
            });
        if self.phobos && placement_preview_changed {
            b"phobos-placement-preview-v1".hash(hasher);
            self.placement_preview_globals.hash(hasher);
            self.object_list
                .iter()
                .filter(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Building
                })
                .map(|object| {
                    (
                        &object.id,
                        object.placement_preview(),
                        object.placement_preview_shape(),
                        object.placement_preview_shape_frame(),
                        object.placement_preview_offset(),
                        object.placement_preview_remap(),
                        object.placement_preview_palette(),
                        object.placement_preview_translucency(),
                    )
                })
                .collect::<Vec<_>>()
                .hash(hasher);
        }
        let digital_used = !self.digital_display_types.types().is_empty()
            || self.digital_display_globals
                != crate::rules::digital_display::DigitalDisplayGlobals::default()
            || self.object_list.iter().any(|object| {
                !object.digital_display_types().is_empty()
                    || object.digital_display_disable()
                    || object.digital_display_health_fake_at_disguise().is_some()
            });
        if digital_used {
            b"phobos-digital-display-v1".hash(hasher);
            self.digital_display_types.hash(hasher);
            self.digital_display_globals.hash(hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        &object.id,
                        object.digital_display_types(),
                        object.digital_display_disable(),
                        object.digital_display_health_fake_at_disguise(),
                    )
                })
                .collect::<Vec<_>>()
                .hash(hasher);
        }
        // Phobos `[General] BuildingStartFacing[.Random]` and a BuildingType's
        // `StartFacing[.Random]` decide the direction a new building appears
        // in, so they are part of the match's identity while Phobos plays.
        // A stock game that authors none of them hashes nothing.
        let building_start_facing_changed = self.general.building_start_facing != 0
            || self.general.building_start_facing_random
            || self.object_list.iter().any(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Building
                    && (object.start_facing().is_some() || object.start_facing_random().is_some())
            });
        if self.phobos && building_start_facing_changed {
            b"phobos-building-start-facing-v1".hash(hasher);
            self.general.building_start_facing.hash(hasher);
            self.general.building_start_facing_random.hash(hasher);
            self.object_list
                .iter()
                .filter(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Building
                })
                .map(|object| {
                    (
                        &object.id,
                        object.start_facing(),
                        object.start_facing_random(),
                    )
                })
                .collect::<Vec<_>>()
                .hash(hasher);
        }
        // Phobos `[AudioVisual] PoseDir.Production` and `PoseDir.Field` decide
        // the default direction of produced aircraft and field landings. Stock
        // data sets neither, so it adds no tag; a key that only repeats the
        // fallback still names the rule the match plays under.
        if self.phobos
            && (self.general.pose_dir_production_override.is_some()
                || self.general.pose_dir_field_override.is_some())
        {
            b"phobos-pose-dir-split-v1".hash(hasher);
            self.general.pose_dir_production_override.hash(hasher);
            self.general.pose_dir_field_override.hash(hasher);
        }
        if self.object_list.iter().any(|object| {
            object.health_bar_permanent()
                || object.health_bar_hide()
                || object.health_bar_hide_pips()
                || object.health_bar_permanent_pip_scale()
        }) {
            b"phobos-health-bar-v1".hash(hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        &object.id,
                        object.health_bar_permanent(),
                        object.health_bar_hide(),
                        object.health_bar_hide_pips(),
                        object.health_bar_permanent_pip_scale(),
                    )
                })
                .collect::<Vec<_>>()
                .hash(hasher);
        }
        // Kratos HealthText is display-only; custom text rules join the digest
        // only while Kratos plays so a game that authors none keeps its old
        // identity.
        if self.kratos()
            && self.object_list.iter().any(|object| {
                let class = crate::rules::kratos_health_text::HealthTextClass::from_object_category(
                    object.category,
                );
                *object.kratos_health_text()
                    != crate::rules::kratos_health_text::HealthTextData::default_for(class)
            })
        {
            b"kratos-health-text-v1".hash(hasher);
            self.object_list
                .iter()
                .map(|object| (&object.id, object.kratos_health_text()))
                .collect::<Vec<_>>()
                .hash(hasher);
        }
        if self.kratos()
            && (self.kratos_damage_text_disabled
                || self.kratos_damage_text_default
                    != crate::rules::kratos_damage_text::DamageTextData::default()
                || self.warhead_types.iter().any(|warhead| {
                    *warhead.kratos_damage_text()
                        != crate::rules::kratos_damage_text::DamageTextData::default()
                }))
        {
            b"kratos-damage-text-v1".hash(hasher);
            self.kratos_damage_text_disabled.hash(hasher);
            self.kratos_damage_text_default.hash(hasher);
            let mut warheads: Vec<_> = self
                .warhead_entries()
                .map(|(id, warhead)| (id.as_str(), warhead.kratos_damage_text()))
                .collect();
            warheads.sort_by(|a, b| a.0.cmp(b.0));
            warheads.hash(hasher);
        }
        // Kratos BuildingRange is display-only; customized building ranges join
        // the digest while Kratos plays so default rules keep their old identity.
        if self.kratos()
            && self.object_list.iter().any(|object| {
                object.category == ObjectCategory::Building
                    && *object.kratos_building_range()
                        != crate::rules::kratos_building_range::KratosBuildingRangeData::default()
            })
        {
            b"kratos-building-range-v1".hash(hasher);
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Building)
                .map(|object| (&object.id, object.kratos_building_range()))
                .collect::<Vec<_>>()
                .hash(hasher);
        }
        // Kratos AircraftAttitude changes simulation pitch and spawn child
        // facings; customized aircraft settings join the digest while Kratos
        // plays so default rules keep their old identity.
        if self.kratos()
            && self.object_list.iter().any(|object| {
                object.category == ObjectCategory::Aircraft
                && *object.kratos_aircraft_attitude()
                    != crate::rules::kratos_aircraft_attitude::KratosAircraftAttitudeData::default()
            })
        {
            b"kratos-aircraft-attitude-v1".hash(hasher);
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Aircraft)
                .map(|object| (&object.id, object.kratos_aircraft_attitude()))
                .collect::<Vec<_>>()
                .hash(hasher);
        }
        struct StockBuildingUpgrade<'a>(&'a crate::rules::building_upgrade::BuildingUpgradeRules);
        impl std::hash::Hash for StockBuildingUpgrade<'_> {
            fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
                self.0.hash_stock_config(state);
            }
        }
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| {
                (
                    object.id.to_ascii_uppercase(),
                    StockBuildingUpgrade(object.building_upgrade()),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // Phobos AutoDeath and PassengerDeletion change when a unit dies or
        // what a transport does to its passengers. Their per-type settings and
        // the four AutoDeath globals join the digest only when a type uses the
        // chain, so a stock game keeps its old hash.
        if self
            .object_list
            .iter()
            .any(|object| object.phobos_auto_death().behavior.is_some())
        {
            b"phobos-auto-death-v1".hash(hasher);
            self.object_list
                .iter()
                .map(|object| (&object.id, object.phobos_auto_death()))
                .collect::<BTreeMap<_, _>>()
                .hash(hasher);
            (
                self.combat_damage.auto_death_allow_limboed,
                self.combat_damage.auto_death_technos_exist_allow_limboed,
                self.combat_damage
                    .auto_death_technos_dont_exist_allow_limboed,
                self.combat_damage
                    .auto_death_on_owner_change_ignore_revert_on_exit,
            )
                .hash(hasher);
        }
        if self
            .object_list
            .iter()
            .any(|object| object.phobos_passenger_deletion().is_some())
        {
            b"phobos-passenger-deletion-v1".hash(hasher);
            for object in &self.object_list {
                let Some(settings) = object.phobos_passenger_deletion() else {
                    continue;
                };
                object.id.hash(hasher);
                settings.rate.hash(hasher);
                settings.rate_size_multiply.hash(hasher);
                settings.use_cost_as_rate.hash(hasher);
                settings.cost_multiplier.to_bits().hash(hasher);
                settings.cost_rate_cap.hash(hasher);
                settings.allowed_houses.bits().hash(hasher);
                settings.dont_score.hash(hasher);
                settings.soylent.hash(hasher);
                settings.soylent_multiplier.to_bits().hash(hasher);
                settings.soylent_allowed_houses.bits().hash(hasher);
                settings.display_soylent.hash(hasher);
                settings.display_soylent_to_houses.bits().hash(hasher);
                settings.display_soylent_offset.hash(hasher);
                settings.report_sound.hash(hasher);
                settings.anim.hash(hasher);
                settings.under_emp.hash(hasher);
            }
        }
    }
}

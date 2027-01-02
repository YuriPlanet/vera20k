//! Phobos warhead debris, NPatch fixes, AI dehardcoding, and general toggles.

use std::collections::BTreeMap;
use std::hash::Hash;

use crate::util::state_hasher::StateHasher;

use super::super::RuleSet;

impl RuleSet {
    pub(super) fn hash_phobos_warheads_and_ai_rules(&self, hasher: &mut StateHasher) {
        // Phobos warhead debris keys only alter the Phobos debris hook;
        // absent or default values leave the earlier digest unchanged.
        if self.phobos() {
            let warheads = Self::by_upper_id(self.warhead_entries().filter_map(|(id, warhead)| {
                let anims = warhead.debris_anims();
                let conventional = warhead.debris_conventional();
                let limit = warhead.debris_types_limit();
                let minimums = warhead.debris_minimums();
                (anims.is_some()
                    || conventional.is_some()
                    || limit.is_some()
                    || !minimums.is_empty())
                .then_some((id, (anims, conventional, limit, minimums)))
            }));
            if self.general.debris_conventional || !warheads.is_empty() {
                b"phobos-warhead-debris-settings-v1".hash(hasher);
                self.general.debris_conventional.hash(hasher);
                warheads.hash(hasher);
            }
        }
        // Phobos warhead rocker amplitude keys only alter the Phobos rocker
        // hook; absent or default values leave the earlier digest unchanged.
        if self.phobos() {
            let warheads = Self::by_upper_id(self.warhead_entries().filter_map(|(id, warhead)| {
                let multiplier = warhead.rocker_amplitude_multiplier().to_bits();
                let override_value = warhead.rocker_amplitude_override();
                (multiplier != 1.0_f64.to_bits() || override_value.is_some())
                    .then_some((id, (multiplier, override_value)))
            }));
            if !warheads.is_empty() {
                b"phobos-warhead-rocker-amplitude-v1".hash(hasher);
                warheads.hash(hasher);
            }
        }
        // Phobos parasite hooks (`Parasite.CullingTarget`,
        // `Parasite.ParticleSystem`, `Parasite.DisableParticleSystem` and
        // `Parasite.GrappleAnim`) change the bite and grapple outcomes only
        // while Phobos is on; absent or default values keep the earlier digest.
        if self.phobos() {
            let warheads = Self::by_upper_id(self.warhead_entries().filter_map(|(id, warhead)| {
                let particle_system = warhead.parasite_particle_system();
                let disable_particle_system = warhead.parasite_disable_particle_system();
                let culling_target = warhead.parasite_culling_target().bits();
                let grapple_anim = warhead.parasite_grapple_anim();
                (particle_system.is_some()
                    || disable_particle_system.is_some()
                    || culling_target != crate::rules::phobos_crit::AffectedTarget::INFANTRY.bits()
                    || grapple_anim.is_some())
                .then_some((
                    id,
                    (
                        particle_system,
                        disable_particle_system,
                        culling_target,
                        grapple_anim,
                    ),
                ))
            }));
            let global_disable = self.combat_damage.parasite_disable_particle_system;
            let global_grapple = &self.general.parasite_grapple_anim;
            if global_disable || global_grapple.is_some() || !warheads.is_empty() {
                b"phobos-parasite-settings-v1".hash(hasher);
                global_grapple.hash(hasher);
                global_disable.hash(hasher);
                warheads.hash(hasher);
            }
        }
        for voxel_anim in &self.voxel_anim_types {
            (
                &voxel_anim.name,
                &voxel_anim.spawns,
                &voxel_anim.bounce_anim,
                &voxel_anim.expire_anim,
                &voxel_anim.trailer_anim,
                &voxel_anim.warhead,
                &voxel_anim.attached_system,
            )
                .hash(hasher);
        }
        // Phobos VoxelAnimTypeExt: the trailer cadence, the water landing's
        // wake/splash lists and the two expiry switches change what a match
        // plays, so a Phobos game hashes them. Their defaults never depend on
        // a key, and games without Phobos stay off the digest.
        if self.phobos() {
            b"phobos-voxel-anim-behaviour-v1".hash(hasher);
            Self::by_upper_id(self.object_list.iter().map(|object| {
                (
                    &object.id,
                    (
                        &object.debris_maximums,
                        &object.debris_minimums,
                        object.debris_types_limit,
                    ),
                )
            }))
            .hash(hasher);
            for voxel_anim in &self.voxel_anim_types {
                (
                    voxel_anim.trailer_spawn_delay,
                    voxel_anim.explode_on_water,
                    voxel_anim.warhead_detonate,
                    &voxel_anim.wake_anims,
                    &voxel_anim.splash_anims,
                    voxel_anim.splash_anims_pick_random,
                )
                    .hash(hasher);
            }
        }
        self.anim_type_references.hash(hasher);
        self.combat_damage.ammo_crate_damage.hash(hasher);
        // Native retained defaults can differ with identical incoming INIs.
        self.combat_damage.tiberium_explosion_damage.hash(hasher);
        for tiberium in self.tiberium_types.types() {
            (
                &tiberium.section,
                tiberium.color_scheme(),
                tiberium.debris(),
                tiberium.image(),
            )
                .hash(hasher);
        }
        // Ares TiberiumExt and the TechnoTypeExt tiberium/harvester keys keep
        // retained reads. Defaults leave the stock hash unchanged.
        if self.ares {
            let tiberium_ext = self
                .tiberium_types
                .types()
                .iter()
                .filter(|tiberium| tiberium.ares() != &Default::default())
                .map(|tiberium| (&tiberium.section, tiberium.ares()))
                .collect::<Vec<_>>();
            let techno_tiberium = self
                .object_list
                .iter()
                .filter(|object| object.techno_combat().tiberium() != &Default::default())
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.techno_combat().tiberium(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !tiberium_ext.is_empty() || !techno_tiberium.is_empty() {
                b"ares-tiberium-rules-v1".hash(hasher);
                tiberium_ext.hash(hasher);
                techno_tiberium.hash(hasher);
            }
        }
        self.general.barrel_explode.hash(hasher);
        self.general.barrel_debris.hash(hasher);
        for kind in &self.voxel_anim_types {
            kind.damage.hash(hasher);
        }
        self.combat_damage.flame_damage().hash(hasher);
        (
            self.combat_damage.flame_damage2(),
            &self.bridge_warheads.c4_name,
            &self.bridge_warheads.crush_name,
            &self.bridge_warheads.ion_cannon_name,
            &self.combat_damage.ivan_warhead,
            &self.combat_damage.drain_animation_type,
            &self.mind_control.controlled_anim,
            &self.mind_control.perma_controlled_anim,
            &self.radiation.site_warhead,
            &self.general.mutate_warhead,
            &self.general.mutate_explosion_warhead,
            &self.general.empulse_warhead,
        )
            .hash(hasher);
        if self.phobos {
            if !self.mind_control.mind_control_ignore_size
                || self.mind_control.mind_control_link_visible_to_house
                    != crate::rules::phobos_shields::AffectedHouse::ALL
                || self.mind_control.multi_mind_control_release_victim
            {
                b"phobos-mind-control-globals-v1".hash(hasher);
                self.mind_control.mind_control_ignore_size.hash(hasher);
                self.mind_control
                    .mind_control_link_visible_to_house
                    .bits()
                    .hash(hasher);
                self.mind_control
                    .multi_mind_control_release_victim
                    .hash(hasher);
            }
            let control_sizes = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let value = (
                    object.mind_control_range_limit,
                    object.mind_control_ignore_size,
                    object.mind_control_size,
                    object
                        .mind_control_link_visible_to_house
                        .map(|house| house.bits()),
                    object.multi_mind_control_release_victim,
                );
                (value != (0, None, 1, None, None)).then_some((&object.id, value))
            }));
            if !control_sizes.is_empty() {
                b"phobos-mind-control-size-v1".hash(hasher);
                control_sizes.hash(hasher);
            }
        }
        let general = &self.general;
        if self.phobos {
            let wake_globals = (
                general.walk_locomotor_makes_wake,
                general.hover_locomotor_makes_wake,
                general.drive_locomotor_makes_wake,
                general.ship_locomotor_makes_wake,
                general.wake_grapple.as_deref(),
                general.wake_sinking.as_deref(),
            );
            let type_wakes = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let config = object.phobos_wake_config();
                    (config != (None, None, None, None))
                        .then_some(((object.category, object.id.to_ascii_uppercase()), config))
                })
                .collect::<BTreeMap<_, _>>();
            if wake_globals != (false, true, true, true, None, None) || !type_wakes.is_empty() {
                b"phobos-custom-wake-v1".hash(hasher);
                wake_globals.hash(hasher);
                type_wakes.hash(hasher);
            }
            let fire_globals = (&general.small_fire.name, &general.large_fire.name);
            if !fire_globals.0.is_empty() || !fire_globals.1.is_empty() {
                b"phobos-fire-anim-globals-v1".hash(hasher);
                fire_globals.hash(hasher);
            }
        }
        if self.npatch() {
            b"npatch-features-v1".hash(hasher);
        }
        if self.npatch_fixes() {
            b"npatch-fixes-v1".hash(hasher);
        }
        if self.npatch() {
            general.vehicle_parachute.hash(hasher);
        }
        (
            (
                &general.ore_twinkle,
                &general.barrel_particle,
                &general.nuke_take_off,
                &general.wake.name,
                &general.warp_in.name,
                &general.warp_out.name,
                &general.warp_away.name,
                &general.chrono_sparkle1.name,
                &general.move_flash.name,
                &general.parachute_shp,
            ),
            (
                &general.dominator_warhead,
                &general.dominator_first_anim,
                &general.dominator_second_anim,
                &general.chrono_placement_anim,
                &general.chrono_blast_anim,
                &general.chrono_blast_dest_anim,
                &general.iron_curtain_invoke_anim,
                &general.force_shield_invoke_anim,
                &general.infantry_death_anims,
            ),
            (
                &general.engineer_infantry,
                &general.technician,
                &general.allied_crew,
                &general.soviet_crew,
                &general.third_crew,
            ),
        )
            .hash(hasher);
        general
            .damage_fire_types
            .iter()
            .map(|anim| &anim.name)
            .collect::<Vec<_>>()
            .hash(hasher);
        general.on_fire.hash(hasher);
        (
            &general.dead_bodies,
            &general.base_unit_types,
            &general.pad_aircraft_types,
            &self.shipyard_types,
            &self.repair_bay_types,
            &self.harvester_unit_types,
        )
            .hash(hasher);
        (
            (
                &self.build_const_types,
                &self.build_power_types,
                &self.build_refinery_types,
                &self.build_barracks_types,
                &self.build_tech_types,
                &self.build_weapons_types,
            ),
            (
                &self.build_radar_types,
                &self.allied_base_defense_types,
                &self.soviet_base_defense_types,
                &self.third_base_defense_types,
                &self.concrete_wall_types,
                &self.ns_gate_types,
                &self.ew_gate_types,
            ),
        )
            .hash(hasher);
        self.crate_rules.hash_stock(hasher);
        self.missile_spawn.hash(hasher);
        let damage = &self.combat_damage;
        (
            &damage.default_large_grey_smoke_system,
            &damage.default_small_grey_smoke_system,
            &damage.default_spark_system,
            &damage.default_large_red_smoke_system,
            &damage.default_small_red_smoke_system,
            &damage.default_debris_smoke_system,
            &damage.default_fire_stream_system,
            &damage.default_test_particle_system,
            &damage.default_repair_particle_system,
        )
            .hash(hasher);
        self.general.missile_rot_var.to_bits().hash(hasher);
        self.general.safety_altitude.hash(hasher);
        self.general.line_trail_color_override.hash(hasher);
        self.general.chrono_beam_color.hash(hasher);
        self.general.lightning_warhead.hash(hasher);
        self.general.weather_con_bolt_explosion.hash(hasher);
        self.general.weapon_nullify_anim.hash(hasher);
        // Only while on, so a game without the queue hashes as before it.
        if self.general.building_production_queue {
            b"building-production-queue".hash(hasher);
        }
        // Only while on, so a game that plays the original's bugs hashes as
        // before the switch.
        if self.general.fix_original_bugs {
            b"fix-original-bugs-v1".hash(hasher);
        }
        // Only while on, so a game without the per-factory queues hashes as
        // before them.
        if self.general.per_factory_queues {
            b"per-factory-queues".hash(hasher);
        }
        // Routes and the number of re-paths answered in a frame can change.
        if self.general.astar_corridor {
            let tag: &[u8] = b"astar-corridor-v22";
            tag.hash(hasher);
        }
        // VERA improvement: on by default; hash only when switched off so stock
        // rules keep their existing config hash while explicit `=no` differs.
        if !self.general.collapse_isolated_fences {
            b"no-collapse-isolated-fences".hash(hasher);
        }
        if !self.general.collapse_detached_bridges {
            b"no-collapse-detached-bridges".hash(hasher);
        }
        if !self.general.pause_uncaptured_tech_anims {
            b"no-pause-uncaptured-tech-anims".hash(hasher);
        }
        if !self.general.stop_sold_gattling_sound {
            b"no-stop-sold-gattling-sound".hash(hasher);
        }
        // Absent, Fix Original Gameplay Bugs decides it (hashed above); an
        // explicit key decides it whatever the switch says. Only `=no` adds a
        // tag, as when the key defaulted to yes: an explicit `=yes` plays as
        // it always did, so saves and replays written with it keep their
        // digest, and its key text already sets it apart from an absent key
        // through `source_ini_hash`.
        if self.general.alternate_single_burst_unit_sides == Some(false) {
            b"no-alternate-single-burst-unit-sides".hash(hasher);
        }
        if !self.general.unselectable_spawned_aircraft {
            b"no-unselectable-spawned-aircraft".hash(hasher);
        }
        if !self.general.reset_scenario_screen_shake {
            b"no-reset-scenario-screen-shake".hash(hasher);
        }
        if !self.general.clear_held_scroll_keys_on_pause {
            b"no-clear-held-scroll-keys-on-pause".hash(hasher);
        }
        if self.phobos {
            b"phobos-ai-dehardcode-v1".hash(hasher);
            self.general.ai_fire_sale.hash(hasher);
            self.general.ai_fire_sale_delay.hash(hasher);
            self.general.ai_all_to_hunt.hash(hasher);
            self.general.gather_when_mcv_deploy.hash(hasher);
            self.general.unit_power_drain.hash(hasher);
            // Paradropped Infantry and Units take a mission after landing. The
            // globals and only the types that author an override decide it;
            // default values add no tag, so a game with none keeps its
            // identity. With Phobos off the feature's readers and this block
            // are inert.
            let paradrop_missions =
                Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                    let value = (object.paradrop_mission(), object.ai_paradrop_mission());
                    (value.0.is_some() || value.1.is_some()).then_some((&object.id, value))
                }));
            if self.general.paradrop_mission != crate::rules::mission_data::MissionType::Guard
                || self.general.ai_paradrop_mission != crate::rules::mission_data::MissionType::Hunt
                || !paradrop_missions.is_empty()
            {
                b"phobos-paradrop-mission-v1".hash(hasher);
                self.general.paradrop_mission.hash(hasher);
                self.general.ai_paradrop_mission.hash(hasher);
                paradrop_missions.hash(hasher);
            }
            // The paradrop plane's drop spacing decides when units land, and a
            // negative end delay decides whether it leaves the map at all. Both
            // keys live in AircraftTypeExt, so only an AircraftType's authored
            // value counts; default values add no tag, so a game with none
            // keeps its identity.
            let paradrop_delays = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                if object.category != crate::rules::object_type::ObjectCategory::Aircraft {
                    return None;
                }
                let value = (object.paradrop_delay(), object.paradrop_end_delay());
                (value.0.is_some() || value.1.is_some()).then_some((&object.id, value))
            }));
            if self.general.paradrop_delay != 5
                || self.general.paradrop_end_delay != 5
                || !paradrop_delays.is_empty()
            {
                b"phobos-paradrop-delay-v1".hash(hasher);
                self.general.paradrop_delay.hash(hasher);
                self.general.paradrop_end_delay.hash(hasher);
                paradrop_delays.hash(hasher);
            }
            let guard_ranges = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let value = (object.area_guard_range, object.max_guard_range);
                (value
                    != (
                        None,
                        crate::rules::object_type::DEFAULT_MAX_GUARD_RANGE_LEPTONS,
                    ))
                    .then_some((&object.id, value))
            }));
            if !guard_ranges.is_empty() {
                b"phobos-guard-range-v1".hash(hasher);
                guard_ranges.hash(hasher);
            }
            let subterranean = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let value = (object.subterranean_height, object.subterranean_speed);
                (value != (None, None)).then_some((&object.id, value))
            }));
            if self.general.subterranean_height != -0x100
                || self.general.subterranean_speed != 19
                || !subterranean.is_empty()
            {
                b"phobos-subterranean-travel-v1".hash(hasher);
                self.general.subterranean_height.hash(hasher);
                self.general.subterranean_speed.hash(hasher);
                subterranean.hash(hasher);
            }
            self.general.art_image_swap.hash(hasher);
            let damaged_speeds = Self::by_upper_id(
                self.object_list
                    .iter()
                    .filter_map(|object| object.damaged_speed().map(|value| (&object.id, value))),
            );
            if self.general.damaged_speed
                != crate::rules::phobos_damaged_speed::DEFAULT_DAMAGED_SPEED
                || !damaged_speeds.is_empty()
            {
                b"phobos-damaged-speed-v1".hash(hasher);
                self.general.damaged_speed.hash(hasher);
                damaged_speeds.hash(hasher);
            }
            b"phobos-alternate-flh-v1".hash(hasher);
            self.general.alternate_flh_on_turret.hash(hasher);
            self.general.alternate_flh_apply_vehicle.hash(hasher);
            Self::by_upper_id(self.object_list.iter().map(|object| {
                (
                    &object.id,
                    (
                        object.alternate_flh_on_turret(),
                        object.alternate_flh_apply_vehicle(),
                    ),
                )
            }))
            .hash(hasher);
            let alternate5 = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                object
                    .alternate_fire_flh_five()
                    .map(|port| (&object.id, port))
            }));
            if !alternate5.is_empty() {
                b"phobos-alternate-flh5-v1".hash(hasher);
                alternate5.hash(hasher);
            }
            // Phobos' `AlternateFLHs` of an open-topped type, whose riders
            // fire from them, where they answer apart from the stock five and
            // `AlternateFLH5`: a later rules pass appended its ports again, a
            // key after `AlternateFLH5` added one, or Phobos' parser read one
            // of the first five apart from the stock reader. A game without
            // any of these keeps its identity.
            let alternate_flhs = Self::by_upper_id(
                self.object_list
                    .iter()
                    .filter(|object| object.open_topped)
                    .filter_map(|object| {
                        object
                            .distinct_phobos_alternate_fire_flhs()
                            .map(|ports| (&object.id, ports))
                    }),
            );
            if !alternate_flhs.is_empty() {
                b"phobos-alternate-flhs-v1".hash(hasher);
                alternate_flhs.hash(hasher);
            }
            let multi_turret = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                (object.extra_turret_count() > 0).then(|| {
                    (
                        &object.id,
                        (
                            object.extra_turret_count(),
                            object.burst_per_turret(),
                            object.extra_turret_offsets(),
                        ),
                    )
                })
            }));
            if !multi_turret.is_empty() {
                b"phobos-unit-multi-turret-v1".hash(hasher);
                multi_turret.hash(hasher);
            }
            b"phobos-power-surplus-v1".hash(hasher);
            self.general.enable_power_surplus.hash(hasher);
            self.general.power_surplus.hash(hasher);
            self.general
                .power_surplus_scale_to_drain_amount
                .hash(hasher);
            let allow_damage_on_self =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, warhead)| {
                    warhead.allow_damage_on_self().map(|allow| (name, allow))
                }));
            if !allow_damage_on_self.is_empty() {
                b"phobos-warhead-allow-damage-on-self-v1".hash(hasher);
                allow_damage_on_self.hash(hasher);
            }
            if self.general.allow_damage_on_self {
                b"phobos-allow-damage-on-self-global-v1".hash(hasher);
                true.hash(hasher);
            }
            let combat_light_globals = (
                self.phobos_visuals.combat_light_detail_level,
                self.phobos_visuals.combat_light_detail_level_check_colored,
            );
            if combat_light_globals != (0, false) {
                b"phobos-warhead-combat-light-globals-v1".hash(hasher);
                combat_light_globals.hash(hasher);
            }
            let combat_light_baseline = (
                combat_light_globals.0,
                combat_light_globals.1,
                1.0_f64.to_bits(),
                false,
            );
            let combat_light_warheads =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, warhead)| {
                    let effective = (
                        warhead.combat_light_detail_level(combat_light_globals.0),
                        warhead.combat_light_detail_level_check_colored(combat_light_globals.1),
                        warhead.combat_light_chance().to_bits(),
                        warhead.cl_is_black(),
                    );
                    (effective != combat_light_baseline).then_some((name, effective))
                }));
            if !combat_light_warheads.is_empty() {
                b"phobos-warhead-combat-light-v1".hash(hasher);
                combat_light_warheads.hash(hasher);
            }
            b"phobos-crate-rules-v2".hash(hasher);
            (
                !self.crate_rules.free_mcv_present || self.crate_rules.free_mcv,
                self.crate_rules.crate_only_on_land,
                self.crate_rules.unit_crate_vehicle_cap,
                self.crate_rules.heal_base_no_scatter.unwrap_or(true),
                self.crate_rules.free_mcv_credits_threshold,
            )
                .hash(hasher);
            let crate_goodie_rerolls =
                Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                    let bits = object.crate_goodie_reroll_chance.bits();
                    (f64::from_bits(bits) > 0.0).then_some((&object.id, bits))
                }));
            if !crate_goodie_rerolls.is_empty() {
                b"phobos-crate-goodie-reroll-v1".hash(hasher);
                crate_goodie_rerolls.hash(hasher);
            }
            let sinking_globals = (
                self.general.sinkable,
                self.general.sink_speed,
                self.general.sinkable_squid_grab,
            );
            let sinking_types = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let value = (
                    object.sinkable,
                    object.sink_speed,
                    object.sinkable_squid_grab,
                );
                (value != (None, None, None)).then_some((&object.id, value))
            }));
            if sinking_globals != (None, 5, true) || !sinking_types.is_empty() {
                b"phobos-sinking-v1".hash(hasher);
                sinking_globals.hash(hasher);
                sinking_types.hash(hasher);
            }
        }
        self.combat_damage.splash_list.hash(hasher);
        self.combat_damage.death_weapon.hash(hasher);
        // The live family order is independent of HashMap iteration and may
        // survive earlier passes absent from the current source stack.
        self.weapon_array.hash(hasher);
        Self::by_upper_id(self.warhead_entries().map(|(name, wh)| {
            (
                name,
                (
                    wh.conventional,
                    wh.em_effect,
                    wh.sparky,
                    &wh.anim_list,
                    wh.verses_f64.map(f64::to_bits),
                ),
            )
        }))
        .hash(hasher);
        if self.phobos {
            let warhead_anims =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, warhead)| {
                    (warhead.phobos_anim
                        != crate::rules::phobos_warhead_anim::PhobosWarheadAnimRules::default())
                    .then_some((name, &warhead.phobos_anim))
                }));
            if !warhead_anims.is_empty() {
                b"phobos-warhead-anim-v1".hash(hasher);
                warhead_anims.hash(hasher);
            }
            if self.phobos_warhead_anim != Default::default() {
                b"phobos-warhead-anim-globals-v1".hash(hasher);
                self.phobos_warhead_anim.hash(hasher);
            }
        }
        if self.phobos {
            let control_anims =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, wh)| {
                    wh.mind_control_anim
                        .as_ref()
                        .map(|anim| (name, anim.to_ascii_uppercase()))
                }));
            if !control_anims.is_empty() {
                b"phobos-warhead-mind-control-anim-v1".hash(hasher);
                control_anims.hash(hasher);
            }
        }
        Self::by_upper_id(self.weapon_entries().map(|(id, weapon)| {
            (
                id,
                (
                    (
                        weapon.speed,
                        &weapon.projectile,
                        weapon.damage,
                        &weapon.warhead,
                        weapon.range_leptons,
                    ),
                    (
                        weapon.is_laser,
                        weapon.is_house_color,
                        weapon.is_big_laser,
                        weapon.laser_duration,
                        weapon.laser_inner_color,
                        weapon.laser_outer_color,
                        weapon.laser_outer_spread,
                    ),
                ),
            )
        }))
        .hash(hasher);
    }
}

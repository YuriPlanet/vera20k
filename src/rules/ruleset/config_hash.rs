//! `RuleSet::simulation_config_hash`: the compatibility identity of the
//! loaded rules and the ART inputs bound to them.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::{Hash, Hasher};

use crate::rules::object_type::{AircraftEdgeMode, ObjectCategory};
use crate::util::native_x87::NativeF64Bits;

use super::{RuleSet, default_fog_rate, default_shroud_rate};

impl RuleSet {
    /// Compatibility identity for processed rules plus the resolved animation,
    /// effect-frame, terrain-spawner frame, smudge-selection, projectile
    /// launch and TechnoType `CanBeHidden=` and `Palette=` ART inputs bound to
    /// this ruleset.
    /// Other asset-derived simulation inputs are added by later ownership
    /// slices and are not claimed by this hash yet. Replays and saves compare
    /// it across platforms, so it folds with the portable
    /// [`StateHasher`](crate::util::state_hasher::StateHasher).
    pub fn simulation_config_hash(&self) -> u64 {
        self.config_hash_with_pathfinder(
            self.general.astar_corridor.then_some(b"astar-corridor-v21"),
        )
    }

    /// Older saves used earlier corridor rules. The oldest of these
    /// used the original routes unless the saved rules
    /// explicitly enabled the corridor. Validate the entire old digest
    /// before upgrading a player save. Live matches and replays use the current one.
    pub fn matches_previous_pathfinder_save(&self, ini: &super::IniFile, saved: u64) -> bool {
        let enabled = ini
            .section_or_empty("General")
            .read_bool("AStarCorridor", false);
        if !self.general.astar_corridor {
            return false;
        }
        if self.config_hash_with_pathfinder(Some(b"astar-corridor-v20")) == saved {
            return true;
        }
        [false, true].into_iter().any(|include_affects_neutral| {
            [false, true].into_iter().any(|include_kratos_base_normal| {
                self.config_hash_for_save_with_compat(
                    Some(b"astar-corridor-v19"),
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                    include_affects_neutral,
                    include_kratos_base_normal,
                ) == saved
                    || self.config_hash_for_save_with_compat(
                        enabled.then_some(b"astar-corridor-v18"),
                        false,
                        false,
                        false,
                        false,
                        false,
                        false,
                        false,
                        false,
                        include_affects_neutral,
                        include_kratos_base_normal,
                    ) == saved
                    || self.config_hash_for_save_with_compat(
                        Some(b"astar-corridor-v19"),
                        false,
                        false,
                        false,
                        false,
                        true,
                        false,
                        false,
                        false,
                        include_affects_neutral,
                        include_kratos_base_normal,
                    ) == saved
                    || self.config_hash_for_save_with_compat(
                        enabled.then_some(b"astar-corridor-v18"),
                        false,
                        false,
                        false,
                        false,
                        true,
                        false,
                        false,
                        false,
                        include_affects_neutral,
                        include_kratos_base_normal,
                    ) == saved
            })
        })
    }

    /// Only player saves may use the digests from before the Phobos warhead
    /// debris hook, the Phobos debris settings, the Inviso flak-scatter fix,
    /// the Phobos rocker-amplitude hook, the Phobos parasite settings, the
    /// Phobos warhead Jumpjet overrides, the Temporal/Psychedelic settings, or
    /// the Kratos anim-damage fields were included. All other rules and bound
    /// assets must match.
    pub fn matches_previous_simulation_save(&self, ini: &super::IniFile, saved: u64) -> bool {
        let pathfinder: Option<&[u8]> =
            self.general.astar_corridor.then_some(b"astar-corridor-v20");
        const PHOBOS_DEBRIS: [(bool, bool, bool, bool, bool); 8] = [
            (false, false, false, false, false),
            (true, false, false, false, false),
            (true, true, false, false, false),
            (true, true, true, false, false),
            (false, false, false, true, false),
            (true, false, false, true, false),
            (true, true, false, true, false),
            (true, true, true, true, false),
        ];
        const KRATOS: [(bool, bool, bool, bool, bool); 8] = [
            (true, true, true, true, true),
            (true, true, false, false, false),
            (true, true, false, false, true),
            (true, true, true, false, false),
            (false, false, false, false, true),
            (true, false, false, false, true),
            (false, false, false, false, false),
            (true, false, false, false, false),
        ];
        let matches_flag_sets = |sets: &[(bool, bool, bool, bool, bool)],
                                 include_affects_neutral: bool,
                                 include_kratos_base_normal: bool| {
            [false, true].into_iter().any(|include_phobos_parasite| {
                sets.iter().any(|&(voxel, flak, warhead, rocker, kratos)| {
                    self.config_hash_for_save_with_compat(
                        pathfinder,
                        voxel,
                        flak,
                        warhead,
                        rocker,
                        kratos,
                        include_phobos_parasite,
                        false,
                        false,
                        include_affects_neutral,
                        include_kratos_base_normal,
                    ) == saved
                })
            })
        };
        [false, true].into_iter().any(|include_affects_neutral| {
            [false, true].into_iter().any(|include_kratos_base_normal| {
                (self.phobos()
                    && matches_flag_sets(
                        &PHOBOS_DEBRIS,
                        include_affects_neutral,
                        include_kratos_base_normal,
                    ))
                    || (self.kratos()
                        && matches_flag_sets(
                            &KRATOS,
                            include_affects_neutral,
                            include_kratos_base_normal,
                        ))
            })
        }) || self.matches_previous_pathfinder_save(ini, saved)
    }

    fn config_hash_with_pathfinder(&self, pathfinder: Option<&[u8]>) -> u64 {
        self.config_hash_for_save(pathfinder, true, true, true, true, true, true, true, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn config_hash_for_save(
        &self,
        pathfinder: Option<&[u8]>,
        include_voxel_debris: bool,
        include_phobos_flak_scatter: bool,
        include_warhead_debris: bool,
        include_rocker_amplitude: bool,
        include_kratos_anim_damage: bool,
        include_phobos_parasite: bool,
        include_warhead_jumpjet_override: bool,
        include_temporal_psychedelic: bool,
    ) -> u64 {
        self.config_hash_for_save_with_affects_neutral(
            pathfinder,
            include_voxel_debris,
            include_phobos_flak_scatter,
            include_warhead_debris,
            include_rocker_amplitude,
            include_kratos_anim_damage,
            include_phobos_parasite,
            include_warhead_jumpjet_override,
            include_temporal_psychedelic,
            true,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn config_hash_for_save_with_affects_neutral(
        &self,
        pathfinder: Option<&[u8]>,
        include_voxel_debris: bool,
        include_phobos_flak_scatter: bool,
        include_warhead_debris: bool,
        include_rocker_amplitude: bool,
        include_kratos_anim_damage: bool,
        include_phobos_parasite: bool,
        include_warhead_jumpjet_override: bool,
        include_temporal_psychedelic: bool,
        include_affects_neutral: bool,
    ) -> u64 {
        self.config_hash_for_save_with_compat(
            pathfinder,
            include_voxel_debris,
            include_phobos_flak_scatter,
            include_warhead_debris,
            include_rocker_amplitude,
            include_kratos_anim_damage,
            include_phobos_parasite,
            include_warhead_jumpjet_override,
            include_temporal_psychedelic,
            include_affects_neutral,
            true,
        )
    }

    #[cfg(all(test, tests_rules_o_z))]
    fn config_hash_for_save_with_kratos_base_normal(
        &self,
        pathfinder: Option<&[u8]>,
        include_voxel_debris: bool,
        include_phobos_flak_scatter: bool,
        include_warhead_debris: bool,
        include_rocker_amplitude: bool,
        include_kratos_anim_damage: bool,
        include_kratos_base_normal: bool,
    ) -> u64 {
        self.config_hash_for_save_with_compat(
            pathfinder,
            include_voxel_debris,
            include_phobos_flak_scatter,
            include_warhead_debris,
            include_rocker_amplitude,
            include_kratos_anim_damage,
            true,
            true,
            false,
            true,
            include_kratos_base_normal,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn config_hash_for_save_with_compat(
        &self,
        pathfinder: Option<&[u8]>,
        include_voxel_debris: bool,
        include_phobos_flak_scatter: bool,
        include_warhead_debris: bool,
        include_rocker_amplitude: bool,
        include_kratos_anim_damage: bool,
        include_phobos_parasite: bool,
        include_warhead_jumpjet_override: bool,
        include_temporal_psychedelic: bool,
        include_affects_neutral: bool,
        include_kratos_base_normal: bool,
    ) -> u64 {
        let mut hasher = crate::util::state_hasher::StateHasher::new();
        // v34: Country starting-veterancy; optional extensions add domains below.
        b"rules-simulation-config-v34".hash(&mut hasher);
        self.source_ini_hash.hash(&mut hasher);
        // Phobos' attack script actions read `[AITargetTypes]`; a stock game
        // has neither the section nor the actions, so it adds no tag.
        if self.phobos() && !self.ai_target_types.is_empty() {
            b"phobos-ai-target-types-v1".hash(&mut hasher);
            self.ai_target_types.hash(&mut hasher);
        }
        // Phobos per-type DropPod overrides change flight, landing and look.
        // Stock data authors none, so it adds no tag.
        if self.phobos() {
            let custom: BTreeMap<&str, &crate::rules::object_type::PhobosDropPod> = self
                .object_list
                .iter()
                .filter(|object| object.phobos_drop_pod().is_custom())
                .map(|object| (object.id.as_str(), object.phobos_drop_pod()))
                .collect();
            if !custom.is_empty() {
                b"phobos-drop-pod-v1".hash(&mut hasher);
                custom.hash(&mut hasher);
            }
        }
        // Eager and authored loads recover the same deck, including wooden rims.
        b"independent-high-bridge-deck-v6".hash(&mut hasher);
        // NPatch's side-indexed gate lists, wall overlays and random-country
        // limit change what a match plays. Keep stock data out of the hash:
        // their empty values and absent limit add no tag.
        let building_types = &self.general.building_types;
        if self.npatch()
            && (!building_types.side_gate_one.is_empty()
                || !building_types.side_gate_two.is_empty()
                || !building_types.overlay_walls.is_empty()
                || building_types.playable_countries.is_some())
        {
            b"npatch-side-features-v2".hash(&mut hasher);
            (
                &building_types.side_gate_one,
                &building_types.side_gate_two,
                &building_types.overlay_walls,
                building_types.playable_countries,
            )
                .hash(&mut hasher);
        }
        // A previous scenario's list survives RulesClass's Type reset even
        // when the incoming source text omits AIHateDelays.
        if !self.general.ai_hate_delays.is_empty() {
            b"ai-hate-delays-v1".hash(&mut hasher);
            self.general.ai_hate_delays.hash(&mut hasher);
        }
        // Identical current text can inherit different CombatDamage values.
        b"drain-money-controls-v1".hash(&mut hasher);
        self.general.drain_money_frame_delay.hash(&mut hasher);
        self.general.drain_money_amount.hash(&mut hasher);
        // The separately saved global89EA40 table can differ for identical
        // current INI text after earlier Process passes or a load.
        self.terrain_rules.hash(&mut hasher);
        // Phobos chrono presentation and per-type Teleport settings change
        // animation cadence, chosen anims and delays. The tag exists only for
        // a Phobos game so stock digests stay unchanged.
        if self.phobos() {
            b"phobos-chrono-teleport-v1".hash(&mut hasher);
            self.general
                .phobos_chrono_sparkle_display_delay
                .hash(&mut hasher);
            self.general
                .phobos_chrono_sparkle_building_display_positions
                .hash(&mut hasher);
            self.general
                .phobos_chrono_sphere_pre_delay
                .hash(&mut hasher);
            self.general.phobos_chrono_sphere_delay.hash(&mut hasher);
            if self.general.phobos_storage_tiberium_index >= 0 {
                b"phobos-storage-tiberium-index-v1".hash(&mut hasher);
                self.general.phobos_storage_tiberium_index.hash(&mut hasher);
            }
            for object in &self.object_list {
                if !object.phobos_warp_out.is_empty()
                    || !object.phobos_warp_in.is_empty()
                    || !object.phobos_chronoshift_warp_out.is_empty()
                    || !object.phobos_chronoshift_warp_in.is_empty()
                    || !object.phobos_warp_away.is_empty()
                    || object.phobos_chrono_trigger.is_some()
                    || object.phobos_chrono_distance_factor.is_some()
                    || object.phobos_chrono_minimum_delay.is_some()
                    || object.phobos_chrono_range_minimum.is_some()
                    || object.phobos_chrono_delay.is_some()
                    || object.phobos_chrono_sphere_pre_delay.is_some()
                    || object.phobos_chrono_sphere_delay.is_some()
                {
                    object.id.to_ascii_uppercase().hash(&mut hasher);
                    object.phobos_warp_out.hash(&mut hasher);
                    object.phobos_warp_in.hash(&mut hasher);
                    object.phobos_chronoshift_warp_out.hash(&mut hasher);
                    object.phobos_chronoshift_warp_in.hash(&mut hasher);
                    object.phobos_warp_away.hash(&mut hasher);
                    object.phobos_chrono_trigger.hash(&mut hasher);
                    object.phobos_chrono_distance_factor.hash(&mut hasher);
                    object.phobos_chrono_minimum_delay.hash(&mut hasher);
                    object.phobos_chrono_range_minimum.hash(&mut hasher);
                    object.phobos_chrono_delay.hash(&mut hasher);
                    object.phobos_chrono_sphere_pre_delay.hash(&mut hasher);
                    object.phobos_chrono_sphere_delay.hash(&mut hasher);
                }
            }
        }
        // ReadAudioVisual669A60/669A99/669FC3 can retain different fixed
        // sound references for identical current INI text after a reset/load.
        b"global-sound-references-v1".hash(&mut hasher);
        self.general.bomb_ticking_sound.hash(&mut hasher);
        self.general.bomb_attach_sound.hash(&mut hasher);
        self.general.psychic_reveal_activate_sound.hash(&mut hasher);
        [
            &self.general.gui_build_sound,
            &self.general.gui_tab_sound,
            &self.general.building_slam,
        ]
        .hash(&mut hasher);
        if self.ra2() {
            self.general.building_drop.hash(&mut hasher);
        }
        b"mind-control-sound-references-v1".hash(&mut hasher);
        (
            &self.mind_control.mind_control_sound,
            &self.mind_control.mind_cleared_sound,
            &self.mind_control.overload_sound,
        )
            .hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.mind_cleared_sound,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        b"infantry-sequence-bank-v1".hash(&mut hasher);
        Self::by_upper_id(self.object_list.iter().filter_map(|object| {
            object
                .infantry_sequence_bank()
                .map(|bank| (&object.id, bank))
        }))
        .hash(&mut hasher);

        b"powerups-v1".hash(&mut hasher);
        self.powerups.hash(&mut hasher);
        // ReadINI71551E..715720 can retain different weights for identical
        // current text. Include the projected bits and process-resident defaults.
        b"threat-coefficients-v1".hash(&mut hasher);
        self.general.threat_coefficient_defaults.hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.threat_coefficients(),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        b"attack-cursor-disguise-v1".hash(&mut hasher);
        self.general.attack_cursor_on_disguise.hash(&mut hasher);
        b"allow-shrouded-subterannean-moves-v1".hash(&mut hasher);
        self.general
            .allow_shrouded_subterannean_moves
            .hash(&mut hasher);
        // InfantryTypeRead52455F retains this byte across missing/invalid
        // reads; equal current source text may therefore evacuate differently.
        let mut civilian_types: Vec<_> = self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Infantry && object.civilian)
            .map(|object| object.id.to_ascii_uppercase())
            .collect();
        if !civilian_types.is_empty() {
            civilian_types.sort_unstable();
            b"infantry-civilian-v1".hash(&mut hasher);
            civilian_types.hash(&mut hasher);
        }
        // InfantryType ReadINI5245B8..5245F5 retains both theft bytes across
        // invalid later reads. Flattened text alone cannot identify that state.
        let mut theft_flags: Vec<_> = self
            .object_list
            .iter()
            .filter(|object| {
                object.category == ObjectCategory::Infantry
                    && (object.thief || object.vehicle_thief)
            })
            .map(|object| {
                (
                    object.id.to_ascii_uppercase(),
                    object.thief,
                    object.vehicle_thief,
                )
            })
            .collect();
        if !theft_flags.is_empty() {
            theft_flags.sort_unstable();
            b"infantry-theft-flags-v1".hash(&mut hasher);
            theft_flags.hash(&mut hasher);
        }
        // Firestorm's web keys (docs/en/ts-webs.md) keep their values across
        // passes (WarheadWeb::read_pass), as the theft bytes do. Left out
        // while no rules set them.
        let webs = Self::by_upper_id(
            self.warhead_entries()
                .filter_map(|(id, warhead)| warhead.web.map(|web| (id, web))),
        );
        let web_immune = Self::by_upper_id(
            self.object_list
                .iter()
                .filter(|object| object.is_web_immune)
                .map(|object| (&object.id, object.category)),
        );
        if !webs.is_empty() || !web_immune.is_empty() || self.general.webbed_infantry.is_some() {
            b"ts-webs-v1".hash(&mut hasher);
            webs.hash(&mut hasher);
            web_immune.hash(&mut hasher);
            self.general.webbed_infantry.hash(&mut hasher);
        }
        // OverlayRead5FE8BE / InitTheater5FE620 retain typed history that a
        // flattened Image key cannot recover; saved resource plans matter too.
        self.overlay_registry.hash_configuration(&mut hasher);
        // ObjectTypeRead5F93D5 can retain a different Voc ID for identical
        // current text. Keep concrete type identities distinct in the hash.
        b"object-crush-sounds-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.crush_sound,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Fixed ART foundation state is not covered by the layered RULES
        // source hash. Include retained declared/list/outline geometry, also
        // when a later rules pass no longer authors the original custom key.
        b"building-foundation-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), &object.foundation))
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // ReadOwners4750D0 retains an explicit zero RequiredHouses mask
        // through later absent/empty reads. Current-pass source text does
        // not encode this history; keep ordinary stock hashes unchanged.
        let mut empty_required_houses: Vec<_> = self
            .object_list
            .iter()
            .filter(|object| {
                object.required_houses.is_empty() && object.required_houses_mask(self) == 0
            })
            .map(|object| (object.category, object.id.to_ascii_uppercase()))
            .collect();
        if !empty_required_houses.is_empty() {
            empty_required_houses.sort_unstable();
            b"required-houses-explicit-empty-v1".hash(&mut hasher);
            empty_required_houses.hash(&mut hasher);
        }
        // Bullet46BEE0 retains this byte even when a later raw value is
        // invalid. Equal flattened INIs can therefore have different flight
        // damage. Preserve the previous hash domain for all-false stock rules.
        let mut degenerating_projectiles: Vec<_> = self
            .projectiles_iter()
            .filter(|projectile| projectile.degenerates)
            .map(|projectile| projectile.id.to_ascii_uppercase())
            .collect();
        if !degenerating_projectiles.is_empty() {
            degenerating_projectiles.sort();
            b"projectile-degenerates-v1".hash(&mut hasher);
            degenerating_projectiles.hash(&mut hasher);
        }
        // Per-pass gates and overlapping writes can retain different tables
        // for identical current sources.
        b"gattling-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (object.is_gattling, object.gattling_stages),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        b"country-parent-v1".hash(&mut hasher);
        // The native parent lookup scans registration order and checks Name
        // aliases as well as IDs. These retained inputs can differ after an
        // identical later pass, even when source_ini_hash is the same.
        self.country_ids
            .iter()
            .map(|id| {
                let country = &self.countries[id];
                (id, &country.name, &country.parent_country)
            })
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        b"country-starting-veterancy-v1".hash(&mut hasher);
        Self::by_upper_id(
            self.countries
                .iter()
                .map(|(id, country)| (id, &country.veteran_types)),
        )
        .hash(&mut hasher);
        // Peers must list the same lobby colours and draw a priority alike.
        // The leading `false` held the retired `unlimited` field and keeps a
        // released game's hash.
        b"skirmish-colors-v1".hash(&mut hasher);
        false.hash(&mut hasher);
        self.skirmish_color_mode.hash(&mut hasher);
        // Which plant a computer house splices is simulation state.
        if self.ares {
            b"ares-country-powerplants-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.countries
                    .iter()
                    .map(|(id, country)| (id, &country.power_plants)),
            )
            .hash(&mut hasher);
        }
        // Which units a country's paradrop sends is simulation state, so the
        // Ares country overrides enter the state hash alongside it.
        if self.ares {
            b"ares-country-paradrop-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.countries
                    .iter()
                    .map(|(id, country)| (id, &country.paradrop)),
            )
            .hash(&mut hasher);
        }
        #[cfg(feature = "phobos")]
        {
            b"phobos-super-availability-v1".hash(&mut hasher);
            self.phobos_super_weapon_metadata.hash(&mut hasher);
        }
        if self.kratos {
            if !self.kratos_attach_effect_types.types().is_empty()
                || self
                    .object_list
                    .iter()
                    .any(|object| object.kratos_attach_effect().has_non_default_config())
                || self
                    .weapon_types
                    .iter()
                    .any(|weapon| weapon.kratos_attach_effect.has_non_default_config())
                || self
                    .warhead_types
                    .iter()
                    .any(|warhead| warhead.kratos_attach_effect.has_non_default_config())
            {
                b"kratos-attach-effect-v1".hash(&mut hasher);
                let state = (
                    &self.kratos_attach_effect_types,
                    Self::by_upper_id(
                        self.object_list
                            .iter()
                            .map(|object| (&object.id, object.kratos_attach_effect())),
                    ),
                    Self::by_upper_id(
                        self.weapon_types
                            .iter()
                            .map(|weapon| (&weapon.id, &weapon.kratos_attach_effect)),
                    ),
                    Self::by_upper_id(
                        self.warhead_types
                            .iter()
                            .map(|warhead| (&warhead.id, &warhead.kratos_attach_effect)),
                    ),
                );
                match serde_json::to_vec(&state) {
                    Ok(bytes) => bytes.hash(&mut hasher),
                    Err(error) => {
                        log::warn!("Kratos AttachEffect rules do not serialize: {error}");
                        b"unserializable".hash(&mut hasher);
                    }
                }
            }
            if include_kratos_anim_damage {
                b"kratos-anim-damage-globals-v1".hash(&mut hasher);
                self.combat_damage
                    .allow_anim_damage_take_over_by_kratos
                    .hash(&mut hasher);
                self.combat_damage
                    .allow_damage_if_debris_hit_water
                    .hash(&mut hasher);
            }
            b"kratos-infantry-flh-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.object_list
                    .iter()
                    .filter(|object| {
                        object.category == ObjectCategory::Infantry && !object.fearless
                    })
                    .map(|object| (&object.id, object.kratos_crawling().arrays())),
            )
            .hash(&mut hasher);
            // Mobile BaseNormal providers change build-area admission. Tag the
            // domain only when Kratos data actually enables one so Kratos games
            // without these keys keep their previous digest.
            if include_kratos_base_normal {
                let mobile_base_normal = self.object_list.iter().any(|object| {
                    object.category != ObjectCategory::Building
                        && (object.base_normal || object.eligibile_for_ally_building)
                });
                if self.kratos_base_normal.any_enabled() || mobile_base_normal {
                    b"kratos-base-normal-v1".hash(&mut hasher);
                    self.kratos_base_normal.hash(&mut hasher);
                    Self::by_upper_id(
                        self.object_list
                            .iter()
                            .filter(|object| {
                                object.category != ObjectCategory::Building
                                    && (object.base_normal || object.eligibile_for_ally_building)
                            })
                            .map(|object| {
                                (
                                    &object.id,
                                    (object.base_normal, object.eligibile_for_ally_building),
                                )
                            }),
                    )
                    .hash(&mut hasher);
                }
            }
        }
        if self.phobos {
            self.parallel_ai_queues.hash_into(&mut hasher);
            // Phobos gained-self-heal: the caps and sharing switches change
            // how much a building heals; the pips are presentation only and
            // `SelfHealGainType` selects the arm. Tagged so stock data adds
            // nothing to the digest.
            b"phobos-self-heal-v1".hash(&mut hasher);
            self.general.infantry_gain_self_heal_cap.hash(&mut hasher);
            self.general.units_gain_self_heal_cap.hash(&mut hasher);
            self.general
                .gain_self_heal_allow_multiplay_passive
                .hash(&mut hasher);
            self.general
                .gain_self_heal_from_player_control
                .hash(&mut hasher);
            self.general.gain_self_heal_from_allies.hash(&mut hasher);
            Self::by_upper_id(
                self.object_list
                    .iter()
                    .map(|object| (&object.id, object.self_heal_gain_type)),
            )
            .hash(&mut hasher);
        }
        if self.phobos()
            && (self.combat_damage.anim_damage_dealt_by_invoker
                || self.combat_damage.anim_damage_apply_firepower_mult)
        {
            // Phobos anim damage attribution/firepower globals change how every
            // animation's damage is resolved. Tagged only when enabled so a
            // Phobos game not using them keeps its earlier digest.
            b"phobos-anim-damage-globals-v1".hash(&mut hasher);
            self.combat_damage
                .anim_damage_dealt_by_invoker
                .hash(&mut hasher);
            self.combat_damage
                .anim_damage_apply_firepower_mult
                .hash(&mut hasher);
        }
        if self.phobos {
            // `InfantryAutoDeploy` changes whether a computer infantryman
            // leaves the Foot body for the deploy arm. Keep stock data out of
            // the digest by tagging the domain only when a key resolves it.
            if self.general.infantry_auto_deploy
                || self
                    .object_list
                    .iter()
                    .any(|object| object.infantry_auto_deploy.is_some())
            {
                b"phobos-infantry-auto-deploy-v1".hash(&mut hasher);
                self.general.infantry_auto_deploy.hash(&mut hasher);
                Self::by_upper_id(
                    self.object_list
                        .iter()
                        .filter(|object| object.category == ObjectCategory::Infantry)
                        .map(|object| (&object.id, object.infantry_auto_deploy)),
                )
                .hash(&mut hasher);
            }
        }
        if self.phobos {
            // `SecondaryFireSequenceLandOnly` picks `WetAttack` over
            // `SecondaryFire`/`SecondaryProne` for a swimming infantryman, and
            // those sequences gate the secondary shot on different frames. The
            // stock resolution is true, so only a key that changes it enters
            // the digest.
            if !self.general.secondary_fire_sequence_land_only
                || self
                    .object_list
                    .iter()
                    .any(|object| object.secondary_fire_sequence_land_only.is_some())
            {
                b"phobos-secondary-fire-sequence-land-only-v1".hash(&mut hasher);
                self.general
                    .secondary_fire_sequence_land_only
                    .hash(&mut hasher);
                Self::by_upper_id(
                    self.object_list
                        .iter()
                        .filter(|object| object.category == ObjectCategory::Infantry)
                        .map(|object| (&object.id, object.secondary_fire_sequence_land_only)),
                )
                .hash(&mut hasher);
            }
        }
        if self.phobos {
            if !self.combat_damage.phobos_missile_spawn_attack_cell {
                b"phobos-missile-spawn-attack-cell-off-v1".hash(&mut hasher);
                false.hash(&mut hasher);
            }
            // AdjacentWallDamage decides how much damage a destroyed wall
            // passes to its four linked neighbours, so two matches that
            // differ in it play differently.
            b"phobos-adjacent-wall-damage-v1".hash(&mut hasher);
            self.adjacent_wall_damage().hash(&mut hasher);
            // Custom falling damage changes what a bridge or paradrop landing
            // does to a surviving/damaged unit. The ratios are binary64, so
            // hash their bits rather than the platform-formatted float.
            b"phobos-falling-down-damage-v1".hash(&mut hasher);
            self.combat_damage
                .phobos_falling_down_damage
                .to_bits()
                .hash(&mut hasher);
            self.combat_damage
                .phobos_falling_down_damage_water
                .map(f64::to_bits)
                .hash(&mut hasher);
            self.combat_damage
                .phobos_falling_down_allow_emp
                .hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.phobos_falling_down_damage.map(f64::to_bits),
                            object.phobos_falling_down_damage_water.map(f64::to_bits),
                            object.phobos_falling_down_allow_emp,
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
        }
        if self.phobos {
            // Phobos custom explosion behaviour changes whether a death kills a
            // transport's passengers or fires a building's death weapon while
            // it is being built or sold. Fold it only when a game sets one of
            // the defaults to false, so an unused game keeps its old hash.
            let kill_passengers_changed = !self.general.explodes_kill_passengers
                || self
                    .object_list
                    .iter()
                    .any(|object| object.phobos_explodes_kill_passengers == Some(false));
            let during_buildup_changed = !self.general.explodes_during_buildup
                || self
                    .object_list
                    .iter()
                    .any(|object| object.phobos_explodes_during_buildup == Some(false));
            if kill_passengers_changed || during_buildup_changed {
                b"phobos-explodes-customization-v1".hash(&mut hasher);
                self.general.explodes_kill_passengers.hash(&mut hasher);
                self.general.explodes_during_buildup.hash(&mut hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.phobos_explodes_kill_passengers,
                                object.phobos_explodes_during_buildup,
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(&mut hasher);
            }
            // Phobos `SellBuildupLength` changes when an archive-less
            // `UndeploysInto=` sale becomes ready. Fold it only when a type
            // authors a non-default length, so an unused game keeps its old
            // hash.
            let sell_buildup_length_changed = self.object_list.iter().any(|object| {
                object
                    .phobos_sell_buildup_length
                    .is_some_and(|length| length != 23)
            });
            if sell_buildup_length_changed {
                b"phobos-sell-buildup-length-v1".hash(&mut hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            object.phobos_sell_buildup_length,
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(&mut hasher);
            }
            // Phobos factory restrictions change production cost, refunds and
            // the MultipleFactory count. Fold them only when a type authors one,
            // so an unused game keeps its old hash.
            let factory_restrictions_changed = self.object_list.iter().any(|object| {
                object.exclude_from_multiple_factory_bonus()
                    || !object.factory_plant_allow_types().is_empty()
                    || !object.factory_plant_disallow_types().is_empty()
                    || object.factory_plant_max_count() != -1
            });
            if factory_restrictions_changed {
                b"phobos-factory-plant-restrictions-v1".hash(&mut hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.exclude_from_multiple_factory_bonus(),
                                object.factory_plant_allow_types().to_vec(),
                                object.factory_plant_disallow_types().to_vec(),
                                object.factory_plant_max_count(),
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(&mut hasher);
            }
            // Phobos `Parasite.AllowWaterExit` changes whether a parasite
            // released over water can exit. Fold it only when a game sets the
            // global or a type's key, so an unused game keeps its old hash.
            let parasite_water_exit_changed = self.general.parasite_allow_water_exit.is_some()
                || self
                    .object_list
                    .iter()
                    .any(|object| object.phobos_parasite_allow_water_exit.is_some());
            if parasite_water_exit_changed {
                b"phobos-parasite-water-exit-v1".hash(&mut hasher);
                self.general.parasite_allow_water_exit.hash(&mut hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            object.phobos_parasite_allow_water_exit,
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(&mut hasher);
            }
            // Phobos crush tilt and slowdown keys change vehicle motion and
            // the crush speed cap. Fold them only when a game authors a global
            // or type key, so a stock game keeps its old digest.
            let crush_tilt_changed = self.general.crush_slowdown_multiplier.is_some()
                || self.general.skip_crush_slowdown.is_some()
                || self.object_list.iter().any(|object| {
                    object.phobos_tilts_when_crushes_vehicles.is_some()
                        || object.phobos_tilts_when_crushes_overlays.is_some()
                        || object.phobos_crush_forward_tilt_per_frame.is_some()
                        || object.phobos_crush_overlay_extra_forward_tilt.is_some()
                        || object.phobos_crush_slowdown_multiplier.is_some()
                        || object.phobos_skip_crush_slowdown.is_some()
                });
            if crush_tilt_changed {
                b"phobos-crush-tilt-v1".hash(&mut hasher);
                (
                    self.general.crush_slowdown_multiplier.map(f64::to_bits),
                    self.general.skip_crush_slowdown,
                )
                    .hash(&mut hasher);
                self.object_list
                    .iter()
                    .map(|object| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (
                                object.phobos_tilts_when_crushes_vehicles,
                                object.phobos_tilts_when_crushes_overlays,
                                object.phobos_crush_forward_tilt_per_frame.map(f64::to_bits),
                                object
                                    .phobos_crush_overlay_extra_forward_tilt
                                    .map(f64::to_bits),
                                object.phobos_crush_slowdown_multiplier.map(f64::to_bits),
                                object.phobos_skip_crush_slowdown,
                            ),
                        )
                    })
                    .collect::<BTreeMap<_, _>>()
                    .hash(&mut hasher);
            }
        }
        if self.ares {
            b"ares-side-defaults-v1".hash(&mut hasher);
            b"ares-super-availability-v1".hash(&mut hasher);
            self.ares_super_weapon_metadata.hash(&mut hasher);
            b"ares-weapon-ammo-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.weapon_entries()
                    .map(|(id, weapon)| (id, weapon.ammo_cost())),
            )
            .hash(&mut hasher);
            self.object_list
                .iter()
                .filter(|object| !object.additional_super_weapons().is_empty())
                .map(|object| (&object.id, object.additional_super_weapons()))
                .collect::<Vec<_>>()
                .hash(&mut hasher);
            self.side_ids.hash(&mut hasher);
            self.side_extensions.hash(&mut hasher);
        }
        #[cfg(feature = "phobos")]
        {
            b"phobos-sidebar-gdi-positions-v1".hash(&mut hasher);
            self.side_gdi_positions.hash(&mut hasher);
        }
        if self.phobos {
            b"phobos-sidebar-weeds-counter-v1".hash(&mut hasher);
            self.side_weeds_counter.hash(&mut hasher);
            b"phobos-radiation-types-v1".hash(&mut hasher);
            self.radiation.radiation_types.hash(&mut hasher);
            // The remaining global radiation values have no catalog entry of
            // their own but change the site, its decay, its light and its
            // damage. Hash them together so a room that only edits one of
            // them still refuses the start.
            b"phobos-radiation-globals-v1".hash(&mut hasher);
            self.radiation
                .use_global_rad_application_delay
                .hash(&mut hasher);
            self.radiation.duration_multiple.hash(&mut hasher);
            self.radiation.application_delay.hash(&mut hasher);
            self.radiation.application_delay_building.hash(&mut hasher);
            self.radiation.level_max.hash(&mut hasher);
            self.radiation.level_delay.hash(&mut hasher);
            self.radiation.light_delay.hash(&mut hasher);
            self.radiation.level_factor.to_bits().hash(&mut hasher);
            self.radiation.light_factor.to_bits().hash(&mut hasher);
            self.radiation.tint_factor.to_bits().hash(&mut hasher);
            self.radiation.color.hash(&mut hasher);
            self.radiation.site_warhead_detonate.hash(&mut hasher);
            self.radiation.site_warhead_detonate_full.hash(&mut hasher);
            self.radiation.has_owner.hash(&mut hasher);
            self.radiation.has_invoker.hash(&mut hasher);
            // Bound weapon `RadType=` names and `RadLevel=` values, by weapon
            // ID: the map's iteration order differs between targets.
            let mut rad_types: Vec<_> = self
                .weapon_entries()
                .map(|(id, weapon)| (id, &weapon.rad_type, weapon.rad_level))
                .collect();
            rad_types.sort_unstable_by_key(|&(id, _, _)| id);
            rad_types.hash(&mut hasher);
        }
        if self.phobos {
            // AttachEffects, their duration factors and critical hits change a
            // match's stats, damage and animations. Hash the whole authored
            // slice by its owning rules so two peers that differ in any field
            // refuse the start. The catalogs carry floats whose text form is
            // platform-stable (`serde_json`), and the per-type maps are sorted
            // by identity so load order does not enter the digest.
            b"phobos-attach-effect-and-crit-v1".hash(&mut hasher);
            b"phobos-duration-firepower-globals-v1".hash(&mut hasher);
            self.garrison_rules
                .open_transport_damage_multiplier
                .to_bits()
                .hash(&mut hasher);
            let objects: BTreeMap<(ObjectCategory, String), _> = self
                .object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.attach_effect_attach_types(),
                            object.attach_effect_duration_overrides(),
                            object.attach_effect_delays(),
                            object.attach_effect_initial_delays(),
                            object.attach_effect_recreation_delays(),
                            object.open_topped_use_transport_range_modifiers(),
                            object.open_topped_check_transport_disable_weapons(),
                            object.occupy_damage_multiplier(),
                            object.bunker_damage_multiplier(),
                            object.open_topped_damage_multiplier(),
                            object.open_transport_damage_multiplier(),
                            object.immune_to_crit(),
                            object.veteran_crit_chance(),
                            object.phobos_abilities(),
                        ),
                    )
                })
                .collect();
            // Keep the existing object tuple and digest for Phobos saves
            // that do not override the reload divisors.
            let reloads: BTreeMap<_, _> = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let occupy = object.occupy_rof_multiplier().map(f32::to_bits);
                    let bunker = object.bunker_rof_multiplier().map(f32::to_bits);
                    (occupy.is_some() || bunker.is_some()).then(|| {
                        (
                            (object.category, object.id.to_ascii_uppercase()),
                            (occupy, bunker),
                        )
                    })
                })
                .collect();
            if !reloads.is_empty() {
                b"phobos-building-reload-v1".hash(&mut hasher);
                reloads.hash(&mut hasher);
            }
            let weapons: BTreeMap<String, _> = self
                .weapon_entries()
                .map(|(id, weapon)| {
                    (
                        id.to_ascii_uppercase(),
                        (
                            &weapon.attach_effect_required_types,
                            &weapon.attach_effect_disallowed_types,
                            &weapon.attach_effect_required_groups,
                            &weapon.attach_effect_disallowed_groups,
                            &weapon.attach_effect_required_min_counts,
                            &weapon.attach_effect_required_max_counts,
                            &weapon.attach_effect_disallowed_min_counts,
                            &weapon.attach_effect_disallowed_max_counts,
                            weapon.attach_effect_check_on_firer,
                            weapon.attach_effect_ignore_from_same_source,
                            weapon.attach_effect_required_any,
                            weapon.attach_effect_disallowed_any,
                            weapon.attach_effect_required_houses,
                            weapon.attach_effect_disallowed_houses,
                            weapon.attach_effect_same_source_only,
                            &weapon.attach_effect,
                        ),
                    )
                })
                .collect();
            let warheads: BTreeMap<String, _> = self
                .warhead_entries()
                .map(|(id, warhead)| {
                    (
                        id.to_ascii_uppercase(),
                        (
                            &warhead.crit,
                            &warhead.attach_effect,
                            warhead.affects_ground,
                            warhead.affects_air,
                            warhead.effects_require_verses,
                            warhead.apply_per_target_effects_on_detonate,
                        ),
                    )
                })
                .collect();
            let countries: BTreeMap<String, _> = self
                .countries
                .iter()
                .map(|(id, country)| {
                    (
                        id.to_ascii_uppercase(),
                        (
                            &country.attach_effect_attach_types,
                            &country.attach_effect_duration_overrides,
                            &country.attach_effect_delays,
                            &country.attach_effect_initial_delays,
                            &country.attach_effect_recreation_delays,
                            country.attach_effect_attach_on_owner_change,
                            country.disguise_blinking_visibility,
                        ),
                    )
                })
                .collect();
            let state = (
                &self.attach_effect_types,
                self.attach_effect_globals,
                &self.crit_globals,
                objects,
                weapons,
                warheads,
                countries,
            );
            match serde_json::to_vec(&state) {
                Ok(bytes) => bytes.hash(&mut hasher),
                Err(error) => {
                    log::warn!("Phobos AttachEffect rules do not serialize: {error}");
                    b"unserializable".hash(&mut hasher);
                }
            }
        }
        // Shield keys change what a match plays, so a game that authored one
        // hashes them. A stock game keeps the original digest.
        let shield_used = !self.shield_types.is_empty()
            || self.shield_globals != crate::rules::phobos_shields::ShieldGlobals::default()
            || self
                .object_list
                .iter()
                .any(|object| object.shield_type().is_some());
        if shield_used {
            b"phobos-shield-types-v1".hash(&mut hasher);
            self.shield_types.hash(&mut hasher);
            self.shield_globals.apply_armor_mult.hash(&mut hasher);
            self.shield_globals
                .condition_yellow
                .to_bits()
                .hash(&mut hasher);
            self.shield_globals
                .condition_red
                .to_bits()
                .hash(&mut hasher);
            self.shield_globals.pips.hash(&mut hasher);
            self.shield_globals.pips_building.hash(&mut hasher);
            self.shield_globals.pips_background.hash(&mut hasher);
            self.shield_globals.pips_building_empty.hash(&mut hasher);
            // Bound techno `ShieldType=` names, in registry order.
            self.object_list
                .iter()
                .map(|object| (&object.id, object.shield_type()))
                .collect::<Vec<_>>()
                .hash(&mut hasher);
        }
        // Phobos curtain organics, extra tint and deploy carry change damage,
        // death and the converted object's invulnerability state. Hash the
        // globals while Phobos plays; a type override enters only when its
        // resolved tuple differs from the global tuple, so an explicit value
        // equal to the default does not split a room.
        if self.phobos() {
            b"phobos-invulnerability-v1".hash(&mut hasher);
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
            global.hash(&mut hasher);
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
                type_overrides.hash(&mut hasher);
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
            b"phobos-shield-warheads-v1".hash(&mut hasher);
            shield_warheads.hash(&mut hasher);
        }
        if !self.general.decloak_damaged_targets {
            b"phobos-decloak-damaged-targets-v1".hash(&mut hasher);
            false.hash(&mut hasher);
        }
        // The targeting over-optimisation switch decides which target a walk
        // takes, so it is part of the match's identity — but only while Phobos
        // plays: with the switch off the key changes nothing, and a stock game
        // hashes nothing.
        if self.phobos && self.general.disable_overoptimization_in_targeting {
            b"phobos-disable-overoptimization-in-targeting-v1".hash(&mut hasher);
            true.hash(&mut hasher);
        }
        // The fixed precision changes what every repair tick charges, so a game
        // that switches it on is a different match. With the key off the hook's
        // own integer fallback plays, which the Phobos part already covers.
        if self.phobos && self.general.fix_repair_step_cost {
            b"phobos-fix-repair-step-cost-v1".hash(&mut hasher);
            true.hash(&mut hasher);
        }
        // `AllowDeployControlledMCV` admits deploy and repack orders for a
        // mind-controlled MCV or yard. Only an enabled key changes the match;
        // the default false leaves a stock game's hash and saves alone.
        if self.phobos && self.general.allow_deploy_controlled_mcv {
            b"phobos-allow-deploy-controlled-mcv-v1".hash(&mut hasher);
            true.hash(&mut hasher);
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
            b"phobos-targeting-delay-v1".hash(&mut hasher);
            targeting_delays.hash(&mut hasher);
            typed_targeting_delays.hash(&mut hasher);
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
            b"phobos-anim-delayed-burst-off-v1".hash(&mut hasher);
            instant_bursts.hash(&mut hasher);
        }
        // With Phobos playing the moving check defaults off, so both values
        // change who takes a mission in motion; tag the domain either way.
        if self.phobos {
            b"phobos-ready-to-next-mission-moving-check-v1".hash(&mut hasher);
            self.general
                .ready_to_next_mission_moving_check
                .hash(&mut hasher);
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
                b"phobos-bunker-enhancement-v1".hash(&mut hasher);
                self.general.bunker_state_update_delay.hash(&mut hasher);
                bunker_types.hash(&mut hasher);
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
                b"phobos-approach-target-v1".hash(&mut hasher);
                self.general
                    .approach_target_stop_when_in_range
                    .hash(&mut hasher);
                approach_targets.hash(&mut hasher);
            }
            // BuildingWaypoints admits Structures to planning; Cloning.Powered
            // changes when a Cloning=yes building produces copies. Each
            // changes a match only when it differs from its stock answer
            // (respectively false and true), so hash just those types plus
            // the global switch that names the first.
            if self.general.building_waypoints {
                b"phobos-building-waypoints-v1".hash(&mut hasher);
                self.general.building_waypoints.hash(&mut hasher);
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
                b"phobos-cloning-powered-off-v1".hash(&mut hasher);
                unpowered_clones.hash(&mut hasher);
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
                b"phobos-keep-target-on-move-v1".hash(&mut hasher);
                keep_targets.hash(&mut hasher);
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
                b"phobos-firing-force-scatter-v1".hash(&mut hasher);
                self.aircraft_firing_force_scatter.hash(&mut hasher);
                scatter_values.hash(&mut hasher);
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
                b"phobos-grinding-extras-v1".hash(&mut hasher);
                grinding_values.hash(&mut hasher);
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
                b"phobos-building-considered-vehicle-v1".hash(&mut hasher);
                considered_vehicle_values.hash(&mut hasher);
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
                b"phobos-aircraft-is-a-loaner-v1".hash(&mut hasher);
                loaner_values.hash(&mut hasher);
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
                b"phobos-aircraft-curley-shuffle-v1".hash(&mut hasher);
                curley_shuffle_values.hash(&mut hasher);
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
            b"phobos-ammo-add-on-deploy-v1".hash(&mut hasher);
            deploy_ammo.hash(&mut hasher);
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
            b"phobos-fixed-vehicles-v1".hash(&mut hasher);
            fixed_vehicles.hash(&mut hasher);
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
            b"phobos-no-turret-track-target-v1".hash(&mut hasher);
            self.general.no_turret_track_target.hash(&mut hasher);
            track_target.hash(&mut hasher);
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
            b"phobos-reinforcement-aircraft-spawn-v1".hash(&mut hasher);
            reinforcement_aircraft.hash(&mut hasher);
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
            b"phobos-reinforcement-aircraft-edge-v1".hash(&mut hasher);
            self.general.aircraft_spawn_from_edge.hash(&mut hasher);
            self.general.aircraft_retreat_to_edge.hash(&mut hasher);
            aircraft_edge_modes.hash(&mut hasher);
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
            b"phobos-placement-preview-v1".hash(&mut hasher);
            self.placement_preview_globals.hash(&mut hasher);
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
                .hash(&mut hasher);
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
            b"phobos-digital-display-v1".hash(&mut hasher);
            self.digital_display_types.hash(&mut hasher);
            self.digital_display_globals.hash(&mut hasher);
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
                .hash(&mut hasher);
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
            b"phobos-building-start-facing-v1".hash(&mut hasher);
            self.general.building_start_facing.hash(&mut hasher);
            self.general.building_start_facing_random.hash(&mut hasher);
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
                .hash(&mut hasher);
        }
        // Phobos `[AudioVisual] PoseDir.Production` and `PoseDir.Field` decide
        // the default direction of produced aircraft and field landings. Stock
        // data sets neither, so it adds no tag; a key that only repeats the
        // fallback still names the rule the match plays under.
        if self.phobos
            && (self.general.pose_dir_production_override.is_some()
                || self.general.pose_dir_field_override.is_some())
        {
            b"phobos-pose-dir-split-v1".hash(&mut hasher);
            self.general.pose_dir_production_override.hash(&mut hasher);
            self.general.pose_dir_field_override.hash(&mut hasher);
        }
        if self.object_list.iter().any(|object| {
            object.health_bar_permanent()
                || object.health_bar_hide()
                || object.health_bar_hide_pips()
                || object.health_bar_permanent_pip_scale()
        }) {
            b"phobos-health-bar-v1".hash(&mut hasher);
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
                .hash(&mut hasher);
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
            b"kratos-health-text-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| (&object.id, object.kratos_health_text()))
                .collect::<Vec<_>>()
                .hash(&mut hasher);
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
            b"kratos-damage-text-v1".hash(&mut hasher);
            self.kratos_damage_text_disabled.hash(&mut hasher);
            self.kratos_damage_text_default.hash(&mut hasher);
            let mut warheads: Vec<_> = self
                .warhead_entries()
                .map(|(id, warhead)| (id.as_str(), warhead.kratos_damage_text()))
                .collect();
            warheads.sort_by(|a, b| a.0.cmp(b.0));
            warheads.hash(&mut hasher);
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
            b"kratos-building-range-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Building)
                .map(|object| (&object.id, object.kratos_building_range()))
                .collect::<Vec<_>>()
                .hash(&mut hasher);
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
            b"kratos-aircraft-attitude-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Aircraft)
                .map(|object| (&object.id, object.kratos_aircraft_attitude()))
                .collect::<Vec<_>>()
                .hash(&mut hasher);
        }
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), object.building_upgrade()))
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Phobos AutoDeath and PassengerDeletion change when a unit dies or
        // what a transport does to its passengers. Their per-type settings and
        // the four AutoDeath globals join the digest only when a type uses the
        // chain, so a stock game keeps its old hash.
        if self
            .object_list
            .iter()
            .any(|object| object.phobos_auto_death().behavior.is_some())
        {
            b"phobos-auto-death-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| (&object.id, object.phobos_auto_death()))
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
            (
                self.combat_damage.auto_death_allow_limboed,
                self.combat_damage.auto_death_technos_exist_allow_limboed,
                self.combat_damage
                    .auto_death_technos_dont_exist_allow_limboed,
                self.combat_damage
                    .auto_death_on_owner_change_ignore_revert_on_exit,
            )
                .hash(&mut hasher);
        }
        if self
            .object_list
            .iter()
            .any(|object| object.phobos_passenger_deletion().is_some())
        {
            b"phobos-passenger-deletion-v1".hash(&mut hasher);
            for object in &self.object_list {
                let Some(settings) = object.phobos_passenger_deletion() else {
                    continue;
                };
                object.id.hash(&mut hasher);
                settings.rate.hash(&mut hasher);
                settings.rate_size_multiply.hash(&mut hasher);
                settings.use_cost_as_rate.hash(&mut hasher);
                settings.cost_multiplier.to_bits().hash(&mut hasher);
                settings.cost_rate_cap.hash(&mut hasher);
                settings.allowed_houses.bits().hash(&mut hasher);
                settings.dont_score.hash(&mut hasher);
                settings.soylent.hash(&mut hasher);
                settings.soylent_multiplier.to_bits().hash(&mut hasher);
                settings.soylent_allowed_houses.bits().hash(&mut hasher);
                settings.display_soylent.hash(&mut hasher);
                settings.display_soylent_to_houses.bits().hash(&mut hasher);
                settings.display_soylent_offset.hash(&mut hasher);
                settings.report_sound.hash(&mut hasher);
                settings.anim.hash(&mut hasher);
                settings.under_emp.hash(&mut hasher);
            }
        }
        // The process registry is admitted only when its retained capability
        // matches this binary. Include that immutable build identity even if
        // the selected INIs contain no extension keys. The `false` held the
        // retired `ares` build feature and keeps a released game's hash.
        b"rules-build-compatibility-v1".hash(&mut hasher);
        false.hash(&mut hasher);
        // The game's Ares switch: two peers or a replay with the same layers
        // but another `ares.mix` answer play different games. Folded only
        // when Ares plays, so a stock game's hash stays as it was.
        if self.ares {
            b"ares-plays-v1".hash(&mut hasher);
        }
        if self.ares {
            b"ares-global-controls-v1".hash(&mut hasher);
            self.ares_global_controls.hash(&mut hasher);
            b"ares-factory-owners-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.factory_owners_hash_state(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
            // A previous Process can retain this manual-action policy even
            // when the current source stack contains only invalid tokens.
            b"ares-no-manual-fire-v1".hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.no_manual_fire(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
            // ObjectType IgnoresFirestorm=, which only the Ares firestorm
            // walls read; folded only once a type sets it.
            let ignores_firestorm = self
                .object_list
                .iter()
                .filter(|object| object.ignores_firestorm)
                .map(|object| (object.category, object.id.to_ascii_uppercase()))
                .collect::<std::collections::BTreeSet<_>>();
            if !ignores_firestorm.is_empty() {
                b"ares-ignores-firestorm-v1".hash(&mut hasher);
                ignores_firestorm.hash(&mut hasher);
            }
            b"ares-keep-alive-v1".hash(&mut hasher);
            let influence_types = self
                .object_list
                .iter()
                .filter(|object| {
                    object.designator_range().is_some()
                        || object.inhibitor_range().is_some()
                        || object.hunter_seeker_ignored()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.designator_range(),
                            object.inhibitor_range(),
                            object.hunter_seeker_ignored(),
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !influence_types.is_empty() {
                b"ares-sw-influence-types-v2".hash(&mut hasher);
                influence_types.hash(&mut hasher);
            }
            let chronoshift = self
                .object_list
                .iter()
                .filter(|object| object.ares_chronoshift() != Default::default())
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.ares_chronoshift(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !chronoshift.is_empty() {
                b"ares-chronoshift-types-v1".hash(&mut hasher);
                chronoshift.hash(&mut hasher);
            }
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.keep_alive(),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
            let conversions = self
                .object_list
                .iter()
                .filter_map(|object| {
                    object
                        .script_conversion()
                        .map(|target| ((object.category, object.id.to_ascii_uppercase()), target))
                })
                .collect::<BTreeMap<_, _>>();
            if !conversions.is_empty() {
                b"ares-script-conversion-v1".hash(&mut hasher);
                conversions.hash(&mut hasher);
            }
            let surface_conversions = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let targets = (
                        object.surface_conversion(true),
                        object.surface_conversion(false),
                    );
                    (targets.0.is_some() || targets.1.is_some())
                        .then(|| ((object.category, object.id.to_ascii_uppercase()), targets))
                })
                .collect::<BTreeMap<_, _>>();
            if !surface_conversions.is_empty() {
                b"ares-surface-conversion-v1".hash(&mut hasher);
                surface_conversions.hash(&mut hasher);
            }
            let turn_overrides = self
                .object_list
                .iter()
                .filter_map(|object| {
                    object
                        .turret_rot_override()
                        .map(|rate| ((object.category, object.id.to_ascii_uppercase()), rate))
                })
                .collect::<BTreeMap<_, _>>();
            if !turn_overrides.is_empty() {
                b"ares-secondary-turn-rate-v1".hash(&mut hasher);
                turn_overrides.hash(&mut hasher);
            }
        }
        // Equal flattened INIs may have different retained group lists.
        self.ares_prerequisites.hash(&mut hasher);
        b"retained-armor-bindings-and-ares-versus-v1".hash(&mut hasher);
        self.ares_armors.hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.armor_id(),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        Self::by_upper_id(
            self.terrain_object_types
                .iter()
                .map(|(name, terrain)| (name, terrain.armor_id())),
        )
        .hash(&mut hasher);
        if self.phobos() {
            // TerrainTypeExt::LoadFromINI retains these across Process calls.
            // They change spawner placement, particle births and RNG draws.
            b"phobos-retained-ore-spawners-v2".hash(&mut hasher);
            Self::by_upper_id(
                self.terrain_object_types
                    .iter()
                    .map(|(name, terrain)| (name, &terrain.spawns_tiberium_ext)),
            )
            .hash(&mut hasher);
            b"phobos-terrain-animation-destroy-v1".hash(&mut hasher);
            Self::by_upper_id(
                self.terrain_object_types
                    .iter()
                    .map(|(name, terrain)| (name, &terrain.phobos_terrain_ext)),
            )
            .hash(&mut hasher);
            // TerrainTypeExt's crumbling layout, passability and buildability
            // change movement admission, placement and the collapse lifecycle,
            // so a game without them plays differently. The `[General]` pair
            // each type falls back to is part of the same answer.
            // `CrumblingSound`, `ConditionYellow.Terrain` and `MinimapColor`
            // are presentation only, and `AnimationLength` / `HasDamagedFrames`
            // are already hashed with `phobos_terrain_ext` above.
            b"phobos-terrain-object-keys-v1".hash(&mut hasher);
            Self::by_upper_id(self.terrain_object_types.iter().map(|(name, terrain)| {
                (
                    name,
                    (
                        terrain.is_passable,
                        terrain.can_be_built_on,
                        terrain.has_crumbling_frames,
                    ),
                )
            }))
            .hash(&mut hasher);
            (
                self.general.tibtree_is_passable,
                self.general.terrain_is_passable,
                self.general.tibtree_can_be_built_on,
                self.general.terrain_can_be_built_on,
            )
                .hash(&mut hasher);
        }
        // TerrainTypeReadINI71DEA0 retains post-read writes and ReadInt
        // defaults across Process calls. Equal current text can admit
        // different Strength, Logic members, targets or occupation, so identify
        // the effective fields as well as the current source layers.
        b"terrain-strength-logic-targeting-occupation-and-foundation-v6".hash(&mut hasher);
        Self::by_upper_id(self.terrain_object_types.iter().map(|(name, terrain)| {
            (
                name,
                (
                    terrain.strength,
                    terrain.is_logic(),
                    terrain.legal_target,
                    terrain.raw_occupation_bits(false),
                    terrain.raw_occupation_bits(true),
                    terrain.foundation.as_str(),
                    terrain.has_occupy_list(),
                ),
            )
        }))
        .hash(&mut hasher);
        Self::by_upper_id(
            self.warhead_entries()
                .map(|(name, warhead)| (name, warhead.ares_verses_hash_state())),
        )
        .hash(&mut hasher);

        if self.ares {
            // TypeExt bounty values and the attacker's enable bit are gameplay
            // inputs; display-only overrides do not enter this map or its hash.
            let bounty = self
                .object_list
                .iter()
                .filter(|object| object.bounty_rules().has_gameplay_configuration())
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.bounty_rules(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !bounty.is_empty() {
                b"ares-bounty-rules-v1".hash(&mut hasher);
                bounty.hash(&mut hasher);
            }
            // Ares TypeExt driver fields retain earlier successful reads even
            // when the merged text contains later invalid/empty values.
            let drivers = self
                .object_list
                .iter()
                .filter(|object| {
                    object.driver_rules() != &crate::rules::ares_driver::DriverTypeRules::default()
                        || object.vehicle_thief_sound(false).is_some()
                        || object.vehicle_thief_sound(true).is_some()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.driver_rules(),
                            object.vehicle_thief_sound(false),
                            object.vehicle_thief_sound(true),
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !drivers.is_empty() {
                b"ares-driver-rules-v1".hash(&mut hasher);
                drivers.hash(&mut hasher);
            }
            let aircraft_crash_overrides = self
                .object_list
                .iter()
                .filter_map(|object| {
                    object
                        .aircraft_crashable_override()
                        .map(|value| ((object.category, object.id.to_ascii_uppercase()), value))
                })
                .collect::<BTreeMap<_, _>>();
            if !aircraft_crash_overrides.is_empty() {
                b"ares-aircraft-crashable-v1".hash(&mut hasher);
                aircraft_crash_overrides.hash(&mut hasher);
            }
            // TypeExt IronCurtain.Modifier/ForceShield.Modifier scale every
            // curtain TechnoClass::IronCurtain (hook 70E2B0) applies.
            let curtain_modifiers = self
                .object_list
                .iter()
                .filter(|object| object.ares_curtain_modifiers() != [NativeF64Bits::ONE; 2])
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.ares_curtain_modifiers(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !curtain_modifiers.is_empty() {
                b"ares-curtain-modifiers-v1".hash(&mut hasher);
                curtain_modifiers.hash(&mut hasher);
            }
            let cloak_power = self
                .object_list
                .iter()
                .filter(|object| {
                    object.cloak_power()
                        != &crate::rules::ares_cloak_power::CloakPowerTypeRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.cloak_power(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !cloak_power.is_empty() {
                b"ares-cloak-power-rules-v1".hash(&mut hasher);
                cloak_power.hash(&mut hasher);
            }
            // TypeExt BuildTime.*, FactoryPlant.Multiplier and cloning
            // decide build times, prices and clones.
            let production = self
                .object_list
                .iter()
                .filter(|object| {
                    object.ares_production()
                        != &crate::rules::ares_production::ProductionTypeRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.ares_production(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !production.is_empty() {
                b"ares-production-rules-v1".hash(&mut hasher);
                production.hash(&mut hasher);
            }
            // TypeExt Experience.*/Promote.* and BuildingTypeExt Academy.*
            // decide who gains experience and what a promotion converts to.
            let veterancy = self
                .object_list
                .iter()
                .filter(|object| {
                    object.ares_veterancy()
                        != &crate::rules::ares_veterancy::VeterancyTypeRules::default()
                        || object.academy()
                            != &crate::rules::ares_veterancy::AcademyTypeRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (object.ares_veterancy(), object.academy()),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !veterancy.is_empty() || self.ares_veterancy().veteran_flash_timer() != 0 {
                b"ares-veterancy-rules-v1".hash(&mut hasher);
                veterancy.hash(&mut hasher);
                self.ares_veterancy().hash(&mut hasher);
            }
            // BuildingTypeExt rubble, repair and garrison keys.
            let building_type_ext = self
                .object_list
                .iter()
                .filter(|object| {
                    object.building_type_ext()
                        != &crate::rules::ares_building_type::BuildingTypeExtRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.building_type_ext(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            let building_globals = self.ares_building_globals();
            if !building_type_ext.is_empty()
                || building_globals
                    != &crate::rules::ares_building_type::BuildingGlobalRules::default()
            {
                b"ares-building-type-ext-rules-v1".hash(&mut hasher);
                building_type_ext.hash(&mut hasher);
                building_globals.hash(&mut hasher);
            }
            let crews = self
                .object_list
                .iter()
                .filter(|object| {
                    object.crew_rules() != &crate::rules::ares_crew::CrewTypeRules::default()
                })
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        object.crew_rules(),
                    )
                })
                .collect::<BTreeMap<_, _>>();
            if !crews.is_empty() {
                b"ares-survivor-rules-v1".hash(&mut hasher);
                crews.hash(&mut hasher);
            }
            b"ares-emp-rules-v1".hash(&mut hasher);
            self.emp_sparkles.hash(&mut hasher);
            self.object_list
                .iter()
                .map(|object| {
                    (
                        (object.category, object.id.to_ascii_uppercase()),
                        (
                            object.emp_rules(),
                            object.promotion_abilities(),
                            object.self_attach_effect(),
                            object.cloak_allowed(),
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>()
                .hash(&mut hasher);
            Self::by_upper_id(
                self.warhead_entries()
                    .map(|(name, wh)| (name, wh.ares_rules())),
            )
            .hash(&mut hasher);
        }

        // UnitType747734 retains CarriesCrate across later absent/invalid
        // keys; equal current source text can still mean different cargo.
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Vehicle)
            .map(|object| (object.id.to_ascii_uppercase(), object.carries_crate()))
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Global construction order changes which category106 mutates when
        // IDs coincide. Current TechLevels can also differ after retained
        // default reads even when the compatibility INI is identical.
        b"native-techno-type-order-and-tech-level-v1".hash(&mut hasher);
        self.native_techno_type_order.hash(&mut hasher);
        for (category, id, handle) in &self.native_techno_type_order {
            (category, id).hash(&mut hasher);
            handle
                .map(|handle| self.object_by_handle(handle).tech_level)
                .hash(&mut hasher);
        }
        // A continued Rules process can retain a different BuildingType+EBC
        // for the same current source stack. Hash the effective projection.
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), object.target_coord_offset()))
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Process-resident Gravity and Weapon postpass results can differ for
        // identical current source stacks because earlier passes retained them.
        self.general.gravity.hash(&mut hasher);
        self.general.tree_strength.hash(&mut hasher);
        self.general.infantry_repair_step.hash(&mut hasher);
        self.general.unit_repair_rate.to_bits().hash(&mut hasher);
        self.general.charge_to_drain_ratio.hash(&mut hasher);
        self.general
            .infantry_repair_rate
            .to_bits()
            .hash(&mut hasher);
        self.general.wind_direction.hash(&mut hasher);
        self.general.parachute_max_fall_rate.hash(&mut hasher);
        self.general.no_parachute_max_fall_rate.hash(&mut hasher);
        self.general.detail.hash(&mut hasher);
        [
            self.general.extra_unit_light,
            self.general.extra_infantry_light,
            self.general.extra_aircraft_light,
        ]
        .hash(&mut hasher);
        self.general.ambient_change_rate_nonzero.hash(&mut hasher);
        self.general
            .ambient_change_interval_frames
            .hash(&mut hasher);
        self.general.ambient_change_step.hash(&mut hasher);
        self.general.prism_support.hash(&mut hasher);
        // These current-default inputs survive a process registry handoff.
        self.general.ion_cannon_damage.hash(&mut hasher);
        self.general.spotlight.hash(&mut hasher);
        if self.ares {
            let extensions: Vec<_> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.has_spotlight || object.spotlight_rules() != Default::default()
                })
                .map(|object| {
                    (
                        object.category,
                        &object.id,
                        object.has_spotlight,
                        object.spotlight_rules(),
                    )
                })
                .collect();
            if !extensions.is_empty() {
                b"ares-spotlight-type-v1".hash(&mut hasher);
                extensions.hash(&mut hasher);
            }
        }
        self.object_list
            .iter()
            .filter(|o| o.category == ObjectCategory::Building)
            .map(|o| (&o.id, o.has_spotlight))
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        self.general.ion_blast_anim.hash(&mut hasher);
        self.general.ion_beam_anim.hash(&mut hasher);
        self.bridge_warheads.ion_cannon_name.hash(&mut hasher);
        // Earlier Rules passes retain these signed divisors even when the
        // current source stack omits them; sale crew and its RNG consumers
        // must not be presented as the same effective configuration.
        self.general.allied_survivor_divisor.hash(&mut hasher);
        self.general.soviet_survivor_divisor.hash(&mut hasher);
        self.general.third_survivor_divisor.hash(&mut hasher);
        self.general.maximum_cheer_rate.hash(&mut hasher);
        self.general.comp_easy_bonus.hash(&mut hasher);
        self.general.patrol_scan_minutes.hash(&mut hasher);
        if self.general.shroud_grow || self.general.shroud_rate != default_shroud_rate() {
            b"shroud-growth-controls-v1".hash(&mut hasher);
            self.general.shroud_grow.hash(&mut hasher);
            self.general.shroud_rate.hash(&mut hasher);
        }
        if self.general.fog_rate != default_fog_rate() {
            b"fog-regrowth-rate-v1".hash(&mut hasher);
            self.general.fog_rate.hash(&mut hasher);
        }
        // Earlier Process passes can retain these despite identical current text.
        if self.general.drop_zone_anim.is_some() || self.general.drop_zone_radius != 1024 {
            b"drop-zone-controls-v1".hash(&mut hasher);
            self.general.drop_zone_anim.hash(&mut hasher);
            self.general.drop_zone_radius.hash(&mut hasher);
        }
        // An earlier Process pass can retain Behind past an absent key.
        if self.general.behind.is_some() {
            b"behind-anim-v1".hash(&mut hasher);
            self.general.behind.hash(&mut hasher);
        }
        // CanBeHidden is read from ART (0x007121EB), outside the source INI
        // hash; it decides which objects construct the Behind anim.
        self.object_list
            .iter()
            .map(|o| (&o.id, o.can_be_hidden))
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        // So is Palette= (0x0071582B); DestructionEffects gives a custom
        // palette type's DestroyAnim its scheme (0x00441D2F).
        self.object_list
            .iter()
            .filter(|o| o.custom_palette_name().is_some())
            .map(|o| (&o.id, o.custom_palette_name()))
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        self.general.default_mirage_disguises.hash(&mut hasher);
        self.general.infantry_disguises.hash(&mut hasher);
        if self
            .general
            .secret_lab_choices
            .iter()
            .any(|list| !list.is_empty())
        {
            b"secret-production-choices-v1".hash(&mut hasher);
            self.general.secret_lab_choices.hash(&mut hasher);
        }
        for building in self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
        {
            if building.secret_lab() != &crate::rules::secret_lab::SecretLabRules::default() {
                b"secret-lab-type-v1".hash(&mut hasher);
                building.id.hash(&mut hasher);
                building.secret_lab().hash(&mut hasher);
            }
        }
        self.general.infantry_blink_disguise_time.hash(&mut hasher);
        let nominal_types = self
            .object_list
            .iter()
            .filter(|object| object.nominal())
            .map(|object| ((object.category, object.id.to_ascii_uppercase()), true))
            .collect::<BTreeMap<_, _>>();
        if !nominal_types.is_empty() {
            b"retained-type-nominal-v1".hash(&mut hasher);
            nominal_types.hash(&mut hasher);
        }
        // The native type reader retains these flags through missing keys
        // and later process passes. Equal current source text can therefore
        // yield different disguise admission, reveal and observer behavior.
        b"retained-type-disguise-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        object.can_disguise,
                        object.perma_disguise,
                        object.detect_disguise,
                        object.disguise_when_still,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // The ordered Rules processor retains these references through
        // missing keys and later passes: each TechnoType's
        // (`TechnoTypeReferences`), ShrapnelWeapon +2B4, SuperWeapon
        // WeaponType +9C and AuxBuilding +C8, the WeaponType anims and
        // AttachedParticleSystem, ParticleType and VoxelAnimType references,
        // Warhead DebrisTypes, the AnimTypes' fixed-ART references and the
        // RulesClass Type pointers and lists. RulesClass also keeps the crate
        // and rocket blocks across Process calls, their scalars across
        // Full_Init's reset.
        // AircraftTypeSave41CE90/Load41CE20 retain this pair independently
        // of final source text. Native ComputeCRC41CDB0 omits it; this is
        // VERA's complete simulation configuration identity, not that CRC.
        b"aircraft-trailer-v1".hash(&mut hasher);
        Self::by_upper_id(
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Aircraft)
                .map(|object| (&object.id, object.aircraft_trailer())),
        )
        .hash(&mut hasher);
        b"retained-type-references-v3".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        (
                            &object.image,
                            &object.death_weapon,
                            &object.deploys_into,
                            &object.occupy_weapon,
                            &object.elite_occupy_weapon,
                            &object.undeploys_into,
                            &object.powers_unit,
                            &object.free_unit,
                            &object.to_overlay,
                        ),
                        (
                            &object.dock,
                            &object.unloading_class,
                            &object.deploying_anim,
                            &object.enslaves,
                            &object.spawns,
                            &object.explosion_anims,
                            &object.destroy_anims,
                            &object.phobos_destroy_anim_random,
                            &object.dead_bodies,
                        ),
                        (
                            &object.natural_particle_system,
                            &object.refinery_smoke_particle_system,
                            &object.damage_particle_systems,
                            &object.destroy_particle_systems,
                            &object.debris_types,
                            &object.debris_anims,
                        ),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        let building_guard_retry_delay = Self::by_upper_id(
            self.object_list
                .iter()
                .filter(|object| object.category == ObjectCategory::Building)
                .filter_map(|object| object.guard_retry_delay().map(|delay| (&object.id, delay))),
        );
        if self.phobos() && !building_guard_retry_delay.is_empty() {
            b"building-guard-retry-delay-v1".hash(&mut hasher);
            building_guard_retry_delay.hash(&mut hasher);
        }
        b"vehicle-deploy-settings-v1".hash(&mut hasher);
        Self::by_upper_id(self.object_list.iter().map(|object| {
            (
                &object.id,
                (
                    object.deploy_dir,
                    &object.deploying_anims,
                    object.deploying_anim_keep_unit_visible,
                    object.deploying_anim_reverse_for_undeploy,
                    object.deploying_anim_use_unit_drawer,
                    object.deploying_anim_allow_any_direction,
                    object.is_simple_deployer_consider_pathfinding,
                    object.is_simple_deployer_disallowed_land_types,
                ),
            )
        }))
        .hash(&mut hasher);
        Self::by_upper_id(
            self.projectile_entries()
                .map(|(id, projectile)| (id, &projectile.shrapnel_weapon)),
        )
        .hash(&mut hasher);
        let airburst_weapons =
            Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                projectile
                    .airburst_weapon
                    .as_ref()
                    .map(|weapon| (id, weapon))
            }));
        if !airburst_weapons.is_empty() {
            b"airburst-weapons-v1".hash(&mut hasher);
            airburst_weapons.hash(&mut hasher);
        }
        // A later invalid raw token retains BulletType+294. Equal flattened
        // INIs can therefore differ in the child-fan and parent-cluster gates.
        let airburst_flags = self
            .projectile_entries()
            .filter(|(_, projectile)| projectile.airburst)
            .map(|(id, _)| id.to_ascii_uppercase())
            .collect::<std::collections::BTreeSet<_>>();
        if !airburst_flags.is_empty() {
            b"airburst-retained-flag-v1".hash(&mut hasher);
            airburst_flags.hash(&mut hasher);
        }
        // Ares BulletTypeExt keys: solidity, trenches and launch scatter.
        if self.ares {
            let bullet_type_ext = self
                .projectile_entries()
                .filter(|(_, projectile)| {
                    projectile.bullet_type_ext
                        != crate::rules::ares_bullet_type::BulletTypeExtRules::default()
                })
                .map(|(id, projectile)| (id.to_ascii_uppercase(), &projectile.bullet_type_ext))
                .collect::<std::collections::BTreeMap<_, _>>();
            if !bullet_type_ext.is_empty() {
                b"ares-bullet-type-ext-v1".hash(&mut hasher);
                bullet_type_ext.hash(&mut hasher);
            }
        }
        // Phobos airburst/splits inputs. Defaults leave the stock hash
        // unchanged; any authored value must invalidate a save.
        {
            if include_phobos_flak_scatter && self.phobos() {
                // The 0x4687F8 hook changes the Inviso flak placement's draws
                // even with default scatter bounds, so every Phobos game
                // needs a distinct digest from builds before this fix.
                b"phobos-inviso-flak-scatter-v1".hash(&mut hasher);
            }
            let phobos_projectiles =
                Self::by_upper_id(self.projectile_entries().filter_map(|(id, projectile)| {
                    let value = &projectile.phobos_airburst;
                    // With Phobos off, keep the pre-separation BulletTypeExt
                    // source so an Ares-only save or room digest does not
                    // change when the two parsers disagree on a token.
                    let (ballistic_min, ballistic_max) = if self.phobos() {
                        (
                            projectile.phobos_ballistic_scatter_min,
                            projectile.phobos_ballistic_scatter_max,
                        )
                    } else {
                        (
                            projectile.bullet_type_ext.ballistic_scatter_min,
                            projectile.bullet_type_ext.ballistic_scatter_max,
                        )
                    };
                    let authored = value
                        != &crate::rules::phobos_airburst::PhobosAirburstType::default()
                        || projectile.cluster_scatter_min != 0x100
                        || projectile.cluster_scatter_max != 0x200
                        || ballistic_min.is_some()
                        || ballistic_max.is_some()
                        || projectile.authored_gravity().is_some()
                        || projectile.shrapnel_affects_ground.is_some()
                        || projectile.shrapnel_affects_buildings.is_some()
                        || projectile.shrapnel_ignore_hit_buildings.is_some()
                        || projectile.shrapnel_use_weapon_targeting.is_some()
                        || projectile
                            .shrapnel_obey_warhead_trigger_conditions
                            .is_some();
                    authored.then(|| {
                        let fields = (
                            (
                                value.splits,
                                value.airburst_spread.to_bits(),
                                value.retarget_accuracy.to_bits(),
                                value.retarget_self,
                                value.retarget_self_probability.to_bits(),
                            ),
                            (
                                value.around_target,
                                value.airburst_use_cluster,
                                value.airburst_random_clusters,
                                value.airburst_target_as_source,
                                value.airburst_target_as_source_skip_height,
                            ),
                            (
                                value.splits_targeting_distance,
                                value.splits_targeting_distance_cylindrical,
                                value.splits_allow_repeat_targets,
                                value.splits_target_cell_range,
                                value.splits_use_weapon_targeting,
                                value.airburst_weapon_apply_firepower_mult,
                                value.airburst_weapon_source_scatter_min,
                                value.airburst_weapon_source_scatter_max,
                                value.airburst_weapon_use_firing_effects,
                                value.airburst_weapon_head_to_target,
                                value.airburst_weapon_radial_fire_segments,
                                value.aa_only,
                            ),
                            (
                                projectile.cluster_scatter_min,
                                projectile.cluster_scatter_max,
                                ballistic_min,
                                ballistic_max,
                                projectile.authored_gravity(),
                            ),
                            (
                                projectile.shrapnel_affects_ground,
                                projectile.shrapnel_affects_buildings,
                                projectile.shrapnel_ignore_hit_buildings,
                                projectile.shrapnel_use_weapon_targeting,
                                projectile.shrapnel_obey_warhead_trigger_conditions,
                            ),
                        );
                        (id, fields)
                    })
                }));
            if !phobos_projectiles.is_empty() {
                b"phobos-airburst-splits-v3".hash(&mut hasher);
                phobos_projectiles.hash(&mut hasher);
            }
            if self.phobos_airburst != Default::default() {
                b"phobos-airburst-globals-v1".hash(&mut hasher);
                self.phobos_airburst.hash(&mut hasher);
            }
            if !self.phobos_globals.rules_digest_default() {
                // `PhobosGlobals` carries the shrapnel, invoker and laser
                // defaults beside the beacon placement settings. The
                // per-mode IFV type-selection switch is a client input and
                // stays out of this digest; hash it off so a game without it
                // keeps the same digest for its other globals.
                b"phobos-globals-v3".hash(&mut hasher);
                let mut gameplay = self.phobos_globals;
                gameplay.type_select_use_ifv_mode = false;
                gameplay.hash_legacy(&mut hasher);
            }
            if self.phobos()
                && let Some(delay) = self.phobos_globals.building_guard_retry_delay
            {
                // A set-key block of its own: absent keeps `phobos-globals-v3`
                // unchanged for a game that never sets the key.
                b"phobos-building-guard-retry-delay-v1".hash(&mut hasher);
                delay.hash(&mut hasher);
            }
            if self.phobos() && self.phobos_globals.ambient_damage_ignore_target {
                // A set-key block of its own, like the guard retry delay.
                b"phobos-ambient-damage-ignore-target-v1".hash(&mut hasher);
            }
            if self.phobos()
                && self.general.rof_random_delay
                    != (crate::rules::ini_value::PartialIntPair {
                        low: 0,
                        high: 2,
                        values: 2,
                    })
            {
                // `[CombatDamage] ROF.RandomDelay=`: a set-key block of its own
                // so a game that leaves it unset keeps the old digest.
                b"phobos-rof-random-delay-v1".hash(&mut hasher);
                self.general.rof_random_delay.hash(&mut hasher);
            }
            if self.phobos() && self.phobos_globals.firing_anim_update {
                // A set-key block of its own, like the guard retry delay:
                // `FiringAnim.Update` changes what a match plays, so it enters
                // the digest here. `LaserZAdjust` is visual only and stays out
                // of every digest.
                b"phobos-firing-anim-update-v1".hash(&mut hasher);
                self.phobos_globals.firing_anim_update.hash(&mut hasher);
            }
            if self.phobos() && self.phobos_globals.allow_berzerk_on_allies {
                // `AllowBerzerkOnAllies` changes whether an allied Psychedelic
                // target enters berserk, so it gets its own set-key block and
                // keeps the old digest while off.
                b"phobos-allow-berzerk-on-allies-v1".hash(&mut hasher);
            }
            if self.phobos() {
                // Nonprovocative suppresses alerts, AI defense and retaliation
                // for a hit; keep it in the rules digest like the other
                // Phobos warhead behavior keys.
                let warheads = Self::by_upper_id(
                    self.warhead_entries()
                        .filter(|(_, warhead)| warhead.nonprovocative())
                        .map(|(id, _)| (id, ())),
                );
                if !warheads.is_empty() {
                    b"phobos-warhead-nonprovocative-v1".hash(&mut hasher);
                    warheads.hash(&mut hasher);
                }
                if self.mind_control.mind_control_threat_delay != 0 {
                    // `[General] MindControl.ThreatDelay=`: a set-key block so
                    // the default (0) leaves the existing digest unchanged.
                    b"phobos-mind-control-threat-delay-v1".hash(&mut hasher);
                    self.mind_control
                        .mind_control_threat_delay
                        .hash(&mut hasher);
                }
                let threat_delays =
                    Self::by_upper_id(self.warhead_entries().filter_map(|(name, warhead)| {
                        warhead
                            .mind_control_threat_delay()
                            .map(|delay| (name, delay))
                    }));
                if !threat_delays.is_empty() {
                    b"phobos-warhead-mind-control-threat-delay-v1".hash(&mut hasher);
                    threat_delays.hash(&mut hasher);
                }
            }
            let trigger_warheads = Self::by_upper_id(
                self.warhead_entries()
                    .filter(|(_, warhead)| {
                        warhead.health_check()
                            || warhead.veterancy_check()
                            || warhead.affects_invoker_only
                    })
                    .map(|(id, warhead)| {
                        (
                            id,
                            (
                                warhead.affects_above_percent.to_bits(),
                                warhead.affects_below_percent.to_bits(),
                                warhead.affects_veterancy.bits(),
                                warhead.affects_invoker_only,
                                warhead.affects_invoker_only_reverse,
                                warhead.affects_invoker_only_ignore_invoker_state,
                            ),
                        )
                    }),
            );
            if !trigger_warheads.is_empty() {
                b"phobos-warhead-triggers-v1".hash(&mut hasher);
                trigger_warheads.hash(&mut hasher);
            }
            if include_affects_neutral && self.phobos() {
                let neutral_warheads = Self::by_upper_id(
                    self.warhead_entries()
                        .filter(|(_, warhead)| !warhead.affects_neutral)
                        .map(|(id, warhead)| (id, warhead.affects_neutral)),
                );
                if !neutral_warheads.is_empty() {
                    b"phobos-warhead-affects-neutral-v1".hash(&mut hasher);
                    neutral_warheads.hash(&mut hasher);
                }
            }
            {
                let can_target_houses = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| {
                            weapon.can_target_houses()
                                != crate::rules::phobos_shields::AffectedHouse::ALL
                        })
                        .map(|(id, weapon)| (id, weapon.can_target_houses().bits())),
                );
                if !can_target_houses.is_empty() {
                    b"phobos-weapon-can-target-houses-v1".hash(&mut hasher);
                    can_target_houses.hash(&mut hasher);
                }
                let driver_killed = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| !weapon.can_target_driver_killed())
                        .map(|(id, weapon)| (id, weapon.can_target_driver_killed())),
                );
                if !driver_killed.is_empty() {
                    b"phobos-weapon-can-target-driver-killed-v1".hash(&mut hasher);
                    driver_killed.hash(&mut hasher);
                }
                let laser_position = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| {
                            weapon.phobos_laser_position_update
                                != crate::rules::weapon_type::PhobosLaserPositionUpdate::None
                                || weapon
                                    .phobos_laser_position_update_stop_on_firer_convert
                                    .is_some()
                        })
                        .map(|(id, weapon)| {
                            (
                                id,
                                (
                                    weapon.phobos_laser_position_update,
                                    weapon.phobos_laser_position_update_stop_on_firer_convert,
                                ),
                            )
                        }),
                );
                if !laser_position.is_empty() {
                    b"phobos-weapon-laser-position-v1".hash(&mut hasher);
                    laser_position.hash(&mut hasher);
                }
                let firing_anim = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| weapon.phobos_anim_update.is_some())
                        .map(|(id, weapon)| (id, weapon.phobos_anim_update)),
                );
                if !firing_anim.is_empty() {
                    b"phobos-weapon-anim-update-v1".hash(&mut hasher);
                    firing_anim.hash(&mut hasher);
                }
                let weapon_targeting = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| {
                            weapon.weapon_targeting()
                                != crate::rules::phobos_airburst::PhobosWeaponTargeting::default()
                        })
                        .map(|(id, weapon)| (id, weapon.weapon_targeting())),
                );
                if !weapon_targeting.is_empty() {
                    b"phobos-weapon-targeting-v1".hash(&mut hasher);
                    weapon_targeting.len().hash(&mut hasher);
                    for (id, targeting) in &weapon_targeting {
                        id.hash(&mut hasher);
                        targeting.hash_state(&mut hasher);
                    }
                }
                if self.phobos() {
                    let ambient_damage = Self::by_upper_id(
                        self.weapon_entries()
                            .filter(|(_, weapon)| {
                                weapon.rof_random_delay.is_some()
                                    || weapon.phobos_disk_laser_radius != 240.0
                                    || weapon.phobos_bolt_disable != [false; 3]
                                    || weapon.phobos_bolt_arcs != 8
                                    || weapon.phobos_ambient_damage_warhead.is_some()
                                    || weapon.phobos_ambient_damage_ignore_target.is_some()
                            })
                            .map(|(id, weapon)| {
                                (
                                    id,
                                    (
                                        weapon.rof_random_delay,
                                        weapon.phobos_disk_laser_radius.to_bits(),
                                        weapon.phobos_bolt_disable,
                                        weapon.phobos_bolt_arcs,
                                        weapon.phobos_ambient_damage_warhead.as_deref(),
                                        weapon.phobos_ambient_damage_ignore_target,
                                    ),
                                )
                            }),
                    );
                    if !ambient_damage.is_empty() {
                        b"phobos-weapon-combat-settings-v1".hash(&mut hasher);
                        ambient_damage.hash(&mut hasher);
                    }
                }
                // FireOnce.ResetSequence changes whether a FireOnce infantry
                // shot resets its firing sequence (Do_Action). Only a
                // FireOnce weapon that turns the default off changes play.
                let fire_once_reset = Self::by_upper_id(
                    self.weapon_entries()
                        .filter(|(_, weapon)| {
                            weapon.fire_once && !weapon.phobos_fire_once_reset_sequence
                        })
                        .map(|(id, weapon)| (id, weapon.fire_once_reset_sequence(true))),
                );
                if !fire_once_reset.is_empty() {
                    b"phobos-weapon-fireonce-reset-sequence-v1".hash(&mut hasher);
                    fire_once_reset.hash(&mut hasher);
                }
                // ChargeTurret.Delays only times the turret charge animation,
                // like TurretRecoil.Suppress and RadialIndicatorVisibility, so
                // it stays out of the multiplayer rules digest.
                // KickOutPassengers changes whether an aircraft drops its
                // passenger before firing. Unset inherits the global default
                // true, so only a non-default global or an authored effective
                // value adds a tag.
                let kick_out_values: BTreeMap<String, _> = self
                    .weapon_entries()
                    .filter(|(_, weapon)| weapon.phobos_kick_out_passengers.is_some())
                    .map(|(id, weapon)| {
                        (id.to_ascii_uppercase(), weapon.phobos_kick_out_passengers)
                    })
                    .collect();
                if !self.general.aircraft_weapon_kick_out_passengers
                    || kick_out_values.values().any(|value| *value == Some(false))
                {
                    b"phobos-aircraft-weapon-kick-out-passengers-v1".hash(&mut hasher);
                    self.general
                        .aircraft_weapon_kick_out_passengers
                        .hash(&mut hasher);
                    kick_out_values.hash(&mut hasher);
                }
            }
        }
        Self::by_upper_id(self.super_weapons.iter().map(|(id, super_weapon)| {
            (id, (&super_weapon.weapon_type, &super_weapon.aux_building))
        }))
        .hash(&mut hasher);
        // Keep stock rules hashes unchanged. Extension payload references are
        // resolved state too: a layered clear/rebind must invalidate a save.
        let generic_warheads = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.generic_warhead.as_ref().map(|settings| (id, settings))),
        );
        if !generic_warheads.is_empty() {
            generic_warheads.hash(&mut hasher);
        }
        let hunters = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.hunter_seeker.as_ref().map(|settings| (id, settings))),
        );
        if !hunters.is_empty() {
            b"ares-hunter-seeker-v1".hash(&mut hasher);
            hunters.hash(&mut hasher);
            if self.ares {
                self.ares_global_controls
                    .hunter_seeker_buildings()
                    .hash(&mut hasher);
            }
        }
        // No extension tags means no extra hash input: preserve stock hashes.
        let building_requirements =
            Self::by_upper_id(self.super_weapons.iter().filter_map(|(id, sw)| {
                sw.building_requirements
                    .as_ref()
                    .map(|requirements| (id, requirements))
            }));
        if !building_requirements.is_empty() {
            "Ares.SuperWeaponBuildingRequirements".hash(&mut hasher);
            building_requirements.hash(&mut hasher);
        }
        let superweapon_money = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter(|(_, sw)| sw.money_amount != 0)
                .map(|(id, sw)| (id, (sw.money_amount, &sw.insufficient_funds_eva))),
        );
        if !superweapon_money.is_empty() {
            "Ares.SuperWeaponMoney".hash(&mut hasher);
            superweapon_money.hash(&mut hasher);
        }
        if self.ares {
            let default = crate::rules::superweapon_type::AresSuperWeaponPresentation::default();
            let presentation = Self::by_upper_id(
                self.super_weapons
                    .iter()
                    .filter(|(_, sw)| sw.presentation != default)
                    .map(|(id, sw)| (id, &sw.presentation)),
            );
            if !presentation.is_empty() {
                "Ares.SuperWeaponPresentation".hash(&mut hasher);
                presentation.hash(&mut hasher);
            }
        }
        let deliveries = Self::by_upper_id(
            self.super_weapons
                .iter()
                .filter_map(|(id, sw)| sw.unit_delivery.as_ref().map(|delivery| (id, delivery))),
        );
        if !deliveries.is_empty() {
            "Ares.UnitDelivery".hash(&mut hasher);
            deliveries.hash(&mut hasher);
        }
        Self::by_upper_id(self.weapon_entries().map(|(id, weapon)| {
            (
                id,
                (
                    &weapon.anim,
                    &weapon.occupant_anim,
                    &weapon.open_topped_anim,
                    &weapon.attached_particle_system,
                ),
            )
        }))
        .hash(&mut hasher);
        Self::by_upper_id(
            self.warhead_entries()
                .map(|(id, warhead)| (id, &warhead.debris_types)),
        )
        .hash(&mut hasher);
        // Phobos warhead `Jumpjet*` overrides change a lifted target's flight
        // only while Phobos is on; absent or default values keep the earlier
        // digest.
        if include_warhead_jumpjet_override && self.phobos() {
            let jumpjet_overrides = Self::by_upper_id(
                self.warhead_entries()
                    .filter(|(_, warhead)| !warhead.jumpjet_override.is_empty())
                    .map(|(id, warhead)| (id, warhead.jumpjet_override)),
            );
            if !jumpjet_overrides.is_empty() {
                b"phobos-warhead-jumpjet-override-v1".hash(&mut hasher);
                jumpjet_overrides.len().hash(&mut hasher);
                for (id, overrides) in &jumpjet_overrides {
                    id.hash(&mut hasher);
                    overrides.hash_state(&mut hasher);
                }
            }
        }
        // Phobos Temporal and Psychedelic keys change the Temporal chain
        // helper damage kernel and Psychedelic timer combination only while
        // Phobos is on; absent or default values keep the earlier digest.
        if include_temporal_psychedelic && self.phobos() {
            let global_versus = self.combat_damage.temporal_apply_versus;
            let globals = (
                global_versus,
                self.combat_damage.temporal_apply_multiplier,
                self.combat_damage.psychedelic_stacking_mode,
            );
            let globals_active = globals
                != (
                    false,
                    false,
                    crate::rules::phobos_psychedelic::PsychedelicStackingMode::Override,
                );
            let warheads = Self::by_upper_id(self.warhead_entries().filter_map(|(id, warhead)| {
                let temporal_versus = warhead.temporal_apply_versus();
                let temporal_multiplier = warhead.temporal_apply_multiplier();
                let stacking_mode = warhead
                    .psychedelic
                    .then(|| warhead.psychedelic_stacking_mode())
                    .flatten();
                let deployed_bits = warhead.phobos_damage_deployed().to_bits();
                let effective_versus = temporal_versus.unwrap_or(global_versus);
                (temporal_versus.is_some()
                    || temporal_multiplier.is_some()
                    || stacking_mode.is_some()
                    || (effective_versus && deployed_bits != 1.0_f64.to_bits()))
                .then_some((
                    id,
                    (
                        temporal_versus,
                        temporal_multiplier,
                        stacking_mode,
                        deployed_bits,
                    ),
                ))
            }));
            if globals_active || !warheads.is_empty() {
                b"phobos-temporal-psychedelic-v1".hash(&mut hasher);
                globals.hash(&mut hasher);
                warheads.hash(&mut hasher);
            }
        }
        for particle in &self.particle_types {
            (&particle.name, &particle.warhead).hash(&mut hasher);
        }
        // Phobos particle keys change Fire aim/spawn cadence and Gas drift.
        // A defaulted or absent key leaves the earlier digest unchanged.
        if self.phobos {
            let rotation: BTreeSet<&str> = self
                .particle_system_types
                .iter()
                .filter(|system| !system.adjust_target_coords_on_rotation)
                .map(|system| system.name.as_str())
                .collect();
            let gas: BTreeSet<(&str, i32)> = self
                .particle_types
                .iter()
                .filter(|particle| particle.gas_max_drift_speed != 2)
                .map(|particle| (particle.name.as_str(), particle.gas_max_drift_speed))
                .collect();
            if !rotation.is_empty() || !gas.is_empty() {
                b"phobos-particle-settings-v1".hash(&mut hasher);
                rotation.hash(&mut hasher);
                gas.hash(&mut hasher);
            }
        }
        // Phobos warhead debris keys only alter the Phobos debris hook;
        // absent or default values leave the earlier digest unchanged.
        if include_warhead_debris && self.phobos() {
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
                b"phobos-warhead-debris-settings-v1".hash(&mut hasher);
                self.general.debris_conventional.hash(&mut hasher);
                warheads.hash(&mut hasher);
            }
        }
        // Phobos warhead rocker amplitude keys only alter the Phobos rocker
        // hook; absent or default values leave the earlier digest unchanged.
        if include_rocker_amplitude && self.phobos() {
            let warheads = Self::by_upper_id(self.warhead_entries().filter_map(|(id, warhead)| {
                let multiplier = warhead.rocker_amplitude_multiplier().to_bits();
                let override_value = warhead.rocker_amplitude_override();
                (multiplier != 1.0_f64.to_bits() || override_value.is_some())
                    .then_some((id, (multiplier, override_value)))
            }));
            if !warheads.is_empty() {
                b"phobos-warhead-rocker-amplitude-v1".hash(&mut hasher);
                warheads.hash(&mut hasher);
            }
        }
        // Phobos parasite hooks (`Parasite.CullingTarget`,
        // `Parasite.ParticleSystem`, `Parasite.DisableParticleSystem` and
        // `Parasite.GrappleAnim`) change the bite and grapple outcomes only
        // while Phobos is on; absent or default values keep the earlier digest.
        if include_phobos_parasite && self.phobos() {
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
                b"phobos-parasite-settings-v1".hash(&mut hasher);
                global_grapple.hash(&mut hasher);
                global_disable.hash(&mut hasher);
                warheads.hash(&mut hasher);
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
                .hash(&mut hasher);
        }
        // Phobos VoxelAnimTypeExt: the trailer cadence, the water landing's
        // wake/splash lists and the two expiry switches change what a match
        // plays, so a Phobos game hashes them. Their defaults never depend on
        // a key, and games without Phobos stay off the digest.
        if include_voxel_debris && self.phobos() {
            b"phobos-voxel-anim-behaviour-v1".hash(&mut hasher);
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
            .hash(&mut hasher);
            for voxel_anim in &self.voxel_anim_types {
                (
                    voxel_anim.trailer_spawn_delay,
                    voxel_anim.explode_on_water,
                    voxel_anim.warhead_detonate,
                    &voxel_anim.wake_anims,
                    &voxel_anim.splash_anims,
                    voxel_anim.splash_anims_pick_random,
                )
                    .hash(&mut hasher);
            }
        }
        self.anim_type_references.hash(&mut hasher);
        self.combat_damage.ammo_crate_damage.hash(&mut hasher);
        // Native retained defaults can differ with identical incoming INIs.
        self.combat_damage
            .tiberium_explosion_damage
            .hash(&mut hasher);
        for tiberium in self.tiberium_types.types() {
            (
                &tiberium.section,
                tiberium.color_scheme(),
                tiberium.debris(),
                tiberium.image(),
            )
                .hash(&mut hasher);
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
                b"ares-tiberium-rules-v1".hash(&mut hasher);
                tiberium_ext.hash(&mut hasher);
                techno_tiberium.hash(&mut hasher);
            }
        }
        self.general.barrel_explode.hash(&mut hasher);
        self.general.barrel_debris.hash(&mut hasher);
        for kind in &self.voxel_anim_types {
            kind.damage.hash(&mut hasher);
        }
        self.combat_damage.flame_damage().hash(&mut hasher);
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
            .hash(&mut hasher);
        #[cfg(feature = "phobos")]
        {
            if !self.mind_control.mind_control_ignore_size
                || self.mind_control.mind_control_link_visible_to_house
                    != crate::rules::phobos_shields::AffectedHouse::ALL
                || self.mind_control.multi_mind_control_release_victim
            {
                b"phobos-mind-control-globals-v1".hash(&mut hasher);
                self.mind_control.mind_control_ignore_size.hash(&mut hasher);
                self.mind_control
                    .mind_control_link_visible_to_house
                    .bits()
                    .hash(&mut hasher);
                self.mind_control
                    .multi_mind_control_release_victim
                    .hash(&mut hasher);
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
                b"phobos-mind-control-size-v1".hash(&mut hasher);
                control_sizes.hash(&mut hasher);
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
                b"phobos-custom-wake-v1".hash(&mut hasher);
                wake_globals.hash(&mut hasher);
                type_wakes.hash(&mut hasher);
            }
            let fire_globals = (&general.small_fire.name, &general.large_fire.name);
            if !fire_globals.0.is_empty() || !fire_globals.1.is_empty() {
                b"phobos-fire-anim-globals-v1".hash(&mut hasher);
                fire_globals.hash(&mut hasher);
            }
        }
        if self.npatch() {
            b"npatch-features-v1".hash(&mut hasher);
        }
        if self.npatch_fixes() {
            b"npatch-fixes-v1".hash(&mut hasher);
        }
        if self.npatch() {
            general.vehicle_parachute.hash(&mut hasher);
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
            .hash(&mut hasher);
        general
            .damage_fire_types
            .iter()
            .map(|anim| &anim.name)
            .collect::<Vec<_>>()
            .hash(&mut hasher);
        general.on_fire.hash(&mut hasher);
        (
            &general.dead_bodies,
            &general.base_unit_types,
            &general.pad_aircraft_types,
            &self.shipyard_types,
            &self.repair_bay_types,
            &self.harvester_unit_types,
        )
            .hash(&mut hasher);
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
            .hash(&mut hasher);
        self.crate_rules.hash_stock(&mut hasher);
        self.missile_spawn.hash(&mut hasher);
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
            .hash(&mut hasher);
        self.general.missile_rot_var.to_bits().hash(&mut hasher);
        self.general.safety_altitude.hash(&mut hasher);
        self.general.line_trail_color_override.hash(&mut hasher);
        self.general.chrono_beam_color.hash(&mut hasher);
        self.general.lightning_warhead.hash(&mut hasher);
        self.general.weather_con_bolt_explosion.hash(&mut hasher);
        self.general.weapon_nullify_anim.hash(&mut hasher);
        // Only while on, so a game without the queue hashes as before it.
        if self.general.building_production_queue {
            b"building-production-queue".hash(&mut hasher);
        }
        // Only while on, so a game that plays the original's bugs hashes as
        // before the switch.
        if self.general.fix_original_bugs {
            b"fix-original-bugs-v1".hash(&mut hasher);
        }
        // Only while on, so a game without the per-factory queues hashes as
        // before them.
        if self.general.per_factory_queues {
            b"per-factory-queues".hash(&mut hasher);
        }
        // Routes and the number of re-paths answered in a frame can change.
        if let Some(tag) = pathfinder {
            tag.hash(&mut hasher);
        }
        // VERA improvement: on by default; hash only when switched off so stock
        // rules keep their existing config hash while explicit `=no` differs.
        if !self.general.collapse_isolated_fences {
            b"no-collapse-isolated-fences".hash(&mut hasher);
        }
        if !self.general.collapse_detached_bridges {
            b"no-collapse-detached-bridges".hash(&mut hasher);
        }
        if !self.general.pause_uncaptured_tech_anims {
            b"no-pause-uncaptured-tech-anims".hash(&mut hasher);
        }
        if !self.general.stop_sold_gattling_sound {
            b"no-stop-sold-gattling-sound".hash(&mut hasher);
        }
        // Absent, Fix Original Gameplay Bugs decides it (hashed above); an
        // explicit key decides it whatever the switch says. Only `=no` adds a
        // tag, as when the key defaulted to yes: an explicit `=yes` plays as
        // it always did, so saves and replays written with it keep their
        // digest, and its key text already sets it apart from an absent key
        // through `source_ini_hash`.
        if self.general.alternate_single_burst_unit_sides == Some(false) {
            b"no-alternate-single-burst-unit-sides".hash(&mut hasher);
        }
        if !self.general.unselectable_spawned_aircraft {
            b"no-unselectable-spawned-aircraft".hash(&mut hasher);
        }
        if !self.general.reset_scenario_screen_shake {
            b"no-reset-scenario-screen-shake".hash(&mut hasher);
        }
        if !self.general.clear_held_scroll_keys_on_pause {
            b"no-clear-held-scroll-keys-on-pause".hash(&mut hasher);
        }
        if self.phobos {
            b"phobos-ai-dehardcode-v1".hash(&mut hasher);
            self.general.ai_fire_sale.hash(&mut hasher);
            self.general.ai_fire_sale_delay.hash(&mut hasher);
            self.general.ai_all_to_hunt.hash(&mut hasher);
            self.general.gather_when_mcv_deploy.hash(&mut hasher);
            self.general.unit_power_drain.hash(&mut hasher);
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
                b"phobos-paradrop-mission-v1".hash(&mut hasher);
                self.general.paradrop_mission.hash(&mut hasher);
                self.general.ai_paradrop_mission.hash(&mut hasher);
                paradrop_missions.hash(&mut hasher);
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
                b"phobos-paradrop-delay-v1".hash(&mut hasher);
                self.general.paradrop_delay.hash(&mut hasher);
                self.general.paradrop_end_delay.hash(&mut hasher);
                paradrop_delays.hash(&mut hasher);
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
                b"phobos-guard-range-v1".hash(&mut hasher);
                guard_ranges.hash(&mut hasher);
            }
            let subterranean = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                let value = (object.subterranean_height, object.subterranean_speed);
                (value != (None, None)).then_some((&object.id, value))
            }));
            if self.general.subterranean_height != -0x100
                || self.general.subterranean_speed != 19
                || !subterranean.is_empty()
            {
                b"phobos-subterranean-travel-v1".hash(&mut hasher);
                self.general.subterranean_height.hash(&mut hasher);
                self.general.subterranean_speed.hash(&mut hasher);
                subterranean.hash(&mut hasher);
            }
            self.general.art_image_swap.hash(&mut hasher);
            let damaged_speeds = Self::by_upper_id(
                self.object_list
                    .iter()
                    .filter_map(|object| object.damaged_speed().map(|value| (&object.id, value))),
            );
            if self.general.damaged_speed
                != crate::rules::phobos_damaged_speed::DEFAULT_DAMAGED_SPEED
                || !damaged_speeds.is_empty()
            {
                b"phobos-damaged-speed-v1".hash(&mut hasher);
                self.general.damaged_speed.hash(&mut hasher);
                damaged_speeds.hash(&mut hasher);
            }
            b"phobos-alternate-flh-v1".hash(&mut hasher);
            self.general.alternate_flh_on_turret.hash(&mut hasher);
            self.general.alternate_flh_apply_vehicle.hash(&mut hasher);
            Self::by_upper_id(self.object_list.iter().map(|object| {
                (
                    &object.id,
                    (
                        object.alternate_flh_on_turret(),
                        object.alternate_flh_apply_vehicle(),
                    ),
                )
            }))
            .hash(&mut hasher);
            let alternate5 = Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                object
                    .alternate_fire_flh_five()
                    .map(|port| (&object.id, port))
            }));
            if !alternate5.is_empty() {
                b"phobos-alternate-flh5-v1".hash(&mut hasher);
                alternate5.hash(&mut hasher);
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
                b"phobos-alternate-flhs-v1".hash(&mut hasher);
                alternate_flhs.hash(&mut hasher);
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
                b"phobos-unit-multi-turret-v1".hash(&mut hasher);
                multi_turret.hash(&mut hasher);
            }
            b"phobos-power-surplus-v1".hash(&mut hasher);
            self.general.enable_power_surplus.hash(&mut hasher);
            self.general.power_surplus.hash(&mut hasher);
            self.general
                .power_surplus_scale_to_drain_amount
                .hash(&mut hasher);
            let allow_damage_on_self =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, warhead)| {
                    warhead.allow_damage_on_self().map(|allow| (name, allow))
                }));
            if !allow_damage_on_self.is_empty() {
                b"phobos-warhead-allow-damage-on-self-v1".hash(&mut hasher);
                allow_damage_on_self.hash(&mut hasher);
            }
            if self.general.allow_damage_on_self {
                b"phobos-allow-damage-on-self-global-v1".hash(&mut hasher);
                true.hash(&mut hasher);
            }
            let combat_light_globals = (
                self.phobos_visuals.combat_light_detail_level,
                self.phobos_visuals.combat_light_detail_level_check_colored,
            );
            if combat_light_globals != (0, false) {
                b"phobos-warhead-combat-light-globals-v1".hash(&mut hasher);
                combat_light_globals.hash(&mut hasher);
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
                b"phobos-warhead-combat-light-v1".hash(&mut hasher);
                combat_light_warheads.hash(&mut hasher);
            }
            b"phobos-crate-rules-v2".hash(&mut hasher);
            (
                !self.crate_rules.free_mcv_present || self.crate_rules.free_mcv,
                self.crate_rules.crate_only_on_land,
                self.crate_rules.unit_crate_vehicle_cap,
                self.crate_rules.heal_base_no_scatter.unwrap_or(true),
                self.crate_rules.free_mcv_credits_threshold,
            )
                .hash(&mut hasher);
            let crate_goodie_rerolls =
                Self::by_upper_id(self.object_list.iter().filter_map(|object| {
                    let bits = object.crate_goodie_reroll_chance.bits();
                    (f64::from_bits(bits) > 0.0).then_some((&object.id, bits))
                }));
            if !crate_goodie_rerolls.is_empty() {
                b"phobos-crate-goodie-reroll-v1".hash(&mut hasher);
                crate_goodie_rerolls.hash(&mut hasher);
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
                b"phobos-sinking-v1".hash(&mut hasher);
                sinking_globals.hash(&mut hasher);
                sinking_types.hash(&mut hasher);
            }
        }
        self.combat_damage.splash_list.hash(&mut hasher);
        self.combat_damage.death_weapon.hash(&mut hasher);
        // The live family order is independent of HashMap iteration and may
        // survive earlier passes absent from the current source stack.
        self.weapon_array.hash(&mut hasher);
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
        .hash(&mut hasher);
        if self.phobos {
            let warhead_anims =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, warhead)| {
                    (warhead.phobos_anim
                        != crate::rules::phobos_warhead_anim::PhobosWarheadAnimRules::default())
                    .then_some((name, &warhead.phobos_anim))
                }));
            if !warhead_anims.is_empty() {
                b"phobos-warhead-anim-v1".hash(&mut hasher);
                warhead_anims.hash(&mut hasher);
            }
            if self.phobos_warhead_anim != Default::default() {
                b"phobos-warhead-anim-globals-v1".hash(&mut hasher);
                self.phobos_warhead_anim.hash(&mut hasher);
            }
        }
        #[cfg(feature = "phobos")]
        {
            let control_anims =
                Self::by_upper_id(self.warhead_entries().filter_map(|(name, wh)| {
                    wh.mind_control_anim
                        .as_ref()
                        .map(|anim| (name, anim.to_ascii_uppercase()))
                }));
            if !control_anims.is_empty() {
                b"phobos-warhead-mind-control-anim-v1".hash(&mut hasher);
                control_anims.hash(&mut hasher);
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
        .hash(&mut hasher);
        // Selection order and duplicate references affect the scenario RNG's
        // consumers, including the truncated retail pool's unread AnimType D.
        self.general.metallic_debris.hash(&mut hasher);
        self.general.weather_con_clouds.hash(&mut hasher);
        self.general.weather_con_bolts.hash(&mut hasher);
        self.bridge_rules.explosions.hash(&mut hasher);
        self.animation_sequences.hash(&mut hasher);
        self.unit_shp_read_states.hash(&mut hasher);
        self.effect_assets.hash(&mut hasher);
        self.voxel_assets.hash(&mut hasher);
        self.voxel_model_plan.hash(&mut hasher);
        self.buildup_assets.hash(&mut hasher);
        self.rubble_assets.hash(&mut hasher);
        self.terrain_assets.hash(&mut hasher);
        self.alpha_images.hash_declared_pictures(&mut hasher);
        b"art-smudge-config-v2".hash(&mut hasher);
        self.art_registry.fold_smudge_anim_dims(&mut hasher);
        // These effective Bullet values feed FireAt and drawing after load. Hash
        // consumed values in canonical type order, not ART insertion order,
        // authored-key presence, or unrelated presentation metadata.
        b"art-projectile-config-v4".hash(&mut hasher);
        Self::by_upper_id(self.projectile_entries().map(|(id, p)| {
            (
                id,
                (
                    (
                        &p.image,
                        &p.image_loads,
                        p.voxel_image_load(),
                        p.voxel,
                        p.theater,
                        p.new_theater,
                        p.inviso,
                    ),
                    (p.rotates, p.flat, p.anim_palette, p.color_scheme()),
                    (
                        p.use_line_trail,
                        p.line_trail_color,
                        p.line_trail_color_decrement,
                    ),
                    (
                        p.anim_low,
                        p.anim_high,
                        p.anim_rate,
                        p.spawn_delay,
                        &p.trailer,
                    ),
                ),
            )
        }))
        .hash(&mut hasher);
        // The fixed SOUNDMD registry changes which names resolve even when
        // Rules text is identical. Empty versus nonempty vectors gates Main
        // draws; list order/duplicates select the sound. Hash effective lists
        // in canonical type order, independently of registry insertion order.
        b"resolved-type-sound-lists-v4".hash(&mut hasher);
        if self.ares {
            let promotion_sounds = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let sounds = (
                        object.promotion_sound_override(false),
                        object.promotion_sound_override(true),
                    );
                    (sounds.0.is_some() || sounds.1.is_some())
                        .then(|| ((object.category, object.id.to_ascii_uppercase()), sounds))
                })
                .collect::<BTreeMap<_, _>>();
            if !promotion_sounds.is_empty() {
                b"ares-type-promotion-sounds-v1".hash(&mut hasher);
                promotion_sounds.hash(&mut hasher);
            }
        }
        self.general.voice_ifv_repair().hash(&mut hasher);
        self.general.upgrade_veteran_sound.hash(&mut hasher);
        self.general.upgrade_elite_sound.hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        &object.voice_select,
                        &object.voice_select_enslaved,
                        object.voice_move(),
                        object.voice_enter(),
                        object.voice_capture(),
                        object.voice_harvest(),
                        &object.move_sound,
                        &object.voice_special_attack,
                        &object.voice_feedback,
                        object.voice_attack(),
                        std::array::from_fn::<_, 4, _>(|slot| {
                            object.voice_attack_override((slot / 2) as i32, slot % 2 != 0)
                        }),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| {
                (
                    object.id.to_ascii_uppercase(),
                    self.building_launch_height(object),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Elite Airstrike fallbacks depend on reached pass boundaries, not
        // merely merged text; managers copy these values into gameplay state.
        b"airstrike-settings-v1".hash(&mut hasher);
        self.general.airstrike_abort_sound.hash(&mut hasher);
        self.general.airstrike_attack_voice.hash(&mut hasher);
        self.general.laser_target_color.hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.airstrike,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Radial launch settings likewise survive earlier reached passes even
        // when the current source stack omits their key.
        b"radial-fire-segments-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.radial_fire_segments,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // Reached-pass barrel resets are not derivable from final merged text.
        b"voxel-recoil-config-v1".hash(&mut hasher);
        for object in &self.object_list {
            object.recoil.hash(&mut hasher);
        }
        // The same current source stack can retain different FV mappings from
        // earlier Process calls. Gunner initialization and passenger entry use
        // these fields, so restore must compare the effective owner state.
        b"gunner-turret-config-v1".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (
                        object.gunner,
                        object.ifv_mode,
                        object.turret_count,
                        &object.gunner_turrets,
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        // GetFLH consumes the retained type records and the existing pivot.
        b"art-weapon-flh-v2".hash(&mut hasher);
        self.object_list
            .iter()
            .map(|object| {
                let art = self
                    .art_registry
                    .get(&object.image)
                    .or_else(|| self.art_registry.get(&object.id));
                let slots = (0..object.weapon_record_count())
                    .map(|index| {
                        let elite = object
                            .elite_weapon_list
                            .get(index)
                            .is_some_and(Option::is_some);
                        (
                            object.weapon_flh(index as i32, false),
                            object.weapon_flh(index as i32, elite),
                        )
                    })
                    .collect::<Vec<_>>();
                let ports = object.open_topped.then(|| {
                    (0..5)
                        .map(|port| object.alternate_fire_flh(port, self.phobos))
                        .collect::<Vec<_>>()
                });
                let turret_offset =
                    art.map_or([0; 3], |art| art.effective_turret_offset(self.phobos()));
                let consumed = (turret_offset, slots, ports);
                (object.id.to_ascii_uppercase(), consumed)
            })
            .collect::<BTreeMap<_, _>>()
            .hash(&mut hasher);
        if self.kratos() {
            let extra_fire_art_flh = self
                .object_list
                .iter()
                .filter_map(|object| {
                    let art = self
                        .art_registry
                        .get(&object.image)
                        .or_else(|| self.art_registry.get(&object.id))?;
                    let pair = &art.kratos_extra_fire_flh;
                    (pair.base.enabled || pair.elite.enabled)
                        .then(|| (object.id.to_ascii_uppercase(), pair.clone()))
                })
                .collect::<BTreeMap<_, _>>();
            if !extra_fire_art_flh.is_empty() {
                b"kratos-art-extra-fire-flh-v1".hash(&mut hasher);
                extra_fire_art_flh.hash(&mut hasher);
            }
        }
        self.hash_building_body_config(&mut hasher);
        self.hash_building_slot_config(&mut hasher, include_kratos_anim_damage);
        hasher.finish()
    }

    /// VERA: what the simulation takes from the contents of picture and
    /// model files, in one number that a network match's start certifies
    /// (`net::live_commands::StartupAgreement::new`). No room
    /// compares those files, so two games whose rules agree could still time
    /// a building's unfolding, an animation's end or a shot's origin
    /// differently and leave step in mid-match; with this they do not start.
    ///
    /// It folds only what a simulation reader takes from a file: the Buildup
    /// SHP's frame count behind the construction and sale controls, a
    /// resource spawner's frame count, which LeaveRubble images are long
    /// enough, which main voxel models loaded with their first limb's half
    /// sizes, the frame count, bounds and middle frame of each animation that
    /// affects play or that a simulation owner waits on, the first weather
    /// bolt's image height, whether a scorching or cratering animation's
    /// frame is large, which overlay types without a CellAnim have an image,
    /// and in an Ares game which particle AlphaImage SHPs loaded. Each is
    /// the fact itself, whichever file gave it (an SHP, a VXL, a picture or
    /// a model), so equal facts fold equally whether or not the retail file
    /// is there. A file that changes only how something looks (other pixels,
    /// another palette, a model's other parts, the file that supplied an
    /// image, the frames of an effect animation that changes nothing but its
    /// picture) leaves the number as it is, so players with such files play
    /// together. Values the INI text decides ride along where they share a
    /// fold; the rules digest compares them already.
    ///
    /// RESIDUAL: of the picture-only animations a simulation owner waits on,
    /// only a unit's `DeployingAnim=`, the Psychic Dominator's two and the
    /// Lightning Storm's clouds are folded. Another one (a building's
    /// delayed-fire animation, an Ares superweapon's own lists, with its
    /// `Bolts=` image height) with other frames in two games still takes
    /// their battles apart; a mod's files are compared with the mod.
    ///
    /// MAINTENANCE: changing what this method folds (or `StateHasher` or any
    /// folded asset catalog) changes the unmodified retail baseline digests in
    /// `rules::retail_art_hash::ORIGINAL_THEATER_ART_HASHES`. Update
    /// those constants and verify
    /// `rules::retail_art_hash::tests::retail_shipped_art_hashes_match_and_ignore_language_archives`
    /// with retail assets whenever this digest changes.
    pub fn file_inputs_hash(&self) -> u64 {
        let mut hasher = crate::util::state_hasher::StateHasher::new();
        b"rules-file-inputs-v1".hash(&mut hasher);
        // Construction and sale timing (`world_spawn::construction`,
        // `production_sell`), TIBTRE timing (`terrain_spawn`) and the rubble
        // a destroyed building leaves (`building_after_destruction`).
        self.buildup_assets.hash(&mut hasher);
        self.terrain_assets.hash(&mut hasher);
        self.rubble_assets.fold_admissions(&mut hasher);
        // Which overlays authored placement admits (`authored_overlay`),
        // from an SHP or a picture alike.
        self.effect_assets.fold_overlay_admission(&mut hasher);
        // IsVoxel and the tilt matrix behind a shot's origin
        // (`combat::area_rocker`, `combat::fire_coord`).
        self.voxel_assets.fold_loaded(&mut hasher);
        // The length and middle frame of each anim that affects play
        // (`anim_class`), and of the ones that pace a deployment
        // (`unit_simple_deploy`), the Psychic Dominator and the Lightning
        // Storm (`Simulation::anim_stage_and_frames`).
        self.art_registry
            .fold_anim_frame_bounds(self.paced_anims(), &mut hasher);
        // `LightningStorm::CreateCloudBolt` (`0x0053A16B`) lifts its clouds
        // by half the first bolt image's height.
        self.general
            .weather_con_bolts
            .first()
            .map(|bolt| {
                self.art_registry
                    .anim_runtime_config(bolt)
                    .and_then(|config| config.raw_shp_height)
            })
            .hash(&mut hasher);
        // The smudge a scorching or cratering anim leaves (`anim_class::ai`).
        self.art_registry.fold_smudge_frame_classes(&mut hasher);
        // Ares picks its own particle simulation for a system whose held
        // type has no loaded AlphaImage (`particles::ares_system`). Without
        // Ares an alpha image only lights and draws.
        if self.ares {
            b"ares-particle-alpha-images-v1".hash(&mut hasher);
            self.particle_types_iter()
                .filter(|particle| self.alpha_images.loaded(&particle.alpha_image))
                .map(|particle| particle.alpha_image.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .hash(&mut hasher);
        }
        hasher.finish()
    }

    /// The picture-only AnimTypes a simulation owner waits on, which
    /// [`Self::file_inputs_hash`] folds with the ones that affect play: each
    /// unit's `DeployingAnim=` and `DeployingAnims=`, the Psychic Dominator's
    /// two and the Lightning Storm's clouds.
    fn paced_anims(&self) -> impl Iterator<Item = &str> {
        self.object_list
            .iter()
            .filter_map(|object| object.deploying_anim.as_deref())
            .chain(
                self.object_list
                    .iter()
                    .flat_map(|object| object.deploying_anims.iter().map(String::as_str)),
            )
            .chain([
                self.general.dominator_first_anim.as_str(),
                self.general.dominator_second_anim.as_str(),
            ])
            .chain(self.general.weather_con_clouds.iter().map(String::as_str))
    }

    /// VERA: the game-folder files (a loose file's name, else an archive's,
    /// `retail_sources::game_folder_file`) that change what
    /// [`Self::file_inputs_hash`] folds, in name order: each supplies a
    /// picture or model whose folded value is not the one the copy a retail
    /// install reads gives, or one a retail install lacks. Empty for a game
    /// whose folder changes none, a graphics pack that only redraws
    /// included. Each binder notes them as it reads
    /// (`retail_sources::FolderFiles`), and a refused start names them
    /// (`agreement::start_changes_text`).
    pub fn file_input_folder_files(&self) -> Vec<String> {
        let weather_bolt = self.general.weather_con_bolts.first().map(String::as_str);
        let mut files: std::collections::BTreeSet<&str> = self
            .art_registry
            .anim_folder_files(self.paced_anims(), weather_bolt);
        files.extend(self.buildup_assets.folder_files());
        files.extend(self.terrain_assets.folder_files());
        files.extend(self.rubble_assets.folder_files());
        files.extend(self.effect_assets.overlay_picture_files());
        files.extend(self.voxel_assets.folder_files());
        if self.ares {
            files.extend(
                self.particle_types_iter()
                    .filter_map(|particle| self.alpha_images.folder_file(&particle.alpha_image)),
            );
        }
        files.into_iter().map(str::to_owned).collect()
    }

    /// Slot constructors consume selected names, offsets and the common runtime
    /// metadata. Canonical ordering makes ART section insertion order irrelevant.
    fn hash_building_slot_config(
        &self,
        hasher: &mut impl Hasher,
        include_kratos_anim_damage: bool,
    ) {
        b"building-slot-config-v1".hash(hasher);
        self.anim_type_names.hash(hasher);
        self.anim_type_art_read_states.hash(hasher);
        self.anim_type_images.hash(hasher);
        self.art_registry.scheduler_anim_types().hash(hasher);
        let mut types = self.anim_type_names.clone();
        types.extend(self.art_registry.scheduler_anim_types().iter().cloned());
        let mut phobos_anim_owners = Vec::new();
        let mut phobos_death_fact_flags = Vec::new();
        let mut phobos_anim_fire = Vec::new();
        let mut phobos_anim_elements = Vec::new();
        let mut phobos_crater_destroy = Vec::new();
        let mut kratos_anim_damage_types = Vec::new();
        for name in types {
            name.hash(hasher);
            let config = self.art_registry.anim_runtime_config(&name);
            config.hash(hasher);
            if self.kratos()
                && include_kratos_anim_damage
                && let Some(config) = config
            {
                if config.kratos_damage_delay != 0
                    || config.kratos_damage_init_delay != 0
                    || config.kratos_damage_kill_by_creater
                    || config.kratos_warhead_play_anim
                    || config.kratos_weapon.is_some()
                    || config.kratos_weapon_allow_damage
                {
                    kratos_anim_damage_types.push((
                        name.clone(),
                        config.kratos_damage_delay,
                        config.kratos_damage_init_delay,
                        config.kratos_damage_kill_by_creater,
                        config.kratos_warhead_play_anim,
                        config.kratos_weapon.clone(),
                        config.kratos_weapon_allow_damage,
                    ));
                }
            }
            if self.phobos()
                && let Some(config) = config
            {
                if config.phobos_make_infantry_owner
                    != crate::rules::ares_warhead::HouseSelector::Victim
                    || config.phobos_create_unit.is_some()
                {
                    phobos_anim_owners.push((
                        name.clone(),
                        config.phobos_make_infantry_owner,
                        config.phobos_create_unit,
                    ));
                }
                if config.phobos_create_unit_inherit_facings
                    || config.phobos_create_unit_inherit_turret_facings
                {
                    phobos_death_fact_flags.push((
                        name.clone(),
                        config.phobos_create_unit_inherit_facings,
                        config.phobos_create_unit_inherit_turret_facings,
                    ));
                }
                if config.phobos_fire_behavior_custom() {
                    phobos_anim_fire.push((
                        name.clone(),
                        (
                            config.phobos_constrain_fire_anims_to_cell_spots,
                            config.phobos_fire_anim_disallowed_land_types,
                            config.phobos_attach_fire_anims_to_parent,
                            config.phobos_small_fire_count,
                            config.phobos_small_fire_anims.clone(),
                            config.phobos_small_fire_chances.clone(),
                            config.phobos_small_fire_distances.clone(),
                        ),
                        (
                            config.phobos_large_fire_count,
                            config.phobos_large_fire_anims.clone(),
                            config.phobos_large_fire_chances.clone(),
                            config.phobos_large_fire_distances.clone(),
                            config.phobos_explode_on_water,
                            config.phobos_warhead_detonate,
                            config.phobos_wake_anim.clone(),
                            config.phobos_splash_anims.clone(),
                            config.phobos_splash_anims_pick_random,
                        ),
                    ));
                }
                let attached_position = config.phobos_attached_anim_position;
                if config.phobos_layer_use_object_layer.is_some()
                    || attached_position != crate::rules::art_data::AttachedAnimPosition::Default
                    || config.phobos_weapon.is_some()
                    || config.phobos_damage_delay != 0
                    || config.phobos_damage_dealt_by_invoker.is_some()
                    || config.phobos_damage_apply_once_per_loop
                    || config.phobos_damage_apply_firepower_mult.is_some()
                {
                    phobos_anim_elements.push((
                        name.clone(),
                        config.phobos_layer_use_object_layer,
                        attached_position,
                        config.phobos_weapon.clone(),
                        config.phobos_damage_delay,
                        config.phobos_damage_dealt_by_invoker,
                        config.phobos_damage_apply_once_per_loop,
                        config.phobos_damage_apply_firepower_mult,
                    ));
                }
                if let Some(destroy) = config.phobos_crater_destroy_tiberium {
                    phobos_crater_destroy.push((name.clone(), destroy));
                }
            }
        }
        if !phobos_anim_owners.is_empty() {
            b"phobos-anim-owner-v1".hash(hasher);
            phobos_anim_owners.hash(hasher);
        }
        if !phobos_death_fact_flags.is_empty() {
            b"phobos-anim-death-facts-v1".hash(hasher);
            phobos_death_fact_flags.hash(hasher);
        }
        if !phobos_anim_fire.is_empty() {
            b"phobos-anim-fire-v1".hash(hasher);
            phobos_anim_fire.hash(hasher);
        }
        if !phobos_anim_elements.is_empty() {
            b"phobos-anim-elements-v1".hash(hasher);
            phobos_anim_elements.hash(hasher);
        }
        if self.phobos()
            && (!self.general.anim_crater_destroy_tiberium || !phobos_crater_destroy.is_empty())
        {
            b"phobos-anim-crater-destroy-v1".hash(hasher);
            self.general.anim_crater_destroy_tiberium.hash(hasher);
            phobos_crater_destroy.hash(hasher);
        }
        if self.kratos() && include_kratos_anim_damage {
            b"kratos-anim-damage-types-v1".hash(hasher);
            kratos_anim_damage_types.hash(hasher);
        }
        let buildings = self
            .object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), object))
            .collect::<BTreeMap<_, _>>();
        // Phobos `Refinery.UseNormalActiveAnim=` changes the opening slots and
        // the storage update, and ART is not part of `source_ini_hash`. The
        // key belongs to one BuildingType, so the digest names each building's
        // flag; a single "some refinery" tag would collide when two ART files
        // put it on different types. Absent from every building, nothing is
        // added, so older saves keep their identity.
        let refinery_normal = buildings
            .iter()
            .map(|(name, object)| {
                (
                    name.as_str(),
                    object.refinery
                        && self
                            .art_registry
                            .resolve_metadata_entry(&object.id, &object.image)
                            .is_some_and(|entry| entry.refinery_use_normal_active_anim),
                )
            })
            .collect::<BTreeMap<_, _>>();
        if refinery_normal.values().any(|plays| *plays) {
            b"phobos-refinery-normal-active-anim-v2".hash(hasher);
            refinery_normal.hash(hasher);
        }
        drop(refinery_normal);
        for (name, object) in buildings {
            name.hash(hasher);
            object.powered.hash(hasher);
            object.powered_special.hash(hasher);
            if self.phobos() && object.phobos_powered_kill_spawns {
                b"phobos-powered-kill-spawns-v1".hash(hasher);
                true.hash(hasher);
            }
            let entry = self
                .art_registry
                .resolve_metadata_entry(&object.id, &object.image);
            entry
                .map(|e| e.building_anim_power)
                .unwrap_or([Default::default(); 21])
                .hash(hasher);
            entry.is_some_and(|e| e.is_anim_delayed_fire).hash(hasher);
            entry.is_some_and(|e| e.silo_damage).hash(hasher);
            let mut slots = self
                .art_registry
                .resolve_metadata_entry(&object.id, &object.image)
                .map(|entry| {
                    entry
                        .building_anims
                        .iter()
                        //0..2 are immutable asset declarations here. The
                        // consumed PowerUp records live on BuildingUpgradeRules
                        // and are hashed once with that retained Type state.
                        .filter(|config| config.native_slot >= 3)
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            slots.sort_by_key(|config| config.native_slot);
            slots.hash(hasher);
        }
        // Phobos `AircraftExt::GetLandingDir` changes every dock landing, even
        // with no `LandingDir`/`AircraftDockingDir` authored: a building link
        // defaults to PoseDir instead of the stock contact facing. Keep the
        // resolved per-type overrides next to that switch; source text alone
        // does not distinguish a game where Phobos is off.
        if self.phobos() {
            b"phobos-landing-direction-v1".hash(hasher);
            for object in &self.object_list {
                if object.phobos_landing_dir.is_some()
                    || !object.phobos_aircraft_docking_dirs.is_empty()
                {
                    object.id.to_ascii_uppercase().hash(hasher);
                    object.phobos_landing_dir.hash(hasher);
                    object.phobos_aircraft_docking_dirs.hash(hasher);
                }
            }
            let docking_default = self.general.aircraft_docking_dir_default_to_pose_dir;
            let docking_default_changed = !docking_default
                || self.object_list.iter().any(|object| {
                    object.category == ObjectCategory::Building
                        && object
                            .phobos_aircraft_docking_dir_default_to_pose_dir
                            .is_some_and(|value| value != docking_default)
                });
            if docking_default_changed {
                b"phobos-aircraft-docking-default-v1".hash(hasher);
                docking_default.hash(hasher);
                for object in &self.object_list {
                    if object.category != ObjectCategory::Building {
                        continue;
                    }
                    if let Some(value) = object.phobos_aircraft_docking_dir_default_to_pose_dir
                        && value != docking_default
                    {
                        object.id.to_ascii_uppercase().hash(hasher);
                        value.hash(hasher);
                    }
                }
            }
            b"phobos-barracks-exit-cell-v1".hash(hasher);
            for object in &self.object_list {
                if object.phobos_barracks_exit_cell.is_some() {
                    object.id.to_ascii_uppercase().hash(hasher);
                    object.phobos_barracks_exit_cell.hash(hasher);
                }
            }
            // Phobos `BuildingRadioLink.SyncOwner=` changes whether a building
            // takes its radio-linked units along. Hash only a non-stock
            // combination: a global true with no `false` type override keeps
            // the stock take-along and therefore the older digest.
            let radio_link_sync = self.general.phobos_building_radio_link_sync_owner;
            let type_disables = self
                .object_list
                .iter()
                .any(|object| object.phobos_building_radio_link_sync_owner == Some(false));
            if !radio_link_sync || type_disables {
                b"phobos-building-radio-link-sync-owner-v1".hash(hasher);
                radio_link_sync.hash(hasher);
                for object in &self.object_list {
                    if let Some(value) = object.phobos_building_radio_link_sync_owner {
                        object.id.to_ascii_uppercase().hash(hasher);
                        value.hash(hasher);
                    }
                }
            }
            // Phobos custom unit repair buildings (`Units.RepairRate/Step/
            // Percent/UseRepairCost`): hash only when authored on at least one
            // building so stock and unused-Phobos digests stay unchanged.
            let custom_unit_repair: std::collections::BTreeMap<_, _> = self
                .object_list
                .iter()
                .filter(|object| {
                    object.category == ObjectCategory::Building
                        && (object.phobos_units_repair_rate.is_some()
                            || object.phobos_units_repair_step.is_some()
                            || object.phobos_units_repair_percent.is_some()
                            || object.phobos_units_use_repair_cost.is_some())
                })
                .map(|object| {
                    (
                        object.id.to_ascii_uppercase(),
                        (
                            object.phobos_units_repair_rate.map(f64::to_bits),
                            object.phobos_units_repair_step,
                            object.phobos_units_repair_percent.map(f64::to_bits),
                            object.phobos_units_use_repair_cost,
                        ),
                    )
                })
                .collect();
            if !custom_unit_repair.is_empty() {
                b"phobos-custom-unit-repair-v1".hash(hasher);
                custom_unit_repair.hash(hasher);
            }
        }
    }

    /// Effective body inputs used by the receiver's native43EF90 frame guard.
    /// Parser provenance: tools/spatial_oracle/building_body_rules.json.
    fn hash_building_body_config(&self, hasher: &mut impl Hasher) {
        b"building-body-config-v1".hash(hasher);
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| {
                let art = self
                    .art_registry
                    .resolve_metadata_entry(&object.id, &object.image);
                (
                    object.id.to_ascii_uppercase(),
                    (
                        object.firestorm_wall,
                        art.map_or(9, |entry| entry.building_gate_stages),
                        art.map_or([[0, 1, 0]; 4], |entry| entry.building_body_ranges),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::super::{IniFile, RuleSet};

    #[test]
    fn a_save_from_the_previous_pathfinder_still_loads() {
        let ini = IniFile::from_str("[General]\n");
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(rules.general.astar_corridor);
        for tag in [b"astar-corridor-v20", b"astar-corridor-v19"] {
            let saved = rules.config_hash_with_pathfinder(Some(tag));
            assert_ne!(saved, rules.simulation_config_hash());
            assert!(rules.matches_previous_pathfinder_save(&ini, saved));
            assert!(rules.matches_previous_simulation_save(&ini, saved));
            assert!(!rules.matches_previous_pathfinder_save(&ini, saved ^ 1));
        }
        // With the corridor off no version is hashed, so there is no
        // previous digest to upgrade from.
        let off = IniFile::from_str("[General]\nAStarCorridor=no\n");
        let original = RuleSet::from_ini(&off).unwrap();
        let unused = original.config_hash_with_pathfinder(Some(b"astar-corridor-v19"));
        assert!(!original.matches_previous_pathfinder_save(&off, unused));
    }

    #[test]
    fn phobos_off_ares_scatter_digest_keeps_old_bullet_type_ext_source() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

        let rules_for = |phobos: bool, map: Option<&str>| {
            let general = if phobos {
                "[General]\nPhobos=yes\n"
            } else {
                ""
            };
            let base = IniFile::from_str(&format!(
                "{general}[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n\
                 [GUN]\nProjectile=SHOT\nRange=4\n\
                 [SHOT]\nBallisticScatter.Min=1\nBallisticScatter.Max=2\n"
            ));
            let mut layers = RulesLayerStack::new(base).with_ares_mix(true);
            if let Some(map) = map {
                layers.push(RulesLayerKind::Scenario, IniFile::from_str(map));
            }
            RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap()
        };
        let cell = crate::util::lepton::LEPTONS_PER_CELL_I32;
        let authored = rules_for(false, None);
        let mut cleared = rules_for(
            false,
            Some("[SHOT]\nBallisticScatter.Min=<default>\nBallisticScatter.Max=none\n"),
        );
        assert_ne!(
            authored.source_ini_hash(),
            cleared.source_ini_hash(),
            "the map layer changes the source stack"
        );
        cleared.source_ini_hash = authored.source_ini_hash;
        assert!(authored.ares());
        assert!(!authored.phobos());
        assert!(!cleared.phobos());
        let authored_shot = authored.projectile("SHOT").unwrap();
        let cleared_shot = cleared.projectile("SHOT").unwrap();
        assert_eq!(authored_shot.phobos_ballistic_scatter_min, Some(cell));
        assert_eq!(authored_shot.phobos_ballistic_scatter_max, Some(2 * cell));
        assert_eq!(cleared_shot.phobos_ballistic_scatter_min, None);
        assert_eq!(cleared_shot.phobos_ballistic_scatter_max, None);
        assert_eq!(
            cleared_shot.bullet_type_ext.ballistic_scatter_min,
            Some(cell)
        );
        assert_eq!(
            cleared_shot.bullet_type_ext.ballistic_scatter_max,
            Some(2 * cell)
        );
        assert_eq!(
            authored.simulation_config_hash(),
            cleared.simulation_config_hash(),
            "Phobos-off Ares rules keep the old BulletTypeExt hash source"
        );

        let on_authored = rules_for(true, None);
        let mut on_cleared = rules_for(
            true,
            Some("[SHOT]\nBallisticScatter.Min=<default>\nBallisticScatter.Max=none\n"),
        );
        on_cleared.source_ini_hash = on_authored.source_ini_hash;
        assert!(on_authored.phobos());
        assert!(on_cleared.phobos());
        assert_eq!(
            on_cleared
                .projectile("SHOT")
                .unwrap()
                .bullet_type_ext
                .ballistic_scatter_min,
            Some(cell)
        );
        assert_eq!(
            on_cleared
                .projectile("SHOT")
                .unwrap()
                .phobos_ballistic_scatter_min,
            None
        );
        assert_ne!(
            on_authored.simulation_config_hash(),
            on_cleared.simulation_config_hash(),
            "Phobos-on rules hash the Phobos hook's own scatter fields"
        );
    }

    #[test]
    fn kratos_anim_damage_fields_join_the_current_digest_with_a_save_fallback() {
        use crate::rules::art_data::ArtRegistry;

        let build = |general: &str, props: &str| {
            let rules_ini =
                IniFile::from_str(&format!("[General]\n{general}[Animations]\n0=KRAT\n"));
            let art_ini = IniFile::from_str(&format!("[KRAT]\nRate=450\nLoopCount=-1\n{props}"));
            let mut rules =
                RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
            let mut art = ArtRegistry::from_ini(&art_ini);
            art.bind_anim_frame_count_for_test("KRAT", 8);
            rules.install_art_fixture(art);
            rules
        };
        let two = build("Kratos=yes\n", "Damage=10\nDamage.Delay=2\n");
        let three = build("Kratos=yes\n", "Damage=10\nDamage.Delay=3\n");
        assert!(two.kratos());
        assert_ne!(
            two.config_hash_with_pathfinder(None),
            three.config_hash_with_pathfinder(None),
            "Damage.Delay changes the current simulation digest"
        );
        let phobos = build("Kratos=yes\nPhobos=yes\n", "Damage=10\nDamage.Delay=2\n");
        assert!(phobos.phobos());
        for (general, rules) in [
            ("Kratos=yes\n", &two),
            ("Kratos=yes\nPhobos=yes\n", &phobos),
        ] {
            let path: Option<&[u8]> = rules
                .general
                .astar_corridor
                .then_some(b"astar-corridor-v20");
            // The digest written before the Kratos fields joined it:
            // voxel-debris and Phobos flak-scatter fields already present,
            // the warhead-debris and Kratos AnimType/global fields absent.
            let old = rules
                .config_hash_for_save(path, true, true, false, false, false, false, false, false);
            assert_ne!(old, rules.simulation_config_hash());
            assert!(
                rules.matches_previous_simulation_save(
                    &IniFile::from_str(&format!("[General]\n{general}")),
                    old
                ),
                "{general}"
            );
            // The upstream digest with the warhead-debris fields present
            // before the Kratos fields joined it.
            let before_kratos = rules
                .config_hash_for_save(path, true, true, true, false, false, false, false, false);
            assert!(
                rules.matches_previous_simulation_save(
                    &IniFile::from_str(&format!("[General]\n{general}")),
                    before_kratos
                ),
                "{general}"
            );
        }
    }

    #[test]
    fn pre_debris_phobos_saves_match_only_the_full_previous_digest() {
        for corridor in [true, false] {
            let ini = IniFile::from_str(&format!(
                "[General]\nPhobos=yes\nAStarCorridor={corridor}\n"
            ));
            let rules = RuleSet::from_ini(&ini).unwrap();
            assert!(rules.phobos());
            assert_eq!(rules.general.astar_corridor, corridor);
            let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
            let old = rules
                .config_hash_for_save(path, false, false, false, false, false, false, false, false);
            assert_ne!(old, rules.simulation_config_hash());
            assert!(rules.matches_previous_simulation_save(&ini, old));
            assert!(!rules.matches_previous_simulation_save(&ini, old ^ 1));
            let before_flak = rules
                .config_hash_for_save(path, true, false, false, false, false, false, false, false);
            assert_ne!(before_flak, rules.simulation_config_hash());
            assert!(rules.matches_previous_simulation_save(&ini, before_flak));
            let previous = rules.config_hash_for_save(
                Some(b"astar-corridor-v19"),
                false,
                false,
                false,
                false,
                false,
                false,
                false,
                false,
            );
            assert_eq!(
                rules.matches_previous_simulation_save(&ini, previous),
                corridor
            );
        }
    }

    #[test]
    fn pre_warhead_debris_saves_match_before_the_warhead_debris_digest() {
        for corridor in [true, false] {
            let ini = IniFile::from_str(&format!(
                "[General]\nPhobos=yes\nAStarCorridor={corridor}\nDebris.Conventional=yes\n\
                 [Warheads]\n0=W\n[W]\nDebrisAnims=A\nDebris.Conventional=yes\n\
                 DebrisTypes.Limit=no\nDebrisMinimums=1,2\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
                 [Animations]\n0=A\n"
            ));
            let rules = RuleSet::from_ini(&ini).unwrap();
            assert!(rules.phobos());
            assert_eq!(
                rules.warhead("W").unwrap().debris_anims(),
                Some(["A".to_owned()].as_slice())
            );
            let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
            let before = rules
                .config_hash_for_save(path, true, true, false, false, false, false, false, false);
            assert_ne!(before, rules.simulation_config_hash());
            assert!(rules.matches_previous_simulation_save(&ini, before));
            assert!(!rules.matches_previous_simulation_save(&ini, before ^ 1));
            let before_old_path = rules.config_hash_for_save(
                Some(b"astar-corridor-v19"),
                false,
                false,
                false,
                false,
                false,
                false,
                false,
                false,
            );
            assert_eq!(
                rules.matches_previous_simulation_save(&ini, before_old_path),
                corridor
            );
        }
    }

    #[test]
    fn pre_rocker_amplitude_saves_match_before_the_rocker_amplitude_digest() {
        for corridor in [true, false] {
            let ini = IniFile::from_str(&format!(
                "[General]\nPhobos=yes\nAStarCorridor={corridor}\n\
                 [Warheads]\n0=W\n[W]\nRocker=yes\n\
                 Rocker.AmplitudeMultiplier=1.5\nRocker.AmplitudeOverride=200\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            ));
            let rules = RuleSet::from_ini(&ini).unwrap();
            assert!(rules.phobos());
            let warhead = rules.warhead("W").unwrap();
            assert_eq!(warhead.rocker_amplitude_multiplier(), 1.5);
            assert_eq!(warhead.rocker_amplitude_override(), Some(200));
            let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
            let before = rules
                .config_hash_for_save(path, true, true, true, false, false, false, false, false);
            assert_ne!(before, rules.simulation_config_hash());
            assert!(rules.matches_previous_simulation_save(&ini, before));
            assert!(!rules.matches_previous_simulation_save(&ini, before ^ 1));
            let before_old_path = rules.config_hash_for_save(
                Some(b"astar-corridor-v19"),
                false,
                false,
                false,
                false,
                false,
                false,
                false,
                false,
            );
            assert_eq!(
                rules.matches_previous_simulation_save(&ini, before_old_path),
                corridor
            );
        }
    }

    #[test]
    fn pre_warhead_jumpjet_override_saves_match_before_the_jumpjet_digest() {
        for corridor in [true, false] {
            let ini = IniFile::from_str(&format!(
                "[General]\nPhobos=yes\nAStarCorridor={corridor}\n\
                 [CombatDamage]\nParasite.DisableParticleSystem=yes\n\
                 [Warheads]\n0=LIFT\n[LIFT]\nIsLocomotor=yes\nLocomotor=Jumpjet\n\
                 JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
                 JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
                 JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n"
            ));
            let rules = RuleSet::from_ini(&ini).unwrap();
            assert!(rules.phobos());
            assert!(rules.combat_damage.parasite_disable_particle_system);
            let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
            let before_parent =
                rules.config_hash_for_save(path, true, true, true, true, true, true, false, false);
            let before_parasite =
                rules.config_hash_for_save(path, true, true, true, true, true, false, false, false);
            assert_ne!(before_parent, rules.simulation_config_hash());
            assert_ne!(before_parasite, rules.simulation_config_hash());
            assert!(rules.matches_previous_simulation_save(&ini, before_parent));
            assert!(rules.matches_previous_simulation_save(&ini, before_parasite));
            assert!(!rules.matches_previous_simulation_save(&ini, before_parent ^ 1));
            assert!(!rules.matches_previous_simulation_save(&ini, before_parasite ^ 1));
        }
    }

    #[test]
    fn pre_temporal_psychedelic_saves_match_before_the_temporal_digest() {
        for corridor in [true, false] {
            let ini = IniFile::from_str(&format!(
                "[General]\nPhobos=yes\nAStarCorridor={corridor}\n\
                 [CombatDamage]\nTemporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes\n\
                 Psychedelic.StackingMode=add\n\
                 [Warheads]\n0=W\n[W]\nPsychedelic=yes\nTemporal.ApplyVersus=no\n\
                 Temporal.ApplyMultiplier=yes\nPsychedelic.StackingMode=max\n\
                 Damage.Deployed=2.5\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            ));
            let rules = RuleSet::from_ini(&ini).unwrap();
            assert!(rules.phobos());
            let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
            let before =
                rules.config_hash_for_save(path, true, true, true, true, true, true, true, false);
            assert_ne!(before, rules.simulation_config_hash());
            assert!(rules.matches_previous_simulation_save(&ini, before));
            assert!(!rules.matches_previous_simulation_save(&ini, before ^ 1));
        }
    }

    #[test]
    fn pre_parasite_settings_saves_match_before_the_parasite_digest() {
        for corridor in [true, false] {
            for kratos in ["", "Kratos=yes\n"] {
                let ini = IniFile::from_str(&format!(
                    "[General]\nPhobos=yes\n{kratos}AStarCorridor={corridor}\n\
                     [CombatDamage]\nDefaultSparkSystem=SPARKS\n\
                     Parasite.DisableParticleSystem=yes\n\
                     [AudioVisual]\nParasite.GrappleAnim=GLOBAL_G\n\
                     [ParticleSystems]\n0=SPARKS\n1=CUSTOM\n[SPARKS]\n[CUSTOM]\n\
                     [Animations]\n0=SQDG\n1=GLOBAL_G\n2=WH_G\n\
                     [Warheads]\n0=W\n[W]\nParasite=yes\nParasite.ParticleSystem=CUSTOM\n\
                     Parasite.DisableParticleSystem=no\nParasite.CullingTarget=units\n\
                     Parasite.GrappleAnim=WH_G\n\
                     Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
                ));
                let rules = RuleSet::from_ini(&ini).unwrap();
                assert!(rules.phobos());
                assert_eq!(rules.kratos(), !kratos.is_empty());
                let warhead = rules.warhead("W").unwrap();
                assert_eq!(warhead.parasite_particle_system(), Some("CUSTOM"));
                assert_eq!(warhead.parasite_disable_particle_system(), Some(false));
                assert_eq!(
                    warhead.parasite_culling_target().bits(),
                    crate::rules::phobos_crit::AffectedTarget::UNIT.bits()
                );
                assert_eq!(warhead.parasite_grapple_anim(), Some(Some("WH_G")));
                let path: Option<&[u8]> = corridor.then_some(b"astar-corridor-v20");
                let before = rules
                    .config_hash_for_save(path, true, true, true, true, true, false, false, false);
                assert_ne!(before, rules.simulation_config_hash());
                assert!(rules.matches_previous_simulation_save(&ini, before));
                assert!(!rules.matches_previous_simulation_save(&ini, before ^ 1));
                let before_old_path = rules.config_hash_for_save(
                    Some(b"astar-corridor-v19"),
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                    false,
                );
                assert_eq!(
                    rules.matches_previous_simulation_save(&ini, before_old_path),
                    corridor
                );
            }
        }
    }

    /// `AffectsNeutral=no` enters its own digest block; a save written before
    /// that block still matches, and the new digest separates the value.
    #[test]
    fn affects_neutral_digest_keeps_previous_saves_matching() {
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\nAStarCorridor=no\n[Warheads]\n0=W\n[W]\nAffectsNeutral=no\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.source_ini_hash = 0;
        let without = IniFile::from_str(
            "[General]\nPhobos=yes\nAStarCorridor=no\n[Warheads]\n0=W\n[W]\nAffectsNeutral=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut default_rules = RuleSet::from_ini(&without).unwrap();
        default_rules.source_ini_hash = 0;
        assert_ne!(
            rules.simulation_config_hash(),
            default_rules.simulation_config_hash()
        );

        let previous = rules.config_hash_for_save_with_affects_neutral(
            None, true, true, true, true, true, false, false, false, false,
        );
        assert_ne!(previous, rules.simulation_config_hash());
        assert!(rules.matches_previous_simulation_save(&ini, previous));
        assert!(!rules.matches_previous_simulation_save(&ini, previous ^ 1));
    }

    #[test]
    fn kratos_mobile_base_normal_joins_digest_and_keeps_old_save_valid() {
        let build = |extra: &str| {
            let ini = IniFile::from_str(&format!(
                "[General]\nKratos=yes\n[VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\n{extra}"
            ));
            (RuleSet::from_ini(&ini).unwrap(), ini)
        };
        let (plain, _) = build("");
        assert!(plain.kratos());
        let path: Option<&[u8]> = plain
            .general
            .astar_corridor
            .then_some(b"astar-corridor-v20");
        assert_eq!(
            plain.config_hash_with_pathfinder(path),
            plain.config_hash_for_save_with_kratos_base_normal(
                path, true, true, true, true, true, false,
            ),
            "a Kratos game without mobile base nodes keeps its previous digest"
        );

        let (unit, unit_ini) = build("BaseNormal=yes\n");
        let old = unit.config_hash_for_save_with_kratos_base_normal(
            path, true, true, true, true, true, false,
        );
        assert_ne!(unit.config_hash_with_pathfinder(path), old);
        assert_ne!(unit.simulation_config_hash(), old);
        assert!(unit.matches_previous_simulation_save(&unit_ini, old));

        let with_global = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nKratos=yes\n[CombatDamage]\nAllowUnitAsBaseNormal=yes\n\
             [VehicleTypes]\n0=TANK\n[TANK]\nStrength=300\nBaseNormal=yes\n",
        ))
        .unwrap();
        let mut with_global = with_global;
        with_global.source_ini_hash = unit.source_ini_hash;
        assert_ne!(
            with_global.simulation_config_hash(),
            unit.simulation_config_hash(),
            "AllowUnitAsBaseNormal changes the digest of the same game"
        );

        let (mut disabled, _) = build("BaseNormal=no\n");
        disabled.source_ini_hash = unit.source_ini_hash;
        assert_ne!(
            disabled.simulation_config_hash(),
            unit.simulation_config_hash(),
            "a type's BaseNormal reaches the digest"
        );

        let phobos_ini = IniFile::from_str(
            "[General]\nKratos=yes\nPhobos=yes\n[VehicleTypes]\n0=TANK\n\
             [TANK]\nStrength=300\nBaseNormal=yes\n",
        );
        let phobos_kratos = RuleSet::from_ini(&phobos_ini).unwrap();
        let old_all_on = phobos_kratos.config_hash_for_save_with_kratos_base_normal(
            path, true, true, true, true, true, false,
        );
        assert_ne!(phobos_kratos.config_hash_with_pathfinder(path), old_all_on);
        assert_ne!(phobos_kratos.simulation_config_hash(), old_all_on);
        assert!(
            phobos_kratos.matches_previous_simulation_save(&phobos_ini, old_all_on),
            "a Phobos+Kratos save from before mobile base nodes stays loadable"
        );

        let corridor_ini = IniFile::from_str(
            "[General]\nKratos=yes\nAStarCorridor=yes\n[VehicleTypes]\n0=TANK\n\
             [TANK]\nStrength=300\nBaseNormal=yes\n",
        );
        let corridor = RuleSet::from_ini(&corridor_ini).unwrap();
        assert!(corridor.general.astar_corridor);
        let old_pathfinder = corridor.config_hash_for_save_with_kratos_base_normal(
            Some(b"astar-corridor-v19"),
            false,
            false,
            false,
            false,
            false,
            false,
        );
        assert!(
            corridor.matches_previous_simulation_save(&corridor_ini, old_pathfinder),
            "the pre-base-normal pathfinder fallback still matches"
        );
    }

    #[test]
    fn phobos_extra_shadow_only_art_key_keeps_simulation_config_hash() {
        let rules_for = |extra_shadow: bool| {
            let art_text = format!(
                "[FIRE]\nStart=0\nRate=1\nScorch=yes\nExtraShadow={}\n",
                if extra_shadow { "yes" } else { "no" }
            );
            let art_ini = IniFile::from_str(&art_text);
            let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
                &IniFile::from_str("[General]\nPhobos=yes\n[Animations]\n0=FIRE\n"),
                &art_ini,
                &[],
            )
            .unwrap();
            let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
            art.bind_anim_frame_count_for_test("FIRE", 2);
            rules.install_art_fixture(art);
            rules
        };
        let yes = rules_for(true);
        let no = rules_for(false);
        assert!(yes.simulation_config_hash() != 0);
        assert_eq!(
            yes.simulation_config_hash(),
            no.simulation_config_hash(),
            "ExtraShadow changes only presentation and stays out of the simulation digest"
        );
    }

    #[test]
    fn phobos_anim_appearance_keys_stay_out_of_the_simulation_config_hash() {
        let hash = |art_extra: &str, audio: &str| {
            let art_ini =
                IniFile::from_str(&format!("[FIRE]\nStart=0\nRate=1\nEnd=10\n{art_extra}"));
            let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
                &IniFile::from_str(&format!(
                    "[General]\nPhobos=yes\n\
                     [Colors]\nGold=40,200,255\nBlue=10,200,255\n\
                     [AudioVisual]\n{audio}\
                     [Animations]\n0=FIRE\n"
                )),
                &art_ini,
                &[],
            )
            .unwrap();
            let mut art = crate::rules::art_data::ArtRegistry::from_ini(&art_ini);
            art.bind_anim_frame_count_for_test("FIRE", 11);
            rules.install_art_fixture(art);
            rules.simulation_config_hash()
        };
        let base = hash("", "");
        assert_ne!(base, 0);
        assert_eq!(
            base,
            hash(
                "AltPalette.ApplyLighting=yes\nAltPalette.UseInvokerFallback=yes\n\
                 TheaterPalette=yes\nTiled.Interval=24\nTiled.AlignToCenter=yes\n\
                 Translucency.Cloaked=75\nTranslucency.Interpolation=linear\n\
                 Translucency.Keyframe0.Percentage=0\nTranslucency.Keyframe0.Value=25\n\
                 Translucency.Keyframe1.Percentage=1\nTranslucency.Keyframe1.Value=75\n",
                "",
            ),
            "Phobos animation appearance ART keys are presentation-only"
        );
        // [AudioVisual] lives in rules INI text, which every existing rules-side
        // key already folds through source_ini_hash; it therefore reaches the
        // multiplayer digest without a dedicated rules part or tag.
        assert_ne!(
            base,
            hash(
                "",
                "AnimRemapDefaultColorScheme=Blue\nAnimRemapUseInvokerFallback=yes\n",
            ),
            "rules-side appearance keys change the digest through source_ini_hash"
        );
    }

    #[test]
    fn kratos_attach_effect_standalone_fields_enter_the_config_hash() {
        let hash = |warhead_extra: &str, object_extra: &str, weapon_extra: &str| {
            let ini = IniFile::from_str(&format!(
                "[General]\nKratos=yes\n\
                 [VehicleTypes]\n0=TANK\n\
                 [TANK]\nStrength=300\nPrimary=GUN\n{object_extra}\
                 [WeaponTypes]\n0=GUN\n\
                 [GUN]\nDamage=10\nRange=5\nROF=20\nWarhead=HE\n{weapon_extra}\
                 [Warheads]\n0=HE\n\
                 [HE]\nVerses=100%\n{warhead_extra}"
            ));
            let mut rules = RuleSet::from_ini(&ini).unwrap();
            rules.source_ini_hash = 0;
            rules.simulation_config_hash()
        };
        let base = hash("", "", "");
        assert_ne!(
            base,
            hash("IgnoreStandShareDamage=yes\n", "", ""),
            "a warhead key that affects Stand damage sharing enters the digest"
        );
        assert_ne!(
            base,
            hash("", "StandTrainCabinLength=1024\n", ""),
            "a type key that affects train Stand spacing enters the digest"
        );
        assert_ne!(
            base,
            hash("", "", "AttachFire.CheckRange=yes\n"),
            "a weapon AttachFire key enters the digest"
        );
    }

    #[test]
    fn phobos_anim_damage_and_attach_fields_enter_the_config_hash() {
        let hash = |art: &str, global: &str| {
            let rules = IniFile::from_str(&format!(
                "[General]\nPhobos=yes\n{global}[Animations]\n0=KRAT\n"
            ));
            let art = IniFile::from_str(&format!("[KRAT]\nRate=450\n{art}"));
            let mut processed = RuleSet::from_ini_with_fixed_art_for_test(&rules, &art).unwrap();
            processed.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
            processed.simulation_config_hash()
        };
        let base = hash("", "");
        assert_eq!(base, hash("AttachedAnimPosition=default\n", ""));
        assert_eq!(
            base,
            hash(
                "Damage.DealtByInvoker=<default>\nDamage.ApplyFirepowerMult=<default>\n",
                ""
            )
        );
        assert_ne!(base, hash("", "AnimDamage.DealtByInvoker=yes\n"));
        assert_ne!(base, hash("", "AnimDamage.ApplyFirepowerMult=yes\n"));
        for art in [
            "AttachedAnimPosition=center\n",
            "AttachedAnimPosition=ground\n",
            "Layer.UseObjectLayer=yes\n",
            "Layer.UseObjectLayer=no\n",
            "Damage.Delay=3\n",
            "Damage.DealtByInvoker=yes\n",
            "Damage.ApplyOncePerLoop=yes\n",
            "Damage.ApplyFirepowerMult=yes\n",
            "Weapon=WZAP\n",
        ] {
            assert_ne!(base, hash(art, ""), "{art}");
        }
    }
}

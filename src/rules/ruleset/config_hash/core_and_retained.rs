//! Core rules header, retained process defaults, and early extension domains.

use std::collections::BTreeMap;
use std::hash::Hash;

use crate::rules::object_type::ObjectCategory;
use crate::util::state_hasher::StateHasher;

use super::super::RuleSet;

impl RuleSet {
    pub(super) fn hash_core_and_retained_rules(&self, hasher: &mut StateHasher) {
        // v34: Country starting-veterancy; optional extensions add domains below.
        b"rules-simulation-config-v34".hash(hasher);
        self.source_ini_hash.hash(hasher);
        // OFF must preserve every old digest. The approved profile belongs
        // to the deterministic Rules identity, not the controller's state.
        if let Some(profile) = self.match_cheat() {
            b"vera-match-cheat-v1".hash(hasher);
            profile.hash(hasher);
        }
        // Phobos' attack script actions read `[AITargetTypes]`; a stock game
        // has neither the section nor the actions, so it adds no tag.
        if self.phobos() && !self.ai_target_types.is_empty() {
            b"phobos-ai-target-types-v1".hash(hasher);
            self.ai_target_types.hash(hasher);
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
                b"phobos-drop-pod-v1".hash(hasher);
                custom.hash(hasher);
            }
        }
        // Eager and authored loads recover the same deck, including wooden rims.
        b"independent-high-bridge-deck-v6".hash(hasher);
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
            b"npatch-side-features-v2".hash(hasher);
            (
                &building_types.side_gate_one,
                &building_types.side_gate_two,
                &building_types.overlay_walls,
                building_types.playable_countries,
            )
                .hash(hasher);
        }
        // A previous scenario's list survives RulesClass's Type reset even
        // when the incoming source text omits AIHateDelays.
        if !self.general.ai_hate_delays.is_empty() {
            b"ai-hate-delays-v1".hash(hasher);
            self.general.ai_hate_delays.hash(hasher);
        }
        // Identical current text can inherit different CombatDamage values.
        b"drain-money-controls-v1".hash(hasher);
        self.general.drain_money_frame_delay.hash(hasher);
        self.general.drain_money_amount.hash(hasher);
        // The separately saved global89EA40 table can differ for identical
        // current INI text after earlier Process passes or a load.
        self.terrain_rules.hash(hasher);
        // Phobos chrono presentation and per-type Teleport settings change
        // animation cadence, chosen anims and delays. The tag exists only for
        // a Phobos game so stock digests stay unchanged.
        if self.phobos() {
            b"phobos-chrono-teleport-v1".hash(hasher);
            self.general
                .phobos_chrono_sparkle_display_delay
                .hash(hasher);
            self.general
                .phobos_chrono_sparkle_building_display_positions
                .hash(hasher);
            self.general.phobos_chrono_sphere_pre_delay.hash(hasher);
            self.general.phobos_chrono_sphere_delay.hash(hasher);
            if self.general.phobos_storage_tiberium_index >= 0 {
                b"phobos-storage-tiberium-index-v1".hash(hasher);
                self.general.phobos_storage_tiberium_index.hash(hasher);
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
                    object.id.to_ascii_uppercase().hash(hasher);
                    object.phobos_warp_out.hash(hasher);
                    object.phobos_warp_in.hash(hasher);
                    object.phobos_chronoshift_warp_out.hash(hasher);
                    object.phobos_chronoshift_warp_in.hash(hasher);
                    object.phobos_warp_away.hash(hasher);
                    object.phobos_chrono_trigger.hash(hasher);
                    object.phobos_chrono_distance_factor.hash(hasher);
                    object.phobos_chrono_minimum_delay.hash(hasher);
                    object.phobos_chrono_range_minimum.hash(hasher);
                    object.phobos_chrono_delay.hash(hasher);
                    object.phobos_chrono_sphere_pre_delay.hash(hasher);
                    object.phobos_chrono_sphere_delay.hash(hasher);
                }
            }
        }
        // ReadAudioVisual669A60/669A99/669FC3 can retain different fixed
        // sound references for identical current INI text after a reset/load.
        b"global-sound-references-v1".hash(hasher);
        self.general.bomb_ticking_sound.hash(hasher);
        self.general.bomb_attach_sound.hash(hasher);
        self.general.psychic_reveal_activate_sound.hash(hasher);
        [
            &self.general.gui_build_sound,
            &self.general.gui_tab_sound,
            &self.general.building_slam,
        ]
        .hash(hasher);
        if self.ra2() {
            self.general.building_drop.hash(hasher);
        }
        b"mind-control-sound-references-v1".hash(hasher);
        (
            &self.mind_control.mind_control_sound,
            &self.mind_control.mind_cleared_sound,
            &self.mind_control.overload_sound,
        )
            .hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.mind_cleared_sound,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        b"infantry-sequence-bank-v1".hash(hasher);
        Self::by_upper_id(self.object_list.iter().filter_map(|object| {
            object
                .infantry_sequence_bank()
                .map(|bank| (&object.id, bank))
        }))
        .hash(hasher);

        b"powerups-v1".hash(hasher);
        self.powerups.hash(hasher);
        // ReadINI71551E..715720 can retain different weights for identical
        // current text. Include the projected bits and process-resident defaults.
        b"threat-coefficients-v1".hash(hasher);
        self.general.threat_coefficient_defaults.hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    object.threat_coefficients(),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        b"attack-cursor-disguise-v1".hash(hasher);
        self.general.attack_cursor_on_disguise.hash(hasher);
        b"allow-shrouded-subterannean-moves-v1".hash(hasher);
        self.general.allow_shrouded_subterannean_moves.hash(hasher);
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
            b"infantry-civilian-v1".hash(hasher);
            civilian_types.hash(hasher);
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
            b"infantry-theft-flags-v1".hash(hasher);
            theft_flags.hash(hasher);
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
            b"ts-webs-v1".hash(hasher);
            webs.hash(hasher);
            web_immune.hash(hasher);
            self.general.webbed_infantry.hash(hasher);
        }
        // OverlayRead5FE8BE / InitTheater5FE620 retain typed history that a
        // flattened Image key cannot recover; saved resource plans matter too.
        self.overlay_registry.hash_configuration(hasher);
        // ObjectTypeRead5F93D5 can retain a different Voc ID for identical
        // current text. Keep concrete type identities distinct in the hash.
        b"object-crush-sounds-v1".hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    &object.crush_sound,
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        // Fixed ART foundation state is not covered by the layered RULES
        // source hash. Include retained declared/list/outline geometry, also
        // when a later rules pass no longer authors the original custom key.
        b"building-foundation-v1".hash(hasher);
        self.object_list
            .iter()
            .filter(|object| object.category == ObjectCategory::Building)
            .map(|object| (object.id.to_ascii_uppercase(), &object.foundation))
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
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
            b"required-houses-explicit-empty-v1".hash(hasher);
            empty_required_houses.hash(hasher);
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
            b"projectile-degenerates-v1".hash(hasher);
            degenerating_projectiles.hash(hasher);
        }
        // Per-pass gates and overlapping writes can retain different tables
        // for identical current sources.
        b"gattling-v1".hash(hasher);
        self.object_list
            .iter()
            .map(|object| {
                (
                    (object.category, object.id.to_ascii_uppercase()),
                    (object.is_gattling, object.gattling_stages),
                )
            })
            .collect::<BTreeMap<_, _>>()
            .hash(hasher);
        b"country-parent-v1".hash(hasher);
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
            .hash(hasher);
        b"country-starting-veterancy-v1".hash(hasher);
        Self::by_upper_id(
            self.countries
                .iter()
                .map(|(id, country)| (id, &country.veteran_types)),
        )
        .hash(hasher);
        // Peers must list the same lobby colours and draw a priority alike.
        // The leading `false` held the retired `unlimited` field and keeps a
        // released game's hash.
        b"skirmish-colors-v1".hash(hasher);
        false.hash(hasher);
        self.skirmish_color_mode.hash(hasher);
        // Which plant a computer house splices is simulation state.
        if self.ares {
            b"ares-country-powerplants-v1".hash(hasher);
            Self::by_upper_id(
                self.countries
                    .iter()
                    .map(|(id, country)| (id, &country.power_plants)),
            )
            .hash(hasher);
        }
        // Which units a country's paradrop sends is simulation state, so the
        // Ares country overrides enter the state hash alongside it.
        if self.ares {
            b"ares-country-paradrop-v1".hash(hasher);
            Self::by_upper_id(
                self.countries
                    .iter()
                    .map(|(id, country)| (id, &country.paradrop)),
            )
            .hash(hasher);
        }
    }
}

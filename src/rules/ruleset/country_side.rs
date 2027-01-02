//! Country (HouseType) and side queries on a `RuleSet`, the Ares side
//! extensions, and the per-type Phobos rule switches.

use crate::rules::native_processing::house_type_index_of_name;
use crate::rules::object_type::{BuildCategory, ObjectCategory, ObjectType};
use crate::rules::warhead_type::WarheadType;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

use super::{
    BuildingTypeSelectAdmission, CountryDifficultyBiases, CountryIdx, CountryRules, RuleSet,
    STOCK_UNKNOWN_INSIGNIA, SideIdx,
};

impl RuleSet {
    /// Native Country veteran-list membership uses the current HouseType,
    /// not ParentCountry, and is independent of Trainable/Naval/spy state.
    /// Starting-rank callers: Infantry517CE7, Unit735604/746827,
    /// Aircraft413F98. With Ares, Building Init_Managers442D1B reaches
    ///100236D0 and its retained VeteranBuildings list with the same gates.
    pub fn country_starts_veteran(&self, country: &str, object: &ObjectType) -> bool {
        self.country_rules(country)
            .is_some_and(|rules| rules.veteran_types.contains(object.category, &object.id))
    }

    pub fn country_multiplay(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.multiplay)
    }

    /// Whether a country/house type has `MultiplayPassive=true`.
    pub fn country_multiplay_passive(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.multiplay_passive)
    }

    /// Phobos `HouseTypeExt::DisguiseBlinkingVisibility`, or `None` when the
    /// country has no override and `[General]` should decide.
    pub fn country_disguise_blinking_visibility(
        &self,
        id: &str,
    ) -> Option<crate::rules::phobos_shields::AffectedHouse> {
        self.country_rules(id)
            .and_then(|country| country.disguise_blinking_visibility)
    }

    /// Ares `File.Flag=` (stock/unknown defaults included). None in a stock
    /// game, where the shell keeps its fixed flag table.
    pub fn country_flag(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)
                .and_then(|country| country.presentation.flag.as_deref())
        } else {
            None
        }
    }

    /// The insignia surface a Country selection draws, as `Game_GetFlagSurface
    /// @ 0x1001DCE0` (Ares patch site `0x4E3562`, 5 bytes) answers it: the
    /// country's own `File.Flag`, or the stock `rani.pcx` branch at `0x4E3567`
    /// when that file is cleared. `None` in a stock game, where each shell
    /// keeps its fixed country table.
    pub fn country_flag_surface(&self, id: &str) -> Option<String> {
        if self.ares {
            self.country_rules(id).map(|country| {
                country
                    .presentation
                    .flag
                    .clone()
                    .unwrap_or_else(|| STOCK_UNKNOWN_INSIGNIA.to_owned())
            })
        } else {
            None
        }
    }

    /// `Game_GetFlagSurface @ 0x1001DCE0` for a HouseType country index. An
    /// index outside the allocated array returns `None`, where the stock
    /// selection chain from `0x4E3579` still decides.
    pub fn country_insignia_pcx(&self, index: u16) -> Option<String> {
        let id = self.country_name(CountryIdx(index))?;
        self.country_flag_surface(id)
    }

    /// Ares `MenuText.Status=` CSF key (stock/unknown defaults included).
    pub fn country_status_key(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)
                .and_then(|country| country.presentation.status.as_deref())
        } else {
            None
        }
    }

    /// Ares `File.Taunt=` pattern; `~~` or the stock `%02i` receives the
    /// taunt number elsewhere. None in a stock game.
    pub fn country_taunt_pattern(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)
                .and_then(|country| country.presentation.taunt.as_deref())
        } else {
            None
        }
    }

    /// `File.Taunt=` for a HouseType country index (the taunt byte's field).
    pub fn country_taunt_pattern_by_index(&self, index: u16) -> Option<&str> {
        let id = self.country_name(CountryIdx(index))?;
        self.country_taunt_pattern(id)
    }

    /// Ares `ListIndex=`; negative hides the country. A stock game returns
    /// the common 100, preserving registry order.
    pub fn country_list_index(&self, id: &str) -> i32 {
        if self.ares {
            self.country_rules(id)
                .map_or(100, |country| country.presentation.list_index)
        } else {
            100
        }
    }

    /// Ares `RandomSelectionWeight=`, default 1.
    pub fn country_random_weight(&self, id: &str) -> i32 {
        if self.ares {
            self.country_rules(id)
                .map_or(1, |country| country.presentation.random_weight)
        } else {
            1
        }
    }

    /// Ares `AIRandomSelectionWeight=` once set, else the human weight
    /// (`0x1001CA11..0x1001CA1A`).
    pub fn country_ai_random_weight(&self, id: &str) -> i32 {
        if self.ares {
            self.country_rules(id)
                .map_or(1, |country| country.presentation.ai_weight())
        } else {
            self.country_random_weight(id)
        }
    }

    /// Ares `HouseTypeExt::GetPowerplants @ 0x1001BD20`, as BuildingType
    /// indices: country `id`'s `AI.PowerPlants=` (`+0x130`) while it is
    /// non-empty, else by the country's side (`HouseType+0xBC`): 0
    /// `[GDIPowerPlant]`, 1 `[NodRegularPower, NodAdvancedPower]`
    /// (`0x1001BD6C..0x1001BD8C`), 2 `[ThirdPowerPlant]`, each without its
    /// unset slots, and any other side none.
    pub fn ares_power_plants(&self, id: &str, side: i32) -> Vec<i32> {
        let index = |name: &Option<String>| {
            name.as_deref()
                .and_then(|name| self.building_type_index(name))
        };
        let country = self
            .country_rules(id)
            .map_or(&[][..], |country| country.power_plants.as_slice());
        if !country.is_empty() {
            return country
                .iter()
                .filter_map(|name| self.building_type_index(name))
                .collect();
        }
        let plants = &self.general.building_types;
        let slots = match side {
            0 => [&plants.gdi_power_plant, &None],
            1 => [&plants.nod_regular_power, &plants.nod_advanced_power],
            2 => [&plants.third_power_plant, &None],
            _ => [&None, &None],
        };
        slots.into_iter().filter_map(index).collect()
    }

    /// `HouseTypeExt::GetParadropContent @ 0x1001BC20` for a country: its own
    /// `ParaDrop.Types`/`.Num` while the type list is non-empty, else `None`,
    /// which defers to the side layer (also the answer in a stock game).
    pub fn country_paradrop_lists(&self, id: &str) -> Option<(&[String], &[i32])> {
        if self.ares {
            self.country_rules(id)?.paradrop.lists()
        } else {
            None
        }
    }

    /// Ares `[Country] ParaDrop.Aircraft=` (`HouseTypeExt +0x154`), which
    /// `GetParadropPlane @ 0x1001BCB0` prefers over the side's plane. A
    /// never-set or `none` index is `-1` there, so this answers `None` and the
    /// caller keeps the side layer.
    pub fn country_paradrop_aircraft(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)?.paradrop.aircraft.as_deref()
        } else {
            None
        }
    }

    /// Ares `[Country] Parachute.Anim=` (`HouseTypeExt +0x158`), which
    /// `GetParachuteAnim @ 0x1001BBC0` prefers over the side's canopy and the
    /// rules default. The canopy hook reaches it only when the type names no
    /// parachute of its own.
    pub fn country_parachute_anim(&self, id: &str) -> Option<&str> {
        if self.ares {
            self.country_rules(id)?.paradrop.parachute_anim.as_deref()
        } else {
            None
        }
    }

    /// Ares `File.ObserverBackground=` (PCX or SHP), when retained.
    pub fn country_observer_background(&self, id: &str) -> Option<&str> {
        self.country_rules(id)?
            .presentation
            .observer_background
            .as_deref()
    }

    /// Ares `File.ObserverFlag=` (PCX or SHP), when retained.
    pub fn country_observer_flag(&self, id: &str) -> Option<&str> {
        self.country_rules(id)?
            .presentation
            .observer_flag
            .as_deref()
    }

    /// Ares `File.ObserverFlagAltPalette=`.
    pub fn country_observer_flag_alt_palette(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.presentation.observer_flag_alt_palette)
    }

    /// Ares capture1004524F..10045275 reads CountryExt+1BC when present,
    /// otherwise the live HouseType+1A6 MultiplayPassive byte.
    pub fn country_can_be_driven(&self, id: &str) -> bool {
        self.country_rules(id).is_some_and(|country| {
            country
                .veteran_types
                .can_be_driven_override()
                .unwrap_or(country.multiplay_passive)
        })
    }

    /// Ares `HouseClass_Update_DamageDelay @ 100247A0`: CountryExt+1BA
    /// `Degrades=` when set; `None` leaves the HouseType's
    /// `!MultiplayPassive` default to the caller.
    pub fn country_degrades(&self, id: &str) -> Option<bool> {
        self.country_rules(id)
            .and_then(|country| country.veteran_types.degrades_override())
    }

    /// CountryExt+1C0 `StartInMultiplayer.Types=` of the country itself
    /// (MPGameMode_SpawnStartingUnits_Types 1001F220 reads House+34's ext);
    /// `None` when unset.
    pub fn country_start_in_multiplayer_types(
        &self,
        id: &str,
    ) -> Option<&[crate::rules::superweapon_type::TechnoTypeReference]> {
        self.country_rules(id)
            .and_then(|country| country.veteran_types.start_in_multiplayer_types())
    }

    /// The country's `StartInMultiplayer.WithConst=` (CountryExt+1D0), which
    /// MPGameMode_SpawnBaseUnit_BuildConst (1001F0B0) tests.
    pub fn country_start_in_multiplayer_with_const(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.veteran_types.start_in_multiplayer_with_const())
    }

    /// Victim CountryExt+1D1 gate in Ares bounty payout10043279..10043289.
    pub fn country_gives_bounty(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_some_and(|country| country.veteran_types.gives_bounty())
    }

    /// HouseType511850 scalar fields used by SetDifficulty4F6EC0. Unknown
    /// countries retain its constructor's neutral doubles. Category cost,
    /// speed and armor getters use their own independent fields.
    pub fn country_difficulty_biases(&self, id: &str) -> CountryDifficultyBiases {
        self.country_rules(id)
            .map_or_else(CountryDifficultyBiases::default, |country| {
                let bits = |value: f64| NativeF64Bits::from_bits(value.to_bits());
                CountryDifficultyBiases {
                    firepower: bits(country.firepower),
                    ground_speed: bits(country.ground_speed),
                    air_speed: bits(country.air_speed),
                    armor: bits(country.armor),
                    rof: bits(country.rof),
                    cost: bits(country.cost),
                    build_time: bits(country.build_time),
                }
            })
    }

    /// Whether a country/house type may claim nearby map walls. Native default is true.
    pub fn country_wall_owner(&self, id: &str) -> bool {
        self.country_rules(id)
            .is_none_or(|country| country.wall_owner)
    }

    /// HouseType+148 income float; an unknown country has the neutral default.
    pub fn country_income_mult(&self, id: &str) -> NativeF32Bits {
        self.country_rules(id)
            .map_or(NativeF32Bits::ONE, |country| country.income_mult)
    }

    /// A country's `Cost*Mult=` floats (`HouseType+0x114..+0x124`), the
    /// constructor's 1.0 for an unknown country.
    pub fn country_cost_mults(&self, id: &str) -> [NativeF32Bits; 5] {
        self.country_rules(id)
            .map_or([NativeF32Bits::ONE; 5], |country| country.cost_mults)
    }

    /// A country's `Speed*Mult=` floats (`HouseType+0x128..+0x130`), the
    /// constructor's 1.0 for an unknown country.
    pub fn country_speed_mults(&self, id: &str) -> [NativeF32Bits; 3] {
        self.country_rules(id)
            .map_or([NativeF32Bits::ONE; 3], |country| country.speed_mults)
    }

    /// Per-category armor multipliers for country `id`:
    /// `[infantry, vehicle, aircraft, combat_building, other_building]`.
    /// Defaults to `[1.0; 5]` for an unknown country.
    pub fn country_armor_mults(&self, id: &str) -> [f32; 5] {
        self.country_rules(id).map_or([1.0; 5], |country| {
            [
                country.armor_infantry_mult,
                country.armor_units_mult,
                country.armor_aircraft_mult,
                country.armor_defenses_mult,
                country.armor_buildings_mult,
            ]
        })
    }

    /// Slot index into [`Self::country_armor_mults`] for `object`.
    #[inline]
    pub const fn country_armor_mult_slot(object: &ObjectType) -> usize {
        match object.category {
            ObjectCategory::Infantry => 0,
            ObjectCategory::Vehicle => 1,
            ObjectCategory::Aircraft => 2,
            ObjectCategory::Building if matches!(object.build_cat, Some(BuildCategory::Combat)) => {
                3
            }
            ObjectCategory::Building => 4,
        }
    }

    /// `HouseClass::GetArmorMultForType @ 0x0050BD30` for a house of country
    /// `id`: its per-category float for `object` (a `BuildCat=Combat`
    /// building takes `ArmorDefensesMult=`), 1.0 for an unknown country.
    pub fn country_armor_mult_for_type(&self, id: &str, object: &ObjectType) -> f32 {
        self.country_armor_mults(id)[Self::country_armor_mult_slot(object)]
    }

    /// `HouseClass @ 0x0050C0A0` for a house of country `id`: its
    /// `BuildTime*Mult=` for `object`'s class (a `BuildCat=Combat` building
    /// takes the defenses one), 1.0 for an unknown country.
    pub fn country_build_time_mult_for_type(&self, id: &str, object: &ObjectType) -> NativeF32Bits {
        let Some(country) = self.country_rules(id) else {
            return NativeF32Bits::ONE;
        };
        country.build_time_mults[object.factor_slot()]
    }

    /// Native Country+98 as retained by511850. An unread registered Country
    /// has an empty parent; a missing key in a reached section defaults to its ID.
    pub fn country_parent_name(&self, country: &str) -> Option<&str> {
        self.country_rules(country)
            .map(|fields| fields.parent_country.as_str())
    }

    /// Owner-side bit used by FirstOwnable505316, FirstBuildable5051E9,
    /// Recalc5054E2 and the AI economy/defense choosers. Reuse the native
    /// alias-before-ID5117D0 scan: <random> is -2/bit30, unknown is -1/bit31.
    /// RequiredHouses/ForbiddenHouses instead use the actual Country index.
    pub fn country_owner_mask(&self, country: &str) -> u32 {
        let parent = self.country_parent_name(country).unwrap_or(country);
        let index = house_type_index_of_name(parent, self.country_lookup_members());
        1u32.wrapping_shl(index as u32)
    }

    /// The token/OR tail of INI ReadOwners4750D0 through48DEB0. Only -1
    /// is rejected; <random> (-2) contributes bit30. Trigger's <none> ->0
    /// override does not apply. The production list reader owns capacity
    /// and tokenization; the retained Country registry owns name lookup.
    /// Native controls: tools/rules_oracle/session_country_starting_ownership.json
    /// and tools/rules_oracle/session_country_parent.json.
    pub fn house_type_mask(&self, tokens: &[String]) -> u32 {
        crate::rules::native_processing::house_type_mask_from_indices(
            tokens
                .iter()
                .map(|token| house_type_index_of_name(token, self.country_lookup_members())),
        )
    }

    /// Resolve a country name to its stable `[Countries]` registration index.
    pub fn country_index(&self, id: &str) -> Option<CountryIdx> {
        crate::util::native_string::with_ascii_uppercase(id, |key| {
            self.country_indices.get(key).copied()
        })
    }

    /// Installed Ares1001BA90 shared Find: first stored-ID match, sentinel
    /// rejection and no alias/ParentCountry expansion. Callers own self fallback.
    /// Native controls: rules_oracle/ares_country_veterancy.json parent_find.
    pub fn ares_find_country(&self, token: &str) -> Option<CountryIdx> {
        crate::rules::native_processing::ares_country_index_of_name(
            token,
            self.country_ids.iter().map(String::as_str),
        )
    }

    /// HouseRead500A05 calls ReadHouseType475540: an absent Country maps
    /// caller-1 to entry0; known tokens use the shared alias-before-ID5117D0
    /// lookup. Unknown nonempty tokens need the native factory branch and
    /// return None here, never an invented entry0 binding.
    pub fn scenario_country_name(&self, country: Option<&str>) -> Option<&str> {
        let index = match country {
            Some(name) => self.country_index_of_name(name)?,
            None => CountryIdx(0),
        };
        self.country_key(index)
    }

    /// `HouseTypeClass__FindIndexOfName @ 0x005117D0` as a registered Country.
    /// The source-order scan checks each HouseType's `Name=` alias (`+0x64`)
    /// before its registry ID (`+0x24`), ignoring case. The shared owner
    /// retains `<random>`=-2 and unknown=-1; this typed projection returns
    /// only registered Country identities.
    ///
    /// VERA-only: the answer comes from `country_name_indices`, which holds
    /// the first Country of the scan for every alias and identity, so a
    /// lookup compares no names. A debug build under the live-read check runs
    /// the scan beside it.
    pub fn country_index_of_name(&self, name: &str) -> Option<CountryIdx> {
        // The shared owner answers `<random>` with -2 before its scan.
        let found = (!name.eq_ignore_ascii_case("<random>"))
            .then(|| {
                crate::util::native_string::with_ascii_uppercase(name, |key| {
                    self.country_name_indices.get(key).copied()
                })
            })
            .flatten();
        debug_assert!(
            !crate::util::debug_checks::live_read_check_enabled()
                || found.map_or(-1, |index| i32::from(index.0)).max(-1)
                    == house_type_index_of_name(name, self.country_lookup_members()).max(-1),
            "the Country name index answers {found:?} for {name:?}, unlike the scan"
        );
        found
    }

    /// Cooperative5C34F0/5C35F0 draw over the complete retained HouseType
    /// registry, then49D9F0 matches ID/Name. Passive and non-playable entries
    /// remain rejection candidates and therefore affect Scenario RNG order.
    pub fn cooperative_country_candidates(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.country_lookup_members()
    }

    fn country_lookup_members(&self) -> impl Iterator<Item = (&str, Option<&str>)> {
        self.country_ids.iter().map(|id| {
            (
                id.as_str(),
                self.countries
                    .get(id)
                    .and_then(|country| country.name.as_deref()),
            )
        })
    }

    /// House ctor4F5E5A copies Country+C0 to its current color. A registered
    /// Country whose entire section was absent retains the ctor's0.
    pub fn country_color_scheme(&self, country: &str) -> i32 {
        self.country_rules(country)
            .map_or(0, |fields| fields.color_scheme)
    }

    /// Resolve a trigger owner token to the canonical HouseType registration.
    ///
    /// gamemd-derived: `TriggerTypeClass::Read` resolves token 1 through
    /// `HouseTypeClass__FindIndexOfName @ 0x005117D0`
    /// ([`Self::country_index_of_name`]). Before that scan,
    /// ReadINI727292..7272AA compares literal817474 (`<none>`) and selects
    /// Country zero. This is a TriggerType caller rule, not lookup behavior.
    /// Original caller controls: tools/input_oracle/campaign_start.py
    /// --houses, side_controls.trigger_type_reader_rows (+meta).
    pub fn trigger_house_type_index(&self, owner: &str) -> Option<CountryIdx> {
        if owner.eq_ignore_ascii_case("<none>") {
            return self.country_name(CountryIdx(0)).map(|_| CountryIdx(0));
        }
        self.country_index_of_name(owner)
    }

    /// Resolve a country index back to its source spelling.
    pub fn country_name(&self, index: CountryIdx) -> Option<&str> {
        let key = self.country_key(index)?;
        Some(key.split_once('\0').map_or(key, |(name, _)| name))
    }

    /// The country identity a house retains, including the slot when two
    /// countries have the same stored name. Map names cannot contain NUL.
    pub fn country_key(&self, index: CountryIdx) -> Option<&str> {
        self.country_ids.get(index.0 as usize).map(String::as_str)
    }

    /// Resolve a side name to its stable `[Sides]` registration index.
    pub fn side_index(&self, id: &str) -> Option<SideIdx> {
        crate::util::native_string::with_ascii_uppercase(id, |key| {
            self.side_indices.get(key).copied()
        })
    }

    /// Commander personalities from `[AIPersonalities]`. Empty for retail data.
    pub fn personalities(&self) -> &crate::rules::personality::PersonalityCatalog {
        &self.personalities
    }

    /// VERA AI's built-in values ([docs/en/vera-ai.md]).
    pub fn vera_ai(&self) -> &crate::rules::vera_ai::VeraAiRules {
        &self.vera_ai
    }

    /// The AI values a house that plays `profile` reads.
    pub fn ai_rules(
        &self,
        profile: crate::rules::vera_ai::AiProfile,
    ) -> crate::rules::vera_ai::AiRules<'_> {
        crate::rules::vera_ai::AiRules::new(self, profile)
    }

    /// `[CommanderFeedback]`: whether the talking-head layer runs at all, and
    /// how easily a house is considered to be in trouble.
    pub fn commander_feedback(&self) -> crate::rules::personality::CommanderFeedbackRules {
        self.commander_feedback.clone()
    }

    /// `[EndGameScreens]`: the per-country score-page themes and backgrounds.
    /// Empty for retail data, which is what keeps the retail page untouched.
    pub fn end_game_screens(&self) -> &crate::rules::end_game::EndGameCatalog {
        &self.end_game_screens
    }

    /// Phobos `WarheadTypeExt::AllowDamageOnSelf.Get([General] ...)`: the
    /// warhead's own nullable value, then the global, defaulting to false.
    /// The whole answer is off when the Phobos switch is off, including a
    /// `[General] Phobos=no` game whose sections still carry the keys.
    pub fn allow_damage_on_self_for(&self, warhead: &WarheadType) -> bool {
        self.phobos()
            && warhead
                .allow_damage_on_self()
                .unwrap_or(self.general.allow_damage_on_self)
    }

    /// Phobos `WarheadTypeExt::DecloakDamagedTargets.Get([General] ...)`: the
    /// warhead's own nullable value, then the global, defaulting to true.
    /// This is the effective key value; the native uncloak slot applies it
    /// only while the Phobos switch is on and keeps the retail unconditional
    /// call otherwise. The shield path applies it under the same switch.
    pub fn decloak_damaged_targets_for(&self, warhead: &WarheadType) -> bool {
        warhead
            .decloak_damaged_targets()
            .unwrap_or(self.general.decloak_damaged_targets)
    }

    /// Phobos `WarheadTypeExt::ShakeIsLocal.Get([General] ...)`: the warhead's
    /// own nullable value, then the global, defaulting to false. While the
    /// Phobos switch is off, the hook does not run and the retail shake path
    /// always plays.
    pub fn shake_is_local_for(&self, warhead: &WarheadType) -> bool {
        self.phobos()
            && warhead
                .shake_is_local()
                .unwrap_or(self.general.shake_is_local)
    }

    /// Phobos `WarheadTypeExt::Debris.Conventional.Get([General] ...)`: the
    /// warhead's own nullable value, then the global, defaulting to false.
    /// Only the Phobos debris hook consults it, so the answer is false when
    /// the Phobos switch is off.
    pub fn debris_conventional_for(&self, warhead: &WarheadType) -> bool {
        self.phobos()
            && warhead
                .debris_conventional()
                .unwrap_or(self.general.debris_conventional)
    }

    /// Phobos `WarheadTypeExt::Parasite.CullingTarget`: victim classes that
    /// take the parasite's instant-kill culling arm. The default is
    /// `AffectedTarget::Infantry`, matching the stock `WhatAmI() == 0xF`
    /// check; with the Phobos switch off the authored key is ignored.
    pub fn parasite_culling_target_for(
        &self,
        warhead: &WarheadType,
    ) -> crate::rules::phobos_crit::AffectedTarget {
        if self.phobos() {
            warhead.parasite_culling_target()
        } else {
            crate::rules::phobos_crit::AffectedTarget::INFANTRY
        }
    }

    /// Phobos `Parasite.DisableParticleSystem`: the warhead's nullable value,
    /// then `[CombatDamage]`, defaulting to false. The whole feature is off
    /// while the Phobos switch is off.
    pub fn parasite_disable_particle_system_for(&self, warhead: &WarheadType) -> bool {
        self.phobos()
            && warhead
                .parasite_disable_particle_system()
                .unwrap_or(self.combat_damage.parasite_disable_particle_system)
    }

    /// Phobos `Parasite.ParticleSystem`: the warhead's registered system,
    /// then `[CombatDamage] DefaultSparkSystem`. With the Phobos switch off
    /// the stock default remains.
    pub fn parasite_particle_system_for<'a>(&'a self, warhead: &'a WarheadType) -> Option<&'a str> {
        if self.phobos()
            && let Some(name) = warhead.parasite_particle_system()
        {
            return Some(name);
        }
        self.combat_damage.default_spark_system.as_deref()
    }

    /// Phobos `Parasite.GrappleAnim`: the warhead's nullable animation, then
    /// `[AudioVisual] Parasite.GrappleAnim`, then the stock `SQDG`. An authored
    /// `none` suppresses the animation; an unregistered name is skipped as
    /// `AnimTypeClass::FindIndex` returns -1. With the Phobos switch off only
    /// the stock `SQDG` is consulted.
    pub fn parasite_grapple_anim_for<'a>(&'a self, warhead: &'a WarheadType) -> Option<&'a str> {
        let default = || {
            self.has_anim_type(crate::rules::effect_asset_catalog::SQUID_GRAPPLE_ANIM)
                .then_some(crate::rules::effect_asset_catalog::SQUID_GRAPPLE_ANIM)
        };
        let chosen = if !self.phobos() {
            default()
        } else {
            match warhead.parasite_grapple_anim() {
                Some(anim) => anim,
                None => match self.general.parasite_grapple_anim.as_ref() {
                    Some(anim) => anim.as_deref(),
                    None => default(),
                },
            }
        };
        chosen.filter(|name| self.has_anim_type(name))
    }

    /// Phobos `InfantryAutoDeploy`, resolved the way `InfantryClass::
    /// Approach_Target`'s hook resolves it: the TechnoType's own value, then
    /// `[General]`, defaulting to `false` (the retail YR behaviour). `true`
    /// re-enables the deploy arm at original `0x00522434`. The whole feature
    /// stays off while the Phobos switch is off.
    pub fn infantry_auto_deploy_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty.category == crate::rules::object_type::ObjectCategory::Infantry
            && ty
                .infantry_auto_deploy()
                .unwrap_or(self.general.infantry_auto_deploy)
    }

    /// Phobos `Ammo.AddOnDeploy`: a Vehicle type's signed rounds on a completed
    /// simple-deploy deploy or undeploy, effective only while the Phobos switch
    /// is on. Other TechnoTypes have no UnitTypeExt and answer 0.
    pub fn ammo_add_on_deploy_for(&self, ty: &ObjectType) -> i32 {
        if self.phobos() && ty.category == crate::rules::object_type::ObjectCategory::Vehicle {
            ty.ammo_add_on_deploy
        } else {
            0
        }
    }

    /// Phobos `FootExt::CannotMove` treats a VehicleType whose `Speed` is zero
    /// as permanently stationary (`src/Ext/Foot/Body.cpp`). The game reads
    /// `TechnoTypeClass+0x678`; the movement hooks are
    /// `UnitClass_AssignDestination_DisallowMoving @ 0x00741AA7` and
    /// `UnitClass_RotationAI_DisallowMoving @ 0x00736B60`. The Phobos switch
    /// gates the behaviour, but this keyless feature has no own key.
    pub fn fixed_vehicle_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty.category == crate::rules::object_type::ObjectCategory::Vehicle
            && ty.speed == 0
    }

    /// Phobos `NoTurret.TrackTarget`: the VehicleType's nullable override, then
    /// `[General]`, effective only while the Phobos switch is on. The two
    /// consumers are `UnitClass_GetFireError @ 0x007410BB` and
    /// `UnitClass_UpdateFiring_OmniFireTurnToTarget @ 0x00736E6E`.
    pub fn no_turret_track_target_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty.category == crate::rules::object_type::ObjectCategory::Vehicle
            && ty
                .no_turret_track_target
                .unwrap_or(self.general.no_turret_track_target)
    }

    /// Phobos `ApproachTarget.PursuitTarget`: the type's value, effective
    /// only while the Phobos switch is on.
    pub fn approach_target_pursuit_for(&self, ty: &ObjectType) -> bool {
        self.phobos() && ty.approach_target_pursuit_target()
    }

    /// Phobos `ApproachTarget.StopWhenInRange`: the type's nullable, then
    /// `[General]`, effective only while the Phobos switch is on.
    pub fn approach_target_stop_when_in_range_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty
                .approach_target_stop_when_in_range()
                .unwrap_or(self.general.approach_target_stop_when_in_range)
    }

    /// Phobos `ProneSpeed`, resolved the way the hook at original `0x00521D94`
    /// resolves it: the InfantryType's own value, then the global that the
    /// type's `Crawls=` selects. `None` while the Phobos switch is off, so a
    /// game without any key keeps the retail integer arms.
    pub fn prone_speed_for(&self, ty: &ObjectType) -> Option<f64> {
        self.phobos().then(|| {
            ty.prone_speed().unwrap_or(if ty.crawls {
                self.general.prone_speed_crawls
            } else {
                self.general.prone_speed_no_crawls
            })
        })
    }

    /// Phobos `SecondaryFireSequenceLandOnly`, resolved the way
    /// `InfantryClass_DoAction_Water` (`0x51D7E0`) resolves it: the infantry
    /// image's ART value, then `[General]`, defaulting to true. `true` sends a
    /// swimming man's `SecondaryFire`/`SecondaryProne` request to `WetAttack`;
    /// `false` keeps the retail YR behaviour of playing the land sequence
    /// above water. The whole feature stays off while Phobos is off.
    pub fn secondary_fire_sequence_land_only_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty.category == crate::rules::object_type::ObjectCategory::Infantry
            && ty
                .secondary_fire_sequence_land_only()
                .unwrap_or(self.general.secondary_fire_sequence_land_only)
    }

    /// Phobos `OnlyUseLandSequences`, resolved like the water hook at
    /// `0x0051D7E0`: the infantry image's ART value, then `[General]`,
    /// defaulting to false. While true every water remap keeps its land
    /// sequence.
    pub fn only_use_land_sequences_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty.category == crate::rules::object_type::ObjectCategory::Infantry
            && ty
                .only_use_land_sequences()
                .unwrap_or(self.general.only_use_land_sequences)
    }

    /// Phobos `NotHuman.RandomDeathSequence`: the infantry type's nullable
    /// value, then `[General]`, default false. Only `NotHuman=yes` deaths
    /// consume it.
    pub fn not_human_random_death_sequence_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty.category == crate::rules::object_type::ObjectCategory::Infantry
            && ty
                .not_human_random_death_sequence()
                .unwrap_or(self.general.not_human_random_death_sequence)
    }

    /// Phobos `[General] AmphibiousEnter` fallback with the VehicleType's
    /// nullable override.
    pub fn amphibious_enter_for(&self, ty: &ObjectType) -> bool {
        self.phobos() && ty.amphibious_enter().unwrap_or(self.general.amphibious_enter)
    }

    /// Phobos `[General] AmphibiousUnload` fallback with the VehicleType's
    /// nullable override.
    pub fn amphibious_unload_for(&self, ty: &ObjectType) -> bool {
        self.phobos() && ty.amphibious_unload().unwrap_or(self.general.amphibious_unload)
    }

    /// Phobos `HoverDrownable` with `[General]` default true.
    pub fn hover_drownable_for(&self, ty: &ObjectType) -> bool {
        self.phobos() && ty.hover_drownable().unwrap_or(self.general.hover_drownable)
    }

    /// Phobos jumpjet tilt switch: per-type nullable value, then
    /// `[AudioVisual]`, default false.
    pub fn jumpjet_tilt_for(&self, ty: &ObjectType) -> bool {
        self.phobos() && ty.jumpjet_tilt().unwrap_or(self.general.jumpjet_tilt)
    }

    pub fn jumpjet_tilt_forward_accel_factor_for(&self, ty: &ObjectType) -> f64 {
        ty.jumpjet_tilt_forward_accel_factor()
            .unwrap_or(self.general.jumpjet_tilt_forward_accel_factor)
    }

    pub fn jumpjet_tilt_forward_speed_factor_for(&self, ty: &ObjectType) -> f64 {
        ty.jumpjet_tilt_forward_speed_factor()
            .unwrap_or(self.general.jumpjet_tilt_forward_speed_factor)
    }

    pub fn jumpjet_tilt_sideways_rotation_factor_for(&self, ty: &ObjectType) -> f64 {
        ty.jumpjet_tilt_sideways_rotation_factor()
            .unwrap_or(self.general.jumpjet_tilt_sideways_rotation_factor)
    }

    pub fn jumpjet_tilt_sideways_speed_factor_for(&self, ty: &ObjectType) -> f64 {
        ty.jumpjet_tilt_sideways_speed_factor()
            .unwrap_or(self.general.jumpjet_tilt_sideways_speed_factor)
    }

    pub fn default_mirage_disguises_for<'a>(&'a self, ty: &'a ObjectType) -> &'a [String] {
        if !self.phobos() {
            return self.general.default_mirage_disguises.as_slice();
        }
        ty.default_mirage_disguises()
            .unwrap_or(self.general.default_mirage_disguises.as_slice())
    }

    /// Registered Vehicle targets of Phobos `Image.Condition*` and
    /// `WaterImage.Condition*` on `object`, deduplicated by type id. These
    /// are the model types presentation can draw for a damaged or
    /// water-damaged unit, so asset coverage must preload them even when no
    /// live object has that type.
    pub fn phobos_condition_image_objects<'a>(
        &'a self,
        object: &'a ObjectType,
    ) -> Vec<&'a ObjectType> {
        if !self.phobos() {
            return Vec::new();
        }
        let mut result = Vec::new();
        for name in [
            object.image_condition_yellow(),
            object.image_condition_red(),
            object.water_image_condition_yellow(),
            object.water_image_condition_red(),
        ]
        .into_iter()
        .flatten()
        {
            let Some(target) =
                self.object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, name)
            else {
                continue;
            };
            if !result
                .iter()
                .any(|known: &&ObjectType| known.id.eq_ignore_ascii_case(&target.id))
            {
                result.push(target);
            }
        }
        result
    }

    /// Phobos `MindControl.IgnoreSize`: the type's own nullable, then
    /// `[General]`, constructor default true; stock node counting when Phobos
    /// is off.
    pub fn mind_control_ignore_size_for(&self, ty: &ObjectType) -> bool {
        if self.phobos() {
            ty.mind_control_ignore_size
                .unwrap_or(self.mind_control.mind_control_ignore_size)
        } else {
            true
        }
    }

    /// Phobos `MultiMindControl.ReleaseVictim`: the type's own nullable, then
    /// `[General]`, constructor default false; off when Phobos is off.
    pub fn multi_mind_control_release_victim_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty
                .multi_mind_control_release_victim
                .unwrap_or(self.mind_control.multi_mind_control_release_victim)
    }

    /// Phobos `FootExt::UpdateTypeData`: the old type's
    /// `Convert.ResetMindControl=` (nullable), then `[General]` (false).
    pub fn convert_reset_mind_control_for(&self, ty: &ObjectType) -> bool {
        self.phobos()
            && ty
                .convert_reset_mind_control
                .unwrap_or(self.mind_control.convert_reset_mind_control)
    }

    /// Phobos `Overload.Count=`: the type's nullable list, then
    /// `[CombatDamage] OverloadCount=`.
    pub fn overload_count_for<'a>(&'a self, ty: &'a ObjectType) -> &'a [i32] {
        if self.phobos()
            && let Some(count) = &ty.overload_count
        {
            return count;
        }
        &self.mind_control.overload_count
    }

    /// Phobos `Overload.Damage=`: the type's nullable list, then
    /// `[CombatDamage] OverloadDamage=`.
    pub fn overload_damage_for<'a>(&'a self, ty: &'a ObjectType) -> &'a [i32] {
        if self.phobos()
            && let Some(damage) = &ty.overload_damage
        {
            return damage;
        }
        &self.mind_control.overload_damage
    }

    /// Phobos `Overload.Frames=`: the type's nullable list, then
    /// `[CombatDamage] OverloadFrames=`.
    pub fn overload_frames_for<'a>(&'a self, ty: &'a ObjectType) -> &'a [i32] {
        if self.phobos()
            && let Some(frames) = &ty.overload_frames
        {
            return frames;
        }
        &self.mind_control.overload_frames
    }

    /// Phobos `Overload.DeathSound=`: the type's nullable sound index, then
    /// `[AudioVisual] MasterMindOverloadDeathSound=`. An explicit `none`
    /// silences the cue.
    pub fn overload_death_sound_for<'a>(&'a self, ty: &'a ObjectType) -> Option<&'a str> {
        if self.phobos()
            && let Some(cue) = &ty.overload_death_sound
        {
            return cue.as_deref();
        }
        self.mind_control.overload_sound.as_deref()
    }

    /// Phobos `Overload.ParticleSys=`: the type's nullable particle-system
    /// name, then `[CombatDamage] DefaultSparkSystem=`.
    pub fn overload_particle_system_for<'a>(&'a self, ty: &'a ObjectType) -> Option<&'a str> {
        if self.phobos()
            && let Some(name) = &ty.overload_particle_sys
            && self.ps_type_id_by_name(name).is_some()
        {
            return Some(name);
        }
        self.combat_damage.default_spark_system.as_deref()
    }

    /// Phobos `Overload.ParticleSysCount=`: the type's nullable count, then
    /// `[CombatDamage] Overload.ParticleSysCount=` (constructor 5). Stock
    /// builds always spawn five spark systems.
    pub fn overload_particle_system_count_for(&self, ty: &ObjectType) -> i32 {
        if !self.phobos() {
            return 5;
        }
        if let Some(count) = ty.overload_particle_sys_count {
            return count;
        }
        self.mind_control.overload_particle_system_count
    }

    /// Phobos `MindControlLink.VisibleToHouse`: the type's own nullable, then
    /// `[General]`, constructor default All.
    pub fn mind_control_link_visible_to_house_for(
        &self,
        ty: &ObjectType,
    ) -> crate::rules::phobos_shields::AffectedHouse {
        if self.phobos() {
            ty.mind_control_link_visible_to_house
                .unwrap_or(self.mind_control.mind_control_link_visible_to_house)
        } else {
            crate::rules::phobos_shields::AffectedHouse::ALL
        }
    }

    /// Type-select ID-match admission for a structure type.
    ///
    /// The native ID match (`0x00732C30`) admits a building when its
    /// `CanBeSelectedNow` virtual (`0x00459C00`) answers true or when its type
    /// has `UndeploysInto=` (`0x00732C61..0x00732C83`). CanBeSelectedNow first
    /// asks the type test `0x00465D40`; Ares `MassSelectable=` (`0x00459C03`)
    /// overrides that answer, and Phobos `BuildingTypeSelectable` makes it true
    /// during the ID match while Ares and Phobos run. The caller still applies
    /// the TechnoClass checks (`0x006FC030`) to the `CanBeSelectedNow` arm.
    /// RA2's ID match compares IDs only, and YR's `UndeploysInto=` arm bypasses
    /// CanBeSelectedNow, so both admit without those checks.
    pub fn building_type_select_admission(&self, id: &str) -> BuildingTypeSelectAdmission {
        if self.ra2() {
            return BuildingTypeSelectAdmission::Unconditional;
        }
        let phobos_hook = self.ares && self.phobos && self.general.building_type_selectable;
        let Some(object) = self.object(id) else {
            return if phobos_hook {
                BuildingTypeSelectAdmission::CanBeSelectedNow
            } else {
                BuildingTypeSelectAdmission::Refused
            };
        };
        if object.undeploys_into.is_some() {
            return BuildingTypeSelectAdmission::Unconditional;
        }
        if object.band_selectable_in_with_type_query_hook(
            self.general.per_factory_queues,
            phobos_hook,
        ) {
            BuildingTypeSelectAdmission::CanBeSelectedNow
        } else {
            BuildingTypeSelectAdmission::Refused
        }
    }

    /// Phobos `[AudioVisual] MissingCameo=`: the file a cameo with no art
    /// falls back to.
    pub fn missing_cameo(&self) -> &str {
        &self.general.missing_cameo
    }

    /// Phobos `Sidebar.GDIPositions=` for a native side index. A missing or
    /// out-of-range side falls back to the first-side default (index 0 true).
    #[cfg(feature = "phobos")]
    pub fn side_gdi_positions(&self, index: i32) -> bool {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.side_gdi_positions.get(index).copied())
            .unwrap_or(index == 0)
    }

    /// Phobos `Sidebar.WeedsCounter.*` for a native side index. A side outside
    /// `[Sides]` keeps the constructor defaults.
    pub fn side_weeds_counter(
        &self,
        index: i32,
    ) -> crate::rules::phobos_weeds_counter::WeedsCounterSideSettings {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.side_weeds_counter.get(index).copied())
            .unwrap_or_default()
    }

    /// Phobos `FlyNoWobbles`, resolved the way the hook at original `0x4CF8B1`
    /// resolves it: the TechnoType's own value, then `[AudioVisual]`, then the
    /// retail rule that branch reads in an unmodified game (`IsDropship`).
    /// `true` skips the `FlyLocomotionClass::Draw_Point` wobble. Phobos off
    /// keeps the retail `IsDropship` branch even when a layer carries the key.
    pub fn fly_no_wobbles_for(&self, ty: &ObjectType) -> bool {
        crate::rules::phobos_fly_wobble::resolve_enabled(
            self.phobos(),
            ty.fly_no_wobbles(),
            self.fly_no_wobbles,
            ty.is_dropship(),
        )
    }

    /// Phobos `FiringForceScatter`, resolved the way the Mission_Attack hooks
    /// at `0x0041847E`, `0x004186DD`, `0x0041882C`, `0x0041893B`,
    /// `0x00418A4A` and `0x00418B46` resolve it: the AircraftType's own
    /// value, then `[General] AircraftFiringForceScatter`, whose constructor
    /// default is true. `false` skips the forced Scatter; Phobos off keeps
    /// retail.
    pub fn firing_force_scatter_for(&self, ty: &ObjectType) -> bool {
        crate::rules::phobos_firing_force_scatter::resolve(
            self.phobos(),
            ty.firing_force_scatter(),
            self.aircraft_firing_force_scatter,
        )
    }

    /// Phobos `AircraftTypeExt::CurleyShuffle`, resolved the way the
    /// Mission_Attack hooks at `0x4183C3`, `0x418671`, `0x418733` and
    /// `0x418782` resolve it: the aircraft type's own nullable value, then
    /// `[General] CurleyShuffle`. With Phobos off the type key is inert and the
    /// retail global answers.
    pub fn curley_shuffle_for(&self, ty: &ObjectType) -> bool {
        crate::rules::phobos_aircraft_curley_shuffle::resolve(
            self.phobos(),
            ty.curley_shuffle,
            self.general.curley_shuffle,
        )
    }

    /// Phobos `AircraftTypeExt::ParadropDelay`, resolved the way the hook at
    /// `0x00415A00` resolves it: the AircraftType's own nullable value, then
    /// `[General] ParadropDelay=`, whose constructor default is the original
    /// Overfly visit's five frames. `None` keeps the global, as an unresolvable
    /// type does. With Phobos off the hook never runs and the answer stays five.
    pub fn paradrop_delay_for(&self, ty: Option<&ObjectType>) -> i32 {
        if !self.phobos() {
            return 5;
        }
        ty.and_then(|ty| ty.paradrop_delay())
            .unwrap_or(self.general.paradrop_delay)
    }

    /// Phobos `AircraftTypeExt::ParadropEndDelay`, resolved the same way; a
    /// negative answer is the caller's `INT32_MAX` case. `None` keeps the
    /// global, as an unresolvable type does.
    pub fn paradrop_end_delay_for(&self, ty: Option<&ObjectType>) -> i32 {
        if !self.phobos() {
            return 5;
        }
        ty.and_then(|ty| ty.paradrop_end_delay())
            .unwrap_or(self.general.paradrop_end_delay)
    }

    /// Phobos `GetLandingAnim` (`Ext/Techno/Hooks.cpp:2187-2237`, hooks at
    /// original `0x4CEB59`, `0x4CEB7E` and `0x4CEC31`): an AircraftType's own
    /// `LandingAnim` wins; otherwise `IsDropship` and `Carryall` select their
    /// global arms, and the generic arm covers the rest. A name absent from
    /// the `[Animations]` catalog counts as unset, so a typo falls through to
    /// `DROPLAND`/`CARYLAND` instead of suppressing the fallback. Phobos off
    /// plays exactly the retail mapping.
    pub fn landing_anim_for<'a>(&'a self, ty: &'a ObjectType) -> Option<&'a str> {
        if !self.phobos() {
            return if ty.is_dropship() {
                Some("DROPLAND")
            } else if ty.category == ObjectCategory::Aircraft && ty.carryall {
                Some("CARYLAND")
            } else {
                None
            };
        }
        let known = |name: Option<&'a str>| name.filter(|name| self.has_anim_type(name));
        if ty.category == ObjectCategory::Aircraft
            && let Some(animation) = known(ty.landing_anim())
        {
            return Some(animation);
        }
        if ty.is_dropship() {
            return Some(
                known(self.general.default_landing_anim_dropship.as_deref()).unwrap_or("DROPLAND"),
            );
        }
        if ty.category == ObjectCategory::Aircraft && ty.carryall {
            return Some(
                known(self.general.default_landing_anim_carryall.as_deref()).unwrap_or("CARYLAND"),
            );
        }
        known(self.general.default_landing_anim.as_deref())
    }

    /// Phobos `CrashSpin.Multiplier` (hook `0x4DECBB`, `Ext/Techno/Hooks.Misc.cpp:978-999`):
    /// 1.0 unless the type's key is active. The caller owns the Fly-only
    /// consumer and the `<=0` skip-the-whole-spin-block semantics.
    pub fn crash_spin_multiplier_for(&self, ty: &ObjectType) -> f32 {
        if self.phobos() {
            ty.crash_spin_multiplier()
        } else {
            1.0
        }
    }

    /// Phobos `[General] FixRepairStepCost`: share the type's cost over the
    /// fractional `Strength / RepairStep` step count instead of the truncated
    /// integer one retail `0x007120D0` uses. Only while Phobos plays and the
    /// key is on; with Phobos on and the key off,
    /// `sim::production::repair_step_cost` still takes the hook's integer
    /// fallback rather than retail's x87 path.
    pub fn fix_repair_step_cost(&self) -> bool {
        self.phobos() && self.general.fix_repair_step_cost
    }

    /// Phobos `[General] ReadyToNextMission.MovingCheck`: whether a moving
    /// Unit or Infantry still defers its next mission. Retail always does;
    /// with Phobos playing, the key's default `false` lets it commence in
    /// motion and `true` restores the retail defer.
    pub fn ready_to_next_mission_moving_check(&self) -> bool {
        !self.phobos() || self.general.ready_to_next_mission_moving_check
    }

    /// Phobos `DamagedSpeed`, resolved the way the Drive `0x004B3DF0` / Ship
    /// `0x006A343F` hook resolves it: the type's own value, then
    /// `[General] DamagedSpeed`, then the stock `0.75`. Phobos off keeps the
    /// stock multiplier even when a layer carries the keys.
    pub fn damaged_speed_for(&self, ty: &ObjectType) -> NativeF64Bits {
        if !self.phobos() {
            return crate::rules::phobos_damaged_speed::DEFAULT_DAMAGED_SPEED;
        }
        ty.damaged_speed().unwrap_or(self.general.damaged_speed)
    }

    /// Phobos `[SIDE] SuperWeaponSidebar.*PCX=` for a native side index.
    /// Missing sides have no artwork, which is valid.
    pub fn side_sw_sidebar_art(
        &self,
        index: i32,
    ) -> Option<&crate::rules::phobos_sw_sidebar::SuperWeaponSidebarSideArt> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.side_sw_sidebar_art.get(index))
    }

    /// Resolve a side index back to its source spelling.
    pub fn side_name(&self, index: SideIdx) -> Option<&str> {
        self.side_ids.get(index.0 as usize).map(String::as_str)
    }

    /// The already-allocated Side array, including constructor-only entries;
    /// querying it never rereads an INI or creates a missing side.
    pub fn allocated_sides(&self) -> impl Iterator<Item = (SideIdx, &str)> {
        self.side_ids.iter().enumerate().map(|(index, id)| {
            (
                SideIdx(u8::try_from(index).expect("SIDE_LIMIT keeps the Side registry within u8")),
                id.as_str(),
            )
        })
    }

    /// Signed SideExt+88. Zero and negative values are intentional native
    /// selector inputs, not missing values or an instruction to clamp to one.
    /// Sides 0-2 have one only when the Rules were read the Ares way; sides 3
    /// and later get the initialized extra-side defaults without it.
    pub fn side_sidebar_mix_file_index(&self, index: SideIdx) -> Option<i32> {
        if self.ares || index.0 >= 3 {
            self.side_extension(i32::from(index.0))
                .map(|extension| extension.sidebar_mix_file_index)
        } else {
            None
        }
    }

    /// SideExt+8C selects Yuri-specific sidebar filenames independently of
    /// the Side array index and Sidebar.MixFileIndex.
    pub fn side_sidebar_yuri_file_names(&self, index: SideIdx) -> Option<bool> {
        if self.ares || index.0 >= 3 {
            self.side_extension(i32::from(index.0))
                .map(|extension| extension.sidebar_yuri_file_names)
        } else {
            None
        }
    }

    /// Signed SideExt+90 after reached EVA.Tag reads. Binding uses saved
    /// Scenario.Side and preserves an out-of-catalog value; filename selection
    /// decides whether that value has a column. Native: Ares1002FB00.
    pub fn side_eva_voice_index(&self, side: i32) -> Option<i32> {
        self.side_extension(side)
            .map(|extension| extension.eva_voice_index)
    }

    /// `side`'s Ares data, for the side getters here. Sides 0-2 have some only
    /// when the Rules were read the Ares way. In any other game they answer
    /// `None` and keep their stock paths, even when an Ares key turns Ares on:
    /// what a game with a fourth side holds for them is an unset placeholder.
    fn side_extension(
        &self,
        side: i32,
    ) -> Option<&crate::rules::ares_side_extension::AresSideExtension> {
        if side < 3 && !self.reads_ares_way {
            return None;
        }
        self.side_extensions.get(usize::try_from(side).ok()?)
    }

    /// Ares Side default fallbacks use the side's array index; a fourth or
    /// later side takes the Allied branch (3.0 getters at 0x1002DE60,
    /// 0x1002DEA0, 0x1002E130, 0x1002DDD0, 0x1002DD40, 0x1002DFB0,
    /// 0x1002E060). `None` means the game has no SideExt for this index, so
    /// the caller keeps its stock path.
    fn ares_default_side_index(side: i32) -> usize {
        match side {
            1 => 1,
            2 => 2,
            _ => 0,
        }
    }

    /// `[Side] Crew=` else `AlliedCrew`/`SovietCrew`/`ThirdCrew` by array
    /// index. `Some(None)` is an explicit `none` (no crew), distinct from an
    /// unset key (caller falls back as native `SideExt::GetCrew @ 0x1002DE60`).
    pub fn side_crew(&self, side: i32) -> Option<Option<&str>> {
        if self.ares || side >= 3 {
            let extension = self.side_extension(side)?;
            Some(match &extension.crew {
                Some(value) => value.as_deref(),
                None => match side {
                    1 => self.general.soviet_crew.as_deref(),
                    2 => self.general.third_crew.as_deref(),
                    _ => self.general.allied_crew.as_deref(),
                },
            })
        } else {
            None
        }
    }

    /// `[Side] Engineer=` else global `[General] Engineer=`
    /// (`SideExt::GetEngineer @ 0x1002DEE0`).
    pub fn side_engineer(&self, side: i32) -> Option<Option<&str>> {
        let extension = self.side_extension(side)?;
        Some(match &extension.engineer {
            Some(value) => value.as_deref(),
            None => self.general.engineer_infantry.as_deref(),
        })
    }

    /// `[Side] Technician=` else global `[General] Technician=`
    /// (`SideExt::GetTechnician @ 0x1002E170`).
    pub fn side_technician(&self, side: i32) -> Option<Option<&str>> {
        if self.ares || side >= 3 {
            let extension = self.side_extension(side)?;
            Some(match &extension.technician {
                Some(value) => value.as_deref(),
                None => self.general.technician.as_deref(),
            })
        } else {
            None
        }
    }

    /// `[Side] DefaultDisguise=` else the stock side disguise by array index
    /// (`SideExt::GetDisguise @ 0x1002DEA0`).
    pub fn side_disguise(&self, side: i32) -> Option<Option<&str>> {
        if self.ares || side >= 3 {
            let extension = self.side_extension(side)?;
            Some(match &extension.default_disguise {
                Some(value) => value.as_deref(),
                None => {
                    self.general.infantry_disguises[Self::ares_default_side_index(side)].as_deref()
                }
            })
        } else {
            None
        }
    }

    /// `[Side] SurvivorDivisor=` else `Allied/Soviet/ThirdSurvivorDivisor`
    /// (`SideExt::GetSurvivorDivisor @ 0x1002E130`).
    pub fn side_survivor_divisor(&self, side: i32) -> Option<i32> {
        if self.ares || side >= 3 {
            let extension = self.side_extension(side)?;
            Some(extension.survivor_divisor.unwrap_or(match side {
                1 => self.general.soviet_survivor_divisor,
                2 => self.general.third_survivor_divisor,
                _ => self.general.allied_survivor_divisor,
            }))
        } else {
            None
        }
    }

    /// `[Side] AI.BaseDefenses=` else the side-index list; a fourth or later
    /// side takes the Allied list (`SideExt::GetBaseDefenses @ 0x1002DDD0`).
    pub(crate) fn side_base_defenses(&self, side: i32) -> Option<&[String]> {
        let extension = self.side_extension(side)?;
        Some(
            extension
                .base_defenses
                .as_deref()
                .unwrap_or_else(|| match side {
                    1 => &self.soviet_base_defense_types,
                    2 => &self.third_base_defense_types,
                    _ => &self.allied_base_defense_types,
                }),
        )
    }

    /// `[Side] AI.BaseDefenseCounts=` else the side-index difficulty vector;
    /// a fourth or later side takes the Allied vector
    /// (`SideExt::GetBaseDefenseCounts @ 0x1002DD40`).
    pub fn side_base_defense_counts(&self, side: i32) -> Option<&[i32]> {
        if self.ares || side >= 3 {
            let extension = self.side_extension(side)?;
            Some(
                extension
                    .base_defense_counts
                    .as_deref()
                    .unwrap_or_else(|| match side {
                        1 => &self.soviet_base_defense_counts,
                        2 => &self.third_base_defense_counts,
                        _ => &self.allied_base_defense_counts,
                    }),
            )
        } else {
            None
        }
    }

    /// `[Side] ParaDrop.Types=`/`ParaDrop.Num=` only when both are set;
    /// otherwise the side-index lists, with a fourth or later side taking the
    /// Allied pair (`SideExt::GetParaDropTypes @ 0x1002E060`,
    /// `GetParaDropNum @ 0x1002DFB0`).
    pub fn side_paradrop(&self, side: i32) -> Option<(&[String], &[i32])> {
        if self.ares || side >= 3 {
            let extension = self.side_extension(side)?;
            if let (Some(types), Some(counts)) =
                (&extension.paradrop_types, &extension.paradrop_num)
            {
                return Some((types, counts));
            }
            let lists = match side {
                1 => &self.general.sov_paradrop,
                2 => &self.general.yuri_paradrop,
                _ => &self.general.ally_paradrop,
            };
            Some((lists.infantry.as_slice(), lists.counts.as_slice()))
        } else {
            None
        }
    }

    /// `[Side] ParaDrop.Aircraft=` else the plane the SideExt initializer
    /// resolved from `PDPLANE` (`+0x74`). `None` for no SideExt or the -1
    /// index (`none`, or PDPLANE unregistered at initialization), where
    /// `HouseTypeExt::GetParadropPlane @ 0x1001BCB0` falls back to
    /// `FindIndex("PDPLANE")` rather than cancelling the drop.
    pub fn side_paradrop_aircraft(&self, side: i32) -> Option<&str> {
        if self.ares || side >= 3 {
            self.side_extension(side)?
                .paradrop_aircraft
                .as_ref()?
                .as_deref()
        } else {
            None
        }
    }

    /// `[Side] Parachute.Anim=` only; an unset key leaves the existing
    /// `[General] Parachute=`/NPSE `VehicleParachute=` owner in charge.
    /// `Some(None)` is an explicit `none`, which the canopy consumer resolves
    /// to `PARACH` (`HouseTypeExt::GetParachuteAnim @ 0x1001BBC0`).
    pub fn side_parachute_override(&self, side: i32) -> Option<Option<&str>> {
        if self.ares || side >= 3 {
            let extension = self.side_extension(side)?;
            extension
                .parachute_anim
                .as_ref()
                .map(|name| name.as_deref())
        } else {
            None
        }
    }

    /// `[Side] ToolTipColor=` as RGB (initialized 255,255,0 for Nod/ThirdSide,
    /// 164,210,255 otherwise; `SideExt+80`).
    pub fn side_tooltip_color(&self, side: i32) -> Option<[u8; 3]> {
        if self.ares || side >= 3 {
            self.side_extension(side)
                .map(|extension| extension.tooltip_color)
        } else {
            None
        }
    }

    /// `[Side] MessageTextColor=` as the runtime ColorScheme index
    /// (initialized 11 for Nod, 25 for ThirdSide, 21 otherwise) or -1 for an
    /// explicit `none` (`SideExt+84`).
    pub fn side_message_text_color_index(&self, side: i32) -> Option<i32> {
        if self.ares || side >= 3 {
            self.side_extension(side)
                .map(|extension| extension.message_text_color_index)
        } else {
            None
        }
    }

    /// `[Side] HunterSeeker=` (SideExt+0x94), the fallback UnitType of
    /// SW_HunterSeeker::Activate10072885.
    pub fn side_hunter_seeker(&self, side: i32) -> Option<&str> {
        self.side_extension(side)?
            .hunter_seeker
            .as_ref()?
            .as_deref()
    }

    /// Configured Type, Country and Side canopy identities for the shared
    /// animation asset closure (Ares ObjectClass hook5F5ADD/10047C60).
    pub fn parachute_animations(&self) -> impl Iterator<Item = &str> {
        self.side_extensions
            .iter()
            .filter_map(|extension| extension.parachute_anim.as_ref()?.as_deref())
            .chain(
                self.countries
                    .values()
                    .filter_map(|country| country.paradrop.parachute_anim.as_deref()),
            )
            .chain(
                self.all_objects()
                    .filter_map(|object| object.techno_combat().presentation().parachute_anim()),
            )
    }

    /// `[Side] GraphicalText.Image=` (SideExt `+0x1F8`) and
    /// `[Side] GraphicalText.Palette=` (`+0x218`).
    /// `Game_LoadUI_LoadSideData` (`0x1002F4A0`) loads each into its own
    /// tactical-overlay slot, and `TacticalClass_DrawOverlay_GraphicalText`
    /// (`0x1002FAD0`, patch site `0x6D4E79`) reads them through `0x1002DF10` /
    /// `0x1002DF00`, which fall back to InitGame's literal `GRFXTXT` files per
    /// slot. `None` when the game has no SideExt for this index; a stock
    /// fourth-or-later side returns the initialized default (both unset).
    pub fn side_graphical_text(&self, side: i32) -> Option<(Option<&str>, Option<&str>)> {
        if !(self.ares || side >= 3) {
            return None;
        }
        let extension = self.side_extension(side)?;
        Some((
            extension.graphical_text_image.as_deref(),
            extension.graphical_text_palette.as_deref(),
        ))
    }

    /// Return the country's effective side after its optional `Side=`
    /// override has superseded `[Sides]` membership.
    pub fn country_side_index(&self, id: &str) -> Option<SideIdx> {
        let country = self.country_index(id)?;
        self.country_sides
            .get(country.0 as usize)
            .copied()
            .flatten()
    }

    /// Country+BC is signed: an allocated constructor retains-1 until a
    /// reached Sides/Country reader writes it (511416,672597,51208C).
    /// None means unknown Country; Some(-1) is a known unbound Country.
    pub fn country_side_index_raw(&self, id: &str) -> Option<i32> {
        let country = self.country_index(id)?;
        self.country_sides
            .get(usize::from(country.0))
            .map(|side| side.map_or(-1, |index| i32::from(index.0)))
    }

    /// The country's localized and plain names. When a house needs a
    /// distinct slot, keep its internal suffix out of display fallbacks.
    pub fn country_display_name_sources(&self, id: &str) -> (Option<&str>, Option<&str>) {
        let Some(rules) = self.country_rules(id) else {
            return (None, None);
        };
        let plain = rules.name.as_deref().or_else(|| {
            if id.contains('\0') {
                self.country_name(self.country_index(id)?)
            } else {
                None
            }
        });
        (rules.ui_name.as_deref(), plain)
    }

    /// Case-insensitive country lookup (gamemd parity), exact key first.
    pub(super) fn country_rules(&self, id: &str) -> Option<&CountryRules> {
        let index = self.country_index(id)?;
        self.countries.get(self.country_key(index)?)
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use crate::rules::ini_parser::IniFile;

    use super::*;

    fn landing_rules(audio_visual: &str, typed_extra: &str) -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[AudioVisual]\n{audio_visual}\
             [AircraftTypes]\n0=PLAIN\n1=DROP\n2=CARRY\n3=TYPED\n\
             [VehicleTypes]\n0=GROUND\n\
             [Animations]\n0=GENLAND\n1=DROPGEN\n2=CARRYGEN\n3=TYPELAND\n4=VEHLAND\n\
             [PLAIN]\nStrength=100\n\
             [DROP]\nStrength=100\nIsDropship=yes\n\
             [CARRY]\nStrength=100\nCarryall=yes\n\
             [TYPED]\nStrength=100\nIsDropship=yes\n{typed_extra}\
             [GROUND]\nStrength=100\nLandingAnim=VEHLAND\n"
        )))
        .expect("landing rules")
    }

    fn animation<'a>(rules: &'a RuleSet, id: &str) -> Option<&'a str> {
        rules.landing_anim_for(rules.object(id).expect(id))
    }

    /// ReadAudioVisual runs independently of `[General]`; a file with only
    /// `[AudioVisual]` must still carry its landing keys.
    #[test]
    fn audio_visual_landing_keys_read_without_general_section() {
        let ini = IniFile::from_str(
            "[AudioVisual]\nDefaultLandingAnim=GENLAND\nDefaultLandingAnim.Dropship=DROPGEN\n",
        );
        let audio = ini.section_or_empty("AudioVisual");
        assert!(audio.is_present("DefaultLandingAnim"));
        assert!(audio.is_present("DefaultLandingAnim.Dropship"));
        assert_eq!(audio.raw_value("DefaultLandingAnim"), Some("GENLAND"));
        let general = crate::rules::ruleset::general::GeneralRules::from_ini(&ini);
        assert_eq!(general.default_landing_anim.as_deref(), Some("GENLAND"));
        assert_eq!(
            general.default_landing_anim_dropship.as_deref(),
            Some("DROPGEN")
        );
    }

    /// With no Phobos key, the retail DROPLAND/CARYLAND mapping is unchanged.
    #[test]
    fn retail_landing_animations_stay_when_phobos_is_off() {
        let rules = landing_rules("", "");
        assert!(!rules.phobos());
        assert_eq!(animation(&rules, "PLAIN"), None);
        assert_eq!(animation(&rules, "DROP"), Some("DROPLAND"));
        assert_eq!(animation(&rules, "CARRY"), Some("CARYLAND"));
        assert_eq!(animation(&rules, "TYPED"), Some("DROPLAND"));
    }

    /// A type key wins over every global arm; otherwise dropship and carryall
    /// select their own global defaults and the generic key covers the rest.
    #[test]
    fn custom_landing_animations_follow_type_then_specific_global() {
        let rules = landing_rules(
            "DefaultLandingAnim=GENLAND\n\
             DefaultLandingAnim.Dropship=DROPGEN\n\
             DefaultLandingAnim.Carryall=CARRYGEN\n",
            "LandingAnim=TYPELAND\n",
        );
        assert!(rules.phobos());
        assert_eq!(
            rules.general.default_landing_anim.as_deref(),
            Some("GENLAND")
        );
        assert_eq!(
            rules.general.default_landing_anim_dropship.as_deref(),
            Some("DROPGEN")
        );
        assert_eq!(animation(&rules, "TYPED"), Some("TYPELAND"));
        assert_eq!(animation(&rules, "DROP"), Some("DROPGEN"));
        assert_eq!(animation(&rules, "CARRY"), Some("CARRYGEN"));
        assert_eq!(animation(&rules, "PLAIN"), Some("GENLAND"));
        assert_eq!(
            animation(&rules, "GROUND"),
            Some("GENLAND"),
            "a VehicleType LandingAnim is ignored, as Phobos reads AircraftType only"
        );
    }

    /// A name absent from the `[Animations]` catalog counts as unset: it must
    /// not suppress the stock `DROPLAND`/`CARYLAND` fallback.
    #[test]
    fn unknown_landing_names_fall_through_to_the_stock_arms() {
        let rules = landing_rules(
            "DefaultLandingAnim=TYPO\n\
             DefaultLandingAnim.Dropship=TYPO\n\
             DefaultLandingAnim.Carryall=TYPO\n",
            "LandingAnim=TYPO\n",
        );
        assert!(rules.phobos());
        assert_eq!(animation(&rules, "PLAIN"), None);
        assert_eq!(animation(&rules, "DROP"), Some("DROPLAND"));
        assert_eq!(animation(&rules, "CARRY"), Some("CARYLAND"));
        assert_eq!(
            animation(&rules, "TYPED"),
            Some("DROPLAND"),
            "an unknown type key leaves the dropship arm"
        );
    }

    /// `<default>`/`none` clear the nullable keys; the generic key's
    /// `<default>` keeps the constructor's unset value.
    #[test]
    fn landing_names_clear_on_default_and_none() {
        let rules = landing_rules(
            "DefaultLandingAnim=<default>\n\
             DefaultLandingAnim.Dropship=none\n\
             DefaultLandingAnim.Carryall=<none>\n",
            "LandingAnim=<default>\n",
        );
        assert_eq!(animation(&rules, "PLAIN"), None);
        assert_eq!(animation(&rules, "DROP"), Some("DROPLAND"));
        assert_eq!(animation(&rules, "CARRY"), Some("CARYLAND"));
        assert_eq!(animation(&rules, "TYPED"), Some("DROPLAND"));
    }

    /// `[General] Phobos=no` keeps the keys dormant: the type key and the
    /// global arms all fall back to the retail mapping.
    #[test]
    fn master_switch_off_keeps_retail_with_custom_landing_keys() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=no\n\
             [AudioVisual]\nDefaultLandingAnim=GENLAND\n\
             DefaultLandingAnim.Dropship=DROPGEN\n\
             [AircraftTypes]\n0=PLAIN\n1=TYPED\n\
             [PLAIN]\nStrength=100\n\
             [TYPED]\nStrength=100\nIsDropship=yes\nLandingAnim=TYPELAND\n",
        ))
        .expect("switch-off rules");
        assert!(!rules.phobos());
        assert_eq!(animation(&rules, "PLAIN"), None);
        assert_eq!(animation(&rules, "TYPED"), Some("DROPLAND"));
    }

    /// Westwood INI stores no empty value, so an empty key is absent: the
    /// generic arm stays off and the untouched specific arms keep retail.
    #[test]
    fn empty_global_landing_animation_keys_are_absent() {
        let rules = landing_rules("DefaultLandingAnim=\nDefaultLandingAnim.Dropship=\n", "");
        assert_eq!(animation(&rules, "PLAIN"), None);
        assert_eq!(animation(&rules, "DROP"), Some("DROPLAND"));
        assert_eq!(
            animation(&rules, "CARRY"),
            Some("CARYLAND"),
            "an untouched carryall arm keeps its retail default"
        );
    }
}

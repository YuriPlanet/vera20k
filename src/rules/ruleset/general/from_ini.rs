//! INI loading for [`GeneralRules`], decomposed by native section and domain
//! while preserving exact read order and missing-`[General]` gating.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::jumpjet_params::{JumpjetDefaults, JumpjetParams};
use crate::rules::phobos_shields::read_affected_house;
use crate::rules::phobos_switch::phobos_read;
use crate::rules::targeting_delay::TargetingDelayGlobals;
use crate::util::fixed_math::SimFixed;
use crate::util::native_random::unit_draw_threshold;

use super::super::{AiIonCannonValues, ParadropList};
use super::{
    DROPSHIP_COUNTDOWN_DEFAULT, DROPSHIP_START_COUNTDOWN_DEFAULT, DropshipDeliveryMode,
    DropshipRemasteredTheme, GeneralRules, VETERAN_CAP_DEFAULT, VETERAN_RATIO_DEFAULT,
    dump_gate_frames, read_anim_name, read_chrono_sparkle_positions, read_cliff_back_impassability,
    read_phobos_edge_value,
};

impl GeneralRules {
    pub fn from_ini(ini: &IniFile) -> Self {
        let defaults = Self::default();
        let mut rules = Self::default();
        let audio_visual = ini.section_or_empty("AudioVisual");
        rules.read_jumpjet_and_vera_globals(ini, &defaults);
        rules.read_iq_and_early_audiovisual(ini, &audio_visual, &defaults);
        rules.read_combat_ai_and_late_audiovisual(ini, &audio_visual, &defaults);

        let Some(general) = ini.section("General") else {
            return rules;
        };
        let combat_damage = ini.section_or_empty("CombatDamage");
        let ai = ini.section_or_empty("AI");
        let iq = ini.section_or_empty("IQ");
        rules.read_general_core_and_combat_fields(
            ini,
            general,
            &combat_damage,
            &audio_visual,
            &ai,
            &defaults,
        );
        rules.read_general_economy_and_building_fields(
            general,
            &combat_damage,
            &audio_visual,
            &defaults,
        );
        rules.read_general_audio_and_visual_fields(general, &audio_visual, &defaults);
        rules.read_general_ai_and_gameplay_fields(general, &defaults);
        rules.read_general_extension_and_trailing_fields(
            general,
            &combat_damage,
            &ai,
            &iq,
            &defaults,
        );
        rules
    }

    fn read_jumpjet_and_vera_globals(&mut self, ini: &IniFile, defaults: &Self) {
        // Separate ReadJumpjetControls674467..67447E, no General gate. Phobos
        // also seeds the TechnoType block from this section again and adds
        // `Crash=` and `NoWobbles=` as defaults the original never read here.
        let jumpjet_controls = ini.section_or_empty("JumpjetControls");
        let jumpjet_section = ini.section("JumpjetControls");
        let stock_jumpjet = defaults.jumpjet_defaults.params.clone();
        let display_cruise_height =
            jumpjet_controls.read_int("CruiseHeight", defaults.display_cruise_height);
        let jumpjet_cruise_height = jumpjet_section.map_or(stock_jumpjet.height, |section| {
            section.read_int("CruiseHeight", stock_jumpjet.height)
        });
        let jumpjet_params = JumpjetParams {
            turn_rate: jumpjet_controls.read_int("TurnRate", stock_jumpjet.turn_rate),
            speed: SimFixed::saturating_from_num(
                jumpjet_controls.read_int("Speed", stock_jumpjet.speed.to_num::<i32>()),
            ),
            climb: jumpjet_controls.read_float("Climb", stock_jumpjet.climb),
            crash: phobos_read(|| jumpjet_controls.read_float("Crash", stock_jumpjet.crash)),
            height: jumpjet_cruise_height,
            accel: jumpjet_controls.read_float("Acceleration", stock_jumpjet.accel),
            wobbles: jumpjet_controls.read_float("WobblesPerSecond", stock_jumpjet.wobbles),
            deviation: jumpjet_controls.read_int("WobbleDeviation", stock_jumpjet.deviation),
            no_wobbles: phobos_read(|| {
                jumpjet_controls.read_bool("NoWobbles", stock_jumpjet.no_wobbles)
            }),
        };
        let jumpjet_defaults = JumpjetDefaults {
            params: jumpjet_params,
            rotate_on_crash: phobos_read(|| {
                jumpjet_controls
                    .read_bool("RotateOnCrash", defaults.jumpjet_defaults.rotate_on_crash)
            }),
            allow_layer_deviation: phobos_read(|| {
                jumpjet_controls.read_bool(
                    "AllowLayerDeviation",
                    defaults.jumpjet_defaults.allow_layer_deviation,
                )
            }),
            climb_ignore_building: phobos_read(|| {
                ini.section_or_empty("General").read_bool(
                    "JumpjetClimbIgnoreBuilding",
                    defaults.jumpjet_defaults.climb_ignore_building,
                )
            }),
        };
        let jumpjet_climb_predict_height = phobos_read(|| {
            ini.section_or_empty("General")
                .read_bool("JumpjetClimbPredictHeight", false)
        });
        let jumpjet_climb_without_cutout = phobos_read(|| {
            ini.section_or_empty("General")
                .read_bool("JumpjetClimbWithoutCutOut", false)
        });
        let omni_fire_turn_to_target = phobos_read(|| {
            ini.section_or_empty("General")
                .read_bool("OmniFire.TurnToTarget", false)
        });
        // Phobos' compatibility key for the REARM answer: false by default,
        // so a reloading OmniFire unit keeps its hull still.
        let no_turret_track_target = phobos_read(|| {
            ini.section_or_empty("General")
                .read_bool("NoTurret.TrackTarget", false)
        });
        // VERA key, not a gamemd one; absent means the original's snaps.
        let jumpjet_smooth_facing = ini
            .section("JumpjetControls")
            .is_some_and(|s| s.read_bool("SmoothFacing", false));
        // VERA key; 0 keeps the original's hover over a taken cell.
        let jumpjet_land_nearby = ini
            .section("JumpjetControls")
            .map_or(0, |s| s.read_int("LandNearby", 0))
            .clamp(0, 8);
        // VERA key; absent keeps the original's first-house enemy search.
        let ai_nearest_enemy = ini
            .section("General")
            .is_some_and(|s| s.read_bool("AINearestEnemy", false));
        // VERA key; absent keeps the original's 175-frames-per-house phase.
        let ai_mass_team_phase = ini
            .section("General")
            .is_some_and(|s| s.read_bool("AIMassTeamPhase", false));
        // VERA key; absent plays VERA AI.
        let vera_ai = ini
            .section("General")
            .is_none_or(|s| s.read_bool("VeraAI", true));
        // VERA keys of the dropship loadout phase.
        let general_section = ini.section("General");
        let dropship_wait_all = general_section.is_some_and(|s| {
            s.read_string("DropshipWait", "Countdown", 32)
                .eq_ignore_ascii_case("All")
        });
        let dropship_delivery = general_section.map_or(Default::default(), |s| {
            let text = s.read_string("DropshipDelivery", "Default", 32);
            DropshipDeliveryMode::from_ini_value(text.trim())
        });
        let dropship_type_key = general_section.and_then(|s| {
            s.is_present("DropshipType")
                .then(|| s.read_string("DropshipType", "Modern", 32))
        });
        let dropship_style_key = general_section.and_then(|s| {
            s.is_present("DropshipStyle")
                .then(|| s.read_string("DropshipStyle", "Auto", 32))
        });
        // `DropshipStyle=` named the screen type before `DropshipType=`.
        // An old type value still does so when `DropshipType` is absent;
        // every other `DropshipStyle` value is the Modern look.
        let old_style_is_type = dropship_type_key.is_none()
            && dropship_style_key
                .as_deref()
                .is_some_and(DropshipRemasteredTheme::is_screen_type_name);
        let dropship_type = dropship_type_key
            .as_deref()
            .or_else(|| {
                old_style_is_type
                    .then_some(dropship_style_key.as_deref())
                    .flatten()
            })
            .unwrap_or("Modern");
        let dropship_sidebar = dropship_type.eq_ignore_ascii_case("Sidebar");
        let dropship_legacy = dropship_type.eq_ignore_ascii_case("Legacy")
            || dropship_type.eq_ignore_ascii_case("Classic");
        let dropship_remastered = !dropship_sidebar && !dropship_legacy;
        // VERA: `[General] DropshipStyle=` names the Modern look;
        // `DropshipRemasteredTheme=` is the older spelling, still read when
        // `DropshipStyle` is absent or held the old screen type.
        let legacy_style_key = general_section.and_then(|section| {
            section
                .is_present("DropshipRemasteredTheme")
                .then(|| section.read_string("DropshipRemasteredTheme", "Auto", 32))
        });
        let look_text = if old_style_is_type {
            legacy_style_key
        } else {
            dropship_style_key.or(legacy_style_key)
        };
        let dropship_remastered_theme = look_text
            .as_deref()
            .filter(|text| !DropshipRemasteredTheme::is_auto(text))
            .map(DropshipRemasteredTheme::from_ini_value);
        let dropship_countdown = general_section.map_or(DROPSHIP_COUNTDOWN_DEFAULT, |s| {
            s.read_int("DropshipCountdown", DROPSHIP_COUNTDOWN_DEFAULT)
                .clamp(5, 300)
        });
        let dropship_start_countdown =
            general_section.map_or(DROPSHIP_START_COUNTDOWN_DEFAULT, |s| {
                s.read_int("DropshipStartCountdown", DROPSHIP_START_COUNTDOWN_DEFAULT)
                    .clamp(0, 10)
            });
        // VERA key; absent keeps the per-key NPatch detection.
        let npatch_enabled = ini
            .section("General")
            .and_then(|section| section.read_bool_value("NPatch"));
        // VERA keys; absent keeps each extension's per-key detection. Plain
        // reads, so writing one alone never turns its extension on.
        let ares_enabled = ini
            .section("General")
            .and_then(|section| section.read_bool_value("Ares"));
        let kratos_enabled = ini
            .section("General")
            .and_then(|section| section.read_bool_value("Kratos"));
        let phobos_enabled = ini
            .section("General")
            .and_then(|section| section.read_bool_value("Phobos"));
        self.display_cruise_height = display_cruise_height;
        self.jumpjet_defaults = jumpjet_defaults;
        self.jumpjet_climb_predict_height = jumpjet_climb_predict_height;
        self.jumpjet_climb_without_cutout = jumpjet_climb_without_cutout;
        self.omni_fire_turn_to_target = omni_fire_turn_to_target;
        self.no_turret_track_target = no_turret_track_target;
        self.jumpjet_smooth_facing = jumpjet_smooth_facing;
        self.jumpjet_land_nearby = jumpjet_land_nearby;
        self.ai_nearest_enemy = ai_nearest_enemy;
        self.ai_mass_team_phase = ai_mass_team_phase;
        self.vera_ai = vera_ai;
        self.dropship_wait_all = dropship_wait_all;
        self.dropship_delivery = dropship_delivery;
        self.dropship_countdown = dropship_countdown;
        self.dropship_start_countdown = dropship_start_countdown;
        self.dropship_sidebar = dropship_sidebar;
        self.dropship_remastered = dropship_remastered;
        self.dropship_remastered_theme = dropship_remastered_theme;
        self.npatch_enabled = npatch_enabled;
        self.ares_enabled = ares_enabled;
        self.kratos_enabled = kratos_enabled;
        self.phobos_enabled = phobos_enabled;
    }

    fn read_iq_and_early_audiovisual(
        &mut self,
        ini: &IniFile,
        audio_visual: &IniSection,
        defaults: &Self,
    ) {
        // AI IQ thresholds live in their own [IQ] read.
        let iq = ini.section_or_empty("IQ");
        // gamemd-derived: `RulesClass__ReadIQ @ 0x00674240` reads signed
        // `[IQ] Production` into `Rules+0x143C` at `0x006742C1`, independently
        // of the `[General]` pass and without clamping the parsed dword.
        let iq_production = iq.read_int("Production", defaults.iq_production);
        // `0x00674379..0x00674399`, the same section gate and reader.
        let iq_harvester = iq.read_int("Harvester", defaults.iq_harvester);
        // `0x00674282..0x006742A2`, the same section gate and reader.
        let iq_super_weapons = iq.read_int("SuperWeapons", defaults.iq_super_weapons);
        // RulesProcess668F56 reaches ReadAudioVisual6691E0 independently of
        // ReadGeneral.66B34B/66B372 pass AudioVisual to5283D0 and store raw
        // doubles in Rules+1708/+1700; a missing General section cannot skip them.
        let message_delay_minutes =
            audio_visual.read_double_bits("MessageDelay", defaults.message_delay_minutes);
        // Steam gamemd: AudioVisual66B478..66B498 reads SavourDelay
        // into Rules+14C8; Process668F56 reaches it independently of General.
        let savour_delay_minutes =
            audio_visual.read_double("SavourDelay", defaults.savour_delay_minutes);
        // Phobos Fly landing animations (`Ext/Rules/Body.cpp:602-604`). The
        // generic arm is `Valueable<AnimTypeClass*>`: `<default>` keeps the
        // previous value and `none` clears it. The two variants are
        // `Nullable<AnimTypeClass*>` and also clear on `<default>`/`none`.
        let default_landing_anim = phobos_read(|| {
            read_anim_name(
                audio_visual,
                "DefaultLandingAnim",
                &defaults.default_landing_anim,
            )
        });
        let default_landing_anim_dropship = phobos_read(|| {
            audio_visual.read_phobos_nullable_with(
                "DefaultLandingAnim.Dropship",
                defaults.default_landing_anim_dropship.clone(),
                |raw| Some(raw.to_owned()),
            )
        });
        let default_landing_anim_carryall = phobos_read(|| {
            audio_visual.read_phobos_nullable_with(
                "DefaultLandingAnim.Carryall",
                defaults.default_landing_anim_carryall.clone(),
                |raw| Some(raw.to_owned()),
            )
        });
        let pose_dir = audio_visual.read_int("PoseDir", defaults.pose_dir);
        // Phobos' `PoseDir_Production`/`PoseDir_Field` are nullable RulesExt
        // integers read after stock PoseDir; an absent key leaves the stock
        // derivation to the accessors on `RuleSet`.
        let pose_dir_production_override =
            phobos_read(|| audio_visual.read_phobos_nullable_int("PoseDir.Production", None));
        let pose_dir_field_override =
            phobos_read(|| audio_visual.read_phobos_nullable_int("PoseDir.Field", None));
        let aircraft_docking_dir_default_to_pose_dir = phobos_read(|| {
            audio_visual.read_bool(
                "AircraftDockingDir.DefaultToPoseDir",
                defaults.aircraft_docking_dir_default_to_pose_dir,
            )
        });
        // Phobos `RulesExt` `[AudioVisual] RadialIndicatorVisibility=`,
        // default Allies. A stock game authors no key and keeps its own-ring
        // presentation through the Phobos switch in the presentation query.
        let radial_indicator_visibility = phobos_read(|| {
            read_affected_house(
                audio_visual,
                "RadialIndicatorVisibility",
                defaults.radial_indicator_visibility,
            )
        });
        let deploy_dir = audio_visual
            .read_int("DeployDir", defaults.deploy_dir >> 5)
            .wrapping_shl(5);
        let condition_yellow_native = audio_visual.read_double("ConditionYellow", 0.5);
        // `TerrainTypeExt`'s global inputs: `ConditionYellow.Terrain` is a
        // Phobos Nullable<double>, and the four passability/build defaults are
        // Phobos `Valueable<bool>` reads in `RulesExt::LoadAfterTypeData`.
        let condition_yellow_terrain_native = phobos_read(|| {
            audio_visual.read_phobos_nullable_double("ConditionYellow.Terrain", None)
        });
        let tibtree_is_passable_native = phobos_read(|| {
            ini.section_or_empty("General")
                .read_bool("Tibtree.IsPassable", false)
        });
        let terrain_is_passable_native = phobos_read(|| {
            ini.section_or_empty("General")
                .read_bool("Terrain.IsPassable", false)
        });
        let tibtree_can_be_built_on_native = phobos_read(|| {
            ini.section_or_empty("General")
                .read_bool("Tibtree.CanBeBuiltOn", false)
        });
        let terrain_can_be_built_on_native = phobos_read(|| {
            ini.section_or_empty("General")
                .read_bool("Terrain.CanBeBuiltOn", false)
        });
        let condition_red_native = audio_visual.read_double("ConditionRed", defaults.condition_red);
        // Fixed-catalog IDs are read by the retained native Process owner;
        // this scalar projection alone has no catalog or sound-name reader.
        let bomb_ticking_sound = defaults.bomb_ticking_sound.clone();
        let bomb_attach_sound = defaults.bomb_attach_sound.clone();
        let ally_reveal = audio_visual.read_bool("AllyReveal", defaults.ally_reveal);
        let psychic_reveal_activate_sound = defaults.psychic_reveal_activate_sound.clone();
        self.message_delay_minutes = message_delay_minutes;
        self.savour_delay_minutes = savour_delay_minutes;
        self.pose_dir = pose_dir;
        self.pose_dir_production_override = pose_dir_production_override;
        self.pose_dir_field_override = pose_dir_field_override;
        self.aircraft_docking_dir_default_to_pose_dir = aircraft_docking_dir_default_to_pose_dir;
        self.radial_indicator_visibility = radial_indicator_visibility;
        self.deploy_dir = deploy_dir;
        self.iq_production = iq_production;
        self.iq_harvester = iq_harvester;
        self.iq_super_weapons = iq_super_weapons;
        self.condition_yellow = condition_yellow_native;
        self.condition_yellow_terrain = condition_yellow_terrain_native;
        self.tibtree_is_passable = tibtree_is_passable_native;
        self.terrain_is_passable = terrain_is_passable_native;
        self.tibtree_can_be_built_on = tibtree_can_be_built_on_native;
        self.terrain_can_be_built_on = terrain_can_be_built_on_native;
        self.condition_red = condition_red_native;
        self.bomb_ticking_sound = bomb_ticking_sound;
        self.bomb_attach_sound = bomb_attach_sound;
        self.ally_reveal = ally_reveal;
        self.psychic_reveal_activate_sound = psychic_reveal_activate_sound;
        self.default_landing_anim = default_landing_anim;
        self.default_landing_anim_dropship = default_landing_anim_dropship;
        self.default_landing_anim_carryall = default_landing_anim_carryall;
    }

    fn read_combat_ai_and_late_audiovisual(
        &mut self,
        ini: &IniFile,
        audio_visual: &IniSection,
        defaults: &Self,
    ) {
        // RulesProcess668F36 reaches ReadCombatDamage66BBB0 independently of
        // ReadGeneral too; it gates on its own section only.
        let psychic_reveal_radius = ini
            .section_or_empty("CombatDamage")
            .read_int("PsychicRevealRadius", defaults.psychic_reveal_radius);
        // Rules ReadAI6739E5..673A31 is independent of ReadGeneral.
        // Constructor66760E..66761E supplies PathDelay0.016 and blockage60.
        let ai = ini.section_or_empty("AI");
        let paranoid = ai.read_bool("Paranoid", defaults.paranoid);
        // Phobos `RulesExt::ExtData::LoadBeforeTypeData` reads these six
        // `[AI]` keys beside Paranoid; each one's presence is a Phobos input.
        let ai_auto_deploy_mcv =
            phobos_read(|| ai.read_bool("AIAutoDeployMCV", defaults.ai_auto_deploy_mcv));
        let ai_set_base_center =
            phobos_read(|| ai.read_bool("AISetBaseCenter", defaults.ai_set_base_center));
        let ai_bias_spawn_cell =
            phobos_read(|| ai.read_bool("AIBiasSpawnCell", defaults.ai_bias_spawn_cell));
        let ai_forbid_con_yard =
            phobos_read(|| ai.read_bool("AIForbidConYard", defaults.ai_forbid_con_yard));
        let ai_node_walls_only =
            phobos_read(|| ai.read_bool("AINodeWallsOnly", defaults.ai_node_walls_only));
        let ai_clean_wall_node =
            phobos_read(|| ai.read_bool("AICleanWallNode", defaults.ai_clean_wall_node));
        // RulesProcess668EC0 reaches 671EA0 independently of ReadGeneral too.
        let allies_allowed = ini
            .section_or_empty("MultiplayerDialogSettings")
            .read_bool("AlliesAllowed", defaults.allies_allowed);
        let ally_change_allowed = ini
            .section_or_empty("MultiplayerDialogSettings")
            .read_bool("AllyChangeAllowed", defaults.ally_change_allowed);
        let attack_delay = ai.read_double("AttackDelay", defaults.attack_delay);
        let path_delay = ai.read_double("PathDelay", defaults.path_delay);
        let blockage_path_delay_ticks =
            ai.read_int("BlockagePathDelay", defaults.blockage_path_delay_ticks);
        let power_surplus = ai.read_int("PowerSurplus", defaults.power_surplus);
        // Phobos `RulesExt::ExtData::LoadBeforeTypeData` (src/Ext/Rules/Body.cpp
        // at c783774a) reads these from hook 0x00679A15 in
        // `RulesClass::ReadTypeData`, which `Process` runs for every Rules pass.
        // Its `Read<bool, 1>` gives the stock reader's verdict, except that a
        // first comma piece of 128 bytes or more keeps the value.
        let enable_power_surplus =
            phobos_read(|| ai.read_bool("EnablePowerSurplus", defaults.enable_power_surplus));
        let power_surplus_scale_to_drain_amount = phobos_read(|| {
            ai.read_phobos_int(
                "PowerSurplus.ScaleToDrainAmount",
                defaults.power_surplus_scale_to_drain_amount,
            )
        });
        // ReadAudioVisual66B673..66B74E belongs to the retained Process
        // owner; a final merged INI cannot reproduce omitted-key defaults.
        let extra_unit_light = defaults.extra_unit_light;
        let extra_infantry_light = defaults.extra_infantry_light;
        let extra_aircraft_light = defaults.extra_aircraft_light;
        // Phobos `RulesExt` reads these `[AudioVisual]` keys independently of
        // RulesClass's `[General]` gate.
        let color_add_use_8bit_rgb = phobos_read(|| {
            audio_visual.read_bool("ColorAddUse8BitRGB", defaults.color_add_use_8bit_rgb)
        });
        let aircraft_level_light_multiplier = phobos_read(|| {
            audio_visual.read_phobos_double(
                "AircraftLevelLightMultiplier",
                defaults.aircraft_level_light_multiplier,
            )
        });
        let jumpjet_level_light_multiplier = phobos_read(|| {
            audio_visual.read_phobos_double(
                "JumpjetLevelLightMultiplier",
                defaults.jumpjet_level_light_multiplier,
            )
        });
        let airstrike_line_color = phobos_read(|| {
            audio_visual.read_phobos_color("AirstrikeLineColor", defaults.airstrike_line_color)
        });
        let airstrike_line_z_adjust = phobos_read(|| {
            audio_visual.read_ares_int("AirstrikeLineZAdjust", defaults.airstrike_line_z_adjust)
        });
        // Phobos `RulesExt` seeds every TechnoType constructor from these two
        // `[AudioVisual]` offsets; the per-type Ares reads override them.
        let phobos_lepton_mind_control_offset = phobos_read(|| {
            audio_visual.read_phobos_int(
                "LeptonMindControlOffset",
                defaults.phobos_lepton_mind_control_offset,
            )
        });
        let phobos_mind_control_ring_offset = phobos_read(|| {
            audio_visual.read_phobos_int(
                "MindControlRingOffset",
                defaults.phobos_mind_control_ring_offset,
            )
        });
        // Phobos PipScale globals are `[AudioVisual]` reads, independent of
        // ReadGeneral, so they bind before the missing-[General] return too.
        let pip_generic_size = phobos_read(|| {
            audio_visual.read_phobos_int_pair("Pips.Generic.Size", defaults.pip_generic_size)
        });
        let pip_generic_buildings_size = phobos_read(|| {
            audio_visual.read_phobos_int_pair(
                "Pips.Generic.Buildings.Size",
                defaults.pip_generic_buildings_size,
            )
        });
        let pip_ammo_size = phobos_read(|| {
            audio_visual.read_phobos_int_pair("Pips.Ammo.Size", defaults.pip_ammo_size)
        });
        let pip_ammo_buildings_size = phobos_read(|| {
            audio_visual
                .read_phobos_int_pair("Pips.Ammo.Buildings.Size", defaults.pip_ammo_buildings_size)
        });
        let pip_tiberiums_frames = phobos_read(|| {
            audio_visual
                .read_phobos_int_list("Pips.Tiberiums.Frames")
                .unwrap_or_else(|| defaults.pip_tiberiums_frames.clone())
        });
        let pip_tiberiums_empty_frame = phobos_read(|| {
            audio_visual.read_phobos_int(
                "Pips.Tiberiums.EmptyFrame",
                defaults.pip_tiberiums_empty_frame,
            )
        });
        let pip_tiberiums_display_order = phobos_read(|| {
            audio_visual
                .read_phobos_int_list("Pips.Tiberiums.DisplayOrder")
                .unwrap_or_else(|| defaults.pip_tiberiums_display_order.clone())
        });
        let pip_tiberiums_weed_frame = phobos_read(|| {
            audio_visual.read_phobos_int(
                "Pips.Tiberiums.WeedFrame",
                defaults.pip_tiberiums_weed_frame,
            )
        });
        let pip_tiberiums_weed_empty_frame = phobos_read(|| {
            audio_visual.read_phobos_int(
                "Pips.Tiberiums.WeedEmptyFrame",
                defaults.pip_tiberiums_weed_empty_frame,
            )
        });
        let mut ice = defaults.ice.clone();
        ice.read_audio_visual(audio_visual);
        self.ice = ice;
        self.path_delay = path_delay;
        self.attack_delay = attack_delay;
        self.blockage_path_delay_ticks = blockage_path_delay_ticks;
        self.power_surplus = power_surplus;
        self.enable_power_surplus = enable_power_surplus;
        self.power_surplus_scale_to_drain_amount = power_surplus_scale_to_drain_amount;
        self.allies_allowed = allies_allowed;
        self.ally_change_allowed = ally_change_allowed;
        self.paranoid = paranoid;
        self.ai_auto_deploy_mcv = ai_auto_deploy_mcv;
        self.ai_set_base_center = ai_set_base_center;
        self.ai_bias_spawn_cell = ai_bias_spawn_cell;
        self.ai_forbid_con_yard = ai_forbid_con_yard;
        self.ai_node_walls_only = ai_node_walls_only;
        self.ai_clean_wall_node = ai_clean_wall_node;
        self.psychic_reveal_radius = psychic_reveal_radius;
        self.extra_unit_light = extra_unit_light;
        self.extra_infantry_light = extra_infantry_light;
        self.extra_aircraft_light = extra_aircraft_light;
        self.aircraft_level_light_multiplier = aircraft_level_light_multiplier;
        self.jumpjet_level_light_multiplier = jumpjet_level_light_multiplier;
        self.color_add_use_8bit_rgb = color_add_use_8bit_rgb;
        self.airstrike_line_color = airstrike_line_color;
        self.airstrike_line_z_adjust = airstrike_line_z_adjust;
        self.phobos_lepton_mind_control_offset = phobos_lepton_mind_control_offset;
        self.phobos_mind_control_ring_offset = phobos_mind_control_ring_offset;
        self.pip_generic_size = pip_generic_size;
        self.pip_generic_buildings_size = pip_generic_buildings_size;
        self.pip_ammo_size = pip_ammo_size;
        self.pip_ammo_buildings_size = pip_ammo_buildings_size;
        self.pip_tiberiums_frames = pip_tiberiums_frames;
        self.pip_tiberiums_empty_frame = pip_tiberiums_empty_frame;
        self.pip_tiberiums_display_order = pip_tiberiums_display_order;
        self.pip_tiberiums_weed_frame = pip_tiberiums_weed_frame;
        self.pip_tiberiums_weed_empty_frame = pip_tiberiums_weed_empty_frame;
    }

    fn read_general_core_and_combat_fields(
        &mut self,
        ini: &IniFile,
        general: &IniSection,
        combat_damage: &IniSection,
        audio_visual: &IniSection,
        ai: &IniSection,
        defaults: &Self,
    ) {
        // Slots 3/4/6..10 are RulesClass pointers the ordered Rules processor
        // publishes (`rules_type_references`).
        self.infantry_death_anims[5] = Some(
            ini.section("Animations")
                .and_then(|section| section.registry_ids().get(1).copied())
                .filter(|name| !name.is_empty())
                .unwrap_or("ELECTRO")
                .to_string(),
        );
        // [General] damage-Spark spawn probabilities (verified ctor defaults
        // 0.02/0.01; stock INI omits them). Raw doubles, not percentages.
        let condition_red_spark_prob: f64 =
            general.read_double("ConditionRedSparkingProbability", 0.02);
        let condition_yellow_spark_prob: f64 =
            general.read_double("ConditionYellowSparkingProbability", 0.01);
        self.ice.read_general(general);
        self.allow_deploy_controlled_mcv = phobos_read(|| {
            general.read_bool(
                "AllowDeployControlledMCV",
                defaults.allow_deploy_controlled_mcv,
            )
        });
        self.aircraft_weapon_kick_out_passengers = phobos_read(|| {
            general.read_bool(
                "AircraftWeapon.KickOutPassengers",
                defaults.aircraft_weapon_kick_out_passengers,
            )
        });
        self.max_waypoint_path_length =
            general.read_int("MaxWaypointPathLength", defaults.max_waypoint_path_length);
        self.flash_frame_time = general.read_int("FlashFrameTime", defaults.flash_frame_time);
        self.weed_capacity = general.read_int("WeedCapacity", defaults.weed_capacity);
        self.veinhole_growth_rate =
            general.read_int("VeinholeGrowthRate", defaults.veinhole_growth_rate);
        self.veinhole_shrink_rate =
            general.read_int("VeinholeShrinkRate", defaults.veinhole_shrink_rate);
        self.max_veinhole_growth =
            general.read_int("MaxVeinholeGrowth", defaults.max_veinhole_growth);
        self.vein_damage = general.read_int("VeinDamage", defaults.vein_damage);
        self.veinhole_type_class = {
            let name =
                general.read_string("VeinholeTypeClass", &defaults.veinhole_type_class, 0x100);
            if name.is_empty() {
                defaults.veinhole_type_class.clone()
            } else {
                name
            }
        };
        self.veinhole_warhead = {
            let name = combat_damage.read_string("VeinholeWarhead", "", 0x100);
            (!name.is_empty()).then_some(name)
        };
        self.vein_attack = {
            let name = audio_visual.read_string("VeinAttack", "", 0x100);
            (!name.is_empty()).then_some(name)
        };
        self.radar_combat_flash_time =
            general.read_int("RadarCombatFlashTime", defaults.radar_combat_flash_time);
        self.crater_level = general.read_int("CraterLevel", defaults.crater_level);
        self.scroll_multiplier =
            audio_visual.read_double("ScrollMultiplier", defaults.scroll_multiplier);
        self.condition_red_sparking_probability = condition_red_spark_prob;
        self.condition_yellow_sparking_probability = condition_yellow_spark_prob;
        self.condition_red_spark_threshold = unit_draw_threshold(condition_red_spark_prob);
        self.condition_yellow_spark_threshold = unit_draw_threshold(condition_yellow_spark_prob);
        self.dumb_my_effectiveness_coefficient = general.read_double(
            "DumbMyEffectivenessCoefficient",
            defaults.dumb_my_effectiveness_coefficient,
        );
        self.dumb_target_effectiveness_coefficient = general.read_double(
            "DumbTargetEffectivenessCoefficient",
            defaults.dumb_target_effectiveness_coefficient,
        );
        self.dumb_target_special_threat_coefficient = general.read_double(
            "DumbTargetSpecialThreatCoefficient",
            defaults.dumb_target_special_threat_coefficient,
        );
        self.dumb_target_strength_coefficient = general.read_double(
            "DumbTargetStrengthCoefficient",
            defaults.dumb_target_strength_coefficient,
        );
        self.dumb_target_distance_coefficient = general.read_double(
            "DumbTargetDistanceCoefficient",
            defaults.dumb_target_distance_coefficient,
        );
        // The ordered processor owns these current-default reads.
        self.threat_coefficient_defaults = defaults.threat_coefficient_defaults;
        self.enemy_house_threat_bonus =
            general.read_double("EnemyHouseThreatBonus", defaults.enemy_house_threat_bonus);
        self.threat_per_occupant =
            general.read_int("ThreatPerOccupant", defaults.threat_per_occupant);
        // The ordered Rules processor publishes this and the other
        // RulesClass Type pointers and lists (`rules_type_references`).
        self.dead_bodies = defaults.dead_bodies.clone();
        // Passive-scan cadence, in frames. Both keys are present in stock
        // rulesmd.ini with exactly the constructor defaults (27 / 36); read
        // them rather than hardcoding so a mod's values take effect.
        self.normal_targeting_delay =
            general.read_int("NormalTargetingDelay", defaults.normal_targeting_delay);
        self.guard_area_targeting_delay = general.read_int(
            "GuardAreaTargetingDelay",
            defaults.guard_area_targeting_delay,
        );
        // Phobos `RulesExt::ExtData::LoadFromINIFile` reads the six
        // `AI*`/`Player*` delays and the two distribution switches from
        // `[General]`; each key's presence is a Phobos input.
        self.targeting_delays = phobos_read(|| TargetingDelayGlobals::read(general));
        self.veteran_sight = general.read_double("VeteranSight", defaults.veteran_sight);
        self.veteran_combat = general.read_double("VeteranCombat", defaults.veteran_combat);
        self.veteran_speed = general.read_double("VeteranSpeed", defaults.veteran_speed);
        self.veteran_rof = general.read_double("VeteranROF", defaults.veteran_rof);
        self.game_speed_bias = general.read_double("GameSpeedBias", defaults.game_speed_bias);
        self.veteran_armor = general.read_double("VeteranArmor", 1.0);
        self.curley_shuffle = general.read_bool("CurleyShuffle", defaults.curley_shuffle);
        // ext173 reads it with the current byte as default into
        // `Rules+0x641` (`0xC2D132..0xC2D151`, `ReadBooleanByte 0x5295F0`).
        self.enable_ai_build_limitation = crate::rules::npatch_switch::npatch_read(|| {
            general.read_bool(
                "EnableAIBuildLimitation",
                defaults.enable_ai_build_limitation,
            )
        });
        // NPSE reads it with the current field as default into Rules+0x2D
        // (C30303..C3031A); the constructor's 66569B store leaves 0. NPExt
        // ext173 reads its name of the same global switch into Rules+0x640
        // (reader C2BDDA..C2BDE7, gate C2D482), so an absent or unparsable
        // NPSE value falls through to that name.
        self.disable_parallel_ai_queues = crate::rules::npatch_switch::npatch_read(|| {
            general.read_bool(
                "DisableParallelAIQueues",
                general
                    .read_bool_value("DisableAIParallelProduction")
                    .unwrap_or(defaults.disable_parallel_ai_queues),
            )
        });
        self.repair_rate_minutes = general.read_double("RepairRate", defaults.repair_rate_minutes);
        // `RulesClass+0x30/+0x34/+0x38/+0x3C`, read by the General reader at
        // `0x0066D530`. ReadInt66E6F3/70D/727/740 retains each current
        // field, initially constructor1000/1/1000/1, without a clamp.
        self.self_heal_infantry_frames =
            general.read_int("SelfHealInfantryFrames", defaults.self_heal_infantry_frames);
        self.self_heal_infantry_amount =
            general.read_int("SelfHealInfantryAmount", defaults.self_heal_infantry_amount);
        self.self_heal_unit_frames =
            general.read_int("SelfHealUnitFrames", defaults.self_heal_unit_frames);
        self.self_heal_unit_amount =
            general.read_int("SelfHealUnitAmount", defaults.self_heal_unit_amount);
        // Phobos `RulesExt` reads these from `[General]`; the caps are
        // Nullable<int>, so an absent key has no cap and a set value is
        // clamped to 1 only at use.
        self.infantry_gain_self_heal_cap = phobos_read(|| {
            general.read_phobos_nullable_int(
                "InfantryGainSelfHealCap",
                defaults.infantry_gain_self_heal_cap,
            )
        });
        self.units_gain_self_heal_cap = phobos_read(|| {
            general
                .read_phobos_nullable_int("UnitsGainSelfHealCap", defaults.units_gain_self_heal_cap)
        });
        self.gain_self_heal_allow_multiplay_passive = phobos_read(|| {
            general.read_bool(
                "GainSelfHealAllowMultiplayPassive",
                defaults.gain_self_heal_allow_multiplay_passive,
            )
        });
        self.gain_self_heal_from_player_control = phobos_read(|| {
            general.read_bool(
                "GainSelfHealFromPlayerControl",
                defaults.gain_self_heal_from_player_control,
            )
        });
        self.gain_self_heal_from_allies = phobos_read(|| {
            general.read_bool(
                "GainSelfHealFromAllies",
                defaults.gain_self_heal_from_allies,
            )
        });
        self.explodes_kill_passengers = phobos_read(|| {
            general.read_bool("Explodes.KillPassengers", defaults.explodes_kill_passengers)
        });
        self.explodes_during_buildup = phobos_read(|| {
            general.read_bool("Explodes.DuringBuildup", defaults.explodes_during_buildup)
        });
        self.parasite_allow_water_exit =
            phobos_read(|| general.read_phobos_nullable_bool("Parasite.AllowWaterExit", None));
        self.parasite_grapple_anim = None;
        self.crush_slowdown_multiplier =
            phobos_read(|| general.read_phobos_nullable_double("CrushSlowdownMultiplier", None));
        self.skip_crush_slowdown =
            phobos_read(|| general.read_phobos_nullable_bool("SkipCrushSlowdown", None));
        // Phobos reads these Point2D values from `[AudioVisual]`.
        self.self_heal_pips_infantry = phobos_read(|| {
            audio_visual
                .read_phobos_int_pair("Pips.SelfHeal.Infantry", defaults.self_heal_pips_infantry)
        });
        self.self_heal_pips_units = phobos_read(|| {
            audio_visual.read_phobos_int_pair("Pips.SelfHeal.Units", defaults.self_heal_pips_units)
        });
        self.self_heal_pips_buildings = phobos_read(|| {
            audio_visual
                .read_phobos_int_pair("Pips.SelfHeal.Buildings", defaults.self_heal_pips_buildings)
        });
        self.self_heal_pips_infantry_offset = phobos_read(|| {
            audio_visual.read_phobos_int_pair(
                "Pips.SelfHeal.Infantry.Offset",
                defaults.self_heal_pips_infantry_offset,
            )
        });
        self.self_heal_pips_units_offset = phobos_read(|| {
            audio_visual.read_phobos_int_pair(
                "Pips.SelfHeal.Units.Offset",
                defaults.self_heal_pips_units_offset,
            )
        });
        self.self_heal_pips_buildings_offset = phobos_read(|| {
            audio_visual.read_phobos_int_pair(
                "Pips.SelfHeal.Buildings.Offset",
                defaults.self_heal_pips_buildings_offset,
            )
        });
        self.veteran_ratio = general.read_double("VeteranRatio", VETERAN_RATIO_DEFAULT);
        self.veteran_cap = general.read_double("VeteranCap", VETERAN_CAP_DEFAULT);
        self.computer_base_defense_response = ai.read_int(
            "ComputerBaseDefenseResponse",
            defaults.computer_base_defense_response,
        );
        // Signed [General] binding for native Rules+0xE48. The verified
        // report establishes default 5 and active-retail override 3.
        self.maximum_building_placement_failures = general.read_int(
            "MaximumBuildingPlacementFailures",
            defaults.maximum_building_placement_failures,
        );
        self.placement_delay = general.read_double("PlacementDelay", defaults.placement_delay);
        self.campaign_money_delta_easy =
            general.read_int("CampaignMoneyDeltaEasy", defaults.campaign_money_delta_easy);
        self.campaign_money_delta_hard =
            general.read_int("CampaignMoneyDeltaHard", defaults.campaign_money_delta_hard);
        self.ai_alternate_production_credit_cutoff = general.read_int(
            "AIAlternateProductionCreditCutoff",
            defaults.ai_alternate_production_credit_cutoff,
        );
        self.ai_restrict_replace_time =
            general.read_int("AIRestrictReplaceTime", defaults.ai_restrict_replace_time);
        self.team_delays = general.read_int_list("TeamDelays").unwrap_or_default();
        self.total_ai_team_cap = general.read_int_list("TotalAITeamCap").unwrap_or_default();
        self.minimum_ai_defensive_teams = general
            .read_int_list("MinimumAIDefensiveTeams")
            .unwrap_or_default();
        self.maximum_ai_defensive_teams = general
            .read_int_list("MaximumAIDefensiveTeams")
            .unwrap_or_default();
        self.use_min_defense_rule =
            general.read_bool("UseMinDefenseRule", defaults.use_min_defense_rule);
        self.fill_earliest_team_probability = general
            .read_int_list("FillEarliestTeamProbability")
            .unwrap_or_default();
        self.dissolve_unfilled_team_delay = general.read_int(
            "DissolveUnfilledTeamDelay",
            defaults.dissolve_unfilled_team_delay,
        );
        self.ai_safe_distance = general.read_int("AISafeDistance", defaults.ai_safe_distance);
        self.ai_trigger_success_weight_delta = general.read_double_bits(
            "AITriggerSuccessWeightDelta",
            defaults.ai_trigger_success_weight_delta,
        );
        self.ai_trigger_failure_weight_delta = general.read_double_bits(
            "AITriggerFailureWeightDelta",
            defaults.ai_trigger_failure_weight_delta,
        );
        self.ai_trigger_track_record_coefficient = general.read_double_bits(
            "AITriggerTrackRecordCoefficient",
            defaults.ai_trigger_track_record_coefficient,
        );
        self.harvesters_per_refinery = general
            .read_int_list("HarvestersPerRefinery")
            .unwrap_or_default();
        self.ai_minor_super_ready_percent = general.read_double_to_float(
            "AIMinorSuperReadyPercent",
            defaults.ai_minor_super_ready_percent,
        );
        self.base_defense_delay_minutes =
            general.read_double("BaseDefenseDelay", defaults.base_defense_delay_minutes);
        self.suspend_priority = general.read_int("SuspendPriority", defaults.suspend_priority);
        self.suspend_delay_minutes =
            general.read_double("SuspendDelay", defaults.suspend_delay_minutes);
        self.leptons_per_sight_increase = general.read_int("LeptonsPerSightIncrease", 0);
        self.gap_radius = general.read_int("GapRadius", 10);
        self.reveal_by_height = general.read_bool("RevealByHeight", true);
        self.spy_sat_passes = general.read_bool("SpySatPasses", false);
    }

    fn read_general_economy_and_building_fields(
        &mut self,
        general: &IniSection,
        combat_damage: &IniSection,
        audio_visual: &IniSection,
        defaults: &Self,
    ) {
        self.comp_easy_bonus = defaults.comp_easy_bonus;
        // Saturating: an out-of-range literal scans as infinity.
        self.tunnel_speed =
            SimFixed::saturating_from_num(general.read_double("TunnelSpeed", 1.0) as f32);
        self.subterranean_height = phobos_read(|| general.read_int("SubterraneanHeight", -0x100));
        self.subterranean_speed =
            phobos_read(|| general.read_speed_double("SubterraneanSpeed", 19));
        self.flight_level = general.read_int("FlightLevel", 500);
        self.extended_aircraft_missions =
            phobos_read(|| general.read_bool("ExtendedAircraftMissions", false));
        self.extended_aircraft_missions_unland_damage =
            phobos_read(|| general.read_int("ExtendedAircraftMissions.UnlandDamage", -1));
        self.aircraft_spawn_from_edge =
            phobos_read(|| read_phobos_edge_value(general, "AircraftSpawnFromEdge"));
        self.aircraft_retreat_to_edge =
            phobos_read(|| read_phobos_edge_value(general, "AircraftRetreatToEdge"));
        self.attacking_aircraft_sight_range = general.read_int(
            "AttackingAircraftSightRange",
            defaults.attacking_aircraft_sight_range,
        );
        // ReadGeneral 0x0066EDC5..0x0066EE83 reads these into their
        // fields with the current value as default (%-aware ReadDouble).
        self.hover_height = general.read_int("HoverHeight", defaults.hover_height);
        self.hover_bob = general.read_double_bits("HoverBob", defaults.hover_bob);
        self.hover_boost = general.read_double_bits("HoverBoost", defaults.hover_boost);
        self.hover_acceleration =
            general.read_double_bits("HoverAcceleration", defaults.hover_acceleration);
        self.hover_brake = general.read_double_bits("HoverBrake", defaults.hover_brake);
        self.hover_dampen = general.read_double_bits("HoverDampen", defaults.hover_dampen);
        self.paradrop_radius = general.read_int("ParadropRadius", 1024);
        self.paradrop_mission = phobos_read(|| {
            general.read_phobos_mission("ParadropMission", defaults.paradrop_mission)
        });
        self.ai_paradrop_mission = phobos_read(|| {
            general.read_phobos_mission("AIParadropMission", defaults.ai_paradrop_mission)
        });
        self.paradrop_delay =
            phobos_read(|| general.read_phobos_int("ParadropDelay", defaults.paradrop_delay));
        self.paradrop_end_delay = phobos_read(|| {
            general.read_phobos_int("ParadropEndDelay", defaults.paradrop_end_delay)
        });
        self.parachute_shp = defaults.parachute_shp.clone();
        // The ordered RulesTypeReferences owner publishes the retained
        // NPSE ReadGeneral pointer (C31005..C31017), like Parachute.
        self.vehicle_parachute = defaults.vehicle_parachute.clone();
        self.amer_paradrop = ParadropList::read_counts(general, "AmerParaDropNum");
        self.ally_paradrop = ParadropList::read_counts(general, "AllyParaDropNum");
        self.sov_paradrop = ParadropList::read_counts(general, "SovParaDropNum");
        self.yuri_paradrop = ParadropList::read_counts(general, "YuriParaDropNum");
        // The processed RulesClass vector is authoritative.
        self.anim_to_infantry = Vec::new();
        self.base_unit_types = defaults.base_unit_types.clone();
        self.multiplayer_ai_cm = general
            .read_int_list("MultiplayerAICM")
            .unwrap_or_else(|| defaults.multiplayer_ai_cm.clone());
        // The retained RulesClass vector is projected after all passes.
        self.ai_hate_delays = defaults.ai_hate_delays.clone();
        self.pad_aircraft_types = defaults.pad_aircraft_types.clone();
        self.separate_aircraft = general.read_bool("SeparateAircraft", defaults.separate_aircraft);
        // Only the ordered Process projection binds these references/reads.
        self.drop_zone_anim = defaults.drop_zone_anim.clone();
        self.drop_zone_radius = defaults.drop_zone_radius;
        self.growth_rate_minutes = general.read_double("GrowthRate", 2.0) as f32;
        // Published from the retained General pass owner.
        self.attack_cursor_on_disguise = defaults.attack_cursor_on_disguise;
        self.allow_shrouded_subterannean_moves = defaults.allow_shrouded_subterannean_moves;
        // Filled from the native ordered TerrainType list owner after
        // processing, including allocation/none-token/retention semantics.
        self.default_mirage_disguises = Vec::new();
        self.infantry_disguises = Default::default();
        self.secret_lab_choices = Default::default();
        // Rules671D80: signed ReadInt, constructor665650 defaults0.
        self.infantry_blink_disguise_time = general.read_int("InfantryBlinkDisguiseTime", 0);
        self.tree_targeting = combat_damage.read_bool("TreeTargeting", false);
        // The ordered General owner retains this across Type resets and
        // projects it before Terrain parsing; this is only the ctor value.
        self.tree_strength = defaults.tree_strength;
        self.cloaking_stages = general.read_int("CloakingStages", 9);
        self.no_alpha_image_on_buildup = phobos_read(|| {
            audio_visual.read_bool("NoAlphaImageOnBuildup", defaults.no_alpha_image_on_buildup)
        });
        self.cloak_delay_frames = (general.read_double("CloakDelay", 0.0) * 900.0)
            .trunc()
            .clamp(i32::MIN as f64, i32::MAX as f64) as i32;
        // RulesClass::ReadAudioVisual @ 0x006691E0 resolves CloakSound into
        // RulesClass+0x6A0. Retain the name at the data boundary; an absent
        // or empty key leaves the native invalid-index/no-play behavior.
        self.cloak_sound = audio_visual
            .read_name("CloakSound", 0x80)
            .map(str::to_owned);
        self.ares_decloak_sound = None;
        // The fixed SOUNDMD binder resolves Rules+0x274 as a Voc index.
        // Keep the constructor's invalid index until that owner binds it.
        self.leave_bio_reactor_sound = None;
        self.enter_bio_reactor_sound = None;
        self.enter_grinder_sound = None;
        // The fixed SOUNDMD binder resolves Rules+0x228/+0x22C as Voc
        // indexes; keep the constructor's invalid index until it binds them.
        self.upgrade_veteran_sound = None;
        self.upgrade_elite_sound = None;
        self.slaves_free_sound = audio_visual
            .read_name("SlavesFreeSound", 0x80)
            .map(str::to_owned);
        self.crate_money_sound = audio_visual
            .read_name("CrateMoneySound", 0x80)
            .map(str::to_owned);
        self.crate_reveal_sound = audio_visual
            .read_name("CrateRevealSound", 0x80)
            .map(str::to_owned);
        self.crate_fire_sound = audio_visual
            .read_name("CrateFireSound", 0x80)
            .map(str::to_owned);
        self.crate_armour_sound = audio_visual
            .read_name("CrateArmourSound", 0x80)
            .map(str::to_owned);
        self.crate_speed_sound = audio_visual
            .read_name("CrateSpeedSound", 0x80)
            .map(str::to_owned);
        self.crate_unit_sound = audio_visual
            .read_name("CrateUnitSound", 0x80)
            .map(str::to_owned);
        self.crate_promote_sound = audio_visual
            .read_name("CratePromoteSound", 0x80)
            .map(str::to_owned);
        self.talk_bubble_time = defaults.talk_bubble_time;
        self.elite_flash_timer =
            audio_visual.read_int("EliteFlashTimer", defaults.elite_flash_timer);
        self.idle_action_frequency =
            audio_visual.read_double("IdleActionFrequency", defaults.idle_action_frequency);
        self.airstrike_abort_sound = None;
        self.airstrike_attack_voice = None;
        self.gate_sounds = [None, None];
        self.building_garrisoned_sound = audio_visual
            .read_name("BuildingGarrisonedSound", 0x80)
            .map(str::to_owned);
        self.building_abandoned_sound = None;
        self.sell_sound = audio_visual.read_name("SellSound", 0x80).map(str::to_owned);
        self.base_under_attack_sound = audio_visual
            .read_name("BaseUnderAttackSound", 0x80)
            .map(str::to_owned);
        self.building_die_sound = audio_visual
            .read_name("BuildingDieSound", 0x80)
            .map(str::to_owned);
        self.building_damage_sound = None;
        self.create_unit_sound = None;
        self.create_infantry_sound = None;
        self.create_aircraft_sound = None;
        self.disk_laser_charge_up = None;
        // `CCINIClass::ReadSoundList @ 0x00525430`: `ReadString(..., "",
        // buf, 0x80)` first (so the whole value is byte-cut and trimmed
        // once), then `strtok` on `","` (`0x00817F70`) with the tokens
        // left untrimmed. Resolution against the Voc registry
        // (`VocClass::FindPtrByName`, which drops unresolvable names) is
        // deferred to the app layer, where the registry lives.
        self.lightning_sounds = audio_visual
            .read_list("LightningSounds", 0x80)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_default();
        self.credit_ticks = audio_visual
            .read_list("CreditTicks", 0x80)
            .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
            .unwrap_or_default();
        self.storm_sound = audio_visual
            .read_name("StormSound", 0x80)
            .map(str::to_owned);
        // `RulesClass::ReadGeneral @ 0x0067107F` passes the field's own
        // current value as the default, so an absent key keeps the
        // constructor's `true` (see the field doc).
        self.lightning_print_text = general.read_bool("LightningPrintText", true);
        self.dig_sound = audio_visual.read_name("DigSound", 0x80).map(str::to_owned);
        // Published by the Rules processor's `Dig` pointer
        // (`rules_type_references`).
        self.dig_anim = None;
        self.webbed_infantry = None;
        self.nuke_take_off = defaults.nuke_take_off.clone();
        self.ai_super_defense_probability = general
            .read_int_list("AISuperDefenseProbability")
            .unwrap_or_default();
        self.ai_super_defense_distance = general.read_range("AISuperDefenseDistance", 10);
        self.ai_super_defense_frames =
            general.read_int("AISuperDefenseFrames", defaults.ai_super_defense_frames);
        self.phobos_ai_super_weapon_delay = phobos_read(|| {
            general.read_phobos_nullable_int(
                "AISuperWeaponDelay",
                defaults.phobos_ai_super_weapon_delay,
            )
        });
        self.ai_ion_cannon_values = AiIonCannonValues::read(general);
        self.psychic_dominator_activate_sound = audio_visual
            .read_name("PsychicDominatorActivateSound", 0x80)
            .map(str::to_owned);
    }

    fn read_general_audio_and_visual_fields(
        &mut self,
        general: &IniSection,
        audio_visual: &IniSection,
        defaults: &Self,
    ) {
        self.genetic_mutator_activate_sound = audio_visual
            .read_name("GeneticMutatorActivateSound", 0x80)
            .map(str::to_owned);
        // Constructor -1 until the fixed SOUNDMD catalog resolves it.
        self.spy_plane_camera = None;
        self.spy_plane_camera_frames =
            audio_visual.read_int("SpyPlaneCameraFrames", defaults.spy_plane_camera_frames);
        self.chute_sound = audio_visual
            .read_name("ChuteSound", 0x80)
            .map(str::to_owned);
        self.bunker_walls_down_sound = audio_visual
            .read_name("BunkerWallsDownSound", 0x80)
            .map(str::to_owned);
        self.bunker_walls_up_sound = audio_visual
            .read_name("BunkerWallsUpSound", 0x80)
            .map(str::to_owned);
        self.gui_main_button_sound = audio_visual
            .read_name("GUIMainButtonSound", 0x80)
            .map(str::to_owned);
        self.gui_move_in_sound = audio_visual
            .read_name("GUIMoveInSound", 0x80)
            .map(str::to_owned);
        self.gui_move_out_sound = audio_visual
            .read_name("GUIMoveOutSound", 0x80)
            .map(str::to_owned);
        self.shell_button_slide_sound = audio_visual
            .read_name("ShellButtonSlideSound", 0x80)
            .map(str::to_owned);
        // Native constructor -1; resolved by the fixed SOUNDMD binder.
        self.generic_click_sound = None;
        // Native constructor -1; resolved by the fixed SOUNDMD binder.
        self.guard_sound = None;
        self.stop_sound = None;
        self.radar_on = None;
        self.radar_off = None;
        self.movie_on = None;
        self.movie_off = None;
        self.spy_sat_activation_sound = None;
        self.spy_sat_deactivation_sound = None;
        self.start_planning_mode_sound = None;
        self.end_planning_mode_sound = None;
        self.add_planning_mode_command_sound = None;
        self.place_beacon_sound = None;
        self.scatter_sound = None;
        self.scold_sound = None;
        self.generic_beep_sound = audio_visual
            .read_name("GenericBeep", 0x80)
            .map(str::to_owned);
        self.gui_checkbox_sound = audio_visual
            .read_name("GUICheckboxSound", 0x80)
            .map(str::to_owned);
        self.ore_twinkle = defaults.ore_twinkle.clone();
        self.ore_twinkle_chance =
            audio_visual.read_int("OreTwinkleChance", defaults.ore_twinkle_chance);
        // ReadAudioVisual owns these independently of ReadGeneral.
        // The process projection supplies retained fixed Voc bindings.
        self.gui_build_sound = None;
        self.building_slam = None;
        self.building_drop = None;
        self.gui_tab_sound = None;
        // The fixed sound registry binds these readers below, including
        // current-ID retention through the actual Rules pass history.
        self.voice_ifv_repair = None;
        self.incoming_message_sound = None;
        self.message_char_typed_sound = None;
        self.system_error_sound = None;
        self.options_changed_sound = None;
        self.player_left_sound = None;
        self.player_joined_sound = None;
        self.game_forming_sound = None;
        self.game_closed_sound = None;
        // Projected from the retained AudioVisual pass after processing.
        self.shroud_grow = defaults.shroud_grow;
        self.shroud_rate = defaults.shroud_rate;
        self.fog_rate = defaults.fog_rate;
        self.speak_delay_minutes = audio_visual.read_double("SpeakDelay", 0.0);
        self.gui_combo_open_sound = audio_visual
            .read_name("GUIComboOpenSound", 0x80)
            .map(str::to_owned);
        self.gui_combo_close_sound = audio_visual
            .read_name("GUIComboCloseSound", 0x80)
            .map(str::to_owned);
        // Constructor -1 until the fixed SOUNDMD binder resolves each
        // reached ReadString128 value, including failed-read retention.
        self.gui_open_sound = None;
        self.gui_close_sound = None;
        // Float fields (`FSTP dword` at `0x0066B8B1`/`0x0066B8DB`),
        // saturating: an out-of-range literal scans as infinity.
        self.direct_rocking_coefficient =
            SimFixed::saturating_from_num(audio_visual.read_float("DirectRockingCoefficient", 1.5));
        self.fallback_coefficient =
            SimFixed::saturating_from_num(audio_visual.read_float("FallBackCoefficient", 0.1));
        // ChronoInSound/ChronoOutSound live in [AudioVisual], not [General].
        // No hardcoded fallback: a genuinely-absent key means no fallback
        // sound (silence), matching gamemd. Stock ships these keys present
        // (= ChronoMinerTeleport), so stock audio is unchanged.
        self.chrono_in_sound = audio_visual
            .read_name("ChronoInSound", 0x80)
            .map(str::to_owned);
        self.chrono_out_sound = audio_visual
            .read_name("ChronoOutSound", 0x80)
            .map(str::to_owned);
        self.time_warp_out_sound = None;
        self.time_warp_in_sound = None;
        self.cheer_sound = None;
        self.impact_water_sound = audio_visual
            .read_name("ImpactWaterSound", 0x80)
            .map(str::to_owned);
        self.impact_land_sound = audio_visual
            .read_name("ImpactLandSound", 0x80)
            .map(str::to_owned);
        // Constructor -1 until the fixed SOUNDMD catalog resolves it.
        self.sinking_sound = None;
        self.score_anim_sound = None;
        self.construction_sound = None;
        self.building_repaired_sound = None;
        self.warp_in = defaults.warp_in.clone();
        self.warp_out = defaults.warp_out.clone();
        self.warp_away = defaults.warp_away.clone();
        self.chrono_sparkle1 = defaults.chrono_sparkle1.clone();
        self.wake = defaults.wake.clone();
        self.small_fire = defaults.small_fire.clone();
        self.large_fire = defaults.large_fire.clone();
        self.wake_grapple = phobos_read(|| {
            general.read_phobos_nullable_with(
                "Wake.Grapple",
                defaults.wake_grapple.clone(),
                |raw| Some(raw.to_owned()),
            )
        });
        self.wake_sinking = phobos_read(|| {
            general.read_phobos_nullable_with(
                "Wake.Sinking",
                defaults.wake_sinking.clone(),
                |raw| Some(raw.to_owned()),
            )
        });
        self.walk_locomotor_makes_wake = phobos_read(|| {
            audio_visual.read_bool("WalkLocomotorMakesWake", defaults.walk_locomotor_makes_wake)
        });
        self.hover_locomotor_makes_wake = phobos_read(|| {
            audio_visual.read_bool(
                "HoverLocomotorMakesWake",
                defaults.hover_locomotor_makes_wake,
            )
        });
        self.drive_locomotor_makes_wake = phobos_read(|| {
            audio_visual.read_bool(
                "DriveLocomotorMakesWake",
                defaults.drive_locomotor_makes_wake,
            )
        });
        self.ship_locomotor_makes_wake = phobos_read(|| {
            audio_visual.read_bool("ShipLocomotorMakesWake", defaults.ship_locomotor_makes_wake)
        });
        self.move_flash = defaults.move_flash.clone();
        self.behind = defaults.behind.clone();
        self.damage_delay_minutes = general.read_double("DamageDelay", 1.0) as f32;
        self.spy_power_blackout = general.read_int("SpyPowerBlackout", defaults.spy_power_blackout);
        self.spy_money_steal_percent =
            general.read_double_to_float("SpyMoneyStealPercent", defaults.spy_money_steal_percent);
        self.damage_fire_types = defaults.damage_fire_types.clone();
        self.on_fire = defaults.on_fire.clone();
        self.barrel_particle = defaults.barrel_particle.clone();
        self.barrel_explode = defaults.barrel_explode.clone();
        self.barrel_debris = defaults.barrel_debris.clone();
        self.tiberium_short_scan = general.read_range("TiberiumShortScan", 0x600);
        self.tiberium_long_scan = general.read_range("TiberiumLongScan", 0x2000);
        self.buildup_time =
            general.read_double("BuildupTime", f64::from_bits(0x3FA9_9999_9999_999A));
        self.slave_miner_short_scan = general.read_range("SlaveMinerShortScan", 0x500);
        self.slave_miner_slave_scan = general.read_range("SlaveMinerSlaveScan", 0x1000);
        self.jumpjet_tilt = phobos_read(|| audio_visual.read_bool("JumpjetTilt", false));
        self.jumpjet_tilt_forward_accel_factor = phobos_read(|| {
            audio_visual.read_double("JumpjetTilt.ForwardAccelFactor", 1.0)
        });
        self.jumpjet_tilt_forward_speed_factor = phobos_read(|| {
            audio_visual.read_double("JumpjetTilt.ForwardSpeedFactor", 1.0)
        });
        self.jumpjet_tilt_sideways_rotation_factor = phobos_read(|| {
            audio_visual.read_double("JumpjetTilt.SidewaysRotationFactor", 1.0)
        });
        self.jumpjet_tilt_sideways_speed_factor = phobos_read(|| {
            audio_visual.read_double("JumpjetTilt.SidewaysSpeedFactor", 1.0)
        });
    }

    fn read_general_ai_and_gameplay_fields(&mut self, general: &IniSection, defaults: &Self) {
        // Published from the retained CombatDamage pass owner below.
        self.drain_money_frame_delay = defaults.drain_money_frame_delay;
        self.drain_money_amount = defaults.drain_money_amount;
        self.slave_miner_long_scan = general.read_range("SlaveMinerLongScan", 0x5000);
        self.slave_miner_scan_correction = general.read_range("SlaveMinerScanCorrection", 0x300);
        self.slave_miner_kick_frame_delay =
            general.read_int("SlaveMinerKickFrameDelay", 0x7FFF_FFFF);
        self.maximum_queued_objects = general.read_int("MaximumQueuedObjects", 5);
        self.building_production_queue = general.read_bool("BuildingProductionQueue", false);
        self.fix_original_bugs = general.read_bool("FixOriginalBugs", false);
        self.collapse_isolated_fences = general.read_bool("CollapseIsolatedFences", true);
        self.collapse_detached_bridges = general.read_bool("CollapseDetachedBridges", true);
        self.pause_uncaptured_tech_anims = general.read_bool("PauseUncapturedTechAnims", true);
        self.stop_sold_gattling_sound = general.read_bool("StopSoldGattlingSound", true);
        self.alternate_single_burst_unit_sides =
            general.read_bool_value("AlternateSingleBurstUnitSides");
        self.unselectable_spawned_aircraft = general.read_bool("UnselectableSpawnedAircraft", true);
        self.reset_scenario_screen_shake = general.read_bool("ResetScenarioScreenShake", true);
        self.clear_held_scroll_keys_on_pause =
            general.read_bool("ClearHeldScrollKeysOnPause", true);
        self.per_factory_queues = general.read_bool("PerFactoryQueues", false);
        self.astar_corridor = general.read_bool("AStarCorridor", defaults.astar_corridor);
        self.building_type_selectable =
            phobos_read(|| general.read_bool("BuildingTypeSelectable", false));
        self.ai_fire_sale = phobos_read(|| general.read_bool("AIFireSale", true));
        self.ai_fire_sale_delay = phobos_read(|| general.read_int("AIFireSaleDelay", 0));
        self.ai_all_to_hunt = phobos_read(|| general.read_bool("AIAllToHunt", true));
        self.gather_when_mcv_deploy =
            phobos_read(|| general.read_bool("GatherWhenMCVDeploy", true));
        self.unit_power_drain = phobos_read(|| general.read_bool("UnitPowerDrain", false));
        self.art_image_swap = phobos_read(|| general.read_bool("ArtImageSwap", false));
        self.damaged_speed = phobos_read(|| {
            crate::rules::phobos_damaged_speed::clamp_damaged_speed(general.read_phobos_double(
                "DamagedSpeed",
                f64::from_bits(crate::rules::phobos_damaged_speed::DEFAULT_DAMAGED_SPEED.bits()),
            ))
        });
        self.alternate_flh_on_turret = phobos_read(|| {
            general.read_bool("AlternateFLH.OnTurret", defaults.alternate_flh_on_turret)
        });
        self.alternate_flh_apply_vehicle = phobos_read(|| {
            general.read_bool(
                "AlternateFLH.ApplyVehicle",
                defaults.alternate_flh_apply_vehicle,
            )
        });
        self.harvester_too_far_distance = general.read_int("HarvesterTooFarDistance", 5);
        self.approach_target_stop_when_in_range = phobos_read(|| {
            let legacy = general.read_bool("AttackMove.StopWhenTargetAcquired", false);
            general.read_bool("ApproachTarget.StopWhenInRange", legacy)
        });
        self.approach_target_reset_multiplier =
            general.read_int("ApproachTargetResetMultiplier", 1);
        self.chrono_harv_too_far_distance = general.read_int("ChronoHarvTooFarDistance", 50);
        self.harvester_load_rate = general.read_int("HarvesterLoadRate", 2);
        self.harvester_dump_frames =
            dump_gate_frames(general.read_double("HarvesterDumpRate", 0.016));
        self.phobos_harvester_dump_amount =
            phobos_read(|| general.read_phobos_double("HarvesterDumpAmount", 0.0) as f32);
        self.phobos_storage_tiberium_index =
            phobos_read(|| general.read_phobos_int("Storage.TiberiumIndex", -1));
        self.phobos_harvester_scan_after_unload = phobos_read(|| {
            general
                .read_phobos_nullable_bool("HarvesterScanAfterUnload", Some(false))
                .unwrap_or(false)
        });
        self.phobos_building_radio_link_sync_owner =
            phobos_read(|| general.read_bool("BuildingRadioLink.SyncOwner", true));
        self.phobos_no_queue_up_to_enter = phobos_read(|| {
            general
                .read_phobos_nullable_bool("NoQueueUpToEnter", Some(false))
                .unwrap_or(false)
        });
        self.phobos_no_queue_up_to_enter_buildings =
            phobos_read(|| general.read_phobos_nullable_bool("NoQueueUpToEnter.Buildings", None));
        self.phobos_no_queue_up_to_enter_board_distance =
            phobos_read(|| general.read_phobos_int("NoQueueUpToEnter.BoardDistance", 384));
        self.phobos_no_queue_up_to_unload = phobos_read(|| {
            general
                .read_phobos_nullable_bool("NoQueueUpToUnload", Some(false))
                .unwrap_or(false)
        });
        self.phobos_no_queue_up_to_unload_buildings =
            phobos_read(|| general.read_phobos_nullable_bool("NoQueueUpToUnload.Buildings", None));
        self.chrono_delay = general.read_int("ChronoDelay", 60);
        self.chrono_reinf_delay = general.read_int("ChronoReinfDelay", 180);
        self.chrono_distance_factor = general.read_int("ChronoDistanceFactor", 48);
        self.chrono_trigger = general.read_bool("ChronoTrigger", true);
        self.chrono_minimum_delay = general.read_int("ChronoMinimumDelay", 16);
        self.chrono_range_minimum = general.read_int("ChronoRangeMinimum", 0);
        self.phobos_chrono_sparkle_display_delay =
            phobos_read(|| general.read_int("ChronoSparkleDisplayDelay", 24));
        self.phobos_chrono_sparkle_building_display_positions = phobos_read(|| {
            read_chrono_sparkle_positions(general, "ChronoSparkleBuildingDisplayPositions", 0x4)
        });
        self.phobos_chrono_sphere_pre_delay =
            phobos_read(|| general.read_int("ChronoSpherePreDelay", 60));
        self.phobos_chrono_sphere_delay = phobos_read(|| general.read_int("ChronoSphereDelay", 0));
        self.purifier_bonus =
            general.read_double_to_float("PurifierBonus", defaults.purifier_bonus);
        // An IntVector (`0x00475D70`) indexed by difficulty.
        self.ai_virtual_purifiers = general
            .read_int_list("AIVirtualPurifiers")
            .and_then(|values| values.get(..3)?.try_into().ok())
            .unwrap_or([4, 2, 0]);
        self.disabled_disguise_detection_percent = general
            .read_int_list("DisabledDisguiseDetectionPercent")
            .unwrap_or_else(|| defaults.disabled_disguise_detection_percent.clone());
        self.allied_crew = defaults.allied_crew.clone();
        self.soviet_crew = defaults.soviet_crew.clone();
        self.third_crew = defaults.third_crew.clone();
        self.technician = defaults.technician.clone();
        self.engineer_infantry = defaults.engineer_infantry.clone();
        self.engineer_capture_level =
            general.read_double_to_float("EngineerCaptureLevel", defaults.engineer_capture_level);
        self.crew_escape = crate::util::native_x87::NativeF64Bits::from_bits(
            general
                .read_double("CrewEscape", f64::from_bits(defaults.crew_escape.bits()))
                .to_bits(),
        );
        self.refund_percent = crate::util::native_x87::NativeF64Bits::from_bits(
            general
                .read_double(
                    "RefundPercent",
                    f64::from_bits(defaults.refund_percent.bits()),
                )
                .to_bits(),
        );
        // Saturating: an out-of-range literal scans as infinity.
        self.ship_sinking_weight = SimFixed::saturating_from_num(
            general.read_double("ShipSinkingWeight", defaults.ship_sinking_weight.to_num()) as f32,
        );
        self.sinkable =
            phobos_read(|| general.read_phobos_nullable_bool("Sinkable", defaults.sinkable));
        self.sink_speed = phobos_read(|| general.read_phobos_int("SinkSpeed", defaults.sink_speed));
        self.sinkable_squid_grab =
            phobos_read(|| general.read_bool("Sinkable.SquidGrab", defaults.sinkable_squid_grab));
        self.tracked_uphill = general.read_double_bits("TrackedUphill", defaults.tracked_uphill);
        self.tracked_downhill =
            general.read_double_bits("TrackedDownhill", defaults.tracked_downhill);
        self.wheeled_uphill = general.read_double_bits("WheeledUphill", defaults.wheeled_uphill);
        self.wheeled_downhill =
            general.read_double_bits("WheeledDownhill", defaults.wheeled_downhill);
        self.close_enough = general.read_range("CloseEnough", defaults.close_enough);
        self.stray = general.read_range("Stray", defaults.stray);
        self.relaxed_stray = general.read_range("RelaxedStray", defaults.relaxed_stray);
        self.guard_mode_stray = general.read_range("GuardModeStray", defaults.guard_mode_stray);
        // Repair service scalars below are projected from the ordered
        // native reader; do not reread them from this flattened INI.
        self.repair_percent = general.read_double("RepairPercent", defaults.repair_percent);
        self.fix_repair_step_cost =
            phobos_read(|| general.read_bool("FixRepairStepCost", defaults.fix_repair_step_cost));
        self.anim_crater_destroy_tiberium = phobos_read(|| {
            general.read_bool(
                "AnimCraterDestroyTiberium",
                defaults.anim_crater_destroy_tiberium,
            )
        });
        self.bunker_state_update_delay = phobos_read(|| {
            general.read_phobos_int("BunkerStateUpdateDelay", defaults.bunker_state_update_delay)
        });
        self.ready_to_next_mission_moving_check = phobos_read(|| {
            general.read_bool(
                "ReadyToNextMission.MovingCheck",
                defaults.ready_to_next_mission_moving_check,
            )
        });
        self.building_waypoints =
            phobos_read(|| general.read_bool("BuildingWaypoints", defaults.building_waypoints));
        self.prone_speed_crawls = phobos_read(|| {
            general.read_phobos_double("ProneSpeed.Crawls", defaults.prone_speed_crawls)
        });
        self.prone_speed_no_crawls = phobos_read(|| {
            general.read_phobos_double("ProneSpeed.NoCrawls", defaults.prone_speed_no_crawls)
        });
        self.repair_step = general.read_int("RepairStep", defaults.repair_step);
        self.unit_repair_rate = defaults.unit_repair_rate;
        self.charge_to_drain_ratio = defaults.charge_to_drain_ratio;
        self.infantry_repair_step = defaults.infantry_repair_step;
        self.infantry_repair_rate = defaults.infantry_repair_rate;
        self.reload_rate = general.read_double("ReloadRate", defaults.reload_rate);
        // Only Ares reads these back; Rules read the stock way keep the
        // constructor's values.
        self.tiberium_heal_minutes = if crate::rules::ares_switch::ares_way() {
            general.read_double("TiberiumHeal", defaults.tiberium_heal_minutes)
        } else {
            defaults.tiberium_heal_minutes
        };
        self.tiberium_transmogrify = if crate::rules::ares_switch::ares_way() {
            general.read_int("TiberiumTransmogrify", defaults.tiberium_transmogrify)
        } else {
            defaults.tiberium_transmogrify
        };
        // The ordered Process owner publishes them (`RulesTypeReferences`).
        self.small_visceroid = None;
        self.large_visceroid = None;
        // ReadGeneral670235..670267 uses the same475D70 signed vector
        // reader as the existing Recalc difficulty tables below.
        self.ai_auto_deploy_frame_delay = general
            .read_int_list("AIAutoDeployFrameDelay")
            .unwrap_or_default();
        self.infantry_auto_deploy = phobos_read(|| general.read_bool("InfantryAutoDeploy", false));
    }

    fn read_general_extension_and_trailing_fields(
        &mut self,
        general: &IniSection,
        combat_damage: &IniSection,
        ai: &IniSection,
        iq: &IniSection,
        defaults: &Self,
    ) {
        self.secondary_fire_sequence_land_only =
            phobos_read(|| general.read_bool("SecondaryFireSequenceLandOnly", true));
        self.only_use_land_sequences =
            phobos_read(|| general.read_bool("OnlyUseLandSequences", false));
        self.not_human_random_death_sequence =
            phobos_read(|| general.read_bool("NotHuman.RandomDeathSequence", false));
        self.amphibious_enter = phobos_read(|| general.read_bool("AmphibiousEnter", false));
        self.amphibious_unload = phobos_read(|| general.read_bool("AmphibiousUnload", false));
        self.hover_drownable = phobos_read(|| general.read_bool("HoverDrownable", true));
        self.allow_damage_on_self = crate::rules::phobos_switch::phobos_read(|| {
            general.read_bool("AllowDamageOnSelf", false)
        });
        self.decloak_damaged_targets = crate::rules::phobos_switch::phobos_read(|| {
            general.read_bool("DecloakDamagedTargets", true)
        });
        self.shake_is_local =
            crate::rules::phobos_switch::phobos_read(|| general.read_bool("ShakeIsLocal", false));
        self.debris_conventional = crate::rules::phobos_switch::phobos_read(|| {
            general.read_bool("Debris.Conventional", false)
        });
        self.building_start_facing =
            crate::rules::phobos_switch::phobos_read(|| general.read_int("BuildingStartFacing", 0));
        self.building_start_facing_random = crate::rules::phobos_switch::phobos_read(|| {
            general.read_bool("BuildingStartFacing.Random", false)
        });
        self.disable_overoptimization_in_targeting =
            crate::rules::phobos_switch::phobos_read(|| {
                general.read_bool("DisableOveroptimizationInTargeting", false)
            });
        self.rof_random_delay = crate::rules::phobos_switch::phobos_read(|| {
            combat_damage.read_ares_partial_int_pair(
                "ROF.RandomDelay",
                crate::rules::ini_value::PartialIntPair {
                    low: 0,
                    high: 2,
                    values: 2,
                },
            )
        });
        // Ares 3.0 Buf_AI (1005B830, hook 0x672B0E): ParseList<int>
        // (1005B030) replaces the original IntVector read.
        self.ai_force_prediction_fudge = if crate::rules::ares_switch::ares_way() {
            crate::rules::ares_switch::not_ares_read(|| {
                ai.read_ares_int_list("AIForcePredictionFudge")
            })
        } else {
            ai.read_int_list("AIForcePredictionFudge")
        }
        .unwrap_or_default();
        self.ai_pick_wall_defense_percent = general
            .read_int_list("AIPickWallDefensePercent")
            .unwrap_or_default();
        // PlayerScatter belongs to the [CombatDamage] read, IQ Scatter to
        // the [IQ] read; neither is a [General] key.
        self.player_scatter = combat_damage.read_bool("PlayerScatter", defaults.player_scatter);
        self.player_return_fire =
            combat_damage.read_bool("PlayerReturnFire", defaults.player_return_fire);
        self.iq_scatter = iq.read_int("Scatter", defaults.iq_scatter);
        self.max_iq_levels = iq.read_int("MaxIQLevels", defaults.max_iq_levels);
        self.iq_guard_area = iq.read_int("GuardArea", defaults.iq_guard_area);
        self.iq_repair_sell = iq.read_int("RepairSell", defaults.iq_repair_sell);
        self.iq_auto_crush = iq.read_int("AutoCrush", defaults.iq_auto_crush);
        self.iq_sell_back = iq.read_int("SellBack", defaults.iq_sell_back);
        self.credit_reserve = ai.read_int("CreditReserve", defaults.credit_reserve);
        self.cliff_back_impassability = read_cliff_back_impassability(Some(general));
        self.lightning_storm_duration =
            general.read_int("LightningStormDuration", defaults.lightning_storm_duration);
        self.lightning_damage = general.read_int("LightningDamage", defaults.lightning_damage);
        self.lightning_deferment =
            general.read_int("LightningDeferment", defaults.lightning_deferment);
        self.lightning_hit_delay =
            general.read_int("LightningHitDelay", defaults.lightning_hit_delay);
        self.lightning_scatter_delay =
            general.read_int("LightningScatterDelay", defaults.lightning_scatter_delay);
        self.lightning_cell_spread =
            general.read_int("LightningCellSpread", defaults.lightning_cell_spread);
        self.lightning_separation =
            general.read_int("LightningSeparation", defaults.lightning_separation);
        // VERA option: an out-of-range value is clamped rather than
        // refused, so a mod's typo cannot disable or unbound the storm.
        self.lightning_storm_max_concurrent = general
            .read_int(
                "LightningStormMaxConcurrent",
                defaults.lightning_storm_max_concurrent,
            )
            .clamp(1, 20);
        // The sole ordered AV reader supplies these after projection.
        self.timer_blink_color_scheme = defaults.timer_blink_color_scheme;
        self.ambient_change_rate_nonzero = defaults.ambient_change_rate_nonzero;
        self.ambient_change_interval_frames = defaults.ambient_change_interval_frames;
        self.ambient_change_step = defaults.ambient_change_step;
        self.iron_curtain_duration = combat_damage.read_int("IronCurtainDuration", 0);
        self.iron_curtain_invoke_anim = defaults.iron_curtain_invoke_anim.clone();
        self.chrono_placement_anim = defaults.chrono_placement_anim.clone();
        self.chrono_blast_anim = defaults.chrono_blast_anim.clone();
        self.chrono_blast_dest_anim = defaults.chrono_blast_dest_anim.clone();
        self.dominator_warhead = defaults.dominator_warhead.clone();
        self.dominator_first_anim = defaults.dominator_first_anim.clone();
        self.dominator_second_anim = defaults.dominator_second_anim.clone();
        self.dominator_fire_at_percentage = general.read_int("DominatorFireAtPercentage", 50);
        self.dominator_capture_range = general.read_int("DominatorCaptureRange", 2);
        self.dominator_damage = general.read_int("DominatorDamage", 50);
        // The native Process state supplies all four IonBlast inputs.
        self.ion_blast_anim = defaults.ion_blast_anim.clone();
        self.ion_beam_anim = defaults.ion_beam_anim.clone();
        self.ion_cannon_damage = defaults.ion_cannon_damage;
        self.spotlight = defaults.spotlight;
        self.force_shield_radius = general.read_int("ForceShieldRadius", 10);
        self.force_shield_duration = general.read_int("ForceShieldDuration", 400);
        self.force_shield_blackout_duration = general.read_int("ForceShieldBlackoutDuration", 800);
        self.force_shield_fade_sound_time = general.read_int("ForceShieldPlayFadeSoundTime", 50);
        self.force_shield_invoke_anim = defaults.force_shield_invoke_anim.clone();
        // The constructor's nulls; only the ordered Process owner reads
        // them (`RulesTypeReferences`).
        self.mutate_warhead = String::new();
        self.mutate_explosion_warhead = String::new();
        self.empulse_warhead = None;
        self.mutate_explosion = general.read_bool("MutateExplosion", false);
        // The processed RulesClass vector is authoritative; a merged INI
        // cannot reproduce successful-read replacement or factory identity.
        self.metallic_debris = Vec::new();
        self.weather_con_clouds = Vec::new();
        self.weather_con_bolts = Vec::new();
        // Read only by the ordered Process owner (`native_processing`),
        // which retains them across passes; the RuleSet projection
        // publishes its values over these constructor placeholders.
        self.detail = defaults.detail;
        self.difficulty_rows = defaults.difficulty_rows;
        self.patrol_scan_minutes = defaults.patrol_scan_minutes;
        self.gravity = defaults.gravity;
        self.wind_direction = defaults.wind_direction;
        self.missile_rot_var = defaults.missile_rot_var;
        self.safety_altitude = defaults.safety_altitude;
        self.line_trail_color_override = defaults.line_trail_color_override;
        self.chrono_beam_color = defaults.chrono_beam_color;
        self.force_shield_color = defaults.force_shield_color;
        self.laser_target_color = defaults.laser_target_color;
        self.iron_curtain_color = defaults.iron_curtain_color;
        self.berserk_color = defaults.berserk_color;
        self.parachute_max_fall_rate = defaults.parachute_max_fall_rate;
        self.no_parachute_max_fall_rate = defaults.no_parachute_max_fall_rate;
        self.maximum_cheer_rate = defaults.maximum_cheer_rate;
        self.allied_survivor_divisor = defaults.allied_survivor_divisor;
        self.soviet_survivor_divisor = defaults.soviet_survivor_divisor;
        self.third_survivor_divisor = defaults.third_survivor_divisor;
        self.prism_type = defaults.prism_type.clone();
        self.prerequisite_proc_alternate = defaults.prerequisite_proc_alternate.clone();
        self.prism_support = defaults.prism_support;
        self.building_types = defaults.building_types.clone();
        self.lightning_warhead = defaults.lightning_warhead.clone();
        self.weather_con_bolt_explosion = defaults.weather_con_bolt_explosion.clone();
        self.weapon_nullify_anim = defaults.weapon_nullify_anim.clone();
        // The compatibility projection drops keys no native reader takes,
        // so the Phobos read reaches `GeneralRules` through the retained
        // Rules scalar instead (`from_processed_rules`).
        self.missing_cameo = defaults.missing_cameo.clone();
    }
}

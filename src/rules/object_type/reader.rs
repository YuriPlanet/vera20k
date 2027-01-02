//! `ObjectType::from_ini_section`: the per-section rules.ini reader that builds
//! one object type from its constructor defaults and the keys gamemd's
//! Object/Techno/category ReadINI functions read, with its small numeric and
//! building-only key helpers.

use glam::IVec3;

use crate::rules::ini_parser::IniSection;
use crate::rules::ini_parser::ini_value::{PartialDoublePair, TechnoTypeCategory};
use crate::rules::jumpjet_params::{JumpjetDefaults, JumpjetParams};
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::phobos_switch::phobos_read;
use crate::rules::terrain_rules::LandType;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

use super::PhobosOreGathering;
use super::SelfHealGainType;
use super::clamp_initial_strength;
use super::{
    AbilityFlags, AircraftEdgeMode, BarrelVoxelOffsets, BuildCategory,
    BuildingHiddenOccupancyProfile, SlaveChangeOwnerType,
};
use super::{DEBRIS_LIMIT, DEFAULT_LEPTON_MIND_CONTROL_OFFSET, DEFAULT_TECH_LEVEL, HouseMasks};
use super::{DEFAULT_MAX_GUARD_RANGE_LEPTONS, InfantryPips, ObjectCategory, ObjectType};
use super::{
    DOCK_CONTACT_LIMIT, PipScale, SLAVES_NUMBER_LIMIT, SPAWNS_NUMBER_LIMIT, TargetZoneScanType,
    VhpScan, WEAPON_SLOT_COUNT,
};

/// The pi/180 double multiplied by `TechnoTypeClass::ReadINI @ 0x00712170`
/// when storing RollAngle at `+0x3A0` (`FMUL [0x007F4FB8] @ 0x007123BC`).
const TECHNOTYPE_DEGREES_TO_RADIANS: f64 = f64::from_bits(0x3f91_df46_a252_9d39);

fn read_phobos_dir_byte(section: &IniSection, key: &str) -> Option<u8> {
    section
        .read_phobos_nullable_int(key, None)
        .and_then(|value| u8::try_from(value).ok())
}

/// Phobos `BuildingTypeExt::LoadFromINIFile`: `AircraftDockingDir` fills slot
/// 0, then `AircraftDockingDir0..N-1` fill the slots of a `NumberOfDocks`-sized
/// vector. A malformed or out-of-range read, `<default>` or `none` leaves the
/// previous slot value. The per-slot values are `DirType` bytes.
fn read_phobos_aircraft_docking_dirs(
    section: &IniSection,
    number_of_docks: i32,
) -> Vec<Option<u8>> {
    let mut dirs = vec![None; number_of_docks.clamp(0, DOCK_CONTACT_LIMIT) as usize];
    if dirs.is_empty() {
        return dirs;
    }
    if let Some(dir) = read_phobos_dir_byte(section, "AircraftDockingDir") {
        dirs[0] = Some(dir);
    }
    for (index, slot) in dirs.iter_mut().enumerate() {
        if let Some(dir) = read_phobos_dir_byte(section, &format!("AircraftDockingDir{index}")) {
            *slot = Some(dir);
        }
    }
    dirs
}

fn native_minutes_to_ticks(value: f64) -> u32 {
    //ReadDouble widens its scanned f32; multiplication by900 fits binary64
    //precision. Reuse the existing ftol owner for signed64-to-low32 and
    //invalid semantics, exactly as MissionControl rates do. Native executed
    //Door controls include -39, low-dword overflow and invalid input.
    use crate::util::native_x87::{MaskedX87Chop53, NativeF64Bits};
    MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(
        (value * 900.0).to_bits(),
    ))) as u32
}

impl ObjectType {
    /// Parse an ObjectType from a rules.ini section.
    ///
    /// Missing keys get sensible defaults matching RA2's behavior.
    /// The `id` is the section name, and `category` comes from which
    /// type registry listed this object. Fields that only the ordered Process
    /// owner (`native_processing`) reads keep their constructor values here;
    /// `RuleSet::from_processed_rules` publishes that owner's retained result.
    pub fn from_ini_section(id: &str, section: &IniSection, category: ObjectCategory) -> Self {
        Self::from_ini_section_with_defaults(id, section, category, &JumpjetDefaults::default())
    }

    /// Phobos: the same reader with the game's `[JumpjetControls]` defaults
    /// for every absent per-type jumpjet key.
    pub fn from_ini_section_with_defaults(
        id: &str,
        section: &IniSection,
        category: ObjectCategory,
        jumpjet_defaults: &JumpjetDefaults,
    ) -> Self {
        Self::from_ini_section_with_health_text_defaults(
            id,
            section,
            category,
            jumpjet_defaults,
            &crate::rules::kratos_health_text::KratosHealthTextGlobals::default(),
        )
    }

    /// Includes the game's `[AudioVisual] HealthText.*` defaults beneath this
    /// section's per-type Kratos `HealthText` overrides.
    pub fn from_ini_section_with_health_text_defaults(
        id: &str,
        section: &IniSection,
        category: ObjectCategory,
        jumpjet_defaults: &JumpjetDefaults,
        health_text_globals: &crate::rules::kratos_health_text::KratosHealthTextGlobals,
    ) -> Self {
        Self::from_ini_section_with_kratos_defaults(
            id,
            section,
            category,
            jumpjet_defaults,
            health_text_globals,
            &crate::rules::kratos_building_range::KratosBuildingRangeGlobals::default(),
            &crate::rules::kratos_aircraft_attitude::KratosAircraftAttitudeGlobals::default(),
        )
    }

    /// Includes the game's `[AudioVisual] HealthText.*`,
    /// `BuildingRange.*` and `AircraftAttitude.*` defaults beneath this
    /// section's per-type Kratos overrides.
    pub fn from_ini_section_with_kratos_defaults(
        id: &str,
        section: &IniSection,
        category: ObjectCategory,
        jumpjet_defaults: &JumpjetDefaults,
        health_text_globals: &crate::rules::kratos_health_text::KratosHealthTextGlobals,
        building_range_globals: &crate::rules::kratos_building_range::KratosBuildingRangeGlobals,
        aircraft_attitude_globals: &crate::rules::kratos_aircraft_attitude::KratosAircraftAttitudeGlobals,
    ) -> Self {
        let armor = section.read_string("Armor", "none", 0x80);
        // Phobos `InitialStrength` clamps against the type's `Strength`; read
        // it before the field so the nullable result can be clamped in place.
        let strength = section.read_int("Strength", 0);
        let (locomotor, locomotor_alias) =
            crate::rules::locomotor_type::resolve_installed_kind_with_alias(
                section.read_name("Locomotor", 0x80),
            );
        // `TechnoTypeClass::ReadINI` reads `Organic=` into `+0xD97`; the
        // InfantryType constructor stores 1 and the other classes 0.
        let organic = section.read_bool("Organic", category == ObjectCategory::Infantry);
        // Stock BuildingType keys; Kratos extends them to non-buildings with
        // its own defaults (BaseNormal defaults to Eligible, both false).
        let (base_normal, eligibile_for_ally_building) = if category == ObjectCategory::Building {
            (
                section.read_bool("BaseNormal", true),
                section.read_bool("EligibileForAllyBuilding", false),
            )
        } else {
            crate::rules::kratos_base_normal::read_type_fields(section)
        };
        // BuildingTypeReadINI46492E; the same value sizes the Phobos docking
        // direction vector below.
        let number_of_docks = section.read_int("NumberOfDocks", 1);
        // Phobos `TechnoTypeExt::SelfHealGainType`, a Nullable enum. Resolve
        // its unset default only at use: `SelfHealGainType::NoHeal` must stay
        // distinct from an absent key.
        let self_heal_gain_type = phobos_read(|| SelfHealGainType::read_ini(section, None));
        let DebrisInputs {
            debris_maximums,
            debris_minimums,
            debris_types_limit,
            min_debris,
            max_debris,
        } = read_debris_inputs(section);
        if category == ObjectCategory::Aircraft {
            // Phobos `AircraftTypeExt::LoadFromINIFile` reads `VoicePickup`
            // here; the probe makes the key itself select Phobos. The fixed
            // SOUNDMD binder resolves the cue in `bind_order_voice_references`.
            let _ = phobos_read(|| section.read_name("VoicePickup", 0x80));
        }
        let (hospital, armory, gdi_barracks, nod_barracks, yuri_barracks) =
            read_building_facilities(section, category);
        // `GuardRange=` and `AirRangeBonus=` are ReadRange whole leptons
        // (`0x007122B3`, `0x007147A9`), kept here as cells; `None` marks an
        // absent key.
        let present_range = |key: &str| {
            section
                .is_present(key)
                .then(|| SimFixed::from_bits(section.read_range(key, 0) << 8))
        };
        let ares_way = crate::rules::ares_switch::ares_way();
        let HouseOwnershipInputs {
            owner,
            required_houses_explicitly_empty,
            required_houses,
            forbidden_houses,
        } = read_house_ownership_inputs(section, ares_way);
        let (veteran_abilities, elite_abilities, phobos_abilities) = read_ability_inputs(section);

        Self {
            id: id.to_string(),
            alpha_image: section.read_object_alpha_image(""),
            category,
            techno_category: section.read_techno_type_category(TechnoTypeCategory::Unknown),
            // The process-resident Building reader publishes this below the
            // projection; merged text must not perform a second coordinate read.
            target_coord_offset: [0; 3],
            half_damage_smoke_location1: [0; 3],
            half_damage_smoke_location2: [0; 3],
            name: section.read_name("Name", 0x31).map(str::to_owned),
            ui_name: section.read_name("UIName", 0x20).map(str::to_owned),
            ui_description: phobos_read(|| {
                section.read_name("UIDescription", 0x80).map(str::to_owned)
            }),
            cost: section.read_int("Cost", 0),
            soylent: section.read_int("Soylent", 0),
            points: section.read_int("Points", 0),
            factory_plant: section.read_bool("FactoryPlant", false),
            cost_bonuses: [
                "InfantryCostBonus",
                "UnitsCostBonus",
                "AircraftCostBonus",
                "BuildingsCostBonus",
                "DefensesCostBonus",
            ]
            .map(|key| {
                section.read_double_to_float(key, crate::util::native_x87::NativeF32Bits::ONE)
            }),
            // Constructor empty; only the ordered Process owner reads the
            // Type references (`TechnoTypeReferences`).
            explosion_anims: Vec::new(),
            destroy_anims: Vec::new(),
            phobos_destroy_anim_random: None,
            trainable: section.read_bool("Trainable", category != ObjectCategory::Building),
            burst_delays: std::array::from_fn(|index| {
                if category == ObjectCategory::Vehicle {
                    section.read_int(&format!("BurstDelay{index}"), -1)
                } else {
                    -1
                }
            }),
            // Constructor empty; only the ordered Process owner reads it.
            dead_bodies: Vec::new(),
            not_human: category == ObjectCategory::Infantry && section.read_bool("NotHuman", false),
            suppress_kill_weapons: phobos_read(|| section.read_bool("SuppressKillWeapons", false)),
            suppress_kill_weapon_types: phobos_read(|| {
                section
                    .read_list("SuppressKillWeapons.Types", 2048)
                    .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                    .unwrap_or_default()
            }),
            penetrates_transport_level: phobos_read(|| {
                section.read_phobos_nullable_int("PenetratesTransport.Level", None)
            }),
            penetrates_transport_pass_through_multiplier: phobos_read(|| {
                section.read_phobos_double("PenetratesTransport.PassThroughMultiplier", 1.0)
            }),
            penetrates_transport_fatal_rate_multiplier: phobos_read(|| {
                section.read_phobos_double("PenetratesTransport.FatalRateMultiplier", 1.0)
            }),
            penetrates_transport_damage_multiplier: phobos_read(|| {
                section.read_phobos_double("PenetratesTransport.DamageMultiplier", 1.0)
            }),
            strength,
            // Phobos `TechnoTypeExt::InitialStrength` (`Body.cpp:807..809`), a
            // nullable integer clamped to `1..=Strength` when authored.
            initial_strength: phobos_read(|| {
                section.read_phobos_nullable_int("InitialStrength", None)
            })
            .map(|value| clamp_initial_strength(value, strength)),
            dont_score: section.read_bool("DontScore", false),
            nominal: section.read_bool("Nominal", false),
            special_threat_value: section.read_double("SpecialThreatValue", 0.0),
            threat_posed: section.read_int("ThreatPosed", 0),
            leadership_rating: section.read_int("LeadershipRating", 5),
            threat_coefficients: Default::default(),
            threat_avoidance_coefficient: section.read_double_bits(
                "ThreatAvoidanceCoefficient",
                crate::util::native_x87::NativeF64Bits::POSITIVE_ZERO,
            ),
            armor_id: crate::rules::armor::armor_index(&armor),
            armor,
            shield_type: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_name("ShieldType", 0x80)
                    .filter(|name| {
                        !name.is_empty()
                            && !name.eq_ignore_ascii_case("none")
                            && !name.eq_ignore_ascii_case("<none>")
                    })
                    .map(str::to_owned)
            }),
            digital_display_types: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_list("DigitalDisplayTypes", 0x100)
                    .map(|tokens| {
                        tokens
                            .into_iter()
                            .map(|token| token.trim().to_owned())
                            .collect()
                    })
                    .unwrap_or_default()
            }),
            makes_wake: phobos_read(|| section.read_phobos_nullable_bool("MakesWake", None)),
            wake: phobos_read(|| {
                section.read_phobos_nullable_with("Wake", None, |raw| Some(raw.to_owned()))
            }),
            wake_grapple: phobos_read(|| {
                section.read_phobos_nullable_with("Wake.Grapple", None, |raw| Some(raw.to_owned()))
            }),
            wake_sinking: phobos_read(|| {
                section.read_phobos_nullable_with("Wake.Sinking", None, |raw| Some(raw.to_owned()))
            }),
            health_bar_permanent: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("HealthBar.Permanent", false)
            }),
            health_bar_hide: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("HealthBar.Hide", false)
            }),
            kratos_health_text: health_text_globals.read_type(section, category),
            kratos_building_range: building_range_globals.read_type(section, category),
            kratos_aircraft_attitude: aircraft_attitude_globals.read_type(section, category),
            health_bar_hide_pips: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("HealthBar.HidePips", false)
            }),
            health_bar_permanent_pip_scale: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("HealthBar.Permanent.PipScale", false)
            }),
            attach_effect_attach_types: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_list("AttachEffect.AttachTypes", 0x800)
                    .map(|tokens| {
                        tokens
                            .into_iter()
                            .map(|token| token.trim().to_owned())
                            .collect()
                    })
                    .unwrap_or_default()
            }),
            attach_effect_duration_overrides: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_int_list("AttachEffect.DurationOverrides")
                    .unwrap_or_default()
            }),
            attach_effect_delays: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_int_list("AttachEffect.Delays")
                    .unwrap_or_default()
            }),
            attach_effect_initial_delays: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_int_list("AttachEffect.InitialDelays")
                    .unwrap_or_default()
            }),
            attach_effect_recreation_delays: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_int_list("AttachEffect.RecreationDelays")
                    .unwrap_or_default()
            }),
            digital_display_disable: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("DigitalDisplay.Disable", false)
            }),
            phobos_passenger_deletion: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_passenger_deletion::PassengerDeletionSettings::from_section(
                    section,
                )
            }),
            phobos_auto_death: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_auto_death::AutoDeathTypeSettings::from_section(section)
            }),
            digital_display_health_fake_at_disguise: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_nullable_bool("DigitalDisplay.Health.FakeAtDisguise", None),
            ),
            open_topped_use_transport_range_modifiers: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_nullable_bool("OpenTopped.UseTransportRangeModifiers", None),
            ),
            open_topped_check_transport_disable_weapons: crate::rules::phobos_switch::phobos_read(
                || {
                    section
                        .read_phobos_nullable_bool("OpenTopped.CheckTransportDisableWeapons", None)
                },
            ),
            // `BuildingTypeExt` keys: a Vehicle, Infantry or Aircraft section
            // with the same name is not a Phobos key and must not leave a
            // value for the building-only firepower stages.
            occupy_damage_multiplier: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_phobos_nullable_double("OccupyDamageMultiplier", None)
                        .map(|value| value as f32)
                })
            } else {
                None
            },
            bunker_damage_multiplier: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_phobos_nullable_double("BunkerDamageMultiplier", None)
                        .map(|value| value as f32)
                })
            } else {
                None
            },
            occupy_rof_multiplier: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_phobos_nullable_double("OccupyROFMultiplier", None)
                        .map(|value| value as f32)
                })
            } else {
                None
            },
            bunker_rof_multiplier: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_phobos_nullable_double("BunkerROFMultMultiplier", None)
                        .map(|value| value as f32)
                })
            } else {
                None
            },
            bunker_walls_up_sound: if category == ObjectCategory::Building {
                phobos_read(|| {
                    crate::rules::sound_ini::SoundRegistry::read_nullable_reference(
                        None,
                        section,
                        "BunkerWallsUpSound",
                    )
                })
            } else {
                None
            },
            bunker_walls_down_sound: if category == ObjectCategory::Building {
                phobos_read(|| {
                    crate::rules::sound_ini::SoundRegistry::read_nullable_reference(
                        None,
                        section,
                        "BunkerWallsDownSound",
                    )
                })
            } else {
                None
            },
            open_topped_damage_multiplier: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_phobos_nullable_double("OpenTopped.DamageMultiplier", None)
                    .map(|value| value as f32)
            }),
            open_transport_damage_multiplier: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_phobos_nullable_double("OpenTransport.DamageMultiplier", None)
                    .map(|value| value as f32)
            }),
            reload_in_transport: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("ReloadInTransport", None)
            }),
            open_topped_range_bonus: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("OpenTopped.RangeBonus", None)
            }),
            open_topped_warp_distance: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("OpenTopped.WarpDistance", None)
            }),
            open_topped_ignore_rangefinding: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("OpenTopped.IgnoreRangefinding", None)
            }),
            open_topped_allow_firing_if_deactivated: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_nullable_bool("OpenTopped.AllowFiringIfDeactivated", None),
            ),
            open_topped_allow_firing_if_attacked_by_locomotor:
                crate::rules::phobos_switch::phobos_read(|| {
                    section.read_phobos_nullable_bool(
                        "OpenTopped.AllowFiringIfAttackedByLocomotor",
                        None,
                    )
                }),
            open_topped_share_transport_target: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("OpenTopped.ShareTransportTarget", None)
            }),
            open_topped_decloak_to_fire: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("OpenTopped.DecloakToFire", None)
            }),
            open_transport_range_bonus: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("OpenTransport.RangeBonus", None)
            }),
            ammo_shared: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("Ammo.Shared", false)
            }),
            ammo_shared_group: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("Ammo.Shared.Group", None)
            }),
            passengers_sync_owner: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Passengers.SyncOwner", None)
            }),
            passengers_sync_owner_revert_on_exit: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Passengers.SyncOwner.RevertOnExit", None)
            }),
            placement_preview: category == ObjectCategory::Building
                && phobos_read(|| section.read_bool("PlacementPreview", true)),
            placement_preview_shape: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_name("PlacementPreview.Shape", 0x100)
                        .map(str::to_owned)
                })
            } else {
                None
            },
            placement_preview_shape_frame: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section.read_phobos_nullable_int("PlacementPreview.ShapeFrame", None)
                })
            } else {
                None
            },
            placement_preview_offset: if category == ObjectCategory::Building {
                phobos_read(|| section.read_coord3("PlacementPreview.Offset", [0, -15, 1]))
            } else {
                [0, -15, 1]
            },
            placement_preview_remap: category != ObjectCategory::Building
                || phobos_read(|| section.read_bool("PlacementPreview.Remap", true)),
            placement_preview_palette: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_name("PlacementPreview.Palette", 0x100)
                        .map(str::to_owned)
                })
            } else {
                None
            },
            placement_preview_translucency: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_phobos_nullable_int("PlacementPreview.Translucency", None)
                        .map(crate::rules::phobos_placement_preview::Translucency::from_int)
                })
            } else {
                None
            },
            start_facing: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_int("StartFacing", None))
            } else {
                None
            },
            start_facing_random: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_bool("StartFacing.Random", None))
            } else {
                None
            },
            guard_retry_delay: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section.read_phobos_nullable_partial_int_pair("GuardRetryDelay", None)
                })
            } else {
                None
            },
            speed: section.read_techno_speed("Speed", 0),
            // Phobos `UnitTypeExt::DamagedSpeed` (`Nullable<double>`): the
            // Drive/Ship damaged-mover multiplier. It lives on UnitTypeExt, so
            // only a `[VehicleTypes]` section carries it; a key repeated on
            // another family is not a Phobos input and cannot switch Phobos on.
            damaged_speed: if category == ObjectCategory::Vehicle {
                phobos_read(|| {
                    section
                        .read_phobos_nullable_double("DamagedSpeed", None)
                        .map(crate::rules::phobos_damaged_speed::clamp_damaged_speed)
                })
            } else {
                None
            },
            subterranean_height: phobos_read(|| {
                section.read_phobos_nullable_int("SubterraneanHeight", None)
            }),
            subterranean_speed: phobos_read(|| {
                section.read_nullable_speed_double("SubterraneanSpeed", None)
            }),
            // TechnoTypeClass ctor/read contract: raw signed ints, with no
            // clamp or conversion. A zero WalkRate is invalid content natively
            // (the live consumer executes IDIV without a zero guard).
            walk_rate: section.read_int("WalkRate", 1),
            idle_rate: section.read_int("IdleRate", 0),
            // Double fields (`0x007124A3..0x007124E5`). Saturating: an
            // out-of-range literal scans as infinity.
            weight: SimFixed::saturating_from_num(section.read_double("Weight", 1.0) as f32),
            accel_factor: section.read_double_bits(
                "AccelerationFactor",
                NativeF64Bits::from_bits(0x3f9e_b851_eb85_1eb8),
            ),
            decel_factor: section.read_double_bits(
                "DeaccelerationFactor",
                NativeF64Bits::from_bits(0x3f60_624d_d2f1_a9fc),
            ),
            accelerates: section.read_bool("Accelerates", true),
            passive: category == ObjectCategory::Vehicle && section.read_bool("Passive", false),
            is_train: section.read_bool("IsTrain", false),
            slowdown_distance: section.read_int("SlowdownDistance", 500),
            flight_level: section.read_int("FlightLevel", -1),
            is_dropship: section.read_bool("IsDropship", false),
            // Phobos holds this in `AircraftTypeExt` (`Ext/AircraftType/Body.cpp:41`),
            // so only an `[AircraftTypes]` section carries it; `<default>` and
            // `none` clear it like the nullable Phobos read.
            landing_anim: if category == ObjectCategory::Aircraft {
                phobos_read(|| {
                    section
                        .read_phobos_nullable_with("LandingAnim", None, |raw| Some(raw.to_owned()))
                })
            } else {
                None
            },
            // Phobos `TechnoTypeExt::CrashSpin.Multiplier` (`Valueable<float>`,
            // constructor 1.0, `Ext/TechnoType/Body.cpp:1072`): no upper clamp.
            // A building has no crash consumer, so it keeps retail 1.0.
            crash_spin_multiplier: if category == ObjectCategory::Building {
                1.0
            } else {
                phobos_read(|| section.read_float("CrashSpin.Multiplier", 1.0))
            },
            // Phobos holds this in InfantryTypeExt, so only an
            // `[InfantryTypes]` section carries it.
            prone_speed: if category == ObjectCategory::Infantry {
                phobos_read(|| section.read_phobos_nullable_double("ProneSpeed", None))
            } else {
                None
            },
            // Phobos keeps this in AircraftTypeExt, so a non-aircraft section
            // carries no value even when it repeats the key. The reader opens
            // the Phobos scope: the key itself is what switches Phobos on.
            fly_no_wobbles: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_bool("FlyNoWobbles", None)
                } else {
                    None
                }
            }),
            // Phobos keeps this in AircraftTypeExt too, so only an
            // `[AircraftTypes]` section carries it. The global default is
            // resolved by `RuleSet::firing_force_scatter_for`.
            firing_force_scatter: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_bool("FiringForceScatter", None)
                } else {
                    None
                }
            }),
            // Phobos AircraftTypeExt::IsALoaner, read only for a true
            // AircraftType. `None` keeps Aircraft UnLimbo's stock
            // Selectable/Landable/camera decision.
            phobos_is_a_loaner: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_bool("IsALoaner", None)
                } else {
                    None
                }
            }),
            // Phobos `AircraftExt::PlaceReinforcementAircraft` reads both
            // through AircraftTypeExt; neither key exists on another class.
            spawn_distance_from_target: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_leptons("SpawnDistanceFromTarget", None)
                } else {
                    None
                }
            }),
            spawn_height: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_int("SpawnHeight", None)
                } else {
                    None
                }
            }),
            spawn_from_edge: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_with(
                        "SpawnFromEdge",
                        None,
                        AircraftEdgeMode::parse,
                    )
                } else {
                    None
                }
            }),
            retreat_to_edge: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_with(
                        "RetreatToEdge",
                        None,
                        AircraftEdgeMode::parse,
                    )
                } else {
                    None
                }
            }),
            laser_target_color: phobos_read(|| {
                section.read_phobos_nullable_int("LaserTargetColor", None)
            }),
            airstrike_line_color: phobos_read(|| {
                section.read_phobos_nullable_color("AirstrikeLineColor", None)
            }),
            voxel_shadow_index: 0,
            pitch_speed: section.read_double_bits(
                "PitchSpeed",
                NativeF64Bits::from_bits(0x3fd0_0000_0000_0000),
            ),
            // Constructor +0x3A0 is 30 degrees in radians. Native ReadINI
            // passes -1.0 to ReadDouble then preserves the current field for
            // that sentinel on every RulesClass::Process pass.
            roll_angle: NativeF64Bits::from_bits(
                section
                    .read_double_with(
                        "RollAngle",
                        f64::from_bits(0x3fe0_c152_382d_7365),
                        |current, degrees| {
                            if degrees == -1.0 {
                                current
                            } else {
                                degrees * TECHNOTYPE_DEGREES_TO_RADIANS
                            }
                        },
                    )
                    .to_bits(),
            ),
            // `ReadDouble(-1)` in each TechnoTypeClass::ReadINI pass
            // (`0x00712170`): -1 keeps the current radians, otherwise convert
            // the degrees before the existing SimFixed storage boundary.
            pitch_angle: section.read_double_with(
                "PitchAngle",
                SimFixed::from_num(20.0_f32 * (std::f32::consts::PI / 180.0)),
                |current, degrees| {
                    if degrees == -1.0 {
                        current
                    } else {
                        SimFixed::saturating_from_num(
                            (degrees as f32) * (std::f32::consts::PI / 180.0),
                        )
                    }
                },
            ),
            aux_sound1: section
                .read_name("AuxSound1", 0x80)
                .map(str::to_owned)
                .filter(|s| !s.is_empty()),
            aux_sound2: section
                .read_name("AuxSound2", 0x80)
                .map(str::to_owned)
                .filter(|s| !s.is_empty()),
            sight: section.read_int("Sight", 0),
            // The ordered Rules processor owns the layered read; RuleSet
            // publishes its retained value.
            tech_level: DEFAULT_TECH_LEVEL,
            build_time_multiplier: section.read_double_to_float(
                "BuildTimeMultiplier",
                crate::util::native_x87::NativeF32Bits::ONE,
            ),
            owner,
            // ReadBool over the constructor's 0 at +0xC99 (`0x00712299`).
            double_owned: section.read_bool("DoubleOwned", false),
            required_houses,
            required_houses_explicitly_empty,
            house_masks: HouseMasks::default(),
            forbidden_houses,
            // gamemd-derived: `TechnoTypeClass__Constructor @ 0x00710FF0`
            // seeds +0x6D0 to -1; `TechnoTypeClass::ReadINI` around 0x007149FB
            // applies the signed `AIBasePlanningSide=` override.
            ai_base_planning_side: section.read_int("AIBasePlanningSide", -1),
            // gamemd-derived: `BuildingTypeClass__Constructor` clears
            // `AIBuildThis` at 0x0045E21F; `BuildingTypeClass__ReadINI`
            // 0x00460FE2..0x00460FF6 binds `AIBuildThis=`.
            ai_build_this: section.read_bool("AIBuildThis", false),
            allowed_to_start_in_multiplayer: section.read_bool("AllowedToStartInMultiplayer", true),
            prerequisite: Vec::new(),
            prerequisite_override: Vec::new(),
            // ReadInt over the constructor's 0x7FFFFFFF (`0x00713152`).
            build_limit: section.read_int("BuildLimit", i32::MAX),
            build_limit_group: crate::rules::build_limit_group::BuildLimitGroupRules::read(section),
            aibuild_limit: crate::rules::npatch_switch::npatch_read(|| {
                section.read_int("AIBuildLimit", i32::MAX)
            }),
            forbid_parallel_ai_queues: crate::rules::phobos_parallel_ai_queues::read_forbid_flag(
                section,
                "ForbidParallelAIQueues",
            ),
            // TechnoTypeExt::ExtData::LoadFromINIFile (src/Ext/TechnoType/Body.cpp).
            target_zone_scan_type: crate::rules::phobos_switch::phobos_read(|| {
                TargetZoneScanType::read_ini(section)
            }),
            // Phobos TechnoTypeExt reads the six per-side targeting delays and
            // DistributeTargetingFrame= here, as Nullable values.
            targeting_delays: phobos_read(|| {
                crate::rules::targeting_delay::TargetingDelayOverrides::read(section)
            }),
            area_guard_range: phobos_read(|| {
                section.read_phobos_nullable_leptons("AreaGuardRange", None)
            }),
            max_guard_range: phobos_read(|| {
                section.read_phobos_leptons("MaxGuardRange", DEFAULT_MAX_GUARD_RANGE_LEPTONS)
            }),
            ai_planning_count: crate::rules::npatch_switch::npatch_read(|| {
                building_int(section, category, "AIPlanningCount") & 0xFF
            }),
            requires_stolen_allied_tech: section.read_bool("RequiresStolenAlliedTech", false),
            requires_stolen_soviet_tech: section.read_bool("RequiresStolenSovietTech", false),
            requires_stolen_third_tech: section.read_bool("RequiresStolenThirdTech", false),
            // Constructor value; only the ordered Process owner reads it.
            image: id.to_owned(),
            shp_image_loads: Vec::new(),
            voxel_image_load: None,
            voxel_model_slots: Default::default(),
            power: section.read_int("Power", 0),
            // Only the ordered Rules processor reads it: a later layer's
            // non-negative value keeps an earlier drain.
            extra_power: Default::default(),
            // Building ctor45DF13 initializes +EF0=0 (1x1). ReadINI461225
            // reads Foundation from ART only, never this RULES section.
            // Pass processing projects the shared reader; ART binding does not.
            foundation: crate::rules::foundation::Foundation::default(),
            pixel_selection_bracket_delta: section.read_int("PixelSelectionBracketDelta", 0),
            // Constructor default; the ordered retained TechnoType reader
            // accumulates these keys over every reached pass.
            phobos_insignia: crate::rules::insignia_type::PhobosInsignia::default(),
            // Phobos `TechnoTypeExt::Tint` (`TintTypeClass::LoadFromINIFile`):
            // Valueable reads retain the previous value on absent/invalid
            // text; the values stay stored while Phobos is off.
            phobos_tint: phobos_read(|| {
                let defaults = super::PhobosTechnoTint::default();
                let color = section.read_phobos_color("Tint.Color", defaults.color);
                let intensity = section.read_phobos_double("Tint.Intensity", defaults.intensity);
                let visible_to_houses = crate::rules::phobos_shields::read_affected_house(
                    section,
                    "Tint.VisibleToHouses",
                    defaults.visible_to_houses,
                );
                super::PhobosTechnoTint {
                    color,
                    intensity,
                    visible_to_houses,
                }
            }),
            ares_insignia: crate::rules::insignia_type::AresInsignia::default(),
            phobos_falling_down_damage: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_double("FallingDownDamage", None)
            }),
            phobos_falling_down_damage_water: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_double("FallingDownDamage.Water", None)
            }),
            phobos_falling_down_allow_emp: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("FallingDownDamage.AllowEMP", None)
            }),
            phobos_explodes_kill_passengers: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Explodes.KillPassengers", None)
            }),
            phobos_explodes_during_buildup: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_bool("Explodes.DuringBuildup", None))
            } else {
                None
            },
            // Phobos `BuildingTypeExt::SellBuildupLength`: a non-nullable
            // Valueable<int> with constructor default 23, read from rulesmd.ini.
            phobos_sell_buildup_length: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .is_present("SellBuildupLength")
                        .then(|| section.read_int("SellBuildupLength", 23))
                })
            } else {
                None
            },
            phobos_considered_vehicle: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_bool("ConsideredVehicle", None))
            } else {
                None
            },
            phobos_parasite_allow_water_exit: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Parasite.AllowWaterExit", None)
            }),
            phobos_tilts_when_crushes_vehicles: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("TiltsWhenCrushes.Vehicles", None)
            }),
            phobos_tilts_when_crushes_overlays: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("TiltsWhenCrushes.Overlays", None)
            }),
            phobos_crush_forward_tilt_per_frame: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_double("CrushForwardTiltPerFrame", None)
            }),
            phobos_crush_overlay_extra_forward_tilt: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_nullable_double("CrushOverlayExtraForwardTilt", None),
            ),
            phobos_crush_slowdown_multiplier: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_double("CrushSlowdownMultiplier", None)
            }),
            phobos_skip_crush_slowdown: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("SkipCrushSlowdown", None)
            }),
            phobos_passengers_by_size: crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_bool("Passengers.BySize", true)
            }),
            phobos_no_queue_up_to_enter: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("NoQueueUpToEnter", None)
            }),
            phobos_no_queue_up_to_unload: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("NoQueueUpToUnload", None)
            }),
            phobos_no_queue_up_to_enter_board_distance: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_nullable_int("NoQueueUpToEnter.BoardDistance", None),
            ),
            phobos_invulnerability: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::invulnerability_rules::PhobosInvulnerability::parse(section)
            }),
            phobos_warp_out: crate::rules::phobos_switch::phobos_read(|| {
                read_phobos_anim_vector(section, "WarpOut")
            }),
            phobos_warp_in: crate::rules::phobos_switch::phobos_read(|| {
                read_phobos_anim_vector(section, "WarpIn")
            }),
            phobos_chronoshift_warp_out: crate::rules::phobos_switch::phobos_read(|| {
                read_phobos_anim_vector(section, "Chronoshift.WarpOut")
            }),
            phobos_chronoshift_warp_in: crate::rules::phobos_switch::phobos_read(|| {
                read_phobos_anim_vector(section, "Chronoshift.WarpIn")
            }),
            phobos_warp_away: crate::rules::phobos_switch::phobos_read(|| {
                read_phobos_anim_vector(section, "WarpAway")
            }),
            phobos_chrono_trigger: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("ChronoTrigger", None)
            }),
            phobos_chrono_distance_factor: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("ChronoDistanceFactor", None)
            }),
            phobos_chrono_minimum_delay: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("ChronoMinimumDelay", None)
            }),
            phobos_chrono_range_minimum: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("ChronoRangeMinimum", None)
            }),
            phobos_chrono_delay: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("ChronoDelay", None)
            }),
            phobos_chrono_sphere_pre_delay: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("ChronoSpherePreDelay", None)
            }),
            phobos_chrono_sphere_delay: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("ChronoSphereDelay", None)
            }),
            // Replaced by the ordered retained Type reader in RuleSet.
            lepton_mind_control_offset: DEFAULT_LEPTON_MIND_CONTROL_OFFSET,
            build_cat: section
                .read_name("BuildCat", 0x20)
                .and_then(BuildCategory::from_ini),
            adjacent: section.read_int("Adjacent", 3),
            protect_with_wall: section.read_bool("ProtectWithWall", false),
            wants_extra_space: section.read_bool("WantsExtraSpace", false),
            base_normal,
            eligibile_for_ally_building,
            crewed: section.read_bool("Crewed", false),
            // Constructor empty vectors and -1 scalars: RuleSet's fixed
            // SOUNDMD binder owns the selection, order and feedback voice
            // reads, and MoveSound below.
            voice_select: Vec::new(),
            voice_select_enslaved: Vec::new(),
            voice_select_deactivated: Vec::new(),
            voice_move: Vec::new(),
            voice_attack: Vec::new(),
            voice_attack_overrides: [const { None }; 4],
            voice_weapon_attacks: Vec::new(),
            voice_elite_weapon_attacks: Vec::new(),
            voice_elite_weapon_attack_suppressed: Vec::new(),
            warp_in_weapon: None,
            warp_in_min_range_weapon: None,
            warp_out_weapon: None,
            warp_in_weapon_use_distance_as_damage: false,
            voice_harvest: None,
            voice_deploy: None,
            voice_undeploy: None,
            voice_enter: None,
            ares_voice_repair: None,
            phobos_voice_ifv_repair: None,
            voice_capture: None,
            voice_pickup: None,
            prevent_attack_move: section.read_bool("PreventAttackMove", false),
            voice_die: section
                .read_sound_list("VoiceDie")
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            die_sounds: section
                .read_sound_list("DieSound")
                .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            create_sound: None,
            secret_lab: Default::default(),
            damage_sound: None,
            // Phobos `BuildingTypeExt::DisableDamageSound`
            // (`Ext/BuildingType/Body.cpp:245`), a BuildingType-only key.
            disable_damage_sound: category == ObjectCategory::Building
                && phobos_read(|| section.read_bool("DisableDamageSound", false)),
            promotion_sounds: [None, None],
            vehicle_thief_sounds: [None, None],
            move_sound: Vec::new(),
            crashing_sound: section.read_name("CrashingSound", 0x80).map(str::to_owned),
            voice_crashing: section.read_name("VoiceCrashing", 0x80).map(str::to_owned),
            // Native constructors store -1; the process owner later binds
            // these references against its fixed SOUNDMD catalog.
            sinking_sound: None,
            voice_sinking: None,
            voice_falling: None,
            voice_comment: Vec::new(),
            // TechnoTypeClass+0x560 starts at -1. RuleSet's fixed SOUNDMD
            // binder later resolves the layered ReadINI7133BA reference.
            turret_rotate_sound: None,
            // `+0x5A8`/`+0x5AC` start at -1; the binder resolves them like
            // `TurretRotateSound=`.
            activate_sound: None,
            deactivate_sound: None,
            // ObjectTypeClass+0x1F4 starts at -1 (5F7140); the binder resolves
            // the layered ReadINI5F93C1 reference.
            ambient_sound: None,
            impact_water_sound: section
                .read_name("ImpactWaterSound", 0x80)
                .map(str::to_owned),
            impact_land_sound: section
                .read_name("ImpactLandSound", 0x80)
                .map(str::to_owned),
            voice_feedback: Vec::new(),
            voice_special_attack: Vec::new(),
            // ObjectTypeCtor5F713A; ProcessedType projects the retained
            // fixed-Voc binding from inherited ReadINI5F938B..5F93D5.
            crush_sound: None,
            deploy_sound: section.read_name("DeploySound", 0x80).map(str::to_owned),
            buildup_sound: None,
            working_sound: None,
            not_working_sound: None,
            undeploy_sound: section.read_name("UndeploySound", 0x80).map(str::to_owned),
            enter_water_sound: None,
            leave_water_sound: None,
            packup_sound: section.read_name("PackupSound", 0x80).map(str::to_owned),
            enter_transport_sound: section
                .read_name("EnterTransportSound", 0x80)
                .map(str::to_owned),
            leave_transport_sound: section
                .read_name("LeaveTransportSound", 0x80)
                .map(str::to_owned),
            chrono_in_sound: section.read_name("ChronoInSound", 0x80).map(str::to_owned),
            chrono_out_sound: section.read_name("ChronoOutSound", 0x80).map(str::to_owned),
            // Native relative order: ManualReload713352, TurretSpins713357,
            // TiltCrashJumpjet713386, then Turret. The shared bool reader
            // retains earlier-layer values when a later token is malformed.
            manual_reload: section.read_bool("ManualReload", false),
            turret_spins: section.read_bool("TurretSpins", false),
            tilt_crash_jumpjet: section.read_bool("TiltCrashJumpjet", false),
            has_turret: section.read_bool("Turret", false),
            // gamemd writes a separate UnitType +0x398=10 for Harvester/Weeder,
            // but ROT= remains the parsed TechnoType +0x71C facing-rate field.
            turret_rot: section.read_int("ROT", 0),
            // Constructor values. Recoil, Airstrike and RadialFireSegments
            // are read only by the ordered Process owner (`native_processing`),
            // whose retained per-pass result `RuleSet` publishes.
            recoil: crate::rules::recoil::RecoilConfig::default(),
            airstrike: crate::rules::airstrike::AirstrikeSettings::default(),
            radial_fire_segments: 0,
            // Slot 9's record, which ReadINI fills from the rules INI in this
            // order (`0x00464450..0x00464647`): the two names into `char[16]`,
            // then X, Y, ZAdjust, YSort and the voxel flag.
            //
            // RESIDUAL: gamemd copies the normal name into an empty damaged
            // one in each pass (`0x004644FD`), so the copy from the first pass
            // stays. Trigger: a later rules layer (mode INI or map) renames
            // `TurretAnim` and no layer sets `TurretAnimDamaged`; effect: the
            // damaged building shows the new name here, the first layer's
            // name in gamemd. No retail type has an SHP turret.
            turret_anim: section.read_name("TurretAnim", 0x10).map(str::to_uppercase),
            turret_anim_damaged: section
                .read_name("TurretAnimDamaged", 0x10)
                .or_else(|| section.read_name("TurretAnim", 0x10))
                .map(str::to_uppercase),
            turret_anim_is_voxel: section.read_bool("TurretAnimIsVoxel", false),
            turret_anim_x: section.read_int("TurretAnimX", 0),
            turret_anim_y: section.read_int("TurretAnimY", 0),
            turret_anim_z_adjust: section.read_int("TurretAnimZAdjust", 0),
            turret_anim_y_sort: section.read_int("TurretAnimYSort", 0),
            // Phobos BuildingTypeExt::ExtData::LoadFromINIFile.
            // `TurretAnim` frame counts are `Valueable<int>` reads: an
            // invalid pass keeps the earlier layer's value. Counts clamp to
            // the SHP frame-index range; rates clamp to at least one game
            // frame so a zero/negative rate advances like the native
            // `++tick >= rate` test.
            turret_anim_idle_frames: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_ares_int("TurretAnim.IdleFrames", 1)
                        .clamp(0, 0xFFFF)
                })
            } else {
                1
            },
            turret_anim_low_power_idle_frames: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_ares_int("TurretAnim.LowPowerIdleFrames", 0)
                        .clamp(0, 0xFFFF)
                })
            } else {
                0
            },
            turret_anim_firing_frames: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_ares_int("TurretAnim.FiringFrames", 0)
                        .clamp(0, 0xFFFF)
                })
            } else {
                0
            },
            turret_anim_low_power_firing_frames: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_ares_int("TurretAnim.LowPowerFiringFrames", 0)
                        .clamp(0, 0xFFFF)
                })
            } else {
                0
            },
            turret_anim_idle_rate: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_ares_int("TurretAnim.IdleRate", 1)
                        .clamp(1, 0xFFFF)
                })
            } else {
                1
            },
            turret_anim_firing_rate: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_ares_int("TurretAnim.FiringRate", 1)
                        .clamp(1, 0xFFFF)
                })
            } else {
                1
            },
            // Native order after TurretAnimIsVoxel (0x00464647): the
            // `BarrelAnimIsVoxel` bool (0x00464661), the VoxelBarrelFile name
            // this port does not read (0x0046467E, retained above), then the
            // `Read3Int` pivot triples (0x00464697..0x004646E9) whose
            // self-default keeps an earlier layer's triple. VERA does not
            // read the barrel-end triple (0x00464712); see `BarrelVoxelOffsets`.
            barrel_anim_is_voxel: section.read_bool("BarrelAnimIsVoxel", false),
            barrel_voxel: BarrelVoxelOffsets {
                pitch_pivot: section.read_coord3_fold("VoxelBarrelOffsetToPitchPivotPoint", [0; 3]),
                rotate_pivot: section
                    .read_coord3_fold("VoxelBarrelOffsetToRotatePivotPoint", [0; 3]),
                building_pivot: section
                    .read_coord3_fold("VoxelBarrelOffsetToBuildingPivotPoint", [0; 3]),
            },
            guard_range: present_range("GuardRange"),
            air_range_bonus: present_range("AirRangeBonus"),
            // Default no (passive acquisition off unless the type opts in).
            opportunity_fire: section.read_bool("OpportunityFire", false),
            // Default yes (retaliation allowed unless the type opts out).
            can_retaliate: section.read_bool("CanRetaliate", true),
            no_manual_fire: ares_way && section.read_ares_bool("NoManualFire", false),
            // TechnoTypeExt +0x304 and +0x4C4 (constructor false/true), and
            // +0x46C below: read in every Rules mode, and only Ares code
            // consumes them.
            ares_immune_to_abduction: section.read_ares_bool("ImmuneToAbduction", false),
            ignores_firestorm: ares_way && section.read_bool("IgnoresFirestorm", false),
            ares_passengers_by_size: section.read_ares_bool("Passengers.BySize", true),
            saboteur: section.read_ares_bool("Saboteur", false),
            infiltration: Default::default(),
            building_type_ext: Default::default(),
            // Phobos `BuildingTypeExt::Cloning_Powered` (`Cloning.Powered=`):
            // only a BuildingType reads it; every other category keeps true.
            cloning_powered: category != ObjectCategory::Building
                || phobos_read(|| section.read_bool("Cloning.Powered", true)),
            veterancy: Default::default(),
            promotion_eva: [None, None],
            lost_eva: None,
            academy: Default::default(),
            production: Default::default(),
            ares_cursors: Default::default(),
            keep_alive: if ares_way {
                section.read_ares_nullable_bool("KeepAlive", None)
            } else {
                None
            },
            convert_script: None,
            convert_water: None,
            convert_land: None,
            water_image: None,
            turret_rot_override: None,
            spotlight: Default::default(),
            driver: Default::default(),
            selection_group: String::new(),
            bounty: Default::default(),
            crew: Default::default(),
            techno_combat: Default::default(),
            cloak_power: Default::default(),
            cloak_sounds: [None, None],
            factory_owners: Default::default(),
            explicit_factory: Default::default(),
            // ReadINI7144AF then7144C9. The shared bool reader folds only
            // post-allocation passes retained by native_processing, preserving
            // an earlier false when a later key is missing or malformed.
            can_approach_target: section.read_bool("CanApproachTarget", true),
            approach_target_pursuit_target: phobos_read(|| {
                let legacy = section.read_bool("AttackMove.PursuitTarget", false);
                section.read_bool("ApproachTarget.PursuitTarget", legacy)
            }),
            approach_target_stop_when_in_range: phobos_read(|| {
                let legacy =
                    section.read_phobos_nullable_bool("AttackMove.StopWhenTargetAcquired", None);
                section.read_phobos_nullable_bool("ApproachTarget.StopWhenInRange", legacy)
            }),
            // TechnoTypeExt::KeepTargetOnMove (Body.cpp:1167-1170), same
            // section and read order: flag, weapon slot, pursuit, distance.
            keep_target_on_move: phobos_read(|| section.read_bool("KeepTargetOnMove", false)),
            keep_target_on_move_weapon: phobos_read(|| {
                section.read_int("KeepTargetOnMove.Weapon", -1)
            }),
            keep_target_on_move_no_more_pursuit: phobos_read(|| {
                section.read_bool("KeepTargetOnMove.NoMorePursuit", true)
            }),
            keep_target_on_move_extra_distance: phobos_read(|| {
                section.read_phobos_leptons("KeepTargetOnMove.ExtraDistance", 0)
            }),
            can_recalc_approach_target: section.read_bool("CanRecalcApproachTarget", true),
            // Default yes. The INI spelling really is "Aquire" — do not correct it.
            can_passive_acquire: section.read_bool("CanPassiveAquire", true),
            doggie: category == ObjectCategory::Infantry && section.read_bool("Doggie", false),
            detection_distance: if category == ObjectCategory::Infantry {
                section.read_int("DetectionDistance", 0)
            } else {
                0
            },
            can_beach: category == ObjectCategory::Vehicle && section.read_bool("CanBeach", false),
            spray_attack: section.read_bool("SprayAttack", false),
            distributed_fire: section.read_bool("DistributedFire", false),
            vhp_scan: VhpScan::read_ini(section),
            explodes: section.read_bool("Explodes", false),
            veteran_abilities,
            elite_abilities,
            immune_to_crit: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("ImmuneToCrit", false)
            }),
            veteran_crit_chance: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_double("VeteranCritChance", None)
            }),
            veteran_range: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_double("VeteranRange", None)
            }),
            phobos_abilities,
            self_healing: section.read_bool("SelfHealing", false),
            // Constructor null; only the ordered Process owner reads it.
            death_weapon: None,
            // A float field (`FSTP dword` at `0x0071232B`).
            death_weapon_damage_modifier: section.read_float("DeathWeaponDamageModifier", 1.0),
            super_weapon: section.read_name("SuperWeapon", 0x20).map(str::to_owned),
            super_weapon2: section.read_name("SuperWeapon2", 0x20).map(str::to_owned),
            super_weapon_per_building: section.read_bool("SuperWeaponPerBuilding", false),
            additional_super_weapons: Vec::new(),
            ore_gathering: PhobosOreGathering::default(),
            paradrop_mission: phobos_read(|| {
                section.read_phobos_nullable_mission("ParadropMission", None)
            }),
            ai_paradrop_mission: phobos_read(|| {
                section.read_phobos_nullable_mission("AIParadropMission", None)
            }),
            // Phobos keeps these in AircraftTypeExt too, so only an aircraft
            // type's own section carries them.
            paradrop_delay: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_int("ParadropDelay", None)
                } else {
                    None
                }
            }),
            paradrop_end_delay: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_int("ParadropEndDelay", None)
                } else {
                    None
                }
            }),
            nuke_silo: section.read_bool("NukeSilo", false),
            charged_anim_time: section.read_float("ChargedAnimTime", 999.0),
            spy_sat: section.read_bool("SpySat", false),
            gap_generator: section.read_bool("GapGenerator", false),
            radar: section.read_bool("Radar", false),
            flight_weapons: if category == ObjectCategory::Aircraft {
                section
                    .read_name("Flight.AA", 0x80)
                    .zip(section.read_name("Flight.Bomb", 0x80))
                    .map(|(aa, bomb)| Box::new([aa.to_owned(), bomb.to_owned()]))
            } else {
                None
            },
            fuel_range: section.read_int("Fuel.Range", 0).clamp(0, 16384) as u16,
            fuel_cargo: section.read_int("Fuel.Cargo", 0).clamp(0, 1024) as u16,
            fuel_radius: section.read_int("Fuel.Radius", 0).clamp(0, 16) as u8,
            fuel_initial: section.read_int("Fuel.Initial", 100).clamp(0, 100) as u8,
            fuel_production: section.read_int("Fuel.Production", 0).clamp(0, 65535) as u16,
            fuel_well: section.read_bool("Fuel.Well", false),
            radar_arc: match section.read_int("Radar.Arc", 360) {
                arc @ 1..=359 => arc as u16,
                _ => 360,
            },
            radar_invisible: section.read_bool("RadarInvisible", false),
            radar_invisible_to_house: crate::rules::phobos_switch::phobos_read(|| {
                // Phobos `Nullable<AffectedHouse>` (`allowNone=false`): every
                // rules pass replaces the value; an empty pass keeps it,
                // `<default>` resets it and an unknown token is ignored.
                // Phobos also resets on a whitespace-only pass, which VERA's
                // INI parser trims to empty. With no value the use site asks
                // for enemies, as stock `RadarInvisible` plays.
                section.read_string_with(
                    "RadarInvisibleToHouse",
                    2048,
                    crate::rules::phobos_shields::AffectedHouse::ENEMIES,
                    |current, raw| {
                        if raw.eq_ignore_ascii_case("<default>") {
                            crate::rules::phobos_shields::AffectedHouse::ENEMIES
                        } else {
                            crate::rules::phobos_shields::AffectedHouse::parse(raw)
                                .unwrap_or(current)
                        }
                    },
                )
            }),
            radar_visible: section.read_bool("RadarVisible", false),
            insignificant: section.read_bool("Insignificant", false),
            to_protect: section.read_bool("ToProtect", false),
            harvester: section.read_bool("Harvester", false),
            crate_goodie: section.read_bool("CrateGoodie", false),
            crate_goodie_reroll_chance: if category == ObjectCategory::Vehicle {
                // Phobos `UnitTypeExt::LoadFromINIFile` reads this key; a
                // BuildingType's section has no such field.
                crate::rules::phobos_switch::phobos_read(|| {
                    NativeF64Bits::from_bits(
                        section
                            .read_phobos_double("CrateGoodie.RerollChance", 0.0)
                            .to_bits(),
                    )
                })
            } else {
                NativeF64Bits::from_bits(0.0_f64.to_bits())
            },
            carries_crate: category == ObjectCategory::Vehicle
                && section.read_bool("CarriesCrate", false),
            spawned: section.read_bool("Spawned", false),
            refinery: section.read_bool("Refinery", false),
            weeder: section.read_bool("Weeder", false),
            harvester_can_guard_area: category == ObjectCategory::Vehicle
                && crate::rules::phobos_switch::phobos_read(|| {
                    section
                        .read_phobos_nullable_bool("Harvester.CanGuardArea", Some(false))
                        .unwrap_or(false)
                }),
            harvester_can_guard_area_require_target: category == ObjectCategory::Vehicle
                && crate::rules::phobos_switch::phobos_read(|| {
                    section
                        .read_phobos_nullable_bool(
                            "Harvester.CanGuardArea.RequireTarget",
                            Some(false),
                        )
                        .unwrap_or(false)
                }),
            harvester_scan_after_unload: if category == ObjectCategory::Vehicle {
                crate::rules::phobos_switch::phobos_read(|| {
                    section.read_phobos_nullable_bool("HarvesterScanAfterUnload", None)
                })
            } else {
                None
            },
            harvester_load_rate: if category == ObjectCategory::Vehicle {
                crate::rules::phobos_switch::phobos_read(|| {
                    section.read_phobos_nullable_int("HarvesterLoadRate", None)
                })
            } else {
                None
            },
            harvester_dump_frames: if category == ObjectCategory::Vehicle {
                crate::rules::phobos_switch::phobos_read(|| {
                    section
                        .read_phobos_nullable_double("HarvesterDumpRate", None)
                        .map(crate::rules::ruleset::general::dump_gate_frames)
                })
            } else {
                None
            },
            harvester_dump_amount: if category == ObjectCategory::Vehicle {
                crate::rules::phobos_switch::phobos_read(|| {
                    section
                        .read_phobos_nullable_double("HarvesterDumpAmount", None)
                        .map(|amount| amount as f32)
                })
            } else {
                None
            },
            dock_unload: section.read_bool("DockUnload", false),
            bib: section.read_bool("Bib", false),
            gate: section.read_bool("Gate", false),
            // Double fields (`0x00714B94`, `0x00460DE0`).
            deploy_time_ticks: native_minutes_to_ticks(section.read_double("DeployTime", 0.0)),
            gate_close_delay_ticks: native_minutes_to_ticks(
                section.read_double("GateCloseDelay", 0.0),
            ),
            storage: section.read_int("Storage", 0),
            // Constructor null and empty; only the ordered Process owner
            // reads them.
            free_unit: None,
            dock: Vec::new(),
            queueing_cell: [0, 0], // merged from art.ini later
            pads: Vec::new(),      // merged from art.ini later
            hidden_occupancy: BuildingHiddenOccupancyProfile::default(),
            base_reservation_spacing: None,
            // Constructor nulls; only the ordered Process owner reads them.
            unloading_class: None,
            deploying_anim: None,
            deploying_anims: Vec::new(),
            deploying_anim_keep_unit_visible: false,
            deploying_anim_reverse_for_undeploy: true,
            deploying_anim_use_unit_drawer: true,
            deploying_anim_allow_any_direction: false,
            deploy_dir: None,
            is_simple_deployer_consider_pathfinding: false,
            is_simple_deployer_disallowed_land_types: None,
            ammo: section.read_int("Ammo", -1),
            initial_ammo: section.read_int("InitialAmmo", -1),
            // Phobos UnitTypeExt only, so other categories neither read the
            // key nor open the Phobos switch with it.
            ammo_add_on_deploy: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_int("Ammo.AddOnDeploy", 0))
            } else {
                0
            },
            ammo_auto_deploy_min: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_int("Ammo.AutoDeployMinimumAmount", -1))
            } else {
                -1
            },
            ammo_auto_deploy_max: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_int("Ammo.AutoDeployMaximumAmount", -1))
            } else {
                -1
            },
            ammo_deploy_unlock_min: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_int("Ammo.DeployUnlockMinimumAmount", -1))
            } else {
                -1
            },
            ammo_deploy_unlock_max: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_int("Ammo.DeployUnlockMaximumAmount", -1))
            } else {
                -1
            },
            amphibious_enter: phobos_read(|| {
                section.read_phobos_nullable_bool("AmphibiousEnter", None)
            }),
            amphibious_unload: phobos_read(|| {
                section.read_phobos_nullable_bool("AmphibiousUnload", None)
            }),
            image_condition_yellow: phobos_read(|| {
                section
                    .read_type_name("Image.ConditionYellow", 0x80)
                    .map(str::to_owned)
            }),
            image_condition_red: phobos_read(|| {
                section
                    .read_type_name("Image.ConditionRed", 0x80)
                    .map(str::to_owned)
            }),
            water_image_condition_yellow: if category == ObjectCategory::Vehicle {
                phobos_read(|| {
                    section
                        .read_type_name("WaterImage.ConditionYellow", 0x80)
                        .map(str::to_owned)
                })
            } else {
                None
            },
            water_image_condition_red: if category == ObjectCategory::Vehicle {
                phobos_read(|| {
                    section
                        .read_type_name("WaterImage.ConditionRed", 0x80)
                        .map(str::to_owned)
                })
            } else {
                None
            },
            jumpjet_tilt: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_nullable_bool("JumpjetTilt", None))
            } else {
                None
            },
            jumpjet_tilt_forward_accel_factor: if category == ObjectCategory::Vehicle {
                phobos_read(|| {
                    section.read_phobos_nullable_double("JumpjetTilt.ForwardAccelFactor", None)
                })
            } else {
                None
            },
            jumpjet_tilt_forward_speed_factor: if category == ObjectCategory::Vehicle {
                phobos_read(|| {
                    section.read_phobos_nullable_double("JumpjetTilt.ForwardSpeedFactor", None)
                })
            } else {
                None
            },
            jumpjet_tilt_sideways_rotation_factor: if category == ObjectCategory::Vehicle {
                phobos_read(|| {
                    section.read_phobos_nullable_double("JumpjetTilt.SidewaysRotationFactor", None)
                })
            } else {
                None
            },
            jumpjet_tilt_sideways_speed_factor: if category == ObjectCategory::Vehicle {
                phobos_read(|| {
                    section.read_phobos_nullable_double("JumpjetTilt.SidewaysSpeedFactor", None)
                })
            } else {
                None
            },
            turret_response: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_nullable_bool("TurretResponse", None))
            } else {
                None
            },
            deploy_skip_passenger_unload: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_bool("Deploy.SkipPassengerUnload", false))
            } else {
                false
            },
            deploy_no_passenger: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_bool("Deploy.NoPassenger", false))
            } else {
                false
            },
            deploy_no_tiberium: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_bool("Deploy.NoTiberium", false))
            } else {
                false
            },
            hover_drownable: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_nullable_bool("HoverDrownable", None))
            } else {
                None
            },
            default_mirage_disguises: if category == ObjectCategory::Vehicle {
                phobos_read(|| {
                    // Phobos `NullableVector<TerrainTypeClass*>::Read` resets
                    // the override when the whole value is `<default>`; an
                    // absent/cleared field falls back to `[General]`.
                    if section
                        .read_name("DefaultMirageDisguises", 2048)
                        .is_some_and(|raw| raw.eq_ignore_ascii_case("<default>"))
                    {
                        return None;
                    }
                    crate::rules::laser_trail_type::read_name_tokens(
                        section,
                        "DefaultMirageDisguises",
                    )
                })
            } else {
                None
            },
            // TechnoTypeClass::ReadINI71486A..7148B2, raw signed frames.
            // The retained section folds each reached pass with its current
            // member as the next default; no time conversion or clamp.
            reload: section.read_int("Reload", 0),
            empty_reload: section.read_int("EmptyReload", -1),
            reload_increment: section.read_int("ReloadIncrement", 0),
            // ReadINI7148B8..7148EB: bool, then ReadDouble stored as float.
            damage_reduces_readiness: section.read_bool("DamageReducesReadiness", false),
            readiness_reduction_multiplier: section.read_float("ReadinessReductionMultiplier", 0.0),

            // Spawn manager pool. Constructor null; only the ordered Process
            // owner reads `Spawns=`.
            spawns: None,
            spawns_number: section.read_int("SpawnsNumber", 0).min(SPAWNS_NUMBER_LIMIT),
            spawn_regen_rate: section.read_int("SpawnRegenRate", 0).max(0) as u32,
            spawn_reload_rate: section.read_int("SpawnReloadRate", 0).max(0) as u32,
            missile_spawn: section.read_bool("MissileSpawn", false),
            no_spawn_alt: section.read_bool("NoSpawnAlt", false),

            // Slave Miner / economy fields
            // Constructor null; only the ordered Process owner reads it.
            enslaves: None,
            slaves_number: section.read_int("SlavesNumber", 0).min(SLAVES_NUMBER_LIMIT),
            slave_regen_rate: section.read_int("SlaveRegenRate", 0),
            slave_reload_rate: section.read_int("SlaveReloadRate", 0),
            slaved: section.read_bool("Slaved", false),
            fearless: section.read_bool("Fearless", false),
            fraidycat: section.read_bool("Fraidycat", false),
            // InfantryTypeCtor5237A1; only the ordered retained reader
            // supplies Civilian, independently of Image or House identity.
            civilian: false,
            // InfantryTypeClass's constructor sets Crawls (`+0xEBD`) to true
            // (`0x00523788`); the per-pass ART read projects over it
            // ([`InfantryArt`]). Other types have no such field.
            crawls: category == ObjectCategory::Infantry,
            secondary_fire_sequence_land_only: None,
            only_use_land_sequences: None,
            fire_up_frame: 0,
            fire_prone_frame: 0,
            secondary_fire_frame: 0,
            secondary_prone_frame: 0,
            harvest_rate: section.read_int("HarvestRate", 1),
            resource_gatherer: section.read_bool("ResourceGatherer", false),
            resource_destination: section.read_bool("ResourceDestination", false),
            ore_purifier: section.read_bool("OrePurifier", false),

            // Locomotor / movement fields
            // Absent key and unparseable CLSID both resolve to Teleport, which
            // is the type constructor's seed — see
            // `sim::movement::locomotion::install` for why there is one rule
            // here and not a per-category table.
            // `INIClass::ReadCLSID @ 0x00527920` copies `char[128]` and trims
            // before `CLSIDFromString`.
            locomotor,
            locomotor_alias,
            // InfantryType5236A0 and BuildingType45DD9D pass Foot0 to
            // TechnoType710AF0, stored7110E0. Original Infantry constructor and
            // ENGINEER retail-layer reads: rules_oracle/infantry_speed_type.
            // A UnitType keeps its -1 constructor seed here: only the ordered
            // Process owner reads it (`SpeedType::read_vehicle_pass`, retained
            // across admitted Rules passes), and `RuleSet` publishes that value.
            speed_type: if category == ObjectCategory::Vehicle {
                SpeedType::Invalid
            } else {
                section.read_speed_type(
                    "SpeedType",
                    if matches!(
                        category,
                        ObjectCategory::Building | ObjectCategory::Infantry
                    ) {
                        SpeedType::Foot
                    } else {
                        // AircraftTypeClass::AircraftTypeClass (0x0041C8B6) passes
                        // Winged (4) to TechnoTypeClass, stored at 0x007110E0.
                        SpeedType::Winged
                    },
                )
            },
            movement_zone: section
                .read_name("MovementZone", 0x20)
                .map(if crate::util::ra2_launch::enabled() {
                    MovementZone::from_ra2_ini
                } else {
                    MovementZone::from_ini
                })
                .unwrap_or_default(),
            movement_restricted_to: section.read_name("MovementRestrictedTo", 0x80).and_then(
                |value| {
                    LandType::ALL
                        .into_iter()
                        .find(|land| value.eq_ignore_ascii_case(land.section_name()))
                },
            ),
            // gamemd-derived: AircraftTypeClass::Constructor @ 0x0041C8B0 sets
            // TechnoTypeClass+0xD96 true after the parent constructor; the
            // ReadINI site @ 0x00714FE9 then applies an explicit key override.
            considered_aircraft: section
                .read_bool("ConsideredAircraft", category == ObjectCategory::Aircraft),
            // Phobos `TechnoTypeExt::TeamMember_ConsideredAs`, read in
            // `TechnoTypeExt::LoadFromINIFile` (`src/Ext/TechnoType/Body.cpp`).
            // The string list is kept even while Phobos is off; the team
            // definitions install the recruit map only when `RuleSet::phobos()`
            // says Phobos plays.
            team_member_considered_as: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_list("TeamMember.ConsideredAs", 0x800)
                    .map(|tokens| {
                        tokens
                            .into_iter()
                            .map(|token| token.trim().to_owned())
                            .filter(|token| !token.is_empty())
                            .collect()
                    })
                    .unwrap_or_default()
            }),
            zfudge_cliff: section.read_int("ZFudgeCliff", 10),
            zfudge_column: section.read_int("ZFudgeColumn", 5),
            zfudge_tunnel: section.read_int("ZFudgeTunnel", 10),
            zfudge_bridge: section.read_int("ZFudgeBridge", 0),
            too_big_to_fit_under_bridge: section.read_bool("TooBigToFitUnderBridge", false),
            crashable: section.read_bool("Crashable", false),
            aircraft_crashable: None,
            curtain_modifiers: [NativeF64Bits::ONE; 2],
            teleporter: section.read_bool("Teleporter", false),
            move_to_shroud: section.read_bool("MoveToShroud", category != ObjectCategory::Aircraft),
            hover_attack: section.read_bool("HoverAttack", false),
            balloon_hover: section.read_bool("BalloonHover", false),
            target_laser: section.read_bool("TargetLaser", false),
            is_simple_deployer: section.read_bool("IsSimpleDeployer", false),
            is_limpet_mine: category == ObjectCategory::Building
                && section.read_bool("IsLimpetMine", false),
            is_limpet_drone: category == ObjectCategory::Vehicle
                && section.read_bool("IsLimpetDrone", false),
            small_visceroid: category == ObjectCategory::Vehicle
                && section.read_bool("SmallVisceroid", false),
            large_visceroid: category == ObjectCategory::Vehicle
                && section.read_bool("LargeVisceroid", false),
            tiberium_heal: ares_way && section.read_bool("TiberiumHeal", false),
            deploy_to_land: section.read_bool("DeployToLand", false),
            airport_bound: section.read_bool("AirportBound", false),
            // Phobos `AircraftTypeExt::LandingDir`, read only from an
            // `[AircraftTypes]` section. `Nullable<int>`: `<default>` and
            // `none` clear it, and negative values stay valid.
            phobos_landing_dir: phobos_read(|| {
                (category == ObjectCategory::Aircraft)
                    .then(|| section.read_phobos_nullable_int("LandingDir", None))
                    .flatten()
            }),
            // Phobos `AircraftTypeExt` (`Ext/AircraftType/Body.cpp`): only an
            // `[AircraftTypes]` section carries these. Every nullable value
            // defers to the effective extended-missions answer or to the
            // global UnlandDamage; the accessors resolve that.
            phobos_extended_aircraft_missions: phobos_read(|| {
                (category == ObjectCategory::Aircraft)
                    .then(|| section.read_phobos_nullable_bool("ExtendedAircraftMissions", None))
                    .flatten()
            }),
            phobos_extended_aircraft_smooth_moving: phobos_read(|| {
                (category == ObjectCategory::Aircraft)
                    .then(|| {
                        section.read_phobos_nullable_bool(
                            "ExtendedAircraftMissions.SmoothMoving",
                            None,
                        )
                    })
                    .flatten()
            }),
            phobos_extended_aircraft_early_descend: phobos_read(|| {
                (category == ObjectCategory::Aircraft)
                    .then(|| {
                        section.read_phobos_nullable_bool(
                            "ExtendedAircraftMissions.EarlyDescend",
                            None,
                        )
                    })
                    .flatten()
            }),
            phobos_extended_aircraft_rear_approach: phobos_read(|| {
                (category == ObjectCategory::Aircraft)
                    .then(|| {
                        section.read_phobos_nullable_bool(
                            "ExtendedAircraftMissions.RearApproach",
                            None,
                        )
                    })
                    .flatten()
            }),
            phobos_extended_aircraft_fast_scramble: phobos_read(|| {
                (category == ObjectCategory::Aircraft)
                    .then(|| {
                        section.read_phobos_nullable_bool(
                            "ExtendedAircraftMissions.FastScramble",
                            None,
                        )
                    })
                    .flatten()
            }),
            phobos_extended_aircraft_unland_damage: phobos_read(|| {
                (category == ObjectCategory::Aircraft)
                    .then(|| {
                        section
                            .read_phobos_nullable_int("ExtendedAircraftMissions.UnlandDamage", None)
                    })
                    .flatten()
            }),
            // Phobos `AircraftTypeExt::CurleyShuffle`: only an AircraftType
            // has this nullable override; `[General] CurleyShuffle` remains the
            // fallback the attack facts resolve against.
            curley_shuffle: phobos_read(|| {
                if category == ObjectCategory::Aircraft {
                    section.read_phobos_nullable_bool("CurleyShuffle", None)
                } else {
                    None
                }
            }),
            fighter: section.read_bool("Fighter", false),
            fly_by: section.read_bool("FlyBy", false),
            fly_back: section.read_bool("FlyBack", false),
            landable: section.read_bool("Landable", false),
            carryall: section.read_bool("Carryall", false),
            aircraft_trailer: Default::default(),
            // gamemd-derived: `TechnoTypeClass::ReadINI` reads `JumpJet` into
            // its own boolean at `+0xD94` (`0x007151EC PUSH 0x843640` ->
            // `0x00715200 MOV [EBP+0xD94],AL`), the last member of the same
            // straight-line run that reads the nine parameters below. It is a
            // sibling of theirs, not a gate on them.
            jumpjet: section.read_bool("JumpJet", false),
            // gamemd-derived: the nine `Jumpjet*` parameters are read
            // unconditionally for every section — `TechnoTypeClass::ReadINI`
            // `0x00715020`-`0x0071520F` contains no branch instruction at all,
            // so `JumpJet=` cannot gate them. Both stock sections that take
            // their Jumpjet locomotor from the GUID alone, `[ZEP]` (Kirov,
            // `JumpjetHeight=750`) and `[DISK]` (Floating Disc, likewise 750),
            // omit `JumpJet=`; gating the block on it threw away all nine of
            // their authored keys and dropped both units to the constructor's
            // 500-lepton hover. Only the Jumpjet locomotor consults these —
            // the parameter copy at `0x0054AD30` reads `+0xD70`..`+0xD8C` off
            // the type — so carrying them on every `ObjectType`, as
            // `TechnoTypeClass` does, changes nothing for other locomotors.
            jumpjet_params: JumpjetParams::from_ini_section_with_defaults(
                section,
                &jumpjet_defaults.params,
            ),
            jumpjet_params_stock: JumpjetParams::from_ini_section(section),
            jumpjet_climb_ignore_building: phobos_read(|| {
                section
                    .read_phobos_nullable_bool("JumpjetClimbIgnoreBuilding", None)
                    .unwrap_or(jumpjet_defaults.climb_ignore_building)
            }),
            jumpjet_rotate_on_crash: phobos_read(|| {
                section
                    .read_phobos_nullable_bool("JumpjetRotateOnCrash", None)
                    .unwrap_or(jumpjet_defaults.rotate_on_crash)
            }),
            jumpjet_allow_layer_deviation: phobos_read(|| {
                section
                    .read_phobos_nullable_bool("JumpjetAllowLayerDeviation", None)
                    .unwrap_or(jumpjet_defaults.allow_layer_deviation)
            }),
            jumpjet_crash_rot: phobos_read(|| {
                section
                    .read_phobos_nullable_int("CrashROT", None)
                    .unwrap_or(-1)
            }),
            // Phobos stores this in `UnitTypeExt`, so only a Vehicle type
            // reads it; the same key on an Infantry or Aircraft type is not a
            // Phobos input and does not turn the switch on.
            no_turret_track_target: if category == ObjectCategory::Vehicle {
                phobos_read(|| section.read_phobos_nullable_bool("NoTurret.TrackTarget", None))
            } else {
                None
            },

            // Crush properties. `Crushable=` is the one key whose default is
            // category-dependent: the ObjectTypeClass constructor clears the
            // byte, but the InfantryTypeClass constructor overwrites it with 1,
            // so every infantry type defaults `Crushable=yes` and everything
            // else defaults no. Stock rulesmd leaves the key off ~35 infantry
            // sections (Conscript, Engineer, Flak Trooper, ...), so a blanket
            // `false` here makes most of the game's infantry un-crushable.
            crushable: section.read_bool("Crushable", category == ObjectCategory::Infantry),
            deployed_crushable: section.read_bool("DeployedCrushable", true),
            crusher: section.read_bool("Crusher", false),
            tilts_when_crushes: section.read_bool("TiltsWhenCrushes", true),
            omni_crusher: section.read_bool("OmniCrusher", false),
            omni_crush_resistant: section.read_bool("OmniCrushResistant", false),
            immune_to_radiation: section.read_bool("ImmuneToRadiation", false),
            immune_to_veins: section.read_bool("ImmuneToVeins", false),
            damage_self: section.read_bool("DamageSelf", false),
            immune: section.read_bool("Immune", false),
            type_immune: section.read_bool("TypeImmune", false),
            emp: None,
            promotion_abilities: None,
            self_attach_effect: None,
            cloak_allowed: true,
            immune_to_psionics: section
                .read_bool("ImmuneToPsionics", category == ObjectCategory::Building),
            warpable: section.read_bool("Warpable", true),
            bombable: section.read_bool("Bombable", true),
            bomb_sight: section.read_int("BombSight", 0),
            mind_control_ring_offset: section.read_int("MindControlRingOffset", 0x8C),
            // Ctor710FA5=-1; bind_scalar_sound_references owns the fixed
            // Voc lookup, including registered none spellings.
            mind_cleared_sound: None,
            mind_control_range_limit: phobos_read(|| {
                section.read_phobos_leptons("MindControlRangeLimit", 0)
            }),
            mind_control_ignore_size: phobos_read(|| {
                section.read_phobos_nullable_bool("MindControl.IgnoreSize", None)
            }),
            mind_control_size: phobos_read(|| section.read_phobos_int("MindControlSize", 1)),
            mind_control_link_visible_to_house: phobos_read(|| {
                section.read_phobos_nullable_with(
                    "MindControlLink.VisibleToHouse",
                    None,
                    crate::rules::phobos_shields::AffectedHouse::parse,
                )
            }),
            multi_mind_control_release_victim: phobos_read(|| {
                section.read_phobos_nullable_bool("MultiMindControl.ReleaseVictim", None)
            }),
            overload_count: phobos_read(|| {
                section.read_phobos_nullable_int_list("Overload.Count", None)
            }),
            overload_damage: phobos_read(|| {
                section.read_phobos_nullable_int_list("Overload.Damage", None)
            }),
            overload_frames: phobos_read(|| {
                section.read_phobos_nullable_int_list("Overload.Frames", None)
            }),
            overload_death_sound: None,
            overload_particle_sys: phobos_read(|| {
                section.read_phobos_nullable_with("Overload.ParticleSys", None, |raw| {
                    Some(raw.to_owned())
                })
            }),
            overload_particle_sys_count: phobos_read(|| {
                section.read_phobos_nullable_int("Overload.ParticleSysCount", None)
            }),
            convert_reset_mind_control: phobos_read(|| {
                section.read_phobos_nullable_bool("Convert.ResetMindControl", None)
            }),
            immune_to_psionic_weapons: section.read_bool(
                "ImmuneToPsionicWeapons",
                category == ObjectCategory::Building,
            ),
            immune_to_poison: section.read_bool("ImmuneToPoison", false),

            // Constructor nulls; only the ordered Process owner reads them.
            deploys_into: None,
            undeploys_into: None,
            powers_unit: None,
            powered_unit: section.read_bool("PoweredUnit", false),
            // `ReadInt(DeployFacing, field >> 5) << 5` (`0x00460C6C..0x00460C86`).
            deploy_facing: (section.read_int("DeployFacing", 0x80 >> 5).clamp(0, 7) as u8) << 5,
            construction_yard: section.read_bool("ConstructionYard", false),
            build_const_eligible: false,
            base_plan_type_index: -1,
            // BuildingTypeClass__ReadINI 0x00460FFC..0x00461010 writes
            // `IsBaseDefense=` to BuildingType+0x1706; constructor default false.
            is_base_defense: section.read_bool("IsBaseDefense", false),
            hover_pad: building_bool(section, category, "HoverPad"),
            is_temple: building_bool(section, category, "IsTemple"),
            is_plug: building_bool(section, category, "IsPlug"),
            anti_air_value: building_int(section, category, "AntiAirValue"),
            anti_armor_value: building_int(section, category, "AntiArmorValue"),
            anti_infantry_value: building_int(section, category, "AntiInfantryValue"),
            factory_rtti: if category == ObjectCategory::Building {
                section.read_factory("Factory", 0)
            } else {
                0
            },
            // `BuildingTypeClass::ReadINI` alone reads it (`0x00460A79`).
            weapons_factory: building_bool(section, category, "WeaponsFactory"),
            armory,
            gdi_barracks,
            nod_barracks,
            yuri_barracks,
            cloning: section.read_bool("Cloning", false),
            // Phobos `BuildingTypeExt::InitialStrength_Cloning`
            // (`Body.cpp:669`), read only for a building section.
            initial_strength_cloning: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section.read_phobos_partial_double_pair(
                        "InitialStrength.Cloning",
                        PartialDoublePair::single(1.0),
                    )
                })
            } else {
                PartialDoublePair::single(1.0)
            },
            // Read3Int (`0x00460FCD`).
            exit_coord: section
                .read_coord3_value("ExitCoord")
                .map(|[x, y, z]| (x, y, z)),
            // Phobos `BuildingTypeExt::BarracksExitCell` (`Body.cpp:713`), a
            // `Nullable<Point2D>` read only from a building section. `<default>`
            // and `none` clear it; a two-token read sets the cell offset.
            phobos_barracks_exit_cell: phobos_read(|| {
                (category == ObjectCategory::Building)
                    .then(|| section.read_phobos_nullable_int_pair("BarracksExitCell", None))
                    .flatten()
            }),
            // Phobos `BuildingTypeExt::BuildingRadioLink_SyncOwner`
            // (`Body.cpp:730`), a `Nullable<bool>` from a building section.
            phobos_building_radio_link_sync_owner: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section.read_phobos_nullable_bool("BuildingRadioLink.SyncOwner", None)
                })
            } else {
                None
            },

            // Cursor / interaction capability flags. An InfantryType's
            // Engineer, C4, Infiltrate and Agent start at the constructor's
            // false: only the ordered Process owner reads them
            // (`InfantryInfiltration`), and `RuleSet` publishes its result.
            engineer: category != ObjectCategory::Infantry && section.read_bool("Engineer", false),
            ivan: category == ObjectCategory::Infantry && section.read_bool("Ivan", false),
            infiltrate: false,
            agent: false,
            deployer: section.read_bool("Deployer", false),
            capturable: section.read_bool("Capturable", false),
            spyable: category == ObjectCategory::Building && section.read_bool("Spyable", false),
            needs_engineer: section.read_bool("NeedsEngineer", false),
            capture_eva_event: section
                .read_name("CaptureEvaEvent", 0x64)
                .map(str::to_owned),
            // Repairable defaults to true — most buildings can be repaired in RA2.
            repairable: section.read_bool("Repairable", true),
            can_be_occupied: section.read_bool("CanBeOccupied", false),
            leave_rubble: category == ObjectCategory::Building
                && section.read_bool("LeaveRubble", false),
            crate_beneath: category == ObjectCategory::Building
                && section.read_bool("CrateBeneath", false),
            crate_beneath_is_money: category == ObjectCategory::Building
                && section.read_bool("CrateBeneathIsMoney", false),
            can_occupy_fire: section.read_bool("CanOccupyFire", false),
            // Decided by the RuleSet at load.
            ra2_occupy_fire: false,
            show_occupant_pips: section.read_bool("ShowOccupantPips", true),
            bridge_repair_hut: section.read_bool("BridgeRepairHut", false),
            laser_fence: section.read_bool("LaserFence", false),
            laser_fence_post: section.read_bool("LaserFencePost", false),
            firestorm_wall: section.read_bool("FirestormWall", false),
            passengers: section.read_int("Passengers", 0),
            // `TechnoTypeClass::ReadINI @ 0x00712170` reads Size first from
            // key `0x00820178`, then SizeLimit from `0x008443BC`; both use the
            // current qword as `ReadDouble @ 0x005283D0`'s default and retain
            // the returned binary64 without clamping.
            size: section.read_double("Size", 1.0),
            size_limit: section.read_double("SizeLimit", 0.0),
            open_topped: section.read_bool("OpenTopped", false),
            gunner: false, // Constructor byte; retained reader binds GunnerTurrets::is_gunner.
            ifv_mode: section.read_int("IFVMode", 0),
            // Constructor table; only the ordered Process owner reads it.
            gunner_turrets: crate::rules::gunner_turrets::GunnerTurrets::default(),
            open_transport_weapon: section.read_int("OpenTransportWeapon", -1),
            deploy_fire: section.read_bool("DeployFire", false),
            // `TechnoTypeClass::Constructor @ 0x00711187` seeds -1, and
            // `ReadINI @ 0x00714BBA` only overwrites it when the key is present.
            undeploy_delay: section.read_int("UndeployDelay", -1),
            fire_angle: section.read_int("FireAngle", 8),
            deploy_fire_weapon: section.read_int("DeployFireWeapon", 1),
            deploy_fire_delay: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_int("DeployFireDelay", None))
            } else {
                None
            },
            // Phobos holds this in InfantryTypeExt, so only an
            // `[InfantryTypes]` section carries it.
            infantry_auto_deploy: if category == ObjectCategory::Infantry {
                phobos_read(|| section.read_phobos_nullable_bool("InfantryAutoDeploy", None))
            } else {
                None
            },
            slaved_owner_when_master_killed: if category == ObjectCategory::Infantry {
                phobos_read(|| {
                    section.read_string_with(
                        "Slaved.OwnerWhenMasterKilled",
                        2048,
                        SlaveChangeOwnerType::Killer,
                        |current, raw| match raw.to_ascii_lowercase().as_str() {
                            "suicide" => SlaveChangeOwnerType::Suicide,
                            "master" => SlaveChangeOwnerType::Master,
                            "killer" => SlaveChangeOwnerType::Killer,
                            "neutral" => SlaveChangeOwnerType::Neutral,
                            _ => current,
                        },
                    )
                })
            } else {
                SlaveChangeOwnerType::Killer
            },
            slaved_free_sound: if category == ObjectCategory::Infantry {
                phobos_read(|| {
                    section
                        .read_name("SlavesFreeSound", 0x80)
                        .map(str::to_owned)
                })
            } else {
                None
            },
            not_human_random_death_sequence: if category == ObjectCategory::Infantry {
                phobos_read(|| {
                    section.read_phobos_nullable_bool("NotHuman.RandomDeathSequence", None)
                })
            } else {
                None
            },
            convert_deploy: if category == ObjectCategory::Infantry {
                phobos_read(|| {
                    section
                        .read_type_name("Convert.Deploy", 0x80)
                        .map(str::to_owned)
                })
            } else {
                None
            },
            convert_undeploy: if category == ObjectCategory::Infantry {
                phobos_read(|| {
                    section
                        .read_type_name("Convert.Undeploy", 0x80)
                        .map(str::to_owned)
                })
            } else {
                None
            },
            max_number_occupants: section.read_int("MaxNumberOccupants", 0).max(0) as u32,
            occupier: section.read_bool("Occupier", false),
            assaulter: section.read_bool("Assaulter", false),
            thief: category == ObjectCategory::Infantry && section.read_bool("Thief", false),
            vehicle_thief: category == ObjectCategory::Infantry
                && section.read_bool("VehicleThief", false),
            // Constructor nulls; only the ordered Process owner reads them.
            occupy_weapon: None,
            elite_occupy_weapon: None,
            // Constructor values; only the ordered Process owner reads them.
            infantry_pips: InfantryPips::default(),
            infantry_sequence_bank: (category == ObjectCategory::Infantry).then(Default::default),
            sequence_sounds: Vec::new(),
            pip_scale: section
                .read_name("PipScale", 0x20)
                .map(PipScale::from_ini)
                .unwrap_or_default(),
            pips_draw_for_all: section.read_bool("PipsDrawForAll", false),
            pip_wrap: section.read_int("PipWrap", 0),
            ammo_pip_frame: phobos_read(|| section.read_phobos_int("AmmoPipFrame", 13)),
            empty_ammo_pip_frame: phobos_read(|| section.read_phobos_int("EmptyAmmoPipFrame", -1)),
            ammo_pip_wrap_start_frame: phobos_read(|| {
                section.read_phobos_int("AmmoPipWrapStartFrame", 14)
            }),
            ammo_pip_size: phobos_read(|| {
                section.read_phobos_nullable_int_pair("AmmoPipSize", None)
            }),
            ammo_pip_offset: phobos_read(|| section.read_phobos_int_pair("AmmoPipOffset", [0, 0])),
            show_spawns_pips: phobos_read(|| section.read_bool("ShowSpawnsPips", true)),
            spawns_pip_frame: phobos_read(|| section.read_phobos_int("SpawnsPipFrame", 1)),
            empty_spawns_pip_frame: phobos_read(|| {
                section.read_phobos_int("EmptySpawnsPipFrame", 0)
            }),
            spawns_pip_size: phobos_read(|| {
                section.read_phobos_nullable_int_pair("SpawnsPipSize", None)
            }),
            spawns_pip_offset: phobos_read(|| {
                section.read_phobos_int_pair("SpawnsPipOffset", [0, 0])
            }),
            unit_absorb: section.read_bool("UnitAbsorb", false),
            infantry_absorb: section.read_bool("InfantryAbsorb", false),
            grinding: section.read_bool("Grinding", false),
            grinding_allow_allies: category == ObjectCategory::Building
                && phobos_read(|| section.read_bool("Grinding.AllowAllies", false)),
            grinding_allow_owner: category != ObjectCategory::Building
                || phobos_read(|| section.read_bool("Grinding.AllowOwner", true)),
            grinding_allow_types: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_list("Grinding.AllowTypes", 0x800)
                        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                        .unwrap_or_default()
                })
            } else {
                Vec::new()
            },
            grinding_disallow_types: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_list("Grinding.DisallowTypes", 0x800)
                        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                        .unwrap_or_default()
                })
            } else {
                Vec::new()
            },
            grinding_play_die_sound: category != ObjectCategory::Building
                || phobos_read(|| section.read_bool("Grinding.PlayDieSound", true)),
            grinding_sound: if category == ObjectCategory::Building {
                phobos_read(|| {
                    let sound = section.read_string("Grinding.Sound", "", 0x100);
                    (!sound.trim().is_empty()).then_some(sound)
                })
            } else {
                None
            },
            grinding_weapon: if category == ObjectCategory::Building {
                phobos_read(|| {
                    let weapon = section.read_string("Grinding.Weapon", "", 0x100);
                    (!weapon.trim().is_empty()).then_some(weapon)
                })
            } else {
                None
            },
            grinding_weapon_required_credits: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_int("Grinding.Weapon.RequiredCredits", 0))
            } else {
                0
            },
            hospital,
            bunkerable: section.read_bool("Bunkerable", category == ObjectCategory::Vehicle),
            bunkerable_anyway: phobos_read(|| {
                category == ObjectCategory::Vehicle && section.read_bool("BunkerableAnyway", false)
            }),
            // Constructor values: the ordered Rules processor owns the
            // per-pass weapon block and RuleSet publishes its arrays.
            weapon_list: vec![None; WEAPON_SLOT_COUNT],
            elite_weapon_list: vec![None; WEAPON_SLOT_COUNT],
            resolved_weapons: Default::default(),
            resolved_debris: Default::default(),
            weapon_offsets: Default::default(),
            kratos_freeze: crate::rules::kratos_freeze::FreezeRules::read(section),
            kratos_attach_effect: crate::rules::kratos_switch::kratos_read(|| {
                let assign = crate::rules::kratos_attach_effect::KratosAeAssign::read(
                    section,
                    &crate::rules::kratos_attach_effect::KratosAeAssign::default(),
                );
                crate::rules::kratos_attach_effect::KratosAeAssign::read_groups(section, &assign)
            }),
            weapon_count: 0,
            multi_weapon: false,
            multi_weapon_select_count: 2,
            multi_weapon_is_secondary: Vec::new(),
            auto_target_own_position: false,
            auto_target_own_position_self: false,
            revenge_weapon: None,
            revenge_weapon_affects_house: crate::rules::phobos_shields::AffectedHouse::ALL,
            phobos_weapon_selection: Default::default(),
            naval_targeting: section.read_int("NavalTargeting", 0),
            land_targeting: section.read_int("LandTargeting", 0),
            underwater: section.read_bool("Underwater", false),
            organic,
            self_heal_gain_type,
            parasiteable: section.read_bool(
                "Parasiteable",
                matches!(
                    category,
                    ObjectCategory::Infantry | ObjectCategory::Vehicle | ObjectCategory::Aircraft
                ),
            ),
            suppression_threshold: section.read_int("SuppressionThreshold", 0),
            reselect_if_limboed: section.read_bool("ReselectIfLimboed", false),
            rejoin_team_if_limboed: section.read_bool("RejoinTeamIfLimboed", false),
            unnatural: section.read_bool("Unnatural", false),
            natural: section.read_bool("Natural", false),
            pushy: section.read_bool("Pushy", false),
            berserk_friendly: section.read_bool("BerserkFriendly", false),
            mobile_fire: section.read_bool("MobileFire", true),
            hunter_seeker: section.read_bool("HunterSeeker", false),
            designator_range: None,
            chronoshift: Default::default(),
            inhibitor_range: None,
            hunter_seeker_ignore: false,
            non_vehicle: category == ObjectCategory::Vehicle
                && section.read_bool("NonVehicle", false),
            jumpjet_turn: category == ObjectCategory::Infantry
                && section.read_bool("JumpJetTurn", false),
            emp_pulse_cannon: category == ObjectCategory::Building
                && section.read_bool("EMPulseCannon", false),
            has_stupid_guard_mode: category == ObjectCategory::Building
                && section.read_bool("HasStupidGuardMode", true),
            tick_tank: category == ObjectCategory::Building && section.read_bool("TickTank", false),
            artillary: category == ObjectCategory::Building
                && section.read_bool("Artillary", false),
            // Retained per-pass flag/table from the ordered Rules owner.
            is_gattling: false,
            gattling_stages: Default::default(),
            phobos_rate_down: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_rate_down::PhobosRateDown::read(section)
            }),
            turret_count: 0,
            has_turret_tooltips: section.read_bool("HasTurretTooltips", false),
            drainable: section.read_bool("Drainable", false),
            // Constructor defaults UNCHECKED; stock authors write all three
            // on CAOILD only (rulesmd.ini:13949-13951) and comment them out
            // elsewhere, so the absent-key value 0 matches the dormant case.
            produce_cash_startup: section.read_int("ProduceCashStartup", 0),
            produce_cash_amount: section.read_int("ProduceCashAmount", 0),
            produce_cash_delay: section.read_int("ProduceCashDelay", 0),
            overpowerable: section.read_bool("Overpowerable", false),
            overpower_keep_online: if category == ObjectCategory::Building {
                crate::rules::phobos_switch::phobos_read(|| {
                    section.read_int("Overpower.KeepOnline", 2)
                })
            } else {
                2
            },
            overpower_charge_weapon: if category == ObjectCategory::Building {
                crate::rules::phobos_switch::phobos_read(|| {
                    section.read_int("Overpower.ChargeWeapon", 1)
                })
            } else {
                1
            },
            attack_friendlies: section.read_bool("AttackFriendlies", false),
            attack_cursor_on_friendlies: section.read_bool("AttackCursorOnFriendlies", false),
            sabotage_cursor: section.read_bool("SabotageCursor", false),
            c4: category != ObjectCategory::Infantry && section.read_bool("C4", false),
            can_c4: section.read_bool("CanC4", category == ObjectCategory::Building),
            allow_airstrike: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool_value("AllowAirstrike")
            }),
            eligible_for_delay_kill: section.read_bool("EligibleForDelayKill", false),
            invisible: section.read_bool("Invisible", false),
            legal_target: section.read_bool("LegalTarget", true),
            invisible_in_game: section.read_bool("InvisibleInGame", false),
            place_anywhere: section.read_bool("PlaceAnywhere", false),
            to_tile: section.read_name("ToTile", 0x3c).map(str::to_owned),
            // BuildingType45FE50: ReadBool calls460915/46092F/460949,
            // constructor45DD90 clears+16A9/+16AA/+16AB in that order.
            // Native identity/control coverage: building_repair.depot_service.md.
            unit_repair: section.read_bool("UnitRepair", false),
            unit_reload: section.read_bool("UnitReload", false),
            // Phobos BuildingTypeExt::Units_Repair* reads these only on a
            // BuildingType. Each key itself selects Phobos; a `Phobos=no`
            // master switch retains the values but keeps them inert.
            phobos_units_repair_rate: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_double("Units.RepairRate", None))
            } else {
                None
            },
            phobos_units_repair_step: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_int("Units.RepairStep", None))
            } else {
                None
            },
            phobos_units_repair_percent: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_double("Units.RepairPercent", None))
            } else {
                None
            },
            phobos_units_use_repair_cost: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_bool("Units.UseRepairCost", None))
            } else {
                None
            },
            bunker: section.read_bool("Bunker", false),
            bunker_state_update_delay: phobos_read(|| {
                (category == ObjectCategory::Building)
                    .then(|| section.read_phobos_nullable_int("BunkerStateUpdateDelay", None))
                    .flatten()
            }),
            helipad: section.read_bool("Helipad", false),
            number_of_docks,
            // Phobos BuildingTypeExt docking headings. Only a BuildingType
            // reads these keys; a nonpositive dock count leaves the vector
            // empty, matching the extension's NumberOfDocks > 0 guard.
            phobos_aircraft_docking_dirs: phobos_read(|| {
                (category == ObjectCategory::Building)
                    .then(|| read_phobos_aircraft_docking_dirs(section, number_of_docks))
                    .unwrap_or_default()
            }),
            // TogglePower defaults to true for buildings, false for units.
            toggle_power: section.read_bool("TogglePower", category == ObjectCategory::Building),
            // BuildingType+0x1564/+0x1568. The native constructor does not write
            // them, so an absent key keeps the reader's argument (zero).
            infantry_gain_self_heal: section.read_int("InfantryGainSelfHeal", 0),
            units_gain_self_heal: section.read_int("UnitsGainSelfHeal", 0),
            powered: section.read_bool("Powered", false),
            powered_special: section.read_bool("PoweredSpecial", false),
            // Phobos BuildingType `Powered.KillSpawns` (BuildingExt reads it
            // only for BuildingType); other categories never turn Phobos on
            // through a key they do not own.
            phobos_powered_kill_spawns: category == ObjectCategory::Building
                && phobos_read(|| section.read_bool("Powered.KillSpawns", false)),
            // Original714404..71446C reads this block in this order,
            // retaining each current value across reached rules passes.
            can_disguise: section.read_bool("CanDisguise", false),
            perma_disguise: section.read_bool("PermaDisguise", false),
            detect_disguise: section.read_bool("DetectDisguise", false),
            disguise_when_still: section.read_bool("DisguiseWhenStill", false),
            wall: section.read_bool("Wall", false),
            to_overlay: None,
            unsellable: section.read_bool("Unsellable", false),
            click_repairable: section.read_bool("ClickRepairable", true),
            // Selectable defaults to yes — the ObjectTypeClass constructor seeds
            // the field true and only the 67 stock types that spell out
            // `Selectable=no` turn it off.
            selectable: section.read_bool("Selectable", true),
            is_selectable_combatant: section.read_bool("IsSelectableCombatant", false),
            select_at_front: false,
            // The constructor's value; ART supplies the key (`project_art_data`).
            can_be_hidden: true,
            silo_damage: false,
            refinery_use_normal_active_anim: false,
            phobos_aircraft_docking_dir_default_to_pose_dir: None,
            custom_palette: None,
            reveal_to_all: section.read_bool("RevealToAll", false),
            reveal_to_all_radius: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_int("RevealToAll.Radius", None))
            } else {
                None
            },
            no_alpha_image_on_buildup: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_nullable_bool("NoAlphaImageOnBuildup", None))
            } else {
                None
            },

            // Naval flags
            water_bound: {
                // WaterBound defaults to true if SpeedType is already Float.
                let default = section
                    .read_name("SpeedType", 0x80)
                    .is_some_and(|s| s.eq_ignore_ascii_case("Float"));
                section.read_bool("WaterBound", default)
            },
            naval: section.read_bool("Naval", false),
            // Phobos UnitTypeExt reads these in its own UnitTypeClass
            // LoadFromINI hook; only vehicles own that extension.
            sinkable: phobos_read(|| {
                if category == ObjectCategory::Vehicle {
                    section.read_phobos_nullable_bool("Sinkable", None)
                } else {
                    None
                }
            }),
            sink_speed: phobos_read(|| {
                if category == ObjectCategory::Vehicle {
                    section.read_phobos_nullable_int("SinkSpeed", None)
                } else {
                    None
                }
            }),
            sinkable_squid_grab: phobos_read(|| {
                if category == ObjectCategory::Vehicle {
                    section.read_phobos_nullable_bool("Sinkable.SquidGrab", None)
                } else {
                    None
                }
            }),
            number_impassable_rows: section.read_int("NumberImpassableRows", -1),

            // Rules' ordered processor publishes the retained reader result.
            // Merged text cannot reproduce missing-key /1000 truncation.
            building_light: Default::default(),
            building_upgrade: Default::default(),
            has_spotlight: section.read_bool("HasSpotlight", false),

            // TechnoType particle effects. The Type references start null
            // and empty; only the ordered Process owner reads them.
            natural_particle_system: None,
            natural_particle_location: IVec3::from_array(
                section.read_coord_tokens("NaturalParticleLocation", [0; 3]),
            ),
            refinery_smoke_particle_system: None,
            damage_particle_systems: Vec::new(),
            max_debris,
            min_debris,
            debris_types: Vec::new(),
            // Ares 3.0 TechnoTypeClass_LoadFromINI_ListLength (1005BF90,
            // hook 0x7125DF) reads it through ParseList<int> (1005B030).
            debris_maximums,
            debris_minimums,
            debris_types_limit,
            debris_anims: Vec::new(),
            close_range: section.read_bool("CloseRange", false),
            stupid_hunt: section.read_bool("StupidHunt", false),
            default_to_guard_area: section.read_bool("DefaultToGuardArea", false),
            cyborg: section.read_bool("Cyborg", false),
            // Firestorm 2.0 InfantryTypeClass::Read_INI 0x004DAB31..0x004DAB45
            // reads it with the current value as its default, from the
            // constructor's false (0x004DA229); the layered read keeps the
            // current value across rules passes the same way.
            is_web_immune: category == ObjectCategory::Infantry
                && section.read_bool("IsWebImmune", false),
            damage_sparks: false,
            use_own_name: category == ObjectCategory::Infantry
                && section.read_bool("UseOwnName", false),
            destroy_particle_systems: Vec::new(),
            damage_smoke_offset: IVec3::from_array(
                section.read_coord_tokens("DamageSmokeOffset", [0; 3]),
            ),
            dam_smk_off_scrn_rel: section.read_bool("DamSmkOffScrnRel", false),
            destroy_smoke_offset: IVec3::from_array(
                section.read_coord_tokens("DestroySmokeOffset", [0; 3]),
            ),
            refinery_smoke_offsets: [
                IVec3::from_array(section.read_coord_tokens("RefinerySmokeOffsetOne", [0; 3])),
                IVec3::from_array(section.read_coord_tokens("RefinerySmokeOffsetTwo", [0; 3])),
                IVec3::from_array(section.read_coord_tokens("RefinerySmokeOffsetThree", [0; 3])),
                IVec3::from_array(section.read_coord_tokens("RefinerySmokeOffsetFour", [0; 3])),
            ],
            refinery_smoke_frames: section.read_int("RefinerySmokeFrames", 25),
            has_radial_indicator: section.read_bool("HasRadialIndicator", false),
            concentric_radial_indicator: category == ObjectCategory::Building
                && section.read_bool("ConcentricRadialIndicator", false),
            // The reached-pass history folds current-default reads before
            // this immutable projection. Low-byte storage commutes with
            // absent/default reads; it must not become a saturation clamp.
            // Read the Ares way, these are Ares TechnoTypeExt::LoadFromINIFile
            // Valueable<int> reads, which keep the whole int.
            gap_radius_in_cells: if ares_way {
                crate::rules::ares_switch::not_ares_read(|| {
                    section.read_ares_int("GapRadiusInCells", 0)
                })
            } else {
                i32::from(section.read_int("GapRadiusInCells", 0) as i8)
            },
            super_gap_radius_in_cells: if ares_way {
                crate::rules::ares_switch::not_ares_read(|| {
                    section.read_ares_int("SuperGapRadiusInCells", 0)
                })
            } else {
                i32::from(section.read_int("SuperGapRadiusInCells", 0) as i8)
            },
            psychic_detection_radius: section.read_int("PsychicDetectionRadius", 0),
            sensor_array: section.read_bool("SensorArray", false),
            sensors: section.read_bool("Sensors", false),
            sensors_sight: section.read_int("SensorsSight", 0).clamp(0, u8::MAX as i32) as u8,
            detect_disguise_range: section
                .read_int("DetectDisguiseRange", 0)
                .clamp(0, u8::MAX as i32) as u8,
            no_shadow: section.read_bool("NoShadow", false),
            cloakable: section.read_bool("Cloakable", false),
            cloaking_speed: section.read_int("CloakingSpeed", 7),
            cloak_stop: section.read_bool("CloakStop", false),
            cloak_radius_in_cells: section.read_int("CloakRadiusInCells", 20) as i8,
            cloak_generator: section.read_bool("CloakGenerator", false),
            // Phobos `BuildingTypeExt::LoadFromINIFile` reads the deprecated
            // `PowerPlants` first, then `AffectTypes`; the latter replaces the
            // former when present. Both are Phobos reads, so either key turns
            // the extension on for the game (`rules::phobos_switch`).
            power_plant_enhancer_affect_types: phobos_read(|| {
                let mut names = section
                    .read_list("PowerPlantEnhancer.PowerPlants", 0x800)
                    .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                    .unwrap_or_default();
                if let Some(affect_types) =
                    section.read_list("PowerPlantEnhancer.AffectTypes", 0x800)
                {
                    names = affect_types.into_iter().map(str::to_owned).collect();
                }
                names
            }),
            power_plant_enhancer_range: (phobos_read(|| {
                section.read_phobos_double("PowerPlantEnhancer.Range", 0.0)
            }) * crate::util::lepton::LEPTONS_PER_CELL_I32 as f64)
                as i32,
            power_plant_enhancer_amount: phobos_read(|| {
                section.read_phobos_int("PowerPlantEnhancer.Amount", 0)
            }),
            power_plant_enhancer_factor: phobos_read(|| {
                section.read_phobos_nullable_double("PowerPlantEnhancer.Factor", Some(1.0))
            })
            .map_or(0.0, |factor| factor as f32),
            power_plant_enhancer_max_count: phobos_read(|| {
                section.read_phobos_int("PowerPlantEnhancer.MaxCount", -1)
            }),
            power_plant_damage_factor: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_double("PowerPlant.DamageFactor", 1.0))
            } else {
                // `BuildingTypeExt` owns this key; a same-named key on another
                // TechnoType is ignored and does not turn Phobos on.
                1.0
            },
            exclude_from_multiple_factory_bonus: if category == ObjectCategory::Building {
                phobos_read(|| section.read_bool("ExcludeFromMultipleFactoryBonus", false))
            } else {
                false
            },
            factory_plant_allow_types: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_list("FactoryPlant.AllowTypes", 0x800)
                        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                        .unwrap_or_default()
                })
            } else {
                Vec::new()
            },
            factory_plant_disallow_types: if category == ObjectCategory::Building {
                phobos_read(|| {
                    section
                        .read_list("FactoryPlant.DisallowTypes", 0x800)
                        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                        .unwrap_or_default()
                })
            } else {
                Vec::new()
            },
            factory_plant_max_count: if category == ObjectCategory::Building {
                phobos_read(|| section.read_phobos_int("FactoryPlant.MaxCount", -1))
            } else {
                -1
            },
            phobos_drop_pod: Default::default(),
        }
    }
}

struct DebrisInputs {
    debris_maximums: Vec<i32>,
    debris_minimums: Vec<i32>,
    debris_types_limit: Option<bool>,
    min_debris: i32,
    max_debris: i32,
}

fn read_debris_inputs(section: &IniSection) -> DebrisInputs {
    // `DebrisMaximums=`/`DebrisMinimums=` are read before the literal so
    // the Phobos `DebrisTypes.Limit` default can see the maximum's length.
    let debris_maximums: Vec<i32> = if crate::rules::ares_switch::ares_way() {
        crate::rules::ares_switch::not_ares_read(|| section.read_ares_int_list("DebrisMaximums"))
    } else {
        section.read_int_list("DebrisMaximums")
    }
    .unwrap_or_default();
    let debris_minimums = phobos_read(|| {
        section
            .read_phobos_int_list("DebrisMinimums")
            .unwrap_or_default()
    });
    let debris_types_limit =
        phobos_read(|| section.read_phobos_nullable_bool("DebrisTypes.Limit", None));

    // `TechnoTypeClass::ReadINI @ 0x00712587..0x007125DF` reads the debris
    // span in a fixed order and then clamps it twice:
    //   `0x0071258E PUSH 0x84439C` ("MaxDebris") -> `0x0071259B` +0x5BC
    //   `0x007125A8 PUSH 0x844390` ("MinDebris") -> `0x007125B7` +0x5C0
    //   `0x007125BD JGE`  -> `0x007125BF` MinDebris = 0 when it read below 0
    //   `0x007125D7 JGE`  -> `0x007125D9` MaxDebris = MinDebris when it is lower
    // The order is load-bearing and matches the warhead sibling at
    // `WarheadTypeClass::ReadINI 0x0075DAC4`/`0x0075DAE0`: MinDebris is
    // floored first, so a negative MinDebris cannot drag MaxDebris below
    // zero and re-open the block that `MaxDebris <= 0` closes.
    // Both keys are read case-exactly (`CCINIClass::ReadInt @ 0x005276D0`).
    let max_debris = section.read_int("MaxDebris", 0).min(DEBRIS_LIMIT);
    let min_debris = section.read_int("MinDebris", 0).clamp(0, DEBRIS_LIMIT);
    let max_debris = max_debris.max(min_debris);

    DebrisInputs {
        debris_maximums,
        debris_minimums,
        debris_types_limit,
        min_debris,
        max_debris,
    }
}

/// BuildingType45FE50: Hospital, Armory460B03, then the three barracks readers
/// 460B1D/37/51. Each starts at constructor 0 and folds reached layer values
/// with the live byte as the next pass's default.
fn read_building_facilities(
    section: &IniSection,
    category: ObjectCategory,
) -> (bool, bool, bool, bool, bool) {
    if category == ObjectCategory::Building {
        (
            section.read_bool("Hospital", false),
            section.read_bool("Armory", false),
            section.read_bool("GDIBarracks", false),
            section.read_bool("NODBarracks", false),
            section.read_bool("YuriBarracks", false),
        )
    } else {
        (false, false, false, false, false)
    }
}

struct HouseOwnershipInputs {
    owner: Vec<String>,
    required_houses_explicitly_empty: bool,
    required_houses: Vec<String>,
    forbidden_houses: Vec<String>,
}

/// The house lists (`0x004750D0`) read `char[128]`; Ares 3.0
/// INIClass_ReadHouseTypesList (1005BED0 hook 0x4750EC, strtok
/// 1005BEF0 hook 0x475107) swaps in its 0x800 buffer.
fn read_house_ownership_inputs(section: &IniSection, ares_way: bool) -> HouseOwnershipInputs {
    let house_list_capacity = if ares_way { 0x800 } else { 0x80 };
    let owner: Vec<String> = section
        .read_list("Owner", house_list_capacity)
        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
        .unwrap_or_default();

    let required_tokens = section.read_list("RequiredHouses", house_list_capacity);
    let required_houses_explicitly_empty = required_tokens.as_ref().is_some_and(Vec::is_empty);
    let required_houses: Vec<String> = required_tokens
        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
        .unwrap_or_default();

    let forbidden_houses: Vec<String> = section
        .read_list("ForbiddenHouses", house_list_capacity)
        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
        .unwrap_or_default();

    HouseOwnershipInputs {
        owner,
        required_houses_explicitly_empty,
        required_houses,
        forbidden_houses,
    }
}

/// `TechnoTypeClass::ReadINI` reads `VeteranAbilities=` into `+0x29C`
/// (`0x007154A3`) and `EliteAbilities=` into `+0x2AE` (`0x007154E8`);
/// Phobos `ReadAdditionalAbilities` parses the same two keys independently.
fn read_ability_inputs(
    section: &IniSection,
) -> (
    AbilityFlags,
    AbilityFlags,
    crate::rules::phobos_crit::PhobosAbilityFlags,
) {
    let veteran_abilities = AbilityFlags::parse(
        section.read_list("VeteranAbilities", 0x80),
        AbilityFlags::default(),
    );
    let elite_abilities = AbilityFlags::parse(
        section.read_list("EliteAbilities", 0x80),
        AbilityFlags::default(),
    );
    let mut phobos_abilities = crate::rules::phobos_crit::PhobosAbilityFlags::default();
    phobos_abilities.read_pass(section);
    (veteran_abilities, elite_abilities, phobos_abilities)
}

/// A signed key only `BuildingTypeClass::ReadINI` reads (constructor 0).
fn building_int(section: &IniSection, category: ObjectCategory, key: &str) -> i32 {
    if category == ObjectCategory::Building {
        section.read_int(key, 0)
    } else {
        0
    }
}

/// A flag only `BuildingTypeClass::ReadINI` reads (constructor false).
fn building_bool(section: &IniSection, category: ObjectCategory, key: &str) -> bool {
    category == ObjectCategory::Building && section.read_bool(key, false)
}

/// Phobos `ValueableVector<AnimTypeClass*>` over the extension's comma-only
/// `strtok_s`: an absent or empty value keeps the previous vector (empty here),
/// while every token that is not a none marker is kept for the anim lookup.
fn read_phobos_anim_vector(section: &IniSection, key: &str) -> Vec<String> {
    section
        .read_list(key, 0x800)
        .map(|tokens| {
            tokens
                .into_iter()
                .filter(|token| !crate::rules::ini_parser::is_native_none_type_name(token))
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default()
}

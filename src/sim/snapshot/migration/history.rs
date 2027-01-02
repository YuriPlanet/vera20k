//! The history of the saved layout: one entry per writer, oldest first.
//!
//! Adding a saved field takes its declaration and one entry at the end of
//! [`HISTORY`]; one command then writes the new layout's frozen save
//! (`tools/save_compatibility/fixtures/README.md`). The entry gives the new
//! layout's id, the layout it follows (the last one without the field) and
//! what an older save reads there instead. What each older save lacks, which
//! saves convert and what they convert to all follow from the table. The test
//! `the_history_ends_at_the_layout_this_build_writes` fails when the saved
//! layout changes without an entry, and prints the one to add.
//!
//! The history is not a line. Two branches can each add a field to the same
//! layout, so both entries follow that one, and the merge of the two is a
//! layout of its own that follows both. A save lacks whatever no writer on its
//! own line of descent added.

use std::sync::OnceLock;

use super::save_codec::PreviousLayout;
use super::{
    KRATOS_AE_CATALOG_DEFAULT, KRATOS_AE_STATE_DEFAULT, PHOBOS_SUPER_WEAPON_METADATA_DEFAULT,
};

/// A layout that some writer gave its saves.
struct Writer {
    /// The layout's id, which every save it wrote carries.
    layout: u32,
    /// The layouts it was made from, each in an earlier entry: none for the
    /// oldest, two for a merge.
    after: &'static [u32],
    /// What its saves hold that the ones in `after` do not. A merge usually
    /// adds nothing.
    adds: &'static [Change],
}

/// One thing a writer's saves hold that older ones do not.
enum Change {
    /// Fields of a struct that an older save reads as zero bytes: `false`,
    /// `None`, 0, an empty collection or the first variant.
    Fields(&'static str, &'static [&'static str]),
    /// A field whose zero bytes would mean something else, with the bytes an
    /// older save reads.
    Filled(&'static str, &'static str, &'static [u8]),
    /// A variant appended to a saved enum. An older save that claims it is
    /// refused.
    Variant(&'static str, &'static str),
    /// The six manager records moved from each `GameEntity` to the envelope's
    /// [`ManagerStores`](crate::sim::snapshot_restore::ManagerStores).
    ManagerStores,
    /// A value no older save can hold, in bytes it already had.
    Value(NewValue),
    /// Fields that this writer left out although the layouts in `after` store
    /// them. The layouts that follow it lack them too.
    LeavesOut(&'static str, &'static [&'static str]),
    /// A field whose element type widened from `u8` to `u16`; older saves
    /// store the same list with one byte per element.
    Widened(&'static str, &'static str),
}

/// Values that joined the saves without changing their bytes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum NewValue {
    /// A factory's completion flag can say that the AI commander ordered it.
    CommanderFactoryOrder,
    /// A building's power latch can say that a random map left it derelict.
    DerelictPower,
}

use Change::{Fields, Filled, LeavesOut, Value, Variant, Widened};

/// Where the six manager records were before [`Change::ManagerStores`].
const ENTITY_MANAGER_CACHES: &[(&str, &[&str])] = &[(
    "GameEntity",
    &[
        "miner",
        "slave_manager",
        "cloak",
        "capture_manager",
        "spawn_manager",
        "bomb",
    ],
)];

/// An unstarted `CdTimer` (start -1, time left 0). Zero bytes would read as a
/// countdown that started at frame 0 and is already over.
const UNSTARTED_TIMER: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];
const ONE_F64: &[u8] = &1.0_f64.to_le_bytes();
const YES: &[u8] = &[1];

/// `PhobosWeaponSelection::default()` as saved: thirteen ForceWeapon IDs of
/// `-1`, five empty vector lengths, four unset option tags, two false and one
/// true flag, the default NoAmmoAmount of 0 and NoAmmoWeapon of `-1`.
const fn phobos_weapon_selection_default_bytes() -> [u8; 107] {
    let mut bytes = [0u8; 107];
    let mut at = 0;
    while at < 52 {
        bytes[at] = 0xFF;
        at += 1;
    }
    bytes[98] = 1;
    let mut at = 103;
    while at < 107 {
        bytes[at] = 0xFF;
        at += 1;
    }
    bytes
}
const PHOBOS_WEAPON_SELECTION_DEFAULT: &[u8] = &phobos_weapon_selection_default_bytes();

/// Every layout this build reads, oldest first. The last entry is the layout
/// this build writes.
const HISTORY: &[Writer] = &[
    // v0.3.8 and v0.3.9.
    Writer {
        layout: 0xFD30_A463,
        after: &[],
        adds: &[],
    },
    // v0.4.0.
    Writer {
        layout: 0x9BB2_0D64,
        after: &[0xFD30_A463],
        adds: &[Variant("LocomotorKind", "Mech")],
    },
    // An AlphaShape's Anim expiry listener. Older AlphaShapes belonged to
    // Technos and never listened for one.
    Writer {
        layout: 0xFD54_FFFF,
        after: &[0x9BB2_0D64],
        adds: &[Fields("AlphaShape", &["anim_listener"])],
    },
    // The Ares alternate-theater flag of each retained object image. Older
    // images had only their stock Arctic setting and latch.
    Writer {
        layout: 0xCB54_5137,
        after: &[0xFD54_FFFF],
        adds: &[Fields("ObjectImageState", &["alternate_theater_art"])],
    },
    // A high bridge's fixed deck level (#5002) and Fly's Ares EMP spin. An older
    // bridge keeps its saved per-cell height until it is stamped again, and the
    // spin's rate is read only while spinning. A pending bridge cell was a bare
    // (x, y) point, the struct's first field.
    Writer {
        layout: 0xCADF_6067,
        after: &[0xCB54_5137],
        adds: &[
            Fields("BridgeCellFacts", &["fixed_deck_level"]),
            Fields("PendingBridgeCell", &["corrected_deck_level"]),
            Fields("FlyRuntime", &["spinning", "spin_rate"]),
        ],
    },
    // A map House's Ares `Degrades=`. Unset keeps its country's answer.
    Writer {
        layout: 0xD6C7_5D57,
        after: &[0xCADF_6067],
        adds: &[Fields("HouseState", &["ares_degrades"])],
    },
    // The Firestorm ice chain (docs/en/ts-ice.md): its growth timer, its
    // solidify list and each unit's ice-sinking flag. Older worlds ran no ice.
    Writer {
        layout: 0xAFC7_F643,
        after: &[0xD6C7_5D57],
        adds: &[
            Fields("ScenarioSession", &["ice_growth_timer"]),
            Fields("WorldMap", &["ice_cracks"]),
            Fields("SinkingState", &["ice"]),
        ],
    },
    // Terrain deformation's pending second dent step.
    Writer {
        layout: 0x82C3_2EA4,
        after: &[0xAFC7_F643],
        adds: &[Fields("WorldMap", &["terrain_dent"])],
    },
    // The Tiberian Sun limpets on each object (`sim::limpet`), and a byte in its
    // foot speed saying so. Only a `LimpetFactor=` warhead attaches one, and no
    // older writer read that key.
    Writer {
        layout: 0xF612_7DC1,
        after: &[0x82C3_2EA4],
        adds: &[
            Fields("Seldom", &["limpets"]),
            Fields("FootSpeedState", &["limpeted"]),
        ],
    },
    // Tiberian Sun's BounceSound and ExpireSound (docs/en/ts-anim-sounds.md).
    // None plays nothing.
    Writer {
        layout: 0x9441_E8D8,
        after: &[0xF612_7DC1],
        adds: &[Fields(
            "AnimTypeReferences",
            &["bounce_sound", "expire_sound"],
        )],
    },
    // Kratos' key reads and its infantry firing offsets.
    Writer {
        layout: 0x9F1B_D701,
        after: &[0x9441_E8D8],
        adds: &[
            Fields("ProcessedRulesLayers", &["kratos_inputs"]),
            Fields("WeaponOffsets", &["crawling", "elite_crawling"]),
        ],
    },
    // Tiberian Sun webs (docs/en/ts-webs.md): the frame an infantryman's web
    // runs out and a byte saying he was webbed, a warhead's web keys and an
    // infantry type's Struggle record. In an older world no man was webbed, no
    // warhead webs and no type has Struggle frames.
    Writer {
        layout: 0xF215_BF3A,
        after: &[0x9F1B_D701],
        adds: &[
            Fields("InfantryRuntime", &["webbed"]),
            Fields("Seldom", &["web"]),
            Fields("WarheadAnimReadState", &["web"]),
            Fields("InfantrySequenceBank", &["struggle"]),
            Variant("ParticleBehavesLike", "Web"),
            Variant("ParticleSystemBehavesLike", "Web"),
        ],
    },
    // The Wasm extension modules' branch (RFC 0001): the modules with their
    // modifiers, variables and claims, and the triggers they made. Older worlds
    // ran no module.
    Writer {
        layout: 0xE18E_A373,
        after: &[0xF215_BF3A],
        adds: &[
            Fields("Simulation", &["ext_modules"]),
            Fields("TriggerRuntime", &["module"]),
        ],
    },
    // The modules' control points (RFC 0001 0.0.22, 0.0.23): projectile paths
    // and data words, running pushes, and the native body rates that the ROT
    // modifier keeps.
    Writer {
        layout: 0x919A_B3CD,
        after: &[0xE18E_A373],
        adds: &[
            Fields("SavedExtModules", &["projectiles", "motions"]),
            Fields("ModifierStore", &["native_rots"]),
            Variant("Stat", "Immunity"),
            Variant("Stat", "Rot"),
        ],
    },
    // Main's writer, meanwhile: each object image's Phobos `[ART] Image=` swap
    // (#5205).
    Writer {
        layout: 0x8C73_B1B3,
        after: &[0xF215_BF3A],
        adds: &[Fields("ObjectImageState", &["image_swap"])],
    },
    // Main with the modules merged, still without their control points.
    Writer {
        layout: 0xB65C_0664,
        after: &[0x8C73_B1B3, 0xE18E_A373],
        adds: &[],
    },
    // NPatch's branch: each processed rules layer's NPatch key reads, which
    // decide `RuleSet::npatch` (`rules::npatch_switch`). With none, every NPatch
    // key stays dormant, as in the matches older worlds were saved from.
    Writer {
        layout: 0xE527_9FB2,
        after: &[0xF215_BF3A],
        adds: &[Fields("ProcessedRulesLayers", &["npatch_inputs"])],
    },
    // Main with NPatch's key reads merged.
    Writer {
        layout: 0xBA51_A42C,
        after: &[0xB65C_0664, 0xE527_9FB2],
        adds: &[],
    },
    // Main with the control points merged.
    Writer {
        layout: 0xC66C_E753,
        after: &[0xBA51_A42C, 0x919A_B3CD],
        adds: &[],
    },
    // The client modules (RFC 0001 section 10): the messages waiting for
    // `on_message` with their rate windows, and the room's `AutomationAllowed`.
    // Older worlds allowed no automation.
    Writer {
        layout: 0x9909_B4E7,
        after: &[0xC66C_E753],
        adds: &[
            Fields("SavedExtModules", &["messages", "automation_allowed"]),
            Variant("Command", "ModuleMessage"),
        ],
    },
    // What modules hold on their actors: animations (#5297), then door positions
    // (#5298), then image overrides (#5304).
    Writer {
        layout: 0xED16_B100,
        after: &[0x9909_B4E7],
        adds: &[
            Fields("ActionHeld", &["anims"]),
            Variant("Stat", "TintColor"),
            Variant("Stat", "TintIntensity"),
        ],
    },
    Writer {
        layout: 0x9593_BB1E,
        after: &[0xED16_B100],
        adds: &[Fields("ActionHeld", &["doors"])],
    },
    Writer {
        layout: 0xAA20_1352,
        after: &[0x9593_BB1E],
        adds: &[Fields("ActionHeld", &["images"])],
    },
    // Four economy fields after the former controller flag (#4576). The loader
    // discards both; see `snapshot::retired_driver`.
    Writer {
        layout: 0xD5A9_6CCA,
        after: &[0xAA20_1352],
        adds: &[Fields("HouseState", &["driver_policy"])],
    },
    // The warp-out flag, apart from the erase head and the locomotor.
    Writer {
        layout: 0xC0BB_86C8,
        after: &[0xD5A9_6CCA],
        adds: &[Fields("GameEntity", &["being_warped_out"])],
    },
    // NPatch's branch: the player's launch setting, which older saves read as
    // Auto, and the exact PrismSupportModifier beside the native scaled value.
    Writer {
        layout: 0xA4F1_2FAC,
        after: &[0xBA51_A42C],
        adds: &[
            Fields("NPatchInputs", &["setting"]),
            Fields("PrismSupportRules", &["npatch_modifier"]),
        ],
    },
    // v0.4.3: main with that branch merged.
    Writer {
        layout: 0xC347_5E7D,
        after: &[0xC0BB_86C8, 0xA4F1_2FAC],
        adds: &[],
    },
    // What modules set on each house's production, the rules they changed during
    // the match and the types their `ProductionAllowed` answers let past the
    // gates (RFC 0001 0.3.0, #5410). Also the cell each unit's `SensorsSight=`
    // circle sits at (#4890): with none recorded, the game finds the circle at
    // the unit's last cell, where the original's adds leave it.
    Writer {
        layout: 0x990D_EC1E,
        after: &[0xC347_5E7D],
        adds: &[
            Fields("ActionHeld", &["houses"]),
            Fields("ProductionState", &["live_rules"]),
            Fields("ModuleTriggers", &["production_grants"]),
            Fields("FogState", &["unit_sensor_centers"]),
            Variant("Stat", "BuildTime"),
        ],
    },
    // VERA's No Harvester Auto-Attack room option.
    Writer {
        layout: 0xD9EF_86C1,
        after: &[0x990D_EC1E],
        adds: &[Fields("GameOptions", &["no_harvester_auto_attack"])],
    },
    // The six structure-only building facts moved one struct deeper, at the same
    // bytes.
    Writer {
        layout: 0xE033_4F41,
        after: &[0xD9EF_86C1],
        adds: &[],
    },
    // The map's own fields, the zone grid through the smudges, moved into
    // `WorldMap`, at the same bytes.
    Writer {
        layout: 0xB3B9_9F82,
        after: &[0xE033_4F41],
        adds: &[],
    },
    // v0.4.4: VERA's extra concurrent Lightning Storms
    // (docs/en/lightning-storm-concurrency.md). Older worlds ran one.
    Writer {
        layout: 0xD745_1610,
        after: &[0xB3B9_9F82],
        adds: &[Fields("LightningStorm", &["more"])],
    },
    // The weapon slot that fired each wave, and each building's stamped sensor
    // and disguise deposit (NPatch #2944, #2972). An older wave keeps following
    // its firer's primary, and older worlds stamped nothing at a built opening.
    Writer {
        layout: 0xC2DC_4080,
        after: &[0xD745_1610],
        adds: &[
            Fields("Wave", &["emitting_weapon_index"]),
            Fields("FogState", &["npatch_sensor_deposits"]),
        ],
    },
    // The AI each House plays (docs/en/vera-ai.md). Older Houses play Original AI.
    Writer {
        layout: 0xE1C5_4EBA,
        after: &[0xC2DC_4080],
        adds: &[Fields("HouseState", &["ai_profile"])],
    },
    // A bunkered occupant's air weapon slot.
    Writer {
        layout: 0xC85F_82C5,
        after: &[0xE1C5_4EBA],
        adds: &[Variant("WeaponSlot", "BunkerAir")],
    },
    // v0.4.5: Brutal VERA AI's commander and sim-bench's handicap. An older House
    // keeps its team AI.
    Writer {
        layout: 0xCB17_F74B,
        after: &[0xC85F_82C5],
        adds: &[Fields("HouseState", &["vera_commander", "bench_handicap"])],
    },
    // The MCV sound's branch. A converted save takes a missing sound from its
    // saved AudioVisual layers.
    Writer {
        layout: 0xDD5A_65C7,
        after: &[0xC85F_82C5],
        adds: &[Fields("GlobalSoundReferences", &["building_drop"])],
    },
    Writer {
        layout: 0xBB2B_A4EA,
        after: &[0xCB17_F74B, 0xDD5A_65C7],
        adds: &[],
    },
    // Phobos' key reads and launch setting. Older worlds read no Phobos key and
    // played under Auto.
    Writer {
        layout: 0xC6F9_1C13,
        after: &[0xBB2B_A4EA],
        adds: &[Fields("ProcessedRulesLayers", &["phobos_inputs"])],
    },
    // NPatch's side-indexed gates, `OverlayWalls=`, `PlayableCountries=` and its
    // extra-Side reader flag. Older worlds have no side-indexed gate, the stock
    // wall overlays and Random bound, and read no Ares Side key under NPatch.
    Writer {
        layout: 0xE1B2_6E8B,
        after: &[0xC6F9_1C13],
        adds: &[
            Fields(
                "GeneralBuildingTypes",
                &[
                    "side_gate_one",
                    "side_gate_two",
                    "overlay_walls",
                    "playable_countries",
                ],
            ),
            Fields("NativeRulesRegistryState", &["npatch_side_extensions"]),
        ],
    },
    // The player-queue branch, where the commander orders from factories.
    Writer {
        layout: 0xCBE3_C4AD,
        after: &[0xC6F9_1C13],
        adds: &[Value(NewValue::CommanderFactoryOrder)],
    },
    Writer {
        layout: 0x9528_E5DF,
        after: &[0xE1B2_6E8B, 0xCBE3_C4AD],
        adds: &[],
    },
    // RA2 Mode's branch: each BuildingType's base defense values
    // (docs/en/ra2-mode.md). Older matches read zeros.
    Writer {
        layout: 0xB7E1_5F39,
        after: &[0x9528_E5DF],
        adds: &[Fields("ProcessedType", &["ra2_base_defense"])],
    },
    Writer {
        layout: 0xA98C_3390,
        after: &[0x9528_E5DF],
        adds: &[Change::ManagerStores],
    },
    // The random maps' derelict buildings, on a branch that still kept the
    // managers on each entity.
    Writer {
        layout: 0xDF56_0DF7,
        after: &[0x9528_E5DF],
        adds: &[Value(NewValue::DerelictPower)],
    },
    // v0.4.6.
    Writer {
        layout: 0xE4D8_B70C,
        after: &[0xA98C_3390, 0xDF56_0DF7],
        adds: &[],
    },
    Writer {
        layout: 0xAF52_7369,
        after: &[0xE4D8_B70C, 0xB7E1_5F39],
        adds: &[],
    },
    // The one manager that owns a target's Phobos airstrike marker. Older
    // markers hung on buildings only, so a converted unit has none to colour.
    Writer {
        layout: 0xFA6F_5E61,
        after: &[0xAF52_7369],
        adds: &[Fields("AirstrikeState", &["marker_owner"])],
    },
    // v0.4.7: Phobos' sixth AlternateFLH port, multi-turret offsets and
    // AlternateFLH art gates (#5731).
    Writer {
        layout: 0x9F61_3D16,
        after: &[0xFA6F_5E61],
        adds: &[Fields(
            "WeaponOffsets",
            &[
                "alternate5",
                "extra_turret_count",
                "extra_turret_offsets",
                "burst_per_turret",
                "alternate_flh_on_turret",
                "alternate_flh_apply_vehicle",
            ],
        )],
    },
    // Custom radiation's sites by identity with each one's cell contributions,
    // after the stock center-keyed fields. A converted world's sites gain their
    // identities on load. The same writer stores the Houses that a projectile
    // falls back to under Phobos once its firer is gone.
    Writer {
        layout: 0x914E_4CE9,
        after: &[0x9F61_3D16],
        adds: &[
            Fields(
                "RadiationStateWire",
                &[
                    "site_cells",
                    "sites_by_id",
                    "creation_order_by_id",
                    "next_site_id",
                ],
            ),
            Fields("RadSite", &["id"]),
            Fields("Projectile", &["phobos_firer_house"]),
            Fields("ProjectilePayload", &["source_house"]),
        ],
    },
    // Phobos' per-object shield, placement history, AutoDeath and
    // PassengerDeletion state and owner-change revert latch, the scenario's
    // AutoDeath objects, each anim's invoker, the DigitalDisplay shape history
    // and the House limbo counters (#5835). Those counters cannot be rebuilt
    // from saved objects: one limboed when converted is missing from them, and
    // one placed before stays counted after its next limbo. Only Phobos reads
    // them.
    Writer {
        layout: 0x84A0_D500,
        after: &[0x914E_4CE9],
        adds: &[
            Fields(
                "Seldom",
                &[
                    "shield",
                    "should_be_dead",
                    "phobos_revert_on_exit_latch",
                    "phobos_placement",
                ],
            ),
            Filled("Seldom", "auto_death_timer", UNSTARTED_TIMER),
            Filled("Seldom", "passenger_deletion_timer", UNSTARTED_TIMER),
            Fields("DigitalDisplayType", &["shape_history"]),
            Fields("HouseTracking", &["phobos_limbo_counts"]),
            Fields("AnimObject", &["invoker", "invoker_house"]),
            Fields("Simulation", &["auto_death_objects"]),
        ],
    },
    // Phobos' house-wide target force, its team wait-without-target state and
    // its team move tuning. Older worlds leave the team's `OnlyTargetHouseEnemy=`
    // and the rules' `CloseEnough=` in charge, with no parked attack retries.
    Writer {
        layout: 0xE22F_31C7,
        after: &[0x84A0_D500],
        adds: &[
            Fields(
                "HouseState",
                &[
                    "force_only_target_house_enemy_mode",
                    "force_only_target_house_enemy",
                ],
            ),
            Fields(
                "TeamScriptState",
                &[
                    "phobos_wait_no_target_attempts",
                    "phobos_wait_no_target_counter",
                    "phobos_attack_item",
                    "phobos_last_kill_was_team_target",
                    "phobos_move_close_enough",
                    "phobos_move_mission_end_mode",
                ],
            ),
            Filled(
                "TeamScriptState",
                "phobos_wait_no_target_timer",
                UNSTARTED_TIMER,
            ),
        ],
    },
    // VERA's Upgrade Crate Limit option, and how often each object took each
    // upgrade under it.
    Writer {
        layout: 0xECEB_F24E,
        after: &[0xE22F_31C7],
        adds: &[
            Fields("GameOptions", &["upgrade_crate_limit"]),
            Fields("CrateMultipliers", &["levels"]),
        ],
    },
    // VERA's Extra Upgrade Crates option, and how often each object took the
    // Range, Rate of Fire, HP and Healing crates.
    Writer {
        layout: 0xCC5E_136F,
        after: &[0xECEB_F24E],
        adds: &[
            Fields("GameOptions", &["extra_upgrade_crates"]),
            Fields("CrateMultipliers", &["extra_levels"]),
        ],
    },
    // The Phobos AttachEffect branch: each object's effects with their derived
    // stats.
    Writer {
        layout: 0xE3A9_F9AE,
        after: &[0xECEB_F24E],
        adds: &[Fields("Seldom", &["phobos_attach_effects"])],
    },
    Writer {
        layout: 0xB868_EF26,
        after: &[0xCC5E_136F, 0xE3A9_F9AE],
        adds: &[],
    },
    // Whether the Phobos superweapon sidebar is open, as Phobos opens it.
    Writer {
        layout: 0xE0D6_64DC,
        after: &[0xB868_EF26],
        adds: &[Filled("SavedSidebarOrder", "sw_sidebar_expanded", YES)],
    },
    // The bot seat that plays a claimed house with that bot's bits, and each
    // module's bot file name (RFC 0001 6j). Older worlds seated no bot.
    Writer {
        layout: 0xDFF2_CD6E,
        after: &[0xE0D6_64DC],
        adds: &[
            Fields("HouseClaim", &["by_bot", "bot_seat"]),
            Fields("SavedSlot", &["name"]),
            Variant("ModuleSource", "Bot"),
        ],
    },
    // Each Phobos shield's recovery modifier windows, idle animation and that
    // animation's chosen name, and each shield type's idle animations and
    // transfer rules. An older type names no animation and takes Phobos'
    // defaults for the rest.
    Writer {
        layout: 0xDCC4_2271,
        after: &[0xDFF2_CD6E],
        adds: &[
            Fields(
                "ShieldType",
                &[
                    "idle_anim",
                    "idle_anim_yellow",
                    "idle_anim_red",
                    "idle_anim_damaged",
                    "idle_anim_damaged_yellow",
                    "idle_anim_damaged_red",
                    "allow_transfer",
                    "allow_transfer_convert",
                ],
            ),
            Filled("ShieldType", "idle_anim_offline_action", YES),
            Filled("ShieldType", "idle_anim_temporal_action", YES),
            Fields(
                "ShieldState",
                &[
                    "respawn_modifier",
                    "self_healing_modifier",
                    "idle_anim",
                    "idle_anim_name",
                ],
            ),
            Fields(
                "ShieldTimers",
                &["self_healing_wh_modifier", "respawn_wh_modifier"],
            ),
        ],
    },
    // v0.4.8: a TerrainType's Phobos ore spawner. An older stock save loaded
    // with Phobos on takes the constructor's values.
    Writer {
        layout: 0xCD11_912E,
        after: &[0xDCC4_2271],
        adds: &[Filled(
            "TerrainTypeReadState",
            "spawns_tiberium_ext",
            &[
                0, 0, 0, 0, // tiberium type 0
                1, 0, 0, 0, // range 1
                3, 0, 0, 0, 0, 0, 0, 0, 1, // growth stage: low 3, high 0, one value
                1, 0, 0, 0, 0, 0, 0, 0, 1, // cells per animation: low 1, high 0, one value
                0, // no particle
            ],
        )],
    },
    // Each House's four weed-storage slots, for Phobos' PipScale.
    Writer {
        layout: 0xB79B_9874,
        after: &[0xCD11_912E],
        adds: &[Fields("Economy", &["weed_storage"])],
    },
    // Phobos' insignia keys.
    Writer {
        layout: 0xF14A_5A5B,
        after: &[0xB79B_9874],
        adds: &[Fields("ProcessedType", &["phobos_insignia"])],
    },
    // Phobos' jumpjet climb and crash keys. Older jumpjets take the stock values:
    // buildings count for the climb, the crash spins (-1 keeps the stock rate)
    // and the unit switches between the Air and Top layers by height.
    Writer {
        layout: 0xF7DB_4561,
        after: &[0xF14A_5A5B],
        adds: &[
            Fields("JumpjetFlightParams", &["climb_ignore_building"]),
            Filled("JumpjetFlightParams", "rotate_on_crash", YES),
            Filled("JumpjetFlightParams", "allow_layer_deviation", YES),
            Filled("JumpjetFlightParams", "crash_rot", &(-1_i32).to_le_bytes()),
        ],
    },
    // The orders waiting for a factory in VERA's per-factory queues. Every older
    // match played without that switch.
    Writer {
        layout: 0xD0D3_C2A0,
        after: &[0xF7DB_4561],
        adds: &[
            Fields("ProductionState", &["demand"]),
            Variant("FactoryHolder", "PlayerBuilding"),
            Variant("Command", "QueueProductionAtFactory"),
            Variant("Command", "CancelProductionAtFactory"),
            Variant("Command", "SuspendProductionAtFactory"),
        ],
    },
    // Phobos' parachute flag, which an in-air type change raises and the landing
    // clears.
    Writer {
        layout: 0xF101_8E42,
        after: &[0xD0D3_C2A0],
        adds: &[Fields("ObjectFallState", &["on_parachuted"])],
    },
    // A VehicleType's three Phobos `OreGathering.*` lists. Empty ones play the
    // stock gather animation.
    Writer {
        layout: 0x9991_E97E,
        after: &[0xF101_8E42],
        adds: &[Fields("ProcessedType", &["ore_gathering"])],
    },
    // The Phobos crate improvements, whose older worlds take the Phobos
    // constructor's values.
    Writer {
        layout: 0xA0BB_A6FD,
        after: &[0x9991_E97E],
        adds: &[
            Fields("CrateRules", &["free_mcv_present", "crate_only_on_land"]),
            Filled(
                "CrateRules",
                "unit_crate_vehicle_cap",
                &50_i32.to_le_bytes(),
            ),
            Filled(
                "CrateRules",
                "free_mcv_credits_threshold",
                &1500_i32.to_le_bytes(),
            ),
        ],
    },
    // Phobos' `HealBaseNoScatter=`; an absent one plays as yes.
    Writer {
        layout: 0xE73C_0D54,
        after: &[0xA0BB_A6FD],
        adds: &[Fields("CrateRules", &["heal_base_no_scatter"])],
    },
    // A branch beside those two: each type's own Phobos `AlternateFLHs`. With
    // none, the ports answer as that writer did: the stock five, then
    // `AlternateFLH5`.
    Writer {
        layout: 0xCFD7_1875,
        after: &[0x9991_E97E],
        adds: &[Fields("WeaponOffsets", &["phobos_alternate_flhs"])],
    },
    Writer {
        layout: 0x84E5_8A65,
        after: &[0xE73C_0D54, 0xCFD7_1875],
        adds: &[],
    },
    // A projectile type's Phobos `Gravity=`, where none takes the live Rules
    // value, and the firepower multiplier its payload captured.
    Writer {
        layout: 0xFD8B_B179,
        after: &[0x84E5_8A65],
        adds: &[
            Fields("ProjectileCollisionPolicy", &["gravity"]),
            Filled("ProjectilePayload", "firepower_multiplier", ONE_F64),
        ],
    },
    // Phobos' `[AudioVisual] MissingCameo=`. An empty string would clear the
    // stock name.
    Writer {
        layout: 0xF238_D1CA,
        after: &[0xFD8B_B179],
        adds: &[Filled(
            "NativeRulesRegistryState",
            "rules_missing_cameo",
            b"\x0a\0\0\0\0\0\0\0XXICON.SHP",
        )],
    },
    // The veinhole monsters with their cell and center indexes, and the vein
    // animations' flags. No older world has a veinhole.
    Writer {
        layout: 0xEF6A_D7E4,
        after: &[0xF238_D1CA],
        adds: &[
            Fields("TerrainObjectState", &["veinhole"]),
            Fields(
                "TerrainObjectStore",
                &["veinhole_cells", "veinhole_centers", "vein_anim_attached"],
            ),
            Fields("AnimRuntime", &["is_veins"]),
        ],
    },
    // The types a Phobos team recruits as one another.
    Writer {
        layout: 0xE803_4946,
        after: &[0xEF6A_D7E4],
        adds: &[Fields("TeamScriptVm", &["member_considered_as"])],
    },
    // The first local writer of dense entity columns, envelope version 3, which
    // `early_columns` reads in place. Its branch had already dropped the retired
    // driver fields and a chrono warp's flag, and kept the rearm timer beside the
    // last shot.
    Writer {
        layout: 0xEB08_C6FB,
        after: &[0xE803_4946],
        adds: &[
            LeavesOut("HouseState", &["command_driven", "driver_policy"]),
            LeavesOut("ChronoWarp", &["warped_out"]),
            LeavesOut("Seldom", &["rearm_timer"]),
        ],
    },
    // v0.4.9: Phobos' `[AudioVisual] TimerBlinkColorScheme=`. The stock game
    // blinks in scheme 5.
    Writer {
        layout: 0xC63F_75CC,
        after: &[0xE803_4946],
        adds: &[Filled(
            "NativeRulesRegistryState",
            "rules_timer_blink_color_scheme",
            &5_i32.to_le_bytes(),
        )],
    },
    // A branch: Phobos' `KeepTargetOnMove` latch.
    Writer {
        layout: 0xEE93_CC71,
        after: &[0xC63F_75CC],
        adds: &[Fields("GameEntity", &["keep_target_on_move"])],
    },
    // An infantry image's Phobos `SecondaryFireSequenceLandOnly=`; with none,
    // `[General]` answers.
    Writer {
        layout: 0xEF9A_0D92,
        after: &[0xC63F_75CC],
        adds: &[Fields(
            "InfantryArt",
            &["secondary_fire_sequence_land_only"],
        )],
    },
    // A type's Phobos `DestroyAnim.Random=`; with none, `[General]` answers.
    // The same writer records what a death anim was made for and, on
    // vehicles, the facing and turret facing it kept.
    Writer {
        layout: 0xA024_1FB6,
        after: &[0xEF9A_0D92],
        adds: &[
            Fields("TechnoTypeReferences", &["destroy_anim_random"]),
            Fields(
                "AnimObject",
                &[
                    "from_death_unit",
                    "death_unit_facing",
                    "death_unit_has_turret",
                    "death_unit_turret_facing",
                ],
            ),
        ],
    },
    Writer {
        layout: 0xA77B_E06C,
        after: &[0xA024_1FB6, 0xEE93_CC71],
        adds: &[],
    },
    // Phobos' eight VehicleType deployment keys. Two of them default to yes.
    Writer {
        layout: 0x834E_7BFD,
        after: &[0xA77B_E06C],
        adds: &[
            Fields(
                "TechnoTypeReferences",
                &[
                    "deploying_anims",
                    "deploying_anim_keep_unit_visible",
                    "deploying_anim_allow_any_direction",
                    "deploy_dir",
                    "is_simple_deployer_consider_pathfinding",
                    "is_simple_deployer_disallowed_land_types",
                ],
            ),
            Filled(
                "TechnoTypeReferences",
                "deploying_anim_reverse_for_undeploy",
                YES,
            ),
            Filled(
                "TechnoTypeReferences",
                "deploying_anim_use_unit_drawer",
                YES,
            ),
        ],
    },
    // A group's arrival and approach orders, which survive a save between ticks.
    Writer {
        layout: 0xCC11_C32D,
        after: &[0x834E_7BFD],
        adds: &[Fields("PathBatch", &["arrivals", "files"])],
    },
    // The same on the column writers' branch.
    Writer {
        layout: 0xBDD4_9946,
        after: &[0xEB08_C6FB, 0xCC11_C32D],
        adds: &[],
    },
    // The group's pacing.
    Writer {
        layout: 0xBDCF_5E7F,
        after: &[0xCC11_C32D],
        adds: &[Fields("PathBatch", &["paced"])],
    },
    Writer {
        layout: 0x83C8_D9BA,
        after: &[0xBDD4_9946, 0xBDCF_5E7F],
        adds: &[],
    },
    // VERA AI's adaptive profile and strategy. An older commander resumes its
    // original plan.
    Writer {
        layout: 0xA4AA_8C96,
        after: &[0xBDCF_5E7F],
        adds: &[
            Variant("AiProfile", "Adaptive"),
            Fields("ArmyState", &["strategy"]),
        ],
    },
    // VERA's AI base-building tail. The planner refills an empty queue on its
    // next tick.
    Writer {
        layout: 0x9B31_5227,
        after: &[0xA4AA_8C96],
        adds: &[Fields(
            "HouseAiProduction",
            &["queued_buildings", "queued_buildings_len"],
        )],
    },
    // v0.5.0: the sidebar's and the scoped factory orders' appended variants.
    Writer {
        layout: 0xDAF7_AA05,
        after: &[0x9B31_5227],
        adds: &[
            Variant("SavedCameoId", "ClassifiedObject"),
            Variant("Command", "CameoAtFactory"),
        ],
    },
    // A Phobos grinder's weapon: its last shot and refund accumulator.
    Writer {
        layout: 0xDB84_1A32,
        after: &[0xDAF7_AA05],
        adds: &[Fields("BuildingPart", &["grinding_weapon"])],
    },
    // Phobos' TerrainType extension, and each live animation's explicit length
    // and damaged frames. Older ones keep the image's own.
    Writer {
        layout: 0xC3DE_F3C1,
        after: &[0xDB84_1A32],
        adds: &[
            Fields("TerrainTypeReadState", &["phobos_terrain_ext"]),
            Fields(
                "TerrainAnimationState",
                &["animation_length", "has_damaged_frames"],
            ),
        ],
    },
    // Phobos' warp-in freeze countdown. An older object's warp had landed.
    Writer {
        layout: 0xCC17_05D7,
        after: &[0xC3DE_F3C1],
        adds: &[Fields("Seldom", &["warp_in_extra_delay"])],
    },
    // The Planning Mode orders of a Wasm module's house.
    Writer {
        layout: 0xDFF4_DA15,
        after: &[0xCC17_05D7],
        adds: &[
            Variant("OrderCommand", "PlanWaypoint"),
            Variant("OrderCommand", "PlanConnectCell"),
            Variant("OrderCommand", "PlanConnectObject"),
            Variant("OrderCommand", "PlanCommit"),
        ],
    },
    // The rest of Phobos' TerrainType keys, and each live object's collapse timer
    // and passability. Older ones have no key, no collapse and a blocking cell.
    Writer {
        layout: 0xA82C_EA1A,
        after: &[0xDFF4_DA15],
        adds: &[
            Fields(
                "TerrainObjectType",
                &[
                    "is_passable",
                    "can_be_built_on",
                    "has_crumbling_frames",
                    "crumbling_sound",
                ],
            ),
            Fields(
                "TerrainTypeReadState",
                &["is_passable", "can_be_built_on", "has_crumbling_frames"],
            ),
            Fields("TerrainObjectState", &["crumbling", "passable"]),
        ],
    },
    // Phobos' factory restrictions: the structures left out of the
    // MultipleFactory bonus with their per-slot counters, and the FactoryPlant
    // each base reservation is restricted to.
    Writer {
        layout: 0x954F_3458,
        after: &[0xA82C_EA1A],
        adds: &[
            Fields("TrackingFacts", &["exclude_from_multiple_factory_bonus"]),
            Fields("HouseTracking", &["non_mfb_factories"]),
            Fields("RegisteredBuilding", &["plant_restrictions"]),
            Fields("HouseBaseState", &["restricted_plants"]),
        ],
    },
    // Overlay ids above 254: a high byte beside the low one older cells stored.
    // The same writer follows the widening of `GeneralBuildingTypes::overlay_walls`
    // from bytes to words in the adjacent-wall work.
    Writer {
        layout: 0x8552_7908,
        after: &[0x954F_3458],
        adds: &[
            Fields("OverlayCell", &["overlay_id_high"]),
            Widened("GeneralBuildingTypes", "overlay_walls"),
        ],
    },
    // The routines that Wasm modules attach to their actors.
    Writer {
        layout: 0xA335_AD26,
        after: &[0x8552_7908],
        adds: &[Fields("ActionHeld", &["routines"])],
    },
    // Phobos' per-TerrainType `MinimapColor=`, and each live object's and cell's
    // copy. With none, terrain objects keep the stock color.
    Writer {
        layout: 0x83E4_6828,
        after: &[0xA335_AD26],
        adds: &[
            Fields("TerrainObjectType", &["minimap_color"]),
            Fields("TerrainTypeReadState", &["minimap_color"]),
            Fields("TerrainObjectState", &["minimap_color"]),
            Fields("ResolvedTerrainCell", &["terrain_object_minimap_color"]),
        ],
    },
    // Each VERA commander's alliance report and the leader's plan.
    Writer {
        layout: 0xE3FE_9F4A,
        after: &[0x83E4_6828],
        adds: &[Fields("CommanderState", &["team"])],
    },
    // The frame each drop pod began carrying its passenger, and the types'
    // Phobos `DropPod.*` overrides.
    Writer {
        layout: 0xA9AA_2420,
        after: &[0xE3FE_9F4A],
        adds: &[
            Fields("DropPodFlight", &["start_frame"]),
            Fields("ProcessedType", &["phobos_drop_pod"]),
        ],
    },
    // Phobos' charge-turret countdown, which overrides the rearm timer once
    // started, and the infantry latch that skips a target change's animation
    // after a `FireOnce.ResetSequence=no` shot.
    Writer {
        layout: 0xE1DC_533C,
        after: &[0xA9AA_2420],
        adds: &[
            Filled("TurretSelection", "charge_turret_timer", UNSTARTED_TIMER),
            Fields(
                "InfantryMissionLeaf",
                &["skip_target_change_reset_sequence"],
            ),
        ],
    },
    // What a Phobos firing animation tracks: weapon, burst, facing and owner.
    Writer {
        layout: 0xF102_E7F2,
        after: &[0xE1DC_533C],
        adds: &[Fields("AnimObject", &["firing_anim"])],
    },
    // Phobos' remaining warhead-animation creation intervals, per object and per
    // warhead type.
    Writer {
        layout: 0xF090_57D6,
        after: &[0xF102_E7F2],
        adds: &[
            Fields("Seldom", &["wh_anim_remaining_creation_interval"]),
            Fields("Simulation", &["warhead_anim_runtime"]),
        ],
    },
    // Kratos' anim damage: the cooldown clock, whether it started, the creating
    // object and whether that one died.
    Writer {
        layout: 0xF6CB_DF0F,
        after: &[0xF090_57D6],
        adds: &[
            Filled("AnimObject", "kratos_damage_timer", UNSTARTED_TIMER),
            Fields(
                "AnimObject",
                &[
                    "kratos_damage_timer_started",
                    "kratos_creator",
                    "kratos_creator_dead",
                ],
            ),
        ],
    },
    // Phobos' `Parasite.*` keys (docs/en/phobos-parasite-grapple.md). A warhead
    // without overrides still culls infantry; the global `Parasite.GrappleAnim=`
    // keeps the stock one.
    Writer {
        layout: 0xEABF_04B5,
        after: &[0xF6CB_DF0F],
        adds: &[
            Filled("ProcessedType", "warhead_parasite", &[0, 0, 8, 0]),
            Fields(
                "NativeRulesRegistryState",
                &[
                    "rules_parasite_disable_particle_system",
                    "rules_parasite_grapple_anim",
                ],
            ),
        ],
    },
    // A warhead's nine Phobos `Jumpjet*` overrides
    // (docs/en/phobos-jumpjet-overrides.md). With none, the target's own apply.
    Writer {
        layout: 0xEE1D_A9BB,
        after: &[0xEABF_04B5],
        adds: &[Fields("ProcessedType", &["warhead_jumpjet"])],
    },
    // The frame through which a mind-controlled object's original side ignores
    // it.
    Writer {
        layout: 0x9D4F_5675,
        after: &[0xEE1D_A9BB],
        adds: &[Fields("MindControlLink", &["controlled_threat_frame"])],
    },
    // Each anim's Phobos firepower multiplier and attached position mode, whose
    // first variant is the default one.
    Writer {
        layout: 0xAD35_9A08,
        after: &[0x9D4F_5675],
        adds: &[
            Filled("AnimObject", "phobos_firepower_mult", ONE_F64),
            Fields("AnimObject", &["phobos_attached_position"]),
        ],
    },
    // A branch: an anim type's Phobos `DetachedReport=`
    // (docs/en/phobos-anim-crater-sound.md).
    Writer {
        layout: 0xE42D_2EFF,
        after: &[0x9D4F_5675],
        adds: &[Fields("AnimTypeReferences", &["detached_report"])],
    },
    Writer {
        layout: 0xB77B_FB4D,
        after: &[0xAD35_9A08, 0xE42D_2EFF],
        adds: &[],
    },
    // Whether a shield came from `Shield.AttachTypes`, which decides if it
    // transfers, and the shield parked while the object's type has none. Every
    // older shield transfers.
    Writer {
        layout: 0xECAC_4C4A,
        after: &[0xB77B_FB4D],
        adds: &[
            Filled("ShieldState", "attached", YES),
            Fields("Seldom", &["saved_shield"]),
        ],
    },
    // A Kratos aircraft's automatic pitch.
    Writer {
        layout: 0xE752_322A,
        after: &[0xECAC_4C4A],
        adds: &[Fields("GameEntity", &["kratos_aircraft_attitude"])],
    },
    // Actor selection priority. Older saves retain the final-damage rule.
    Writer {
        layout: 0xFA17_197B,
        after: &[0xE752_322A],
        adds: &[Fields("WeaponSlots", &["select_at_front"])],
    },
    // Older bombs retain their first 64 sight bits. Further houses get
    // their first reading on the next sight refresh.
    Writer {
        layout: 0x951D_508B,
        after: &[0xFA17_197B],
        adds: &[Fields("Bomb", &["seen_by_extra"])],
    },
    // Older games only tracked planning charges for the first 32 houses.
    // Preserve those counters and start later rows at zero.
    Writer {
        layout: 0x89D3_E5C3,
        after: &[0x951D_508B],
        adds: &[Fields("StoredPlanningState", &["extra_house_charges"])],
    },
    // Older pending selections retain their snapshot and payload order.
    Writer {
        layout: 0xE6BC_4DF9,
        after: &[0x89D3_E5C3],
        adds: &[Variant("Command", "SelectGesture")],
    },
    // Wasm module modifiers on an object's weapons, targeting, selection,
    // orders and turret. Older saves hold none of them.
    Writer {
        layout: 0xE780_DEA0,
        after: &[0xE6BC_4DF9],
        adds: &[
            Variant("Stat", "PrimaryWeapon"),
            Variant("Stat", "SecondaryWeapon"),
            Variant("Stat", "DisableTargeting"),
            Variant("Stat", "Selectable"),
            Variant("Stat", "IgnoreOrders"),
            Variant("Stat", "Targetable"),
            Variant("Stat", "TurretIdleFacing"),
            Variant("Stat", "TurretTurnLimit"),
        ],
    },
    // Older generators start with an empty field.
    Writer {
        layout: 0xEA5B_103E,
        after: &[0xE780_DEA0],
        adds: &[Fields("GapGeneratorRuntime", &["cloak_field"])],
    },
    // The dropship loadout: its settings, each player's picks and what still
    // has to arrive. Older games had none.
    Writer {
        layout: 0x9105_1694,
        after: &[0xE780_DEA0],
        adds: &[
            Fields("ScenarioSession", &["dropship_loadouts"]),
            Fields(
                "BasicSection",
                &[
                    "starting_dropships",
                    "allowable_units",
                    "allowable_unit_maximums",
                ],
            ),
            Variant("Command", "DropshipLoadout"),
            Variant("Command", "DropshipDraft"),
        ],
    },
    // How the match began, for the replay of a loaded match. A match from an
    // older save records none.
    Writer {
        layout: 0x9937_4990,
        after: &[0x9105_1694],
        adds: &[Fields("SavedMapMetadata", &["replay_start"])],
    },
    // Phobos MultiWeapon weapon-slot keys and ParseBurstFLHs ART offsets.
    // Older saves had neither.
    Writer {
        layout: 0x8FD1_415D,
        after: &[0x9937_4990],
        adds: &[
            Fields(
                "WeaponSlots",
                &[
                    "multi_weapon",
                    "multi_weapon_select_count",
                    "multi_weapon_is_secondary",
                ],
            ),
            Fields("WeaponOffsets", &["burst_flhs", "elite_burst_flhs"]),
        ],
    },
    // Phobos ForceWeapon*/NoSecondaryWeaponFallback*, ReadMultiWeapon voice
    // tables and per-weapon selection state retained in WeaponSlots.
    Writer {
        layout: 0x939C_F63F,
        after: &[0x8FD1_415D],
        adds: &[
            Filled(
                "WeaponSlots",
                "phobos_weapon_selection",
                PHOBOS_WEAPON_SELECTION_DEFAULT,
            ),
            Fields(
                "WeaponSlots",
                &[
                    "read_multi_weapon",
                    "phobos_voice_weapon_attacks",
                    "phobos_voice_elite_weapon_attacks",
                ],
            ),
            Fields(
                "TechnoTypeReferences",
                &[
                    "warp_in_weapon",
                    "warp_in_min_range_weapon",
                    "warp_out_weapon",
                    "warp_in_weapon_use_distance_as_damage",
                ],
            ),
        ],
    },
    // Kratos AttachEffect state: per-object instances and folded status,
    // animation visibility/translucency, and the processed AE type catalog.
    // Older saves lack all four fields and convert with empty identity state.
    Writer {
        layout: 0x8702_DB0C,
        after: &[0x8FD1_415D],
        adds: &[
            Filled("Seldom", "kratos_attach_effects", KRATOS_AE_STATE_DEFAULT),
            Filled("AnimObject", "kratos_visibility", &[0]),
            Filled("AnimDrawRuntime", "kratos_translucent", &[0]),
            Filled(
                "NativeRulesRegistryState",
                "kratos_attach_effect_types",
                KRATOS_AE_CATALOG_DEFAULT,
            ),
        ],
    },
    // Coordinated assaults. Older armies have no groups in assembly and
    // can consider their first pair of objectives immediately.
    Writer {
        layout: 0x8BDD_67F2,
        after: &[0x8FD1_415D],
        adds: &[Fields("ArmyState", &["fronts", "front_retry"])],
    },
    // Phobos InitialStrength retained per reached Rules pass, including its
    // per-pass clamp against Strength. Older saves keep the flat projection.
    Writer {
        layout: 0xCDAE_60BC,
        after: &[0x8BDD_67F2],
        adds: &[Fields("ProcessedType", &["phobos_initial_strength"])],
    },
    // Allied reports without travel times use the existing distance estimate.
    Writer {
        layout: 0xAD06_FA87,
        after: &[0x8BDD_67F2],
        adds: &[Fields("TeamReport", &["approach_time"])],
    },
    // Older armies resume without a second flanking group.
    Writer {
        layout: 0x8C18_31BE,
        after: &[0xAD06_FA87],
        adds: &[Fields("ArmyState", &["far_flank"])],
    },
    // An older commander has no factory product reserved for a new outpost.
    Writer {
        layout: 0x9FEA_2C02,
        after: &[0x8C18_31BE],
        adds: &[Fields("CommanderState", &["outpost_refinery"])],
    },
    // The host contract selected for a bot's house: old claims keep the
    // Compatibility policy.
    Writer {
        layout: 0xA26B_8549,
        after: &[0x8FD1_415D],
        adds: &[Fields("HouseClaim", &["bot_policy"])],
    },
    // Bot policies and coordinated assaults were added on separate branches.
    Writer {
        layout: 0xC2A9_75C3,
        after: &[0x8BDD_67F2, 0xA26B_8549],
        adds: &[],
    },
    // Allied travel estimates and the bot-policy branch share the assault state.
    Writer {
        layout: 0xDE37_F0BB,
        after: &[0xAD06_FA87, 0xC2A9_75C3],
        adds: &[],
    },
    // Second flanks and bot permissions share the allied travel estimates.
    Writer {
        layout: 0xB57C_11A3,
        after: &[0x8C18_31BE, 0xDE37_F0BB],
        adds: &[],
    },
    // Preserve the outpost reservation and bot policies from their respective branches.
    Writer {
        layout: 0x9DF2_FFC9,
        after: &[0x9FEA_2C02, 0xB57C_11A3],
        adds: &[],
    },
    // An older army has no engineer or transport reserved for a capture.
    Writer {
        layout: 0x8C1D_CCA7,
        after: &[0x9DF2_FFC9],
        adds: &[Fields("ArmyState", &["tech_ride"])],
    },
    // An older army has no passenger raids, spy destinations or retry delay.
    Writer {
        layout: 0xC301_EB3F,
        after: &[0x8C1D_CCA7],
        adds: &[Fields(
            "ArmyState",
            &["insertions", "spy_goals", "insertion_retry"],
        )],
    },
    // Older commanders have no pending sales.
    Writer {
        layout: 0x9AD2_E705,
        after: &[0xC301_EB3F],
        adds: &[Fields("ArmyState", &["pending_sales"])],
    },
    // Older saves have no stacked Multi-Mod rules.wasm layers or layer claims.
    Writer {
        layout: 0xEC49_47C1,
        after: &[0x9AD2_E705],
        adds: &[
            Variant("ModuleSource", "ModLayer"),
            Fields("HouseClaim", &["by_mod_layer"]),
        ],
    },
    // Older commanders start without pending allied drops and preparation for teleportation.
    Writer {
        layout: 0xB2B5_22EB,
        after: &[0x9AD2_E705],
        adds: &[
            Fields("ArmyState", &["pair_wait", "warp_plan"]),
            Fields("TeamReport", &["drop_request"]),
        ],
    },
    // Merge allied teleport plans with stacked rules modules.
    Writer {
        layout: 0xCA03_380F,
        after: &[0xEC49_47C1, 0xB2B5_22EB],
        adds: &[],
    },
    // Older worlds have no timed charges planted on frozen terrain.
    Writer {
        layout: 0xB2CE_B846,
        after: &[0xEC49_47C1],
        adds: &[Fields("WorldMap", &["ice_charges"])],
    },
    // A shot already in flight in an older save has no explicit ice target.
    Writer {
        layout: 0xBCC8_2534,
        after: &[0xB2CE_B846],
        adds: &[Fields("ProjectilePayload", &["ice_charge_cell"])],
    },
    // Merge saved teleport plans and ice charges.
    Writer {
        layout: 0xA909_67F2,
        after: &[0xCA03_380F, 0xBCC8_2534],
        adds: &[],
    },
    // Phobos `TechnoExt::CanCloakDuringRearm`: older saves have no record of
    // whether the weapon behind the running rearm timer has DecloakToFire=no.
    Writer {
        layout: 0xA322_DF0A,
        after: &[0xBCC8_2534],
        adds: &[Fields("Seldom", &["can_cloak_during_rearm"])],
    },
    // Nobody in an older save has begun to back out of a jam. A vehicle under
    // way then is watched from its next order.
    Writer {
        layout: 0x9AF0_7497,
        after: &[0xBCC8_2534],
        adds: &[Fields("PathBatch", &["trips", "standing"])],
    },
    // No player in an older loadout phase has said that they still choose, so
    // it waits for all of them until its countdown ends, as it did.
    Writer {
        layout: 0x9645_885F,
        after: &[0x9AF0_7497],
        adds: &[Fields("DropshipLoadouts", &["choosing"])],
    },
    // New saves record the VERA20K release that wrote them. Older saves have
    // no stored version and keep relying on their saved layout id.
    Writer {
        layout: 0xF88A_2CE0,
        after: &[0x9645_885F],
        adds: &[
            Fields("GameSnapshot", &["build_version"]),
            Fields("GameSnapshotHeader", &["build_version"]),
        ],
    },
    // Kratos AttachEffect state and the current main branch were added on
    // separate branches.
    Writer {
        layout: 0xAF2F_5E5F,
        after: &[0x9645_885F, 0x8702_DB0C],
        adds: &[],
    },
    // What this merges.
    Writer {
        layout: 0x97E3_04EA,
        after: &[0xF88A_2CE0, 0xAF2F_5E5F],
        adds: &[],
    },
    // The cloak field and the later changes on main were saved separately.
    Writer {
        layout: 0xC0F5_D3D6,
        after: &[0xAF2F_5E5F, 0xEA5B_103E],
        adds: &[],
    },
    // Merge the saved strike plan with the main branch's movement,
    // loadout and cloak state.
    Writer {
        layout: 0xC3E3_F5C1,
        after: &[0xA909_67F2, 0xC0F5_D3D6],
        adds: &[],
    },
    // The build version and main's later writers were added on separate branches.
    Writer {
        layout: 0x9B2E_75EB,
        after: &[0x97E3_04EA, 0xC0F5_D3D6],
        adds: &[],
    },
    // VERA's Computer Takeover: whether a match has it, who a computer stands
    // in for, when each player last gave a sign that they are here, and the
    // orders that hand a House over and give that sign. An older save has it
    // off, nobody stands in, and no sign was given.
    Writer {
        layout: 0xE94A_E689,
        after: &[0xC0F5_D3D6],
        adds: &[
            Fields("HouseState", &["stand_in"]),
            Fields("ScenarioSession", &["player_signs"]),
            Fields("GameOptions", &["computer_takeover"]),
            Variant("Command", "HandOver"),
            Variant("Command", "Presence"),
        ],
    },
    // Preserve the commander state and the player takeover settings together.
    Writer {
        layout: 0x8CBD_B462,
        after: &[0xC3E3_F5C1, 0xE94A_E689],
        adds: &[],
    },
    // Older saves have no production or staging commitment for the next shield.
    Writer {
        layout: 0xA2F9_8196,
        after: &[0x8CBD_B462],
        adds: &[Fields("ArmyState", &["curtain_party"])],
    },
    // The build version and Computer Takeover were added on separate branches.
    Writer {
        layout: 0xD86A_0673,
        after: &[0x9B2E_75EB, 0xE94A_E689],
        adds: &[],
    },
    // Phobos InitialStrength and the later main branch were added on separate
    // branches.
    Writer {
        layout: 0x92CD_CCB9,
        after: &[0xCDAE_60BC, 0xE94A_E689],
        adds: &[],
    },
    // Merges the Phobos InitialStrength branch with the build-version save
    // branch.
    Writer {
        layout: 0xD894_48FC,
        after: &[0xD86A_0673, 0x92CD_CCB9],
        adds: &[],
    },
    // The Phobos re-cloak-during-rearm field and the later main branch were
    // added on separate branches.
    Writer {
        layout: 0xB6DD_0726,
        after: &[0xD894_48FC, 0xA322_DF0A],
        adds: &[],
    },
    // Phobos extended Gattling rate-down decay state: accumulated ticks,
    // whether the first Delay wait finished, and the last reset target id.
    // Older saves had no Phobos decay state.
    Writer {
        layout: 0xBF7E_BF03,
        after: &[0x8FD1_415D],
        adds: &[
            Fields(
                "GattlingState",
                &["rate_down_accumulated", "rate_down_should_update"],
            ),
            Filled(
                "GattlingState",
                "rate_down_last_target",
                &[0xFF, 0xFF, 0xFF, 0xFF],
            ),
        ],
    },
    // Phobos Passengers.SyncOwner original owner and the ReloadInTransport
    // passenger list. Older saves have neither.
    Writer {
        layout: 0x9EB8_81AB,
        after: &[0x8C1D_CCA7],
        adds: &[
            Fields("Seldom", &["original_passenger_owner"]),
            Fields("Simulation", &["transport_reloaders"]),
        ],
    },
    // The Phobos Gattling rate-down fields and the later main branch were
    // added on separate branches.
    Writer {
        layout: 0x8606_BD7C,
        after: &[0xB6DD_0726, 0xBF7E_BF03],
        adds: &[],
    },
    // The Phobos transport passenger fields and the later main branch were
    // added on separate branches.
    Writer {
        layout: 0xB73C_7FE7,
        after: &[0xB6DD_0726, 0x9EB8_81AB],
        adds: &[],
    },
    // Preserve the prepared Iron Curtain group and main's passenger changes.
    Writer {
        layout: 0xD52E_2485,
        after: &[0xA2F9_8196, 0xB73C_7FE7],
        adds: &[],
    },
    // The Phobos Gattling rate-down and transport passenger branches were
    // added on separate branches.
    Writer {
        layout: 0xB70D_D7B7,
        after: &[0x8606_BD7C, 0xB73C_7FE7],
        adds: &[],
    },
    // Phobos FireSuperWeaponExt state merged with main: virtual LimboDelivery
    // buildings and their retained factory plants, suspended EMPulse entries,
    // per-super shot counts, and the AI superweapon delay timer.
    Writer {
        layout: 0x8C9A_1BA7,
        after: &[0xB70D_D7B7],
        adds: &[
            Fields(
                "HouseState",
                &[
                    "phobos_ai_super_weapon_timer",
                    "phobos_limbo_buildings",
                    "phobos_sw_shot_counts",
                    "phobos_suspended_empulse",
                ],
            ),
            Fields("HouseBaseState", &["limbo_plants"]),
            Filled(
                "ProcessedType",
                "super_weapon_phobos",
                PHOBOS_SUPER_WEAPON_METADATA_DEFAULT,
            ),
        ],
    },
    // What this merges.
    Writer {
        layout: 0xC5D0_CA5C,
        after: &[0x939C_F63F, 0xB70D_D7B7],
        adds: &[],
    },
    // Phobos LaserTrail history saved beside each Techno, Bullet and
    // VoxelAnim (`LaserTrailClass::Serialize`). Older saves read no trail
    // state and rebuild it from their live objects.
    Writer {
        layout: 0xA167_3D16,
        after: &[0x8FD1_415D],
        adds: &[Fields("GameSnapshot", &["saved_laser_trails"])],
    },
    // What this merges.
    Writer {
        layout: 0xC227_B025,
        after: &[0xB70D_D7B7, 0xA167_3D16],
        adds: &[],
    },
    // Frame-end navigation work carried across a suspended frame. Older saves
    // read no carried requests; their legacy bridge flag is folded in on resume.
    Writer {
        layout: 0xC1CF_31D1,
        after: &[0xC227_B025],
        adds: &[Fields("FrameCompletion", &["navigation_requests"])],
    },
    // What this merges.
    Writer {
        layout: 0xE7D1_8C6C,
        after: &[0x8C9A_1BA7, 0xC227_B025],
        adds: &[],
    },
    // What this merges.
    Writer {
        layout: 0xB2FA_7556,
        after: &[0xC5D0_CA5C, 0xC227_B025],
        adds: &[],
    },
    // Suspended-frame navigation requests and the later main branch were
    // added on separate branches.
    Writer {
        layout: 0xED02_FB2B,
        after: &[0xC1CF_31D1, 0xB2FA_7556],
        adds: &[],
    },
    // What this merges.
    Writer {
        layout: 0xC065_9263,
        after: &[0xE7D1_8C6C, 0xB2FA_7556],
        adds: &[],
    },
    // Preserve the Iron Curtain formation alongside main's Phobos superweapons.
    Writer {
        layout: 0xEA63_EA0B,
        after: &[0xD52E_2485, 0xC065_9263],
        adds: &[],
    },
    // Suspended-frame navigation requests and the superweapon branch were
    // added on separate branches.
    Writer {
        layout: 0xE15C_B71E,
        after: &[0xED02_FB2B, 0xC065_9263],
        adds: &[],
    },
    // Preserve superweapon formations alongside suspended navigation requests.
    Writer {
        layout: 0x9682_32E4,
        after: &[0xEA63_EA0B, 0xE15C_B71E],
        adds: &[],
    },
    // Phobos AutoTargetOwnPosition and RevengeWeapon type keys. Older saves
    // had none of the fields.
    Writer {
        layout: 0x89A5_B05D,
        after: &[0xE15C_B71E],
        adds: &[Fields(
            "TechnoTypeReferences",
            &[
                "auto_target_own_position",
                "auto_target_own_position_self",
                "revenge_weapon",
                "revenge_weapon_affects_house",
            ],
        )],
    },
    // Combine superweapon formations and Phobos target rules.
    Writer {
        layout: 0x86F2_4230,
        after: &[0x9682_32E4, 0x89A5_B05D],
        adds: &[],
    },
    // Phobos warhead extensions: ChangeOwner.SetAsMindControl's persistent
    // unit-mind-controlled flag and UnlimboDetonate.KeepSelected's hidden
    // limbo-launcher selection memo. Older saves begin with both false.
    Writer {
        layout: 0xB43D_EA87,
        after: &[0x89A5_B05D],
        adds: &[
            Fields("MindControlLink", &["unit_mind_controlled"]),
            Fields("FootParasite", &["limbo_selected"]),
        ],
    },
    // Phobos InfantryTypeExt prone/deployed simple and per-burst firing FLH
    // overrides. Older saves had none.
    Writer {
        layout: 0x8C50_A6B2,
        after: &[0x8FD1_415D],
        adds: &[Fields("WeaponOffsets", &["infantry_phobos_flh"])],
    },
    // What this merges.
    Writer {
        layout: 0xFC30_B5E1,
        after: &[0x8C50_A6B2, 0xB43D_EA87],
        adds: &[],
    },
    // Earlier maps have no explicit spans, per-deck occupants or section damage.
    Writer {
        layout: 0xA1E9_AC75,
        after: &[0x9AD2_E705],
        adds: &[
            Fields("SavedTerrainTemplate", &["bridge_spans"]),
            Fields("RawCellOccupationGrid", &["elevated"]),
            Fields("BridgeRuntimeState", &["span_changes"]),
        ],
    },
    // Older pending commands and retained navigation targets have no selected deck.
    Writer {
        layout: 0xB09A_885D,
        after: &[0xA1E9_AC75],
        adds: &[
            Variant("Command", "MoveToDeck"),
            Variant("NavTargetRef", "Deck"),
        ],
    },
    // Merge stacked Multi-Mod state and multilevel high bridges.
    Writer {
        layout: 0xCB16_8B2F,
        after: &[0xEC49_47C1, 0xB09A_885D],
        adds: &[],
    },
    // The bridge and takeover branches each added orders after the same writer.
    Writer {
        layout: 0x8D35_983E,
        after: &[0xFC30_B5E1, 0xCB16_8B2F],
        adds: &[],
    },
    // Join the tactical powers and takeover layouts.
    Writer {
        layout: 0xB717_4DFB,
        after: &[0x86F2_4230, 0x8D35_983E],
        adds: &[],
    },
    // Remember the vehicles committed to a building raid.
    Writer {
        layout: 0xFF8E_598F,
        after: &[0xB717_4DFB],
        adds: &[Fields("ArmyState", &["demolition_raid"])],
    },
    // Phobos building extension rules retained with the processed rules:
    // PowersUp.Buildings hosts, whether that key was authored, the legacy
    // PowersUpBuilding host, and the PowersUp.Owner filter. Older saves held
    // only the stock host and placed upgrades on the owner's buildings.
    Writer {
        layout: 0xB9A8_F25C,
        after: &[0x8D35_983E],
        adds: &[
            Fields(
                "BuildingUpgradeRules",
                &["legacy_host", "hosts", "hosts_explicit"],
            ),
            Filled("BuildingUpgradeRules", "owner", YES),
        ],
    },
    // Phobos SpyEffect building superweapon references retained with the
    // processed rules. Each pass updates a reference only when its
    // ValueableIdx read resolves a known SuperWeaponType or a blank sentinel;
    // the previous resolved ID survives unknown text.
    Writer {
        layout: 0xC4C4_929A,
        after: &[0xB9A8_F25C],
        adds: &[Fields(
            "ProcessedType",
            &[
                "phobos_spy_effect_infiltrator_super_weapon",
                "phobos_spy_effect_victim_super_weapon",
            ],
        )],
    },
    // Join the raid roster and building extension layouts.
    Writer {
        layout: 0xB857_9EEA,
        after: &[0xFF8E_598F, 0xC4C4_929A],
        adds: &[],
    },
];

/// The layout this build writes, which every conversion targets.
pub(in crate::sim::snapshot) const CURRENT: u32 = HISTORY[HISTORY.len() - 1].layout;

// An entry that repeats a layout, or follows one that is not above it, stops
// the build: what older saves lack would come out wrong.
const _: () = assert!(is_ordered());

const fn is_ordered() -> bool {
    let mut at = 0;
    while at < HISTORY.len() {
        if find(HISTORY[at].layout) != at {
            return false;
        }
        let mut parent = 0;
        while parent < HISTORY[at].after.len() {
            if find(HISTORY[at].after[parent]) >= at {
                return false;
            }
            parent += 1;
        }
        at += 1;
    }
    true
}

/// The first entry for `layout`, or the table's length.
const fn find(layout: u32) -> usize {
    let mut at = 0;
    while at < HISTORY.len() && HISTORY[at].layout != layout {
        at += 1;
    }
    at
}

/// Whether each entry is the one at `at` or one it descends from.
fn lineage(at: usize) -> [bool; HISTORY.len()] {
    let mut own = [false; HISTORY.len()];
    own[at] = true;
    for later in (0..=at).rev() {
        if own[later] {
            for &parent in HISTORY[later].after {
                own[find(parent)] = true;
            }
        }
    }
    own
}

impl Change {
    /// The fields this adds to a struct, one at a time.
    fn fields(&'static self) -> impl Iterator<Item = (&'static str, &'static [&'static str])> {
        let (owner, fields): (_, &[_]) = match self {
            Fields(owner, fields) => (*owner, *fields),
            Filled(owner, field, _) => (*owner, std::slice::from_ref(field)),
            _ => ("", &[]),
        };
        fields.chunks(1).map(move |field| (owner, field))
    }
}

/// What a save of the writer at `at` lacks: everything added by a writer that
/// is not in its lineage, and whatever its own lineage left out.
fn derive(at: usize) -> PreviousLayout {
    let own = lineage(at);
    let changes = |held: bool| {
        HISTORY
            .iter()
            .zip(own)
            .filter(move |&(_, own)| own == held)
            .flat_map(|(writer, _)| writer.adds)
    };
    // Two branches may have added the same thing.
    let held: Vec<_> = changes(true).flat_map(Change::fields).collect();
    let mut absent_fields: Vec<_> = changes(false)
        .flat_map(Change::fields)
        .filter(|field| !held.contains(field))
        .collect();
    let mut absent_fills = Vec::new();
    let mut absent_variants = Vec::new();
    let mut widened_fields = Vec::new();
    let mut removed_fields: &[_] = &[];
    for change in changes(false) {
        match *change {
            Filled(owner, field, _) if held.contains(&(owner, std::slice::from_ref(&field))) => {}
            Filled(owner, field, bytes) => absent_fills.push((owner, field, bytes)),
            Variant(owner, variant) => absent_variants.push((owner, variant)),
            Widened(owner, field) => widened_fields.push((owner, field)),
            Change::ManagerStores => removed_fields = ENTITY_MANAGER_CACHES,
            Fields(..) | Value(_) | LeavesOut(..) => {}
        }
    }
    for change in changes(true) {
        match *change {
            LeavesOut(owner, fields) => absent_fields.push((owner, fields)),
            Variant(owner, variant) => absent_variants.retain(|&held| held != (owner, variant)),
            _ => {}
        }
    }
    // Both branches appended orders after the dropship orders. Keep main's
    // numbers. A writer with a deck order but no takeover commands wrote
    // that order two slots earlier.
    let shifted_variants: &[_] = if absent_variants.contains(&("Command", "HandOver"))
        && !absent_variants.contains(&("Command", "MoveToDeck"))
    {
        &[("Command", "MoveToDeck", 2)]
    } else {
        &[]
    };
    widened_fields.sort_unstable();
    widened_fields.dedup();
    PreviousLayout {
        absent_fields: absent_fields.leak(),
        common_absent_fields: &[],
        always_absent_fields: &[],
        absent_fills: absent_fills.leak(),
        removed_fields,
        widened_fields: widened_fields.leak(),
        absent_variants: absent_variants.leak(),
        shifted_variants,
    }
}

/// What a save with layout `source` lacks: `None` for the layout this build
/// writes and for one the history does not know. Each layout is worked out
/// once, when a save first asks for it.
pub(in crate::sim::snapshot) fn lacking(source: u32) -> Option<PreviousLayout> {
    static DERIVED: [OnceLock<PreviousLayout>; HISTORY.len()] =
        [const { OnceLock::new() }; HISTORY.len()];
    let at = find(source);
    (source != CURRENT)
        .then(|| DERIVED.get(at))
        .flatten()
        .map(|derived| *derived.get_or_init(|| derive(at)))
}

/// Every layout in the history, oldest first.
#[cfg(test)]
pub(in crate::sim::snapshot) fn layouts() -> impl Iterator<Item = u32> {
    HISTORY.iter().map(|writer| writer.layout)
}

/// The layouts that no later one follows: the last entry's alone, or the last of
/// each branch while their merge has no entry. The column writers' branch ended
/// unmerged and does not count.
#[cfg(all(test, tests_sim_snapshot))]
pub(super) fn ends() -> Vec<u32> {
    use crate::sim::snapshot::early_columns::LAYOUTS;

    let merged = || {
        HISTORY
            .iter()
            .filter(|writer| !LAYOUTS.contains(&writer.layout))
    };
    merged()
        .map(|writer| writer.layout)
        .filter(|layout| !merged().any(|later| later.after.contains(layout)))
        .collect()
}

/// Whether a save with layout `source` can hold `value`.
pub(super) fn can_hold(source: u32, value: NewValue) -> bool {
    let at = find(source);
    at < HISTORY.len()
        && HISTORY
            .iter()
            .zip(lineage(at))
            .filter(|&(_, own)| own)
            .flat_map(|(writer, _)| writer.adds)
            .any(|change| matches!(change, Value(held) if *held == value))
}

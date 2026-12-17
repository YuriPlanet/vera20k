//! Explicit conversions between audited player-save layouts.

// Until the next commit switches conversion over, only the test that proves the
// table equal to the hand-written lists uses it.
#![cfg_attr(not(all(test, tests_sim_snapshot)), allow(dead_code))]

use std::sync::OnceLock;

use super::{
    GameSnapshot, GameSnapshotHeader, GameSnapshotPreamble, SNAPSHOT_ENVELOPE_VERSION,
    SNAPSHOT_PRODUCT_MAGIC, SnapshotError, save_codec, snapshot_layout,
};
use crate::sim::snapshot_restore::ManagerStores;

const MIGRATION_ENVELOPE_VERSION: u32 = 2;
// The stock desktop v0.3.8 and v0.3.9 writers share this layout.
const V0_3_8_AND_0_3_9: u32 = 0xFD30_A463;
const V0_4_0: u32 = 0x9BB2_0D64;
// The next desktop writer stores an AlphaShape's Anim expiry listener.
const ALPHA_SHAPE_LISTENER: u32 = 0xFD54_FFFF;
// d00f8183c added the Ares alternate-theater flag to each retained object image.
const ALTERNATE_THEATER_ART: u32 = 0xCB54_5137;
// 08e1424eb (#5002) stores a high bridge's fixed deck level, and 26b2f9464
// Fly's Ares EMP spin. Older worlds hold neither: no fixed deck, so a converted
// bridge keeps its saved per-cell height until it is stamped again, and no
// spin, whose rate is read only while spinning.
const BRIDGE_DECK_AND_FLY_SPIN: u32 = 0xCADF_6067;
// The next writer stores a map House's Ares `Degrades=` (HouseExt, read at
// hook 0x0050114D). Older worlds hold none: their Houses convert with it
// unset and keep their country's answer, as they played when saved.
const HOUSE_DEGRADES: u32 = 0xD6C7_5D57;
// The Firestorm ice chain (docs/en/ts-ice.md) stores its Scenario growth timer,
// its solidify list and each unit's ice-sinking flag. Older worlds ran no
// ice: no timer, no cracks and no unit sinking through ice.
const TS_ICE: u32 = 0xAFC7_F643;
// The next writer stores terrain deformation's pending second dent step.
// Older worlds have none pending.
const TERRAIN_DENT: u32 = 0x82C3_2EA4;
// Each object stores the Tiberian Sun limpets on it (`sim::limpet`) in its
// seldom part, and its foot speed a byte saying so. Older worlds hold none:
// only a `LimpetFactor=` warhead, which no older writer read, attaches one.
const TS_LIMPETS: u32 = 0xF612_7DC1;
// Tiberian Sun's BounceSound and ExpireSound: each saved AnimType's
// references gain both names. Older worlds had neither, which reads as None
// and plays nothing (docs/en/ts-anim-sounds.md).
const TS_ANIM_SOUNDS: u32 = 0x9441_E8D8;
// Older writers stored neither Kratos inputs nor its infantry firing offsets.
const KRATOS_FLH: u32 = 0x9F1B_D701;
// Tiberian Sun webs (docs/en/ts-webs.md) store the frame an infantryman's web
// runs out with a byte saying he was webbed, a warhead's web keys and an
// infantry type's Struggle record. Older worlds hold none: no man was
// webbed, end frame 0 has passed, no warhead webs and no type has Struggle
// frames.
const TS_WEBS: u32 = 0xF215_BF3A;
// The Wasm extension modules (RFC 0001), as their branch's writer `a33fcac81`
// stored them: the world stores its modules, their modifiers, variables and
// claims, and the trigger runtime the triggers they made. Older worlds ran no
// module: both convert empty.
const WASM_MODULES: u32 = 0xE18E_A373;
// The Wasm modules' control points (RFC 0001 0.0.22, 0.0.23): projectile
// paths and data words (`Launch`, `ProjectileFrame`), running pushes
// (`Push`), the `ImmunityFlags` and `ROTMultiplier` stats appended to `Stat`
// and the native body rates the ROT modifier keeps, without the image swap.
// Older worlds hold no path, no push and no modifier of the new stats.
const CONTROL_POINTS: u32 = 0x919A_B3CD;
// Beside them, main's writer from #5205 stores each object image's Phobos
// ArtImageSwap name (`ObjectImageState::image_swap`). Older worlds swapped no
// image, as they played when saved.
const ART_IMAGE_SWAP: u32 = 0x8C73_B1B3;
// Main's writer once the modules joined it, with both the modules and the
// image swap, without the control points.
const MODULES_AND_IMAGE_SWAP: u32 = 0xB65C_0664;
// NPatch's branch writer `2e67ebaa8` stored each processed rules layer's NPatch
// key reads, which decide `RuleSet::npatch` (`rules::npatch_switch`), beside
// the webs, without the modules or the image swap. Older worlds ran no NPatch
// switch: their rules keep every NPatch key dormant, as they played when saved.
const NPATCH_INPUTS: u32 = 0xE527_9FB2;
// Main's writer stores the modules, the image swap and the NPatch key reads,
// without the control points.
const MODULES_SWAP_AND_NPATCH: u32 = 0xBA51_A42C;
// The control points' writer stores the control points, the image swap and
// the NPatch key reads, without the client modules' messages.
const CONTROL_POINTS_SWAP_AND_NPATCH: u32 = 0xC66C_E753;
// The client modules writer adds their state (RFC 0001 section 10):
// the client messages waiting for `on_message` with their rate windows, and
// the room's `AutomationAllowed`. Older worlds hold no message and did not
// allow automation.
const CLIENT_MESSAGES: u32 = 0x9909_B4E7;
// Successive module writers retained animations (#5297), door positions
// (#5298), then image overrides (#5304). Each new collection starts empty.
const HELD_ANIMS: u32 = 0xED16_B100;
const HELD_DOORS: u32 = 0x9593_BB1E;
const HELD_IMAGES: u32 = 0xAA20_1352;
// #4576 added four economy fields after the former controller flag.
// Earlier saves gain their neutral encoding. The loader discards both
// fields; see snapshot::retired_driver.
const DRIVER_POLICY: u32 = 0xD5A9_6CCA;
// This writer saves Techno+270 independently of its erase head and locomotor.
const SHARED_WARP_OUT: u32 = 0xC0BB_86C8;
// NPatch's branch writer stores the NPatch key reads, the player's launch
// setting, the modules and the image swap, without main's later fields.
const NPATCH_SETTING: u32 = 0xA4F1_2FAC;
// The merged writer stores main's shared warp-out flag beside the NPatch
// launch setting and every field above. v0.4.3 shipped it.
const NPATCH_SETTING_AND_SHARED_WARP_OUT: u32 = 0xC347_5E7D;
// After v0.4.3, RFC 0001 0.3.0 (#5410) stores what modules set on each
// house's production (`ActionHeld::houses`), the rules they changed during the
// match (`ProductionState::live_rules`) and the types their
// `ProductionAllowed` answers let past the gates
// (`ModuleTriggers::production_grants`). Older worlds ran no module that set
// any of them: all three convert empty. #4890 stores the cell each unit's
// `SensorsSight=` circle sits at (`FogState::unit_sensor_centers`); a
// converted unit has none recorded, so the game finds its circle at the last
// Unlimbo/PerCell cell (+55C), where gamemd's adds leave it.
const HOUSE_PRODUCTION_AND_SENSOR_CENTERS: u32 = 0x990D_EC1E;
// The next writer stores VERA's No Harvester Auto-Attack room option
// (`GameOptions::no_harvester_auto_attack`). Older worlds had no such option:
// they convert with it off, as they played when saved.
const NO_HARVESTER_AUTO_ATTACK: u32 = 0xD9EF_86C1;
// The sparse building-facts writer nests the six structure-only TypeFacts
// fields at the same positional bytes as the inline writers above, so its
// saves convert with no field edits.
const SPARSE_BUILDING_FACTS: u32 = 0xE033_4F41;
// The map owner's writer nests the world's MapClass fields, the zone grid
// through the smudges (`WorldMap`), at the same positional bytes, so every
// older writer's saves convert with no field edits.
const WORLD_MAP: u32 = 0xB3B9_9F82;
// The next writer stores VERA's extra concurrent Lightning Storms
// (`LightningStorm::more`, docs/en/lightning-storm-concurrency.md). Older worlds
// ran one storm: they convert with none extra, as they played when saved.
const STORM_INSTANCES: u32 = 0xD745_1610;
// NPatch #2972 stores each building's stamped sensor/disguise deposit in the
// fog's sensor bookkeeping. Older worlds hold none: their arrays stamped
// nothing at a built opening, exactly the state those worlds saved.
const NPATCH_SENSOR_DEPOSIT: u32 = 0xC2DC_4080;
// VERA AI stores the AI each House plays (docs/en/vera-ai.md). Older worlds hold
// none: every House converts to Original AI, the AI those matches played.
const VERA_AI_PROFILE: u32 = 0xE1C5_4EBA;
// The bunker air-target writer appended WeaponSlot::BunkerAir. Its house
// still uses the earlier VERA team AI and has no commander fields.
const BUNKER_AIR: u32 = 0xC85F_82C5;
// Brutal VERA AI's commander stores its plan in each House
// (`HouseState::vera_commander`), beside sim-bench's test handicap
// (`HouseState::bench_handicap`). Older worlds hold neither: every House
// retains its team AI and has no benchmark handicap.
const VERA_AI_COMMANDER: u32 = 0xCB17_F74B;
// The MCV sound writer before the commander joined it stored BuildingDrop
// and the BunkerAir selector. Its Houses still used the team AI.
const RA2_BUILDING_DROP: u32 = 0xDD5A_65C7;
// The combined writer retains the RA2 Voc ID alongside the commander.
// A converted save recovers a missing ID from its saved AudioVisual layers.
const COMMANDER_AND_BUILDING_DROP: u32 = 0xBB2B_A4EA;
// The extension-switch writer stores the Phobos pass reads and launch setting
// (`ProcessedRulesLayers::phobos_inputs`) beside the fields above. Older worlds
// read no Phobos key and played under the setting Auto.
const PHOBOS_INPUTS: u32 = 0xC6F9_1C13;
// The next writer stores NPatch's side-indexed gate lists, `OverlayWalls=` and
// `PlayableCountries=` in the rules registry, and the extra-Side reader flag.
// Older worlds hold none: no side-indexed gate, the stock wall overlays, the
// stock Random bound and no Ares SideExt read under NPatch.
const NPATCH_SIDE_FEATURES: u32 = 0xE1B2_6E8B;
// The first player-queue writer predates the NPatch side fields. It already
// stored the commander-order bit alongside the local completion flag.
const COMMANDER_FACTORY_ORDERS: u32 = 0xCBE3_C4AD;
const COMMANDER_ORDERS_AND_NPATCH_SIDES: u32 = 0x9528_E5DF;
// RA2 Mode keeps each BuildingType's base defense values, derived from its
// weapons after every Rules pass, with the processed type
// (`ProcessedType::ra2_base_defense`, docs/en/ra2-mode.md). Older worlds hold
// none: every type converts with zeros, the values those matches read.
const RA2_BASE_DEFENSE: u32 = 0xB7E1_5F39;
// The next writer stores the six manager tables in the snapshot envelope
// instead of the entity caches, on top of the NPatch side features.
const NPATCH_MANAGER_STORES: u32 = 0xA98C_3390;
// The derelict branch used the same manager caches as the commander writer.
const DERELICT_POWER_LATCH: u32 = 0xDF56_0DF7;
const DERELICT_MANAGER_STORES: u32 = 0xE4D8_B70C;
// The combined writer stores RA2 Mode's derived base defense values alongside
// the derelict power latch and the envelope manager tables.
const RA2_BASE_DEFENSE_AND_MANAGER_STORES: u32 = 0xAF52_7369;
// The Phobos airstrike-target writer stores the single manager that owns a
// target's `TechnoExt::AirstrikeTargetingMe` marker. Older worlds kept no such
// pointer: their airstrike markers were the Structure-only Techno+294 link,
// and a converted non-building target has no marker to colour.
const PHOBOS_AIRSTRIKE_MARKER: u32 = 0xFA6F_5E61;
// The Phobos AlternateFLH writer stores the sixth AlternateFLH5 port, UnitType
// multi-turret counts/offsets and BurstPerTurret, and the AlternateFLH.OnTurret
// and AlternateFLH.ApplyVehicle ART gates in `WeaponOffsets` (PR #5731). Older
// worlds hold none of these fields: they convert with zero/None/empty defaults,
// matching how those matches played when saved.
const PHOBOS_ALTERNATE_FLH: u32 = 0x9F61_3D16;
// The custom-radiation writer keys active sites by identity and records each
// Phobos cell contribution per site. Retail's center-keyed `sites` and
// `creation_order` keep their positions in the wire form, so an older save
// restores its stock sites and gains identities on conversion. The identity
// maps, per-site cells and `RadSite.id` are absent before this writer, and so
// are the Phobos fallback Houses it compiled into every projectile.
const RADIATION_SITE_IDS: u32 = 0x914E_4CE9;
// The next writer stores Phobos's per-object shield and placement history, its
// AutoDeath timer and flag, its PassengerDeletion timer and the owner-change
// revert latch. It also keeps the House limbo counters, the DigitalDisplay
// shape history, each anim's invoker and the scenario's AutoDeath object ids.
// Older worlds ran none of these: no shield, placement history, timer, pending
// death or deletion, no latched revert, no invoker and no registrations.
const AUTO_DEATH_AND_PASSENGER_DELETION: u32 = 0x84A0_D500;
// The team-target and move writer stores Phobos' house-wide force and its move
// tuning on top of #5835's AutoDeath state. Older worlds hold neither: both
// decode as None/false and None/0, which leaves the team-level
// `OnlyTargetHouseEnemy=` and the rules' `[General] CloseEnough=` in charge.
const PHOBOS_MOVE_TEAM_STATE: u32 = 0xE22F_31C7;
// The next writer stores VERA's Upgrade Crate Limit match option
// (`GameOptions::upgrade_crate_limit`) and how often each object took each
// upgrade crate under it (`CrateMultipliers::levels`). Older worlds had
// neither: they convert with the option off, gamemd's own, and no counts.
const UPGRADE_CRATE_LIMIT: u32 = 0xECEB_F24E;
// The next writer stores VERA's Extra Upgrade Crates match option
// (`GameOptions::extra_upgrade_crates`) and how often each object took the
// Range, Rate of Fire, HP and Healing crates (`CrateMultipliers::extra_levels`).
// Older worlds had neither: they convert with the option off and no counts.
const EXTRA_UPGRADE_CRATES: u32 = 0xCC5E_136F;

// AttachEffect instances and their derived stat cache joined `Seldom`; saves
// written before this writer have neither field and convert with an empty list
// and identity multipliers.
const PHOBOS_ATTACH_EFFECT: u32 = 0xE3A9_F9AE;

// The combined writer stores AttachEffect instances beside Extra Upgrade Crates.
const PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES: u32 = 0xB868_EF26;

// The next writer stores the Phobos superweapon sidebar's collapsed state in
// the retained local sidebar envelope (`SavedSidebarOrder`). Older worlds hold
// no such field: they convert with the column expanded, as Phobos opens it.
const PHOBOS_SIDEBAR_COLLAPSE: u32 = 0xE0D6_64DC;

// Bot seats (RFC 0001 6j): each claimed house records the bot seat that plays
// it and that bot's bits (`HouseClaim::bot_seat`, `by_bot`), each module its
// bot file name (`SavedSlot::name`), and `ModuleSource` gains `Bot`, appended
// so the older tags keep their places. Older worlds seated no bot: every
// house converts with none and every module with no name.
const BOT_SEATS: u32 = 0xDFF2_CD6E;

// Phobos shields keep each object's recovery modifier windows, the idle
// animation and its chosen name, so a save mid-recovery resumes with the same
// shield timers. Older worlds held only the timer envelope; they convert with
// no modifier window, no live idle animation and no chosen name.
const PHOBOS_SHIELDS: u32 = 0xDCC4_2271;

// The retained TerrainType read state now stores the Phobos ore-spawner
// extension in every build, where earlier writers compiled it out. It is the
// last field of `TerrainTypeReadState`, so every earlier layout lacks it.
const PHOBOS_ORE_SPAWNERS: u32 = 0xCD11_912E;
// The Phobos PipScale writer stores each House's four weed-storage slots in
// `Economy::weed_storage`. Every earlier world has no weed store, so it
// converts with four zero bales, which is how a Weeder house started.
const PHOBOS_PIP_SCALE: u32 = 0xB79B_9874;
const WEED_STORAGE: (&str, &[&str]) = ("Economy", &["weed_storage"]);
const EMPTY_WEED_STORAGE: &[u8] = &[0; 32];
const TERRAIN_READ_SPAWNER: (&str, &[&str]) = ("TerrainTypeReadState", &["spawns_tiberium_ext"]);
// This writer stores Phobos insignia in every build and also includes the
// PipScale writer's weed store. `ProcessedType.phobos_insignia` is all-zero in
// its constructor, so the historical decoder's absent-field bytes already read
// as the value an older world needs.
const PHOBOS_INSIGNIA: u32 = 0xF14A_5A5B;
const PROCESSED_TYPE_INSIGNIA: (&str, &[&str]) = ("ProcessedType", &["phobos_insignia"]);
/// This writer also stores `JumpjetFlightParams.crash_rot`; a crash rotation
/// of `-1` keeps the stock `0x2D00` spin.
const PHOBOS_JUMPJET_CLIMB: u32 = 0xF7DB_4561;
const CRASH_ROT: (&str, &[&str]) = ("JumpjetFlightParams", &["crash_rot"]);
const NEG_ONE_I32: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF];
/// `PhobosSpawnsTiberium::ctor()` as the codec writes it: type 0, range 1,
/// growth stage `{3}`, one cell per animation and no particle. An old stock
/// save restored with the launch setting On must get these Phobos defaults,
/// not all zeros.
const PHOBOS_SPAWNER_CTOR: &[u8] = &[
    0, 0, 0, 0, // tiberium_type
    1, 0, 0, 0, // range
    3, 0, 0, 0, 0, 0, 0, 0, 1, // growth_stage: low 3, high 0, values 1
    1, 0, 0, 0, 0, 0, 0, 0, 1, // cells_per_anim: low 1, high 0, values 1
    0, // particle: None
];
// VERA's experimental per-factory production queues keep the orders waiting
// for a factory (`ProductionState::demand`); `FactoryHolder` gains
// `PlayerBuilding` and `Command` the three per-factory orders, appended so
// the older tags keep their places. Every earlier world played without the
// switch, so it converts with no waiting order.
const PER_FACTORY_QUEUES: u32 = 0xD0D3_C2A0;
const PER_FACTORY_DEMAND: (&str, &[&str]) = ("ProductionState", &["demand"]);
// Phobos' custom falling damage keeps `TechnoExt::OnParachuted` beside the
// fall state (`ObjectFallState::on_parachuted`): an in-air type change raises
// it and the landing reads and clears it. No earlier world could raise it, so
// every older object converts with it clear.
const PHOBOS_FALLING_DAMAGE: u32 = 0xF101_8E42;
const ON_PARACHUTED: (&str, &[&str]) = ("ObjectFallState", &["on_parachuted"]);
// Phobos' custom harvester gather animations keep a VehicleType's three
// `OreGathering.*` lists in the processed rules (`ProcessedType::ore_gathering`)
// in every build. No earlier writer compiled the field in, so every older
// world's processed rules convert with the lists empty, which is the stock
// gather animation it played. Empty lists are zero bytes and need no fill.
const PHOBOS_ORE_GATHERING: u32 = 0x9991_E97E;
const PROCESSED_TYPE_ORE_GATHERING: (&str, &[&str]) = ("ProcessedType", &["ore_gathering"]);
// Each type's weapon offsets keep Phobos' own `AlternateFLHs`
// (`WeaponOffsets::phobos_alternate_flhs`), which every rules pass that reads
// the type appends to. No earlier writer kept them, so every older world's
// processed rules convert with the list empty, and a Phobos game then answers
// its ports as that writer did: the stock five, then `AlternateFLH5`. An
// empty list is zero bytes and needs no fill.
const PHOBOS_ALTERNATE_FLH_PORTS: u32 = 0xCFD7_1875;
const WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS: (&str, &[&str]) =
    ("WeaponOffsets", &["phobos_alternate_flhs"]);
// Phobos' crate improvements keep five `[CrateRules]` values on `CrateRules`:
// whether `FreeMCV` was written, `CrateOnlyOnLand`, `UnitCrateVehicleCap`,
// `HealBaseNoScatter` and `FreeMCV.CreditsThreshold`. No earlier writer stored
// them, so older worlds convert with the Phobos constructor values: absent, off,
// 50, absent (true under Phobos) and 1500.
const PHOBOS_HEAL_BASE_NO_SCATTER: u32 = 0xE73C_0D54;
/// The crate-improvements writer stored the four earlier `[CrateRules]` values
/// but not `HealBaseNoScatter`.
const PHOBOS_CRATE_IMPROVEMENTS: u32 = 0xA0BB_A6FD;
/// Both branches' writers: Phobos' `AlternateFLHs` and the five crate values.
/// This writer is newer than either branch's own layout, so a save from either
/// branch converts by filling only the field that branch lacked.
const PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE: u32 = 0x84E5_8A65;
// The Phobos airburst/splits port stores the projectile type's `Gravity=` and
// the firer's captured FirepowerMult in every build. Earlier stock writers
// compiled both fields out, so their worlds convert with no type gravity (the
// live Rules value) and an unscaled payload (1.0).
const PROJECTILE_PHOBOS_FIELDS: u32 = 0xFD8B_B179;
const PROJECTILE_GRAVITY: (&str, &[&str]) = ("ProjectileCollisionPolicy", &["gravity"]);
const PROJECTILE_FIREPOWER_MULTIPLIER: (&str, &[&str]) =
    ("ProjectilePayload", &["firepower_multiplier"]);
/// `NativeF64Bits::ONE` as the codec writes it.
const ONE_F64: &[u8] = &[0, 0, 0, 0, 0, 0, 0xF0, 0x3F];
/// The writer that also stores `[AudioVisual] MissingCameo=`. Every earlier
/// writer left the field out, so their saves restore the stock `XXICON.SHP`
/// through `MISSING_CAMEO_DEFAULT` rather than a zero-length string.
const PHOBOS_MISSING_CAMEO: u32 = 0xF238_D1CA;
const MISSING_CAMEO_FIELD: (&str, &[&str]) = ("NativeRulesRegistryState", &["rules_missing_cameo"]);
/// The veinhole/weeds writer adds the monster runtime, the cell/centre indexes
/// and the vein-animation flags. Every earlier world has no veinhole monster,
/// so those fields convert absent: `None`, empty maps/sets and a clear
/// `IsVeins` bit. The current value is filled from the writer after the merge.
const PHOBOS_VEINHOLE_WEEDS: u32 = 0xEF6A_D7E4;
/// The considered-as writer adds the team definitions' recruit map. Every
/// earlier world has no map, so it converts with no considered types, exactly
/// as those matches recruited.
pub(super) const PHOBOS_TEAM_CONSIDERED_AS: u32 = 0xE803_4946;
const TEAM_CONSIDERED_AS: (&str, &[&str]) = ("TeamScriptVm", &["member_considered_as"]);
/// The timer-blink-colour writer stores Phobos'
/// `[AudioVisual] TimerBlinkColorScheme=` in every build. Earlier writers
/// compiled the field out, so their saves restore the constructor value 5,
/// the third `[Colors]` entry the stock game blinks in.
const PHOBOS_TIMER_BLINK_COLOR: u32 = 0xC63F_75CC;
const TIMER_BLINK_COLOR_FIELD: (&str, &[&str]) = (
    "NativeRulesRegistryState",
    &["rules_timer_blink_color_scheme"],
);
/// The `KeepTargetOnMove` writer adds the Unit latch to every `GameEntity`.
/// Earlier worlds never kept a target across a Move order, so their absent
/// zero read is the constructor false.
const PHOBOS_KEEP_TARGET_ON_MOVE: u32 = 0xEE93_CC71;
const KEEP_TARGET_ON_MOVE_FIELD: (&str, &[&str]) = ("GameEntity", &["keep_target_on_move"]);
/// The Phobos constructor value for `TimerBlinkColorScheme`: scheme 5.
const TIMER_BLINK_COLOR_FIVE: &[u8] = &[5, 0, 0, 0];
/// The prone-speed writer stores Phobos' `ProneSpeed.Crawls`/`NoCrawls`,
/// `[InfantryType] ProneSpeed` and the ART image key
/// `SecondaryFireSequenceLandOnly` in every build. The rules keys are read
/// from the saved INI text, but earlier writers compiled the ART answer out,
/// so their infantry convert with none and take `[General]`, as those matches
/// played.
const PHOBOS_PRONE_SPEED_AND_LAND_ONLY: u32 = 0xEF9A_0D92;
/// The writer after Phobos' `DestroyAnim.Random=` was added to processed
/// techno references. Old saves leave that optional field as `None`.
const PHOBOS_DESTROY_ANIM: u32 = 0xA024_1FB6;
const DESTROY_ANIM_RANDOM_FIELD: (&str, &[&str]) =
    ("TechnoTypeReferences", &["destroy_anim_random"]);
const INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY: (&str, &[&str]) =
    ("InfantryArt", &["secondary_fire_sequence_land_only"]);
// The merged writer stores main's destroy-anim reference, prone-speed fields
// and keep-target latch together with this branch's deployment keys; its test
// build's overlay fields give the layout the frozen save check names.
const PHOBOS_PRONE_SPEED_AND_KEEP_TARGET: u32 = 0xA77B_E06C;
/// The deploy-direction writer adds the eight Phobos `[VehicleType]`
/// deployment keys on `TechnoTypeReferences` to the keep-target layout. Every
/// earlier writer stored none, so their saves convert with the constructor
/// values below.
const PHOBOS_DEPLOY_DIRECTION: u32 = 0x834E_7BFD;
// Group arrival and approach orders survive a save between ticks.
// Earlier path batches have neither kind of order.
pub(super) const ASTAR_CORRIDOR: u32 = 0xCC11_C32D;
// Older orders retain their arrivals and approach files with no pacing.
pub(super) const MOVE_TOGETHER: u32 = 0xBDCF_5E7F;
// Only explicitly selected VERA AI seats use the new profile. Older
// commanders resume on their original plan with no adaptive strategy.
const ADAPTIVE_COMMANDER: u32 = 0xA4AA_8C96;
// VERA's AI base-building tail joined `HouseAiProduction`; every earlier
// writer stored no tail, so a converted save starts with an empty queue and
// the planner refills it on the next tick.
const AI_BUILDING_QUEUE: u32 = 0x9B31_5227;
pub(super) const AI_BUILDING_QUEUE_FIELDS: (&str, &[&str]) = (
    "HouseAiProduction",
    &["queued_buildings", "queued_buildings_len"],
);
// The grinder extras writer stores the Phobos grinder weapon's ROF stamp and
// refund accumulator on every building. Every earlier writer lacks the field,
// so a converted building starts with both at zero.
const PHOBOS_GRINDING_EXTRAS: u32 = 0xDB84_1A32;
// The terrain-animation writer stores Phobos' TerrainType extension in the
// retained read state and each live animation's explicit length and damaged-frame
// flag. Every earlier writer lacks both: a converted type keeps the constructor
// (no custom destroy animation/sound, no explicit length, no damaged frames),
// and a converted animation keeps the image-derived defaults.
const PHOBOS_TERRAIN_ANIMATION: u32 = 0xC3DE_F3C1;
/// The chrono-teleport writer stores each object's Phobos `LastWarpInDelay`
/// warp-in freeze countdown (`FootExt::LastWarpInDelay`, `Seldom`). Every
/// earlier writer lacked the field, so a converted object resumes unfrozen, the
/// state those matches played for a warp that had already landed.
const PHOBOS_CHRONO_TELEPORT: u32 = 0xCC17_05D7;
pub(super) const WARP_IN_EXTRA_DELAY_FIELD: (&str, &[&str]) = ("Seldom", &["warp_in_extra_delay"]);
const TERRAIN_EXTENSION_FIELDS: (&str, &[&str]) = ("TerrainTypeReadState", &["phobos_terrain_ext"]);
const TERRAIN_ANIMATION_STATE_FIELDS: (&str, &[&str]) = (
    "TerrainAnimationState",
    &["animation_length", "has_damaged_frames"],
);
pub(super) const GRINDING_WEAPON_FIELD: (&str, &[&str]) = ("BuildingPart", &["grinding_weapon"]);
/// `GrindingWeaponState::default()` as the codec writes it: i64 0, i32 0.
const GRINDING_WEAPON_ZERO: &[u8] = &[0; 12];
const ARMY_STRATEGY: (&str, &[&str]) = ("ArmyState", &["strategy"]);
const ADAPTIVE_PROFILE: (&str, &str) = ("AiProfile", "Adaptive");
// The sidebar and scoped factory orders each append one variant. All
// prior tags retain their original payloads and wire values.
const CLASSIFIED_CAMEOS: u32 = 0xDAF7_AA05;
const CAMEO_CLASS: (&str, &str) = ("SavedCameoId", "ClassifiedObject");
const SCOPED_CAMEO: (&str, &str) = ("Command", "CameoAtFactory");
// A Wasm module's Planning Mode house orders append four variants to the
// order queue's command. All prior tags keep their payloads and wire values.
const PLAN_ORDERS: u32 = 0xDFF4_DA15;
const PLAN_WAYPOINT: (&str, &str) = ("OrderCommand", "PlanWaypoint");
const PLAN_CONNECT_CELL: (&str, &str) = ("OrderCommand", "PlanConnectCell");
const PLAN_CONNECT_OBJECT: (&str, &str) = ("OrderCommand", "PlanConnectObject");
const PLAN_COMMIT: (&str, &str) = ("OrderCommand", "PlanCommit");
const BEFORE_PLAN_ORDERS: &[(&str, &str)] = &[
    PLAN_WAYPOINT,
    PLAN_CONNECT_CELL,
    PLAN_CONNECT_OBJECT,
    PLAN_COMMIT,
];
// The terrain-objects writer stores the rest of Phobos' TerrainType extension:
// `IsPassable`, `CanBeBuiltOn`, `HasCrumblingFrames` and `CrumblingSound` on
// the processed type and its retained read state, plus each live object's
// collapse timer and passability flag. Every earlier writer lacks them, and
// zero bytes already read as the constructor answer: no key, not crumbling, no
// sound, a blocking cell and no collapse in progress.
const PHOBOS_TERRAIN_OBJECTS: u32 = 0xA82C_EA1A;
const TERRAIN_OBJECT_TYPE_KEYS: (&str, &[&str]) = (
    "TerrainObjectType",
    &[
        "is_passable",
        "can_be_built_on",
        "has_crumbling_frames",
        "crumbling_sound",
    ],
);
const TERRAIN_READ_KEYS: (&str, &[&str]) = (
    "TerrainTypeReadState",
    &["is_passable", "can_be_built_on", "has_crumbling_frames"],
);
const TERRAIN_OBJECT_CRUMBLING: (&str, &[&str]) =
    ("TerrainObjectState", &["crumbling", "passable"]);
/// The factory-restriction writer stores `ExcludeFromMultipleFactoryBonus=` on
/// each structure's tracking facts, the per-slot `Num*_NonMFB` counters that
/// the MultipleFactory bonus subtracts, and the `FactoryPlant` restriction each
/// base reservation keeps. Every earlier writer lacked all four fields, so a
/// converted house excludes no building from the MultipleFactory bonus, reserves
/// no restricted plant, and its bonus matches the raw counters, as those matches
/// ran.
const PHOBOS_FACTORY_RESTRICTIONS: u32 = 0x954F_3458;
pub(super) const EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD: (&str, &[&str]) =
    ("TrackingFacts", &["exclude_from_multiple_factory_bonus"]);
pub(super) const NON_MFB_FACTORIES_FIELD: (&str, &[&str]) =
    ("HouseTracking", &["non_mfb_factories"]);
pub(super) const PLANT_RESTRICTIONS_FIELD: (&str, &[&str]) =
    ("RegisteredBuilding", &["plant_restrictions"]);
pub(super) const RESTRICTED_PLANTS_FIELD: (&str, &[&str]) =
    ("HouseBaseState", &["restricted_plants"]);
/// The overlay-id writer stores `[OverlayTypes]` ids above 254: a cell keeps
/// the byte every older writer stored as the id's low byte and adds a high
/// byte beside it. A stored byte is 0..=254 and never needs one, so every
/// earlier writer converts with a zero high byte and its walls, ore and crates
/// keep the id they were saved with.
const OVERLAY_IDS_ABOVE_A_BYTE: u32 = 0x8552_7908;
pub(super) const OVERLAY_HIGH_FIELD: (&str, &[&str]) = ("OverlayCell", &["overlay_id_high"]);
// The attach-routines writer stores engine-side micro routines attached by
// `AttachRoutine` (1043) in `ActionHeld::routines`. Every earlier writer
// lacked the map, and zero bytes decode as an empty `BTreeMap`.
const MODULE_ATTACH_ROUTINES: u32 = 0xA335_AD26;
pub(super) const HELD_ROUTINES: (&str, &[&str]) = ("ActionHeld", &["routines"]);

// The radar/palette writer stores Phobos' per-TerrainType `MinimapColor` on
// the processed type and its retained read state, plus each live object's copy
// of it. Every earlier writer lacks the three fields, and zero bytes already
// read as the constructor answer: no key, so the stock terrain-object color.
const PHOBOS_TERRAIN_RADAR_COLOR: u32 = 0x83E4_6828;
const TERRAIN_MINIMAP_COLOR_TYPE: (&str, &[&str]) = ("TerrainObjectType", &["minimap_color"]);
const TERRAIN_MINIMAP_COLOR_READ: (&str, &[&str]) = ("TerrainTypeReadState", &["minimap_color"]);
const TERRAIN_MINIMAP_COLOR_OBJECT: (&str, &[&str]) = ("TerrainObjectState", &["minimap_color"]);
const TERRAIN_MINIMAP_COLOR_CELL: (&str, &[&str]) =
    ("ResolvedTerrainCell", &["terrain_object_minimap_color"]);

// The VERA AI team-coordination writer stores each commander's alliance report
// and canonical leader plan in `CommanderState::team`. Every earlier writer
// lacked the field, and two zero bytes decode as `TeamCoordState::default()`
// (`report: None, plan: None`).
const VERA_TEAM_COMMAND: u32 = 0xE3FE_9F4A;
pub(super) const COMMANDER_TEAM_FIELD: (&str, &[&str]) = ("CommanderState", &["team"]);

// The Phobos drop-pod writer stores the frame each drop pod began carrying
// its Foot in `DropPodFlight::start_frame`, the value Phobos reads from the
// Foot's `ParalysisTimer.StartTime`. Every earlier writer lacked the field,
// and four zero bytes decode as frame 0 of the pod's flight.
const PHOBOS_DROP_POD: u32 = 0xA9AA_2420;
pub(super) const DROP_POD_START_FRAME_FIELD: (&str, &[&str]) = ("DropPodFlight", &["start_frame"]);
pub(super) const PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD: (&str, &[&str]) =
    ("ProcessedType", &["phobos_drop_pod"]);

// The Phobos weapon-firing writer stores the charge-turret countdown that
// overrides the rearm timer and the infantry latch that skips the target-change
// `Do_Action` after a `FireOnce.ResetSequence=no` shot. Every earlier writer
// lacked both: an unstarted timer keeps the stock rearm-countdown behavior,
// and a clear latch keeps every mission-target change.
const PHOBOS_WEAPON_FIRING: u32 = 0xE1DC_533C;
pub(super) const CHARGE_TURRET_TIMER_FIELD: (&str, &[&str]) =
    ("TurretSelection", &["charge_turret_timer"]);
pub(super) const SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD: (&str, &[&str]) = (
    "InfantryMissionLeaf",
    &["skip_target_change_reset_sequence"],
);

// The firing-animation writer stores each anim's Phobos `AnimExt` tracking
// (`firing_anim`: weapon, Fire_At weapon index, burst index, last facing and
// owner coordinate) on `AnimObject`. Every earlier writer lacked the field,
// and its zero tag reads as `None`, an anim with no firing-anim tracking.
const PHOBOS_FIRING_ANIM: u32 = 0xF102_E7F2;
pub(super) const ANIM_FIRING_ANIM_FIELD: (&str, &[&str]) = ("AnimObject", &["firing_anim"]);

// The warhead-animation writer stores Phobos'
// `TechnoExt::WHAnimRemainingCreationInterval` on each saved Techno and the
// per-warhead-type `WarheadTypeExt::RemainingAnimCreationInterval` map on the
// simulation. Every earlier writer lacked both; four zero bytes decode as the
// constructor count 0 and an empty map as every warhead's count 0.
const PHOBOS_WARHEAD_ANIM: u32 = 0xF090_57D6;
pub(super) const SELDOM_WARHEAD_ANIM_INTERVAL_FIELD: (&str, &[&str]) =
    ("Seldom", &["wh_anim_remaining_creation_interval"]);
pub(super) const WARHEAD_ANIM_RUNTIME_FIELD: (&str, &[&str]) =
    ("Simulation", &["warhead_anim_runtime"]);

// The Kratos anim-damage writer stores Kratos `AnimStatus` on every saved
// anim: the damage cooldown clock, whether its initial start happened, the
// creating Techno and whether that creator died. Every earlier writer lacked
// all four; an unstarted clock and false/None reads as a new anim's state.
const KRATOS_ANIM_DAMAGE: u32 = 0xF6CB_DF0F;
pub(super) const ANIM_KRATOS_DAMAGE_FIELDS: (&str, &[&str]) = (
    "AnimObject",
    &[
        "kratos_damage_timer",
        "kratos_damage_timer_started",
        "kratos_creator",
        "kratos_creator_dead",
    ],
);
/// The Phobos parasite writer stores each warhead type's retained
/// `Parasite.*` pass reads (`ProcessedType::warhead_parasite`,
/// docs/en/phobos-parasite-grapple.md). Every earlier writer lacks the field;
/// it converts with no type-level overrides and `CullingTarget=infantry`, the
/// constructor value those matches used.
const PHOBOS_PARASITE: u32 = 0xEABF_04B5;
pub(super) const PROCESSED_TYPE_WARHEAD_PARASITE: (&str, &[&str]) =
    ("ProcessedType", &["warhead_parasite"]);
/// Rules-registry scalars added with the same writer:
/// `[CombatDamage] Parasite.DisableParticleSystem` (default false) and
/// `[AudioVisual] Parasite.GrappleAnim` (outer `None`, stock SQDG). Older
/// saves convert their all-zero reads back to those constructor values.
pub(super) const NATIVE_RULES_PARASITE_FIELDS: (&str, &[&str]) = (
    "NativeRulesRegistryState",
    &[
        "rules_parasite_disable_particle_system",
        "rules_parasite_grapple_anim",
    ],
);
/// `WarheadParasiteReadState::default()` as the codec writes it: no particle
/// system override, no disable override, `AffectedTarget::INFANTRY` (0x08) and
/// no grapple-animation override.
pub(super) const PARASITE_DEFAULT_READ: &[u8] = &[0, 0, 8, 0];
/// The Phobos warhead Jumpjet overrides writer stores each warhead type's
/// retained `Jumpjet*` pass reads (`ProcessedType::warhead_jumpjet`,
/// docs/en/phobos-jumpjet-overrides.md). Every earlier writer lacks the field;
/// it converts with every override unset, inheriting the target type's
/// Jumpjet block.
const PHOBOS_JUMPJET_OVERRIDES: u32 = 0xEE1D_A9BB;
pub(super) const PROCESSED_TYPE_WARHEAD_JUMPJET: (&str, &[&str]) =
    ("ProcessedType", &["warhead_jumpjet"]);
/// `JumpjetOverride::default()` as the codec writes it: nine `None` fields.
pub(super) const JUMPJET_DEFAULT_READ: &[u8] = &[0; 9];

// The Kratos aircraft-attitude writer stores the per-aircraft automatic pitch
// state (`GameEntity::attachments.kratos_aircraft_attitude`). Every earlier
// writer lacked the field; the absent `Option` tag byte zero decodes as `None`.
const KRATOS_AIRCRAFT_ATTITUDE: u32 = 0xE752_322A;
pub(super) const KRATOS_AIRCRAFT_ATTITUDE_FIELD: (&str, &[&str]) =
    ("GameEntity", &["kratos_aircraft_attitude"]);

// The Phobos mind-control threat-delay writer stores the absolute frame
// through which a victim's original side ignores it as an automatic target
// (`MindControlLink::controlled_threat_frame`). Every earlier writer lacked the
// field; four zero bytes decode as no pending delay.
const PHOBOS_MIND_CONTROL_THREAT_DELAY: u32 = 0x9D4F_5675;
pub(super) const MIND_CONTROL_THREAT_FRAME_FIELD: (&str, &[&str]) =
    ("MindControlLink", &["controlled_threat_frame"]);

// The Phobos animation attach/weapon writer stores two per-instance Phobos
// `AnimExt` fields (`FirepowerMult` and the active `AttachedAnimPosition`).
// Every earlier writer lacks both; one converts with multiplier 1.0 and
// AttachedAnimPosition::Default (variant 0).
const PHOBOS_ANIM_WEAPON_ATTACH: u32 = 0xAD35_9A08;
pub(super) const ANIM_PHOBOS_ATTACH_FIELDS: (&str, &[&str]) = (
    "AnimObject",
    &["phobos_firepower_mult", "phobos_attached_position"],
);
/// `NativeF64Bits::ONE` as the codec writes it.
const ANIM_FIREPOWER_MULT_ONE: &[u8] = ONE_F64;
/// `AttachedAnimPosition::Default` as the codec writes a unit enum variant.
const ATTACHED_ANIM_POSITION_DEFAULT: &[u8] = &[0, 0, 0, 0];
// The Phobos crater ore destruction and detached anim report writer stores
// each anim type's `AnimTypeReferences::detached_report`
// (`ProcessedType::anim_references`, docs/en/phobos-anim-crater-sound.md).
// Every earlier writer lacks the field; one zero byte decodes as `None`.
const PHOBOS_ANIM_CRATER_DETACHED_REPORT: u32 = 0xE42D_2EFF;
pub(super) const ANIM_DETACHED_REPORT_FIELD: (&str, &[&str]) =
    ("AnimTypeReferences", &["detached_report"]);
// The combined writer stores both the attach fields and `detached_report`.
const PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED: u32 = 0xB77B_FB4D;
// The shield transfer-state writer stores whether a live shield came from
// `Shield.AttachTypes` (default for `AllowTransfer`) and the original shield
// parked while the object's type has no shield. Older writers kept neither:
// every old shield transfers by default, matching their single hardcoded
// `attached` answer, and no parked shield exists.
const PHOBOS_SHIELD_TRANSFER_STATE: u32 = 0xECAC_4C4A;
pub(super) const SHIELD_ATTACHED_FIELD: (&str, &[&str]) = ("ShieldState", &["attached"]);
pub(super) const SELDOM_SAVED_SHIELD_FIELD: (&str, &[&str]) = ("Seldom", &["saved_shield"]);
pub(super) const SHIELD_ATTACHED_LEGACY: &[u8] = &[1];
const BEFORE_CLASSIFIED_CAMEOS: &[(&str, &str)] = &[
    CAMEO_CLASS,
    SCOPED_CAMEO,
    PLAN_WAYPOINT,
    PLAN_CONNECT_CELL,
    PLAN_CONNECT_OBJECT,
    PLAN_COMMIT,
];
const BEFORE_ADAPTIVE: &[(&str, &str)] = &[
    ADAPTIVE_PROFILE,
    CAMEO_CLASS,
    SCOPED_CAMEO,
    PLAN_WAYPOINT,
    PLAN_CONNECT_CELL,
    PLAN_CONNECT_OBJECT,
    PLAN_COMMIT,
];
const PATH_BATCH_ORDERS: (&str, &[&str]) = ("PathBatch", &["arrivals", "paced", "files"]);
const PROCESSED_TYPE_DEPLOY_DIRECTION: (&str, &[&str]) = (
    "TechnoTypeReferences",
    &[
        "deploying_anims",
        "deploying_anim_keep_unit_visible",
        "deploying_anim_reverse_for_undeploy",
        "deploying_anim_use_unit_drawer",
        "deploying_anim_allow_any_direction",
        "deploy_dir",
        "is_simple_deployer_consider_pathfinding",
        "is_simple_deployer_disallowed_land_types",
    ],
);
const TERRAIN_VEINHOLE: (&str, &[&str]) = ("TerrainObjectState", &["veinhole"]);
const TERRAIN_VEINHOLE_STORE: (&str, &[&str]) = (
    "TerrainObjectStore",
    &["veinhole_cells", "veinhole_centers"],
);
const ANIM_IS_VEINS: (&str, &[&str]) = ("AnimRuntime", &["is_veins"]);
const TERRAIN_VEIN_ATTACHED: (&str, &[&str]) = ("TerrainObjectStore", &["vein_anim_attached"]);
/// An absent `Option`: `None`.
pub(super) const NONE_OPTION: &[u8] = &[0];
/// An empty `BTreeMap`/`BTreeSet`: one zero length.
const EMPTY_MAP: &[u8] = &[0; 8];
/// `XXICON.SHP` as the codec writes a `String`: an eight-byte length followed
/// by the bytes.
const MISSING_CAMEO_DEFAULT: &[u8] = b"\x0a\x00\x00\x00\x00\x00\x00\x00XXICON.SHP";
/// The fields every layout older than `PHOBOS_MISSING_CAMEO` lacks: Phobos'
/// airborne-projectile state and this writer's cameo name.
macro_rules! with_projectile_and_missing_cameo {
    ($($field:expr),* $(,)?) => {
        &[$($field,)* PROJECTILE_GRAVITY, PROJECTILE_FIREPOWER_MULTIPLIER, MISSING_CAMEO_FIELD,
          TERRAIN_VEINHOLE, TERRAIN_VEINHOLE_STORE, ANIM_IS_VEINS, TERRAIN_VEIN_ATTACHED,
          TEAM_CONSIDERED_AS, TIMER_BLINK_COLOR_FIELD,
          INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY, DESTROY_ANIM_RANDOM_FIELD,
          KEEP_TARGET_ON_MOVE_FIELD, PROCESSED_TYPE_DEPLOY_DIRECTION, PATH_BATCH_ORDERS, ARMY_STRATEGY]
    };
}
const CRATE_RULES_FIELDS: (&str, &[&str]) = (
    "CrateRules",
    &[
        "free_mcv_present",
        "crate_only_on_land",
        "unit_crate_vehicle_cap",
        "heal_base_no_scatter",
        "free_mcv_credits_threshold",
    ],
);
const HEAL_BASE_NO_SCATTER_FIELD: (&str, &[&str]) = ("CrateRules", &["heal_base_no_scatter"]);
/// `UnitCrateVehicleCap=`'s Phobos default, 50.
const VEHICLE_CAP_FIFTY: &[u8] = &[50, 0, 0, 0];
/// An absent `HealBaseNoScatter`: `Option::None`, which plays as true.
const HEAL_BASE_NO_SCATTER_ABSENT: &[u8] = &[0];
/// `FreeMCV.CreditsThreshold=`'s Phobos default, 1500.
const CREDITS_THRESHOLD_1500: &[u8] = &[0xDC, 0x05, 0, 0];

/// An empty `AttachEffectList` as the codec writes it: one zero length.
const EMPTY_ATTACH_EFFECT_LIST: &[u8] = &[0; 8];

/// An unstarted `CdTimer` (StartTime -1, TimeLeft 0) as the codec writes it.
/// The AutoDeath and PassengerDeletion clocks are bare timers, whose zero
/// bytes would read as a countdown started at frame 0 and already over, so an
/// older object's clocks convert unstarted, as a new object's do.
const UNSTARTED_TIMER: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];

/// The rules digest a converted save carries: the loader takes the rules the
/// game has instead of proving the digest the old writer computed, whose
/// recipe changes with most rules ports. The world keeps its saved processed
/// rules; the next ordinary save records the current digest.
pub const CONVERTED_RULES_HASH: u64 = 0;

#[derive(Debug, thiserror::Error)]
pub enum MigrationError {
    #[error("this build cannot write the audited migration target (layout {0:#010x})")]
    UnsupportedTarget(u32),
    #[error("the save uses an unsupported source layout {0:#010x}")]
    UnsupportedSource(u32),
    #[error("the save is already in the current layout")]
    AlreadyCurrent,
    #[error("unexpected bytes after the saved world")]
    TrailingBytes,
    #[error("the older factory record contains an invalid completion flag")]
    InvalidFactoryCompletion,
    #[error("the older save contains an invalid building power latch")]
    InvalidBuildingPower,
    #[error("converted save edits overlap or overflow")]
    OverlappingEdits,
    #[error("entity {0} has an invalid saved map tunnel or path cursor")]
    InvalidTunnelTransit(u64),
    #[error(transparent)]
    HeaderOrState(#[from] SnapshotError),
    #[error(transparent)]
    Decode(#[from] save_codec::Error),
}

/// Whether the header names a supported source for this build. Eligibility
/// only uses metadata. Conversion must still validate the saved world.
pub fn supports(header: &GameSnapshotHeader) -> bool {
    header.product_magic == SNAPSHOT_PRODUCT_MAGIC
        && header.envelope_version == MIGRATION_ENVELOPE_VERSION
        && header.layout != snapshot_layout()
        && previous_layout(header.layout).is_some()
        && header.compatibility().matches_build()
        && SNAPSHOT_ENVELOPE_VERSION == MIGRATION_ENVELOPE_VERSION
        && snapshot_layout() == KRATOS_AIRCRAFT_ATTITUDE
}

/// A struct and the fields of it one writer added or dropped, as the save
/// codec names them.
type Fields = (&'static str, &'static [&'static str]);

/// The six manager tables every object carried until the manager-store writer
/// moved them into the envelope.
const MANAGER_CACHES: Fields = (
    "GameEntity",
    &[
        "miner",
        "slave_manager",
        "cloak",
        "capture_manager",
        "spawn_manager",
        "bomb",
    ],
);

/// One writer of the save format: a build whose saves this one converts or,
/// for the newest row, this build itself.
///
/// A row says which writers it was built on and what it changed. What an
/// older save lacks is written down nowhere: it is whatever the writers its
/// own writer was not built on added. A new writer is one row at the end of
/// [`WRITERS`], and no older row changes.
struct Writer {
    /// The layout id the writer stamps on its saves.
    layout: u32,
    /// The writers it was built on, whose every value it also stores: one for
    /// a writer that followed another, two where branches merged.
    built_on: &'static [u32],
    /// The fields it was the first to store.
    adds: &'static [Fields],
    /// What an added field reads as in a save without it, where the codec's
    /// zero bytes would not be the value an older world needs: struct, field,
    /// encoding.
    reads_as: &'static [(&'static str, &'static str, &'static [u8])],
    /// The enum variants it appended, in declaration order. Older tags kept
    /// their places.
    adds_variants: &'static [(&'static str, &'static str)],
    /// The fields it stopped storing. Saves of writers not built on it still
    /// hold them.
    drops: &'static [Fields],
}

impl Writer {
    /// A writer that changed nothing, for the parts a row leaves out.
    const BLANK: Self = Self {
        layout: 0,
        built_on: &[],
        adds: &[],
        reads_as: &[],
        adds_variants: &[],
        drops: &[],
    };
}

/// Every writer whose saves this build reads, oldest first, ending with the
/// layout this build writes.
///
/// To change the save format, add the new layout id above and one row here,
/// built on the row that was last. Nothing else in this file names what the
/// older writers lack.
const WRITERS: &[Writer] = &[
    // The oldest saves this build converts.
    Writer {
        layout: V0_3_8_AND_0_3_9,
        ..Writer::BLANK
    },
    Writer {
        layout: V0_4_0,
        built_on: &[V0_3_8_AND_0_3_9],
        adds_variants: &[("LocomotorKind", "Mech")],
        ..Writer::BLANK
    },
    Writer {
        layout: ALPHA_SHAPE_LISTENER,
        built_on: &[V0_4_0],
        adds: &[("AlphaShape", &["anim_listener"])],
        ..Writer::BLANK
    },
    Writer {
        layout: ALTERNATE_THEATER_ART,
        built_on: &[ALPHA_SHAPE_LISTENER],
        adds: &[("ObjectImageState", &["alternate_theater_art"])],
        ..Writer::BLANK
    },
    Writer {
        layout: BRIDGE_DECK_AND_FLY_SPIN,
        built_on: &[ALTERNATE_THEATER_ART],
        adds: &[
            ("BridgeCellFacts", &["fixed_deck_level"]),
            // The pending cell was a bare (x, y) point, the struct's first
            // field.
            ("PendingBridgeCell", &["corrected_deck_level"]),
            ("FlyRuntime", &["spinning", "spin_rate"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: HOUSE_DEGRADES,
        built_on: &[BRIDGE_DECK_AND_FLY_SPIN],
        adds: &[("HouseState", &["ares_degrades"])],
        ..Writer::BLANK
    },
    Writer {
        layout: TS_ICE,
        built_on: &[HOUSE_DEGRADES],
        adds: &[
            ("ScenarioSession", &["ice_growth_timer"]),
            ("WorldMap", &["ice_cracks"]),
            ("SinkingState", &["ice"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: TERRAIN_DENT,
        built_on: &[TS_ICE],
        adds: &[("WorldMap", &["terrain_dent"])],
        ..Writer::BLANK
    },
    Writer {
        layout: TS_LIMPETS,
        built_on: &[TERRAIN_DENT],
        adds: &[("Seldom", &["limpets"]), ("FootSpeedState", &["limpeted"])],
        ..Writer::BLANK
    },
    Writer {
        layout: TS_ANIM_SOUNDS,
        built_on: &[TS_LIMPETS],
        adds: &[("AnimTypeReferences", &["bounce_sound", "expire_sound"])],
        ..Writer::BLANK
    },
    Writer {
        layout: KRATOS_FLH,
        built_on: &[TS_ANIM_SOUNDS],
        adds: &[
            ("ProcessedRulesLayers", &["kratos_inputs"]),
            ("WeaponOffsets", &["crawling", "elite_crawling"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: TS_WEBS,
        built_on: &[KRATOS_FLH],
        adds: &[
            ("InfantryRuntime", &["webbed"]),
            ("Seldom", &["web"]),
            ("WarheadAnimReadState", &["web"]),
            ("InfantrySequenceBank", &["struggle"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: WASM_MODULES,
        built_on: &[TS_WEBS],
        adds: &[
            ("Simulation", &["ext_modules"]),
            ("TriggerRuntime", &["module"]),
        ],
        ..Writer::BLANK
    },
    // Three branches left the web writer: the modules, the image swap and the
    // NPatch key reads. The rows below record each writer that joined them.
    Writer {
        layout: ART_IMAGE_SWAP,
        built_on: &[TS_WEBS],
        adds: &[("ObjectImageState", &["image_swap"])],
        ..Writer::BLANK
    },
    Writer {
        layout: MODULES_AND_IMAGE_SWAP,
        built_on: &[WASM_MODULES, ART_IMAGE_SWAP],
        ..Writer::BLANK
    },
    Writer {
        layout: CONTROL_POINTS,
        built_on: &[WASM_MODULES],
        adds: &[
            ("SavedExtModules", &["projectiles", "motions"]),
            ("ModifierStore", &["native_rots"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: NPATCH_INPUTS,
        built_on: &[TS_WEBS],
        adds: &[
            // Worlds older than the NPatch switch stored no key reads either:
            // their rules kept the switch off, which the all-zero empty read
            // list restores.
            ("ProcessedRulesLayers", &["npatch_inputs"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: MODULES_SWAP_AND_NPATCH,
        built_on: &[MODULES_AND_IMAGE_SWAP, NPATCH_INPUTS],
        ..Writer::BLANK
    },
    Writer {
        layout: CONTROL_POINTS_SWAP_AND_NPATCH,
        built_on: &[CONTROL_POINTS, MODULES_SWAP_AND_NPATCH],
        ..Writer::BLANK
    },
    Writer {
        layout: CLIENT_MESSAGES,
        built_on: &[CONTROL_POINTS_SWAP_AND_NPATCH],
        adds: &[("SavedExtModules", &["messages", "automation_allowed"])],
        ..Writer::BLANK
    },
    Writer {
        layout: HELD_ANIMS,
        built_on: &[CLIENT_MESSAGES],
        adds: &[("ActionHeld", &["anims"])],
        ..Writer::BLANK
    },
    Writer {
        layout: HELD_DOORS,
        built_on: &[HELD_ANIMS],
        adds: &[("ActionHeld", &["doors"])],
        ..Writer::BLANK
    },
    Writer {
        layout: HELD_IMAGES,
        built_on: &[HELD_DOORS],
        adds: &[("ActionHeld", &["images"])],
        ..Writer::BLANK
    },
    Writer {
        layout: DRIVER_POLICY,
        built_on: &[HELD_IMAGES],
        adds: &[("HouseState", &["driver_policy"])],
        ..Writer::BLANK
    },
    Writer {
        layout: SHARED_WARP_OUT,
        built_on: &[DRIVER_POLICY],
        adds: &[("GameEntity", &["being_warped_out"])],
        ..Writer::BLANK
    },
    Writer {
        layout: NPATCH_SETTING,
        built_on: &[MODULES_SWAP_AND_NPATCH],
        adds: &[
            // The launch setting; earlier saves decode it as Auto.
            ("NPatchInputs", &["setting"]),
            // The exact PrismSupportModifier, kept beside the native scaled
            // value; earlier saves held only the native value.
            ("PrismSupportRules", &["npatch_modifier"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: NPATCH_SETTING_AND_SHARED_WARP_OUT,
        built_on: &[SHARED_WARP_OUT, NPATCH_SETTING],
        ..Writer::BLANK
    },
    // The RFC 0001 0.3.0 module production writes and each unit's sensor circle
    // cell.
    Writer {
        layout: HOUSE_PRODUCTION_AND_SENSOR_CENTERS,
        built_on: &[NPATCH_SETTING_AND_SHARED_WARP_OUT],
        adds: &[
            ("ActionHeld", &["houses"]),
            ("ProductionState", &["live_rules"]),
            ("ModuleTriggers", &["production_grants"]),
            ("FogState", &["unit_sensor_centers"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: NO_HARVESTER_AUTO_ATTACK,
        built_on: &[HOUSE_PRODUCTION_AND_SENSOR_CENTERS],
        adds: &[
            // VERA's No Harvester Auto-Attack.
            ("GameOptions", &["no_harvester_auto_attack"]),
        ],
        ..Writer::BLANK
    },
    // These two writers regrouped fields at the same positional bytes: nothing
    // to add, and their own ids to convert from.
    Writer {
        layout: SPARSE_BUILDING_FACTS,
        built_on: &[NO_HARVESTER_AUTO_ATTACK],
        ..Writer::BLANK
    },
    Writer {
        layout: WORLD_MAP,
        built_on: &[SPARSE_BUILDING_FACTS],
        ..Writer::BLANK
    },
    Writer {
        layout: STORM_INSTANCES,
        built_on: &[WORLD_MAP],
        adds: &[
            // VERA's concurrent Lightning Storms.
            ("LightningStorm", &["more"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: NPATCH_SENSOR_DEPOSIT,
        built_on: &[STORM_INSTANCES],
        adds: &[
            // NPatch #2972's stamped building sensor/disguise deposit.
            ("FogState", &["npatch_sensor_deposits"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: VERA_AI_PROFILE,
        built_on: &[NPATCH_SENSOR_DEPOSIT],
        adds: &[
            // VERA AI's per-House AI choice.
            ("HouseState", &["ai_profile"]),
        ],
        ..Writer::BLANK
    },
    // Appended a variant and no field.
    Writer {
        layout: BUNKER_AIR,
        built_on: &[VERA_AI_PROFILE],
        adds_variants: &[("WeaponSlot", "BunkerAir")],
        ..Writer::BLANK
    },
    Writer {
        layout: VERA_AI_COMMANDER,
        built_on: &[BUNKER_AIR],
        adds: &[
            // Brutal VERA AI's commander and sim-bench's handicap.
            ("HouseState", &["vera_commander", "bench_handicap"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: RA2_BUILDING_DROP,
        built_on: &[BUNKER_AIR],
        adds: &[("GlobalSoundReferences", &["building_drop"])],
        ..Writer::BLANK
    },
    Writer {
        layout: COMMANDER_AND_BUILDING_DROP,
        built_on: &[VERA_AI_COMMANDER, RA2_BUILDING_DROP],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_INPUTS,
        built_on: &[COMMANDER_AND_BUILDING_DROP],
        adds: &[
            // Worlds older than the Phobos switch stored no Phobos key reads
            // either: their rules kept Phobos off, which the empty read list
            // restores.
            ("ProcessedRulesLayers", &["phobos_inputs"]),
        ],
        ..Writer::BLANK
    },
    // Stores the commander-order bit inside a field every writer has: nothing
    // to add, but `migrate` takes such an order only from writers built on this
    // one.
    Writer {
        layout: COMMANDER_FACTORY_ORDERS,
        built_on: &[PHOBOS_INPUTS],
        ..Writer::BLANK
    },
    Writer {
        layout: NPATCH_SIDE_FEATURES,
        built_on: &[PHOBOS_INPUTS],
        adds: &[
            // The side-feature writer's rules fields.
            (
                "GeneralBuildingTypes",
                &[
                    "side_gate_one",
                    "side_gate_two",
                    "overlay_walls",
                    "playable_countries",
                ],
            ),
            // NPatch's extra-Side reader flag joined the retained rules
            // registry with the same writer; earlier worlds read no Ares
            // SideExt under NPatch.
            ("NativeRulesRegistryState", &["npatch_side_extensions"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: COMMANDER_ORDERS_AND_NPATCH_SIDES,
        built_on: &[COMMANDER_FACTORY_ORDERS, NPATCH_SIDE_FEATURES],
        ..Writer::BLANK
    },
    // Stores the derelict marker inside a field every writer has: nothing to
    // add, but `migrate` takes a derelict only from writers built on this one.
    Writer {
        layout: DERELICT_POWER_LATCH,
        built_on: &[COMMANDER_ORDERS_AND_NPATCH_SIDES],
        ..Writer::BLANK
    },
    // The six manager tables moved from every object into the envelope's block.
    Writer {
        layout: NPATCH_MANAGER_STORES,
        built_on: &[COMMANDER_ORDERS_AND_NPATCH_SIDES],
        drops: &[MANAGER_CACHES],
        ..Writer::BLANK
    },
    Writer {
        layout: DERELICT_MANAGER_STORES,
        built_on: &[DERELICT_POWER_LATCH, NPATCH_MANAGER_STORES],
        ..Writer::BLANK
    },
    Writer {
        layout: RA2_BASE_DEFENSE,
        built_on: &[COMMANDER_ORDERS_AND_NPATCH_SIDES],
        adds: &[
            // RA2 Mode's derived base defense values.
            ("ProcessedType", &["ra2_base_defense"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: RA2_BASE_DEFENSE_AND_MANAGER_STORES,
        built_on: &[RA2_BASE_DEFENSE, DERELICT_MANAGER_STORES],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_AIRSTRIKE_MARKER,
        built_on: &[RA2_BASE_DEFENSE_AND_MANAGER_STORES],
        adds: &[
            // Phobos' single marker owner. Its field sits between the link and
            // the manager.
            ("AirstrikeState", &["marker_owner"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ALTERNATE_FLH,
        built_on: &[PHOBOS_AIRSTRIKE_MARKER],
        adds: &[
            // Phobos' sixth AlternateFLH port, UnitType multi-turret fields and
            // AlternateFLH ART gates, absent from every world written before PR
            // #5731.
            (
                "WeaponOffsets",
                &[
                    "alternate5",
                    "extra_turret_count",
                    "extra_turret_offsets",
                    "burst_per_turret",
                    "alternate_flh_on_turret",
                    "alternate_flh_apply_vehicle",
                ],
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: RADIATION_SITE_IDS,
        built_on: &[PHOBOS_ALTERNATE_FLH],
        adds: &[
            // Custom radiation stores its identity-keyed site registry and
            // per-site cell contributions after retail's center-keyed fields.
            (
                "RadiationStateWire",
                &[
                    "site_cells",
                    "sites_by_id",
                    "creation_order_by_id",
                    "next_site_id",
                ],
            ),
            // The per-site identity; the type, owner and invoker already
            // existed in the previous layout.
            ("RadSite", &["id"]),
            // The same writer compiled Phobos' fallback Houses into every
            // build: the House a projectile's construction records and the one
            // a simulated detonation keeps, read only under Phobos once the
            // firer is gone. Older worlds kept neither, so their projectiles
            // convert with no fallback, as those matches played.
            ("Projectile", &["phobos_firer_house"]),
            ("ProjectilePayload", &["source_house"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: AUTO_DEATH_AND_PASSENGER_DELETION,
        built_on: &[RADIATION_SITE_IDS],
        adds: &[
            // The scenario's limboed AutoDeath object ids; an old save had no
            // such registrations.
            ("Simulation", &["auto_death_objects"]),
            // Phobos `AnimExt::Invoker` and `InvokerHouse` joined every anim
            // with #5835; no older anim names an invoker.
            ("AnimObject", &["invoker", "invoker_house"]),
            // Phobos House limbo counters joined the retained House tracking
            // with #5835, before the BasePlan every House serializes. RESIDUAL:
            // the signed counts cannot be rebuilt from the saved objects, so an
            // object limboed when converted is missing from them, and one
            // placed before conversion stays counted after its next Limbo and
            // Unlimbo. Only Phobos reads them.
            ("HouseTracking", &["phobos_limbo_counts"]),
            // Phobos's shield, placement history, AutoDeath and
            // PassengerDeletion state, and the owner-change revert latch,
            // absent from every world written before #5835.
            (
                "Seldom",
                &[
                    "shield",
                    "auto_death_timer",
                    "should_be_dead",
                    "passenger_deletion_timer",
                    "phobos_revert_on_exit_latch",
                    "phobos_placement",
                ],
            ),
            // The retained DigitalDisplay catalog's ordered Shape history,
            // which keeps later names for the pointer fallback; older catalogs
            // held one name.
            ("DigitalDisplayType", &["shape_history"]),
        ],
        reads_as: &[
            ("Seldom", "auto_death_timer", UNSTARTED_TIMER),
            ("Seldom", "passenger_deletion_timer", UNSTARTED_TIMER),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_MOVE_TEAM_STATE,
        built_on: &[AUTO_DEATH_AND_PASSENGER_DELETION],
        adds: &[
            // Phobos' house-wide `ForceOnlyTargetHouseEnemyMode` and its
            // resolved boolean, appended after the legacy HouseState fields.
            // Older worlds hold no force: both decode as None and false, which
            // leaves the team-level `OnlyTargetHouseEnemy=` in charge.
            (
                "HouseState",
                &[
                    "force_only_target_house_enemy_mode",
                    "force_only_target_house_enemy",
                ],
            ),
            // Phobos' move tuning, appended after the legacy TeamScriptState
            // fields. Older worlds hold no tuning: both decode as -1.0 and 0,
            // which asks for the rules' `[General] CloseEnough=` and the
            // leader-only arrival check.
            (
                "TeamScriptState",
                &["phobos_move_close_enough", "phobos_move_mission_end_mode"],
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: UPGRADE_CRATE_LIMIT,
        built_on: &[PHOBOS_MOVE_TEAM_STATE],
        adds: &[
            // VERA's Upgrade Crate Limit.
            ("GameOptions", &["upgrade_crate_limit"]),
            ("CrateMultipliers", &["levels"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: EXTRA_UPGRADE_CRATES,
        built_on: &[UPGRADE_CRATE_LIMIT],
        adds: &[
            // VERA's Extra Upgrade Crates.
            ("GameOptions", &["extra_upgrade_crates"]),
            ("CrateMultipliers", &["extra_levels"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ATTACH_EFFECT,
        built_on: &[UPGRADE_CRATE_LIMIT],
        adds: &[
            // AttachEffect instances joined `Seldom` after the upgrade crate
            // writer.
            ("Seldom", &["phobos_attach_effects"]),
        ],
        reads_as: &[("Seldom", "phobos_attach_effects", EMPTY_ATTACH_EFFECT_LIST)],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES,
        built_on: &[EXTRA_UPGRADE_CRATES, PHOBOS_ATTACH_EFFECT],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_SIDEBAR_COLLAPSE,
        built_on: &[PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES],
        adds: &[
            // The collapsed superweapon-sidebar flag of the local sidebar
            // envelope; older worlds start expanded.
            ("SavedSidebarOrder", &["sw_sidebar_expanded"]),
        ],
        reads_as: &[("SavedSidebarOrder", "sw_sidebar_expanded", &[1])],
        ..Writer::BLANK
    },
    Writer {
        layout: BOT_SEATS,
        built_on: &[PHOBOS_SIDEBAR_COLLAPSE],
        adds: &[
            // Bot seats joined the module claims and slots after the sidebar
            // writer.
            ("HouseClaim", &["by_bot", "bot_seat"]),
            ("SavedSlot", &["name"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_SHIELDS,
        built_on: &[BOT_SEATS],
        adds: &[
            // Phobos shield recovery windows and idle animation selection;
            // older worlds stored only the timer envelope and convert with no
            // window, no idle animation and no name.
            (
                "ShieldState",
                &[
                    "respawn_modifier",
                    "self_healing_modifier",
                    "idle_anim",
                    "idle_anim_name",
                ],
            ),
            // The two warhead-modifier clocks, after the four older timers;
            // both are absent from older envelopes and read unstarted.
            (
                "ShieldTimers",
                &["self_healing_wh_modifier", "respawn_wh_modifier"],
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ORE_SPAWNERS,
        built_on: &[PHOBOS_SHIELDS],
        adds: &[("TerrainTypeReadState", &["spawns_tiberium_ext"])],
        reads_as: &[(
            "TerrainTypeReadState",
            "spawns_tiberium_ext",
            PHOBOS_SPAWNER_CTOR,
        )],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_PIP_SCALE,
        built_on: &[PHOBOS_ORE_SPAWNERS],
        adds: &[("Economy", &["weed_storage"])],
        reads_as: &[("Economy", "weed_storage", EMPTY_WEED_STORAGE)],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_INSIGNIA,
        built_on: &[PHOBOS_PIP_SCALE],
        adds: &[("ProcessedType", &["phobos_insignia"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_JUMPJET_CLIMB,
        built_on: &[PHOBOS_INSIGNIA],
        adds: &[("JumpjetFlightParams", &["crash_rot"])],
        reads_as: &[("JumpjetFlightParams", "crash_rot", NEG_ONE_I32)],
        ..Writer::BLANK
    },
    Writer {
        layout: PER_FACTORY_QUEUES,
        built_on: &[PHOBOS_JUMPJET_CLIMB],
        adds: &[("ProductionState", &["demand"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_FALLING_DAMAGE,
        built_on: &[PER_FACTORY_QUEUES],
        adds: &[("ObjectFallState", &["on_parachuted"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ORE_GATHERING,
        built_on: &[PHOBOS_FALLING_DAMAGE],
        adds: &[("ProcessedType", &["ore_gathering"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_CRATE_IMPROVEMENTS,
        built_on: &[PHOBOS_ORE_GATHERING],
        adds: &[(
            "CrateRules",
            &[
                "free_mcv_present",
                "crate_only_on_land",
                "unit_crate_vehicle_cap",
                "free_mcv_credits_threshold",
            ],
        )],
        reads_as: &[
            ("CrateRules", "unit_crate_vehicle_cap", VEHICLE_CAP_FIFTY),
            (
                "CrateRules",
                "free_mcv_credits_threshold",
                CREDITS_THRESHOLD_1500,
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_HEAL_BASE_NO_SCATTER,
        built_on: &[PHOBOS_CRATE_IMPROVEMENTS],
        adds: &[("CrateRules", &["heal_base_no_scatter"])],
        reads_as: &[(
            "CrateRules",
            "heal_base_no_scatter",
            HEAL_BASE_NO_SCATTER_ABSENT,
        )],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ALTERNATE_FLH_PORTS,
        built_on: &[PHOBOS_ORE_GATHERING],
        adds: &[("WeaponOffsets", &["phobos_alternate_flhs"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE,
        built_on: &[PHOBOS_HEAL_BASE_NO_SCATTER, PHOBOS_ALTERNATE_FLH_PORTS],
        ..Writer::BLANK
    },
    Writer {
        layout: PROJECTILE_PHOBOS_FIELDS,
        built_on: &[PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE],
        adds: &[
            ("ProjectileCollisionPolicy", &["gravity"]),
            ("ProjectilePayload", &["firepower_multiplier"]),
        ],
        reads_as: &[("ProjectilePayload", "firepower_multiplier", ONE_F64)],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_MISSING_CAMEO,
        built_on: &[PROJECTILE_PHOBOS_FIELDS],
        adds: &[("NativeRulesRegistryState", &["rules_missing_cameo"])],
        reads_as: &[(
            "NativeRulesRegistryState",
            "rules_missing_cameo",
            MISSING_CAMEO_DEFAULT,
        )],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_VEINHOLE_WEEDS,
        built_on: &[PHOBOS_MISSING_CAMEO],
        adds: &[
            ("TerrainObjectState", &["veinhole"]),
            (
                "TerrainObjectStore",
                &["veinhole_cells", "veinhole_centers", "vein_anim_attached"],
            ),
            ("AnimRuntime", &["is_veins"]),
        ],
        reads_as: &[
            ("TerrainObjectState", "veinhole", NONE_OPTION),
            ("TerrainObjectStore", "veinhole_cells", EMPTY_MAP),
            ("TerrainObjectStore", "veinhole_centers", EMPTY_MAP),
            ("AnimRuntime", "is_veins", &[0]),
            ("TerrainObjectStore", "vein_anim_attached", EMPTY_MAP),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_TEAM_CONSIDERED_AS,
        built_on: &[PHOBOS_VEINHOLE_WEEDS],
        adds: &[("TeamScriptVm", &["member_considered_as"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_TIMER_BLINK_COLOR,
        built_on: &[PHOBOS_TEAM_CONSIDERED_AS],
        adds: &[(
            "NativeRulesRegistryState",
            &["rules_timer_blink_color_scheme"],
        )],
        reads_as: &[(
            "NativeRulesRegistryState",
            "rules_timer_blink_color_scheme",
            TIMER_BLINK_COLOR_FIVE,
        )],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_KEEP_TARGET_ON_MOVE,
        built_on: &[PHOBOS_TIMER_BLINK_COLOR],
        adds: &[("GameEntity", &["keep_target_on_move"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_PRONE_SPEED_AND_LAND_ONLY,
        built_on: &[PHOBOS_TIMER_BLINK_COLOR],
        adds: &[("InfantryArt", &["secondary_fire_sequence_land_only"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_DESTROY_ANIM,
        built_on: &[PHOBOS_PRONE_SPEED_AND_LAND_ONLY],
        adds: &[("TechnoTypeReferences", &["destroy_anim_random"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_PRONE_SPEED_AND_KEEP_TARGET,
        built_on: &[PHOBOS_KEEP_TARGET_ON_MOVE, PHOBOS_DESTROY_ANIM],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_DEPLOY_DIRECTION,
        built_on: &[PHOBOS_PRONE_SPEED_AND_KEEP_TARGET],
        adds: &[(
            "TechnoTypeReferences",
            &[
                "deploying_anims",
                "deploying_anim_keep_unit_visible",
                "deploying_anim_reverse_for_undeploy",
                "deploying_anim_use_unit_drawer",
                "deploying_anim_allow_any_direction",
                "deploy_dir",
                "is_simple_deployer_consider_pathfinding",
                "is_simple_deployer_disallowed_land_types",
            ],
        )],
        reads_as: &[
            (
                "TechnoTypeReferences",
                "deploying_anim_reverse_for_undeploy",
                &[1],
            ),
            (
                "TechnoTypeReferences",
                "deploying_anim_use_unit_drawer",
                &[1],
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: ASTAR_CORRIDOR,
        built_on: &[PHOBOS_DEPLOY_DIRECTION],
        adds: &[("PathBatch", &["arrivals", "files"])],
        reads_as: &[
            ("PathBatch", "arrivals", EMPTY_MAP),
            ("PathBatch", "files", EMPTY_MAP),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: MOVE_TOGETHER,
        built_on: &[ASTAR_CORRIDOR],
        adds: &[("PathBatch", &["paced"])],
        reads_as: &[("PathBatch", "paced", EMPTY_MAP)],
        ..Writer::BLANK
    },
    Writer {
        layout: ADAPTIVE_COMMANDER,
        built_on: &[MOVE_TOGETHER],
        adds: &[("ArmyState", &["strategy"])],
        adds_variants: &[("AiProfile", "Adaptive")],
        ..Writer::BLANK
    },
    Writer {
        layout: AI_BUILDING_QUEUE,
        built_on: &[ADAPTIVE_COMMANDER],
        adds: &[(
            "HouseAiProduction",
            &["queued_buildings", "queued_buildings_len"],
        )],
        ..Writer::BLANK
    },
    // Appended variants and no field.
    Writer {
        layout: CLASSIFIED_CAMEOS,
        built_on: &[AI_BUILDING_QUEUE],
        adds_variants: &[
            ("SavedCameoId", "ClassifiedObject"),
            ("Command", "CameoAtFactory"),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_GRINDING_EXTRAS,
        built_on: &[CLASSIFIED_CAMEOS],
        adds: &[("BuildingPart", &["grinding_weapon"])],
        reads_as: &[("BuildingPart", "grinding_weapon", GRINDING_WEAPON_ZERO)],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_TERRAIN_ANIMATION,
        built_on: &[PHOBOS_GRINDING_EXTRAS],
        adds: &[
            ("TerrainTypeReadState", &["phobos_terrain_ext"]),
            (
                "TerrainAnimationState",
                &["animation_length", "has_damaged_frames"],
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_CHRONO_TELEPORT,
        built_on: &[PHOBOS_TERRAIN_ANIMATION],
        adds: &[("Seldom", &["warp_in_extra_delay"])],
        ..Writer::BLANK
    },
    // Appended variants and no field.
    Writer {
        layout: PLAN_ORDERS,
        built_on: &[PHOBOS_CHRONO_TELEPORT],
        adds_variants: &[
            ("OrderCommand", "PlanWaypoint"),
            ("OrderCommand", "PlanConnectCell"),
            ("OrderCommand", "PlanConnectObject"),
            ("OrderCommand", "PlanCommit"),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_TERRAIN_OBJECTS,
        built_on: &[PLAN_ORDERS],
        adds: &[
            (
                "TerrainObjectType",
                &[
                    "is_passable",
                    "can_be_built_on",
                    "has_crumbling_frames",
                    "crumbling_sound",
                ],
            ),
            (
                "TerrainTypeReadState",
                &["is_passable", "can_be_built_on", "has_crumbling_frames"],
            ),
            ("TerrainObjectState", &["crumbling", "passable"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_FACTORY_RESTRICTIONS,
        built_on: &[PHOBOS_TERRAIN_OBJECTS],
        adds: &[
            ("TrackingFacts", &["exclude_from_multiple_factory_bonus"]),
            ("HouseTracking", &["non_mfb_factories"]),
            ("RegisteredBuilding", &["plant_restrictions"]),
            ("HouseBaseState", &["restricted_plants"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: OVERLAY_IDS_ABOVE_A_BYTE,
        built_on: &[PHOBOS_FACTORY_RESTRICTIONS],
        adds: &[("OverlayCell", &["overlay_id_high"])],
        ..Writer::BLANK
    },
    Writer {
        layout: MODULE_ATTACH_ROUTINES,
        built_on: &[OVERLAY_IDS_ABOVE_A_BYTE],
        adds: &[("ActionHeld", &["routines"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_TERRAIN_RADAR_COLOR,
        built_on: &[MODULE_ATTACH_ROUTINES],
        adds: &[
            ("TerrainObjectType", &["minimap_color"]),
            ("TerrainTypeReadState", &["minimap_color"]),
            ("TerrainObjectState", &["minimap_color"]),
            ("ResolvedTerrainCell", &["terrain_object_minimap_color"]),
        ],
        reads_as: &[
            ("TerrainObjectType", "minimap_color", NONE_OPTION),
            ("TerrainTypeReadState", "minimap_color", NONE_OPTION),
            ("TerrainObjectState", "minimap_color", NONE_OPTION),
            (
                "ResolvedTerrainCell",
                "terrain_object_minimap_color",
                NONE_OPTION,
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: VERA_TEAM_COMMAND,
        built_on: &[PHOBOS_TERRAIN_RADAR_COLOR],
        adds: &[("CommanderState", &["team"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_DROP_POD,
        built_on: &[VERA_TEAM_COMMAND],
        adds: &[
            ("DropPodFlight", &["start_frame"]),
            ("ProcessedType", &["phobos_drop_pod"]),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_WEAPON_FIRING,
        built_on: &[PHOBOS_DROP_POD],
        adds: &[
            ("TurretSelection", &["charge_turret_timer"]),
            (
                "InfantryMissionLeaf",
                &["skip_target_change_reset_sequence"],
            ),
        ],
        reads_as: &[
            ("TurretSelection", "charge_turret_timer", UNSTARTED_TIMER),
            (
                "InfantryMissionLeaf",
                "skip_target_change_reset_sequence",
                &[0],
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_FIRING_ANIM,
        built_on: &[PHOBOS_WEAPON_FIRING],
        adds: &[("AnimObject", &["firing_anim"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_WARHEAD_ANIM,
        built_on: &[PHOBOS_FIRING_ANIM],
        adds: &[
            ("Seldom", &["wh_anim_remaining_creation_interval"]),
            ("Simulation", &["warhead_anim_runtime"]),
        ],
        reads_as: &[
            (
                "Seldom",
                "wh_anim_remaining_creation_interval",
                &[0, 0, 0, 0],
            ),
            ("Simulation", "warhead_anim_runtime", EMPTY_MAP),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: KRATOS_ANIM_DAMAGE,
        built_on: &[PHOBOS_WARHEAD_ANIM],
        adds: &[(
            "AnimObject",
            &[
                "kratos_damage_timer",
                "kratos_damage_timer_started",
                "kratos_creator",
                "kratos_creator_dead",
            ],
        )],
        reads_as: &[("AnimObject", "kratos_damage_timer", UNSTARTED_TIMER)],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_PARASITE,
        built_on: &[KRATOS_ANIM_DAMAGE],
        adds: &[
            ("ProcessedType", &["warhead_parasite"]),
            // `[CombatDamage] Parasite.DisableParticleSystem` (default false)
            // and `[AudioVisual] Parasite.GrappleAnim` (outer `None`, stock
            // SQDG). Older saves convert their all-zero reads back to those
            // constructor values.
            (
                "NativeRulesRegistryState",
                &[
                    "rules_parasite_disable_particle_system",
                    "rules_parasite_grapple_anim",
                ],
            ),
        ],
        reads_as: &[("ProcessedType", "warhead_parasite", PARASITE_DEFAULT_READ)],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_JUMPJET_OVERRIDES,
        built_on: &[PHOBOS_PARASITE],
        adds: &[("ProcessedType", &["warhead_jumpjet"])],
        reads_as: &[("ProcessedType", "warhead_jumpjet", JUMPJET_DEFAULT_READ)],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_MIND_CONTROL_THREAT_DELAY,
        built_on: &[PHOBOS_JUMPJET_OVERRIDES],
        adds: &[("MindControlLink", &["controlled_threat_frame"])],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ANIM_WEAPON_ATTACH,
        built_on: &[PHOBOS_MIND_CONTROL_THREAT_DELAY],
        adds: &[(
            "AnimObject",
            &["phobos_firepower_mult", "phobos_attached_position"],
        )],
        reads_as: &[
            (
                "AnimObject",
                "phobos_firepower_mult",
                ANIM_FIREPOWER_MULT_ONE,
            ),
            (
                "AnimObject",
                "phobos_attached_position",
                ATTACHED_ANIM_POSITION_DEFAULT,
            ),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ANIM_CRATER_DETACHED_REPORT,
        built_on: &[PHOBOS_MIND_CONTROL_THREAT_DELAY],
        adds: &[("AnimTypeReferences", &["detached_report"])],
        reads_as: &[("AnimTypeReferences", "detached_report", NONE_OPTION)],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED,
        built_on: &[
            PHOBOS_ANIM_WEAPON_ATTACH,
            PHOBOS_ANIM_CRATER_DETACHED_REPORT,
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: PHOBOS_SHIELD_TRANSFER_STATE,
        built_on: &[PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED],
        adds: &[
            ("ShieldState", &["attached"]),
            ("Seldom", &["saved_shield"]),
        ],
        reads_as: &[
            ("ShieldState", "attached", SHIELD_ATTACHED_LEGACY),
            ("Seldom", "saved_shield", NONE_OPTION),
        ],
        ..Writer::BLANK
    },
    Writer {
        layout: KRATOS_AIRCRAFT_ATTITUDE,
        built_on: &[PHOBOS_SHIELD_TRANSFER_STATE],
        adds: &[("GameEntity", &["kratos_aircraft_attitude"])],
        ..Writer::BLANK
    },
];

/// The layout this build writes and converts older saves to.
const TARGET: u32 = WRITERS[WRITERS.len() - 1].layout;

// Refuse a table the derivation cannot trust while the crate compiles: every
// row has its own id, only the first is built on nothing, and a row is built
// on rows above it.
const _: () = {
    let mut row = 0;
    while row < WRITERS.len() {
        let writer = &WRITERS[row];
        assert!(writer.layout != 0, "a writer needs its layout id");
        assert!(
            (row == 0) == writer.built_on.is_empty(),
            "only the first writer is built on nothing"
        );
        let mut above = 0;
        while above < row {
            assert!(
                WRITERS[above].layout != writer.layout,
                "two writers share a layout id"
            );
            above += 1;
        }
        let mut parent = 0;
        while parent < writer.built_on.len() {
            let mut found = false;
            let mut above = 0;
            while above < row {
                found |= WRITERS[above].layout == writer.built_on[parent];
                above += 1;
            }
            assert!(found, "a writer is built on rows above it");
            parent += 1;
        }
        row += 1;
    }
};

/// Where conversion reads a writer's saves differently from what [`WRITERS`]
/// says. Each entry was a slip in the hand-written lists the table replaced
/// and is kept so this build converts every save exactly as the last one did.
/// Removing an entry applies the table's own answer.
struct Misread {
    layout: u32,
    /// Fields read as absent although the writer stored them.
    lacks: &'static [Fields],
    /// Variants read as not yet appended although the writer had them.
    lacks_variants: &'static [(&'static str, &'static str)],
    /// Fields read as stored although the writer had dropped them.
    holds: &'static [Fields],
}

impl Misread {
    /// Five writers after the manager tables moved were left out of the list
    /// of writers that had moved them, and out of the list of writers that
    /// had `WeaponSlot::BunkerAir`. Their saves are read with the tables still
    /// on every object and no envelope block, which a save holding any object
    /// cannot survive.
    const fn before_manager_stores(layout: u32) -> Self {
        Self {
            layout,
            lacks: &[],
            lacks_variants: &[("WeaponSlot", "BunkerAir")],
            holds: &[MANAGER_CACHES],
        }
    }
}

const MISREAD: &[Misread] = &[
    Misread::before_manager_stores(PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES),
    Misread::before_manager_stores(PHOBOS_SIDEBAR_COLLAPSE),
    Misread::before_manager_stores(PHOBOS_SHIELDS),
    Misread::before_manager_stores(PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE),
    Misread::before_manager_stores(PHOBOS_TIMER_BLINK_COLOR),
    // The threat-delay writer was listed as lacking the field it added, so a
    // save of its own holding a mind-control link is read four bytes short.
    Misread {
        layout: PHOBOS_MIND_CONTROL_THREAT_DELAY,
        lacks: &[("MindControlLink", &["controlled_threat_frame"])],
        lacks_variants: &[],
        holds: &[],
    },
];

/// What one writer's saves lack and still hold, in the codec's terms.
struct Derived {
    absent_fields: Vec<Fields>,
    absent_fills: Vec<(&'static str, &'static str, &'static [u8])>,
    removed_fields: Vec<Fields>,
    absent_variants: Vec<(&'static str, &'static str)>,
}

/// For each row, whether it is the writer at `index` or one that writer was
/// built on, directly or through others.
fn built_on(index: usize) -> Vec<bool> {
    let mut known = vec![false; WRITERS.len()];
    known[index] = true;
    // A row names only rows above it, so one pass upward reaches them all.
    for row in (0..=index).rev() {
        if known[row] {
            for parent in WRITERS[row].built_on {
                let parent = WRITERS[..row]
                    .iter()
                    .position(|writer| writer.layout == *parent)
                    .expect("checked when the table compiled");
                known[parent] = true;
            }
        }
    }
    known
}

fn derive(index: usize) -> Derived {
    let known = built_on(index);
    // The writers these saves predate, oldest first: each enum's appended
    // variants must stay in declaration order.
    let later = || {
        WRITERS
            .iter()
            .zip(&known)
            .filter(|&(_, &is_known)| !is_known)
            .map(|(writer, _)| writer)
    };
    let misread = || {
        MISREAD
            .iter()
            .filter(move |misread| misread.layout == WRITERS[index].layout)
    };
    Derived {
        absent_fields: later()
            .flat_map(|writer| writer.adds)
            .chain(misread().flat_map(|misread| misread.lacks))
            .copied()
            .collect(),
        absent_fills: later()
            .flat_map(|writer| writer.reads_as)
            .copied()
            .collect(),
        removed_fields: later()
            .flat_map(|writer| writer.drops)
            .chain(misread().flat_map(|misread| misread.holds))
            .copied()
            .collect(),
        absent_variants: misread()
            .flat_map(|misread| misread.lacks_variants)
            .chain(later().flat_map(|writer| writer.adds_variants))
            .copied()
            .collect(),
    }
}

/// What the saves of the writer with layout `source` lack, derived from
/// [`WRITERS`]. `None` for an unknown layout and for [`TARGET`], whose saves
/// need no conversion.
pub(super) fn derived_previous_layout(source: u32) -> Option<save_codec::PreviousLayout> {
    static DERIVED: [OnceLock<Derived>; WRITERS.len()] = [const { OnceLock::new() }; WRITERS.len()];
    let (_, older) = WRITERS.split_last()?;
    let index = older.iter().position(|writer| writer.layout == source)?;
    let derived = DERIVED[index].get_or_init(|| derive(index));
    Some(save_codec::PreviousLayout {
        absent_fields: &derived.absent_fields,
        common_absent_fields: &[],
        always_absent_fields: &[],
        absent_fills: &derived.absent_fills,
        removed_fields: &derived.removed_fields,
        absent_variants: &derived.absent_variants,
    })
}

pub(crate) fn previous_layout(source: u32) -> Option<save_codec::PreviousLayout> {
    const IMAGE_FLAGS: (&str, &[&str]) = ("ObjectImageState", &["alternate_theater_art"]);
    const ALPHA_LISTENER: (&str, &[&str]) = ("AlphaShape", &["anim_listener"]);
    const DECK: (&str, &[&str]) = ("BridgeCellFacts", &["fixed_deck_level"]);
    // The pending cell was a bare (x, y) point, the struct's first field.
    const PENDING_DECK: (&str, &[&str]) = ("PendingBridgeCell", &["corrected_deck_level"]);
    const SPIN: (&str, &[&str]) = ("FlyRuntime", &["spinning", "spin_rate"]);
    const DEGRADES: (&str, &[&str]) = ("HouseState", &["ares_degrades"]);
    const ICE_TIMER: (&str, &[&str]) = ("ScenarioSession", &["ice_growth_timer"]);
    const ICE_CRACKS: (&str, &[&str]) = ("WorldMap", &["ice_cracks"]);
    const ICE_SINK: (&str, &[&str]) = ("SinkingState", &["ice"]);
    const DENT: (&str, &[&str]) = ("WorldMap", &["terrain_dent"]);
    const LIMPETS: (&str, &[&str]) = ("Seldom", &["limpets"]);
    const LIMPETED: (&str, &[&str]) = ("FootSpeedState", &["limpeted"]);
    const ANIM_SOUNDS: (&str, &[&str]) = ("AnimTypeReferences", &["bounce_sound", "expire_sound"]);
    const KRATOS_INPUTS: (&str, &[&str]) = ("ProcessedRulesLayers", &["kratos_inputs"]);
    const KRATOS_OFFSETS: (&str, &[&str]) = ("WeaponOffsets", &["crawling", "elite_crawling"]);
    const WEB: (&str, &[&str]) = ("InfantryRuntime", &["webbed"]);
    const WEB_TIMER: (&str, &[&str]) = ("Seldom", &["web"]);
    const WARHEAD_WEB: (&str, &[&str]) = ("WarheadAnimReadState", &["web"]);
    const STRUGGLE: (&str, &[&str]) = ("InfantrySequenceBank", &["struggle"]);
    const EXT_MODULES: (&str, &[&str]) = ("Simulation", &["ext_modules"]);
    const MODULE_TRIGGERS: (&str, &[&str]) = ("TriggerRuntime", &["module"]);
    const CONTROL_POINT_STATE: (&str, &[&str]) = ("SavedExtModules", &["projectiles", "motions"]);
    const NATIVE_ROTS: (&str, &[&str]) = ("ModifierStore", &["native_rots"]);
    const IMAGE_SWAP: (&str, &[&str]) = ("ObjectImageState", &["image_swap"]);
    // Worlds older than the NPatch switch stored no key reads either: their
    // rules kept the switch off, which the all-zero empty read list restores.
    const NPATCH_KEYS: (&str, &[&str]) = ("ProcessedRulesLayers", &["npatch_inputs"]);
    // Worlds older than the Phobos switch stored no Phobos key reads either:
    // their rules kept Phobos off, which the empty read list restores.
    const PHOBOS_KEYS: (&str, &[&str]) = ("ProcessedRulesLayers", &["phobos_inputs"]);
    // The NPatch branch writer added the launch setting; earlier saves decode
    // it as Auto.
    const NPATCH_SETTING_FIELD: (&str, &[&str]) = ("NPatchInputs", &["setting"]);
    // The NPatch fix keeps the exact PrismSupportModifier beside the native
    // scaled value; earlier saves held only the native value.
    const NPATCH_MODIFIER: (&str, &[&str]) = ("PrismSupportRules", &["npatch_modifier"]);
    const MESSAGES: (&str, &[&str]) = ("SavedExtModules", &["messages", "automation_allowed"]);
    const HELD_VISUALS: (&str, &[&str]) = ("ActionHeld", &["anims", "doors", "images"]);
    const DOORS_AND_IMAGES: (&str, &[&str]) = ("ActionHeld", &["doors", "images"]);
    const IMAGES: (&str, &[&str]) = ("ActionHeld", &["images"]);
    const POLICY: (&str, &[&str]) = ("HouseState", &["driver_policy"]);
    const WARP_OUT: (&str, &[&str]) = ("GameEntity", &["being_warped_out"]);
    // Fields added after v0.4.3: the RFC 0001 0.3.0 module production writes
    // and each unit's sensor circle cell.
    const HOUSE_CONTROLS: (&str, &[&str]) = ("ActionHeld", &["houses"]);
    const LIVE_RULES: (&str, &[&str]) = ("ProductionState", &["live_rules"]);
    const GRANTS: (&str, &[&str]) = ("ModuleTriggers", &["production_grants"]);
    const SENSOR_CENTERS: (&str, &[&str]) = ("FogState", &["unit_sensor_centers"]);
    // Added after the sensor cells: VERA's No Harvester Auto-Attack.
    const HARVESTER_OPTION: (&str, &[&str]) = ("GameOptions", &["no_harvester_auto_attack"]);
    // Added after the map owner: VERA's concurrent Lightning Storms.
    const STORM_MORE: (&str, &[&str]) = ("LightningStorm", &["more"]);
    // NPatch #2972's stamped building sensor/disguise deposit.
    const NPATCH_DEPOSIT: (&str, &[&str]) = ("FogState", &["npatch_sensor_deposits"]);
    // VERA AI's per-House AI choice.
    const HOUSE_AI: (&str, &[&str]) = ("HouseState", &["ai_profile"]);
    // Brutal VERA AI's commander and sim-bench's handicap.
    const HOUSE_COMMANDER: (&str, &[&str]) = ("HouseState", &["vera_commander", "bench_handicap"]);
    const BUILDING_DROP: (&str, &[&str]) = ("GlobalSoundReferences", &["building_drop"]);
    // The side-feature writer's rules fields, absent from every earlier world.
    const NPATCH_SIDE_FIELDS: (&str, &[&str]) = (
        "GeneralBuildingTypes",
        &[
            "side_gate_one",
            "side_gate_two",
            "overlay_walls",
            "playable_countries",
        ],
    );
    // NPatch's extra-Side reader flag joined the retained rules registry with
    // the same writer; earlier worlds read no Ares SideExt under NPatch.
    const NPATCH_SIDE_EXTENSION_FLAG: (&str, &[&str]) =
        ("NativeRulesRegistryState", &["npatch_side_extensions"]);
    // RA2 Mode's derived base defense values.
    const RA2_DEFENSE: (&str, &[&str]) = ("ProcessedType", &["ra2_base_defense"]);
    // Phobos' single marker owner, absent from every world written before this
    // branch. Its field sits between the Techno+294 link and the manager.
    const AIRSTRIKE_MARKER: (&str, &[&str]) = ("AirstrikeState", &["marker_owner"]);
    // The scenario's limboed AutoDeath object ids, absent from every world
    // written before #5835; an old save had no such registrations.
    const AUTO_DEATH_OBJECTS: (&str, &[&str]) = ("Simulation", &["auto_death_objects"]);
    // Phobos `AnimExt::Invoker` and `InvokerHouse` joined every anim with
    // #5835; no older anim names an invoker.
    const ANIM_INVOKER: (&str, &[&str]) = ("AnimObject", &["invoker", "invoker_house"]);
    // Phobos House limbo counters joined the retained House tracking with
    // #5835, before the BasePlan every House serializes. RESIDUAL: the signed
    // counts cannot be rebuilt from the saved objects, so an object limboed
    // when converted is missing from them, and one placed before conversion
    // stays counted after its next Limbo and Unlimbo. Only Phobos reads them.
    const PHOBOS_LIMBO_COUNTS: (&str, &[&str]) = ("HouseTracking", &["phobos_limbo_counts"]);

    // Phobos' house-wide `ForceOnlyTargetHouseEnemyMode` and its resolved
    // boolean, appended after the legacy HouseState fields. Older worlds hold
    // no force: both decode as None and false, which leaves the team-level
    // `OnlyTargetHouseEnemy=` in charge.
    const PHOBOS_FORCE_FIELDS: (&str, &[&str]) = (
        "HouseState",
        &[
            "force_only_target_house_enemy_mode",
            "force_only_target_house_enemy",
        ],
    );
    // Phobos' move tuning, appended after the legacy TeamScriptState fields.
    // Older worlds hold no tuning: both decode as -1.0 and 0, which asks for
    // the rules' `[General] CloseEnough=` and the leader-only arrival check.
    const PHOBOS_MOVE_FIELDS: (&str, &[&str]) = (
        "TeamScriptState",
        &["phobos_move_close_enough", "phobos_move_mission_end_mode"],
    );
    // Phobos's shield, placement history, AutoDeath and PassengerDeletion
    // state, and the owner-change revert latch, absent from every world
    // written before #5835.
    const AUTO_DEATH_FIELDS: (&str, &[&str]) = (
        "Seldom",
        &[
            "shield",
            "auto_death_timer",
            "should_be_dead",
            "passenger_deletion_timer",
            "phobos_revert_on_exit_latch",
            "phobos_placement",
        ],
    );
    // The retained DigitalDisplay catalog's ordered Shape history, which keeps
    // later names for the pointer fallback; older catalogs held one name.
    const DIGITAL_DISPLAY_SHAPE_HISTORY: (&str, &[&str]) =
        ("DigitalDisplayType", &["shape_history"]);
    // Phobos' sixth AlternateFLH port, UnitType multi-turret fields and
    // AlternateFLH ART gates, absent from every world written before PR #5731.
    const PHOBOS_ALTERNATE_FLH_OFFSETS: (&str, &[&str]) = (
        "WeaponOffsets",
        &[
            "alternate5",
            "extra_turret_count",
            "extra_turret_offsets",
            "burst_per_turret",
            "alternate_flh_on_turret",
            "alternate_flh_apply_vehicle",
        ],
    );
    // Custom radiation stores its identity-keyed site registry and per-site
    // cell contributions after retail's center-keyed fields.
    const RADIATION_WIRE_FIELDS: (&str, &[&str]) = (
        "RadiationStateWire",
        &[
            "site_cells",
            "sites_by_id",
            "creation_order_by_id",
            "next_site_id",
        ],
    );
    // The per-site identity joined `RadSite` with this writer; the type,
    // owner and invoker already existed in the previous layout.
    const RADIATION_SITE_ID_FIELD: (&str, &[&str]) = ("RadSite", &["id"]);
    // The same writer compiled Phobos' fallback Houses into every build: the
    // House a projectile's construction records and the one a simulated
    // detonation keeps, read only under Phobos once the firer is gone. Older
    // worlds kept neither, so their projectiles convert with no fallback, as
    // those matches played.
    const PHOBOS_FIRER_HOUSE: (&str, &[&str]) = ("Projectile", &["phobos_firer_house"]);
    const PAYLOAD_SOURCE_HOUSE: (&str, &[&str]) = ("ProjectilePayload", &["source_house"]);
    // Added after the Phobos team-target and move writer: VERA's Upgrade
    // Crate Limit.
    const UPGRADE_LIMIT_OPTION: (&str, &[&str]) = ("GameOptions", &["upgrade_crate_limit"]);
    const UPGRADE_LEVELS: (&str, &[&str]) = ("CrateMultipliers", &["levels"]);
    // Added after the Upgrade Crate Limit: VERA's Extra Upgrade Crates.
    const EXTRA_CRATES_OPTION: (&str, &[&str]) = ("GameOptions", &["extra_upgrade_crates"]);
    const EXTRA_LEVELS: (&str, &[&str]) = ("CrateMultipliers", &["extra_levels"]);
    // AttachEffect instances joined `Seldom` after the upgrade crate writer.
    const PHOBOS_ATTACH_EFFECT_FIELDS: (&str, &[&str]) = ("Seldom", &["phobos_attach_effects"]);
    // The collapsed superweapon-sidebar flag joined the local sidebar envelope
    // with the next writer; older worlds start expanded.
    const PHOBOS_SIDEBAR_EXPANDED: (&str, &[&str]) =
        ("SavedSidebarOrder", &["sw_sidebar_expanded"]);
    // Bot seats joined the module claims and slots after the sidebar writer.
    const BOT_SEAT_CLAIMS: (&str, &[&str]) = ("HouseClaim", &["by_bot", "bot_seat"]);
    const BOT_FILE_NAMES: (&str, &[&str]) = ("SavedSlot", &["name"]);
    // Phobos shield recovery windows and idle animation selection joined
    // `ShieldState` with the shield writer; older worlds stored only the timer
    // envelope and convert with no window, no idle animation and no name.
    // `ShieldTimers` gained the two warhead-modifier clocks after those four
    // timers; both are absent from older envelopes and read unstarted.
    const PHOBOS_SHIELD_STATE_FIELDS: (&str, &[&str]) = (
        "ShieldState",
        &[
            "respawn_modifier",
            "self_healing_modifier",
            "idle_anim",
            "idle_anim_name",
        ],
    );
    const PHOBOS_SHIELD_TIMER_FIELDS: (&str, &[&str]) = (
        "ShieldTimers",
        &["self_healing_wh_modifier", "respawn_wh_modifier"],
    );
    let absent_fields: &'static [_] = match source {
        V0_3_8_AND_0_3_9 | V0_4_0 => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            IMAGE_FLAGS,
            ALPHA_LISTENER,
            DECK,
            PENDING_DECK,
            SPIN,
            DEGRADES,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        ALPHA_SHAPE_LISTENER => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            IMAGE_FLAGS,
            DECK,
            PENDING_DECK,
            SPIN,
            DEGRADES,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        ALTERNATE_THEATER_ART => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            DECK,
            PENDING_DECK,
            SPIN,
            DEGRADES,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        BRIDGE_DECK_AND_FLY_SPIN => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            DEGRADES,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        HOUSE_DEGRADES => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            ICE_TIMER,
            ICE_CRACKS,
            ICE_SINK,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        TS_ICE => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            DENT,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        TERRAIN_DENT => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            LIMPETS,
            LIMPETED,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        TS_LIMPETS => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            ANIM_SOUNDS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        TS_ANIM_SOUNDS => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            KRATOS_INPUTS,
            KRATOS_OFFSETS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        KRATOS_FLH => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            WEB,
            WEB_TIMER,
            WARHEAD_WEB,
            STRUGGLE,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        TS_WEBS => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        WASM_MODULES => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            CONTROL_POINT_STATE,
            NATIVE_ROTS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            MESSAGES,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        ART_IMAGE_SWAP => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            EXT_MODULES,
            MODULE_TRIGGERS,
            NPATCH_KEYS,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        MODULES_AND_IMAGE_SWAP => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            CONTROL_POINT_STATE,
            NATIVE_ROTS,
            NPATCH_KEYS,
            MESSAGES,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        CONTROL_POINTS => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            IMAGE_SWAP,
            NPATCH_KEYS,
            MESSAGES,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        NPATCH_INPUTS => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            NPATCH_SETTING_FIELD,
            EXT_MODULES,
            MODULE_TRIGGERS,
            IMAGE_SWAP,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        MODULES_SWAP_AND_NPATCH => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            CONTROL_POINT_STATE,
            NATIVE_ROTS,
            NPATCH_SETTING_FIELD,
            MESSAGES,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        CONTROL_POINTS_SWAP_AND_NPATCH => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_MODIFIER,
            POLICY,
            HELD_VISUALS,
            NPATCH_SETTING_FIELD,
            MESSAGES,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        CLIENT_MESSAGES => &[
            STORM_MORE,
            WARP_OUT,
            POLICY,
            HELD_VISUALS,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        HELD_ANIMS => &[
            STORM_MORE,
            WARP_OUT,
            POLICY,
            DOORS_AND_IMAGES,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        HELD_DOORS => &[
            STORM_MORE,
            WARP_OUT,
            POLICY,
            IMAGES,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        HELD_IMAGES => &[
            STORM_MORE,
            WARP_OUT,
            POLICY,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        DRIVER_POLICY => &[
            STORM_MORE,
            WARP_OUT,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        SHARED_WARP_OUT => &[
            STORM_MORE,
            NPATCH_SETTING_FIELD,
            NPATCH_MODIFIER,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        NPATCH_SETTING => &[
            STORM_MORE,
            WARP_OUT,
            POLICY,
            HELD_VISUALS,
            CONTROL_POINT_STATE,
            NATIVE_ROTS,
            MESSAGES,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        NPATCH_SETTING_AND_SHARED_WARP_OUT => &[
            STORM_MORE,
            HOUSE_CONTROLS,
            LIVE_RULES,
            GRANTS,
            SENSOR_CENTERS,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        HOUSE_PRODUCTION_AND_SENSOR_CENTERS => &[
            STORM_MORE,
            HARVESTER_OPTION,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        NO_HARVESTER_AUTO_ATTACK | SPARSE_BUILDING_FACTS | WORLD_MAP => &[
            STORM_MORE,
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        STORM_INSTANCES => &[
            NPATCH_DEPOSIT,
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        NPATCH_SENSOR_DEPOSIT => &[
            HOUSE_AI,
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        VERA_AI_PROFILE | BUNKER_AIR => &[
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        VERA_AI_COMMANDER => &[
            PHOBOS_KEYS,
            BUILDING_DROP,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        RA2_BUILDING_DROP => &[
            HOUSE_COMMANDER,
            PHOBOS_KEYS,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        COMMANDER_AND_BUILDING_DROP => &[
            PHOBOS_KEYS,
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        PHOBOS_INPUTS | COMMANDER_FACTORY_ORDERS => &[
            NPATCH_SIDE_FIELDS,
            NPATCH_SIDE_EXTENSION_FLAG,
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        NPATCH_SIDE_FEATURES
        | COMMANDER_ORDERS_AND_NPATCH_SIDES
        | DERELICT_POWER_LATCH
        | NPATCH_MANAGER_STORES
        | DERELICT_MANAGER_STORES => &[
            RA2_DEFENSE,
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        RA2_BASE_DEFENSE_AND_MANAGER_STORES => &[
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        RA2_BASE_DEFENSE => &[
            AIRSTRIKE_MARKER,
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        PHOBOS_AIRSTRIKE_MARKER => &[
            PHOBOS_ALTERNATE_FLH_OFFSETS,
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        RADIATION_SITE_IDS => &[
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        PHOBOS_ALTERNATE_FLH => &[
            RADIATION_WIRE_FIELDS,
            RADIATION_SITE_ID_FIELD,
            PHOBOS_FIRER_HOUSE,
            PAYLOAD_SOURCE_HOUSE,
            AUTO_DEATH_FIELDS,
            DIGITAL_DISPLAY_SHAPE_HISTORY,
            PHOBOS_LIMBO_COUNTS,
            ANIM_INVOKER,
            AUTO_DEATH_OBJECTS,
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        AUTO_DEATH_AND_PASSENGER_DELETION => &[
            PHOBOS_FORCE_FIELDS,
            PHOBOS_MOVE_FIELDS,
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        PHOBOS_MOVE_TEAM_STATE => &[
            UPGRADE_LIMIT_OPTION,
            UPGRADE_LEVELS,
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        UPGRADE_CRATE_LIMIT => &[
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        EXTRA_UPGRADE_CRATES => &[
            PHOBOS_ATTACH_EFFECT_FIELDS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        PHOBOS_ATTACH_EFFECT => &[
            EXTRA_CRATES_OPTION,
            EXTRA_LEVELS,
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES => &[
            PHOBOS_SIDEBAR_EXPANDED,
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        PHOBOS_SIDEBAR_COLLAPSE => &[
            BOT_SEAT_CLAIMS,
            BOT_FILE_NAMES,
            PHOBOS_SHIELD_STATE_FIELDS,
            PHOBOS_SHIELD_TIMER_FIELDS,
        ],
        BOT_SEATS => &[PHOBOS_SHIELD_STATE_FIELDS, PHOBOS_SHIELD_TIMER_FIELDS],
        PHOBOS_SHIELDS
        | PHOBOS_ORE_SPAWNERS
        | PHOBOS_PIP_SCALE
        | PHOBOS_INSIGNIA
        | PHOBOS_JUMPJET_CLIMB
        | PER_FACTORY_QUEUES
        | PHOBOS_FALLING_DAMAGE
        | PHOBOS_ORE_GATHERING
        | PHOBOS_CRATE_IMPROVEMENTS
        | PHOBOS_HEAL_BASE_NO_SCATTER
        | PHOBOS_ALTERNATE_FLH_PORTS
        | PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE
        | PROJECTILE_PHOBOS_FIELDS
        | PHOBOS_MISSING_CAMEO
        | PHOBOS_VEINHOLE_WEEDS
        | PHOBOS_TEAM_CONSIDERED_AS
        | PHOBOS_TIMER_BLINK_COLOR
        | PHOBOS_DESTROY_ANIM
        | PHOBOS_KEEP_TARGET_ON_MOVE
        | PHOBOS_PRONE_SPEED_AND_LAND_ONLY
        | PHOBOS_PRONE_SPEED_AND_KEEP_TARGET
        | PHOBOS_DEPLOY_DIRECTION
        | ASTAR_CORRIDOR
        | MOVE_TOGETHER
        | ADAPTIVE_COMMANDER
        | AI_BUILDING_QUEUE
        | CLASSIFIED_CAMEOS
        | PHOBOS_GRINDING_EXTRAS
        | PHOBOS_TERRAIN_ANIMATION
        | PHOBOS_CHRONO_TELEPORT
        | PLAN_ORDERS
        | PHOBOS_TERRAIN_OBJECTS
        | PHOBOS_FACTORY_RESTRICTIONS
        | OVERLAY_IDS_ABOVE_A_BYTE
        | MODULE_ATTACH_ROUTINES
        | PHOBOS_TERRAIN_RADAR_COLOR
        | VERA_TEAM_COMMAND
        | PHOBOS_DROP_POD
        | PHOBOS_WEAPON_FIRING
        | PHOBOS_FIRING_ANIM
        | PHOBOS_WARHEAD_ANIM
        | KRATOS_ANIM_DAMAGE
        | PHOBOS_MIND_CONTROL_THREAT_DELAY
        | PHOBOS_PARASITE
        | PHOBOS_JUMPJET_OVERRIDES
        | PHOBOS_ANIM_WEAPON_ATTACH
        | PHOBOS_ANIM_CRATER_DETACHED_REPORT
        | PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED
        | PHOBOS_SHIELD_TRANSFER_STATE => &[],
        _ => return None,
    };
    // The PipScale writer already has the spawner and weed-storage fields;
    // only the custom-insignia extension is newer. No earlier writer stores
    // the per-factory waiting orders, none before the falling-damage writer
    // stores `OnParachuted`, none before the harvester-gathering writer
    // stores the `OreGathering.*` lists, and none before the alternate FLH
    // ports writer stores Phobos' own `AlternateFLHs`.
    let common_absent_fields: &[(&str, &[&str])] = if source == MOVE_TOGETHER {
        &[ARMY_STRATEGY]
    } else if source == ASTAR_CORRIDOR {
        &[("PathBatch", &["paced"]), ARMY_STRATEGY]
    } else if source == PHOBOS_DEPLOY_DIRECTION {
        &[PATH_BATCH_ORDERS, ARMY_STRATEGY]
    } else if source == PHOBOS_PRONE_SPEED_AND_KEEP_TARGET {
        &[
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_KEEP_TARGET_ON_MOVE {
        &[
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_DESTROY_ANIM {
        &[
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_PRONE_SPEED_AND_LAND_ONLY {
        &[
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_TEAM_CONSIDERED_AS {
        &[
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_MISSING_CAMEO {
        &[
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PROJECTILE_PHOBOS_FIELDS {
        &[
            MISSING_CAMEO_FIELD,
            TERRAIN_VEINHOLE,
            TERRAIN_VEINHOLE_STORE,
            ANIM_IS_VEINS,
            TERRAIN_VEIN_ATTACHED,
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE {
        with_projectile_and_missing_cameo![]
    } else if source == PHOBOS_ALTERNATE_FLH_PORTS {
        with_projectile_and_missing_cameo![CRATE_RULES_FIELDS]
    } else if source == PHOBOS_HEAL_BASE_NO_SCATTER {
        with_projectile_and_missing_cameo![WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS]
    } else if source == PHOBOS_CRATE_IMPROVEMENTS {
        with_projectile_and_missing_cameo![
            HEAL_BASE_NO_SCATTER_FIELD,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS
        ]
    } else if source == PHOBOS_ORE_GATHERING {
        with_projectile_and_missing_cameo![WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS, CRATE_RULES_FIELDS]
    } else if source == PHOBOS_FALLING_DAMAGE {
        with_projectile_and_missing_cameo![
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS
        ]
    } else if source == PER_FACTORY_QUEUES {
        with_projectile_and_missing_cameo![
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS
        ]
    } else if source == PHOBOS_JUMPJET_CLIMB {
        with_projectile_and_missing_cameo![
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS
        ]
    } else if source == PHOBOS_INSIGNIA {
        with_projectile_and_missing_cameo![
            CRASH_ROT,
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS
        ]
    } else if source == PHOBOS_PIP_SCALE {
        with_projectile_and_missing_cameo![
            PROCESSED_TYPE_INSIGNIA,
            CRASH_ROT,
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS
        ]
    } else if source == PHOBOS_ORE_SPAWNERS {
        with_projectile_and_missing_cameo![
            WEED_STORAGE,
            PROCESSED_TYPE_INSIGNIA,
            CRASH_ROT,
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS
        ]
    } else if source == PHOBOS_VEINHOLE_WEEDS {
        &[
            TEAM_CONSIDERED_AS,
            TIMER_BLINK_COLOR_FIELD,
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_TIMER_BLINK_COLOR {
        // It has every timer field; only the prone ART answer and both newer
        // fields are absent.
        &[
            INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_PRONE_SPEED_AND_LAND_ONLY {
        &[
            DESTROY_ANIM_RANDOM_FIELD,
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if source == PHOBOS_DESTROY_ANIM {
        &[
            KEEP_TARGET_ON_MOVE_FIELD,
            PROCESSED_TYPE_DEPLOY_DIRECTION,
            PATH_BATCH_ORDERS,
            ARMY_STRATEGY,
        ]
    } else if matches!(
        source,
        ADAPTIVE_COMMANDER
            | AI_BUILDING_QUEUE
            | CLASSIFIED_CAMEOS
            | PHOBOS_GRINDING_EXTRAS
            | PHOBOS_TERRAIN_ANIMATION
            | PHOBOS_CHRONO_TELEPORT
            | PHOBOS_TERRAIN_OBJECTS
            | PHOBOS_FACTORY_RESTRICTIONS
            | OVERLAY_IDS_ABOVE_A_BYTE
            | MODULE_ATTACH_ROUTINES
            | PHOBOS_TERRAIN_RADAR_COLOR
            | VERA_TEAM_COMMAND
            | PHOBOS_DROP_POD
            | PHOBOS_WEAPON_FIRING
            | PHOBOS_FIRING_ANIM
            | PHOBOS_WARHEAD_ANIM
            | KRATOS_ANIM_DAMAGE
            | PHOBOS_MIND_CONTROL_THREAT_DELAY
            | PHOBOS_PARASITE
            | PHOBOS_JUMPJET_OVERRIDES
            | PHOBOS_ANIM_WEAPON_ATTACH
            | PHOBOS_ANIM_CRATER_DETACHED_REPORT
            | PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED
            | PHOBOS_SHIELD_TRANSFER_STATE
            | PLAN_ORDERS
    ) {
        &[]
    } else {
        with_projectile_and_missing_cameo![
            TERRAIN_READ_SPAWNER,
            WEED_STORAGE,
            PROCESSED_TYPE_INSIGNIA,
            CRASH_ROT,
            PER_FACTORY_DEMAND,
            ON_PARACHUTED,
            PROCESSED_TYPE_ORE_GATHERING,
            WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
            CRATE_RULES_FIELDS
        ]
    };
    let always_absent_fields: &'static [(&'static str, &'static [&'static str])] =
        if source == PHOBOS_SHIELD_TRANSFER_STATE {
            &[KRATOS_AIRCRAFT_ATTITUDE_FIELD]
        } else if source == PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED {
            &[
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_ANIM_CRATER_DETACHED_REPORT {
            &[
                ANIM_PHOBOS_ATTACH_FIELDS,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_ANIM_WEAPON_ATTACH {
            &[
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_MIND_CONTROL_THREAT_DELAY {
            &[
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_JUMPJET_OVERRIDES {
            &[
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_PARASITE {
            &[
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == KRATOS_ANIM_DAMAGE {
            &[
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_WARHEAD_ANIM {
            &[
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_FIRING_ANIM {
            &[
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_WEAPON_FIRING {
            &[
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_DROP_POD {
            &[
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == VERA_TEAM_COMMAND {
            &[
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_TERRAIN_RADAR_COLOR {
            &[
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == MODULE_ATTACH_ROUTINES {
            &[
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == OVERLAY_IDS_ABOVE_A_BYTE {
            &[
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_FACTORY_RESTRICTIONS {
            &[
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_TERRAIN_OBJECTS {
            &[
                EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                NON_MFB_FACTORIES_FIELD,
                PLANT_RESTRICTIONS_FIELD,
                RESTRICTED_PLANTS_FIELD,
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if matches!(source, PLAN_ORDERS | PHOBOS_CHRONO_TELEPORT) {
            &[
                EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                NON_MFB_FACTORIES_FIELD,
                PLANT_RESTRICTIONS_FIELD,
                RESTRICTED_PLANTS_FIELD,
                TERRAIN_OBJECT_TYPE_KEYS,
                TERRAIN_READ_KEYS,
                TERRAIN_OBJECT_CRUMBLING,
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_TERRAIN_ANIMATION {
            &[
                EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                NON_MFB_FACTORIES_FIELD,
                PLANT_RESTRICTIONS_FIELD,
                RESTRICTED_PLANTS_FIELD,
                WARP_IN_EXTRA_DELAY_FIELD,
                TERRAIN_OBJECT_TYPE_KEYS,
                TERRAIN_READ_KEYS,
                TERRAIN_OBJECT_CRUMBLING,
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if source == PHOBOS_GRINDING_EXTRAS {
            &[
                EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                NON_MFB_FACTORIES_FIELD,
                PLANT_RESTRICTIONS_FIELD,
                RESTRICTED_PLANTS_FIELD,
                WARP_IN_EXTRA_DELAY_FIELD,
                TERRAIN_EXTENSION_FIELDS,
                TERRAIN_ANIMATION_STATE_FIELDS,
                TERRAIN_OBJECT_TYPE_KEYS,
                TERRAIN_READ_KEYS,
                TERRAIN_OBJECT_CRUMBLING,
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else if matches!(source, AI_BUILDING_QUEUE | CLASSIFIED_CAMEOS) {
            &[
                EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                NON_MFB_FACTORIES_FIELD,
                PLANT_RESTRICTIONS_FIELD,
                RESTRICTED_PLANTS_FIELD,
                WARP_IN_EXTRA_DELAY_FIELD,
                GRINDING_WEAPON_FIELD,
                TERRAIN_EXTENSION_FIELDS,
                TERRAIN_ANIMATION_STATE_FIELDS,
                TERRAIN_OBJECT_TYPE_KEYS,
                TERRAIN_READ_KEYS,
                TERRAIN_OBJECT_CRUMBLING,
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        } else {
            &[
                EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                NON_MFB_FACTORIES_FIELD,
                PLANT_RESTRICTIONS_FIELD,
                RESTRICTED_PLANTS_FIELD,
                WARP_IN_EXTRA_DELAY_FIELD,
                AI_BUILDING_QUEUE_FIELDS,
                GRINDING_WEAPON_FIELD,
                TERRAIN_EXTENSION_FIELDS,
                TERRAIN_ANIMATION_STATE_FIELDS,
                TERRAIN_OBJECT_TYPE_KEYS,
                TERRAIN_READ_KEYS,
                TERRAIN_OBJECT_CRUMBLING,
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        };
    Some(save_codec::PreviousLayout {
        absent_fields,
        common_absent_fields,
        always_absent_fields,
        absent_fills: &[
            ("BuildingPart", "grinding_weapon", GRINDING_WEAPON_ZERO),
            ("TerrainObjectType", "minimap_color", NONE_OPTION),
            ("TerrainTypeReadState", "minimap_color", NONE_OPTION),
            ("TerrainObjectState", "minimap_color", NONE_OPTION),
            (
                "ResolvedTerrainCell",
                "terrain_object_minimap_color",
                NONE_OPTION,
            ),
            ("AnimObject", "kratos_damage_timer", UNSTARTED_TIMER),
            (
                "AnimObject",
                "phobos_firepower_mult",
                ANIM_FIREPOWER_MULT_ONE,
            ),
            (
                "AnimObject",
                "phobos_attached_position",
                ATTACHED_ANIM_POSITION_DEFAULT,
            ),
            ("AnimTypeReferences", "detached_report", NONE_OPTION),
            ("ShieldState", "attached", SHIELD_ATTACHED_LEGACY),
            ("Seldom", "saved_shield", NONE_OPTION),
            ("ProcessedType", "warhead_parasite", PARASITE_DEFAULT_READ),
            ("ProcessedType", "warhead_jumpjet", JUMPJET_DEFAULT_READ),
            ("Seldom", "auto_death_timer", UNSTARTED_TIMER),
            ("Seldom", "passenger_deletion_timer", UNSTARTED_TIMER),
            (
                "Seldom",
                "wh_anim_remaining_creation_interval",
                &[0, 0, 0, 0],
            ),
            ("Simulation", "warhead_anim_runtime", EMPTY_MAP),
            ("TurretSelection", "charge_turret_timer", UNSTARTED_TIMER),
            (
                "InfantryMissionLeaf",
                "skip_target_change_reset_sequence",
                &[0],
            ),
            ("Seldom", "phobos_attach_effects", EMPTY_ATTACH_EFFECT_LIST),
            ("SavedSidebarOrder", "sw_sidebar_expanded", &[1]),
            (
                "TerrainTypeReadState",
                "spawns_tiberium_ext",
                PHOBOS_SPAWNER_CTOR,
            ),
            ("Economy", "weed_storage", EMPTY_WEED_STORAGE),
            ("JumpjetFlightParams", "crash_rot", NEG_ONE_I32),
            ("CrateRules", "unit_crate_vehicle_cap", VEHICLE_CAP_FIFTY),
            (
                "CrateRules",
                "heal_base_no_scatter",
                HEAL_BASE_NO_SCATTER_ABSENT,
            ),
            (
                "CrateRules",
                "free_mcv_credits_threshold",
                CREDITS_THRESHOLD_1500,
            ),
            ("ProjectilePayload", "firepower_multiplier", ONE_F64),
            (
                "NativeRulesRegistryState",
                "rules_missing_cameo",
                MISSING_CAMEO_DEFAULT,
            ),
            (
                "NativeRulesRegistryState",
                "rules_timer_blink_color_scheme",
                TIMER_BLINK_COLOR_FIVE,
            ),
            ("TerrainObjectState", "veinhole", NONE_OPTION),
            ("TerrainObjectStore", "veinhole_cells", EMPTY_MAP),
            ("TerrainObjectStore", "veinhole_centers", EMPTY_MAP),
            ("AnimRuntime", "is_veins", &[0]),
            ("TerrainObjectStore", "vein_anim_attached", EMPTY_MAP),
            ("PathBatch", "arrivals", EMPTY_MAP),
            ("PathBatch", "paced", EMPTY_MAP),
            ("PathBatch", "files", EMPTY_MAP),
            (
                "TechnoTypeReferences",
                "deploying_anim_reverse_for_undeploy",
                &[1],
            ),
            (
                "TechnoTypeReferences",
                "deploying_anim_use_unit_drawer",
                &[1],
            ),
        ],
        // Six manager caches lived on GameEntity until the manager-store
        // writer moved them into the envelope block.
        removed_fields: match source {
            RADIATION_SITE_IDS
            | NPATCH_MANAGER_STORES
            | DERELICT_MANAGER_STORES
            | RA2_BASE_DEFENSE_AND_MANAGER_STORES
            | PHOBOS_AIRSTRIKE_MARKER
            | PHOBOS_ALTERNATE_FLH
            | AUTO_DEATH_AND_PASSENGER_DELETION
            | PHOBOS_MOVE_TEAM_STATE
            | UPGRADE_CRATE_LIMIT
            | EXTRA_UPGRADE_CRATES
            | PHOBOS_ATTACH_EFFECT
            | BOT_SEATS
            | PHOBOS_ORE_SPAWNERS
            | PHOBOS_PIP_SCALE
            | PHOBOS_INSIGNIA
            | PHOBOS_JUMPJET_CLIMB
            | PER_FACTORY_QUEUES
            | PHOBOS_FALLING_DAMAGE
            | PHOBOS_ORE_GATHERING
            | PHOBOS_CRATE_IMPROVEMENTS
            | PHOBOS_HEAL_BASE_NO_SCATTER
            | PHOBOS_ALTERNATE_FLH_PORTS
            | PROJECTILE_PHOBOS_FIELDS
            | PHOBOS_MISSING_CAMEO
            | PHOBOS_VEINHOLE_WEEDS
            | PHOBOS_TEAM_CONSIDERED_AS
            | PHOBOS_PRONE_SPEED_AND_LAND_ONLY
            | PHOBOS_DESTROY_ANIM
            | PHOBOS_KEEP_TARGET_ON_MOVE
            | PHOBOS_PRONE_SPEED_AND_KEEP_TARGET
            | PHOBOS_DEPLOY_DIRECTION
            | ASTAR_CORRIDOR
            | MOVE_TOGETHER
            | ADAPTIVE_COMMANDER
            | AI_BUILDING_QUEUE
            | CLASSIFIED_CAMEOS
            | PHOBOS_GRINDING_EXTRAS
            | PHOBOS_TERRAIN_ANIMATION
            | PHOBOS_CHRONO_TELEPORT
            | PLAN_ORDERS
            | PHOBOS_TERRAIN_OBJECTS
            | PHOBOS_FACTORY_RESTRICTIONS
            | OVERLAY_IDS_ABOVE_A_BYTE
            | MODULE_ATTACH_ROUTINES
            | PHOBOS_TERRAIN_RADAR_COLOR
            | VERA_TEAM_COMMAND
            | PHOBOS_DROP_POD
            | PHOBOS_WEAPON_FIRING
            | PHOBOS_FIRING_ANIM
            | PHOBOS_WARHEAD_ANIM
            | KRATOS_ANIM_DAMAGE
            | PHOBOS_MIND_CONTROL_THREAT_DELAY
            | PHOBOS_PARASITE
            | PHOBOS_JUMPJET_OVERRIDES
            | PHOBOS_ANIM_WEAPON_ATTACH
            | PHOBOS_ANIM_CRATER_DETACHED_REPORT
            | PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED
            | PHOBOS_SHIELD_TRANSFER_STATE => &[],
            _ => &[(
                "GameEntity",
                &[
                    "miner",
                    "slave_manager",
                    "cloak",
                    "capture_manager",
                    "spawn_manager",
                    "bomb",
                ],
            )],
        },
        // Each appended variant kept the older tags in place.
        absent_variants: match source {
            V0_3_8_AND_0_3_9 => &[
                ("LocomotorKind", "Mech"),
                ("WeaponSlot", "BunkerAir"),
                ADAPTIVE_PROFILE,
                CAMEO_CLASS,
                SCOPED_CAMEO,
                PLAN_WAYPOINT,
                PLAN_CONNECT_CELL,
                PLAN_CONNECT_OBJECT,
                PLAN_COMMIT,
            ],
            BUNKER_AIR
            | VERA_AI_COMMANDER
            | RA2_BUILDING_DROP
            | COMMANDER_AND_BUILDING_DROP
            | PHOBOS_INPUTS
            | COMMANDER_FACTORY_ORDERS
            | COMMANDER_ORDERS_AND_NPATCH_SIDES
            | RA2_BASE_DEFENSE
            | DERELICT_POWER_LATCH
            | NPATCH_MANAGER_STORES
            | DERELICT_MANAGER_STORES
            | RA2_BASE_DEFENSE_AND_MANAGER_STORES
            | PHOBOS_AIRSTRIKE_MARKER
            | PHOBOS_ALTERNATE_FLH
            | RADIATION_SITE_IDS
            | AUTO_DEATH_AND_PASSENGER_DELETION
            | NPATCH_SIDE_FEATURES
            | PHOBOS_MOVE_TEAM_STATE
            | UPGRADE_CRATE_LIMIT
            | EXTRA_UPGRADE_CRATES
            | PHOBOS_ATTACH_EFFECT
            | BOT_SEATS
            | PHOBOS_ORE_SPAWNERS
            | PHOBOS_PIP_SCALE
            | PHOBOS_INSIGNIA
            | PHOBOS_JUMPJET_CLIMB
            | PER_FACTORY_QUEUES
            | PHOBOS_FALLING_DAMAGE
            | PHOBOS_ORE_GATHERING
            | PHOBOS_CRATE_IMPROVEMENTS
            | PHOBOS_HEAL_BASE_NO_SCATTER
            | PHOBOS_ALTERNATE_FLH_PORTS
            | PROJECTILE_PHOBOS_FIELDS
            | PHOBOS_MISSING_CAMEO
            | PHOBOS_VEINHOLE_WEEDS
            | PHOBOS_TEAM_CONSIDERED_AS
            | PHOBOS_PRONE_SPEED_AND_LAND_ONLY
            | PHOBOS_DESTROY_ANIM
            | PHOBOS_KEEP_TARGET_ON_MOVE
            | PHOBOS_PRONE_SPEED_AND_KEEP_TARGET
            | PHOBOS_DEPLOY_DIRECTION
            | ASTAR_CORRIDOR
            | MOVE_TOGETHER => BEFORE_ADAPTIVE,
            ADAPTIVE_COMMANDER | AI_BUILDING_QUEUE => BEFORE_CLASSIFIED_CAMEOS,
            CLASSIFIED_CAMEOS
            | PHOBOS_GRINDING_EXTRAS
            | PHOBOS_TERRAIN_ANIMATION
            | PHOBOS_CHRONO_TELEPORT => BEFORE_PLAN_ORDERS,
            PLAN_ORDERS
            | PHOBOS_TERRAIN_OBJECTS
            | PHOBOS_FACTORY_RESTRICTIONS
            | OVERLAY_IDS_ABOVE_A_BYTE
            | MODULE_ATTACH_ROUTINES
            | PHOBOS_TERRAIN_RADAR_COLOR
            | VERA_TEAM_COMMAND
            | PHOBOS_DROP_POD
            | PHOBOS_WEAPON_FIRING
            | PHOBOS_FIRING_ANIM
            | PHOBOS_WARHEAD_ANIM
            | KRATOS_ANIM_DAMAGE
            | PHOBOS_MIND_CONTROL_THREAT_DELAY
            | PHOBOS_PARASITE
            | PHOBOS_JUMPJET_OVERRIDES
            | PHOBOS_ANIM_WEAPON_ATTACH
            | PHOBOS_ANIM_CRATER_DETACHED_REPORT
            | PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED
            | PHOBOS_SHIELD_TRANSFER_STATE => &[],
            _ => &[
                ("WeaponSlot", "BunkerAir"),
                ADAPTIVE_PROFILE,
                CAMEO_CLASS,
                SCOPED_CAMEO,
                PLAN_WAYPOINT,
                PLAN_CONNECT_CELL,
                PLAN_CONNECT_OBJECT,
                PLAN_COMMIT,
            ],
        },
    })
}

fn validate_old_power_latches(snapshot: &GameSnapshot) -> Result<(), MigrationError> {
    if snapshot.sim.has_derelict_building() {
        return Err(MigrationError::InvalidBuildingPower);
    }
    Ok(())
}

/// Decode the entire historical world, then publish only the audited wire
/// changes. Older AlphaShapes belonged to Technos and never listened for
/// Anim expiry. Before alternate-theater art support, each retained image had
/// only its stock Arctic setting and latch. Keep both exactly as saved.
pub fn migrate(bytes: &mut Vec<u8>) -> Result<(), MigrationError> {
    // A failed earlier conversion can leave bombs decoded from its entity
    // caches in the thread-local compatibility map. Every conversion starts
    // from its own bytes, so drop that state before this decode can add to it.
    crate::sim::game_entity::clear_legacy_bomb_decode();
    crate::sim::game_entity::clear_legacy_miner_decode();
    crate::sim::game_entity::clear_legacy_slave_manager_decode();
    crate::sim::game_entity::clear_legacy_spawn_manager_decode();
    let target = snapshot_layout();
    if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION || target != KRATOS_AIRCRAFT_ATTITUDE
    {
        return Err(MigrationError::UnsupportedTarget(target));
    }

    let preamble = GameSnapshot::read_preamble(bytes)?;
    GameSnapshot::validate_version(preamble.envelope_version)?;
    if preamble.layout == target {
        return Err(MigrationError::AlreadyCurrent);
    }
    let previous = previous_layout(preamble.layout)
        .ok_or(MigrationError::UnsupportedSource(preamble.layout))?;
    GameSnapshot::read_compatible_header(bytes)?;

    let mut missing_fields = Vec::new();
    let mut removed_fields = Vec::new();
    let mut snapshot;
    {
        let (mut decoded, remainder): (GameSnapshot, _) =
            save_codec::deserialize_previous_with_removals(
                bytes,
                previous,
                &mut missing_fields,
                &mut removed_fields,
            )?;
        if !remainder.is_empty() {
            return Err(MigrationError::TrailingBytes);
        }
        // Manager stores came after commander orders. Only the first
        // manager-store layout predates the derelict power latch. Keep
        // the older branches explicit so later saves retain both flags.
        let legacy = previous.uses_legacy_entity_manager_caches();
        if (legacy && preamble.layout != DERELICT_POWER_LATCH)
            || preamble.layout == NPATCH_MANAGER_STORES
        {
            validate_old_power_latches(&decoded)?;
        }
        if legacy
            && !matches!(
                preamble.layout,
                COMMANDER_FACTORY_ORDERS
                    | COMMANDER_ORDERS_AND_NPATCH_SIDES
                    | RA2_BASE_DEFENSE
                    | DERELICT_POWER_LATCH
            )
            && decoded.sim.has_commander_ordered_factory()
        {
            return Err(MigrationError::InvalidFactoryCompletion);
        }
        GameSnapshot::validate_admitted(&mut decoded)?;
        let resources = decoded.require_player_resources()?;
        if preamble.layout == V0_3_8_AND_0_3_9 {
            for (id, entity) in decoded.sim.entities().iter_sorted() {
                if let Some(transit) = entity.low_bridge_tube_state()
                    && !valid_old_transit(*transit, resources.terrain())
                {
                    return Err(MigrationError::InvalidTunnelTransit(id));
                }
            }
        }
        snapshot = decoded;
    }

    let manager_block = if !previous.uses_legacy_entity_manager_caches() {
        Vec::new()
    } else {
        // The old entity caches are the only copies of the six manager records in
        // this save. Move them into their stores, then write the current block.
        let stores = ManagerStores::from_entity_caches(&snapshot.sim);
        stores.install(&mut snapshot.sim);
        snapshot.manager_stores = ManagerStores::capture(&snapshot.sim);
        save_codec::serialize(&snapshot.manager_stores)?
    };

    let target_preamble = save_codec::serialize(&GameSnapshotPreamble {
        layout: target,
        ..preamble
    })?;
    // Both edit lists are produced by the successful sequential decoder, in
    // wire order. Copy every surviving byte once, supplying the bytes each new
    // field read as and dropping the old manager caches, then append the
    // stores block.
    let added: usize = missing_fields.iter().map(|&(_, fill)| fill.len()).sum();
    let removed: usize = removed_fields.iter().map(|&(_, width)| width).sum();
    if missing_fields.iter().any(|&(offset, _)| {
        removed_fields
            .iter()
            .any(|&(start, width)| offset > start && offset < start + width)
    }) {
        return Err(MigrationError::OverlappingEdits);
    }
    missing_fields.sort_by_key(|&(offset, _)| offset);
    removed_fields.sort_by_key(|&(offset, _)| offset);
    let capacity = bytes
        .len()
        .checked_sub(removed)
        .and_then(|length| length.checked_add(added))
        .and_then(|length| length.checked_add(manager_block.len()))
        .ok_or(MigrationError::OverlappingEdits)?;
    let mut converted = Vec::with_capacity(capacity);
    let mut cursor = 0;
    let mut missing = missing_fields.iter().peekable();
    let mut removed = removed_fields.iter().peekable();
    loop {
        let next_missing = missing.peek().map_or(usize::MAX, |&&(offset, _)| offset);
        let next_removed = removed.peek().map_or(usize::MAX, |&&(offset, _)| offset);
        if next_missing == usize::MAX && next_removed == usize::MAX {
            break;
        }
        if next_missing <= next_removed {
            let &(offset, fill) = missing.next().expect("peeked missing field");
            converted.extend_from_slice(&bytes[cursor..offset]);
            converted.extend_from_slice(fill);
            cursor = offset;
        } else {
            let &(offset, width) = removed.next().expect("peeked removed field");
            converted.extend_from_slice(&bytes[cursor..offset]);
            cursor = offset + width;
        }
    }
    converted.extend_from_slice(&bytes[cursor..]);
    converted.extend_from_slice(&manager_block);
    converted
        .get_mut(..target_preamble.len())
        .ok_or(save_codec::Error::UnexpectedEnd)?
        .copy_from_slice(&target_preamble);
    *bytes = converted;
    Ok(())
}

/// Convert the world, then replace its variable-length browser description.
/// Keep all bytes following the metadata, including state the runtime resets
/// when a player loads the result.
pub fn migrate_named(mut bytes: Vec<u8>, description: &str) -> Result<Vec<u8>, MigrationError> {
    let tail = {
        let preamble = GameSnapshot::read_preamble(&bytes)?;
        GameSnapshot::validate_version(preamble.envelope_version)?;
        if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION
            || snapshot_layout() != KRATOS_AIRCRAFT_ATTITUDE
        {
            return Err(MigrationError::UnsupportedTarget(snapshot_layout()));
        }
        if preamble.layout == snapshot_layout() {
            return Err(MigrationError::AlreadyCurrent);
        }
        let previous = previous_layout(preamble.layout)
            .ok_or(MigrationError::UnsupportedSource(preamble.layout))?;
        let mut missing_fields = Vec::new();
        let mut removed_fields = Vec::new();
        let (_, tail) = save_codec::deserialize_previous_with_removals::<GameSnapshot>(
            &bytes,
            previous,
            &mut missing_fields,
            &mut removed_fields,
        )?;
        let body_len = bytes.len() - tail.len();
        bytes.split_off(body_len)
    };
    migrate(&mut bytes)?;
    let (mut header, world): (GameSnapshotHeader, _) =
        save_codec::deserialize_with_remainder(&bytes)?;
    let header_len = bytes.len() - world.len();
    header.description = description.to_owned();
    header.rules_hash = CONVERTED_RULES_HASH;
    let replacement = save_codec::serialize(&header)?;
    // A longer name needs only a few extra bytes, even for a very large world.
    bytes.reserve_exact(replacement.len().saturating_sub(header_len));
    bytes.splice(..header_len, replacement);
    bytes.extend_from_slice(&tail);
    Ok(bytes)
}

// v0.3.8 and v0.3.9's tube_word admitted only IDs 0..=127 and explicit
// nonempty paths. UnitClass::TubeMovement (0x007359F0) and its infantry
// counterpart (0x0051B350) still consume the same cursor and target XYZ.
// A blocked exit legitimately holds cursor == path length between turns.
fn valid_old_transit(
    state: crate::sim::movement::tube_movement::LowBridgeTubeMovementState,
    terrain: &crate::map::resolved_terrain::SavedTerrainTemplate,
) -> bool {
    state.tube_id().0 <= i8::MAX as u16
        && terrain.tube(state.tube_id()).is_some_and(|tube| {
            tube.source == crate::map::tube_facts::TubeSource::ExplicitMap
                && tube.path_len() > 0
                && usize::from(state.cursor()) <= tube.path_len()
        })
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests {
    use std::collections::BTreeSet;

    use super::*;
    use crate::sim::world::Simulation;

    const SHIELD_FIELDS: (&str, &[&str]) = (
        "ShieldState",
        &[
            "respawn_modifier",
            "self_healing_modifier",
            "idle_anim",
            "idle_anim_name",
        ],
    );
    const SHIELD_TIMER_FIELDS: (&str, &[&str]) = (
        "ShieldTimers",
        &["self_healing_wh_modifier", "respawn_wh_modifier"],
    );

    /// `fields` followed by the groups later writers added, so a test names
    /// only the fields the writer under test itself missed.
    fn then_weapon_firing(
        fields: &[(&'static str, &'static [&'static str])],
    ) -> Vec<(&'static str, &'static [&'static str])> {
        then_drop_pod(fields)
            .into_iter()
            .chain([
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ])
            .collect()
    }

    fn then_drop_pod(
        fields: &[(&'static str, &'static [&'static str])],
    ) -> Vec<(&'static str, &'static [&'static str])> {
        then_team_command(fields)
            .into_iter()
            .chain([
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
            ])
            .collect()
    }

    fn then_team_command(
        fields: &[(&'static str, &'static [&'static str])],
    ) -> Vec<(&'static str, &'static [&'static str])> {
        then_radar_color(fields)
            .into_iter()
            .chain([COMMANDER_TEAM_FIELD])
            .collect()
    }

    fn then_radar_color(
        fields: &[(&'static str, &'static [&'static str])],
    ) -> Vec<(&'static str, &'static [&'static str])> {
        then_factory_restrictions(fields)
            .into_iter()
            .chain([
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
            ])
            .collect()
    }

    fn then_factory_restrictions(
        fields: &[(&'static str, &'static [&'static str])],
    ) -> Vec<(&'static str, &'static [&'static str])> {
        [
            EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
            NON_MFB_FACTORIES_FIELD,
            PLANT_RESTRICTIONS_FIELD,
            RESTRICTED_PLANTS_FIELD,
        ]
        .into_iter()
        .chain(then_terrain_objects(fields))
        .collect()
    }

    fn then_terrain_objects(
        fields: &[(&'static str, &'static [&'static str])],
    ) -> Vec<(&'static str, &'static [&'static str])> {
        fields
            .iter()
            .copied()
            .chain([
                TERRAIN_OBJECT_TYPE_KEYS,
                TERRAIN_READ_KEYS,
                TERRAIN_OBJECT_CRUMBLING,
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
            ])
            .collect()
    }

    #[test]
    fn old_tunnel_cursor_may_wait_at_the_exit_but_not_pass_it() {
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_loader_clear_cell};
        use crate::map::tube_facts::{TubeFact, TubeId};
        use crate::sim::components::DriveCoord;
        use crate::sim::movement::tube_movement::LowBridgeTubeMovementState;

        let terrain = ResolvedTerrainGrid::from_cells_with_tubes(
            2,
            1,
            vec![test_loader_clear_cell(0, 0), test_loader_clear_cell(1, 0)],
            vec![TubeFact::explicit((0, 0), (1, 0), 2, vec![2])],
        )
        .capture_saved_template()
        .unwrap();
        let target = DriveCoord::cell(1, 0, 0);
        let state = |id, cursor| LowBridgeTubeMovementState::for_test(TubeId(id), cursor, target);
        assert!(valid_old_transit(state(0, 1), &terrain));
        assert!(!valid_old_transit(state(0, 2), &terrain));
        assert!(!valid_old_transit(state(1, 0), &terrain));
    }

    #[test]
    fn named_conversion_keeps_bytes_after_the_snapshot() {
        let source =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/main-5c39b4800.sav")
                .to_vec();
        let tail = source[source.len() - 48..].to_vec();
        let converted = migrate_named(source, "converted").unwrap();
        let (_, remainder) =
            save_codec::deserialize_with_remainder::<GameSnapshot>(&converted).unwrap();
        assert_eq!(remainder, tail);
    }

    #[test]
    fn anim_crater_detached_report_converts_zero_for_older_writers() {
        use crate::rules::native_processing::processed_type::AnimTypeReferences;

        let previous =
            previous_layout(PHOBOS_MIND_CONTROL_THREAT_DELAY).expect("the threat-delay writer");
        let references = AnimTypeReferences::default();
        let old = save_codec::serialize_previous(&references, &previous).unwrap();
        let current = save_codec::serialize(&references).unwrap();
        assert_eq!(current.len(), old.len() + 1);
        let mut missing = Vec::new();
        let (restored, rest): (AnimTypeReferences, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].1, &[0]);
        assert_eq!(restored, AnimTypeReferences::default());

        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/phobos-mind-control-threat-delay.sav",
            )
            .to_vec();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn mind_control_threat_delay_converts_zero_for_older_writers() {
        use crate::sim::capture_manager::MindControlLink;

        let previous = previous_layout(PHOBOS_JUMPJET_OVERRIDES).expect("the jumpjet writer");
        let link = MindControlLink::default();
        let old = save_codec::serialize_previous(&link, &previous).unwrap();
        let current = save_codec::serialize(&link).unwrap();
        assert_eq!(current.len(), old.len() + 4);
        let mut missing = Vec::new();
        let (restored, rest): (MindControlLink, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].1, &[0, 0, 0, 0]);
        assert_eq!(restored, MindControlLink::default());

        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/kratos-anim-damage.sav",
            )
            .to_vec();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn the_current_writer_layout_is_the_audited_migration_target() {
        assert_eq!(snapshot_layout(), KRATOS_AIRCRAFT_ATTITUDE);
        let shield_transfer = previous_layout(PHOBOS_SHIELD_TRANSFER_STATE)
            .expect("the shield transfer-state writer");
        assert!(shield_transfer.absent_fields.is_empty());
        assert!(shield_transfer.common_absent_fields.is_empty());
        assert_eq!(
            shield_transfer.always_absent_fields,
            [KRATOS_AIRCRAFT_ATTITUDE_FIELD]
        );
        assert!(shield_transfer.removed_fields.is_empty());
        assert!(shield_transfer.absent_variants.is_empty());
        let combined = previous_layout(PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED)
            .expect("the combined anim writer");
        assert!(combined.absent_fields.is_empty());
        assert!(combined.common_absent_fields.is_empty());
        assert_eq!(
            combined.always_absent_fields,
            [
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD
            ]
        );
        assert!(combined.removed_fields.is_empty());
        assert!(combined.absent_variants.is_empty());
        assert!(combined.absent_fills.iter().any(|&(owner, field, fill)| {
            (owner, field, fill) == ("ShieldState", "attached", SHIELD_ATTACHED_LEGACY)
        }));
        assert!(combined.absent_fills.iter().any(|&(owner, field, fill)| {
            (owner, field, fill) == ("Seldom", "saved_shield", NONE_OPTION)
        }));
        let crater_detached = previous_layout(PHOBOS_ANIM_CRATER_DETACHED_REPORT)
            .expect("the crater and detached-report writer");
        assert!(crater_detached.absent_fields.is_empty());
        assert!(crater_detached.common_absent_fields.is_empty());
        assert_eq!(
            crater_detached.always_absent_fields,
            [
                ANIM_PHOBOS_ATTACH_FIELDS,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD
            ]
        );
        assert!(crater_detached.removed_fields.is_empty());
        assert!(crater_detached.absent_variants.is_empty());
        let weapon_attach =
            previous_layout(PHOBOS_ANIM_WEAPON_ATTACH).expect("the anim weapon-attach writer");
        assert!(weapon_attach.absent_fields.is_empty());
        assert!(weapon_attach.common_absent_fields.is_empty());
        assert_eq!(
            weapon_attach.always_absent_fields,
            [
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD
            ]
        );
        assert!(weapon_attach.removed_fields.is_empty());
        assert!(weapon_attach.absent_variants.is_empty());
        let mind_control = previous_layout(PHOBOS_MIND_CONTROL_THREAT_DELAY)
            .expect("the mind-control threat-delay writer");
        assert!(mind_control.absent_fields.is_empty());
        assert!(mind_control.common_absent_fields.is_empty());
        assert_eq!(
            mind_control.always_absent_fields,
            [
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD
            ]
        );
        assert!(mind_control.removed_fields.is_empty());
        assert!(mind_control.absent_variants.is_empty());
        assert!(
            mind_control
                .absent_fills
                .iter()
                .any(|&(owner, field, fill)| {
                    (owner, field, fill)
                        == (
                            "AnimObject",
                            "phobos_firepower_mult",
                            ANIM_FIREPOWER_MULT_ONE,
                        )
                })
        );
        assert!(
            mind_control
                .absent_fills
                .iter()
                .any(|&(owner, field, fill)| {
                    (owner, field, fill)
                        == (
                            "AnimObject",
                            "phobos_attached_position",
                            ATTACHED_ANIM_POSITION_DEFAULT,
                        )
                })
        );
        assert!(
            mind_control
                .absent_fills
                .iter()
                .any(|&(owner, field, fill)| {
                    (owner, field, fill) == ("AnimTypeReferences", "detached_report", NONE_OPTION)
                })
        );
        let jumpjet =
            previous_layout(PHOBOS_JUMPJET_OVERRIDES).expect("the Jumpjet-overrides writer");
        assert!(jumpjet.absent_fields.is_empty());
        assert!(jumpjet.common_absent_fields.is_empty());
        assert_eq!(
            jumpjet.always_absent_fields,
            [
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD
            ]
        );
        assert!(jumpjet.removed_fields.is_empty());
        assert!(jumpjet.absent_variants.is_empty());
        let parasite = previous_layout(PHOBOS_PARASITE).expect("the parasite writer");
        assert!(parasite.absent_fields.is_empty());
        assert!(parasite.common_absent_fields.is_empty());
        assert_eq!(
            parasite.always_absent_fields,
            [
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(parasite.removed_fields.is_empty());
        assert!(parasite.absent_variants.is_empty());
        assert!(parasite.absent_fills.iter().any(|&(owner, field, fill)| {
            (owner, field, fill) == ("ProcessedType", "warhead_jumpjet", JUMPJET_DEFAULT_READ)
        }));
        let kratos = previous_layout(KRATOS_ANIM_DAMAGE).expect("the kratos writer");
        assert!(kratos.absent_fields.is_empty());
        assert!(kratos.common_absent_fields.is_empty());
        assert_eq!(
            kratos.always_absent_fields,
            [
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(kratos.removed_fields.is_empty());
        assert!(kratos.absent_variants.is_empty());
        let warhead_anim = previous_layout(PHOBOS_WARHEAD_ANIM).expect("the warhead-anim writer");
        assert!(warhead_anim.absent_fields.is_empty());
        assert!(warhead_anim.common_absent_fields.is_empty());
        assert_eq!(
            warhead_anim.always_absent_fields,
            [
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(warhead_anim.removed_fields.is_empty());
        assert!(warhead_anim.absent_variants.is_empty());
        let firing_anim = previous_layout(PHOBOS_FIRING_ANIM).expect("the firing-anim writer");
        assert!(firing_anim.absent_fields.is_empty());
        assert!(firing_anim.common_absent_fields.is_empty());
        assert_eq!(
            firing_anim.always_absent_fields,
            [
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(firing_anim.removed_fields.is_empty());
        assert!(firing_anim.absent_variants.is_empty());
        let weapon_firing =
            previous_layout(PHOBOS_WEAPON_FIRING).expect("the weapon-firing writer");
        assert!(weapon_firing.absent_fields.is_empty());
        assert!(weapon_firing.common_absent_fields.is_empty());
        assert_eq!(
            weapon_firing.always_absent_fields,
            [
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(weapon_firing.removed_fields.is_empty());
        assert!(weapon_firing.absent_variants.is_empty());
        let drop_pod = previous_layout(PHOBOS_DROP_POD).expect("the drop-pod writer");
        assert!(drop_pod.absent_fields.is_empty());
        assert!(drop_pod.common_absent_fields.is_empty());
        assert_eq!(
            drop_pod.always_absent_fields,
            [
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(drop_pod.removed_fields.is_empty());
        assert!(drop_pod.absent_variants.is_empty());
        let team_command = previous_layout(VERA_TEAM_COMMAND).expect("the team-command writer");
        assert!(team_command.absent_fields.is_empty());
        assert!(team_command.common_absent_fields.is_empty());
        assert_eq!(
            team_command.always_absent_fields,
            [
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(team_command.removed_fields.is_empty());
        assert!(team_command.absent_variants.is_empty());
        let radar_color =
            previous_layout(PHOBOS_TERRAIN_RADAR_COLOR).expect("the terrain-radar-color writer");
        assert!(radar_color.absent_fields.is_empty());
        assert!(radar_color.common_absent_fields.is_empty());
        assert_eq!(
            radar_color.always_absent_fields,
            [
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(radar_color.removed_fields.is_empty());
        assert!(radar_color.absent_variants.is_empty());
        let attach_routines =
            previous_layout(MODULE_ATTACH_ROUTINES).expect("the attach-routines writer");
        assert!(attach_routines.absent_fields.is_empty());
        assert!(attach_routines.common_absent_fields.is_empty());
        assert_eq!(
            attach_routines.always_absent_fields,
            [
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(attach_routines.removed_fields.is_empty());
        assert!(attach_routines.absent_variants.is_empty());
        let previous = previous_layout(PHOBOS_GRINDING_EXTRAS).expect("the grinder-extras writer");
        assert_eq!(
            previous.always_absent_fields,
            then_weapon_firing(&[
                WARP_IN_EXTRA_DELAY_FIELD,
                TERRAIN_EXTENSION_FIELDS,
                TERRAIN_ANIMATION_STATE_FIELDS,
            ])
        );
        let landed =
            previous_layout(PHOBOS_TERRAIN_ANIMATION).expect("the terrain-animation writer");
        assert!(landed.absent_fields.is_empty());
        assert!(landed.common_absent_fields.is_empty());
        assert_eq!(
            landed.always_absent_fields,
            then_weapon_firing(&[WARP_IN_EXTRA_DELAY_FIELD])
        );
        assert!(landed.removed_fields.is_empty());
        assert_eq!(landed.absent_variants, BEFORE_PLAN_ORDERS);
        let terrain_objects =
            previous_layout(PHOBOS_TERRAIN_OBJECTS).expect("the terrain-objects writer");
        assert_eq!(
            terrain_objects.always_absent_fields,
            [
                EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD,
                NON_MFB_FACTORIES_FIELD,
                PLANT_RESTRICTIONS_FIELD,
                RESTRICTED_PLANTS_FIELD,
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(terrain_objects.removed_fields.is_empty());
        let orders = previous_layout(PLAN_ORDERS).expect("the plan-orders writer");
        assert!(orders.absent_fields.is_empty());
        assert!(orders.common_absent_fields.is_empty());
        assert_eq!(orders.always_absent_fields, then_weapon_firing(&[]));
        assert!(orders.removed_fields.is_empty());
        assert!(orders.absent_variants.is_empty());
        let restrictions =
            previous_layout(PHOBOS_FACTORY_RESTRICTIONS).expect("the factory-restrictions writer");
        assert!(restrictions.absent_fields.is_empty());
        assert!(restrictions.common_absent_fields.is_empty());
        assert_eq!(
            restrictions.always_absent_fields,
            [
                OVERLAY_HIGH_FIELD,
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(restrictions.removed_fields.is_empty());
        assert!(restrictions.absent_variants.is_empty());
        let wide_overlays =
            previous_layout(OVERLAY_IDS_ABOVE_A_BYTE).expect("the overlay-id writer");
        assert!(wide_overlays.absent_fields.is_empty());
        assert!(wide_overlays.common_absent_fields.is_empty());
        assert_eq!(
            wide_overlays.always_absent_fields,
            [
                HELD_ROUTINES,
                TERRAIN_MINIMAP_COLOR_TYPE,
                TERRAIN_MINIMAP_COLOR_READ,
                TERRAIN_MINIMAP_COLOR_OBJECT,
                TERRAIN_MINIMAP_COLOR_CELL,
                COMMANDER_TEAM_FIELD,
                DROP_POD_START_FRAME_FIELD,
                PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD,
                CHARGE_TURRET_TIMER_FIELD,
                SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD,
                ANIM_FIRING_ANIM_FIELD,
                SELDOM_WARHEAD_ANIM_INTERVAL_FIELD,
                WARHEAD_ANIM_RUNTIME_FIELD,
                ANIM_KRATOS_DAMAGE_FIELDS,
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(wide_overlays.removed_fields.is_empty());
        assert!(wide_overlays.absent_variants.is_empty());
    }

    #[test]
    fn kratos_writer_converts_with_default_parasite_state_and_current_round_trip_keeps_it() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
        use crate::rules::phobos_crit::AffectedTarget;
        use crate::rules::ruleset::RuleSet;

        let previous = previous_layout(KRATOS_ANIM_DAMAGE).expect("the kratos writer");
        assert!(previous.absent_fields.is_empty());
        assert!(previous.common_absent_fields.is_empty());
        assert_eq!(
            previous.always_absent_fields,
            [
                PROCESSED_TYPE_WARHEAD_PARASITE,
                NATIVE_RULES_PARASITE_FIELDS,
                PROCESSED_TYPE_WARHEAD_JUMPJET,
                ANIM_PHOBOS_ATTACH_FIELDS,
                MIND_CONTROL_THREAT_FRAME_FIELD,
                ANIM_DETACHED_REPORT_FIELD,
                SHIELD_ATTACHED_FIELD,
                SELDOM_SAVED_SHIELD_FIELD,
                KRATOS_AIRCRAFT_ATTITUDE_FIELD,
            ]
        );
        assert!(previous.absent_fills.iter().any(|&(owner, field, fill)| {
            (owner, field, fill) == ("ProcessedType", "warhead_parasite", PARASITE_DEFAULT_READ)
        }));
        let processed = RulesLayerStack::new(IniFile::from_str("[Warheads]\n0=WH\n[WH]\n"))
            .process_with_fixed_art(&IniFile::from_str(""))
            .unwrap();
        let old = save_codec::serialize_previous(&processed, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert!(
            missing
                .iter()
                .any(|&(_, bytes)| bytes == PARASITE_DEFAULT_READ),
            "the absent parasite read state inserts its constructor fill"
        );
        let rules = RuleSet::from_processed_rules(&decoded).unwrap();
        assert!(!rules.combat_damage.parasite_disable_particle_system);
        assert_eq!(rules.general.parasite_grapple_anim, None);
        let warhead = rules.warhead("WH").unwrap();
        assert_eq!(warhead.parasite_culling_target(), AffectedTarget::INFANTRY);
        assert_eq!(
            rules.parasite_culling_target_for(warhead),
            AffectedTarget::INFANTRY
        );

        let configured = RulesLayerStack::new(IniFile::from_str(
            "[Warheads]\n0=WH\n[WH]\nParasite.CullingTarget=units\n",
        ))
        .process_with_fixed_art(&IniFile::from_str(""))
        .unwrap();
        let current = save_codec::serialize(&configured).unwrap();
        let (restored, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_with_remainder(&current).unwrap();
        assert!(rest.is_empty());
        let restored = RuleSet::from_processed_rules(&restored).unwrap();
        assert_eq!(
            restored.warhead("WH").unwrap().parasite_culling_target(),
            AffectedTarget::UNIT,
            "the current writer round-trips the retained parasite state"
        );
    }

    #[test]
    fn jumpjet_overrides_round_trip_through_current_processed_rules() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let configured = RulesLayerStack::new(IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [Warheads]\n0=WH\n[WH]\nIsLocomotor=yes\nLocomotor=Jumpjet\n\
             JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
             JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
             JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n",
        ))
        .process_with_fixed_art(&IniFile::from_str(""))
        .unwrap();
        let current = save_codec::serialize(&configured).unwrap();
        let (restored, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_with_remainder(&current).unwrap();
        assert!(rest.is_empty());
        let rules = RuleSet::from_processed_rules(&restored).unwrap();
        let override_ = rules.warhead("WH").unwrap().jumpjet_override;
        let values = (
            override_.turn_rate,
            override_.speed,
            override_.climb,
            override_.crash,
            override_.height,
            override_.accel,
            override_.wobbles,
            override_.no_wobbles,
            override_.deviation,
        );
        assert_eq!(
            values,
            (
                Some(9),
                Some(33),
                Some(7.5),
                Some(11.0),
                Some(900),
                Some(3.5),
                Some(0.5),
                Some(true),
                Some(77),
            ),
            "the current writer round-trips all nine retained Jumpjet override fields"
        );
    }

    #[test]
    fn terrain_radar_color_converts_with_empty_commander_team_state() {
        use crate::sim::commander_state::{CommanderState, TeamCoordState};

        let previous =
            previous_layout(PHOBOS_TERRAIN_RADAR_COLOR).expect("the terrain-radar-color writer");
        let empty = CommanderState::default();
        let old = save_codec::serialize_previous(&empty, &previous).unwrap();
        let current = save_codec::serialize(&empty).unwrap();
        assert_eq!(current.len(), old.len() + 2);
        let mut missing = Vec::new();
        let (restored, rest): (CommanderState, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].1, &[0, 0]);
        assert_eq!(restored.team, TeamCoordState::default());

        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/phobos-terrain-radar-color.sav",
            )
            .to_vec();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn team_command_converts_with_zero_drop_pod_start_frame() {
        use vera20k_sim_world::sim::superweapon::DropPodFlight;

        let previous = previous_layout(VERA_TEAM_COMMAND).expect("the team-command writer");
        let pod = DropPodFlight::default();
        let old = save_codec::serialize_previous(&pod, &previous).unwrap();
        let current = save_codec::serialize(&pod).unwrap();
        assert_eq!(current.len(), old.len() + 4);
        let mut missing = Vec::new();
        let (restored, rest): (DropPodFlight, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].1, &[0, 0, 0, 0]);
        assert_eq!(restored, DropPodFlight::default());

        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/vera-team-command.sav",
            )
            .to_vec();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn saved_cells_keep_overlay_ids_above_a_byte() {
        use crate::sim::intern::InternedId;
        use crate::sim::overlay_grid::OverlayCell;

        let one_byte = previous_layout(PHOBOS_FACTORY_RESTRICTIONS).unwrap();
        let cell = |id| OverlayCell {
            overlay_id: id,
            overlay_data: 7,
            wall_owner: Some(InternedId::default()),
            rubble_building_type: None,
        };

        for id in [None, Some(0), Some(254), Some(255), Some(300), Some(0xFFFE)] {
            let saved = save_codec::serialize(&cell(id)).unwrap();
            assert_eq!(
                save_codec::deserialize::<OverlayCell>(&saved).unwrap(),
                cell(id),
                "id {id:?} round trip"
            );
        }
        assert!(
            save_codec::serialize(&cell(Some(crate::rules::overlay_types::NO_OVERLAY_ID))).is_err(),
            "the no-overlay sentinel is not a stored id"
        );

        // A writer that stored one byte converts by gaining one zero high byte:
        // its ids are 0..=254, so the high byte is always the same.
        for id in [None, Some(0), Some(254)] {
            let old = save_codec::serialize_previous(&cell(id), &one_byte).unwrap();
            let current = save_codec::serialize(&cell(id)).unwrap();
            assert_eq!(current.len(), old.len() + 1, "one high byte for {id:?}");
            let mut missing = Vec::new();
            let (decoded, rest) =
                save_codec::deserialize_previous::<OverlayCell>(&old, one_byte, &mut missing)
                    .unwrap();
            assert!(rest.is_empty());
            assert_eq!(decoded, cell(id), "converted id {id:?}");
            assert_eq!(missing.len(), 1, "the high byte reads as zero for {id:?}");
        }
    }

    #[test]
    fn chrono_teleport_saves_keep_their_orders_and_cannot_claim_plan_orders() {
        use crate::sim::ext_state::order_types::{OrderCommand, PendingOrder, WaypointCommand};

        let previous = previous_layout(PHOBOS_CHRONO_TELEPORT).expect("the chrono-teleport writer");
        assert!(previous.absent_fields.is_empty());
        assert!(previous.common_absent_fields.is_empty());
        assert_eq!(previous.always_absent_fields, then_weapon_firing(&[]));
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_PLAN_ORDERS);
        let order = |command| PendingOrder {
            house: 1,
            frame: 30,
            command,
            units: vec![7],
        };
        // The last tag that writer had still reads with its payload.
        let taken = order(OrderCommand::TakeProduct(3));
        let bytes = save_codec::serialize(&taken).unwrap();
        let (read, tail) =
            save_codec::deserialize_previous::<PendingOrder>(&bytes, previous, &mut Vec::new())
                .unwrap();
        assert_eq!(read, taken);
        assert!(tail.is_empty());
        for command in [
            OrderCommand::PlanWaypoint(WaypointCommand::Move(4, 5)),
            OrderCommand::PlanConnectCell(4, 5),
            OrderCommand::PlanConnectObject(9),
            OrderCommand::PlanCommit,
        ] {
            let bytes = save_codec::serialize(&order(command)).unwrap();
            assert!(
                save_codec::deserialize_previous::<PendingOrder>(&bytes, previous, &mut Vec::new())
                    .is_err()
            );
        }
        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/phobos-chrono-teleport.sav",
            )
            .to_vec();
            let original = bytes.clone();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            // This writer's overlay high byte and terrain radar defaults sit
            // inside the converted world, so the body grows by their bytes;
            // every other byte the chrono save played stays where it was, and
            // the conversion still restores its world.
            assert!(bytes.len() > original.len());
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn wide_overlay_ids_converts_with_empty_held_routines_and_round_trips() {
        use crate::sim::ext_state::ModuleSource;
        use crate::sim::ext_state::held::ActionHeld;
        use crate::sim::ext_state::routines::{
            HeldRoutine, RoutineKind, RoutineLastGoal, RoutineParams, RoutinePhase, RoutineStage,
        };

        let previous = previous_layout(OVERLAY_IDS_ABOVE_A_BYTE).expect("the overlay-id writer");
        let empty = ActionHeld::default();
        let old = save_codec::serialize_previous(&empty, &previous).unwrap();
        let current = save_codec::serialize(&empty).unwrap();
        assert_eq!(current.len(), old.len() + EMPTY_MAP.len());
        let mut missing = Vec::new();
        let (restored, rest): (ActionHeld, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].1, EMPTY_MAP);
        assert_eq!(restored, empty);

        // Non-empty attached routine survives full current-layout round-trip.
        let mut with_routine = ActionHeld::default();
        let mut routine = HeldRoutine::new(
            RoutineKind::Kite,
            ModuleSource::Bot(1),
            2,
            RoutineParams {
                health_floor: 300,
                standoff_cells: 4,
                radius_cells: 10,
                hold_frames: 15,
            },
            RoutinePhase {
                stage: RoutineStage::Reload,
                wait: 7,
                target: Some(99),
                post: Some((12, 14)),
                wave: 3,
                last_goal: Some(RoutineLastGoal::Attack(99)),
                last_cell: Some((10, 10)),
                stalls: 2,
                last_ammo: 4,
            },
        );
        routine.refusals = 1;
        assert!(with_routine.attach_routine(42, routine));
        let encoded = save_codec::serialize(&with_routine).unwrap();
        let decoded: ActionHeld = save_codec::deserialize(&encoded).unwrap();
        assert_eq!(decoded, with_routine);

        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/wide-overlay-ids.sav",
            )
            .to_vec();
            let original_len = bytes.len();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            // Eight bytes of empty attached-routine map, eight bytes of empty
            // warhead-animation runtime map, plus the radar color's four
            // Option fields over this fixture's saved terrain types and cells, plus
            // the twelve absent Option fields of a saved processed type's DropPod
            // overrides, the four-byte parasite default read state and the
            // nine-byte jumpjet override default read state on that type, the
            // two zeroed parasite rules scalars, and the one-byte `None` tag of
            // that type's detached anim report.
            assert_eq!(
                bytes.len(),
                original_len
                    + 2 * EMPTY_MAP.len()
                    + 9
                    + 12
                    + PARASITE_DEFAULT_READ.len()
                    + JUMPJET_DEFAULT_READ.len()
                    + 2
                    + NONE_OPTION.len()
            );
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn the_classified_cameos_writer_converts_to_the_current_layout() {
        let previous = previous_layout(CLASSIFIED_CAMEOS).expect("the classified-cameos writer");
        assert!(previous.absent_fields.is_empty());
        assert!(previous.common_absent_fields.is_empty());
        assert_eq!(
            previous.always_absent_fields,
            then_weapon_firing(&[
                WARP_IN_EXTRA_DELAY_FIELD,
                GRINDING_WEAPON_FIELD,
                TERRAIN_EXTENSION_FIELDS,
                TERRAIN_ANIMATION_STATE_FIELDS,
            ])
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_PLAN_ORDERS);

        let source =
            crate::test_fixture::bytes("tools/save_compatibility/fixtures/classified-cameos.sav")
                .to_vec();
        let converted = migrate_named(source, "converted").unwrap();
        assert_eq!(
            GameSnapshot::read_header(&converted).unwrap().layout,
            KRATOS_AIRCRAFT_ATTITUDE
        );
    }

    #[test]
    fn the_adaptive_commander_writer_lacks_the_ai_building_tail() {
        let previous = previous_layout(ADAPTIVE_COMMANDER).expect("the adaptive-commander writer");
        assert_eq!(previous.absent_fields, &[]);
        assert_eq!(
            previous.always_absent_fields,
            then_weapon_firing(&[
                WARP_IN_EXTRA_DELAY_FIELD,
                AI_BUILDING_QUEUE_FIELDS,
                GRINDING_WEAPON_FIELD,
                TERRAIN_EXTENSION_FIELDS,
                TERRAIN_ANIMATION_STATE_FIELDS,
            ])
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_CLASSIFIED_CAMEOS);
    }

    #[test]
    fn ai_building_queue_saves_keep_the_old_tags_and_cannot_claim_new_orders() {
        use crate::sim::command::{Command, ProductionEvent};
        use crate::sim::production::ProductionCategory;
        use crate::sim::snapshot::SavedCameoId;

        let previous = previous_layout(AI_BUILDING_QUEUE).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert!(previous.common_absent_fields.is_empty());
        assert!(previous.removed_fields.is_empty());
        assert_eq!(
            previous.always_absent_fields,
            then_weapon_firing(&[
                WARP_IN_EXTRA_DELAY_FIELD,
                GRINDING_WEAPON_FIELD,
                TERRAIN_EXTENSION_FIELDS,
                TERRAIN_ANIMATION_STATE_FIELDS,
            ])
        );
        assert_eq!(previous.absent_variants, BEFORE_CLASSIFIED_CAMEOS);
        let id = crate::sim::intern::InternedId::default();
        for cameo in [SavedCameoId::Object(id), SavedCameoId::SuperWeapon(id)] {
            let bytes = save_codec::serialize(&cameo).unwrap();
            let (read, tail) =
                save_codec::deserialize_previous::<SavedCameoId>(&bytes, previous, &mut Vec::new())
                    .unwrap();
            assert_eq!(read, cameo);
            assert!(tail.is_empty());
        }
        let category = ProductionCategory::Vehicle;
        let typed = SavedCameoId::ClassifiedObject(category.build_type(id));
        let order = Command::CameoAtFactory {
            type_id: id,
            category,
            event: ProductionEvent::Produce,
            scope_buildings: vec![5],
            repeat: false,
        };
        let bytes = save_codec::serialize(&typed).unwrap();
        assert!(
            save_codec::deserialize_previous::<SavedCameoId>(&bytes, previous, &mut Vec::new(),)
                .is_err()
        );
        let bytes = save_codec::serialize(&order).unwrap();
        assert!(
            save_codec::deserialize_previous::<Command>(&bytes, previous, &mut Vec::new(),)
                .is_err()
        );
        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/ai-building-queue.sav",
            )
            .to_vec();
            migrate(&mut bytes).unwrap();
            let header = GameSnapshot::read_header(&bytes).unwrap();
            assert_eq!(header.layout, KRATOS_AIRCRAFT_ATTITUDE);
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn the_ai_queue_writer_converts_with_zero_grinder_weapon_state() {
        // The runtime owns GrindingWeaponState; its wire shape is the two
        // serialized fields a previous layout has to fill.
        #[derive(
            Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize,
        )]
        struct GrindingWeaponStateProbe {
            last_fired_frame: i64,
            accumulated_credits: i32,
        }

        let previous = previous_layout(AI_BUILDING_QUEUE).expect("the AI-queue writer");
        assert_eq!(previous.absent_fields, &[]);
        assert_eq!(previous.common_absent_fields, &[]);
        assert_eq!(
            previous.always_absent_fields,
            then_weapon_firing(&[
                WARP_IN_EXTRA_DELAY_FIELD,
                GRINDING_WEAPON_FIELD,
                TERRAIN_EXTENSION_FIELDS,
                TERRAIN_ANIMATION_STATE_FIELDS,
            ])
        );
        assert_eq!(
            save_codec::serialize(&GrindingWeaponStateProbe::default()).unwrap(),
            GRINDING_WEAPON_ZERO
        );

        let state = GrindingWeaponStateProbe {
            last_fired_frame: 100,
            accumulated_credits: 50,
        };
        assert_eq!(
            save_codec::serialize(&state).unwrap(),
            [100, 0, 0, 0, 0, 0, 0, 0, 50, 0, 0, 0]
        );
        assert!(previous.absent_fills.contains(&(
            "BuildingPart",
            "grinding_weapon",
            GRINDING_WEAPON_ZERO
        )));
    }

    #[test]
    fn old_path_batches_keep_their_turns_and_start_without_corridor_orders() {
        use crate::sim::movement::path_batch::PathBatch;
        let previous = previous_layout(PHOBOS_DEPLOY_DIRECTION).unwrap();
        assert_eq!(
            previous.common_absent_fields,
            &[PATH_BATCH_ORDERS, ARMY_STRATEGY]
        );

        // The frozen skirmish can have no batch. Exercise a present one
        // with a following field so a misplaced fill cannot pass unnoticed.
        let batch = (Some(PathBatch::default()), 729_u64);
        let current = save_codec::serialize(&batch).unwrap();
        for (writer, fields) in [(PHOBOS_DEPLOY_DIRECTION, 3), (ASTAR_CORRIDOR, 1)] {
            let previous = previous_layout(writer).unwrap();
            let old = save_codec::serialize_previous(&batch, &previous).unwrap();
            assert_eq!(current.len(), old.len() + fields * EMPTY_MAP.len());
            let mut missing = Vec::new();
            let (resumed, rest): ((Option<PathBatch>, u64), _) =
                save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
            assert!(rest.is_empty());
            assert_eq!(missing.len(), fields);
            assert!(missing.iter().all(|&(_, bytes)| bytes == EMPTY_MAP));
            assert_eq!(save_codec::serialize(&resumed).unwrap(), current);
        }
    }

    #[test]
    fn the_considered_as_writer_converts_the_previous_layout() {
        let previous = previous_layout(PHOBOS_VEINHOLE_WEEDS).expect("the veinhole writer");
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
        crate::test_fixture::on_game_stack(|| {
            let mut current = super::super::storage::decode(crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
            ))
            .unwrap();
            migrate(&mut current).unwrap();
            assert_eq!(
                GameSnapshot::read_preamble(&current).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            let _: GameSnapshot = save_codec::deserialize(&current).unwrap();
            GameSnapshot::load_with_resources(&current).unwrap();
        });
    }

    #[test]
    fn the_considered_as_writer_converts_the_timer_scheme_to_five() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};

        let previous =
            previous_layout(PHOBOS_TEAM_CONSIDERED_AS).expect("the considered-as writer");
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );
        let processed = RulesLayerStack::new(IniFile::from_str(
            "[AudioVisual]\nTimerBlinkColorScheme=7\n\
             [VehicleTypes]\n0=T\n[T]\nImage=A\n",
        ))
        .process_with_fixed_art(&IniFile::from_str("[A]\n"))
        .unwrap();
        let old = save_codec::serialize_previous(&processed, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert!(
            missing
                .iter()
                .any(|&(_, bytes)| bytes == TIMER_BLINK_COLOR_FIVE),
            "the timer field is absent"
        );
        assert_eq!(decoded.timer_blink_color_scheme(), 5);
    }

    /// The prone-speed writer predates the optional DestroyAnim.Random answer
    /// and this branch's keep-target latch.
    #[test]
    fn the_prone_speed_writer_lacks_the_destroy_anim_and_keep_answers() {
        let previous =
            previous_layout(PHOBOS_PRONE_SPEED_AND_LAND_ONLY).expect("the prone-speed writer");
        assert_eq!(
            previous.common_absent_fields,
            &[
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );
    }

    /// An old world leaves the optional answer unset, so the General answer
    /// keeps deciding.
    #[test]
    fn the_prone_speed_writer_converts_destroy_anim_random_to_none() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let previous =
            previous_layout(PHOBOS_PRONE_SPEED_AND_LAND_ONLY).expect("the prone-speed writer");
        let processed = RulesLayerStack::new(IniFile::from_str(
            "[General]\nDestroyAnim.Random=no\n\
             [VehicleTypes]\n0=T\n[T]\nImage=A\n",
        ))
        .process_with_fixed_art(&IniFile::from_str("[A]\n"))
        .unwrap();
        let old = save_codec::serialize_previous(&processed, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        let rules = RuleSet::from_processed_rules(&decoded).unwrap();
        assert_eq!(
            rules.object("T").unwrap().phobos_destroy_anim_random,
            None,
            "an absent per-type answer follows [General]"
        );
        assert!(
            !rules.phobos_globals.destroy_anim_random,
            "the saved General answer still decides"
        );
    }

    /// The timer-blink writer lacks the ART image answer for the land-only
    /// secondary sequences and the keep-target latch. Its infantry convert
    /// with none, so the `[General]` answer those matches played keeps deciding,
    /// while the saved rules text keeps the prone multiplier; its units
    /// convert with the latch clear.
    #[test]
    fn the_timer_writer_lacks_the_land_only_image_answer() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let previous = previous_layout(PHOBOS_TIMER_BLINK_COLOR).expect("the timer writer");
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );
        let processed = RulesLayerStack::new(IniFile::from_str(
            "[General]\nProneSpeed.Crawls=0.5\n\
             [InfantryTypes]\n0=E1\n[E1]\nImage=A\nProneSpeed=0.75\n",
        ))
        .process_with_fixed_art(&IniFile::from_str(
            "[A]\nCrawls=no\nSecondaryFireSequenceLandOnly=no\n",
        ))
        .unwrap();
        let before = RuleSet::from_processed_rules(&processed).unwrap();
        let ty = before.object("E1").unwrap();
        assert_eq!(before.prone_speed_for(ty), Some(f64::from(0.75_f32)));
        assert!(!before.secondary_fire_sequence_land_only_for(ty));
        let old = save_codec::serialize_previous(&processed, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert!(
            !missing.is_empty(),
            "each infantry image gains the answer absent"
        );
        assert!(
            missing.iter().all(|&(_, bytes)| {
                bytes == NONE_OPTION
                    || bytes == EMPTY_MAP
                    || bytes == [1]
                    || bytes == [0; 12]
                    || bytes == PARASITE_DEFAULT_READ
                    || bytes == JUMPJET_DEFAULT_READ
            }),
            "the image answer and the keep-target latch convert as all-zero bytes; \
             the deployment list converts empty, the two deployment answers that \
             default to yes convert as one, the absent DropPod overrides convert \
             as twelve unset Option tags, the parasite state converts with \
             its infantry culling default, and the jumpjet override state \
             converts with all nine overrides unset"
        );
        let rules = RuleSet::from_processed_rules(&decoded).unwrap();
        let ty = rules.object("E1").unwrap();
        assert_eq!(ty.secondary_fire_sequence_land_only(), None);
        assert_eq!(
            rules.prone_speed_for(ty),
            Some(f64::from(0.75_f32)),
            "the saved rules text keeps the prone multiplier"
        );
        assert!(
            rules.secondary_fire_sequence_land_only_for(ty),
            "the converted image defers to the General answer, which defaults true"
        );
    }

    #[test]
    fn an_older_world_converts_projectile_fields_to_stock_defaults() {
        let previous = previous_layout(PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE).unwrap();

        let policy = crate::sim::projectile::ProjectileCollisionPolicy::NONE;
        let old = save_codec::serialize_previous(&policy, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (crate::sim::projectile::ProjectileCollisionPolicy, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(decoded.gravity, None);

        let payload = crate::sim::projectile::ProjectilePayload::new(
            1,
            crate::sim::intern::InternedId::default(),
            None,
            false,
        );
        let old = save_codec::serialize_previous(&payload, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (crate::sim::projectile::ProjectilePayload, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(
            decoded.firepower_multiplier(),
            crate::util::native_x87::NativeF64Bits::ONE
        );
    }

    /// The merged crate/heal writer has no `MissingCameo` field. A save it
    /// wrote converts to the stock `XXICON.SHP` through the migration fill,
    /// because a zero-length string would otherwise clear the name.
    #[test]
    fn the_merged_writer_converts_missing_cameo_to_the_stock_name() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
        use crate::rules::ruleset::{DEFAULT_MISSING_CAMEO, RuleSet};

        let previous = previous_layout(PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );
        assert_eq!(
            save_codec::serialize(&DEFAULT_MISSING_CAMEO.to_owned()).unwrap(),
            MISSING_CAMEO_DEFAULT
        );

        let processed = RulesLayerStack::new(IniFile::from_str(
            "[AudioVisual]\nMissingCameo=OLD.SHP\n\
             [VehicleTypes]\n0=T\n[T]\nImage=A\n",
        ))
        .process_with_fixed_art(&IniFile::from_str("[A]\n"))
        .unwrap();
        assert_eq!(
            RuleSet::from_processed_rules(&processed)
                .unwrap()
                .missing_cameo(),
            "OLD.SHP"
        );
        let old = save_codec::serialize_previous(&processed, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert!(!missing.is_empty(), "the field is absent from this writer");
        assert_eq!(
            RuleSet::from_processed_rules(&decoded)
                .unwrap()
                .missing_cameo(),
            DEFAULT_MISSING_CAMEO
        );
    }

    #[test]
    fn the_previous_sidebar_writer_lacks_the_collapse_flag_and_converts_expanded() {
        let previous = previous_layout(PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES).unwrap();
        assert_eq!(
            previous.absent_fields,
            &[
                ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
                ("HouseClaim", &["by_bot", "bot_seat"][..]),
                ("SavedSlot", &["name"][..]),
                SHIELD_FIELDS,
                SHIELD_TIMER_FIELDS,
            ]
        );
        assert!(
            previous
                .absent_fills
                .iter()
                .any(|&(owner, field, fill)| owner == "SavedSidebarOrder"
                    && field == "sw_sidebar_expanded"
                    && fill == &[1])
        );

        let order = crate::sim::snapshot::SavedSidebarOrder::new(
            crate::sim::intern::InternedId::from_index(1),
            std::array::from_fn(|_| Vec::new()),
        )
        .with_sw_sidebar_expanded(false);
        let old = save_codec::serialize_previous(&order, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (crate::sim::snapshot::SavedSidebarOrder, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert!(decoded.sw_sidebar_expanded());
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].1, &[1]);
    }

    #[test]
    fn the_previous_bot_seats_writer_lacks_only_the_shield_windows() {
        let previous = previous_layout(BOT_SEATS).unwrap();
        assert_eq!(
            previous.absent_fields,
            &[SHIELD_FIELDS, SHIELD_TIMER_FIELDS]
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    }

    #[test]
    fn the_shields_writer_lacks_the_later_extensions() {
        let previous = previous_layout(PHOBOS_SHIELDS).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                TERRAIN_READ_SPAWNER,
                WEED_STORAGE,
                PROCESSED_TYPE_INSIGNIA,
                CRASH_ROT,
                PER_FACTORY_DEMAND,
                ON_PARACHUTED,
                PROCESSED_TYPE_ORE_GATHERING,
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );

        let state = crate::rules::terrain_object_type::TerrainTypeReadState::new();
        let old = save_codec::serialize_previous(&state, &previous).unwrap();
        let mut missing = Vec::new();
        let (_decoded, rest): (crate::rules::terrain_object_type::TerrainTypeReadState, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(
            missing.len(),
            6,
            "the two earlier extensions and the four terrain keys are absent"
        );
        assert_eq!(missing[0].1, PHOBOS_SPAWNER_CTOR);
        assert!(missing[1].1.iter().all(|&byte| byte == 0));
        assert!(
            missing[2..]
                .iter()
                .all(|(_, fill)| fill.iter().all(|&byte| byte == 0))
        );
    }

    #[test]
    fn the_ore_spawner_constructor_fill_matches_the_codec() {
        let encoded =
            save_codec::serialize(&crate::rules::terrain_object_type::PhobosSpawnsTiberium::ctor())
                .unwrap();
        assert_eq!(encoded, PHOBOS_SPAWNER_CTOR);
    }

    #[test]
    fn the_ore_spawner_writer_lacks_the_later_house_insignia_and_crash_rotation() {
        let previous = previous_layout(PHOBOS_ORE_SPAWNERS).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
        assert!(previous.removed_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                WEED_STORAGE,
                PROCESSED_TYPE_INSIGNIA,
                CRASH_ROT,
                PER_FACTORY_DEMAND,
                ON_PARACHUTED,
                PROCESSED_TYPE_ORE_GATHERING,
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );

        let state = crate::sim::economy::Economy::default();
        let old = save_codec::serialize_previous(&state, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (crate::sim::economy::Economy, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].1, EMPTY_WEED_STORAGE);
        assert_eq!(decoded.weed_storage_total(), 0);
    }

    #[test]
    fn the_pip_scale_writer_lacks_the_later_insignia_and_crash_rotation() {
        let previous = previous_layout(PHOBOS_PIP_SCALE).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                PROCESSED_TYPE_INSIGNIA,
                CRASH_ROT,
                PER_FACTORY_DEMAND,
                ON_PARACHUTED,
                PROCESSED_TYPE_ORE_GATHERING,
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );
    }

    #[test]
    fn the_insignia_writer_lacks_only_the_jumpjet_crash_rotation() {
        let previous = previous_layout(PHOBOS_INSIGNIA).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
        assert!(previous.removed_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                CRASH_ROT,
                PER_FACTORY_DEMAND,
                ON_PARACHUTED,
                PROCESSED_TYPE_ORE_GATHERING,
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );
    }

    /// The jumpjet-climb writer lacks only the per-factory waiting orders,
    /// and a production state it wrote reads back with none.
    #[test]
    fn the_jumpjet_climb_writer_lacks_only_the_per_factory_waiting_orders() {
        let previous = previous_layout(PHOBOS_JUMPJET_CLIMB).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
        assert!(previous.removed_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                PER_FACTORY_DEMAND,
                ON_PARACHUTED,
                PROCESSED_TYPE_ORE_GATHERING,
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );

        let state = crate::sim::production::ProductionState::default();
        let old = save_codec::serialize_previous(&state, &previous).unwrap();
        assert!(old.len() < save_codec::serialize(&state).unwrap().len());
        let mut missing = Vec::new();
        let (decoded, rest): (crate::sim::production::ProductionState, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), 1, "only the waiting orders are absent");
        assert!(decoded.demands().is_empty());
    }

    /// The falling-damage writer lacks the harvester gathering lists and
    /// Phobos' alternate FLH list, and the zero bytes an absent field reads
    /// are the gathering lists' empty default.
    #[test]
    fn the_falling_damage_writer_lacks_the_ore_gathering_lists_and_phobos_ports() {
        let previous = previous_layout(PHOBOS_FALLING_DAMAGE).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
        assert!(previous.removed_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                PROCESSED_TYPE_ORE_GATHERING,
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );

        let empty = crate::rules::object_type::PhobosOreGathering::default();
        let encoded = save_codec::serialize(&empty).unwrap();
        assert!(encoded.iter().all(|&byte| byte == 0));
        let decoded: crate::rules::object_type::PhobosOreGathering =
            save_codec::deserialize(&encoded).unwrap();
        assert_eq!(decoded, empty);
    }

    /// The harvester-gathering writer lacks Phobos' alternate FLH list.
    /// Its processed rules decode without it, and a Phobos game answers as
    /// that writer did: the stock five, then `AlternateFLH5`, then nothing.
    /// With Phobos off the sixth port is the stock zero one.
    #[test]
    fn the_ore_gathering_writer_lacks_phobos_alternate_flhs() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let previous = previous_layout(PHOBOS_ORE_GATHERING).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
        assert!(previous.removed_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );

        let processed =
            RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nImage=A\n"))
                .process_with_fixed_art(&IniFile::from_str(
                    "[A]\nAlternateFLH0=10,0,0\nAlternateFLH5=60,0,0\nAlternateFLH6=70,0,0\n",
                ))
                .unwrap();
        let old = save_codec::serialize_previous(&processed, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert!(!missing.is_empty(), "every type's Phobos list is absent");

        let port = |layers: &ProcessedRulesLayers, port: usize, phobos: bool| {
            let flh = RuleSet::from_processed_rules(layers)
                .unwrap()
                .object("T")
                .unwrap()
                .alternate_fire_flh(port, phobos);
            [flh.forward, flh.lateral, flh.height]
        };
        assert_eq!(port(&processed, 6, true), [70, 0, 0]);
        assert_eq!(port(&decoded, 0, true), [10, 0, 0]);
        assert_eq!(port(&decoded, 5, true), [60, 0, 0]);
        assert_eq!(
            port(&decoded, 6, true),
            [0; 3],
            "the converted world has no seventh port"
        );
        assert_eq!(port(&decoded, 0, false), [10, 0, 0]);
        assert_eq!(port(&decoded, 5, false), [0; 3]);
    }

    /// The ore-gathering writer also lacks the five Phobos crate-rule values,
    /// and converts them with the constructor defaults: absent, off, 50,
    /// absent and 1500.
    #[test]
    fn the_ore_gathering_writer_lacks_the_crate_rules_improvements() {
        let previous = previous_layout(PHOBOS_ORE_GATHERING).unwrap();
        assert_eq!(
            previous.common_absent_fields,
            &[
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );

        // The fills are the codec's encoding of the values, not hand bytes.
        assert_eq!(save_codec::serialize(&50i32).unwrap(), VEHICLE_CAP_FIFTY);
        assert_eq!(
            save_codec::serialize(&1500i32).unwrap(),
            CREDITS_THRESHOLD_1500
        );
        assert_eq!(
            save_codec::serialize(&Option::<bool>::None).unwrap(),
            HEAL_BASE_NO_SCATTER_ABSENT
        );

        let mut current = crate::rules::crate_rules::CrateRules::default();
        current.free_mcv_present = true;
        current.crate_only_on_land = true;
        current.unit_crate_vehicle_cap = 7;
        current.heal_base_no_scatter = Some(true);
        current.free_mcv_credits_threshold = 9;
        let older = save_codec::serialize_previous(&current, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (crate::rules::crate_rules::CrateRules, _) =
            save_codec::deserialize_previous(&older, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(
            missing.len(),
            5,
            "only the five crate-rule values are absent"
        );
        assert!(!decoded.free_mcv_present);
        assert!(!decoded.crate_only_on_land);
        assert_eq!(decoded.unit_crate_vehicle_cap, 50);
        assert_eq!(decoded.heal_base_no_scatter, None);
        assert_eq!(decoded.free_mcv_credits_threshold, 1500);
    }

    /// The alternate-FLH writer predates the crate values: its world gains
    /// all five with the Phobos constructor defaults.
    #[test]
    fn the_alternate_flh_writer_lacks_only_the_crate_rules() {
        let previous = previous_layout(PHOBOS_ALTERNATE_FLH_PORTS).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                CRATE_RULES_FIELDS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );

        let mut current = crate::rules::crate_rules::CrateRules::default();
        current.free_mcv_present = true;
        current.crate_only_on_land = true;
        current.unit_crate_vehicle_cap = 7;
        current.heal_base_no_scatter = Some(true);
        current.free_mcv_credits_threshold = 9;
        let old = save_codec::serialize_previous(&current, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (crate::rules::crate_rules::CrateRules, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(missing.len(), 5);
        assert!(!decoded.free_mcv_present);
        assert!(!decoded.crate_only_on_land);
        assert_eq!(decoded.unit_crate_vehicle_cap, 50);
        assert_eq!(decoded.heal_base_no_scatter, None);
        assert_eq!(decoded.free_mcv_credits_threshold, 1500);
    }

    /// The crate writer predates Phobos' `AlternateFLHs`: its world gains an
    /// empty list and answers its ports as it played.
    #[test]
    fn the_heal_base_writer_lacks_only_phobos_alternate_flhs() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{ProcessedRulesLayers, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let previous = previous_layout(PHOBOS_HEAL_BASE_NO_SCATTER).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );

        let processed =
            RulesLayerStack::new(IniFile::from_str("[VehicleTypes]\n0=T\n[T]\nImage=A\n"))
                .process_with_fixed_art(&IniFile::from_str(
                    "[A]\nAlternateFLH0=10,0,0\nAlternateFLH5=60,0,0\nAlternateFLH6=70,0,0\n",
                ))
                .unwrap();
        let old = save_codec::serialize_previous(&processed, &previous).unwrap();
        let mut missing = Vec::new();
        let (decoded, rest): (ProcessedRulesLayers, _) =
            save_codec::deserialize_previous(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert!(!missing.is_empty());
        let object = RuleSet::from_processed_rules(&decoded).unwrap();
        let object = object.object("T").unwrap();
        let sixth = object.alternate_fire_flh(6, true);
        assert_eq!([sixth.forward, sixth.lateral, sixth.height], [0; 3]);
        let fifth = object.alternate_fire_flh(5, true);
        assert_eq!([fifth.forward, fifth.lateral, fifth.height], [60, 0, 0]);
    }

    #[test]
    fn the_crate_improvements_writer_lacks_heal_base_and_alternate_flhs() {
        let previous = previous_layout(PHOBOS_CRATE_IMPROVEMENTS).unwrap();
        assert!(previous.absent_fields.is_empty());
        assert_eq!(
            previous.common_absent_fields,
            &[
                HEAL_BASE_NO_SCATTER_FIELD,
                WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS,
                PROJECTILE_GRAVITY,
                PROJECTILE_FIREPOWER_MULTIPLIER,
                MISSING_CAMEO_FIELD,
                TERRAIN_VEINHOLE,
                TERRAIN_VEINHOLE_STORE,
                ANIM_IS_VEINS,
                TERRAIN_VEIN_ATTACHED,
                TEAM_CONSIDERED_AS,
                TIMER_BLINK_COLOR_FIELD,
                INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY,
                DESTROY_ANIM_RANDOM_FIELD,
                KEEP_TARGET_ON_MOVE_FIELD,
                PROCESSED_TYPE_DEPLOY_DIRECTION,
                PATH_BATCH_ORDERS,
                ARMY_STRATEGY,
            ]
        );
    }

    #[test]
    fn the_previous_airstrike_marker_writer_lacks_only_later_phobos_fields() {
        let previous = previous_layout(PHOBOS_AIRSTRIKE_MARKER).unwrap();
        assert_eq!(
            previous.absent_fields,
            &[
                (
                    "WeaponOffsets",
                    &[
                        "alternate5",
                        "extra_turret_count",
                        "extra_turret_offsets",
                        "burst_per_turret",
                        "alternate_flh_on_turret",
                        "alternate_flh_apply_vehicle",
                    ][..]
                ),
                (
                    "RadiationStateWire",
                    &[
                        "site_cells",
                        "sites_by_id",
                        "creation_order_by_id",
                        "next_site_id",
                    ][..]
                ),
                ("RadSite", &["id"][..]),
                ("Projectile", &["phobos_firer_house"][..]),
                ("ProjectilePayload", &["source_house"][..]),
                (
                    "Seldom",
                    &[
                        "shield",
                        "auto_death_timer",
                        "should_be_dead",
                        "passenger_deletion_timer",
                        "phobos_revert_on_exit_latch",
                        "phobos_placement",
                    ][..],
                ),
                ("DigitalDisplayType", &["shape_history"][..]),
                ("HouseTracking", &["phobos_limbo_counts"][..]),
                ("AnimObject", &["invoker", "invoker_house"][..]),
                ("Simulation", &["auto_death_objects"][..]),
                (
                    "HouseState",
                    &[
                        "force_only_target_house_enemy_mode",
                        "force_only_target_house_enemy",
                    ][..],
                ),
                (
                    "TeamScriptState",
                    &["phobos_move_close_enough", "phobos_move_mission_end_mode"][..],
                ),
                ("GameOptions", &["upgrade_crate_limit"][..]),
                ("CrateMultipliers", &["levels"][..]),
                ("GameOptions", &["extra_upgrade_crates"][..]),
                ("CrateMultipliers", &["extra_levels"][..]),
                ("Seldom", &["phobos_attach_effects"][..]),
                ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
                ("HouseClaim", &["by_bot", "bot_seat"][..]),
                ("SavedSlot", &["name"][..]),
                SHIELD_FIELDS,
                SHIELD_TIMER_FIELDS,
            ]
        );
        assert!(previous.removed_fields.is_empty());
    }

    /// The Phobos team-target and move writer lacks the upgrade crate options
    /// and the AttachEffect list: they convert off/empty.
    #[test]
    fn the_previous_phobos_move_writer_lacks_the_upgrade_and_attach_effect_fields() {
        let previous = previous_layout(PHOBOS_MOVE_TEAM_STATE).unwrap();
        assert_eq!(
            previous.absent_fields,
            &[
                ("GameOptions", &["upgrade_crate_limit"][..]),
                ("CrateMultipliers", &["levels"][..]),
                ("GameOptions", &["extra_upgrade_crates"][..]),
                ("CrateMultipliers", &["extra_levels"][..]),
                ("Seldom", &["phobos_attach_effects"][..]),
                ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
                ("HouseClaim", &["by_bot", "bot_seat"][..]),
                ("SavedSlot", &["name"][..]),
                SHIELD_FIELDS,
                SHIELD_TIMER_FIELDS,
            ]
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    }

    /// The Upgrade Crate Limit writer lacks the later upgrade options and the
    /// AttachEffect list: they convert off/empty.
    #[test]
    fn the_previous_upgrade_crate_limit_writer_lacks_later_fields() {
        let previous = previous_layout(UPGRADE_CRATE_LIMIT).unwrap();
        assert_eq!(
            previous.absent_fields,
            &[
                ("GameOptions", &["extra_upgrade_crates"][..]),
                ("CrateMultipliers", &["extra_levels"][..]),
                ("Seldom", &["phobos_attach_effects"][..]),
                ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
                ("HouseClaim", &["by_bot", "bot_seat"][..]),
                ("SavedSlot", &["name"][..]),
                SHIELD_FIELDS,
                SHIELD_TIMER_FIELDS,
            ]
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    }

    /// The Extra Upgrade Crates writer lacks the AttachEffect list and the
    /// sidebar's collapsed flag.
    #[test]
    fn the_previous_extra_upgrade_crates_writer_lacks_later_local_fields() {
        let previous = previous_layout(EXTRA_UPGRADE_CRATES).unwrap();
        assert_eq!(
            previous.absent_fields,
            &[
                ("Seldom", &["phobos_attach_effects"][..]),
                ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
                ("HouseClaim", &["by_bot", "bot_seat"][..]),
                ("SavedSlot", &["name"][..]),
                SHIELD_FIELDS,
                SHIELD_TIMER_FIELDS,
            ]
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    }

    /// The AlternateFLH writer already kept the managers in the envelope and
    /// had `WeaponSlot::BunkerAir`: only the radiation identities, the
    /// projectiles' fallback Houses and #5835's Phobos state are new.
    #[test]
    fn the_previous_alternate_flh_writer_lacks_only_later_writer_fields() {
        let previous = previous_layout(PHOBOS_ALTERNATE_FLH).unwrap();
        assert_eq!(
            previous.absent_fields,
            &[
                (
                    "RadiationStateWire",
                    &[
                        "site_cells",
                        "sites_by_id",
                        "creation_order_by_id",
                        "next_site_id",
                    ][..]
                ),
                ("RadSite", &["id"][..]),
                ("Projectile", &["phobos_firer_house"][..]),
                ("ProjectilePayload", &["source_house"][..]),
                (
                    "Seldom",
                    &[
                        "shield",
                        "auto_death_timer",
                        "should_be_dead",
                        "passenger_deletion_timer",
                        "phobos_revert_on_exit_latch",
                        "phobos_placement",
                    ][..],
                ),
                ("DigitalDisplayType", &["shape_history"][..]),
                ("HouseTracking", &["phobos_limbo_counts"][..]),
                ("AnimObject", &["invoker", "invoker_house"][..]),
                ("Simulation", &["auto_death_objects"][..]),
                (
                    "HouseState",
                    &[
                        "force_only_target_house_enemy_mode",
                        "force_only_target_house_enemy",
                    ][..],
                ),
                (
                    "TeamScriptState",
                    &["phobos_move_close_enough", "phobos_move_mission_end_mode"][..],
                ),
                ("GameOptions", &["upgrade_crate_limit"][..]),
                ("CrateMultipliers", &["levels"][..]),
                ("GameOptions", &["extra_upgrade_crates"][..]),
                ("CrateMultipliers", &["extra_levels"][..]),
                ("Seldom", &["phobos_attach_effects"][..]),
                ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
                ("HouseClaim", &["by_bot", "bot_seat"][..]),
                ("SavedSlot", &["name"][..]),
                SHIELD_FIELDS,
                SHIELD_TIMER_FIELDS,
            ]
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
    }

    /// v0.4.7 writes the AlternateFLH layout, and its games hold random-map
    /// derelicts and Brutal VERA commander orders, as can a game saved by
    /// #5764's radiation writer. A world holding either, stored as each of
    /// those writers stored it, converts and loads with it intact.
    #[test]
    fn alternate_flh_and_radiation_saves_with_derelicts_and_commander_orders_convert() {
        fn holds_commander_order(snapshot: &GameSnapshot) -> bool {
            snapshot.sim.has_commander_ordered_factory()
        }
        fn holds_derelict(snapshot: &GameSnapshot) -> bool {
            snapshot.sim.has_derelict_building()
        }
        fn keep(_: &mut GameSnapshot) {}
        // The commander world's one building, its war factory, left derelict
        // as a random map leaves an offline building.
        fn make_derelict(snapshot: &mut GameSnapshot) {
            snapshot.sim.mark_first_structure_derelict_for_test();
        }
        type Check = fn(&GameSnapshot) -> bool;
        type Edit = fn(&mut GameSnapshot);
        crate::test_fixture::on_game_stack(|| {
            for (fixture, edit, holds) in [
                (
                    "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
                    keep as Edit,
                    holds_commander_order as Check,
                ),
                (
                    "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
                    make_derelict,
                    holds_derelict,
                ),
            ] {
                let mut current =
                    super::super::storage::decode(crate::test_fixture::bytes(fixture)).unwrap();
                migrate(&mut current).unwrap();
                let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
                edit(&mut snapshot);
                assert!(holds(&snapshot), "{fixture}");
                for layout in [
                    PHOBOS_ALTERNATE_FLH,
                    RADIATION_SITE_IDS,
                    ADAPTIVE_COMMANDER,
                    AI_BUILDING_QUEUE,
                ] {
                    let previous = previous_layout(layout).unwrap();
                    let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
                    let preamble = save_codec::serialize(&GameSnapshotPreamble {
                        product_magic: SNAPSHOT_PRODUCT_MAGIC,
                        envelope_version: SNAPSHOT_ENVELOPE_VERSION,
                        layout,
                    })
                    .unwrap();
                    old[..preamble.len()].copy_from_slice(&preamble);
                    migrate(&mut old)
                        .unwrap_or_else(|error| panic!("{fixture} from {layout:#X}: {error}"));
                    let converted = GameSnapshot::load_with_resources(&old).unwrap();
                    assert!(holds(&converted), "{fixture} from {layout:#X}");
                }
            }
        });
    }

    /// #5835 gave every anim an invoker and its House, which no older writer
    /// stored. A world holding an anim in flight, stored as the AlternateFLH,
    /// airstrike-marker and radiation writers stored it, converts with that
    /// anim whole and no invoker.
    #[test]
    fn an_anim_in_flight_converts_without_an_invoker() {
        use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};

        crate::test_fixture::on_game_stack(|| {
            let fixture = "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav";
            let mut current =
                super::super::storage::decode(crate::test_fixture::bytes(fixture)).unwrap();
            migrate(&mut current).unwrap();
            let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
            let id = 0x00F0_0000;
            let type_id = snapshot.sim.intern("TESTANIM");
            let anim = AnimObject::new_unattached_for_test(
                id,
                0x00F0_0000,
                type_id,
                AnimWorldCoord {
                    x: 2_688,
                    y: 2_944,
                    z: 0,
                },
                AnimRuntime {
                    current_frame: 3,
                    frame_step: 1,
                    delay_remaining: 0,
                    rate_reload: 2,
                    frame_timer: crate::sim::timer::CdTimer::started(0, 2),
                    loop_remaining: 1,
                    first_ai_guard: false,
                    constructor_reverse: false,
                    inactive: false,
                    paused: false,
                    temporal_paused: false,
                    is_veins: false,
                },
            );
            assert_eq!(anim.invoker_house(), None);
            assert!(
                snapshot
                    .sim
                    .anims_mut_for_test()
                    .insert_for_test(anim.clone())
                    .is_none()
            );
            for layout in [
                PHOBOS_ALTERNATE_FLH,
                PHOBOS_AIRSTRIKE_MARKER,
                RADIATION_SITE_IDS,
            ] {
                let previous = previous_layout(layout).unwrap();
                let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
                let preamble = save_codec::serialize(&GameSnapshotPreamble {
                    product_magic: SNAPSHOT_PRODUCT_MAGIC,
                    envelope_version: SNAPSHOT_ENVELOPE_VERSION,
                    layout,
                })
                .unwrap();
                old[..preamble.len()].copy_from_slice(&preamble);
                migrate(&mut old).unwrap_or_else(|error| panic!("from {layout:#X}: {error}"));
                let converted = GameSnapshot::load_with_resources(&old).unwrap();
                assert_eq!(
                    converted
                        .sim
                        .anims()
                        .find(|&(anim_id, _)| *anim_id == id)
                        .map(|(_, anim)| anim),
                    Some(&anim),
                    "from {layout:#X}"
                );
            }
        });
    }

    #[test]
    fn pre_derelict_manager_store_save_retains_the_original_world_bytes() {
        crate::test_fixture::on_game_stack(|| {
            let stored = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/main-manager-stores.sav",
            );
            let original = super::super::storage::decode(&stored).unwrap();
            let preamble = GameSnapshot::read_preamble(&original).unwrap();
            assert_eq!(preamble.layout, NPATCH_MANAGER_STORES);
            // Only RA2 Mode's base defense values, the airstrike marker,
            // Phobos' AlternateFLH weapon offsets, the radiation identities,
            // the projectiles' fallback Houses and #5835's Phobos state are
            // back-filled; every other byte, including the envelope manager
            // stores, stays unchanged.
            let previous = previous_layout(NPATCH_MANAGER_STORES).unwrap();
            assert_eq!(
                previous.absent_fields,
                &[
                    ("ProcessedType", &["ra2_base_defense"][..]),
                    ("AirstrikeState", &["marker_owner"][..]),
                    (
                        "WeaponOffsets",
                        &[
                            "alternate5",
                            "extra_turret_count",
                            "extra_turret_offsets",
                            "burst_per_turret",
                            "alternate_flh_on_turret",
                            "alternate_flh_apply_vehicle",
                        ][..]
                    ),
                    (
                        "RadiationStateWire",
                        &[
                            "site_cells",
                            "sites_by_id",
                            "creation_order_by_id",
                            "next_site_id",
                        ][..]
                    ),
                    ("RadSite", &["id"][..]),
                    ("Projectile", &["phobos_firer_house"][..]),
                    ("ProjectilePayload", &["source_house"][..]),
                    (
                        "Seldom",
                        &[
                            "shield",
                            "auto_death_timer",
                            "should_be_dead",
                            "passenger_deletion_timer",
                            "phobos_revert_on_exit_latch",
                            "phobos_placement",
                        ][..],
                    ),
                    ("DigitalDisplayType", &["shape_history"][..]),
                    ("HouseTracking", &["phobos_limbo_counts"][..]),
                    ("AnimObject", &["invoker", "invoker_house"][..]),
                    ("Simulation", &["auto_death_objects"][..]),
                    (
                        "HouseState",
                        &[
                            "force_only_target_house_enemy_mode",
                            "force_only_target_house_enemy",
                        ][..],
                    ),
                    (
                        "TeamScriptState",
                        &["phobos_move_close_enough", "phobos_move_mission_end_mode"][..],
                    ),
                    ("GameOptions", &["upgrade_crate_limit"][..]),
                    ("CrateMultipliers", &["levels"][..]),
                    ("GameOptions", &["extra_upgrade_crates"][..]),
                    ("CrateMultipliers", &["extra_levels"][..]),
                    ("Seldom", &["phobos_attach_effects"][..]),
                    ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
                    ("HouseClaim", &["by_bot", "bot_seat"][..]),
                    ("SavedSlot", &["name"][..]),
                    SHIELD_FIELDS,
                    SHIELD_TIMER_FIELDS,
                ]
            );
            assert!(previous.removed_fields.is_empty());
            let mut missing = Vec::new();
            save_codec::deserialize_previous::<GameSnapshot>(&original, previous, &mut missing)
                .unwrap();
            let prefix = save_codec::serialize(&preamble).unwrap().len();
            let mut converted = original.clone();
            migrate(&mut converted).unwrap();
            let mut kept = Vec::with_capacity(original.len());
            let mut cursor = 0;
            let mut shift = 0;
            for &(offset, fill) in &missing {
                kept.extend_from_slice(&converted[cursor + shift..offset + shift]);
                assert_eq!(
                    &converted[offset + shift..offset + shift + fill.len()],
                    fill
                );
                cursor = offset;
                shift += fill.len();
            }
            kept.extend_from_slice(&converted[cursor + shift..]);
            assert_eq!(&kept[prefix..], &original[prefix..]);
            GameSnapshot::load_with_resources(&converted).unwrap();
        });
    }

    /// The radiation-site writer lacks #5835's Phobos state plus this branch's
    /// house force and team move tuning. An older
    /// object converts with its AutoDeath and PassengerDeletion clocks
    /// unstarted, as a new object's, not with zero bytes, which read as a
    /// countdown started at frame 0 and already over.
    #[test]
    fn older_objects_convert_with_unstarted_phobos_clocks() {
        use crate::sim::timer::CdTimer;

        fn assert_unstarted(snapshot: &GameSnapshot) {
            let mut objects = 0;
            for (id, entity) in snapshot.sim.entities().iter_sorted() {
                assert_eq!(entity.auto_death_timer(), CdTimer::default(), "{id}");
                assert_eq!(
                    entity.passenger_deletion_timer(),
                    CdTimer::default(),
                    "{id}"
                );
                objects += 1;
            }
            assert!(objects > 0, "the commander world holds its war factory");
        }

        assert_eq!(
            save_codec::serialize(&CdTimer::default()).unwrap(),
            UNSTARTED_TIMER
        );
        let previous = previous_layout(RADIATION_SITE_IDS).unwrap();
        assert_eq!(
            previous.absent_fields,
            &[
                (
                    "Seldom",
                    &[
                        "shield",
                        "auto_death_timer",
                        "should_be_dead",
                        "passenger_deletion_timer",
                        "phobos_revert_on_exit_latch",
                        "phobos_placement",
                    ][..],
                ),
                ("DigitalDisplayType", &["shape_history"][..]),
                ("HouseTracking", &["phobos_limbo_counts"][..]),
                ("AnimObject", &["invoker", "invoker_house"][..]),
                ("Simulation", &["auto_death_objects"][..]),
                (
                    "HouseState",
                    &[
                        "force_only_target_house_enemy_mode",
                        "force_only_target_house_enemy",
                    ][..],
                ),
                (
                    "TeamScriptState",
                    &["phobos_move_close_enough", "phobos_move_mission_end_mode"][..],
                ),
                ("GameOptions", &["upgrade_crate_limit"][..]),
                ("CrateMultipliers", &["levels"][..]),
                ("GameOptions", &["extra_upgrade_crates"][..]),
                ("CrateMultipliers", &["extra_levels"][..]),
                ("Seldom", &["phobos_attach_effects"][..]),
                ("SavedSidebarOrder", &["sw_sidebar_expanded"][..]),
                ("HouseClaim", &["by_bot", "bot_seat"][..]),
                ("SavedSlot", &["name"][..]),
                SHIELD_FIELDS,
                SHIELD_TIMER_FIELDS,
            ]
        );
        assert!(previous.removed_fields.is_empty());
        assert_eq!(previous.absent_variants, BEFORE_ADAPTIVE);
        crate::test_fixture::on_game_stack(move || {
            let mut current = super::super::storage::decode(crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
            ))
            .unwrap();
            migrate(&mut current).unwrap();
            let snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
            assert_unstarted(&snapshot);
            // The same world as the radiation-site writer stored it.
            let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
            let preamble = save_codec::serialize(&GameSnapshotPreamble {
                product_magic: SNAPSHOT_PRODUCT_MAGIC,
                envelope_version: SNAPSHOT_ENVELOPE_VERSION,
                layout: RADIATION_SITE_IDS,
            })
            .unwrap();
            old[..preamble.len()].copy_from_slice(&preamble);
            migrate(&mut old).unwrap();
            let converted: GameSnapshot = save_codec::deserialize(&old).unwrap();
            assert_unstarted(&converted);
            GameSnapshot::load_with_resources(&old).unwrap();
        });
    }

    #[test]
    fn previous_factory_completion_bytes_migrate_without_a_factory_error() {
        crate::test_fixture::on_game_stack(|| {
            let original = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/current-npatch-side.sav",
            );
            let preamble = GameSnapshot::read_preamble(&original).unwrap();
            assert_eq!(preamble.layout, NPATCH_SIDE_FEATURES);
            let mut updated = original.to_vec();
            migrate(&mut updated).unwrap();
            let migrated = GameSnapshot::read_preamble(&updated).unwrap();
            assert_eq!(migrated.layout, KRATOS_AIRCRAFT_ATTITUDE);
            GameSnapshot::load_with_resources(&updated).unwrap();
        });
    }

    #[test]
    fn inline_building_facts_saves_read_the_nested_facts_from_the_same_bytes() {
        use crate::map::entities::EntityCategory;
        use crate::sim::world::TypeFacts;

        let previous =
            previous_layout(NO_HARVESTER_AUTO_ATTACK).expect("the last inline-facts writer");
        // Later saves added the storm, sensor deposit, AI profile, commander,
        // Phobos key reads, deployment cue, NPatch's side rules fields, its
        // extra-Side reader flag, RA2 Mode's base defense values, the single
        // airstrike marker, Phobos' AlternateFLH weapon offsets, the
        // radiation identities, the projectiles' fallback Houses and #5835's
        // Phobos AutoDeath state, then this branch's house force and team move
        // tuning, the shield recovery windows and idle animation. The building
        // facts keep their original bytes.
        let owners: Vec<_> = previous
            .absent_fields
            .iter()
            .map(|(owner, _)| *owner)
            .collect();
        assert_eq!(
            owners,
            [
                "LightningStorm",
                "FogState",
                "HouseState",
                "HouseState",
                "ProcessedRulesLayers",
                "GlobalSoundReferences",
                "GeneralBuildingTypes",
                "NativeRulesRegistryState",
                "ProcessedType",
                "AirstrikeState",
                "WeaponOffsets",
                "RadiationStateWire",
                "RadSite",
                "Projectile",
                "ProjectilePayload",
                "Seldom",
                "DigitalDisplayType",
                "HouseTracking",
                "AnimObject",
                "Simulation",
                "HouseState",
                "TeamScriptState",
                "GameOptions",
                "CrateMultipliers",
                "GameOptions",
                "CrateMultipliers",
                "Seldom",
                "SavedSidebarOrder",
                "HouseClaim",
                "SavedSlot",
                "ShieldState",
                "ShieldTimers",
            ]
        );
        // A Building stamps all six facts; nesting them one struct deeper
        // writes the same positional bytes.
        let facts = TypeFacts::new(EntityCategory::Structure);
        let current = save_codec::serialize(&facts).unwrap();
        assert_eq!(
            save_codec::serialize_previous(&facts, &previous).unwrap(),
            current
        );
        let mut missing = Vec::new();
        let (restored, rest) =
            save_codec::deserialize_previous::<TypeFacts>(&current, previous, &mut missing)
                .unwrap();
        assert!(rest.is_empty());
        assert!(missing.is_empty());
        assert_eq!(save_codec::serialize(&restored).unwrap(), current);
    }

    #[test]
    fn migration_leaves_unsupported_and_invalid_snapshots_byte_exact() {
        let wrong_layout = V0_3_8_AND_0_3_9 ^ 1;
        let mut bytes = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: wrong_layout,
        })
        .unwrap();
        let original = bytes.clone();
        let error = migrate(&mut bytes).unwrap_err();
        assert_eq!(bytes, original);
        if SNAPSHOT_ENVELOPE_VERSION != MIGRATION_ENVELOPE_VERSION
            || snapshot_layout() != KRATOS_AIRCRAFT_ATTITUDE
        {
            assert!(matches!(error, MigrationError::UnsupportedTarget(_)));
            return;
        }
        assert!(
            matches!(error, MigrationError::UnsupportedSource(layout) if layout == wrong_layout)
        );

        // The empty world as the v0.3.8 writer wrote it, without the fields
        // that writer lacked.
        let current = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "migration", 0);
        let snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
        let mut bytes =
            save_codec::serialize_previous(&snapshot, &previous_layout(V0_3_8_AND_0_3_9).unwrap())
                .unwrap();
        let old_preamble = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: V0_3_8_AND_0_3_9,
        })
        .unwrap();
        bytes[..old_preamble.len()].copy_from_slice(&old_preamble);
        let before = bytes.clone();
        assert!(supports(&GameSnapshot::read_metadata(&before).unwrap()));
        let error = migrate(&mut bytes).err();
        assert!(
            matches!(
                error,
                Some(MigrationError::HeaderOrState(
                    SnapshotError::MissingScenarioResources
                ))
            ),
            "{error:?}"
        );
        assert_eq!(bytes, before);

        bytes.push(0);
        let before = bytes.clone();
        assert!(matches!(
            migrate(&mut bytes),
            Err(MigrationError::TrailingBytes)
        ));
        assert_eq!(bytes, before);
    }

    #[test]
    fn pre_overlap_player_save_restores_warp_out_from_its_temporal_head() {
        use crate::sim::game_entity::GameEntity;
        use crate::sim::temporal::TemporalState;

        let mut objects = crate::sim::entity_store::EntityStore::default();
        objects.insert(GameEntity::test_default(1, "MTNK", "Americans", 5, 6));
        let head = 2;
        let (target, status) = objects.get_mut_with_status_for_test(1).unwrap();
        target.set_temporal_for_test(status, TemporalState::warped_by_for_test(head));
        objects.insert(GameEntity::test_default(head, "CLEG", "Russians", 5, 7));

        // The frame-60000 ALL06 save uses this layout. Its target holds +278
        // and no independent +270. Decode the original entity-store wire.
        let previous = previous_layout(DRIVER_POLICY).expect("pre-overlap save layout");
        let bytes = save_codec::serialize_previous(&objects, &previous).unwrap();
        let (restored, rest) = save_codec::deserialize_previous::<
            crate::sim::entity_store::EntityStore,
        >(&bytes, previous, &mut Vec::new())
        .unwrap();
        assert!(rest.is_empty());
        let target = restored.get(1).unwrap();
        assert_eq!(target.temporal().chain_head(), Some(head));
        assert!(restored.is_warped_out(1));
        assert!(!restored.is_warped_out(head));
    }

    #[test]
    fn vera_seat_saves_empty_and_active_searches_and_resumes_brutal_without_strategy() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet, vera_ai::AiProfile};
        use crate::sim::commander_state::{Approach, PerimeterSearch, Strategy};
        use crate::sim::house_state::{HouseDifficulty, HouseState};

        let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nVeraAI=yes\n")).unwrap();
        let mut house = HouseState::new(Default::default(), 0, None, false, 500, 10);
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        let previous = previous_layout(MOVE_TOGETHER).unwrap();
        let old = save_codec::serialize_previous(&house, &previous).unwrap();
        let (restored, rest) =
            save_codec::deserialize_previous::<HouseState>(&old, previous, &mut Vec::new())
                .unwrap();
        assert!(rest.is_empty());
        assert_eq!(restored.ai_profile(), AiProfile::Vera);
        assert_eq!(
            restored.vera_commander().unwrap().army.strategy,
            Strategy::default()
        );
        assert_eq!(
            save_codec::serialize(&restored).unwrap(),
            save_codec::serialize(&house).unwrap()
        );

        house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
        let tag = save_codec::serialize(&AiProfile::Adaptive).unwrap();
        assert!(
            save_codec::deserialize_previous::<AiProfile>(&tag, previous, &mut Vec::new()).is_err()
        );
        for perimeter in [
            None,
            Some(PerimeterSearch {
                center: (17, 26),
                checked: 5,
                since: Some(81),
            }),
        ] {
            let strategy = Strategy {
                approach: Approach::LastStand,
                perimeter,
                idle_since: Some(3087),
                output: 4300,
                ..Strategy::default()
            };
            house.vera_commander_mut().unwrap().army.strategy = strategy;
            let bytes = save_codec::serialize(&house).unwrap();
            let current: HouseState = save_codec::deserialize(&bytes).unwrap();
            assert_eq!(current.ai_profile(), AiProfile::Adaptive);
            assert!(current.plays_commander());
            assert_eq!(current.vera_commander().unwrap().army.strategy, strategy);
            assert_eq!(save_codec::serialize(&current).unwrap(), bytes);
        }
    }

    #[test]
    fn an_older_brutal_vera_house_keeps_its_team_ai() {
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet, vera_ai::AiProfile};
        use crate::sim::house_state::{HouseDifficulty, HouseState};

        let rules = RuleSet::from_ini(&IniFile::from_str("[General]\nVeraAI=yes\n")).unwrap();
        let mut house = HouseState::new(Default::default(), 0, None, false, 500, 10);
        house.set_difficulty_for_test(HouseDifficulty::Hard);
        house.play_ai_profile(AiProfile::Vera, &rules, 0, 0);
        assert!(house.plays_commander());
        let saved = save_codec::serialize(&house).unwrap();
        let current: HouseState = save_codec::deserialize(&saved).unwrap();
        assert!(current.plays_commander());

        let previous = previous_layout(VERA_AI_PROFILE).unwrap();
        let old = save_codec::serialize_previous(&house, &previous).unwrap();
        let (legacy, rest) =
            save_codec::deserialize_previous::<HouseState>(&old, previous, &mut Vec::new())
                .unwrap();
        assert!(rest.is_empty());
        assert_eq!(legacy.ai_profile(), AiProfile::Vera);
        assert!(!legacy.plays_commander());
    }

    #[test]
    fn retired_driver_saves_resume_with_ordinary_computer_control() {
        use crate::sim::house_state::HouseState;

        let computer = HouseState::new(Default::default(), 0, None, false, 500, 10);
        let neutral = save_codec::serialize(&computer).unwrap();
        let mut old =
            save_codec::serialize_previous(&computer, &previous_layout(HELD_IMAGES).unwrap())
                .unwrap();
        let mut added = Vec::new();
        save_codec::deserialize_previous::<HouseState>(
            &old,
            previous_layout(HELD_IMAGES).unwrap(),
            &mut added,
        )
        .unwrap();
        // The AI profile, then the commander and the bench handicap, sit
        // before the policy; the House's limbo counters and the MultipleFactory
        // slot counters follow in its tracking, then the plants its base
        // restricts, its two 32-byte stores, VERA's 16-byte AI building tail and
        // its length byte, and the two Phobos force fields.
        let widths: Vec<(usize, usize)> = added
            .iter()
            .map(|&(offset, fill)| (offset, fill.len()))
            .collect();
        let &[
            (_, 4),
            (_, 1),
            (_, 3),
            (policy_offset, 4),
            (_, 32),
            (_, 20),
            (_, 8),
            (_, 32),
            (_, 16),
            (_, 1),
            (_, 1),
            (_, 1),
        ] = widths.as_slice()
        else {
            panic!(
                "the old house lacks its AI profile, commander, bench handicap, four neutral policy bytes, limbo counters, MultipleFactory slot counters, restricted plants, two stores, the AI building tail and the two Phobos force fields: {widths:?}"
            );
        };
        // The preceding byte was the external controller's ownership flag.
        old[policy_offset - 1] = 1;
        let (before_policy, rest) = save_codec::deserialize_previous::<HouseState>(
            &old,
            previous_layout(HELD_IMAGES).unwrap(),
            &mut Vec::new(),
        )
        .unwrap();
        assert!(rest.is_empty());

        // The #4576 writer added the Hard grant, drip, binary32 scale and floor;
        // the last writer before the AI profile still wrote them.
        let policy = save_codec::serialize(&(
            true,
            Some((75_i32, 12_u32)),
            Some(0x3f00_0000_u32),
            Some(2000_i32),
        ))
        .unwrap();
        old.splice(policy_offset..policy_offset, policy);
        let (with_policy, rest) = save_codec::deserialize_previous::<HouseState>(
            &old,
            previous_layout(NPATCH_SENSOR_DEPOSIT).unwrap(),
            &mut Vec::new(),
        )
        .unwrap();
        assert!(rest.is_empty());

        for restored in [before_policy, with_policy] {
            assert!(!restored.event_dispatch_eligible());
            assert_eq!(restored.economy().credits(), 500);
            assert_eq!(save_codec::serialize(&restored).unwrap(), neutral);
        }
    }

    #[test]
    fn bunker_air_targets_load_from_the_writer_that_introduced_them() {
        use crate::sim::combat::combat_weapon::WeaponSlot;
        let bytes = save_codec::serialize(&WeaponSlot::BunkerAir).unwrap();
        let decode = |layout| {
            save_codec::deserialize_previous::<WeaponSlot>(
                &bytes,
                previous_layout(layout).unwrap(),
                &mut Vec::new(),
            )
        };
        assert!(decode(VERA_AI_PROFILE).is_err());
        assert_eq!(
            decode(BUNKER_AIR).unwrap(),
            (WeaponSlot::BunkerAir, &[][..])
        );
    }

    #[test]
    fn mech_tag_is_valid_only_from_v0_4_0() {
        use crate::rules::locomotor_type::LocomotorKind;
        let bytes = save_codec::serialize(&LocomotorKind::Mech).unwrap();
        let decode = |layout| {
            save_codec::deserialize_previous::<LocomotorKind>(
                &bytes,
                previous_layout(layout).unwrap(),
                &mut Vec::new(),
            )
        };
        assert!(decode(V0_3_8_AND_0_3_9).is_err());
        assert_eq!(decode(V0_4_0).unwrap(), (LocomotorKind::Mech, &[][..]));
    }

    #[test]
    fn team_command_save_converts_with_weapon_firing_defaults() {
        let previous = previous_layout(VERA_TEAM_COMMAND).expect("the team-command writer");
        assert!(previous.absent_fills.iter().any(|&(owner, field, fill)| {
            (owner, field, fill) == ("TurretSelection", "charge_turret_timer", UNSTARTED_TIMER)
        }));
        assert!(
            previous
                .absent_fills
                .iter()
                .any(|&(owner, field, fill)| (owner, field, fill)
                    == (
                        "InfantryMissionLeaf",
                        "skip_target_change_reset_sequence",
                        &[0][..],
                    ))
        );
        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/vera-team-command.sav",
            )
            .to_vec();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn drop_pod_entity_converts_with_stopped_charge_timer_and_clear_fire_once_flag() {
        use crate::sim::game_entity::GameEntity;
        use crate::sim::timer::CdTimer;

        let mut entity = GameEntity::test_default_of_category(
            1,
            "E1",
            "Americans",
            5,
            5,
            crate::map::entities::EntityCategory::Infantry,
        );
        entity.set_charge_turret_state_for_test(42, CdTimer::started(10, 15));
        entity
            .mission_leaf
            .arm_infantry_skip_target_change_reset_sequence();

        let previous = previous_layout(PHOBOS_DROP_POD).expect("the drop-pod writer");
        let old = save_codec::serialize_previous(&entity, &previous).unwrap();
        let current = save_codec::serialize(&entity).unwrap();
        assert_eq!(
            current.len(),
            old.len() + 8 + 1 + 4 + 4 + 1,
            "the two new entity fields, the warhead interval counter, the mind-control threat frame and the absent parked-shield option add their wire bytes"
        );

        let mut missing = Vec::new();
        let (restored, rest) =
            save_codec::deserialize_previous::<GameEntity>(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert_eq!(
            restored.charge_turret_state_for_test(),
            (42, CdTimer::default()),
            "the missing ChargeTurretTimer converts to stopped; the existing rearm delay stays"
        );
        assert!(
            !restored
                .mission_leaf
                .infantry_skip_target_change_reset_sequence(),
            "the missing FireOnce skip latch converts clear"
        );
        assert!(
            missing.iter().any(|&(_, fill)| fill == UNSTARTED_TIMER),
            "the timer conversion emits the stopped-timer fill"
        );
        assert!(
            missing.iter().any(|&(_, fill)| fill == &[0][..]),
            "the FireOnce latch conversion emits a zero fill"
        );
        let fill = missing
            .iter()
            .find_map(|&(offset, fill)| (offset == old.len()).then_some(fill))
            .expect("the direct GameEntity reader reaches absent kratos_aircraft_attitude last");
        assert_eq!(
            fill,
            &[0],
            "the ghost field consumes the snapshot wire's one-byte absent Option tag"
        );
    }

    #[test]
    fn drop_pod_save_converts_with_weapon_firing_defaults() {
        crate::test_fixture::on_game_stack(|| {
            let mut bytes =
                crate::test_fixture::bytes("tools/save_compatibility/fixtures/phobos-drop-pod.sav")
                    .to_vec();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn weapon_firing_save_converts_to_firing_anim_layout() {
        crate::test_fixture::on_game_stack(|| {
            let mut bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/phobos-weapon-firing.sav",
            )
            .to_vec();
            migrate(&mut bytes).unwrap();
            assert_eq!(
                GameSnapshot::read_header(&bytes).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            GameSnapshot::load_with_resources(&bytes).unwrap();
        });
    }

    #[test]
    fn firing_anim_object_converts_without_tracking() {
        use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};
        use crate::sim::intern::InternedId;

        let runtime = AnimRuntime {
            current_frame: 0,
            frame_step: 0,
            delay_remaining: 0,
            rate_reload: 0,
            frame_timer: Default::default(),
            loop_remaining: 0,
            first_ai_guard: false,
            constructor_reverse: false,
            inactive: false,
            paused: false,
            is_veins: false,
            temporal_paused: false,
        };
        let mut anim = AnimObject::new_unattached_for_test(
            9001,
            1,
            InternedId::from_index(1),
            AnimWorldCoord { x: 0, y: 0, z: 0 },
            runtime,
        );
        anim.track_firing_anim_for_test(InternedId::from_index(2), 1, 2);
        let previous = previous_layout(PHOBOS_WEAPON_FIRING).expect("the weapon-firing writer");
        let old = save_codec::serialize_previous(&anim, &previous).unwrap();
        let current = save_codec::serialize(&anim).unwrap();
        let mut missing = Vec::new();
        let (restored, rest) =
            save_codec::deserialize_previous::<AnimObject>(&old, previous, &mut missing).unwrap();
        assert!(rest.is_empty());
        assert!(current.len() > old.len(), "firing_anim adds its wire bytes");
        assert!(
            restored.firing_anim_state_for_test().is_none(),
            "the absent firing_anim field reads zero bytes as None, leaving the anim untracked"
        );
        assert!(
            missing.iter().any(|&(_, bytes)| bytes == &[0][..]),
            "the missing firing_anim field consumes a zero Option tag"
        );
    }

    #[test]
    fn firing_anim_tracking_survives_a_current_writer_save_round_trip() {
        crate::test_fixture::on_game_stack(|| {
            let bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/kratos-aircraft-pitch.sav",
            )
            .to_vec();
            let mut snapshot = GameSnapshot::load_with_resources(&bytes).unwrap();
            let type_id = snapshot.sim.interner_mut_for_test().intern("G1");
            let weapon = snapshot.sim.interner_mut_for_test().intern("GUNP");
            let runtime = crate::sim::anim_class::AnimRuntime {
                current_frame: 0,
                frame_step: 0,
                delay_remaining: 0,
                rate_reload: 0,
                frame_timer: Default::default(),
                loop_remaining: 0,
                first_ai_guard: false,
                constructor_reverse: false,
                inactive: false,
                paused: false,
                is_veins: false,
                temporal_paused: false,
            };
            let anim = crate::sim::anim_class::AnimObject::new_unattached_for_test(
                9001,
                1,
                type_id,
                crate::sim::anim_class::AnimWorldCoord { x: 0, y: 0, z: 0 },
                runtime,
            );
            snapshot.sim.anims_mut_for_test().insert_for_test(anim);
            snapshot
                .sim
                .anims_mut_for_test()
                .get_mut(9001)
                .unwrap()
                .track_firing_anim_for_test(weapon, 1, 2);
            let expected = snapshot
                .sim
                .anim(9001)
                .unwrap()
                .firing_anim_state_for_test();
            assert_eq!(
                expected.map(|state| (state.1, state.2)),
                Some((1, 2)),
                "the tracking state is armed before saving"
            );
            let saved = GameSnapshot::save_validated(
                &snapshot.sim,
                snapshot.map_hash,
                snapshot.rules_hash,
                "firing-anim round-trip",
                12345,
            );
            let reloaded = GameSnapshot::deserialize_admitted(&saved).unwrap();
            let restored = reloaded
                .sim
                .anim(9001)
                .expect("the saved anim survives the round trip")
                .firing_anim_state_for_test();
            assert_eq!(restored, expected);
        });
    }

    #[test]
    fn warhead_anim_counters_resume_with_zeroes_from_an_older_writer() {
        crate::test_fixture::on_game_stack(|| {
            let stored = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/brutal-queues-a4464d4c8.sav",
            );
            let mut converted = super::super::storage::decode(stored).unwrap();
            migrate(&mut converted).unwrap();
            assert_eq!(
                GameSnapshot::read_preamble(&converted).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            let snapshot: GameSnapshot = save_codec::deserialize(&converted).unwrap();
            let mut objects = 0;
            for (id, entity) in snapshot.sim.entities().iter_sorted() {
                assert_eq!(
                    entity.warhead_anim_interval_remaining_for_test(),
                    0,
                    "old object {id} resumes with an idle shared interval counter"
                );
                objects += 1;
            }
            assert!(objects > 0, "the converted world holds its saved objects");
            assert!(
                snapshot
                    .sim
                    .warhead_anim_runtime_for_test()
                    .is_empty_for_test(),
                "every old warhead type resumes with count 0"
            );
        });
    }

    #[test]
    fn warhead_anim_counters_survive_a_current_writer_save_round_trip() {
        crate::test_fixture::on_game_stack(|| {
            let bytes = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/kratos-aircraft-pitch.sav",
            )
            .to_vec();
            let mut snapshot = GameSnapshot::load_with_resources(&bytes).unwrap();
            let entity_id = 9002;
            snapshot.sim.entities_mut_for_test().insert(
                crate::sim::game_entity::GameEntity::test_default(
                    entity_id,
                    "APC",
                    "Americans",
                    5,
                    5,
                ),
            );
            let warhead = snapshot.sim.interner_mut_for_test().intern("WH");
            assert!(
                snapshot
                    .sim
                    .warhead_anim_runtime_mut_for_test()
                    .interval_allows(warhead, 2)
            );
            assert!(
                snapshot
                    .sim
                    .entity_mut_for_test(entity_id)
                    .unwrap()
                    .warhead_anim_interval_allows_for_test(3)
            );
            let saved = GameSnapshot::save_validated(
                &snapshot.sim,
                snapshot.map_hash,
                snapshot.rules_hash,
                "warhead-anim round-trip",
                12345,
            );
            let mut reloaded = GameSnapshot::deserialize_admitted(&saved).unwrap();
            assert_eq!(
                reloaded
                    .sim
                    .warhead_anim_runtime_for_test()
                    .remaining_for_test(warhead),
                Some(2),
                "the per-warhead-type counter survives save/load"
            );
            let entity = reloaded.sim.entity_mut_for_test(entity_id).unwrap();
            assert_eq!(
                entity.warhead_anim_interval_remaining_for_test(),
                3,
                "the Techno's shared counter survives save/load"
            );
            assert!(
                !entity.warhead_anim_interval_allows_for_test(3),
                "a reloaded Techno still gates its next interval detonation"
            );
        });
    }

    #[test]
    fn current_snapshot_layout_is_never_marked_migratable() {
        assert!(
            previous_layout(snapshot_layout()).is_none(),
            "current snapshot_layout() must never appear in previous_layout()"
        );
        let current = GameSnapshot::save_validated(&Simulation::new(), 0, 0, "current", 0);
        let header = GameSnapshot::read_metadata(&current).expect("read current save header");
        assert_eq!(header.layout, snapshot_layout());
        assert!(
            !supports(&header),
            "migration::supports must return false for a current-layout save"
        );
    }

    #[test]
    fn mind_control_save_converts_to_the_current_layout() {
        crate::test_fixture::on_game_stack(|| {
            let old = crate::test_fixture::bytes(
                "tools/save_compatibility/fixtures/phobos-mind-control-threat-delay.sav",
            );
            assert_eq!(
                GameSnapshot::read_preamble(old).unwrap().layout,
                PHOBOS_MIND_CONTROL_THREAT_DELAY
            );
            let mut current = super::super::storage::decode(old).unwrap();
            migrate(&mut current).unwrap();
            assert_eq!(
                GameSnapshot::read_metadata(&current).unwrap().layout,
                KRATOS_AIRCRAFT_ATTITUDE
            );
            GameSnapshot::load_with_resources(&current).unwrap();
        });
    }

    /// The mind-control writer predates the two per-anim Phobos fields; an anim
    /// in flight converts with multiplier 1.0 and the default attach position.
    #[test]
    fn an_anim_converts_with_phobos_attach_defaults() {
        use crate::sim::anim_class::{AnimObject, AnimRuntime, AnimWorldCoord};

        crate::test_fixture::on_game_stack(|| {
            let fixture = "tools/save_compatibility/fixtures/phobos-mind-control-threat-delay.sav";
            let mut current =
                super::super::storage::decode(crate::test_fixture::bytes(fixture)).unwrap();
            migrate(&mut current).unwrap();
            let mut snapshot: GameSnapshot = save_codec::deserialize(&current).unwrap();
            let id = 0x00F0_0001;
            let type_id = snapshot.sim.intern("TESTANIM");
            let anim = AnimObject::new_unattached_for_test(
                id,
                0x00F0_0001,
                type_id,
                AnimWorldCoord {
                    x: 2_688,
                    y: 2_944,
                    z: 0,
                },
                AnimRuntime {
                    current_frame: 3,
                    frame_step: 1,
                    delay_remaining: 0,
                    rate_reload: 2,
                    frame_timer: crate::sim::timer::CdTimer::started(0, 2),
                    loop_remaining: 1,
                    first_ai_guard: false,
                    constructor_reverse: false,
                    inactive: false,
                    paused: false,
                    temporal_paused: false,
                    is_veins: false,
                },
            );
            assert!(
                snapshot
                    .sim
                    .anims_mut_for_test()
                    .insert_for_test(anim.clone())
                    .is_none()
            );
            let previous = previous_layout(PHOBOS_MIND_CONTROL_THREAT_DELAY).unwrap();
            let mut old = save_codec::serialize_previous(&snapshot, &previous).unwrap();
            let preamble = save_codec::serialize(&GameSnapshotPreamble {
                product_magic: SNAPSHOT_PRODUCT_MAGIC,
                envelope_version: SNAPSHOT_ENVELOPE_VERSION,
                layout: PHOBOS_MIND_CONTROL_THREAT_DELAY,
            })
            .unwrap();
            old[..preamble.len()].copy_from_slice(&preamble);
            migrate(&mut old).unwrap();
            let converted = GameSnapshot::load_with_resources(&old).unwrap();
            assert_eq!(
                converted
                    .sim
                    .anims()
                    .find(|&(anim_id, _)| *anim_id == id)
                    .map(|(_, anim)| anim),
                Some(&anim)
            );
        });
    }

    /// Everything a layout description says a save lacks, as one set.
    fn lacked(layout: &save_codec::PreviousLayout) -> BTreeSet<(&'static str, &'static str)> {
        layout
            .absent_fields
            .iter()
            .chain(layout.common_absent_fields)
            .chain(layout.always_absent_fields)
            .flat_map(|&(owner, fields)| fields.iter().map(move |&field| (owner, field)))
            .collect()
    }

    /// Fields of structs that are saved only inside another field, with that
    /// field. Where it is absent the codec reads it from its fill bytes with a
    /// decoder that consults no list, so naming what is inside changes nothing.
    /// The hand-written lists left these out; the table names them.
    const SAVED_INSIDE: &[((&str, &str), (&str, &str))] = &[
        (
            ("SavedExtModules", "projectiles"),
            ("Simulation", "ext_modules"),
        ),
        (
            ("SavedExtModules", "motions"),
            ("Simulation", "ext_modules"),
        ),
        (
            ("SavedExtModules", "messages"),
            ("Simulation", "ext_modules"),
        ),
        (
            ("SavedExtModules", "automation_allowed"),
            ("Simulation", "ext_modules"),
        ),
        (
            ("ModifierStore", "native_rots"),
            ("Simulation", "ext_modules"),
        ),
        (
            ("NPatchInputs", "setting"),
            ("ProcessedRulesLayers", "npatch_inputs"),
        ),
    ];

    #[test]
    fn the_table_describes_every_older_save_as_the_hand_written_lists_do() {
        assert_eq!(TARGET, KRATOS_AIRCRAFT_ATTITUDE);
        for unknown in [TARGET, 0, 0xDEAD_BEEF] {
            assert!(previous_layout(unknown).is_none());
            assert!(derived_previous_layout(unknown).is_none());
        }
        for writer in &WRITERS[..WRITERS.len() - 1] {
            let id = writer.layout;
            let hand = previous_layout(id)
                .unwrap_or_else(|| panic!("{id:#010x} has no hand-written lists"));
            let table = derived_previous_layout(id).expect("every older row converts");

            let (hand_lacks, table_lacks) = (lacked(&hand), lacked(&table));
            let missed: Vec<_> = hand_lacks.difference(&table_lacks).collect();
            assert!(missed.is_empty(), "{id:#010x}: the table misses {missed:?}");
            for extra in table_lacks.difference(&hand_lacks) {
                let holder = SAVED_INSIDE
                    .iter()
                    .find(|(field, _)| field == extra)
                    .map(|&(_, holder)| holder);
                assert!(
                    holder.is_some_and(|holder| hand_lacks.contains(&holder)),
                    "{id:#010x}: the table adds {extra:?}"
                );
            }

            // The codec takes the first entry that names an absent field.
            let fill = |layout: &save_codec::PreviousLayout, owner, field| {
                layout
                    .absent_fills
                    .iter()
                    .find(|&&(o, f, _)| (o, f) == (owner, field))
                    .map(|&(_, _, bytes)| bytes)
            };
            for &(owner, field) in &hand_lacks {
                assert_eq!(
                    fill(&hand, owner, field),
                    fill(&table, owner, field),
                    "{id:#010x}: {owner}.{field}"
                );
            }

            let removed = |layout: &save_codec::PreviousLayout| -> BTreeSet<_> {
                layout
                    .removed_fields
                    .iter()
                    .flat_map(|&(owner, fields)| fields.iter().map(move |&field| (owner, field)))
                    .collect()
            };
            assert_eq!(removed(&hand), removed(&table), "{id:#010x}");

            // The codec checks each enum's appended variants on their own, in
            // list order.
            let appended = |layout: &save_codec::PreviousLayout, name| -> Vec<_> {
                layout
                    .absent_variants
                    .iter()
                    .filter(|&&(of, _)| of == name)
                    .map(|&(_, variant)| variant)
                    .collect()
            };
            let enums: BTreeSet<_> = hand
                .absent_variants
                .iter()
                .chain(table.absent_variants)
                .map(|&(name, _)| name)
                .collect();
            for name in enums {
                assert_eq!(
                    appended(&hand, name),
                    appended(&table, name),
                    "{id:#010x}: {name}"
                );
            }
        }
    }

    #[test]
    fn the_table_edits_every_frozen_save_as_the_hand_written_lists_do() {
        crate::test_fixture::on_game_stack(|| {
            let directory =
                crate::test_fixture::checkout_root().join("tools/save_compatibility/fixtures");
            let mut compared = 0;
            for entry in std::fs::read_dir(directory).unwrap() {
                let path = entry.unwrap().path();
                if path.extension().is_none_or(|extension| extension != "sav") {
                    continue;
                }
                let bytes = super::super::storage::decode(&std::fs::read(&path).unwrap()).unwrap();
                let preamble = GameSnapshot::read_preamble(&bytes).unwrap();
                let (hand, table) = (
                    previous_layout(preamble.layout),
                    derived_previous_layout(preamble.layout),
                );
                assert_eq!(hand.is_some(), table.is_some(), "{}", path.display());
                let (Some(hand), Some(table)) = (hand, table) else {
                    continue;
                };
                let edits = |layout| {
                    crate::sim::game_entity::clear_legacy_bomb_decode();
                    crate::sim::game_entity::clear_legacy_miner_decode();
                    crate::sim::game_entity::clear_legacy_slave_manager_decode();
                    crate::sim::game_entity::clear_legacy_spawn_manager_decode();
                    let (mut missing, mut removed) = (Vec::new(), Vec::new());
                    let (_, rest): (GameSnapshot, _) =
                        save_codec::deserialize_previous_with_removals(
                            &bytes,
                            layout,
                            &mut missing,
                            &mut removed,
                        )
                        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
                    (missing, removed, rest.len())
                };
                assert_eq!(edits(hand), edits(table), "{}", path.display());
                compared += 1;
            }
            assert!(compared >= 100, "only {compared} frozen saves compared");
        });
    }

    /// Every row and kept misread folded into one number.
    fn history(writers: &[Writer]) -> u64 {
        use crate::util::fnv::{FNV1A64_OFFSET_BASIS, fnv1a64_fold_bytes as fold};

        fn text(hash: u64, text: &str) -> u64 {
            fold(fold(hash, text.as_bytes()), &[0])
        }
        fn end(hash: u64) -> u64 {
            fold(hash, &[0xFF])
        }
        fn groups(hash: u64, groups: &[Fields]) -> u64 {
            end(groups.iter().fold(hash, |hash, &(owner, fields)| {
                end(fields
                    .iter()
                    .fold(text(hash, owner), |hash, field| text(hash, field)))
            }))
        }
        fn variants(hash: u64, variants: &[(&str, &str)]) -> u64 {
            end(variants
                .iter()
                .fold(hash, |hash, &(of, variant)| text(text(hash, of), variant)))
        }

        let mut hash = FNV1A64_OFFSET_BASIS;
        for writer in writers {
            hash = fold(hash, &writer.layout.to_le_bytes());
            hash = end(writer
                .built_on
                .iter()
                .fold(hash, |hash, on| fold(hash, &on.to_le_bytes())));
            hash = groups(hash, writer.adds);
            hash = end(writer
                .reads_as
                .iter()
                .fold(hash, |hash, &(owner, field, bytes)| {
                    end(fold(text(text(hash, owner), field), bytes))
                }));
            hash = variants(hash, writer.adds_variants);
            hash = groups(hash, writer.drops);
        }
        for misread in MISREAD {
            hash = fold(hash, &misread.layout.to_le_bytes());
            hash = groups(hash, misread.lacks);
            hash = variants(hash, misread.lacks_variants);
            hash = groups(hash, misread.holds);
        }
        hash
    }

    /// The rows checked, field by field and against every frozen save, to say
    /// what the hand-written lists they replaced said. A row added after them
    /// leaves this number alone.
    const CHECKED_WRITERS: usize = 108;

    #[test]
    fn the_checked_writers_stay_as_they_were_checked() {
        assert_eq!(
            history(&WRITERS[..CHECKED_WRITERS]),
            0x768F_20FC_CD36_2809,
            "the row of an older writer changed, and with it how every save from before \
             that writer converts: add a writer at the end of the table instead"
        );
    }
}

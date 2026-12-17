//! What each older player-save layout lacks, spelled out layout by layout.

use super::save_codec;

// The stock desktop v0.3.8 and v0.3.9 writers share this layout.
pub(super) const V0_3_8_AND_0_3_9: u32 = 0xFD30_A463;
pub(super) const V0_4_0: u32 = 0x9BB2_0D64;
// The next desktop writer stores an AlphaShape's Anim expiry listener.
pub(super) const ALPHA_SHAPE_LISTENER: u32 = 0xFD54_FFFF;
// d00f8183c added the Ares alternate-theater flag to each retained object image.
pub(super) const ALTERNATE_THEATER_ART: u32 = 0xCB54_5137;
// 08e1424eb (#5002) stores a high bridge's fixed deck level, and 26b2f9464
// Fly's Ares EMP spin. Older worlds hold neither: no fixed deck, so a converted
// bridge keeps its saved per-cell height until it is stamped again, and no
// spin, whose rate is read only while spinning.
pub(super) const BRIDGE_DECK_AND_FLY_SPIN: u32 = 0xCADF_6067;
// The next writer stores a map House's Ares `Degrades=` (HouseExt, read at
// hook 0x0050114D). Older worlds hold none: their Houses convert with it
// unset and keep their country's answer, as they played when saved.
pub(super) const HOUSE_DEGRADES: u32 = 0xD6C7_5D57;
// The Firestorm ice chain (docs/en/ts-ice.md) stores its Scenario growth timer,
// its solidify list and each unit's ice-sinking flag. Older worlds ran no
// ice: no timer, no cracks and no unit sinking through ice.
pub(super) const TS_ICE: u32 = 0xAFC7_F643;
// The next writer stores terrain deformation's pending second dent step.
// Older worlds have none pending.
pub(super) const TERRAIN_DENT: u32 = 0x82C3_2EA4;
// Each object stores the Tiberian Sun limpets on it (`sim::limpet`) in its
// seldom part, and its foot speed a byte saying so. Older worlds hold none:
// only a `LimpetFactor=` warhead, which no older writer read, attaches one.
pub(super) const TS_LIMPETS: u32 = 0xF612_7DC1;
// Tiberian Sun's BounceSound and ExpireSound: each saved AnimType's
// references gain both names. Older worlds had neither, which reads as None
// and plays nothing (docs/en/ts-anim-sounds.md).
pub(super) const TS_ANIM_SOUNDS: u32 = 0x9441_E8D8;
// Older writers stored neither Kratos inputs nor its infantry firing offsets.
pub(super) const KRATOS_FLH: u32 = 0x9F1B_D701;
// Tiberian Sun webs (docs/en/ts-webs.md) store the frame an infantryman's web
// runs out with a byte saying he was webbed, a warhead's web keys and an
// infantry type's Struggle record. Older worlds hold none: no man was
// webbed, end frame 0 has passed, no warhead webs and no type has Struggle
// frames.
pub(super) const TS_WEBS: u32 = 0xF215_BF3A;
// The Wasm extension modules (RFC 0001), as their branch's writer `a33fcac81`
// stored them: the world stores its modules, their modifiers, variables and
// claims, and the trigger runtime the triggers they made. Older worlds ran no
// module: both convert empty.
pub(super) const WASM_MODULES: u32 = 0xE18E_A373;
// The Wasm modules' control points (RFC 0001 0.0.22, 0.0.23): projectile
// paths and data words (`Launch`, `ProjectileFrame`), running pushes
// (`Push`), the `ImmunityFlags` and `ROTMultiplier` stats appended to `Stat`
// and the native body rates the ROT modifier keeps, without the image swap.
// Older worlds hold no path, no push and no modifier of the new stats.
pub(super) const CONTROL_POINTS: u32 = 0x919A_B3CD;
// Beside them, main's writer from #5205 stores each object image's Phobos
// ArtImageSwap name (`ObjectImageState::image_swap`). Older worlds swapped no
// image, as they played when saved.
pub(super) const ART_IMAGE_SWAP: u32 = 0x8C73_B1B3;
// Main's writer once the modules joined it, with both the modules and the
// image swap, without the control points.
pub(super) const MODULES_AND_IMAGE_SWAP: u32 = 0xB65C_0664;
// NPatch's branch writer `2e67ebaa8` stored each processed rules layer's NPatch
// key reads, which decide `RuleSet::npatch` (`rules::npatch_switch`), beside
// the webs, without the modules or the image swap. Older worlds ran no NPatch
// switch: their rules keep every NPatch key dormant, as they played when saved.
pub(super) const NPATCH_INPUTS: u32 = 0xE527_9FB2;
// Main's writer stores the modules, the image swap and the NPatch key reads,
// without the control points.
pub(super) const MODULES_SWAP_AND_NPATCH: u32 = 0xBA51_A42C;
// The control points' writer stores the control points, the image swap and
// the NPatch key reads, without the client modules' messages.
pub(super) const CONTROL_POINTS_SWAP_AND_NPATCH: u32 = 0xC66C_E753;
// The client modules writer adds their state (RFC 0001 section 10):
// the client messages waiting for `on_message` with their rate windows, and
// the room's `AutomationAllowed`. Older worlds hold no message and did not
// allow automation.
pub(super) const CLIENT_MESSAGES: u32 = 0x9909_B4E7;
// Successive module writers retained animations (#5297), door positions
// (#5298), then image overrides (#5304). Each new collection starts empty.
pub(super) const HELD_ANIMS: u32 = 0xED16_B100;
pub(super) const HELD_DOORS: u32 = 0x9593_BB1E;
pub(super) const HELD_IMAGES: u32 = 0xAA20_1352;
// #4576 added four economy fields after the former controller flag.
// Earlier saves gain their neutral encoding. The loader discards both
// fields; see snapshot::retired_driver.
pub(super) const DRIVER_POLICY: u32 = 0xD5A9_6CCA;
// This writer saves Techno+270 independently of its erase head and locomotor.
pub(super) const SHARED_WARP_OUT: u32 = 0xC0BB_86C8;
// NPatch's branch writer stores the NPatch key reads, the player's launch
// setting, the modules and the image swap, without main's later fields.
pub(super) const NPATCH_SETTING: u32 = 0xA4F1_2FAC;
// The merged writer stores main's shared warp-out flag beside the NPatch
// launch setting and every field above. v0.4.3 shipped it.
pub(super) const NPATCH_SETTING_AND_SHARED_WARP_OUT: u32 = 0xC347_5E7D;
// After v0.4.3, RFC 0001 0.3.0 (#5410) stores what modules set on each
// house's production (`ActionHeld::houses`), the rules they changed during the
// match (`ProductionState::live_rules`) and the types their
// `ProductionAllowed` answers let past the gates
// (`ModuleTriggers::production_grants`). Older worlds ran no module that set
// any of them: all three convert empty. #4890 stores the cell each unit's
// `SensorsSight=` circle sits at (`FogState::unit_sensor_centers`); a
// converted unit has none recorded, so the game finds its circle at the last
// Unlimbo/PerCell cell (+55C), where gamemd's adds leave it.
pub(super) const HOUSE_PRODUCTION_AND_SENSOR_CENTERS: u32 = 0x990D_EC1E;
// The next writer stores VERA's No Harvester Auto-Attack room option
// (`GameOptions::no_harvester_auto_attack`). Older worlds had no such option:
// they convert with it off, as they played when saved.
pub(super) const NO_HARVESTER_AUTO_ATTACK: u32 = 0xD9EF_86C1;
// The sparse building-facts writer nests the six structure-only TypeFacts
// fields at the same positional bytes as the inline writers above, so its
// saves convert with no field edits.
pub(super) const SPARSE_BUILDING_FACTS: u32 = 0xE033_4F41;
// The map owner's writer nests the world's MapClass fields, the zone grid
// through the smudges (`WorldMap`), at the same positional bytes, so every
// older writer's saves convert with no field edits.
pub(super) const WORLD_MAP: u32 = 0xB3B9_9F82;
// The next writer stores VERA's extra concurrent Lightning Storms
// (`LightningStorm::more`, docs/en/lightning-storm-concurrency.md). Older worlds
// ran one storm: they convert with none extra, as they played when saved.
pub(super) const STORM_INSTANCES: u32 = 0xD745_1610;
// NPatch #2972 stores each building's stamped sensor/disguise deposit in the
// fog's sensor bookkeeping. Older worlds hold none: their arrays stamped
// nothing at a built opening, exactly the state those worlds saved.
pub(super) const NPATCH_SENSOR_DEPOSIT: u32 = 0xC2DC_4080;
// VERA AI stores the AI each House plays (docs/en/vera-ai.md). Older worlds hold
// none: every House converts to Original AI, the AI those matches played.
pub(super) const VERA_AI_PROFILE: u32 = 0xE1C5_4EBA;
// The bunker air-target writer appended WeaponSlot::BunkerAir. Its house
// still uses the earlier VERA team AI and has no commander fields.
pub(super) const BUNKER_AIR: u32 = 0xC85F_82C5;
// Brutal VERA AI's commander stores its plan in each House
// (`HouseState::vera_commander`), beside sim-bench's test handicap
// (`HouseState::bench_handicap`). Older worlds hold neither: every House
// retains its team AI and has no benchmark handicap.
pub(super) const VERA_AI_COMMANDER: u32 = 0xCB17_F74B;
// The MCV sound writer before the commander joined it stored BuildingDrop
// and the BunkerAir selector. Its Houses still used the team AI.
pub(super) const RA2_BUILDING_DROP: u32 = 0xDD5A_65C7;
// The combined writer retains the RA2 Voc ID alongside the commander.
// A converted save recovers a missing ID from its saved AudioVisual layers.
pub(super) const COMMANDER_AND_BUILDING_DROP: u32 = 0xBB2B_A4EA;
// The extension-switch writer stores the Phobos pass reads and launch setting
// (`ProcessedRulesLayers::phobos_inputs`) beside the fields above. Older worlds
// read no Phobos key and played under the setting Auto.
pub(super) const PHOBOS_INPUTS: u32 = 0xC6F9_1C13;
// The next writer stores NPatch's side-indexed gate lists, `OverlayWalls=` and
// `PlayableCountries=` in the rules registry, and the extra-Side reader flag.
// Older worlds hold none: no side-indexed gate, the stock wall overlays, the
// stock Random bound and no Ares SideExt read under NPatch.
pub(super) const NPATCH_SIDE_FEATURES: u32 = 0xE1B2_6E8B;
// The first player-queue writer predates the NPatch side fields. It already
// stored the commander-order bit alongside the local completion flag.
pub(super) const COMMANDER_FACTORY_ORDERS: u32 = 0xCBE3_C4AD;
pub(super) const COMMANDER_ORDERS_AND_NPATCH_SIDES: u32 = 0x9528_E5DF;
// RA2 Mode keeps each BuildingType's base defense values, derived from its
// weapons after every Rules pass, with the processed type
// (`ProcessedType::ra2_base_defense`, docs/en/ra2-mode.md). Older worlds hold
// none: every type converts with zeros, the values those matches read.
pub(super) const RA2_BASE_DEFENSE: u32 = 0xB7E1_5F39;
// The next writer stores the six manager tables in the snapshot envelope
// instead of the entity caches, on top of the NPatch side features.
pub(super) const NPATCH_MANAGER_STORES: u32 = 0xA98C_3390;
// The derelict branch used the same manager caches as the commander writer.
pub(super) const DERELICT_POWER_LATCH: u32 = 0xDF56_0DF7;
pub(super) const DERELICT_MANAGER_STORES: u32 = 0xE4D8_B70C;
// The combined writer stores RA2 Mode's derived base defense values alongside
// the derelict power latch and the envelope manager tables.
pub(super) const RA2_BASE_DEFENSE_AND_MANAGER_STORES: u32 = 0xAF52_7369;
// The Phobos airstrike-target writer stores the single manager that owns a
// target's `TechnoExt::AirstrikeTargetingMe` marker. Older worlds kept no such
// pointer: their airstrike markers were the Structure-only Techno+294 link,
// and a converted non-building target has no marker to colour.
pub(super) const PHOBOS_AIRSTRIKE_MARKER: u32 = 0xFA6F_5E61;
// The Phobos AlternateFLH writer stores the sixth AlternateFLH5 port, UnitType
// multi-turret counts/offsets and BurstPerTurret, and the AlternateFLH.OnTurret
// and AlternateFLH.ApplyVehicle ART gates in `WeaponOffsets` (PR #5731). Older
// worlds hold none of these fields: they convert with zero/None/empty defaults,
// matching how those matches played when saved.
pub(super) const PHOBOS_ALTERNATE_FLH: u32 = 0x9F61_3D16;
// The custom-radiation writer keys active sites by identity and records each
// Phobos cell contribution per site. Retail's center-keyed `sites` and
// `creation_order` keep their positions in the wire form, so an older save
// restores its stock sites and gains identities on conversion. The identity
// maps, per-site cells and `RadSite.id` are absent before this writer, and so
// are the Phobos fallback Houses it compiled into every projectile.
pub(super) const RADIATION_SITE_IDS: u32 = 0x914E_4CE9;
// The next writer stores Phobos's per-object shield and placement history, its
// AutoDeath timer and flag, its PassengerDeletion timer and the owner-change
// revert latch. It also keeps the House limbo counters, the DigitalDisplay
// shape history, each anim's invoker and the scenario's AutoDeath object ids.
// Older worlds ran none of these: no shield, placement history, timer, pending
// death or deletion, no latched revert, no invoker and no registrations.
pub(super) const AUTO_DEATH_AND_PASSENGER_DELETION: u32 = 0x84A0_D500;
// The team-target and move writer stores Phobos' house-wide force and its move
// tuning on top of #5835's AutoDeath state. Older worlds hold neither: both
// decode as None/false and None/0, which leaves the team-level
// `OnlyTargetHouseEnemy=` and the rules' `[General] CloseEnough=` in charge.
pub(super) const PHOBOS_MOVE_TEAM_STATE: u32 = 0xE22F_31C7;
// The next writer stores VERA's Upgrade Crate Limit match option
// (`GameOptions::upgrade_crate_limit`) and how often each object took each
// upgrade crate under it (`CrateMultipliers::levels`). Older worlds had
// neither: they convert with the option off, gamemd's own, and no counts.
pub(super) const UPGRADE_CRATE_LIMIT: u32 = 0xECEB_F24E;
// The next writer stores VERA's Extra Upgrade Crates match option
// (`GameOptions::extra_upgrade_crates`) and how often each object took the
// Range, Rate of Fire, HP and Healing crates (`CrateMultipliers::extra_levels`).
// Older worlds had neither: they convert with the option off and no counts.
pub(super) const EXTRA_UPGRADE_CRATES: u32 = 0xCC5E_136F;

// AttachEffect instances and their derived stat cache joined `Seldom`; saves
// written before this writer have neither field and convert with an empty list
// and identity multipliers.
pub(super) const PHOBOS_ATTACH_EFFECT: u32 = 0xE3A9_F9AE;

// The combined writer stores AttachEffect instances beside Extra Upgrade Crates.
pub(super) const PHOBOS_ATTACH_EFFECT_AND_EXTRA_CRATES: u32 = 0xB868_EF26;

// The next writer stores the Phobos superweapon sidebar's collapsed state in
// the retained local sidebar envelope (`SavedSidebarOrder`). Older worlds hold
// no such field: they convert with the column expanded, as Phobos opens it.
pub(super) const PHOBOS_SIDEBAR_COLLAPSE: u32 = 0xE0D6_64DC;

// Bot seats (RFC 0001 6j): each claimed house records the bot seat that plays
// it and that bot's bits (`HouseClaim::bot_seat`, `by_bot`), each module its
// bot file name (`SavedSlot::name`), and `ModuleSource` gains `Bot`, appended
// so the older tags keep their places. Older worlds seated no bot: every
// house converts with none and every module with no name.
pub(super) const BOT_SEATS: u32 = 0xDFF2_CD6E;

// Phobos shields keep each object's recovery modifier windows, the idle
// animation and its chosen name, so a save mid-recovery resumes with the same
// shield timers. Older worlds held only the timer envelope; they convert with
// no modifier window, no live idle animation and no chosen name.
pub(super) const PHOBOS_SHIELDS: u32 = 0xDCC4_2271;

// The retained TerrainType read state now stores the Phobos ore-spawner
// extension in every build, where earlier writers compiled it out. It is the
// last field of `TerrainTypeReadState`, so every earlier layout lacks it.
pub(super) const PHOBOS_ORE_SPAWNERS: u32 = 0xCD11_912E;
// The Phobos PipScale writer stores each House's four weed-storage slots in
// `Economy::weed_storage`. Every earlier world has no weed store, so it
// converts with four zero bales, which is how a Weeder house started.
pub(super) const PHOBOS_PIP_SCALE: u32 = 0xB79B_9874;
pub(super) const WEED_STORAGE: (&str, &[&str]) = ("Economy", &["weed_storage"]);
pub(super) const EMPTY_WEED_STORAGE: &[u8] = &[0; 32];
pub(super) const TERRAIN_READ_SPAWNER: (&str, &[&str]) =
    ("TerrainTypeReadState", &["spawns_tiberium_ext"]);
// This writer stores Phobos insignia in every build and also includes the
// PipScale writer's weed store. `ProcessedType.phobos_insignia` is all-zero in
// its constructor, so the historical decoder's absent-field bytes already read
// as the value an older world needs.
pub(super) const PHOBOS_INSIGNIA: u32 = 0xF14A_5A5B;
pub(super) const PROCESSED_TYPE_INSIGNIA: (&str, &[&str]) = ("ProcessedType", &["phobos_insignia"]);
/// This writer also stores `JumpjetFlightParams.crash_rot`; a crash rotation
/// of `-1` keeps the stock `0x2D00` spin.
pub(super) const PHOBOS_JUMPJET_CLIMB: u32 = 0xF7DB_4561;
pub(super) const CRASH_ROT: (&str, &[&str]) = ("JumpjetFlightParams", &["crash_rot"]);
pub(super) const NEG_ONE_I32: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF];
/// `PhobosSpawnsTiberium::ctor()` as the codec writes it: type 0, range 1,
/// growth stage `{3}`, one cell per animation and no particle. An old stock
/// save restored with the launch setting On must get these Phobos defaults,
/// not all zeros.
pub(super) const PHOBOS_SPAWNER_CTOR: &[u8] = &[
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
pub(super) const PER_FACTORY_QUEUES: u32 = 0xD0D3_C2A0;
pub(super) const PER_FACTORY_DEMAND: (&str, &[&str]) = ("ProductionState", &["demand"]);
// Phobos' custom falling damage keeps `TechnoExt::OnParachuted` beside the
// fall state (`ObjectFallState::on_parachuted`): an in-air type change raises
// it and the landing reads and clears it. No earlier world could raise it, so
// every older object converts with it clear.
pub(super) const PHOBOS_FALLING_DAMAGE: u32 = 0xF101_8E42;
pub(super) const ON_PARACHUTED: (&str, &[&str]) = ("ObjectFallState", &["on_parachuted"]);
// Phobos' custom harvester gather animations keep a VehicleType's three
// `OreGathering.*` lists in the processed rules (`ProcessedType::ore_gathering`)
// in every build. No earlier writer compiled the field in, so every older
// world's processed rules convert with the lists empty, which is the stock
// gather animation it played. Empty lists are zero bytes and need no fill.
pub(super) const PHOBOS_ORE_GATHERING: u32 = 0x9991_E97E;
pub(super) const PROCESSED_TYPE_ORE_GATHERING: (&str, &[&str]) =
    ("ProcessedType", &["ore_gathering"]);
// Each type's weapon offsets keep Phobos' own `AlternateFLHs`
// (`WeaponOffsets::phobos_alternate_flhs`), which every rules pass that reads
// the type appends to. No earlier writer kept them, so every older world's
// processed rules convert with the list empty, and a Phobos game then answers
// its ports as that writer did: the stock five, then `AlternateFLH5`. An
// empty list is zero bytes and needs no fill.
pub(super) const PHOBOS_ALTERNATE_FLH_PORTS: u32 = 0xCFD7_1875;
pub(super) const WEAPON_OFFSETS_PHOBOS_ALTERNATE_FLHS: (&str, &[&str]) =
    ("WeaponOffsets", &["phobos_alternate_flhs"]);
// Phobos' crate improvements keep five `[CrateRules]` values on `CrateRules`:
// whether `FreeMCV` was written, `CrateOnlyOnLand`, `UnitCrateVehicleCap`,
// `HealBaseNoScatter` and `FreeMCV.CreditsThreshold`. No earlier writer stored
// them, so older worlds convert with the Phobos constructor values: absent, off,
// 50, absent (true under Phobos) and 1500.
pub(super) const PHOBOS_HEAL_BASE_NO_SCATTER: u32 = 0xE73C_0D54;
/// The crate-improvements writer stored the four earlier `[CrateRules]` values
/// but not `HealBaseNoScatter`.
pub(super) const PHOBOS_CRATE_IMPROVEMENTS: u32 = 0xA0BB_A6FD;
/// Both branches' writers: Phobos' `AlternateFLHs` and the five crate values.
/// This writer is newer than either branch's own layout, so a save from either
/// branch converts by filling only the field that branch lacked.
pub(super) const PHOBOS_ALTERNATE_FLH_AND_HEAL_BASE: u32 = 0x84E5_8A65;
// The Phobos airburst/splits port stores the projectile type's `Gravity=` and
// the firer's captured FirepowerMult in every build. Earlier stock writers
// compiled both fields out, so their worlds convert with no type gravity (the
// live Rules value) and an unscaled payload (1.0).
pub(super) const PROJECTILE_PHOBOS_FIELDS: u32 = 0xFD8B_B179;
pub(super) const PROJECTILE_GRAVITY: (&str, &[&str]) = ("ProjectileCollisionPolicy", &["gravity"]);
pub(super) const PROJECTILE_FIREPOWER_MULTIPLIER: (&str, &[&str]) =
    ("ProjectilePayload", &["firepower_multiplier"]);
/// `NativeF64Bits::ONE` as the codec writes it.
pub(super) const ONE_F64: &[u8] = &[0, 0, 0, 0, 0, 0, 0xF0, 0x3F];
/// The writer that also stores `[AudioVisual] MissingCameo=`. Every earlier
/// writer left the field out, so their saves restore the stock `XXICON.SHP`
/// through `MISSING_CAMEO_DEFAULT` rather than a zero-length string.
pub(super) const PHOBOS_MISSING_CAMEO: u32 = 0xF238_D1CA;
pub(super) const MISSING_CAMEO_FIELD: (&str, &[&str]) =
    ("NativeRulesRegistryState", &["rules_missing_cameo"]);
/// The veinhole/weeds writer adds the monster runtime, the cell/centre indexes
/// and the vein-animation flags. Every earlier world has no veinhole monster,
/// so those fields convert absent: `None`, empty maps/sets and a clear
/// `IsVeins` bit. The current value is filled from the writer after the merge.
pub(super) const PHOBOS_VEINHOLE_WEEDS: u32 = 0xEF6A_D7E4;
/// The considered-as writer adds the team definitions' recruit map. Every
/// earlier world has no map, so it converts with no considered types, exactly
/// as those matches recruited.
pub(super) const PHOBOS_TEAM_CONSIDERED_AS: u32 = 0xE803_4946;
pub(super) const TEAM_CONSIDERED_AS: (&str, &[&str]) = ("TeamScriptVm", &["member_considered_as"]);
/// The timer-blink-colour writer stores Phobos'
/// `[AudioVisual] TimerBlinkColorScheme=` in every build. Earlier writers
/// compiled the field out, so their saves restore the constructor value 5,
/// the third `[Colors]` entry the stock game blinks in.
pub(super) const PHOBOS_TIMER_BLINK_COLOR: u32 = 0xC63F_75CC;
pub(super) const TIMER_BLINK_COLOR_FIELD: (&str, &[&str]) = (
    "NativeRulesRegistryState",
    &["rules_timer_blink_color_scheme"],
);
/// The `KeepTargetOnMove` writer adds the Unit latch to every `GameEntity`.
/// Earlier worlds never kept a target across a Move order, so their absent
/// zero read is the constructor false.
pub(super) const PHOBOS_KEEP_TARGET_ON_MOVE: u32 = 0xEE93_CC71;
pub(super) const KEEP_TARGET_ON_MOVE_FIELD: (&str, &[&str]) =
    ("GameEntity", &["keep_target_on_move"]);
/// The Phobos constructor value for `TimerBlinkColorScheme`: scheme 5.
pub(super) const TIMER_BLINK_COLOR_FIVE: &[u8] = &[5, 0, 0, 0];
/// The prone-speed writer stores Phobos' `ProneSpeed.Crawls`/`NoCrawls`,
/// `[InfantryType] ProneSpeed` and the ART image key
/// `SecondaryFireSequenceLandOnly` in every build. The rules keys are read
/// from the saved INI text, but earlier writers compiled the ART answer out,
/// so their infantry convert with none and take `[General]`, as those matches
/// played.
pub(super) const PHOBOS_PRONE_SPEED_AND_LAND_ONLY: u32 = 0xEF9A_0D92;
/// The writer after Phobos' `DestroyAnim.Random=` was added to processed
/// techno references. Old saves leave that optional field as `None`.
pub(super) const PHOBOS_DESTROY_ANIM: u32 = 0xA024_1FB6;
pub(super) const DESTROY_ANIM_RANDOM_FIELD: (&str, &[&str]) =
    ("TechnoTypeReferences", &["destroy_anim_random"]);
pub(super) const INFANTRY_ART_SECONDARY_FIRE_SEQUENCE_LAND_ONLY: (&str, &[&str]) =
    ("InfantryArt", &["secondary_fire_sequence_land_only"]);
// The merged writer stores main's destroy-anim reference, prone-speed fields
// and keep-target latch together with this branch's deployment keys; its test
// build's overlay fields give the layout the frozen save check names.
pub(super) const PHOBOS_PRONE_SPEED_AND_KEEP_TARGET: u32 = 0xA77B_E06C;
/// The deploy-direction writer adds the eight Phobos `[VehicleType]`
/// deployment keys on `TechnoTypeReferences` to the keep-target layout. Every
/// earlier writer stored none, so their saves convert with the constructor
/// values below.
pub(super) const PHOBOS_DEPLOY_DIRECTION: u32 = 0x834E_7BFD;
// Group arrival and approach orders survive a save between ticks.
// Earlier path batches have neither kind of order.
pub(super) const ASTAR_CORRIDOR: u32 = 0xCC11_C32D;
// Older orders retain their arrivals and approach files with no pacing.
pub(super) const MOVE_TOGETHER: u32 = 0xBDCF_5E7F;
// Only explicitly selected VERA AI seats use the new profile. Older
// commanders resume on their original plan with no adaptive strategy.
pub(super) const ADAPTIVE_COMMANDER: u32 = 0xA4AA_8C96;
// VERA's AI base-building tail joined `HouseAiProduction`; every earlier
// writer stored no tail, so a converted save starts with an empty queue and
// the planner refills it on the next tick.
pub(super) const AI_BUILDING_QUEUE: u32 = 0x9B31_5227;
pub(in crate::sim::snapshot) const AI_BUILDING_QUEUE_FIELDS: (&str, &[&str]) = (
    "HouseAiProduction",
    &["queued_buildings", "queued_buildings_len"],
);
// The grinder extras writer stores the Phobos grinder weapon's ROF stamp and
// refund accumulator on every building. Every earlier writer lacks the field,
// so a converted building starts with both at zero.
pub(super) const PHOBOS_GRINDING_EXTRAS: u32 = 0xDB84_1A32;
// The terrain-animation writer stores Phobos' TerrainType extension in the
// retained read state and each live animation's explicit length and damaged-frame
// flag. Every earlier writer lacks both: a converted type keeps the constructor
// (no custom destroy animation/sound, no explicit length, no damaged frames),
// and a converted animation keeps the image-derived defaults.
pub(super) const PHOBOS_TERRAIN_ANIMATION: u32 = 0xC3DE_F3C1;
/// The chrono-teleport writer stores each object's Phobos `LastWarpInDelay`
/// warp-in freeze countdown (`FootExt::LastWarpInDelay`, `Seldom`). Every
/// earlier writer lacked the field, so a converted object resumes unfrozen, the
/// state those matches played for a warp that had already landed.
pub(super) const PHOBOS_CHRONO_TELEPORT: u32 = 0xCC17_05D7;
pub(in crate::sim::snapshot) const WARP_IN_EXTRA_DELAY_FIELD: (&str, &[&str]) =
    ("Seldom", &["warp_in_extra_delay"]);
pub(super) const TERRAIN_EXTENSION_FIELDS: (&str, &[&str]) =
    ("TerrainTypeReadState", &["phobos_terrain_ext"]);
pub(super) const TERRAIN_ANIMATION_STATE_FIELDS: (&str, &[&str]) = (
    "TerrainAnimationState",
    &["animation_length", "has_damaged_frames"],
);
pub(in crate::sim::snapshot) const GRINDING_WEAPON_FIELD: (&str, &[&str]) =
    ("BuildingPart", &["grinding_weapon"]);
/// `GrindingWeaponState::default()` as the codec writes it: i64 0, i32 0.
pub(super) const GRINDING_WEAPON_ZERO: &[u8] = &[0; 12];
pub(super) const ARMY_STRATEGY: (&str, &[&str]) = ("ArmyState", &["strategy"]);
pub(super) const ADAPTIVE_PROFILE: (&str, &str) = ("AiProfile", "Adaptive");
// The sidebar and scoped factory orders each append one variant. All
// prior tags retain their original payloads and wire values.
pub(super) const CLASSIFIED_CAMEOS: u32 = 0xDAF7_AA05;
pub(super) const CAMEO_CLASS: (&str, &str) = ("SavedCameoId", "ClassifiedObject");
pub(super) const SCOPED_CAMEO: (&str, &str) = ("Command", "CameoAtFactory");
// A Wasm module's Planning Mode house orders append four variants to the
// order queue's command. All prior tags keep their payloads and wire values.
pub(super) const PLAN_ORDERS: u32 = 0xDFF4_DA15;
pub(super) const PLAN_WAYPOINT: (&str, &str) = ("OrderCommand", "PlanWaypoint");
pub(super) const PLAN_CONNECT_CELL: (&str, &str) = ("OrderCommand", "PlanConnectCell");
pub(super) const PLAN_CONNECT_OBJECT: (&str, &str) = ("OrderCommand", "PlanConnectObject");
pub(super) const PLAN_COMMIT: (&str, &str) = ("OrderCommand", "PlanCommit");
pub(super) const BEFORE_PLAN_ORDERS: &[(&str, &str)] = &[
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
pub(super) const PHOBOS_TERRAIN_OBJECTS: u32 = 0xA82C_EA1A;
pub(super) const TERRAIN_OBJECT_TYPE_KEYS: (&str, &[&str]) = (
    "TerrainObjectType",
    &[
        "is_passable",
        "can_be_built_on",
        "has_crumbling_frames",
        "crumbling_sound",
    ],
);
pub(super) const TERRAIN_READ_KEYS: (&str, &[&str]) = (
    "TerrainTypeReadState",
    &["is_passable", "can_be_built_on", "has_crumbling_frames"],
);
pub(super) const TERRAIN_OBJECT_CRUMBLING: (&str, &[&str]) =
    ("TerrainObjectState", &["crumbling", "passable"]);
/// The factory-restriction writer stores `ExcludeFromMultipleFactoryBonus=` on
/// each structure's tracking facts, the per-slot `Num*_NonMFB` counters that
/// the MultipleFactory bonus subtracts, and the `FactoryPlant` restriction each
/// base reservation keeps. Every earlier writer lacked all four fields, so a
/// converted house excludes no building from the MultipleFactory bonus, reserves
/// no restricted plant, and its bonus matches the raw counters, as those matches
/// ran.
pub(super) const PHOBOS_FACTORY_RESTRICTIONS: u32 = 0x954F_3458;
pub(in crate::sim::snapshot) const EXCLUDE_FROM_MULTIPLE_FACTORY_BONUS_FIELD: (&str, &[&str]) =
    ("TrackingFacts", &["exclude_from_multiple_factory_bonus"]);
pub(in crate::sim::snapshot) const NON_MFB_FACTORIES_FIELD: (&str, &[&str]) =
    ("HouseTracking", &["non_mfb_factories"]);
pub(in crate::sim::snapshot) const PLANT_RESTRICTIONS_FIELD: (&str, &[&str]) =
    ("RegisteredBuilding", &["plant_restrictions"]);
pub(in crate::sim::snapshot) const RESTRICTED_PLANTS_FIELD: (&str, &[&str]) =
    ("HouseBaseState", &["restricted_plants"]);
/// The overlay-id writer stores `[OverlayTypes]` ids above 254: a cell keeps
/// the byte every older writer stored as the id's low byte and adds a high
/// byte beside it. A stored byte is 0..=254 and never needs one, so every
/// earlier writer converts with a zero high byte and its walls, ore and crates
/// keep the id they were saved with.
pub(super) const OVERLAY_IDS_ABOVE_A_BYTE: u32 = 0x8552_7908;
pub(in crate::sim::snapshot) const OVERLAY_HIGH_FIELD: (&str, &[&str]) =
    ("OverlayCell", &["overlay_id_high"]);
// The attach-routines writer stores engine-side micro routines attached by
// `AttachRoutine` (1043) in `ActionHeld::routines`. Every earlier writer
// lacked the map, and zero bytes decode as an empty `BTreeMap`.
pub(super) const MODULE_ATTACH_ROUTINES: u32 = 0xA335_AD26;
pub(in crate::sim::snapshot) const HELD_ROUTINES: (&str, &[&str]) = ("ActionHeld", &["routines"]);

// The radar/palette writer stores Phobos' per-TerrainType `MinimapColor` on
// the processed type and its retained read state, plus each live object's copy
// of it. Every earlier writer lacks the three fields, and zero bytes already
// read as the constructor answer: no key, so the stock terrain-object color.
pub(super) const PHOBOS_TERRAIN_RADAR_COLOR: u32 = 0x83E4_6828;
pub(super) const TERRAIN_MINIMAP_COLOR_TYPE: (&str, &[&str]) =
    ("TerrainObjectType", &["minimap_color"]);
pub(super) const TERRAIN_MINIMAP_COLOR_READ: (&str, &[&str]) =
    ("TerrainTypeReadState", &["minimap_color"]);
pub(super) const TERRAIN_MINIMAP_COLOR_OBJECT: (&str, &[&str]) =
    ("TerrainObjectState", &["minimap_color"]);
pub(super) const TERRAIN_MINIMAP_COLOR_CELL: (&str, &[&str]) =
    ("ResolvedTerrainCell", &["terrain_object_minimap_color"]);

// The VERA AI team-coordination writer stores each commander's alliance report
// and canonical leader plan in `CommanderState::team`. Every earlier writer
// lacked the field, and two zero bytes decode as `TeamCoordState::default()`
// (`report: None, plan: None`).
pub(super) const VERA_TEAM_COMMAND: u32 = 0xE3FE_9F4A;
pub(in crate::sim::snapshot) const COMMANDER_TEAM_FIELD: (&str, &[&str]) =
    ("CommanderState", &["team"]);

// The Phobos drop-pod writer stores the frame each drop pod began carrying
// its Foot in `DropPodFlight::start_frame`, the value Phobos reads from the
// Foot's `ParalysisTimer.StartTime`. Every earlier writer lacked the field,
// and four zero bytes decode as frame 0 of the pod's flight.
pub(super) const PHOBOS_DROP_POD: u32 = 0xA9AA_2420;
pub(in crate::sim::snapshot) const DROP_POD_START_FRAME_FIELD: (&str, &[&str]) =
    ("DropPodFlight", &["start_frame"]);
pub(in crate::sim::snapshot) const PROCESSED_TYPE_PHOBOS_DROP_POD_FIELD: (&str, &[&str]) =
    ("ProcessedType", &["phobos_drop_pod"]);

// The Phobos weapon-firing writer stores the charge-turret countdown that
// overrides the rearm timer and the infantry latch that skips the target-change
// `Do_Action` after a `FireOnce.ResetSequence=no` shot. Every earlier writer
// lacked both: an unstarted timer keeps the stock rearm-countdown behavior,
// and a clear latch keeps every mission-target change.
pub(super) const PHOBOS_WEAPON_FIRING: u32 = 0xE1DC_533C;
pub(in crate::sim::snapshot) const CHARGE_TURRET_TIMER_FIELD: (&str, &[&str]) =
    ("TurretSelection", &["charge_turret_timer"]);
pub(in crate::sim::snapshot) const SKIP_TARGET_CHANGE_RESET_SEQUENCE_FIELD: (&str, &[&str]) = (
    "InfantryMissionLeaf",
    &["skip_target_change_reset_sequence"],
);

// The firing-animation writer stores each anim's Phobos `AnimExt` tracking
// (`firing_anim`: weapon, Fire_At weapon index, burst index, last facing and
// owner coordinate) on `AnimObject`. Every earlier writer lacked the field,
// and its zero tag reads as `None`, an anim with no firing-anim tracking.
pub(super) const PHOBOS_FIRING_ANIM: u32 = 0xF102_E7F2;
pub(in crate::sim::snapshot) const ANIM_FIRING_ANIM_FIELD: (&str, &[&str]) =
    ("AnimObject", &["firing_anim"]);

// The warhead-animation writer stores Phobos'
// `TechnoExt::WHAnimRemainingCreationInterval` on each saved Techno and the
// per-warhead-type `WarheadTypeExt::RemainingAnimCreationInterval` map on the
// simulation. Every earlier writer lacked both; four zero bytes decode as the
// constructor count 0 and an empty map as every warhead's count 0.
pub(super) const PHOBOS_WARHEAD_ANIM: u32 = 0xF090_57D6;
pub(in crate::sim::snapshot) const SELDOM_WARHEAD_ANIM_INTERVAL_FIELD: (&str, &[&str]) =
    ("Seldom", &["wh_anim_remaining_creation_interval"]);
pub(in crate::sim::snapshot) const WARHEAD_ANIM_RUNTIME_FIELD: (&str, &[&str]) =
    ("Simulation", &["warhead_anim_runtime"]);

// The Kratos anim-damage writer stores Kratos `AnimStatus` on every saved
// anim: the damage cooldown clock, whether its initial start happened, the
// creating Techno and whether that creator died. Every earlier writer lacked
// all four; an unstarted clock and false/None reads as a new anim's state.
pub(super) const KRATOS_ANIM_DAMAGE: u32 = 0xF6CB_DF0F;
pub(in crate::sim::snapshot) const ANIM_KRATOS_DAMAGE_FIELDS: (&str, &[&str]) = (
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
pub(super) const PHOBOS_PARASITE: u32 = 0xEABF_04B5;
pub(in crate::sim::snapshot) const PROCESSED_TYPE_WARHEAD_PARASITE: (&str, &[&str]) =
    ("ProcessedType", &["warhead_parasite"]);
/// Rules-registry scalars added with the same writer:
/// `[CombatDamage] Parasite.DisableParticleSystem` (default false) and
/// `[AudioVisual] Parasite.GrappleAnim` (outer `None`, stock SQDG). Older
/// saves convert their all-zero reads back to those constructor values.
pub(in crate::sim::snapshot) const NATIVE_RULES_PARASITE_FIELDS: (&str, &[&str]) = (
    "NativeRulesRegistryState",
    &[
        "rules_parasite_disable_particle_system",
        "rules_parasite_grapple_anim",
    ],
);
/// `WarheadParasiteReadState::default()` as the codec writes it: no particle
/// system override, no disable override, `AffectedTarget::INFANTRY` (0x08) and
/// no grapple-animation override.
pub(in crate::sim::snapshot) const PARASITE_DEFAULT_READ: &[u8] = &[0, 0, 8, 0];
/// The Phobos warhead Jumpjet overrides writer stores each warhead type's
/// retained `Jumpjet*` pass reads (`ProcessedType::warhead_jumpjet`,
/// docs/en/phobos-jumpjet-overrides.md). Every earlier writer lacks the field;
/// it converts with every override unset, inheriting the target type's
/// Jumpjet block.
pub(super) const PHOBOS_JUMPJET_OVERRIDES: u32 = 0xEE1D_A9BB;
pub(in crate::sim::snapshot) const PROCESSED_TYPE_WARHEAD_JUMPJET: (&str, &[&str]) =
    ("ProcessedType", &["warhead_jumpjet"]);
/// `JumpjetOverride::default()` as the codec writes it: nine `None` fields.
pub(in crate::sim::snapshot) const JUMPJET_DEFAULT_READ: &[u8] = &[0; 9];

// The Kratos aircraft-attitude writer stores the per-aircraft automatic pitch
// state (`GameEntity::attachments.kratos_aircraft_attitude`). Every earlier
// writer lacked the field; the absent `Option` tag byte zero decodes as `None`.
pub(super) const KRATOS_AIRCRAFT_ATTITUDE: u32 = 0xE752_322A;
pub(in crate::sim::snapshot) const KRATOS_AIRCRAFT_ATTITUDE_FIELD: (&str, &[&str]) =
    ("GameEntity", &["kratos_aircraft_attitude"]);

// The Phobos mind-control threat-delay writer stores the absolute frame
// through which a victim's original side ignores it as an automatic target
// (`MindControlLink::controlled_threat_frame`). Every earlier writer lacked the
// field; four zero bytes decode as no pending delay.
pub(super) const PHOBOS_MIND_CONTROL_THREAT_DELAY: u32 = 0x9D4F_5675;
pub(in crate::sim::snapshot) const MIND_CONTROL_THREAT_FRAME_FIELD: (&str, &[&str]) =
    ("MindControlLink", &["controlled_threat_frame"]);

// The Phobos animation attach/weapon writer stores two per-instance Phobos
// `AnimExt` fields (`FirepowerMult` and the active `AttachedAnimPosition`).
// Every earlier writer lacks both; one converts with multiplier 1.0 and
// AttachedAnimPosition::Default (variant 0).
pub(super) const PHOBOS_ANIM_WEAPON_ATTACH: u32 = 0xAD35_9A08;
pub(super) const ANIM_PHOBOS_ATTACH_FIELDS: (&str, &[&str]) = (
    "AnimObject",
    &["phobos_firepower_mult", "phobos_attached_position"],
);
/// `NativeF64Bits::ONE` as the codec writes it.
pub(super) const ANIM_FIREPOWER_MULT_ONE: &[u8] = ONE_F64;
/// `AttachedAnimPosition::Default` as the codec writes a unit enum variant.
pub(super) const ATTACHED_ANIM_POSITION_DEFAULT: &[u8] = &[0, 0, 0, 0];
// The Phobos crater ore destruction and detached anim report writer stores
// each anim type's `AnimTypeReferences::detached_report`
// (`ProcessedType::anim_references`, docs/en/phobos-anim-crater-sound.md).
// Every earlier writer lacks the field; one zero byte decodes as `None`.
pub(super) const PHOBOS_ANIM_CRATER_DETACHED_REPORT: u32 = 0xE42D_2EFF;
pub(in crate::sim::snapshot) const ANIM_DETACHED_REPORT_FIELD: (&str, &[&str]) =
    ("AnimTypeReferences", &["detached_report"]);
// The combined writer stores both the attach fields and `detached_report`.
pub(super) const PHOBOS_ANIM_WEAPON_ATTACH_AND_CRATER_DETACHED: u32 = 0xB77B_FB4D;
// The shield transfer-state writer stores whether a live shield came from
// `Shield.AttachTypes` (default for `AllowTransfer`) and the original shield
// parked while the object's type has no shield. Older writers kept neither:
// every old shield transfers by default, matching their single hardcoded
// `attached` answer, and no parked shield exists.
pub(super) const PHOBOS_SHIELD_TRANSFER_STATE: u32 = 0xECAC_4C4A;
pub(in crate::sim::snapshot) const SHIELD_ATTACHED_FIELD: (&str, &[&str]) =
    ("ShieldState", &["attached"]);
pub(in crate::sim::snapshot) const SELDOM_SAVED_SHIELD_FIELD: (&str, &[&str]) =
    ("Seldom", &["saved_shield"]);
pub(in crate::sim::snapshot) const SHIELD_ATTACHED_LEGACY: &[u8] = &[1];
pub(super) const BEFORE_CLASSIFIED_CAMEOS: &[(&str, &str)] = &[
    CAMEO_CLASS,
    SCOPED_CAMEO,
    PLAN_WAYPOINT,
    PLAN_CONNECT_CELL,
    PLAN_CONNECT_OBJECT,
    PLAN_COMMIT,
];
pub(super) const BEFORE_ADAPTIVE: &[(&str, &str)] = &[
    ADAPTIVE_PROFILE,
    CAMEO_CLASS,
    SCOPED_CAMEO,
    PLAN_WAYPOINT,
    PLAN_CONNECT_CELL,
    PLAN_CONNECT_OBJECT,
    PLAN_COMMIT,
];
pub(super) const PATH_BATCH_ORDERS: (&str, &[&str]) =
    ("PathBatch", &["arrivals", "paced", "files"]);
pub(super) const PROCESSED_TYPE_DEPLOY_DIRECTION: (&str, &[&str]) = (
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
pub(super) const TERRAIN_VEINHOLE: (&str, &[&str]) = ("TerrainObjectState", &["veinhole"]);
pub(super) const TERRAIN_VEINHOLE_STORE: (&str, &[&str]) = (
    "TerrainObjectStore",
    &["veinhole_cells", "veinhole_centers"],
);
pub(super) const ANIM_IS_VEINS: (&str, &[&str]) = ("AnimRuntime", &["is_veins"]);
pub(super) const TERRAIN_VEIN_ATTACHED: (&str, &[&str]) =
    ("TerrainObjectStore", &["vein_anim_attached"]);
/// An absent `Option`: `None`.
pub(in crate::sim::snapshot) const NONE_OPTION: &[u8] = &[0];
/// An empty `BTreeMap`/`BTreeSet`: one zero length.
pub(super) const EMPTY_MAP: &[u8] = &[0; 8];
/// `XXICON.SHP` as the codec writes a `String`: an eight-byte length followed
/// by the bytes.
pub(super) const MISSING_CAMEO_DEFAULT: &[u8] = b"\x0a\x00\x00\x00\x00\x00\x00\x00XXICON.SHP";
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
pub(super) const CRATE_RULES_FIELDS: (&str, &[&str]) = (
    "CrateRules",
    &[
        "free_mcv_present",
        "crate_only_on_land",
        "unit_crate_vehicle_cap",
        "heal_base_no_scatter",
        "free_mcv_credits_threshold",
    ],
);
pub(super) const HEAL_BASE_NO_SCATTER_FIELD: (&str, &[&str]) =
    ("CrateRules", &["heal_base_no_scatter"]);
/// `UnitCrateVehicleCap=`'s Phobos default, 50.
pub(super) const VEHICLE_CAP_FIFTY: &[u8] = &[50, 0, 0, 0];
/// An absent `HealBaseNoScatter`: `Option::None`, which plays as true.
pub(super) const HEAL_BASE_NO_SCATTER_ABSENT: &[u8] = &[0];
/// `FreeMCV.CreditsThreshold=`'s Phobos default, 1500.
pub(super) const CREDITS_THRESHOLD_1500: &[u8] = &[0xDC, 0x05, 0, 0];

/// An empty `AttachEffectList` as the codec writes it: one zero length.
pub(super) const EMPTY_ATTACH_EFFECT_LIST: &[u8] = &[0; 8];

/// An unstarted `CdTimer` (StartTime -1, TimeLeft 0) as the codec writes it.
/// The AutoDeath and PassengerDeletion clocks are bare timers, whose zero
/// bytes would read as a countdown started at frame 0 and already over, so an
/// older object's clocks convert unstarted, as a new object's do.
pub(super) const UNSTARTED_TIMER: &[u8] = &[0xFF, 0xFF, 0xFF, 0xFF, 0, 0, 0, 0];

pub(in crate::sim::snapshot) fn previous_layout(source: u32) -> Option<save_codec::PreviousLayout> {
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

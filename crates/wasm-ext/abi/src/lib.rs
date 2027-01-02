// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Pure ABI types, constants, wire decoders, and host traits for VERA20k Wasm
//! extension modules (RFC 0001), with zero Wasm runtime or compiler dependencies.

mod action_kinds;
pub mod client;
pub mod decide;
pub mod decoder;
mod event_kinds;
pub mod sections;
pub mod triggers;

pub use action_kinds::{
    ATOMIC_ACTIONS, FIRST_ATOMIC_ACTION, STOCK_ACTIONS, action_kind_id, action_kind_name,
};
pub use client::{ClientEvent, ClientEventRecord, ClientHost, NodeInit, Source};
pub use decide::DecideRecord;
pub use event_kinds::{
    DECISION_EVENT_NAMES, DELIVERED_EVENTS, FIRST_DELIVERED_EVENT, STOCK_EVENTS, event_kind_id,
};
pub use sections::{
    Delivery, MAX_NOTIFY_NAMES, MAX_VARS, VarDecl, VarScope, Visibility, notify_collision,
    notify_id,
};
pub use triggers::{EventRecord, TriggerDef};

/// The import module name for API 1.0 (`vera:sim@<major>.<minor>`).
pub const SIM_IMPORT_MODULE: &str = "vera:sim@1.0";

/// The import module name of the Copilot API. Only a module the host loads as
/// a Copilot guest (`SimModule::load_copilot`) may import from it, beside
/// [`SIM_IMPORT_MODULE`]; `rules.wasm`, map modules and ordinary bots may not.
pub const COPILOT_IMPORT_MODULE: &str = "vera:copilot@1.0";

/// The provisional imports of [`COPILOT_IMPORT_MODULE`].
pub const COPILOT_IMPORTS: &[(&str, &str)] = &[
    ("snapshot_capture", "(out: ptr, cap: i32, len_out: ptr) -> status"),
    ("copilot_intents", "(out: ptr, cap: i32, len_out: ptr) -> status"),
    ("async_submit", "(ptr: ptr, len: i32, out: ptr) -> status"),
    ("async_receipt", "(ticket: i64, ack: i32, out: ptr) -> status"),
    ("order_at", "(frame: i32, ordinal: i32, ptr, len: i32, out: ptr) -> status"),
];

/// The simulation imports this engine provides, with their core Wasm
/// signatures as text (`params -> results`).
pub const IMPORTS: &[(&str, &str)] = &[
    ("frame", "() -> i32"),
    ("random", "(lo: i32, hi: i32, out: ptr) -> status"),
    ("log", "(ptr, len)"),
    ("has_kind", "(table: i32, id: i32) -> i32"),
    ("lookup", "(kind: i32, ptr, len, out: ptr) -> status"),
    (
        "name_of",
        "(kind: i32, id: i32, out: ptr, cap: i32, len_out: ptr) -> status",
    ),
    ("get", "(ref: i64, prop: i32, out: ptr) -> status"),
    (
        "get_many",
        "(refs: ptr, n: i32, props: ptr, m: i32, out: ptr, count_out: ptr) -> status",
    ),
    ("set", "(ref: i64, prop: i32, value: i64) -> status"),
    (
        "modify",
        "(ref: i64, prop: i32, op: i32, value: i64, frames: i32, source: i64, group: i32, out: ptr) -> status",
    ),
    ("unmodify", "(modifier: i64) -> status"),
    ("var_get", "(scope: i64, var: i32, out: ptr) -> status"),
    ("var_set", "(scope: i64, var: i32, value: i64) -> status"),
    (
        "find",
        "(query: ptr, len: i32, out: ptr, cap: i32, res: ptr) -> status",
    ),
    (
        "action",
        "(kind: i32, target: i64, params: ptr, len: i32, out: ptr) -> status",
    ),
    ("trigger_create", "(def: ptr, len: i32, out: ptr) -> status"),
    ("trigger_remove", "(t: i64) -> status"),
    ("trigger_bind", "(t: i64, ref: i64) -> status"),
    ("trigger_unbind", "(t: i64, ref: i64) -> status"),
    (
        "rules_get",
        "(sec: ptr, sec_len: i32, key: ptr, key_len: i32, out: ptr, cap: i32, len_out: ptr) -> status",
    ),
    (
        "rules_set",
        "(sec: ptr, sec_len: i32, key: ptr, key_len: i32, val: ptr, val_len: i32) -> status",
    ),
    ("send_notify", "(to: i64, id: i32, ptr, len: i32) -> status"),
    ("order", "(house: i64, ptr, len: i32) -> status"),
    (
        "ini_register",
        "(kind: i32, section: i32, name: ptr, len: i32, key: i32, out: ptr) -> status",
    ),
    ("budget_left", "() -> i32"),
];

/// `IniKind` (RFC 0001 appendix 8.3, enum 23): what `ini_register`
/// registers.
pub const INI_KEY: i32 = 0;
pub const INI_REGISTRY: i32 = 1;
pub const INI_EVENT: i32 = 2;

/// `IniSection` (enum 24): the sections a registered key is read from.
pub const INI_SECTIONS: [&str; 7] = [
    "TechnoType",
    "Weapon",
    "Warhead",
    "Projectile",
    "SuperWeapon",
    "Country",
    "General",
];

/// Registrations one module may make.
pub const MAX_INI_REGISTRATIONS: usize = 4096;
/// Longest registered name in bytes.
pub const MAX_INI_NAME: usize = 63;

/// Whether `name` may be registered: 1 to [`MAX_INI_NAME`] ASCII letters,
/// digits, `.` and `_`.
pub fn ini_name_valid(name: &str) -> bool {
    (1..=MAX_INI_NAME).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
}

/// Operations charged per value `get_many` reads and per reference `find`
/// returns (RFC section 15).
pub const ENTRY_COST: u64 = 10;
/// Operations per candidate `find` examines, plus [`CLAUSE_COST`] for each
/// clause of the query.
pub const SCAN_COST: u64 = 2;
pub const CLAUSE_COST: u64 = 6;
/// What a clause on a "derived, high" property (appendix 7: a fire or range
/// check or a nearby search per candidate) adds to [`CLAUSE_COST`].
pub const HIGH_CLAUSE_COST: u64 = 60;
/// The "derived, high" properties a host evaluates.
pub const HIGH_COST_PROPERTIES: &[&str] = &[
    "Engage",
    "NearbyEnemyCount",
    "TargetInRange",
    "CanFireAtTarget",
];
/// Candidates one `find` examines at most (RFC 15.4); fewer where they
/// would cost more than half the call's budget.
pub const MAX_SCAN: u64 = 16_384;
/// Keys passed over that hold no candidate (unallocated cells) per operation.
pub const SKIPS_PER_OP: u64 = 8;

/// Name kinds (appendix 8.1) and their count; `lookup` and `name_of` take
/// kinds below [`NAME_KINDS`], anything else is invalid.
pub const NAME_TECHNO_TYPE: i32 = 0;
pub const NAME_WEAPON: i32 = 1;
pub const NAME_WARHEAD: i32 = 2;
pub const NAME_PROJECTILE: i32 = 3;
pub const NAME_ANIM: i32 = 4;
pub const NAME_VOXEL_ANIM: i32 = 5;
pub const NAME_PARTICLE_SYSTEM: i32 = 6;
pub const NAME_SUPER_WEAPON: i32 = 7;
pub const NAME_OVERLAY: i32 = 9;
pub const NAME_COUNTRY: i32 = 11;
pub const NAME_TEAM_TYPE: i32 = 12;
pub const NAME_VARIABLE: i32 = 15;
/// Engine-held strings: parameter texts and the INI start records' names
/// and values (RFC 0001 section 6h).
pub const NAME_STRING: i32 = 18;
pub const NAME_PROPERTY: i32 = 19;
/// Answered by the sandbox from [`STOCK_ACTIONS`] and [`ATOMIC_ACTIONS`].
pub const NAME_ACTION_KIND: i32 = 21;
/// Notifications (`vera.notify`, RFC 0001 section 10): the sandbox answers
/// `lookup` and `name_of` from the calling module's own section.
pub const NAME_NOTIFY: i32 = 16;
/// Hotkeys a client module registered (`RegisterHotkey`, appendix 5.4):
/// only `client_lookup` answers it.
pub const NAME_HOTKEY: i32 = 22;
/// Registered module events (RFC 0001 section 6h).
pub const NAME_MODULE_EVENT: i32 = 24;
pub const NAME_KINDS: i32 = 25;

/// `has_kind` tables (appendix 8.3 `Table`).
pub const TABLE_ACTION: i32 = 1;
pub const TABLE_PROPERTY: i32 = 2;
pub const TABLE_NAME_KIND: i32 = 3;
pub const TABLE_SCOPE: i32 = 4;

/// Search scopes (appendix 8.2) and their count.
pub const SCOPE_OBJECTS: i32 = 0;
pub const SCOPE_HOUSES: i32 = 1;
pub const SCOPE_CELLS: i32 = 2;
pub const SCOPE_TYPES: i32 = 3;
pub const SCOPE_MODIFIERS: i32 = 7;
pub const SCOPE_SUPER_WEAPONS: i32 = 8;
pub const SCOPE_PROJECTILES: i32 = 9;
pub const SCOPES: i32 = 10;

/// Every property name of appendix section 7, deduplicated (properties with
/// the same name share an ID), in order of first appearance; the ID is the
/// index. Provisional numbering until open question 5 fixes the tables.
/// `Passable.<SpeedType>` (7.6) comes last, one per `SpeedType=` value in
/// the order the INI reader numbers them; the global numeric INI keys (7.7,
/// 7.8) expand from rules data and are not listed yet.
#[rustfmt::skip]
pub const PROPERTIES: &[&str] = &[
    // 7.1 Objects
    "Type", "Owner", "Category", "Health", "Strength", "HealthPercent", "X", "Y", "Z", "Cell",
    "Layer", "LandType", "Mission", "Target", "Rank", "Experience", "Ammo", "Storage",
    "Transport", "PassengerCount", "TransportSpaceLeft", "Team", "Tag", "DisguiseType",
    "DisguiseOwner", "Cloaked", "Moving", "Facing", "TurretFacing", "Armor", "Online",
    "Selected", "Relation", "NearbyEnemyCount", "TargetInRange", "CanFireAtTarget",
    "DoorOpen", "Animating",
    // 7.2 Modifiable properties
    "ArmorMultiplier", "FirepowerMultiplier", "SpeedMultiplier", "ROFMultiplier",
    "WeaponRangeMultiplier", "WeaponRangeExtra", "TargetPriorityMultiplier", "CritMultiplier",
    "CritExtraChance", "DamageReceivedExtra", "ReflectDamagePercent", "RevengeWeapon",
    "PrimaryWeapon", "SecondaryWeapon", "Unkillable", "Cloakable", "ForceDecloak",
    "DisableWeapons", "DisableTargeting", "Selectable", "IgnoreOrders", "Targetable",
    "PenetratesForceShield", "ImmunityFlags", "TintColor", "TintIntensity", "LaserTrailType",
    "PowerOutage",
    // 7.3 Modifiers
    "Property", "Op", "Value", "Remaining", "Source", "Group", "Origin",
    // 7.4 Projectiles
    "VX", "VY", "VZ", "Data0", "Data1",
    // 7.5 Houses
    "Name", "Country", "Side", "Index", "Money", "PowerOutput", "PowerDrain", "LowPower",
    "TechLevel", "IsDefeated", "IsHuman", "IsCivilian", "Kills", "Losses", "AiTriggersActive",
    // 7.6 Cells
    "Height", "Overlay", "Ore", "Revealed", "Placeable", "CellTag", "Waypoint",
    // 7.7 Types and rules
    "Buildable", "Enabled", "Damage", "ROF", "Burst", "MinimumRange", "Range", "CellSpread",
    "PercentAtMax", "Wall", "Wood", "Sparky", "Fire", "Conventional", "Rocker", "InfDeath",
    "Cost", "Speed", "ROT", "Points", "Soylent", "Crushable", "Selfhealing", "Explodes",
    "Power", "Inaccurate", "Arcing", "Shadow", "Sight", "InitialAmmo", "Passengers",
    "SizeLimit",
    // 7.8 Global references
    "Frame", "Difficulty", "GameMode", "PlayerCount", "MissionTimer", "MissionTimerRunning",
    "AmbientLight", "IonStormActive", "GameSpeed",
    // 7.9 Triggers, tags, teams and superweapons
    "House", "Repeat", "MapId", "Script", "Cursor", "Succeeded", "MemberCount", "Ready",
    "ChargePercent", "RechargeTime",
    // 7.10 Client nodes and client globals
    "Label", "Art", "Width", "Hold", "Gap", "Visible", "Dismissable", "Clickable",
    "Hoverable", "Items", "ItemProgress", "ItemTooltips", "Fill", "Anchor", "Palette", "Tint",
    "Anim", "HideAnchor", "Number", "Viewer", "IsSpectator", "CaptureMapClick",
    // 7.6 Cells: Passable.<SpeedType>
    "Passable.Foot", "Passable.Track", "Passable.Wheel", "Passable.Hover", "Passable.Winged",
    "Passable.Float", "Passable.Amphibious", "Passable.FloatBeach",
    // RFC 0001 6i (0.0.21): driving a house. 7.1 objects
    "Destination", "WeaponReady", "Deployed", "UnderConstruction", "Parasite", "ControlGroup",
    // (`Visible` shares the client node property's ID)
    "Engage",
    // 7.5 houses
    "ControlDomains",
    "Factory.Building.Type", "Factory.Building.Progress", "Factory.Building.Ready",
    "Factory.Building.Queued",
    "Factory.Defense.Type", "Factory.Defense.Progress", "Factory.Defense.Ready",
    "Factory.Defense.Queued",
    "Factory.Infantry.Type", "Factory.Infantry.Progress", "Factory.Infantry.Ready",
    "Factory.Infantry.Queued",
    "Factory.Vehicle.Type", "Factory.Vehicle.Progress", "Factory.Vehicle.Ready",
    "Factory.Vehicle.Queued",
    "Factory.Naval.Type", "Factory.Naval.Progress", "Factory.Naval.Ready",
    "Factory.Naval.Queued",
    "Factory.Aircraft.Type", "Factory.Aircraft.Progress", "Factory.Aircraft.Ready",
    "Factory.Aircraft.Queued",
    // 7.6 cells: Zone.<MovementZone> in MovementZone order, then Obstructed
    "Zone.Normal", "Zone.Crusher", "Zone.Destroyer", "Zone.AmphibiousDestroyer",
    "Zone.AmphibiousCrusher", "Zone.Amphibious", "Zone.Subterrannean", "Zone.Infantry",
    "Zone.InfantryDestroyer", "Zone.Fly", "Zone.Water", "Zone.WaterBeach", "Zone.CrusherAll",
    "Obstructed",
    // 7.8 global
    "AutomationAllowed",
    // RFC 0001 0.0.23: 7.2 modifiable properties
    "ROTMultiplier",
    // 7.10 client nodes (0.0.25)
    "Backdrop",
    // 7.1 objects (0.2.0): one object's drawn type
    "ImageOverride",
    // 0.3.0: house production control (7.2 modifiable, 7.5 houses) and the
    // viewpoint's queued copies of a TechnoType (7.7)
    "BuildTimeMultiplier",
    "IgnorePrerequisites",
    "InstantProduction",
    "ProductionQueued",
    // 0.4.0: 7.10 client nodes, an image's or a button's picture file's
    // animation
    "ArtFrame",
    "ArtFrames",
    "ArtSpeed",
    "ArtLoop",
    // 0.4.3: 7.1 objects, whether the object stands on the map
    "OnMap",
    // 0.5.0: 7.8 global, the house a bot module plays (RFC 0001 6j)
    "SeatHouse",
    // 0.6.0: 7.1 objects and 7.6 cells, bridges: whether the object stands
    // on a high bridge's deck, and the cell's standing bridge deck
    "OnBridge",
    "BridgeDeck",
    // 0.6.10: 7.5 houses, the bot module playing the house (RFC 0001 6j):
    // its state, seat, file, code digest and latest `on_frame` operations
    "BotStatus",
    "BotSeat",
    "BotFile",
    "BotDigest",
    "BotFrameOps",
    // 0.6.14: 7.2 modifiable properties, a unit's turret
    "TurretIdleFacing",
    "TurretTurnLimit",
    // Client node input and image sizing.
    "Draggable",
    "ArtFit",
    // Provisional standard player observation (append only).
    "BuildCost",
    "VisibleBombAttachment",
    // The carrier a query's viewpoint object may enter; exact factories of a
    // house or building, which `Factory.<Kind>.Type/Progress/Ready/Queued`
    // also read of a building; `NativeFactory` is a building's own native one.
    "CanEnter", "IsPrimaryFactory", "PerFactoryQueues", "UsesPerFactoryQueues",
    "Factory.Building.Exists", "Factory.Building.Generation", "Factory.Building.BalanceOwed",
    "Factory.Building.Suspended", "Factory.Building.OnHold", "Factory.Building.Waiting",
    "Factory.Defense.Exists", "Factory.Defense.Generation", "Factory.Defense.BalanceOwed",
    "Factory.Defense.Suspended", "Factory.Defense.OnHold", "Factory.Defense.Waiting",
    "Factory.Infantry.Exists", "Factory.Infantry.Generation", "Factory.Infantry.BalanceOwed",
    "Factory.Infantry.Suspended", "Factory.Infantry.OnHold", "Factory.Infantry.Waiting",
    "Factory.Vehicle.Exists", "Factory.Vehicle.Generation", "Factory.Vehicle.BalanceOwed",
    "Factory.Vehicle.Suspended", "Factory.Vehicle.OnHold", "Factory.Vehicle.Waiting",
    "Factory.Naval.Exists", "Factory.Naval.Generation", "Factory.Naval.BalanceOwed",
    "Factory.Naval.Suspended", "Factory.Naval.OnHold", "Factory.Naval.Waiting",
    "Factory.Aircraft.Exists", "Factory.Aircraft.Generation", "Factory.Aircraft.BalanceOwed",
    "Factory.Aircraft.Suspended", "Factory.Aircraft.OnHold", "Factory.Aircraft.Waiting",
    "NativeFactory.Exists", "NativeFactory.Generation", "NativeFactory.BalanceOwed",
    "NativeFactory.Suspended", "NativeFactory.OnHold", "NativeFactory.Type",
    "NativeFactory.Progress", "NativeFactory.Ready", "NativeFactory.Queued",
    "Factory.Building.ProductEntity",
    "Factory.Defense.ProductEntity",
    "Factory.Infantry.ProductEntity",
    "Factory.Vehicle.ProductEntity",
    "Factory.Naval.ProductEntity",
    "Factory.Aircraft.ProductEntity",
    "NativeFactory.ProductEntity",
    // StandardPlayer current-sight resource amount (stage + 1, not credits).
    "OreStock",
    // StandardPlayer native economic statistics and shared factory estimates.
    "PowerBlackout",
    "SpentCredits",
    "BuildDuration",
    "ExtraFactoryDuration",
    "Factory.Infantry.RunningProduct",
    "Factory.Vehicle.RunningProduct",
    "ServiceLinkClear",
    // StandardPlayer own-object / public-projectile observations (append only).
    "ActiveWeapon",
    "OccupiedReach",
    "Controller",
    "ControlledByOwn",
    "ControlImmune",
    "FactoryHandoff",
    "RepairBay",
    "Repairing",
    "Warping",
    "InvulnerabilityLeft",
    "ImpactCell",
    "Homing",
    // StandardPlayer own building native repair switch (BuildingClass+0x6E8).
    "BuildingRepairing",
    // StandardPlayer own-object exact native refund quote (TechnoClass::GetRefund).
    "GrinderRefund",
    // StandardPlayer own-building native repair quote cost (`own_repair_quote`).
    "RepairQuoteCost",
    // Reserved provisional 333/334: the local player's selection and control
    // groups differ between the machines of a network game, so no simulation
    // seat can read them. Reads return Unsupported.
    "OwnSelected",
    "OwnControlGroup",
    // StandardPlayer own-actor authority fact (AUTH-01/04): same-house
    // TeamClass script membership (own-only).
    "TeamScriptMember",
    // StandardPlayer W02 economy / map geometry / repack facts (append only).
    "Earned",
    "InPlayfield",
    "HasGroundGrid",
    "MapWidth",
    "MapHeight",
    "CanRepackYard",
    // StandardPlayer KNOW-09 rule version facts (append only).
    "RulesDigest",
    "RulesComplete",
    // StandardPlayer W02/W13 ground extent facts (append only).
    "PlayfieldWidth",
    "PlayfieldHeight",
    // StandardPlayer W13 own aircraft sortie dock (append only).
    "AirSortieDock",
    // StandardPlayer W11/W12 own parasite and tank-bunker facts (append only).
    "HasParasite",
    "TankBunker",
    // StandardPlayer public stock superweapon warning cell projection (append only).
    // StrikeKind is a bitmask: 1=Nuclear, 2=Lightning, 4=Dominator; StrikeRadius
    // is the maximum radius in cells among strikes at the currently visible cell.
    "StrikeKind",
    "StrikeRadius",
    // StandardPlayer own-building static sell admission (append only).
    "OwnSellable",
    // StandardPlayer own-only broad authored weapon reach (append only).
    "ObservedWeaponRange",
    "ObservedMindControlRange",
    // StandardPlayer stock strike centre-hit damage estimates on a visible
    // building (append only). -1 = no public warning of that kind at the
    // building's cell; >=0 = stock receiver centre-hit HP delta.
    "StrikeNuclearDamage",
    "StrikeLightningDamage",
    "StrikeDominatorDamage",
    // Reserved provisional 357: historical strategy-filtered sale forecast.
    // New StandardPlayer own reads return Unsupported; use 349..356 facts.
    "StrikeSaleForecast",
    // StandardPlayer visible hostile spyable building projection (append only).
    // 1 = currently visible live enemy Spyable= building of a non-passive,
    // non-allied house; 0 otherwise; foreign/unseen/disguised refused.
    "Spyable",
    // StandardPlayer visible liberation target projection (append only).
    // On a currently visible hostile mind-controlled victim whose original
    // owner is this seat and whose controller is also currently visible
    // hostile, returns the controller serial; 0 otherwise.
    "LiberationTarget",
    // StandardPlayer own-actor repair-bay availability existential projection
    // (append only). 1 when an own live UnitRepair bay is free or already
    // assigned to this own actor; 0 otherwise.
    "RepairBayAvailable",
    // StandardPlayer own building undeploy origin cell reference (append only).
    // 0 when the own type has no UndeploysInto=; otherwise cell_ref(origin).
    "UndeployOrigin",
    // StandardPlayer visible live crate overlay/slot on a currently sighted
    // cell (append only). 1 = crate overlay (or crate slot without overlay
    // grid), 0 = no crate; fogged/unseen cells HIDDEN.
    "VisibleCrate",
    // StandardPlayer own-actor repair-bay visit availability existential
    // projection (append only). 1 when an own grounded Unit can visit some
    // own available UnitRepair bay (native can_visit_own_repair_bay predicate
    // over own bays, CanLoad Roger included); 0 otherwise.
    "RepairBayVisitAvailable",
    // StandardPlayer own-actor bunker-entry availability existential projection
    // (append only). 1 when an own actor can enter some own free bunker
    // (native can_enter_own_bunker predicate over own sites, CanLoad Roger).
    "BunkerEntryAvailable",
    // StandardPlayer own-infantry garrison availability existential projection
    // (append only). 1 when this own infantry can garrison some own building
    // (native building_can_be_occupied_by over own buildings).
    "OwnGarrisonAvailable",
    // StandardPlayer visible bridge-repair hut needing repair (append only).
    // 1 = own/currently visible, non-disguised BridgeRepairHut= building whose
    // native bridge_hut_can_repair is true; 0 = visible non-hut or no repair
    // needed; fogged/unseen HIDDEN/Gone.
    "VisibleBridgeNeedsRepair",
    // Reserved provisional 367: historical strategy-filtered engineering site.
    // New StandardPlayer reads return Unsupported; ID/name are not reused.
    "EngineeringSite",
    // StandardPlayer own-factory queued entries' current Cost_Of total (append
    // only). Excludes the active held product (use BalanceOwed for that);
    // each queued entry is valued at the seat owner's current Cost_Of,
    // clamped nonnegative and summed with saturation at i32::MAX. Hidden/
    // foreign factory state is never read. Old hosts Unsupported.
    "Factory.Building.QueuedCost",
    "Factory.Defense.QueuedCost",
    "Factory.Infantry.QueuedCost",
    "Factory.Vehicle.QueuedCost",
    "Factory.Naval.QueuedCost",
    "Factory.Aircraft.QueuedCost",
    // StandardPlayer own-object mind-control facts (append only).
    // ControlledByForeign: 1 when this own object has a live controller
    // owned by another house; 0 otherwise. Own objects only.
    "ControlledByForeign",
    // OwnLiberationController: for this own object with a live foreign
    // controller, the controller serial only when that controller is currently
    // a visible non-disguised hostile object; 0 otherwise (never a hidden
    // controller). Own objects only; visible victim originals use
    // LiberationTarget (359).
    "OwnLiberationController",
    // VisibleEnemyInvulnerable: 1 when this currently visible non-disguised
    // hostile foreign object is invulnerable this frame; 0 for own/non-hostile/
    // visible non-invulnerable; hidden/unseen Gone, disguised HIDDEN. No timer
    // or internal mechanism is exposed.
    "VisibleEnemyInvulnerable",
    // GrinderEnterAvailable: own actor existential projection of native
    // can_enter_grinder: 1 when this own live order-admitted actor has some own
    // grinding building whose actual module entry click action is Grind;
    // 0 otherwise. Own only; no grinder identity; the Enter receiver decides.
    "GrinderEnterAvailable",
    // StandardPlayer Pair/Spatial Query (DR-12H-04/07; append only, subject =
    // queried cell/object, viewpoint object = own actor):
    // CanReachBy (Cell): 1 = own viewpoint actor's MovementZone can reach this
    // map cell through the static map ZoneGrid (terrain/path/bridge topology,
    // no entity occupancy or dynamic path search), 0 = unreachable; Unsupported
    // when no zone grid/zone map or no own viewpoint actor (Unknown); never a
    // hidden-unit/obstacle side channel.
    "CanReachBy",
    // PairCanTakeBuilding (Object target building, viewpoint own actor): 1 when
    // native can_take_building rules admit this own actor against the target
    // (engineer Capture/Damage/Repair(true), bridge-repair hut needing repair,
    // spy infiltrator, own-building garrison); 0 otherwise. Visible foreign
    // targets are computed without hidden occupants/upgrades; foreign actor
    // viewpoint HIDDEN; no viewpoint Unsupported.
    "PairCanTakeBuilding",
    // CanGarrisonBy (Object own building target, viewpoint own infantry actor):
    // 1 when native building_can_be_occupied_by admits this own actor; 0
    // otherwise. Own building only (foreign target HIDDEN); no hidden occupant,
    // upgrade or inventory read; foreign/unseen actor HIDDEN/Gone; no viewpoint
    // Unsupported.
    "CanGarrisonBy",
    // StandardPlayer Pair/Spatial Query (append only):
    // ShoreReachBy (Cell): subject = target front cell, viewpoint = own afloat
    // water actor. 1 when at least one native long shore water-post offset
    // (1,2,4,6,8,10,12,16,20,24 with d=r or r*2/3 diagonals) around the target
    // is an open-water cell in the same static Water ZoneGrid zone as the
    // actor; 0 otherwise; Unsupported (Unknown) when no zone grid/Water zone
    // map, actor not in valid water zone, or no own viewpoint. Static map only,
    // never entity occupancy/visible-hostile status (Guest combines visible
    // safety); hidden entities cannot alter it.
    "ShoreReachBy",
    // GrinderAcceptBy (Object own grinder building, viewpoint own actor):
    // 1 when this own live healthy Grinding= structure answers the real module
    // entry click action Select == Grind for this own actor; 0 otherwise.
    // Own target/actor only; foreign target/actor HIDDEN; unseen target Gone;
    // no viewpoint Unsupported; Enter receiver still decides.
    "GrinderAcceptBy",
    // StandardPlayer Pair/Spatial and safe public GAP_ABI observations
    // (append only):
    // CanControlNeutralBy (Object visible neutral vehicle target, viewpoint own
    // controller actor): 1 when native can_control_neutral rules admit this own
    // controller against the visible passive neutral vehicle using the public
    // current-weapon mind-control warhead and fire-error can_engage answer;
    // 0 for a valid public rejection; foreign/absent viewpoint Unsupported/
    // HIDDEN; target hidden Gone/disguised HIDDEN; no hidden occupant/upgrade/
    // inventory is read.
    "CanControlNeutralBy",
    // IsCampaign (Global): 1 when the match plays a campaign mission,
    // cooperative ones included, 0 otherwise. Public session fact only.
    "IsCampaign",
    // WallAt (Cell): on a currently visible cell, 1 when the overlay stands a
    // wall (rules overlay flags wall), 0 when visible and not wall; fogged/
    // unseen cells HIDDEN (no hidden-overlay disclosure); no overlay grid
    // Unsupported.
    "WallAt",
    // WallOwnerAt (Cell): on a currently visible cell with a wall overlay, the
    // owning house reference (house_ref(index)), or 0 when no wall/owner;
    // fogged/unseen HIDDEN; no overlay grid Unsupported.
    "WallOwnerAt",
    // VisiblePassiveStructure (Object): 1 when this currently visible
    // non-disguised foreign Structure is alive/non-limbo/health>0 and its owner
    // house has MultiplayPassive=; own/non-structure/non-passive 0; unseen
    // Gone/disguised HIDDEN.
    "VisiblePassiveStructure",
    // Safe GAP_ABI observations (append only):
    // CanDisarmOwnBombBy (Object own bomb carrier target, viewpoint own actor):
    // 1 when native can_disarm_own_bomb public conditions admit (own visible
    // bomb carrier with bomb seen & detachable, own engineer infantry whose
    // non-never_use weapons all carry BombDisarm warhead, public can_engage);
    // 0 otherwise; own-only target/actor, foreign HIDDEN, unseen Gone, no
    // viewpoint Unsupported. Does not read Guest owned_by_hand/manual holds;
    // consumer must also require !owned_by_hand(actor) before commanding.
    "CanDisarmOwnBombBy",
    // OwnRearmStart (Object own-only): native own_rearm_start start frame of
    // this own live actor's rearm timer; -1 when no core/timer start; own-only,
    // foreign HIDDEN, unseen Gone. Not a fire/hit receipt.
    "OwnRearmStart",
    // Reserved provisional 390: historical prospective easy-capture filter.
    // New StandardPlayer reads return Unsupported; use raw public rules/facts.
    "EasyCaptureCandidate",
    // NavalContactVisible (Object visible hostile foreign): 1 when this
    // currently visible non-disguised hostile foreign object is a live naval
    // contact (not fully cloaked, or own-house sensor covers its cell); 0 for
    // own/non-hostile/visible non-contact; unseen Gone/disguised HIDDEN.
    "NavalContactVisible",
    // NavalContactSensedAt (Cell): on a currently visible cell, 1 when the
    // seat house has a sensor at the cell, 0 when visible without sensor;
    // fogged/unseen cells HIDDEN (never reveals sensor coverage through fog).
    "NavalContactSensedAt",
    // SpyUniformMatchesVisibleEnemyBy (Object visible hostile observer target,
    // viewpoint own actor): 1 when this visible hostile observer's owner and
    // the own actor's public disguise state satisfy spy_uniform_matches_
    // visible_enemy; 0 otherwise; foreign target/actor HIDDEN, unseen Gone, no
    // viewpoint Unsupported; no hidden spy identity is exposed.
    "SpyUniformMatchesVisibleEnemyBy",
    // Remaining safe GAP_ABI facts (append only):
    // OwnBunkerContact (Object own site target, viewpoint own actor): 1 when
    // both are own objects, actor radio slot 0 == site, and site is alive
    // (health > 0, non-limbo) with site radio slot 0 == actor; 0 otherwise.
    // Own-only target/actor; no foreign radio or hidden occupant exposure.
    "OwnBunkerContact",
    // IntelligenceContact (Object visible foreign object): 1 for a currently
    // observable non-disguised hostile live foreign object (cell visible,
    // not invisible/invisible_in_game, not fully cloaked unless sensor covers
    // it); 0 for own/non-hostile/invisible/cloaked; unseen Gone/disguised
    // HIDDEN. Never exposes a hidden or disguised real identity.
    "IntelligenceContact",
    // OwnSuperEta (SuperWeapon own reference): -1 no ETA (not granted/inactive,
    // suspended, manual control, timer not positive, or absent), 0 ready to
    // fire, >0 native remaining charge frames. Own superweapon only; foreign
    // superweapon HIDDEN; old hosts Unsupported.
    "OwnSuperEta",
    // ChronoSourceCell (SuperWeapon own reference): cell_ref of native
    // SuperClass+0x62 Chronosphere source cell (default (0,0) encoded as a
    // cell reference); Gone for an absent superweapon; foreign HIDDEN.
    "ChronoSourceCell",
    // OwnChronoEligible (SuperWeapon own reference, viewpoint own actor): 1
    // when the own actor satisfies the native non-Ares own_chrono_eligible
    // conditions (own live Unit, not organic/naval/jumpjet/balloon_hover,
    // not warping/warped-out, not invulnerable, not in contact war factory,
    // no cargo/inside transport, order-admitted); 0 otherwise; own-only,
    // foreign HIDDEN/Gone, no viewpoint Unsupported. Guest owned_by_hand must
    // be combined by the consumer; Ares form answers Unsupported (Unknown).
    "OwnChronoEligible",
    // Remaining safe GAP_ABI facts (append only):
    // OwnPrimaryFactory (Object own building): 1 when this own present
    // structure is the production registry's primary factory for its holder
    // (same existence+owner gate as native owns_object; no extra liveness); 0 else.
    // Own-only; foreign HIDDEN, unseen Gone.
    "OwnPrimaryFactory",
    // OwnPrimarySelectable (Object own building): 1 when this own live
    // structure is a valid primary-factory switch target under native
    // can_select_factory_primary (structure, not already primary, type has a
    // factory and is not InvisibleInGame); 0 else. Does not include Guest
    // owned_by_hand/peer manual-hold authority; consumer combines Guest
    // authority + OwnPrimarySameGroupBy peers before switching.
    "OwnPrimarySelectable",
    // OwnPrimarySameGroupBy (Object own primary peer subject, viewpoint own
    // candidate building): 1 when subject is an own live primary factory and
    // native same_primary_group(subject type, candidate type) is true; both
    // own only; no foreign/peer identity or Guest manual state is read.
    "OwnPrimarySameGroupBy",
    // SuperActorObservable (Object own/visible foreign object): 1 when the
    // native super_actor_observable predicate holds (alive/non-limbo/healthy;
    // own always, foreign requires cell in sight, not invisible/invisible_in_
    // game, not fully cloaked unless sensor-covered); 0 else; unseen Gone,
    // disguised HIDDEN. Safe paged projection for super_area_actors; public
    // visible fields only, never hidden entity state.
    "SuperActorObservable",
    // Remaining safe GAP_ABI facts (append only):
    // CellVisible (Cell, current seat house): 1 when the seat's own house
    // currently sees this cell in line of sight (the simulation's sight, the
    // same on every machine), 0 when explored-but-not-currently-visible or
    // unseen. Off-map NotFound; no fog Unsupported. Current live sight only,
    // never Revealed memory, another seat's fog, or hidden unit state.
    "CellVisible",
    // GroundWalkable (Cell, current seat house): ground walkability of a cell
    // in sight (else HIDDEN). In sight is what a player in the seat would see:
    // current sight with Fog of War on, explored ground with it off. Requires
    // resolved terrain, playfield membership and the current
    // canonical PathGrid::is_walkable (native Observation::is_ground_walkable).
    // 1/0 for an in-playfield cell in sight; off-map NotFound; no terrain or
    // ground grid Unsupported. Never exposes remembered/hidden terrain or
    // hidden structures; PathGrid includes static structure blocking.
    "GroundWalkable",
    // Remaining safe GAP_ABI facts (append only):
    // BunkerEntryBy (Object own bunker building subject, viewpoint own actor):
    // 1 when both own and native can_enter_own_bunker(site, actor) holds:
    // actor/site order-admitted, site type Bunker=, empty bunker occupant,
    // not building up/down, and can_load_query(site, actor) == Roger; 0 else.
    // Own-only: foreign site/actor HIDDEN, no viewpoint Unsupported, no hidden
    // occupant read. Selects one site unlike existential BunkerEntryAvailable.
    "BunkerEntryBy",
    // CurrentProducer (TechnoType subject, own seat house): own selected online
    // buildable factory entity for this product type (native current_producer
    // via Simulation::find_factory(false, true, true)), as an own object handle;
    // 0 when none; invalid TechnoType NotFound; old hosts Unsupported. Own-only:
    // never scans or exposes foreign/hidden factories.
    "CurrentProducer",
    // PendingProductionCommands (House own): 1 when this own house has queued
    // production/placement input that may change its active production
    // (native has_pending_production_commands), else 0; foreign houses HIDDEN.
    "PendingProductionCommands",
    // PendingPrimaryCommands (House own): 1 when this own house has a queued
    // TogglePrimaryFactory command (native has_pending_primary_commands), else
    // 0; foreign houses HIDDEN.
    "PendingPrimaryCommands",
    // Remaining safe GAP_ABI facts (append only):
    // SpyClassEffectMask (House own): bitmask of permanent spy class gains:
    // bit 1 veteran infantry, bit 2 veteran units, bit 3 allied tech, bit 4
    // soviet tech, bit 5 third tech (native spy_class_effect_observed classes
    // 1..=5); other bits 0. Own house only; foreign houses HIDDEN. Reads the
    // retained House spy gains, never spy death/en-route events.
    "SpyClassEffectMask",
    // EngineerTakesInOne (Object pair: building target subject, own engineer
    // actor viewpoint): 1 when native engineer_takes_in_one holds (own actor,
    // observed target, engineer_building_action == Capture); target may be own
    // or visible non-disguised; unseen Gone, disguised/foreign actor HIDDEN;
    // no viewpoint Unsupported. Conservative Unknown (Unsupported) for foreign
    // capturable targets whose native capture branch would read hidden Warping
    // (passive occupied building) or Ares unexposed initial_owner; plain non-Ares
    // non-passive public health/type capture remains 0/1.
    "EngineerTakesInOne",
    // ParasiteReachAgainst (Object pair: victim subject, attacker viewpoint):
    // 1 when native parasite_reach_against(rules,attacker,victim) > 0 for an
    // own victim and own attacker (observed live; parasite infection admission;
    // can_engage; parasite warhead armor can_fire and multiplier > 0; projectile
    // ag/aa by aircraft/jumpjet-deployed rule; ceil range > 0); 0 incompatible
    // for own objects; unseen Gone/disguised/non-visible HIDDEN; visible foreign
    // victim or attacker Unsupported (Unknown) because HasParasite/TankBunker and
    // native can_infect/fire_error target state are own-only/HIDDEN; no viewpoint
    // Unsupported. Boolean reach-compatibility only, not numeric cells.
    "ParasiteReachAgainst",
    // Remaining safe GAP_ABI facts (append only):
    // CanEngageBy (Object pair: target subject, own firer viewpoint): own
    // target uses exact native Observation::can_engage multi-slot fire-error
    // query (check_range=false); visible foreign non-disguised target uses a
    // public-safe compatibility predicate that never calls native fire_error
    // and never reads hidden infection/tank-bunker state: own firer weapon
    // slots, public target type/armor/air/ag-aa/visible/VisibleEnemyInvulnerable
    // facts. Ordinary visible foreign vehicle/building answers public-safe 0/1;
    // Unsupported (Unknown) when a publicly compatible slot is parasitic,
    // psychedelic or spawner, a short-range <384-lepton slot targets a Unit
    // (hidden infection/bunker could change native T24/T26/T50), or a foreign
    // jumpjet (hidden Deployed) is targeted. Disguised target HIDDEN, unseen
    // Gone, foreign/missing firer HIDDEN, no viewpoint Unsupported.
    "CanEngageBy",
    // C4PlantableBy (Object pair: target building subject, own C4 attacker
    // viewpoint): 1 when the Host PlantC4 admission gate holds for an own
    // live/non-deployed attacker with native holds_c4(rank,type), and an own
    // or currently visible non-disguised live, non-dying CanC4 building that
    // is not InvisibleInGame, not invulnerable and has a valid navigation
    // target coordinate; 0 else. Disguised target HIDDEN, unseen Gone,
    // foreign/missing attacker HIDDEN, no viewpoint Unsupported. Read-only;
    // no command issued, no hidden occupant/upgrade/map state read.
    "C4PlantableBy",
    // Remaining safe GAP_ABI facts (append only):
    // CanHurtBy (Object pair: target subject own or currently visible
    // non-disguised, own firer viewpoint): safe native can_hurt compatibility
    // over public rules: visible hostile invulnerable excluded; target air rule
    // (Aircraft/balloon_hover; own jumpjet uses own Deployed; **foreign jumpjet
    // target returns Unsupported/Unknown** because Deployed is own-only/HIDDEN);
    // weapon slots (gunner live
    // current_weapon else weapon_for_index); !never_use; projectile ag/aa;
    // warhead armor interaction multiplier != 0; spawner missile warhead when
    // modeled; conservative 0 for naval special targeting/unmodeled. Returns
    // 0/1 only, never target IDs or hidden state. Disguised target HIDDEN,
    // unseen Gone, foreign/missing firer HIDDEN, no viewpoint Unsupported.
    "CanHurtBy",
    // CanFireAtBy (Object pair: target subject, own firer viewpoint): own
    // target uses exact selected-weapon fire-error-with-range (same gate as
    // CanFireAtTarget, never revealing a foreign TarCom); visible foreign
    // non-disguised target uses the same public-safe compatibility predicate
    // as CanEngageBy plus a conservative public lepton range check (no native
    // fire_error / hidden infection/tank-bunker read). Ordinary visible foreign
    // vehicle/building answers public-safe 0/1; Unsupported (Unknown) for the
    // risky parasitic/psychedelic/spawner/short-range Unit (<384) or foreign
    // jumpjet cases above. Disguised target HIDDEN, unseen Gone, foreign/missing
    // firer HIDDEN, no viewpoint Unsupported; no hidden target ID returned.
    "CanFireAtBy",
    // KnownPlaceable (416, Cells query with a building TechnoType and an own-seat
    // viewpoint): placement preview over ground in sight (as GroundWalkable):
    // 1 only when every foundation cell is on-map, in sight, GroundWalkable/
    // in-playfield and clear by the native per-cell check, in own/visible-allied
    // build area; 0 when blocked, non-walkable or outside that area. Whatever
    // stands on the site blocks, so a cloaked or disguised unit answers like
    // any other. A footprint out of sight answers HIDDEN; missing terrain/path/
    // overlay/playfield authority answers Unsupported (Unknown). Never returns
    // IDs; old Hosts lack the property (Unsupported). A StandardPlayer seat's
    // `Placeable` (97) answers the same; other modules keep its whole-map answer.
    "KnownPlaceable",
    // GAP_ABI safe subset 417..421 (append only; standard-only):
    // BuildingPerimeterRows (417, Cell property, own building viewpoint): 1 when
    // this currently visible in-playfield ground-walkable cell lies on the
    // native perimeter ring around the own viewpoint structure foundation
    // (dy-major/dx-minor geometry; no hidden entity read).
    "BuildingPerimeterRows",
    // ClearForDeploy (418, Cell property, building type from query type_ref):
    // conservative visible-footprint clear-to-build preview at the native deploy
    // origin derived from the queried unit cell and foundation (w>2||h>2 shifts
    // NW by one); out of sight HIDDEN, missing authority Unsupported; no
    // build-area requirement; not full deploy admission.
    "ClearForDeploy",
    // WallSiteAdmits (419, Cell property, building/wall type from query type_ref):
    // conservative visible-footprint clear-to-build preview with no build-area
    // requirement; 1/0 for a footprint in sight, else HIDDEN; missing
    // authority Unsupported.
    "WallSiteAdmits",
    // OccupiableBuildings (420, Object property, own buildings only): 1 when the
    // own live non-limbo structure has CanBeOccupied=yes and positive room
    // (MaxOccupants minus own occupants); foreign visible targets Unsupported
    // (occupant room is own-only), unseen Gone and disguised HIDDEN.
    "OccupiableBuildings",
    // PlacementAdmits (421, Cell property, building type from query type_ref):
    // conservative visible-footprint placement preview including own/visible
    // allied build-area and safe per-cell clear-to-build; out of sight
    // HIDDEN, missing authority Unsupported; not full hidden
    // world admission.
    "PlacementAdmits",
    // Incoming shot public observations (422..429, Object properties, own target
    // only; append-only standard-only): derive from visible live projectiles
    // targeting the own object, excluding hidden/fog-aim foreign shots. Primary
    // shot for single-shot fields is earliest arriving (min frames, ties lowest
    // projectile id). Empty values: Count 0, MinFrames/Damage/Homing -1, refs 0.
    "IncomingShotCount",
    "IncomingShotMinFrames",
    "IncomingShotDamage",
    "IncomingShotWarhead",
    "IncomingShotImpactCell",
    "IncomingShotSource",
    "IncomingShotProjectile",
    "IncomingShotHoming",
    // Round23 F17/F16/F19 safe host facts (append-only standard-only):
    // EligibleFactory (Cell; query.type_ref is the product TechnoType): 1 at an
    // own factory anchor cell when native eligible_factories admits it for that
    // product; visible-cell only, missing product type Unsupported.
    "EligibleFactory",
    // WallUpperDamage (Cell): visible wall overlay_data >> 4 nibble; 0 for a
    // visible non-wall/undamaged cell; fogged HIDDEN, missing overlay grid Unsupported.
    "WallUpperDamage",
    // ForeignYard (Object, own or visible non-disguised): public rules country/type
    // owner-mask predicate from native foreign_yard; no captured/provenance state.
    "ForeignYard",
    // Round24 deploy safe facts (append-only standard-only, Cell; query.type_ref is
    // the yard building type, viewpoint is the own live DeploysInto maker):
    // DeployAdmitsAt (433): queried cell is the prospective maker cell, native
    // deploy origin + visible-footprint safe clear check with only that maker
    // lifted (no build-area); DeploySiteAdmits (434): membership projection of
    // native deploy_site_admits at the maker's current cell (1 only at that cell
    // when admitted, other visible cells 0).
    "DeployAdmitsAt",
    "DeploySiteAdmits",
    // Round28 superweapon public facts (append-only standard-only):
    // SuperTargetAdmits (435, Cell; query.type_ref = SuperWeapon TypeRef): own
    // house target check + in-playfield for a currently visible cell; hidden
    // cell HIDDEN, unknown type/extension policy Unsupported, otherwise native
    // super_weapon_target_check.is_ok() 1/0.
    "SuperTargetAdmits",
    // SuperAffected (436, Object; query.type_ref = SuperWeapon TypeRef): native
    // Observation::super_affected for own or currently visible non-disguised
    // super-actor-observable objects; stock non-Ares true for observable, Ares
    // targeting/metadata/techno_affected gates; hidden/disguised Gone/HIDDEN.
    "SuperAffected",
    // SuperCaptureEligible (437, Object; query.type_ref = SuperWeapon TypeRef):
    // native Observation::super_capture_eligible using can_be_perma_mind_controlled
    // and (Ares) dominator metadata/subset gates for observable own/visible objects.
    "SuperCaptureEligible",
    // Round31 append-only semantics (438..465, StandardPlayer-only):
    // 438 Cell RadiationLevel; 439 Object RadiationExposed;
    // 440/441 Cell VisibleGasCloud / GasDensity;
    // 442/443 Object BerserkActive / BerserkRemaining;
    // 444/445 Object TemporalTargeted / TemporalWarpRemaining;
    // 446/447 Object EmpActive / EmpRemaining;
    // 448/449 Object Operational / OperationalReason;
    // 450..454 Object EffectiveArmor/Firepower/Speed/ROF/WeaponRangeMultiplier;
    // 455..457 Object AttachEffectActive / AttachEffectCount / AttachEffectRemaining;
    // 458..460 Object InvulnerabilityKind / ForceShieldActive / IronCurtainActive;
    // each is own-only (foreign visible uses VisibleEnemyInvulnerable bool);
    // 461..465 Object Prone / Webbed / WebRemaining / FearLevel / Psycho.
    "RadiationLevel", "RadiationExposed", "VisibleGasCloud", "GasDensity",
    "BerserkActive", "BerserkRemaining", "TemporalTargeted", "TemporalWarpRemaining",
    "EmpActive", "EmpRemaining", "Operational", "OperationalReason",
    "EffectiveArmorMultiplier", "EffectiveFirepowerMultiplier", "EffectiveSpeedMultiplier",
    "EffectiveROFMultiplier", "EffectiveWeaponRangeMultiplier",
    "AttachEffectActive", "AttachEffectCount", "AttachEffectRemaining",
    "InvulnerabilityKind", "ForceShieldActive", "IronCurtainActive",
    "Prone", "Webbed", "WebRemaining", "FearLevel", "Psycho",
    // Proposed append-only 466..468: immutable public rules, not AI choices.
    // EngineerTargetFlags (TechnoType): 0 building, 1 repairable, 2 considered
    // vehicle, 3 bridge hut, 4 occupiable, 5 capturable (bit positions).
    // ConditionRedBits: Global resolved native f64 bits (i64 wire).
    // EngineerCaptureLevelBits: Global stock resolved native f32 bits as u32;
    // Unsupported under Ares (actor-dependent native action instead).
    "EngineerTargetFlags", "ConditionRedBits", "EngineerCaptureLevelBits",
    // 469: ordinary native engineer repair-entry branch (not click cursor).
    "EngineerRepairsBuildingBy",
    // Provisional Fast Track candidates 470..488 (appended only; NOT stable
    // ABI, upstream review may renumber/rename): StandardPlayer own facts.
    // 470..473 own-house super-weapon target bookkeeping:
    //   SuperNukeTarget / SuperEmpTarget / SuperPreferredTarget = cell ref;
    //   SuperPreferredKind = signed i32. Foreign house HIDDEN.
    // 474/475 SuperDefenseCell / SuperDefenseFrame are reserved: they would
    //   tell a bot that a launched superweapon is aimed near its base, which
    //   no player is told. Reads return Unsupported.
    "SuperNukeTarget", "SuperEmpTarget", "SuperPreferredTarget",
    "SuperPreferredKind", "SuperDefenseCell", "SuperDefenseFrame",
    // 476..481 own SuperWeapon instance state: SuperSuspended / SuperOneTime /
    //   SuperCanLose = 0/1; SuperChargeDrainState = -1/0/1/2; SuperChargeOwner =
    //   charging building object ref or 0; SuperBuildingChargeCount = count.
    "SuperSuspended", "SuperChargeDrainState", "SuperOneTime", "SuperCanLose",
    "SuperChargeOwner", "SuperBuildingChargeCount",
    // 482..488 own-house outcome lifecycle: HouseHasWon / HouseHasLost /
    //   HouseLeftGame / HouseToDie / HouseCiviliansEvacuated = 0/1;
    //   HouseOutcome: 0 none, 1 victory, 2 defeat; HouseOutcomeTimerLeft:
    //   remaining AllowWin frames, -1 when no outcome or paused/stopped timer.
    "HouseHasWon", "HouseHasLost", "HouseOutcome", "HouseOutcomeTimerLeft",
    "HouseLeftGame", "HouseToDie", "HouseCiviliansEvacuated",
    // 489: `OccupantCount` (Object): present members in a structure's
    //   garrison (CanBeOccupied=) or a Unit/Aircraft transport. Own objects
    //   plus currently visible non-disguised passive neutral structures are
    //   readable; other foreign targets HIDDEN, unseen Gone, disguised HIDDEN.
    "OccupantCount",
    // 490: `OccupantCapacity` (Object): total member capacity in persons for
    //   the same garrison (MaxNumberOccupants=) or transport (Passengers=);
    //   the same own/visible-neutral-structure visibility gate as OccupantCount.
    "OccupantCapacity",
    // 491: Pair query `CanOccupyBy` (Object building target, viewpoint own
    //   infantry actor): 1 when an own building or a currently visible passive
    //   neutral (MultiplayPassive) building with free room admits this own
    //   order-admitted infantry through native building_can_be_occupied_by;
    //   0 for a valid refusal; hidden/disguised, non-passive foreign targets
    //   and foreign actor viewpoints HIDDEN; no hidden occupant/upgrade state.
    "CanOccupyBy",
    // 492: `PsychicWarning` (Cell): 1 when a live detected PsiWarning anim
    //   admitted by this seat's operational PsychicDetection buildings is
    //   centered on the cell (the same public alert as StrikeKind's nuclear
    //   PSIWARN path; through fog for the alert cell only); visible cell
    //   without a warning 0; unseen cell HIDDEN.
    "PsychicWarning",
    // 493: `PsychicDetected` (Object foreign live Foot — Unit/Infantry/Aircraft,
    //   house viewpoint): 1 when one of this seat's operational PsychicDetection
    //   buildings senses this non-allied Foot's current Target or destination
    //   under native techno_intent_psychically_detected; structures and
    //   own/allied 0; disguised HIDDEN; unseen Gone; exposes only the alert,
    //   not the hidden target object identity.
    "PsychicDetected",
    // 494: `PsychicIntentCell` (Object foreign live Foot — Unit/Infantry/Aircraft):
    //   cell_ref of the sensed Target/destination cell when PsychicDetected is 1,
    //   else 0; same visibility, category and house gates as PsychicDetected.
    "PsychicIntentCell",
];

/// The properties only a standard player's seat reads; for every other
/// module they do not exist.
pub fn standard_only_property(name: &str) -> bool {
    matches!(name, "BuildCost" | "VisibleBombAttachment" | "CanEnter" | "IsPrimaryFactory"
        | "PerFactoryQueues" | "UsesPerFactoryQueues" | "OreStock"
        | "PowerBlackout" | "SpentCredits" | "BuildDuration" | "ExtraFactoryDuration"
        | "ServiceLinkClear" | "Controller" | "ControlledByOwn" | "ControlImmune"
        | "FactoryHandoff" | "RepairBay" | "Repairing" | "Warping"
        | "InvulnerabilityLeft" | "ImpactCell" | "Homing" | "BuildingRepairing"
        | "GrinderRefund" | "RepairQuoteCost"
        | "TeamScriptMember" | "Earned" | "InPlayfield" | "HasGroundGrid"
        | "MapWidth" | "MapHeight" | "CanRepackYard" | "RulesDigest" | "RulesComplete"
        | "PlayfieldWidth" | "PlayfieldHeight" | "AirSortieDock" | "HasParasite"
        | "TankBunker" | "StrikeKind" | "StrikeRadius" | "OwnSellable"
        | "ObservedWeaponRange" | "ObservedMindControlRange" | "StrikeNuclearDamage"
        | "StrikeLightningDamage" | "StrikeDominatorDamage" | "StrikeSaleForecast"
        | "Spyable" | "LiberationTarget" | "RepairBayAvailable" | "UndeployOrigin"
        | "VisibleCrate" | "RepairBayVisitAvailable" | "BunkerEntryAvailable"
        | "OwnGarrisonAvailable" | "VisibleBridgeNeedsRepair" | "EngineeringSite"
        | "ControlledByForeign" | "OwnLiberationController"
        | "VisibleEnemyInvulnerable" | "GrinderEnterAvailable"
        | "CanReachBy" | "PairCanTakeBuilding" | "CanGarrisonBy"
        | "ShoreReachBy" | "GrinderAcceptBy"
        | "CanControlNeutralBy" | "IsCampaign" | "WallAt" | "WallOwnerAt"
        | "VisiblePassiveStructure" | "CanDisarmOwnBombBy" | "OwnRearmStart"
        | "EasyCaptureCandidate" | "NavalContactVisible" | "NavalContactSensedAt"
        | "SpyUniformMatchesVisibleEnemyBy" | "OwnBunkerContact"
        | "IntelligenceContact" | "OwnSuperEta" | "ChronoSourceCell"
        | "OwnChronoEligible" | "OwnPrimaryFactory" | "OwnPrimarySelectable"
        | "OwnPrimarySameGroupBy" | "SuperActorObservable"
        | "CellVisible" | "GroundWalkable" | "BunkerEntryBy"
        | "CurrentProducer" | "PendingProductionCommands" | "PendingPrimaryCommands"
        | "SpyClassEffectMask" | "EngineerTakesInOne" | "ParasiteReachAgainst"
        | "CanEngageBy" | "C4PlantableBy" | "CanHurtBy" | "CanFireAtBy"
        | "KnownPlaceable" | "BuildingPerimeterRows" | "ClearForDeploy"
        | "WallSiteAdmits" | "OccupiableBuildings" | "PlacementAdmits"
        | "IncomingShotCount" | "IncomingShotMinFrames" | "IncomingShotDamage"
        | "IncomingShotWarhead" | "IncomingShotImpactCell" | "IncomingShotSource"
        | "IncomingShotProjectile" | "IncomingShotHoming"
        | "EligibleFactory" | "WallUpperDamage" | "ForeignYard"
        | "DeployAdmitsAt" | "DeploySiteAdmits"
        | "SuperTargetAdmits" | "SuperAffected" | "SuperCaptureEligible"
        | "RadiationLevel" | "RadiationExposed" | "VisibleGasCloud" | "GasDensity"
        | "BerserkActive" | "BerserkRemaining" | "TemporalTargeted" | "TemporalWarpRemaining"
        | "EmpActive" | "EmpRemaining" | "Operational" | "OperationalReason"
        | "EffectiveArmorMultiplier" | "EffectiveFirepowerMultiplier"
        | "EffectiveSpeedMultiplier" | "EffectiveROFMultiplier"
        | "EffectiveWeaponRangeMultiplier" | "AttachEffectActive" | "AttachEffectCount"
        | "AttachEffectRemaining" | "InvulnerabilityKind" | "ForceShieldActive"
        | "IronCurtainActive" | "Prone" | "Webbed" | "WebRemaining" | "FearLevel" | "Psycho"
        | "EngineerTargetFlags" | "ConditionRedBits" | "EngineerCaptureLevelBits"
        | "EngineerRepairsBuildingBy"
        | "SuperNukeTarget" | "SuperEmpTarget" | "SuperPreferredTarget"
        | "SuperPreferredKind"
        | "SuperSuspended" | "SuperChargeDrainState" | "SuperOneTime" | "SuperCanLose"
        | "SuperChargeOwner" | "SuperBuildingChargeCount"
        | "HouseHasWon" | "HouseHasLost" | "HouseOutcome" | "HouseOutcomeTimerLeft"
        | "HouseLeftGame" | "HouseToDie" | "HouseCiviliansEvacuated"
        | "OccupantCount" | "OccupantCapacity" | "CanOccupyBy"
        | "PsychicWarning" | "PsychicDetected" | "PsychicIntentCell")
        || name.starts_with("NativeFactory.")
        || name.starts_with("Factory.") && ([".Exists", ".Generation", ".BalanceOwed",
            ".Suspended", ".OnHold", ".Waiting", ".ProductEntity", ".RunningProduct"].iter().any(|field| name.ends_with(field))
            || name.ends_with(".QueuedCost"))
}

/// `Domain` (appendix 8.3, enum 25): the bits of a house's `ControlDomains`.
pub const DOMAIN_PRODUCTION: i64 = 1 << 0;
pub const DOMAIN_FORCES: i64 = 1 << 1;
pub const DOMAIN_ABILITIES: i64 = 1 << 2;
pub const DOMAIN_SUPER_WEAPONS: i64 = 1 << 3;
pub const DOMAIN_ALL: i64 = 0b1111;

/// `RefuseReason` (appendix 8.3, enum 26): `OrderRefused`'s `value2`.
pub mod refuse_reason {
    pub const OTHER: i64 = 0;
    pub const GONE: i64 = 1;
    pub const IGNORES_ORDERS: i64 = 2;
    pub const ILLEGAL_TARGET: i64 = 3;
    pub const PREREQUISITE: i64 = 4;
    pub const CANNOT_AFFORD: i64 = 5;
    pub const QUEUE_FULL: i64 = 6;
    pub const CANNOT_PLACE: i64 = 7;
    pub const NOT_READY: i64 = 8;
    pub const VETOED: i64 = 9;
    pub const RATE_LIMITED: i64 = 10;
}

/// `CommandIssuer` (appendix 8.3, enum 28): `Commanded`'s `id`.
pub mod command_issuer {
    /// Player input (or, in the simulation, a local client module's order
    /// arriving on the player's command stream).
    pub const PLAYER: i32 = 0;
    /// A local client module's `client_send_order`, tagged locally on
    /// `SimEvent` delivery (never enters simulation state or wire format).
    pub const CLIENT_MODULE: i32 = 1;
    /// A simulation or bot module's `order` (or house-order commander).
    pub const SIM_MODULE: i32 = 2;
}

/// `EngageResult` (appendix 8.3, enum 27): the `Engage` property.
pub const ENGAGE_OK: i64 = 0;
pub const ENGAGE_ILLEGAL: i64 = 1;
pub const ENGAGE_OUT_OF_RANGE: i64 = 2;
pub const ENGAGE_NO_DAMAGE: i64 = 3;

/// `RoutineKind` (appendix 8.3, enum 29): `AttachRoutine` (1043) and `DetachRoutine` (1044) `id`.
pub mod routine_kind {
    /// Break off a hurt unit to a rally post or away from the nearest threat.
    pub const RETREAT: i32 = 0;
    /// Engage, step back while weapon reloads, then re-engage.
    pub const KITE: i32 = 1;
    /// Hold a spy/capturer clear of nearby hostiles, then capture the target building.
    pub const SPY_APPROACH: i32 = 2;
    /// Rotate an aircraft's attack target across nearby threats to split fire.
    pub const AIR_SPLIT: i32 = 3;
}

/// Factory kinds of the `Factory.<Kind>.*` properties and `TakeProduct`'s
/// value (appendix 7.5, 8.3), in that order.
pub const FACTORY_KINDS: [&str; 6] = [
    "Building", "Defense", "Infantry", "Vehicle", "Naval", "Aircraft",
];

/// Detached observation wire v1. Header: version:u32, frame:u32,
/// seat:i64, object_count:u32, reserved:u32, then five house values.
/// Each value is i64 plus i32 status (little endian, non-Ok value zero).
/// Object rows are reference:i64 then eleven values, in increasing ref order.
/// Not a world/save dump. Only listed objects and gate-approved scalars.
/// Optional detached Copilot-only observation; distinct from snapshot_v1.
/// Header: version:u32, frame:u32, generation:u64, active:u32,
/// beacon_count:u32, eligible_count:u32, reserved:u32.
/// Beacon row: id:u64, kind:u32 (1..3), priority:u32 (0..100),
/// target_kind:u32 (0=unavailable,1=entity,2=cell,3=region),
/// reserved:u32, payload:u64 (unavailable=0, cell=standard Cell ref,
/// region= x,y,width,height in four low-to-high u16 fields).
/// Tail: strictly increasing eligible owned unit references, u64 each.
/// This is local intent, not a synchronized game-state component.
pub mod copilot_intents_v1 {
    pub const VERSION:u32=1;
    pub const HEADER_BYTES:usize=32;
    pub const ROW_BYTES:usize=32;
    pub const MAX_BEACONS:usize=64;
    /// At most one eligible actor per visible object. A valid snapshot
    /// always fits in the corresponding intent message.
    pub const MAX_ACTORS: usize = super::snapshot_v1::MAX_VISIBLE_ROWS;
    pub const MAX_BYTES:usize=HEADER_BYTES+MAX_BEACONS*ROW_BYTES+MAX_ACTORS*8;
}

pub mod snapshot_v1 {
    pub const VERSION: u32 = 1;
    pub const HOUSE_FIELDS: [&str; 5] =
        ["Money", "PowerOutput", "PowerDrain", "LowPower", "IsDefeated"];
    pub const OBJECT_FIELDS: [&str; 11] = [
        "Owner", "Type", "Cell", "OnMap", "Visible", "Relation", "HealthPercent",
        "Mission", "Storage", "Kills", "VisibleBombAttachment",
    ];
    pub const VALUE_BYTES: usize = 12;
    pub const HEADER_BYTES: usize = 24 + HOUSE_FIELDS.len() * VALUE_BYTES;
    pub const ROW_BYTES: usize = 8 + OBJECT_FIELDS.len() * VALUE_BYTES;
    /// Image allocation/wire bound, not a scan/APM quota. Oversize is
    /// explicit Refused (no partial image or leaked hidden count).
    pub const MAX_VISIBLE_ROWS: usize = 32_768;
    pub const MAX_BYTES: usize = HEADER_BYTES + ROW_BYTES * MAX_VISIBLE_ROWS;
}

/// Standard synchronous ingress admission codes, written with Status::Ok.
    /// They describe submission only, never native execution.
pub mod ingress_v1 {
    pub const QUEUED: i64 = 1;
    pub const DUPLICATE: i64 = 2;
    pub const BACKPRESSURE: i64 = 3;
    pub const STALE_FRAME: i64 = 4;
    pub const SEQUENCE_GAP: i64 = 5;
    pub const CONFLICT: i64 = 6;
}

/// Experimental offline worker transport. Positive submit value is a
/// worker-local ticket (sequence + 1). A negative value is a retry/refusal,
/// never an accepted native command. Receipt codes describe transport and
/// actual native receiver outcomes, not eventual world effects.
pub mod async_v1 {
    pub const BUSY: i64 = -1;
    pub const BACKPRESSURE: i64 = -2;
    pub const STALE: i64 = -3;
    pub const REVOKED: i64 = -4;
    pub const QUEUED: i64 = 1;
    pub const SEALED: i64 = 2;
    pub const EXECUTING: i64 = 3;
    pub const APPLIED: i64 = 4;
    pub const REFUSED: i64 = 5;
    pub const CANCELLED: i64 = 6;
    pub const INDETERMINATE: i64 = 7;
}

/// A property's ID by name, ASCII case-insensitive.
pub fn property_id(name: &str) -> Option<i32> {
    PROPERTIES
        .iter()
        .position(|p| p.eq_ignore_ascii_case(name))
        .map(|i| i as i32)
}

/// A property's name; `None` outside the table.
pub fn property_name(id: i32) -> Option<&'static str> {
    usize::try_from(id)
        .ok()
        .and_then(|i| PROPERTIES.get(i).copied())
}

/// Filter clause comparison (appendix 8.3 `Op`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

impl Op {
    fn parse(op: u8) -> Result<Self, Invalid> {
        Ok(match op {
            0 => Self::Eq,
            1 => Self::Ne,
            2 => Self::Lt,
            3 => Self::Le,
            4 => Self::Gt,
            5 => Self::Ge,
            _ => return Err(Invalid(format!("unknown clause op {op}"))),
        })
    }

    /// Whether `reading op constant` holds.
    pub fn holds(self, reading: i64, constant: i64) -> bool {
        match self {
            Self::Eq => reading == constant,
            Self::Ne => reading != constant,
            Self::Lt => reading < constant,
            Self::Le => reading <= constant,
            Self::Gt => reading > constant,
            Self::Ge => reading >= constant,
        }
    }
}

/// What a query clause compares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClauseSubject {
    /// A property of the candidate.
    Property(i32),
    /// A variable: `subject` scope is the candidate's, otherwise global.
    Var { var: i32, subject: bool },
}

/// One filter clause of a query (appendix "Filter clause").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clause {
    pub subject: ClauseSubject,
    pub op: Op,
    pub value: i64,
}

/// Where a query looks (`Query.area`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Area {
    Map,
    /// Within `radius` leptons of the cell's center.
    Circle {
        cell: i64,
        radius: i32,
    },
    /// `width` by `height` cells from the top-left cell.
    Rect {
        cell: i64,
        width: i32,
        height: i32,
    },
}

/// A `find` query (appendix "Query"), checked for the shape rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// Below [`SCOPES`].
    pub scope: i32,
    pub area: Area,
    pub type_ref: i64,
    pub owner: i64,
    pub viewpoint: i64,
    /// Sort keys below this are skipped.
    pub after: i64,
    pub clauses: Vec<Clause>,
    /// Candidates to examine at most: [`MAX_SCAN`], or the fewer the caller
    /// can pay for.
    pub max_scan: u64,
}

impl Query {
    pub const HEADER: usize = 64;
    pub const CLAUSE: usize = 16;
    /// Clauses per query (open question 7).
    pub const MAX_CLAUSES: usize = 16;

    pub fn parse(bytes: &[u8]) -> Result<Self, Invalid> {
        let invalid = |why: String| Err(Invalid(format!("Query: {why}")));
        let Some(header) = bytes.get(..Self::HEADER) else {
            return invalid(format!("{} bytes, header is {}", bytes.len(), Self::HEADER));
        };
        let scope = le_i32(header, 0);
        let area = le_i32(header, 4);
        let cell = le_i64(header, 8);
        let radius = le_i32(header, 16);
        let height = le_i32(header, 20);
        let clause_count = le_i32(header, 56);
        if !(0..SCOPES).contains(&scope) {
            return invalid(format!("unknown scope {scope}"));
        }
        if le_i32(header, 60) != 0 {
            return invalid("reserved is not 0".into());
        }
        let after = le_i64(header, 48);
        if after < 0 {
            return invalid(format!("after {after} is negative"));
        }
        let count = usize::try_from(clause_count)
            .ok()
            .filter(|n| *n <= Self::MAX_CLAUSES)
            .ok_or_else(|| Invalid(format!("Query: {clause_count} clauses")))?;
        if bytes.len() != Self::HEADER + count * Self::CLAUSE {
            return invalid(format!("{} bytes for {count} clauses", bytes.len()));
        }
        let area = match area {
            0 => Area::Map,
            1 if radius >= 0 => Area::Circle { cell, radius },
            2 if radius >= 0 && height >= 0 => Area::Rect {
                cell,
                width: radius,
                height,
            },
            _ => return invalid(format!("area {area} with radius {radius}, height {height}")),
        };
        let clauses = bytes[Self::HEADER..]
            .chunks_exact(Self::CLAUSE)
            .map(Clause::parse)
            .collect::<Result<_, _>>()?;
        Ok(Self {
            scope,
            area,
            type_ref: le_i64(header, 24),
            owner: le_i64(header, 32),
            viewpoint: le_i64(header, 40),
            after,
            clauses,
            max_scan: MAX_SCAN,
        })
    }

    /// Operations for each candidate examined: [`HIGH_CLAUSE_COST`] more
    /// for each clause on a [`HIGH_COST_PROPERTIES`] property.
    pub fn scan_cost(&self) -> u64 {
        self.clauses.iter().fold(SCAN_COST, |cost, clause| {
            let high = matches!(
                clause.subject,
                ClauseSubject::Property(prop)
                    if property_name(prop).is_some_and(|name| HIGH_COST_PROPERTIES.contains(&name))
            );
            cost + CLAUSE_COST + if high { HIGH_CLAUSE_COST } else { 0 }
        })
    }
}

impl Clause {
    fn parse(bytes: &[u8]) -> Result<Self, Invalid> {
        let invalid = |why: String| Err(Invalid(format!("Clause: {why}")));
        let (subject, op, scope, reserved) = (bytes[0], bytes[1], bytes[2], bytes[3]);
        let prop = le_i32(bytes, 4);
        if reserved != 0 {
            return invalid("reserved is not 0".into());
        }
        let subject = match (subject, scope) {
            (0, 0) if property_name(prop).is_some() => ClauseSubject::Property(prop),
            (0, _) => return invalid(format!("property {prop}, scope {scope}")),
            // Queries take only Global and Subject variables.
            (3, 0 | 1) => ClauseSubject::Var {
                var: prop,
                subject: scope == 1,
            },
            (3, _) => return invalid(format!("variable scope {scope} in a query")),
            (1 | 2, _) => {
                return invalid("Other and House clauses are not valid in a query".into());
            }
            _ => return invalid(format!("unknown subject {subject}")),
        };
        Ok(Self {
            subject,
            op: Op::parse(op)?,
            value: le_i64(bytes, 8),
        })
    }
}

/// One page of `find` results.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindPage {
    /// (sort key, reference), in sort-key order, at most the page capacity.
    pub found: Vec<(i64, i64)>,
    /// Candidates examined, charged at [`Query::scan_cost`] each.
    pub scanned: u64,
    /// Keys passed over that hold no candidate, [`SKIPS_PER_OP`] an operation.
    pub skipped: u64,
    /// The first key left when a limit ended the scan.
    pub resume: Option<i64>,
}

impl FindPage {
    /// Counts candidate `key` as examined. False at the query's limit: the
    /// page then ends before it.
    pub fn examine(&mut self, key: i64, query: &Query) -> bool {
        if self.scanned >= query.max_scan {
            self.resume = Some(key);
            return false;
        }
        self.scanned += 1;
        true
    }

    /// Passes over `key`, which holds no candidate. False once one call has
    /// passed over as many as it may: the page then ends before it.
    pub fn skip(&mut self, key: i64) -> bool {
        if self.skipped >= MAX_SCAN * SKIPS_PER_OP {
            self.resume = Some(key);
            return false;
        }
        self.skipped += 1;
        true
    }
}

fn le_i32(bytes: &[u8], at: usize) -> i32 {
    let mut b = [0u8; 4];
    b.copy_from_slice(&bytes[at..at + 4]);
    i32::from_le_bytes(b)
}

fn le_i64(bytes: &[u8], at: usize) -> i64 {
    let mut b = [0u8; 8];
    b.copy_from_slice(&bytes[at..at + 8]);
    i64::from_le_bytes(b)
}

/// Largest notification `send_notify` sends (RFC 15.4); a longer one is
/// `Refused`.
pub const MAX_NOTIFY_BYTES: usize = 256;
/// Notifications one module sends per frame (RFC 15.4); past that
/// `send_notify` answers `Refused`.
pub const MAX_NOTIFIES_PER_FRAME: u32 = 256;
/// Largest client message (RFC 15.4, `client_send_message`). It always
/// fits a valid delivery area, which holds at least one 120-byte record.
pub use vera20k_values::values::MAX_MESSAGE_BYTES;
/// Messages one player sends one source per frame, and in any
/// [`MESSAGE_WINDOW`] frames (RFC 15.4).
pub const MESSAGES_PER_FRAME: usize = 2;
pub const MESSAGES_PER_WINDOW: usize = 16;
pub const MESSAGE_WINDOW: u32 = 15;

/// Bytes in one Wasm memory page.
pub const PAGE_BYTES: usize = 65_536;

/// A module's state between calls (RFC section 4): its memory and mutable
/// globals. Saves carry it beside the module bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModuleState {
    /// Memory size in pages.
    pub pages: u32,
    /// Pages that are not all zero: (page index, [`PAGE_BYTES`] bytes).
    pub nonzero_pages: Vec<(u32, Vec<u8>)>,
    /// The raw bits of each mutable global, in global index order.
    pub globals: Vec<u64>,
}

/// Operations charged for each host call, on top of the call's own work.
pub const HOST_CALL_COST: u64 = 50;

/// RFC appendix "Status".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum Status {
    Ok = 0,
    Gone = 1,
    NotFound = 2,
    Refused = 3,
    Unsupported = 4,
}

/// A host call the module made with arguments the API calls invalid. The
/// module is disabled (RFC section 3, "Error model").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invalid(pub String);

/// `ActionParams` (RFC appendix "Fixed layouts"), 72 bytes little endian.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct ActionParams {
    pub id: i32,
    pub arg: i32,
    pub arg2: i32,
    pub value: i64,
    pub value2: i64,
    pub cell: i64,
    pub house: i64,
    pub other: i64,
    /// `text` and `extra`: pointer and length into module memory. The
    /// sandbox reads `text` for `action`, and `extra` for
    /// [`triggers::ACTION_CREATE_PROJECTILE`] ([`SimHost::create_projectile`]).
    pub text: i32,
    pub text_len: i32,
    pub extra: i32,
    pub extra_len: i32,
}

impl ActionParams {
    pub const SIZE: usize = 72;

    /// Reads the fixed layout.
    pub fn parse(bytes: &[u8]) -> Result<Self, Invalid> {
        if bytes.len() != Self::SIZE {
            return Err(Invalid(format!(
                "ActionParams is {} bytes, expected {}",
                bytes.len(),
                Self::SIZE
            )));
        }
        let i32_at =
            |o: usize| i32::from_le_bytes([bytes[o], bytes[o + 1], bytes[o + 2], bytes[o + 3]]);
        let i64_at = |o: usize| {
            let mut b = [0u8; 8];
            b.copy_from_slice(&bytes[o..o + 8]);
            i64::from_le_bytes(b)
        };
        Ok(Self {
            id: i32_at(0),
            arg: i32_at(4),
            arg2: i32_at(8),
            value: i64_at(16),
            value2: i64_at(24),
            cell: i64_at(32),
            house: i64_at(40),
            other: i64_at(48),
            text: i32_at(56),
            text_len: i32_at(60),
            extra: i32_at(64),
            extra_len: i32_at(68),
        })
    }
}

/// `Order` (RFC appendix "Fixed layouts"): a 24-byte header, then `count`
/// unit handles. Input to `order` (RFC 6g).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    /// `Command` (appendix 8.3).
    pub kind: i32,
    /// Object or cell reference, 0 for none.
    pub target: i64,
    /// Type reference where the command table lists one, otherwise 0.
    pub value: i64,
    pub units: Vec<i64>,
}

impl Order {
    pub const HEADER: usize = 24;
    /// Unit entries per order (open question 7).
    pub const MAX_UNITS: usize = 1024;

    /// Reads the layout. Bytes that do not hold exactly the header and its
    /// unit entries are an invalid argument; the command table is the
    /// host's to check.
    pub fn parse(bytes: &[u8]) -> Result<Self, Invalid> {
        let invalid = |why: String| Err(Invalid(format!("Order: {why}")));
        let Some(header) = bytes.get(..Self::HEADER) else {
            return invalid(format!("{} bytes, header is {}", bytes.len(), Self::HEADER));
        };
        let count = le_i32(header, 4);
        let Some(count) = usize::try_from(count)
            .ok()
            .filter(|n| *n <= Self::MAX_UNITS)
        else {
            return invalid(format!("{count} units"));
        };
        if bytes.len() != Self::HEADER + count * 8 {
            return invalid(format!("{} bytes for {count} units", bytes.len()));
        }
        Ok(Self {
            kind: le_i32(header, 0),
            target: le_i64(header, 8),
            value: le_i64(header, 16),
            units: bytes[Self::HEADER..]
                .chunks_exact(8)
                .map(|unit| le_i64(unit, 0))
                .collect(),
        })
    }
}

/// What a simulation module may do to the game. The engine implements it over
/// its state owners; every call happens synchronously inside a module call.
pub trait SimHost {
    /// The current logic frame.
    fn frame(&mut self) -> i32;
    /// A draw in `[lo, hi]` from the module's own stream; `lo <= hi` is
    /// checked before the call.
    fn random(&mut self, lo: i32, hi: i32) -> i32;
    /// One line for the in-game log.
    fn log(&mut self, line: &str);
    /// Whether entry `id` of `table` (appendix 8.3 `Table`) is available.
    fn has_kind(&mut self, table: i32, id: i32) -> bool;
    /// A name's ID in name kind `kind` (below [`NAME_KINDS`], not
    /// [`NAME_PROPERTY`], which the sandbox answers).
    fn lookup(&mut self, kind: i32, name: &str) -> Result<(i32, Status), Invalid>;
    /// An ID's name, for the kinds [`SimHost::lookup`] takes; `id` is not −1.
    fn name_of(&mut self, kind: i32, id: i32) -> Result<(String, Status), Invalid>;
    /// A property's effective value; `prop` is a [`PROPERTIES`] ID.
    fn get(&mut self, reference: i64, prop: i32) -> Result<(i64, Status), Invalid>;
    /// A detached standard observation v1, encoded in snapshot_v1 format.
    /// The sandbox copies this only if the guest buffer fits the entire image.
    fn snapshot_capture(&mut self) -> Result<(std::sync::Arc<[u8]>, Status), Invalid> {
        Ok((std::sync::Arc::from([]), Status::Unsupported))
    }
    /// Optional Copilot intent image from the same immutable callback
    /// observation. Ordinary Bot/client/live-world hosts do not expose it.
    fn copilot_intents(&mut self) -> Result<(Vec<u8>, Status), Invalid> {
        Ok((Vec::new(), Status::Unsupported))
    }
    /// Writes a property through its owner; `prop` is a [`PROPERTIES`] ID.
    fn set(&mut self, reference: i64, prop: i32, value: i64) -> Result<Status, Invalid>;
    /// Up to `cap` (at least 1) matches of `query`, from sort key
    /// `query.after` on.
    fn find(&mut self, query: &Query, cap: usize) -> Result<(FindPage, Status), Invalid>;
    /// Adds a modifier (appendix 7.2, 7.3) and returns its handle; `op` is a
    /// `ModifierOp` (0..=2), `prop` a [`PROPERTIES`] ID, both checked before
    /// the call.
    #[allow(
        clippy::too_many_arguments,
        reason = "RFC 0001 modify host import signature"
    )]
    fn modify(
        &mut self,
        _reference: i64,
        _prop: i32,
        _op: i32,
        _value: i64,
        _frames: i32,
        _source: i64,
        _group: i32,
    ) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
    /// Removes a modifier early; `Gone` once it expired or was removed.
    fn unmodify(&mut self, _modifier: i64) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }
    fn var_get(&mut self, scope: i64, var: i32) -> Result<(i64, Status), Invalid>;
    fn var_set(&mut self, scope: i64, var: i32, value: i64) -> Result<Status, Invalid>;
    /// Runs action `kind` with `params.text` read as `text`; returns the
    /// created object or 0, and the status.
    fn action(
        &mut self,
        kind: i32,
        target: i64,
        params: &ActionParams,
        text: &str,
    ) -> Result<(i64, Status), Invalid>;
    /// Runs action [`triggers::ACTION_CREATE_PROJECTILE`] with `params.extra`
    /// read as `spec`; returns the projectile or 0, and the status.
    fn create_projectile(
        &mut self,
        _origin: i64,
        _params: &ActionParams,
        _spec: &decide::ProjectileSpec,
    ) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
    /// Creates a trigger (`trigger_create`); returns its handle or 0, and
    /// the status. A host without triggers answers `Unsupported`.
    fn trigger_create(&mut self, _def: &TriggerDef) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
    fn trigger_remove(&mut self, _trigger: i64) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }
    fn trigger_bind(&mut self, _trigger: i64, _reference: i64) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }
    fn trigger_unbind(&mut self, _trigger: i64, _reference: i64) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }
    /// The raw text of `[section] key` in the merged rules, `None` for a
    /// missing key, with the call's status.
    fn rules_get(
        &mut self,
        _section: &str,
        _key: &str,
    ) -> Result<(Option<String>, Status), Invalid> {
        Ok((None, Status::Unsupported))
    }
    /// Writes `[section] key=value` as INI text (RFC 8).
    fn rules_set(&mut self, _section: &str, _key: &str, _value: &str) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }
    /// Sends notification `id` (declared in the module's `vera.notify`,
    /// which the sandbox checks, as is the size limit) with `data` to the
    /// clients of house `to`'s players, or to the observers when `to` is 0
    /// (RFC 0001 section 10). `Refused` past the per-frame count.
    fn send_notify(&mut self, _to: i64, _id: i32, _data: &[u8]) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }
    /// Queues `order` for computer house `house` (RFC 6g).
    fn order(&mut self, _house: i64, _order: &Order) -> Result<Status, Invalid> {
        Ok(Status::Unsupported)
    }
    /// Offline worker-only mailbox. The authenticated observation frame and
    /// seat are implicit. Synchronous and non-worker hosts refuse by default.
    fn async_submit(&mut self, _order: &Order) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
    /// Query a worker-local ticket, optionally retire a terminal receipt.
    fn async_receipt(&mut self, _ticket: i64, _ack: bool) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
    /// Current-frame, zero-based queue ordinal tied to the authenticated
    /// standard seat. Non-Ok statuses retain native admission semantics.
    /// An old frame is never accepted as a fresh order.
    fn order_at(&mut self, _frame: u32, _ordinal: u32, _order: &Order) -> Result<(i64, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
    /// Registers an INI name (`ini_register`, only from `vera_init`, which
    /// the sandbox checks along with the name's form): returns the event
    /// ID for an event, else 0, and the status.
    fn ini_register(
        &mut self,
        _kind: i32,
        _section: i32,
        _name: &str,
        _key: i32,
    ) -> Result<(i32, Status), Invalid> {
        Ok((0, Status::Unsupported))
    }
}

/// Size and budget limits for one module (RFC section 15.2, open question 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Maximum linear memory in bytes.
    pub memory_bytes: usize,
}

impl Limits {
    /// Map modules: 16 MiB.
    pub const MAP: Self = Self {
        memory_bytes: 16 << 20,
    };
    /// Mod modules: 32 MiB.
    pub const MOD: Self = Self {
        memory_bytes: 32 << 20,
    };

    /// Bot modules (RFC 0001 6j): 32 MiB each.
    pub const BOT: Self = Self {
        memory_bytes: 32 << 20,
    };

    /// Player-installed co-pilot client modules (RFC 0001 6i / 10): 32 MiB.
    pub const PLAYER: Self = Self {
        memory_bytes: 32 << 20,
    };

    /// Memory a "mod AI" seat adds to the mod module (RFC 0001 15.4).
    pub const SEAT_MEMORY: usize = 8 << 20;

    /// These limits with `seats` "mod AI" seats added.
    pub const fn with_seats(self, seats: usize) -> Self {
        Self {
            memory_bytes: self.memory_bytes + seats * Self::SEAT_MEMORY,
        }
    }
}

/// Why a module could not be loaded. It never runs; the match should not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoadError {
    /// The module breaks a load rule (RFC section 3).
    Invalid(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(why) => write!(f, "invalid module: {why}"),
        }
    }
}

/// The lifecycle exports this engine calls (RFC appendix 1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Export {
    Init,
    ScenarioStart,
    Frame,
    /// `on_rules`, at the module's rules layer (RFC section 8).
    Rules,
    /// `on_events(ptr, count)`, called through `SimModule::deliver`.
    Events,
    /// `on_decide(ptr, count)`, called through `SimModule::decide`. Only the
    /// imports appendix 1.1 marks `decide` are available; a write stops
    /// the module.
    Decide,
    /// `on_message(sender: i64, ptr, len)`, called through
    /// `SimModule::deliver_message` (RFC 0001 section 10, appendix 1.2).
    Message,
}

impl Export {
    /// The exports of signature `() -> ()`, which `SimModule::call` takes.
    pub const ALL: [Self; 4] = [Self::Init, Self::ScenarioStart, Self::Frame, Self::Rules];

    pub const fn name(self) -> &'static str {
        match self {
            Self::Init => "vera_init",
            Self::ScenarioStart => "on_scenario_start",
            Self::Frame => "on_frame",
            Self::Rules => "on_rules",
            Self::Events => "on_events",
            Self::Decide => "on_decide",
            Self::Message => "on_message",
        }
    }
}

/// Why a module call stopped. Every fault disables the module on every
/// machine in the same frame, since each is a function of module bytes,
/// game state and the budget alone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fault {
    /// The call used up its operation budget.
    Budget,
    /// The module trapped (unreachable, out-of-bounds access, division by
    /// zero, stack exhaustion, ...).
    Trap(String),
    /// A host call had invalid arguments.
    Invalid(String),
    /// More event records waited than the backlog limit allows: the module
    /// cannot keep up (RFC section 5, "Budgets").
    Backlog(usize),
}

impl std::fmt::Display for Fault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Backlog(records) => {
                write!(f, "cannot keep up: {records} event records are waiting")
            }
            Self::Budget => f.write_str("exceeded its operation budget"),
            Self::Trap(why) => write!(f, "trapped: {why}"),
            Self::Invalid(why) => write!(f, "made an invalid call: {why}"),
        }
    }
}

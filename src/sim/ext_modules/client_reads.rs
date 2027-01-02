//! Client reads (`client_get`, `client_get_many`, `client_find`,
//! `client_var_get`, `client_lookup`, `client_name_of`,
//! `client_has_kind`, `client_rules_get`): only what this player's own
//! interface can show (RFC 10, "Client reads"; appendix 7 "client" column,
//! 8.2, RFC 6e).
//!
//! The values come from the simulation's own readers
//! ([`crate::sim::ext_modules::Reader`]); this module only decides what may
//! be read, and `find` asks it through [`ReadGate`]. It is the anti-maphack
//! boundary, so it errs on the side of hiding:
//!
//! | Reference | This player | Anyone else |
//! | --- | --- | --- |
//! | Own house | every `all` and `own` property | — |
//! | Other house (allies too) | — | `Name`, `Country`, `Side`, `Index`, `IsDefeated`, `IsHuman`, `IsCivilian`, `Relation`, `Difficulty`; the rest `Refused` |
//! | Own object, own superweapon | every `all`, `own`, `seen` property | — |
//! | Other object seen now | — | `Type`, `Owner`, `Category`, `Health`, `Strength`, `HealthPercent`, `X`, `Y`, `Z`, `Cell`, `OnMap`, `OnBridge`, `UnderConstruction`, `DoorOpen`, `Animating`, tint, laser trail and `ImageOverride`; the rest `Refused` |
//! | Other object not seen now | — | `Gone` (and `find` skips it) |
//! | Other house's superweapon | — | `Refused` |
//! | Cell | `LandType`, `Height`, `Waypoint`, `Cell`, `Zone.*` always; `Overlay`, `Ore`, `Obstructed`, `BridgeDeck`, `Passable.*` in current sight; `Revealed`, `Placeable` for the own house | as for this player |
//! | Type, global rules | everything (viewpoint: the own house) | |
//!
//! `sim` properties (`Team`, `Tag`, `ControlDomains`, `AiTriggersActive`,
//! the `Bot*` house properties, `CellTag`, projectile `Data0`/`Data1`; the
//! presentation copy holds no module slots or claims) and the sim-only objects (modifiers,
//! triggers, tags, teams) answer an empty value and `Refused`, and so do the
//! sim-only `find` scopes. `Selected` and `ControlGroup` are the client's
//! own ([`LocalFacts`]), for any object this player sees.
//!
//! What this player sees is what its screen shows, read from the same owner
//! the renderer, the pickers and the simulation's `Visible` use:
//! `Simulation::object_seen_by` (fog and shroud through
//! `FogState::shows_objects_to`, current sight under FogOfWar; cloaking,
//! sensors and `Invisible=` through the screen GetVisualState). Own objects
//! always exist for their player, in a transport too. A disguised enemy
//! (Infantry or Unit that `GameEntity::is_disguised_to` this player, as the
//! screen and the tooltip ask) reads as its disguise: `Type` and `Category`
//! of the worn type, `Owner` the worn house (`GameEntity::disguise_house`),
//! `Strength` the worn type's and `Health` the real `HealthPercent` of that;
//! one worn as terrain (no worn TechnoType or no worn house) is no object
//! at all, and a disguise whose worn house index is not registered is
//! likewise unseen rather than falling back to the real owner. A spectator
//! has no house: with `Viewer::sees_whole_map` every
//! object and cell is in sight, as itself, else none is.
//!
//! Variables follow their declared visibility (RFC 6e): `Public` for
//! everyone; `Private` for the holder house's player (an object's: its
//! owner's); `Allies` also for players mutually allied with that house;
//! `InSight` also for anyone who sees the object now. A global variable
//! that is not `Public`, and every Red Alert 2 variable, is `Refused`.
//!
//! Residuals:
//! - The runtime the app lends a client is `SimHost::runtime`, which while
//!   the simulation ticks elsewhere is the presentation copy: it has no
//!   objects, so every object reads `Gone` there (see the report on the
//!   glue's side).
//! - A `find` page's resume key (`next`) after a scan limit may be the
//!   serial of an object this player cannot see; it tells nothing of its
//!   kind, owner or place.
//! - A spectator in a room that shows a house's details is not modelled:
//!   spectators read no house's `own` properties.

use std::collections::HashSet;

use vera20k_wasm_ext::client::{client_action, client_event, node_kind};
use vera20k_wasm_ext::{
    Clause, ClauseSubject, FindPage, Invalid, NAME_ACTION_KIND, NAME_KINDS, NAME_PROPERTY,
    NAME_TECHNO_TYPE, NAME_VARIABLE, Op, Query, SCOPE_MODIFIERS, SCOPE_OBJECTS, SCOPE_PROJECTILES,
    Status, TABLE_NAME_KIND, TABLE_PROPERTY, Visibility, action_kind_id, action_kind_name,
    property_id, property_name,
};

use super::vars::FIRST_DECLARED_VAR;
use super::{
    ModuleSource, ReadGate, Reader, Ref, View, decode_ref, house_ref, lookup_name, name_of_id,
    techno_type, type_ref,
};
use crate::map::entities::EntityCategory;
use crate::map::ext_module_pack::{RULES_PACK, UI_PACK};
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::sim::game_entity::{GameEntity, GameEntityRuntime};
use crate::sim::intern::InternedId;
use crate::sim::projectile::Projectile;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::Simulation;
use vera20k_wasm_ext::Source;

/// Whose view a client module reads with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewer {
    /// This player's house handle (reference kind 0); 0 for a spectator.
    pub house: i64,
    pub spectator: bool,
    /// A spectator in a room that shows the whole map.
    pub sees_whole_map: bool,
}

use crate::sim::entity_store::{EntityStore, HotStatus};
use crate::sim::world::object_seen_by;
/// Name kinds the glue routes elsewhere (appendix 8.1): `Notify` to the
/// simulation's declared notify table, `Hotkey` to the module's own.
use vera20k_wasm_ext::{NAME_HOTKEY, NAME_NOTIFY};
/// `find` scopes that are the simulation's only (appendix 8.2): `Teams`,
/// `Triggers`, `Tags`, `Modifiers` and `Projectiles`.
pub(super) const SIM_SCOPES: [i32; 5] = [4, 5, 6, SCOPE_MODIFIERS, SCOPE_PROJECTILES];
/// `has_kind` tables the client adds (appendix 8.3 `Table`).
const TABLE_NODE_KIND: i32 = 5;
const TABLE_CLIENT_EVENT: i32 = 6;
const TABLE_CLIENT_ACTION: i32 = 7;

/// Object properties another house's seen object answers (appendix 7.1, 7.2
/// "seen"); every other object property is the owner's (`own`) unless
/// listed in [`SIM_OBJECT`].
pub(super) const SEEN_OBJECT: &[&str] = &[
    "Type",
    "Owner",
    "Category",
    "Health",
    "Strength",
    "HealthPercent",
    "X",
    "Y",
    "Z",
    "Cell",
    "OnMap",
    "OnBridge",
    "UnderConstruction",
    "DoorOpen",
    "Animating",
    "TintColor",
    "TintIntensity",
    "LaserTrailType",
    "ImageOverride",
    // ActiveWeapon and OccupiedReach are own-only. In particular, the
    // actual weapon selection must not bypass a foreign object's disguise.
];
pub(super) const SIM_OBJECT: &[&str] = &["Team", "Tag"];
/// Projectile properties (appendix 7.4): `seen` and `sim`; the rest `own`.
pub(super) const SEEN_PROJECTILE: &[&str] = &["Type", "Category", "X", "Y", "Z", "Cell"];
pub(super) const SIM_PROJECTILE: &[&str] = &["Data0", "Data1"];
/// House properties (appendix 7.5): public and `sim`; the rest `own`.
pub(super) const PUBLIC_HOUSE: &[&str] = &[
    "Name",
    "Country",
    "Side",
    "Index",
    "IsDefeated",
    "IsHuman",
    "IsCivilian",
    "Relation",
    "Difficulty",
];
pub(super) const SIM_HOUSE: &[&str] = &[
    "AiTriggersActive",
    "ControlDomains",
    "BotStatus",
    "BotSeat",
    "BotFile",
    "BotDigest",
    "BotFrameOps",
];
/// Cell properties (appendix 7.6): public (with every `Zone.*`), the own
/// house's viewpoint ones and `sim`; the rest need the cell in sight.
pub(super) const PUBLIC_CELL: &[&str] = &["LandType", "Height", "Waypoint", "Cell"];
pub(super) const OWN_CELL: &[&str] = &["Revealed", "Placeable"];
pub(super) const SIM_CELL: &[&str] = &["CellTag"];
/// Properties only the client has: object ones answered here from
/// [`LocalFacts`], node and client-global ones (appendix 7.10, v1) by the
/// tree and local state.
const CLIENT_PROPERTIES: &[&str] = &[
    "Selected",
    "ControlGroup",
    "Name",
    "Label",
    "Art",
    "ArtFrame",
    "ArtFrames",
    "ArtSpeed",
    "ArtLoop",
    "ArtFit",
    "X",
    "Y",
    "Width",
    "Height",
    "Hold",
    "Gap",
    "Visible",
    "Enabled",
    "Dismissable",
    "Clickable",
    "Hoverable",
    "Draggable",
    "Items",
    "ItemTooltips",
    "Fill",
    "Backdrop",
    "Tint",
    "Cell",
    "Viewer",
    "IsSpectator",
    "CaptureMapClick",
];

/// Map-scenario, script, and embedded-pack sections in merged scenario INI
/// that `client_rules_get` refuses unconditionally (anti-maphack / sim-only
/// boundary).
const CLIENT_HIDDEN_RULES_SECTIONS: &[&str] = &[
    // Placed map entities and packed geometry/overlay layers.
    "Units",
    "Infantry",
    "Structures",
    "Aircraft",
    "Terrain",
    "Smudge",
    "VeraDerelicts",
    "IsoMapPack5",
    "OverlayPack",
    "OverlayDataPack",
    "Preview",
    "PreviewPack",
    "Tubes",
    // Sim-only triggers, scripts, teams, AI triggers, locals, houses, waypoints.
    "Triggers",
    "Events",
    "Actions",
    "Tags",
    "CellTags",
    "TeamTypes",
    "TaskForces",
    "ScriptTypes",
    "AITriggerTypes",
    "AITriggerTypesEnable",
    "VariableNames",
    "Houses",
    "Waypoints",
    // Embedded map packs and integrity metadata.
    "Digest",
    RULES_PACK,
    UI_PACK,
];

/// Scenario-house keys refused when a section is listed in both `[Houses]`
/// and `[Countries]` (so Country rules stay readable without leaking map
/// house starting state, team ratios, or AI base plans). All-digit base-node
/// keys (`000`, `001`, ...) are refused alongside these.
const CLIENT_HIDDEN_HOUSE_KEYS: &[&str] = &[
    "IQ",
    "Edge",
    "Allies",
    "Country",
    "Credits",
    "PlayerControl",
    "TechLevel",
    "PercentBuilt",
    "NodeCount",
    "RatioTeamAircraft",
    "RatioTeamInfantry",
    "RatioTeamUnits",
    "RatioAITriggerTeam",
    "Degrades",
];

/// Precomputed O(1) lookup sets for `client_rules_get`'s dynamic hidden
/// sections (team/taskforce/script bodies and scenario houses), built once
/// per match when client modules are installed.
#[derive(Default)]
pub struct ClientRulesGate {
    /// Lowercased section names listed in `[TeamTypes]`, `[TaskForces]`,
    /// `[ScriptTypes]`, or `[Houses]` (when not also in `[Countries]`).
    hidden_dynamic_sections: HashSet<String>,
    /// Lowercased section names listed in both `[Houses]` and `[Countries]`,
    /// where Country rules remain readable while scenario-house keys are refused.
    shared_house_sections: HashSet<String>,
}

impl ClientRulesGate {
    /// Builds the per-match dynamic section sets from the merged scenario INI.
    pub fn from_ini(ini: &IniFile) -> Self {
        let mut hidden_dynamic_sections = HashSet::new();
        let mut shared_house_sections = HashSet::new();
        if let Some(section) = ini.section("TeamTypes") {
            collect_list_names(section, 0x20, Some(24), &mut hidden_dynamic_sections);
        }
        if let Some(section) = ini.section("TaskForces") {
            collect_list_names(section, 0x18, None, &mut hidden_dynamic_sections);
        }
        if let Some(section) = ini.section("ScriptTypes") {
            collect_list_names(section, 0x18, None, &mut hidden_dynamic_sections);
        }
        if let Some(houses) = ini.section("Houses") {
            let mut countries = HashSet::new();
            if let Some(section) = ini.section("Countries") {
                collect_list_names(section, 256, None, &mut countries);
            }
            let mut house_names = HashSet::new();
            collect_list_names(houses, 20, None, &mut house_names);
            for name in house_names {
                if countries.contains(&name) {
                    shared_house_sections.insert(name);
                } else {
                    hidden_dynamic_sections.insert(name);
                }
            }
        }
        Self {
            hidden_dynamic_sections,
            shared_house_sections,
        }
    }

    fn check(&self, section_lower: &str, key: &str) -> bool {
        if self.hidden_dynamic_sections.contains(section_lower) {
            return true;
        }
        if self.shared_house_sections.contains(section_lower) {
            return is_hidden_house_key(key);
        }
        false
    }
}

/// Inserts ASCII-lowercased member names from a registry/list section using
/// both the engine's native read capacity (plus optional truncated ID length)
/// and the full name up to 256 bytes so long IDs cannot slip past the gate.
fn collect_list_names(
    section: &IniSection,
    native_cap: usize,
    truncated_len: Option<usize>,
    out: &mut HashSet<String>,
) {
    for key in section.keys() {
        for cap in [native_cap, 256] {
            if let Some(value) = section.read_name(key, cap) {
                let lower = value.to_ascii_lowercase();
                if let Some(limit) = truncated_len
                    && lower.len() > limit
                {
                    let mut end = limit;
                    while !lower.is_char_boundary(end) {
                        end -= 1;
                    }
                    if end > 0 {
                        out.insert(lower[..end].to_owned());
                    }
                }
                if !lower.is_empty() {
                    out.insert(lower);
                }
            }
        }
    }
}

/// Whether `key` names a scenario-house key or base-plan node on a section
/// shared by `[Houses]` and `[Countries]`. Also inspects the NUL-terminated
/// prefix in case a fresh-mode INI resolves keys via NUL-stopped hashing.
fn is_hidden_house_key(key: &str) -> bool {
    if key.contains('\0') {
        return true;
    }
    let key_trimmed = key.trim();
    CLIENT_HIDDEN_HOUSE_KEYS
        .iter()
        .any(|hidden| hidden.eq_ignore_ascii_case(key_trimmed))
        || (!key_trimmed.is_empty() && key_trimmed.bytes().all(|b| b.is_ascii_digit()))
}

/// What a hidden property reads: an empty value and `Refused`.
pub(super) const HIDDEN: (i64, Status) = (0, Status::Refused);

/// Local facts a read needs beside the world.
#[derive(Default, Clone, Copy)]
pub struct LocalFacts<'a> {
    /// This player's selection (`Selected`).
    pub selected: &'a [u64],
    /// (object, control group) pairs (`ControlGroup`).
    pub control_groups: &'a [(u64, i32)],
}

/// One client's view of the world for the duration of a call.
#[derive(Clone, Copy)]
pub struct ClientView<'a> {
    pub runtime: &'a SimRuntime,
    pub viewer: Viewer,
    pub local: LocalFacts<'a>,
    /// The calling module's source: variable names without a `mod.` or
    /// `map.` prefix are its own (RFC 2, "Names").
    pub source: Source,
    /// The match's merged rules text (`client_rules_get`), when available.
    /// Falls back to `Simulation::ext_modules().rules_ini()` when `None`.
    pub rules_ini: Option<&'a IniFile>,
    /// Precomputed dynamic hidden-section gate for `client_rules_get`, built
    /// once per match by `UiModules::install` so calls stay O(1).
    pub rules_gate: Option<&'a ClientRulesGate>,
}

/// This player's house: array index and id; `None` for a spectator.
#[derive(Clone, Copy)]
struct Me {
    index: Option<usize>,
    id: Option<InternedId>,
}

impl ClientView<'_> {
    fn sim(&self) -> &Simulation {
        &self.runtime.simulation
    }

    /// The simulation's reader with no gate: for the values, once this
    /// module decided they may be read.
    fn reader(&self) -> Reader<'_> {
        let rules = &self.runtime.resources.rules;
        Reader {
            playfield_bounds: self.runtime.simulation.playfield_bounds(),
            object_placement_scope_depth: self.runtime.simulation.object_placement_scope_depth(),
            occupancy: self.runtime.simulation.occupancy(),
            raw_occupation: self.runtime.simulation.raw_cell_occupation(),
            entities: self.runtime.simulation.entities(),
            spawn_managers: self.runtime.simulation.spawn_managers(),
            miners: self.runtime.simulation.miners(),
            bombs: self.runtime.simulation.bombs(),
            voxel_anims: self.runtime.simulation.voxel_anims(),
            interner: self.runtime.simulation.interner(),
            type_tech_levels: self.runtime.simulation.type_tech_levels(),
            production: self.runtime.simulation.production(),
            terrain_objects: self.runtime.simulation.terrain_objects(),
            session: self.runtime.simulation.session(),
            debug_tools: self.runtime.simulation.debug_tools(),
            fog: self.runtime.simulation.fog(),
            alliances: self.runtime.simulation.house_alliances(),
            projectiles: self.runtime.simulation.projectiles(),
            logic: self.runtime.simulation.logic(),
            active_wave_links: self.runtime.simulation.active_wave_links(),
            teams: self.runtime.simulation.team_script_vm(),
            houses: self.runtime.simulation.houses(),
            resolved_terrain: self.runtime.simulation.resolved_terrain(),
            overlay_grid: self.runtime.simulation.overlay_grid(),
            path_grid: self.runtime.simulation.path_grid(),
            zone_grid: self.runtime.simulation.zone_grid(),
            power_states: self.runtime.simulation.power_states(),
            super_weapons: self.runtime.simulation.super_weapons(),
            lightning_storm: self.runtime.simulation.lightning_storm(),
            triggers: self.runtime.simulation.trigger_runtime(),
            ext_modules: self.runtime.simulation.ext_modules(),
            rules,
            overlay_registry: Some(rules.overlay_registry()),
            gate: None,
        }
    }

    fn me(&self) -> Me {
        let none = Me {
            index: None,
            id: None,
        };
        if self.viewer.spectator {
            return none;
        }
        let Ok(Some(Ref::House(index))) = decode_ref(self.viewer.house) else {
            return none;
        };
        match self.sim().houses().order().get(index) {
            Some(&id) => Me {
                index: Some(index),
                id: Some(id),
            },
            None => none,
        }
    }

    /// The viewpoint this player's reads use: its own house (RFC 10).
    fn own_view(&self) -> View {
        View {
            house: self.me().index,
            object: None,
            placing: None,
            super_weapon: None,
        }
    }

    /// Whether this player has cell (`x`, `y`) in sight now: as its screen
    /// shows other houses' objects there (`FogState::shows_objects_to`,
    /// current sight under FogOfWar, not under a hostile gap).
    fn cell_in_sight(&self, x: u16, y: u16) -> bool {
        let sim = self.sim();
        match self.me().id {
            Some(viewer) => sim.fog().shows_objects_to(
                viewer,
                x,
                y,
                sim.effective_fog_of_war(Some(viewer)),
                sim.resolved_terrain(),
            ),
            None => self.viewer.spectator && self.viewer.sees_whole_map,
        }
    }

    /// Whether `find(Cells)` lists cell (`x`, `y`): one this player's screen
    /// draws, explored and not under a hostile gap.
    fn cell_listed(&self, x: u16, y: u16) -> bool {
        match self.me().id {
            Some(viewer) => self.sim().fog().shows_objects_to(
                viewer,
                x,
                y,
                false,
                self.sim().resolved_terrain(),
            ),
            None => self.viewer.spectator && self.viewer.sees_whole_map,
        }
    }

    /// Whether `a` and `b` count each other as allies.
    fn mutually_allied(&self, a: InternedId, b: InternedId) -> bool {
        let sim = self.sim();
        let alliances = sim.house_alliances();
        alliances.is_allied(sim.interner(), a, b) && alliances.is_allied(sim.interner(), b, a)
    }
}

/// How this player sees an object of another house.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sight {
    /// Not at all: under shroud or fog, cloaked, in limbo, or worn as
    /// terrain. It does not exist for the reader.
    Unseen,
    AsItself,
    /// As its disguise: the worn TechnoType ID (`None`: the screen shows
    /// the real type) and the worn house's index.
    Disguised {
        worn: Option<u32>,
        house: usize,
    },
}

/// How this player sees `entity`, an object of another house (or any
/// object, for a spectator).
fn sight(view: &ClientView<'_>, entity: &GameEntity, status: HotStatus) -> Sight {
    let sim = view.sim();
    let rules = &view.runtime.resources.rules;
    let Some(viewer) = view.me().id else {
        let shown = view.viewer.spectator
            && view.viewer.sees_whole_map
            && status.is_object_alive()
            && !status.in_limbo();
        return if shown {
            Sight::AsItself
        } else {
            Sight::Unseen
        };
    };
    if !object_seen_by(
        sim.interner(),
        sim.session(),
        sim.houses(),
        sim.fog().client_sight(viewer),
        sim.house_alliances(),
        sim.resolved_terrain(),
        rules,
        entity,
        sim.entities().cloak(entity.stable_id()),
        status,
    ) {
        return Sight::Unseen;
    }
    let disguised = matches!(
        entity.category(),
        EntityCategory::Infantry | EntityCategory::Unit
    ) && entity.is_disguised_to(
        viewer,
        Some(sim.fog()),
        Some(sim.house_alliances()),
        sim.interner(),
    );
    if !disguised {
        return Sight::AsItself;
    }
    let Some(house) = entity
        .disguise_house(true, Some(viewer), false)
        .and_then(|house| sim.houses().index_of(house))
    else {
        return Sight::Unseen;
    };
    match sim.forced_disguise_type(entity.stable_id(), rules) {
        None => Sight::Disguised { worn: None, house },
        Some(worn) => match sim.interner().type_handle(worn, rules) {
            Some(handle) => Sight::Disguised {
                worn: Some(handle.0),
                house,
            },
            // Worn as terrain or an overlay: not an object on screen.
            None => Sight::Unseen,
        },
    }
}

impl Sight {
    /// The house a disguise is reported as, if its index still names a
    /// registered house. A broken disguise index is never the real owner.
    fn disguised_house(self, view: &ClientView<'_>) -> Option<InternedId> {
        match self {
            Sight::Disguised { house, .. } => view.sim().houses().order().get(house).copied(),
            _ => None,
        }
    }

    /// This sight with an invalid disguise house reduced to `Unseen`, so
    /// every read and listing fails closed instead of falling back to the
    /// real owner.
    fn normalized(self, view: &ClientView<'_>) -> Self {
        match self {
            Sight::Disguised { .. } if self.disguised_house(view).is_none() => Sight::Unseen,
            other => other,
        }
    }
}

/// The owner a sight reports for `entity`: the real owner undisguised, the
/// worn (and registered) house for a disguise, and `None` for an unseen
/// object or a disguise whose house index is invalid. Never the real owner
/// of a broken disguise.
fn sight_owner(view: &ClientView<'_>, entity: &GameEntity, seen: Sight) -> Option<InternedId> {
    match seen.normalized(view) {
        Sight::AsItself => Some(entity.owner()),
        Sight::Disguised { .. } => seen.disguised_house(view),
        Sight::Unseen => None,
    }
}

/// Whether `entity` exists for this player: its own, or seen now.
fn object_exists(view: &ClientView<'_>, entity: &GameEntity, status: HotStatus) -> bool {
    // Logical death (pending-delete row awaiting the frame-tail drain) is
    // absent for every viewer, own house included; an own in-limbo object
    // keeps its identity (OnMap=0).
    status.is_object_alive()
        && (view.me().id == Some(entity.owner())
            || sight(view, entity, status).normalized(view) != Sight::Unseen)
}

/// The house a projectile belongs to: its source object's owner.
fn projectile_owner(entities: &EntityStore, projectile: &Projectile) -> Option<InternedId> {
    entities.get(projectile.source_id()).map(GameEntity::owner)
}

/// Whether `projectile` exists for this player: its own or an ally's, or
/// over a cell in sight.
fn projectile_exists(view: &ClientView<'_>, projectile: &Projectile) -> bool {
    let sim = view.sim();
    let owner = projectile_owner(sim.entities(), projectile);
    if let (Some(me), Some(owner)) = (view.me().id, owner)
        && (me == owner || sim.house_alliances().is_allied(sim.interner(), me, owner))
    {
        return true;
    }
    let position = projectile.position();
    match (
        u16::try_from(position.x / 256),
        u16::try_from(position.y / 256),
    ) {
        (Ok(x), Ok(y)) => view.cell_in_sight(x, y),
        _ => false,
    }
}

/// Whether this player can see object `handle` now (fog, shroud,
/// cloak/detection; spectators per room). Its own objects always count as
/// seen; a disguise worn as terrain does not.
pub fn sees_object(view: &ClientView<'_>, handle: i64) -> bool {
    let Ok(Some(Ref::Object(id))) = decode_ref(handle) else {
        return false;
    };
    let sim = view.sim();
    match sim.entities().get_with_status(id) {
        Some((entity, status)) => object_exists(view, entity, status),
        None => sim
            .projectiles()
            .get(id)
            .is_some_and(|projectile| projectile_exists(view, projectile)),
    }
}

/// `client_get` for simulation references (kinds 0..4).
pub fn get(view: &ClientView<'_>, reference: i64, prop: i32) -> Result<(i64, Status), Invalid> {
    read_gated(view, reference, prop, view.own_view())
}

/// A property as this player may read it, viewpoint properties for `at`
/// (always this player's house; a cells query adds its type).
fn read_gated(
    view: &ClientView<'_>,
    reference: i64,
    prop: i32,
    at: View,
) -> Result<(i64, Status), Invalid> {
    let reader = view.reader();
    let name = property_name(prop).unwrap_or_default();
    let Some(target) = decode_ref(reference)? else {
        return Ok((0, Status::Gone));
    };
    let sim = view.sim();
    let me = view.me();
    Ok(match target {
        Ref::Object(id) => {
            // ACL_RESTRICTED old ABI properties: MapId (Trigger/Tag) and
            // Script/Cursor/Succeeded/MemberCount (Team) are simulation-only
            // (RFC 7.9 client access sim; teams and tags have no handles yet,
            // RFC References). Client modules never receive these handles;
            // refuse uniformly without consulting trigger/modifier stores.
            if matches!(
                name,
                "MapId" | "Script" | "Cursor" | "Succeeded" | "MemberCount"
            ) {
                return Ok(HIDDEN);
            }
            if let Some((entity, status)) = sim.entities().get_with_status(id) {
                return object_read(view, entity, status, reference, prop, name, at);
            }
            if let Some(projectile) = sim.projectiles().get(id) {
                let own = me.id.is_some() && projectile_owner(sim.entities(), projectile) == me.id;
                if !own && !projectile_exists(view, projectile) {
                    return Ok((0, Status::Gone));
                }
                return Ok(
                    if SIM_PROJECTILE.contains(&name) || !own && !SEEN_PROJECTILE.contains(&name) {
                        HIDDEN
                    } else {
                        reader.read_in(reference, prop, at)?
                    },
                );
            }
            // Modifiers and module triggers are the simulation's only.
            let sim_only = sim.ext_modules().modifiers().get(id).is_some()
                || sim.trigger_runtime().module_triggers().get(id).is_some();
            if sim_only { HIDDEN } else { (0, Status::Gone) }
        }
        Ref::House(index) => {
            if sim.houses().order().get(index).is_none() {
                (0, Status::Gone)
            } else if PUBLIC_HOUSE.contains(&name) {
                reader.read_in(reference, prop, at)?
            } else if SIM_HOUSE.contains(&name) || me.index != Some(index) {
                HIDDEN
            } else {
                reader.read_in(reference, prop, at)?
            }
        }
        // Superweapons are `own` (appendix 7.9).
        Ref::SuperWeapon { house, .. } if me.index == Some(house) => {
            reader.read_in(reference, prop, at)?
        }
        Ref::SuperWeapon { .. } => HIDDEN,
        Ref::Type { .. } | Ref::Global => reader.read_in(reference, prop, at)?,
        Ref::Cell { x, y } => cell_read(view, (x, y), reference, prop, name, at)?,
        Ref::Waypoint(number) => match reader.waypoint_cell(number) {
            Some(cell) => cell_read(view, cell, reference, prop, name, at)?,
            None => (0, Status::NotFound),
        },
    })
}

/// An object's property for this player (module docs).
fn object_read(
    view: &ClientView<'_>,
    entity: &GameEntity,
    status: HotStatus,
    reference: i64,
    prop: i32,
    name: &str,
    at: View,
) -> Result<(i64, Status), Invalid> {
    let id = entity.stable_id();
    let own = view.me().id == Some(entity.owner());
    let seen = if own {
        if status.is_object_alive() {
            Sight::AsItself
        } else {
            Sight::Unseen
        }
    } else {
        sight(view, entity, status)
    }
    .normalized(view);
    if seen == Sight::Unseen {
        return Ok((0, Status::Gone));
    }
    match name {
        "Selected" => return Ok((i64::from(view.local.selected.contains(&id)), Status::Ok)),
        "ControlGroup" => {
            if !own {
                return Ok((-1, Status::Ok));
            }
            let group = view
                .local
                .control_groups
                .iter()
                .find(|(object, _)| *object == id)
                .map_or(-1, |&(_, group)| i64::from(group));
            return Ok((group, Status::Ok));
        }
        _ => {}
    }
    // `Relation` is a viewpoint property of the owner this viewer sees;
    // a disguise reports the disguise's house rather than the real owner.
    if name == "Relation" {
        let Some(owner) = sight_owner(view, entity, seen) else {
            return Ok((0, Status::Gone));
        };
        return Ok(view.reader().relation(owner, at));
    }
    if SIM_OBJECT.contains(&name) || !own && !SEEN_OBJECT.contains(&name) {
        return Ok(HIDDEN);
    }
    let reader = view.reader();
    if name == "NearbyEnemyCount" {
        let count = reader.nearby_enemy_count(entity, |other, other_status| {
            let seen = sight(view, other, other_status).normalized(view);
            match seen {
                Sight::Unseen => None,
                Sight::AsItself => Some(other.owner()),
                Sight::Disguised { .. } => seen.disguised_house(view),
            }
        });
        return Ok((count, Status::Ok));
    }
    let Sight::Disguised { worn, house } = seen else {
        return reader.read_in(reference, prop, at);
    };
    // A disguise reads as the worn type and house; the health bar's
    // fraction stays the real one.
    let worn = worn.map(|id| type_ref(NAME_TECHNO_TYPE, id));
    Ok(match (name, worn) {
        // The disguise supplies the image this viewer sees.
        ("ImageOverride", _) => (0, Status::Ok),
        ("Owner", _) => (house_ref(house), Status::Ok),
        ("Type", Some(worn)) => (worn, Status::Ok),
        ("Category" | "Strength", Some(worn)) => reader.read_in(worn, prop, at)?,
        ("Health", Some(worn)) => {
            let percent = property_id("HealthPercent")
                .map_or(Ok((0, Status::Unsupported)), |p| {
                    reader.read_in(reference, p, at)
                })?;
            let strength = property_id("Strength").map_or(Ok((0, Status::Unsupported)), |p| {
                reader.read_in(worn, p, at)
            })?;
            match (percent, strength) {
                ((percent, Status::Ok), (strength, Status::Ok)) => {
                    (percent * strength / 100, Status::Ok)
                }
                ((_, Status::Ok), (_, status)) | ((_, status), _) => (0, status),
            }
        }
        _ => reader.read_in(reference, prop, at)?,
    })
}

/// A cell's property for this player (module docs); `reference` is the
/// cell or the waypoint read.
fn cell_read(
    view: &ClientView<'_>,
    (x, y): (u16, u16),
    reference: i64,
    prop: i32,
    name: &str,
    at: View,
) -> Result<(i64, Status), Invalid> {
    let reader = view.reader();
    if PUBLIC_CELL.contains(&name) || name.starts_with("Zone.") {
        return reader.read_in(reference, prop, at);
    }
    let on_map = view
        .sim()
        .resolved_terrain()
        .is_none_or(|terrain| terrain.cell(x, y).is_some());
    if !on_map {
        return Ok((0, Status::NotFound));
    }
    let readable = if SIM_CELL.contains(&name) {
        false
    } else if OWN_CELL.contains(&name) {
        view.me().index.is_some()
    } else {
        view.cell_in_sight(x, y)
    };
    if readable {
        reader.read_in(reference, prop, at)
    } else {
        Ok(HIDDEN)
    }
}

/// `client_find`: the simulation's `find`, through this player's gate.
/// The viewpoint is always this player's house. Objects are filtered by
/// owner and type as this player sees them (a disguise's), so those filters
/// become clauses; the sim-only scopes answer an empty page and `Refused`.
pub fn find(
    view: &ClientView<'_>,
    query: &Query,
    cap: usize,
) -> Result<(FindPage, Status), Invalid> {
    if SIM_SCOPES.contains(&query.scope) {
        return Ok((FindPage::default(), Status::Refused));
    }
    // Still a reference, though the client's viewpoint is its own house.
    decode_ref(query.viewpoint)?;
    let mut query = query.clone();
    query.viewpoint = view.me().index.map_or(0, house_ref);
    if query.scope == SCOPE_OBJECTS
        && let Some(answer) = seen_filters(view, &mut query)?
    {
        return Ok(answer);
    }
    let reader = Reader {
        gate: Some(view),
        ..view.reader()
    };
    reader.find(&query, cap)
}

/// Turns an objects query's `owner` and `type` into leading `Owner =` and
/// `Type =` clauses, which read as this player sees them. Checks them as
/// the simulation's `find` does; `Some` answers a query whose owner is gone.
fn seen_filters(
    view: &ClientView<'_>,
    query: &mut Query,
) -> Result<Option<(FindPage, Status)>, Invalid> {
    let rules = &view.runtime.resources.rules;
    if query.type_ref != 0 {
        let techno = match decode_ref(query.type_ref)? {
            Some(Ref::Type {
                kind: NAME_TECHNO_TYPE,
                id,
            }) => i32::try_from(id).is_ok_and(|id| techno_type(rules, id).is_some()),
            _ => false,
        };
        if !techno {
            return Err(Invalid(format!(
                "{:#x} is not a TechnoType for an Objects query",
                query.type_ref
            )));
        }
    }
    match decode_ref(query.owner)? {
        None => {}
        Some(Ref::House(index)) if index < view.sim().houses().order().len() => {}
        Some(Ref::House(_)) => return Ok(Some((FindPage::default(), Status::Gone))),
        Some(_) => {
            return Err(Invalid(format!(
                "{:#x} is not a house reference",
                query.owner
            )));
        }
    }
    let clause = |name: &str, value: i64| {
        property_id(name).map(|prop| Clause {
            subject: ClauseSubject::Property(prop),
            op: Op::Eq,
            value,
        })
    };
    let mut clauses: Vec<Clause> = [("Owner", query.owner), ("Type", query.type_ref)]
        .into_iter()
        .filter(|&(_, value)| value != 0)
        .filter_map(|(name, value)| clause(name, value))
        .collect();
    clauses.append(&mut query.clauses);
    query.clauses = clauses;
    query.owner = 0;
    query.type_ref = 0;
    Ok(None)
}

/// A `Visible` filter clause read for the client gate. A foreign object the
/// gate lists is currently seen, so it reads 1; an own object keeps its
/// native answer (0 while in limbo, 1 on the map). Foreign objects the gate
/// does not list read `Gone`, and direct foreign `Visible` reads remain
/// refused by `read_gated`.
fn visible_clause_read(
    view: &ClientView<'_>,
    reference: i64,
    prop: i32,
    at: View,
) -> Result<(i64, Status), Invalid> {
    let Ok(Some(Ref::Object(id))) = decode_ref(reference) else {
        return read_gated(view, reference, prop, at);
    };
    let sim = view.sim();
    let Some((entity, status)) = sim.entities().get_with_status(id) else {
        return read_gated(view, reference, prop, at);
    };
    if view.me().id == Some(entity.owner()) {
        if !status.is_object_alive() {
            return Ok((0, Status::Gone));
        }
        // The native own-object answer: 0 in limbo, 1 on the map.
        return view.reader().read_in(reference, prop, at);
    }
    if sight(view, entity, status).normalized(view) == Sight::Unseen {
        return Ok((0, Status::Gone));
    }
    Ok((1, Status::Ok))
}

impl ReadGate for ClientView<'_> {
    fn lists(&self, reference: i64) -> bool {
        match decode_ref(reference) {
            Ok(Some(Ref::Object(_))) => sees_object(self, reference),
            Ok(Some(Ref::Cell { x, y })) => self.cell_listed(x, y),
            Ok(Some(Ref::SuperWeapon { house, .. })) => self.me().index == Some(house),
            _ => false,
        }
    }

    fn clause_read(&self, reference: i64, prop: i32, view: View) -> Result<(i64, Status), Invalid> {
        if property_name(prop) == Some("Visible") {
            visible_clause_read(self, reference, prop, view)
        } else {
            read_gated(self, reference, prop, view)
        }
    }

    fn clause_var(&self, scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
        var_get(self, scope, var)
    }
}

/// `client_var_get`: a variable under its declared visibility (RFC 6e;
/// module docs). A wrong scope or unknown variable is invalid, as in the
/// simulation.
pub fn var_get(view: &ClientView<'_>, scope: i64, var: i32) -> Result<(i64, Status), Invalid> {
    let answer = view.reader().read_var(scope, var)?;
    let sim = view.sim();
    let visibility = if var < FIRST_DECLARED_VAR {
        // The Red Alert 2 variables: global and private.
        Visibility::Private
    } else {
        sim.ext_modules()
            .vars()
            .visibility(var)
            .unwrap_or(Visibility::Private)
    };
    if visibility == Visibility::Public {
        return Ok(answer);
    }
    let me = view.me();
    let shared = |holder: InternedId| {
        me.id.is_some_and(|me| {
            me == holder || visibility != Visibility::Private && view.mutually_allied(me, holder)
        })
    };
    let readable = match decode_ref(scope)? {
        Some(Ref::House(index)) => sim
            .houses()
            .order()
            .get(index)
            .is_some_and(|&house| shared(house)),
        Some(Ref::Object(id)) => {
            let Some((entity, status)) = sim.entities().get_with_status(id) else {
                return Ok((0, Status::Gone));
            };
            if !object_exists(view, entity, status) {
                return Ok((0, Status::Gone));
            }
            shared(entity.owner()) || visibility == Visibility::InSight
        }
        // Global, and anything the simulation's read already refused.
        _ => false,
    };
    Ok(if readable { answer } else { HIDDEN })
}

/// `client_lookup` for every name kind but `Notify` and `Hotkey` (the glue
/// routes those; here they answer `Unsupported`). Variable names are the
/// match's declared ones, found for this module's source.
pub fn lookup(view: &ClientView<'_>, kind: i32, name: &str) -> Result<(i32, Status), Invalid> {
    if !(0..NAME_KINDS).contains(&kind) {
        return Err(Invalid(format!("unknown name kind {kind}")));
    }
    let found = |id: Option<i32>| id.map_or((-1, Status::NotFound), |id| (id, Status::Ok));
    Ok(match kind {
        NAME_NOTIFY | NAME_HOTKEY => (-1, Status::Unsupported),
        NAME_PROPERTY => found(property_id(name)),
        NAME_ACTION_KIND => found(action_kind_id(name)),
        NAME_VARIABLE => found(
            view.runtime
                .simulation
                .ext_modules()
                .vars()
                .find_opt(module_source(view.source), name),
        ),
        _ => lookup_name(
            view.runtime.simulation.trigger_runtime(),
            view.runtime.simulation.ext_modules(),
            &view.runtime.resources.rules,
            module_source(view.source).unwrap_or(ModuleSource::Mod),
            kind,
            name,
        ),
    })
}

/// `client_name_of`, the counterpart of [`lookup`].
pub fn name_of(view: &ClientView<'_>, kind: i32, id: i32) -> Result<(String, Status), Invalid> {
    if !(0..NAME_KINDS).contains(&kind) {
        return Err(Invalid(format!("unknown name kind {kind}")));
    }
    let named = |name: Option<&str>| {
        name.map_or((String::new(), Status::NotFound), |name| {
            (name.to_owned(), Status::Ok)
        })
    };
    match kind {
        NAME_NOTIFY | NAME_HOTKEY => Ok((String::new(), Status::Unsupported)),
        _ if id == -1 => Ok((String::new(), Status::NotFound)),
        NAME_PROPERTY => property_name(id)
            .map(|name| (name.to_owned(), Status::Ok))
            .ok_or_else(|| Invalid(format!("unknown property {id}"))),
        NAME_ACTION_KIND => action_kind_name(id)
            .map(named)
            .ok_or_else(|| Invalid(format!("unknown action kind {id}"))),
        _ => name_of_id(
            view.runtime.simulation.trigger_runtime(),
            view.runtime.simulation.ext_modules(),
            &view.runtime.resources.rules,
            kind,
            id,
        ),
    }
}

/// `client_has_kind`: the simulation's tables (events, actions, properties,
/// name kinds, scopes) plus what the client adds: its own properties, the
/// `Notify` and `Hotkey` name kinds, node kinds, client events and client
/// actions (`HomeCamera` is `later`).
pub fn has_kind(view: &ClientView<'_>, table: i32, id: i32) -> bool {
    let rules = &view.runtime.resources.rules;
    match table {
        TABLE_PROPERTY => {
            crate::sim::ext_modules::has_kind(rules, table, id)
                || property_name(id).is_some_and(|name| CLIENT_PROPERTIES.contains(&name))
        }
        TABLE_NAME_KIND => {
            matches!(id, NAME_NOTIFY | NAME_HOTKEY)
                || crate::sim::ext_modules::has_kind(rules, table, id)
        }
        TABLE_NODE_KIND => (node_kind::TEXT..=node_kind::BAR).contains(&id),
        TABLE_CLIENT_EVENT => (client_event::CLICK..=client_event::DRAG_ENDED).contains(&id),
        TABLE_CLIENT_ACTION => {
            (client_action::PLAY_SOUND..=client_action::BEGIN_PLACEMENT).contains(&id)
                && id != client_action::HOME_CAMERA
        }
        _ => crate::sim::ext_modules::has_kind(rules, table, id),
    }
}

/// `client_rules_get`: raw INI value of `[section] key=` from the match's
/// merged rules, refusing map-scenario, script, house-plan and embedded-pack
/// sections so client modules cannot bypass fog or sim-only boundaries.
pub fn rules_get(
    view: &ClientView<'_>,
    section: &str,
    key: &str,
) -> Result<(Option<String>, Status), Invalid> {
    let Some(ini) = view
        .rules_ini
        .or_else(|| view.runtime.simulation.ext_modules().rules_ini())
    else {
        return Ok((None, Status::Unsupported));
    };
    rules_get_from_ini(ini, view.rules_gate, section, key)
}

/// The same rules boundary for a host-selected standard bot: a simulation
/// seat never has the client's cached dynamic gate, so it is derived here.
pub(super) fn rules_get_from_ini(
    ini: &IniFile,
    rules_gate: Option<&ClientRulesGate>,
    section: &str,
    key: &str,
) -> Result<(Option<String>, Status), Invalid> {
    if is_static_hidden_section(section) {
        return Ok((None, Status::Refused));
    }
    // An absent non-static section answers NotFound without touching dynamic
    // script/house lists, avoiding both wasted work and list-membership oracles.
    let Some(ini_section) = ini.section(section) else {
        return Ok((None, Status::Ok));
    };
    if is_static_hidden_section(&ini_section.name) {
        return Ok((None, Status::Refused));
    }
    let dynamic_hidden = match rules_gate {
        Some(gate) => check_dynamic_gate(gate, section, &ini_section.name, key),
        None => {
            let gate = ClientRulesGate::from_ini(ini);
            check_dynamic_gate(&gate, section, &ini_section.name, key)
        }
    };
    if dynamic_hidden {
        return Ok((None, Status::Refused));
    }
    Ok((ini_section.raw_value(key).map(str::to_owned), Status::Ok))
}

fn is_static_hidden_section(section: &str) -> bool {
    let trimmed = section.trim();
    !trimmed.is_empty()
        && CLIENT_HIDDEN_RULES_SECTIONS
            .iter()
            .any(|hidden| hidden.eq_ignore_ascii_case(trimmed))
}

fn check_dynamic_gate(gate: &ClientRulesGate, requested: &str, resolved: &str, key: &str) -> bool {
    let req_lower = requested.trim().to_ascii_lowercase();
    if !req_lower.is_empty() && gate.check(&req_lower, key) {
        return true;
    }
    let res_lower = resolved.trim().to_ascii_lowercase();
    !res_lower.is_empty() && res_lower != req_lower && gate.check(&res_lower, key)
}

const fn module_source(source: Source) -> Option<ModuleSource> {
    match source {
        Source::Mod => Some(ModuleSource::Mod),
        Source::Map => Some(ModuleSource::Map),
        Source::Player => None,
    }
}

#[cfg(all(test, tests_sim_ext))]
#[path = "client_reads_tests.rs"]
mod tests;

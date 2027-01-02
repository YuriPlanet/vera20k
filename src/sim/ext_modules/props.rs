//! Object properties past the first set (appendix 7.1), the viewpoint
//! properties (`Relation`, with `Revealed` and `Placeable` in [`super::cells`])
//! and type and rules properties (7.7), each read through its owner.
//!
//! | Property | Owner |
//! | --- | --- |
//! | `Layer` | `Simulation::entity_display_layer` (the In_Which_Layer dispatch), native layer numbers 0..4 |
//! | `LandType` | the object's cell, as the cell property reads it |
//! | `Target` | TarCom (`TechnoClass+0x2B4`): an object or cell reference, 0 for none |
//! | `Experience` | the VeterancyClass value (`+0x150`) in percent: 100 is veteran, 200 elite |
//! | `Storage` | the miner's hold, or a slave's, in bales (`StorageClass` amount) |
//! | `Transport` | the carrier relation (`PassengerRole::inside_transport_id`): transport or garrisoned building |
//! | `PassengerCount` | the cargo count (`+0x114`) plus a building's garrison occupants |
//! | `TransportSpaceLeft` | `Passengers=` less the cargo's total `Size=` (CargoTotalSize); a garrison's `MaxNumberOccupants=` less its occupants |
//! | `Team`, `Tag` | the team VM's member table and the trigger runtime's attachments: 0 without one |
//! | `DisguiseType`, `DisguiseOwner` | the disguise runtime, 0 when undisguised |
//! | `Moving` | the locomotor's Is_Moving (`motion_query::is_moving`) |
//! | `Facing`, `TurretFacing` | the body facing (`+0x388`) and the turret's (`+0x370`; a building aims its body), high byte as map facings store them |
//! | `Armor` | the type's bound armor index |
//! | `Relation` | `HouseAlliances::is_allied` of the viewpoint house, `multiplay_passive` for Neutral |
//! | `Destination` | NavCom (`Foot+0x5A4`, `NavigationState::nav_com`): a cell or object reference, 0 for none (always for buildings) |
//! | `WeaponReady` | the rearm timer (`RearmTimer`) has run out; while it runs GetFireError answers Rearm (`0x006FC94F`) |
//! | `OnMap` | IsAlive (`Object+0x90`) and not InLimbo (`Object+0x81`): an object in its factory, a transport or a garrison is in limbo. An object on its death sequence, or an infantry corpse, keeps IsAlive until it is removed |
//! | `OnBridge` | OnBridge (`Object+0x8C`, `ObjectStatus::on_bridge`): the object stands on a high bridge's deck. Low bridges lie on the ground, so an object crossing one reads 0 (the cell's `BridgeDeck` reads 2) |
//! | `Deployed` | the native deployed state (`GameEntity::is_fully_deployed`: Unit `+0x6E0`, infantry Doing 28..30) |
//! | `UnderConstruction` | a building whose BState (`Building+0x534`) is 0, the build-up animation |
//! | `Parasite` | ParasiteEatingMe (`Foot+0x694`): the object whose parasite holds it, 0 for none |
//! | `Cloaked` | CloakState (`TechnoClass+0x220`) is 2, fully cloaked (`CloakRuntime::is_fully_cloaked`); 1 cloaking and 3 uncloaking read 0 |
//! | `NearbyEnemyCount` | the objects on the map within the object's `Sight=` (cells, as leptons from its centre) whose owner its owner's `Relation` calls an enemy |
//! | `TargetInRange`, `CanFireAtTarget` | `Simulation::target_check` against TarCom, for the slot SelectWeapon (vt+0x2E4) picks: CanFireAt's InRange (`0x006F77B0`), and GetFireError with range (vt+0x3C0) answering Ok; 0 without a target |
//! | `DoorOpen` | the DoorClass (`Techno+0x350`) is not closed (opening, open or closing): a `WeaponsFactory=` or `Gate=` building, a vehicle with `Passengers=` |
//! | `Animating` | a building whose BState (`Building+0x534`) is Active (2), Begin_Mode's working body mode |
//! | `ImageOverride` | the TechnoType a module draws the object as (`held::ActionHeld`), 0 for itself |
//! | `ControlGroup` | `Unsupported`: client only, the local player's groups (reading it in the simulation would desync) |
//! | `Visible` | `Simulation::object_seen_by` for the viewpoint house: fog (`FogState::shows_objects_to`, current sight under FogOfWar) and the screen GetVisualState (`0x00703860`) for cloaking and sensors |
//! | `Engage` | `Simulation::engage_check` for the viewpoint object: GetFireError without range (vt+0x3BC) of the weapon SelectWeapon picks, that Warhead's Verses against the target's armor, and CanFireAt's InRange (`0x006F77B0`) |
//! | House `Factory.<Kind>.*` | `FactoryRegistry::owner_view`: the House slot, else the first building-held factory of the category |
//! | TechnoType `Buildable` | `production::buildable_by_player` for the viewpoint house: HouseClass::CanBuild with the human arm's requirements and prerequisites (`0x004F7BF1..0x004F7F52`) |
//! | Type `Name`, global `GameMode` | string IDs of the engine's string table (`IniNames`, the one `ini_register` and the parameter texts use): a type's rules ID, the session's multiplayer mode class (its `mpmodes` section, 0 without one) |
//!
//! Type references read the rules' parsed values: TechnoType `Category`,
//! `Strength`, `Cost`, `Soylent`, `Speed` (INI percent), `ROT`, `Crushable`,
//! `Selfhealing`, `Explodes`, `Power`, `Sight`, `Ammo`, `InitialAmmo`,
//! `Storage`, `Passengers`, `SizeLimit`, `TechLevel`, `Armor`, `Points`; Weapon
//! `Damage`, `ROF`, `Burst`, `MinimumRange`, `Range` (leptons); Warhead
//! `CellSpread` (leptons, truncated), `PercentAtMax` (fixed, truncated),
//! `Wall`, `Wood`, `Sparky`, `Fire`, `Conventional`, `Rocker`, `InfDeath`.
//! All are read-only during a match (the in-match allowlist is empty).
//!
//! A query's `viewpoint` may be an object: `Engage` reads for it, the house
//! viewpoint properties for its owner. Filter clauses keep the trigger house
//! (no object), so `Engage` there answers `Unsupported`. `Buildable` is read
//! in `find` scope 3 `Types` (`find_types`), with a house viewpoint.
//!
//! A string property's `get` adds its text to the string table when new
//! (simulation state, saved and hashed like the parameter texts); a filter
//! clause only looks the text up, so it matches a string ID some call
//! already holds.
//!
//! Residuals:
//! - `Engage` takes the target type's own `Armor=` for the Verses test (no
//!   `TargetArmor` override, which is preview). A transient GetFireError
//!   answer (Rearm, Facing, Moving, Busy, Cloaked, MustDeploy, Ammo) reads
//!   as `Ok` when in range, and hides an Illegal check GetFireError makes
//!   after it.
//! - `Visible` follows the translucent fog's rule (current sight under
//!   FogOfWar), the same for every client; retail rendering under FogOfWar
//!   darkens but still draws objects on explored cells. A tunnel unit's
//!   underground ripple counts as visible.
//! - `Team` and `Tag` answer `Unsupported` for an object in a team or with a
//!   tag: the appendix gives teams and tags kind 0 handles from the shared
//!   creation counter, but teams number from their own counter and tags are
//!   tag-storage indices, so a reference would change the save layout.
//! - `DisguiseType` answers `Unsupported` for a Mirage disguised as terrain:
//!   no name kind holds terrain types.
//! - `DoorOpen` reads the door itself; its write only holds how a war
//!   factory's or gate's door is drawn (`held::ActionHeld`). `Animating` is
//!   read-only: VERA binds no art `AnimActive=` body range a write could
//!   show, and reads 1 only where a native caller begins Active (the
//!   missile silo).
//! - `TargetInRange` reads the weapon SelectWeapon picks against the target,
//!   the primary unless the target calls for the secondary.
//! - A house's `Name` is not read (player names are not simulation state).
//! - `Experience` converts the float with one f32-to-f64 widening and a
//!   multiply by 100 (exact IEEE operations, truncated); it is a report, not
//!   a value the simulation computes with.

use vera20k_wasm_ext::{
    Area, ENGAGE_ILLEGAL, ENGAGE_NO_DAMAGE, ENGAGE_OK, ENGAGE_OUT_OF_RANGE, FindPage, Invalid,
    NAME_PROJECTILE, NAME_SUPER_WEAPON, NAME_TECHNO_TYPE, NAME_WARHEAD, NAME_WEAPON, Query,
    SCOPE_CELLS, Status,
};

use super::{Reader, Ref, cell_ref, decode_ref, house_ref, techno_type, type_ref};
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::combat::fire_error::FireError;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::HotStatus;
use crate::sim::ext_modules::held::ext_module_image;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::engage_check;
use crate::sim::world::entity_display_layer;
use crate::sim::world::entity_object_type;
use crate::sim::world::object_seen_by;
use crate::sim::world::target_check;

/// `Relation` values (appendix 8.3, enum 9).
const RELATION_SELF: i64 = 0;
const RELATION_ALLY: i64 = 1;
const RELATION_ENEMY: i64 = 2;
const RELATION_NEUTRAL: i64 = 3;

/// Whom a viewpoint property is read for (appendix 7, "Viewpoint"): the
/// trigger house in a filter clause, the query's `viewpoint` in `find`, no
/// one in a direct `get` (the property then answers `Unsupported`).
/// A client module's viewpoint is always its own house (RFC 10).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct View {
    /// The viewpoint house's array index: the query's house, or its
    /// viewpoint object's owner.
    pub house: Option<usize>,
    /// The query's viewpoint object, which object viewpoint properties
    /// (`Engage`) read for.
    pub object: Option<u64>,
    /// The query's TechnoType ID, which `Placeable` places (cells queries
    /// only).
    pub placing: Option<u32>,
    /// The query's SuperWeapon type ID (SuperWeapon TypeRef in type_ref), used
    /// only by the append-only superweapon target/affected/capture properties.
    pub super_weapon: Option<u32>,
}

impl View {
    /// A filter clause's view: the trigger house.
    pub(super) fn of_trigger_house(house: Option<u32>) -> Self {
        Self {
            house: house.map(|index| index as usize),
            object: None,
            placing: None,
            super_weapon: None,
        }
    }
}

impl Reader<'_> {
    /// A query's view: its `viewpoint`, which must be 0, a house or an
    /// object (whose owner is then the viewpoint house; a gone object leaves
    /// the house unset), and for a cells query its TechnoType.
    pub(super) fn query_view(&self, query: &Query) -> Result<View, Invalid> {
        let (house, object) = match decode_ref(query.viewpoint)? {
            None => (None, None),
            Some(Ref::House(index)) => (Some(index), None),
            Some(Ref::Object(id)) => (
                self.entities
                    .get(id)
                    .and_then(|entity| self.houses.index_of(entity.owner())),
                Some(id),
            ),
            Some(_) => {
                return Err(Invalid(format!(
                    "viewpoint {:#x} is not a house or an object",
                    query.viewpoint
                )));
            }
        };
        let placing = match decode_ref(query.type_ref)? {
            Some(Ref::Type {
                kind: NAME_TECHNO_TYPE,
                id,
            }) if query.scope == SCOPE_CELLS => Some(id),
            _ => None,
        };
        let super_weapon = match decode_ref(query.type_ref)? {
            Some(Ref::Type {
                kind: NAME_SUPER_WEAPON,
                id,
            }) => Some(id),
            _ => None,
        };
        Ok(View {
            house,
            object,
            placing,
            super_weapon,
        })
    }

    /// The viewpoint house; `Unsupported` without one, `Gone` past the
    /// houses.
    pub(super) fn viewpoint(&self, view: View) -> Result<InternedId, Status> {
        let index = view.house.ok_or(Status::Unsupported)?;
        self.houses.order().get(index).copied().ok_or(Status::Gone)
    }

    /// `Relation` of house `owner` to the viewpoint house: itself, an ally
    /// (the viewpoint house's IsAlliedWith `0x004F9A50`), a passive house
    /// (civilians), or an enemy.
    pub(super) fn relation(&self, owner: InternedId, view: View) -> (i64, Status) {
        let viewer = match self.viewpoint(view) {
            Ok(viewer) => viewer,
            Err(status) => return (0, status),
        };
        let value = if owner == viewer {
            RELATION_SELF
        } else if self.alliances.is_allied(self.interner, viewer, owner) {
            RELATION_ALLY
        } else if self
            .houses
            .get(&owner)
            .is_some_and(|house| house.multiplay_passive())
        {
            RELATION_NEUTRAL
        } else {
            RELATION_ENEMY
        };
        (value, Status::Ok)
    }

    /// The appendix 7.1 properties `object_property` leaves to this module.
    pub(super) fn more_object_property(
        &self,
        entity: &GameEntity,
        status: HotStatus,
        name: &str,
    ) -> (i64, Status) {
        let object = || entity_object_type(self.interner, entity, self.rules);
        let frame = self.session.binary_frame();
        let id = entity.stable_id();
        let blocks_landing = self.entities.flight_attitude(id).blocks_landing();
        let value = match name {
            "Layer" => match entity_display_layer(
                self.entities,
                self.interner,
                self.resolved_terrain,
                id,
                self.rules,
            ) {
                Some(layer) => i64::from(layer.index()),
                None => return (0, Status::Gone),
            },
            "LandType" => {
                return self.cell_property(
                    entity.position.rx(),
                    entity.position.ry(),
                    name,
                    View::default(),
                );
            }
            "Target" => match self.entities.attack_target_of(id) {
                None => 0,
                Some(TargetKind::Entity(target)) => target as i64,
                Some(TargetKind::Cell(x, y)) => cell_ref(x, y),
            },
            "Experience" => {
                let raw = f32::from_bits(entity.veterancy.raw().bits());
                (f64::from(raw) * 100.0) as i64
            }
            "Storage" => entity
                .storage_bales(self.miners.get(entity.stable_id()))
                .len() as i64,
            "Transport" => entity
                .passenger_role()
                .inside_transport_id()
                .map_or(0, |transport| transport as i64),
            "PassengerCount" => {
                let role = entity.passenger_role();
                i64::from(role.passenger_count()) + i64::from(role.occupants().count().max(0))
            }
            "TransportSpaceLeft" => {
                let role = entity.passenger_role();
                let cargo = role
                    .cargo()
                    .filter(|cargo| cargo.capacity() > 0)
                    .map(|cargo| i64::from(cargo.capacity()) - i64::from(cargo.total_size()));
                let garrison = || {
                    let occupants = object()
                        .filter(|_| entity.category().is_structure())
                        .map_or(0, |o| o.max_number_occupants);
                    i64::from(occupants) - i64::from(role.occupants().count().max(0))
                };
                cargo.unwrap_or_else(garrison).max(0)
            }
            "Team" => match self.teams.team_for_member(id) {
                None => 0,
                Some(_) => return (0, Status::Unsupported),
            },
            "Tag" => match self.triggers.object_tag(id) {
                None => 0,
                Some(_) => return (0, Status::Unsupported),
            },
            "DisguiseType" | "DisguiseOwner" => {
                let Some(disguise) = entity.active_disguise() else {
                    return (0, Status::Ok);
                };
                if name == "DisguiseOwner" {
                    disguise
                        .house()
                        .and_then(|house| self.houses.index_of(house))
                        .map_or(0, house_ref)
                } else {
                    match disguise
                        .type_id()
                        .and_then(|ty| self.interner.type_handle(ty, self.rules))
                    {
                        Some(handle) => type_ref(NAME_TECHNO_TYPE, handle.0),
                        None => return (0, Status::Unsupported),
                    }
                }
            }
            "Moving" => {
                i64::from(crate::sim::movement::motion_query::is_moving(entity, blocks_landing) == Some(true))
            }
            "Facing" => i64::from(
                self.entities
                    .body_facing_byte(id, frame)
                    .unwrap_or_default(),
            ),
            "TurretFacing" => {
                if !object().is_some_and(|o| o.has_turret) {
                    return (0, Status::Unsupported);
                }
                match (&entity.barrel_facing, entity.category()) {
                    (_, EntityCategory::Structure) => i64::from(
                        self.entities
                            .body_facing_byte(id, frame)
                            .unwrap_or_default(),
                    ),
                    (Some(turret), _) => i64::from(turret.current(frame) >> 8),
                    (None, _) => return (0, Status::Unsupported),
                }
            }
            "Armor" => match object() {
                Some(o) => o.armor_id().index() as i64,
                None => return (0, Status::NotFound),
            },
            "Destination" => match entity.navigation.nav_com() {
                None => 0,
                Some(NavTargetRef::Cell { rx, ry }) => cell_ref(rx, ry),
                Some(NavTargetRef::Object { id }) => id as i64,
            },
            "WeaponReady" => i64::from(
                self.entities
                    .rearm_timer(id)
                    .unwrap_or_default()
                    .remaining(frame as i32)
                    == 0,
            ),
            "Deployed" => i64::from(entity.is_fully_deployed()),
            // Alive and out of limbo: not in its factory, a transport, a
            // building it garrisons, or anything else that holds it off
            // the map.
            "OnMap" => i64::from(status.is_object_alive() && !status.in_limbo()),
            // The deck layer of a high bridge; a low bridge is ground.
            "OnBridge" => i64::from(status.on_bridge()),
            "UnderConstruction" => i64::from(
                entity.category().is_structure() && entity.in_construction_bstate(),
            ),
            "Parasite" => self
                .entities
                .parasite(id)
                .eater()
                .map_or(0, |eater| eater as i64),
            "Cloaked" => i64::from(
                self.entities
                    .cloak(id)
                    .is_some_and(|cloak| cloak.is_fully_cloaked()),
            ),
            "NearbyEnemyCount" => self.nearby_enemy_count(entity, |other, _| Some(other.owner())),
            "TargetInRange" | "CanFireAtTarget" => match self.entities.attack_target_of(id) {
                None => 0,
                Some(target) => {
                    let (in_range, can_fire) = target_check(
                        self.occupancy,
                        self.entities,
                        self.spawn_managers,
                        self.bombs,
                        self.voxel_anims,
                        self.interner,
                        self.terrain_objects,
                        self.session,
                        self.fog,
                        self.alliances,
                        self.active_wave_links,
                        self.houses,
                        self.resolved_terrain,
                        self.overlay_grid,
                        self.power_states,
                        self.rules,
                        id,
                        target,
                    );
                    i64::from(if name == "TargetInRange" {
                        in_range
                    } else {
                        can_fire
                    })
                }
            },
            "DoorOpen" => {
                let has_door = object().is_some_and(|o| match entity.category() {
                    EntityCategory::Structure => o.weapons_factory || o.gate,
                    EntityCategory::Unit => o.passengers > 0,
                    _ => false,
                });
                if !has_door {
                    return (0, Status::Unsupported);
                }
                i64::from(entity.door_phase() != crate::sim::door::DoorPhase::ClosedStable)
            }
            "Animating" if entity.category().is_structure() => {
                i64::from(entity.in_active_bstate())
            }
            "Animating" => return (0, Status::Unsupported),
            "ImageOverride" => match ext_module_image(self.ext_modules, id) {
                None => 0,
                Some(image) => match self.rules.type_handle(image) {
                    Some(handle) => type_ref(NAME_TECHNO_TYPE, handle.0),
                    None => 0,
                },
            },
            // The weapon its current slot selects: GetCurrentWeapon
            // (gunner occupant/vehicle slot, else slot 0) of the live
            // entity, as the weapon index `PrimaryWeapon` names. -1 for
            // none. StandardPlayer seats are further restricted to own objects by
            // `standard_reads` (seen foreign/disguised objects answer HIDDEN).
            "ActiveWeapon" => match object() {
                Some(object) => crate::sim::combat::combat_weapon::current_weapon(
                    entity,
                    object,
                    self.entities,
                    self.rules,
                    self.interner,
                )
                .and_then(|weapon| self.rules.weapon_index(&weapon.id))
                .map_or(-1, i64::from),
                None => return (0, Status::NotFound),
            },
            // An occupied building's garrison firing reach in cells
            // (`occupied_reach_cells`); 0 when the building is not an armed
            // occupied structure. StandardPlayer seats read own structures only
            // (seen foreign/disguised structures answer HIDDEN).
            "OccupiedReach" => match object() {
                Some(object) if crate::sim::combat::combat_weapon::is_occupied(entity, object) => {
                    i64::from(crate::sim::combat::combat_weapon::occupied_reach_cells(object, self.rules))
                }
                _ => 0,
            },
            // The local player's control groups exist only on the client: a
            // simulation read would differ between the machines.
            "ControlGroup" => return (0, Status::Unsupported),
            _ => return (0, Status::Unsupported),
        };
        (value, Status::Ok)
    }

    /// `NearbyEnemyCount`: the objects on the map within `entity`'s
    /// `Sight=` (cells, measured in leptons between the centres) whose owner
    /// is an enemy of `entity`'s owner, as `Relation` reads it. A client
    /// supplies the house it can see, or `None` for a hidden object.
    pub(super) fn nearby_enemy_count(
        &self,
        entity: &GameEntity,
        owner_of: impl Fn(&GameEntity, HotStatus) -> Option<InternedId>,
    ) -> i64 {
        use crate::sim::movement::ground_pose::position_world_xy;
        let Some(owner) = self.houses.index_of(entity.owner()) else {
            return 0;
        };
        let view = View {
            house: Some(owner),
            ..View::default()
        };
        let reach = i64::from(entity.sight_range().max(0)) * 256;
        let [x, y] = position_world_xy(&entity.position);
        self.entities
            .values_with_status()
            .filter(|(_, other_status)| other_status.is_object_alive() && !other_status.in_limbo())
            .filter(|(other, _)| {
                let [ox, oy] = position_world_xy(&other.position);
                let (dx, dy) = (i64::from(ox) - i64::from(x), i64::from(oy) - i64::from(y));
                dx * dx + dy * dy <= reach * reach
            })
            .filter_map(|(other, other_status)| owner_of(other, other_status))
            .filter(|&owner| self.relation(owner, view) == (RELATION_ENEMY, Status::Ok))
            .count() as i64
    }

    /// TechnoType `Buildable` for the viewpoint house
    /// (`production::buildable_by_player`); `Unsupported` without one.
    pub(super) fn buildable(&self, id: u32, view: View) -> Result<(i64, Status), Invalid> {
        let object = i32::try_from(id)
            .ok()
            .and_then(|id| techno_type(self.rules, id))
            .ok_or_else(|| Invalid(format!("no TechnoType {id}")))?;
        Ok(match self.viewpoint(view) {
            Ok(house) => (
                i64::from(crate::sim::production::buildable_by_player(
                    self.entities,
                    self.interner,
                    self.type_tech_levels,
                    self.production,
                    self.session,
                    self.debug_tools,
                    self.houses,
                    self.triggers,
                    self.ext_modules,
                    self.rules,
                    house,
                    object,
                )),
                Status::Ok,
            ),
            Err(status) => (0, status),
        })
    }

    /// `ProductionQueued` (appendix 7.7, 0.3.0) of TechnoType `id` for the
    /// viewpoint house: the copies of it its factory of that kind
    /// (`FactoryRegistry::owner_view`) holds, the one in production
    /// included; 0 without a factory. A direct `get` has no viewpoint and
    /// answers `Unsupported`.
    pub(super) fn production_queued(&self, id: u32, view: View) -> Result<(i64, Status), Invalid> {
        let object = i32::try_from(id)
            .ok()
            .and_then(|id| techno_type(self.rules, id))
            .ok_or_else(|| Invalid(format!("no TechnoType {id}")))?;
        let house = match self.viewpoint(view) {
            Ok(house) => house,
            Err(status) => return Ok((0, status)),
        };
        let category = crate::sim::production::category_for_object(object);
        let (Some(type_id), Some(factory)) = (
            self.interner.get(&object.id),
            self.production.factories().owner_view(house, category),
        ) else {
            return Ok((0, Status::Ok));
        };
        let active = factory.object.is_some_and(|held| held.type_id == type_id);
        let queued = factory
            .queue
            .iter()
            .filter(|e| e.type_id == type_id)
            .count();
        Ok((i64::from(active) + queued as i64, Status::Ok))
    }

    /// `find` over types (scope 3), by type ID: a wildcard type
    /// (`0xFFFFFFFF`) lists every type of its name kind, a specific one only
    /// itself. TechnoTypes, Weapons and Warheads, the kinds with type
    /// properties; another kind, an area or an owner answers `Unsupported`.
    pub(super) fn find_types(
        &self,
        query: &Query,
        cap: usize,
    ) -> Result<(FindPage, Status), Invalid> {
        let Some(Ref::Type { kind, id }) = decode_ref(query.type_ref)? else {
            return Err(Invalid(format!(
                "{:#x} is not a type for a Types query",
                query.type_ref
            )));
        };
        if query.area != Area::Map || query.owner != 0 {
            return Ok((FindPage::default(), Status::Unsupported));
        }
        let count = match kind {
            NAME_TECHNO_TYPE => self.rules.all_objects().count(),
            NAME_WEAPON => (0..)
                .take_while(|&i| self.rules.weapon_at(i).is_some())
                .count(),
            NAME_WARHEAD => (0..)
                .take_while(|&i| self.rules.warhead_at(i).is_some())
                .count(),
            _ => return Ok((FindPage::default(), Status::Unsupported)),
        };
        let count = u32::try_from(count).unwrap_or(u32::MAX);
        let ids = match id {
            u32::MAX => 0..count,
            id if id < count => id..id + 1,
            _ => return Err(Invalid(format!("name kind {kind} has no ID {id}"))),
        };
        let first = u32::try_from(query.after).unwrap_or(u32::MAX);
        let mut page = FindPage::default();
        for id in ids.start.max(first)..ids.end {
            let key = i64::from(id);
            if page.found.len() == cap || !page.examine(key, query) {
                break;
            }
            let reference = type_ref(kind, id);
            match self.passes(reference, query)? {
                Some(true) => page.found.push((key, reference)),
                Some(false) => {}
                None => return Ok((FindPage::default(), Status::Unsupported)),
            }
        }
        Ok((page, Status::Ok))
    }

    /// A string property's text (value type `string`): a type's `Name`, its
    /// rules ID, a house's public `Name` (its interned house name), and the
    /// global `GameMode`, the multiplayer mode class's `mpmodes` section
    /// (empty without one). `None` for other properties.
    pub(super) fn property_text(
        &self,
        reference: Ref,
        name: &str,
    ) -> Result<Option<Result<String, Status>>, Invalid> {
        if let Ref::House(index) = reference
            && let Some(text) = self.bot_text(index, name)
        {
            return Ok(Some(text));
        }
        Ok(Some(match (reference, name) {
            (Ref::House(index), "Name") => match self
                .houses
                .order()
                .get(index)
                .and_then(|id| self.houses.get(id))
            {
                Some(house) => Ok(self.interner.resolve(house.name()).to_owned()),
                None => Err(Status::Gone),
            },
            (Ref::Type { kind, id }, "Name") => match type_name(self.rules, kind, id)? {
                Some(text) => Ok(text.to_owned()),
                None => Err(Status::Unsupported),
            },
            (Ref::Global, "GameMode") => Ok(self
                .session
                .multiplayer_mode_class()
                .map_or("", crate::skirmish_modes::MpModeClass::section)
                .to_owned()),
            _ => return Ok(None),
        }))
    }

    /// `Visible`: the viewpoint house sees the object now, as its screen
    /// shows it (`Simulation::object_seen_by`).
    pub(super) fn visible(
        &self,
        entity: &GameEntity,
        status: HotStatus,
        view: View,
    ) -> (i64, Status) {
        match self.viewpoint(view) {
            Ok(viewer) => (
                i64::from(object_seen_by(
                    self.interner,
                    self.session,
                    self.houses,
                    self.fog.simulation_sight(viewer),
                    self.alliances,
                    self.resolved_terrain,
                    self.rules,
                    entity,
                    self.entities.cloak(entity.stable_id()),
                    status,
                )),
                Status::Ok,
            ),
            Err(status) => (0, status),
        }
    }

    /// `Engage` (`EngageResult`) of the viewpoint object as the shooter
    /// against object `target` (`Simulation::engage_check`): GetFireError's
    /// Illegal and Cant are `Illegal`; a Warhead with Verses 0 against the
    /// target's armor is `NoDamage`; out of InRange is `OutOfRange`; else
    /// `Ok` (the other GetFireError answers, rearming, facing, moving, busy
    /// and the like, pass with time). `Unsupported` without a viewpoint
    /// object, `Gone` once the shooter is gone.
    pub(super) fn engage(&self, target: u64, view: View) -> (i64, Status) {
        let Some(shooter) = view.object else {
            return (0, Status::Unsupported);
        };
        if self.entities.get(shooter).is_none() {
            return (0, Status::Gone);
        }
        let (error, no_damage, in_range) = engage_check(
            self.occupancy,
            self.entities,
            self.spawn_managers,
            self.bombs,
            self.voxel_anims,
            self.interner,
            self.terrain_objects,
            self.session,
            self.fog,
            self.alliances,
            self.active_wave_links,
            self.houses,
            self.resolved_terrain,
            self.overlay_grid,
            self.power_states,
            self.rules,
            shooter,
            target,
        );
        let value = match error {
            FireError::Illegal | FireError::Cant => ENGAGE_ILLEGAL,
            _ if no_damage => ENGAGE_NO_DAMAGE,
            _ if !in_range => ENGAGE_OUT_OF_RANGE,
            _ => ENGAGE_OK,
        };
        (value, Status::Ok)
    }

    /// A house's `Factory.<Kind>.*` property (appendix 7.5) from the factory
    /// producing that kind for it (`FactoryRegistry::owner_view`): `Type`
    /// the object in production, `Progress` its stage (`+0x24`, 54 steps)
    /// in percent, `Ready` IsComplete (`0x004CA130`), `Queued` the object in
    /// production plus the entries queued behind it. 0 for each without a
    /// factory.
    pub(super) fn factory_property(&self, house: InternedId, name: &str) -> (i64, Status) {
        let Some((kind, field)) = name
            .strip_prefix("Factory.")
            .and_then(|rest| rest.split_once('.'))
        else {
            return (0, Status::Unsupported);
        };
        let Some(category) = factory_category(kind) else {
            return (0, Status::Unsupported);
        };
        if !matches!(field, "Type" | "Progress" | "Ready" | "Queued") {
            return (0, Status::Unsupported);
        }
        let Some(factory) = self.production.factories().owner_view(house, category) else {
            return (0, Status::Ok);
        };
        self.factory_field(&factory, field)
    }

    /// `Type`, `Progress`, `Ready` or, for any other name, `Queued` of one
    /// factory.
    pub(super) fn factory_field(
        &self,
        factory: &crate::sim::production::FactoryView<'_>,
        field: &str,
    ) -> (i64, Status) {
        use crate::sim::production::PRODUCTION_STEPS;
        let value = match field {
            "Type" => match factory.object {
                None => 0,
                Some(object) => match self.interner.type_handle(object.type_id, self.rules) {
                    Some(handle) => type_ref(NAME_TECHNO_TYPE, handle.0),
                    None => return (0, Status::NotFound),
                },
            },
            "Progress" if factory.object.is_some() => {
                i64::from(factory.progress.min(PRODUCTION_STEPS)) * 100
                    / i64::from(PRODUCTION_STEPS)
            }
            "Progress" => 0,
            "Ready" => i64::from(factory.complete_object().is_some()),
            _ => i64::from(factory.object.is_some()) + factory.queue.len() as i64,
        };
        (value, Status::Ok)
    }
}

/// A `Factory.<Kind>` name's category.
pub(super) fn factory_category(kind: &str) -> Option<crate::sim::production::ProductionCategory> {
    use crate::sim::production::ProductionCategory;
    Some(match kind {
        "Building" => ProductionCategory::Building,
        "Defense" => ProductionCategory::Defense,
        "Infantry" => ProductionCategory::Infantry,
        "Vehicle" => ProductionCategory::Vehicle,
        "Naval" => ProductionCategory::Ship,
        "Aircraft" => ProductionCategory::Aircraft,
        _ => return None,
    })
}

/// `Category` values (appendix 8.3, enum 10) of a TechnoType.
const fn type_category(category: ObjectCategory) -> i64 {
    match category {
        ObjectCategory::Infantry => 0,
        ObjectCategory::Vehicle => 1,
        ObjectCategory::Aircraft => 2,
        ObjectCategory::Building => 3,
    }
}

/// A type's `Name`: the rules ID `lookup` takes. `None` for a name kind
/// without rules names; an ID that names nothing is invalid.
pub(super) fn type_name(rules: &RuleSet, kind: i32, id: u32) -> Result<Option<&str>, Invalid> {
    let invalid = || Invalid(format!("name kind {kind} has no ID {id}"));
    let signed = i32::try_from(id).map_err(|_| invalid())?;
    match super::rules_id_name(rules, kind, signed) {
        None => Ok(None),
        Some(Some(name)) => Ok(Some(name)),
        Some(None) => Err(invalid()),
    }
}

/// A type's property (appendix 7.7). A wildcard or unknown ID is invalid;
/// a name kind without properties answers `Unsupported`.
pub fn type_property(
    rules: &RuleSet,
    kind: i32,
    id: u32,
    name: &str,
) -> Result<(i64, Status), Invalid> {
    let value = match kind {
        NAME_TECHNO_TYPE => {
            let object = i32::try_from(id)
                .ok()
                .and_then(|id| techno_type(rules, id))
                .ok_or_else(|| Invalid(format!("no TechnoType {id}")))?;
            match name {
                "Category" => type_category(object.category),
                "Strength" => i64::from(object.strength),
                "Cost" => i64::from(object.cost),
                "Soylent" => i64::from(object.soylent),
                "Speed" => i64::from(object.speed),
                "ROT" => i64::from(object.turret_rot),
                "Crushable" => i64::from(object.crushable),
                "Selfhealing" => i64::from(object.self_healing),
                "Explodes" => i64::from(object.explodes),
                "Power" => i64::from(object.power),
                "Sight" => i64::from(object.sight),
                "Ammo" => i64::from(object.ammo),
                "InitialAmmo" => i64::from(object.initial_ammo),
                "Storage" => i64::from(object.storage),
                "Passengers" => i64::from(object.passengers),
                // `SizeLimit=` is a double; the property is its whole part.
                "SizeLimit" => object.size_limit as i64,
                "TechLevel" => i64::from(object.tech_level),
                "Armor" => object.armor_id().index() as i64,
                "Points" => i64::from(object.points),
                _ => return Ok((0, Status::Unsupported)),
            }
        }
        NAME_WEAPON => {
            let weapon = rules
                .weapon_at(id)
                .ok_or_else(|| Invalid(format!("no Weapon {id}")))?;
            match name {
                "Damage" => i64::from(weapon.damage),
                "ROF" => i64::from(weapon.rof),
                "Burst" => i64::from(weapon.burst),
                "MinimumRange" => i64::from(weapon.minimum_range_leptons),
                "Range" => i64::from(weapon.range_leptons),
                _ => return Ok((0, Status::Unsupported)),
            }
        }
        NAME_WARHEAD => {
            let warhead = rules
                .warhead_at(id)
                .ok_or_else(|| Invalid(format!("no Warhead {id}")))?;
            match name {
                // Cells as leptons and the fraction as `fixed`, truncated.
                "CellSpread" => (warhead.cell_spread_f64 * 256.0) as i64,
                "PercentAtMax" => (warhead.percent_at_max_f64 * 65536.0) as i64,
                "Wall" => i64::from(warhead.wall),
                "Wood" => i64::from(warhead.wood),
                "Sparky" => i64::from(warhead.sparky),
                "Fire" => i64::from(warhead.fire),
                "Conventional" => i64::from(warhead.conventional),
                "Rocker" => i64::from(warhead.rocker),
                "InfDeath" => i64::from(warhead.inf_death),
                _ => return Ok((0, Status::Unsupported)),
            }
        }
        NAME_PROJECTILE => {
            let projectile = rules
                .projectile_at(id)
                .ok_or_else(|| Invalid(format!("no ProjectileType {id}")))?;
            match name {
                "Inaccurate" => i64::from(projectile.inaccurate),
                "Arcing" => i64::from(projectile.arcing),
                "Shadow" => i64::from(projectile.shadow),
                _ => return Ok((0, Status::Unsupported)),
            }
        }
        _ => return Ok((0, Status::Unsupported)),
    };
    Ok((value, Status::Ok))
}

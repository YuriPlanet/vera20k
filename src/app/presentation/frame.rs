//! The presentation frame (docs/en/sim-thread.md): the objects as drawing reads
//! them, captured once per world state instead of read from the world while
//! drawing.
//!
//! A frame holds one [`ObjectRecord`] for every stored object, keyed by its
//! stable id. The simulation host captures it from the home runtime when a
//! draw or a lent tick finds the world changed since the last capture
//! ([`crate::app::match_runtime::sim_host::SimHost::ensure_frame`]), so a
//! frame always equals the world it stands for. Drawing reads the rest of the
//! world from the copy without the objects the host keeps beside the frame
//! ([`crate::sim::runtime::SimRuntime::presentation_copy`]).
//!
//! A record carries the object's state under the names [`GameEntity`] gives
//! it, so a draw reads a record as it would read the object: its components
//! are copied, and what reading them needs more of the world for (another
//! object, the terrain, the rules, the local player's sight) is answered at
//! capture by the same functions a draw used to call. Records hold only
//! results that depend on the world, the committed binary frame and the
//! local player, never on the camera, the cursor or render caches.

mod records;

use super::frame_cache::FrameOptions;
use crate::app::presentation::instances::TetherDraw;
use crate::app::presentation::render::draw_plan_lowering::NativeDisplayOrder;
use crate::app::presentation::render_pose::RenderPose;
use crate::map::entities::EntityCategory;
use crate::render::draw_state::ObserverDrawContext;
use crate::render::locomotor_visual::HighTerrainLift;
use crate::sim::game_entity::{GameEntity, GameEntityRuntime};
use crate::sim::intern::InternedId;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::Simulation;

/// What capturing a record reads beside its object.
pub(crate) struct Capture<'a> {
    pub(super) rules: &'a crate::rules::ruleset::RuleSet,
    pub(crate) sim: &'a Simulation,
    pub(crate) binary_frame: u32,
    /// The local player drawing reads the frame for, by name and id.
    pub(crate) observer: Option<&'a str>,
    pub(crate) observer_id: Option<InternedId>,
    /// Whether this capture is rendered from an observer view (live watch in
    /// Observer Mode, replay in Observer Mode, or a seated observer house).
    pub(crate) observer_view: bool,
    /// The playing house the view belongs to, or `None` in any observer view.
    pub(crate) player_viewer_id: Option<InternedId>,
    /// `Simulation::effective_fog_of_war` for `player_viewer_id`, hoisted once
    /// per frame capture.
    pub(crate) observer_fog_of_war: bool,
    owners: crate::util::lookup_hash::LookupMap<
        InternedId,
        crate::app::presentation::instances::ObserverHouse,
    >,
    /// The object types the local sidebar asks
    /// ([`crate::app::sidebar_projection::SidebarTypes`]).
    pub(crate) sidebar_types: &'a crate::app::sidebar_projection::SidebarTypes,
    pub(super) options: &'a FrameOptions,
    /// The capture's isolated query of the live map: a miss stamps its own
    /// dummy, not the simulation's.
    pub(crate) cells: Option<crate::map::resolved_terrain::NativeCellQuery<'a>>,
    /// The current house's psychic detection sites
    /// (`Simulation::psychic_detection_sites`), when it has any.
    psychic: Option<(InternedId, Vec<(crate::sim::components::DriveCoord, i32)>)>,
}

impl Capture<'_> {
    pub(crate) fn object_type(
        &self,
        entity: &GameEntity,
    ) -> Option<&crate::rules::object_type::ObjectType> {
        self.sim
            .interner()
            .object_type(entity.type_ref(), self.rules)
    }
}

/// How a client module's `Decoration` changes an object's look on this
/// screen alone (appendix 7.10 `Tint`, `TintIntensity`, `HideAnchor`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct LocalLook {
    /// `[R, G, B]` and the intensity (1.0 full) folded into the custom tint.
    pub(crate) tint: Option<([u8; 3], f64)>,
    /// The body is not drawn; the object is still selected and clicked.
    pub(crate) hidden: bool,
}

/// Every object's [`LocalLook`], by stable id.
pub(crate) type LocalLooks = std::collections::BTreeMap<u64, LocalLook>;

/// One object's draw record: its state under [`GameEntity`]'s names.
#[derive(Clone, Debug)]
pub struct ObjectRecord {
    id: u64,
    category: EntityCategory,
    type_ref: InternedId,
    owner: InternedId,
    is_voxel: bool,
    on_bridge: bool,
    ion_blast_lift: i8,
    pub(crate) position: crate::sim::components::Position,
    /// Primary facing at this frame. Flying bodies can follow the turret.
    pub(crate) primary_facing: u16,
    pub(crate) body_frame_counter: crate::sim::animation::BodyFrameCounter,
    pub(crate) unit_firing_counter: crate::sim::animation::UnitFiringCounter,
    pub(crate) unit_death_counter: crate::sim::animation::UnitDeathCounter,
    /// The Foot occupation enable (`+0x6B6`), which a still SHP Unit's body
    /// image reads (`0x0073C6D5`).
    pub(crate) foot_occupation_enabled: bool,
    /// IsOnCarryall (`+0x424`): `UnitClass::DrawIt` draws a carried Unit's
    /// body lower, and its SHP shadows higher, by
    /// [`crate::app::presentation::instances::CARRIED_DROP_PIXELS`].
    pub(crate) on_carryall: bool,
    pub(crate) parasite_infested: bool,
    pub(crate) turret_anim_frame: crate::sim::combat::gattling::TurretAnimCounter,
    pub(crate) health: crate::sim::combat::Health,
    pub(crate) veterancy: crate::sim::combat::veterancy::Veterancy,
    pub(crate) flashed: bool,
    pub(crate) offline: bool,
    pub(crate) repairing: bool,
    pub(crate) lifecycle: crate::sim::world::ObjectLifecycle,
    pub(crate) in_tube: bool,
    pub(crate) locomotor: Option<crate::rules::locomotor_type::LocomotorKind>,
    pub(crate) has_destination: bool,
    /// Only a cell order supplies a direction beyond the hull's own facing.
    pub(crate) radar_destination: Option<(u16, u16)>,
    pub(crate) radar_jammed: bool,
    pub(crate) high_flying: bool,
    pub(crate) dying: bool,
    pub(crate) last_fire_frame: crate::sim::combat::world_fire::LastFireFrame,
    /// Copied as the object keeps it: only a Structure that wrote its art
    /// copies the allocation, and every other record carries one pointer
    /// instead of the art inline.
    pub(crate) building_art: crate::util::sparse::Sparse<crate::sim::building_art::BuildingArt>,
    pub(crate) animation: Option<crate::sim::animation::Animation>,
    pub(crate) miner: Option<Miner>,
    /// Whether it has a capture manager (`GameEntity::capture_manager`).
    pub(crate) capture_manager: Option<()>,
    pub(crate) warped: bool,
    pub(crate) berserk: bool,
    pub(crate) crashing: bool,
    pub(crate) sinking: bool,
    pub(crate) inside_transport: bool,
    /// Whether it rocks (`EntityStore::rocking`); its angles are the pose's.
    pub(crate) rocking: Option<()>,
    pub(crate) mission: Mission,
    pub(crate) tethered: bool,
    pub(crate) selected: bool,
    /// The answers of `GameEntity`'s own queries.
    answers: Answers,
    /// Frozen travels of Phobos extra turret/barrel recoil components
    /// (`VoxelRecoilExtras`), captured beside `pose.recoil` when the type has
    /// them. `None` for an ordinary unit.
    pub(crate) recoil_extra:
        Option<Box<crate::sim::game_entity::voxel_recoil_state::VoxelRecoilExtras>>,
    /// [`RenderPose::read`] at the committed binary frame.
    pub(crate) pose: RenderPose,
    /// PrimaryFacing (`+0x388`) at the committed binary frame as an SHP
    /// Unit's body draw reads it: through `FacingClass::Current @ 0x004C93D0`
    /// (called at `0x0073C636`), or under Ares through its own copy
    /// (`UnitClass_DrawSHP_FacingsA`, Ares.dll `0x10048064..0x10048102`).
    /// The pose's `body` is SecondaryFacing for a Fly locomotor.
    pub(crate) shp_body_facing: u16,
    /// What placing it reads of the world.
    pub(crate) place: Place,
    /// What the local player sees of it.
    pub seen: Seen,
    /// What its status strip reads (`ui_overlays`).
    pub(crate) hud: crate::app::presentation::ui_overlays::HudFacts,
    details: crate::util::sparse::Sparse<ObjectDetails>,
    pub(crate) radar: crate::render::radar::RadarFacts,
}

/// The picture needs one answer for its frame. Recovery timers, animations
/// and warhead modifiers stay with the live shield.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shield {
    name: Box<str>,
    pub(crate) hp: i32,
    pub(crate) active: bool,
    pub(crate) shows_bar: bool,
}

/// Art, links and module data needed by only some objects. A selected
/// transport or a building with a module overlay still has one allocation.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct ObjectDetails {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) upgrades: [u16; crate::sim::crates::UPGRADE_KINDS],
    pub(crate) motion: Option<Motion>,
    /// `IsAttackedByLocomotor`: the unit's locomotor is held by another
    /// object (Magnetron lift, temporal warp, etc.). Phobos `JumpjetTilt=`
    /// disables its speed/acceleration tilt in this state.
    pub(crate) attacked_by_locomotor: bool,
    pub(crate) cloak: Option<Cloak>,
    pub(crate) spawn_manager: Option<SpawnManager>,
    pub(crate) invulnerability:
        Option<crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    pub(crate) airstrike_tint: crate::sim::superweapon::airstrike_tint::AirstrikeTintState,
    pub(crate) disguise: Option<crate::sim::cloak_disguise::DisguiseRuntime>,
    radar_house: [Option<InternedId>; 2],
    /// Its tether redraws (`instances::tether_redraw`).
    pub(crate) tether_draw: TetherDraw,
    /// A Structure's art (`sim::building_art`), for its own type.
    structure: Option<StructureArt>,
    /// Its radio contact 0, the object it talks to.
    contact0: Option<Contact>,
    pub(crate) deployment: Option<crate::sim::anim_class::AnimId>,
    pub(crate) parachute: Option<u64>,
    /// Its action line's world endpoints
    /// (`target_lines::action_line_endpoints`).
    action_line: Option<crate::app::presentation::target_lines::SelectedActionLine>,
    /// The airstrike it designates: its link to itself
    /// (`AirstrikeState::links_to`) with
    /// `Simulation::airstrike_designation_coordinates`.
    airstrike_designation: Option<AirstrikeDesignation>,
    tint: Option<([u8; 3], f64)>,
    image: Option<InternedId>,
    local_look: LocalLook,
    /// Captured only while the match has status templates.
    status: Option<StatusFacts>,
    /// The live weapon slot an insignia's `WeaponN` selection reads.
    current_weapon_number: i32,
    pub(crate) drawn_cargo: Option<u64>,
    pub(crate) display_type_override: Option<InternedId>,
    construction_control: [i32; 3],
    shield: Option<Shield>,
    attach_effects: crate::sim::attach_effect::AttachEffectList,
    /// The active Kratos `Paintball`, which recolours or brightens its
    /// sprite or voxel.
    pub(crate) paintball: Option<crate::sim::kratos_attach_effect::KratosAePaintballLook>,
    /// Set for a Kratos Stand.
    pub(crate) stand: Option<StandDrawFacts>,
}

impl crate::util::sparse::SparseDefault for ObjectDetails {
    fn sparse_default() -> &'static Self {
        static EMPTY: std::sync::LazyLock<ObjectDetails> =
            std::sync::LazyLock::new(ObjectDetails::default);
        &EMPTY
    }
}

impl ObjectDetails {
    fn capture(
        entity: &GameEntity,
        hot: &crate::sim::entity_store::HotRow,
        at: &Capture<'_>,
        seen: Seen,
        object: Option<&crate::rules::object_type::ObjectType>,
        psychically_detected: bool,
    ) -> crate::util::sparse::Sparse<Self> {
        let sim = at.sim;
        // Only a selected object's line, a psychically detected one's and the
        // attack line of a `TargetLaser=` Unit, selected or not, are drawn
        // (`target_lines`, `target_laser_draws`).
        let draws_action_line = psychically_detected
            || (hot.is_selected() && !entity.category().is_structure())
            || (entity.category().is_unit()
                && hot.attack_target().target().is_some()
                && object.is_some_and(|object| object.target_laser));
        // The first write allocates the record. Check each decoration before
        // taking a mutable reference so a plain unit keeps the shared default.
        let mut details = crate::util::sparse::Sparse::<Self>::default();
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        {
            let upgrades = crate::sim::crates::object_upgrade_levels(entity);
            if upgrades != [0; crate::sim::crates::UPGRADE_KINDS] {
                details.upgrades = upgrades;
            }
        }
        if let Some(motion) = Motion::read(entity, at) {
            details.motion = Some(motion);
        }
        if entity.lift().swap_active() {
            details.attacked_by_locomotor = true;
        }
        if entity.category().is_aircraft()
            && let Some(id) = sim.carryall_drawn_cargo(entity.stable_id(), at.rules)
        {
            details.drawn_cargo = Some(id);
        }
        if let Some(image) = entity.seldom.display_type_override.image() {
            details.display_type_override = Some(image);
        }
        if let Some(control) = entity.built_construction_control()
            && control != [0; 3]
        {
            details.construction_control = control;
        }
        if let Some(state) = entity.shield()
            && let Some(ty) = at.rules.shield_type(state.type_name())
        {
            details.shield = Some(Shield {
                name: state.type_name().into(),
                hp: state.hp(),
                active: state.is_active(),
                shows_bar: !state.broken_non_respawning(ty, at.binary_frame as i32),
            });
        }
        let attached = entity.phobos_attach_effects();
        if !attached.is_empty() {
            details.attach_effects = attached.clone();
        }
        if let Some(look) = entity.kratos_ae_stats().paintball {
            details.paintball = Some(look);
        }
        if let Some(stand) = StandDrawFacts::of(entity) {
            details.stand = Some(stand);
        }
        let tether = crate::app::presentation::instances::tether_draw(entity, sim.entities());
        if tether != TetherDraw::default() {
            details.tether_draw = tether;
        }
        if let Some(cloak) = at.sim.entities().cloak(entity.stable_id()) {
            details.cloak = Some(Cloak {
                state: cloak.state(),
                depth: cloak.depth(),
            });
        }
        if let Some(manager) = sim.spawn_manager(entity.stable_id()) {
            details.spawn_manager = Some(SpawnManager {
                docked: manager.count_docked_spawns(),
            });
        }
        if let Some(state) = sim.entities().invulnerability(entity.stable_id()) {
            details.invulnerability = Some(state);
        }
        let airstrike_tint = hot.airstrike_tint();
        if airstrike_tint != Default::default() {
            details.airstrike_tint = airstrike_tint;
        }
        if let Some(disguise) = entity.active_disguise() {
            details.disguise = Some(*disguise);
            details.radar_house = [false, true]
                .map(|allied| entity.disguise_house(false, at.player_viewer_id, allied));
        }
        if let Some(art) =
            StructureArt::of(entity, hot.health(), hot.mission(), hot.stage().value(), at)
        {
            details.structure = Some(art);
        }
        if let Some(line) = AirstrikeDesignation::of(entity, at) {
            details.airstrike_designation = Some(line);
        }
        if draws_action_line
            && let Some(line) = crate::app::presentation::target_lines::action_line_endpoints(
                entity,
                hot.status().on_bridge(),
                sim,
                Some(at.rules),
                at.cells.as_ref(),
            )
        {
            details.action_line = Some(line);
        }
        if let Some(id) = entity.deploy_anim() {
            details.deployment = Some(id);
        }
        if let Some(id) = entity.parachute_animation() {
            details.parachute = Some(id);
        }
        if let Some(id) = entity.seldom.radio_contacts.slot(0)
            && let Some((contact, _, mission)) = sim.entities().get_with_core_and_mission(id)
        {
            details.contact0 = Some(Contact {
                category: contact.category(),
                type_ref: contact.type_ref(),
                mission: Mission::of(mission),
            });
        }
        if let Some(tint) = entity.module_tint() {
            details.tint = Some(tint);
        }
        if let Some(name) = sim.ext_module_image(entity.stable_id())
            && let Some(image) = sim.interner().get(name)
        {
            details.image = Some(image);
        }
        // A disguise that looks like terrain has no anchor for a decoration.
        if let Some(&look) = at.options.local_looks.get(&entity.stable_id())
            && look != LocalLook::default()
            && !seen.disguise_hides_house
            && (!seen.disguised_to_observer
                || sim
                    .forced_disguise_type(entity.stable_id(), at.rules)
                    .and_then(|kind| sim.interner().object_type(kind, at.rules))
                    .is_some())
        {
            details.local_look = look;
        }
        if at.options.status_amounts {
            details.status = Some(StatusFacts::capture(entity, at));
        }
        let weapon = entity.current_weapon_number();
        if weapon != 0 {
            details.current_weapon_number = weapon;
        }
        details
    }
}

/// The amounts a module status template reads of an object
/// (`ui_modules::status`): read with the frame, so the templates never read
/// the live world. Visibility is the templates' to apply when they draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct StatusFacts {
    /// Ammo and `Ammo=`.
    pub(crate) ammo: Option<(i32, i32)>,
    /// Passengers (and garrison occupants) and the type's `Passengers=`.
    pub(crate) passengers: Option<(i32, i32)>,
    /// The object-scope module variables it holds apart from their
    /// defaults (`VarStore::object_values`), by variable ID.
    pub(crate) vars: Option<Box<[(i32, i64)]>>,
}

impl StatusFacts {
    fn capture(entity: &GameEntity, at: &Capture<'_>) -> Self {
        let ammo = entity
            .ammo()
            .filter(|ammo| ammo.max() > 0)
            .map(|ammo| (ammo.current(), ammo.max()));
        let room = at.object_type(entity).map_or(0, |object| object.passengers);
        let role = entity.passenger_role();
        let riders = i32::try_from(role.passenger_count())
            .unwrap_or(i32::MAX)
            .saturating_add(role.occupants().count().max(0));
        let passengers = (room > 0).then_some((riders, room));
        let vars: Box<[(i32, i64)]> = at
            .sim
            .ext_modules()
            .vars()
            .object_values(entity.stable_id())
            .collect();
        Self {
            ammo,
            passengers,
            vars: (!vars.is_empty()).then_some(vars),
        }
    }
}

/// `GameEntity`'s answers to the queries drawing asks it.
#[derive(Clone, Debug)]
struct Answers {
    is_fully_deployed: bool,
    unit_deploying: bool,
    current_turret_index: i32,
    is_falling_down: bool,
    is_warped_out: bool,
    is_warping_in: bool,
    stage: i32,
    building_up: bool,
    building_down: bool,
    in_construction_bstate: bool,
    infantry_doing: Option<i32>,
    building_online: bool,
    building_cloak_stage: u8,
    driver_killed: bool,
    is_power_plant_enhancer_active: bool,
    emp_remaining: i32,
    is_under_emp: bool,
}

impl Answers {
    fn of(
        entity: &GameEntity,
        cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
        status: crate::sim::entity_store::HotStatus,
        health: crate::sim::combat::Health,
        mission: crate::sim::mission::MissionCom,
        unit_death_counter: crate::sim::animation::UnitDeathCounter,
        stage: crate::sim::StageClass,
    ) -> Self {
        Self {
            is_fully_deployed: entity.is_fully_deployed(),
            unit_deploying: entity.unit_deploying(),
            current_turret_index: entity.current_turret_index(),
            is_falling_down: entity.is_falling_down(),
            is_warped_out: status.is_warped_out(),
            is_warping_in: entity.is_warping_in(),
            stage: stage.value(),
            building_up: entity.building_up(mission),
            building_down: entity.building_down(mission),
            in_construction_bstate: entity.in_construction_bstate(),
            infantry_doing: entity.infantry_sprite_pose(stage).map(|(doing, _)| doing),
            building_online: entity.building_online(),
            building_cloak_stage: entity.building_cloak_stage(cloak),
            driver_killed: entity.driver_killed(),
            is_power_plant_enhancer_active: entity.is_power_plant_enhancer_active(status, health),
            emp_remaining: entity.emp_remaining(),
            is_under_emp: entity.is_under_emp(unit_death_counter),
        }
    }
}

/// Most units need only the kind of locomotor. These three have
/// additional poses or shadows that depend on the locomotor's state.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Motion {
    Fly {
        taking_off: bool,
        landing: bool,
        speed: crate::util::native_x87::NativeF64Bits,
    },
    Rocket {
        key_bits: Option<u32>,
    },
    Tunnel(crate::sim::movement::tunnel_movement::TunnelRuntime),
    /// Phobos `JumpjetTilt=`: airborne flight state sampled for the draw
    /// matrix.
    Jumpjet {
        speed: f64,
        accel: f32,
        rotating: bool,
        rotation_delta: f32,
        grounded: bool,
    },
}

impl Motion {
    fn read(entity: &GameEntity, at: &Capture<'_>) -> Option<Self> {
        use crate::rules::locomotor_type::LocomotorKind;
        let locomotor = entity.locomotor.as_ref()?;
        match locomotor.active_kind() {
            LocomotorKind::Fly => {
                let fly = locomotor.fly_runtime()?;
                Some(Self::Fly {
                    taking_off: fly.taking_off(),
                    landing: fly.landing(),
                    speed: fly.current_speed(),
                })
            }
            LocomotorKind::Rocket => {
                let rocket = locomotor.rocket_runtime()?;
                let name = at.sim.interner().resolve(entity.type_ref());
                Some(Self::Rocket {
                    key_bits: rocket.draw_key_bits(at.rules.rocket_block(name).0),
                })
            }
            LocomotorKind::Tunnel => Some(Self::Tunnel(*locomotor.tunnel_runtime()?)),
            LocomotorKind::Jumpjet => {
                let jumpjet = locomotor.jumpjet_runtime()?;
                let flight = jumpjet.flight();
                let params = jumpjet.params();
                let facing = flight.facing();
                let rotating = facing.is_rotating(at.binary_frame);
                let rotation_delta = if rotating {
                    i16::from_ne_bytes(
                        facing
                            .destination()
                            .wrapping_sub(facing.current(at.binary_frame))
                            .to_ne_bytes(),
                    ) as f32
                } else {
                    0.0
                };
                Some(Self::Jumpjet {
                    speed: jumpjet.current_speed(),
                    accel: f32::from_bits(params.accel_bits()),
                    rotating,
                    rotation_delta,
                    grounded: jumpjet.phase()
                        == crate::sim::movement::jumpjet_movement::jumpjet_flight::STATE_GROUND,
                })
            }
            _ => None,
        }
    }
}

/// What drawing reads of a Kratos Stand's link to its master.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StandDrawFacts {
    /// The object whose draw depth replaces the Stand's own, unless the
    /// Stand is a train car.
    pub(crate) master: u64,
    pub(crate) z_offset: i32,
    pub(crate) is_train: bool,
    /// An SHP vehicle Stand draws its walk while this is set, even when its
    /// own locomotor stands still.
    pub(crate) moving: bool,
}

impl StandDrawFacts {
    fn of(entity: &GameEntity) -> Option<Self> {
        let link = entity.kratos_attach_effects().stand_link.as_ref()?;
        Some(Self {
            master: link.master,
            z_offset: link.data.z_offset,
            is_train: link.data.is_train,
            moving: link.stand_is_moving,
        })
    }
}

/// What placing an object reads of the world beside the object.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    /// `sim::movement::air_movement::queried_flight_height`.
    pub(crate) flight_height: i32,
    /// The Foot is riding a DropPod locomotor
    /// (`GameEntity::ares_drop_pod`), whose draw is the pod SHP.
    pub(crate) on_drop_pod: bool,
    /// `sim::movement::air_movement::aircraft_landing_base`.
    pub(crate) landing_base: i32,
    /// `sim::movement::hover::hover_draw_slope` with the pose's rocking angles.
    pub(crate) hover_draw_slope: u8,
    /// `sim::movement::motion_query::is_moving`.
    pub(crate) moving: Option<bool>,
    /// `object_world_z_leptons` without the map: its exact Z, else its
    /// stored level's.
    pub(crate) world_z_leptons_off_map: i32,
    /// The attack-target facing used by the jumpjet infantry SHP draw.
    pub(crate) jumpjet_target_facing: Option<u16>,
    /// `Simulation::techno_intent_psychically_detected` by the current
    /// house's detectors.
    pub(crate) psychically_detected: bool,
    /// A target marker: the last manager whose target is the object
    /// (Phobos `AirstrikeTargetingMe`; a Structure keeps the native
    /// `+0x294` link).
    pub(crate) airstrike_tint_active: bool,
    /// `Simulation::ares_is_operated`.
    pub(crate) ares_operated: bool,
    /// `Simulation::airstrike_laser_target_color_for_owner`.
    pub(crate) airstrike_laser_target_color: i32,
}

/// An airstrike designation line (`presentation::airstrike_lines`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct AirstrikeDesignation {
    pub(crate) coords: [crate::sim::components::DriveCoord; 2],
    /// `Simulation::airstrike_line_color`.
    pub(crate) color: [u8; 3],
}

impl AirstrikeDesignation {
    fn of(entity: &GameEntity, at: &Capture<'_>) -> Option<Self> {
        let id = entity.stable_id();
        if !entity.seldom.airstrike.links_to(id) {
            return None;
        }
        Some(Self {
            coords: at.sim.airstrike_designation_coordinates(id, at.rules)?,
            color: at.sim.airstrike_line_color(id, at.rules),
        })
    }
}

/// What drawing reads of an object's radio contact 0.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Contact {
    pub(crate) category: EntityCategory,
    pub(crate) type_ref: InternedId,
    pub(crate) mission: Mission,
}

/// A Structure's `sim::building_art` answers for its own type.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct StructureArt {
    /// While an enemy garrison is out of sight only the civilian exterior
    /// belongs to the map. The live object remains concealed.
    pub(crate) civilian_exterior: Option<InternedId>,
    pub(crate) invisible_in_game: bool,
    /// `building_image` without and with a Buildup.
    pub(crate) image: [crate::sim::building_art::BuildingImage; 2],
    /// `current_body_frame` at its type's tech level.
    pub(crate) current_body_frame: i32,
    /// `gate_open_body_frame` with its art's GateStages, for a gate.
    pub(crate) gate_open_body_frame: Option<i32>,
    /// How a Wasm module's `DoorOpen` write holds its door drawn
    /// (`Simulation::ext_module_door`).
    pub(crate) module_door: Option<bool>,
    /// The roof/front choice retained for the current factory Unload.
    pub(crate) factory_unload_roof: Option<bool>,
}

impl StructureArt {
    fn of(
        entity: &GameEntity,
        health: crate::sim::combat::Health,
        mission: crate::sim::mission::MissionCom,
        stage: i32,
        at: &Capture<'_>,
    ) -> Option<Self> {
        use crate::sim::building_art;
        if !entity.category().is_structure() {
            return None;
        }
        let rules = at.rules;
        let object = at.object_type(entity)?;
        let art = rules
            .art()
            .resolve_metadata_entry(at.sim.interner().resolve(entity.type_ref()), &object.image);
        let gate_stages = object
            .gate
            .then(|| art.map_or(9, |entry| entry.building_gate_stages));
        Some(Self {
            civilian_exterior: at.player_viewer_id.and_then(|viewer| {
                crate::app::match_runtime::tactical_queries::civilian_exterior_owner(
                    at.sim, viewer, entity, object,
                )
            }),
            invisible_in_game: object.invisible_in_game,
            image: [
                building_art::building_image(entity, false),
                building_art::building_image(entity, true),
            ],
            current_body_frame: building_art::current_body_frame(
                entity,
                health,
                mission,
                stage,
                object,
                rules,
                at.sim.object_tech_level(object),
            ),
            gate_open_body_frame: gate_stages.and_then(|gate_stages| {
                match at.sim.ext_module_door(entity.stable_id()) {
                    Some(open) => building_art::gate_held_body_frame(
                        health,
                        gate_stages,
                        object.strength,
                        rules.general.condition_yellow,
                        open,
                    ),
                    None => building_art::gate_open_body_frame(
                        entity,
                        health,
                        mission,
                        gate_stages,
                        object.strength,
                        rules.general.condition_yellow,
                        at.binary_frame,
                    ),
                }
            }),
            module_door: at.sim.ext_module_door(entity.stable_id()),
            factory_unload_roof: entity.building_art.factory_unload_roof(),
        })
    }
}

impl Place {
    fn of(
        entity: &GameEntity,
        hot: &crate::sim::entity_store::HotRow,
        pose: &RenderPose,
        at: &Capture<'_>,
    ) -> Self {
        use crate::rules::locomotor_type::LocomotorKind;
        let status = hot.status();
        let attack_target = hot.attack_target().target();
        let sim = at.sim;
        let locomotor = entity.locomotor.as_ref().map(|loco| loco.active_kind());
        let psychically_detected = at.psychic.as_ref().is_some_and(|(viewer, sites)| {
            sim.techno_intent_psychically_detected(
                entity.stable_id(),
                *viewer,
                sites,
                at.cells.as_ref(),
            )
        });
        // Phobos `AirstrikeClass_Fire_SetAirstrike` keeps the marker on every
        // Techno; native execution only steps the tint stage for a Structure,
        // but `GetTintColor` applies the owner's LaserTargetColor to a
        // non-building target too. The marker is authoritative when Phobos is
        // on; a converted old Structure keeps its native Techno+294 link. A
        // nonnull link itself is the native marker, not a manager-target query.
        let airstrike_owner = if entity.category().is_structure() {
            if at.rules.phobos() {
                entity
                    .airstrike_marker()
                    .or_else(|| entity.airstrike_owner())
            } else {
                entity.airstrike_owner()
            }
        } else if at.rules.phobos() {
            entity.airstrike_marker()
        } else {
            None
        };
        Self {
            flight_height: crate::sim::movement::air_movement::queried_flight_height(
                entity,
                status.on_bridge(),
                at.cells.as_ref(),
            ),
            on_drop_pod: entity.category().is_infantry() && entity.ares_drop_pod().is_some(),
            landing_base: crate::sim::movement::air_movement::aircraft_landing_base(
                entity,
                sim.entities(),
                Some((at.rules, sim.interner())),
            ),
            hover_draw_slope: if locomotor == Some(LocomotorKind::Hover) {
                crate::sim::movement::hover::hover_draw_slope(
                    entity,
                    status.on_bridge(),
                    at.cells.as_ref(),
                    pose.angles,
                )
            } else {
                0
            },
            moving: crate::sim::movement::motion_query::is_moving(entity),
            world_z_leptons_off_map: crate::sim::movement::ground_pose::object_world_z_leptons(
                entity,
                status.on_bridge(),
                None,
            ),
            jumpjet_target_facing: attack_target
                .filter(|_| {
                    entity.category().is_infantry() && locomotor == Some(LocomotorKind::Jumpjet)
                })
                .and_then(|target| {
                    crate::sim::movement::turret::facing_toward_target(
                        entity,
                        &target,
                        sim.entities(),
                        sim.terrain_objects(),
                        sim.resolved_terrain(),
                    )
                }),
            psychically_detected,
            // Phobos marks any Techno; a Structure keeps the vanilla marker.
            airstrike_tint_active: airstrike_owner.is_some(),
            // Read only by the DeactivateDim lighting, which runs when Ares plays.
            ares_operated: at.rules.ares() && sim.ares_is_operated(entity.stable_id(), at.rules),
            airstrike_laser_target_color: airstrike_owner
                .map_or(at.rules.general.laser_target_color, |owner| {
                    sim.airstrike_laser_target_color_for_owner(owner, at.rules)
                }),
        }
    }
}

/// What the local player sees of an object.
#[derive(Clone, Copy, Debug)]
pub struct Seen {
    /// `instances::observer_draw_context` for the local player.
    pub observer: ObserverDrawContext,
    /// `GameEntity::visual_character`'s screen answer for that context.
    pub(crate) visual_character: u8,
    /// `GameEntity::is_disguised_to` the local player.
    pub(crate) disguised_to_observer: bool,
    /// `GameEntity::disguise_hides_house_from` the local player.
    pub(crate) disguise_hides_house: bool,
    /// Whether VERA's translucent fog conceals this object from the local
    /// player, captured against live building foundations so rendering beside
    /// a presentation copy never reads the detached entity store.
    pub(crate) translucent_fog_concealed: bool,
}

impl Seen {
    fn of(
        entity: &GameEntity,
        at: &Capture<'_>,
        object: Option<&crate::rules::object_type::ObjectType>,
    ) -> Self {
        let sim = at.sim;
        let rules = at.rules;
        let owner = entity.owner();
        let observer = at
            .owners
            .get(&owner)
            .copied()
            .unwrap_or_else(|| {
                crate::app::presentation::instances::ObserverHouse::read(
                    sim.client_world(),
                    at.player_viewer_id,
                    owner,
                    rules,
                )
            })
            .observe(sim.client_world(), entity, rules, object);
        let visual_character = entity.visual_character(
            sim.entities().cloak(entity.stable_id()),
            observer.cloaking_stages,
            observer.invisible,
            !at.observer_view && entity.seldom.discovery.owned_by_current_house(),
            crate::sim::cloak_disguise::VisualCharacterQuery::screen(
                true,
                observer.observer_present,
                observer.detects_cloak,
                observer.owner_is_mutually_allied,
                observer.is_campaign,
                false,
            ),
        );
        let disguised_to_observer = at.player_viewer_id.is_some_and(|viewer| {
            entity.is_disguised_to(
                viewer,
                Some(sim.fog()),
                Some(sim.house_alliances()),
                sim.interner(),
            )
        });
        let disguise_hides_house = disguised_to_observer
            && entity
                .disguise_house(true, at.player_viewer_id, false)
                .is_none();
        let translucent_fog_concealed = !at.observer_view
            && !observer.owner_is_allied
            && at.player_viewer_id.is_some_and(|viewer| {
                crate::app::match_runtime::tactical_queries::translucent_fog_conceals_hostile_entity(
                    sim,
                    viewer,
                    entity,
                    at.observer_fog_of_war,
                )
            });
        Self {
            observer,
            visual_character,
            disguised_to_observer,
            disguise_hides_house,
            translucent_fog_concealed,
        }
    }
}

impl ObjectRecord {
    fn capture(
        entity: &GameEntity,
        hot: &crate::sim::entity_store::HotRow,
        at: &Capture<'_>,
    ) -> Self {
        let status = hot.status();
        let primary_facing = hot.body_facing().current(at.binary_frame);
        // Freeze the recoil fact here, from the live store column, so the
        // record never reads it again: `par_map` runs this capture in
        // parallel, and `voxel_recoil` is a read-only column read.
        let mut pose = RenderPose::read(
            entity,
            primary_facing,
            status.on_bridge(),
            hot.ion_blast_lift_pixels(),
            at.binary_frame,
            at.options.high_terrain_lift,
            if at.rules.kratos() {
                at.sim.entities().kratos_aircraft_pitch(entity.stable_id())
            } else {
                0.0
            },
            at.sim.entities().voxel_recoil(entity.stable_id()),
            at.sim.entities().rocking_angles_native(entity.stable_id()),
        );
        if at.rules.phobos()
            && entity.is_voxel()
            && let Some(stance) = crate::sim::movement::jumpjet_movement::JumpjetStance::of(
                entity,
                at.cells.as_ref(),
                primary_facing,
                at.binary_frame,
            )
        {
            pose.stand_jumpjet(stance);
        }
        let answers = Answers::of(
            entity,
            at.sim.entities().cloak(entity.stable_id()),
            status,
            hot.health(),
            hot.mission(),
            hot.unit_death_counter(),
            hot.stage(),
        );
        // `object_location` on the live map, which placing, the HUD and the
        // radar all read.
        let location = crate::sim::movement::ground_pose::object_location(
            entity,
            status.on_bridge(),
            at.sim.resolved_terrain(),
        );
        let place = Place::of(entity, hot, &pose, at);
        let object = at.object_type(entity);
        let destination = entity.navigation.nav_com();
        let radar_destination = match destination {
            Some(crate::sim::components::NavTargetRef::Cell { rx, ry })
                if object.is_some_and(|ty| ty.is_directional_radar()) =>
            {
                Some((rx, ry))
            }
            _ => None,
        };
        // Ground units already have their height in this frame. Aircraft
        // can have a flight override even before clearing the height limit.
        let high_flying = (entity.category().is_aircraft()
            || place.flight_height >= crate::util::lepton::HIGH_FLIGHT_THRESHOLD_LEPTONS as i32)
            && at.cells.as_ref().is_some_and(|cells| {
                crate::sim::movement::air_movement::is_high_flying_in_query(
                    entity,
                    status,
                    cells,
                    Some((at.rules, at.sim.interner())),
                )
            });
        if let Some(ty) = object.filter(|ty| ty.flight_weapons.is_some()) {
            pose.flight_tilt = at.sim.flight_tilt(entity.stable_id(), ty, at.rules);
        }
        let mut seen = Seen::of(entity, at, object);
        let details =
            ObjectDetails::capture(entity, hot, at, seen, object, place.psychically_detected);
        // Occupants can arrive before the building changes hands. Conceal the
        // live art on both sides of that handoff, even while the house is empty.
        seen.translucent_fog_concealed |= details
            .structure
            .is_some_and(|art| art.civilian_exterior.is_some());
        let hud = crate::app::presentation::ui_overlays::HudFacts::capture(
            entity,
            status,
            hot.health(),
            at,
            object,
            seen.observer.owner_is_allied,
            location,
        );

        Self {
            id: entity.stable_id(),
            category: entity.category(),
            type_ref: entity.type_ref(),
            owner: entity.owner(),
            is_voxel: entity.is_voxel(),
            on_bridge: status.on_bridge(),
            ion_blast_lift: hot.ion_blast_lift_pixels(),
            position: entity.position,
            primary_facing,
            body_frame_counter: hot.body_frame_counter(),
            unit_firing_counter: hot.unit_firing_counter(),
            unit_death_counter: hot.unit_death_counter(),
            foot_occupation_enabled: hot.foot_occupation_enabled_flag(),
            on_carryall: entity.is_on_carryall(),
            parasite_infested: at
                .sim
                .entities()
                .parasite(entity.stable_id())
                .is_infested(),
            turret_anim_frame: hot.turret_anim_frame(),
            health: hot.health(),
            veterancy: entity.veterancy,
            flashed: hot.flashing().flashed(),
            offline: status.is_offline(),
            repairing: entity.building.repairing.is_on(),
            lifecycle: status.lifecycle(),
            // Raw presence from the store column, not the gated fact.
            in_tube: at
                .sim
                .entities()
                .low_bridge_tube_state(entity.stable_id())
                .is_some(),
            locomotor: entity.locomotor.as_ref().map(|l| l.active_kind()),
            has_destination: destination.is_some(),
            radar_destination,
            radar_jammed: at.rules.ares_form() && entity.seldom.ares.radar_jam.is_jammed(),
            high_flying,
            dying: status.is_dying(),
            last_fire_frame: hot.last_fire_frame(),
            // The frame owns what it draws: the simulation moves on before
            // the frame reaches the screen. Only a Structure holds art.
            building_art: entity.building_art.clone(),
            animation: hot.animation(),
            miner: at.sim.miner(entity.stable_id()).map(|miner| Miner {
                // A miner can keep its harvest flag while stopped on the way to the next ore cell.
                harvesting_at_rest: miner.harvesting()
                    && crate::sim::movement::motion_query::is_moving(entity) == Some(false)
                    && !crate::sim::movement::motion_query::is_moving_now(
                        entity,
                        hot.body_facing(),
                        crate::sim::movement::SpeedRules::new(
                            at.rules,
                            at.sim.interner(),
                            at.sim.houses(),
                        ),
                        at.binary_frame.wrapping_sub(1),
                    )
                    && crate::sim::miner::on_harvest_field(at.sim, at.rules, entity),
            }),
            capture_manager: entity.capture_manager().map(|_| ()),
            warped: entity.temporal().is_warped(),
            berserk: at.sim.entities().berserk_is_active(entity.stable_id()),
            crashing: entity.crash.is_crashing(),
            sinking: entity.sinking().is_active(),
            inside_transport: entity.passenger_role().is_inside_transport(),
            rocking: at.sim.entities().rocking(entity.stable_id()).map(|_| ()),
            mission: Mission::of(&hot.mission()),
            tethered: entity.is_tethered(),
            selected: hot.is_selected(),
            answers,
            place,
            seen,
            hud,
            details,
            radar: {
                let active_tube = at.sim.entities().active_tube(entity.stable_id());
                crate::render::radar::RadarFacts::capture(
                    entity,
                    active_tube,
                    crate::sim::movement::ground_pose::entity_navigation_cell_words(
                        entity,
                        active_tube,
                        at.cells.as_ref().map(|cells| cells.terrain()),
                        Some((at.rules, at.sim.interner())),
                    )
                    .ok(),
                    at.cells.as_ref(),
                    at.binary_frame,
                )
            },
            recoil_extra: at.sim.entities().voxel_recoil_extras(entity.stable_id()),
            pose,
            shp_body_facing: if at.rules.ares() {
                hot.body_facing().current_ares(at.binary_frame)
            } else {
                primary_facing
            },
        }
    }

    pub(crate) fn stable_id(&self) -> u64 {
        self.id
    }

    pub fn category(&self) -> EntityCategory {
        self.category
    }

    pub(crate) fn type_ref(&self) -> InternedId {
        self.type_ref
    }

    pub(crate) fn owner(&self) -> InternedId {
        self.owner
    }

    pub(crate) fn is_voxel(&self) -> bool {
        self.is_voxel
    }

    pub(crate) fn on_bridge(&self) -> bool {
        self.on_bridge
    }

    #[cfg(test)]
    pub(crate) fn set_on_bridge_for_test(&mut self, on_bridge: bool) {
        self.on_bridge = on_bridge;
    }

    pub(crate) fn ion_blast_lift_pixels(&self) -> i8 {
        self.ion_blast_lift
    }

    pub(crate) fn tunnel(&self) -> Option<&crate::sim::movement::tunnel_movement::TunnelRuntime> {
        if let Some(Motion::Tunnel(tunnel)) = &self.details.motion {
            Some(tunnel)
        } else {
            None
        }
    }

    pub fn is_object_alive(&self) -> bool {
        self.lifecycle.object_alive()
    }

    pub fn in_limbo(&self) -> bool {
        self.lifecycle.in_limbo()
    }

    pub(crate) fn is_fully_deployed(&self) -> bool {
        self.answers.is_fully_deployed
    }

    pub(crate) fn unit_deploying(&self) -> bool {
        self.answers.unit_deploying
    }

    pub(crate) fn has_deploy_anim(&self) -> bool {
        self.details.deployment.is_some()
    }

    pub(crate) fn current_turret_index(&self) -> i32 {
        self.answers.current_turret_index
    }

    pub(crate) fn details(&self) -> &ObjectDetails {
        &self.details
    }

    fn civilian_exterior_owner(&self) -> Option<InternedId> {
        self.details.structure.as_ref()?.civilian_exterior
    }

    pub(crate) fn structure_art(&self) -> Option<StructureArt> {
        self.details.structure
    }

    pub(crate) fn first_contact(&self) -> Option<&Contact> {
        self.details.contact0.as_ref()
    }

    pub(crate) fn action_line(&self) -> Option<super::target_lines::SelectedActionLine> {
        self.details.action_line
    }

    pub(crate) fn airstrike_designation(&self) -> Option<AirstrikeDesignation> {
        self.details.airstrike_designation
    }

    pub(crate) fn current_weapon_number(&self) -> i32 {
        self.details.current_weapon_number
    }

    pub(crate) fn is_falling_down(&self) -> bool {
        self.answers.is_falling_down
    }

    pub(crate) fn is_warped_out(&self) -> bool {
        self.answers.is_warped_out
    }

    pub(crate) fn is_warping_in(&self) -> bool {
        self.answers.is_warping_in
    }

    pub(crate) fn construction_stage_value(&self) -> i32 {
        self.answers.stage
    }

    /// A Structure's query (`GameEntity::building_construction_control`);
    /// zero for other objects, which never ask it.
    pub(crate) fn building_construction_control(&self) -> [i32; 3] {
        self.details.construction_control
    }

    pub(crate) fn building_up(&self) -> bool {
        self.answers.building_up
    }

    pub(crate) fn building_down(&self) -> bool {
        self.answers.building_down
    }

    pub(crate) fn in_construction_bstate(&self) -> bool {
        self.answers.in_construction_bstate
    }

    pub(crate) fn infantry_sprite_pose(&self) -> Option<(i32, i32)> {
        Some((self.answers.infantry_doing?, self.answers.stage))
    }

    pub(crate) fn building_online(&self) -> bool {
        self.answers.building_online
    }

    pub(crate) fn driver_killed(&self) -> bool {
        self.answers.driver_killed
    }

    pub(crate) fn is_power_plant_enhancer_active(&self) -> bool {
        self.answers.is_power_plant_enhancer_active
    }

    pub(crate) fn emp_remaining(&self) -> i32 {
        self.answers.emp_remaining
    }

    /// vt+0x37C IsUnderEMP ([`GameEntity::is_under_emp`]).
    pub(crate) fn is_under_emp(&self) -> bool {
        self.answers.is_under_emp
    }

    pub(crate) fn shield<'a>(
        &self,
        rules: &'a crate::rules::ruleset::RuleSet,
    ) -> Option<(&Shield, &'a crate::rules::phobos_shields::ShieldType)> {
        let shield = self.details.shield.as_ref()?;
        Some((shield, rules.shield_type(&shield.name)?))
    }

    /// The simulation module's tint and intensity.
    pub(crate) fn module_tint(&self) -> Option<([u8; 3], f64)> {
        self.details.tint
    }

    /// The type a simulation module draws in place of this object's own.
    pub(crate) fn module_image(&self) -> Option<InternedId> {
        self.details.image
    }

    /// A client module's local look of it.
    pub(crate) fn local_look(&self) -> LocalLook {
        self.details.local_look
    }

    /// What status templates read of it; `None` in a match without
    /// templates.
    pub(crate) fn status(&self) -> Option<&StatusFacts> {
        self.details.status.as_ref()
    }

    pub(crate) fn phobos_attach_effects(&self) -> &crate::sim::attach_effect::AttachEffectList {
        &self.details.attach_effects
    }
}

impl crate::render::locomotor_visual::Placed for ObjectRecord {
    fn placed_position(&self) -> &crate::sim::components::Position {
        &self.position
    }

    fn placed_category(&self) -> EntityCategory {
        self.category
    }
}

impl crate::render::snapshot::SnapshotObject for ObjectRecord {
    fn stable_id(&self) -> u64 {
        self.id
    }
    fn category(&self) -> EntityCategory {
        self.category
    }
    fn owner(&self) -> InternedId {
        self.civilian_exterior_owner().unwrap_or(self.owner)
    }
    fn type_ref(&self) -> InternedId {
        self.type_ref
    }
    fn is_voxel(&self) -> bool {
        self.is_voxel
    }
    fn on_bridge(&self) -> bool {
        self.on_bridge
    }
    fn position(&self) -> &crate::sim::components::Position {
        &self.position
    }
    fn lifecycle(&self) -> &crate::sim::world::ObjectLifecycle {
        &self.lifecycle
    }
    fn disguise(&self) -> Option<&crate::sim::cloak_disguise::DisguiseRuntime> {
        self.details.disguise.as_ref()
    }
    fn cloak_state(&self) -> i32 {
        self.details.cloak.as_ref().map_or(0, |cloak| cloak.state())
    }
    fn cloak_depth(&self) -> i32 {
        self.details
            .cloak
            .as_ref()
            .map_or(0, |cloak| cloak.depth() as i32)
    }
    fn veterancy(&self) -> &crate::sim::combat::veterancy::Veterancy {
        &self.veterancy
    }
    fn sinking(&self) -> bool {
        self.sinking
    }
    fn building_cloak_stage(&self) -> u8 {
        self.answers.building_cloak_stage
    }
    fn is_warped_out(&self) -> bool {
        self.answers.is_warped_out
    }
    fn is_warping_in(&self) -> bool {
        self.answers.is_warping_in
    }
    fn visual_character(&self) -> u8 {
        self.seen.visual_character
    }
    fn center_xy(&self) -> [i32; 2] {
        let center = self.hud.center();
        [center.x, center.y]
    }
    fn screen_position(&self) -> (f32, f32) {
        let [x, y] = self.pose.screen;
        (x, y)
    }
    fn world_z_leptons_off_map(&self) -> i32 {
        self.place.world_z_leptons_off_map
    }
    fn location(&self) -> crate::sim::components::DriveCoord {
        self.hud.location
    }
    fn radar_foundation(&self) -> Option<(u32, u32)> {
        self.hud.foundation()
    }
    fn radar_disguise_house(&self, allied: bool) -> Option<InternedId> {
        self.details.radar_house[usize::from(allied)]
    }
    fn radar_input_cell(&self) -> Option<(i16, i16)> {
        if self.civilian_exterior_owner().is_some() {
            return None;
        }
        self.radar.navigation_cell_words
    }
    fn radar(&self) -> &crate::render::radar::RadarFacts {
        &self.radar
    }
}

impl crate::render::snapshot::SnapshotObjects for PresentationFrame {
    type Object = ObjectRecord;
    fn radar_order(&self) -> &[u64] {
        &self.storage.radar
    }
    fn object(&self, id: u64) -> Option<&ObjectRecord> {
        PresentationFrame::object(self, id)
    }
    fn objects(&self) -> impl Iterator<Item = &ObjectRecord> {
        PresentationFrame::objects(self)
    }
}

/// `GameEntity::mission` as drawing reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mission {
    current: crate::sim::mission::MissionId,
    queued: crate::sim::mission::MissionId,
}

impl Mission {
    fn of(mission: &crate::sim::mission::MissionCom) -> Self {
        Self {
            current: mission.current(),
            queued: mission.queued(),
        }
    }

    pub(crate) fn current(&self) -> crate::sim::mission::MissionId {
        self.current
    }

    pub(crate) fn queued(&self) -> crate::sim::mission::MissionId {
        self.queued
    }

    pub(crate) fn effective(&self) -> crate::sim::mission::MissionId {
        if self.current == crate::sim::mission::MissionId::NONE {
            self.queued
        } else {
            self.current
        }
    }
}

/// The miner record as drawing reads it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Miner {
    harvesting_at_rest: bool,
}

impl Miner {
    /// The miner is at rest on its resource layer in this frame.
    pub(crate) fn is_harvesting_at_rest(self) -> bool {
        self.harvesting_at_rest
    }
}

/// `GameEntity::cloak` as drawing reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Cloak {
    state: i32,
    depth: u32,
}

impl Cloak {
    pub(crate) fn state(&self) -> i32 {
        self.state
    }

    pub(crate) fn depth(&self) -> u32 {
        self.depth
    }
}

/// `Simulation::spawn_manager` as drawing reads it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SpawnManager {
    docked: usize,
}

impl SpawnManager {
    /// `SpawnManagerClass::CountDockedSpawns` (`0x006B7D50`).
    pub(crate) fn count_docked_spawns(&self) -> usize {
        self.docked
    }
}

/// Every stored object's record, for one world state and local player.
#[derive(Debug)]
pub struct PresentationFrame {
    storage: FrameStorage,
    /// Only the actor selected for a motion trace needs its drive path and speed.
    pub(super) traced: Option<(u64, crate::app::match_diagnostics::ActorMotionObservation)>,
    /// The Display members of the world this frame was captured from, filed
    /// by the first read ([`Self::display_members`]): before a tick is lent
    /// (`SimHost::lend`), or by the first draw.
    display_members:
        crate::util::sync::OnceLock<crate::app::presentation::display_members::DisplayMembers>,
    /// The cells captured for the local placement outline, with their owner.
    build_area: Option<BuildArea>,
    /// What the scene's other drawers read of the world's objects
    /// (`frame_scene`).
    pub(crate) scene: crate::app::presentation::frame_scene::SceneFrame,
    /// Whether the current house has psychic detection sites.
    pub(crate) psychic_detection: bool,
    /// Where the records' buildings on high terrain were placed
    /// ([`Self::high_terrain_lift`]).
    high_terrain: HighTerrainLift,
}

/// Only the last reader can return these buffers. All entries are
/// replaced on capture, including those for removed actors and effects.
#[derive(Debug, Default)]
pub(super) struct FrameStorage {
    records: records::Records,
    /// Radar resolves overlapping contacts in the captured turn order.
    radar: Vec<u64>,
    /// Ground sort and attached animations require the original live objects.
    display: NativeDisplayOrder,
    anim_coords: crate::util::lookup_hash::LookupMap<u64, crate::sim::anim_class::AnimWorldCoord>,
}

#[derive(Debug)]
struct BuildArea {
    owner: InternedId,
    cells: Vec<(u16, u16)>,
}

impl BuildArea {
    fn capture(at: &Capture<'_>) -> Option<Self> {
        if !at.options.capture_build_area {
            return None;
        }
        // Placement follows the command house under custom control grants.
        let owner = at
            .sim
            .control_projection()
            .local_command_house()
            .or_else(|| at.sim.session().current_house())?;
        Some(Self {
            owner,
            cells: at.sim.build_area_provider_cells(at.rules, owner),
        })
    }
}

impl PresentationFrame {
    pub(super) fn retire(self: std::sync::Arc<Self>) -> FrameStorage {
        let Some(mut frame) = std::sync::Arc::into_inner(self) else {
            return FrameStorage::default();
        };
        let storage = std::mem::take(&mut frame.storage);
        crate::sim::parallel::drop_on_pool(frame);
        storage
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn capture(
        runtime: &SimRuntime,
        sidebar_types: &crate::app::sidebar_projection::SidebarTypes,
        status_rows: bool,
    ) -> Self {
        let options = FrameOptions {
            status_rows,
            capture_planning: true,
            ..FrameOptions::new(HighTerrainLift::Native)
        };
        Self::capture_into(FrameStorage::default(), runtime, sidebar_types, &options)
    }

    /// Build a complete picture before sharing it with any readers.
    pub(super) fn capture_into(
        previous: FrameStorage,
        runtime: &SimRuntime,
        sidebar_types: &crate::app::sidebar_projection::SidebarTypes,
        options: &FrameOptions,
    ) -> Self {
        let sim = &runtime.simulation;
        let observer_id = sim.session().current_house();
        let observer = observer_id.map(|id| sim.interner().resolve(id));
        let observer_view = sim.session().is_observer_view();
        let player_viewer_id = sim.session().active_player_view_house();
        let observer_fog_of_war =
            player_viewer_id.is_some_and(|viewer| sim.effective_fog_of_war(Some(viewer)));
        let at = Capture {
            rules: &runtime.resources.rules,
            sim,
            binary_frame: sim.session().binary_frame(),
            observer,
            observer_id,
            observer_view,
            player_viewer_id,
            observer_fog_of_war,
            owners: sim
                .houses()
                .order()
                .iter()
                .map(|&owner| {
                    (
                        owner,
                        crate::app::presentation::instances::ObserverHouse::read(
                            sim.client_world(),
                            player_viewer_id,
                            owner,
                            &runtime.resources.rules,
                        ),
                    )
                })
                .collect(),
            sidebar_types,
            options,
            cells: sim
                .resolved_terrain()
                .map(crate::map::resolved_terrain::NativeCellQuery::isolated),
            psychic: player_viewer_id.and_then(|viewer| {
                let sites: Vec<_> = sim
                    .psychic_detection_sites(viewer, &runtime.resources.rules)
                    .collect();
                (!sites.is_empty()).then_some((viewer, sites))
            }),
        };
        let FrameStorage {
            records,
            display,
            mut radar,
            mut anim_coords,
        } = previous;
        let sort = || display.capture(sim, Some(at.rules));
        let ((display_order, records), (anim_coords, radar_order, scene)) =
            crate::sim::parallel::alongside(
                || crate::sim::parallel::alongside(sort, || records.capture(&at)),
                || {
                    radar.clear();
                    radar.extend_from_slice(sim.logic_order());
                    anim_coords.clear();
                    anim_coords.extend(sim.anim_absolute_coords());
                    (
                        anim_coords,
                        radar,
                        crate::app::presentation::frame_scene::SceneFrame::capture(&at),
                    )
                },
            );
        let psychic_detection = at.psychic.is_some();
        Self {
            traced: options.traced_actor.and_then(|id| {
                let actor = sim.entities().get(id)?;
                Some((
                    id,
                    crate::app::match_diagnostics::ActorMotionObservation::read(sim, actor),
                ))
            }),
            storage: FrameStorage {
                records,
                display: display_order,
                radar: radar_order,
                anim_coords,
            },
            display_members: Default::default(),
            build_area: BuildArea::capture(&at),
            scene,
            psychic_detection,
            high_terrain: options.high_terrain_lift,
        }
    }

    /// The Display members of `sim`, filed once for this frame's draws.
    /// `sim` is the world the frame was captured from.
    pub fn display_members(
        &self,
        sim: &Simulation,
    ) -> &crate::app::presentation::display_members::DisplayMembers {
        self.display_members.get_or_init(|| {
            crate::app::presentation::display_members::DisplayMembers::of(self, sim)
        })
    }

    /// The draw order of the world this frame was captured from, for every
    /// draw of it.
    pub(crate) fn display_order(&self) -> &NativeDisplayOrder {
        &self.storage.display
    }

    /// Where this frame placed its buildings on high terrain (`[graphics]
    /// high_terrain_building_lift`, `SimHost`'s from the config): what every
    /// draw placed against the frame's records places them with.
    pub(crate) fn high_terrain_lift(&self) -> HighTerrainLift {
        self.high_terrain
    }

    /// `Simulation::anim_absolute_coord` of anim `id`.
    pub(crate) fn anim_coord(&self, id: u64) -> Option<crate::sim::anim_class::AnimWorldCoord> {
        self.storage.anim_coords.get(&id).copied()
    }

    /// Build-area provider cells captured for `owner`, or an empty slice when
    /// this frame was captured for another local player.
    pub(crate) fn build_area_provider_cells(&self, owner: InternedId) -> &[(u16, u16)] {
        self.build_area
            .as_ref()
            .filter(|area| area.owner == owner)
            .map_or(&[], |area| area.cells.as_slice())
    }

    /// Whether `object` stands for its own sound handles
    /// (`Simulation::object_sound_owner_alive`): an object while it is out of
    /// limbo, else a live terrain object.
    pub(crate) fn sound_object_stands(&self, object: u64) -> bool {
        self.object(object).map_or_else(
            || self.scene.ui.terrain_object_stands(object),
            |record| !record.in_limbo(),
        )
    }
}

impl ObjectRecord {
    /// Whether Tactical's Techno walk (`TacticalClass_Draw`, `0x006D4750..`)
    /// can draw a line for it: a selected object's action line (vt+0x438),
    /// the mind-control links of its own CaptureManager or its controller's
    /// (`CaptureManagerClass::DrawLinks`), its airstrike designation, or its
    /// psychic detection line (`FootClass::DrawPsychicDetectionLine`). An
    /// object with none of these draws nothing there; each line's own tests
    /// still decide for the others.
    fn may_draw_a_line(&self) -> bool {
        self.selected
            || self.capture_manager.is_some()
            || self.hud.controller().is_some()
            || self.airstrike_designation().is_some()
            || self.place.psychically_detected
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PresentationFrame {
    /// The frame of `sim` under `rules`, for a test that draws a world it
    /// built without a `SimHost`.
    pub fn of_test(sim: &Simulation, rules: &crate::rules::ruleset::RuleSet) -> Self {
        Self::of_test_with_status_rows(sim, rules, false)
    }

    /// [`Self::of_test`], capturing VERA's Convenience Help rows when
    /// `status_rows`.
    pub fn of_test_with_status_rows(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        status_rows: bool,
    ) -> Self {
        let mut simulation = sim.clone();
        // A fixture may have interned its objects' names elsewhere: give the
        // world's interner as many names, so capture can resolve their ids.
        let needed = sim
            .entities()
            .values()
            .map(|entity| entity.type_ref().index().max(entity.owner().index()) as usize + 1)
            .max()
            .unwrap_or(0);
        let interner = simulation.interner_mut_for_test();
        while interner.len() < needed {
            let filler = interner.len();
            interner.intern(&format!("TEST-FILLER-{filler}"));
        }
        let types =
            crate::app::sidebar_projection::SidebarTypes::every_rules_type(&simulation, rules);
        let runtime = SimRuntime {
            simulation,
            resources: std::sync::Arc::new(crate::sim::runtime::SimResources::new(rules.clone())),
        };
        Self::capture(&runtime, &types, status_rows)
    }
}

#[cfg(test)]
impl ObjectRecord {
    /// The record of a test-built `entity` alone in an empty world under
    /// empty rules, with no local player, for a test that draws one object
    /// without a world. Ids resolve through the test interner.
    pub(crate) fn of_test(entity: &GameEntity) -> Self {
        Self::of_test_in(
            entity,
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
    }

    /// The record of a test-built `entity` alone in an empty world under
    /// empty rules, with `body_facing` installed in the dense SoA column
    /// before presentation capture.
    pub(crate) fn of_test_with_body_facing(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
    ) -> Self {
        Self::of_test_in_with_body_facing(
            entity,
            body_facing,
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        )
    }

    pub(crate) fn of_test_with_cloak(
        entity: &GameEntity,
        cloak: Option<crate::sim::cloak_disguise::CloakRuntime>,
    ) -> Self {
        Self::capture_with_test_effect(
            entity,
            crate::sim::movement::FacingClass::default(),
            crate::sim::entity_store::HotStatus::default(),
            None,
            &crate::rules::ruleset::RuleSet::empty_for_test(),
            |store, id| store.set_cloak_for_test(id, cloak),
        )
    }

    /// The record of a test-built `entity` alone in an empty world under
    /// empty rules, with `stage_value` and `body_facing` installed in the
    /// dense SoA columns before presentation capture.
    pub(crate) fn of_test_with_stage_and_body_facing(
        entity: &GameEntity,
        stage_value: i32,
        body_facing: crate::sim::movement::FacingClass,
    ) -> Self {
        let mut sim = Simulation::new();
        *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
        let needed = entity.type_ref().index().max(entity.owner().index()) as usize + 1;
        let interner = sim.interner_mut_for_test();
        while interner.len() < needed {
            let filler = interner.len();
            interner.intern(&format!("TEST-FILLER-{filler}"));
        }
        sim.entities_mut_for_test().insert(entity.clone());
        *sim.entities_mut_for_test()
            .body_facing_mut_for_test(entity.stable_id())
            .unwrap() = body_facing;
        sim.entities_mut_for_test()
            .set_native_stage_value_for_test(entity.stable_id(), stage_value);
        PresentationFrame::of_test(&sim, &crate::rules::ruleset::RuleSet::empty_for_test())
            .object(entity.stable_id())
            .cloned()
            .expect("the inserted entity has a record")
    }

    /// Inject a flash countdown into a test record without an `EntityStore`.
    pub(crate) fn with_flashing_frames_for_test(mut self, frames: i32) -> Self {
        self.flashed = frames & 2 != 0;
        self
    }

    /// Inject the simulation module's tint into a test record, as a module
    /// modifier or a local look would capture it.
    pub(crate) fn set_module_tint_for_test(&mut self, tint: Option<([u8; 3], f64)>) {
        self.details.tint = tint;
    }

    pub(crate) fn details_mut_for_test(&mut self) -> &mut ObjectDetails {
        &mut self.details
    }

    /// The record of `sim`'s object `id` under `rules`.
    pub(crate) fn of_test_sim(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        id: u64,
    ) -> Self {
        PresentationFrame::of_test(sim, rules)
            .object(id)
            .cloned()
            .expect("the object has a record")
    }

    /// [`Self::of_test`] on `terrain`'s map under `rules`.
    pub(crate) fn of_test_in(
        entity: &GameEntity,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Self {
        Self::of_test_in_with_body_facing(
            entity,
            crate::sim::movement::FacingClass::default(),
            terrain,
            rules,
        )
    }

    /// [`Self::of_test_in`] with `body_facing` installed in the dense SoA
    /// column before presentation capture.
    pub(crate) fn of_test_in_with_body_facing(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Self {
        Self::of_test_in_with_hot(
            entity,
            body_facing,
            crate::sim::entity_store::HotStatus::default(),
            terrain,
            rules,
        )
    }

    /// [`Self::of_test_in`] with explicit `body_facing` and `status` installed
    /// in the dense SoA columns before presentation capture.
    pub(crate) fn of_test_in_with_hot(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        status: crate::sim::entity_store::HotStatus,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Self {
        Self::capture_with_test_effect(entity, body_facing, status, terrain, rules, |_, _| {})
    }

    fn capture_with_test_effect(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        status: crate::sim::entity_store::HotStatus,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        install: impl FnOnce(&mut crate::sim::entity_store::EntityStore, u64),
    ) -> Self {
        let mut sim = Simulation::new();
        *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
        // A fixture may have interned the entity's names elsewhere: give the
        // world's interner as many names, so capture can resolve its ids.
        let needed = entity.type_ref().index().max(entity.owner().index()) as usize + 1;
        let interner = sim.interner_mut_for_test();
        while interner.len() < needed {
            let filler = interner.len();
            interner.intern(&format!("TEST-FILLER-{filler}"));
        }
        *sim.resolved_terrain_mut_for_test() = terrain.cloned();
        sim.entities_mut_for_test().insert(entity.clone());
        install(sim.entities_mut_for_test(), entity.stable_id());
        *sim.entities_mut_for_test()
            .body_facing_mut_for_test(entity.stable_id())
            .unwrap() = body_facing;
        *sim.entities_mut_for_test()
            .status_mut_for_test(entity.stable_id())
            .unwrap() = status;
        PresentationFrame::of_test(&sim, rules)
            .object(entity.stable_id())
            .cloned()
            .expect("the inserted entity has a record")
    }

    /// [`Self::of_test_in_with_hot`] with `rocking` installed in the
    /// store column (insert-first, then `set_rocking_for_test`) before
    /// presentation capture freezes its angles and presence.
    pub(crate) fn of_test_in_with_hot_and_rocking(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        status: crate::sim::entity_store::HotStatus,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        rocking: crate::sim::rocking::RockingState,
    ) -> Self {
        Self::capture_with_test_effect(entity, body_facing, status, terrain, rules, |store, id| {
            assert!(store.set_rocking_for_test(id, Some(rocking)));
        })
    }

    /// [`Self::of_test`] with `rocking` installed in the store column
    /// before presentation capture, as in
    /// [`Self::of_test_in_with_hot_and_rocking`].
    pub(crate) fn of_test_with_rocking(
        entity: &GameEntity,
        rocking: crate::sim::rocking::RockingState,
    ) -> Self {
        Self::of_test_in_with_hot_and_rocking(
            entity,
            crate::sim::movement::FacingClass::default(),
            crate::sim::entity_store::HotStatus::default(),
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            rocking,
        )
    }

    /// [`Self::of_test_in_with_hot`] with `berserk` installed in the store
    /// column (insert-first, then `set_berserk_for_test`) before
    /// presentation capture freezes it.
    pub(crate) fn of_test_in_with_hot_and_berserk(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        status: crate::sim::entity_store::HotStatus,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        berserk: bool,
    ) -> Self {
        Self::capture_with_test_effect(entity, body_facing, status, terrain, rules, |store, id| {
            let state = crate::sim::combat::BerserkState::for_test(berserk, 0);
            assert!(store.set_berserk_for_test(id, state));
        })
    }

    /// [`Self::of_test_in`] with `berserk` installed in the store column
    /// before presentation capture.
    pub(crate) fn of_test_in_with_berserk(
        entity: &GameEntity,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        berserk: bool,
    ) -> Self {
        Self::of_test_in_with_hot_and_berserk(
            entity,
            crate::sim::movement::FacingClass::default(),
            crate::sim::entity_store::HotStatus::default(),
            terrain,
            rules,
            berserk,
        )
    }

    /// [`Self::of_test`] with `berserk` installed in the store column
    /// before presentation capture.
    pub(crate) fn of_test_with_berserk(entity: &GameEntity, berserk: bool) -> Self {
        Self::of_test_in_with_berserk(
            entity,
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            berserk,
        )
    }

    /// [`Self::of_test_in_with_hot`] with `invulnerability` installed in
    /// the store column (insert-first, then `set_invulnerability_for_test`)
    /// before presentation capture freezes it.
    pub(crate) fn of_test_in_with_hot_and_invulnerability(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        status: crate::sim::entity_store::HotStatus,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        invulnerability: Option<crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    ) -> Self {
        Self::capture_with_test_effect(entity, body_facing, status, terrain, rules, |store, id| {
            assert!(store.set_invulnerability_for_test(id, invulnerability));
        })
    }

    /// [`Self::of_test_in`] with `invulnerability` installed in the store
    /// column before presentation capture.
    pub(crate) fn of_test_in_with_invulnerability(
        entity: &GameEntity,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        invulnerability: Option<crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    ) -> Self {
        Self::of_test_in_with_hot_and_invulnerability(
            entity,
            crate::sim::movement::FacingClass::default(),
            crate::sim::entity_store::HotStatus::default(),
            terrain,
            rules,
            invulnerability,
        )
    }

    /// [`Self::of_test`] with `invulnerability` installed in the store
    /// column before presentation capture.
    pub(crate) fn of_test_with_invulnerability(
        entity: &GameEntity,
        invulnerability: Option<crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    ) -> Self {
        Self::of_test_in_with_invulnerability(
            entity,
            None,
            crate::rules::ruleset::RuleSet::empty_for_test(),
            invulnerability,
        )
    }

    /// [`Self::of_test_in_with_hot_and_berserk`] with `invulnerability`
    /// installed in the store column as well.
    pub(crate) fn of_test_in_with_hot_and_berserk_and_invulnerability(
        entity: &GameEntity,
        body_facing: crate::sim::movement::FacingClass,
        status: crate::sim::entity_store::HotStatus,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        berserk: bool,
        invulnerability: Option<crate::sim::superweapon::invulnerability::InvulnerabilityState>,
    ) -> Self {
        Self::capture_with_test_effect(entity, body_facing, status, terrain, rules, |store, id| {
            let state = crate::sim::combat::BerserkState::for_test(berserk, 0);
            assert!(store.set_berserk_for_test(id, state));
            assert!(store.set_invulnerability_for_test(id, invulnerability));
        })
    }

    /// [`Self::of_test_in`] with an explicit [`crate::sim::entity_store::HotRow`]
    /// installed in the dense SoA columns before presentation capture.
    pub(crate) fn of_test_in_with_row(
        entity: &GameEntity,
        hot: crate::sim::entity_store::HotRow,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Self {
        let mut sim = Simulation::new();
        *sim.interner_mut_for_test() = crate::sim::intern::test_interner();
        let needed = entity.type_ref().index().max(entity.owner().index()) as usize + 1;
        let interner = sim.interner_mut_for_test();
        while interner.len() < needed {
            let filler = interner.len();
            interner.intern(&format!("TEST-FILLER-{filler}"));
        }
        *sim.resolved_terrain_mut_for_test() = terrain.cloned();
        sim.entities_mut_for_test()
            .insert_with_hot_for_test(entity.clone(), hot);
        PresentationFrame::of_test(&sim, rules)
            .object(entity.stable_id())
            .cloned()
            .expect("the inserted entity has a record")
    }
}

#[cfg(all(test, tests_app_presentation))]
#[path = "frame_tests.rs"]
mod tests;

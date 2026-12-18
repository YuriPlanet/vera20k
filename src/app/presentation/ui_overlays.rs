//! UI overlay instance builders — status bars, software cursor.
//!
//! Split from the presentation render path. Part of the app layer — may depend on everything.

use crate::app::PlatformState;
use crate::app::input::cursor::{CursorTargets, cursor_id_for_feedback};
use crate::app::input::entity_pick::HoverObject;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::app::presentation::instances::in_view;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::world::{PresentationMatch, PresentationMatchMut};
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::types::{CursorId, HoverTargetKind, SoftwareCursorSequence};
use crate::assets::csf_file::{CsfArg, format_csf};
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseColorMap;
use crate::render::batch::{BatchTexture, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::rules::house_colors::{HouseColorRamps, NO_REMAP};
use crate::rules::ruleset::RuleSet;
use crate::sim::components::{DriveCoord, Position};
use crate::sim::self_heal::{SelfHealArm, gain_arm, has_positive_contributor};
use crate::ui::game_screen::GameScreen;
use crate::ui::main_menu_dialogs::options::HealthBarMode;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};

/// What the HUD drawers (status strips, group and building labels, radial
/// rings, mind-control links, digital displays) read of the world beside
/// an object, captured into its presentation record (`presentation::frame`)
/// for the frame's local player by the functions a draw used to call.
#[derive(Clone, Debug)]
pub(crate) struct HudFacts {
    /// `ground_pose::object_location` on the live map.
    pub(crate) location: DriveCoord,
    empty_slots: EmptyPassengerSlots,
    /// What few objects have; `None` for an object with none of it.
    more: Option<Box<HudMore>>,
}

/// What the HUD reads of a Structure.
#[derive(Clone, Copy, Debug)]
struct StructureHud {
    center: [i32; 2],
    /// `ObjectType::building_sensor_range` with its current weapon
    /// (`combat_weapon::current_weapon`): its radial ring's range.
    sensor_range: i32,
    /// Its stamped footprint in cells, shared with the radar.
    foundation: (u16, u16),
    /// `GameEntity::ares_toggled_off`.
    toggled_off: bool,
    /// `GameEntity::shows_production_to` the local player.
    shows_production_to_observer: bool,
}

#[derive(Clone, Debug, Default)]
struct HudMore {
    structure: Option<StructureHud>,
    /// A building's rally destination. Its line starts at the captured `get_coords`.
    rally_target: Option<DriveCoord>,
    /// Scale pips that depend on individual passengers, occupants or other slot contents.
    scale_pips: Vec<ScalePipDraw>,
    /// Insignia can select by count or by size, even on a disguised unit.
    passenger_count: i32,
    passenger_size: i32,
    /// `MindControlLink::controller`.
    controller: Option<u64>,
    /// `ObjectType::ares_techno_radial_radius` of an online non-Building
    /// whose type has a radial indicator, in an Ares game; 0 otherwise.
    radial_radius: i32,
    /// `Simulation::capture_link_coordinates`, for a capture manager.
    capture_links: Vec<crate::sim::capture_manager::CaptureLinkCoordinates>,
    bomb: Option<HudBomb>,
    /// `sim::digital_display::values_for_display` for the local player, one
    /// per `RuleSet::digital_display_indices` entry of its type.
    digital_values: Vec<Option<(i32, i32)>>,
    /// VERA's Super Weapon Building Timers: the countdown lines this building
    /// draws, one per Super its type provides that its House charges. Captured
    /// with the frame so the label never reads the live simulation while a
    /// frame is being drawn; empty for anything but such a Structure.
    super_charges: Vec<crate::sim::superweapon::SuperChargeLine>,
    /// VERA's convenience status facts ([VERA] ConvenienceHelp): reload and
    /// building repair, captured from frozen sim facts so the draw pass
    /// reads no live simulation, and formatted when drawn.
    info: StatusInfo,
}

impl HudMore {
    fn is_empty(&self) -> bool {
        self.structure.is_none()
            && self.rally_target.is_none()
            && self.scale_pips.is_empty()
            && self.passenger_count == 0
            && self.passenger_size == 0
            && self.controller.is_none()
            && self.radial_radius == 0
            && self.capture_links.is_empty()
            && self.bomb.is_none()
            && self.digital_values.is_empty()
            && self.super_charges.is_empty()
            && self.info.is_empty()
    }
}

/// What the bomb clock reads of a carrier's bomb.
#[derive(Clone, Debug)]
struct HudBomb {
    /// `Simulation::bomb_seen_by` the local player.
    seen_by_observer: bool,
    /// `Simulation::bomb_clock_frame`; stock GetClockFrame reads no frame
    /// count.
    clock_frame: Option<i32>,
    /// `Simulation::bomb_clock`, which the Ares frame asks with its image's
    /// frame count.
    clock: Option<crate::sim::bomb::BombClock>,
    /// `Simulation::bomb_images`.
    images: Vec<String>,
}

impl HudBomb {
    /// `Simulation::bomb_clock_frame` at `binary_frame`, the captured one,
    /// over an image of `frames` frames. `ares_form` is the game's
    /// `RuleSet::ares_form`, which `Simulation::bomb_clock_frame` reads.
    fn clock_frame(&self, binary_frame: i32, frames: usize, ares_form: bool) -> Option<i32> {
        if ares_form {
            self.clock?.frame(binary_frame, frames)
        } else {
            self.clock_frame
        }
    }
}

impl HudFacts {
    /// `location` is `ground_pose::object_location` on the live map.
    pub(crate) fn capture(
        entity: &crate::sim::game_entity::GameEntity,
        status: crate::sim::entity_store::HotStatus,
        health: crate::sim::combat::Health,
        at: &crate::app::presentation::frame::Capture<'_>,
        object: Option<&crate::rules::object_type::ObjectType>,
        allied: bool,
        location: DriveCoord,
    ) -> Self {
        let sim = at.sim;
        let rules = at.rules;
        let id = entity.stable_id();
        let structure = (entity.category() == EntityCategory::Structure).then(|| StructureHud {
            center: crate::sim::movement::ground_pose::object_center_xy(entity),
            sensor_range: object.map_or(0, |object| {
                object.building_sensor_range(
                    entity.gap_supercharged(),
                    crate::sim::combat::combat_weapon::current_weapon(
                        entity,
                        object,
                        sim.entities(),
                        rules,
                        sim.interner(),
                    )
                    .map(|weapon| weapon.range_leptons),
                    rules.ares(),
                    rules.npatch_fixes(),
                )
            }),
            foundation: entity.seldom.type_facts.foundation().dimensions(),
            toggled_off: entity.ares_toggled_off(),
            shows_production_to_observer: at
                .observer_id
                .is_some_and(|viewer| entity.shows_production_to(viewer)),
        });
        let pips = scale_pip_rows(sim, entity, object, rules);
        let cargo = entity.passenger_role().cargo();
        let more = HudMore {
            structure,
            passenger_count: cargo.map_or(0, |cargo| cargo.count() as i32),
            passenger_size: cargo.map_or(0, |cargo| cargo.total_size()),
            rally_target: at.cells.as_ref().and_then(|cells| {
                crate::app::presentation::target_lines::rally_target(entity, sim, cells)
            }),
            scale_pips: pips.individual,
            controller: entity.seldom.mind_control.controller(),
            // Ares ObjectClass_DrawRadialIndicator (10049A70, hook
            // 0x0041BE80; the stock body is empty and Buildings override
            // it): a Deactivated Techno draws none.
            radial_radius: object
                .filter(|object| {
                    rules.ares()
                        && entity.category() != EntityCategory::Structure
                        && object.has_radial_indicator()
                        && !status.is_offline()
                })
                .map_or(0, |object| {
                    object.ares_techno_radial_radius(
                        crate::sim::combat::combat_weapon::current_weapon(
                            entity,
                            object,
                            sim.entities(),
                            rules,
                            sim.interner(),
                        )
                        .map(|weapon| weapon.range_leptons),
                    )
                }),
            capture_links: if entity.capture_manager().is_some() {
                sim.capture_link_coordinates(id, rules)
            } else if rules.npatch_fixes() && cargo.is_some() {
                sim.selected_capture_link_coordinates(id, rules)
            } else {
                Vec::new()
            },
            bomb: sim.has_bomb(id).then(|| HudBomb {
                seen_by_observer: at
                    .observer_id
                    .is_some_and(|viewer| sim.bomb_seen_by(id, viewer)),
                clock_frame: sim.bomb_clock_frame(id, rules, 0),
                clock: sim.bomb_clock(id, rules),
                // Owned, as the frame outlives this tick; only a bombed object
                // holds any.
                images: sim.bomb_images(id, rules).to_vec(),
            }),
            digital_values: if rules.phobos() {
                object
                    .filter(|object| !object.digital_display_disable())
                    .map_or_else(Vec::new, |object| {
                        rules
                            .digital_display_indices(object)
                            .map(|index| {
                                let display = &rules.digital_display_types().types()[index];
                                crate::sim::digital_display::values_for_display(
                                    sim,
                                    entity,
                                    object,
                                    rules,
                                    display.info_type,
                                    display.info_index,
                                    at.player_viewer_id,
                                )
                            })
                            .collect()
                    })
            } else {
                Vec::new()
            },
            // A tick's worth of countdowns, read here rather than at draw time:
            // the label is per-frame text like DrawExtraInfo's, and the
            // simulation may move on before the frame reaches the screen.
            super_charges: if entity.category() == EntityCategory::Structure {
                crate::sim::superweapon::building_super_charges(sim, rules, id)
            } else {
                Vec::new()
            },
            // Convenience Help's rows: captured only while it is on, and only
            // for the observer's and its allies' objects, which alone draw them.
            info: if at.options.status_rows && (at.observer_view || allied) {
                StatusInfo::capture(entity, health, object, rules, at.binary_frame)
            } else {
                StatusInfo::default()
            },
        };
        Self {
            location,
            empty_slots: pips.empty_slots,
            more: (!more.is_empty()).then(|| Box::new(more)),
        }
    }

    /// Only buildings have a foundation offset from their location.
    pub(crate) fn center(&self) -> DriveCoord {
        match self.structure() {
            Some(StructureHud { center: [x, y], .. }) => DriveCoord {
                x,
                y,
                ..self.location
            },
            None => self.location,
        }
    }

    fn structure(&self) -> Option<StructureHud> {
        self.more()?.structure
    }

    fn more(&self) -> Option<&HudMore> {
        self.more.as_deref()
    }

    pub(crate) fn rally_target(&self) -> Option<DriveCoord> {
        self.more()?.rally_target
    }

    /// The object that mind-controls it.
    pub(crate) fn controller(&self) -> Option<u64> {
        self.more().and_then(|more| more.controller)
    }

    /// Its capture manager's link coordinates.
    pub(crate) fn capture_links(&self) -> &[crate::sim::capture_manager::CaptureLinkCoordinates] {
        self.more().map_or(&[], |more| &more.capture_links)
    }

    /// The Ares radial-ring radius in cells of an object that is no
    /// Structure; 0 when it draws none.
    pub(crate) fn ares_radial_radius(&self) -> i32 {
        self.more().map_or(0, |more| more.radial_radius)
    }

    /// A Structure's radial-ring range; 0 for other objects.
    pub(crate) fn sensor_range(&self) -> i32 {
        self.structure()
            .map_or(0, |structure| structure.sensor_range)
    }

    /// Width and height in cells for structures only.
    pub(super) fn foundation(&self) -> Option<(u32, u32)> {
        let (w, h) = self.structure()?.foundation;
        Some((u32::from(w), u32::from(h)))
    }

    fn foundation_leptons(&self) -> [i32; 2] {
        let (w, h) = self.foundation().unwrap_or_default();
        [w as i32 * 256, h as i32 * 256]
    }

    fn bomb(&self) -> Option<&HudBomb> {
        self.more().and_then(|more| more.bomb.as_ref())
    }

    /// Its digital displays' values, in `digital_display_indices` order.
    pub(crate) fn digital_values(&self) -> &[Option<(i32, i32)>] {
        self.more().map_or(&[], |more| &more.digital_values)
    }

    /// VERA's Super Weapon Building Timers: the Super countdowns this
    /// Structure draws, in its type's order.
    pub(crate) fn super_charges(&self) -> &[crate::sim::superweapon::SuperChargeLine] {
        self.more().map_or(&[], |more| &more.super_charges)
    }

    /// VERA's detailed status lines, formatted from the captured facts.
    pub(crate) fn has_info(&self) -> bool {
        self.more().is_some_and(|more| !more.info.is_empty())
    }

    pub(crate) fn info_lines(&self) -> impl Iterator<Item = String> {
        self.more()
            .map_or_else(StatusInfo::default, |more| more.info)
            .lines()
    }

    fn toggled_off(&self) -> bool {
        self.structure()
            .is_some_and(|structure| structure.toggled_off)
    }

    fn shows_production_to_observer(&self) -> bool {
        self.structure()
            .is_some_and(|structure| structure.shows_production_to_observer)
    }
}

/// VERA's convenience help status facts of an object, captured from
/// frozen sim facts (`HudFacts::capture`) so the draw pass never reads live
/// state; the draw formats them ([`Self::lines`]). Every number comes from
/// the object's own sim fields plus Rules; nothing writes back.
///
/// Two kinds are enabled here, both single-entity facts:
/// - ammo reload: the Techno's reload clock while a magazine is incomplete;
/// - building repair: what the repair still needs, as its owner
///   (`production_repair::repair_remaining`) counts it.
/// Unit repair is depot-side (its progress lives on the servicing Building,
/// keyed by radio contact) and is intentionally not shown here: the unit has
/// no reliable single owning repair clock to report.
#[derive(Clone, Copy, Debug, Default)]
struct StatusInfo {
    /// Whole seconds left on the reload clock of a magazine that is not full.
    reload_seconds: Option<i32>,
    /// Whole seconds and credits the running repair still needs.
    repair: Option<(i32, i32)>,
}

impl StatusInfo {
    fn capture(
        entity: &crate::sim::game_entity::GameEntity,
        health: crate::sim::combat::Health,
        object: Option<&crate::rules::object_type::ObjectType>,
        rules: &RuleSet,
        frame: u32,
    ) -> Self {
        use crate::app::presentation::super_timers::FRAMES_PER_SECOND;
        let Some(object) = object else {
            return Self::default();
        };
        // Ammo reload: only a Techno with a limited magazine that is not full
        // and whose reload clock is actually running. Mirrors
        // DigitalInfoType::Reload.
        let ammo = entity.ammo().map_or(0, |ammo| ammo.current());
        let reload_seconds = (object.ammo > 0 && ammo < object.ammo)
            .then(|| entity.ammo_reload_timer().remaining(frame as i32))
            .filter(|&remaining| remaining > 0)
            .map(|remaining| remaining / FRAMES_PER_SECOND);
        // Building repair: the repair's own owner answers what is left.
        let repair = (entity.category() == EntityCategory::Structure)
            .then(|| crate::sim::production::repair_remaining(entity, health, object, rules, frame))
            .flatten()
            .map(|(frames, cost)| (frames / FRAMES_PER_SECOND, cost));
        Self {
            reload_seconds,
            repair,
        }
    }

    fn is_empty(&self) -> bool {
        self.reload_seconds.is_none() && self.repair.is_none()
    }

    /// The localized rows: the reload's, then the repair's.
    fn lines(self) -> impl Iterator<Item = String> {
        use crate::app::presentation::super_timers::time_text;
        let reload = self.reload_seconds.and_then(|seconds| {
            let template = crate::i18n::find("VERA:InfoReload")?;
            let time = time_text(seconds);
            Some(crate::i18n::fill(&template, &[("time", &time)]))
        });
        let repair = self.repair.and_then(|(seconds, cost)| {
            let template = crate::i18n::find("VERA:InfoBuildingRepair")?;
            let time = time_text(seconds);
            Some(crate::i18n::fill(
                &template,
                &[("time", &time), ("cost", &cost)],
            ))
        });
        reload.into_iter().chain(repair)
    }
}

/// Authentic pip counts for unit health bars.
const UNIT_PIPS_VEHICLE: u32 = 17; // vehicles + aircraft
const UNIT_PIPS_INFANTRY: u32 = 8;

use crate::app::presentation::health_templates::{self, HealthBand, HealthClass, Mark};

/// The object under the cursor whose health bar the original draws on hover,
/// for either Techno health branch, from the frame's cursor `hover`
/// ([`CursorTargets::hover`]).
///
/// The per-object overlay pass calls the health-bar slot from exactly two arms:
/// the object is selected, or the object carries the cursor's hover flag and is
/// *not* selected. The hover flag is set from the cursor's resolved action
/// target, so a shrouded enemy — which is never an action target — is excluded.
///
/// RESIDUAL: the hover byte (Techno+0x431) is saved with the object, so after
/// a load native shows the bar of the object hovered at save time until the
/// next hover update; VERA keeps hover out of the save and starts with none.
pub fn health_hover_target(hover: Option<HoverObject>) -> Option<u64> {
    let hover = hover?.techno()?;
    match hover.kind {
        HoverTargetKind::FriendlyStructure
        | HoverTargetKind::EnemyStructure
        | HoverTargetKind::FriendlyUnit
        | HoverTargetKind::EnemyUnit => Some(hover.stable_id),
        HoverTargetKind::HiddenEnemy => None,
    }
}

/// Whether a status-producing object draws its bracket background and pips.
///
/// Two separate rules in the original, and damage is not part of either. The
/// health bar itself is drawn when the object is selected *or* hovered, while
/// the PIPBRD bracket behind it is drawn only when the object is selected — so
/// a hovered-but-unselected unit shows a bare pip strip with no bracket, and an
/// unselected, unhovered unit shows nothing however badly damaged it is.
///
/// Returns `(draw_bracket_background, draw_health_pips)`.
pub(crate) fn status_visibility(selected: bool, hovered: bool) -> (bool, bool) {
    (selected, selected || hovered)
}

/// VERA `[VERA] HealthBars=`: does mode 1 or 2 add this object's strip beyond
/// gamemd's selected/hovered pair? Mode 1 adds every object the local player
/// can see, mode 2 only those below full health (`full` is
/// [`crate::sim::combat::Health::is_full`]). The result joins the hover arm of
/// [`health_strip_visibility`], so each mode keeps the native strips and the
/// native disguise test.
///
/// The reveal gate is not optional: the strip's PIPS fills use the 600
/// material, which reads no A, so the shroud plane that blacks out an
/// unexplored body leaves its pips alone. `render::shroud_buffer::cell_fill`
/// blacks out unrevealed and hostile-gap-covered cells for every house alike,
/// so the strip asks that same cell owner; under the `FogOfWar` game option
/// it also needs current sight, as the bodies' fog does. With no local player
/// the shroud plane is not built and every body shows, so every strip does.
/// Neutral/Special (`MultiplayPassive=`) get no automatic strip; they are
/// scenery, not one of the players' objects.
fn health_strip_widened(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    mode: HealthBarMode,
    full: bool,
    player: Option<crate::sim::intern::InternedId>,
    ignore_visibility: bool,
) -> bool {
    let wanted = match mode {
        HealthBarMode::Vanilla => false,
        HealthBarMode::Always => true,
        HealthBarMode::AlwaysExceptFull => !full,
    };
    if !wanted {
        return false;
    }
    if ignore_visibility {
        return true;
    }
    if sim
        .houses()
        .get(&entity.owner())
        .is_some_and(|house| house.multiplay_passive())
    {
        return false;
    }
    let Some(viewer) = player else {
        return true;
    };
    sim.fog().shows_objects_to(
        viewer,
        entity.position.rx(),
        entity.position.ry(),
        sim.requires_local_sight(viewer),
        sim.resolved_terrain(),
    )
}

/// Health-bar admission shared by building pips, mobile pips and their extras.
///
/// Steam gamemd: Tactical6D907E/6D9111 marks a Display member for
/// Extras before drawing its body; 6D95D2..6D9789 dispatches that later sweep.
/// Techno6F5E27/6F5E37..6F5E87 then admits selected / ordinary hovered objects
/// to health-bar slot+44C (6F64A0). Neither arm retests the raw anchor's shroud
/// or discovery+41B. Hover already passed ProcessClickCoords' projected query.
/// Reuse the body admission owner for lifecycle/cloak instead of adding another
/// fog interpretation here. Native dispatch controls: health_hover.json.
/// `ares` is the game's `RuleSet::ares` ([`health_strip_visibility`]).
#[cfg(any(test, feature = "test-support"))]
pub fn health_bar_drawable(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_id: Option<u64>,
    local_owner: Option<&str>,
    ares: bool,
) -> bool {
    health_bar_drawable_with_permanent(sim, entity, hovered_id, local_owner, false, ares)
}

/// [`health_bar_drawable`] with Phobos' `HealthBar.Permanent=` admission: an
/// idle object keeps its health bar and digital displays.
pub(crate) fn health_bar_drawable_with_permanent(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_id: Option<u64>,
    local_owner: Option<&str>,
    permanent: bool,
    ares: bool,
) -> bool {
    let player = local_owner.and_then(|owner| sim.interner().get(owner));
    health_bar_drawable_for(sim, entity, hovered_id, player, permanent, ares)
}

/// [`health_bar_drawable`] for the local player's interned id `player`.
fn health_bar_drawable_for(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_id: Option<u64>,
    player: Option<crate::sim::intern::InternedId>,
    permanent: bool,
    ares: bool,
) -> bool {
    let (_, draw_pips) =
        health_strip_visibility(sim, entity, hovered_id, player, false, permanent, ares);
    draw_pips && admitted_techno_observer(sim, entity, player).is_some()
}

/// DrawExtras' health dispatch: [`status_visibility`], except that a hovered,
/// unselected object disguised to the player with no house behind it draws no
/// bar (`0x006F5E37..0x006F5E87`: +C8, then +D0(1) NULL), as for an enemy
/// Mirage worn as terrain. `widened` ([`health_strip_widened`]) counts as
/// hovered, so VERA's modes cannot give that Mirage away either. `permanent`
/// is Phobos' `HealthBar.Permanent=`, which keeps the bar on while idle.
fn health_strip_visibility(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_id: Option<u64>,
    player: Option<crate::sim::intern::InternedId>,
    widened: bool,
    permanent: bool,
    ares: bool,
) -> (bool, bool) {
    let selected = entity.selected;
    // Ares TechnoClass_DrawExtras_Submerged10048350 (hook6F5388) also
    // treats an object below the surface (IsSurfaced5F6C10: GetHeight >
    // -20) whose cell the player senses as selected here, when Ares plays.
    let selected = if ares {
        selected
            || (entity.category() != crate::map::entities::EntityCategory::Aircraft
                && entity.place.flight_height <= -20
                && (sim.session().is_observer_view()
                    || player.is_some_and(|player| {
                        sim.fog().has_sensor_for_house(
                            player,
                            entity.position.rx(),
                            entity.position.ry(),
                        )
                    })))
    } else {
        selected
    };
    // `player` is the frame's local player, whom `seen` answers for.
    let hovered = (widened || hovered_id == Some(entity.stable_id()))
        && (selected || !(player.is_some() && entity.seen.disguise_hides_house));
    // Phobos' permanent hook still refuses a shrouded coordinate
    // (`Hooks.Pips.cpp:28..31`, `!MapClass::IsLocationShrouded`). It tests the
    // shroud, not current sight, so reveal-only cells keep the bar under fog.
    let permanent = permanent
        && player.is_none_or(|player| {
            sim.fog().shows_objects_to(
                player,
                entity.position.rx(),
                entity.position.ry(),
                false,
                sim.resolved_terrain(),
            )
        });
    status_visibility(selected, hovered || permanent)
}

/// A building's health-bar geometry. BuildingType464AF0 owns Foundation*256
/// and fixed ART Height*104; 6F6536/656E project local offsets through
/// Tactical6D1F10, without the absolute projection's camera or +15 world-row
/// origin. Phobos's building select bracket starts from the same points.
pub(crate) struct BuildingBarGeometry {
    /// The projected foundation edge at Z=0 (6F659E).
    pub(crate) edge: (i32, i32),
    /// `edge.1` raised by the ART height.
    pub(crate) upper_y: i32,
    /// Both upper projections carry the same Z; it cancels in 6F65BC..CF.
    pub(crate) num_pips: i32,
    /// Fixed ART Height*104, in leptons.
    pub(crate) height_leptons: i32,
}

impl BuildingBarGeometry {
    pub(crate) fn new(rules: &RuleSet, object: &crate::rules::object_type::ObjectType) -> Self {
        let [width, height, z] = rules.building_dimensions(object);
        let left = (width - width / 2).wrapping_neg();
        let back = height - height / 2;
        let (ax, ay) = crate::util::lepton::project_absolute_lepton_xy(left, back);
        let (_, by) = crate::util::lepton::project_absolute_lepton_xy(left, back.wrapping_neg());
        Self {
            edge: (ax, ay),
            upper_y: ay - crate::util::native_x87::adjust_for_z_standard(z),
            num_pips: (ay - by) / 2,
            height_leptons: z,
        }
    }

    /// The first health pip at screen point `(sx, sy)`, which is also Phobos's
    /// building select-bracket Top anchor.
    pub(crate) fn first_pip(&self, sx: f32, sy: f32) -> (f32, f32) {
        (
            sx + (self.edge.0 + 4 * self.num_pips + 3) as f32,
            sy + (self.upper_y + 4 - 2 * self.num_pips) as f32,
        )
    }
}

/// Phobos `TechnoExt::GetFootSelectBracketPosition`'s rectangle at screen
/// point `(sx, sy)`: the 8-pip Infantry or 17-pip mobile bracket, as
/// `[x, y, width, height]`.
pub(crate) fn foot_select_bracket(sx: f32, sy: f32, infantry: bool) -> [f32; 4] {
    let length = (if infantry {
        UNIT_PIPS_INFANTRY
    } else {
        UNIT_PIPS_VEHICLE
    }) as f32;
    let nudge = if infantry { 1.0 } else { 0.0 };
    [
        sx - length + nudge + 1.0,
        sy - 28.0 + nudge,
        length * 2.0,
        length * 3.0,
    ]
}

/// Whether `entity`'s upgrade symbols draw: a drawn object (the rank
/// insignia's admission) that is not sinking, in a transport or tube,
/// cloaked from or disguised to the local player, and is that player's own
/// or in its sight (`FogState::shows_objects_to`, as [`module_status_anchor`]
/// asks), so the symbols never show more than the screen does.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn upgrade_symbols_admitted(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    local_owner: Option<&str>,
    ignore_visibility: bool,
) -> bool {
    let observer_view = sim.session().is_observer_view();
    let local_owner_id = (!observer_view)
        .then(|| local_owner.and_then(|name| sim.interner().get(name)))
        .flatten();
    if entity.sinking
        || entity.inside_transport
        || entity.in_tube
        || entity.seen.visual_character == 5
        || (local_owner_id.is_some() && entity.seen.disguised_to_observer)
        || admitted_techno_observer(sim, entity, local_owner_id).is_none()
    {
        return false;
    }
    local_owner_id
        .filter(|viewer| !ignore_visibility && !observer_view && *viewer != entity.owner())
        .is_none_or(|viewer| {
            sim.fog().shows_objects_to(
                viewer,
                entity.position.rx(),
                entity.position.ry(),
                sim.requires_local_sight(viewer),
                sim.resolved_terrain(),
            )
        })
}

/// Retained Display membership and the shared tactical draw admission.
/// Return the already derived observer facts for native Extras queries.
/// `local_owner_id` is the frame's local player.
fn admitted_techno_observer(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    local_owner_id: Option<crate::sim::intern::InternedId>,
) -> Option<crate::render::draw_state::ObserverDrawContext> {
    sim.display_layers().layer_of(entity.stable_id())?;
    // `observer_draw_context` for the frame's local player.
    let observer = entity.seen.observer;
    crate::app::presentation::instances::tactical_entity_admission(
        crate::app::presentation::instances::TacticalEntityPurpose::Extras,
        entity,
        local_owner_id,
        sim.fog(),
        sim.session().is_observer_view() || sim.viewer_is_defeated(local_owner_id),
        sim.session().binary_frame(),
        0,
        observer,
    )?;
    Some(observer)
}

/// VERA module status templates (`ui_modules::status`): where an object's
/// templates draw from, for an object the local player sees, else `None`.
/// The anchor is where the original's health bar starts: a building's first
/// health pip ([`BuildingBarGeometry::first_pip`]), a mobile's draw point
/// lowered by its `PixelSelectionBracketDelta=`. An object counts when it
/// is drawn ([`admitted_techno_observer`]), not sinking or in a transport,
/// and is the player's own or in its sight (`FogState::shows_objects_to`),
/// so a template never shows more than the screen does; one disguised to the
/// player counts as what it wears (`ui_modules::field`). Without a local
/// player every drawn object counts.
pub(crate) fn module_status_anchor(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: Option<&RuleSet>,
    player: Option<crate::sim::intern::InternedId>,
    ignore_visibility: bool,
) -> Option<(f32, f32)> {
    if entity.sinking
        || entity.inside_transport
        || entity.in_tube
        || entity
            .structure_art()
            .is_some_and(|art| art.invisible_in_game)
    {
        return None;
    }
    let visible_type = if entity.seen.disguised_to_observer {
        let worn = entity.details().disguise.as_ref()?;
        worn.house()?;
        worn.type_id()?
    } else {
        entity.type_ref()
    };
    let observer_view = sim.session().is_observer_view();
    admitted_techno_observer(sim, entity, (!observer_view).then_some(player).flatten())?;
    if let Some(viewer) = player
        .filter(|viewer| !ignore_visibility && !observer_view && *viewer != entity.owner())
    {
        if !sim.fog().shows_objects_to(
            viewer,
            entity.position.rx(),
            entity.position.ry(),
            sim.requires_local_sight(viewer),
            sim.resolved_terrain(),
        ) {
            return None;
        }
    }
    let coord = entity.hud.center();
    let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let object = rules.and_then(|rules| sim.interner().object_type(visible_type, rules));
    if entity.seen.disguised_to_observer && object.is_none() {
        return None;
    }
    if object
        .is_some_and(|object| EntityCategory::from(object.category) == EntityCategory::Structure)
    {
        return Some(BuildingBarGeometry::new(rules?, object?).first_pip(sx, sy));
    }
    let delta = object.map_or(0.0, |object| object.pixel_selection_bracket_delta as f32);
    Some((sx, sy + delta))
}

/// Native `DrawHealthBar @0x006F64A0` guards its class `vt+0x450` pip/status
/// tail after the health strip. It admits CurrentPlayer's allies directly; the
/// other arm tests the object's current-player display bit at Techno+0x210.
/// Its only writers found (the constructor 0x006F2D05, 0x0044162A and the
/// ChangeOwner clears 0x00448324/0x00448DB3) store zero, so the non-allied
/// arm is dormant and only the current-owned / allied path is modelled.
/// Ares writes the bit (`sim::spy_infiltration::DisplayProductionTo`, which
/// records why this arm stays out).
/// Building6F67DC..67FE also admits CanBeOccupied/PipsDrawForAll; the
/// mobile caller never reads the latter.709B61 suppresses the complete
/// Building Tiberium tail. All pip/group consumers share these decisions.
/// Source: procedural_drawing_oracle/absorber_pips.
fn entity_status_pips_drawable(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    hovered_entity_id: Option<u64>,
    current_house_id: Option<crate::sim::intern::InternedId>,
    rules: Option<&RuleSet>,
) -> bool {
    let Some(current_house_id) = current_house_id else {
        return false;
    };
    let object = rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules));
    let permanent = object.is_some_and(|object| object.health_bar_permanent());
    if object.is_some_and(|object| object.health_bar_hide()) {
        return false;
    }
    // The permanent pip-scale hook also suppresses the scale row and group
    // number while idle unless `HealthBar.Permanent.PipScale=` keeps them.
    if permanent
        && !object.is_some_and(|object| object.health_bar_permanent_pip_scale())
        && !entity.selected
        && hovered_entity_id != Some(entity.stable_id())
    {
        return false;
    }
    if !health_bar_drawable_for(
        sim,
        entity,
        hovered_entity_id,
        Some(current_house_id),
        permanent,
        rules.is_some_and(RuleSet::ares),
    ) {
        return false;
    }
    let building_type = (entity.category() == EntityCategory::Structure)
        .then(|| rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules)))
        .flatten();
    if let Some(object) = building_type
        && object.pip_scale == crate::rules::object_type::PipScale::Tiberium
    {
        // 709B61 skips the whole Building Tiberium tail. Ares' 709B4E hook
        // re-admits it (0x709B6E), except for a Refinery/ResourceDestination
        // with Storage= unless Refinery.UseStorage is set; Phobos' Weeder
        // row uses that Ares-enabled tail. A VERA game without Ares keeps
        // the stock skip.
        let storage_gated = (object.refinery || object.resource_destination) && object.storage > 0;
        let ares_weeder = rules.is_some_and(RuleSet::ares)
            && object.weeder
            && rules.is_some_and(RuleSet::phobos)
            && (!storage_gated || object.techno_combat().tiberium().refinery_use_storage());
        if !ares_weeder {
            return false;
        }
    }
    // House4F9A50 reads the ASKING owner's ally bits (6F6A58..8C).
    building_type.is_some_and(|object| object.can_be_occupied || object.pips_draw_for_all())
        || sim
            .house_alliances()
            .is_allied(sim.interner(), entity.owner(), current_house_id)
}

/// Project the simulation-owned control-group membership onto the live objects that
/// reach the status-pip draw. This transient index only makes each frame's lookup
/// linear in the retained Display list plus the ten group lists.
///
/// Native `DrawHealthBar @0x006F64A0` calls the class pip-scale slot
/// (`vtable +0x450`), whose tail reads Techno `+0x214` at
/// `DrawPipScalePips @0x00709A90`. Native `+0x214` is a zero-based slot; Rust's
/// projected control groups are indexed by the registered hotkey digit
/// (`TeamCreate_1` stores slot 1 and `TeamCreate_10` stores slot 0), so the
/// displayed digit is the Rust slot itself. The native caller's selected/hovered
/// admission is shared with the health strip for units, infantry, and buildings.
/// The relationship gate is pip-only; mobile labels reuse retained body
/// admission. Building labels retain their separate existing plain visibility
/// policy. Stale stable IDs and concealed bodies naturally produce no label.
pub fn control_group_status_labels(
    sim: &crate::sim::world::Simulation,
    frame: &PresentationFrame,
    control_groups: &[Vec<u64>],
    hovered_entity_id: Option<u64>,
    current_house_id: Option<crate::sim::intern::InternedId>,
    ignore_visibility: bool,
    rules: Option<&RuleSet>,
) -> Vec<(u64, char)> {
    let mut slot_by_id = crate::util::lookup_hash::LookupMap::default();
    for (slot, members) in control_groups.iter().take(10).enumerate() {
        for &stable_id in members {
            // Simulation derives this unique membership from each entity's
            // control group (+214, or a network game's local slot) and
            // pending local assignment commands.
            slot_by_id.insert(stable_id, slot);
        }
    }
    // Membership first: most drawn objects are in no group, and the
    // admission below only reads, so its order changes no label.
    if slot_by_id.is_empty() {
        return Vec::new();
    }
    let labelled = |stable_id: u64| {
        let slot = *slot_by_id.get(&stable_id)?;
        let entity = frame.object(stable_id)?;
        if entity.sinking
            || entity.inside_transport
            || !entity_status_pips_drawable(sim, entity, hovered_entity_id, current_house_id, rules)
            // RESIDUAL: VERA-only cell test; DrawPipScale draws the digit
            // from +0x214 at 0x0070A6FD without one. It always passes for
            // the player's own buildings.
            || (entity.category() == EntityCategory::Structure
                && !status_entity_visible_plain(
                    current_house_id,
                    sim.fog(),
                    &entity.position,
                    entity.owner(),
                    ignore_visibility,
                    sim.resolved_terrain(),
                ))
        {
            return None;
        }
        let digit = char::from(b'0' + slot as u8);
        Some((stable_id, digit))
    };
    // A digit shows only on a Display member the admission passes, a selected
    // or hovered one, in Display order. The group members are few, so they
    // are put in that order rather than walking every Display member.
    let order = frame.display_order();
    let mut labels: Vec<_> = slot_by_id
        .keys()
        .filter_map(|&stable_id| Some((order.position(stable_id)?, labelled(stable_id)?)))
        .collect();
    labels.sort_unstable_by_key(|&(position, _)| position);
    labels.into_iter().map(|(_, label)| label).collect()
}

/// One parent's fill/outline followed by its GAME.FNT glyphs. Both materials
/// bypass A/Z; each native caller retains its own phase and parent order.
#[derive(Debug, Default)]
pub struct StatusTextOverlayInstances {
    pub rectangles: Vec<SpriteInstance>,
    pub text: Vec<SpriteInstance>,
}

/// One label's two material spans in a frame-local upload. Rectangle and
/// glyph stores stay together when several Building labels overlap.
#[derive(Debug)]
pub(crate) struct StatusTextRun {
    pub rectangles: std::ops::Range<u32>,
    pub text: std::ops::Range<u32>,
}

/// BuildingClass::Array-ordered text emitted once after Ground2. This is draw
/// data only; ProductionState owns primary identities and PowerState owns the
/// retained House totals.
#[derive(Debug, Default)]
pub(crate) struct BuildingStatusTextInstances {
    pub instances: Vec<SpriteInstance>,
    pub runs: Vec<StatusTextRun>,
}

impl BuildingStatusTextInstances {
    fn push(&mut self, label: StatusTextOverlayInstances) {
        let start = self.instances.len() as u32;
        self.instances.extend(label.rectangles);
        let rectangles_end = self.instances.len() as u32;
        self.instances.extend(label.text);
        self.runs.push(StatusTextRun {
            rectangles: start..rectangles_end,
            text: rectangles_end..self.instances.len() as u32,
        });
    }
}

fn status_text_tint(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    house_color_map: &HouseColorMap,
    house_color_ramps: &HouseColorRamps,
) -> [f32; 3] {
    let owner = sim.interner().resolve(entity.owner());
    let color = house_color_map.get(owner).copied().unwrap_or(NO_REMAP);
    //70A8xx/70ABxx/70ACxx read House+56F9, not ColorScheme UI text RGB.
    let [red, green, blue] =
        crate::render::palette_light::house_color_rgb(house_color_ramps, color);
    let [red, green, blue, _] =
        crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
            .quantize_rgba8([red, green, blue, 255]);
    [red, green, blue].map(|channel| f32::from(channel) / 255.0)
}

/// The shared7BB020/7BAD90/434120 material geometry. Callers supply their
/// already measured/clipped backing and native glyph origin; group and
/// Building labels deliberately use different rectangles and alignment.
/// Each caller asks its family's built-in template
/// ([`health_templates::family`]) once a frame and moves the label's point
/// by it before it measures and culls the label.
pub(crate) fn status_text_instances(
    font: &BitFont,
    text: &str,
    origin: [f32; 2],
    rect: [i32; 4],
    camera: [f32; 2],
    tint: [f32; 3],
) -> StatusTextOverlayInstances {
    status_text_instances_scaled(font, text, origin, rect, camera, tint, 1.0)
}

fn status_text_instances_scaled(
    font: &BitFont,
    text: &str,
    origin: [f32; 2],
    [rect_x, rect_y, rect_width, rect_height]: [i32; 4],
    camera: [f32; 2],
    tint: [f32; 3],
    text_scale: f32,
) -> StatusTextOverlayInstances {
    let mut label = StatusTextOverlayInstances::default();
    if rect_width > 0 && rect_height > 0 {
        let rect_x = rect_x as f32 + camera[0];
        let rect_y = rect_y as f32 + camera[1];
        let rect_width = rect_width as f32;
        let rect_height = rect_height as f32;
        label.rectangles.push(SpriteInstance {
            position: [rect_x, rect_y],
            size: [rect_width, rect_height],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            tint: [0.0, 0.0, 0.0],
            alpha: 1.0,
            ..Default::default()
        });
        //7BADC0 uses inclusive endpoints. Avoid zero-area vertical quads
        // when clipping retains only a one- or two-pixel row.
        let edges = [
            ([rect_x, rect_y], [rect_width, 1.0]),
            ([rect_x, rect_y + rect_height - 1.0], [rect_width, 1.0]),
            ([rect_x, rect_y + 1.0], [1.0, rect_height - 2.0]),
            (
                [rect_x + rect_width - 1.0, rect_y + 1.0],
                [1.0, rect_height - 2.0],
            ),
        ];
        let count = if rect_height > 2.0 { 4 } else { 2 };
        label.rectangles.extend(
            edges[..count]
                .iter()
                .map(|&(position, size)| SpriteInstance {
                    position,
                    size,
                    uv_origin: [0.0, 0.0],
                    uv_size: [1.0, 1.0],
                    tint,
                    alpha: 1.0,
                    ..Default::default()
                }),
        );
    }
    label.text = font.build_text(
        text,
        origin[0],
        origin[1],
        text_scale,
        0.0,
        tint,
        [0.0, 0.0],
    );
    label
}

/// Measure a centered building status label rect and its text pad for `zoom`.
/// At or above [`OVERLAY_EXACT_ZOOM_MIN`] this matches `BitFont::compute_text_rect`.
fn building_label_rect(
    font: &BitFont,
    text: &str,
    anchor: [i32; 2],
    text_scale: f32,
) -> ([i32; 4], [i32; 2]) {
    if text_scale >= OVERLAY_EXACT_ZOOM_MIN {
        return (font.compute_text_rect(text, anchor, 0x149, [4, 2]), [4, 2]);
    }
    let pad_x = (4.0 * text_scale).round().max(1.0) as i32;
    let pad_y = (2.0 * text_scale).round().max(1.0) as i32;
    let width = (font.text_width(text) as f32 * text_scale).round().max(1.0) as i32;
    let height = (font.cell_height() as f32 * text_scale).round().max(1.0) as i32;
    (
        [
            anchor[0].wrapping_sub(width / 2).wrapping_sub(pad_x),
            anchor[1].wrapping_sub(pad_y),
            width.wrapping_add(pad_x.wrapping_mul(2)),
            height.wrapping_add(pad_y.wrapping_mul(2)),
        ],
        [pad_x, pad_y],
    )
}

/// Emit the selected/hovered unit's control-group digit with the shared GAME.FNT
/// atlas. Membership is read from the input owner; the per-frame output is only
/// draw data.
///
/// For the regular non-building call at native `DrawPipScalePips @ 0x00709A90`,
/// `DrawHealthBar @ 0x006F64A0` passes the screen point after `x-10,y+10` at
/// `0x006F6AAB`. The group tail then uses `x-4,y-0x27` only for Infantry
/// (`WhatAmI()==0xF`), and `x-4,y-0x24` for other classes. Relative to the
/// `0x006F6AB0` caller's input point, the final text origins are Unit
/// `(-14,-0x1A)` and Infantry `(-14,-0x1D)`. Native builds that point from the type vtable `+0x7C`
/// coordinate through `0x0041C230` and `0x006D1F10`; Rust uses the shared
/// tactical entity screen-position owner. Buildings enter the same slot with
/// the plain screen point plus the projected half-foundation offset from
/// `Dimension2`; the non-Infantry tail then applies `(-4,-0x24)`. The
/// selection-bracket delta is not part of the native group-number tail.
pub fn build_control_group_status_render_instances(
    sim: &crate::sim::world::Simulation,
    frame: &PresentationFrame,
    control_groups: &[Vec<u64>],
    hovered_entity_id: Option<u64>,
    current_house_id: Option<crate::sim::intern::InternedId>,
    ignore_visibility: bool,
    house_color_map: &HouseColorMap,
    house_color_ramps: &HouseColorRamps,
    font: &BitFont,
    camera: [f32; 2],
    sw: f32,
    sh: f32,
    tactical_clip: [i32; 4],
    rules: Option<&RuleSet>,
) -> BTreeMap<u64, StatusTextOverlayInstances> {
    let labels = control_group_status_labels(
        sim,
        frame,
        control_groups,
        hovered_entity_id,
        current_house_id,
        ignore_visibility,
        rules,
    );
    let mut parents = BTreeMap::new();
    // The digits' built-in template (`health_templates`) may hide or move them.
    let Some(shift) = health_templates::family(Mark::GroupLabel) else {
        return parents;
    };
    for (stable_id, digit) in labels {
        let Some(entity) = frame.object(stable_id) else {
            continue;
        };
        // Tactical6D9676/6D9691 uses GetCoords and integer XYZ projection,
        // shared with this parent's health/rank producer.
        let coord = entity.hud.center();
        let (mut screen_x, mut screen_y) =
            crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        let building = entity.category() == EntityCategory::Structure;
        if building {
            //6F659E's third Dimension2 projection deliberately uses Z=0.
            // Production reads the canonical type query; reader-less fixtures
            // supply the retained foundation dimensions as an explicit prior.
            let [width, height] = rules
                .and_then(|rules| {
                    sim.interner()
                        .object_type(entity.type_ref(), rules)
                        .map(|object| {
                            let [width, height, _] = rules.building_dimensions(object);
                            [width, height]
                        })
                })
                .unwrap_or_else(|| entity.hud.foundation_leptons());
            let (foundation_x, foundation_y) = crate::util::lepton::project_absolute_lepton_xy(
                -(width - width / 2),
                height - height / 2,
            );
            screen_x += foundation_x as f32;
            screen_y += foundation_y as f32;
        }
        // `DrawHealthBar` pre-adjusts non-buildings by (-10,+10); the shared
        // tail subtracts X=4 and only gives Infantry its additional -3 Y.
        let (caller_offset_x, caller_offset_y) = if building { (0.0, 0.0) } else { (-10.0, 10.0) };
        let tail_offset_y = if entity.category() == EntityCategory::Infantry {
            -0x27 as f32
        } else {
            -0x24 as f32
        };
        let text = digit.to_string();
        let (x, y) = health_templates::shifted(
            (
                screen_x + caller_offset_x - 4.0,
                screen_y + caller_offset_y + tail_offset_y,
            ),
            shift,
        );
        let width = font.text_width(&text) as f32;
        let height = font.glyph_height();
        if !in_view(x, y, width, height, camera[0], camera[1], sw, sh, 48.0) {
            continue;
        }
        let tint = status_text_tint(sim, entity, house_color_map, house_color_ramps);
        // The original measures the text rectangle, clips it to the tactical
        // surface, then expands the clipped result one pixel to the left for
        // its opaque black fill and House-color outline. All rectangles here
        // use the shared xywh owner; the GPU scissor remains the final clip.
        //70A75E..70A776 calls the same4A59E0 owner as PRIMARY, with
        // flags49 and signed margins[2,-2] (GAME.FNT cell17 -> height13).
        let measure_rect = font.compute_text_rect(
            &text,
            [
                (x - camera[0]).round() as i32,
                (y - camera[1]).round() as i32,
            ],
            0x49,
            [2, -2],
        );
        let mut clipped = crate::util::rect::clip_rect(measure_rect, tactical_clip);
        if clipped[2] > 0 && clipped[3] > 0 {
            clipped[0] -= 1;
            clipped[2] += 1;
        }
        // These are world-pixel coordinates; the tactical surface camera
        // applies the camera offset at draw time, like the neighboring pips.
        parents.insert(
            stable_id,
            status_text_instances(font, &text, [x, y], clipped, camera, tint),
        );
    }
    parents
}

/// The client owners' adapter for the production tactical UI build.
/// `hovered_entity_id` is this draw's [`health_hover_target`] for
/// `local_owner`.
pub(crate) fn build_control_group_status_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    settings: &RetailOptionsProfile,
    local_owner: Option<&str>,
    hovered_entity_id: Option<u64>,
    sw: f32,
    sh: f32,
) -> BTreeMap<u64, StatusTextOverlayInstances> {
    let frame = match_state
        .match_presentation
        .frame(match_state.sim_runtime);
    let (Some(sim), Some(frame), Some(rules)) = (
        match_state
            .sim_runtime
            .presentation()
            .map(|runtime| &runtime.simulation),
        frame.as_deref(),
        rules,
    ) else {
        return BTreeMap::new();
    };
    let local_owner_id = local_owner.and_then(|name| sim.interner().get(name));
    let (tactical_x, tactical_y, tactical_width, tactical_height) =
        crate::app::input::camera::tactical_viewport_px(
            platform,
            renderer,
            screen,
            match_state.match_presentation.sidebar_layout_spec(),
            settings,
        );
    let zoom = match_state.input.zoom_level();
    let tactical_clip = [
        (tactical_x as f32 / zoom).round() as i32,
        (tactical_y as f32 / zoom).round() as i32,
        (tactical_width as f32 / zoom).round() as i32,
        (tactical_height as f32 / zoom).round() as i32,
    ];
    build_control_group_status_render_instances(
        sim,
        frame,
        frame.control_groups(),
        hovered_entity_id,
        local_owner_id,
        match_state.sandbox_full_visibility(),
        match_state.match_presentation.house_color_map(),
        &rules.house_color_ramps,
        &renderer.bit_font,
        [match_state.input.camera_x(), match_state.input.camera_y()],
        sw,
        sh,
        tactical_clip,
        Some(rules),
    )
}

/// Building43E7B0 -> Techno70AA60 Power/Drain and PRIMARY, called from
/// Tactical6D957A after Ground2. The caller supplies this frame's native +99 body
/// opportunities; successful glyph/body pixels are not the admission fact.
/// BuildingClass::Array order is the existing monotonic construction-ID
/// order, independent of the retained Display sort. No RNG/timer/detach or
/// persistent state is changed. Native pixels: building_power_status.json and
/// primary_factory_status.json under tools/procedural_drawing_oracle.
pub(crate) fn build_building_status_render_instances(
    sim: &crate::sim::world::Simulation,
    frame: &PresentationFrame,
    body_opportunities: &BTreeSet<u64>,
    current_house_id: crate::sim::intern::InternedId,
    house_color_map: &HouseColorMap,
    house_color_ramps: &HouseColorRamps,
    font: &BitFont,
    csf: &crate::assets::csf_file::CsfFile,
    camera: [f32; 2],
    zoom: f32,
    tactical_clip: [i32; 4],
    rules: &RuleSet,
    superweapon_building_timers: bool,
    convenience_help: bool,
) -> BuildingStatusTextInstances {
    let mut labels = BuildingStatusTextInstances::default();
    // Each family's built-in template (`health_templates`) may hide or move it.
    let super_shift = health_templates::family(Mark::SuperLabel);
    let info_shift = health_templates::family(Mark::InfoLabel);
    let status_shift = health_templates::family(Mark::StatusLabel);
    let ares_form = rules.ares_form();
    // `current_house_id` is the frame's local player, whom its records answer
    // for, and whose view decides the allies' labels' colour. The sweep is
    // BuildingClass::Array (every retained building, in stable-id order), not
    // the frame's body plan: VERA's countdown is permanent text and must not
    // blink out on frames where a building's pieces were not planned. The
    // selected label keeps the native body-opportunity test through
    // `body_opportunities`.
    for entity in frame.structures() {
        //6D944D/9458 tests Mark+74 and body-opportunity+99.43E7C7
        if !entity.lifecycle.cell_marked() {
            continue;
        }
        let allied =
            sim.house_alliances()
                .is_allied(sim.interner(), entity.owner(), current_house_id);
        let Some(object) = sim.interner().object_type(entity.type_ref(), rules) else {
            continue;
        };
        // VERA `PerFactoryQueues=yes` has no primary factory.
        let primary = !rules.general.per_factory_queues
            && sim.production().is_primary_factory(entity.stable_id());
        // VERA's Super Weapon Building Timers (the hotkey switch): one line
        // per Super this building provides, on every House's buildings whether
        // or not they are selected — an enemy's silo counting down is what
        // says an attack is coming, and the tint already says whose it is. A
        // building the player cannot see draws none: a timer over the shroud
        // would give away a silo scouting has not found. The lines were
        // captured with the frame, so this pass reads no simulation state.
        let observer_view = sim.session().is_observer_view();
        let visible = observer_view
            || sim.fog().shows_objects_to(
                current_house_id,
                entity.position.rx(),
                entity.position.ry(),
                sim.effective_fog_of_war(Some(current_house_id)),
                sim.resolved_terrain(),
            );
        let lines: &[crate::sim::superweapon::SuperChargeLine] =
            if superweapon_building_timers && visible && super_shift.is_some() {
                entity.hud.super_charges()
            } else {
                &[]
            };
        // VERA's convenience status rows (reload, building repair): the same
        // frozen capture, gated by ConvenienceHelp, drawn for every visible friendly
        // building (and every building in Observer Mode) like the Super lines.
        let info_lines: Vec<String> =
            if convenience_help && (allied || observer_view) && visible && info_shift.is_some() {
                entity.hud.info_lines().collect()
            } else {
                Vec::new()
            };
        // DrawExtraInfo needs the building selected, including when it is
        // also hovered.
        let label = (status_shift.is_some()
            && entity.selected
            && body_opportunities.contains(&entity.stable_id()))
        .then(|| building_status_text(entity, object, allied, primary, ares_form))
        .flatten();
        if label.is_none() && lines.is_empty() && info_lines.is_empty() {
            continue;
        }
        let location = entity.hud.location;
        //6D9472 calls virtual+AC=459EF0, not GetCoords447AC0. Neither
        //foundation half-dimensions nor the group tail's offsets apply.
        let (render, _) =
            crate::sim::movement::ground_pose::building_render_order_parts(location, false, false);
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(render.x, render.y, render.z);
        let anchor = [
            ((x - camera[0]) * zoom).round() as i32,
            ((y - camera[1]) * zoom).round() as i32,
        ];
        //6D94DD..9516's coarse caller bounds precede the actual text clip.
        if anchor[0] < tactical_clip[0] - 360
            || anchor[0] > tactical_clip[0] + tactical_clip[2] + 360
            || anchor[1] < tactical_clip[1] - 180
            || anchor[1] > tactical_clip[1] + tactical_clip[3] + 180
        {
            continue;
        }
        let tint = status_text_tint(sim, entity, house_color_map, house_color_ramps);
        let text_scale = zoomed_out_text_scale(zoom);
        // The lines sit under DrawExtraInfo's place, so a selected building
        // shows both, and a building providing several Supers stacks one line
        // per Super, in its type's own order. Below 100%, step by at least the
        // scaled box height plus 1 px so stacked lines never overlap vertically.
        let line_height = if text_scale >= OVERLAY_EXACT_ZOOM_MIN {
            (font.cell_height() as f32 * zoom).round() as i32
        } else {
            let scaled_box_h = (font.cell_height() as f32 * text_scale).round().max(1.0) as i32
                + (2.0 * text_scale).round().max(1.0) as i32 * 2;
            (scaled_box_h + 1).max((font.cell_height() as f32 * zoom).round() as i32)
        };
        if let Some(shift) = super_shift {
            for (row, line) in lines.iter().enumerate() {
                let name = super_line_name(sim, rules, csf, line.super_id);
                let seconds =
                    line.left.max(0) / crate::app::presentation::super_timers::FRAMES_PER_SECOND;
                // `*` marks a Super this building charges itself (the Superweapon
                // Limit's per-building shots) rather than the House's one shared
                // charge that a radar or a battle lab provides.
                let text = format!(
                    "{}{name} {}",
                    if line.own { "*" } else { "" },
                    crate::app::presentation::super_timers::time_text(seconds),
                );
                let anchor = health_templates::shifted_px(
                    [
                        anchor[0],
                        anchor[1].wrapping_add(line_height.wrapping_mul(row as i32 + 1)),
                    ],
                    shift,
                );
                let (measure, [pad_x, pad_y]) = building_label_rect(font, &text, anchor, text_scale);
                // The backing keeps its whole measured rect: the pass's scissor
                // already bounds it, so nothing is drawn outside the view, and a
                // clip that shrank to nothing is exactly what would drop a label
                // the player can still read.
                if !rect_overlaps(measure, tactical_clip) {
                    continue;
                }
                let origin = [
                    measure[0].wrapping_add(pad_x) as f32 + camera[0],
                    measure[1].wrapping_add(pad_y) as f32 + camera[1],
                ];
                labels.push(status_text_instances_scaled(
                    font, &text, origin, measure, camera, tint, text_scale,
                ));
            }
        }
        // VERA info rows stack below the Super rows (super first, then info),
        // each localized here from the frozen capture's facts.
        if let Some(shift) = info_shift {
            for (row, text) in info_lines.iter().enumerate() {
                let anchor = health_templates::shifted_px(
                    [
                        anchor[0],
                        anchor[1]
                            .wrapping_add(line_height.wrapping_mul((lines.len() + row + 1) as i32)),
                    ],
                    shift,
                );
                let (measure, [pad_x, pad_y]) = building_label_rect(font, text, anchor, text_scale);
                if !rect_overlaps(measure, tactical_clip) {
                    continue;
                }
                let origin = [
                    measure[0].wrapping_add(pad_x) as f32 + camera[0],
                    measure[1].wrapping_add(pad_y) as f32 + camera[1],
                ];
                labels.push(status_text_instances_scaled(
                    font, text, origin, measure, camera, tint, text_scale,
                ));
            }
        }
        let (Some(label), Some(shift)) = (label, status_shift) else {
            continue;
        };
        let text = match label {
            BuildingStatusText::Primary => {
                //70AC24's45EC90 uses foundation CELL width, not Dimension2 leptons.
                let key = if object.foundation.dimensions().0 == 1 {
                    "TXT_PRI"
                } else {
                    "TXT_PRIMARY"
                };
                csf.text(key)
            }
            BuildingStatusText::Power => {
                //70AAAA..70AAEA reads the owner's retained IHouse4F6A00/4F6A10
                //slots and formats physical TXT_POWER_DRAIN2. Drawing neither
                //reassesses power nor substitutes the selected building's output.
                let (output, drain) = crate::sim::production::power_balance_for_owner(
                    sim,
                    rules,
                    sim.interner().resolve(entity.owner()),
                );
                Cow::Owned(format_csf(
                    &csf.text("TXT_POWER_DRAIN2"),
                    &[
                        CsfArg::Int(i64::from(output)),
                        CsfArg::Int(i64::from(drain)),
                    ],
                ))
            }
            // Fake and Money arise only when `ares_form` holds (above).
            BuildingStatusText::Fake => csf.text("TXT_FAKE"),
            // Ares 10015F10: the owner's Available_Money (IHouse +0x18).
            BuildingStatusText::Money => Cow::Owned(format_csf(
                &csf.text("TXT_MONEY_FORMAT_1"),
                &[CsfArg::Int(i64::from(
                    sim.houses()
                        .get(&entity.owner())
                        .map_or(0, |house| house.economy().available_money()),
                ))],
            )),
        };
        let (measure, [pad_x, pad_y]) = building_label_rect(
            font,
            &text,
            health_templates::shifted_px(anchor, shift),
            text_scale,
        );
        let clipped = crate::util::rect::clip_rect(measure, tactical_clip);
        //70AB0A/70AC60 and4A5EF9 share the whole-string center. Unlike
        //group, these labels do not expand the clipped backing one pixel left.
        let origin = [
            measure[0].wrapping_add(pad_x) as f32 + camera[0],
            measure[1].wrapping_add(pad_y) as f32 + camera[1],
        ];
        labels.push(status_text_instances_scaled(
            font, &text, origin, clipped, camera, tint, text_scale,
        ));
    }
    labels
}

/// The name a countdown line leads with: the Super's `UIName=` text from the
/// string table, or its rule name when the rules give it none (or the table
/// has no entry, which [`type_ui_name`] answers with the key itself).
fn super_line_name(
    sim: &crate::sim::world::Simulation,
    rules: &RuleSet,
    csf: &crate::assets::csf_file::CsfFile,
    super_id: crate::sim::intern::InternedId,
) -> String {
    let rule_name = sim.interner().resolve(super_id);
    let ui_name = rules
        .super_weapon(rule_name)
        .and_then(|sw| sw.ui_name.as_deref());
    let text = crate::assets::csf_file::type_ui_name(ui_name, Some(csf));
    if text.is_empty() {
        rule_name.to_owned()
    } else {
        text
    }
}

/// Whether two `[x, y, width, height]` rects share a pixel.
fn rect_overlaps(a: [i32; 4], b: [i32; 4]) -> bool {
    a[0] < b[0].saturating_add(b[2])
        && b[0] < a[0].saturating_add(a[2])
        && a[1] < b[1].saturating_add(b[3])
        && b[1] < a[1].saturating_add(a[3])
}

/// Which of DrawExtraInfo's texts a selected building shows, `None` for none.
/// Without Ares, 43E7EF's separate non-allied Techno+210 display-bit arm is
/// dormant: no writer found sets the bit nonzero (see
/// `entity_status_pips_drawable`). 70AA88..70AAA4 admits the positive type
/// Power arm only when the primary latch is clear; 70ABEA then tests that
/// latch for PRIMARY.
/// Ares 3.0 10015AB0 (hook 0x0043E7B0) also admits a building whose
/// `SpyEffect.RevealProduction` spy bit the current house holds
/// (`sim::spy_infiltration::DisplayProductionTo`); its DrawExtraInfo
/// 10015F10 (hook 0x0070AA60) puts the Power arm first, shows a
/// `Storage=` building's money to a house not allied to its owner,
/// and PRIMARY only to an allied one. A `Fake=` type's TXT_FAKE
/// (10015F10's first test, `TypeExt+0x5F`) replaces all three.
/// These follow `ares_form`, as the spy bit and `Fake=` do.
/// RESIDUAL: Ares' observer arms are not ported; an observer sees
/// what the house it watches sees.
fn building_status_text(
    entity: &ObjectRecord,
    object: &crate::rules::object_type::ObjectType,
    allied: bool,
    primary: bool,
    ares_form: bool,
) -> Option<BuildingStatusText> {
    if !ares_form {
        return match (allied, primary, object.power > 0) {
            (false, _, _) | (true, false, false) => None,
            (true, true, _) => Some(BuildingStatusText::Primary),
            (true, false, true) => Some(BuildingStatusText::Power),
        };
    }
    let revealed = object.spy_reveals_production() && entity.hud.shows_production_to_observer();
    if !(allied || revealed) {
        return None;
    }
    if object.ares_fake() {
        Some(BuildingStatusText::Fake)
    } else if object.power > 0 {
        Some(BuildingStatusText::Power)
    } else if object.storage > 0 && !allied {
        Some(BuildingStatusText::Money)
    } else if primary && allied {
        Some(BuildingStatusText::Primary)
    } else {
        None
    }
}

/// Which of DrawExtraInfo's texts a selected building shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BuildingStatusText {
    Primary,
    Power,
    /// Ares' money arm (`TXT_MONEY_FORMAT_1`).
    Money,
    /// Ares' `Fake=` arm (`TXT_FAKE`).
    Fake,
}

/// The client owners supply current resources and the existing tactical viewport;
/// simulation owners supply primary identity and retained power, and the
/// per-frame body plan supplies the current opportunities.
pub(crate) fn build_building_status_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: PresentationMatch<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    body_opportunities: &BTreeSet<u64>,
) -> BuildingStatusTextInstances {
    let (Some(runtime), Some(rules), Some(csf)) = (
        match_state.sim_runtime.presentation(),
        rules,
        strings.table(),
    ) else {
        return BuildingStatusTextInstances::default();
    };
    let sim = &runtime.simulation;
    let Some(frame) = match_state
        .match_presentation
        .frame(match_state.sim_runtime)
    else {
        return BuildingStatusTextInstances::default();
    };
    // The local player comes from the world this frame draws, not from
    // `local_player_owner`: that accessor reads the home runtime, which is
    // empty whenever a tick has it lent to the simulation thread, and asking
    // it here blanked every label for exactly those frames.
    let Some(current_house) = sim.session().current_house() else {
        return BuildingStatusTextInstances::default();
    };
    let (left, top, width, height) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        match_state.match_presentation.sidebar_layout_spec(),
        settings,
    );
    let zoom = match_state.input.zoom_level();
    build_building_status_render_instances(
        sim,
        &frame,
        body_opportunities,
        current_house,
        match_state.match_presentation.house_color_map(),
        &rules.house_color_ramps,
        &renderer.bit_font,
        csf,
        [match_state.input.camera_x(), match_state.input.camera_y()],
        zoom,
        [left as i32, top as i32, width as i32, height as i32],
        rules,
        match_state
            .match_presentation
            .toggles()
            .superweapon_building_timers(),
        match_state.match_presentation.toggles().convenience_help(),
    )
}

/// Which PIPS.SHP frame a self-healing non-building's health strip carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelfHealPip {
    /// Frame `0x0D`, the red cross: an Infantry, or a Unit whose type is
    /// `Organic`.
    Organic,
    /// Frame `0x14`, the white wrench: a Unit whose type is not `Organic`.
    Units,
}

impl SelfHealPip {
    /// The PIPS.SHP frame index this arm draws (`ebx` at `0x0070A573` /
    /// `0x0070A5DF`).
    pub(crate) const fn frame(self) -> usize {
        match self {
            Self::Organic => 0x0D,
            Self::Units => 0x14,
        }
    }
}

/// The self-heal status pip an object draws, or `None`.
///
/// Native `DrawPipScalePips` (`0x0070A50C..0x0070A6BB`): an Infantry
/// (`WhatAmI()==0xF`) takes the organic arm directly, and a Unit
/// (`WhatAmI()==1`) whose type byte `+0xD97` (`Organic`) is set falls through
/// into the same arm; a Unit whose type is not organic takes the units arm;
/// every other class passes both tests and draws nothing. Each arm first
/// requires its owner house's counter — `HasInfSelfHeal @ 0x0050D9C0` on
/// `House+0x164`, `HasUnitSelfHeal @ 0x0050D9D0` on `House+0x168`.
pub(crate) fn self_heal_pip(
    category: EntityCategory,
    organic: bool,
    self_heal_infantry: i32,
    self_heal_units: i32,
) -> Option<SelfHealPip> {
    let (arm, count) = match category {
        EntityCategory::Infantry => (SelfHealPip::Organic, self_heal_infantry),
        EntityCategory::Unit if organic => (SelfHealPip::Organic, self_heal_infantry),
        EntityCategory::Unit => (SelfHealPip::Units, self_heal_units),
        EntityCategory::Structure | EntityCategory::Aircraft => return None,
    };
    (count > 0).then_some(arm)
}

/// Phobos `TechnoExt::DrawSelfHealPips`: the pip frame and screen point for an
/// object whose type selects a house self-heal arm. `building_edge` is the
/// projected foundation edge (`BuildingBarGeometry::edge`), the location
/// Phobos' building arm receives.
fn phobos_self_heal_placement(
    category: EntityCategory,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    arm: SelfHealArm,
    sx: f32,
    sy: f32,
    delta: f32,
    building_edge: Option<(i32, i32)>,
) -> Option<(usize, (f32, f32))> {
    let (frames, x, y) = match category {
        EntityCategory::Structure => {
            let (ax, ay) = building_edge?;
            // Phobos adds half the foundation width to X and, to Y,
            // `-CellHeight/2 * foundationHeight - ART Height * CellHeight/2`.
            const CELL_WIDTH_PX: i32 = 60;
            const CELL_HEIGHT_PX: i32 = 30;
            let foundation_height = i32::from(object.foundation.dimensions().1);
            let height = rules.building_dimensions(object)[2]
                / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
            let offset = rules.general.self_heal_pips_buildings_offset;
            let y_adjust = -CELL_HEIGHT_PX / 2;
            (
                rules.general.self_heal_pips_buildings,
                sx + ax as f32 + offset[0] as f32 + (CELL_WIDTH_PX / 2 * foundation_height) as f32,
                sy + ay as f32
                    + offset[1] as f32
                    + (y_adjust * foundation_height + height * y_adjust) as f32,
            )
        }
        EntityCategory::Unit | EntityCategory::Aircraft => {
            let offset = rules.general.self_heal_pips_units_offset;
            (
                rules.general.self_heal_pips_units,
                sx + offset[0] as f32,
                sy + delta + offset[1] as f32,
            )
        }
        EntityCategory::Infantry => {
            let offset = rules.general.self_heal_pips_infantry_offset;
            (
                rules.general.self_heal_pips_infantry,
                sx + offset[0] as f32,
                sy + delta + offset[1] as f32,
            )
        }
    };
    let frame = match arm {
        SelfHealArm::Infantry => frames[0],
        SelfHealArm::Units => frames[1],
    };
    Some((usize::try_from(frame).ok()?, (x, y)))
}

fn phobos_self_heal_marker(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    sx: f32,
    sy: f32,
    delta: f32,
    building_edge: Option<(i32, i32)>,
) -> Option<(usize, (f32, f32), u8)> {
    let arm = gain_arm(object)?;
    if !has_positive_contributor(
        sim.interner(),
        sim.session(),
        sim.houses(),
        sim.house_alliances(),
        entity.owner(),
        arm,
        rules,
    ) {
        return None;
    }
    let (frame, point) = phobos_self_heal_placement(
        entity.category(),
        object,
        rules,
        arm,
        sx,
        sy,
        delta,
        building_edge,
    )?;
    let period = arm.frames(rules);
    let remainder = (sim.session().binary_frame() as i32)
        .checked_rem(period)
        .unwrap_or(i32::MAX);
    let selector = u8::from(remainder <= 5 && entity.health.current() < object.strength);
    Some((frame, point, selector))
}

// DEFERRED members of this row's overlay set, recorded with what a follow-up
// needs. None of them requires new texture infrastructure — pips.shp and
// pips2.shp are both already loaded, and `DrawPipScalePips` swaps the shape
// handle from `DAT_00AC147C` (PIPS.SHP) to `DAT_00AC1480` (PIPS2.SHP) at
// 0x00709AEF for every non-building.
//
// Passenger fractional/mixed sizes and other transport lifecycle paths retain
// their explicit owner residuals. Wrapped ammo (`70A421..4E6`) is implemented
// by `scale_pip_rows` above.
//
/// The repair wrench's WRENCH.SHP frame at `frame`
/// (`TechnoClass::DrawExtras 0x006F52D8..0x006F532B`): a cycle of
/// `SpeedNormalize(14) / 4` frames (at least 2) spread over frames 0..=6,
/// both signed IDIVs.
fn repair_wrench_frame(frame: i32, options: &crate::sim::game_options::GameOptions) -> i32 {
    let cycle = (options.speed_normalize(14) / 4).max(2);
    frame % cycle * 6 / (cycle - 1)
}

/// Frame-local screen viewport for Techno status emission.
#[derive(Clone, Copy, Debug)]
pub(crate) struct StatusViewport {
    pub camera: [f32; 2],
    pub size: [f32; 2],
    pub zoom: f32,
    /// Existing sandbox view policy; ordinary retail views ask the Cell owner.
    pub ignore_visibility: bool,
}

impl StatusViewport {
    fn contains(self, instance: &SpriteInstance) -> bool {
        in_view(
            instance.position[0],
            instance.position[1],
            instance.size[0],
            instance.size[1],
            self.camera[0],
            self.camera[1],
            self.size[0],
            self.size[1],
            48.0,
        )
    }
}

/// One Display parent's clock, wrench, rank, health and pip commands in Extras order.
#[derive(Debug, Default)]
pub(crate) struct TechnoExtras {
    ///6F519B..524E: BOMBCURS/MOUSEPAL N1 prefix, before every other status.
    pub bomb_clock: Option<SpriteInstance>,
    /// The Ares `IvanBomb.Image` strip `bomb_clock` was cut from
    /// (`SelectionOverlay::bomb_image`); `None` is BOMBCURS.SHP.
    pub bomb_image: Option<usize>,
    ///6F5253..5345: WRENCH/MOUSEPAL N1 prefix, before rank and Building lines.
    pub wrench: Option<SpriteInstance>,
    /// Ares 10049FE0 (hook 0x6F526C): the POWEROFF/MOUSEPAL marker drawn
    /// after the wrench, with the same material; `None` unless the Rules
    /// were read the Ares way.
    pub power_off: Option<SpriteInstance>,
    pub rank: Option<SpriteInstance>,
    /// The custom insignia SHP (normalized file name) `rank` was cut from;
    /// `None` is the stock PIPS strip. The replay binds that shape's texture.
    pub rank_insignia: Option<String>,
    pub background: Option<SpriteInstance>,
    /// Phobos mobile shield PIPBRD/E00, before the shield and health fills.
    pub shield_background: Option<SpriteInstance>,
    /// Compact proportional solid-bar backing quads emitted below 100% zoom,
    /// drawn with the white texture through the A-gated camera.
    pub solid_backgrounds: Vec<SpriteInstance>,
    /// Compact proportional solid-bar fill/track quads emitted below 100% zoom,
    /// drawn with the white texture through the neutral-A camera.
    pub solid_fills: Vec<SpriteInstance>,
    /// Plain600 PIPS commands: shield, health, then any garrison occupants.
    pub fills: Vec<SpriteInstance>,
    /// Plain600 PIPS2 scale commands, after this parent's health.
    pub scale: Vec<SpriteInstance>,
    /// Existing House-owned self-heal marker, between scale and group text.
    pub self_heal: Option<SpriteInstance>,
    /// Phobos DigitalDisplay text, `(catalog index, backing+glyph set)` per
    /// list entry; its index orders it against `digital_shapes`.
    pub digital_text: Vec<(u32, StatusTextOverlayInstances)>,
    /// Phobos DigitalDisplay custom-SHP glyphs: catalog index + sprite.
    pub digital_shapes: Vec<(u32, SpriteInstance)>,
    /// VERA detailed status rows (reload/unit repair), one backing+glyph set
    /// per frozen info line, drawn after the group label.
    pub info_text: Vec<StatusTextOverlayInstances>,
    ///709A90's group tail follows this parent's pip scale, not a global sweep.
    pub group: StatusTextOverlayInstances,
    /// Kratos `HealthText` glyph/shadow overlay (text mode; empty in SHP mode).
    pub health_text: StatusTextOverlayInstances,
    /// Kratos `HealthText` custom SHP glyphs: normalised file name and the
    /// per-character centered instances in draw order.
    pub health_text_shapes: Option<(String, Vec<SpriteInstance>)>,
    ///6F5E8D..5EDE: after health/pips/group, plain600 at the caller point.
    pub talk_bubble: Option<SpriteInstance>,
}

impl TechnoExtras {
    /// Move the status strip as a unit, preserving its chosen native mark
    /// offsets and its fixed-pixel sizing under wheel zoom.
    pub(super) fn shift_owner(&mut self, offset: [f32; 2]) {
        if offset == [0.0; 2] {
            return;
        }
        let sprites = self
            .bomb_clock
            .iter_mut()
            .chain(&mut self.wrench)
            .chain(&mut self.power_off)
            .chain(&mut self.rank)
            .chain(&mut self.background)
            .chain(&mut self.shield_background)
            .chain(&mut self.solid_backgrounds)
            .chain(&mut self.solid_fills)
            .chain(&mut self.fills)
            .chain(&mut self.scale)
            .chain(&mut self.self_heal)
            .chain(&mut self.talk_bubble)
            .chain(
                self.health_text_shapes
                    .iter_mut()
                    .flat_map(|(_, shapes)| shapes.iter_mut()),
            )
            .chain(self.digital_shapes.iter_mut().map(|(_, shape)| shape));
        let labels = self
            .digital_text
            .iter_mut()
            .map(|(_, text)| text)
            .chain(&mut self.info_text)
            .chain(std::iter::once(&mut self.group))
            .chain(std::iter::once(&mut self.health_text))
            .flat_map(|label| label.text.iter_mut().chain(&mut label.rectangles));
        for piece in sprites.chain(labels) {
            piece.position[0] += offset[0];
            piece.position[1] += offset[1];
        }
    }

    /// Leaves out the families the mod's or map's status templates hide
    /// (`ui_modules::status::hide`): the health strip with its bracket and
    /// shield bar (the garrison pips share its list), the pip scale, the
    /// marks, the group number.
    pub(crate) fn hide_families(&mut self, hidden: u8) {
        use crate::app::ui_modules::status::hide;
        if hidden & hide::HEALTH_BARS != 0 {
            self.background = None;
            self.shield_background = None;
            self.solid_backgrounds.clear();
            self.solid_fills.clear();
            self.fills.clear();
            self.health_text = StatusTextOverlayInstances::default();
            self.health_text_shapes = None;
        }
        if hidden & hide::PIPS != 0 {
            self.scale.clear();
        }
        if hidden & hide::MARKS != 0 {
            self.bomb_clock = None;
            self.wrench = None;
            self.power_off = None;
            self.rank = None;
            self.rank_insignia = None;
            self.self_heal = None;
        }
        if hidden & hide::GROUPS != 0 {
            self.group = StatusTextOverlayInstances::default();
        }
    }

    /// Wheel zoom changes health geometry after SHP instance creation. Cull
    /// only the final world rectangles, so fixed-pixel pips can reach in from
    /// an anchor outside the viewport. Native zoom uses the same 48px margin.
    fn cull_health_to_viewport(&mut self, viewport: StatusViewport) {
        self.background = self.background.take().filter(|pip| viewport.contains(pip));
        self.shield_background = self
            .shield_background
            .take()
            .filter(|pip| viewport.contains(pip));
        self.solid_backgrounds
            .retain(|pip| viewport.contains(pip));
        self.solid_fills.retain(|pip| viewport.contains(pip));
        self.fills.retain(|pip| viewport.contains(pip));
        self.scale.retain(|pip| viewport.contains(pip));
        self.self_heal = self.self_heal.take().filter(|pip| viewport.contains(pip));
    }
}

fn keep_health_pips_screen_size<'a>(
    instances: impl IntoIterator<Item = &'a mut crate::render::batch::SpriteInstance>,
    anchor: (f32, f32),
    zoom: f32,
) {
    let zoom = if zoom.is_finite() && zoom > 0.0 {
        zoom
    } else {
        1.0
    };
    for instance in instances {
        instance.position[0] = anchor.0 + (instance.position[0] - anchor.0) / zoom;
        instance.position[1] = anchor.1 + (instance.position[1] - anchor.1) / zoom;
        instance.size[0] /= zoom;
        instance.size[1] /= zoom;
    }
}

/// Keeps the strip's pictures at their pixel size under `zoom`: each moves
/// toward `anchor` by it, so `anchor` alone stays where the world puts it. A
/// building's is its first pip on the roof, a unit's the middle of its pip
/// row ([`unit_strip_middle`]).
fn keep_health_strip_screen_size(strip: &mut TechnoExtras, anchor: (f32, f32), zoom: f32) {
    keep_health_pips_screen_size(
        strip
            .background
            .iter_mut()
            .chain(strip.shield_background.iter_mut())
            .chain(strip.fills.iter_mut()),
        anchor,
        zoom,
    );
}

/// Below this wheel zoom, battlefield overlays switch to compact proportional
/// layouts; at or above it they stay pixel-exact with 100%+.
pub(crate) const OVERLAY_EXACT_ZOOM_MIN: f32 = 1.0 - 1e-4;

fn is_zoomed_out(zoom: f32) -> bool {
    zoom.is_finite() && zoom > 0.0 && zoom < OVERLAY_EXACT_ZOOM_MIN
}

fn sanitize_zoom_out(zoom: f32) -> f32 {
    if zoom.is_finite() && zoom > 0.0 {
        zoom.min(1.0)
    } else {
        1.0
    }
}

/// Scale factor for zoomed-out floating text overlays. Returns `1.0` at or
/// above [`OVERLAY_EXACT_ZOOM_MIN`]; below it shrinks proportionally with zoom
/// down to a legible floor.
pub(crate) fn zoomed_out_text_scale(zoom: f32) -> f32 {
    if !zoom.is_finite() || zoom >= OVERLAY_EXACT_ZOOM_MIN {
        1.0
    } else {
        zoom.clamp(0.5, 1.0)
    }
}

const SOLID_BAR_DARK: [f32; 3] = [0.04, 0.04, 0.04];
const SOLID_BAR_EMPTY: [f32; 3] = [0.22, 0.22, 0.22];
const SOLID_GREEN_FALLBACK: [f32; 3] = [0.0, 0.85, 0.0];
const SOLID_YELLOW_FALLBACK: [f32; 3] = [0.95, 0.85, 0.0];
const SOLID_RED_FALLBACK: [f32; 3] = [0.95, 0.15, 0.0];
const SOLID_SHIELD_FALLBACK: [f32; 3] = [0.25, 0.65, 1.0];

fn solid_quad(position: [f32; 2], size: [f32; 2], tint: [f32; 3]) -> SpriteInstance {
    SpriteInstance {
        position,
        size,
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        tint,
        alpha: 1.0,
        ..Default::default()
    }
}

fn zoomed_out_band_color(
    overlay: &crate::render::selection_overlay::SelectionOverlay,
    building: bool,
    band: HealthBand,
) -> [f32; 3] {
    let (frame, fallback) = match (building, band) {
        (true, HealthBand::Green) => (1, SOLID_GREEN_FALLBACK),
        (true, HealthBand::Yellow) => (2, SOLID_YELLOW_FALLBACK),
        (true, HealthBand::Red) => (4, SOLID_RED_FALLBACK),
        (false, band) => {
            let base = if crate::util::ra2_launch::enabled() {
                15
            } else {
                16
            };
            match band {
                HealthBand::Green => (base, SOLID_GREEN_FALLBACK),
                HealthBand::Yellow => (base + 1, SOLID_YELLOW_FALLBACK),
                HealthBand::Red => (base + 2, SOLID_RED_FALLBACK),
            }
        }
    };
    overlay.pip_color(frame, fallback)
}

/// Outer `(width, height)` in frame pixels for a zoomed-out solid unit bar.
pub(crate) fn zoomed_out_unit_bar_size(infantry: bool, zoom: f32) -> (f32, f32) {
    let z = sanitize_zoom_out(zoom);
    let (base_w, min_w) = if infantry { (18.0, 4.0) } else { (36.0, 6.0) };
    let width = (base_w * z).round().max(min_w);
    let height = (4.0 * z).round().max(2.0);
    (width, height)
}

fn zoomed_out_unit_bar_fill(
    strip: &mut TechnoExtras,
    left: f32,
    top: f32,
    outer_w: f32,
    outer_h: f32,
    inv: f32,
    draw_backing: bool,
    ratio: f64,
    force_min_one: bool,
    fill_color: [f32; 3],
    empty_color: [f32; 3],
) {
    let (pad_x, pad_top, inner_h) = if draw_backing && outer_h >= 3.0 {
        (1.0, 1.0, outer_h - 2.0)
    } else {
        (0.0, 0.0, (outer_h - 1.0).max(1.0))
    };
    let inner_w = (outer_w - 2.0 * pad_x).max(1.0);
    if draw_backing {
        strip
            .solid_backgrounds
            .push(solid_quad([left, top], [outer_w * inv, outer_h * inv], SOLID_BAR_DARK));
    } else {
        strip.solid_backgrounds.push(solid_quad(
            [left, top + inner_h * inv],
            [outer_w * inv, inv],
            SOLID_BAR_DARK,
        ));
    }
    let filled_w = if force_min_one || ratio > 0.0 {
        ((ratio * f64::from(inner_w)).round() as f32).clamp(1.0, inner_w)
    } else {
        0.0
    };
    let inner_left = left + pad_x * inv;
    let inner_top = top + pad_top * inv;
    if filled_w > 0.0 {
        strip.solid_fills.push(solid_quad(
            [inner_left, inner_top],
            [filled_w * inv, inner_h * inv],
            fill_color,
        ));
    }
    let empty_w = inner_w - filled_w;
    if empty_w > 0.0 {
        strip.solid_fills.push(solid_quad(
            [inner_left + filled_w * inv, inner_top],
            [empty_w * inv, inner_h * inv],
            empty_color,
        ));
    }
}

fn emit_zoomed_out_unit_bars(
    entity: &ObjectRecord,
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    overlay: &crate::render::selection_overlay::SelectionOverlay,
    class: HealthClass,
    infantry: bool,
    num_pips: u32,
    anchor: (f32, f32),
    draw_background: bool,
    hide_pips: bool,
    band: HealthBand,
    zoom: f32,
    strip: &mut TechnoExtras,
) {
    let z = sanitize_zoom_out(zoom);
    let inv = 1.0 / z;
    let (outer_w, outer_h) = zoomed_out_unit_bar_size(infantry, z);
    let mut center = None;
    health_templates::bar(class, false, Some((band, 1, num_pips as i32)), anchor, |pip| {
        center = Some((
            pip.point.0 + health_templates::unit_row_half_width(num_pips),
            pip.point.1,
        ));
    });
    let fallback_center = if infantry {
        (anchor.0 + 2.0, anchor.1 - 24.0)
    } else {
        (anchor.0 + 1.0, anchor.1 - 25.0)
    };
    let (mx, my) = center.unwrap_or(fallback_center);
    let left = mx - (outer_w / 2.0).floor() * inv;
    let top = my - (outer_h / 2.0).floor() * inv;
    // Stack the shield bar directly above the health bar with zero overlap.
    // Match classic visibility: unselected inactive/empty shields draw nothing.
    if let Some((shield, ty)) = entity.shield(rules)
        && shield.shows_bar
        && !(shield.hp <= 0 && ty.pips_hide_if_no_strength())
    {
        let globals = rules.shield_globals();
        let strength = ty.strength();
        let has_shield = shield.active && strength != 0 && shield.hp > 0;
        if entity.selected || has_shield {
            let ratio = if has_shield {
                (f64::from(shield.hp) / f64::from(strength)).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let frame = shield_pip_frame(false, shield.hp, ty, globals);
            let shield_color = overlay.pip_color(frame, SOLID_SHIELD_FALLBACK);
            zoomed_out_unit_bar_fill(
                strip,
                left,
                top - outer_h * inv,
                outer_w,
                outer_h,
                inv,
                entity.selected,
                ratio,
                has_shield,
                shield_color,
                SOLID_BAR_EMPTY,
            );
        }
    }
    if hide_pips {
        if draw_background {
            strip
                .solid_backgrounds
                .push(solid_quad([left, top], [outer_w * inv, outer_h * inv], SOLID_BAR_DARK));
        }
    } else {
        let ratio = if object.strength != 0 {
            (f64::from(entity.health.current()) / f64::from(object.strength)).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let fill_color = zoomed_out_band_color(overlay, false, band);
        zoomed_out_unit_bar_fill(
            strip,
            left,
            top,
            outer_w,
            outer_h,
            inv,
            draw_background,
            ratio,
            true,
            fill_color,
            SOLID_BAR_EMPTY,
        );
    }
}

fn emit_zoomed_out_diagonal_bar(
    strip: &mut TechnoExtras,
    start: (f32, f32),
    steps: i32,
    filled: i32,
    fill_h: f32,
    inv: f32,
    fill_color: [f32; 3],
    empty_color: [f32; 3],
) {
    let seg_w = 2.0 * inv;
    let rail_h = (fill_h + 1.0) * inv;
    let fill_h_w = fill_h * inv;
    for i in 0..steps {
        let x = start.0 - 2.0 * i as f32 * inv;
        let y = start.1 + i as f32 * inv;
        strip
            .solid_backgrounds
            .push(solid_quad([x, y], [seg_w, rail_h], SOLID_BAR_DARK));
        let color = if i < filled { fill_color } else { empty_color };
        strip
            .solid_fills
            .push(solid_quad([x, y], [seg_w, fill_h_w], color));
    }
}

fn emit_zoomed_out_building_bars(
    entity: &ObjectRecord,
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    overlay: &crate::render::selection_overlay::SelectionOverlay,
    start: (f32, f32),
    num_pips: i32,
    band: HealthBand,
    zoom: f32,
    strip: &mut TechnoExtras,
) {
    let z = sanitize_zoom_out(zoom);
    let inv = 1.0 / z;
    let steps = ((num_pips as f32 * z * 2.0).round() as i32).max(3);
    let fill_h = if z >= 0.4 { 2.0 } else { 1.0 };
    let empty_default = SOLID_BAR_EMPTY;
    // Shield bar sits cleanly parallel above the health bar along the roof edge.
    if let Some((shield, ty)) = entity.shield(rules)
        && shield.shows_bar
        && !(shield.hp <= 0 && ty.pips_hide_if_no_strength())
    {
        let globals = rules.shield_globals();
        let strength = ty.strength();
        let filled = if shield.active && strength != 0 {
            ((f64::from(shield.hp) / f64::from(strength) * f64::from(steps)).round() as i32)
                .clamp(1, steps)
        } else {
            0
        };
        let frame = shield_pip_frame(true, shield.hp, ty, globals);
        let shield_color = overlay.pip_color(frame, SOLID_SHIELD_FALLBACK);
        let empty_frame = ty
            .pips_building_empty()
            .or_else(|| globals.pips_building_empty())
            .unwrap_or(0);
        let empty_color = if empty_frame == 0 {
            empty_default
        } else {
            overlay.pip_color(
                usize::try_from(empty_frame.max(0)).unwrap_or(0),
                empty_default,
            )
        };
        emit_zoomed_out_diagonal_bar(
            strip,
            (start.0, start.1 - (fill_h + 1.0) * inv),
            steps,
            filled,
            fill_h,
            inv,
            shield_color,
            empty_color,
        );
    }
    if !object.health_bar_hide_pips() {
        let filled = {
            use crate::util::native_x87::MaskedX87Chop53 as X87;
            X87::ftol_i32_low_masked(X87::mul(
                entity.health.ratio(object.strength),
                X87::load_i32(steps),
            ))
            .clamp(1, steps)
        };
        let fill_color = zoomed_out_band_color(overlay, true, band);
        emit_zoomed_out_diagonal_bar(
            strip,
            start,
            steps,
            filled,
            fill_h,
            inv,
            fill_color,
            empty_default,
        );
    }
}

/// The part of the wheel zoom a unit's health strip keeps its pixels
/// against. It grows with the battlefield by whole steps only (twice its
/// pixels from 200%, HD art's start zoom), so its one-pixel border and pips
/// stay sharp and even (issue 3097); zoomed out it keeps its pixels.
fn unit_strip_pixel_zoom(zoom: f32) -> f32 {
    // Within 1/64 below a step counts as that step: four wheel notches from
    // 100% reach 200% only to f32 precision.
    zoom / (zoom + 1.0 / 64.0).floor().max(1.0)
}

/// The point of a unit's health strip that wheel zoom keeps where the world
/// puts it: the middle of its full row of `pips` pips, from its first pip's
/// picture (`fills[first_pip]`) whatever its health, else its bracket's
/// middle. Kept around the unit's own point instead, a strip keeping its
/// pixels would sink into the unit's zoomed body.
fn unit_strip_middle(strip: &TechnoExtras, first_pip: usize, pips: u32) -> Option<(f32, f32)> {
    let middle = |picture: &SpriteInstance| {
        (
            picture.position[0] + picture.size[0] / 2.0,
            picture.position[1] + picture.size[1] / 2.0,
        )
    };
    match strip.fills.get(first_pip) {
        Some(pip) => {
            let (x, y) = middle(pip);
            Some((x + health_templates::unit_row_half_width(pips), y))
        }
        None => strip.background.as_ref().map(middle),
    }
}

/// Phobos `ShieldClass::DrawShieldBar_Pip`: the entry's own triplet when its
/// X is set, otherwise the global `[AudioVisual] Pips.Shield*` triplet, then
/// the native 5 (building) / 16 (mobile) fallback.
fn shield_pip_frame(
    building: bool,
    hp: i32,
    ty: &crate::rules::phobos_shields::ShieldType,
    globals: &crate::rules::phobos_shields::ShieldGlobals,
) -> usize {
    let local = ty.pips(building);
    let pips = if local[0] != -1 {
        local
    } else {
        globals.pips(building)
    };
    let strength = f64::from(ty.strength());
    let yellow = ty.condition_yellow(globals.condition_yellow());
    let red = ty.condition_red(globals.condition_red());
    let pick = |fallback: i32| usize::try_from(fallback.max(0)).unwrap_or(0);
    if f64::from(hp) > yellow * strength && pips[0] != -1 {
        pick(pips[0])
    } else if f64::from(hp) > red * strength && (pips[1] != -1 || pips[0] != -1) {
        pick(if pips[1] == -1 { pips[0] } else { pips[1] })
    } else if pips[2] != -1 || pips[0] != -1 {
        pick(if pips[2] == -1 { pips[0] } else { pips[2] })
    } else {
        if building { 5 } else { 16 }
    }
}

/// Phobos `DrawShieldBar_Building`/`DrawShieldBar_Other` sprite commands.
/// `bracket` is the native bracket anchor after the class fixed offsets;
fn shield_bar_instances(
    entity: &ObjectRecord,
    rules: &RuleSet,
    shape: &crate::render::selection_overlay::CenteredShapeStrip,
    overlay: &crate::render::selection_overlay::SelectionOverlay,
    length: i32,
    bracket: (f32, f32),
    bracket_delta: f32,
    strip: &mut TechnoExtras,
) {
    let Some((shield, ty)) = entity.shield(rules) else {
        return;
    };
    if !shield.shows_bar || (shield.hp <= 0 && ty.pips_hide_if_no_strength()) {
        return;
    }
    let globals = rules.shield_globals();
    let building = entity.category() == EntityCategory::Structure;
    let strength = ty.strength();
    let total = if shield.active && strength != 0 {
        ((f64::from(shield.hp) / f64::from(strength) * f64::from(length)).round() as i32)
            .clamp(1, length.max(1))
    } else {
        0
    };
    let frame = shield_pip_frame(building, shield.hp, ty, globals);
    let depth = if building { 0.0006 } else { 0.0005 };
    let instance = |frame: usize, point: (f32, f32)| {
        shape.instance(frame, point, depth).map(|mut instance| {
            instance.palette_light = crate::render::palette_light::PaletteLight::plain(53, 1000);
            instance
        })
    };
    if building {
        let empty_frame = ty
            .pips_building_empty()
            .or_else(|| globals.pips_building_empty())
            .unwrap_or(0);
        let empty_frame = usize::try_from(empty_frame.max(0)).unwrap_or(0);
        // The built-in shield template lays the bar out
        // (`health_templates`): full pips, then empty ones, walking [-4,+2].
        health_templates::shield_pips(
            HealthClass::Building,
            (0..total.max(0))
                .map(|_| frame)
                .chain((total.max(0)..length).map(|_| empty_frame)),
            bracket,
            |frame, point| strip.fills.extend(instance(frame, point)),
        );
        return;
    }
    let base = (
        bracket.0,
        bracket.1 + (bracket_delta + ty.bracket_delta() as f32 - 3.0),
    );
    let custom_background = ty
        .pips_background()
        .or_else(|| globals.pips_background())
        .and_then(|name| overlay.shield_background(name));
    let infantry = entity.category() == EntityCategory::Infantry;
    let custom = custom_background.is_some();
    let board = custom_background.or_else(|| overlay.pipbrd());
    if entity.selected
        && let Some(board) = board
    {
        let board_frame = if custom {
            0
        } else if board.frame_count() > 2 {
            2 + usize::from(infantry)
        } else {
            usize::from(infantry)
        };
        let offset = length + 1 + if infantry { length + 1 } else { 0 };
        // Phobos DrawShieldBar_Other (0x6F683C) draws PIPBRD with E00;
        // keep its texture/material separate from the following PIPS/600.
        // https://github.com/Phobos-developers/Phobos/blob/b90ab4bcba3f4b0b8ce74d2119ac0d561eaccc8f/src/New/Entity/ShieldClass.cpp#L1195-L1209
        strip.shield_background = health_templates::mark(Mark::ShieldBackground, None, board_frame)
            .and_then(|(board_frame, shift)| {
                board.instance(
                    board_frame,
                    health_templates::shifted((base.0 + offset as f32, base.1), shift),
                    depth,
                )
            })
            .map(|mut instance| {
                instance.palette_light =
                    crate::render::palette_light::PaletteLight::plain(53, 1000);
                instance
            });
    }
    health_templates::shield_pips(
        if infantry {
            HealthClass::Infantry
        } else {
            HealthClass::Vehicle
        },
        (0..total.max(0)).map(|_| frame),
        base,
        |frame, point| strip.fills.extend(instance(frame, point)),
    );
}

/// Phobos `TechnoExt::DrawInsignia`'s visibility half
/// (<https://github.com/Phobos-developers/Phobos/blob/b90ab4bcba3f4b0b8ce74d2119ac0d561eaccc8f/src/Ext/Techno/Body.Visuals.cpp#L128-L154>):
/// the type whose insignia the player (`observer_id`) sees, the worn one
/// while a disguise fools the player, or `None` when the draw is refused.
/// `isObserver` is `HouseClass::IsCurrentPlayerObserver()`, the player being
/// an observer house, and `pOwner->IsAlliedWith(HouseClass::CurrentPlayer)`
/// asks the owner's ally mask for the player, as the Ares insignia gate does.
fn phobos_insignia_type<'r>(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: &'r RuleSet,
    observer_id: Option<crate::sim::intern::InternedId>,
    disguised: bool,
) -> Option<&'r crate::rules::object_type::ObjectType> {
    let globals = rules.phobos_draw_globals();
    let is_observer = sim.session().watcher_observes()
        || sim.session().replay_observer()
        || observer_id.is_some_and(|player| sim.session().is_observer_house(player));
    let allied_with_player = |owner: crate::sim::intern::InternedId| {
        observer_id.is_some_and(|player| {
            sim.house_alliances()
                .is_allied(sim.interner(), owner, player)
        })
    };
    let mut object = sim.interner().object_type(entity.type_ref(), rules)?;
    let mut house = Some(entity.owner());
    // L135-L136: the worn-type branch is entered only while neither the
    // observer nor the real owner's `DisguiseBlinkingVisibility` audience sees
    // through the blink. The native call is
    // `CanTargetHouse(flags, pOwner, pCurrent)`: owner is source, player is
    // target, and the owner's country/house type may override the global flags.
    let owner_country = sim
        .houses()
        .get(&entity.owner())
        .and_then(|house| house.country());
    let blinking_flags = owner_country
        .and_then(|country| {
            rules.country_disguise_blinking_visibility(sim.interner().resolve(country))
        })
        .unwrap_or(globals.disguise_blinking_visibility);
    let blinking_visible = is_observer
        || observer_id.is_some_and(|player| {
            crate::sim::combat::can_target_house(
                blinking_flags,
                entity.owner(),
                player,
                sim.houses(),
                sim.house_alliances(),
                sim.interner(),
            )
        });
    if disguised
        && !blinking_visible
        && let Some(disguise) = entity.details().disguise.as_ref()
    {
        let mut worn_object = false;
        if let Some(type_id) = disguise.type_id() {
            let name = sim.interner().resolve(type_id);
            if let Some(worn) = rules.object(name) {
                object = worn;
                house = disguise.house();
                worn_object = true;
            }
        }
        // L144: a terrain disguise hides the rank from all but the observer
        // and the players the real owner counts as allies.
        if !worn_object && !(is_observer || allied_with_player(entity.owner())) {
            return None;
        }
    }
    // L150-L151: `Insignia.ShowEnemy` falls back to `[General] EnemyInsignia`.
    let show_enemy = object
        .phobos_insignia
        .show_enemy
        .unwrap_or(globals.enemy_insignia);
    (house.is_some_and(allied_with_player) || is_observer || show_enemy).then_some(object)
}

/// Phobos `TechnoExt::DrawInsignia`: the custom/stock rank shape, frame,
/// screen position and custom SHP name for one Techno, or `None` when the
/// draw is refused ([`phobos_insignia_type`]). The
/// hook replaces the native rank block whenever the Phobos switch is on, so
/// the stock negative-rank frame19 arm is not reached.
fn phobos_insignia_draw<'a>(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: &RuleSet,
    overlay: &'a crate::render::selection_overlay::SelectionOverlay,
    observer_id: Option<crate::sim::intern::InternedId>,
    disguised: bool,
    hovered_id: Option<u64>,
    sx: f32,
    sy: f32,
) -> Option<(
    &'a crate::render::selection_overlay::CenteredShapeStrip,
    usize,
    (f32, f32),
    Option<String>,
)> {
    let globals = rules.phobos_draw_globals();
    if globals.only_on_selected && !entity.selected && hovered_id != Some(entity.stable_id()) {
        return None;
    }
    let object = phobos_insignia_type(sim, entity, rules, observer_id, disguised)?;
    use crate::sim::combat::veterancy::{raw_is_elite, raw_is_veteran};
    let raw = entity.veterancy.raw();
    let rank = if raw_is_elite(raw) {
        2
    } else if raw_is_veteran(raw) {
        1
    } else {
        0
    };
    let weapon = object
        .gunner_turrets
        .is_gunner()
        .then(|| entity.current_weapon_number())
        .and_then(|index| usize::try_from(index).ok());
    let passengers = (object.passengers > 0)
        .then(|| {
            let index = entity.hud.more().map_or(0, |hud| {
                if object.phobos_passengers_by_size {
                    hud.passenger_size
                } else {
                    hud.passenger_count
                }
            });
            index.min(object.passengers)
        })
        .and_then(|index| usize::try_from(index).ok());
    let insignia = object.phobos_insignia.select(weapon, passengers);
    // Each variant assigns its retained SHP pointer in base, passenger, weapon
    // order; a null pointer leaves the previous shape. The retained pointer is
    // the newest applied file that loaded, so walk each history backwards.
    let mut shape = None;
    for layer in &insignia.layers {
        if let Some(found) = layer[rank]
            .iter()
            .rev()
            .find_map(|name| Some((overlay.insignia_shape(name)?, name)))
        {
            shape = Some(found);
        }
    }
    let (shape, custom) = match shape {
        Some((shape, name)) => (shape, Some(name.clone())),
        None => (overlay.pips()?, None),
    };
    let frame = usize::try_from(insignia.frame(rank, custom.is_some())?).ok()?;
    let (mut x, mut y) = (sx, sy);
    match entity.category() {
        EntityCategory::Infantry => {
            x += globals.adjust_infantry[0] as f32;
            y += globals.adjust_infantry[1] as f32;
        }
        EntityCategory::Structure => {
            if let Some(anchor) = globals.buildings_anchor {
                (x, y) = crate::app::presentation::digital_display::building_bracket(
                    entity, object, rules, anchor,
                );
            }
            x += globals.adjust_buildings[0] as f32;
            y += globals.adjust_buildings[1] as f32;
        }
        _ => {
            x += globals.adjust_units[0] as f32;
            y += globals.adjust_units[1] as f32;
        }
    }
    if globals.use_pixel_selection_bracket_delta {
        y += object.pixel_selection_bracket_delta as f32;
    }
    Some((shape, frame, (x, y), custom))
}

/// Ares.dll 0x1004E0F1..0x1004E149 checks the owner's ally mask for the
/// viewer and compares the viewer to the observer house (0xAC1198).
fn ares_insignia_visible(
    sim: &crate::sim::world::Simulation,
    owner: crate::sim::intern::InternedId,
    viewer: Option<crate::sim::intern::InternedId>,
    show_enemy: bool,
) -> bool {
    show_enemy
        || sim.session().watcher_observes()
        || sim.session().replay_observer()
        || viewer.is_some_and(|viewer| {
            sim.house_alliances()
                .is_allied(sim.interner(), owner, viewer)
                || sim.session().is_observer_house(viewer)
        })
}

/// `(veteran, elite, negative)` PIPS.SHP frame numbers on the stock strip.
///
/// Retail RA2's `ra2.mix -> conquer.mix` copy has 19 frames; YR's
/// `ra2md.mix -> conqmd.mix` has 21. YR inserts an extra magenta pip at 12,
/// so from there on every later frame is one slot higher. Inspecting both
/// strips: RA2 13=single star, 14=three stars, 18=negative marker (YR puts
/// them at 14, 15 and 19). Drawing YR's numbers over RA2's strip shows one
/// star as three stars and three stars as the green ammo pip.
fn stock_rank_frames() -> (usize, usize, usize) {
    if crate::util::ra2_launch::enabled() {
        (13, 14, 18)
    } else {
        (14, 15, 19)
    }
}

/// Frame of the filled Ammo magazine pip on PIPS2.SHP (stock ORCA/Harrier
/// scale row).
///
/// Same divergence as [`stock_rank_frames`]: retail RA2's `conquer.mix` copy
/// has 19 frames and YR's `conqmd.mix` has 21. YR inserts an extra magenta
/// pip at 12, so from there every later frame is one slot higher. Inspecting
/// both strips: RA2 12 = green filled magazine, 13 = dark empty magazine;
/// YR 13 = green filled magazine, 14 = dark empty magazine. Drawing YR's 13
/// over RA2's strip selects the dark empty frame, so a loaded aircraft's
/// pips look empty.
fn stock_ammo_pip_frame() -> u8 {
    ammo_pip_frame_for(crate::util::ra2_launch::enabled())
}

fn ammo_pip_frame_for(ra2: bool) -> u8 {
    if ra2 { 12 } else { 13 }
}

/// Ares `TechnoClass_DrawVeterancy` (Ares.dll 1004E0C0, hook 0x70A990),
/// which replaces the stock rank leaf; Phobos's `DrawInsignia` replaces it
/// in turn. The rank shape, frame and custom SHP name, or `None`:
/// - 1004E0F1..1004E149: the player, an ally of the owner or the observer
///   sees it; anyone else only with `Insignia.ShowEnemy`, else `[General]
///   EnemyInsignia`;
/// - 1004E14F..1004E1A7: Veterancy at 2.0 is elite (PIPS 15), at 1.0
///   veteran (14), else rookie (none, no negative frame 19); the rank's
///   custom SHP replaces PIPS with frame 0;
/// - 1004E1AB..1004E1D5: a nonnegative `InsigniaFrame` replaces that frame.
///
/// The caller keeps the stock offsets, PALETTE.PAL, E00 and Z -2 it draws
/// with (1004E1D7..1004E228). Its TechnoTypeExt and RulesExt keys are read
/// only the Ares way, so the caller asks [`RuleSet::ares_form`].
fn ares_insignia_draw<'a>(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
    overlay: &'a crate::render::selection_overlay::SelectionOverlay,
    observer_id: Option<crate::sim::intern::InternedId>,
) -> Option<(
    &'a crate::render::selection_overlay::CenteredShapeStrip,
    usize,
    Option<String>,
)> {
    use crate::sim::combat::veterancy::{raw_is_elite, raw_is_veteran};
    let insignia = &object.ares_insignia;
    let show_enemy = insignia
        .show_enemy
        .unwrap_or_else(|| rules.ares_enemy_insignia());
    if !ares_insignia_visible(sim, entity.owner(), observer_id, show_enemy) {
        return None;
    }
    let raw = entity.veterancy.raw();
    let (veteran_frame, elite_frame, _) = stock_rank_frames();
    let (rank, stock_frame) = if raw_is_elite(raw) {
        (2, elite_frame as i32)
    } else if raw_is_veteran(raw) {
        (1, veteran_frame as i32)
    } else {
        (0, -1)
    };
    let custom = insignia.images[rank]
        .iter()
        .rev()
        .find_map(|name| Some((overlay.insignia_shape(name)?, name)));
    let (shape, default_frame, name) = match custom {
        Some((shape, name)) => (shape, 0, Some(name.clone())),
        None => (overlay.pips()?, stock_frame, None),
    };
    let frame = match insignia.frames[rank] {
        frame if frame < 0 => default_frame,
        frame => frame,
    };
    usize::try_from(frame)
        .ok()
        .map(|frame| (shape, frame, name))
}

/// DrawExtras' wrench test (`0x006F5253`): a repairing building. Ares
/// TechnoClass_DrawExtras_PowerOff (10049FE0, hook 0x6F526C) draws none over
/// a building warping out (+0x270, +0x271) and shows it to a player not
/// allied with the owner only while the building is uncloaked and
/// `[General] EnemyWrench=` holds; an observer (no viewer) sees it. The
/// hook's power-off marker is [`power_off_marker_admitted`]. The hook runs
/// when the Rules were read the Ares way (`RuleSet::ares_form`), which
/// `EnemyWrench=` and the power toggle's marker state need.
fn repair_wrench_admitted(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: Option<&RuleSet>,
    local_owner: Option<&str>,
) -> bool {
    let ares_form = rules.is_some_and(RuleSet::ares_form);
    let repairing = entity.category() == EntityCategory::Structure && entity.repairing;
    if ares_form {
        let observer = sim.session().is_observer_view()
            || local_owner
                .and_then(|name| sim.interner().get(name))
                .is_none_or(|viewer| sim.session().is_observer_house(viewer));
        repairing
            && !entity.is_warped_out()
            && !entity.is_warping_in()
            && (observer
                || local_owner
                    .and_then(|name| sim.interner().get(name))
                    .is_none_or(|viewer| {
                        sim.house_alliances()
                            .is_allied(sim.interner(), viewer, entity.owner())
                    })
                || (entity
                    .details()
                    .cloak
                    .as_ref()
                    .is_none_or(|cloak| cloak.state() == 0)
                    && rules.is_none_or(RuleSet::ares_enemy_wrench)))
    } else {
        repairing
    }
}

/// Ares power-off marker over a building whose last power toggle switched it
/// off, shown for the local player's buildings or in any observer view.
fn power_off_marker_admitted(sim: &crate::sim::world::Simulation, entity: &ObjectRecord) -> bool {
    entity.category() == EntityCategory::Structure
        && entity.hud.toggled_off()
        && (sim.house_is_human_player(entity.owner()) || sim.session().is_observer_view())
}

/// The Ares hook's frame for both markers (10049FE0): the shape's own frame
/// count spread over a cycle of `SpeedNormalize(14) / 4` frames (at least
/// 2), where the stock wrench spreads frames 0..=6 over the cycle less one.
fn ares_status_marker_frame(
    frame: i32,
    options: &crate::sim::game_options::GameOptions,
    frames: usize,
) -> i32 {
    let cycle = (options.speed_normalize(14) / 4).max(2);
    (frames as i32).wrapping_mul(frame % cycle) / cycle
}

/// One Techno DrawExtras6F5190 parent: clock, wrench, rank, then health6F64A0.
/// Rank70A990 precedes the selected/hovered health gate at6F5388. It uses
/// the shared cloak/disguise and raw Veterancy owners, with opaque status art.
/// Ordinary MTNK is executed in procedural_drawing_oracle/unit_rank.json;
/// other locomotor +68 overrides and promoted-Building lifecycle remain open.
///
/// Building6F64A0..6839 projects Dimension2's upper edge and draws raw PIPS
/// frames1/2/4 followed by frame0. Infantry6F6852..68E3 uses8 pips and PIPBRD1:
/// pip(-5,delta-24), background(11,delta-25). Other mobile6F68E8..6976 uses17
/// and PIPBRD0: pip(-15,delta-25), background(1,delta-26). The common centered
/// resource owns every frame's original origin and index plane (4AED70).
/// Source/executable controls: procedural_drawing_oracle/building_health.json
/// and unit_health.json. Stock selected/hovered GAPOWR and mobile coverage;
/// conditional pip/status tails remain with their existing owners.
/// Clock prefix6F519B..524E and its body/parent overlap execute in
/// procedural_drawing_oracle/bomb_clock.json with physical BOMBCURS/MOUSEPAL.
/// No RNG, timer, detach or retained presentation state changes here.
pub(crate) fn techno_extras_for_parent(
    sim: &crate::sim::world::Simulation,
    entity: &ObjectRecord,
    rules: Option<&RuleSet>,
    overlay: &crate::render::selection_overlay::SelectionOverlay,
    hovered_id: Option<u64>,
    local_owner: Option<&str>,
    viewport: StatusViewport,
    health_bars: HealthBarMode,
) -> TechnoExtras {
    let mut strip = TechnoExtras::default();
    // DrawExtras6F51AA precedes every status family. Display/lifecycle/body
    // admission remains the existing shared owner, independent of selection.
    if entity.sinking || entity.inside_transport {
        return strip;
    }
    // The bomb clock, the 10049FE0 markers and the firestorm wall's bar
    // follow `RuleSet::ares_form`, as `Simulation::bomb_clock_frame`, the
    // power toggle and BuildingTypeExt do; the submerged strip follows
    // `RuleSet::ares`.
    let ares_form = rules.is_some_and(RuleSet::ares_form);
    let ares = rules.is_some_and(RuleSet::ares);
    let local_owner_id = local_owner.and_then(|name| sim.interner().get(name));
    //6F519B..524E clock and6F5253..5345 wrench precede observer/selection
    // admission. Both use the existing per-parent MOUSEPAL N1 material; the
    // clock's886FA0 clip is the tactical viewport, not a sprite's body bounds.
    // `local_owner` is the frame's local player, whom `hud` answers for.
    let observer_view = sim.session().is_observer_view();
    let bomb = entity.hud.bomb();
    let bomb_visible = bomb.is_some_and(|bomb| {
        viewport.ignore_visibility
            || observer_view
            || (local_owner.is_some() && bomb.seen_by_observer)
    });
    let repairing = repair_wrench_admitted(sim, entity, rules, local_owner);
    // Ares 10049FE0 replaces the wrench block (hook 0x6F526C, resuming at
    // 0x6F5347) when the Rules were read the Ares way: each marker needs its
    // loaded SHP, and the power-off marker joins the wrench behind the same
    // shroud test.
    let repairing = if ares_form {
        repairing && overlay.repair_wrench().is_some()
    } else {
        repairing
    };
    let power_off = if ares_form {
        overlay.power_off().is_some() && power_off_marker_admitted(sim, entity)
    } else {
        false
    };
    if (bomb_visible || repairing || power_off)
        && (viewport.ignore_visibility
            || local_owner_id
                .zip(sim.resolved_terrain())
                .is_some_and(|(viewer, terrain)| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                    !crate::sim::vision::cell_is_shrouded(
                        sim.fog(),
                        &cells,
                        viewer,
                        (entity.position.rx(), entity.position.ry()),
                    )
                }))
    {
        // Virtual+AC: Building459EF0 uses Location-128XY; the ordinary
        // mobile5F65A0 uses its existing GetCoords owner. Tactical6D2140
        // projects integer XYZ, independently of the status caller's point.
        let render = if entity.category() == EntityCategory::Structure {
            crate::sim::movement::ground_pose::building_render_order_parts(
                entity.hud.location,
                false,
                false,
            )
            .0
        } else {
            entity.hud.center()
        };
        let point = crate::util::lepton::absolute_leptons_to_screen(render.x, render.y, render.z);
        // Each mark through its built-in template (`health_templates`), which
        // picks its picture and may move it.
        let prefix = |shape: &crate::render::selection_overlay::CenteredShapeStrip,
                      mark: Mark,
                      frame: usize,
                      shift: f32| {
            let (frame, offset) = health_templates::mark(mark, None, frame)?;
            let at = health_templates::shifted((point.0 + shift, point.1 + shift), offset);
            let mut instance = shape.instance(frame, at, 0.0)?;
            // Init52C1D8 MOUSEPAL N1; E00/493DF0 consumes A with zero
            // row offsets and performs opaque packed stores, bypassing Z.
            instance.palette_light = crate::render::palette_light::PaletteLight::plain(1, 1000);
            in_view(
                instance.position[0],
                instance.position[1],
                instance.size[0],
                instance.size[1],
                viewport.camera[0],
                viewport.camera[1],
                viewport.size[0],
                viewport.size[1],
                48.0,
            )
            .then_some(instance)
        };
        // Ares hook 0x6F523C (10056CC0) draws the bomb weapon's
        // `IvanBomb.Image` in place of BOMBCURS.SHP, and hook 0x438A00
        // (100568C0) counts the frame over that image.
        let images: &[String] = if ares_form {
            bomb.map_or(&[][..], |bomb| &bomb.images[..])
        } else {
            &[]
        };
        if bomb_visible
            && rules.is_some()
            && let (Some(bomb), Some((image, shape))) = (bomb, overlay.bomb_image(images))
            && let Some(frame) = bomb.clock_frame(
                sim.session().binary_frame() as i32,
                shape.frame_count(),
                ares_form,
            )
            && let Ok(frame) = usize::try_from(frame)
        {
            strip.bomb_clock = prefix(shape, Mark::BombClock, frame, 0.0);
            strip.bomb_image = image;
        }
        let binary_frame = sim.session().binary_frame() as i32;
        let options = sim.session().game_options();
        if repairing && let Some(shape) = overlay.repair_wrench() {
            let frame = if ares_form {
                ares_status_marker_frame(binary_frame, options, shape.frame_count())
            } else {
                repair_wrench_frame(binary_frame, options)
            };
            // With a power-off marker shown, 10049FE0 moves the wrench 7
            // pixels up and left.
            let shift = if power_off { -7.0 } else { 0.0 };
            if let Ok(frame) = usize::try_from(frame) {
                strip.wrench = prefix(shape, Mark::Wrench, frame, shift);
            }
        }
        // 10049FE0 draws the marker after the wrench, 18 pixels down and
        // right of the point when the wrench shows.
        if ares_form
            && power_off
            && let Some(shape) = overlay.power_off()
            && let Ok(frame) = usize::try_from(ares_status_marker_frame(
                binary_frame,
                options,
                shape.frame_count(),
            ))
        {
            strip.power_off = prefix(
                shape,
                Mark::PowerOff,
                frame,
                if repairing { 18.0 } else { 0.0 },
            );
        }
    }
    if admitted_techno_observer(sim, entity, local_owner_id).is_none() {
        return strip;
    }
    // Tactical6D9676 dispatches Object5F65A0/Building447AC0 GetCoords;
    //6D9691..9726 projects integer XYZ before subtracting the camera.
    let coord = entity.hud.center();
    let (sx, sy) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
    let object = rules.and_then(|rules| sim.interner().object_type(entity.type_ref(), rules));
    let instance = |shape: &crate::render::selection_overlay::CenteredShapeStrip,
                    frame: usize,
                    point: (f32, f32),
                    depth: f32| {
        let mut instance = shape.instance(frame, point, depth)?;
        // E00 rank/background reads tactical A; 600 fills bypass A. The renderer
        // chooses those bindings; both use the same plain N53 Convert.
        instance.palette_light = crate::render::palette_light::PaletteLight::plain(53, 1000);
        Some(instance)
    };
    // The rank insignia at `point` through its built-in template, which
    // places the stock and Ares leaves' by class.70AA20..AA4F: opaque PIPS
    // E00, plain53/1000, A-consuming/no-Z. Its -2 Z-adjust is unused by this
    // leaf; do not inherit body FX.
    let rank = |shape: &crate::render::selection_overlay::CenteredShapeStrip,
                frame: usize,
                point: (f32, f32)| {
        health_templates::mark(Mark::Rank, Some(HealthClass::of(entity.category())), frame)
            .and_then(|(frame, offset)| {
                instance(
                    shape,
                    frame,
                    health_templates::shifted(point, offset),
                    0.0006,
                )
            })
            .filter(|rank| viewport.contains(rank))
            .map(|mut rank| {
                rank.z_adjust = -2.0;
                rank
            })
    };
    //6F534E..5382: +C8's canonical observer-disguise query is distinct
    // from drawing disguise art; +68 uses VisualCharacter's screen(0,NULL)
    // query. The first screen argument means graphical client, not force_sensor.
    // Both are captured for the frame's local player, `local_owner`.
    let observer_id = local_owner_id;
    let disguised = observer_id.is_some() && entity.seen.disguised_to_observer;
    let character = entity.seen.visual_character;
    // Ares replaces this leaf (hook 0x70A990) when the Rules were read the
    // Ares way; Phobos's DrawInsignia replaces both while its switch is on.
    let phobos = rules.is_some_and(|rules| rules.phobos());
    if phobos {
        if character != 5
            && let Some(rules) = rules
            && let Some((shape, frame, point, insignia)) = phobos_insignia_draw(
                sim,
                entity,
                rules,
                overlay,
                observer_id,
                disguised,
                hovered_id,
                sx,
                sy,
            )
        {
            strip.rank = rank(shape, frame, point);
            strip.rank_insignia = strip.rank.is_some().then_some(insignia).flatten();
        }
    } else {
        if !ares_form && !disguised && character != 5 {
            use crate::sim::combat::veterancy::{raw_is_elite, raw_is_negative, raw_is_veteran};
            //70A999's +88 getter is discarded (Unit741490, Building459EE0);
            // there is no Trainable gate.70A9B2/C2/D2 tests the raw accumulator,
            // not the cached/quantized rank. A negative value selects frame19.
            let raw = entity.veterancy.raw();
            let (veteran_frame, elite_frame, negative_frame) = stock_rank_frames();
            let frame = if raw_is_veteran(raw) {
                Some(veteran_frame)
            } else if raw_is_elite(raw) {
                Some(elite_frame)
            } else if raw_is_negative(raw) {
                Some(negative_frame)
            } else {
                None
            };
            if let (Some(frame), Some(shape)) = (frame, overlay.pips()) {
                strip.rank = rank(shape, frame, (sx, sy));
            }
        }
        if ares_form
            && !disguised
            && character != 5
            && let (Some(rules), Some(object)) = (rules, object)
            && let Some((shape, frame, insignia)) =
                ares_insignia_draw(sim, entity, object, rules, overlay, observer_id)
        {
            strip.rank = rank(shape, frame, (sx, sy));
            strip.rank_insignia = strip.rank.is_some().then_some(insignia).flatten();
        }
    }
    let player_viewer_id = (!observer_view).then_some(observer_id).flatten();
    let widened = health_strip_widened(
        sim,
        entity,
        health_bars,
        object.is_some_and(|object| entity.health.is_full(object.strength)),
        player_viewer_id,
        viewport.ignore_visibility,
    );
    let permanent = object.is_some_and(|object| object.health_bar_permanent());
    let (draw_background, draw_health) = health_strip_visibility(
        sim,
        entity,
        hovered_id,
        player_viewer_id,
        widened,
        permanent,
        ares,
    );
    if !draw_health {
        return strip;
    }
    // Phobos `HealthBar.Hide=` skips the native health draw, shield bar
    // included; the object's marks and DigitalDisplay are separate families.
    if object.is_some_and(|object| object.health_bar_hide()) {
        return strip;
    }
    // Phobos `HealthBar.Permanent.PipScale=`: an idle permanent bar keeps
    // only its health pips unless this is set (0x6F67E8 / 0x6F6A58).
    let show_pip_scale = !permanent
        || entity.selected
        || hovered_id == Some(entity.stable_id())
        || object.is_some_and(|object| object.health_bar_permanent_pip_scale());
    // Both 6F65D7 and 6F697C use Object5F5C60 then multiply/ftol 7C5F00.
    // Keep the shared health/numeric owners and the signed [1,N] clamp.
    let filled_count = |strength: i32, count: i32| {
        use crate::util::native_x87::MaskedX87Chop53 as X87;
        X87::ftol_i32_low_masked(X87::mul(
            entity.health.ratio(strength),
            X87::load_i32(count),
        ))
        .clamp(1, count)
    };
    if entity.category() == EntityCategory::Structure {
        let (Some(rules), Some(object), Some(shape)) = (rules, object, overlay.pips()) else {
            return strip;
        };
        // Ares TechnoClass_DrawHealthBar_FirestormWall (100150D0, hook
        // 0x6F64CB): a `Firestorm.Wall` section draws no bar (0x6F6832).
        if ares_form && object.ares_firestorm_wall() {
            return strip;
        }
        let geometry = BuildingBarGeometry::new(rules, object);
        let (ax, ay) = geometry.edge;
        let num_pips = geometry.num_pips;
        // RESIDUAL (dormant, no retail building): with no bar pips native
        // 0x006F677D..0x006F682C still calls DrawPipScale (vt+0x450); VERA
        // returns without the scale pips.
        if num_pips <= 0 {
            return strip;
        }
        // Wheel zoom is a presentation extension, not native6F64A0 behavior.
        // At or above 100%, retain exact PIPS artwork. Below 100%, emit crisp
        // proportional solid diagonal bars so zoomed-out buildings stay legible
        // instead of swelling into overlapping full-thickness diamond pips.
        let band = match crate::sim::combat::health_category(
            entity.health.current(),
            object.strength,
            rules.general.condition_red,
            rules.general.condition_yellow,
        ) {
            0 => HealthBand::Red,
            1 => HealthBand::Yellow,
            _ => HealthBand::Green,
        };
        let start = geometry.first_pip(sx, sy);
        if is_zoomed_out(viewport.zoom) {
            emit_zoomed_out_building_bars(
                entity,
                rules,
                object,
                overlay,
                start,
                num_pips,
                band,
                viewport.zoom,
                &mut strip,
            );
        } else {
            // Phobos `TechnoClass_DrawHealthBar_Buildings 0x6F65D1` ->
            // `DrawShieldBar_Building(length, bound)`, before the native health
            // fill. The building bracket is the Top anchor minus (6,3).
            let bracket = (start.0 - 6.0, start.1 - 3.0);
            shield_bar_instances(
                entity, rules, shape, overlay, num_pips, bracket, 0.0, &mut strip,
            );
            let filled = filled_count(object.strength, num_pips);
            //6F660A/661F use the existing health-category predicates; zero HP
            // does not satisfy IsRed. Raw frame selection is green1/yellow2/red4,
            // the built-in building templates' (`health_templates`).
            strip.fills.reserve(num_pips as usize);
            //6F6658..6774: filled first, then empty frame0, walking [-4,+2].
            // Building PIPS600 bypasses A and Z; the replay owner preserves both
            // original first-Extras and late-Extras positions around the body.
            if !object.health_bar_hide_pips() {
                health_templates::bar(
                    HealthClass::Building,
                    false,
                    Some((band, filled, num_pips)),
                    start,
                    |pip| {
                        strip
                            .fills
                            .extend(instance(shape, pip.frame, pip.point, 0.0006))
                    },
                );
            }
        }
        // Zooming in retains world dimensions; zooming out uses fewer native
        // pixel pips. Cargo/garrison rows retain their existing world geometry.
        //6F659E projects the foundation edge at Z=0;6F682C passes it to
        //the shared709A90 owner. Building rows use PIPS, (+6,-1), step(4,2).
        //Garrison and passenger arms restart at that origin independently.
        // The built-in scale template lays the row out (`health_templates`).
        if show_pip_scale {
            health_templates::scale_pips(
                HealthClass::Building,
                scale_pip_draws(sim, entity, hovered_id, local_owner_id, rules),
                (sx + ax as f32, sy + ay as f32),
                |frame, point| strip.fills.extend(instance(shape, frame, point, 0.0006)),
            );
        }
        // Phobos DrawSelfHealPips building arm, after the stock health/scale
        // rows and before the strip's viewport cull.
        if rules.phobos()
            && let Some((frame, point, selector)) =
                phobos_self_heal_marker(sim, entity, object, rules, sx, sy, 0.0, Some((ax, ay)))
        {
            strip.self_heal = instance(shape, frame, point, 0.0004).map(|mut instance| {
                instance.draw_state =
                    crate::render::draw_state::DrawState::from_native_selector(0, selector);
                instance
            });
        }
        strip.cull_health_to_viewport(viewport);
        return strip;
    }
    let delta = object.map_or(0.0, |object| object.pixel_selection_bracket_delta as f32);
    let infantry = entity.category() == EntityCategory::Infantry;
    // DrawHealthBar's unit arm draws PIPBRD.SHP ([0x00AC1478]) frame 1 for
    // infantry (0x006F68AB) and frame 0 otherwise (0x006F693F), with no limpet
    // term (`health_templates`). Firestorm's limpet +8 (0x0062C3D3..0x0062C409)
    // indexes SELECT.SHP, which gamemd never loads (docs/en/ts-limpets.md).
    let (num_pips, class) = if infantry {
        (UNIT_PIPS_INFANTRY, HealthClass::Infantry)
    } else {
        (UNIT_PIPS_VEHICLE, HealthClass::Vehicle)
    };
    // The built-in unit templates (`health_templates`) give the background's
    // frame and offset and the pip row's start from the lowered draw point.
    let anchor = (sx, sy + delta);
    let zoomed_out = is_zoomed_out(viewport.zoom);
    if !zoomed_out
        && draw_background
        && let Some(shape) = overlay.pipbrd()
    {
        health_templates::bar(class, true, None, anchor, |border| {
            strip.background = instance(shape, border.frame, border.point, 0.0006);
        });
    }
    let (Some(rules), Some(object), Some(shape)) = (rules, object, overlay.pips()) else {
        if zoomed_out {
            if draw_background {
                let z = sanitize_zoom_out(viewport.zoom);
                let inv = 1.0 / z;
                let (outer_w, outer_h) = zoomed_out_unit_bar_size(infantry, z);
                let (cx, cy) = if infantry {
                    (anchor.0 + 2.0, anchor.1 - 24.0)
                } else {
                    (anchor.0 + 1.0, anchor.1 - 25.0)
                };
                let left = cx - (outer_w / 2.0).floor() * inv;
                let top = cy - (outer_h / 2.0).floor() * inv;
                strip.solid_backgrounds.push(solid_quad(
                    [left, top],
                    [outer_w * inv, outer_h * inv],
                    SOLID_BAR_DARK,
                ));
            }
        } else {
            let middle = unit_strip_middle(&strip, strip.fills.len(), num_pips).unwrap_or((sx, sy));
            keep_health_strip_screen_size(&mut strip, middle, unit_strip_pixel_zoom(viewport.zoom));
        }
        strip.cull_health_to_viewport(viewport);
        return strip;
    };
    //6F69B1..69F3 compares independently: <=red overrides <=yellow. These
    // are direct ratio comparisons, unlike Building's positive-HP red gate.
    use crate::util::native_x87::MaskedX87Ordering::Greater;
    let band = if entity
        .health
        .compare_ratio(object.strength, rules.general.condition_red)
        != Greater
    {
        HealthBand::Red
    } else if entity
        .health
        .compare_ratio(object.strength, rules.general.condition_yellow)
        != Greater
    {
        HealthBand::Yellow
    } else {
        HealthBand::Green
    };
    // Phobos `HealthBar.HidePips=` (`0x6F683C` at `0x6F6A58`) skips the
    // mobile health pips after the shield bar and DigitalDisplay have drawn.
    let hide_pips = object.health_bar_hide_pips();
    let first_pip = strip.fills.len();
    if zoomed_out {
        emit_zoomed_out_unit_bars(
            entity,
            rules,
            object,
            overlay,
            class,
            infantry,
            num_pips,
            anchor,
            draw_background,
            hide_pips,
            band,
            viewport.zoom,
            &mut strip,
        );
    } else {
        // Phobos `TechnoClass_DrawHealthBar_Units 0x6F683C` ->
        // `DrawShieldBar_Other`, before the native health fill. The foot bracket
        // is the (Left, Top) anchor minus (1,0); the shield's own `BracketDelta`
        // adds the object bracket delta and the type's offset -3.
        let [left, top, _, _] = foot_select_bracket(sx, sy, infantry);
        let bracket = (left - 1.0, top);
        shield_bar_instances(
            entity,
            rules,
            shape,
            overlay,
            num_pips as i32,
            bracket,
            delta,
            &mut strip,
        );
        let filled = filled_count(object.strength, num_pips as i32) as u32;
        if !hide_pips {
            strip.fills.reserve(filled as usize);
            // After any Phobos shield pips.
            health_templates::bar(
                class,
                false,
                Some((band, filled as i32, num_pips as i32)),
                anchor,
                |pip| {
                    strip
                        .fills
                        .extend(instance(shape, pip.frame, pip.point, 0.0005))
                },
            );
        }
    }
    //709B0F/6F6A8E: nonbuilding scale starts at health anchor(-15,+10),
    //with the Infantry-only+11 X. The shared draw owner retains each arm's
    //origin independently, cargo and native relationship admission.
    // `0x006F6A8E..0x006F6AB0` passes the draw point itself, without the
    // Type+3E0 PixelSelectionBracketDelta that moves the health bar.
    if let Some(art) = overlay.scale_pips() {
        if show_pip_scale {
            health_templates::scale_pips(
                class,
                scale_pip_draws(sim, entity, hovered_id, local_owner_id, rules),
                (sx, sy),
                |frame, point| strip.scale.extend(instance(art, frame, point, 0.0004)),
            );
        }
    }
    //70A50C..6BB: House admission precedes signed frame division, even for
    //a healthy object. Damaged remainder<=5 uses601 destination-halving;
    //otherwise the same icon/frame uses ordinary600. Native controls:
    //procedural_drawing_oracle/self_heal_status. No render timer is retained.
    if entity_status_pips_drawable(sim, entity, hovered_id, observer_id, Some(rules)) {
        if rules.phobos() {
            if let Some((frame, point, selector)) =
                phobos_self_heal_marker(sim, entity, object, rules, sx, sy, delta, None)
            {
                strip.self_heal = instance(shape, frame, point, 0.0004).map(|mut instance| {
                    instance.draw_state =
                        crate::render::draw_state::DrawState::from_native_selector(0, selector);
                    instance
                });
            }
        } else {
            let (infantry_heal, unit_heal) =
                sim.houses().get(&entity.owner()).map_or((0, 0), |house| {
                    (house.self_heal_infantry(), house.self_heal_units())
                });
            if let Some(arm) =
                self_heal_pip(entity.category(), object.organic, infantry_heal, unit_heal)
            {
                let period = match arm {
                    SelfHealPip::Organic => rules.general.self_heal_infantry_frames,
                    SelfHealPip::Units => rules.general.self_heal_unit_frames,
                };
                let frame = sim.session().binary_frame() as i32;
                // A zero period traps in gamemd (IDIV at 0x0070A549 / 0x0070A5B5)
                // and never heals in VERA, so the marker stays on its steady
                // frame.
                let remainder = frame.checked_rem(period).unwrap_or(i32::MAX);
                let selector =
                    u8::from(remainder <= 5 && entity.health.current() < object.strength);
                //70A5EC places the marker by RTTI, independently of the icon
                // frame; its built-in template has each class's place.
                strip.self_heal = health_templates::mark(Mark::SelfHeal, Some(class), arm.frame())
                    .and_then(|(frame, offset)| {
                        instance(
                            shape,
                            frame,
                            health_templates::shifted((sx, sy), offset),
                            0.0004,
                        )
                    })
                    .map(|mut instance| {
                        instance.draw_state =
                            crate::render::draw_state::DrawState::from_native_selector(0, selector);
                        instance
                    });
            }
        }
    }
    // Only health is deferred to the final frame. PIPS2 scale and both
    // self-heal materials (including destination-halving601) rasterize on
    // the native world lattice and scale once with the completed scene.
    if !zoomed_out {
        let middle = unit_strip_middle(&strip, first_pip, num_pips).unwrap_or((sx, sy));
        keep_health_strip_screen_size(&mut strip, middle, unit_strip_pixel_zoom(viewport.zoom));
    }
    strip.cull_health_to_viewport(viewport);
    strip
}

/// One709A90 pip command: its slot in the row and its frame. The built-in
/// scale templates (`health_templates`) place a slot from the caller's
/// class-specific row anchor: buildings use PIPS and step(4,2), mobiles
/// PIPS2 and step(4,0). Independent native arms restart their slot origins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScalePipDraw {
    pub slot: usize,
    pub frame: usize,
    /// Pixels the pip sits below its row's line: -3 for the Ammo arm
    /// (`70A3B7`), 0 for every other.
    pub lift: i16,
    /// The row's `(X, Y)` shift from the class anchor, in pixels.
    pub offset: [i32; 2],
    /// The row's `(X, Y)` step per slot, in pixels.
    pub step: [i32; 2],
}

/// Empty slots use frame zero at the normal pip spacing.
#[derive(Clone, Copy, Debug, Default)]
struct EmptyPassengerSlots {
    count: u16,
    /// Gunner vehicles leave two places after the first slot.
    gap_after_first: u8,
}

impl EmptyPassengerSlots {
    fn draws(self, step: [i32; 2]) -> impl ExactSizeIterator<Item = ScalePipDraw> {
        (0..usize::from(self.count)).map(move |slot| ScalePipDraw {
            slot: if slot == 0 {
                0
            } else {
                slot + usize::from(self.gap_after_first)
            },
            frame: 0,
            lift: 0,
            offset: [0, 0],
            step,
        })
    }
}

#[derive(Default)]
struct ScalePipRows {
    /// Independent spawn/garrison rows precede the final scale row.
    individual: Vec<ScalePipDraw>,
    empty_slots: EmptyPassengerSlots,
}

/// VERA's bound on the pips one scale row draws. A row's count comes from
/// INI keys gameplay keeps raw (`Passengers=`, `MaxNumberOccupants=`,
/// `Ammo=`, a MindControl weapon's `Damage=`), and each frame builds one pip
/// per slot, so a value near `i32::MAX` would freeze the game or exhaust
/// memory as soon as the row draws. At 4 pixels a pip, a longer row runs off
/// any screen; retail rows hold at most 100. The storage row is bound the
/// same way (`GetPipMax` grows with a custom foundation's width). A stock
/// passenger row longer than the bound that carries more than the bound
/// drops its row, as an overfull one does.
const PIP_ROW_LIMIT: usize = 256;

/// PIPS2's infantry/unit filler count: the draw owner loads current Type+380
/// Size, subtracts 1.0 in x87, then calls FTOL and consumes positive results.
pub(super) fn passenger_pip_filler_count(size: f64) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    let size_minus_one = X87::sub(
        X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
        X87::load_i32(1),
    );
    X87::ftol_i32_low_masked(size_minus_one)
}

/// TechnoExt::GetPassengerPips (Ares.dll 10044C90): the GetPipMax frames of
/// the passenger row and its GapAfter (1 for a `Gunner=` type). A tunnel
/// building shows its owner's network up to MaxCap (read unsigned): an
/// infantryman's `Pip=`, anything else frame 4, and no gap. Otherwise
/// AddPassengerPips (10042670) recurses down the passenger chain before
/// writing, so the last passenger takes the first pips: its own frame (an
/// infantryman's `Pip=`, a vehicle 5, or 4 in a UnitAbsorb/InfantryAbsorb
/// building, anything else 1), then `Size - 1` frame-3 pips, clipped to the
/// pips left. `Passengers.BySize=no` and absorbers give every passenger one
/// pip; the size is truncated by the DLL's CRT conversion (`100772B0`).
fn ares_passenger_pip_frames(
    sim: &crate::sim::world::Simulation,
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> (Vec<usize>, usize) {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    let max = usize::try_from(object.pip_max(rules))
        .unwrap_or(0)
        .min(PIP_ROW_LIMIT);
    let pip_of = |id: u64| {
        let passenger = sim.entities().get(id)?;
        let kind = sim.interner().object_type(passenger.type_ref(), rules)?;
        Some((passenger.category(), kind))
    };
    let mut unit_frame = 5;
    let mut by_size = object.ares_passengers_by_size();
    if entity.category() == EntityCategory::Structure {
        if object.absorbs_passengers() {
            unit_frame = 4;
            by_size = false;
        }
        if let Some((max_cap, members)) = sim.ares_tunnel_pip_contents(entity.stable_id(), rules) {
            let count = max.min(max_cap as u32 as usize);
            let mut frames = vec![0; count];
            for (frame, &member) in frames.iter_mut().zip(members) {
                *frame = match pip_of(member) {
                    Some((EntityCategory::Infantry, kind)) => kind.pip() as usize,
                    _ => 4,
                };
            }
            return (frames, 0);
        }
    }
    let mut frames = vec![0; max];
    let mut next = 0;
    let passengers = entity
        .passenger_role()
        .cargo()
        .map_or(&[][..], |cargo| cargo.passengers());
    for &id in passengers.iter().rev() {
        let Some((category, kind)) = pip_of(id) else {
            continue;
        };
        let frame = match category {
            EntityCategory::Infantry => kind.pip() as usize,
            EntityCategory::Unit => unit_frame,
            _ => 1,
        };
        let size = if by_size {
            X87::fistp_i32_masked(X87::load_f64(NativeF64Bits::from_bits(kind.size.to_bits())))
        } else {
            1
        };
        let free = max - next;
        let count = usize::try_from(size).unwrap_or(0).min(free);
        if count > 0 {
            frames[next] = frame;
            frames[next + 1..next + count].fill(3);
            next += count;
        }
    }
    (frames, usize::from(object.gunner))
}

/// Building6F682C/mobile6F6A58 ->709A90 after shared health/tail admission.
/// The rows are [`scale_pip_rows`], captured with the record.
/// Rendering only reads retained state; it never advances timers or RNG.
pub(crate) fn scale_pip_draws<'a>(
    sim: &crate::sim::world::Simulation,
    entity: &'a ObjectRecord,
    hovered_id: Option<u64>,
    local_owner_id: Option<crate::sim::intern::InternedId>,
    rules: &RuleSet,
) -> impl Iterator<Item = ScalePipDraw> + 'a {
    // Ares6F6A58 ->1004A260 skips mobile scale pips to6F6AB6. The health
    // strip itself still draws; it has a separate admission path. Runs in
    // every game: only Ares code (when `RuleSet::ares`) kills a driver.
    let show = !entity.driver_killed()
        && !entity.sinking
        && !entity.inside_transport
        && entity_status_pips_drawable(sim, entity, hovered_id, local_owner_id, Some(rules));
    let step = generic_pip_step(rules, entity.category() == EntityCategory::Structure);
    show.then_some(&entity.hud)
        .into_iter()
        .flat_map(move |hud| {
            hud.more()
                .into_iter()
                .flat_map(|more| more.scale_pips.iter().copied())
                .chain(hud.empty_slots.draws(step))
        })
}

fn generic_pip_step(rules: &RuleSet, building: bool) -> [i32; 2] {
    match (rules.phobos(), building) {
        (false, true) => [4, 2],
        (false, false) => [4, 0],
        (true, true) => rules.general.pip_generic_buildings_size,
        (true, false) => rules.general.pip_generic_size,
    }
}

/// The 709A90 spawn, garrison and passenger/PipScale rows of `entity`, which
/// [`scale_pip_draws`] admits. They read the live world (its passengers,
/// mind-control count, pip fill), so the record captures them
/// ([`HudFacts::capture`]).
fn scale_pip_rows(
    sim: &crate::sim::world::Simulation,
    entity: &crate::sim::game_entity::GameEntity,
    object: Option<&crate::rules::object_type::ObjectType>,
    rules: &RuleSet,
) -> ScalePipRows {
    let mut rows = ScalePipRows::default();
    let Some(object) = object else {
        return rows;
    };
    let building = entity.category() == EntityCategory::Structure;
    // Phobos `Pips.Generic.*Size` and `Pips.Ammo.*Size` replace the stock
    // per-slot step; the switch Off path keeps the native (4,0)/(4,2).
    let stock_step = if building { [4, 2] } else { [4, 0] };
    let phobos = rules.phobos();
    let generic_step = generic_pip_step(rules, building);
    let ammo_step = if phobos {
        let global = if building {
            rules.general.pip_ammo_buildings_size
        } else {
            rules.general.pip_ammo_size
        };
        object.ammo_pip_size().unwrap_or(global)
    } else {
        stock_step
    };
    // A negative TechnoType frame is refused by the draw owner (Phobos
    // itself would index past the SHP); `usize::MAX` is skipped by
    // `health_templates::scale_pips`.
    let frame = |value: i32| usize::try_from(value).unwrap_or(usize::MAX);
    let pip = |slot: usize, frame: usize, offset: [i32; 2], step: [i32; 2]| ScalePipDraw {
        slot,
        frame,
        lift: 0,
        offset,
        step,
    };
    let ammo_offset = if phobos {
        object.ammo_pip_offset()
    } else {
        [0, 0]
    };
    let ammo_pip = |slot: usize, frame: usize| {
        let mut draw = pip(slot, frame, ammo_offset, ammo_step);
        draw.lift = -3;
        draw
    };
    let generic_pip = |slot: usize, frame: usize| pip(slot, frame, [0, 0], generic_step);
    let pips = &mut rows.individual;
    //709B73..C25 is independent of Passengers/PipScale. Current type+D5C
    //sets capacity; canonical6B7D50 counts retained states0 OR6, including
    //reloading children. Empty slots still draw frame0. Consumed original
    //instructions/readers/raster: procedural_drawing_oracle/spawn_pips.
    //Valid InitManagers creates the owner. An absent/broken manager is not
    //inferred to be an empty pool; suppress that invalid-state row safely.
    if object.spawns_number > 0
        && (!phobos || object.show_spawns_pips())
        && let Some(manager) = sim.spawn_manager(entity.stable_id())
    {
        let docked = manager.count_docked_spawns();
        let full = if phobos {
            frame(object.spawns_pip_frame())
        } else {
            1
        };
        let empty = if phobos {
            frame(object.empty_spawns_pip_frame())
        } else {
            0
        };
        let step = if phobos {
            object.spawns_pip_size().unwrap_or(generic_step)
        } else {
            generic_step
        };
        let offset = if phobos {
            object.spawns_pip_offset()
        } else {
            [0, 0]
        };
        pips.extend(
            (0..object.spawns_number as usize)
                .map(|slot| pip(slot, if slot < docked { full } else { empty }, offset, step)),
        );
    }
    //709C27..D17 precedes passengers and uses raw OccupyPip, including
    //reader-produced1..5 as well as person frames6..12. Keep its own origin.
    // Both RA2 and YR draw occupant pips here: hiding them in -ra2 made
    // garrisons invisible to both sides, which hurts playability more than
    // any native fidelity gain. Revisit only if balance actually demands it.
    if building && object.show_occupant_pips && object.max_number_occupants > 0 {
        let occupants = entity.passenger_role().occupants().ids();
        let slots = (object.max_number_occupants as usize).min(PIP_ROW_LIMIT);
        pips.extend((0..slots).map(|slot| {
            let frame = occupants
                .get(slot)
                .and_then(|id| sim.entities().get(*id))
                .and_then(|passenger| sim.interner().object_type(passenger.type_ref(), rules))
                .map_or(6, |passenger| passenger.occupy_pip() as usize);
            generic_pip(slot, frame)
        }));
    }
    //709D1D tests positive Passengers before the non-passenger PipScale arms.
    //GetPipMax716290 remains the shared type query, never cargo-vector length.
    // Ares TechnoClass_DrawPipscale_Passengers (1004A280, hook 0x709D38)
    // replaces this arm up to 0x70A4EC: a PipScale=Passengers type draws the
    // GetPipMax frames of GetPassengerPips, stepping once more after the
    // first GapAfter pips; any other PipScale resumes at the other scale
    // arms (0x70A083).
    if rules.ares()
        && object.passengers > 0
        && object.pip_scale == crate::rules::object_type::PipScale::Passengers
    {
        let (frames, gap_after) = ares_passenger_pip_frames(sim, entity, object, rules);
        pips.extend(frames.into_iter().enumerate().map(|(slot, frame)| {
            generic_pip(
                slot + usize::from(gap_after != 0 && slot >= gap_after),
                frame,
            )
        }));
        return rows;
    }
    if object.passengers > 0 && !rules.ares() {
        let slots = usize::try_from(object.pip_max(rules))
            .unwrap_or(0)
            .min(PIP_ROW_LIMIT);
        let empty = EmptyPassengerSlots {
            count: slots as u16,
            //709F50..A06F: later Gunner slots advance two extra steps.
            gap_after_first: if object.gunner { 2 } else { 0 },
        };
        let cargo = entity.passenger_role().cargo();
        let absorber = building && object.absorbs_passengers();
        if !absorber && cargo.is_some_and(|cargo| cargo.total_size() > slots as i32) {
            // RESIDUAL (dormant, no retail type): an overfull row returns from
            // DrawPipScale at 0x00709E48..0x00709E62, so the self-heal pip,
            // DrawExtraInfo and group digit after 0x0070A4EC are skipped too;
            // VERA drops only this row.
            return rows;
        }
        let Some(cargo) = cargo.filter(|cargo| !cargo.passengers().is_empty()) else {
            rows.empty_slots = empty;
            return rows;
        };
        let row_start = pips.len();
        pips.extend(empty.draws(generic_step));
        //4598A0/709DD4..9E43: absorbers walk the head forward, consuming
        //one slot per passenger, not Size. Unit frame4 differs from ordinary
        //transport5; Infantry reads Pip, not the garrison OccupyPip above.
        //Consumed original readers/raster: procedural_drawing_oracle/absorber_pips.
        //A malformed overfull list cannot overrun this frame-local array.
        if absorber {
            for (slot, &id) in cargo.passengers().iter().take(slots).enumerate() {
                let Some(passenger) = sim.entities().get(id) else {
                    break;
                };
                let Some(kind) = sim.interner().object_type(passenger.type_ref(), rules) else {
                    break;
                };
                pips[row_start + slot].frame = match passenger.category() {
                    EntityCategory::Infantry => kind.pip() as usize,
                    EntityCategory::Unit => 4,
                    _ => 1,
                };
            }
            return rows;
        }
        //473460 rereads current binary64 Size and truncates after each entry;
        //PassengerCargo retains that signed native result. Negative totals
        //produce no passenger frames in the native drawing path.
        let Ok(mut next) = usize::try_from(cargo.total_size()) else {
            return rows;
        };
        for &id in cargo.passengers() {
            let Some(passenger) = sim.entities().get(id) else {
                break;
            };
            let Some(kind) = sim.interner().object_type(passenger.type_ref(), rules) else {
                break;
            };
            let frame = match passenger.category() {
                EntityCategory::Infantry => kind.pip() as usize,
                EntityCategory::Unit => 5,
                _ => 1,
            };
            //709EB5..ECA/709F0A..F23 use FTOL(Size - 1) for high-slot
            //fillers before the passenger's own lower slot. Cargo head comes
            //first. The other-RTTI arm709F2C writes only frame1.
            if matches!(
                passenger.category(),
                EntityCategory::Infantry | EntityCategory::Unit
            ) {
                for _ in 0..passenger_pip_filler_count(kind.size).max(0) {
                    let Some(index) = next.checked_sub(1) else {
                        break;
                    };
                    pips[row_start + index].frame = 3;
                    next = index;
                }
            }
            let Some(index) = next.checked_sub(1) else {
                break;
            };
            pips[row_start + index].frame = frame;
            next = index;
        }
        return rows;
    }
    if object.pip_scale == crate::rules::object_type::PipScale::Ammo {
        //709A90/70A345..41C: ordinary stock ORCA reaches the unwrapped
        //PIPS2 frame13 arm. Nonzero PipWrap70A421..4E6 selects the wrapped
        //frames; Phobos replaces the start frame and both unwrapped frames.
        // Draw flags600/noA/Z are owned by the existing per-parent scale replay.
        // RESIDUAL (dormant, no retail building has PipScale=Ammo): 0x0070A3E3
        // draws frame 13 from PIPS2 for buildings too; VERA's building row
        // draws it from PIPS.
        let maximum = usize::try_from(object.pip_max(rules).max(0))
            .unwrap_or(0)
            .min(PIP_ROW_LIMIT);
        let filled = entity
            .techno_pip_fill_level(sim.miner(entity.stable_id()), object, rules, None)
            .clamp(0, object.pip_max(rules).max(0))
            .min(PIP_ROW_LIMIT as i32);
        let ammo_frame = if phobos {
            object.ammo_pip_frame()
        } else {
            i32::from(stock_ammo_pip_frame())
        };
        let empty_frame = if phobos {
            object.empty_ammo_pip_frame()
        } else {
            -1
        };
        let start = if phobos {
            object.ammo_pip_wrap_start_frame()
        } else {
            14
        };
        let frames = phobos_ammo_pip_frames(
            maximum as i32,
            filled,
            object.pip_wrap(),
            start,
            ammo_frame,
            empty_frame,
        );
        pips.extend(
            frames
                .into_iter()
                .enumerate()
                .map(|(slot, pip_frame)| ammo_pip(slot, frame(pip_frame))),
        );
        return rows;
    }
    if object.pip_scale == crate::rules::object_type::PipScale::MindControl {
        //716290 case5 reads current primary Weapon.Damage, independently of
        //the manager's retained admission capacity.
        let maximum = object.pip_max(rules);
        let slots = usize::try_from(maximum).unwrap_or(0).min(PIP_ROW_LIMIT);
        let manager = entity.capture_manager();
        // Phobos `GetControlledCount` may sum `MindControlSize=` instead of
        // the node count; the fill and overload read that effective count.
        let effective = sim.capture_effective_count(entity.stable_id(), rules);
        let count =
            entity.techno_pip_fill_level(sim.miner(entity.stable_id()), object, rules, effective);
        //Canonical708C30 owns count/max rounding, including signed numeric
        //boundaries. Draw70A0B5 uses frame1 below fill, frame0 afterward.
        pips.extend(
            (0..slots).map(|slot| generic_pip(slot, usize::from((slot as i64) < i64::from(count)))),
        );
        // IsOverloading4726C0 owns infinite/capacity/counter policy;
        //70A17F..1C2 adds exactly one frame3 (positive) or4 (idle).
        if let Some(manager) = manager {
            let effective = effective.unwrap_or_else(|| manager.count());
            if let Some(active) = manager.overload_pip_state(effective) {
                pips.push(generic_pip(slots, if active { 3 } else { 4 }));
            }
        }
        return rows;
    }
    if object.pip_scale != crate::rules::object_type::PipScale::Tiberium {
        return rows;
    }
    //70A1E9..70A340 reads the Techno's Storage (+0x33C) for every
    //PipScale=Tiberium type, with no harvester or slave test: a Yuri Slave
    //shows the load it digs as a War Miner does.
    let bales = entity.storage_bales(sim.miner(entity.stable_id()));
    let maximum = object.pip_max(rules);
    let slots = usize::try_from(maximum).unwrap_or(0).min(PIP_ROW_LIMIT);
    //70A230..29C independently rounds Storage slot1 (gems) and (slot3+2)+0
    //(ore) through amount / current Type.Storage * GetPipMax + binary64 0.5.
    //Ambient0E7F is PC53/chop: stock4/40 remains just below0.5 after the
    //multiply, so rational half-up is wrong. Reuse the existing numeric owner;
    //original executable controls: passenger_pips.json/numeric_results.
    let count = |amount: usize| {
        let rounded =
            crate::sim::game_entity::rounded_pip_quantity(amount as i32, object.storage, maximum);
        usize::try_from(rounded).unwrap_or(0).min(slots)
    };
    if !phobos {
        let gems = bales
            .iter()
            .filter(|bale| bale.resource_type == crate::sim::miner::ResourceType::Gem)
            .count();
        let ore = bales.len() - gems;
        let gem_pips = count(gems);
        let ore_pips = count(ore).min(slots - gem_pips);
        pips.extend((0..slots).map(|slot| {
            let frame = if slot < gem_pips {
                5
            } else if slot < gem_pips + ore_pips {
                2
            } else {
                0
            };
            generic_pip(slot, frame)
        }));
        return rows;
    }
    // Phobos `TechnoClass_DrawPips_Tiberium` (Hooks.Pips.cpp): a Weeder
    // alternates `WeedFrame`/`WeedEmptyFrame`; every other type walks a
    // per-Tiberium-type fill through `DisplayOrder`, using `Frames` for each
    // type and `EmptyFrame` for the rest. `Pips.Tiberiums.Frames` shorter
    // than the registry falls back to 5 for type 1 and 2 for the others,
    // exactly the documented 2,5,2,2 stock set.
    if object.weeder {
        // A Weeder building reads its owner House's `+0x314` store through
        // `GetWeedStoragePercentage` (0x004F9750), then Phobos multiplies by
        // `maxPips` and adds 0.5 before truncating. A Weeder unit still reads
        // its own cargo (`Tiberium.GetTotalAmount()`).
        let full = if building {
            let percentage = sim.houses().get(&entity.owner()).map_or(0.0, |house| {
                house
                    .economy()
                    .weed_storage_percentage(rules.general.weed_capacity)
            });
            let rounded = (percentage * f64::from(maximum) + 0.5) as i32;
            usize::try_from(rounded).unwrap_or(0).min(slots)
        } else {
            count(bales.len())
        };
        let full_frame = frame(rules.general.pip_tiberiums_weed_frame);
        let empty_frame = frame(rules.general.pip_tiberiums_weed_empty_frame);
        pips.extend(
            (0..slots)
                .map(|slot| generic_pip(slot, if slot < full { full_frame } else { empty_frame })),
        );
        return rows;
    }
    let type_count = rules.tiberium_types.len();
    let mut amounts = vec![0usize; type_count];
    for bale in bales {
        let index = usize::from(bale.tiberium_type.0);
        if index < type_count {
            amounts[index] += 1;
        }
    }
    let counts: Vec<usize> = amounts.into_iter().map(count).collect();
    let frames = phobos_tiberium_pip_frames(
        &counts,
        &rules.general.pip_tiberiums_frames,
        rules.general.pip_tiberiums_empty_frame,
        &rules.general.pip_tiberiums_display_order,
        slots,
    );
    pips.extend(
        frames
            .into_iter()
            .enumerate()
            .map(|(slot, pip_frame)| generic_pip(slot, frame(pip_frame))),
    );
    rows
}

/// Phobos `TechnoClass_DrawPips_Ammo` (Hooks.Pips.cpp:228..305): a nonzero
/// `PipWrap` walks the levels backwards from `start`; otherwise the filled
/// slots use `AmmoPipFrame` until `EmptyAmmoPipFrame` either paints the rest
/// or, when negative, ends the row. Returns the native frames; negative
/// frames are refused at the draw owner.
fn phobos_ammo_pip_frames(
    maximum: i32,
    filled: i32,
    pip_wrap: i32,
    start: i32,
    ammo_frame: i32,
    empty_frame: i32,
) -> Vec<i32> {
    let maximum = maximum.max(0).min(PIP_ROW_LIMIT as i32);
    if pip_wrap > 0 {
        let pip_wrap = pip_wrap.min(PIP_ROW_LIMIT as i32);
        let levels = maximum / pip_wrap - 1;
        let mut frames = Vec::with_capacity(pip_wrap as usize);
        for i in 0..pip_wrap {
            let mut frame = start;
            if levels >= 0 {
                let mut counter = i + pip_wrap * levels;
                let mut frame_counter = levels;
                let mut calculate = true;
                while counter >= filled {
                    frame_counter -= 1;
                    counter -= pip_wrap;
                    if frame_counter < 0 {
                        calculate = false;
                        break;
                    }
                }
                if calculate {
                    frame = frame_counter + start + 1;
                }
            }
            frames.push(frame);
        }
        return frames;
    }
    let mut frames = Vec::new();
    for slot in 0..maximum {
        if slot >= filled && empty_frame < 0 {
            break;
        }
        frames.push(if slot >= filled {
            empty_frame
        } else {
            ammo_frame
        });
    }
    frames
}

/// Phobos `TechnoClass_DrawPips_Tiberium` (Hooks.Pips.cpp:307..424): the
/// requested type order is cleaned of duplicates and out-of-range indices,
/// then completed with every missing type; each slot takes one remaining
/// bale of the first matching type, or `empty_frame`. A `frames` entry that
/// is missing or negative falls back to 5 for type 1 and 2 otherwise.
fn phobos_tiberium_pip_frames(
    counts: &[usize],
    frames: &[i32],
    empty_frame: i32,
    requested: &[i32],
    slots: usize,
) -> Vec<i32> {
    let type_count = counts.len();
    let requested = if requested.is_empty() {
        &[0, 2, 3, 1][..]
    } else {
        requested
    };
    let mut order = Vec::with_capacity(type_count);
    for &index in requested {
        let index = usize::try_from(index).unwrap_or(usize::MAX);
        if index < type_count && !order.contains(&index) {
            order.push(index);
        }
    }
    for index in 0..type_count {
        if !order.contains(&index) {
            order.push(index);
        }
    }
    let mut counts = counts.to_vec();
    let mut out = Vec::with_capacity(slots);
    for _ in 0..slots {
        let mut chosen = None;
        for &index in &order {
            if counts[index] > 0 {
                counts[index] -= 1;
                chosen = Some(
                    frames
                        .get(index)
                        .copied()
                        .filter(|value| *value >= 0)
                        .unwrap_or(if index == 1 { 5 } else { 2 }),
                );
                break;
            }
        }
        out.push(chosen.unwrap_or(empty_frame));
    }
    out
}

/// Resolve the active cursor id for the current game state, noting it as the
/// shown cursor. Maps game-state intent → CursorId → loaded sequence via
/// HashMap lookup: `None` when no sequence is loaded for it. The caller reads
/// that sequence with [`loaded_cursor_sequence`]; the id travels with the
/// sequence because the animation phase is keyed on it — changing shape
/// restarts the sequence at frame 0.
///
/// This per-frame resolution stands in for MouseClass's stored shapes. In
/// gamemd the hover cursor is the *default* one (`SetCursorFromAction`
/// `0x004AAE90` calls `MouseClass::SetDefaultCursor` `0x005BDA80`), overrides
/// go through `SetCursor` (`0x005BDC80`), and the mode setters and
/// `ExitPause` return with `RevertCursor` (`0x005BDAA0`: `SetCursor(Default,
/// small 0)`). The constructor (`0x005BDA40`) and `Init_Clear` (`0x005BDF50`)
/// start `DefaultCursor` at row 0. Re-deriving the shape every frame shows the
/// same row once its owner re-issues it; `GetDefaultCursor` (`0x0040D280`,
/// slot +0xA0) has no display caller among the 47 `call [reg+0xA0]` sites.
fn active_cursor_id(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    targets: &CursorTargets,
) -> Option<CursorId> {
    match_state.match_presentation.atlases().software_cursor()?;
    let kind = match_state.as_view().current_cursor_feedback_kind(
        platform,
        config,
        renderer,
        screen,
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
        crate::app::shell_rules::active_overlays(shell_rules, match_state.sim_runtime.rules()),
        settings,
        targets,
    );
    match_state.input.note_shown_cursor(kind);
    let id: CursorId = kind
        .and_then(cursor_id_for_feedback)
        .unwrap_or(CursorId::Default);
    loaded_cursor_sequence(match_state.match_presentation, id).map(|_| id)
}

/// The loaded software cursor sequence for `id`.
fn loaded_cursor_sequence(
    presentation: &MatchPresentationState,
    id: CursorId,
) -> Option<&SoftwareCursorSequence> {
    presentation.atlases().software_cursor()?.get(id)
}

/// The cursor id the production draw shows now. Like a draw, it notes the
/// shown cursor, so a held button over the sidebar keeps it.
pub fn shown_cursor_id(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) -> Option<CursorId> {
    let targets = match_state.as_view().cursor_targets(
        config,
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
    );
    active_cursor_id(
        platform,
        config,
        renderer,
        screen,
        match_state,
        rules_source,
        shell_rules,
        settings,
        &targets,
    )
}

/// Observation of the same cursor selection used by the production draw.
/// Map captures admit only a static arrow, so cursor wall time cannot alter it.
pub fn static_default_cursor(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    software_cursor_active: bool,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) -> bool {
    if !software_cursor_active {
        return false;
    }
    let targets = match_state.as_view().cursor_targets(
        config,
        crate::app::shell_rules::active_rules(
            rules_source,
            shell_rules,
            match_state.sim_runtime.rules(),
        ),
    );
    active_cursor_id(
        platform,
        config,
        renderer,
        screen,
        match_state,
        rules_source,
        shell_rules,
        settings,
        &targets,
    )
    .is_some_and(|id| {
        id == CursorId::Default
            && loaded_cursor_sequence(match_state.match_presentation, id)
                .is_some_and(|sequence| sequence.interval_ms == 0)
    })
}

/// The software cursor frame a draw shows. Its sprite and its texture come
/// from this one choice, made once per draw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoftwareCursorDraw {
    id: CursorId,
    frame: usize,
}

/// The draw's cursor sprite, for its cursor `targets`.
pub fn build_software_cursor_instances(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    software_cursor_active: bool,
    screen: &GameScreen,
    match_state: &mut PresentationMatchMut<'_>,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    targets: &CursorTargets,
) -> (Vec<SpriteInstance>, Option<SoftwareCursorDraw>) {
    if !software_cursor_active || !match_state.input.cursor_visibility().is_visible() {
        return (Vec::new(), None);
    }
    let Some(id) = active_cursor_id(
        platform,
        config,
        renderer,
        screen,
        match_state,
        rules_source,
        shell_rules,
        settings,
        targets,
    ) else {
        return (Vec::new(), None);
    };
    let Some(sequence) = loaded_cursor_sequence(match_state.match_presentation, id) else {
        return (Vec::new(), None);
    };
    // Row 0 is still the shape shown over a node, so its phase steps:
    // leaving the node restarts the next cursor's animation.
    let Some(animated) = match_state.input.software_cursor_frame_index(id, sequence) else {
        return (Vec::new(), None);
    };
    let (id, sequence, index) = if id == CursorId::Default
        && crate::app::input::planning_mode::node_at_cursor(
            platform,
            renderer,
            screen,
            match_state.input,
            match_state.sim_runtime,
            match_state.match_presentation.sidebar_layout_spec(),
            crate::app::shell_rules::active_rules(
                rules_source,
                shell_rules,
                match_state.sim_runtime.rules(),
            ),
            settings,
        )
        .is_some()
    {
        //63AC41..4E selects row0's static small frame when only hovering.
        let Some(cursor) = match_state.match_presentation.atlases().software_cursor() else {
            return (Vec::new(), None);
        };
        let (small, frame) = cursor.planning_arrow();
        let Some(small_sequence) = cursor.get(small) else {
            return (Vec::new(), None);
        };
        (small, small_sequence, frame)
    } else {
        (id, sequence, animated)
    };
    let Some(frame) = sequence.frames.get(index) else {
        return (Vec::new(), None);
    };
    if crate::app::input::hardware_cursor::takes_cursor(
        platform,
        renderer,
        screen,
        match_state.input,
        crate::app::input::hardware_cursor::CursorFrame::Battlefield(id, index),
    ) {
        return (Vec::new(), None);
    }
    // Cursor rendering: the hotspot pixel must sit exactly at the OS cursor position.
    // Scroll cursors use edge-aligned hotspots, so cursor_x/y represents the hotspot
    // location — subtract the hotspot offset to find the top-left of the sprite.
    // Note: cursor_x/y are in screen space; camera offset is NOT applied (cursor is UI).
    let sprite = SpriteInstance {
        position: [
            match_state.input.cursor_x() + match_state.input.camera_x() - sequence.hotspot[0],
            match_state.input.cursor_y() + match_state.input.camera_y() - sequence.hotspot[1],
        ],
        size: [frame.width, frame.height],
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        depth: 0.0001,
        tint: [1.0, 1.0, 1.0],
        alpha: 1.0,
        ..Default::default()
    };
    (vec![sprite], Some(SoftwareCursorDraw { id, frame: index }))
}

/// The texture of the frame a draw's cursor sprite was built from.
pub(crate) fn software_cursor_texture(
    presentation: &MatchPresentationState,
    draw: SoftwareCursorDraw,
) -> Option<&BatchTexture> {
    let cursor = presentation.atlases().software_cursor()?;
    Some(&cursor.get(draw.id)?.frames.get(draw.frame)?.texture)
}

fn status_entity_visible_plain(
    local_owner: Option<crate::sim::intern::InternedId>,
    fog: &crate::sim::vision::FogState,
    pos: &Position,
    entity_owner: crate::sim::intern::InternedId,
    ignore_visibility: bool,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> bool {
    if ignore_visibility {
        return true;
    }
    let Some(local_owner) = local_owner else {
        return true;
    };
    if local_owner == entity_owner {
        return true;
    }
    fog.shows_objects_to(local_owner, pos.rx(), pos.ry(), false, terrain)
}

#[cfg(all(test, tests_app_presentation))]
#[path = "mind_control_pip_tests.rs"]
mod mind_control_pip_tests;

#[cfg(all(test, tests_app_presentation))]
mod tests {
    #[test]
    fn empty_passenger_slots_keep_the_gunner_gap_and_the_configured_spacing() {
        let row = super::EmptyPassengerSlots {
            count: 3,
            gap_after_first: 2,
        };
        let draws = row
            .draws([6, 3])
            .map(|pip| (pip.slot, pip.frame, pip.lift, pip.offset, pip.step))
            .collect::<Vec<_>>();
        assert_eq!(draws, [0, 3, 4].map(|slot| (slot, 0, 0, [0, 0], [6, 3])));
        assert_eq!(super::EmptyPassengerSlots::default().draws([4, 0]).len(), 0);
    }

    /// Phobos `TechnoExt::DrawSelfHealPips`: the frame pair is per class, an
    /// Aircraft's Infantry arm uses the Units pair's X frame, and a building
    /// adds half its foundation cell size and its Art height.
    #[test]
    fn phobos_self_heal_pips_use_class_frames_offsets_and_building_geometry() {
        use crate::map::entities::EntityCategory;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::self_heal::SelfHealArm;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [AudioVisual]\n\
             Pips.SelfHeal.Infantry=31,32\n\
             Pips.SelfHeal.Units=41,42\n\
             Pips.SelfHeal.Buildings=51,52\n\
             Pips.SelfHeal.Infantry.Offset=25,-35\n\
             Pips.SelfHeal.Units.Offset=33,-32\n\
             Pips.SelfHeal.Buildings.Offset=15,10\n\
             [InfantryTypes]\n0=E1\n[E1]\nStrength=125\n\
             [AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=200\nSelfHealGainType=infantry\n\
             [BuildingTypes]\n0=GAPOWR\n[GAPOWR]\nStrength=750\nSelfHealGainType=units\n",
        ))
        .expect("minimal Phobos rules");

        let e1 = rules.object("E1").expect("infantry");
        let (frame, point) = super::phobos_self_heal_placement(
            EntityCategory::Infantry,
            e1,
            &rules,
            SelfHealArm::Infantry,
            100.0,
            200.0,
            7.0,
            None,
        )
        .expect("infantry placement");
        assert_eq!(frame, 31);
        assert_eq!(point, (125.0, 172.0), "infantry offset plus bracket delta");

        let orca = rules.object("ORCA").expect("aircraft");
        let (frame, point) = super::phobos_self_heal_placement(
            EntityCategory::Aircraft,
            orca,
            &rules,
            SelfHealArm::Infantry,
            100.0,
            200.0,
            7.0,
            None,
        )
        .expect("aircraft placement");
        assert_eq!(frame, 41, "the Units pair's X frame");
        assert_eq!(point, (133.0, 175.0), "an Aircraft keeps the Units offset");

        let power = rules.object("GAPOWR").expect("building");
        let (frame, point) = super::phobos_self_heal_placement(
            EntityCategory::Structure,
            power,
            &rules,
            SelfHealArm::Units,
            100.0,
            200.0,
            0.0,
            Some((10, 20)),
        )
        .expect("building placement");
        assert_eq!(frame, 52);
        assert_eq!(
            point,
            (155.0, 185.0),
            "foundation edge + half width, then the 1x1 foundation and Art height 2"
        );
    }

    /// RA2's PIPS2.SHP lacks the magenta pip YR inserts at frame 12, so the
    /// filled Ammo magazine sits one slot earlier than in YR. Using YR's 13
    /// on RA2's strip selects the dark empty magazine and a loaded aircraft
    /// shows no pips.
    #[test]
    fn stock_ammo_pip_frame_tracks_the_ra2_strip() {
        assert_eq!(
            super::ammo_pip_frame_for(true),
            12,
            "RA2 conquer.mix green magazine"
        );
        assert_eq!(
            super::ammo_pip_frame_for(false),
            13,
            "YR conqmd.mix green magazine"
        );
    }

    /// Phobos `TechnoExt::DrawInsignia` (Body.Visuals.cpp L150-L151): under
    /// `EnemyInsignia=no` an enemy's rank shows only to a player its owner
    /// counts as an ally, or to an observer house.
    #[test]
    fn phobos_enemy_insignia_checks_the_owners_allies_and_the_observer_house() {
        use crate::rules::ruleset::RuleSet;
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nEnemyInsignia=no\n[AudioVisual]\nDrawInsignia.OnlyOnSelected=no\n\
             [BuildingTypes]\n0=POWR\n[POWR]\nStrength=750\n",
        ))
        .unwrap();
        assert!(
            rules.phobos(),
            "an exclusive DrawInsignia key turns Phobos on"
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let id = sim
            .spawn_object("POWR", "Russians", 8, 8, 0, &rules)
            .unwrap();
        let player = sim.interner().get("Americans");
        let shown = |sim: &crate::sim::world::Simulation, player| {
            let record =
                crate::app::presentation::frame::ObjectRecord::of_test_sim(sim, &rules, id);
            super::phobos_insignia_type(sim, &record, &rules, player, false).is_some()
        };
        assert!(!shown(&sim, player));
        sim.house_alliances_mut_for_test()
            .entry("AMERICANS".into())
            .or_default()
            .insert("RUSSIANS".into());
        assert!(!shown(&sim, player));
        sim.house_alliances_mut_for_test()
            .entry("RUSSIANS".into())
            .or_default()
            .insert("AMERICANS".into());
        assert!(shown(&sim, player));

        let observer = sim.intern("Observer");
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![observer]);
        assert!(shown(&sim, Some(observer)));
    }

    /// The blink gate is `CanTargetHouse(flags, owner, player)`, with the
    /// owner's HouseType override. A neutral audience house sees through an
    /// American disguise; the reversed viewer-as-source call would not.
    #[test]
    fn phobos_disguise_visibility_uses_the_owners_country_and_native_direction() {
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;

        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Neutral\n\
             [Americans]\nDisguiseBlinkingVisibility=neutral\n\
             [InfantryTypes]\n0=E1\n[E1]\nStrength=100\n\
             [VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\n\
             [General]\nPhobos=yes\nEnemyInsignia=yes\n",
        ))
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
        let neutral = sim.intern("Neutral");
        sim.houses_mut_for_test()
            .get_or_register_for_test(neutral, || {
                let mut house = HouseState::new(neutral, 0, None, false, 0, 10);
                house.set_multiplay_passive_for_test(true);
                house
            });
        let owner = sim.intern("VERA-OBSERVER");
        let americans = sim.intern("Americans");
        sim.houses_mut_for_test()
            .get_or_register_for_test(owner, || {
                HouseState::new(owner, 0, Some(americans), true, 0, 10)
            });
        let id = sim
            .spawn_object("E1", "VERA-OBSERVER", 5, 5, 0, &rules)
            .unwrap();
        let mut record = ObjectRecord::of_test_sim(&sim, &rules, id);
        let worn = sim.intern("MTNK");
        let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
        disguise.acquire(0, Some(worn), Some(neutral));
        record.details_mut_for_test().disguise = Some(disguise);

        let selected = super::phobos_insignia_type(&sim, &record, &rules, Some(neutral), true);
        assert_eq!(
            selected.map(|object| object.id.as_str()),
            Some("E1"),
            "the owner's neutral audience setting sees through the disguise"
        );
    }

    /// `tools/spatial_oracle/building_repair.json` `wrench` rows: the frame
    /// DrawExtras picks over every stored game speed.
    #[test]
    fn the_repair_wrench_frame_matches_the_original() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/building_repair.json",
        ))
        .unwrap();
        let mut compared = 0;
        for row in corpus["wrench"].as_array().unwrap() {
            let input = &row["input"];
            let options = crate::sim::game_options::GameOptions {
                game_speed: input["speed"].as_i64().unwrap() as i32,
                ..Default::default()
            };
            assert_eq!(
                i64::from(super::repair_wrench_frame(
                    input["frame"].as_i64().unwrap() as i32,
                    &options
                )),
                row["frame_index"].as_i64().unwrap(),
                "{}",
                input["name"]
            );
            compared += 1;
        }
        assert_eq!(compared, 144);
    }

    use super::*;
    use crate::app::presentation::frame::PresentationFrame;

    /// The drawn snapshot of `sim`, whose local player is its current house.
    fn frame_of(sim: &crate::sim::world::Simulation) -> PresentationFrame {
        PresentationFrame::of_test(sim, crate::rules::ruleset::RuleSet::empty_for_test())
    }

    /// Original Building DrawExtras selected/hover dispatch, with raw shroud
    /// and +41B contrasts and the disguised hover arm. The same health
    /// admission owns mobile pips too.
    #[test]
    fn ordinary_health_hover_matches_native_without_raw_anchor_gate() {
        use crate::sim::{combat::Health, game_entity::GameEntity, world::Simulation};
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/procedural_drawing_oracle/health_hover.json",
        ))
        .unwrap();
        let mut compared = 0;
        for row in corpus["controls"].as_array().unwrap() {
            let input = &row["input"];
            // The disguised rows execute the Techno base pair (`0x0041C020`,
            // `0x0041BE70`), which Building and Aircraft keep; the Unit and
            // Infantry overrides have their own test below.
            let disguised = input["disguised"].as_bool().unwrap();
            let categories: &[EntityCategory] = if disguised {
                &[EntityCategory::Structure, EntityCategory::Aircraft]
            } else {
                &[
                    EntityCategory::Structure,
                    EntityCategory::Unit,
                    EntityCategory::Infantry,
                    EntityCategory::Aircraft,
                ]
            };
            for &category in categories {
                let mut sim = Simulation::new();
                let player = sim.intern("Player");
                let owner = sim.intern("Neutral");
                let type_ref = sim.intern("CATIME01");
                *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
                if input["raw_mapped"].as_bool().unwrap() {
                    sim.fog_mut_for_test()
                        .reveal_cells_for_owner(player, [(20, 20)]);
                }
                let (mut entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
                    1,
                    20,
                    20,
                    4,
                    0,
                    owner,
                    Health::new(100),
                    type_ref,
                    category,
                    0,
                    5,
                    false,
                );
                if disguised {
                    let mut disguise = crate::sim::cloak_disguise::DisguiseRuntime::new(0);
                    disguise.acquire(0, None, None);
                    *entity.disguise_mut_for_test() = disguise;
                }
                hot.set_selected_for_test(input["selected"].as_bool().unwrap());
                entity
                    .seldom
                    .discovery
                    .set_discovered_by_current_house_for_test(
                        input["discovered"].as_bool().unwrap(),
                    );
                hot.status_mut_for_test()
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(false);
                sim.entities_mut_for_test().insert_pair((entity, hot));
                sim.resubmit_entity_display_for_test(1);
                sim.session_mut_for_test()
                    .set_current_house_for_test(Some(player));
                let hovered = input["hovered"].as_bool().unwrap().then_some(1);
                let expected = row["draw_health_bar"].as_bool().unwrap();
                assert_eq!(
                    health_bar_drawable(
                        &sim,
                        frame_of(&sim).object(1).unwrap(),
                        hovered,
                        Some("Player"),
                        false,
                    ),
                    expected,
                    "{} {category:?}",
                    row["name"]
                );
                if expected {
                    // Being hovered cannot resurrect a limbo member, even
                    // while a retained Display registration still exists.
                    sim.entities_mut_for_test()
                        .status_mut_for_test(1)
                        .unwrap()
                        .lifecycle_mut_for_test()
                        .set_in_limbo_for_test(true);
                    assert!(!health_bar_drawable(
                        &sim,
                        frame_of(&sim).object(1).unwrap(),
                        hovered,
                        Some("Player"),
                        false,
                    ));
                }
                compared += 1;
            }
        }
        assert_eq!(
            compared, 28,
            "ordinary selected/hover, anchor and disguise contrasts"
        );
    }

    /// One full-health tank on cell (20,20) and one viewer's fog plane. The
    /// revealed case has `is_cell_revealed` without `is_cell_visible`, the
    /// state `MapRevealProjection::Transient` leaves after a trigger reveal.
    fn strip_with(
        owner_name: &str,
        viewer_name: &str,
        revealed: bool,
        passive: bool,
        mode: crate::ui::main_menu_dialogs::options::HealthBarMode,
        permanent: bool,
    ) -> bool {
        use crate::sim::{
            combat::Health, game_entity::GameEntity, house_state::HouseState, world::Simulation,
        };
        let mut sim = Simulation::new();
        let viewer = sim.intern(viewer_name);
        let owner = sim.intern(owner_name);
        sim.houses_mut_for_test()
            .get_or_register_for_test(owner, || {
                let mut house = HouseState::new(owner, 0, None, false, 0, 10);
                house.set_multiplay_passive_for_test(passive);
                house
            });
        *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
        if revealed {
            sim.fog_mut_for_test()
                .reveal_cells_for_owner(viewer, [(20, 20)]);
            assert!(sim.fog().is_cell_revealed(viewer, 20, 20));
            assert!(!sim.fog().is_cell_visible(viewer, 20, 20));
        }
        let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            20,
            20,
            4,
            0,
            owner,
            Health::new(100),
            sim.intern("MGTK"),
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        hot.status_mut_for_test()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert_pair((entity, hot));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(viewer));
        let frame = frame_of(&sim);
        let entity = frame.object(1).unwrap();
        let widened = health_strip_widened(&sim, entity, mode, true, Some(viewer), false);
        health_strip_visibility(&sim, entity, None, Some(viewer), widened, permanent, false).1
    }

    fn widened_strip(owner_name: &str, viewer_name: &str, revealed: bool, passive: bool) -> bool {
        use crate::ui::main_menu_dialogs::options::HealthBarMode::Always;
        strip_with(owner_name, viewer_name, revealed, passive, Always, false)
    }

    #[test]
    fn a_permanent_health_bar_shows_while_idle() {
        use crate::ui::main_menu_dialogs::options::HealthBarMode::Vanilla;
        assert!(!strip_with("Player", "Player", true, false, Vanilla, false));
        assert!(strip_with("Player", "Player", true, false, Vanilla, true));
        assert!(!strip_with("Player", "Player", false, false, Vanilla, true));
    }

    #[test]
    fn widened_strips_stay_off_shrouded_cells_for_every_house() {
        // A pre-placed friendly tank on an unrevealed cell has no body on the
        // A plane; its strip must not give the position away (#3901).
        assert!(!widened_strip("Player", "Player", false, false));
        assert!(!widened_strip("Enemy", "Player", false, false));
        // Explored ground still draws, so this is not blanket suppression.
        assert!(widened_strip("Enemy", "Player", true, false));
        assert!(widened_strip("Player", "Player", true, false));
    }

    #[test]
    fn passive_houses_have_no_automatic_widened_strips() {
        assert!(!widened_strip("Neutral", "Player", true, true));
        assert!(!widened_strip("Special", "Player", true, true));
        assert!(widened_strip("Enemy", "Player", true, false));
    }

    /// The clause the old damage gate broke: an unselected, unhovered object
    /// draws no health bar at all, whatever its health is. The overlay pass
    /// reaches the health-bar slot only through the selected and hover arms.
    /// A selected object draws bracket and pips; the hover arm draws the pips
    /// alone, because the bracket blit sits under an is-selected test inside
    /// the health-bar routine.
    #[test]
    fn unselected_unhovered_unit_draws_nothing_regardless_of_damage() {
        assert_eq!(status_visibility(false, false), (false, false));
        assert_eq!(status_visibility(true, false), (true, true));
        assert_eq!(status_visibility(true, true), (true, true));
        assert_eq!(status_visibility(false, true), (false, true));
    }

    /// The arm table `DrawPipScalePips` walks at `0x0070A50C..0x0070A5E4`:
    /// `WhatAmI()==0xF` (Infantry) enters the organic arm directly, a `Unit`
    /// enters it too while `Type+0xD97` (`Organic`) is set and the units arm
    /// when that byte is clear, and every other class fails both tests.
    #[test]
    fn the_self_heal_pip_arm_table_matches_the_original() {
        use EntityCategory::{Aircraft, Infantry, Structure, Unit};
        assert_eq!(
            self_heal_pip(Infantry, true, 1, 1),
            Some(SelfHealPip::Organic)
        );
        // The organic byte decides the arm for a Unit, not the class alone.
        assert_eq!(self_heal_pip(Unit, true, 1, 1), Some(SelfHealPip::Organic));
        assert_eq!(self_heal_pip(Unit, false, 1, 1), Some(SelfHealPip::Units));
        // `WhatAmI()==2` (Aircraft) and `==6` (Building) never reach a draw.
        assert_eq!(self_heal_pip(Aircraft, false, 1, 1), None);
        assert_eq!(self_heal_pip(Structure, false, 1, 1), None);
        // Each arm needs its own house counter above zero
        // (`HasInfSelfHeal @ 0x0050D9C0`, `HasUnitSelfHeal @ 0x0050D9D0`),
        // and the executed predicate is false for a negative count.
        assert_eq!(self_heal_pip(Infantry, true, 0, 1), None);
        assert_eq!(self_heal_pip(Infantry, true, -1, 1), None);
        assert_eq!(self_heal_pip(Unit, true, 0, 1), None);
        assert_eq!(self_heal_pip(Unit, false, 1, 0), None);
        assert_eq!(self_heal_pip(Unit, false, 1, -1), None);
        // The other arm's counter never substitutes for the object's own.
        assert_eq!(self_heal_pip(Unit, false, 1, 0), None);
        assert_eq!(self_heal_pip(Unit, false, 0, 1), Some(SelfHealPip::Units));
    }

    /// Phobos `TechnoClass_DrawPips_Ammo` (Hooks.Pips.cpp:228..305): a nonzero
    /// `PipWrap` walks the levels backwards from `start`; otherwise the filled
    /// slots use `AmmoPipFrame` until `EmptyAmmoPipFrame` either paints the rest
    /// or, when negative, ends the row.
    #[test]
    fn phobos_ammo_pips_follow_the_wrap_level_and_empty_frame() {
        assert_eq!(
            super::phobos_ammo_pip_frames(3, 2, 0, 14, 13, -1),
            [13, 13],
            "the stock row ends at the filled slots when empty is -1"
        );
        assert_eq!(
            super::phobos_ammo_pip_frames(3, 1, 0, 14, 13, 0),
            [13, 0, 0],
            "a zero empty frame paints every remaining slot"
        );
        // maximum 6 / pip_wrap 2 holds three levels: the start frame plus two.
        assert_eq!(
            super::phobos_ammo_pip_frames(6, 3, 2, 14, 13, -1),
            [16, 15],
            "the first slot has the higher level and the walk steps back"
        );
        assert_eq!(
            super::phobos_ammo_pip_frames(6, 6, 2, 14, 13, -1),
            [17, 17],
            "a full magazine reaches the top level of the ladder"
        );
    }

    /// Phobos `TechnoClass_DrawPips_Tiberium` (Hooks.Pips.cpp:307..424): the
    /// requested order loses duplicate and out-of-range indices before every
    /// missing type is appended, and a missing or negative frame falls back to
    /// 5 for type 1 and 2 otherwise.
    #[test]
    fn phobos_tiberium_pips_follow_order_and_frame_fallbacks() {
        assert_eq!(
            super::phobos_tiberium_pip_frames(&[1, 1, 1, 1], &[3, 4, 5, 6], 0, &[1, 0, 1, 4], 8),
            [4, 3, 5, 6, 0, 0, 0, 0],
            "duplicate 1 and out-of-range 4 are dropped, then 2 and 3 appended"
        );
        assert_eq!(
            super::phobos_tiberium_pip_frames(&[1, 1, 1, 1], &[-1, -1, -1, -1], 0, &[], 6),
            [2, 2, 2, 5, 0, 0],
            "the default order and the per-type fallback frames"
        );
        assert_eq!(
            super::phobos_tiberium_pip_frames(&[0, 1, 1, 0], &[], 9, &[], 4),
            [2, 5, 9, 9],
            "an absent frame list leaves types 1 and 2 to the fallbacks"
        );
    }

    /// The live `PipScale=Ammo` row consumes `AmmoPipSize` and
    /// `AmmoPipOffset`; the master switch Off ignores both and keeps the
    /// stock symbols and step.
    #[test]
    fn phobos_ammo_layout_consumes_the_type_size_and_offset_only_when_on() {
        use crate::rules::ruleset::RuleSet;

        let rows = |master: &str| {
            let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
                "[General]\nPhobos={master}\n\
                 [AudioVisual]\nPips.Ammo.Size=7,2\n\
                 [VehicleTypes]\n0=TEST\n[TEST]\nStrength=100\n\
                 PipScale=Ammo\nAmmo=6\nInitialAmmo=2\n\
                 AmmoPipFrame=21\nEmptyAmmoPipFrame=0\n\
                 AmmoPipSize=2,1\nAmmoPipOffset=-3,4\n"
            ));
            let rules = RuleSet::from_ini(&ini).expect("custom ammo rules");
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xA11CE);
            let id = sim
                .spawn_object("TEST", "Americans", 8, 8, 0, &rules)
                .expect("ammo unit placement");
            let entity = sim.entities().get(id).expect("placed entity");
            super::scale_pip_rows(&sim, entity, rules.object("TEST"), &rules)
        };

        let on = rows("yes");
        assert_eq!(on.individual.len(), 6, "six GetPipMax slots");
        assert!(
            on.individual
                .iter()
                .all(|pip| { pip.step == [2, 1] && pip.offset == [-3, 4] && pip.lift == -3 })
        );
        assert_eq!(
            on.individual
                .iter()
                .map(|pip| pip.frame)
                .collect::<Vec<_>>(),
            [21, 21, 0, 0, 0, 0],
            "two loaded rounds, then the custom empty frame"
        );

        let off = rows("no");
        assert_eq!(
            off.individual.len(),
            2,
            "the stock empty sentinel ends the row"
        );
        assert!(
            off.individual
                .iter()
                .all(|pip| { pip.step == [4, 0] && pip.offset == [0, 0] && pip.lift == -3 })
        );
        assert!(
            off.individual
                .iter()
                .all(|pip| pip.frame == usize::from(super::stock_ammo_pip_frame()))
        );
    }

    /// A Weeder building's `PipScale=Tiberium` row reads its House's
    /// `+0x314` weed store, not the building's own cargo.
    #[test]
    fn phobos_building_weeder_pips_read_the_house_weed_store() {
        use crate::rules::ruleset::RuleSet;

        let ini = crate::sim::arena_fixture::clear_ground_ini(
            "[General]\nAres=yes\nPhobos=yes\nWeedCapacity=56\n\
             [BuildingTypes]\n0=WEEDBLD\n\
             [WEEDBLD]\nStrength=100\nWeeder=yes\nPipScale=Tiberium\nStorage=200\n",
        );
        let rules = RuleSet::from_ini(&ini).expect("custom weeder rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xBEEF);
        let building = sim
            .spawn_object("WEEDBLD", "Americans", 8, 8, 0, &rules)
            .expect("weeder building placement");
        let owner = sim.interner().get("Americans").expect("arena house");
        sim.houses_mut_for_test()
            .get_mut(&owner)
            .unwrap()
            .economy_mut()
            .give_weed(28, 0, 56);
        let entity = sim.entities().get(building).expect("placed building");
        let rows = super::scale_pip_rows(&sim, entity, rules.object("WEEDBLD"), &rules);
        assert_eq!(rows.individual.len(), 7, "1x1 foundation cap");
        assert_eq!(
            rows.individual
                .iter()
                .map(|pip| pip.frame)
                .collect::<Vec<_>>(),
            [1, 1, 1, 1, 0, 0, 0]
        );
    }

    /// Stock 709B61 hides every Building Tiberium tail; only Ares' 709B4E
    /// re-admits it, and Phobos' Weeder row rides that admitted tail.
    #[test]
    fn phobos_building_weeder_pips_need_the_ares_admission() {
        use crate::app::presentation::frame::PresentationFrame;
        use crate::rules::ruleset::RuleSet;

        let ini_text = "[General]\nAres=yes\nPhobos=yes\nWeedCapacity=56\n\
             [BuildingTypes]\n0=WEEDBLD\n\
             [WEEDBLD]\nStrength=100\nWeeder=yes\nPipScale=Tiberium\nStorage=0\n";
        let no_ares = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            &ini_text.replace("Ares=yes", "Ares=no"),
        ))
        .expect("Ares-off weeder rules");
        assert!(!no_ares.ares(), "Ares=no must leave Ares off");
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(ini_text))
            .expect("Ares Phobos weeder rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xBEEF);
        let building = sim
            .spawn_object("WEEDBLD", "Americans", 8, 8, 0, &rules)
            .expect("weeder building placement");
        let owner = sim.interner().get("Americans").expect("arena house");
        let frame = PresentationFrame::of_test(&sim, &rules);
        let record = frame.object(building).expect("building record");
        assert!(super::entity_status_pips_drawable(
            &sim,
            record,
            Some(building),
            Some(owner),
            Some(&rules),
        ));
        assert!(!super::entity_status_pips_drawable(
            &sim,
            record,
            Some(building),
            Some(owner),
            Some(&no_ares),
        ));

        for replacement in [("Phobos=yes", "Phobos=no"), ("Weeder=yes", "Weeder=no")] {
            let disabled = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
                &ini_text.replace(replacement.0, replacement.1),
            ))
            .expect("disabled weeder rules");
            assert!(
                !super::entity_status_pips_drawable(
                    &sim,
                    record,
                    Some(building),
                    Some(owner),
                    Some(&disabled),
                ),
                "{} must remove the Weeder row",
                replacement.0
            );
        }

        // Ares' 709B4E hook also gates a Refinery/ResourceDestination with
        // Storage= on Refinery.UseStorage=.
        let gated_text = "[General]\nAres=yes\nPhobos=yes\nWeedCapacity=56\n\
             [BuildingTypes]\n0=WEEDBLD\n\
             [WEEDBLD]\nStrength=100\nWeeder=yes\nPipScale=Tiberium\n\
             Refinery=yes\nStorage=200\n";
        let gated = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(gated_text))
            .expect("gated weeder rules");
        assert!(!super::entity_status_pips_drawable(
            &sim,
            record,
            Some(building),
            Some(owner),
            Some(&gated),
        ));
        let use_storage = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            &gated_text.replace("Storage=200", "Storage=200\nRefinery.UseStorage=yes"),
        ))
        .expect("UseStorage weeder rules");
        assert!(super::entity_status_pips_drawable(
            &sim,
            record,
            Some(building),
            Some(owner),
            Some(&use_storage),
        ));
    }

    #[test]
    fn observer_views_admit_enemy_insignia_and_power_off_markers() {
        use crate::app::presentation::frame::PresentationFrame;
        use crate::rules::ruleset::RuleSet;

        let ini_text = "[General]\nAres=yes\nPhobos=yes\n\
             [BuildingTypes]\n0=PLANT\n\
             [PLANT]\nStrength=100\nPowered=yes\nPower=-100\n";
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(ini_text))
            .expect("observer overlay rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xCAFE);
        let building = sim
            .spawn_object("PLANT", "Americans", 8, 8, 0, &rules)
            .expect("building placement");
        assert!(sim.go_building_offline(
            building,
            &rules,
            &mut crate::sim::world::FrameEffects::empty(),
        ));

        let owner = sim.interner().get("Americans").expect("owner house");
        let enemy = sim.interner().get("Russians").expect("enemy house");
        sim.houses_mut_for_test()
            .get_mut(&enemy)
            .expect("enemy house")
            .set_is_human_for_test(true);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(enemy));
        sim.install_watcher();

        let frame = PresentationFrame::of_test(&sim, &rules);
        let record = frame.object(building).expect("building record");

        // Following an enemy player hides enemy-only insignia and power-off markers.
        assert!(!super::ares_insignia_visible(&sim, owner, Some(enemy), false));
        assert!(!super::power_off_marker_admitted(&sim, record));

        // Live-watch Observer Mode reveals both.
        assert!(sim.observe());
        assert!(super::ares_insignia_visible(&sim, owner, Some(enemy), false));
        assert!(super::power_off_marker_admitted(&sim, record));

        // Tabbing back to the enemy player restores player visibility.
        assert!(sim.follow_house(enemy));
        assert!(!super::ares_insignia_visible(&sim, owner, Some(enemy), false));
        assert!(!super::power_off_marker_admitted(&sim, record));

        // Replay observer view uses the same observer visibility rules.
        sim.set_replay_observer(true);
        assert!(super::ares_insignia_visible(&sim, owner, Some(enemy), false));
        assert!(super::power_off_marker_admitted(&sim, record));
        sim.set_replay_observer(false);
        assert!(!super::ares_insignia_visible(&sim, owner, Some(enemy), false));
        assert!(!super::power_off_marker_admitted(&sim, record));
    }

    #[test]
    fn observer_views_reveal_cloaked_enemy_units_and_repair_wrenches() {
        use crate::app::presentation::frame::PresentationFrame;
        use crate::rules::ruleset::RuleSet;

        let ini_text = "[General]\nAres=yes\nEnemyWrench=no\n\
             [BuildingTypes]\n0=PLANT\n\
             [VehicleTypes]\n0=SUB\n\
             [PLANT]\nStrength=200\n\
             [SUB]\nStrength=100\nCloakable=yes\n";
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(ini_text))
            .expect("observer cloak/wrench rules");
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0xBEEF);
        let building = sim
            .spawn_object("PLANT", "Americans", 8, 8, 0, &rules)
            .expect("building placement");
        let sub = sim
            .spawn_object("SUB", "Americans", 10, 10, 0, &rules)
            .expect("sub placement");
        sim.entities_mut_for_test()
            .get_mut(building)
            .expect("building")
            .building
            .repairing
            .set_for_test(true);
        let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
        cloak.set_state_for_test(2);
        sim.entities_mut_for_test()
            .get_mut(sub)
            .expect("sub")
            .set_cloak_for_test(Some(Box::new(cloak)));

        let enemy = sim.interner().get("Russians").expect("enemy house");
        sim.houses_mut_for_test()
            .get_mut(&enemy)
            .expect("enemy house")
            .set_is_human_for_test(true);
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Wol);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(enemy));
        sim.install_watcher();

        // Following an enemy player hides unsensed cloaked units (5) and
        // EnemyWrench=no repair wrenches.
        let frame = PresentationFrame::of_test(&sim, &rules);
        assert_eq!(frame.object(sub).expect("sub").seen.visual_character, 5);
        assert!(!super::repair_wrench_admitted(
            &sim,
            frame.object(building).expect("building"),
            Some(&rules),
            Some("Russians"),
        ));

        // Live-watch Observer Mode reveals cloaked units as translucent (3)
        // and admits enemy repair wrenches.
        assert!(sim.observe());
        let frame = PresentationFrame::of_test(&sim, &rules);
        assert_eq!(frame.object(sub).expect("sub").seen.visual_character, 3);
        assert!(super::repair_wrench_admitted(
            &sim,
            frame.object(building).expect("building"),
            Some(&rules),
            Some("Russians"),
        ));

        // Replay Observer Mode matches live-watch Observer Mode.
        assert!(sim.follow_house(enemy));
        sim.set_replay_observer(true);
        let frame = PresentationFrame::of_test(&sim, &rules);
        assert_eq!(frame.object(sub).expect("sub").seen.visual_character, 3);
        assert!(super::repair_wrench_admitted(
            &sim,
            frame.object(building).expect("building"),
            Some(&rules),
            Some("Russians"),
        ));
        sim.set_replay_observer(false);

        // Seated multiplayer observer house reveals cloaked units and wrenches
        // even though it owns no sensors of its own.
        let obs = sim.intern("Observer");
        sim.register_house(crate::sim::house_state::HouseState::new(
            obs, 2, None, true, 0, 10,
        ));
        sim.session_mut_for_test()
            .install_observer_houses_for_test(vec![obs]);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(obs));
        let frame = PresentationFrame::of_test(&sim, &rules);
        assert_eq!(frame.object(sub).expect("sub").seen.visual_character, 3);
        assert!(super::repair_wrench_admitted(
            &sim,
            frame.object(building).expect("building"),
            Some(&rules),
            Some("Observer"),
        ));
    }

    #[test]
    fn zoomed_out_overlay_helpers_preserve_exact_parity_at_and_above_100() {
        // Exact 100%, slack tolerance, and zoomed-in levels stay untouched at 1.0.
        for zoom in [1.0 - 1e-6, 1.0, 1.5, 2.0, f32::NAN] {
            assert_eq!(super::zoomed_out_text_scale(zoom), 1.0);
        }
        // Zoomed-out levels shrink proportionally down to the legible floor.
        assert_eq!(super::zoomed_out_text_scale(0.75), 0.75);
        assert_eq!(super::zoomed_out_text_scale(0.5), 0.5);
        assert_eq!(super::zoomed_out_text_scale(0.25), 0.5);

        // Unit bar widths shrink proportionally with zoom while keeping legible bounds.
        assert_eq!(super::zoomed_out_unit_bar_size(false, 0.75), (27.0, 3.0));
        assert_eq!(super::zoomed_out_unit_bar_size(false, 0.5), (18.0, 2.0));
        assert_eq!(super::zoomed_out_unit_bar_size(false, 0.25), (9.0, 2.0));
        assert_eq!(super::zoomed_out_unit_bar_size(false, 0.1), (6.0, 2.0));
        assert_eq!(super::zoomed_out_unit_bar_size(true, 0.75), (14.0, 3.0));
        assert_eq!(super::zoomed_out_unit_bar_size(true, 0.5), (9.0, 2.0));
        assert_eq!(super::zoomed_out_unit_bar_size(true, 0.25), (5.0, 2.0));
        assert_eq!(super::zoomed_out_unit_bar_size(true, 0.1), (4.0, 2.0));
        // Non-finite and non-positive zoom sanitize cleanly to 1.0 instead of overflowing.
        for bad in [0.0, -0.5, f32::NAN, f32::INFINITY] {
            assert!(!super::is_zoomed_out(bad));
            assert_eq!(super::sanitize_zoom_out(bad), 1.0);
        }
        assert!(!super::is_zoomed_out(1.0 - 1e-6));
        assert!(super::is_zoomed_out(1.0 - 2e-4));
    }

    #[test]
    fn zoomed_out_unit_and_building_bars_stack_without_overlap() {
        for zoom in [0.75f32, 0.5, 0.25] {
            let inv = 1.0 / zoom;
            let (outer_w, outer_h) = super::zoomed_out_unit_bar_size(false, zoom);
            let mut strip = super::TechnoExtras::default();
            // Shield directly above health bar.
            let health_top = 100.0;
            let shield_top = health_top - outer_h * inv;
            super::zoomed_out_unit_bar_fill(
                &mut strip,
                50.0,
                shield_top,
                outer_w,
                outer_h,
                inv,
                true,
                0.7,
                true,
                [0.2, 0.6, 1.0],
                [0.3, 0.3, 0.3],
            );
            super::zoomed_out_unit_bar_fill(
                &mut strip,
                50.0,
                health_top,
                outer_w,
                outer_h,
                inv,
                true,
                0.5,
                true,
                [0.0, 0.9, 0.0],
                [0.3, 0.3, 0.3],
            );
            assert_eq!(strip.solid_backgrounds.len(), 2);
            assert_eq!(strip.solid_fills.len(), 4);
            let shield_bottom =
                strip.solid_backgrounds[0].position[1] + strip.solid_backgrounds[0].size[1];
            assert!(
                (shield_bottom - strip.solid_backgrounds[1].position[1]).abs() < 1e-3,
                "shield bar must end cleanly where health bar begins at zoom {zoom}"
            );
            // Unselected bar at every zoom (including 0.75 outer_h == 3.0) keeps a 1px bottom rail
            // and full-width fill with zero floating gap.
            let mut unselected = super::TechnoExtras::default();
            super::zoomed_out_unit_bar_fill(
                &mut unselected,
                50.0,
                health_top,
                outer_w,
                outer_h,
                inv,
                false,
                0.0,
                true,
                [0.95, 0.15, 0.0],
                [0.22, 0.22, 0.22],
            );
            assert_eq!(unselected.solid_backgrounds.len(), 1);
            assert_eq!(unselected.solid_fills.len(), 2);
            assert!((unselected.solid_fills[0].size[0] - inv).abs() < 1e-3);
            assert!((unselected.solid_backgrounds[0].size[1] - inv).abs() < 1e-3);
            let mut empty_shield = super::TechnoExtras::default();
            super::zoomed_out_unit_bar_fill(
                &mut empty_shield,
                50.0,
                health_top,
                outer_w,
                outer_h,
                inv,
                true,
                0.0,
                false,
                [0.2, 0.6, 1.0],
                [0.22, 0.22, 0.22],
            );
            assert_eq!(
                empty_shield.solid_fills.len(),
                1,
                "inactive shield draws only empty track"
            );
            // Diagonal building bar emits exact proportional segments with zero gap.
            let mut bldg = super::TechnoExtras::default();
            let steps = ((16.0 * zoom * 2.0).round() as i32).max(3);
            let fill_h = if zoom >= 0.4 { 2.0 } else { 1.0 };
            super::emit_zoomed_out_diagonal_bar(
                &mut bldg,
                (100.0, 100.0 - (fill_h + 1.0) * inv),
                steps,
                steps / 2,
                fill_h,
                inv,
                [0.2, 0.6, 1.0],
                [0.3, 0.3, 0.3],
            );
            super::emit_zoomed_out_diagonal_bar(
                &mut bldg,
                (100.0, 100.0),
                steps,
                steps / 2,
                fill_h,
                inv,
                [0.0, 0.9, 0.0],
                [0.3, 0.3, 0.3],
            );
            assert_eq!(bldg.solid_backgrounds.len(), (steps * 2) as usize);
            assert_eq!(bldg.solid_fills.len(), (steps * 2) as usize);
            // Every shield fill segment ends at or above the corresponding health segment's top.
            for i in 0..steps as usize {
                let s_fill = &bldg.solid_fills[i];
                let h_fill = &bldg.solid_fills[steps as usize + i];
                assert!(
                    s_fill.position[1] + s_fill.size[1] <= h_fill.position[1] - inv * 0.99,
                    "building shield segment {i} must leave a 1px rail above health at zoom {zoom}"
                );
            }
            // Hide-families clears zoomed-out solid bars alongside classic health bars.
            bldg.hide_families(crate::app::ui_modules::status::hide::HEALTH_BARS);
            assert!(bldg.solid_backgrounds.is_empty());
            assert!(bldg.solid_fills.is_empty());
        }
    }
}

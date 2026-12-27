//! Read only the current selection. Command eligibility comes from the same
//! producers that admit keyboard orders, including modded deployers and cargo.
use crate::app::input::hotkeys::{HotkeyCommand, key_name};
use crate::app::input::{dispatch, ferry, guard_zone, state::MatchInputState};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::health_templates::HealthBand;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::strings::Strings;
use crate::map::entities::EntityCategory;
use crate::render::sidebar_cameo_atlas::{SidebarCameoAtlas, SidebarCameoEntry};
use crate::rules::{object_type::ObjectType, ruleset::RuleSet};
use crate::sim::combat::veterancy::VeterancyRank;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::world::{ControlProjection, FlightLoad, FlightPanel, FuelGauge, Simulation};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Load(FlightLoad),
    Return,
    AutoSupply,
    HoldSupply,
    Stop,
    Guard,
    Scatter,
    Advance,
    Zone,
    ForceFire,
    Ferry,
    Deploy,
    Pack,
    Unload,
    Fire,
}

impl Command {
    /// A single binding drives the order and the shortcut shown on the key.
    /// Attack move and force fire are one-click pointer modes.
    pub fn hotkey(self) -> Option<HotkeyCommand> {
        Some(match self {
            Self::HoldSupply | Self::Stop => HotkeyCommand::StopObject,
            Self::AutoSupply | Self::Guard => HotkeyCommand::GuardObject,
            Self::Scatter => HotkeyCommand::ScatterObject,
            Self::Zone => HotkeyCommand::GuardZone,
            Self::Ferry => HotkeyCommand::Ferry,
            Self::Deploy | Self::Pack | Self::Fire | Self::Unload => HotkeyCommand::DeployObject,
            Self::Load(_) | Self::Return | Self::Advance | Self::ForceFire => return None,
        })
    }

    pub(super) fn shortcut(self, input: &MatchInputState) -> Option<String> {
        input
            .hotkey_bindings()
            .first_key(self.hotkey()?)
            .map(key_name)
    }

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Load(FlightLoad::Air) => "AA missile",
            Self::Load(FlightLoad::Ground) => "Air to ground",
            Self::Load(FlightLoad::Bomb) => "Bomb",
            Self::Return => "Return",
            Self::AutoSupply => "Auto",
            Self::HoldSupply => "Hold",
            Self::Stop => "Stop",
            Self::Guard => "Guard",
            Self::Scatter => "Scatter",
            Self::Advance => "Attack move",
            Self::Zone => "Guard zone",
            Self::ForceFire => "Force fire",
            Self::Ferry => "Ferry",
            Self::Deploy => "Deploy",
            Self::Pack => "Undeploy",
            Self::Unload => "Unload",
            Self::Fire => "Fire",
        }
    }

    pub(super) fn short_label(self) -> &'static str {
        match self {
            Self::Load(FlightLoad::Air) => "AA",
            Self::Load(FlightLoad::Ground) => "A/G",
            Self::Advance => "Atk move",
            Self::Zone => "Zone",
            Self::ForceFire => "Force",
            _ => self.label(),
        }
    }

    pub(super) fn tip(self) -> &'static str {
        match self {
            Self::Load(FlightLoad::Air) => "Air targets",
            Self::Load(FlightLoad::Ground) => "Ground missile",
            Self::Load(FlightLoad::Bomb) => "Dive bomb",
            Self::Return => "Rearm at base",
            Self::AutoSupply => "Run convoys",
            Self::HoldSupply => "Supply here",
            Self::Stop => "Halt orders",
            Self::Guard => "Defend here",
            Self::Scatter => "Spread out",
            Self::Advance => "Fight en route",
            Self::Zone => "Pick guard area",
            Self::ForceFire => "Pick target",
            Self::Ferry => "Pick drop zone",
            Self::Deploy => "Deploy here",
            Self::Pack => "Pack up",
            Self::Unload => "Disembark",
            Self::Fire => "Fire in place",
        }
    }

    pub(super) fn active(self, input: &MatchInputState) -> bool {
        match self {
            Self::Zone => input.guard_zone().armed(),
            Self::Ferry => input.ferry().armed(),
            Self::ForceFire => input.force_fire_armed(),
            Self::Advance => input.attack_move_chord(),
            _ => false,
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct Orders {
    pub keys: Vec<Command>,
}

impl Orders {
    // Add a new capability once. A mixed group can issue it only if every
    // selected member accepts that same order.
    fn include(&mut self, first: bool, accepts: impl Fn(Command) -> bool) {
        use Command::*;
        if first {
            self.keys.clear();
            self.keys.extend(
                [
                    Stop, Guard, Scatter, Advance, Zone, ForceFire, Ferry, Deploy, Pack, Unload,
                    Fire,
                ]
                .into_iter()
                .filter(|&key| accepts(key)),
            );
        } else {
            self.keys.retain(|&key| accepts(key));
        }
    }
}

struct Source<'a> {
    sim: &'a Simulation,
    rules: &'a RuleSet,
    strings: &'a Strings,
    atlas: Option<&'a SidebarCameoAtlas>,
    control: ControlProjection<'a>,
    owner: InternedId,
}

impl Source<'_> {
    fn portrait(&self, object: &ObjectType) -> Portrait {
        let name =
            crate::assets::csf_file::type_ui_name(object.ui_name.as_deref(), self.strings.table());
        let name = if name.is_empty()
            || name.starts_with("MISSING:")
            || Some(name.as_str()) == object.ui_name.as_deref()
        {
            object.name.as_deref().unwrap_or(&object.id).to_owned()
        } else {
            name
        };
        let cameo = self.atlas.and_then(|atlas| {
            let alt = self.sim.houses().get(&self.owner).is_some_and(|house| {
                super::super::sidebar_render::shows_alt_cameo(
                    house,
                    object,
                    self.rules,
                    self.sim.interner().resolve(house.house_type_id()),
                    atlas.has_alternate(&object.id),
                )
            });
            atlas.cameo(&object.id, alt).copied()
        });
        Portrait { name, cameo }
    }

    fn orders(&self, id: u64, object: &ObjectType, first: bool, orders: &mut Orders) {
        use Command::*;
        let Self {
            sim,
            control,
            rules,
            owner,
            ..
        } = self;
        let Some(entity) = sim.entities().get(id) else {
            return;
        };
        let mobile = entity.category() != EntityCategory::Structure;
        let transport = object.passengers > 0 || entity.passenger_role().passenger_count() > 0;
        // A defusing tool or a disguise scanner isn't a ground weapon.
        let specialist = object.engineer || object.infiltrate || object.vehicle_thief;
        let deployment =
            dispatch::panel_deployment(sim, control, rules, id, *owner).map(|kind| match kind {
                dispatch::Deployment::Unload => Unload,
                dispatch::Deployment::Pack => Pack,
                dispatch::Deployment::Fire => Fire,
                dispatch::Deployment::Deploy => Deploy,
            });
        orders.include(first, |key| match key {
            Load(_) | Return | AutoSupply | HoldSupply => false,
            Stop => mobile && dispatch::stop_qualifies(sim, control, rules, id),
            Guard => mobile && sim.area_guard_key_command(id, rules).is_some(),
            Scatter => mobile && object.speed > 0 && sim.scatter_key_command(id, rules).is_some(),
            Advance => mobile && sim.techno_can_attack_move(id, rules),
            Zone => {
                !specialist
                    && !transport
                    && guard_zone::can_assign_unit(sim, control, rules, id, *owner)
            }
            ForceFire => {
                mobile
                    && !specialist
                    && !transport
                    && crate::sim::combat::combat_weapon::is_armed(
                        entity,
                        object,
                        sim.entities(),
                        rules,
                        sim.interner(),
                    )
            }
            Ferry => transport && ferry::ferry_transport(sim, control, rules, id, *owner).is_some(),
            Deploy | Pack | Fire | Unload => deployment == Some(key),
        });
    }
}

pub(super) struct Portrait {
    pub name: String,
    pub cameo: Option<SidebarCameoEntry>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum FuelBuilding {
    Refinery,
    Reserve,
}

impl FuelBuilding {
    fn for_type(ty: &ObjectType) -> Option<Self> {
        if ty.is_fuel_reserve() {
            Some(Self::Reserve)
        } else if ty.fuel_production > 0 {
            Some(Self::Refinery)
        } else {
            None
        }
    }
}

pub(super) struct Group {
    pub kind: InternedId,
    pub ability: &'static str,
    pub portrait: Portrait,
    pub ids: Vec<u64>,
    pub health: i64,
    pub gauge: Option<FuelGauge>,
    pub flight: Option<FlightPanel>,
    pub mixed_load: bool,
    pub mixed_next: bool,
    pub max_loads: u16,
    pub trucks_held: usize,
    pub fuel_building: Option<FuelBuilding>,
    pub low_fuel: Vec<u64>,
    pub strength: i64,
    pub band: HealthBand,
    pub ranks: u8,
    show_rank_name: bool,
    pub mission: Option<MissionType>,
    pub mixed: bool,
    pub deployed: bool,
    pub cargo: i64,
    pub room: i64,
    pub passengers: Vec<(InternedId, Portrait, usize)>,
    pub ammo: i64,
    pub magazine: i64,
    pub ore: i64,
    pub storage: i64,
}

impl Group {
    fn new(kind: InternedId, portrait: Portrait, object: &ObjectType) -> Self {
        let ability = if object.engineer {
            "Capture or repair buildings"
        } else if object.vehicle_thief {
            "Hijack vehicles"
        } else if object.infiltrate {
            "Infiltrate buildings"
        } else if object.can_c4 || object.c4 {
            "Demolition"
        } else if object.detect_disguise {
            "Detects disguises"
        } else {
            ""
        };
        Self {
            kind,
            ability,
            portrait,
            ids: Vec::new(),
            health: 0,
            gauge: None,
            flight: None,
            mixed_load: false,
            mixed_next: false,
            max_loads: object.fuel_cargo,
            trucks_held: 0,
            fuel_building: FuelBuilding::for_type(object),
            low_fuel: Vec::new(),
            strength: 0,
            band: HealthBand::Green,
            ranks: 0,
            show_rank_name: object.category != crate::rules::object_type::ObjectCategory::Vehicle,
            mission: None,
            mixed: false,
            deployed: false,
            cargo: 0,
            room: 0,
            passengers: Vec::new(),
            ammo: 0,
            magazine: 0,
            ore: 0,
            storage: 0,
        }
    }

    pub fn rank_name(&self) -> &'static str {
        if !self.show_rank_name {
            return "";
        }
        match self.ranks {
            0 => "",
            1 => "Rookie",
            2 => "Veteran",
            4 => "Elite",
            _ => "Mixed ranks",
        }
    }

    pub fn status(&self) -> &'static str {
        use MissionType::*;
        if self.mixed {
            return "Mixed orders";
        }
        if self.deployed {
            return "Deployed";
        }
        match self.mission {
            Some(Move | QMove) => "Moving",
            Some(Attack | Missile) => "Attacking",
            Some(AttackMove) => "Advancing",
            Some(AreaGuard) => "Guarding",
            Some(Guard | Sticky) => "Ready",
            Some(Retreat | Return) => "Returning",
            Some(Enter) => "Boarding",
            Some(Capture) => "Capturing",
            Some(Harvest) => "Mining",
            Some(Unload) if self.room > 0 => "Unloading",
            Some(Unload) => "Deploying",
            Some(Repair) => "Repairing",
            Some(Patrol) => "On patrol",
            Some(Hunt) => "Hunting",
            _ => "Standing by",
        }
    }
}

/// Live, positive-HP selections use the battlefield's inclusive condition
/// thresholds. A group of high-strength modded units can exceed one i32.
pub(super) fn health_band(hp: i64, strength: i64, red: f64, yellow: f64) -> HealthBand {
    if let (Ok(hp), Ok(strength)) = (i32::try_from(hp), i32::try_from(strength)) {
        return match crate::sim::combat::health_category(hp, strength, red, yellow) {
            0 => HealthBand::Red,
            1 => HealthBand::Yellow,
            _ => HealthBand::Green,
        };
    }
    let fraction = hp as f64 / strength as f64;
    if fraction <= red {
        HealthBand::Red
    } else if fraction <= yellow {
        HealthBand::Yellow
    } else {
        HealthBand::Green
    }
}

#[derive(Default)]
pub(super) struct Selection {
    pub ids: Vec<u64>,
    pub groups: Vec<Group>,
    pub orders: Orders,
}

impl Selection {
    pub fn read(
        presentation: &MatchPresentationState,
        host: &SimHost,
        strings: &Strings,
        ids: &[u64],
    ) -> Option<Self> {
        if ids.is_empty() {
            return None;
        }
        // The renderer's world copy deliberately omits all entities.
        // These questions belong to the world that supplied the frame.
        let runtime = host.home_runtime()?;
        let sim = &runtime.simulation;
        if sim.session().is_observer_view() {
            return None;
        }
        let rules = &runtime.resources.rules;
        let control = sim.control_projection();
        let owner = control.local_command_house()?;
        let source = Source {
            sim,
            rules,
            strings,
            control,
            owner,
            atlas: presentation.atlases().sidebar_cameo_atlas(),
        };
        let frame = presentation.frame(host)?;
        let fuel = sim.fuel_readings();
        let mut view = Self {
            ids: ids.to_vec(),
            ..Default::default()
        };
        for (index, &id) in view.ids.iter().enumerate() {
            let record = frame.object(id)?;
            let entity = sim.entities().get(id)?;
            if !source.control.can_order(entity.owner())
                || !record.is_object_alive()
                || record.in_limbo()
                || record.inside_transport
                || record.health.current() <= 0
            {
                return None;
            }
            let kind = record.type_ref();
            let object = sim.interner().object_type(kind, rules)?;
            let role = entity.passenger_role();
            let occupants = role.occupants().count();
            let gauge = fuel.as_ref().and_then(|readings| readings.read(id, object));
            // Leave the building UI, including the Treasury, to its owner.
            if record.category() == EntityCategory::Structure
                && (view.ids.len() != 1
                    || (occupants == 0
                        && (FuelBuilding::for_type(object).is_none() || gauge.is_none())))
            {
                return None;
            }
            source.orders(id, object, index == 0, &mut view.orders);
            let slot = view
                .groups
                .iter()
                .position(|group| group.kind == kind)
                .unwrap_or_else(|| {
                    view.groups
                        .push(Group::new(kind, source.portrait(object), object));
                    view.groups.len() - 1
                });
            let group = &mut view.groups[slot];
            let current = record.mission.effective().known();
            if group.ids.is_empty() {
                group.mission = current;
                group.deployed = record.is_fully_deployed();
            } else {
                group.mixed |=
                    group.mission != current || group.deployed != record.is_fully_deployed();
            }
            if object.flight_weapons.is_some() {
                let flight = (entity.owner() == owner && !entity.module_ignores_orders())
                    .then(|| sim.flight_panel(id, rules))
                    .flatten();
                if group.ids.is_empty() {
                    group.flight = flight;
                } else if let (Some(first), Some(other)) = (group.flight, flight) {
                    group.mixed_load |= first.loaded != other.loaded;
                    group.mixed_next |= first.next != other.next;
                } else {
                    group.flight = None;
                }
            }
            group.ids.push(id);
            if let Some(gauge) = gauge {
                if gauge.level <= 200 && group.fuel_building.is_none() {
                    group.low_fuel.push(id);
                }
                // The shortest remaining range determines how far this group can go.
                if group.gauge.is_none_or(|other| gauge.level < other.level) {
                    group.gauge = Some(gauge);
                }
            }
            group.health += i64::from(record.health.current());
            group.strength += i64::from(object.strength.max(1));
            if object.trainable {
                group.ranks |= match record.veterancy.rank_kind() {
                    VeterancyRank::Rookie => 1,
                    VeterancyRank::Veteran => 2,
                    VeterancyRank::Elite => 4,
                };
            }
            if object.ammo > 0 {
                group.ammo += i64::from(entity.ammo_current().max(0));
                group.magazine += i64::from(object.ammo);
            }
            if object.harvester
                && let Some(miner) = sim.miner_of(entity)
            {
                group.ore += miner.cargo().len() as i64;
                group.storage += i64::from(object.storage);
            }
            let passengers = if occupants > 0 {
                group.cargo += i64::from(occupants);
                group.room += i64::from(object.max_number_occupants);
                role.occupants().ids()
            } else if let Some(cargo) = role.cargo() {
                group.cargo += i64::from(cargo.total_size().max(cargo.count() as i32));
                group.room += i64::from(cargo.capacity());
                cargo.passengers()
            } else {
                group.room += i64::from(object.passengers.max(0));
                &[]
            };
            for &passenger in passengers {
                let Some(rider) = sim.entities().get(passenger) else {
                    continue;
                };
                let ty = rider.type_ref();
                if let Some((_, _, n)) = group.passengers.iter_mut().find(|(k, _, _)| *k == ty) {
                    *n += 1;
                } else if let Some(rider_type) = sim.interner().object_type(ty, rules) {
                    group.passengers.push((ty, source.portrait(rider_type), 1));
                }
            }
        }
        for group in &mut view.groups {
            group.band = health_band(
                group.health,
                group.strength,
                rules.general.condition_red,
                rules.general.condition_yellow,
            );
        }
        if let [group] = view.groups.as_slice()
            && group.flight.is_some()
        {
            use Command::*;
            view.orders.keys.retain(|k| matches!(k, Stop | ForceFire));
            view.orders.keys.splice(
                ..0,
                [
                    Load(FlightLoad::Air),
                    Load(FlightLoad::Ground),
                    Load(FlightLoad::Bomb),
                ],
            );
            view.orders.keys.push(Return);
        }
        // Keep mixed-force orders intact. For a tanker selection, name the
        // existing guard and stop bindings by the dispatch modes they set.
        if let [group] = view.groups.as_mut_slice()
            && group.fuel_building.is_none()
            && group.gauge.is_some_and(|g| g.cargo)
            && view.orders.keys.contains(&Command::Stop)
            && view.orders.keys.contains(&Command::Guard)
            && sim.fuel_dispatch_held(group.ids[0], rules).is_some()
        {
            group.trucks_held = group
                .ids
                .iter()
                .filter(|&&id| sim.fuel_dispatch_held(id, rules) == Some(true))
                .count();
            view.orders
                .keys
                .retain(|k| !matches!(k, Command::Stop | Command::Guard));
            view.orders
                .keys
                .splice(..0, [Command::AutoSupply, Command::HoldSupply]);
        }
        (!view.groups.is_empty()).then_some(view)
    }
}

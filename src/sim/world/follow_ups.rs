//! What the world's producers leave for the world, and the world's
//! application of it: the anims' follow-ups
//! ([`crate::sim::anim_class::AnimFollowUp`], held by the `AnimStore`), the
//! discoveries' ([`DiscoveryFollowUp`], held by [`DiscoveryFollowUps`]) and
//! what a call leaves for the first world caller up its chain: the locomotors'
//! stops, head commits' crate pickups, damage, Tag raises and the other
//! class calls a callee makes as its last act ([`CallFollowUp`], held by
//! [`CallFollowUps`]).

use std::collections::VecDeque;

use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimFollowUp;
use crate::sim::components::NavTargetRef;
use crate::sim::intern::InternedId;

use super::{FrameEffects, Simulation};
use crate::sim::anim_class::AnimStore;
use crate::sim::ares_firestorm::ares_immolation;
use crate::sim::ares_firestorm::ares_immolation_anim;
use crate::sim::building_art::set_building_stuff_enabled;
use crate::sim::combat::EntityDamageEvent;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::modifiers::set_body_rot;
use crate::sim::movement::DestinationTiming;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::slave_manager::reset_live_slaves;
use crate::sim::world::fly_process::fly_flight_step_tail;
use crate::sim::world::lifecycle::begin_particle_system_retirement;
use crate::sim::world::lifecycle::finish_particle_system_retirement;
use crate::sim::world::lifecycle::logic_objects::register_open_topped_passenger;
use crate::sim::world::sim_combat_commit::receive_own_health_c4;
use crate::sim::world::techno_ai::building_hit_retaliation;
use crate::sim::world::world_commands::techno_select_voice;

/// What a new discovery leaves for the world when its caller is the sight
/// walk's cell notification, a Foot's cell entry or a Foot's Place_Down
/// ([`super::lifecycle::leave_techno_discovery`]); a caller holding the
/// whole world runs it at once ([`super::lifecycle::discover_techno`]).
/// gamemd runs both inside DiscoveredBy (`TechnoClass 0x006F4960`, Building
/// `0x0044D5D0`).
/// Sim-scale deviation: left, it runs after the turn, frame step, House,
/// command dispatch or load step that made the discovery, never in a later
/// frame. What the discovery decides (its bits, Ambush's Hunt, the power
/// invalidation, Ares's recheck, House `+0x1F4`, the built type, whether the
/// building opens) it decides at once, except after a due Tag event, which
/// gamemd reads after the Tag's callbacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiscoveryFollowUp {
    /// Tag event 4 (`0x006F4A03..0x006F4A18`), which the object's Tag or a
    /// listening module was due, then the rest of the discovery as gamemd
    /// reads it after the Tag's callbacks: Ares's recheck, House `+0x1F4` and
    /// the Building tail.
    TagEvent { id: u64, viewer: InternedId },
    /// The Grand_Opening (`0x00445F80`) the Building tail admitted, with
    /// ScenarioInit as it stood at the discovery.
    GrandOpening {
        id: u64,
        scenario_initialization: bool,
    },
}

impl DiscoveryFollowUp {
    /// Whether one the world held to the end of its producer still applies
    /// when the world comes to it ([`Simulation::apply_world_follow_ups`]).
    /// A Tag event fires for an object still stored, even one that died
    /// since its discovery (residual: there its "discovered" event follows
    /// its death's). A Grand_Opening runs only for a building still alive on
    /// the map. Residual: gamemd opened it at the discovery, before its Limbo
    /// took the opening back; that Limbo revokes the type's self-heal whether
    /// or not the building opened (`0x004459AE`). Opening it after its Limbo
    /// would leave its house the self-heal for good and start the opening
    /// anims of a building off the map. One run at once, or after its own
    /// Tag event, does not ask: gamemd's Building tail (`0x0044D5D0`) opens a
    /// building its Tag event destroyed.
    fn still_applies(self, entities: &EntityStore) -> bool {
        match self {
            Self::TagEvent { id, .. } => entities.contains(id),
            Self::GrandOpening { id, .. } => entities
                .status(id)
                .is_some_and(|status| status.is_object_alive() && !status.in_limbo()),
        }
    }
}

/// The discoveries' follow-ups waiting for the world ([`DiscoveryFollowUp`]),
/// in the order they were left. Never saved, compared or hashed: the world
/// applies them in the frame that left them.
#[derive(Debug, Clone, Default)]
pub struct DiscoveryFollowUps(Vec<DiscoveryFollowUp>);

impl DiscoveryFollowUps {
    /// Leave `follow_up` for the world.
    pub(crate) fn push(&mut self, follow_up: DiscoveryFollowUp) {
        self.0.push(follow_up);
    }

    /// Whether any waits.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Take every waiting one, in order, leaving none.
    pub(crate) fn take(&mut self) -> Vec<DiscoveryFollowUp> {
        std::mem::take(&mut self.0)
    }
}

/// A follow-up of either store, in the applier's order.
enum WorldFollowUp {
    Anim(AnimFollowUp),
    Discovery(DiscoveryFollowUp),
}

/// Whether anything waits for [`Simulation::apply_world_follow_ups`].
#[inline]
pub(crate) fn has_world_follow_ups(
    anims: &AnimStore,
    discovery_follow_ups: &crate::sim::world::DiscoveryFollowUps,
) -> bool {
    anims.has_follow_ups() || !discovery_follow_ups.is_empty()
}

/// What the anims and discoveries left, the anims' first: one store does
/// not see the other's order.
fn take_world_follow_ups(
    anim_store: &mut AnimStore,
    discovery_follow_ups: &mut crate::sim::world::DiscoveryFollowUps,
) -> Vec<WorldFollowUp> {
    let anims = anim_store.take_follow_ups();
    let discoveries = discovery_follow_ups.take();
    anims
        .into_iter()
        .map(WorldFollowUp::Anim)
        .chain(discoveries.into_iter().map(WorldFollowUp::Discovery))
        .collect()
}

impl Simulation {
    /// Apply what the anims and discoveries left for the world, the anims'
    /// first (sim-scale deviation: gamemd runs each where it was made, so a
    /// discovery's tail and an anim's can come in the other order). What
    /// applying one leaves applies right after it and before the next, as
    /// gamemd nests it in that one's call; there it runs mid-call, here after
    /// the call (sim-scale deviation).
    pub fn apply_world_follow_ups(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut pending = VecDeque::from(take_world_follow_ups(
            &mut self.substrate.anims,
            &mut self.substrate.discovery_follow_ups,
        ));
        while let Some(follow_up) = pending.pop_front() {
            match follow_up {
                WorldFollowUp::Anim(follow_up) => {
                    self.apply_anim_follow_up(follow_up, rules, frame_effects)
                }
                WorldFollowUp::Discovery(follow_up) => {
                    if follow_up.still_applies(&self.substrate.entities) {
                        self.apply_discovery_follow_up(follow_up, rules, frame_effects)
                    }
                }
            }
            for nested in take_world_follow_ups(
                &mut self.substrate.anims,
                &mut self.substrate.discovery_follow_ups,
            )
            .into_iter()
            .rev()
            {
                pending.push_front(nested);
            }
        }
    }
}

/// What a call leaves for the first world caller up its chain
/// ([`CallFollowUps`]): where gamemd's `Stop_Moving` (ILocomotion `+0x48`)
/// reaches damage or the aircraft setter, the Fly, Jumpjet and Tunnel stops'
/// self-destruct and Fly's re-target, and the tails that follow a stop in
/// Foot's null destination and Fly's Power_Off; the crate pickup a head
/// commit asks for ([`CallFollowUp::PickupCrate`]); a `ReceiveDamage` or
/// `Apply_area_damage` a callee leaves as its last act
/// ([`CallFollowUp::Damage`]); and a Tag raise a callee leaves as its last
/// act ([`CallFollowUp::Tag`]), with the rest of its caller's native body
/// where that reads what the raise's actions change; the represented
/// Target and destination setters a callee calls as its last act, whose
/// read-only preflight answers at the call ([`CallFollowUp::Target`],
/// [`CallFollowUp::Destination`]); and the other class calls a callee
/// makes as its last act without reading their answer: a scatter, an idle
/// entry, a destination, a queued, assigned or commenced mission, a mission
/// state or timer, an archived target, a Stun, a Limbo, a slave reset, a
/// (de)activation, a house's tech recheck or factory refresh, a factory's
/// abandoned object and its delete, an owner change and a raid's end, a
/// hospital's or armory's exit, a team removal or rejoin and the rest of a
/// removal, a bullet's Fire, a parasite's exit, a Guard reset, an
/// open-topped rider's logic entry, a building's stuff, a lifted object's
/// release, a Tesla charge, a Track zone drop's stop, a navigation
/// queue's shift, a navigation list's rotation and a deactivated Unit's
/// driver stop.
/// A callee that leaves two keeps their native order. A function that
/// takes the owners it uses leaves what its callees left for its own
/// caller; the first caller holding the world applies them when its call
/// into such a chain returns ([`Simulation::apply_call_follow_ups`]),
/// before it reads the owners again: a unit its stop destroys is dead when
/// that caller looks.
/// Sim-scale deviation (the notes wait for the first world caller): where
/// gamemd makes the call inside a callee's body, the rest of that body runs
/// before it; the notes still apply in the order they were left. A unit a
/// note kills is dead at once for the notes after it: the applier skips
/// the dead unit's own later notes and those that target it
/// ([`CallFollowUps`]'s dead rule), though its removal waits as before.
/// Sim-scale deviation (the stops): gamemd runs each inside its stop; here what the
/// chain does after the stop on its way out runs first. Foot's null
/// destination and Fly's Power_Off leave their own tails behind the stop's
/// follow-ups, so they keep their order; the other callers do nothing after
/// the stop, except on the owners the residuals below name. Walk's pending
/// deploy waits only while a Wasm module decides `DeployAllowed` (VERA's own
/// feature, asked with the world); without one it runs in the stop.
/// - RESIDUAL: a Tunnel infantryman whose accepted action at Health 0
///   re-enters Stop_Driver (`0x0051DAF0`, its Can_Enter_Cell call and second
///   stop) finishes Do_Action before his stop's self-destruct. Mods only:
///   retail gives no infantry a Tunnel locomotor.
/// - RESIDUAL: a teleporting Unit (`Teleporter=`) with a Jumpjet or Tunnel
///   locomotor active at its pad takes its arm's reassign, mission and
///   Enter before its stop's follow-up. Retail data can give one: the
///   Magnetron's `LocomotorBeam` (`IsLocomotor=yes`, Jumpjet) on a Chrono
///   Miner still lifted and moving, whose landing search then fails. Not
///   traced to a mission that reaches the arm; the miner still dies when
///   the world call that reached it returns.
/// - RESIDUAL: a train car with a Jumpjet or Tunnel locomotor active lets
///   the cars after it stop before its stop's follow-up.
/// - RESIDUAL: what a Walk or Jumpjet stop leaves (a Wasm `DeployAllowed`
///   deploy; a Rocketeer whose landing search fails destroys himself)
///   follows the writes its caller makes after the stop: the PerCell range
///   stop's `+0x5E0` clear (`0x004D882F..0x004D896E`), scatter-or-stop's
///   speed and `+0x5E0` writes (`75B7E1..75B828`; while its stop left a
///   note, its class setter waits behind it, so the refusal gate
///   `0x0051AA49` still reads Doing), and navigation finish's `75BF38` speed
///   write, head clear and second Walk stop, which also precede its
///   setter's null tail. Neither the deploy nor the self-destruct reads
///   them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CallFollowUp {
    /// `ReceiveDamage` of the owner's own Health with `C4Warhead=`, ignoring
    /// defenses ([`Simulation::receive_own_health_c4`]), then the stop's
    /// write on the owner's locomotor, if it still has one.
    SelfDestruct { id: u64, then: SelfDestructTail },
    /// The aircraft's class setter (vt+0x480,
    /// [`Simulation::assign_aircraft_destination`]) its callee made on `id`
    /// as its last act, for an owner still stored: Fly's re-target
    /// (`0x004CD0F7`, `0x004CD124`), Paradrop's Approach, Mission_Retreat
    /// (`0x00415A50`).
    AircraftDestination {
        id: u64,
        target: Option<NavTargetRef>,
    },
    /// `Queue_Mission(mission, commence)` (vt+0x1E8,
    /// [`Simulation::mission_queue_exact`]) of `id`, which its callee made
    /// after the call its note before this one makes, as its last act; with
    /// `commence` the mission commences at once when it is ready. Paradrop's
    /// Approach queues Retreat after `Assign_Destination(NULL)`
    /// (`0x004158ED..0x00415901`), a computer Unit's crush charge Move after
    /// its SetDestination (`0x00738535..0x0073866E`), the Armory Guard after
    /// its trainee's exit, and a seek or step that queues after its setter:
    /// a grinder's Eaten, a bunker's or vehicle's Capture (commenced), a
    /// calmed berserker's Guard or Hunt, a parked Move, a Tesla charge's
    /// Attack.
    QueueMission {
        id: u64,
        mission: crate::sim::mission::MissionType,
        commence: bool,
    },
    /// The rest of Foot's null destination after its stop
    /// ([`crate::sim::movement::navcom::foot_null_destination`]): NavCom cleared again
    /// (`0x004D96BC`), so a re-target's NavCom does not survive, and the
    /// timer tail (`0x004D96C2..0x004D9707`).
    FootNullTail { id: u64 },
    /// The rest of Fly's Power_Off after its stop
    /// ([`crate::sim::world::fly_orders::fly_power_off`]): the fall counter cleared and the
    /// base flag write (`0x0055A910`), after the re-target's Move_To, which
    /// refuses an unpowered owner.
    PowerOffTail { id: u64 },
    /// An unforced deploy request
    /// ([`crate::sim::deploy::infantry_request_deploy`]: Walk's pending
    /// deploy, Stop callback `0x00521B40`, which has dropped the pending
    /// byte; Guard's automatic deploy, `0x00521631`; the Approach deploy arm,
    /// `0x00522472`) while a Wasm module decides `DeployAllowed`: the module
    /// is asked, then Do_Action(Deploy) runs unless it refused, for an owner
    /// still stored.
    PendingDeploy { id: u64 },
    /// `CellClass::PickupCrate` (`0x00481A00`) for Foot `id` at `cell`, which
    /// held a crate when a head commit took its step there
    /// ([`crate::sim::movement::track_host::leave_crate_pickup`]): Drive and Ship's Force_Track
    /// (`0x004B0D1B`, `0x006A03EB`), Drive's finalize tail (`0x004B46E6`, Ship
    /// `0x006A3D15`), Walk's FindSubCellDest (`0x0075C56C`) and Mech's head
    /// (`0x005B1894`). The pickup reads the cell and the owner again.
    /// Sim-scale deviation: gamemd picks the crate up inside the commit and a
    /// false answer drops the head; here the head stays. So a Unit crate's
    /// vehicle lands beside the cell its picker already holds instead of on
    /// it (`0x0048231E`), or, boxed in with no free cell nearby, the crate
    /// pays money instead (`0x00482454`); a crate Tag that kills the picker
    /// does so after its step; a bunker's sell release picks up after it
    /// clears both links and breaks the contact. The crate's effects land
    /// when the host's world caller returns, in the same frame.
    PickupCrate { id: u64, cell: (i16, i16) },
    /// A `ReceiveDamage` or `Apply_area_damage` its callee made as its last
    /// act ([`DamageNote`]). The world caller commits it when its call
    /// returns; gamemd commits it before the callee returns, so the rest of
    /// any caller between the two runs first (the sim-scale deviation
    /// above).
    Damage(DamageNote),
    /// A presentation light request (`0x0048A620`) its callee made after a
    /// damage call it left, so it keeps its place among the lights that
    /// damage's deaths request.
    Light(crate::sim::combat::CombatLightRequest),
    /// A Tag raise its callee made as its last act
    /// ([`crate::sim::trigger_runtime::TagNote`]). The world caller raises
    /// it when its call returns; gamemd raises it before the callee returns,
    /// so the rest of any caller between the two runs first (the sim-scale
    /// deviation above).
    Tag(crate::sim::trigger_runtime::TagNote),
    /// The rest of `TechnoClass::Select @ 0x006FBFA0` after its Tag event 33
    /// (`0x006FBFD0..0x006FBFE4`), for the object `id` it selected: VoiceSelect
    /// (`0x006FBFE9..0x006FC018`) as the frame's voice latch admits it, then
    /// the planning-node add (`0x006FC020`).
    SelectTail { id: u64 },
    /// The rest of a surviving building's hit response after
    /// NotifyUnderAttack (`0x00442980` on): building `id`'s retaliation
    /// against `source` ([`building_hit_retaliation`]).
    BuildingHitTail { id: u64, source: u64 },
    /// Ares' grinder refund for the hijacker of the ground `vehicle` it ate,
    /// after the grinder's Tag events (Ares.dll 100498D0 / 1004C460).
    HijackerRefund { vehicle: u64, grinder: u64 },
    /// `TechnoClass::Scatter(source, flags)` (vtable `+0x174`,
    /// [`Simulation::scatter`]) its callee asked of `id` as its last act, or
    /// in a walk of a list it selected first. Hover's found path
    /// (`hover_found_path`) still reloads its own retry count after its
    /// ally-cell scatter; the scatter reads none of it. The world caller makes it when its
    /// call returns; a bridge change the Infantry's immediate
    /// Process answers reaches the frame's navigation requests, as the
    /// callers' bridge answers did. A receiver error (malformed live state)
    /// is logged and leaves that receiver in place; the frame goes on.
    Scatter {
        id: u64,
        source: Option<crate::sim::components::DriveCoord>,
        flags: crate::sim::movement::ScatterFlags,
    },
    /// The rest of `BuildingClass::Clear_Factory_Bib @ 0x00449540` after
    /// the busy head Cell `cell`'s Scatters (`0x0044962F..0x0044968F`,
    /// [`crate::sim::world::techno_ai::scatter_exit_bib_neighbour`]): left
    /// behind those Scatters, so the eight neighbours are read after them, as
    /// gamemd reads them. It runs whoever lives; it excludes `producer` only.
    ExitBibNeighbours { producer: u64, cell: (u16, u16) },
    /// `Enter_Idle_Mode` (vtable `+0x484`,
    /// [`crate::sim::world::enter_idle_mode`]) its callee made on `id` as its
    /// last act or before the notes after it, whose answer it did not read.
    Idle { id: u64 },
    /// The mission handler's state (`Mission+0xBC`) its callee set on `id`
    /// after the note before this one, as its last act: Patrol's idle exit
    /// sets 3 after Enter_Idle_Mode, which can Commence a new mission.
    MissionState { id: u64, state: u32 },
    /// `Assign_Destination(NULL)` (vtable `+0x480`,
    /// [`assign_null_destination`](crate::sim::movement::assign_null_destination))
    /// its callee made on `id` as its last act.
    NullDestination { id: u64 },
    /// `Stun` (Foot `0x004D5660`, Techno vt+0x3A0, [`Simulation::stun`]) a
    /// sinking start made on `id` as its last act.
    Stun { id: u64 },
    /// `SlaveManagerClass`'s reset of every live slave to Guard
    /// ([`reset_live_slaves`]), which a manager state change
    /// (`0x006B0C80`, `0x006B0CC0`, `0x006B0D10`) made on `master`'s manager
    /// as its last act.
    ResetSlaves { master: u64 },
    /// A slave's `Limbo` (`InfantryClass::Limbo @ 0x0051DF10`,
    /// [`Simulation::techno_limbo_with_context`]) whose answer its caller
    /// does not read.
    Limbo { id: u64 },
    /// `TechnoClass::Deactivate` ([`Simulation::techno_deactivate`]) its
    /// callee made on `id` as its last act, or LostPoweredCenter's walk
    /// (`0x0050E104..0x0050E14C`) made on each object it gave, before its
    /// line ([`CallFollowUp::HouseEva`]).
    Deactivate { id: u64 },
    /// `TechnoClass::Reactivate` ([`Simulation::techno_reactivate`]) its
    /// callee made on `id` as its last act, or before the tech recheck it
    /// then requests ([`CallFollowUp::TechRecheck`]).
    Reactivate { id: u64 },
    /// The rest of `TechnoClass::Reactivate` after ResetOrdersToGuard
    /// ([`crate::sim::powered_unit::techno_reactivate_tail`]): Power_On, the
    /// sound and the latch (`0x0070FC00..0x0070FC7A`), and Ares's light and
    /// factory queues when it was offline, behind ResetOrdersToGuard's notes,
    /// which gamemd makes before Power_On. `placement_depth` is the
    /// IKnowWhatImDoing mutex when Reactivate began.
    ReactivateTail {
        id: u64,
        was_offline: bool,
        placement_depth: u32,
    },
    /// The rest of Ares's DisableEMPEffect (`100627F0`) or PoweredBy's
    /// DisableEMPEffect2 (`10062650`) after its Reactivate
    /// ([`Simulation::finish_ares_emp_recovery`]) for `id`, behind the notes
    /// Reactivate left (its Target(NULL) `0x0070F865`, stop notes and
    /// [`CallFollowUp::ReactivateTail`]).
    AresEmpRecovery {
        id: u64,
        focus: Option<Option<crate::sim::combat::TargetKind>>,
        sparkle: bool,
        ai_mission: crate::sim::mission::MissionType,
    },
    /// The rest of `CaptureManagerClass::DecideUnitFate` after the unit left
    /// its team (`0x004723E4..0x0047263C`,
    /// [`decide_unit_fate_tail`](crate::sim::capture_manager::decide_unit_fate_tail))
    /// for `controller`'s `unit`,
    /// behind the idle entry the leave left (`0x004723DF`), whose mission
    /// and team the rest reads.
    FateTail { controller: u64, unit: u64 },
    /// The responder scan and dispatch of `TechnoClass__RespondToBaseAttack`
    /// (`0x007081A9..`,
    /// [`crate::sim::combat::base_defense_response::respond_to_base_attack_scan`])
    /// for `victim` against `attacker` with the threat `budget`, behind the
    /// idle entries the suspension of the house's teams left (`0x00708198`),
    /// whose missions the scan reads.
    BaseDefenseScan {
        victim: u64,
        attacker: u64,
        budget: i32,
    },
    /// The rest of TAction109's walk around the waypoint cell `center`
    /// ([`crate::sim::superweapon::iron_curtain::curtain_walk_at_waypoint`])
    /// from cell-spread entry `spread`, at the live successor of `after`,
    /// behind the notes `after`'s IronCurtain (vt+0x154, `0x006E37C9`) left,
    /// which gamemd makes before it reads the successor (`+0x30`,
    /// `0x006E37CF`).
    CurtainWalk {
        center: (i16, i16),
        spread: u8,
        after: u64,
    },
    /// The rest of `TeleportLocomotionClass::Update_Position`'s walk of the
    /// destination cell, its tail and the calling state's use of the answer
    /// ([`Simulation::chrono_walk_resume`]), behind the notes an object's
    /// kill left (`ReceiveDamage` vt+0x16C at `0x0071836E`, `0x007183C8`,
    /// `0x0071840F`), which gamemd makes before it reads on.
    ChronoWalk(crate::sim::movement::ChronoWalk),
    /// The rest of Walk's failed Find_Path tail for `id` from `stage`
    /// ([`Simulation::finish_failed_walk_tail`]), behind the notes the part
    /// before it left: the failed path receiver's (`+0x4F4`, `0x0075AFEE`),
    /// whose destination the CloseEnough test reads, or a NULL
    /// destination's or the exhausted retry's Target(NULL) (`0x0075B2B6`),
    /// which come before the Stop (`0x0075B2D2`).
    FailedWalkTail {
        id: u64,
        stage: crate::sim::movement::FailedWalkStage,
    },
    /// The rest of the Approach deploy arm for `id`
    /// ([`crate::sim::movement::approach_deploy_tail`]: the pending-deploy
    /// byte, `0x005224A1`, for an owner still stored, and the discarded
    /// Scenario RandomRanged(0, 2)), behind the notes its stop
    /// (ILocomotion+0x48) left, which gamemd makes inside the stop.
    ApproachDeployTail { id: u64 },
    /// The tech-tree recheck (House `+0x1FC`,
    /// [`HouseState::request_tech_recheck`](crate::sim::house_state::HouseState::request_tech_recheck))
    /// Ares's EMP recovery (`1004B528..575`) requests from `house` after
    /// its Reactivate, as its last act.
    TechRecheck { house: InternedId },
    /// `ChangeOwner(owner)` ([`Simulation::change_owner_with_rules`]) its
    /// callee made on `id` after any announcement of its own, as its last
    /// act or before the raid's end it then makes ([`CallFollowUp::RaidOver`]):
    /// Ares's SetOwningHouse when an occupier raids a garrisoned building
    /// (`10017240`) and when the emptied building goes back (`100136C0`).
    ChangeOwner { id: u64, owner: InternedId },
    /// The raid's end ([`crate::sim::ares_garrison::end_raid`], OwnerBeforeRaid
    /// cleared) that Ares's evalRaidStatus (`100136C0`) makes on `building`
    /// after the owner change its note before this one makes, if any, as
    /// its last act.
    RaidOver { building: u64 },
    /// Cargo's head popped and kicked out through ExitObject (vt+0x100,
    /// `0x00443C60`) at the empty cell, its answer ignored
    /// ([`crate::sim::passenger::depart_cargo_head`] with the Hospital
    /// route) on `building`, as its callee's last act or before the Guard it
    /// then queues ([`CallFollowUp::QueueMission`]): Ares's
    /// KickOutHospitalArmory (`10012920`) and the Armory's promotion, whose
    /// trainee turns elite first (`promote`).
    HospitalExit { building: u64, promote: bool },
    /// `TeamClass::Remove_Member` (`0x006EA870`, idle entry allowed,
    /// [`Simulation::team_remove_member`]) of `id` from `team` that its
    /// callee made as its last act: Drop_Payload's landed passenger
    /// (`0x00415DF6..0x00415EAA`).
    TeamRemove { team: u64, id: u64 },
    /// `TeamClass::Add_Member(id, 0)` ([`Simulation::team_add_member`], which
    /// asks Can_Add) of `id` to `team`: one its callee made as its last act,
    /// a released parasite's owner rejoining its team (`0x0062A759`,
    /// `0x0062A3BC`), or Change Team's join of each member behind its
    /// removal's idle entry (script action 18, `0x006E96BD..0x006E972B`),
    /// before the old team's [`CallFollowUp::DestroyTeam`].
    TeamAdd { team: u64, id: u64 },
    /// `TeamClass::~TeamClass @ 0x006E8DE0` (`vt+0x20(1)`,
    /// [`Simulation::destroy_team`]) of `team`: Change Team's delete of the
    /// old team after every member's join (script action 18,
    /// `0x006E96BD..0x006E972B`), whose Tag test (`0x006E8E75..0x006E8EAB`)
    /// reads the references the joins dropped.
    DestroyTeam { team: u64 },
    /// The rest of `TeamClass::Add_Member @ 0x006EA500` after the old team's
    /// Remove_Member (`0x006EA53D..0x006EA603`,
    /// [`Simulation::team_join_member`]): `id` joins `team` for the TaskForce
    /// entry `slot` Can_Add chose, after the idle entry the removal left
    /// ([`CallFollowUp::Idle`]), which reads whether it is in a team.
    TeamJoin {
        team: u64,
        id: u64,
        constrained: bool,
        slot: usize,
    },
    /// `Assign_Mission(mission)` (vt+0x1F0, `0x005B2FD0`,
    /// [`ObjectSubstrate::mission_assign_exact`]) of `id`, which its callee
    /// made after the destination its note before this one sets, as its last
    /// act: Infantry's computer capture arm (`0x0051F456..0x0051F4D2`).
    AssignMission {
        id: u64,
        mission: crate::sim::mission::MissionType,
    },
    /// The mission timer (`+0xC8`) its callee restarted on `id` as
    /// `{start, -, delay}` after the destination its note before this one
    /// sets, as its last act: MOVE_HERE's `{Frame, -, 0}`
    /// (`0x004D91F1..0x004D920D`).
    MissionTimer { id: u64, start: i32, delay: i32 },
    /// `MissionClass::Commence` (vt+0x1EC, `0x005B3570`,
    /// [`ObjectSubstrate::mission_commence_exact`]) of `id` with no
    /// Ready_To_Commence, which its callee made after the call its note
    /// before this one makes, if any, as its last act or before the notes
    /// after it: Infantry's arrival (`0x0051A88B..0x0051A8C5`), after its
    /// idle entry; a computer Unit's factory post (`0x0073AA70`), after its
    /// destination.
    Commence { id: u64 },
    /// `TechnoClass::Set_ArchiveTarget @ 0x0070C610` of `id`, which its
    /// callee made after the Commence its note before this one makes and
    /// before the AreaGuard it then queues ([`CallFollowUp::QueueMission`]):
    /// a computer Unit's factory post (`0x0073AA88`).
    ArchiveTarget {
        id: u64,
        target: Option<crate::sim::combat::TargetKind>,
    },
    /// The charge latch (Foot `+0x68E`,
    /// [`crate::sim::tesla_charging::TeslaCharger`]) its callee set on `id`
    /// after the Target its note before this one sets, which an Infantry
    /// setter clears (`0x0051B310`), and before the Attack it then queues
    /// ([`CallFollowUp::QueueMission`]): the adjacency scan's coil.
    TeslaCharge { id: u64 },
    /// `HouseClass::Update_FactoriesQueues` (`0x00509140`,
    /// [`crate::sim::production::queue_factory_update`]) of `owner`'s
    /// `category` that its callee made as its last act: Ares's
    /// BuildingExt::UpdateFactoryQueues (`10013250`) and Building GoOffline/
    /// GoOnline (`0x00452360`, `0x00452260`).
    FactoryQueues {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
    },
    /// Single-category tail of `HouseClass::Update_FactoriesQueues`
    /// (`0x00509140`, [`crate::sim::production::update_single_factory_queue`]):
    /// queued behind `Defense`'s notes under Ares (`10025100`) so `Building`
    /// runs after `Defense`'s abandon and restart finish.
    FactoryQueueSingle {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
    },
    /// The tail of `HouseClass::Update_FactoriesQueues` (`0x00509140`,
    /// [`crate::sim::production::finish_factory_queue_abandon`]) after an
    /// unbuildable active product's [`CallFollowUp::AbandonTail`] settled:
    /// starts the next queued build and leaves [`CallFollowUp::DeleteEmptyFactory`].
    UpdateFactoryQueueTail {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
    },
    /// Delete `owner`'s `category` House factory if `object.is_none() &&
    /// queue.is_empty()` after `StartNext`'s [`CallFollowUp::BeginProduction`]
    /// settled (`0x00509290`).
    DeleteEmptyFactory {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
    },
    /// The tail of `HouseClass::Abandon_Production` (`0x004FAA10`,
    /// [`crate::sim::production::finish_house_abandon_note`]) after an active
    /// product's [`CallFollowUp::AbandonTail`] settled: emits the local unlink
    /// notice and starts the next queued build or deletes the empty factory.
    FinishHouseAbandon {
        owner: InternedId,
        category: crate::sim::production::ProductionCategory,
        construction_order: u64,
    },
    /// The rest of `FactoryClass::AbandonProduction @ 0x004C9FF0` for the
    /// object `holder`'s factory let go
    /// ([`crate::sim::production::settle_abandoned`]): its refund, the
    /// choice a computer `owner` forgets and the held object's destruction,
    /// which its callee left before the delete it then makes
    /// ([`CallFollowUp::DeleteFactory`]).
    SettleAbandoned {
        owner: InternedId,
        holder: crate::sim::production::FactoryHolder,
        abandoned: crate::sim::production::AbandonedObject,
    },
    /// The delete (`vt+0x20`,
    /// [`crate::sim::production::ProductionState::delete_factory`]) of
    /// `holder`'s factory, which its callee made after the abandon its note
    /// before this one settles, if any, as its last act.
    DeleteFactory {
        holder: crate::sim::production::FactoryHolder,
    },
    /// The shared stop/waypoint pair
    /// ([`Simulation::stop_or_take_next_waypoint`]) its callee made on `id`
    /// as its last act, whose answer it did not read: the outer Process zone
    /// drop (`0x004B09EC..0x004B0A68`, `0x006A00B5..0x006A0131`).
    WaypointStop { id: u64 },
    /// Unit's destination setter (vt+0x480, `0x00741970`,
    /// [`Simulation::set_unit_destination`]) a Unit scatter made on `id` as
    /// its last act, a computer Unit's crush charge before the Move it
    /// queues ([`CallFollowUp::QueueMission`]), a computer Unit's factory
    /// post before its Commence ([`CallFollowUp::Commence`]), or
    /// Mission_Harvest's FINDING_HOME staging cell (`0x0073EDB5`) before its
    /// Rate epilogue, whose answer it did not read.
    UnitDestination {
        id: u64,
        target: NavTargetRef,
        clear_queue: bool,
    },
    /// `BulletClass::Fire` of a bullet its callee built as its last act
    /// ([`crate::sim::combat::admit_fired_bullet`]), fired with the weapon
    /// `weapon` names. The callee allocated `bullet_id` and drew what the
    /// construction draws; admission's own draws follow them.
    AdmitBullet {
        weapon: InternedId,
        bullet_id: u64,
        bullet: crate::sim::combat::FiredBullet,
    },
    /// `ParasiteClass::ExitUnit` ([`Simulation::parasite_release`]) a
    /// forced release made on `owner`'s parasite as its last act, or before
    /// the notes after it: Phobos AutoDeath's limbo arm
    /// ([`crate::sim::auto_death`]) and PassengerDeletion's parasite
    /// ([`crate::sim::passenger_deletion`]).
    ParasiteExit { owner: u64 },
    /// `AnimExt::CreateRandomAnim`'s construction half
    /// ([`Simulation::spawn_owned_anim`]) of the anim type its callee
    /// already drew, owned by `owner_house` (and `owner_object`, if any) and
    /// invoked by `invoker`, before the notes after it: Phobos AutoDeath's
    /// Vanish arm and PassengerDeletion. An anim is made whoever lives.
    SpawnOwnedAnim {
        type_name: InternedId,
        coord: crate::sim::anim_class::AnimWorldCoord,
        /// `new AnimClass(..., delay, 1, 0x600, 0, 0)`'s delay.
        delay: u16,
        owner_house: InternedId,
        owner_object: Option<u64>,
        invoker: Option<u64>,
    },
    /// `BuildingClass::UnloadBunker @ 0x004593A0`'s sell/death release of
    /// `building`'s occupant
    /// ([`crate::sim::docking::bunker_link::release_sell_destroy`]), before
    /// the notes after it: Phobos AutoDeath's Vanish arm.
    BunkerRelease { building: u64 },
    /// `transport`'s gunner hand-off after a rider left for good
    /// ([`crate::sim::passenger::hand_gunner_to_cargo_tail`]): `RemoveGunner`
    /// (`UnitClass` vt+0x4D8) of `removed`, then the cargo's last passenger's
    /// `ReceiveGunner` (vt+0x4D4). Phobos AutoDeath's limbo arm leaves it
    /// after the rider's UnInit, PassengerDeletion before its kill. Phobos
    /// makes both calls whoever lives, and their guards read the transport's
    /// `Gunner=` as the note applies.
    GunnerHandOff {
        transport: u64,
        removed: Option<u64>,
    },
    /// Orders reset to Guard (vt+0x3D0, [`Simulation::reset_orders_to_guard`])
    /// its callee made on `id` as its last act: a capture's captive, a slave
    /// manager's slaves ([`reset_live_slaves`]), an open-topped rider before
    /// it joins the logic order ([`CallFollowUp::OpenToppedLogic`]).
    GuardOrders { id: u64 },
    /// `LogicClass::AddObject(rider, false)` (`0x0055BAA0`,
    /// [`register_open_topped_passenger`]) that SetInOpenTransport
    /// (`0x00710470`) makes at `0x00710492` on the open-topped rider `id`
    /// after its Guard reset, as its last act: the rider's AI stays in the
    /// logic order.
    OpenToppedLogic { id: u64 },
    /// A building's stuff switched on or off
    /// ([`crate::sim::building_art_admission::set_building_stuff_enabled`])
    /// as its callee's last act: off for a returned tech building
    /// (`DisableStuff @ 0x00452480`, Ares `10024150`), on after an owner
    /// change (`0x004484AF`, `0x004484C6`).
    BuildingStuff { id: u64, enabled: bool },
    /// The lifted object's release (`0x004D9509`,
    /// [`Simulation::release_locomotor`]) Foot's destination admission made
    /// on `id`, which still holds its target, as its last act.
    ReleaseLift { id: u64 },
    /// Phobos (hook `0x0054DAC4`): the lift of `id` has ended, so its body
    /// turns at its type's `ROT=` again, through a module `ROTMultiplier`.
    TypeBodyRot { id: u64 },
    /// The Target setter (vt+0x3C8, [`Simulation::assign_target_represented`])
    /// its callee made on `id` as its last act or before the notes after it,
    /// after the setter's read-only preflight answered the callee
    /// ([`crate::sim::mission::authority::leave_target_represented`]).
    /// `discard_effects`: the callee gave the setter fresh frame effects, so
    /// its presentation and module records go nowhere, as they went before.
    Target {
        id: u64,
        target: Option<crate::sim::combat::TargetKind>,
        discard_effects: bool,
    },
    /// The destination setter (vt+0x480) its callee made on `id` as its last
    /// act or before the notes after it, after the setter's read-only
    /// preflight answered the callee
    /// ([`crate::sim::mission::authority::leave_destination_represented`]):
    /// with mode 1 ([`Simulation::assign_destination_represented`]), or with
    /// `keep_queue` mode 0, which keeps NavQueue
    /// ([`Simulation::assign_destination_keeping_queue`]).
    Destination {
        id: u64,
        target: Option<NavTargetRef>,
        keep_queue: bool,
    },
    /// The shift that deletes `id`'s first NavQueue entry after the mode-0
    /// setter its note before this one makes took it, as its callee's last
    /// act: Mission_Enter's waypoint (`0x004D93A0..0x004D93D1`), which reads
    /// the count (`+0x598`) again, since the UnitRepair arm's NULL
    /// (`0x007423CA`) may have emptied the queue.
    NavQueuePop { id: u64 },
    /// The rotation of `id`'s navigation list after the setter its note
    /// before this one makes sent it to `head`, as its callee's last act:
    /// Handle_Navigation_List's RemoveIndex (`0x004DA068..0x004DA0D8`) and
    /// Mission_Area_Guard's list head (`0x004D6B23..0x004D6B8D`)
    /// ([`crate::sim::movement::navcom::NavigationState::rotate_nav_list`]).
    /// It runs on the list the setter left, as RemoveIndex(0) does.
    NavListRotate {
        id: u64,
        head: crate::sim::components::NavTargetRef,
    },
    /// The driver stop (vt+0x500, [`crate::sim::world::Simulation::foot_stop_driver`])
    /// Ares' Deactivated Unit block (TechnoClass_Update1004B320) makes on
    /// `id` after its destination drop, whose answer it does not read.
    StopDriver { id: u64 },
    /// The rest of a failed `Find_Path` (from `0x4D4134`,
    /// [`Simulation::find_path_failure_tail`]): for an actor that
    /// `left_team`, it follows the idle and team tail its Remove_Member
    /// (`0x6EA870`) left, as in gamemd.
    FindPathFailureTail { id: u64, left_team: bool },
    /// A call that ends an object's life, which its callee made as its last
    /// act ([`Teardown`]).
    Teardown(Teardown),
    /// The cloak-field entry arm of the sensor callback (`0x006F4F3A..
    /// 0x006F5085`, [`cloak_field_entry`](super::techno_ai_cloak)) for `id`,
    /// which a sensor walk found in its owner's cloak field; `registry` is
    /// whether the walk read the match's overlay types.
    CloakFieldEntry { id: u64, registry: bool },
    /// Ares 3.0 CellChainReact (`10050DD0`,
    /// [`Simulation::ares_cell_chain_react`]) on `cell`, which
    /// DamageArea_ChainReaction (`10051000`, hook `0x48964F`) makes as its
    /// last act in Apply_area_damage's spread walk, before the cell's
    /// Reduce_Tiberium; its caller read the overlay types.
    ChainReact { cell: (u16, u16) },
    /// Break_Ice's occupant pass (`0x520b16..0x520cf3`,
    /// [`Simulation::sink_ice_occupants`]) over the footprint cell `cell`,
    /// which Break_Ice (`0x520870`) makes on each of its four cells as its
    /// last act.
    SinkIce { cell: (i16, i16) },
    /// Apply_area_damage's four bridge admission blocks around `event`'s
    /// cell (`0x00489B49..0x0048A479`, ApplyDamageToCell `0x00587180`,
    /// DamageOrdinaryWoodBridge `0x0057BAA0`, DestroyBridge_High
    /// `0x0057CCF0`), which the area call makes as its last act once the
    /// outer gate read `strength` (BridgeStrength). A collapse tells the
    /// frame's end, as the area call's answer did.
    BridgeDamage {
        event: crate::sim::bridge_state::BridgeDamageEvent,
        strength: i32,
    },
    /// What DiscoveredBy (`TechnoClass 0x006F4960`, Building `0x0044D5D0`)
    /// left after its bits as its last act ([`DiscoveryFollowUp`], applied
    /// by [`Simulation::apply_discovery_follow_up`]): a due Tag event with
    /// the rest of the discovery, or a Grand_Opening. It runs whoever died,
    /// as at once.
    Discovery(DiscoveryFollowUp),
    /// A raised event offered to the module trigger `handle`, with `holder`
    /// the instance, which its raiser left as its last act (RFC 0001
    /// appendix 4, [`crate::sim::ext_modules::ModuleOffer`]).
    ModuleOffer {
        handle: u64,
        holder: u64,
        offer: crate::sim::ext_modules::ModuleOffer,
    },
    /// `ProjectileIncoming` on `target`, at which `source`'s bullet
    /// `projectile` was admitted (RFC 0001 appendix 4.3).
    ProjectileIncoming {
        projectile: u64,
        target: u64,
        source: u64,
    },
    /// A House's EVA line its callee played as its last act, after the
    /// notes it left before this one: LostPoweredCenter's RobotTanksOffline
    /// (`0x0050E14E..0x0050E16F`).
    HouseEva {
        owner: InternedId,
        event: &'static str,
    },
    /// The end of a Fly object's UpdateFlightMotion step (speed ramp, then
    /// Mark(DOWN), [`Simulation::fly_flight_step_tail`]) after the idle
    /// entry its landing left before this note (Begin_Landing
    /// `0x004CFA70`, from `0x004CE43C`). `registry`: whether the step read
    /// the overlay types.
    FlyStepTail { id: u64, registry: bool },
    /// `BuildingClass::Sell_Back @ 0x00447110` (vt+0x1A0,
    /// [`crate::sim::production::sell_back`]) of the building `id` with
    /// `order`, which its callee made as its last act once it answered it
    /// ([`crate::sim::production::leave_sell_back`]): the player's undeploy,
    /// or the computer's low-credit sale, after which UpdateRepairAndPower
    /// falls into its repair step (`0x0045080D` -> `0x00450813`,
    /// `then_repair`). `registry`: whether the caller read the overlay
    /// types.
    SellBack {
        id: u64,
        order: crate::sim::production::SellOrder,
        registry: bool,
        then_repair: bool,
    },
    /// The end of `FactoryClass::AbandonProduction @ 0x004C9FF0`
    /// (`0x004CA0E3..0x004CA109`) for `holder`'s factory, which
    /// [`crate::sim::production::settle_abandoned`] makes as its last act:
    /// inside a ScenarioInit bracket, the held `entity`'s scalar destructor
    /// (`vt+0x20(1)`, [`Simulation::discard_constructed_limbo`]) and the
    /// factory's held=NULL (`0x004CA0FF`).
    AbandonTail {
        holder: crate::sim::production::FactoryHolder,
        entity: Option<u64>,
        owner: InternedId,
        /// Exact native refund credited by `settle_abandoned` (None when no
        /// object type was resolvable and no credit happened).
        refund: Option<i32>,
        /// Balance still owed when the product was abandoned.
        balance: i32,
        /// TechnoType type-ref low ID, -1 when the rules cannot resolve it.
        product_type: i32,
    },
    /// `HouseClass::Begin_Production @ 0x004FA350` with force
    /// ([`crate::sim::production::enqueue_selected`]) of the type
    /// `FactoryClass::StartNext @ 0x004CA5A0` popped from `owner`'s queue,
    /// its last act (`0x004CA60A`), whose answer it does not read.
    BeginProduction {
        owner: InternedId,
        selection: crate::sim::production::ProductionSelection,
    },
    /// Ares SetFirestormState (`10022590`,
    /// [`Simulation::ares_set_firestorm_state`]) of `house` to `active`,
    /// the last act of trigger actions 92/93 (TActionExt::Execute
    /// `100396C0`) and, with `house`'s tech-tree recheck (House+0x1FC)
    /// behind it when `recheck`, of SW_Firewall's Activate (`0x100715C0`)
    /// and Deactivate (`0x100715F0`). `registry`: whether the caller passed
    /// the overlay types.
    FirestormState {
        house: InternedId,
        active: bool,
        registry: bool,
        recheck: bool,
    },
    /// Ares ImmolateVictim (destroy true: [`ares_immolation`], the burn's
    /// [`Simulation::commit_direct_damage_receiver`], then
    /// [`ares_immolation_anim`]) of `victim` by `owner`'s wall,
    /// the last act of FootClass_Update's firestorm arm (`10014BA0`, hook
    /// `0x4DA53E`).
    ImmolateVictim {
        owner: InternedId,
        victim: u64,
        registry: bool,
    },
    /// The FootClass passes of Ares trigger action 147
    /// ([`crate::sim::trigger_runtime::KillDriverPasses`]) for the live
    /// trigger `live`, giving each driver-killed Foot to `owner`
    /// ([`Simulation::ares_replace_driver`]): the action's last act, which it
    /// answered at once.
    KillDrivers {
        live: usize,
        owner: InternedId,
        registry: bool,
    },
    /// `TechnoExt::KillDriver 100456D0` ([`Simulation::ares_replace_driver`])
    /// of `target` for `invoker`, to `owner`, which applyKillDriver
    /// (`10052B40`) makes as its last act, followed by the rest of the warhead
    /// aftermath (`1004AB50`, `tail`).
    KillDriver {
        target: u64,
        invoker: u64,
        owner: InternedId,
        remove_veterancy: bool,
        registry: bool,
        tail: crate::sim::vehicle_theft::AftermathTail,
    },
    /// A bare `DetonateAtCoord` of `detonation`
    /// ([`Simulation::commit_projectile_detonations`]) that its callee
    /// made as its last act: `TechnoClass::Fire_Death_Weapon @ 0x0070D690`
    /// at a crash's impact, Ares AnimClass_Update_DamageDelay's `Weapon=`
    /// arm (`1000B116..1000B169`) and SW_EMPulse's `EMPulse.TargetSelf`
    /// arm (`0x100712B4..0x1007134A`). A collapsed bridge tells the frame's
    /// end. `registry`: whether the caller passed the overlay types.
    LogicDetonation {
        detonation: crate::sim::projectile::ProjectileDetonation,
        registry: bool,
    },
    /// The planes `owner`'s Super of type `sw_type` sends at `target` as its
    /// launch's last act ([`crate::sim::superweapon::paradrop::Flight`]):
    /// SendParadropPlanes (`0x0065E660`), SendSpyPlanes (`0x0065EAB0`) or
    /// Ares SendPDPlane (`100741A0`), each plane through
    /// [`crate::sim::superweapon::paradrop::send_planes`].
    SendPlanes {
        owner: InternedId,
        sw_type: InternedId,
        target: (u16, u16),
        flight: crate::sim::superweapon::paradrop::Flight,
    },
    /// `FootClass::KillPassengers @ 0x00707CB0` (`by_self`) or Ares
    /// `TechnoExt::KillCargo @ 100455E0` of `transport`'s cargo by
    /// `attacker` ([`Simulation::kill_cargo_passengers`]), its caller's last
    /// act. `facing`: the caller's reveal direction, which its lifecycle
    /// context carried.
    KillPassengers {
        transport: u64,
        attacker: Option<u64>,
        by_self: bool,
        facing: Option<u8>,
    },
    /// Ares `BuildingClass_Destroy_RubbleYell @ 10017160` (hook
    /// `0x00441F12`) of the dying `building`: its `Rubble.Destroyed*` switch
    /// ([`Simulation::ares_switch_rubble`]), the caller's last act once it
    /// found one. `registry`: whether the caller passed the overlay types.
    RubbleSwitch { building: u64, registry: bool },
    /// `DispatchPointerExpiredCleanup @ 0x007258D0` with control 0 for the
    /// surviving `id` ([`Simulation::broadcast_pointer_expired`]): the last
    /// act of `Detach_All(false)` and of `FootClass::Crash` (`0x004DED4F`).
    /// `facing`: the caller's reveal direction, which its lifecycle context
    /// carried.
    DetachAllExpired { id: u64, facing: Option<u8> },
    /// `HouseClass::UpdateOwnedSupers @ 0x0050AF10` for `owner`
    /// ([`crate::sim::superweapon::begin_owned_supers_walk`]), its caller's
    /// last act: `BuildingClass::PowerDown @ 0x00451690` once a removed upgrade
    /// provided a Super, and the Building destructor's provider recheck
    /// (`0x0043BE47..0x0043BEF0`).
    OwnedSupers { owner: InternedId },
    /// `UnitClass::Deploy` (`0x007393C0`, [`Simulation::deploy_mcv`]) of the
    /// MCV `id` whose deploy is pending, the last act of the MCV receiver in
    /// `UnitClass::Per_Cell_Process` (`0x00739EEC..0x00739EF8`). `registry`:
    /// whether the caller passed the overlay types.
    McvDeploy { id: u64, registry: bool },
    /// A Building's Mission_Attack FireAt (`0x0044B6D0`) of `weapon` at
    /// `target` ([`Simulation::commit_fire_visit`]), its callee's last act.
    /// With no `target`, a shot of the upgrade loop (`0x0044B2BC..0x0044B2F7`),
    /// which reloads the TarCom for each FireAt (`0x0044B2DD`, `0x0044B6C7`):
    /// the note reads it when it applies and fires nothing without one.
    /// `registry`: whether the caller passed the overlay types.
    BuildingFireAt {
        id: u64,
        weapon: i32,
        target: Option<crate::sim::combat::TargetKind>,
        registry: bool,
    },
    /// Kratos `RevengeEffect::OnReceiveDamageEnd` (`RevengeEffect.cpp:162`):
    /// the revenger `shooter` fires its own weapon slot `weapon_index` at the
    /// revenge target through the direct FireAt visit.
    KratosRevengeFire {
        shooter: u64,
        target: u64,
        weapon_index: i32,
        custom_weapon: Option<String>,
    },
}

/// A call that ends an object's life, which a callee leaves for its world
/// caller ([`CallFollowUp::Teardown`]) as its last act.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Teardown {
    /// `ObjectClass::UnInit` (`0x005F65F0`, vtable `+0xF8`,
    /// [`Simulation::uninit_with_context`]) on `id`. `effects` is whether the
    /// call passed the frame's effects (a particle's or a smudge's retirement
    /// passes none).
    UnInit { id: u64, effects: bool },
    /// `RecordKill` (vtable `+0xE0`, or `+0xE4` for a House `source`,
    /// [`Simulation::record_the_kill`]) of `id`, then its UnInit with the
    /// frame's effects: Phobos AutoDeath's Vanish and limbo arms and
    /// PassengerDeletion's deleted passenger. Their callers make both
    /// whoever lives: the limbo arm's own parasite exit may already have
    /// UnInit the object (`ParasiteClass::ExitUnit @ 0x0062A4A0`'s suppressed
    /// arm), and the kill is still recorded.
    RecordKillAndUnInit {
        id: u64,
        source: crate::sim::combat::KillSource,
    },
    /// Phobos AutoDeath's Vanish arm's `Stun` of `id` (Foot `0x004D5660`,
    /// Techno vt+0x3A0, [`Simulation::stun`]) after its passengers' kills.
    /// Phobos makes the arm's Stun, Limbo, RegisterKill and UnInit whoever
    /// lives, though a passenger's death (its Tag, or a module's FatalDamage
    /// event) can kill the object first.
    Stun { id: u64 },
    /// The same arm's `Limbo` of `id` after its Stun
    /// ([`Simulation::techno_limbo_with_context`]).
    Limbo { id: u64 },
    /// The scalar destructor of a never-Fired Bullet (`Release 0x0046AFF0`
    /// to `0x0046B5C0`, [`Simulation::finalize_and_remove_common`]).
    DestroyBullet { id: u64 },
    /// The retirement of a done and empty particle system at the end of its
    /// AI (`0x0062FDC7..0x0062FDE7`:
    /// [`begin_particle_system_retirement`], the expiry it asks
    /// for, then [`finish_particle_system_retirement`]).
    RetireParticleSystem { id: u64 },
    /// The deletion of a Building's natural particle system at UpdateCloak's
    /// fade-out end (`0x00454E7F..0x00454E9E`, vtable `+0x20`,
    /// [`Simulation::delete_particle_system_now`]).
    DeleteParticleSystem { id: u64 },
    /// A retreating Fly object's exit off the playfield (`0x004CD580..
    /// 0x004CD5E8`, [`Simulation::fly_retreat_teardown`]): its passengers'
    /// and its own teardown.
    FlyRetreat { id: u64 },
    /// The UnInit of a Bullet or Wave its constructor or flight retires
    /// ([`Simulation::retire_non_entity_object`]): an Inviso bullet an Ares
    /// firestorm burns (`0x468A3F`), a Wave's short-distance abort or
    /// terminal first update.
    Retire { id: u64 },
}

impl Teardown {
    /// What the dead rule weighs ([`CallFollowUp::acted_on`]): an UnInit or a
    /// Fly object's retreat acts on its object; the destruction of a Bullet
    /// or a particle system, a recorded kill with its UnInit, and the Vanish
    /// arm's Stun and Limbo before it keep their books whoever lives.
    fn acted_on(self) -> Option<(u64, Option<u64>)> {
        match self {
            Self::UnInit { id, .. } | Self::FlyRetreat { id } => Some((id, None)),
            Self::RecordKillAndUnInit { .. }
            | Self::Stun { .. }
            | Self::Limbo { .. }
            | Self::DestroyBullet { .. }
            | Self::RetireParticleSystem { .. }
            | Self::DeleteParticleSystem { .. }
            | Self::Retire { .. } => None,
        }
    }
}

/// One damage call a callee leaves for its world caller
/// ([`CallFollowUp::Damage`]), committed through the same transaction as a
/// call made with the world: its deaths, explosions, sounds and the
/// navigation requests the frame's end takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DamageNote {
    /// One object's `ReceiveDamage`
    /// ([`Simulation::commit_direct_damage_receiver`]).
    Object(EntityDamageEvent),
    /// `Apply_area_damage @ 0x00489280` of the warhead `origin.2` names
    /// ([`crate::sim::combat::world_receiver::apply_area_damage`]).
    Area {
        impact: crate::sim::projectile::ProjectileCoord,
        damage: i32,
        affects_tiberium: bool,
        origin: (u64, Option<InternedId>, InternedId),
    },
    /// One receiver of a non-combat area hit, checked live as the area's
    /// record walk checks it ([`Simulation::commit_noncombat_aoe_receivers`]):
    /// a dropped object's crush (`JumpjetLocomotionClass::State5_Crash`,
    /// `0x0054CDB5`).
    Receiver(crate::sim::combat::combat_aoe::AreaDamageReceiver),
}

/// What a stop's self-destruct writes on the owner's locomotor after the
/// damage ([`CallFollowUp::SelfDestruct`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelfDestructTail {
    /// Fly loses its destination (`0x004CD273`).
    FlyDestination,
    /// Jumpjet loses its destination (`0x0054B6BC`).
    JumpjetDestination,
    /// Tunnel's Destination is nulled (`0x00728C00`).
    TunnelDestination,
}

impl SelfDestructTail {
    fn apply(self, locomotor: &mut LocomotorState) {
        match self {
            Self::FlyDestination => {
                if let Some(fly) = locomotor.fly_runtime_mut() {
                    fly.clear_destination();
                }
            }
            Self::JumpjetDestination => {
                if let Some(jumpjet) = locomotor.jumpjet_runtime_mut() {
                    jumpjet.clear_failed_stop_destination();
                }
            }
            Self::TunnelDestination => {
                if let Some(tunnel) = locomotor.tunnel_runtime_mut() {
                    tunnel.set_destination(crate::sim::movement::tunnel_movement::NULL_COORD);
                }
            }
        }
    }
}

/// What calls left for their world callers ([`CallFollowUp`]), in the
/// order they were left. Never saved, compared or hashed: the first caller
/// holding the world applies them when the call into a chain that leaves
/// them returns, before it goes on.
#[derive(Debug, Clone, Default)]
pub struct CallFollowUps {
    notes: Vec<CallFollowUp>,
    /// The emptied buffer of the last drain, for the next to fill.
    applying: VecDeque<(CallFollowUp, LeftAlive)>,
}

/// Whether a note's object and target lived when the note reached the
/// applier ([`CallFollowUp::acted_on`]). A note first in its batch needs no
/// mark: nothing runs before it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct LeftAlive {
    object: bool,
    target: bool,
}

impl LeftAlive {
    fn of(note: &CallFollowUp, entities: &EntityStore) -> Self {
        let Some((object, target)) = note.acted_on() else {
            return Self::default();
        };
        Self {
            object: lives(entities, object),
            target: target.is_some_and(|target| lives(entities, target)),
        }
    }

    /// The dead rule: whether `note`'s object or target, alive when it was
    /// left, died before its turn.
    fn died(self, note: &CallFollowUp, entities: &EntityStore) -> bool {
        if self == Self::default() {
            return false;
        }
        let Some((object, target)) = note.acted_on() else {
            return false;
        };
        (self.object && !lives(entities, object))
            || (self.target && target.is_some_and(|target| !lives(entities, target)))
    }
}

/// IsAlive as the per-object AI reads it ([`EntityStore::is_ai_alive`]).
fn lives(entities: &EntityStore, id: u64) -> bool {
    entities.is_ai_alive(id)
}

impl CallFollowUp {
    /// What the dead rule weighs: the object a note acts for or on, and the
    /// object it targets. `None` for a note that keeps books whoever lives
    /// (damage, light, a Tag, a refund, tech, a raid's end, a team's
    /// removals and factory books), for a gunner hand-off, which Phobos makes
    /// whoever lives, and for a bullet already fired or detonating; a Limbo,
    /// owner change or team join acts on its object, and a [`Teardown`] as
    /// its own rule says.
    fn acted_on(&self) -> Option<(u64, Option<u64>)> {
        match *self {
            Self::SelfDestruct { id, .. }
            | Self::QueueMission { id, .. }
            | Self::FootNullTail { id }
            | Self::PowerOffTail { id }
            | Self::PendingDeploy { id }
            | Self::PickupCrate { id, .. }
            | Self::SelectTail { id }
            | Self::Scatter { id, .. }
            | Self::Idle { id }
            | Self::MissionState { id, .. }
            | Self::NullDestination { id }
            | Self::Stun { id }
            | Self::ResetSlaves { master: id }
            | Self::Deactivate { id }
            | Self::Reactivate { id }
            | Self::ReactivateTail { id, .. }
            | Self::HospitalExit { building: id, .. }
            | Self::AssignMission { id, .. }
            | Self::MissionTimer { id, .. }
            | Self::Commence { id }
            | Self::TeslaCharge { id }
            | Self::WaypointStop { id }
            | Self::ParasiteExit { owner: id }
            | Self::BunkerRelease { building: id }
            | Self::GuardOrders { id }
            | Self::OpenToppedLogic { id }
            | Self::BuildingStuff { id, .. }
            | Self::ReleaseLift { id }
            | Self::TypeBodyRot { id }
            | Self::NavQueuePop { id }
            | Self::NavListRotate { id, .. }
            | Self::StopDriver { id }
            | Self::FindPathFailureTail { id, .. }
            | Self::Limbo { id }
            | Self::ChangeOwner { id, .. }
            | Self::TeamAdd { id, .. }
            | Self::TeamJoin { id, .. }
            | Self::CloakFieldEntry { id, .. }
            | Self::SellBack { id, .. }
            | Self::ImmolateVictim { victim: id, .. }
            | Self::KillDriver { target: id, .. } => Some((id, None)),
            Self::Teardown(note) => note.acted_on(),
            Self::BuildingHitTail { id, source } => Some((id, Some(source))),
            Self::KratosRevengeFire {
                shooter, target, ..
            } => Some((shooter, Some(target))),
            Self::AircraftDestination { id, target } | Self::Destination { id, target, .. } => {
                Some((id, target.and_then(NavTargetRef::object_id)))
            }
            Self::UnitDestination { id, target, .. } => Some((id, target.object_id())),
            Self::ArchiveTarget { id, target } | Self::Target { id, target, .. } => Some((
                id,
                target.and_then(crate::sim::combat::TargetKind::object_id),
            )),
            Self::Damage(_)
            | Self::Light(_)
            | Self::Tag(_)
            | Self::GunnerHandOff { .. }
            | Self::HijackerRefund { .. }
            | Self::TechRecheck { .. }
            | Self::RaidOver { .. }
            | Self::TeamRemove { .. }
            | Self::AresEmpRecovery { .. }
            | Self::FateTail { .. }
            | Self::BaseDefenseScan { .. }
            | Self::CurtainWalk { .. }
            | Self::ChronoWalk(_)
            | Self::FailedWalkTail { .. }
            | Self::ApproachDeployTail { .. }
            | Self::DestroyTeam { .. }
            | Self::FactoryQueues { .. }
            | Self::FactoryQueueSingle { .. }
            | Self::UpdateFactoryQueueTail { .. }
            | Self::DeleteEmptyFactory { .. }
            | Self::FinishHouseAbandon { .. }
            | Self::ExitBibNeighbours { .. }
            | Self::SettleAbandoned { .. }
            | Self::DeleteFactory { .. }
            | Self::AdmitBullet { .. }
            | Self::ChainReact { .. }
            | Self::SinkIce { .. }
            | Self::BridgeDamage { .. }
            | Self::Discovery(_)
            | Self::ModuleOffer { .. }
            | Self::ProjectileIncoming { .. }
            | Self::HouseEva { .. }
            | Self::FlyStepTail { .. }
            | Self::AbandonTail { .. }
            | Self::BeginProduction { .. }
            | Self::FirestormState { .. }
            | Self::KillDrivers { .. }
            | Self::LogicDetonation { .. }
            | Self::SendPlanes { .. }
            | Self::KillPassengers { .. }
            | Self::SpawnOwnedAnim { .. }
            | Self::RubbleSwitch { .. }
            | Self::DetachAllExpired { .. }
            | Self::OwnedSupers { .. }
            | Self::McvDeploy { .. }
            | Self::BuildingFireAt { .. } => None,
        }
    }
}

impl CallFollowUps {
    /// Leave a [`CallFollowUp::TeamAdd`] note: `id` joins `team` when the
    /// notes apply.
    pub fn team_add(&mut self, team: u64, id: u64) {
        self.push(CallFollowUp::TeamAdd { team, id });
    }

    /// Leave a [`CallFollowUp::TeamJoin`] note: `id` joins `team` for the
    /// TaskForce entry `slot` when the notes apply.
    pub fn team_join(&mut self, team: u64, id: u64, constrained: bool, slot: usize) {
        self.push(CallFollowUp::TeamJoin {
            team,
            id,
            constrained,
            slot,
        });
    }

    /// Leave a [`CallFollowUp::DestroyTeam`] note: `team` is deleted when the
    /// notes apply.
    pub fn destroy_team(&mut self, team: u64) {
        self.push(CallFollowUp::DestroyTeam { team });
    }

    /// Leave `follow_up` for the world.
    pub(crate) fn push(&mut self, follow_up: CallFollowUp) {
        self.notes.push(follow_up);
    }

    /// Leave a damage call for the world caller ([`CallFollowUp::Damage`]).
    pub(crate) fn damage(&mut self, note: DamageNote) {
        self.push(CallFollowUp::Damage(note));
    }

    /// Leave a Tag raise for the world caller ([`CallFollowUp::Tag`]).
    pub(crate) fn tag(&mut self, note: crate::sim::trigger_runtime::TagNote) {
        self.push(CallFollowUp::Tag(note));
    }

    /// Leave `id`'s Scatter for the world caller ([`CallFollowUp::Scatter`]).
    pub(crate) fn scatter(
        &mut self,
        id: u64,
        source: Option<crate::sim::components::DriveCoord>,
        flags: crate::sim::movement::ScatterFlags,
    ) {
        self.push(CallFollowUp::Scatter { id, source, flags });
    }

    /// Leave `id`'s idle entry for the world caller ([`CallFollowUp::Idle`]).
    pub(crate) fn idle(&mut self, id: u64) {
        self.push(CallFollowUp::Idle { id });
    }

    /// Leave `id`'s null destination for the world caller
    /// ([`CallFollowUp::NullDestination`]).
    pub(crate) fn null_destination(&mut self, id: u64) {
        self.push(CallFollowUp::NullDestination { id });
    }

    /// Leave `id`'s represented Target setter for the world caller
    /// ([`CallFollowUp::Target`]).
    pub(crate) fn target(
        &mut self,
        id: u64,
        target: Option<crate::sim::combat::TargetKind>,
        discard_effects: bool,
    ) {
        self.push(CallFollowUp::Target {
            id,
            target,
            discard_effects,
        });
    }

    /// Leave `id`'s represented destination setter, with `keep_queue` the
    /// mode-0 one that keeps NavQueue, for the world caller
    /// ([`CallFollowUp::Destination`]).
    pub(crate) fn destination(&mut self, id: u64, target: Option<NavTargetRef>, keep_queue: bool) {
        self.push(CallFollowUp::Destination {
            id,
            target,
            keep_queue,
        });
    }

    /// Leave `bullet`'s Fire with `weapon` for the world caller
    /// ([`CallFollowUp::AdmitBullet`]).
    pub(crate) fn admit_bullet(
        &mut self,
        interner: &mut crate::sim::intern::StringInterner,
        weapon: &crate::rules::weapon_type::WeaponType,
        bullet_id: u64,
        bullet: crate::sim::combat::FiredBullet,
    ) {
        let weapon = interner.intern(&weapon.id);
        self.push(CallFollowUp::AdmitBullet {
            weapon,
            bullet_id,
            bullet,
        });
    }

    /// How many wait: compared around a call, whether it left any.
    #[inline]
    pub fn len(&self) -> usize {
        self.notes.len()
    }

    /// Whether any waits.
    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    /// Start a drain: what waits, in the order it was left, each note with
    /// whether its object and target live now.
    fn begin_applying(&mut self, entities: &EntityStore) -> VecDeque<(CallFollowUp, LeftAlive)> {
        let mut pending = std::mem::take(&mut self.applying);
        debug_assert!(pending.is_empty());
        for (index, note) in self.notes.drain(..).enumerate() {
            let alive = if index == 0 {
                LeftAlive::default()
            } else {
                LeftAlive::of(&note, entities)
            };
            pending.push_back((note, alive));
        }
        pending
    }

    /// Put what applying one note left at the front of `pending`, in the
    /// order it was left, keeping this queue's allocation.
    fn move_to_front_of(
        &mut self,
        entities: &EntityStore,
        pending: &mut VecDeque<(CallFollowUp, LeftAlive)>,
    ) {
        for (index, nested) in self.notes.drain(..).enumerate().rev() {
            let alive = if index == 0 {
                LeftAlive::default()
            } else {
                LeftAlive::of(&nested, entities)
            };
            pending.push_front((nested, alive));
        }
    }

    /// Keep a drain's emptied buffer, so the next reuses its allocation
    /// instead of allocating per drain.
    fn finish_applying(&mut self, pending: VecDeque<(CallFollowUp, LeftAlive)>) {
        debug_assert!(pending.is_empty());
        if pending.capacity() > self.applying.capacity() {
            self.applying = pending;
        }
    }
}

impl Simulation {
    /// Apply what calls left for the world ([`CallFollowUp`]), in
    /// order: the first function holding the world calls this right after
    /// each call into a chain that leaves them. What applying one leaves
    /// applies right after it and before the next, as gamemd nests it in
    /// that one's call. A note whose unit or target an earlier note killed
    /// is skipped (the dead rule).
    #[inline]
    pub fn apply_call_follow_ups(&mut self, rules: &RuleSet, frame_effects: &mut FrameEffects<'_>) {
        if !self.substrate.call_follow_ups.is_empty() {
            self.apply_left_call_follow_ups(rules, frame_effects);
        }
        // A follow-up may run `repair_step` (low-credit sale tail); drain any
        // exact repair-byte transitions it recorded before returning.
        self.drain_repair_toggles(rules, frame_effects);
    }

    /// [`Self::apply_call_follow_ups`] without the frame's effects, for a
    /// test that calls a function which leaves notes, as its world caller
    /// would right after the call.
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_call_follow_ups_for_test(&mut self, rules: &RuleSet) {
        self.apply_call_follow_ups(rules, &mut FrameEffects::default());
    }

    #[cold]
    fn apply_left_call_follow_ups(
        &mut self,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let mut pending = self
            .substrate
            .call_follow_ups
            .begin_applying(&self.substrate.entities);
        while let Some((follow_up, left_alive)) = pending.pop_front() {
            // The dead rule: an object killed by a note before this one in
            // the drain is dead at once. Its own later notes are skipped, and
            // nothing acts on it or targets it.
            if left_alive.died(&follow_up, &self.substrate.entities) {
                continue;
            }
            match follow_up {
                CallFollowUp::SelfDestruct { id, then } => {
                    // An aircraft's death stops its flight while it can still
                    // be moving at cell zero. Damage at zero health would
                    // enter death again. Still clear the flight destination.
                    if then != SelfDestructTail::FlyDestination
                        || self
                            .substrate
                            .entities
                            .health(id)
                            .is_some_and(|h| h.current() != 0)
                    {
                        receive_own_health_c4(
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &mut self.interner,
                            id,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                    // The owner as the damage left it.
                    if let Some(locomotor) = self
                        .substrate
                        .entities
                        .get_mut(id)
                        .and_then(|entity| entity.locomotor.as_mut())
                    {
                        then.apply(locomotor);
                    }
                }
                CallFollowUp::AircraftDestination { id, target } => {
                    if self.substrate.entities.contains(id) {
                        self.assign_aircraft_destination(id, target, rules, frame_effects);
                    }
                }
                CallFollowUp::QueueMission {
                    id,
                    mission,
                    commence,
                } => {
                    if commence {
                        let now = self.session.binary_frame();
                        let _ = self.mission_queue_exact(
                            id,
                            crate::sim::mission::MissionId::from_known(mission),
                            1,
                            now,
                            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
                        );
                    } else {
                        crate::sim::mission::authority::queue_mission(
                            &mut self.substrate.entities,
                            id,
                            mission,
                        );
                    }
                }
                CallFollowUp::FootNullTail { id } => {
                    let timing = DestinationTiming::from_rules(self.session.binary_frame(), rules);
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        let note = entity.note_names();
                        entity.navigation.store_nav_com(None, note);
                        crate::sim::movement::movement_commands::accept_destination_timing(
                            timing, entity,
                        );
                    }
                }
                CallFollowUp::PowerOffTail { id } => {
                    if let Some(locomotor) = self
                        .substrate
                        .entities
                        .get_mut(id)
                        .and_then(|entity| entity.locomotor.as_mut())
                    {
                        if let Some(fly) = locomotor.fly_runtime_mut() {
                            fly.clear_fall();
                        }
                        locomotor.power_off();
                    }
                }
                CallFollowUp::PendingDeploy { id } => {
                    if self.substrate.entities.contains(id)
                        && !crate::sim::ext_modules::deploy_allowed_ask(&self.trigger_runtime, id)
                            .is_some_and(|ask| self.decide(rules, ask).refuses())
                        && let Err(cause) = self.infantry_do_action(
                            id,
                            crate::sim::movement::infantry_action::DO_DEPLOY,
                            false,
                            rules,
                        )
                    {
                        log::debug!("infantry {id} pending deploy: {cause}");
                    }
                }
                CallFollowUp::PickupCrate { id, cell } => {
                    let _ = crate::sim::crates::pickup_crate(
                        self,
                        rules,
                        rules.overlay_registry(),
                        cell,
                        id,
                        frame_effects,
                    );
                }
                CallFollowUp::Damage(note) => self.commit_damage_note(note, rules, frame_effects),
                CallFollowUp::Light(request) => {
                    let chance_passes = match request {
                        crate::sim::combat::CombatLightRequest::Impact { warhead_ref, .. } => {
                            let warhead = self.interner.warhead_type(warhead_ref, rules);
                            crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
                                rules.phobos(),
                                warhead,
                                &mut self.main_rng,
                            )
                        }
                        _ => true,
                    };
                    if chance_passes {
                        self.combat_light_requests.emit(request);
                    }
                }
                CallFollowUp::Tag(note) => self.raise_tag_note(note, rules, frame_effects),
                CallFollowUp::SelectTail { id } => {
                    techno_select_voice(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &mut self.main_rng,
                        &mut self.sound_events,
                        &self.houses,
                        id,
                        rules,
                        frame_effects,
                    );
                    let planning_mode = frame_effects.local_planning_active();
                    if let Some(partners) = self.planning.begin_select_expansion(id, planning_mode)
                    {
                        for member in partners {
                            let selected = self.substrate.entities.is_selected(member);
                            if !selected {
                                super::techno_select(
                                    &mut self.substrate.entities,
                                    &self.substrate.spawn_managers,
                                    &mut self.substrate.call_follow_ups,
                                    &self.interner,
                                    &self.session,
                                    &self.fog,
                                    &self.house_alliances,
                                    &mut self.lifecycle_outputs,
                                    &self.houses,
                                    member,
                                    super::UninitContext::new(rules).with_effects(frame_effects),
                                );
                                // Its Tag event and the rest of its Select, inside the guard.
                                self.apply_call_follow_ups(rules, frame_effects);
                            }
                        }
                        self.planning.end_select_expansion();
                    }
                }
                CallFollowUp::BuildingHitTail { id, source } => {
                    building_hit_retaliation(
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &self.substrate.spawn_managers,
                        &self.bombs,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &self.active_wave_links,
                        &self.houses,
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        &self.power_states,
                        id,
                        source,
                        rules,
                    );
                }
                CallFollowUp::HijackerRefund { vehicle, grinder } => {
                    crate::sim::reverse_engineering::refund_ground_hijacker(
                        &self.substrate.entities,
                        &self.session,
                        &mut self.houses,
                        vehicle,
                        grinder,
                        rules,
                    );
                }
                CallFollowUp::Scatter { id, source, flags } => {
                    match self.scatter(
                        id,
                        source,
                        flags,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    ) {
                        Ok(true) => self.navigation_requests.bridge_changed(),
                        Ok(false) => {}
                        Err(cause) => log::warn!("{id} did not scatter: {cause}"),
                    }
                }
                CallFollowUp::ExitBibNeighbours { producer, cell } => {
                    for delta in crate::util::direction::DIRECTION_DELTAS {
                        if super::techno_ai::scatter_exit_bib_neighbour(
                            &self.substrate.occupancy,
                            &self.substrate.entities,
                            &mut self.substrate.call_follow_ups,
                            &self.interner,
                            &self.houses,
                            producer,
                            cell,
                            delta,
                            rules,
                        ) {
                            self.apply_call_follow_ups(rules, frame_effects);
                        }
                    }
                }
                CallFollowUp::Idle { id } => {
                    super::enter_idle_mode(
                        self,
                        id,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    );
                }
                CallFollowUp::MissionState { id, state } => {
                    if let Some(mission) = self.substrate.entities.mission_mut(id) {
                        mission.set_handler_state(state);
                    }
                }
                CallFollowUp::NullDestination { id } => self.assign_null_destination(id, rules),
                CallFollowUp::Stun { id } => {
                    self.stun(
                        id,
                        super::UninitContext::new(rules).with_effects(frame_effects),
                    );
                }
                CallFollowUp::ResetSlaves { master } => {
                    reset_live_slaves(&mut self.substrate, master);
                }
                CallFollowUp::Limbo { id } => {
                    let _ = self.techno_limbo_with_context(
                        id,
                        super::UninitContext::new(rules).with_effects(frame_effects),
                    );
                }
                CallFollowUp::Deactivate { id } => self.techno_deactivate(id, rules, frame_effects),
                CallFollowUp::Reactivate { id } => self.techno_reactivate(id, rules),
                CallFollowUp::ReactivateTail {
                    id,
                    was_offline,
                    placement_depth,
                } => self.techno_reactivate_tail(id, was_offline, placement_depth, rules),
                CallFollowUp::AresEmpRecovery {
                    id,
                    focus,
                    sparkle,
                    ai_mission,
                } => self.finish_ares_emp_recovery(id, focus, sparkle, ai_mission, rules),
                CallFollowUp::FateTail { controller, unit } => {
                    self.decide_unit_fate_tail(controller, unit, rules);
                }
                CallFollowUp::BaseDefenseScan {
                    victim,
                    attacker,
                    budget,
                } => self.respond_to_base_attack_scan(rules, victim, attacker, budget),
                CallFollowUp::CurtainWalk {
                    center,
                    spread,
                    after,
                } => self.curtain_walk_at_waypoint(rules, center, spread, after),
                CallFollowUp::ChronoWalk(walk) => self.chrono_walk_resume(walk, rules),
                CallFollowUp::FailedWalkTail { id, stage } => {
                    if let Err(cause) = self.finish_failed_walk_tail(id, stage, rules) {
                        log::warn!("{id} failed Walk tail from {stage:?}: {cause}");
                    }
                }
                CallFollowUp::ApproachDeployTail { id } => {
                    crate::sim::movement::approach_deploy_tail(
                        &mut self.substrate.entities,
                        &mut self.scenario_rng,
                        id,
                    );
                }
                CallFollowUp::TechRecheck { house } => {
                    if let Some(house) = self.houses.get_mut(&house) {
                        house.request_tech_recheck();
                    }
                }
                CallFollowUp::ChangeOwner { id, owner } => {
                    self.change_owner_with_rules(
                        id,
                        owner,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    );
                }
                CallFollowUp::RaidOver { building } => {
                    crate::sim::ares_garrison::end_raid(&mut self.substrate.entities, building);
                }
                CallFollowUp::HospitalExit { building, promote } => {
                    let registry = Some(rules.overlay_registry());
                    let _ = crate::sim::passenger::depart_cargo_head(
                        self,
                        rules,
                        building,
                        crate::sim::passenger::DepartureRoute::Hospital,
                        |sim, patient, effects| {
                            if promote && let Some(entity) = sim.substrate.entities.get_mut(patient)
                            {
                                entity.veterancy.set_elite();
                            }
                            let _ = crate::sim::production::exit_produced_object(
                                sim,
                                rules,
                                building,
                                patient,
                                (0, 0),
                                registry,
                                effects,
                            );
                            Ok(())
                        },
                        frame_effects,
                    );
                }
                CallFollowUp::TeamRemove { team, id } => {
                    let placement_scope_depth = self.object_placement_scope_depth();
                    crate::sim::teams::team_remove_member(
                        placement_scope_depth,
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.session,
                        &mut *self.team_script_vm,
                        &self.houses,
                        &mut self.trigger_runtime,
                        team,
                        id,
                        false,
                    );
                }
                CallFollowUp::TeamAdd { team, id } => {
                    let _ = self.team_add_member(team, id, false, rules);
                }
                CallFollowUp::DestroyTeam { team } => {
                    self.destroy_team(team, rules);
                }
                CallFollowUp::TeamJoin {
                    team,
                    id,
                    constrained,
                    slot,
                } => {
                    let _ = self.team_join_member(team, id, constrained, slot, rules);
                }
                CallFollowUp::AssignMission { id, mission } => {
                    let now = self.session.binary_frame();
                    let _ = self.substrate.mission_assign_exact(
                        id,
                        crate::sim::mission::MissionId::from_known(mission),
                        now,
                    );
                }
                CallFollowUp::MissionTimer { id, start, delay } => {
                    if let Some(mission) = self.substrate.entities.mission_mut(id) {
                        mission.write_dispatch_epilogue(start, delay);
                    }
                }
                CallFollowUp::Commence { id } => {
                    let now = self.session.binary_frame();
                    let _ = self.substrate.mission_commence_exact(id, now);
                }
                CallFollowUp::ArchiveTarget { id, target } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.set_archive_target(target);
                    }
                }
                CallFollowUp::TeslaCharge { id } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.seldom.tesla_charger.engage();
                    }
                }
                CallFollowUp::FactoryQueues { owner, category } => {
                    crate::sim::production::queue_factory_update(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.type_tech_levels,
                        &mut self.production,
                        &self.session,
                        &self.debug_tools,
                        &mut self.houses,
                        &self.power_states,
                        &self.trigger_runtime,
                        &self.ext_modules,
                        rules,
                        owner,
                        category,
                    );
                }
                CallFollowUp::FactoryQueueSingle { owner, category } => {
                    crate::sim::production::update_single_factory_queue(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &self.type_tech_levels,
                        &mut self.production,
                        &self.session,
                        &self.debug_tools,
                        &mut self.houses,
                        &self.power_states,
                        &self.trigger_runtime,
                        &self.ext_modules,
                        rules,
                        owner,
                        category,
                    );
                }
                CallFollowUp::UpdateFactoryQueueTail { owner, category } => {
                    crate::sim::production::trim_build_limit_group_queues(
                        &self.substrate.entities,
                        &self.interner,
                        &mut self.production,
                        &self.houses,
                        rules,
                        owner,
                        category,
                    );
                    crate::sim::production::finish_factory_queue_abandon(
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &mut self.production,
                        rules,
                        owner,
                        category,
                    );
                }
                CallFollowUp::DeleteEmptyFactory { owner, category } => {
                    if self
                        .production
                        .factories()
                        .view(owner, category)
                        .is_some_and(|factory| factory.object.is_none() && factory.queue.is_empty())
                    {
                        self.production.delete_factory(
                            crate::sim::production::FactoryHolder::House(owner, category),
                        );
                    }
                }
                CallFollowUp::FinishHouseAbandon {
                    owner,
                    category,
                    construction_order,
                } => {
                    crate::sim::production::trim_build_limit_group_queues(
                        &self.substrate.entities,
                        &self.interner,
                        &mut self.production,
                        &self.houses,
                        rules,
                        owner,
                        category,
                    );
                    crate::sim::production::finish_house_abandon_note(
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &mut self.production,
                        &self.session,
                        &mut self.lifecycle_outputs,
                        rules,
                        owner,
                        category,
                        construction_order,
                    );
                }
                CallFollowUp::SettleAbandoned {
                    owner,
                    holder,
                    abandoned,
                } => {
                    crate::sim::production::settle_abandoned(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.interner,
                        &mut self.production,
                        &self.session,
                        &mut self.houses,
                        rules,
                        owner,
                        holder,
                        abandoned,
                    );
                }
                CallFollowUp::DeleteFactory { holder } => {
                    self.production.delete_factory(holder);
                }
                CallFollowUp::WaypointStop { id } => {
                    let _ = self.stop_or_take_next_waypoint(id, rules, frame_effects);
                }
                CallFollowUp::UnitDestination {
                    id,
                    target,
                    clear_queue,
                } => {
                    let _ =
                        self.set_unit_destination(id, target, rules, clear_queue, frame_effects);
                }
                CallFollowUp::AdmitBullet {
                    weapon,
                    bullet_id,
                    bullet,
                } => {
                    // The callee named a weapon the rules hold.
                    if let Some(weapon) = self.interner.weapon_type(weapon, rules) {
                        crate::sim::combat::admit_fired_bullet(
                            self,
                            rules,
                            weapon.range_leptons,
                            bullet_id,
                            bullet,
                            false,
                        );
                    }
                }
                CallFollowUp::ParasiteExit { owner } => {
                    let exit = crate::sim::combat::parasite::ParasiteRelease::Exit;
                    self.parasite_release(owner, exit, rules, frame_effects);
                }
                CallFollowUp::SpawnOwnedAnim {
                    type_name,
                    coord,
                    delay,
                    owner_house,
                    owner_object,
                    invoker,
                } => {
                    let _ = self.spawn_owned_anim(
                        rules,
                        type_name,
                        coord,
                        delay,
                        0x600,
                        owner_house,
                        owner_object,
                        invoker,
                    );
                }
                CallFollowUp::BunkerRelease { building } => {
                    self.release_sell_destroy(building, rules);
                }
                CallFollowUp::GunnerHandOff { transport, removed } => {
                    self.hand_gunner_to_cargo_tail(rules, transport, removed);
                }
                CallFollowUp::GuardOrders { id } => {
                    self.reset_orders_to_guard(id, rules);
                }
                CallFollowUp::OpenToppedLogic { id } => {
                    register_open_topped_passenger(
                        &mut self.substrate,
                        &mut self.lifecycle_test_events,
                        id,
                    );
                }
                CallFollowUp::BuildingStuff { id, enabled } => {
                    set_building_stuff_enabled(
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &mut self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_outputs,
                        &mut self.lighting_sources,
                        &self.houses,
                        &self.map.resolved_terrain,
                        &self.power_states,
                        id,
                        enabled,
                        rules,
                    );
                }
                CallFollowUp::TypeBodyRot { id } => {
                    let rot = self
                        .substrate
                        .entities
                        .get(id)
                        .and_then(|entity| self.object_type(entity.type_ref(), rules))
                        .map(|object| object.turret_rot);
                    if let Some(rot) = rot {
                        set_body_rot(&mut self.substrate.entities, &mut self.ext_modules, id, rot);
                    }
                }
                CallFollowUp::ReleaseLift { id } => {
                    self.release_locomotor(
                        id,
                        true,
                        rules,
                        Some(rules.overlay_registry()),
                        frame_effects,
                    );
                }
                // The preflight answered at the callee; the setter's own
                // preflight asks again after what ran since.
                CallFollowUp::Target {
                    id,
                    target,
                    discard_effects,
                } => {
                    let set = if discard_effects {
                        self.assign_target_represented(
                            id,
                            target,
                            rules,
                            &mut FrameEffects::empty(),
                        )
                    } else {
                        self.assign_target_represented(id, target, rules, frame_effects)
                    };
                    if let Err(error) = set {
                        log::warn!("left Target setter for {id}: {error}");
                    }
                }
                CallFollowUp::Destination {
                    id,
                    target,
                    keep_queue,
                } => {
                    let set = if keep_queue {
                        self.assign_destination_keeping_queue(id, target, rules, frame_effects)
                    } else {
                        self.assign_destination_represented(id, target, rules, frame_effects)
                    };
                    if let Err(error) = set {
                        log::warn!("left destination setter for {id}: {error}");
                    }
                }
                CallFollowUp::StopDriver { id } => {
                    if let Err(cause) = self.foot_stop_driver(id, rules) {
                        log::warn!("Driver stop of {id}: {cause}");
                    }
                }
                CallFollowUp::NavListRotate { id, head } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id) {
                        let note = entity.note_names();
                        entity.navigation.rotate_nav_list(head, note);
                    }
                }
                CallFollowUp::NavQueuePop { id } => {
                    if let Some(entity) = self.substrate.entities.get_mut(id)
                        && !entity.navigation.nav_queue().is_empty()
                    {
                        entity.navigation.pop_nav_queue_front();
                    }
                }
                CallFollowUp::FindPathFailureTail { id, left_team } => {
                    if let Err(cause) = self.find_path_failure_tail(id, left_team, rules) {
                        log::debug!("{id} Find_Path failure tail: {cause}");
                    }
                }
                CallFollowUp::Teardown(note) => self.apply_teardown(note, rules, frame_effects),
                CallFollowUp::CloakFieldEntry { id, registry } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    let _ = super::techno_ai_cloak::cloak_field_entry(self, id, rules, registry);
                }
                CallFollowUp::ChainReact { cell } => self.ares_cell_chain_react(
                    cell,
                    rules,
                    Some(rules.overlay_registry()),
                    frame_effects,
                ),
                CallFollowUp::SinkIce { cell } => {
                    self.sink_ice_occupants(rules, frame_effects, cell);
                }
                CallFollowUp::ModuleOffer {
                    handle,
                    holder,
                    offer,
                } => self.apply_module_offer(rules, frame_effects, handle, holder, offer),
                CallFollowUp::ProjectileIncoming {
                    projectile,
                    target,
                    source,
                } => {
                    let event = crate::sim::ext_modules::ModuleEvent::projectile_incoming(
                        projectile,
                        target,
                        self.substrate.entities.get(source).map_or(0, |_| source),
                    );
                    self.raise_module_event(rules, frame_effects, event);
                }
                CallFollowUp::FlyStepTail { id, registry } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    fly_flight_step_tail(
                        self.playfield_bounds(),
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &self.object_placement_scope,
                        &self.fog,
                        &mut self.lifecycle_test_events,
                        &mut self.houses,
                        &mut self.map,
                        &mut self.power_states,
                        &self.trigger_runtime,
                        id,
                        rules,
                        registry,
                    );
                }
                CallFollowUp::HouseEva { owner, event } => {
                    self.sound_events
                        .emit(super::SimSoundEvent::HouseEva { owner, event });
                }
                CallFollowUp::Discovery(follow_up) => {
                    self.apply_discovery_follow_up(follow_up, rules, frame_effects);
                }
                CallFollowUp::BridgeDamage { event, strength } => {
                    if super::bridge_orchestrator::dispatch_event(
                        self,
                        &event,
                        strength,
                        rules,
                        frame_effects,
                    ) {
                        self.navigation_requests.bridge_changed();
                    }
                }
                CallFollowUp::SellBack {
                    id,
                    order,
                    registry,
                    then_repair,
                } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    let _ = crate::sim::production::sell_back(
                        self,
                        rules,
                        id,
                        order,
                        registry,
                        frame_effects,
                    );
                    if then_repair {
                        crate::sim::production::repair_step(
                            self.object_placement_scope_depth(),
                            &mut self.substrate,
                            &mut self.interner,
                            &self.building_upgrade_art_names,
                            &mut self.terrain_objects,
                            &self.ore_growth_config,
                            &mut self.ore_growth_state,
                            &self.session,
                            &mut self.scenario_rng,
                            &mut self.native_unique_ids,
                            &mut self.fog,
                            &mut self.lifecycle_test_events,
                            &mut self.sound_events,
                            &mut self.projectiles,
                            &mut self.waves,
                            &mut self.houses,
                            &mut self.expiry_listeners,
                            &mut self.map.resolved_terrain,
                            &self.map.shared_cell_dummy,
                            &mut self.map.overlay_grid,
                            &mut self.map.smudge_grid,
                            &mut self.dirty_cells,
                            &self.power_states,
                            &mut self.alpha_shapes,
                            rules,
                            id,
                        );
                    }
                }
                CallFollowUp::AbandonTail {
                    holder,
                    entity,
                    owner,
                    refund,
                    balance,
                    product_type,
                } => {
                    // 4CA0E3..4CA109 brackets the scalar destructor and the
                    // final held=NULL. The factory stays registered and holding
                    // through the nested CanBuild/expiry callbacks; nothing
                    // rewinds a constructor or the RNG here.
                    use vera20k_wasm_ext_abi::triggers::{
                        EVENT_FACTORY_PRODUCT_ABANDONED, EVENT_PRODUCTION_CANCELLED,
                    };
                    // The exact held product must still be the registry's
                    // pending limbo object of this owner at its native abandon.
                    let held = match entity {
                        Some(raw)
                            if self.production.factories().pending_abandonment(holder)
                                    .is_some_and(|p| p.entity_id == Some(raw))
                                && self.substrate.entities.get(raw).is_some_and(|e| e.owner() == owner)
                                && self.substrate.entities.status(raw)
                                    .is_some_and(|st| st.in_limbo() && !st.cell_marked()) => Some(raw),
                        _ => None,
                    };
                    let house_witness = match (holder, held) {
                        (_, Some(raw))
                            if self
                                .production
                                .factories()
                                .factory(holder)
                                .is_some_and(|factory| factory.owner() == owner)
                                && self
                                    .trigger_runtime()
                                    .module_listens(EVENT_FACTORY_PRODUCT_ABANDONED) =>
                            self.houses.index_of(owner).and_then(|i| u32::try_from(i).ok()).map(|i|(raw,i)),
                        _ => None,
                    };
                    let cancel_witness = match (held, refund, self.houses.index_of(owner)) {
                        (Some(raw), Some(refund), Some(index))
                            if product_type >= 0 && balance >= 0
                                && self.trigger_runtime().module_listens(EVENT_PRODUCTION_CANCELLED) =>
                            Some((raw, index as u32, refund)),
                        _ => None,
                    };
                    let bracket = self.object_placement_scope.open();
                    let discarded = if let Some(entity) = entity {
                        let discarded =
                            self.discard_constructed_limbo(entity, rules, frame_effects);
                        debug_assert!(
                            discarded,
                            "AbandonProduction destroys the held limbo object"
                        );
                        discarded
                    } else { false };
                    self.production.finish_abandon(holder);
                    self.object_placement_scope.close(bracket);
                    use crate::sim::ext_modules::ModuleEvent;
                    if let Some((raw, house)) = house_witness
                        && discarded && !self.substrate.entities.contains(raw) {
                        self.raise_module_event(rules, frame_effects, ModuleEvent {
                            house: Some(house),
                            ..ModuleEvent::new(EVENT_FACTORY_PRODUCT_ABANDONED, raw)
                        });
                    }
                    // Precise native cancel refund: only when refund_abandoned
                    // actually credited the owner and the exact held serial is
                    // gone after reconstructing the native abandon bracket.
                    if let Some((raw, house, refund)) = cancel_witness
                        && discarded && !self.substrate.entities.contains(raw) {
                        self.raise_module_event(rules, frame_effects, ModuleEvent {
                            house: Some(house),
                            value: i64::from(refund),
                            value2: i64::from(balance),
                            id: product_type,
                            ..ModuleEvent::new(EVENT_PRODUCTION_CANCELLED, raw)
                        });
                    }
                }
                CallFollowUp::BeginProduction { owner, selection } => {
                    let _ = crate::sim::production::enqueue_selected(
                        self,
                        rules,
                        owner,
                        selection,
                        frame_effects,
                        true,
                    );
                }
                CallFollowUp::FirestormState {
                    house,
                    active,
                    registry,
                    recheck,
                } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    self.ares_set_firestorm_state(house, active, rules, registry, frame_effects);
                    if recheck {
                        self.houses.request_house_tech_tree_recheck(house);
                    }
                }
                CallFollowUp::ImmolateVictim {
                    owner,
                    victim,
                    registry,
                } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    if let Some(immolation) = ares_immolation(
                        &self.substrate.entities,
                        &mut self.interner,
                        self.map.resolved_terrain.as_ref(),
                        owner,
                        victim,
                        rules,
                    ) {
                        if let Some(event) = immolation.event {
                            self.commit_direct_damage_receiver(
                                rules,
                                registry,
                                event,
                                frame_effects,
                            );
                        }
                        ares_immolation_anim(
                            &mut self.substrate,
                            &mut self.interner,
                            &mut self.terrain_objects,
                            &self.ore_growth_config,
                            &mut self.ore_growth_state,
                            &self.session,
                            &self.object_placement_scope,
                            &mut self.scenario_rng,
                            &mut self.native_unique_ids,
                            &mut self.lifecycle_test_events,
                            &mut self.sound_events,
                            &mut self.projectiles,
                            &mut self.map,
                            &mut self.dirty_cells,
                            &mut self.alpha_shapes,
                            immolation,
                            rules,
                        );
                    }
                }
                CallFollowUp::KillDrivers {
                    live,
                    owner,
                    registry,
                } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    // TActionExt::Execute (`100396C0`): each Foot the passes
                    // answer goes through KillDriver (`100456D0`).
                    let mut passes = crate::sim::trigger_runtime::KillDriverPasses::new(live);
                    while let Some(foot) = passes.next(
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        &self.interner,
                        self.map.resolved_terrain.as_ref(),
                        &self.trigger_runtime,
                        self.session.binary_frame(),
                        rules,
                    ) {
                        let replaced = self.ares_replace_driver(
                            foot,
                            None,
                            owner,
                            false,
                            rules,
                            registry,
                            frame_effects,
                        );
                        passes.replaced(replaced);
                    }
                }
                CallFollowUp::KillDriver {
                    target,
                    invoker,
                    owner,
                    remove_veterancy,
                    registry,
                    tail,
                } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    let _ = self.ares_replace_driver(
                        target,
                        Some(invoker),
                        owner,
                        remove_veterancy,
                        rules,
                        registry,
                        frame_effects,
                    );
                    tail.apply(
                        &self.interner,
                        &self.session,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.substrate,
                        target,
                    );
                }
                CallFollowUp::LogicDetonation {
                    detonation,
                    registry,
                } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    let _ = self.commit_projectile_detonations(
                        rules,
                        registry,
                        &[detonation],
                        frame_effects,
                    );
                }
                CallFollowUp::SendPlanes {
                    owner,
                    sw_type,
                    target,
                    flight,
                } => {
                    if let Some(plan) =
                        flight.plan(&self.interner, &self.houses, rules, owner, sw_type)
                    {
                        for _ in 0..plan.planes {
                            let took_off = crate::sim::superweapon::paradrop::send_planes(
                                self,
                                rules,
                                owner,
                                plan.plane,
                                plan.mission,
                                target,
                                plan.payload(),
                                frame_effects,
                            );
                            if !took_off && plan.stops_at_refusal {
                                break;
                            }
                        }
                    }
                }
                CallFollowUp::KillPassengers {
                    transport,
                    attacker,
                    by_self,
                    facing,
                } => self.kill_cargo_passengers(
                    transport,
                    attacker,
                    by_self,
                    super::UninitContext::new(rules)
                        .with_unlimbo_facing(facing)
                        .with_effects(frame_effects),
                ),
                CallFollowUp::RubbleSwitch { building, registry } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    if let Some(switch) = crate::sim::ares_rubble::rubble_destroyed_switch(
                        &self.substrate.entities,
                        &self.interner,
                        building,
                        rules,
                    ) {
                        let _ = self.ares_switch_rubble(
                            building,
                            &switch,
                            rules,
                            registry,
                            frame_effects,
                        );
                    }
                }
                CallFollowUp::DetachAllExpired { id, facing } => self.broadcast_pointer_expired(
                    id,
                    super::lifecycle::PointerExpiryControl::DetachAll,
                    super::UninitContext::new(rules)
                        .with_unlimbo_facing(facing)
                        .with_effects(frame_effects),
                ),
                CallFollowUp::OwnedSupers { owner } => {
                    if let Some(mut walk) = crate::sim::superweapon::begin_owned_supers_walk(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &self.houses,
                        &self.power_states,
                        &self.super_weapons,
                        rules,
                        owner,
                    ) {
                        while crate::sim::superweapon::step_owned_supers_walk(
                            &mut self.substrate,
                            &self.interner,
                            &self.session,
                            &mut self.sound_events,
                            &mut self.houses,
                            &mut self.power_states,
                            &mut self.super_weapons,
                            &mut walk,
                            rules,
                        ) {
                            self.apply_call_follow_ups(rules, frame_effects);
                        }
                    }
                }
                CallFollowUp::McvDeploy { id, registry } => {
                    let registry = registry.then(|| rules.overlay_registry());
                    let _ = self.deploy_mcv(id, rules, registry, frame_effects);
                }
                CallFollowUp::BuildingFireAt {
                    id,
                    weapon,
                    target,
                    registry,
                } => {
                    let target = target.or_else(|| self.substrate.entities.attack_target_of(id));
                    if let Some(target) = target {
                        let registry = registry.then(|| rules.overlay_registry());
                        let _ = self.commit_fire_visit(
                            crate::sim::combat::world_fire::FireVisit::Building {
                                id,
                                shot: crate::sim::combat::BuildingShot::Mission { weapon, target },
                            },
                            rules,
                            registry,
                            frame_effects,
                        );
                    }
                }
                CallFollowUp::KratosRevengeFire {
                    shooter,
                    target,
                    weapon_index,
                    custom_weapon,
                } => {
                    if let Some(weapon_name) = custom_weapon {
                        let _ = self.fire_custom_weapon_now(
                            shooter,
                            crate::sim::combat::TargetKind::Entity(target),
                            weapon_name.as_str(),
                            0,
                            rules,
                            Some(rules.overlay_registry()),
                            frame_effects,
                        );
                    } else {
                        let _ = self.fire_weapon_now(
                            shooter,
                            crate::sim::combat::TargetKind::Entity(target),
                            weapon_index,
                            rules,
                            Some(rules.overlay_registry()),
                            frame_effects,
                        );
                    }
                }
            }
            self.substrate
                .call_follow_ups
                .move_to_front_of(&self.substrate.entities, &mut pending);
        }
        self.substrate.call_follow_ups.finish_applying(pending);
    }

    /// Apply one [`Teardown`] a callee left, outside
    /// [`Self::apply_left_call_follow_ups`]: a Tag's spring chain nests that
    /// applier once per level, so the contexts these calls build stay out of
    /// its frame.
    #[inline(never)]
    fn apply_teardown(
        &mut self,
        note: Teardown,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        match note {
            Teardown::UnInit { id, effects } => {
                let context = super::UninitContext::new(rules);
                if effects {
                    self.uninit_with_context(id, context.with_effects(frame_effects));
                } else {
                    self.uninit_with_context(id, context);
                }
            }
            Teardown::RecordKillAndUnInit { id, source } => {
                let mut context = super::UninitContext::new(rules).with_effects(frame_effects);
                self.record_the_kill(
                    id,
                    source,
                    crate::sim::combat::KillCallback::Terminal,
                    context.reborrow(),
                );
                self.uninit_with_context(id, context);
            }
            Teardown::Stun { id } => {
                self.stun(
                    id,
                    super::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            Teardown::Limbo { id } => {
                let _ = self.techno_limbo_with_context(
                    id,
                    super::UninitContext::new(rules).with_effects(frame_effects),
                );
            }
            Teardown::DestroyBullet { id } => self.finalize_and_remove_common(
                id,
                super::UninitContext::new(rules).with_effects(frame_effects),
                1,
            ),
            Teardown::RetireParticleSystem { id } => {
                // SystemAI62FDC7..62FDE7: ObjectLimbo5F4D30's control1
                // dispatch for a system not yet in limbo. The tests run this
                // as `Simulation::retire_particle_system`.
                if let Some(expire) =
                    begin_particle_system_retirement(&mut self.substrate.particle_systems, id)
                {
                    if expire {
                        self.notify_pointer_expired(
                            id,
                            super::UninitContext::new(rules).with_effects(frame_effects),
                        );
                    }
                    finish_particle_system_retirement(
                        &mut self.substrate,
                        &mut self.lifecycle_test_events,
                        id,
                        expire,
                    );
                }
            }
            Teardown::DeleteParticleSystem { id } => self.delete_particle_system_now(
                id,
                super::UninitContext::new(rules).with_effects(frame_effects),
            ),
            Teardown::FlyRetreat { id } => self.fly_retreat_teardown(id, rules, frame_effects),
            Teardown::Retire { id } => {
                let retired = self.retire_non_entity_object(id, super::UninitContext::new(rules));
                debug_assert!(retired);
            }
        }
    }

    /// Commit one damage call a callee left ([`DamageNote`]). Its frame
    /// notices reach the frame's end as navigation requests
    /// ([`super::damage_consequences::DamageConsequences::commit`]).
    fn commit_damage_note(
        &mut self,
        note: DamageNote,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let registry = Some(rules.overlay_registry());
        match note {
            DamageNote::Object(event) => {
                self.commit_direct_damage_receiver(rules, registry, event, frame_effects);
            }
            DamageNote::Area {
                impact,
                damage,
                affects_tiberium,
                origin,
            } => {
                // The callee named a warhead the rules hold.
                if let Some(warhead) = self.interner.warhead_type(origin.2, rules) {
                    crate::sim::combat::world_receiver::apply_area_damage(
                        self,
                        rules,
                        registry,
                        impact,
                        damage,
                        warhead,
                        affects_tiberium,
                        origin,
                        frame_effects,
                    );
                }
            }
            DamageNote::Receiver(receiver) => {
                let _ = self.commit_noncombat_aoe_receivers(
                    rules,
                    registry,
                    &[receiver],
                    frame_effects,
                );
            }
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "follow_ups_tests.rs"]
mod tests;

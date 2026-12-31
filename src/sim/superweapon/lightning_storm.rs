//! The Lightning Storm: `SuperClass::Launch @ 0x006CC390` case 2
//! (`0x006CCD3F..0x006CCDBA`), `LightningStorm::Start @ 0x00539EB0`,
//! `LightningStorm::Process @ 0x0053A6C0`, `LightningStorm::CreateCloudBolt
//! @ 0x0053A140` and `LightningStorm::GroundStrike @ 0x0053A300`.
//!
//! One storm runs at a time (the globals `0x00A9F9CC..0x00A9FAD0`,
//! `0x00827FC0` and `0x00827FC4`). The launch hands Start `[General]
//! LightningStormDuration=` and `LightningDeferment=`: a deferred storm counts
//! down, warning every 225 frames, and starts when the count reaches zero.
//! Starting puts every house the storm's house does not count as an ally under
//! a radar outage for the duration, turns the sky to the Ion lighting and plays
//! `StormSound`. While the storm rages a cloud gathers over its cell every
//! `LightningHitDelay=` frames and another, up to half `LightningCellSpread=`
//! cells off, every `LightningScatterDelay=` frames, kept
//! `LightningSeparation=` cells from every cloud present. Past half its frames
//! a cloud strikes its cell: a bolt, a `LightningSounds=` cue, the
//! `WeatherConBoltExplosion=` explosion, `LightningDamage=` with
//! `LightningWarhead=` and, where the strike changed the cell or hit open
//! ground, `MetallicDebris=`. Once the duration is over the storm ends when
//! its last cloud has played out.
//!
//! Process runs in the pre-object superweapon slot after the nuke flash and
//! the Psychic Dominator ([`super::tick_active_superweapon_effects`]).
//! ClickFire refuses a storm while one rages or counts down (`fire.rs`), and a
//! computer house fires its own at its rally target unless one rages
//! (`ai_fire.rs`).
//!
//! VERA `[General] LightningStormMaxConcurrent=` (default 1, the retail game)
//! raises that limit: the globals above are the first instance and each extra
//! storm is another in [`LightningStorm::more`], with its own duration, cell,
//! house, clouds and radar outage, processed in order; lighting stays shared
//! (docs/en/lightning-storm-concurrency.md).
//!
//! When Ares plays, `Type=LightningStorm` goes to SW_LightningStorm, whose
//! Activate and hooks rewrite Start, Process, CreateCloudBolt and
//! GroundStrike while its storm is current: the child module `ares`.
//!
//! Evidence: instruction reading at the addresses cited here. Native
//! execution (`tools/superweapon_oracle.py`, replayed in
//! `lightning_storm_tests.rs`): Start's retargets, countdown minimum, empty
//! cell draws, radar outages and lines (`storm_start`); CreateCloudBolt's
//! coordinate, draw and lists (`storm_cloud`); `0x006D2120` over every half
//! SHP height (`storm_pixel_heights`); GroundStrike's bolt, cue, explosion,
//! flash, damage and debris (`storm_strike`); Process's lists, end,
//! countdown and cadences (`storm_process`); the radar outage's expiry and
//! its radar test (`radar_outage`, replayed in `power_system`).
//!
//! Scenario draws, in order: Start's empty-cell redraws (Y then X over
//! MapRect, `RandomRanged`); each cloud's type (`Random() % count`); each
//! scatter try's X and Y offsets (`RandomRanged(-spread/2, spread/2)`); each
//! strike's bolt type and cue (`Random() % count` each), then its explosion's
//! and area damage's own draws, then the debris count (`RandomRanged(2, 4)`)
//! and each piece's type (`RandomRanged(0, count - 1)`). Every anim
//! constructor's own draws follow its type's draw. The oracle stubs the anim
//! constructor (`0x00421EA0`), the explosion selector and the area damage, so
//! the draws inside them, and their places in this order, rest on
//! instruction reading (`0x0053A1F5..0x0053A237`, `0x0053A345..0x0053A387`,
//! `0x0053A4C2..0x0053A5D0`, `0x0053A62C..0x0053A68B`); retail's debris
//! (`Bouncer=yes`, `RandomRate=`) draws in its constructor. Timer writes:
//! each affected house's radar outage (`HouseClass+0x2B0`, `[frame,
//! duration]`). Detach calls: none; nothing detaches an anim from the cloud
//! lists natively (only save and load read them, `0x00539890`,
//! `0x00539AE0`).
//!
//! GroundStrike also lists each bolt in BoltsPresent (`0x00A9FA18`), which
//! Process empties of bolts past half their frames and nothing else reads;
//! VERA keeps no such list.
//!
//! RESIDUALS:
//! - A listed cloud whose anim has left VERA's store is dropped from both
//!   lists, and a manifesting one strikes nothing. Natively the lists keep the
//!   pointer and Process reads its stale stage. Trigger: a cloud anim deleted
//!   before it has played half its frames. Dormant: the clouds play once and
//!   nothing else deletes them.
//! - A cloud, bolt or debris type VERA cannot construct (no bound SHP)
//!   constructs nothing and a cloud is not listed; natively each constructs.
//!   Retail art binds every cloud and bolt. Retail's `MetallicDebris=` read
//!   keeps fourteen types and a `D` cut by its 0x80-byte buffer, which has no
//!   image: one piece in fifteen is an imageless anim natively and nothing
//!   in VERA.
//! - A zero `LightningHitDelay=` or `LightningScatterDelay=` divides by zero
//!   natively; VERA skips that cadence. An empty `WeatherConClouds=` or
//!   `WeatherConBolts=` likewise divides by zero (and an empty bolt list is
//!   read past its end for the clouds' height); VERA draws nothing for it and
//!   reads the height as 0. No retail data sets one.
//! - The draw for a strike's cue counts the `LightningSounds=` names as read;
//!   natively the list keeps only names `soundmd.ini` defines. Trigger: a name
//!   it lacks. Effect: another cue, and with no known name one extra Scenario
//!   draw per strike. Retail's one name, `WeatherStrike`, is defined.
//! - A null `LightningWarhead=` crashes natively; VERA skips the explosion,
//!   flash and damage. A null `WeatherConBoltExplosion=` (or zero
//!   `LightningDamage=`) hands AnimClass a null type natively; VERA constructs
//!   nothing. Retail sets `IonWH`, `EXPLOLB` and 250.
//! - A strike's debris picks its type by `RandomRanged(0, count - 1)` and
//!   reads the `MetallicDebris=` list there, past its end when the list is
//!   empty (`0x0053A665`); VERA takes the same draw and constructs nothing.
//!   Retail's list is not empty.
//! - Start skips every house's radar outage natively while `0x00A8B538` is
//!   set, which `HouseClass::MPlayer_Defeated` does (`0x004FC205`) once the
//!   local player is defeated and the game goes on; VERA has no such flag.
//!   Trigger: every storm that starts after the local player's multiplayer
//!   defeat. Effect: natively no house on that client loses radar; in VERA
//!   the storm's enemies do, and that client's radar display shows it.
//! - Start with the empty cell on a map without a Size loops forever
//!   natively; VERA keeps the empty cell. Only headless fixtures lack a Size.

use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::{AnimId, AnimWorldCoord};
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback, get_cellclass_fallback_leptons};
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::world::FrameEffects;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::lepton::{BRIDGE_DECK_HEIGHT_LEPTONS, GROUND_LEVEL_HEIGHT_LEPTONS};

mod ares;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::anim_stage_and_frames;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::update_lighting;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::map_rect;
pub(crate) use ares::ares_bolt_explosion;
pub(super) use ares::{ares_abort_fire, ares_launch};

/// The empty cell `0x00A9F9F8`, `(0, 0)`: Start draws a cell for it, and the
/// end of a storm writes it.
const EMPTY_CELL: (i16, i16) = (0, 0);
/// Process warns of a deferred storm whenever this divides the frames left
/// (`0x0053AAD8 MOV ECX,0xE1`).
const APPROACHING_INTERVAL: i32 = 225;
/// The scattered cloud's tries (`0x0053A986`).
const SCATTER_TRIES: i32 = 3;
/// The land types whose empty struck cell drops debris (`0x0053A56D` through
/// the tables `0x0053A6A0`/`0x0053A6A8`): Road, Rock, Wall and Weeds.
const DEBRIS_LANDS: [i32; 4] = [1, 3, 4, 11];
/// The debris count's bounds (`0x0053A622 PUSH 4 ; PUSH 2`).
const DEBRIS_COUNT: (i32, i32) = (2, 4);

/// The storm's globals. Owned here; the world hash folds the fields in
/// declaration order, the Ares ones only once set (the `Hash` impl below).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LightningStorm {
    /// `0x00A9FAB4` (`LightningStorm::IsActive @ 0x0053A100`): the storm
    /// rages.
    active: bool,
    /// `0x00A9FAD0`: duration expiry or Stop53A090 requests an end. The
    /// storm ends once no cloud is present, through the existing Process.
    time_to_end: bool,
    /// `0x00A9FAB8`: frames until a deferred storm starts.
    deferment: i32,
    /// `0x00827FC4`: the storm's duration in frames; -1 never ends.
    duration: i32,
    /// `0x00827FC0`: the frame the storm started.
    start_frame: i32,
    /// `0x00A9F9CC`: the storm's cell.
    cell: (i16, i16),
    /// `0x00A9FACC`: the storm's house. Start writes it, deferred or not and
    /// raging or not; the end clears it.
    owner: Option<InternedId>,
    /// CloudsPresent (`0x00A9F9D0`): every cloud until its last frame.
    clouds_present: Vec<AnimId>,
    /// CloudsManifesting (`0x00A9FA60`): every cloud until it strikes.
    clouds_manifesting: Vec<AnimId>,
    /// Ares: SW_LightningStorm::CurrentLightningStorm (`100C1C8C`), the
    /// Super (owner, type) whose SWTypeExt the storm hooks read, from its
    /// Activate until the storm ends. Unset, the hooks keep the stock bodies
    /// (a trigger's storm).
    #[serde(default)]
    ares_super: Option<(InternedId, InternedId)>,
    /// That type's `Light.*`, which UpdateLighting (hook 53C280) applies
    /// while the storm rages.
    #[serde(default)]
    ares_light: Option<crate::rules::superweapon_type::AresSuperWeaponLighting>,
    /// VERA `[General] LightningStormMaxConcurrent=` beyond the first: each
    /// extra storm is another of these (whose own list stays empty),
    /// processed in this order. Empty under the default 1.
    #[serde(default)]
    more: Vec<LightningStorm>,
}

/// The stock globals hash as the derived hash did, in declaration order; an
/// Ares storm adds its own fold, so a game without one keeps its state
/// hash's stream.
impl std::hash::Hash for LightningStorm {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.active.hash(state);
        self.time_to_end.hash(state);
        self.deferment.hash(state);
        self.duration.hash(state);
        self.start_frame.hash(state);
        self.cell.hash(state);
        self.owner.hash(state);
        self.clouds_present.hash(state);
        self.clouds_manifesting.hash(state);
        if self.ares_super.is_some() || self.ares_light.is_some() {
            b"ares-lightning-storm-v1".hash(state);
            self.ares_super.hash(state);
            self.ares_light.hash(state);
        }
        // Folded only when present, so a one-storm game keeps its stream.
        if !self.more.is_empty() {
            b"lightning-storm-more-v1".hash(state);
            self.more.hash(state);
        }
    }
}

/// The values `SuperWeaponEffects::ResetAll @ 0x00539760` leaves at each
/// scenario's start (TimeToEnd is never reset; the first Process clears it
/// with no other effect).
impl Default for LightningStorm {
    fn default() -> Self {
        Self {
            active: false,
            time_to_end: false,
            deferment: 0,
            duration: -1,
            start_frame: -1,
            cell: EMPTY_CELL,
            owner: None,
            clouds_present: Vec::new(),
            clouds_manifesting: Vec::new(),
            ares_super: None,
            ares_light: None,
            more: Vec::new(),
        }
    }
}

impl LightningStorm {
    /// The public strike-centre radar event is raised at storm start, not
    /// at the private deferred target selection. No countdown peek. Mirrors
    /// the native observation announcement (active storm only).
    pub(crate) fn announced_strike(&self) -> Option<((i16, i16), Option<InternedId>)> {
        self.active.then_some((self.cell, self.owner))
    }

    /// Every raging storm instance (the retail globals and each `more` slot)
    /// whose public radar announcement is active. A deferred storm is hidden
    /// until it actually starts.
    pub fn announced_strikes(
        &self,
    ) -> impl Iterator<Item = ((i16, i16), Option<InternedId>)> + '_ {
        std::iter::once(self)
            .chain(self.more.iter())
            .filter(|storm| storm.active)
            .map(|storm| (storm.cell, storm.owner))
    }

    /// The storm's house, `0x00A9FACC`, while a storm counts down or rages:
    /// the first instance's that has one.
    pub(crate) fn first_owner(&self) -> Option<InternedId> {
        self.owner
            .or_else(|| self.more.iter().find_map(|storm| storm.owner))
    }

    /// CurrentLightningStorm's `Light.*`, none without one: the first
    /// instance's with an Ares Super.
    pub(crate) fn ares_light(
        &self,
    ) -> Option<crate::rules::superweapon_type::AresSuperWeaponLighting> {
        std::iter::once(self)
            .chain(&self.more)
            .find_map(|storm| storm.ares_super.and(storm.ares_light))
    }

    /// `LightningStorm::HasDeferment @ 0x0053A0E0` for this instance alone:
    /// it rages or counts down.
    fn occupied(&self) -> bool {
        self.active || self.deferment > 0
    }

    /// How many instances rage or count down: `0x0053A0E0` over each.
    pub(crate) fn count_occupied(&self) -> i32 {
        let more = self.more.iter().filter(|storm| storm.occupied()).count();
        i32::from(self.occupied()) + i32::try_from(more).unwrap_or(i32::MAX)
    }

    /// How many instances rage: `LightningStorm::IsActive @ 0x0053A100` over
    /// each. A countdown does not count.
    pub(crate) fn count_raging(&self) -> i32 {
        let more = self.more.iter().filter(|storm| storm.active).count();
        i32::from(self.active) + i32::try_from(more).unwrap_or(i32::MAX)
    }

    fn instance_count(&self) -> usize {
        self.more.len() + 1
    }

    /// The instance at `slot`: `0` is the retail globals, `n` is `more[n - 1]`.
    fn instance(&self, slot: usize) -> &LightningStorm {
        match slot.checked_sub(1) {
            None => self,
            Some(index) => &self.more[index],
        }
    }

    fn instance_mut(&mut self, slot: usize) -> &mut LightningStorm {
        match slot.checked_sub(1) {
            None => self,
            Some(index) => &mut self.more[index],
        }
    }

    /// Drops the extra instances that finished: no rage, no countdown and no
    /// cloud left. The retail globals stay.
    fn retain_unfinished(&mut self) {
        self.more.retain(|storm| {
            storm.occupied()
                || !storm.clouds_present.is_empty()
                || !storm.clouds_manifesting.is_empty()
        });
    }

    /// The instance a new storm starts on under `cap`: the retail globals
    /// while they are free, else the first free extra one, else a new one
    /// while fewer than `cap` exist; `None` when all are occupied.
    fn reserve_slot(&mut self, cap: i32) -> Option<usize> {
        if !self.occupied() {
            return Some(0);
        }
        self.retain_unfinished();
        if let Some(index) = self.more.iter().position(|storm| !storm.occupied()) {
            return Some(index + 1);
        }
        let instances = self.instance_count();
        if instances >= usize::try_from(cap).unwrap_or(0) {
            return None;
        }
        self.more.push(LightningStorm::default());
        Some(instances)
    }

    /// The instance a call that names no storm (a trigger's cloud, the
    /// stock strike) works on: the Ares current one, else the first that
    /// rages or counts down, else the retail globals.
    fn action_slot(&self, interner: &StringInterner, rules: &RuleSet) -> usize {
        if rules.ares_form()
            && let Some((slot, _)) = ares::current_instance(interner, self, rules)
        {
            return slot;
        }
        (0..self.instance_count())
            .find(|&slot| self.instance(slot).occupied())
            .unwrap_or(0)
    }
}

/// `LightningStorm::IsActive @ 0x0053A100`: a storm rages, through the
/// clouds that outlive its duration; with several, any of them.
pub fn raging(lightning_storm: &crate::sim::superweapon::lightning_storm::LightningStorm) -> bool {
    lightning_storm.count_raging() > 0
}

/// `LightningStorm::Stop @ 0x0053A090` (Steam gamemd):
/// only a raging storm sets TimeToEnd. Countdown, clouds, timers, owner and
/// lighting stay untouched until Process53A6C0 consumes the request. With
/// several storms, every raging one.
pub(crate) fn request_end(lightning_storm: &mut LightningStorm) {
    if lightning_storm.active {
        lightning_storm.time_to_end = true;
    }
    for storm in &mut lightning_storm.more {
        if storm.active {
            storm.time_to_end = true;
        }
    }
}

/// Launch case 2 for `owner`'s Super of `sw_type` at `cell`: a charged Super
/// (`+0x6F`) calls [`start`] with `LightningStormDuration=` and
/// `LightningDeferment=` (`0x006CCD5D..0x006CCD69`). The launch event carries
/// the rest, which the app plays: `EVA_LightningStormCreated` on every client
/// (`0x006CCD81`) and, for the local player, the dropped selection and queued
/// `EVA_LightningStormReady` (`0x006CCD95..0x006CCDAB`).
pub(super) fn launch(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    (rx, ry): (u16, u16),
) -> bool {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return false;
    }
    start(
        playfield_bounds,
        playfield_size_height,
        interner,
        session,
        rng,
        alliances,
        sounds,
        lighting_sources,
        houses,
        terrain,
        power_states,
        lightning_storm,
        psychic_dominator,
        rules,
        rules.general.lightning_storm_duration,
        rules.general.lightning_deferment,
        (rx as i16, ry as i16),
        Some(owner),
    );
    // This case plays no positional cue: the target cell's centre, with no
    // Map lookup (a lookup off the map would stamp the shared Dummy).
    let world = crate::sim::components::DriveCoord::cell(rx, ry, 0).into();
    sounds.emit(super_weapons.launched_event(owner, sw_type, world));
    true
}

/// `LightningStorm::Start @ 0x00539EB0`:
/// 1. the empty cell, which is never in bounds, is drawn again (Y over
///    MapRect's height, then X over its width) until `MapClass::In_Bounds @
///    0x00568300` holds it (`0x00539EB6..0x00539F3C`); any other cell is kept;
/// 2. the cell and house are stored (`0x00539F46`, `0x00539F4B`), and a
///    raging storm takes nothing more;
/// 3. a deferred start lowers a running countdown to `deferment` (or sets an
///    idle one), stores the duration and returns (`0x00539F63..0x00539F80`);
/// 4. otherwise the storm starts (`0x00539F83..0x0053A082`): a type-13 radar
///    event at the cell, the duration and start frame, every house's radar
///    outage ([`crate::sim::power_system::PowerState::start_radar_outage`],
///    `HouseClass::CreateRadarOutage @ 0x0050BCD0`) unless the storm's house
///    counts it an ally (`HouseClass::IsAlliedWith @ 0x004F9A50`), it is
///    defeated (`+0x1F5`) or the current house is (Session `+0x300`,
///    `0x00539FE0`), the player's radar recheck (`PlayerPtr+0x5779`),
///    UpdateLighting and, under `LightningPrintText=` (`0x0053A014`),
///    [`SimSoundEvent::LightningStormBegan`] (StormSound and
///    `TXT_LIGHTNING_STORM`).
pub(crate) fn start(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    rules: &RuleSet,
    duration: i32,
    deferment: i32,
    cell: (i16, i16),
    owner: Option<InternedId>,
) {
    // The Ares current storm takes the start (a trigger's storm attaches to
    // it); otherwise the first free instance under the cap.
    let ares_slot = if rules.ares_form() {
        ares::current_instance(interner, &*lightning_storm, rules).map(|(slot, _)| slot)
    } else {
        None
    };
    let cap = rules.general.lightning_storm_max_concurrent;
    let slot = match ares_slot {
        Some(slot) => slot,
        // Retail: the one globals, including Start's writes to a raging storm.
        None if cap <= 1 => 0,
        None => match lightning_storm.reserve_slot(cap) {
            Some(slot) => slot,
            // Over the cap nothing changes: no empty-cell draw either.
            None => return,
        },
    };
    start_on(
        playfield_bounds,
        playfield_size_height,
        interner,
        session,
        rng,
        alliances,
        sounds,
        lighting_sources,
        houses,
        terrain,
        power_states,
        lightning_storm,
        psychic_dominator,
        rules,
        slot,
        duration,
        deferment,
        cell,
        owner,
    );
}

/// [`start`] on the instance at `slot` (see [`LightningStorm::instance`]),
/// also where a countdown resumes.
fn start_on(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    interner: &StringInterner,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    rules: &RuleSet,
    slot: usize,
    duration: i32,
    deferment: i32,
    mut cell: (i16, i16),
    owner: Option<InternedId>,
) {
    if rules.ares_form()
        && let Some(storm) = ares::storm_at(interner, &*lightning_storm, rules, slot)
    {
        ares::start(
            playfield_bounds,
            playfield_size_height,
            interner,
            session,
            rng,
            alliances,
            sounds,
            lighting_sources,
            houses,
            terrain,
            power_states,
            lightning_storm,
            psychic_dominator,
            rules,
            slot,
            storm,
            duration,
            deferment,
            cell,
            owner,
        );
        return;
    }
    if cell == EMPTY_CELL
        && !map_cell_in_bounds(playfield_bounds, playfield_size_height, cell)
        && let Some([_, _, width, height]) = map_rect(playfield_bounds, playfield_size_height)
    {
        loop {
            let y = rng.next_range_i32_inclusive(0, height);
            let x = rng.next_range_i32_inclusive(0, width);
            cell = (x as i16, y as i16);
            if map_cell_in_bounds(playfield_bounds, playfield_size_height, cell) {
                break;
            }
        }
    }
    let storm = lightning_storm.instance_mut(slot);
    storm.cell = cell;
    storm.owner = owner;
    if storm.active {
        return;
    }
    if deferment != 0 {
        if storm.deferment == 0 || storm.deferment >= deferment {
            storm.deferment = deferment;
        }
        storm.duration = duration;
        return;
    }

    sounds.emit(SimSoundEvent::RadarEvent {
        radar: RadarEventRequest::new(RadarEventType::ImpactSilent, cell.0 as u16, cell.1 as u16),
    });
    let frame = session.binary_frame();
    let storm = lightning_storm.instance_mut(slot);
    storm.duration = duration;
    storm.start_frame = frame as i32;
    storm.active = true;
    // Start539FE0's Session+300 protects the one local tactical projection.
    // LAN/WOL retains every House's radar, so one defeated local viewer cannot
    // suppress other Houses' retained outages. Their own Defeated test below
    // remains authoritative. Source: original gamemd.exe539FD3..53A002.
    let local_player_defeated = !session.execution_topology().is_lockstep()
        && crate::sim::world::local_player_defeated(&*session, &*houses);
    // HouseClass::Array, in creation order.
    for index in 0..houses.order().len() {
        let house = houses.order()[index];
        if let Some(owner) = owner
            && alliances.is_allied(interner, owner, house)
        {
            continue;
        }
        if houses.get(&house).is_none_or(|state| state.is_defeated()) || local_player_defeated {
            continue;
        }
        power_states
            .house_mut(house)
            .start_radar_outage(frame, duration);
    }
    recheck_viewer_radar(&*session, &mut *houses, &mut *power_states);
    update_lighting(
        session,
        lighting_sources,
        &*lightning_storm,
        psychic_dominator,
    );
    if rules.general.lightning_print_text {
        sounds.emit(SimSoundEvent::LightningStormBegan);
    }
    // The full-screen redraw (`0x0053A082`) is presentation.
}

/// Start's player radar recheck (`PlayerPtr+0x5779`), shared with the Ares
/// redirect. A network game rechecks every human House's radar, so no
/// peer's state depends on which House is its own.
fn recheck_viewer_radar(
    session: &ScenarioSession,
    houses: &mut Houses,
    power_states: &mut PowerStates,
) {
    let radar_viewers = if session.execution_topology().is_lockstep() {
        houses
            .order()
            .iter()
            .copied()
            .filter(|owner| {
                houses
                    .get(owner)
                    .is_some_and(|house| house.is_player_seat())
            })
            .collect::<Vec<_>>()
    } else {
        session
            .current_house()
            .filter(|owner| houses.contains_key(owner))
            .into_iter()
            .collect()
    };
    for viewer in radar_viewers {
        power_states.house_mut(viewer).recheck_radar();
    }
}

/// `LightningStorm::Process @ 0x0053A6C0` from its storm work (`0x0053A74C`)
/// for one frame:
/// 1. each manifesting cloud past half its frames strikes ([`ground_strike`])
///    and leaves the list, the last listed first (`0x0053A7BA..0x0053A850`);
/// 2. each present cloud at its last frame leaves its list
///    (`0x0053A856..0x0053A8C4`); with none present, an ended duration stops
///    the storm, its house and cell cleared and UpdateLighting run
///    (`0x0053A8C6..0x0053A8F8`);
/// 3. a raging storm whose duration has passed (`start + duration < frame`)
///    ends now and does nothing more; otherwise a cloud gathers over its cell
///    when `LightningHitDelay=` divides the frame and a scattered one when
///    `LightningScatterDelay=` does ([`scatter`]) (`0x0053A8FF..0x0053AA9E`);
/// 4. otherwise a running countdown steps (`0x0053AA9F..0x0053AB40`): at zero
///    it calls [`start`] with the stored duration, cell and house (which a
///    still raging storm ignores), and whenever 225 divides the frames left it
///    warns under `LightningPrintText=` (`0x0053AAE9`,
///    [`SimSoundEvent::LightningStormApproaching`]).
///
/// When Ares plays the list work (steps 1 and 2) is always
/// [`ares::process_lists`], and an Ares storm's rest is [`ares::process`].
///
/// Returns whether a strike changed a bridge.
pub(super) fn process(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let mut bridge_changed = false;
    // The retail globals first, then each extra storm in order, each in
    // Process's order: the list work, then the duration, clouds or countdown.
    // One loop body, not a helper taking the whole Simulation, which would add
    // to architecture_guards' KNOT_COUNT.
    let mut slot = 0;
    while slot < sim.lightning_storm.instance_count() {
        bridge_changed |= if rules.ares_form() {
            ares::process_lists(sim, rules, slot, overlay_registry, frame_effects)
        } else {
            process_lists(sim, rules, slot, overlay_registry, frame_effects)
        };
        'instance: {
            if rules.ares_form()
                && let Some(storm) =
                    ares::storm_at(&sim.interner, &sim.lightning_storm, rules, slot)
            {
                ares::process(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &mut sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.lighting_sources,
                    &mut sim.projectiles,
                    &mut sim.houses,
                    &mut sim.map,
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &mut sim.lightning_storm,
                    &sim.psychic_dominator,
                    &mut sim.alpha_shapes,
                    rules,
                    slot,
                    storm,
                );
                break 'instance;
            }

            let frame = sim.session.binary_frame() as i32;
            let storm = sim.lightning_storm.instance(slot);
            if storm.active && !storm.time_to_end {
                if storm.duration != -1 && storm.start_frame.wrapping_add(storm.duration) < frame {
                    sim.lightning_storm.instance_mut(slot).time_to_end = true;
                    break 'instance;
                }
                let general = &rules.general;
                if frame.checked_rem(general.lightning_hit_delay) == Some(0) {
                    let cell = sim.lightning_storm.instance(slot).cell;
                    create_cloud_bolt_on(
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &mut sim.terrain_objects,
                        &sim.ore_growth_config,
                        &mut sim.ore_growth_state,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.map.resolved_terrain,
                        &sim.map.shared_cell_dummy,
                        &mut sim.map.overlay_grid,
                        &mut sim.map.smudge_grid,
                        &mut sim.dirty_cells,
                        &mut sim.lightning_storm,
                        &mut sim.alpha_shapes,
                        rules,
                        slot,
                        cell,
                    );
                }
                if frame.checked_rem(general.lightning_scatter_delay) == Some(0) {
                    scatter(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &mut sim.terrain_objects,
                        &sim.ore_growth_config,
                        &mut sim.ore_growth_state,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.map.resolved_terrain,
                        &sim.map.shared_cell_dummy,
                        &mut sim.map.overlay_grid,
                        &mut sim.map.smudge_grid,
                        &mut sim.dirty_cells,
                        &mut sim.lightning_storm,
                        &mut sim.alpha_shapes,
                        rules,
                        slot,
                    );
                }
                break 'instance;
            }

            let storm = sim.lightning_storm.instance_mut(slot);
            if storm.deferment > 0 {
                storm.deferment -= 1;
                if storm.deferment == 0 {
                    let (duration, cell, owner) = (storm.duration, storm.cell, storm.owner);
                    // A countdown resumes on its own instance.
                    start_on(
                        sim.playfield_bounds(),
                        sim.playfield_size_height(),
                        &sim.interner,
                        &mut sim.session,
                        &mut sim.scenario_rng,
                        &sim.house_alliances,
                        &mut sim.sound_events,
                        &mut sim.lighting_sources,
                        &mut sim.houses,
                        sim.map.resolved_terrain.as_ref(),
                        &mut sim.power_states,
                        &mut sim.lightning_storm,
                        &sim.psychic_dominator,
                        rules,
                        slot,
                        duration,
                        0,
                        cell,
                        owner,
                    );
                } else if storm.deferment % APPROACHING_INTERVAL == 0
                    && rules.general.lightning_print_text
                {
                    sim.sound_events
                        .emit(SimSoundEvent::LightningStormApproaching);
                }
            }
        }
        slot += 1;
    }
    if sim.lightning_storm.instance_count() > 1 {
        sim.lightning_storm.retain_unfinished();
    }
    bridge_changed
}

/// Process's list work (`0x0053A74C..0x0053A8F8`), steps 1 and 2, when Ares
/// does not play, for the instance at `slot`.
fn process_lists(
    sim: &mut Simulation,
    rules: &RuleSet,
    slot: usize,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let mut bridge_changed = false;
    let mut index = sim
        .lightning_storm
        .instance_mut(slot)
        .clouds_manifesting
        .len();
    while index > 0 {
        index -= 1;
        let anim = sim.lightning_storm.instance_mut(slot).clouds_manifesting[index];
        match cloud(
            &sim.substrate.entities,
            &sim.substrate.anims,
            &sim.interner,
            sim.map.resolved_terrain.as_ref(),
            rules,
            anim,
        ) {
            Some((stage, frames, coords)) => {
                if stage > frames / 2 {
                    bridge_changed |=
                        ground_strike(sim, rules, slot, overlay_registry, coords, frame_effects);
                    sim.lightning_storm
                        .instance_mut(slot)
                        .clouds_manifesting
                        .remove(index);
                }
            }
            None => {
                sim.lightning_storm
                    .instance_mut(slot)
                    .clouds_manifesting
                    .remove(index);
            }
        }
    }

    if sim
        .lightning_storm
        .instance_mut(slot)
        .clouds_present
        .is_empty()
    {
        let storm = sim.lightning_storm.instance_mut(slot);
        if storm.time_to_end {
            if storm.active {
                storm.active = false;
                storm.owner = None;
                storm.cell = EMPTY_CELL;
                // The last storm to end restores the ordinary lighting.
                update_lighting(
                    &mut sim.session,
                    &mut sim.lighting_sources,
                    &sim.lightning_storm,
                    &sim.psychic_dominator,
                );
            }
            sim.lightning_storm.instance_mut(slot).time_to_end = false;
        }
    } else {
        let mut index = sim.lightning_storm.instance_mut(slot).clouds_present.len();
        while index > 0 {
            index -= 1;
            let anim = sim.lightning_storm.instance_mut(slot).clouds_present[index];
            if cloud(
                &sim.substrate.entities,
                &sim.substrate.anims,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                rules,
                anim,
            )
            .is_none_or(|(stage, frames, _)| stage >= frames.wrapping_sub(1))
            {
                sim.lightning_storm
                    .instance_mut(slot)
                    .clouds_present
                    .remove(index);
            }
        }
    }
    bridge_changed
}

/// A listed cloud's stage and its image's frame count
/// ([`Simulation::anim_stage_and_frames`]) and its coordinate (vt+0x48), or
/// `None` once the anim has left the store (module residual).
fn cloud(
    entities: &EntityStore,
    anims: &AnimStore,
    interner: &StringInterner,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: AnimId,
) -> Option<(i32, i32, [i32; 3])> {
    let (stage, frames) = anim_stage_and_frames(anims, interner, id, rules)?;
    let at = crate::sim::anim_class::anim_world_coords(anims.get(id)?, entities, terrain);
    Some((stage, frames, [at.x, at.y, at.z]))
}

/// Read only the visible clouds still due to strike. Do not sample the
/// scatter generator or reuse an animation after its bolt has landed.
pub(crate) fn pending_bolts(sim: &Simulation, rules: &RuleSet) -> Vec<([i32; 3], i32, Option<InternedId>)> {
    let mut result = Vec::new();
    for slot in 0..sim.lightning_storm.instance_count() {
        let storm = sim.lightning_storm.instance(slot);
        // The Ares extension may override both the damage and warhead.
        if storm.ares_super.is_some() {
            continue;
        }
        for &id in &storm.clouds_manifesting {
            if let Some((stage, frames, coords)) = cloud(
                &sim.substrate.entities,
                &sim.substrate.anims,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                rules,
                id,
            ) {
                result.push((coords, (frames / 2 + 1 - stage).max(0), storm.owner));
            }
        }
    }
    result
}

/// Process's scattered cloud (`0x0053A980..0x0053AA92`): up to three tries,
/// each offsetting the storm's cell by `RandomRanged(-spread/2, spread/2)` on
/// X, then on Y (`LightningCellSpread=` halved by an arithmetic shift, word
/// sums). The first cell In_Bounds that lies `LightningSeparation=` or more
/// cells (Manhattan, against each present cloud's coordinate `/ 256`) from
/// every cloud present gathers a cloud ([`create_cloud_bolt`]).
fn scatter(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    slot: usize,
) {
    let half = rules.general.lightning_cell_spread >> 1;
    for _ in 0..SCATTER_TRIES {
        let centre = lightning_storm.instance(slot).cell;
        let dx = rng.next_range_i32_inclusive(-half, half);
        let dy = rng.next_range_i32_inclusive(-half, half);
        let cell = (
            centre.0.wrapping_add(dx as i16),
            centre.1.wrapping_add(dy as i16),
        );
        let too_close = lightning_storm
            .instance(slot)
            .clouds_present
            .iter()
            .filter_map(|&anim| {
                cloud(
                    &substrate.entities,
                    &substrate.anims,
                    &*interner,
                    resolved_terrain.as_ref(),
                    rules,
                    anim,
                )
            })
            .any(|(_, _, [x, y, _])| {
                let distance = (i32::from(cell.0) - i32::from((x / 256) as i16)).abs()
                    + (i32::from(cell.1) - i32::from((y / 256) as i16)).abs();
                distance < rules.general.lightning_separation
            });
        if map_cell_in_bounds(playfield_bounds, playfield_size_height, cell) && !too_close {
            create_cloud_bolt_on(
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                ore_growth_config,
                ore_growth_state,
                session,
                rng,
                native_unique_ids_slot,
                lifecycle_test_events,
                sounds,
                projectiles,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                lightning_storm,
                alpha_shapes,
                rules,
                slot,
                cell,
            );
            return;
        }
    }
}

/// What the storm reads of a Map lookup's cell, the real one or the shared
/// dummy off the map: MapCoords (`+0x24`), Level (`+0x11B`) and the bridge
/// bit (`+0x140 & 0x100`).
struct StormCell {
    coords: (i16, i16),
    level: i32,
    bridge: bool,
    real: bool,
}

impl StormCell {
    fn of(cell: &CellRef<'_>) -> Self {
        let (coords, real) = match cell {
            CellRef::Real(cell) => ((cell.rx as i16, cell.ry as i16), true),
            CellRef::Dummy { cell } => {
                let (x, y) = cell.snapshot().coord;
                ((x as i16, y as i16), false)
            }
        };
        Self {
            coords,
            level: i32::from(cell.signed_level()),
            bridge: cell.bridge_flags_0x1180() & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                != 0,
            real,
        }
    }

    fn surface_z(
        &self,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        ground: i32,
    ) -> i32 {
        if !self.bridge {
            return ground;
        }
        let deck = self
            .real
            .then(|| {
                terrain?
                    .corrected_high_bridge_deck_level((self.coords.0 as u16, self.coords.1 as u16))
            })
            .flatten();
        deck.map_or_else(
            || ground.wrapping_add(BRIDGE_DECK_HEIGHT_LEPTONS),
            |level| i32::from(level) * GROUND_LEVEL_HEIGHT_LEPTONS,
        )
    }

    /// The cell's centre at `z` (`(coord << 8) + 0x80` on both axes).
    fn centre(&self, z: i32) -> [i32; 3] {
        [
            i32::from(self.coords.0) * 256 + 128,
            i32::from(self.coords.1) * 256 + 128,
            z,
        ]
    }
}

/// `LightningStorm::CreateCloudBolt @ 0x0053A140` for `cell` (looked up by
/// `MapClass::operator[] @ 0x005657A0`): the cloud's coordinate is the cell's
/// centre at its Level's height, the bridge height if the cell carries one,
/// and the first `WeatherConBolts=` image's half height through
/// [`crate::util::lepton::native_pixel_height_leptons`] (`0x006D2120`). A
/// Scenario draw picks the `WeatherConClouds=` type (`Random() % count`,
/// `0x0053A1F5`), which is constructed there with the row `(0, 1, 0x600, 0,
/// 0)` and listed as manifesting and present. (The coordinate is compared with
/// the zero coordinate `0x00A9FA30` first, which a cell centre never is.)
pub(crate) fn create_cloud_bolt(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    cell: (i16, i16),
) {
    let slot = lightning_storm.action_slot(&*interner, rules);
    create_cloud_bolt_on(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        lightning_storm,
        alpha_shapes,
        rules,
        slot,
        cell,
    );
}

/// [`create_cloud_bolt`] for the instance at `slot`.
fn create_cloud_bolt_on(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &mut crate::sim::superweapon::lightning_storm::LightningStorm,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    slot: usize,
    cell: (i16, i16),
) {
    if rules.ares_form()
        && let Some(storm) = ares::storm_at(&*interner, &*lightning_storm, rules, slot)
    {
        ares::create_cloud_bolt(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            lightning_storm,
            alpha_shapes,
            rules,
            slot,
            storm,
            cell,
        );
        return;
    }
    let target = StormCell::of(&get_cellclass_fallback(
        resolved_terrain.as_ref(),
        i32::from(cell.0),
        i32::from(cell.1),
    ));
    let general = &rules.general;
    let image_height = general
        .weather_con_bolts
        .first()
        .and_then(|bolt| rules.art().anim_runtime_config(bolt))
        .and_then(|config| config.raw_shp_height)
        .unwrap_or(0);
    let ground = target.level.wrapping_mul(GROUND_LEVEL_HEIGHT_LEPTONS);
    let z = target
        .surface_z(resolved_terrain.as_ref(), ground)
        .wrapping_add(crate::util::lepton::native_pixel_height_leptons(
            image_height / 2,
        ));
    let coords = [
        i32::from(cell.0) * 256 + 128,
        i32::from(cell.1) * 256 + 128,
        z,
    ];
    let clouds = &general.weather_con_clouds;
    if clouds.is_empty() {
        return;
    }
    let pick = rng.next_u32() % clouds.len() as u32;
    if let Some(anim) = super::spawn_super_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        &clouds[pick as usize],
        coords,
    ) {
        let storm = lightning_storm.instance_mut(slot);
        storm.clouds_manifesting.push(anim);
        storm.clouds_present.push(anim);
    }
}

/// `LightningStorm::GroundStrike @ 0x0053A300` at a cloud's coordinate, on the
/// cell `MapClass::GetCellAt @ 0x00565730` finds there:
/// 1. a Scenario draw picks the `WeatherConBolts=` type (`Random() % count`),
///    constructed at the cell's `Get_Center_Coords @ 0x00480A30` (its centre
///    at the floor height `0x0047B3A0` gives, no bridge term) with the row
///    `(0, 1, 0x600, 0, 0)`;
/// 2. the strike coordinate is the cell's centre at its Level's height plus
///    the bridge height if the cell carries one (`0x0053A3E7..0x0053A445`);
/// 3. a nonempty `LightningSounds=` draws one cue played there (`Random() %
///    count`, `VocClass::PlayAt @ 0x007509E0`);
/// 4. `SelectAnim @ 0x0048A4F0` (`LightningDamage=`, `LightningWarhead=`, the
///    cell's land) gives `WeatherConBoltExplosion=`, constructed with the
///    combat explosion row `(0, 1, 0x2600, -15, 0)`;
/// 5. the flash `0x0048A620` (not forced) and `Apply_area_damage @
///    0x00489280` with no source object and the storm's house;
/// 6. debris ([`debris_due`]): `RandomRanged(2, 4)` pieces, each a
///    `MetallicDebris=` type drawn by `RandomRanged(0, count - 1)` and
///    constructed at the strike coordinate with the row `(0, 1, 0x600, 0, 0)`.
///
/// Returns whether the area damage changed a bridge.
pub(crate) fn ground_strike(
    sim: &mut Simulation,
    rules: &RuleSet,
    slot: usize,
    overlay_registry: Option<&OverlayTypeRegistry>,
    [x, y, _]: [i32; 3],
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if rules.ares_form()
        && let Some(storm) = ares::storm_at(&sim.interner, &sim.lightning_storm, rules, slot)
    {
        return ares::ground_strike(sim, rules, overlay_registry, storm, [x, y], frame_effects);
    }
    let general = &rules.general;
    let (target, centre) = {
        let terrain = sim.map.resolved_terrain.as_ref();
        let cell = get_cellclass_fallback_leptons(terrain, x, y);
        let target = StormCell::of(&cell);
        let centre = match &cell {
            CellRef::Real(_) => crate::sim::projectile::cell_ground_coord(
                terrain,
                target.coords.0 as u16,
                target.coords.1 as u16,
            ),
            CellRef::Dummy { cell } => crate::sim::projectile::dummy_cell_ground_coord(cell),
        };
        (target, centre)
    };

    let bolts = &general.weather_con_bolts;
    if !bolts.is_empty() {
        let pick = sim.superweapon_rng().next_u32() % bolts.len() as u32;
        let _ = super::spawn_super_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            &bolts[pick as usize],
            [centre.x, centre.y, centre.z],
        );
    }

    let ground = target.level.wrapping_mul(GROUND_LEVEL_HEIGHT_LEPTONS);
    let strike = target.centre(target.surface_z(sim.map.resolved_terrain.as_ref(), ground));
    let sounds = &general.lightning_sounds;
    if !sounds.is_empty() {
        let pick = sim.superweapon_rng().next_u32() % sounds.len() as u32;
        let (rx, ry, sub_x, sub_y, _) = AnimWorldCoord {
            x: strike[0],
            y: strike[1],
            z: strike[2],
        }
        .to_cell_sub_z();
        sim.sound_events.emit(SimSoundEvent::VocAt {
            sound_id: rules.sound_name(&sounds[pick as usize]),
            audible_to: None,
            rx,
            ry,
            sub_x,
            sub_y,
            world_z_leptons: strike[2],
        });
    }

    let coordinate = ProjectileCoord::new(strike[0], strike[1], strike[2]);
    let warhead = rules.warhead(&general.lightning_warhead);
    if let Some(warhead) = warhead {
        let land = crate::sim::combat::detonation_anim::land_at(
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            coordinate,
        );
        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut sim.interner,
            &mut sim.scenario_rng,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &sim.lightning_storm,
            rules,
            warhead,
            general.lightning_damage,
            land,
            coordinate,
            coordinate,
            false,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.houses,
                &sim.effect_anims,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                rules,
                effect,
            );
        }
    }

    let before = StrikeCell::read(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        sim.map.resolved_terrain.as_ref(),
        &sim.map.shared_cell_dummy,
        &target,
        coordinate,
    );
    let mut bridge_changed = false;
    if let Some(warhead) = warhead {
        let warhead_ref = sim.interner.intern(&general.lightning_warhead);
        if crate::sim::combat::CombatLightRequest::phobos_flash_chance_passes(
            rules.phobos(),
            Some(warhead),
            &mut sim.main_rng,
        ) {
            sim.combat_light_requests
                .emit(crate::sim::combat::CombatLightRequest::Impact {
                    target_id: None,
                    damage: general.lightning_damage,
                    warhead_ref,
                    coord: coordinate,
                    force_create: false,
                    flags: 0,
                });
        }
        // The striking instance's house.
        let house = sim.lightning_storm.instance(slot).owner;
        bridge_changed = crate::sim::combat::world_receiver::apply_area_damage(
            sim,
            rules,
            overlay_registry,
            coordinate,
            general.lightning_damage,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, house, warhead_ref),
            frame_effects,
        )
        .bridge_state_changed;
    } else {
        log::warn!(
            "Lightning warhead '{}' not found in rules",
            general.lightning_warhead
        );
    }
    let after = {
        let cell = get_cellclass_fallback_leptons(sim.map.resolved_terrain.as_ref(), x, y);
        StrikeCell::read(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            &StormCell::of(&cell),
            coordinate,
        )
    };
    if !debris_due(&before, &after) {
        return bridge_changed;
    }

    let count = sim
        .superweapon_rng()
        .next_range_i32_inclusive(DEBRIS_COUNT.0, DEBRIS_COUNT.1);
    for _ in 0..count {
        let last = sim.metallic_debris().len() as i32 - 1;
        let pick = sim.superweapon_rng().next_range_i32_inclusive(0, last);
        let Some(&debris) = usize::try_from(pick)
            .ok()
            .and_then(|pick| sim.metallic_debris().get(pick))
        else {
            continue;
        };
        let _ = super::spawn_super_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            debris,
            strike,
        );
    }
    bridge_changed
}

/// What GroundStrike compares around its damage: the cell's first building
/// (`Look_up_building_in_cell @ 0x0047C520`), the object nearest its (0, 0)
/// point on the ground list (`CellClass::Find_Nearest_Object @ 0x0047C3D0`),
/// its Level and land (`+0xEC`), and whether that object is infantry
/// (WhatAmI 0xF). The dummy off the map holds no object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct StrikeCell {
    pub(super) building: Option<u64>,
    pub(super) nearest: Option<u64>,
    pub(super) nearest_is_infantry: bool,
    pub(super) level: i32,
    pub(super) land: i32,
}

impl StrikeCell {
    fn read(
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        shared_cell_dummy: &SharedCellDummy,
        cell: &StormCell,
        coordinate: ProjectileCoord,
    ) -> Self {
        let (building, nearest) = if cell.real {
            let at = (cell.coords.0 as u16, cell.coords.1 as u16);
            (
                occupancy.first_building_on_layer(at.0, at.1, MovementLayer::Ground),
                nearest_cell_object(occupancy, entities, at, MovementLayer::Ground, None),
            )
        } else {
            (None, None)
        };
        Self {
            building,
            nearest,
            nearest_is_infantry: nearest
                .and_then(|id| entities.get(id))
                .is_some_and(|object| {
                    object.category().is_infantry()
                }),
            level: cell.level,
            land: crate::sim::combat::detonation_anim::land_at(
                terrain,
                shared_cell_dummy,
                coordinate,
            ),
        }
    }
}

/// GroundStrike's debris test (`0x0053A513..0x0053A61B`): never when the
/// nearest object before the damage was infantry; otherwise when the damage
/// changed the cell's building, its nearest object or its Level, or when the
/// cell held neither before and its land is Road, Rock, Wall or Weeds.
pub(super) fn debris_due(before: &StrikeCell, after: &StrikeCell) -> bool {
    if before.nearest_is_infantry {
        return false;
    }
    let changed = after.building != before.building
        || after.nearest != before.nearest
        || after.level != before.level;
    changed
        || (before.building.is_none()
            && before.nearest.is_none()
            && DEBRIS_LANDS.contains(&before.land))
}

#[cfg(any(test, feature = "test-support"))]
impl LightningStorm {
    /// A storm raging over `cell` for `owner` with no end.
    pub fn raging_for_test(owner: InternedId, cell: (i16, i16)) -> Self {
        Self {
            active: true,
            owner: Some(owner),
            cell,
            ..Self::default()
        }
    }

    /// The globals as the oracle reads them: Active, TimeToEnd, Deferment,
    /// Duration, StartTime, Coords and Owner.
    pub(crate) fn for_test(
        active: bool,
        time_to_end: bool,
        deferment: i32,
        duration: i32,
        start_frame: i32,
        cell: (i16, i16),
        owner: Option<InternedId>,
    ) -> Self {
        Self {
            active,
            time_to_end,
            deferment,
            duration,
            start_frame,
            cell,
            owner,
            ..Self::default()
        }
    }

    pub fn globals_for_test(&self) -> (bool, bool, i32, i32, i32, (i16, i16), Option<InternedId>) {
        (
            self.active,
            self.time_to_end,
            self.deferment,
            self.duration,
            self.start_frame,
            self.cell,
            self.owner,
        )
    }

    pub(crate) fn clouds_for_test(&self) -> (&[AnimId], &[AnimId]) {
        (&self.clouds_present, &self.clouds_manifesting)
    }
    /// The extra storms beyond the retail globals.
    pub(crate) fn more_for_test(&self) -> &[LightningStorm] {
        &self.more
    }

    /// Install an additional concurrent storm instance for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn push_more_for_test(&mut self, storm: LightningStorm) {
        self.more.push(storm);
    }
}

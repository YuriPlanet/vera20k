//! Per-cell radiation field service: radiation sites spread an additive
//! linear-falloff level over a square of cells, step it back down on a
//! per-site countdown, and self-delete when their lifetime expires. Foot
//! units standing on irradiated cells take periodic damage through the
//! bound radiation type's `RadSiteWarhead=` warhead (applied during each
//! Foot AI, not here — this module owns the field, sites and their retained
//! light sources).
//!
//! With the Phobos switch on, each site carries its bound `[RadiationTypes]`
//! entry (`sim::combat::world_receiver` reads the weapon's `RadType=`), and
//! every per-site parameter — duration, decay cadence, light and the damage
//! warhead — resolves through that entry over the `[Radiation]` globals
//! ([`crate::rules::phobos_radiation::effective_radiation`]). Cell levels are
//! attributed per contributing site so the damage path can group a cell's
//! sites by type, as native `CellExt::RadLevels` does.
//!
//! Depends on `rules/` ([Radiation] constants), `map/resolved_terrain`
//! (cell ground height for 3D falloff distance) and `util/lepton`.
//!
//! ## Float exception
//! Cell levels retain native binary64 stores. The existing deterministic
//! integer x87 subset preserves the original PC53/chop operation and store
//! boundaries in falloff, accumulation and removal. This precision changes
//! gameplay: three stock DESO fields can leave a DOG at one HP instead of
//! killing it (`tools/spatial_oracle/radiation_overlap`). Site bookkeeping is
//! integer math; distance keeps its existing owner ([`cell_distance_leptons`]).

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::map::lighting::{self, LIGHT_CLAMP_MAX, LIGHT_UNIT, PointLight};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::phobos_radiation::{
    DEFAULT_RADIATION_TYPE, EffectiveRadiation, effective_radiation,
};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::timer::CdTimer;
use crate::util::native_x87::sqrt_approx_length;
use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering, MaskedX87Value, NativeF64Bits,
};

/// Ordered lighting update emitted when a radiation site activates, decays,
/// or expires. `source: Some(light)` activates or updates the site's light;
/// `source: None` retires it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadiationLightDelta {
    pub site: RadSiteId,
    pub center: (u16, u16),
    pub source: Option<PointLight>,
}

/// Leptons per cell edge (cell-center to cell-center step).
const LEPTONS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;

/// Fallback square bound when no terrain grid is loaded (headless tests):
/// the engine-native full grid extent.
const FALLBACK_BOUNDS: (u16, u16) = (
    crate::map::cell_index::CELL_ROW_STRIDE as u16,
    crate::map::cell_index::CELL_ROW_STRIDE as u16,
);

/// One radiation site. Sites are keyed by a stable identity, not by their
/// center: Phobos creates a second site at the same center when its spread,
/// bound radiation type or invoker differs, and each one keeps its own
/// lifetime and cell contributions. Retail merges any second detonation at a
/// center into the existing site, so a game with the Phobos switch off never
/// observes more than one.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct RadSiteId(u64);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadSite {
    /// Center cell.
    center: (u16, u16),
    /// Spread in whole cells (truncated warhead CellSpread); the affected
    /// square is (2·spread+1)² around the center. Fixed at creation — a merge
    /// does NOT update it even if the new weapon's warhead differs.
    spread: i32,
    /// Falloff radius in leptons = spread × 256 + 128.
    radius_leptons: i32,
    /// Site level at the last (re)activation. Constant between activations;
    /// the decay step recomputes per-cell falloff from this value.
    level: i32,
    /// Number of decay steps over the lifetime = duration / level_delay
    /// (integer division — 0 is possible for short-lived sites and makes the
    /// per-step amount unbounded; zero-over-zero cells retain a masked NaN).
    level_steps: i32,
    /// Total lifetime in frames = duration_multiple × level.
    duration: i32,
    /// Frames left. Decremented once per tick; the site self-deletes when it
    /// drops below 1. Stock leaves its center-keyed cell total in place and
    /// releases only the center marker; a Phobos site also erases its
    /// per-site cell contributions.
    remaining: i32,
    /// The level-decay countdown (`RadSiteClass+0x28`/`+0x30`), restarted
    /// with `RadLevelDelay=` at each activation and decay step
    /// (`RadSiteClass::AI @ 0x0065B80E`).
    level_timer: CdTimer,
    /// Independent source clock and retained output, owned by this site.
    /// A before-AI activation decrements lifetime on its creation frame but
    /// does not advance this timer. Load restarts both decay clocks at zero
    /// duration; rendering never advances them.
    light: RadiationLight,
    /// Phobos `RadSiteExt::Type`: the bound `[RadiationTypes]` entry's
    /// canonical name, or the requested name of an unlisted type native
    /// `FindOrAllocate` created, resolved from the detonating weapon's
    /// `RadType=`. `None` when the runtime Phobos switch is off. A site
    /// restored from a stock save has none either until a Phobos game's load
    /// binds it to the default entry
    /// ([`RadiationState::adopt_stock_fields_for_phobos`]).
    rad_type: Option<String>,
    /// Phobos `RadHasOwner`: the house the detonating round belonged to,
    /// kept only when the bound type asks for it. The site's damage then
    /// carries that house, so the native alliance and credit rules apply.
    #[serde(default)]
    firing_house: Option<InternedId>,
    /// Phobos `RadHasInvoker`: the detonating round's firer, kept under the
    /// same rule. Native passes it as `ReceiveDamage`'s source object.
    #[serde(default)]
    invoker: Option<u64>,
    /// Stable creation identity, last so a center-keyed retail save can be
    /// read without one and receive a fresh identity on conversion.
    #[serde(default)]
    id: RadSiteId,
}

impl RadSite {
    #[cfg(any(test, feature = "test-support"))]
    pub fn center_for_test(&self) -> (u16, u16) {
        self.center
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn radius_leptons_for_test(&self) -> i32 {
        self.radius_leptons
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn level_for_test(&self) -> i32 {
        self.level
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn level_steps_for_test(&self) -> i32 {
        self.level_steps
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn duration_for_test(&self) -> i32 {
        self.duration
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn remaining_for_test(&self) -> i32 {
        self.remaining
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn level_timer_for_test(&self) -> CdTimer {
        self.level_timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn light_timer_for_test(&self) -> CdTimer {
        self.light.timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn light_base_tint_for_test(&self) -> [i32; 3] {
        self.light.base_tint
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn light_decrement_for_test(&self) -> i32 {
        self.light.decrement
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn start_light_timer_for_test(&mut self, start_frame: i32, duration: i32) {
        self.light.timer.start(start_frame, duration);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn add_radius_leptons_for_test(&mut self, delta: i32) {
        self.radius_leptons += delta;
    }
}

impl RadSite {
    pub const fn id(&self) -> RadSiteId {
        self.id
    }

    pub const fn center(&self) -> (u16, u16) {
        self.center
    }

    pub const fn spread(&self) -> i32 {
        self.spread
    }

    pub const fn radius_leptons(&self) -> i32 {
        self.radius_leptons
    }

    pub const fn level(&self) -> i32 {
        self.level
    }

    pub const fn level_steps(&self) -> i32 {
        self.level_steps
    }

    pub const fn duration(&self) -> i32 {
        self.duration
    }

    pub const fn remaining(&self) -> i32 {
        self.remaining
    }

    pub const fn level_timer(&self) -> CdTimer {
        self.level_timer
    }

    /// The kept firing house, for the site's damage call.
    pub const fn firing_house(&self) -> Option<InternedId> {
        self.firing_house
    }

    /// The kept invoker object, for the site's damage call.
    pub const fn invoker(&self) -> Option<u64> {
        self.invoker
    }

    /// Current source parameters, without deriving age from the lifetime.
    /// Callers receive a value; the site remains the sole mutation owner.
    pub fn light_source(&self) -> Option<PointLight> {
        self.light.source.clone()
    }

    /// The bound `[RadiationTypes]` entry's canonical name. `None` means the
    /// game's Phobos switch is off (or a legacy fixture); the site then uses
    /// the `[Radiation]` globals.
    pub fn rad_type(&self) -> Option<&str> {
        self.rad_type.as_deref()
    }

    fn activate_light(
        &mut self,
        frame: u32,
        theater: &str,
        effective: &EffectiveRadiation,
        ares: bool,
        phobos: bool,
    ) -> bool {
        let light = &mut self.light;
        light.timer = CdTimer::started(frame as i32, effective.light_delay);
        if self.duration < 1 {
            return light.source.take().is_some();
        }
        // Retain the rules owner's SimFixed factors. Wide integer scaling
        // truncates toward zero without float work in a simulation update.
        // Native uses doubles; arbitrary factor quantization remains outside
        // the stock source controls in radiation_light_lifecycle.json.
        let scaled = |value: i32, factor: crate::util::fixed_math::SimFixed| {
            (i64::from(value) * i64::from(factor.to_bits()) / 65_536)
                .clamp(i64::from(i32::MIN), i64::from(LIGHT_CLAMP_MAX)) as i32
        };
        let intensity = scaled(self.level, effective.light_factor);
        // Retail `RadSite65B5EA..65B684` substitutes signed -128 for red and
        // blue when `Scenario+1258 == SNOW1`, so the theater decides which
        // channels a retail field uses. Phobos never reaches that code: it
        // replaces the whole activation with `RadSiteExt::CreateLight`, which
        // tints from the bound type's `RadColor` alone (all three channels,
        // clamped at 2000) with no theater test anywhere in `Ext/RadSite`.
        // The runtime switches decide which owner runs. Ares removes the
        // snow test outright: RadSiteClass_Radiate_UnhardcodeSnow (hook
        // `0x65B5FB` -> `0x10056DB0`) always resumes at `0x65B604`, past
        // the substitution, so an amber `RadColor=200,100,0` stays amber
        // on snow maps.
        let channels = if !phobos
            && !ares
            && crate::rules::object_image::ImageTheater::from_name(theater)
                == crate::rules::object_image::ImageTheater::Snow
        {
            [-128, i32::from(effective.color.1), -128]
        } else {
            [effective.color.0, effective.color.1, effective.color.2].map(i32::from)
        };
        light.base_tint =
            channels.map(|channel| scaled(channel * LIGHT_UNIT / 255, effective.tint_factor));
        // `CreateLight` computes `IntensitySteps = duration / lightDelay` and
        // leaves `IntensityDecrement` at zero when that step count is zero.
        let steps = self.duration / effective.light_delay.max(1);
        light.decrement = if steps == 0 { 0 } else { intensity / steps };
        match &mut light.source {
            Some(source) => source.update_parameters(intensity, light.base_tint),
            None => {
                light.source = Some(lighting::radiation_point_light(
                    self.center.0,
                    self.center.1,
                    self.radius_leptons,
                    intensity,
                    light.base_tint,
                ));
                true
            }
        }
    }

    pub fn hash_into(&self, hasher: &mut impl Hasher) {
        self.id.hash(hasher);
        self.center.hash(hasher);
        self.spread.hash(hasher);
        self.radius_leptons.hash(hasher);
        self.level.hash(hasher);
        self.level_steps.hash(hasher);
        self.duration.hash(hasher);
        self.remaining.hash(hasher);
        self.level_timer.start_frame().hash(hasher);
        self.level_timer.duration().hash(hasher);
        self.light.hash(hasher);
        self.rad_type.hash(hasher);
        self.firing_house.hash(hasher);
        self.invoker.hash(hasher);
    }
}

/// RadSite65B580/65B800 and its retained LightSource. These integer outputs
/// are independent of viewer/detail settings and persist with the site.
#[derive(Debug, Clone, Default, Hash, Serialize, Deserialize)]
struct RadiationLight {
    timer: CdTimer,
    base_tint: [i32; 3],
    decrement: i32,
    source: Option<PointLight>,
}

impl RadiationLight {
    fn advance(
        &mut self,
        frame: u32,
        remaining: i32,
        duration: i32,
        effective: &EffectiveRadiation,
    ) -> bool {
        if !self.timer.expired(frame as i32) {
            return false;
        }
        self.timer.start(frame as i32, effective.light_delay);
        let Some(source) = &mut self.source else {
            return false;
        };
        //65B871..65B8A4: remaining was already decremented by this AI.
        source.update_parameters(
            source.intensity.wrapping_sub(self.decrement),
            fade_rad_tint(self.base_tint, remaining, duration),
        )
    }
}

///65B874..65B898: three low-dword IMULs followed by signed IDIV. A wide
/// product changes long-lived stacked sources; native overflow/sign controls
/// in radiation_light_lifecycle.json exercise this exact shared operation.
pub fn fade_rad_tint(base: [i32; 3], remaining: i32, duration: i32) -> [i32; 3] {
    // A malformed type can make the lifetime zero; native's IDIV would fault,
    // but outside data must never stop the game. A zero lifetime has no
    // remaining fraction to tint with.
    if duration == 0 {
        return [0; 3];
    }
    base.map(|channel| channel.wrapping_mul(remaining) / duration)
}

/// Resolve a detonating weapon's `RadType=` to the bound catalog entry's
/// canonical name. Absent and empty names bind the default `Radiation` entry;
/// an unlisted name is a real type of its own, because native
/// `Valueable<RadTypeClass*>::Read<true>` calls `FindOrAllocate`, not `Find`
/// (`Utilities/TemplateDef.h`, `detail::read<T, true>`). It has the global
/// parameters but stays distinct when fields merge. `None` means the game's
/// Phobos switch is off, where every site uses the globals.
fn bound_radiation_type(rules: &RuleSet, requested: Option<&str>) -> Option<String> {
    if !rules.phobos() {
        return None;
    }
    let requested = requested.filter(|name| !name.is_empty());
    match requested {
        Some(name) if name.len() > crate::rules::phobos_radiation::NAME_PAYLOAD_BYTES => {
            // Native compares the full incoming key before storing Name[32];
            // a name longer than the stored payload is a distinct type even
            // when its prefix matches a listed entry.
            Some(name.to_owned())
        }
        Some(name) => Some(rules.radiation.radiation_types.entry(name).map_or_else(
            // A distinct `FindOrAllocate` type: keep the full request
            // as its identity. Native stores only `Name[32]`, but the
            // pointer remains distinct from any listed entry whose
            // stored name happens to share that prefix.
            || name.to_owned(),
            |entry| entry.name().to_owned(),
        )),
        None => Some(
            rules
                .radiation
                .radiation_types
                .entry(DEFAULT_RADIATION_TYPE)
                .map_or_else(
                    || DEFAULT_RADIATION_TYPE.to_owned(),
                    |entry| entry.name().to_owned(),
                ),
        ),
    }
}

/// The canonical catalog entry a live site belongs to. A site restored from a
/// center-keyed save has no stored name; native attaches the default
/// `Radiation` entry to it, so comparisons must not treat `None` as a distinct
/// type from an explicitly bound default. An unlisted name is its own type; it
/// has no catalog string to borrow, so that case carries the name. A request
/// longer than native's `Name[32]` also keeps its full spelling, because native
/// compared the full key when it allocated the pointer.
pub fn site_radiation_type_name<'a>(
    rules: &'a RuleSet,
    site: &RadSite,
) -> std::borrow::Cow<'a, str> {
    use std::borrow::Cow;
    let Some(raw) = site.rad_type() else {
        return Cow::Borrowed(DEFAULT_RADIATION_TYPE);
    };
    if raw.is_empty() {
        return Cow::Borrowed(DEFAULT_RADIATION_TYPE);
    }
    if raw.len() > crate::rules::phobos_radiation::NAME_PAYLOAD_BYTES {
        // The stored `Name[32]` cannot distinguish this request from a
        // shorter listed name sharing its prefix, but native's
        // `FindOrAllocate` compared the full key. Keep the full spelling as
        // the site identity so those two sites stay independent.
        return Cow::Owned(raw.to_owned());
    }
    rules.radiation.radiation_types.entry(raw).map_or_else(
        || Cow::Owned(raw.to_owned()),
        |entry| Cow::Borrowed(entry.name()),
    )
}

/// CellClass::GetRadLevel @ 0x00487CB0: cap the stored level for damage,
/// retaining the stored operand on less-than or unordered, then Math::ftol.
pub fn clamp_level(level: f64, level_max: i32) -> i32 {
    let level = X87::load_f64(NativeF64Bits::from_bits(level.to_bits()));
    let max = X87::load_i32(level_max);
    let clamped = match X87::compare(level, max) {
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered => level,
        MaskedX87Ordering::Equal | MaskedX87Ordering::Greater => max,
    };
    X87::ftol_i32_low_masked(clamped)
}

// CellClass::RadLevel_Increase/Decrease @ 0x00487CE0/0x00487D00 mutate
// one retained F0 total, including each operation's binary64 store. Stock
// keeps that total verbatim. Phobos replaces these with
// CellExt::RadLevels contributions attributed by site, so the Phobos path
// keeps a second, per-site map. The two are disjoint: a stock game only
// writes `cells`, a Phobos game only writes `site_cells`.
type CellRadiation = BTreeMap<RadSiteId, i32>;
type RadCells = BTreeMap<(u16, u16), f64>;
type RadSiteCells = BTreeMap<(u16, u16), CellRadiation>;

/// CellExt's summed level is a native `int`; wrap like the C++ addition so a
/// crowded cell cannot panic a debug build.
fn site_level_sum(levels: &CellRadiation) -> i32 {
    levels.values().copied().fold(0, i32::wrapping_add)
}

/// The per-cell radiation field + site registry. Persisted and state-hashed.
#[derive(Debug, Clone, Default)]
pub struct RadiationState {
    /// Sparse retained CellClass F0 totals for stock play.
    /// Exactly positive-zero entries are omitted; negative results clamp to 0.
    cells: RadCells,
    /// Sparse retained Phobos CellExt::RadLevels contributions, keyed by the
    /// site that wrote them. Site ids allocate in creation order, so this
    /// ordered map iterates in the same append order as native's vector
    /// `CellExt::RadLevels`. `serde(default)` accepts a stock save.
    site_cells: RadSiteCells,
    /// Sites by stable identity. A stock game has at most one per center;
    /// Phobos keeps one per distinct (center, spread, type, invoker) field.
    sites: BTreeMap<RadSiteId, RadSite>,
    /// RadSiteClass ctor65B27E appends to the process vector; Logic55B5D2
    /// visits it backwards. A merge retains its slot, and dtor65B36A removes
    /// it without reordering survivors. This order affects rounded subtraction.
    creation_order: Vec<RadSiteId>,
    /// Next site identity. Serde-defaulted for state assembled by a test or
    /// an older in-memory fixture.
    next_site_id: u64,
    /// VERA-only monotonic counter bumped whenever a detonation creates or
    /// merges a radiation site. Never serialized or hashed.
    generation: u64,
}

impl RadiationState {
    #[cfg(any(test, feature = "test-support"))]
    pub fn site_mut_for_test(&mut self, id: RadSiteId) -> Option<&mut RadSite> {
        self.sites.get_mut(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn creation_order_mut_for_test(&mut self) -> &mut Vec<RadSiteId> {
        &mut self.creation_order
    }
}

/// The wire form keeps retail's center-keyed `sites`/`creation_order` in their
/// old positions, then appends the Phobos identity-keyed registries. An older
/// save therefore decodes its stock sites unchanged; the conversion below
/// gives each one an identity. A stock writer leaves the identity maps empty,
/// so its own saves stay readable by that shape too.
#[derive(Serialize, Deserialize)]
struct RadiationStateWire {
    cells: RadCells,
    #[serde(rename = "sites")]
    legacy_sites: BTreeMap<(u16, u16), RadSite>,
    #[serde(rename = "creation_order")]
    legacy_order: Vec<(u16, u16)>,
    #[serde(default)]
    site_cells: RadSiteCells,
    #[serde(default)]
    sites_by_id: BTreeMap<RadSiteId, RadSite>,
    #[serde(default)]
    creation_order_by_id: Vec<RadSiteId>,
    #[serde(default = "default_next_site_id")]
    next_site_id: u64,
}

/// The writing half of [`RadiationStateWire`], borrowing the live maps. Its
/// serde name matches the reading type so one `PreviousLayout` entry elides
/// the same appended fields in both directions.
#[derive(Serialize)]
#[serde(rename = "RadiationStateWire")]
struct RadiationStateWireRef<'a> {
    cells: &'a RadCells,
    #[serde(rename = "sites")]
    legacy_sites: BTreeMap<(u16, u16), &'a RadSite>,
    #[serde(rename = "creation_order")]
    legacy_order: Vec<(u16, u16)>,
    site_cells: &'a RadSiteCells,
    sites_by_id: &'a BTreeMap<RadSiteId, RadSite>,
    creation_order_by_id: &'a [RadSiteId],
    next_site_id: u64,
}

impl Serialize for RadiationState {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let phobos =
            !self.site_cells.is_empty() || self.sites.values().any(|site| site.rad_type.is_some());
        let mut legacy_sites = BTreeMap::new();
        let mut legacy_order = Vec::new();
        if !phobos {
            for id in &self.creation_order {
                let Some(site) = self.sites.get(id) else {
                    continue;
                };
                if legacy_sites.insert(site.center, site).is_none() {
                    legacy_order.push(site.center);
                }
            }
            for site in self.sites.values() {
                // A stock world restores its order from `creation_order`; a
                // site some test inserted without one still must be saved.
                if legacy_sites.insert(site.center, site).is_none() {
                    legacy_order.push(site.center);
                }
            }
        }
        let empty_sites = BTreeMap::new();
        RadiationStateWireRef {
            cells: &self.cells,
            legacy_sites,
            legacy_order,
            site_cells: &self.site_cells,
            sites_by_id: if phobos { &self.sites } else { &empty_sites },
            creation_order_by_id: if phobos { &self.creation_order } else { &[] },
            next_site_id: self.next_site_id,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for RadiationState {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = RadiationStateWire::deserialize(deserializer)?;
        // Layout tracing supplies made-up values; converting them would give
        // every site the same synthetic identity.
        if crate::util::save_codec::layout::describing() {
            return Ok(Self::default());
        }
        Ok(Self::from_wire(wire))
    }
}

impl RadiationState {
    fn allocate_loaded_site_id(
        next_site_id: &mut u64,
        sites: &BTreeMap<RadSiteId, RadSite>,
    ) -> RadSiteId {
        loop {
            let id = RadSiteId((*next_site_id).max(1));
            *next_site_id = next_site_id.wrapping_add(1).max(1);
            if !sites.contains_key(&id) {
                return id;
            }
        }
    }

    fn from_wire(wire: RadiationStateWire) -> Self {
        let mut sites = wire.sites_by_id;
        let mut creation_order = wire.creation_order_by_id;
        // A converted retail save has no stored identities; number its sites
        // from one in creation order so the converted world matches the one
        // that wrote it. A save from this writer carries the identities and
        // the allocator's next value, including IDs retired before the save.
        let legacy_has_ids = wire
            .legacy_sites
            .values()
            .any(|site| site.id != RadSiteId::default());
        let mut next_site_id =
            if legacy_has_ids || !sites.is_empty() || wire.legacy_sites.is_empty() {
                wire.next_site_id
            } else {
                1
            };
        let mut legacy_sites = wire.legacy_sites;
        for center in wire.legacy_order {
            if let Some(mut site) = legacy_sites.remove(&center) {
                let id = if site.id != RadSiteId::default() && !sites.contains_key(&site.id) {
                    site.id
                } else {
                    RadiationState::allocate_loaded_site_id(&mut next_site_id, &sites)
                };
                site.id = id;
                sites.insert(id, site);
                creation_order.push(id);
            }
        }
        for center in legacy_sites.keys().copied().collect::<Vec<_>>() {
            if let Some(mut site) = legacy_sites.remove(&center) {
                let id = if site.id != RadSiteId::default() && !sites.contains_key(&site.id) {
                    site.id
                } else {
                    RadiationState::allocate_loaded_site_id(&mut next_site_id, &sites)
                };
                site.id = id;
                sites.insert(id, site);
                creation_order.push(id);
            }
        }
        // The map key is the identity every lookup uses; a wire whose embedded
        // `RadSite.id` disagrees must not make hashes or save/load diverge.
        for (id, site) in sites.iter_mut() {
            site.id = *id;
        }
        let mut seen = std::collections::BTreeSet::new();
        creation_order.retain(|id| sites.contains_key(id) && seen.insert(*id));
        // A malformed or hand-built wire can list sites without an update
        // slot. Native's process vector owns every live site, so append the
        // missing identities instead of leaving `sites_in_update_order` to
        // panic on them.
        for id in sites.keys() {
            if seen.insert(*id) {
                creation_order.push(*id);
            }
        }
        if !sites.is_empty() {
            let max_id = sites.keys().map(|id| id.0).max().unwrap_or(0);
            next_site_id = next_site_id.max(max_id.wrapping_add(1)).max(1);
        }
        Self {
            cells: wire.cells,
            site_cells: wire.site_cells,
            sites,
            creation_order,
            next_site_id,
            generation: 0,
        }
    }
}

const fn default_next_site_id() -> u64 {
    0
}

/// A weapon detonation that emits radiation, recorded by the Bullet transaction and
/// folded into `RadiationState` the same tick.
#[derive(Debug, Clone)]
pub struct RadDetonation {
    pub rx: u16,
    pub ry: u16,
    /// Weapon `RadLevel=` (> 0, checked by the producer).
    pub rad_level: i32,
    /// Truncated warhead `CellSpread=` in whole cells.
    pub spread: i32,
    /// The detonating weapon's `RadType=` as written; the site resolves and
    /// retains the bound catalog entry's canonical name, or the requested
    /// name of an unlisted type. `None` binds the default `Radiation` type,
    /// and is the only value a game with the runtime Phobos switch off ever
    /// carries.
    pub rad_type: Option<String>,
    /// The firing house the detonating round belonged to: the bullet's owner.
    /// Kept on the site only under the bound type's `RadHasOwner`.
    pub firing_house: Option<InternedId>,
    /// The detonating round's firer object. Kept only under `RadHasInvoker`.
    pub invoker: Option<u64>,
}

/// The distance a radiation site measures from its centre cell to a cell
/// (`RadSiteClass::GetRadLevelAt`, `SetCellRadLevels`,
/// `DecreaseCellRadLevels` and `DecayCellRadLevels` at `0x0065B93E`,
/// `0x0065BA6C`, `0x0065BC19`, `0x0065BDAC`): the centre's GetCoords
/// (`0x00486840`) less the cell's, as `(dx² + dz²) + dy²` through
/// `Sqrt_Approx` and `Math::ftol` ([`sqrt_approx_length`]). Both cells are
/// looked up before either is read (`0x0065B902`, `0x0065B913`, then vt+0x48
/// at `0x0065B925`, `0x0065B93B`), so with both off the map the one fallback
/// CellClass carries the second stamp for both.
fn cell_distance_leptons(
    terrain: Option<&ResolvedTerrainGrid>,
    centre: (u16, u16),
    cell: (u16, u16),
) -> i32 {
    let lookup = |(rx, ry): (u16, u16)| {
        crate::sim::sim_geo::get_cellclass_fallback(terrain, i32::from(rx), i32::from(ry))
    };
    let (from, to) = (lookup(centre), lookup(cell));
    let (from, to) = (from.get_coords(), to.get_coords());
    sqrt_approx_length([from.x - to.x, from.z - to.z, from.y - to.y])
}

/// Linear falloff contribution of `site` at `cell`:
/// `(radius − dist) / radius × level` when `dist <= radius`, else 0.
fn falloff_at(
    site: &RadSite,
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> MaskedX87Value {
    let dist = cell_distance_leptons(terrain, site.center, cell);
    let radius = site.radius_leptons;
    if dist <= radius {
        // 65BAE2..65BAEA / 65BC87..65BC8F / 65BE1A..65BE22.
        // Keep the register value: removal divides it again before storing.
        X87::mul(
            X87::div(
                X87::load_i32(radius.wrapping_sub(dist)),
                X87::load_i32(radius),
            ),
            X87::load_i32(site.level),
        )
    } else {
        X87::load_i32(0)
    }
}

/// Phobos `RadSiteClass_Radiate_Increase` (`0x0065BAC1`): the per-cell slot
/// starts at `int((radius − dist) / radius × level)`.
fn phobos_cell_level(
    site: &RadSite,
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> i32 {
    let radius = site.radius_leptons;
    if radius <= 0 {
        return 0;
    }
    let dist = cell_distance_leptons(terrain, site.center, cell);
    if dist > radius {
        return 0;
    }
    (((radius - dist) as f64 / radius as f64) * site.level as f64) as i32
}

/// Phobos' decrease/decay value (`0x0065BC6E`, `0x0065BE01`):
/// `int((radius − dist) / radius × level / LevelSteps × stepCount)`.
fn phobos_cell_step(
    site: &RadSite,
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
    steps: i32,
) -> i32 {
    let radius = site.radius_leptons;
    if radius <= 0 || site.level_steps <= 0 {
        return 0;
    }
    let dist = cell_distance_leptons(terrain, site.center, cell);
    if dist > radius {
        return 0;
    }
    (((radius - dist) as f64 / radius as f64) * site.level as f64 / site.level_steps as f64
        * steps as f64) as i32
}

/// Iterate the (2·spread+1)² square around the center, clamped to `bounds`.
fn for_each_square_cell(
    center: (u16, u16),
    spread: i32,
    bounds: (u16, u16),
    mut f: impl FnMut((u16, u16)),
) {
    let (cx, cy) = (center.0 as i32, center.1 as i32);
    // Clamp the square to the map before iterating. A malformed `CellSpread`
    // must not turn one detonation into a multi-billion-cell walk; native's
    // cell range enumerator only visits cells inside the map.
    let min_x = cx.saturating_sub(spread).max(0);
    let max_x = cx.saturating_add(spread).min(bounds.0 as i32 - 1);
    let min_y = cy.saturating_sub(spread).max(0);
    let max_y = cy.saturating_add(spread).min(bounds.1 as i32 - 1);
    if min_x > max_x || min_y > max_y {
        return;
    }
    for y in min_y..=max_y {
        for x in min_x..=max_x {
            f((x as u16, y as u16));
        }
    }
}

impl RadiationState {
    /// Original `RadSiteClass::Load @ 0x0065B3D0`: after AbstractLoad reads
    /// the saved body,65B3F7..65B40F restart both clocks at the loaded frame
    /// with duration0. Field levels, lifetime and LightSource members remain
    /// retained (LightSourceClass::Load @ 0x005550C0). No RNG or detach call.
    pub fn restart_timers_after_load(&mut self, frame: u32) {
        for site in self.sites.values_mut() {
            site.level_timer.start(frame as i32, 0);
            site.light.timer.start(frame as i32, 0);
        }
    }

    /// A save written before the Phobos radiation types were compiled in
    /// stores every field the stock way: a site without a bound type whose
    /// levels live in the CellClass totals. A Phobos game damages from and
    /// decays only the per-site `CellExt::RadLevels` slots, so such a field
    /// would neither hurt nor fade until it expired. When a Phobos game loads
    /// one, each untyped site binds the default type and takes the slots
    /// Phobos' level update writes for its remaining lifetime
    /// ([`phobos_cell_step`]); the stock totals, which no Phobos path reads,
    /// are dropped. A player load restarts the level clocks, so the first
    /// frame recomputes those slots; a custom-session continuation keeps its
    /// clock, and until the site's next level update its field can sit one
    /// step below the saved level, never above it. A game with the switch off
    /// keeps its stock field.
    pub fn adopt_stock_fields_for_phobos(
        &mut self,
        rules: &RuleSet,
        terrain: Option<&ResolvedTerrainGrid>,
    ) {
        if !rules.phobos() {
            return;
        }
        // A distance lookup that misses the map stamps the shared Dummy cell,
        // as native lookups do. This conversion is no native work, so it
        // leaves the Dummy as the load left it.
        let dummy = terrain.map(|terrain| {
            let dummy = terrain.shared_cell_dummy();
            let loaded = dummy.fork_query_identity();
            (dummy, loaded)
        });
        let bounds = terrain
            .map(|t| (t.width(), t.height()))
            .unwrap_or(FALLBACK_BOUNDS);
        let bound = bound_radiation_type(rules, None);
        let mut changed = !self.cells.is_empty();
        self.cells.clear();
        for site in self.sites.values_mut() {
            if site.rad_type.is_some() {
                continue;
            }
            site.rad_type = bound.clone();
            changed = true;
            let site: &RadSite = site;
            let cells = &mut self.site_cells;
            // A Phobos detonation that merged into the site before this
            // conversion existed already re-spread it into slots.
            let mut slotted = false;
            for_each_square_cell(site.center, site.spread, bounds, |cell| {
                slotted |= cells
                    .get(&cell)
                    .is_some_and(|sites| sites.contains_key(&site.id));
            });
            if slotted {
                continue;
            }
            let level_delay = effective_radiation(rules, site.rad_type.as_deref()).level_delay;
            let steps = site.remaining / level_delay.max(1);
            for_each_square_cell(site.center, site.spread, bounds, |cell| {
                let level = phobos_cell_step(site, terrain, cell, steps);
                set_site_cell_level(cells, cell, site.id, level);
            });
        }
        if let Some((dummy, loaded)) = dummy {
            dummy.adopt_prepared_load_state(&loaded);
        }
        if changed {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    /// A native component fixture supplies retained site words without
    /// claiming to have executed a detonation or field activation.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_retained_site_for_test(
        center: (u16, u16),
        level: i32,
        duration: i32,
        remaining: i32,
    ) -> Self {
        let id = RadSiteId(1);
        let site = RadSite {
            id,
            center,
            spread: 0,
            radius_leptons: 128,
            level,
            level_steps: 0,
            duration,
            remaining,
            level_timer: CdTimer::default(),
            light: RadiationLight::default(),
            rad_type: None,
            firing_house: None,
            invoker: None,
        };
        Self {
            creation_order: vec![id],
            sites: BTreeMap::from([(id, site)]),
            cells: BTreeMap::new(),
            site_cells: BTreeMap::new(),
            next_site_id: 2,
            generation: 0,
        }
    }

    /// Raw retained level of one cell (un-clamped, may exceed `RadLevelMax`).
    /// A Phobos cell sums its per-site slots; a stock cell is the native
    /// CellClass F0 total.
    pub fn cell_level(&self, cell: (u16, u16)) -> f64 {
        if let Some(levels) = self.site_cells.get(&cell) {
            return f64::from(site_level_sum(levels));
        }
        self.cells.get(&cell).copied().unwrap_or(0.0)
    }

    /// Per-site levels of one cell in site-ID (creation) order, the input the
    /// damage path groups by radiation type. Native `CellExt::RadLevels` is a
    /// `std::vector<RadLevel>` appended when each site activates, so this is
    /// the same order.
    pub fn cell_site_levels(
        &self,
        cell: (u16, u16),
    ) -> impl Iterator<Item = (RadSiteId, i32)> {
        self.site_cells
            .get(&cell)
            .into_iter()
            .flatten()
            .map(|(&site, &level)| (site, level))
    }

    /// The level a cell DAMAGES as: `trunc(min(level, RadLevelMax))`. The
    /// clamp caps damage only — the stored level itself is unbounded.
    /// Retail Foot AI consumes this total. Phobos instead groups per-site
    /// contributions by type and clamps each group through the same arithmetic.
    pub fn damaging_level(&self, cell: (u16, u16), level_max: i32) -> i32 {
        clamp_level(self.cell_level(cell), level_max)
    }

    /// The earliest site at a center. A Phobos game can hold more than one;
    /// [`Self::sites_at`] exposes all of them.
    pub fn site_at(&self, center: (u16, u16)) -> Option<&RadSite> {
        self.sites_at(center).next()
    }

    /// The level `InfantryClass_AIDeployment_CheckRad` (`0x005213B4`, a Phobos
    /// hook) reads for a deploy weapon: a site at the man's cell whose spread
    /// and bound type match that weapon. Retail reads its single center site;
    /// Phobos 2.0 matches `Spread == int(CellSpread)` and
    /// `RadTypeClass* == weapon RadType`. A missing match is level zero, which
    /// lets the deploy fire.
    ///
    /// Both read what is left of the site: Phobos' `GetRadLevel` is the
    /// original's `0x0065B510`, which stock's Guard check calls too. With
    /// Phobos but without Ares, where the hook compares it with a stray
    /// address, VERA reads the level the site started with instead, so the
    /// soldier waits for his own field to end there as well.
    pub fn deployment_site_level(
        &self,
        center: (u16, u16),
        spread: i32,
        rad_type: Option<&str>,
        rules: &RuleSet,
    ) -> i32 {
        if !rules.phobos() {
            return self.site_at(center).map_or(0, Self::current_site_level);
        }
        let bound = bound_radiation_type(rules, rad_type);
        // Native's `CellExt::RadSites` is populated only for a site's base
        // cell (`RadSiteExt::CreateInstance` pushes there), so the deploy
        // check sees sites centered on the infantry's cell, not every site
        // whose square covers it.
        self.sites_at(center)
            .find(|site| {
                site.spread == spread
                    && site_radiation_type_name(rules, site)
                        .as_ref()
                        .eq_ignore_ascii_case(bound.as_deref().unwrap_or(DEFAULT_RADIATION_TYPE))
            })
            .map_or(0, |site| {
                if rules.ares() {
                    Self::current_site_level(site)
                } else {
                    site.level
                }
            })
    }

    /// Every site centered at `cell`, in retained site-ID order. Fresh IDs
    /// are allocated in creation order; a save or migration can only reorder
    /// the two if it supplies IDs out of allocation order.
    pub fn sites_at(&self, center: (u16, u16)) -> impl Iterator<Item = &RadSite> {
        self.sites
            .values()
            .filter(move |site| site.center == center)
    }

    pub fn site(&self, id: RadSiteId) -> Option<&RadSite> {
        self.sites.get(&id)
    }

    /// The allocator's next identity: two otherwise equal worlds with
    /// different retired-ID histories still create different sites.
    pub const fn next_site_id(&self) -> u64 {
        self.next_site_id
    }

    /// The per-site CellExt contributions, which `iter_cells` intentionally
    /// collapses. State hashing needs the attribution itself: two cells with
    /// the same total but a different site split decay differently.
    pub fn hash_site_cells(&self, hasher: &mut impl Hasher) {
        for (cell, levels) in &self.site_cells {
            cell.hash(hasher);
            for (id, level) in levels {
                id.hash(hasher);
                level.hash(hasher);
            }
        }
    }

    pub fn sites(&self) -> impl Iterator<Item = &RadSite> {
        self.sites.values()
    }

    pub fn sites_in_update_order(&self) -> impl Iterator<Item = &RadSite> {
        self.creation_order.iter().rev().map(|id| {
            self.sites
                .get(id)
                .expect("radiation order must refer to a retained site")
        })
    }

    pub fn validate_site_order(&self) -> Result<(), &'static str> {
        let mut seen = std::collections::BTreeSet::new();
        for id in &self.creation_order {
            if !seen.insert(*id) {
                return Err("duplicate radiation site in update order");
            }
            if !self.sites.get(id).is_some_and(|site| site.id == *id) {
                return Err("radiation update order has no matching site");
            }
        }
        if seen.len() != self.sites.len() {
            return Err("radiation site is missing from update order");
        }
        Ok(())
    }

    /// Deterministic iteration over irradiated cells (sorted by coord), for
    /// state hashing and the render glow layer.
    pub fn iter_cells(&self) -> impl Iterator<Item = ((u16, u16), f64)> + '_ {
        let mut stock = self.cells.iter().peekable();
        let mut sites = self.site_cells.iter().peekable();
        std::iter::from_fn(move || match (stock.peek(), sites.peek()) {
            (Some((stock_cell, _value)), Some((site_cell, _levels))) => {
                match stock_cell.cmp(site_cell) {
                    std::cmp::Ordering::Less => {
                        let (&cell, &value) = stock.next()?;
                        Some((cell, value))
                    }
                    std::cmp::Ordering::Greater => {
                        let (&cell, levels) = sites.next()?;
                        Some((cell, f64::from(site_level_sum(levels))))
                    }
                    std::cmp::Ordering::Equal => {
                        stock.next();
                        let (&cell, levels) = sites.next()?;
                        Some((cell, f64::from(site_level_sum(levels))))
                    }
                }
            }
            (Some(_), None) => {
                let (&cell, &value) = stock.next()?;
                Some((cell, value))
            }
            (None, Some(_)) => {
                let (&cell, levels) = sites.next()?;
                Some((cell, f64::from(site_level_sum(levels))))
            }
            (None, None) => None,
        })
    }

    /// True when nothing is irradiated and no site is alive.
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.site_cells.is_empty() && self.sites.is_empty()
    }

    /// Monotonic counter bumped whenever a radiation detonation adds or merges
    /// a site. Used by the parallel pre-movement pass to invalidate precomputed
    /// sleep/steady plans even when other radiation sites already existed.
    #[inline]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// RadSite65B510, used by deployed Guard5213E7: signed wrapping integer
    /// `remaining × level / duration`, or zero for a nonpositive duration.
    /// Merge65B530 instead computes its old contribution in floating point.
    pub fn current_site_level(site: &RadSite) -> i32 {
        if site.duration < 1 {
            return 0;
        }
        site.remaining.wrapping_mul(site.level) / site.duration
    }

    /// Spread the site's full falloff into the field (runs at every
    /// (re)activation — a merge re-spreads with the new level). A stock game
    /// keeps one native CellClass total; Phobos keeps one slot per site.
    fn spread_site(
        &mut self,
        id: RadSiteId,
        terrain: Option<&ResolvedTerrainGrid>,
        phobos: bool,
        level_max: i32,
    ) {
        let Some(site) = self.sites.get(&id) else {
            return;
        };
        let bounds = terrain
            .map(|t| (t.width(), t.height()))
            .unwrap_or(FALLBACK_BOUNDS);
        if phobos {
            let stock_cells = &mut self.cells;
            let cells = &mut self.site_cells;
            for_each_square_cell(site.center, site.spread, bounds, |cell| {
                // A stock total from a converted save is not a Phobos input;
                // drop it as soon as this site claims the cell.
                stock_cells.remove(&cell);
                let level = phobos_cell_level(&site, terrain, cell);
                grow_site_cell(cells, cell, id, level, level_max);
            });
        } else {
            let cells = &mut self.cells;
            for_each_square_cell(site.center, site.spread, bounds, |cell| {
                let stored = X87::store_f64_masked_chop(falloff_at(&site, terrain, cell));
                add_cell(cells, cell, f64::from_bits(stored.bits()));
            });
        }
    }

    /// Remove the site's OUTSTANDING contribution before a merge: per cell,
    /// `(falloff / level_steps) × (remaining/level_delay + 1)` — the per-step
    /// decay amount times the decay steps the site still had ahead of it.
    /// The division and final store retain native masked zero-step behavior;
    /// ordinary stock DESO sites have five level steps.
    pub fn decrease_site_levels(
        &mut self,
        id: RadSiteId,
        terrain: Option<&ResolvedTerrainGrid>,
        effective: &EffectiveRadiation,
        phobos: bool,
    ) {
        let Some(site) = self.sites.get(&id) else {
            return;
        };
        let bounds = terrain
            .map(|t| (t.width(), t.height()))
            .unwrap_or(FALLBACK_BOUNDS);
        let level_delay = effective.level_delay.max(1);
        let steps_ahead = X87::load_i32((site.remaining / level_delay).wrapping_add(1));
        if phobos {
            let stock_cells = &mut self.cells;
            let cells = &mut self.site_cells;
            // Native Deactivate's own division at 0x65BB67 discards the
            // remainder and does not add the stock merge's extra step.
            let steps = site.remaining / level_delay;
            // Native Phobos never reads a CellClass F0 total. A stock total
            // retained by a converted save must not reappear when this site's
            // last per-site slot leaves the cell.
            for_each_square_cell(site.center, site.spread, bounds, |cell| {
                stock_cells.remove(&cell);
                let amount = phobos_cell_step(&site, terrain, cell, steps);
                sub_site_cell(cells, cell, id, amount);
            });
        } else {
            let cells = &mut self.cells;
            for_each_square_cell(site.center, site.spread, bounds, |cell| {
                let falloff = falloff_at(&site, terrain, cell);
                let amount = X87::mul(
                    X87::div(falloff, X87::load_i32(site.level_steps)),
                    steps_ahead,
                );
                sub_cell(
                    cells,
                    cell,
                    f64::from_bits(X87::store_f64_masked_chop(amount).bits()),
                );
            });
        }
    }

    /// (Re)arm the decay countdown and derive the per-lifetime step count.
    fn activate_site(
        &mut self,
        id: RadSiteId,
        frame: u32,
        theater: &str,
        effective: &EffectiveRadiation,
        ares: bool,
        phobos: bool,
    ) -> bool {
        if let Some(site) = self.sites.get_mut(&id) {
            site.level_steps = site.duration / effective.level_delay.max(1);
            site.level_timer = CdTimer::started(frame as i32, effective.level_delay);
            site.activate_light(frame, theater, effective, ares, phobos)
        } else {
            false
        }
    }

    /// Fold one radiation-emitting detonation into the field. Retail merges a
    /// second site at the same center; Phobos merges only when the existing
    /// site has the same spread, bound type and (when both are known) the same
    /// invoker, and otherwise creates an independent site at the same center.
    /// The site's light goes to `lights`, the simulation's one ordered
    /// lighting queue.
    /// NO-DIFF (GSI-04.21) — radiation really is the only live environmental hazard,
    /// and pass 1's neighbours are dead in gamemd rather than unported.
    /// `TreeFlammability` (`Rules+0x588`) and `IsFlammable`
    /// (`TerrainTypeClass+0x2B2`) are parsed and have ZERO live readers — verified
    /// by an instruction search over all 1.16M instructions — and
    /// `TerrainClass::Catch_Fire @ 0x0071C5B0` has only a vtable DATA xref. YR has
    /// no burning-cell state at all. `Sparky=` does have a consumer
    /// (`BuildingClass::ReceiveDamage @ 0x00442230`, spawning `DamageFireTypes`
    /// anims) but no stock warhead sets it — all 29 are `Sparky=no`.
    ///
    /// Animation damage belongs to `sim::anim_class`. Non-bouncing animations
    /// accumulate positive `Damage=` each frame. Stock building and bridge
    /// debris bounce and deal damage on contact or landing.
    pub fn apply_detonation(
        &mut self,
        det: RadDetonation,
        frame: u32,
        theater: &str,
        rules: &RuleSet,
        terrain: Option<&ResolvedTerrainGrid>,
        light_deltas: &mut Vec<RadiationLightDelta>,
    ) {
        let center = (det.rx, det.ry);
        // Native `0x469150` checks `MapClass::IsWithinUsableArea` and
        // `TryGetCellAt` before it creates a site. Reject a center outside the
        // map instead of consuming an id and clipping a square back inside.
        let bounds = terrain
            .map(|terrain| (terrain.width(), terrain.height()))
            .unwrap_or(FALLBACK_BOUNDS);
        if center.0 >= bounds.0 || center.1 >= bounds.1 {
            return;
        }
        let phobos = rules.phobos();
        // A fresh Phobos site binds the detonating weapon's `RadType=`,
        // resolved to a catalog entry's canonical name or, for an unlisted
        // name, the requested name of the type native `FindOrAllocate`
        // creates. Absent and empty names bind the default `Radiation` entry.
        // A stock game has no bound type: its catalog is present but must not
        // mark every site as Phobos, or a stock save would take the
        // identity-keyed wire layout.
        let bound = phobos
            .then(|| bound_radiation_type(rules, det.rad_type.as_deref()))
            .flatten();
        // Phobos `BulletExt::ApplyRadiationToCell` merges only a site at the
        // same center whose spread and type match and whose retained invoker
        // is absent or equals the detonating round's owner. Retail's
        // `BulletClass::DetonateAtCoord` merges any site at the center.
        let merge = self
            .sites
            .values()
            .find(|site| {
                site.center == center
                    && (!phobos
                        || (site.spread == det.spread
                            && site_radiation_type_name(rules, site)
                                .as_ref()
                                .eq_ignore_ascii_case(
                                    bound.as_deref().unwrap_or(DEFAULT_RADIATION_TYPE),
                                )
                            && match (site.invoker, det.invoker) {
                                (Some(site_invoker), Some(det_invoker)) => {
                                    site_invoker == det_invoker
                                }
                                _ => true,
                            }))
            })
            .map(|site| site.id);
        let effective = merge.and_then(|id| self.sites.get(&id)).map_or_else(
            || effective_radiation(rules, bound.as_deref()),
            |site| effective_radiation(rules, site.rad_type.as_deref()),
        );
        let merged = merge.and_then(|id| {
            let site = self.sites.get(&id)?;
            // Retail Merge65B534..65B541 computes the retained level in
            // floating point. Phobos replaces it with `RadSiteExt::Add`'s
            // signed integer `level × time_left / duration`.
            let current = if phobos {
                site.level
                    .wrapping_mul(site.remaining)
                    .checked_div(site.duration)
                    .unwrap_or(0)
            } else {
                X87::ftol_i32_low_masked(X87::div(
                    X87::mul(X87::load_i32(site.level), X87::load_i32(site.remaining)),
                    X87::load_i32(site.duration),
                ))
            };
            // Phobos `BulletExt::ApplyRadiationToCell` passes
            // `min(radLevel, LevelMax - GetRadLevel())` to `RadSiteExt::Add`.
            // `GetRadLevel` is 65B510, what is left of the site, so a faded
            // field is refreshed up to the cap. The signed subtraction is not
            // clamped: a site above a lowered `RadLevelMax` shrinks by the
            // next merge.
            // Fix Original Gameplay Bugs caps a stock merge at `RadLevelMax`
            // (#7085): repeated same-cell detonations, such as a deployed
            // Desolator force-firing its own cell every ROF or trigger Nukes
            // on one waypoint, stop growing the site's level and lifetime
            // without bound. The cap counts what is left of the old site, so
            // a faded field is still refreshed to full strength.
            let added = if phobos {
                let left = Self::current_site_level(site);
                det.rad_level.min(effective.level_max.wrapping_sub(left))
            } else if rules.general.fix_original_bugs {
                det.rad_level
                    .min(effective.level_max.saturating_sub(current).max(0))
            } else {
                det.rad_level
            };
            Some((id, current.wrapping_add(added)))
        });
        match merged {
            None => {
                // Retail SetRadLevel65B4F0 stores the supplied level without
                // a cap; Cell487CB0 caps damage only. Phobos' replacement
                // RadSiteExt::CreateInstance also caps the initial site level.
                let level = if phobos {
                    det.rad_level.min(effective.level_max)
                } else {
                    det.rad_level
                };
                let duration = effective.duration_multiple.wrapping_mul(level);
                // A site's bound type is the only input that changes every
                // one of its parameters, so record the resolved values once
                // per creation. Stock play binds no type and the line then
                // matches the `[Radiation]` globals.
                if phobos {
                    log::info!(
                        "radiation site ({}, {}) type={:?} level={} duration={} color={:?} \
                         level_factor={} light_factor={} tint_factor={}",
                        center.0,
                        center.1,
                        bound.as_deref().unwrap_or("<no catalog>"),
                        level,
                        duration,
                        effective.color,
                        effective.level_factor,
                        effective.light_factor.to_num::<f64>(),
                        effective.tint_factor.to_num::<f64>(),
                    );
                }
                let id = self.allocate_site_id();
                self.sites.insert(
                    id,
                    RadSite {
                        id,
                        center,
                        spread: det.spread,
                        radius_leptons: det
                            .spread
                            .saturating_mul(LEPTONS_PER_CELL)
                            .saturating_add(128),
                        level,
                        level_steps: 0,
                        duration,
                        remaining: duration,
                        level_timer: CdTimer::started(frame as i32, effective.level_delay),
                        light: RadiationLight::default(),
                        rad_type: bound,
                        // Phobos `CreateInstance` copies the owner and the
                        // invoker only when the bound type's flags ask for
                        // them; a merge keeps the existing site's copies.
                        firing_house: if phobos && effective.has_owner {
                            det.firing_house
                        } else {
                            None
                        },
                        invoker: if phobos && effective.has_invoker {
                            det.invoker
                        } else {
                            None
                        },
                    },
                );
                self.creation_order.push(id);
                self.activate_site(id, frame, theater, &effective, rules.ares(), phobos);
                self.spread_site(id, terrain, phobos, effective.level_max);
                let source = self.sites.get(&id).and_then(RadSite::light_source);
                light_deltas.push(RadiationLightDelta {
                    site: id,
                    center,
                    source,
                });
            }
            Some((id, merged)) => {
                if !rules.merged_radiation_keeps_old_levels() {
                    self.decrease_site_levels(id, terrain, &effective, phobos);
                }
                let site = self
                    .sites
                    .get_mut(&id)
                    .expect("site present in merge branch");
                site.level = merged;
                let duration = effective.duration_multiple.wrapping_mul(merged);
                site.duration = duration;
                site.remaining = duration;
                let light_changed =
                    self.activate_site(id, frame, theater, &effective, rules.ares(), phobos);
                self.spread_site(id, terrain, phobos, effective.level_max);
                // RadSite activation65B7CA/65B7E8 publishes source changes in
                // this interval, even if another change later returns to the
                // same inputs.
                let source = self.sites.get(&id).and_then(RadSite::light_source);
                if light_changed {
                    light_deltas.push(RadiationLightDelta {
                        site: id,
                        center,
                        source,
                    });
                }
            }
        }
        self.generation = self.generation.wrapping_add(1);
    }

    fn allocate_site_id(&mut self) -> RadSiteId {
        loop {
            let id = RadSiteId(self.next_site_id.max(1));
            self.next_site_id = id.0.wrapping_add(1).max(1);
            if !self.sites.contains_key(&id) {
                return id;
            }
        }
    }

    /// Per-tick site evolution: lifetime countdown, the periodic per-cell
    /// decay step, and site self-deletion. Stock leaves its center-keyed cell
    /// total behind and releases only the center registration; a Phobos site
    /// also erases its per-site cell slots. Each changed site light is appended
    /// to `light_deltas` in reverse-creation order.
    pub fn tick_decay(
        &mut self,
        frame: u32,
        rules: &RuleSet,
        terrain: Option<&ResolvedTerrainGrid>,
        light_deltas: &mut Vec<RadiationLightDelta>,
    ) {
        if self.sites.is_empty() {
            return;
        }
        // Logic55B5CD..55B5E7 walks RadSiteClass's vector backwards before
        // ordinary Logic objects. Deleting the current site preserves every
        // earlier slot; cloning the identities retains that same visit order.
        let ids: Vec<_> = self.creation_order.iter().rev().copied().collect();
        for id in ids {
            // Lifetime ticks down every frame, independent of the decay timer.
            let (expired, dead, level_delay) = {
                let Some(site) = self.sites.get_mut(&id) else {
                    continue;
                };
                site.remaining = site.remaining.wrapping_sub(1);
                let effective = effective_radiation(rules, site.rad_type.as_deref());
                (
                    site.level_timer.expired(frame as i32),
                    site.remaining < 1,
                    effective.level_delay,
                )
            };
            if expired {
                self.decay_step(id, terrain, rules.phobos(), level_delay);
                if let Some(site) = self.sites.get_mut(&id) {
                    let effective = effective_radiation(rules, site.rad_type.as_deref());
                    site.level_timer = CdTimer::started(frame as i32, effective.level_delay);
                }
            }
            if let Some(site) = self.sites.get_mut(&id) {
                let effective = effective_radiation(rules, site.rad_type.as_deref());
                if site
                    .light
                    .advance(frame, site.remaining, site.duration, &effective)
                {
                    light_deltas.push(RadiationLightDelta {
                        site: id,
                        center: site.center,
                        source: site.light_source(),
                    });
                }
            }
            if dead {
                let center = self.sites.get(&id).map_or((0, 0), RadSite::center);
                let spread = self.sites.get(&id).map_or(0, RadSite::spread);
                self.sites.remove(&id);
                self.creation_order.retain(|retained| *retained != id);
                // Phobos' RadSite dtor erases its CellExt::RadLevels slots;
                // stock's dtor clears only the center marker and leaves the
                // rounded residual level in the cell total. A converted save
                // can still hold both views, so drop the stock total over the
                // dead site's square as well instead of letting it resurrect.
                if rules.phobos() {
                    let bounds = terrain
                        .map(|terrain| (terrain.width(), terrain.height()))
                        .unwrap_or(FALLBACK_BOUNDS);
                    for_each_square_cell(center, spread, bounds, |cell| {
                        self.cells.remove(&cell);
                    });
                    self.remove_site_cells(id);
                }
                light_deltas.push(RadiationLightDelta {
                    site: id,
                    center,
                    source: None,
                });
            }
        }
    }

    fn remove_site_cells(&mut self, id: RadSiteId) {
        self.site_cells.retain(|_, sites| {
            sites.remove(&id);
            !sites.is_empty()
        });
    }

    /// One decay step: subtract `falloff / level_steps` from every cell of
    /// the square (falloff recomputed from the activation-time level, so each
    /// step removes a constant amount; the subtraction clamps at 0).
    pub fn decay_step(
        &mut self,
        id: RadSiteId,
        terrain: Option<&ResolvedTerrainGrid>,
        phobos: bool,
        level_delay: i32,
    ) {
        let Some(site) = self.sites.get(&id) else {
            return;
        };
        let bounds = terrain
            .map(|t| (t.width(), t.height()))
            .unwrap_or(FALLBACK_BOUNDS);
        if phobos {
            let cells = &mut self.site_cells;
            let steps = site.remaining / level_delay.max(1);
            for_each_square_cell(site.center, site.spread, bounds, |cell| {
                // `RadSiteClass::UpdateLevel` edits an existing
                // `CellExt::RadLevels` slot; it never inserts one. A site
                // from a stock save has its slots from the Phobos game's
                // load (`adopt_stock_fields_for_phobos`).
                if cells
                    .get(&cell)
                    .is_some_and(|sites| sites.contains_key(&id))
                {
                    let level = phobos_cell_step(&site, terrain, cell, steps);
                    set_site_cell_level(cells, cell, id, level);
                }
            });
        } else {
            let cells = &mut self.cells;
            for_each_square_cell(site.center, site.spread, bounds, |cell| {
                let falloff = falloff_at(&site, terrain, cell);
                // 65BE25..65BE32: no intermediate binary64 falloff spill.
                let amount = X87::div(falloff, X87::load_i32(site.level_steps));
                sub_cell(
                    cells,
                    cell,
                    f64::from_bits(X87::store_f64_masked_chop(amount).bits()),
                );
            });
        }
    }
}

/// The native CellClass F0 total of one stock cell.
fn stored_cell_level(cells: &RadCells, cell: (u16, u16)) -> f64 {
    cells.get(&cell).copied().unwrap_or(0.0)
}

fn store_cell_level(cells: &mut RadCells, cell: (u16, u16), value: NativeF64Bits) {
    if value == NativeF64Bits::POSITIVE_ZERO {
        cells.remove(&cell);
    } else {
        cells.insert(cell, f64::from_bits(value.bits()));
    }
}

fn add_cell(cells: &mut RadCells, cell: (u16, u16), amount: f64) {
    // Cell487CE0: FLD incoming, FADD stored, FSTP stored.
    let value = X87::store_f64_masked_chop(X87::add(
        X87::load_f64(NativeF64Bits::from_bits(amount.to_bits())),
        X87::load_f64(NativeF64Bits::from_bits(
            stored_cell_level(cells, cell).to_bits(),
        )),
    ));
    store_cell_level(cells, cell, value);
}

/// Subtract clamping at exactly 0 (negative results store 0; the entry is
/// then dropped to keep the map sparse).
fn sub_cell(cells: &mut RadCells, cell: (u16, u16), amount: f64) {
    // Cell487D00 compares the register result with zero after its first
    // store; only a negative result clamps. Unordered is retained.
    let difference = X87::sub(
        X87::load_f64(NativeF64Bits::from_bits(
            stored_cell_level(cells, cell).to_bits(),
        )),
        X87::load_f64(NativeF64Bits::from_bits(amount.to_bits())),
    );
    let value = if X87::compare(X87::load_i32(0), difference) == MaskedX87Ordering::Greater {
        NativeF64Bits::POSITIVE_ZERO
    } else {
        X87::store_f64_masked_chop(difference)
    };
    store_cell_level(cells, cell, value);
}

/// The level one site holds in one Phobos `CellExt::RadLevels` slot.
fn stored_site_level(cells: &RadSiteCells, cell: (u16, u16), site: RadSiteId) -> i32 {
    cells
        .get(&cell)
        .and_then(|sites| sites.get(&site))
        .copied()
        .unwrap_or(0)
}

fn store_site_level(cells: &mut RadSiteCells, cell: (u16, u16), site: RadSiteId, value: i32) {
    let entry = cells.entry(cell).or_default();
    if value == 0 {
        entry.remove(&site);
        if entry.is_empty() {
            cells.remove(&cell);
        }
    } else {
        entry.insert(site, value);
    }
}

/// Phobos `Radiate` adds to an existing slot and caps the result at the
/// type's `RadLevelMax`; a new slot is inserted at its computed level.
fn grow_site_cell(
    cells: &mut RadSiteCells,
    cell: (u16, u16),
    site: RadSiteId,
    level: i32,
    level_max: i32,
) {
    let value = if cells
        .get(&cell)
        .is_some_and(|sites| sites.contains_key(&site))
    {
        stored_site_level(cells, cell, site)
            .saturating_add(level)
            .min(level_max)
    } else {
        level
    };
    store_site_level(cells, cell, site, value);
}

fn sub_site_cell(cells: &mut RadSiteCells, cell: (u16, u16), site: RadSiteId, amount: i32) {
    let value = stored_site_level(cells, cell, site)
        .saturating_sub(amount.max(0))
        .max(0);
    store_site_level(cells, cell, site, value);
}

fn set_site_cell_level(cells: &mut RadSiteCells, cell: (u16, u16), site: RadSiteId, level: i32) {
    store_site_level(cells, cell, site, level.max(0));
}

#[cfg(all(test, tests_sim_radiation))]
#[path = "radiation_phobos_tests.rs"]
mod phobos_tests;

#[cfg(all(test, tests_sim_radiation))]
mod tests {
    use super::*;

    /// The Z of a cell's GetCoords, looked up as radiation does.
    fn cell_height_leptons(terrain: &ResolvedTerrainGrid, rx: u16, ry: u16) -> i32 {
        crate::sim::sim_geo::get_cellclass_fallback(Some(terrain), i32::from(rx), i32::from(ry))
            .get_coords()
            .z
    }

    fn terrain_cell(
        rx: u16,
        ry: u16,
        level: u8,
        slope_type: u8,
    ) -> crate::map::resolved_terrain::ResolvedTerrainCell {
        crate::map::resolved_terrain::ResolvedTerrainCell {
            level,
            filled_clear: true,
            slope_type,
            accepts_smudge: true,
            ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
        }
    }

    #[test]
    fn gsi_04_03b_radiation_uses_signed_sloped_cell_center_heights() {
        let terrain = ResolvedTerrainGrid::from_cells(
            2,
            1,
            vec![terrain_cell(0, 0, 0xff, 0), terrain_cell(1, 0, 0, 1)],
        );
        assert_eq!(cell_height_leptons(&terrain, 0, 0), -103);
        assert_eq!(cell_height_leptons(&terrain, 1, 0), 52);
        assert_eq!(cell_distance_leptons(Some(&terrain), (0, 0), (1, 0)), 299);
    }

    /// `RadSiteClass::GetRadLevelAt` (`0x0065B93E..0x0065B98F`) executed on
    /// each row's two cell coordinates (`tools/spatial_oracle/
    /// sqrt_approx_distances.py`). The terrain gives each cell the row's Z: a
    /// whole level, or 52 for a level-0 ramp centre.
    #[test]
    fn cell_distance_matches_original_rows() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/sqrt_approx_distances.json",
        ))
        .unwrap();
        let rows = corpus["radiation"].as_array().unwrap();
        for row in rows {
            let coords: [[i32; 3]; 2] = [row["centre"].clone(), row["cell"].clone()]
                .map(|v| serde_json::from_value(v).unwrap());
            let cell_of = |[x, y, _]: [i32; 3]| ((x / 256) as u16, (y / 256) as u16);
            let cells = (0..8)
                .flat_map(|ry| (0..8).map(move |rx| (rx, ry)))
                .map(
                    |(rx, ry)| match coords.iter().find(|&&coord| cell_of(coord) == (rx, ry)) {
                        Some(&[_, _, 52]) => terrain_cell(rx, ry, 0, 1),
                        Some(&[_, _, z]) => terrain_cell(rx, ry, (z / 104) as u8, 0),
                        None => terrain_cell(rx, ry, 0, 0),
                    },
                )
                .collect();
            let terrain = ResolvedTerrainGrid::from_cells(8, 8, cells);
            for coord in coords {
                let (rx, ry) = cell_of(coord);
                assert_eq!(cell_height_leptons(&terrain, rx, ry), coord[2]);
            }
            assert_eq!(
                cell_distance_leptons(Some(&terrain), cell_of(coords[0]), cell_of(coords[1])),
                row["expected"].as_i64().unwrap() as i32,
                "{}",
                row["name"]
            );
        }
        assert_eq!(rows.len(), 4);
    }

    /// The stock [Radiation] values the DESO field uses. Every parameter a
    /// site resolves comes from the globals here: the default `Radiation`
    /// type reads no keys of its own.
    fn stock_rules() -> crate::rules::ruleset::RuleSet {
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[Radiation]\nRadLevelFactor=0.2\nRadColor=0,255,0\nRadSiteWarhead=RadSite\n",
        ))
        .expect("stock radiation rules")
    }

    fn desolator_det(rx: u16, ry: u16) -> RadDetonation {
        // RadEruptionWeapon: RadLevel=500; RadEruptionWarhead: CellSpread=10.
        RadDetonation {
            rx,
            ry,
            rad_level: 500,
            spread: 10,
            rad_type: None,
            firing_house: None,
            invoker: None,
        }
    }

    /// Ares's RadSiteClass_Radiate_UnhardcodeSnow (`0x65B5FB`) keeps every
    /// `RadColor=` channel on a snow map: an amber field stays amber, not the
    /// retail snow substitution's green-only light.
    #[test]
    fn ares_radiation_keeps_rad_color_on_snow() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Radiation]\nRadLevelFactor=0.2\nRadColor=200,100,0\nRadSiteWarhead=RadSite\n",
            ))
            .expect("amber radiation rules");
        let mut rad = RadiationState::default();
        rad.apply_detonation(
            desolator_det(10, 10),
            0,
            "SNOW",
            &rules,
            None,
            &mut Vec::new(),
        );
        let tint = rad
            .site_at((10, 10))
            .and_then(RadSite::light_source)
            .expect("an active site's light")
            .tint;
        assert!(tint[0] > tint[1] && tint[1] > 0 && tint[2] == 0, "{tint:?}");
    }

    /// Square bounds clamp at the map edge without wrapping or panicking.
    #[test]
    fn detonation_near_origin_clamps_square() {
        let rules = stock_rules();
        let mut rad = RadiationState::default();
        rad.apply_detonation(
            desolator_det(2, 2),
            0,
            "TEMPERATE",
            &rules,
            None,
            &mut Vec::new(),
        );
        assert_eq!(rad.cell_level((2, 2)), 500.0);
        assert!(rad.cell_level((0, 0)) > 0.0);
    }

    #[test]
    fn desolator_ground_force_fire_merge_follows_fix_original_bugs() {
        // A deployed Desolator force-firing one ground cell merges a new
        // RadEruptionWeapon site (RadLevel=500) into the existing one every
        // ROF=60 frames. Stock merge adds 500 to the decayed level without a
        // cap (500 + 440 + 440 = 1380); Fix Original Gameplay Bugs adds at
        // most what the site has lost, so each shot restores 500 and the
        // field fades after firing stops (#7085).
        let mut stock = stock_rules();
        let mut fixed = stock_rules();
        fixed.general.fix_original_bugs = true;
        for (rules, fixed_on) in [(&mut stock, false), (&mut fixed, true)] {
            let mut rad = RadiationState::default();
            for (shot, frame) in [0u32, 60, 120].into_iter().enumerate() {
                if shot > 0 {
                    for decay_frame in (frame - 60 + 1)..=frame {
                        rad.tick_decay(decay_frame, rules, None, &mut Vec::new());
                    }
                }
                rad.apply_detonation(
                    desolator_det(10, 10),
                    frame,
                    "TEMPERATE",
                    rules,
                    None,
                    &mut Vec::new(),
                );
                let site = rad.site_at((10, 10)).expect("site alive");
                if fixed_on {
                    assert_eq!(site.level(), 500, "shot {shot}");
                    assert_eq!(site.remaining(), 500, "shot {shot}");
                }
            }
            if !fixed_on {
                let site = rad.site_at((10, 10)).expect("stock site alive");
                assert_eq!(site.level(), 1380);
                assert_eq!(site.remaining(), 1380);
                continue;
            }
            // With the fix on, the site is gone 500 frames after the last
            // shot instead of lasting the stock stacked lifetime.
            for frame in 121..=620 {
                rad.tick_decay(frame, rules, None, &mut Vec::new());
            }
            assert!(rad.site_at((10, 10)).is_none());
        }
    }

    #[test]
    fn a_capped_merge_refreshes_a_faded_site_and_never_weakens_one() {
        let mut rules = stock_rules();
        rules.general.fix_original_bugs = true;
        let level_after = |first: i32, gap: u32| {
            let mut rad = RadiationState::default();
            let hit = |rad: &mut RadiationState, rad_level, frame| {
                let det = RadDetonation {
                    rad_level,
                    ..desolator_det(10, 10)
                };
                rad.apply_detonation(det, frame, "TEMPERATE", &rules, None, &mut Vec::new());
            };
            hit(&mut rad, first, 0);
            for frame in 1..=gap {
                rad.tick_decay(frame, &rules, None, &mut Vec::new());
            }
            let before = rad.site_at((10, 10)).expect("site alive").remaining();
            hit(&mut rad, 500, gap);
            let site = rad.site_at((10, 10)).expect("site alive");
            (before, site.level(), site.remaining())
        };
        // A field that has almost faded comes back to full strength.
        assert_eq!(level_after(500, 450), (50, 500, 500));
        // One created above the cap by its rules keeps what it has left.
        assert_eq!(level_after(2000, 1000), (1000, 1000, 1000));
    }

    #[test]
    fn a_huge_spread_walks_only_the_map_bounds() {
        let mut cells = 0;
        for_each_square_cell((5, 5), i32::MAX, (10, 10), |_| cells += 1);
        assert_eq!(cells, 100);
        cells = 0;
        for_each_square_cell((5, 5), i32::MIN, (10, 10), |_| cells += 1);
        assert_eq!(cells, 0);
    }

    #[test]
    fn a_zero_lifetime_light_tint_does_not_divide_by_zero() {
        assert_eq!(fade_rad_tint([10, 20, 30], 7, 0), [0, 0, 0]);
    }

    /// Site creation, decay, and expiry emit ordered lighting deltas without
    /// coupling radiation to the lighting store.
    #[test]
    fn site_lifecycle_emits_ordered_lighting_deltas() {
        let rules = crate::rules::ruleset::RuleSet::from_ini(
            &crate::rules::ini_parser::IniFile::from_str(
                "[Radiation]\n\
                 RadDurationMultiple=4\n\
                 RadLevelDelay=2\n\
                 RadLightDelay=2\n\
                 RadLevelFactor=0.2\n\
                 RadLightFactor=1.0\n\
                 RadTintFactor=1.0\n\
                 RadColor=0,255,0\n\
                 RadSiteWarhead=RadSite\n",
            ),
        )
        .expect("short-lived radiation rules");
        let mut rad = RadiationState::default();
        let mut deltas = Vec::new();
        for (frame, center) in [(0, (8, 8)), (0, (12, 12))] {
            rad.apply_detonation(
                RadDetonation {
                    rx: center.0,
                    ry: center.1,
                    rad_level: 2,
                    spread: 1,
                    rad_type: None,
                    firing_house: None,
                    invoker: None,
                },
                frame,
                "TEMPERATE",
                &rules,
                None,
                &mut deltas,
            );
        }
        assert_eq!(deltas.len(), 2);
        assert_eq!(deltas[0].center, (8, 8));
        assert!(deltas[0].source.is_some());
        assert_eq!(deltas[1].center, (12, 12));
        assert!(deltas[1].source.is_some());

        deltas.clear();
        for frame in 1..=8 {
            rad.tick_decay(frame, &rules, None, &mut deltas);
        }
        assert!(rad.is_empty());
        let removals: Vec<_> = deltas
            .iter()
            .filter(|delta| delta.source.is_none())
            .map(|delta| delta.center)
            .collect();
        assert_eq!(
            removals,
            vec![(12, 12), (8, 8)],
            "expired sites retire in reverse-creation order"
        );
    }

    /// Serde round-trip preserves the field and the sites bit-exactly.
    #[test]
    fn radiation_state_serde_round_trip() {
        let rules = stock_rules();
        let mut rad = RadiationState::default();
        rad.apply_detonation(
            desolator_det(10, 10),
            5,
            "TEMPERATE",
            &rules,
            None,
            &mut Vec::new(),
        );
        for frame in 6..=130 {
            rad.tick_decay(frame, &rules, None, &mut Vec::new());
        }
        let bytes = crate::util::save_codec::serialize(&rad).expect("serialize");
        let restored: RadiationState =
            crate::util::save_codec::deserialize(&bytes).expect("deserialize");
        let a: Vec<_> = rad.iter_cells().map(|(c, v)| (c, v.to_bits())).collect();
        let b: Vec<_> = restored
            .iter_cells()
            .map(|(c, v)| (c, v.to_bits()))
            .collect();
        assert_eq!(a, b);
        assert_eq!(
            restored.site_at((10, 10)).map(|s| (s.level, s.remaining)),
            rad.site_at((10, 10)).map(|s| (s.level, s.remaining)),
        );
    }
}

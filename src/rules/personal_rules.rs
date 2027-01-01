//! The player's own rule switches: Terrain Deformation, the Superweapon
//! Limit and Fix Original Gameplay Bugs of the skirmish page's Game Options
//! and the Options page's Building Production Queue, which a network room's
//! host shares. VERA-only.
//! Pathfinding is chosen independently in skirmish and in each room.
//!
//! VERARULES.INI, a file of the player's own rule keys, was read here until
//! it was retired for mods of the player's own (docs/en/modding.md);
//! `persistence::rules_profile` tells a player whose file still holds changes.
//!
//! Compose before the existing Rules readers rather than adding a Process pass:
//! another pass can reset omitted fields and repeat native postprocessing.

use std::borrow::Cow;

use crate::rules::ini_parser::IniFile;

/// Explicit owner-approved offline match rule. The normalized House ordinal
/// AND exact internal name must match the frozen launch roster. This is
/// deliberately unrelated to any Wasm/Bridge command or observation grant.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "MatchCheatInput")]
pub struct MatchCheatProfile {
    seat: u8,
    owner: String,
    income: u8,
    opening_credits: i32,
    power: u8,
    #[serde(default, skip_serializing_if = "clone_off")]
    land_vehicle_clones: bool,
    #[serde(default, skip_serializing_if = "clone_mask_off")]
    additional_mobile_clones: u8,
    #[serde(default, skip_serializing_if = "clone_off")]
    computer_mobile_clones: bool,
}

fn clone_mask_off(value: &u8) -> bool { *value == 0 }

fn clone_off(value:&bool)->bool {!*value}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct MatchCheatInput {
    seat: u8,
    owner: String,
    income: u8,
    opening_credits: i32,
    power: u8,
    #[serde(default)]
    land_vehicle_clones: bool,
    #[serde(default)]
    additional_mobile_clones: u8,
    #[serde(default)]
    computer_mobile_clones: bool,
}
impl TryFrom<MatchCheatInput> for MatchCheatProfile {
    type Error = String;
    fn try_from(v: MatchCheatInput) -> Result<Self, String> {
        // The new field cannot encode the legacy land bit or unknown bits.
        if v.additional_mobile_clones & !Self::ADDITIONAL_CLONE_MASK != 0 {
            return Err("invalid additional mobile clone mask".into());
        }
        Self::approve_mobile_for_seat(v.seat, v.owner, v.income, v.opening_credits,
            v.power, u8::from(v.land_vehicle_clones) | v.additional_mobile_clones,v.computer_mobile_clones)
    }
}

impl MatchCheatProfile {
    pub const CLONE_LAND: u8 = 1;
    pub const CLONE_INFANTRY: u8 = 2;
    pub const CLONE_NAVAL: u8 = 4;
    pub const CLONE_AIRCRAFT: u8 = 8;
    const ADDITIONAL_CLONE_MASK: u8 = Self::CLONE_INFANTRY | Self::CLONE_NAVAL | Self::CLONE_AIRCRAFT;

    /// Host launch code only. Identity is exact ASCII to make the saved
    /// metadata unambiguous. No neutral, special, or observer target.
    pub fn approve(seat:u8, owner:String, income:u8, opening_credits:i32, power:u8)
        -> Result<Self,String>
    {
        Self::approve_with_land_vehicle_clones(seat,owner,income,opening_credits,power,false)
    }
    /// Independently opt in to the bounded stock land-vehicle completion
    /// policy. A clone-only profile is valid; other axes remain neutral.
    pub fn approve_with_land_vehicle_clones(seat:u8,owner:String,income:u8,opening_credits:i32,
        power:u8,land_vehicle_clones:bool)->Result<Self,String> {
        Self::approve_with_mobile_clones(seat,owner,income,opening_credits,power,u8::from(land_vehicle_clones))
    }

    /// Explicit stock human mobile-class approval. No building bit, and
    /// no implied land bit when any new class is selected.
    pub fn approve_with_mobile_clones(seat:u8,owner:String,income:u8,opening_credits:i32,
        power:u8,mask:u8)->Result<Self,String> {
        Self::approve_mobile_for_seat(seat,owner,income,opening_credits,power,mask,false)
    }

    /// Separate trusted approval for an actual computer slot. For now
    /// qualify ordinary land vehicles only on the autonomous Factory_AI
    /// path; other AI product classes require their own runtime evidence.
    pub fn approve_with_computer_mobile_clones(seat:u8,owner:String,income:u8,power:u8,mask:u8)->Result<Self,String> {
        if mask!=Self::CLONE_LAND {
            return Err("legacy computer vehicle approval requires land only".into());
        }
        Self::approve_mobile_for_seat(seat,owner,income,0,power,mask,true)
    }

    /// Trusted launch approval for independently selected stock computer
    /// mobile classes. The older land-only entry point remains land-only.
    pub fn approve_with_computer_class_clones(seat:u8,owner:String,income:u8,power:u8,mask:u8)->Result<Self,String> {
        Self::approve_mobile_for_seat(seat,owner,income,0,power,mask,true)
    }

    fn approve_mobile_for_seat(seat:u8,owner:String,income:u8,opening_credits:i32,power:u8,
        mask:u8,computer_mobile_clones:bool)->Result<Self,String> {
        if computer_mobile_clones && (mask==0 || opening_credits!=0) {
            return Err("computer clone approval requires explicit mobile classes and no opening bonus".into());
        }
        if mask & !(Self::CLONE_LAND | Self::ADDITIONAL_CLONE_MASK) != 0 {
            return Err("invalid mobile clone mask".into());
        }
        let land_vehicle_clones = mask & Self::CLONE_LAND != 0;
        let additional_mobile_clones = mask & Self::ADDITIONAL_CLONE_MASK;
        if seat>=32 || owner.is_empty() || owner.len()>64
            || !owner.bytes().all(|b|b.is_ascii_alphanumeric() || b==b'_' || b==b'-')
            || owner.eq_ignore_ascii_case("Neutral") || owner.eq_ignore_ascii_case("Special")
            || !(1..=5).contains(&income) || !(1..=5).contains(&power)
            || !(0..=100_000).contains(&opening_credits)
            || (income==1 && power==1 && opening_credits==0 && mask==0)
        {return Err("invalid or empty match cheat approval".into());}
        Ok(Self{seat,owner,income,opening_credits,power,land_vehicle_clones,additional_mobile_clones,computer_mobile_clones})
    }
    pub fn seat(&self)->usize {usize::from(self.seat)}
    pub fn owner(&self)->&str {&self.owner}
    pub fn income(&self)->u8 {self.income}
    pub fn opening_credits(&self)->i32 {self.opening_credits}
    pub fn power(&self)->u8 {self.power}
    pub fn land_vehicle_clones(&self)->bool {self.land_vehicle_clones}
    pub fn mobile_clone_mask(&self)->u8 {
        u8::from(self.land_vehicle_clones) | self.additional_mobile_clones
    }
    pub fn any_mobile_clones(&self)->bool { self.mobile_clone_mask()!=0 }
    pub fn computer_mobile_clones(&self)->bool {self.computer_mobile_clones}
    pub fn audit(&self)->String {
        if self.computer_mobile_clones {
            format!("v3:{}:{}:{}:{}:{}:computer_mobile_clones:{}",self.seat,self.owner,self.income,
                self.opening_credits,self.power,self.mobile_clone_mask())
        } else if self.additional_mobile_clones!=0 {
            format!("v3:{}:{}:{}:{}:{}:mobile_clones:{}",self.seat,self.owner,self.income,
                self.opening_credits,self.power,self.mobile_clone_mask())
        } else if self.land_vehicle_clones {
            format!("v2:{}:{}:{}:{}:{}:land_vehicle_clones",self.seat,self.owner,self.income,self.opening_credits,self.power)
        } else {
            format!("v1:{}:{}:{}:{}:{}",self.seat,self.owner,self.income,self.opening_credits,self.power)
        }
    }
    pub(crate) fn from_audit(text:&str)->Result<Self,String> {
        let fields:Vec<_>=text.split(':').collect();
        let (seat,owner,income,opening,power,clones,computer)=match fields.as_slice() {
            ["v1",seat,owner,income,opening,power]=>(*seat,*owner,*income,*opening,*power,0,false),
            ["v2",seat,owner,income,opening,power,"land_vehicle_clones"]=>(*seat,*owner,*income,*opening,*power,Self::CLONE_LAND,false),
            ["v3",seat,owner,income,opening,power,"mobile_clones",mask]=>(*seat,*owner,*income,*opening,*power,
                mask.parse::<u8>().map_err(|_|"invalid mobile clone mask")?,false),
            ["v3",seat,owner,income,opening,power,"computer_mobile_clones",mask]=>(*seat,*owner,*income,*opening,*power,
                mask.parse::<u8>().map_err(|_|"invalid mobile clone mask")?,true),
            _=>return Err("unknown saved match cheat profile".into()),
        };
        let profile=Self::approve_mobile_for_seat(seat.parse().map_err(|_|"invalid seat")?,owner.to_owned(),
            income.parse().map_err(|_|"invalid income")?,opening.parse().map_err(|_|"invalid opening credits")?,
            power.parse().map_err(|_|"invalid power")?,clones,computer)?;
        if profile.audit()!=text {return Err("noncanonical match cheat record".into());}
        Ok(profile)
    }
}

impl std::hash::Hash for MatchCheatProfile {
    fn hash<H:std::hash::Hasher>(&self,state:&mut H) {
        self.seat.hash(state);
        self.owner.hash(state);
        self.income.hash(state);
        self.opening_credits.hash(state);
        self.power.hash(state);
        if self.land_vehicle_clones {b"land-vehicle-clones-v2".hash(state);}
        if self.additional_mobile_clones!=0 {
            b"additional-mobile-clones-v3".hash(state);
            self.additional_mobile_clones.hash(state);
        }
        if self.computer_mobile_clones {b"computer-mobile-clones-v3".hash(state);}
    }
}

/// Reserved only for the trusted post-processing owner and saved Rules
/// resources. Fresh map/mod/extension Rules may never supply this section.
pub(crate) const MATCH_CHEAT_SECTION:&str="VERA20K.MatchCheat.v1";

/// The dropships each player fills with the Dropships box on: ten units.
const DROPSHIP_LOADOUT_SHIPS: u8 = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PersonalRules {
    /// Explicit match-only approval. Never copied into HostRules or
    /// controller grants. Absent in ordinary matches and older recordings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    match_cheat: Option<MatchCheatProfile>,
    /// The skirmish Game Options' Terrain Deformation box (`[VERA] TerrainDeformation=`
    /// in VERA.INI). Each new scenario's root reads it, so it needs no restart.
    terrain_deformation: bool,
    /// The skirmish Game Options' Superweapon Limit (`[VERA] SuperweaponLimit=` in
    /// VERA.INI), read as Terrain Deformation is: 0 while off, else
    /// [`admitted_superweapon_limit`]'s 2 to [`SUPERWEAPON_LIMIT_MAX`].
    superweapon_limit: u8,
    /// The Options page's Building Production Queue box (`[VERA]
    /// BuildingProductionQueue=` in VERA.INI). It sets Phobos' `[General]
    /// BuildingProductionQueue=` in the scenario root, so the simulation
    /// reads it from the rules every peer, save and replay reads. A network
    /// room shares its host's ([`HostRules`](crate::skirmish_launch::HostRules)).
    building_production_queue: bool,
    /// Optional total items per offline Skirmish queue, including the active
    /// order. Older saves and replays have no override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    production_queue_limit: Option<i32>,
    /// The per-superweapon limits (`[VERA] SuperweaponLimits=` in VERA.INI and
    /// the Game Options' Superweapons page). Keyed by the name
    /// `SuperWeapon=`/`SuperWeapon2=` writes, so a mod's own supers are
    /// reached by the name the engine reads. A value is that superweapon's
    /// most, 0 keeping it out of the game; a superweapon without an entry
    /// follows [`Self::superweapon_limit`]. Empty while none is set on its own.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    superweapon_limits: std::collections::BTreeMap<String, u8>,
    /// VERA experimental: the Experimental page's per-factory production
    /// queues box (`[VERA] PerFactoryQueues=` under `ExperimentalMaster=` in
    /// VERA.INI). Every factory building has its own production queue: it
    /// sets `[General] PerFactoryQueues=yes` in the scenario root, which saves
    /// and replays read. Offline games only. A network
    /// room and a launcher's match share none of it, since its orders have no
    /// native event record to travel in.
    #[serde(default)]
    per_factory_queues: bool,
    /// `[VERA] WasmBudget=` in VERA.INI: the Wasm mod module's operations
    /// per frame in place of the mod's `[VeraWasm] Budget=` (RFC 0001
    /// 15.4); 0 for none. A network room plays its host's.
    #[serde(default)]
    wasm_budget: u32,
    /// The room switch "Allow automation" (RFC 0001 6i, 10): Wasm client
    /// modules may send player orders for their player
    /// (`client_send_order`), and simulation modules read it as the global
    /// `AutomationAllowed`. Off by default; a network room plays its host's.
    #[serde(default)]
    automation_allowed: bool,
    /// Decode the retired override only from recorded rules. It must still
    /// contribute to an old replay's scenario and compatibility digest.
    #[serde(default, rename = "original_ai", skip_serializing_if = "clone_off")]
    legacy_original_ai: bool,
    /// VERA improvement: the skirmish Game Options' Fix Original Gameplay
    /// Bugs box (`[VERA] FixOriginalBugs=` in VERA.INI). It sets `[General]
    /// FixOriginalBugs=yes` in the scenario root, which the engine fixes read
    /// (`RuleSet::fixes_original_bugs`), and corrects the retail rules data
    /// slips [`original_data_fixes`] names, so the simulation reads both from
    /// the rules every peer, save and replay reads. A network room plays its
    /// host's ([`HostRules`](crate::skirmish_launch::HostRules));
    /// docs/en/original-bug-fixes.md. Left out while off, so a replay
    /// recorded without it reads in a build from before the switch.
    #[serde(default, skip_serializing_if = "clone_off")]
    fix_original_bugs: bool,
    /// VERA optional gameplay balance: the Unit Rebalance box (`[VERA]
    /// UnitRebalance=` in VERA.INI, Skirmish and Multiplayer Game Options).
    /// Applies [`unit_rebalance`] overrides to retail unit, weapon, warhead,
    /// and projectile sections in the scenario root while leaving custom mod
    /// or map overrides intact.
    /// A network room plays its host's ([`HostRules`](crate::skirmish_launch::HostRules)).
    /// Left out while off, so stock replays and digests stay unchanged.
    #[serde(default, skip_serializing_if = "clone_off")]
    unit_rebalance: bool,
    /// VERA: the skirmish Game Options' Dropships box (`[VERA]
    /// DropshipLoadout=` in VERA.INI). It sets `[General] DropshipDefaultCount=`
    /// ([`DROPSHIP_LOADOUT_SHIPS`]) in the scenario root, so each player buys
    /// units before the battle (docs/en/dropship-loadout.md). A network room
    /// plays its host's own choice for the room
    /// ([`HostRules`](crate::skirmish_launch::HostRules)); a campaign plays
    /// without it. Left out while off, so a replay recorded without it reads
    /// in an older build.
    #[serde(default, skip_serializing_if = "clone_off")]
    dropship_loadout: bool,
    /// A room records both choices, including an explicit VERA20K default.
    /// Old recordings and ordinary offline play retain authored map rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    retail_pathfinding: Option<bool>,
    /// Skirmish Game Options' Crate Maximum (`[CrateRules] CrateMaximum=`),
    /// the opening crate count ceiling. `None` keeps the scenario's own value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crate_maximum: Option<i32>,
    /// Skirmish Game Options' Crate Minimum (`[CrateRules] CrateMinimum=`),
    /// the opening crate count floor. `None` keeps the scenario's own value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crate_minimum: Option<i32>,
    /// Skirmish Game Options' Crate Regen (`[CrateRules] CrateRegen=`), in
    /// average minutes between crate regenerations. `None` keeps the scenario's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    crate_regen_minutes: Option<i32>,
    /// Skirmish Game Options' Tiberium Value percentage, scaling every
    /// `[Tiberiums]` variety's `Value=` relative to the scenario root. 100 is
    /// the root's own value and keeps this absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tiberium_value_percent: Option<u16>,
    /// Skirmish Game Options' Tiberium Growth/Spread speed percentage. 0
    /// disables both growth and spread, 100 keeps the root's timers, 200
    /// halves them. 100 keeps this absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tiberium_growth_percent: Option<u16>,
}

/// Highest crate count a Skirmish Game Options slider offers, matching retail
/// `[CrateRules] CrateMaximum=255` (the engine's `CRATE_COUNT_LIMIT` is 512).
pub const CRATE_COUNT_SETTING_MAX: i32 = 255;
/// Highest average minutes between crate regenerations the slider offers.
pub const CRATE_REGEN_MINUTES_MAX: i32 = 15;
/// Highest Tiberium value / growth percentage the sliders offer.
pub const TIBERIUM_PERCENT_MAX: u16 = 300;

/// A crate count setting, with 0 meaning "keep the scenario's own value".
pub fn admitted_crate_count(value: i32) -> i32 {
    value.clamp(0, CRATE_COUNT_SETTING_MAX)
}

/// A crate regeneration interval in minutes, with 0 meaning "keep the
/// scenario's own value".
pub fn admitted_crate_regen_minutes(value: i32) -> i32 {
    value.clamp(0, CRATE_REGEN_MINUTES_MAX)
}

/// A Tiberium value or growth percentage, with 100 meaning "keep the
/// scenario's own value".
pub fn admitted_tiberium_percent(value: i32) -> u16 {
    value.clamp(0, i32::from(TIBERIUM_PERCENT_MAX)) as u16
}

impl PersonalRules {
    pub fn match_cheat(&self)->Option<&MatchCheatProfile> {self.match_cheat.as_ref()}
    /// This match with the owner's approved profile.
    pub fn with_match_cheat(mut self,profile:MatchCheatProfile)->Self {self.match_cheat=Some(profile);self}
    /// The player's own choices, without an earlier match's profile.
    pub fn without_match_cheat(mut self)->Self {self.match_cheat=None;self}
    pub fn set_wasm_budget(&mut self, budget: u32) {
        self.wasm_budget = budget;
    }

    pub fn wasm_budget(&self) -> u32 {
        self.wasm_budget
    }

    pub fn set_automation_allowed(&mut self, allowed: bool) {
        self.automation_allowed = allowed;
    }

    pub fn automation_allowed(&self) -> bool {
        self.automation_allowed
    }

    pub fn set_terrain_deformation(&mut self, on: bool) {
        self.terrain_deformation = on;
    }

    pub fn terrain_deformation(&self) -> bool {
        self.terrain_deformation
    }

    /// Below 2 turns it off and past [`SUPERWEAPON_LIMIT_MAX`] takes the
    /// most ([`admitted_superweapon_limit`]).
    pub fn set_superweapon_limit(&mut self, limit: i32) {
        self.superweapon_limit = admitted_superweapon_limit(limit);
    }

    pub fn superweapon_limit(&self) -> u8 {
        self.superweapon_limit
    }

    /// 0 means "keep the scenario's own CrateMaximum"; 1..=`CRATE_COUNT_SETTING_MAX`
    /// overrides it.
    pub fn set_crate_maximum(&mut self, value: i32) {
        self.crate_maximum = (1..=CRATE_COUNT_SETTING_MAX).contains(&value).then_some(value);
    }

    pub fn crate_maximum(&self) -> Option<i32> {
        self.crate_maximum
    }

    /// 0 means "keep the scenario's own CrateMinimum"; 1..=`CRATE_COUNT_SETTING_MAX`
    /// overrides it.
    pub fn set_crate_minimum(&mut self, value: i32) {
        self.crate_minimum = (1..=CRATE_COUNT_SETTING_MAX).contains(&value).then_some(value);
    }

    pub fn crate_minimum(&self) -> Option<i32> {
        self.crate_minimum
    }

    /// 0 means "keep the scenario's own CrateRegen"; 1..=`CRATE_REGEN_MINUTES_MAX`
    /// overrides the average minutes between crate regenerations.
    pub fn set_crate_regen_minutes(&mut self, minutes: i32) {
        self.crate_regen_minutes = (1..=CRATE_REGEN_MINUTES_MAX)
            .contains(&minutes)
            .then_some(minutes);
    }

    pub fn crate_regen_minutes(&self) -> Option<i32> {
        self.crate_regen_minutes
    }

    /// 100 is the scenario's own value and stores no override; 0..300 scales
    /// every `[Tiberiums]` variety's `Value=`.
    pub fn set_tiberium_value_percent(&mut self, percent: u16) {
        self.tiberium_value_percent = (percent != 100 && percent <= TIBERIUM_PERCENT_MAX)
            .then_some(percent);
    }

    pub fn tiberium_value_percent(&self) -> Option<u16> {
        self.tiberium_value_percent
    }

    /// 100 is the scenario's own timers and stores no override; 0 stops both
    /// growth and spread; 1..300 scales the `Growth=`/`Spread=` frame timers
    /// inversely (200 halves them, 50 doubles them).
    pub fn set_tiberium_growth_percent(&mut self, percent: u16) {
        self.tiberium_growth_percent = (percent != 100 && percent <= TIBERIUM_PERCENT_MAX)
            .then_some(percent);
    }

    pub fn tiberium_growth_percent(&self) -> Option<u16> {
        self.tiberium_growth_percent
    }

    pub fn set_building_production_queue(&mut self, on: bool) {
        self.building_production_queue = on;
    }

    pub fn building_production_queue(&self) -> bool {
        self.building_production_queue
    }

    /// The per-superweapon limits the Game Options' Superweapons page writes,
    /// keyed by the name `SuperWeapon=` writes.
    pub fn superweapon_limits(&self) -> &std::collections::BTreeMap<String, u8> {
        &self.superweapon_limits
    }

    /// Sets one superweapon's own limit from that page: 0 keeps it out of the
    /// game and a larger value is at most [`SUPERWEAPON_LIMIT_MAX`]. Taking
    /// the entry back is [`Self::clear_superweapon_limits`], which returns the
    /// superweapon to [`Self::superweapon_limit`].
    pub fn set_superweapon_limit_for(&mut self, name: &str, limit: i32) {
        let limit = limit.clamp(0, i32::from(SUPERWEAPON_LIMIT_MAX)) as u8;
        self.superweapon_limits.insert(name.to_string(), limit);
    }

    pub fn clear_superweapon_limits(&mut self) {
        self.superweapon_limits.clear();
    }

    pub fn set_fix_original_bugs(&mut self, on: bool) {
        self.fix_original_bugs = on;
    }

    pub fn fix_original_bugs(&self) -> bool {
        self.fix_original_bugs
    }

    pub fn set_production_queue_limit(&mut self, total: i32) {
        let total = crate::util::play_profiles::admitted_production_queue_limit(total);
        self.production_queue_limit = (total > 0).then_some(total);
    }

    pub fn production_queue_limit(&self) -> Option<i32> {
        // A replay can supply this field directly, bypassing the setter.
        self.production_queue_limit
            .filter(|&total| crate::util::play_profiles::admitted_production_queue_limit(total) > 0)
    }

    pub fn set_unit_rebalance(&mut self, on: bool) {
        self.unit_rebalance = on;
    }

    pub fn unit_rebalance(&self) -> bool {
        self.unit_rebalance
    }

    pub fn set_dropship_loadout(&mut self, on: bool) {
        self.dropship_loadout = on;
    }

    pub fn dropship_loadout(&self) -> bool {
        self.dropship_loadout
    }

    pub fn set_retail_pathfinding(&mut self, on: bool) {
        self.retail_pathfinding = on.then_some(true);
    }

    pub fn retail_pathfinding(&self) -> bool {
        self.retail_pathfinding == Some(true)
    }

    /// The lobby evaluates ranked eligibility using this same choice.
    pub fn for_room(retail_pathfinding: bool) -> Self {
        Self {
            retail_pathfinding: Some(retail_pathfinding),
            ..Self::default()
        }
    }

    pub(crate) fn pathfinder_override(&self) -> Option<bool> {
        self.retail_pathfinding
    }

    pub fn set_per_factory_queues(&mut self, on: bool) {
        self.per_factory_queues = on;
    }

    pub fn per_factory_queues(&self) -> bool {
        self.per_factory_queues
    }

    /// A switch changes the game: [`Self::scenario_root`] composes it and
    /// [`Self::compatibility_crc`] adds it to the network rules digest.
    pub fn in_effect(&self) -> bool {
        self.changes_rules() || self.wasm_budget != 0 || self.automation_allowed || self.match_cheat.is_some()
    }

    /// A switch that composes rules into the scenario root.
    fn changes_rules(&self) -> bool {
        self.terrain_deformation
            || self.superweapon_limit != 0
            || !self.superweapon_limits.is_empty()
            || self.building_production_queue
            || self.production_queue_limit().is_some()
            || self.legacy_original_ai
            || self.fix_original_bugs
            || self.unit_rebalance
            || self.dropship_loadout
            || self.retail_pathfinding()
            || self.per_factory_queues
            || self.crate_maximum.is_some()
            || self.crate_minimum.is_some()
            || self.crate_regen_minutes.is_some()
            || self.tiberium_value_percent.is_some()
            || self.tiberium_growth_percent.is_some()
    }

    /// The selected root as each scenario reads it: the switches' rules
    /// composed over it; unchanged while all are off. Composing here rather
    /// than before the cold start lets a process play another player's
    /// switches without rebuilding its one registry
    /// (`NativeRulesProcessOwner::use_personal_rules`). Terrain Deformation
    /// turns on
    /// `[CombatDamage] TerrainDeformation=` and gives the nuke's warhead each
    /// of `Deform=100%`, `DeformDepth=3` and `DeformRadius=10` the root does
    /// not set, so a nuke digs a crater three levels deep and 23 cells across,
    /// as wide as its retail `CellSpread=10` blast: gamemd names that warhead
    /// `NUKE` (0x0081AF98), and retail sets none of them. Superweapon
    /// Limit gives each building [`superweapon_limit`] picks its
    /// `BuildLimit=` and `SuperWeaponPerBuilding=yes`. Building Production
    /// Queue sets `[General] BuildingProductionQueue=yes` and the experimental
    /// per-factory queues
    /// `[General] PerFactoryQueues=yes`. Fix Original Gameplay Bugs sets
    /// `[General] FixOriginalBugs=yes` and gives the keys
    /// [`original_data_fixes`] finds still holding retail's slips their
    /// corrected values. The `[General]` keys share one `[General]`: a merge
    /// reads only a section's first copy. Map and mode rules still read after
    /// it and can turn any of them off.
    pub fn scenario_root<'a>(&self, root: &'a IniFile) -> Cow<'a, IniFile> {
        if !self.changes_rules() {
            return Cow::Borrowed(root);
        }
        let mut options = String::new();
        if self.superweapon_limit != 0 || !self.superweapon_limits.is_empty() {
            options.push_str(&superweapon_limit(
                root,
                self.superweapon_limit,
                &self.superweapon_limits,
            ));
        }
        if self.terrain_deformation {
            options.push_str(&terrain_deformation(root));
        }
        if self.fix_original_bugs {
            options.push_str(&original_data_fixes(root));
        }
        if self.unit_rebalance {
            options.push_str(&unit_rebalance(root));
        }
        let mut general = String::new();
        if self.building_production_queue {
            general.push_str("BuildingProductionQueue=yes\n");
        }
        if let Some(total) = self.production_queue_limit() {
            // The factory counts waiting orders only. Respect a mod that
            // disables queues or already allows more. Modes and maps load later.
            let waiting = total - 1;
            let existing = root
                .section("General")
                .map_or(5, |section| section.read_int("MaximumQueuedObjects", 5));
            if (1..waiting).contains(&existing) {
                general.push_str(&format!("MaximumQueuedObjects={waiting}\n"));
            }
        }
        if self.legacy_original_ai {
            general.push_str("VeraAI=no\n");
        }
        if self.fix_original_bugs {
            general.push_str("FixOriginalBugs=yes\n");
        }
        if self.retail_pathfinding() {
            general.push_str("AStarCorridor=no\n");
        }
        if self.per_factory_queues {
            general.push_str("PerFactoryQueues=yes\n");
        }
        // Below every count a mod, a mode or a map sets, 0 included.
        if self.dropship_loadout {
            general.push_str(&format!("DropshipDefaultCount={DROPSHIP_LOADOUT_SHIPS}\n"));
        }
        if !general.is_empty() {
            options.push_str("[General]\n");
            options.push_str(&general);
        }
        options.push_str(&crate_and_tiberium_settings(root, self));
        let mut root = root.clone();
        root.merge_source_sections(&IniFile::from_str(&options), true);
        Cow::Owned(root)
    }

    /// What the switches add to the network rules digest; `None` while all
    /// are off. The header keeps the words it had while VERARULES.INI was
    /// read, so a game with only the switches on digests as it did.
    pub fn compatibility_crc(&self) -> Option<u32> {
        if !self.in_effect() {
            return None;
        }
        let mut header = String::from("[VERA]\nPersonalRulesVersion=1\nOverrideMapRules=no\n");
        if self.terrain_deformation {
            header.push_str("TerrainDeformation=yes\n");
        }
        if self.superweapon_limit != 0 {
            header.push_str(&format!("SuperweaponLimit={}\n", self.superweapon_limit));
        }
        // The page is its own switch: it hashes even while the global limit is
        // Off, so two rooms that differ only on it still refuse each other.
        for (name, limit) in &self.superweapon_limits {
            header.push_str(&format!("SuperweaponLimits.{name}={limit}\n"));
        }
        if self.building_production_queue {
            header.push_str("BuildingProductionQueue=yes\n");
        }
        if let Some(total) = self.production_queue_limit() {
            header.push_str(&format!("ProductionQueueLimit={total}\n"));
        }
        if self.per_factory_queues {
            header.push_str("PerFactoryQueues=yes\n");
        }
        if self.wasm_budget != 0 {
            header.push_str(&format!("WasmBudget={}\n", self.wasm_budget));
        }
        if self.automation_allowed {
            header.push_str("AllowAutomation=yes\n");
        }
        if self.legacy_original_ai {
            header.push_str("OriginalAI=yes\n");
        }
        if self.fix_original_bugs {
            header.push_str("FixOriginalBugs=yes\n");
        }
        if self.unit_rebalance {
            header.push_str("UnitRebalance=yes\n");
        }
        if self.dropship_loadout {
            header.push_str("DropshipLoadout=yes\n");
        }
        if self.retail_pathfinding() {
            header.push_str("RetailPathfinding=yes\n");
        }
        if let Some(max) = self.crate_maximum {
            header.push_str(&format!("CrateMaximum={max}\n"));
        }
        if let Some(min) = self.crate_minimum {
            header.push_str(&format!("CrateMinimum={min}\n"));
        }
        if let Some(regen) = self.crate_regen_minutes {
            header.push_str(&format!("CrateRegen={regen}\n"));
        }
        if let Some(percent) = self.tiberium_value_percent {
            header.push_str(&format!("TiberiumValuePercent={percent}\n"));
        }
        if let Some(percent) = self.tiberium_growth_percent {
            header.push_str(&format!("TiberiumGrowthPercent={percent}\n"));
        }
        if let Some(profile)=&self.match_cheat {
            header.push_str(&format!("MatchCheat={}\n",profile.audit()));
        }
        Some(IniFile::from_str(&header).native_crc())
    }
}

/// Skirmish Game Options' crate and tiberium overrides, relative to the
/// scenario root. Composing them here means every peer, save and replay reads
/// the same rules through the normal parsers, and a mod's own `[Tiberiums]`
/// varieties are scaled along with retail's.
fn crate_and_tiberium_settings(root: &IniFile, rules: &PersonalRules) -> String {
    let mut options = String::new();
    let mut crate_rules = String::new();
    if let Some(max) = rules.crate_maximum {
        crate_rules.push_str(&format!("CrateMaximum={max}\n"));
    }
    if let Some(min) = rules.crate_minimum {
        crate_rules.push_str(&format!("CrateMinimum={min}\n"));
    }
    if let Some(regen) = rules.crate_regen_minutes {
        crate_rules.push_str(&format!("CrateRegen={regen}\n"));
    }
    if !crate_rules.is_empty() {
        options.push_str("[CrateRules]\n");
        options.push_str(&crate_rules);
    }
    if rules.tiberium_value_percent.is_none() && rules.tiberium_growth_percent.is_none() {
        return options;
    }
    let list = root.section_or_empty("Tiberiums");
    // Native TiberiumType parsing uses the same 0x18 name capacity.
    for name in list.keys().filter_map(|key| list.read_name(key, 0x18)) {
        let Some(section) = root.section(&name) else {
            continue;
        };
        let mut overrides = String::new();
        if let Some(percent) = rules.tiberium_value_percent {
            let scaled = scaled_int(section.read_int("Value", 0), percent);
            overrides.push_str(&format!("Value={scaled}\n"));
        }
        if let Some(percent) = rules.tiberium_growth_percent {
            if percent == 0 {
                // GrowthProcessor/SpreadProcessor both return on a percentage
                // at or below 1e-05, so zero stops growth and spread without
                // introducing zero-length timers.
                overrides.push_str("GrowthPercentage=0\nSpreadPercentage=0\n");
            } else {
                for key in ["Growth", "Spread"] {
                    let timer = inverse_scaled_timer(section.read_int(key, 0), percent);
                    overrides.push_str(&format!("{key}={timer}\n"));
                }
            }
        }
        if !overrides.is_empty() {
            options.push_str(&format!("[{name}]\n{overrides}"));
        }
    }
    options
}

fn scaled_int(base: i32, percent: u16) -> i32 {
    let scaled = i64::from(base) * i64::from(percent) / 100;
    scaled.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
}

fn inverse_scaled_timer(base: i32, percent: u16) -> i32 {
    if percent == 0 {
        return base.max(1);
    }
    let scaled = i64::from(base) * 100 / i64::from(percent);
    scaled.clamp(1, i64::from(i32::MAX)) as i32
}

/// Terrain Deformation's rules: the switch, and the crater keys `root`'s
/// `NUKE` warhead leaves unset.
fn terrain_deformation(root: &IniFile) -> String {
    let mut options = String::from("[CombatDamage]\nTerrainDeformation=yes\n");
    if let Some(nuke) = root.section("NUKE") {
        let crater: String = [
            ("Deform", "100%"),
            ("DeformDepth", "3"),
            ("DeformRadius", "10"),
        ]
        .into_iter()
        .filter(|(key, _)| !nuke.is_present(key))
        .map(|(key, value)| format!("{key}={value}\n"))
        .collect();
        if !crater.is_empty() {
            options.push_str("[NUKE]\n");
            options.push_str(&crater);
        }
    }
    options
}

/// Fix Original Gameplay Bugs' rules data fixes: the retail slips YR's
/// `rulesmd.ini` and RA2's `rules.ini` share, each corrected only where
/// `root` still holds retail's value, so a mod's own value stays
/// (docs/en/original-bug-fixes.md lists the evidence):
/// - The anti-air elite weapons, slips where the elite form is weaker than
///   the rookie or veteran form of the same weapon: an elite Flak Trooper's
///   anti-air gun (`[FlakGuyAAGunE]`, Damage 8 twice) does less than a
///   veteran's, and an elite Flak Track's (`[FlakTrackAAGunE]`, Range 8)
///   reaches less far than a rookie's (`[FlakTrackAAGun]`, Range 10).
///   `[FlakGuyAAGunE]` Damage 8 to 16 (retail's 8 looks like 16 with its
///   × 2 left out, a guess), so the elite trooper also modestly outdoes a
///   veteran once the burst's gap, the random reload frames and the rounded
///   firepower bonus count; `[FlakTrackAAGunE]` Range 8 to 10 and
///   `[FlakWeaponE]` Range 10 to 12 (the rookie's). Despite its comment,
///   `[FlakWeaponE]` is the elite Sea Scorpion's anti-air gun
///   (`[HYD] EliteSecondary=`): the Flak Cannon names no elite weapon. The
///   others keep their Damage; all keep `Burst=2`.
/// - `[SquidPunchE]`, whose `Projectile=InvisibleAll` lets an elite Giant
///   Squid attack aircraft, which `[SquidPunch]`'s comment fixed for the
///   rookie ("This gives the squid an anti-air weapon! --> was
///   InvisibleAll"): it takes `InvisibleLow`.
///
/// `[MGTK]`'s missing `ElitePrimary=` (a veteran Mirage Tank keeps firing
/// `MirageGun`) stays as retail has it, on purpose: an elite Mirage Tank is
/// strong enough already.
fn original_data_fixes(root: &IniFile) -> String {
    let mut fixes: Vec<(&str, Vec<(&str, &str)>)> = Vec::new();
    let mut fix = |section: &'static str, key: &'static str, value: &'static str| match fixes
        .iter_mut()
        .find(|(name, _)| *name == section)
    {
        Some((_, keys)) => keys.push((key, value)),
        None => fixes.push((section, vec![(key, value)])),
    };
    let damage = |section: &str, retail: i32| {
        root.section(section)
            .is_some_and(|weapon| weapon.read_int_value("Damage") == Some(retail))
    };
    let range = |section: &str, retail: f64| {
        root.section(section).is_some_and(|weapon| {
            weapon.is_present("Range") && weapon.read_double("Range", f64::NAN) == retail
        })
    };
    // (weapon, (retail Damage, fix), (retail Range, fix))
    let flak: [(&str, Option<(i32, &str)>, Option<(f64, &str)>); 3] = [
        ("FlakWeaponE", None, Some((10.0, "12"))),
        ("FlakTrackAAGunE", None, Some((8.0, "10"))),
        ("FlakGuyAAGunE", Some((8, "16")), None),
    ];
    for (weapon, damage_fix, range_fix) in flak {
        if let Some((retail, value)) = damage_fix
            && damage(weapon, retail)
        {
            fix(weapon, "Damage", value);
        }
        if let Some((retail, value)) = range_fix
            && range(weapon, retail)
        {
            fix(weapon, "Range", value);
        }
    }
    if root
        .section("SquidPunchE")
        .and_then(|squid| squid.read_name("Projectile", 0x20))
        .is_some_and(|projectile| projectile.eq_ignore_ascii_case("InvisibleAll"))
    {
        fix("SquidPunchE", "Projectile", "InvisibleLow");
    }
    fixes
        .into_iter()
        .map(|(section, keys)| {
            let keys: String = keys
                .into_iter()
                .map(|(key, value)| format!("{key}={value}\n"))
                .collect();
            format!("[{section}]\n{keys}")
        })
        .collect()
}

/// Optional Unit Rebalance rules overlay: adjusts underperforming retail units
/// and missile tracking only where `root` still holds the retail value (or
/// leaves a flag unset), so a mod's own balance edits stay intact and map
/// rules can still override them:
/// - Apocalypse Tank (`[APOC]`): `Strength` 800 -> 950, `OpportunityFire=yes`
///   (fires while moving), `[120mmx]` and `[120mmxE]` `Damage` 100 -> 115.
/// - Tesla Tank (`[TTNK]`): `Strength` 300 -> 350, `OpportunityFire=yes`
///   (fires while moving), `[TankBolt]` `Range` 4 -> 5.
/// - V3 Launcher (`[V3Launcher]`): `Range` 18 -> 19 (+1 cell).
/// - Tank Destroyer (`[TNKD]`): `Strength` 400 -> 420, `[SABOT]` `Range`
///   5 -> 6.5, `[UltraAP]` (and `[UltraAPE]` if still 2%) `Verses` vs
///   `special_1` (Terror Drones) 2% -> 100%.
/// - Homing missiles (`[AirToGroundMissile]`, `[AAHeatSeeker]`,
///   `[AAHeatSeeker2]`): `Arm` 2 -> 150 so guided missiles track moving
///   ground and non-`Aircraft` air targets (e.g. vehicles, Rocketeers, Kirovs,
///   Siege Choppers, Nighthawks, Floating Discs) without detonating early on
///   the stale launch position; fixed-wing `Aircraft` targets retain retail's
///   zero-arm launch behavior.
fn unit_rebalance(root: &IniFile) -> String {
    let mut changes: Vec<(&str, Vec<(&str, &str)>)> = Vec::new();
    let mut push = |section: &'static str, key: &'static str, value: &'static str| match changes
        .iter_mut()
        .find(|(name, _)| *name == section)
    {
        Some((_, keys)) => keys.push((key, value)),
        None => changes.push((section, vec![(key, value)])),
    };
    let int_matches = |section: &str, key: &str, retail: i32| {
        root.section(section)
            .is_some_and(|sec| sec.read_int_value(key) == Some(retail))
    };
    let double_matches = |section: &str, key: &str, retail: f64| {
        root.section(section)
            .is_some_and(|sec| sec.is_present(key) && sec.read_double(key, f64::NAN) == retail)
    };
    let absent = |section: &str, key: &str| {
        root.section(section)
            .is_some_and(|sec| !sec.is_present(key))
    };
    let verses_matches = |section: &str, retail: &[&str; 11]| {
        root.section(section)
            .and_then(|sec| sec.read_list("Verses", 0x80))
            .is_some_and(|tokens| {
                tokens.len() == retail.len()
                    && tokens
                        .iter()
                        .zip(retail)
                        .all(|(token, expected)| token.trim() == *expected)
            })
    };

    if int_matches("APOC", "Strength", 800) {
        push("APOC", "Strength", "950");
        if absent("APOC", "OpportunityFire") {
            push("APOC", "OpportunityFire", "yes");
        }
    }
    if int_matches("120mmx", "Damage", 100) {
        push("120mmx", "Damage", "115");
    }
    if int_matches("120mmxE", "Damage", 100) {
        push("120mmxE", "Damage", "115");
    }

    if int_matches("TTNK", "Strength", 300) {
        push("TTNK", "Strength", "350");
        if absent("TTNK", "OpportunityFire") {
            push("TTNK", "OpportunityFire", "yes");
        }
    }
    if double_matches("TankBolt", "Range", 4.0) {
        push("TankBolt", "Range", "5");
    }

    if double_matches("V3Launcher", "Range", 18.0) {
        push("V3Launcher", "Range", "19");
    }

    if int_matches("TNKD", "Strength", 400) {
        push("TNKD", "Strength", "420");
    }
    if double_matches("SABOT", "Range", 5.0) {
        push("SABOT", "Range", "6.5");
    }
    if verses_matches(
        "UltraAP",
        &[
            "2%", "2%", "2%", "100%", "40%", "100%", "2%", "2%", "2%", "2%", "100%",
        ],
    ) {
        push(
            "UltraAP",
            "Verses",
            "2%,2%,2%,100%,40%,100%,2%,2%,2%,100%,100%",
        );
    }
    if verses_matches(
        "UltraAPE",
        &[
            "2%", "2%", "2%", "100%", "50%", "100%", "2%", "2%", "2%", "2%", "100%",
        ],
    ) {
        push(
            "UltraAPE",
            "Verses",
            "2%,2%,2%,100%,50%,100%,2%,2%,2%,100%,100%",
        );
    }

    for projectile in ["AirToGroundMissile", "AAHeatSeeker", "AAHeatSeeker2"] {
        if int_matches(projectile, "Arm", 2) {
            push(projectile, "Arm", "150");
        }
    }

    changes
        .into_iter()
        .map(|(section, keys)| {
            let keys: String = keys
                .into_iter()
                .map(|(key, value)| format!("{key}={value}\n"))
                .collect();
            format!("[{section}]\n{keys}")
        })
        .collect()
}

/// The most of each superweapon building Superweapon Limit allows.
pub const SUPERWEAPON_LIMIT_MAX: u8 = 20;

/// A Superweapon Limit from VERA.INI, a network room or a Game Options slider
/// as the game plays it: 0 (off) below 2, at most [`SUPERWEAPON_LIMIT_MAX`].
pub const fn admitted_superweapon_limit(limit: i32) -> u8 {
    if limit < 2 {
        0
    } else if limit > SUPERWEAPON_LIMIT_MAX as i32 {
        SUPERWEAPON_LIMIT_MAX
    } else {
        limit as u8
    }
}

/// The superweapon names the Game Options' Superweapons page lists: the ones
/// a building with a `BuildLimit=` of its own gives through `SuperWeapon=` or
/// `SuperWeapon2=`, which are the ones a row can change. They come in
/// `[SuperWeaponTypes]` order, then any the list leaves out in
/// `[BuildingTypes]` order. A name is listed once.
pub fn superweapon_names(root: &IniFile) -> Vec<String> {
    let mut given: Vec<&str> = Vec::new();
    let buildings = root.section_or_empty("BuildingTypes");
    for name in buildings.keys().filter_map(|key| buildings.read_name(key, 0x20)) {
        let Some(building) = root.section(name) else {
            continue;
        };
        if !(1..i32::MAX).contains(&building.read_int("BuildLimit", i32::MAX)) {
            continue;
        }
        for field in ["SuperWeapon", "SuperWeapon2"] {
            if let Some(superweapon) = building.read_name(field, 0x20) {
                if !superweapon.is_empty() && !given.contains(&superweapon) {
                    given.push(superweapon);
                }
            }
        }
    }
    let supers = root.section_or_empty("SuperWeaponTypes");
    let mut names: Vec<String> = Vec::new();
    let listed = supers.keys().filter_map(|key| supers.read_name(key, 0x20));
    for name in listed.chain(given.iter().copied()) {
        if given.contains(&name) && !names.iter().any(|seen| seen == name) {
            names.push(name.to_string());
        }
    }
    names
}

/// The Game Options' per-superweapon page as `[VERA] SuperweaponLimits=`
/// writes it: `Name=Value` pairs joined by commas, in name order.
pub fn format_superweapon_limits(
    limits: &std::collections::BTreeMap<String, u8>,
) -> String {
    limits
        .iter()
        .map(|(name, limit)| format!("{name}={limit}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Reads [`format_superweapon_limits`] back. A pair without `=`, a name the
/// rules never read, or a value outside 0 to [`SUPERWEAPON_LIMIT_MAX`] is
/// dropped, so a hand-edited profile line cannot reach the rules.
pub fn parse_superweapon_limits(text: &str) -> std::collections::BTreeMap<String, u8> {
    let mut limits = std::collections::BTreeMap::new();
    for pair in text.split(',') {
        let Some((name, value)) = pair.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let Ok(value) = value.trim().parse::<i32>() else {
            continue;
        };
        if name.is_empty() || !(0..=i32::from(SUPERWEAPON_LIMIT_MAX)).contains(&value) {
            continue;
        }
        limits.insert(name.to_string(), value as u8);
    }
    limits
}

/// Superweapon Limit's rules: each `[BuildingTypes]` entry of `root` whose
/// `SuperWeapon=` or `SuperWeapon2=` names a Super and whose positive
/// `BuildLimit=` is below `limit` (retail's six superweapons, each limited
/// to one) may be built `limit` times, each charging its own shot. A building with
/// no limit, such as a Battle Lab or a radar, keeps the house's one charge.
/// `per_superweapon` narrows this name by name: a superweapon named there takes
/// its own value instead, 0 leaving its building unbuildable, and a building
/// giving several supers takes the narrowest one.
/// Names read as the Rules reader reads them: list entries and Supers into
/// 32 bytes (`RulesClass::Process @ 0x00668BF0`), `BuildLimit=` with its
/// constructor's default, no limit.
fn superweapon_limit(
    root: &IniFile,
    limit: u8,
    per_superweapon: &std::collections::BTreeMap<String, u8>,
) -> String {
    let list = root.section_or_empty("BuildingTypes");
    let mut options = String::new();
    for name in list.keys().filter_map(|key| list.read_name(key, 0x20)) {
        let Some(building) = root.section(name) else {
            continue;
        };
        // The supers this building gives, as the Rules reader reads the names.
        let mut provided: Vec<&str> = Vec::new();
        for key in ["SuperWeapon", "SuperWeapon2"] {
            if let Some(sw) = building.read_name(key, 0x20)
                && !crate::rules::ini_parser::is_native_none_type_name(sw)
            {
                provided.push(sw);
            }
        }
        if provided.is_empty() {
            continue;
        }
        // Counted as the constructor does: no `BuildLimit=` is no limit, so
        // only a building retail already limits can be raised or lowered here.
        let own = building.read_int("BuildLimit", i32::MAX);
        if !(1..i32::MAX).contains(&own) {
            continue;
        }
        // A superweapon named on the page speaks for its building. A building
        // that gives several takes the narrowest limit among them, so one
        // superweapon set to zero keeps the whole building out of the game.
        let named = provided
            .iter()
            .filter_map(|sw| per_superweapon.get(*sw).copied())
            .min();
        let effective = match named {
            // A named limit is exact: it raises, lowers, or at 0 keeps the
            // superweapon out of the game.
            Some(value) => value,
            // An unnamed one follows Superweapon Limit, and only a building
            // below it is raised, as before this page existed.
            None if limit != 0 && (1..i32::from(limit)).contains(&own) => limit,
            None => continue,
        };
        if effective == 0 {
            options.push_str(&format!("[{name}]\nBuildLimit=0\n"));
        } else {
            options.push_str(&format!(
                "[{name}]\nBuildLimit={effective}\nSuperWeaponPerBuilding=yes\n"
            ));
        }
    }
    options
}
#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::assets::asset_manager::AssetManager;
    use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
    use crate::rules::retail_sources::RetailRulesSources;
    use crate::test_fixture::TestDirectory;

    fn sources(root: &[u8]) -> RetailRulesSources {
        let directory = TestDirectory::new("personal-rules");
        directory.write("rulesmd.ini", root);
        directory.write("artmd.ini", b"[TEST]\nImage=TEST\n");
        let assets = AssetManager::from_loose_root_for_test(directory.path());
        RetailRulesSources::select(&assets).unwrap()
    }

    #[test]
    fn a_room_plays_another_players_switches_and_keeps_what_the_shell_read() {
        let root = b"[Countries]\n0=Alpha\n[Orphan]\nMultiplay=yes\n[Warheads]\n0=NUKE\n[NUKE]\nVerses=100%\n";
        let mut owner = sources(root)
            .into_owner(Default::default(), Default::default())
            .unwrap();
        let settings = IniFile::from_str("[MultiPlayer]\nSide=Orphan\n");
        assert_eq!(owner.read_multiplayer_country(&settings, -1), 1);
        let deforms = |owner: &mut NativeRulesProcessOwner| {
            let loaded = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap();
            loaded.into_parts().0.combat_damage.terrain_deformation
        };
        // The host's switches replace the player's own, and the Country the
        // shell allocated stays for the match's loading to bind.
        let mut host = PersonalRules::default();
        host.set_terrain_deformation(true);
        owner.use_personal_rules(host);
        assert_eq!(owner.country_name(1), Some("Orphan"));
        assert!(deforms(&mut owner));
        owner.use_personal_rules(PersonalRules::default());
        assert!(!deforms(&mut owner));
    }

    #[test]
    fn terrain_deformation_box_reaches_the_next_scenario_and_network_agreement() {
        let scenario = |root: &[u8], on: bool| {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let digests = owner.multiplayer_source_digests();
            owner.set_terrain_deformation(on);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            let nuke = rules.warhead("NUKE").unwrap();
            (
                rules.combat_damage.terrain_deformation,
                (nuke.deform_f64, nuke.deform_depth, nuke.deform_radius),
                digests != owner.multiplayer_source_digests(),
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        let root = b"[Warheads]\n0=NUKE\n[NUKE]\nVerses=100%\n";
        assert_eq!(scenario(root, false), (false, (0.0, 1, 0), false, false));
        assert_eq!(scenario(root, true), (true, (1.0, 3, 10), true, true));
        // Keys the root already sets, from a mod, stay.
        let modded = b"[Warheads]\n0=NUKE\n[NUKE]\nDeform=25%\nDeformRadius=2\n";
        assert_eq!(scenario(modded, true).1, (0.25, 3, 2));
    }

    #[test]
    fn pathfinder_choice_reaches_scenario_rules_and_survives_recording() {
        let mut owner = sources(b"[General]\nMaximumQueuedObjects=5\n")
            .into_owner(Default::default(), Default::default())
            .unwrap();
        let mut own = PersonalRules::default();
        for retail in [false, true, false] {
            own.set_retail_pathfinding(retail);
            let recorded = serde_json::to_value(&own).unwrap();
            assert_eq!(recorded.get("retail_pathfinding").is_some(), retail);
            owner.use_personal_rules(serde_json::from_value(recorded).unwrap());
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            assert_eq!(rules.general.astar_corridor, !retail);
            assert_eq!(owner.personal_rules_compatibility_crc().is_some(), retail);
        }
    }

    #[test]
    fn room_pathfinder_beats_conflicting_map_rules_and_survives_replay() {
        let mut owner = sources(b"[General]\nMaximumQueuedObjects=5\n")
            .into_owner(Default::default(), Default::default())
            .unwrap();
        let retail_map = IniFile::from_str("[General]\nAStarCorridor=no\n");
        let vera_map = IniFile::from_str("[General]\nAStarCorridor=yes\n");
        for (choice, map, corridor) in [
            (PersonalRules::for_room(false), &retail_map, true),
            (PersonalRules::for_room(true), &vera_map, false),
            (PersonalRules::default(), &retail_map, false),
        ] {
            let wire = serde_json::to_vec(&choice).unwrap();
            owner.use_personal_rules(serde_json::from_slice(&wire).unwrap());
            let (rules, saved, _, _) = owner
                .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), map)
                .unwrap()
                .into_parts();
            assert_eq!(rules.general.astar_corridor, corridor);
            assert_eq!(
                saved
                    .section_or_empty("General")
                    .read_bool("AStarCorridor", !corridor),
                corridor
            );
        }
    }

    /// The Options box reaches the simulation through the scenario's rules,
    /// which every peer, save and replay reads, not through a per-client flag.
    #[test]
    fn building_production_queue_box_sets_the_scenarios_general_key() {
        let scenario = |on: bool| {
            let mut owner = sources(b"[General]\nMaximumQueuedObjects=5\n")
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let mut rules = PersonalRules::default();
            rules.set_building_production_queue(on);
            owner.use_personal_rules(rules);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            (
                rules.general.building_production_queue,
                rules.general.maximum_queued_objects,
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        assert_eq!(scenario(false), (false, 5, false));
        // A room shares it, so peers compare it.
        assert_eq!(scenario(true), (true, 5, true));
    }

    #[test]
    fn recorded_original_ai_override_still_reconstructs_the_legacy_rules() {
        let scenario = |queue: bool, original_ai: bool| {
            let mut owner = sources(b"[General]\nMaximumQueuedObjects=5\n")
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let mut recorded = serde_json::to_value(PersonalRules::default()).unwrap();
            assert!(recorded.get("original_ai").is_none());
            recorded["original_ai"] = serde_json::json!(original_ai);
            let mut rules: PersonalRules = serde_json::from_value(recorded).unwrap();
            rules.set_building_production_queue(queue);
            owner.use_personal_rules(rules);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            (
                rules.general.vera_ai,
                rules.general.building_production_queue,
            )
        };
        assert_eq!(scenario(false, false), (true, false));
        assert_eq!(scenario(false, true), (false, false));
        assert_eq!(scenario(true, true), (false, true));
    }

    /// A mod's rules root keeps the historical Original AI default unless it
    /// sets `[General] VeraAI=` (`vera_ai::mod_scenario_root`); the
    /// installation's root retains its own value.
    #[test]
    fn a_mods_own_rules_keep_the_legacy_vera_ai_default() {
        let vera_ai = |mod_file: Option<(&str, &[u8])>| {
            let game = TestDirectory::new("vera-ai-game");
            game.write("rulesmd.ini", b"[General]\nMaximumQueuedObjects=5\n");
            game.write("artmd.ini", b"[TEST]\nImage=TEST\n");
            let folder = TestDirectory::new("vera-ai-mod");
            let assets = match mod_file {
                Some((name, bytes)) => {
                    folder.write(name, bytes);
                    AssetManager::from_loose_roots_with_mod_for_test(game.path(), folder.path())
                }
                None => AssetManager::from_loose_root_for_test(game.path()),
            };
            let mut owner = RetailRulesSources::select(&assets)
                .unwrap()
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            rules.general.vera_ai
        };
        assert!(vera_ai(None));
        let mod_rules = |root: &'static [u8]| Some(("rulesmd.ini", root));
        assert!(!vera_ai(mod_rules(b"[General]\nMaximumQueuedObjects=5\n")));
        assert!(vera_ai(mod_rules(b"[General]\nVeraAI=yes\n")));
        // An art-only mod plays the installation's rules.
        assert!(vera_ai(Some(("artmd.ini", b"[TEST]\nImage=TEST\n"))));
    }

    /// Retail's anti-air elite weapons, Mirage Tank and Giant Squid, as YR's
    /// `rulesmd.ini` and RA2's `rules.ini` both write them (comments kept).
    const RETAIL_SLIPS: &str = "[InfantryTypes]\n0=FLAKT\n[VehicleTypes]\n0=HTK\n1=MGTK\n2=SQD\n3=HYD\n\
        [FLAKT]\nPrimary=FlakGuyGun\nSecondary=FlakGuyAAGun\nElitePrimary=FlakGuyGunE\n\
        EliteSecondary=FlakGuyAAGunE\n\
        [HTK]\nPrimary=FlakTrackGun\nSecondary=FlakTrackAAGun\nElitePrimary=FlakTrackGunE\n\
        EliteSecondary=FlakTrackAAGunE\n\
        [HYD]\nPrimary=FlakTrackGun\nSecondary=FlakWeapon\nElitePrimary=FlakTrackGunE\n\
        EliteSecondary=FlakWeaponE\n\
        [MGTK]\nPrimary=MirageGun\n;Primary=TankMakeupKit\n;Secondary=MirageGun\n\
        EliteSecondary=MirageGunE\n\
        [SQD]\nPrimary=SquidPunch\nElitePrimary=SquidPunchE\n\
        [FlakWeapon]\t\t; This belongs to Flak Cannon\nDamage=40\nRange=12\nBurst=1\n\
        [FlakTrackAAGun]\nDamage=35\nRange=10\n\
        [FlakGuyAAGun]\nDamage=20\nRange=8\n\
        [FlakTrackGunE]\t\t; Anti-surface gun\nDamage=25\nRange=5\nBurst=2\n\
        [FlakWeaponE]\t\t; This belongs to Flak Cannon\nDamage=35\nROF=20\nRange=10\nBurst=2\n\
        [FlakTrackAAGunE]\t; Separate from Flak Cannon weapon so that stats may be tweaked\n\
        Damage=20\nROF=25\nRange=8\nBurst=2\n\
        [FlakGuyAAGunE]\t; Separate from Flak Cannon weapon so that stats may be tweaked\n\
        Damage=8\nROF=25\nRange=8\nBurst=2\n\
        [MirageGun]\nDamage=100\nRange=7\n[MirageGunE]\nDamage=150\nRange=9\n\
        [SquidPunch]\nDamage=100;50\nProjectile=InvisibleLow ;gs ! Dude!  This gives the squid an anti-air weapon! --> was InvisibleAll\n\
        [SquidPunchE]\nDamage=200\nRange=1.83\nProjectile=InvisibleAll\n";

    /// Fix Original Gameplay Bugs gives the retail slips their corrected
    /// values in the scenario root and turns the engine fixes on through
    /// `[General] FixOriginalBugs=yes`; the network digest covers it. Off,
    /// every value reads as retail writes it. The Mirage Tank stays as retail
    /// has it on purpose.
    #[test]
    fn fix_original_bugs_corrects_the_retail_rules_slips() {
        let scenario = |root: &[u8], on: bool| {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let digests = owner.multiplayer_source_digests();
            owner.set_fix_original_bugs(on);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            let weapon = |name: &str| {
                let weapon = rules.weapon(name).unwrap();
                (weapon.damage, weapon.range_leptons / 256, weapon.burst)
            };
            let mgtk = rules.object("MGTK").unwrap();
            (
                [
                    weapon("FlakWeaponE"),
                    weapon("FlakTrackAAGunE"),
                    weapon("FlakGuyAAGunE"),
                ],
                rules.weapon("SquidPunchE").unwrap().projectile.clone(),
                (
                    mgtk.elite_primary().map(str::to_owned),
                    mgtk.elite_secondary().map(str::to_owned),
                ),
                rules.fixes_original_bugs(),
                digests != owner.multiplayer_source_digests(),
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        let off = scenario(RETAIL_SLIPS.as_bytes(), false);
        assert_eq!(off.0, [(35, 10, 2), (20, 8, 2), (8, 8, 2)]);
        assert_eq!(off.1.as_deref(), Some("InvisibleAll"));
        assert_eq!((off.3, off.4, off.5), (false, false, false));
        let on = scenario(RETAIL_SLIPS.as_bytes(), true);
        // No elite Flak burst hits less hard or reaches less far than the
        // rookie's shot; Burst=2 stays.
        assert_eq!(on.0, [(35, 12, 2), (20, 10, 2), (16, 8, 2)]);
        assert_eq!(on.1.as_deref(), Some("InvisibleLow"));
        assert_eq!(on.2, off.2, "the Mirage Tank keeps retail's weapons");
        assert_eq!((on.3, on.4, on.5), (true, true, true));

        // A mod that set its own value keeps it; the fixes touch only what
        // still reads as retail.
        let modded = RETAIL_SLIPS
            .replace("Damage=8\nROF=25", "Damage=11\nROF=25")
            .replace("Damage=20\nROF=25\nRange=8", "Damage=20\nROF=25\nRange=9")
            .replace("Projectile=InvisibleAll", "Projectile=InvisibleHigh");
        let on = scenario(modded.as_bytes(), true);
        assert_eq!(on.0, [(35, 12, 2), (20, 9, 2), (11, 8, 2)]);
        assert_eq!(on.1.as_deref(), Some("InvisibleHigh"));
    }

    const RETAIL_REBALANCE_UNITS: &str = "[VehicleTypes]\n0=APOC\n1=TTNK\n2=V3\n3=TNKD\n4=FV\n\
        [AircraftTypes]\n0=BEAG\n\
        [BuildingTypes]\n0=NASAM\n\
        [Warheads]\n0=UltraAP\n1=UltraAPE\n\
        [APOC]\nPrimary=120mmx\nElitePrimary=120mmxE\nStrength=800\n\
        [120mmx]\nDamage=100\nROF=80\nRange=5.75\nBurst=2\n\
        [120mmxE]\nDamage=100\nROF=80\nRange=5.75\nBurst=4\n\
        [TTNK]\nPrimary=TankBolt\nElitePrimary=TankBoltE\nStrength=300\n\
        [TankBolt]\nDamage=135\nROF=75\nRange=4\n\
        [TankBoltE]\nDamage=150\nROF=60\nRange=6\n\
        [V3]\nPrimary=V3Launcher\nStrength=150\n\
        [V3Launcher]\nDamage=1\nROF=150\nRange=18\n\
        [TNKD]\nPrimary=SABOT\nElitePrimary=SABOTE\nStrength=400\nSpeed=5\nROT=5\n\
        [SABOT]\nDamage=150\nROF=70\nRange=5\nWarhead=UltraAP\n\
        [SABOTE]\nDamage=175\nROF=60\nRange=6.75\nWarhead=UltraAPE\n\
        [UltraAP]\nVerses=2%,2%,2%,100%,40%,100%,2%,2%,2%,2%,100% ; can only be used on armor\n\
        [UltraAPE]\nVerses=2%,2%,2%,100%,50%,100%,2%,2%,2%,100%,100% ; can only be used on armor\n\
        [BEAG]\nPrimary=Maverick2\nStrength=200\n\
        [Maverick2]\nDamage=200\nROF=10\nRange=6\nProjectile=AirToGroundMissile\nSpeed=70\n\
        [AirToGroundMissile]\nArm=2\nROT=100\nAG=yes\n\
        [NASAM]\nPrimary=RedEye2\nStrength=900\n\
        [RedEye2]\nDamage=75\nROF=55\nRange=12\nProjectile=AAHeatSeeker\nSpeed=100\n\
        [AAHeatSeeker]\nArm=2\nROT=80\nAA=yes\n\
        [FV]\nPrimary=HoverMissile\nStrength=200\n\
        [HoverMissile]\nDamage=25\nROF=50\nRange=6\nProjectile=AAHeatSeeker2\nSpeed=40\n\
        [AAHeatSeeker2]\nArm=2\nROT=60\nAA=yes\nAG=yes\n";

    #[test]
    fn unit_rebalance_applies_to_retail_units_and_leaves_mod_and_map_overrides_intact() {
        let scenario = |root: &[u8], map: &IniFile, on: bool| {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let digests = owner.multiplayer_source_digests();
            owner.set_unit_rebalance(on);
            let (rules, _, _, _) = owner
                .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), map)
                .unwrap()
                .into_parts();
            let apoc = rules.object("APOC").unwrap();
            let ttnk = rules.object("TTNK").unwrap();
            let tnkd = rules.object("TNKD").unwrap();
            let ultra_ap = rules.warhead("UltraAP").unwrap();
            (
                (
                    apoc.strength,
                    apoc.opportunity_fire,
                    rules.weapon("120mmx").unwrap().damage,
                    rules.weapon("120mmxE").unwrap().damage,
                ),
                (
                    ttnk.strength,
                    ttnk.opportunity_fire,
                    rules.weapon("TankBolt").unwrap().range_leptons / 256,
                    rules.weapon("TankBoltE").unwrap().range_leptons / 256,
                ),
                rules.weapon("V3Launcher").unwrap().range_leptons / 256,
                (
                    tnkd.strength,
                    tnkd.speed,
                    rules.weapon("SABOT").unwrap().range_leptons,
                    rules.weapon("SABOTE").unwrap().range_leptons,
                    (ultra_ap.verses_f64[4] * 100.0).round() as i32,
                    (ultra_ap.verses_f64[9] * 100.0).round() as i32,
                ),
                (
                    rules.projectile("AirToGroundMissile").unwrap().arm,
                    rules.projectile("AAHeatSeeker").unwrap().arm,
                    rules.projectile("AAHeatSeeker2").unwrap().arm,
                ),
                digests != owner.multiplayer_source_digests(),
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };

        let off = scenario(RETAIL_REBALANCE_UNITS.as_bytes(), &IniFile::empty(), false);
        assert_eq!(off.0, (800, false, 100, 100));
        assert_eq!(off.1, (300, false, 4, 6));
        assert_eq!(off.2, 18);
        assert_eq!(off.3, (400, 5, 5 * 256, 1728, 40, 2));
        assert_eq!(off.4, (2, 2, 2));
        assert_eq!((off.5, off.6), (false, false));

        let on = scenario(RETAIL_REBALANCE_UNITS.as_bytes(), &IniFile::empty(), true);
        assert_eq!(on.0, (950, true, 115, 115));
        assert_eq!(on.1, (350, true, 5, 6));
        assert_eq!(on.2, 19);
        assert_eq!(on.3, (420, 5, 1664, 1728, 40, 100));
        assert_eq!(on.4, (150, 150, 150));
        assert_eq!((on.5, on.6), (true, true));

        // A mod's custom values stay untouched when they differ from retail
        // (including omitting OpportunityFire on a re-stat'd unit).
        let modded = RETAIL_REBALANCE_UNITS
            .replace("Strength=800", "Strength=1200")
            .replace("Strength=300", "Strength=420")
            .replace("Range=18", "Range=22")
            .replace("Strength=400", "Strength=550")
            .replace("Range=5\nWarhead=UltraAP", "Range=7\nWarhead=UltraAP")
            .replace(
                "Verses=2%,2%,2%,100%,40%,100%,2%,2%,2%,2%,100%",
                "Verses=2%,2%,2%,100%,50%,100%,2%,2%,2%,2%,100%",
            )
            .replace("[AirToGroundMissile]\nArm=2", "[AirToGroundMissile]\nArm=10");
        let on_mod = scenario(modded.as_bytes(), &IniFile::empty(), true);
        assert_eq!(on_mod.0, (1200, false, 115, 115));
        assert_eq!(on_mod.1, (420, false, 5, 6));
        assert_eq!(on_mod.2, 22);
        assert_eq!(on_mod.3, (550, 5, 7 * 256, 1728, 50, 2));
        assert_eq!(on_mod.4, (10, 150, 150));

        // Map rules still override the scenario root.
        let map = IniFile::from_str(
            "[APOC]\nStrength=700\n[V3Launcher]\nRange=16\n\
             [TNKD]\nStrength=380\n[SABOT]\nRange=5.5\n\
             [AirToGroundMissile]\nArm=4\n",
        );
        let on_map = scenario(RETAIL_REBALANCE_UNITS.as_bytes(), &map, true);
        assert_eq!(on_map.0.0, 700);
        assert_eq!(on_map.2, 16);
        assert_eq!(on_map.3.0, 380);
        assert_eq!(on_map.3.2, 1408);
        assert_eq!(on_map.4.0, 4);

        // If an edition carries 2% for `special_1` on `[UltraAPE]`, it is
        // lifted to 100% too while preserving the 50% medium-armor entry.
        let legacy_elite = RETAIL_REBALANCE_UNITS.replace(
            "Verses=2%,2%,2%,100%,50%,100%,2%,2%,2%,100%,100%",
            "Verses=2%,2%,2%,100%,50%,100%,2%,2%,2%,2%,100%",
        );
        let mut owner = sources(legacy_elite.as_bytes())
            .into_owner(Default::default(), Default::default())
            .unwrap();
        owner.set_unit_rebalance(true);
        let (rules, _, _, _) = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap()
            .into_parts();
        let ultra_ape = rules.warhead("UltraAPE").unwrap();
        assert_eq!((ultra_ape.verses_f64[4] * 100.0).round() as i32, 50);
        assert_eq!((ultra_ape.verses_f64[9] * 100.0).round() as i32, 100);
    }

    /// Dropships gives every player two ships by default and leaves a mod's
    /// own count as it is; `sim::dropship_loadout`'s tests layer a mode and a
    /// map over it. Left out while off, so an older replay reads as off.
    #[test]
    fn dropship_loadout_sets_the_default_count_and_leaves_a_mods_own() {
        let counts = |root: &str, on: bool| {
            let mut personal = PersonalRules::default();
            personal.set_dropship_loadout(on);
            let root = IniFile::from_str(root);
            let root = personal.scenario_root(&root);
            let read = |key| {
                root.section("General")
                    .map_or(-1, |general| general.read_int(key, -1))
            };
            (read("DropshipDefaultCount"), read("DropshipCount"))
        };
        assert_eq!(counts("[General]\nBuildSpeed=.7\n", false), (-1, -1));
        assert_eq!(counts("[General]\nBuildSpeed=.7\n", true), (2, -1));
        assert_eq!(counts("[E1]\nCost=200\n", true), (2, -1));
        assert_eq!(counts("[General]\nDropshipCount=0\n", true), (2, 0));

        let mut personal = PersonalRules::default();
        let old = serde_json::to_value(&personal).unwrap();
        assert!(old.get("dropship_loadout").is_none());
        assert_eq!(
            serde_json::from_value::<PersonalRules>(old).unwrap(),
            personal
        );
        assert!(personal.compatibility_crc().is_none());
        personal.set_dropship_loadout(true);
        assert!(personal.compatibility_crc().is_some());
        let encoded = serde_json::to_value(&personal).unwrap();
        assert_eq!(encoded["dropship_loadout"], true);
        assert_eq!(
            serde_json::from_value::<PersonalRules>(encoded).unwrap(),
            personal
        );
    }

    #[test]
    fn production_queue_limit_preserves_default_and_serializes_only_when_enabled() {
        let mut personal = PersonalRules::default();
        let old = serde_json::to_value(&personal).unwrap();
        assert!(old.get("production_queue_limit").is_none());
        assert_eq!(
            serde_json::from_value::<PersonalRules>(old.clone()).unwrap(),
            personal
        );
        assert!(personal.compatibility_crc().is_none());
        let mut digests = std::collections::BTreeSet::new();
        for total in [50, 100, 250, 500, 1000] {
            personal.set_production_queue_limit(total);
            let encoded = serde_json::to_value(&personal).unwrap();
            assert_eq!(encoded["production_queue_limit"], total);
            let restored: PersonalRules = serde_json::from_value(encoded).unwrap();
            assert_eq!(restored, personal);
            assert!(digests.insert(restored.compatibility_crc().unwrap()));
        }
        for total in [0, -1, 1, 30, 99, 1001, i32::MAX] {
            personal.set_production_queue_limit(total);
            assert_eq!(serde_json::to_value(&personal).unwrap(), old);
            let mut raw = old.clone();
            raw["production_queue_limit"] = total.into();
            let restored: PersonalRules = serde_json::from_value(raw).unwrap();
            assert_eq!(restored.production_queue_limit(), None);
            assert!(!restored.in_effect());
        }
    }

    #[test]
    fn production_queue_limit_counts_the_active_item_and_respects_authored_limits() {
        for (root, total, expected) in [
            (29, 0, 29),
            (29, 50, 49),
            (29, 1000, 999),
            (0, 100, 0),
            (-1, 100, -1),
            (999, 100, 999),
        ] {
            let data = format!("[General]\nMaximumQueuedObjects={root}\n");
            let mut owner = sources(data.as_bytes())
                .into_owner(Default::default(), Default::default())
                .unwrap();
            owner.set_production_queue_limit(total);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            assert_eq!(rules.general.maximum_queued_objects, expected);
            assert!(!rules.general.building_production_queue);
            assert!(!rules.general.per_factory_queues);
        }
        let mut owner = sources(b"[General]\nMaximumQueuedObjects=29\n")
            .into_owner(Default::default(), Default::default())
            .unwrap();
        owner.set_production_queue_limit(250);
        owner.set_building_production_queue(true);
        owner.set_per_factory_queues(true);
        let mode = IniFile::from_str("[General]\nMaximumQueuedObjects=17\n");
        let map = IniFile::from_str("[General]\nMaximumQueuedObjects=7\n");
        let empty = IniFile::empty();
        for (prefix, overrides, expected) in [
            (None, &empty, 249),
            (Some(&mode), &empty, 17),
            (Some(&mode), &map, 7),
        ] {
            let (rules, _, _, _) = owner
                .load_scenario(NativeScenarioRulesPrefix::NonCampaign(prefix), overrides)
                .unwrap()
                .into_parts();
            assert_eq!(rules.general.maximum_queued_objects, expected);
            assert!(rules.general.building_production_queue && rules.general.per_factory_queues);
        }
        owner.set_production_queue_limit(0);
        let (rules, _, _, _) = owner
            .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &empty)
            .unwrap()
            .into_parts();
        assert_eq!(rules.general.maximum_queued_objects, 29);
    }

    /// The experimental per-factory queues reach the simulation as the
    /// scenario's `[General] PerFactoryQueues=yes` and join the network rules
    /// digest (docs/en/multi-factory-production.md).
    #[test]
    fn per_factory_queues_box_sets_the_scenarios_general_key() {
        let scenario = |on: bool| {
            let mut owner = sources(b"[General]\nMaximumQueuedObjects=5\n")
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let mut rules = PersonalRules::default();
            rules.set_per_factory_queues(on);
            owner.use_personal_rules(rules);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            (
                rules.general.per_factory_queues,
                rules.general.maximum_queued_objects,
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        assert_eq!(scenario(false), (false, 5, false));
        assert_eq!(scenario(true), (true, 5, true));
    }

    /// With the Building Production Queue on too, both keys share the one
    /// `[General]` a merge reads, under a mode's own `[General]`.
    #[test]
    fn building_production_queue_and_per_factory_queues_both_apply_together() {
        let mut owner = sources(b"[General]\nMaximumQueuedObjects=5\n")
            .into_owner(Default::default(), Default::default())
            .unwrap();
        let mut personal = PersonalRules::default();
        personal.set_building_production_queue(true);
        personal.set_per_factory_queues(true);
        owner.use_personal_rules(personal);
        let mode_override = IniFile::from_str("[General]\nMaximumQueuedObjects=10\n");
        let (rules, _, _, _) = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(Some(&mode_override)),
                &IniFile::empty(),
            )
            .unwrap()
            .into_parts();
        assert!(rules.general.building_production_queue);
        assert!(rules.general.per_factory_queues);
        assert_eq!(rules.general.maximum_queued_objects, 10);
    }

    #[test]
    fn superweapon_limit_lifts_only_limited_superweapon_buildings() {
        let root = b"[BuildingTypes]\n0=NAMISL\n1=GATECH\n2=GAPOWR\n\
            [SuperWeaponTypes]\n0=NukeSpecial\n1=ForceShieldSpecial\n\
            [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
            [GATECH]\nSuperWeapon=ForceShieldSpecial\n[GAPOWR]\nBuildLimit=1\n";
        let scenario = |limit: i32| {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            owner.set_superweapon_limit(limit);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            let building = |name| {
                let object = rules.object(name).unwrap();
                (object.build_limit, object.super_weapon_per_building)
            };
            (
                [building("NAMISL"), building("GATECH"), building("GAPOWR")],
                owner.personal_rules_compatibility_crc().is_some(),
            )
        };
        let off = ([(1, false), (i32::MAX, false), (1, false)], false);
        assert_eq!(scenario(0), off);
        assert_eq!(scenario(1), off);
        // The silo may be built that many times, each charging its own
        // shot; the Battle Lab keeps no limit and the house's one charge.
        assert_eq!(
            scenario(2),
            ([(2, true), (i32::MAX, false), (1, false)], true)
        );
        assert_eq!(
            scenario(99),
            ([(20, true), (i32::MAX, false), (1, false)], true)
        );
    }

    #[test]
    fn the_page_lists_each_superweapon_once_in_list_order_then_by_building() {
        let root = IniFile::from_str(
            "[SuperWeaponTypes]\n0=NukeSpecial\n1=IronCurtainSpecial\n\
             [BuildingTypes]\n0=NAMISL\n1=GAIRON\n2=GATECH\n\
             [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
             [GAIRON]\nSuperWeapon=ChronosphereSpecial\nBuildLimit=1\n\
             [GATECH]\nSuperWeapon2=IronCurtainSpecial\nBuildLimit=1\n",
        );
        assert_eq!(
            superweapon_names(&root),
            [
                "NukeSpecial".to_string(),
                "IronCurtainSpecial".to_string(),
                "ChronosphereSpecial".to_string(),
            ]
        );
    }

    /// A row changes only a building with a `BuildLimit=` of its own, so a
    /// superweapon no such building gives has no row: the spy plane and the
    /// paradrops come from buildings a house may build freely.
    #[test]
    fn the_page_lists_only_superweapons_a_limited_building_gives() {
        let root = IniFile::from_str(
            "[SuperWeaponTypes]\n0=NukeSpecial\n1=SpyPlaneSpecial\n2=ParaDropSpecial\n\
             [BuildingTypes]\n0=NAMISL\n1=NARADR\n2=CAAIRP\n\
             [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
             [NARADR]\nSuperWeapon=SpyPlaneSpecial\n\
             [CAAIRP]\nSuperWeapon=ParaDropSpecial\nBuildLimit=-1\n",
        );
        assert_eq!(superweapon_names(&root), ["NukeSpecial".to_string()]);
    }

    #[test]
    fn a_named_row_leaves_a_building_without_a_build_limit_alone() {
        let root = b"[BuildingTypes]\n0=NAMISL\n1=NARADR\n2=AMRADR\n\
            [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
            [NARADR]\nSuperWeapon=SpyPlaneSpecial\n\
            [AMRADR]\nSuperWeapon=AmericanParaDropSpecial\n";
        let mut owner = sources(root)
            .into_owner(Default::default(), Default::default())
            .unwrap();
        let mut limits = std::collections::BTreeMap::new();
        limits.insert("NukeSpecial".to_string(), 0u8);
        limits.insert("SpyPlaneSpecial".to_string(), 0u8);
        limits.insert("AmericanParaDropSpecial".to_string(), 3u8);
        owner.set_superweapon_limits(&limits);
        let (rules, _, _, _) = owner
            .load_scenario(
                NativeScenarioRulesPrefix::NonCampaign(None),
                &IniFile::empty(),
            )
            .unwrap()
            .into_parts();
        let building = |name: &str| {
            let object = rules.object(name).unwrap();
            (object.build_limit, object.super_weapon_per_building)
        };
        assert_eq!(building("NAMISL"), (0, false));
        // The radar buildings keep no limit and the house's one charge,
        // whatever their rows say.
        assert_eq!(building("NARADR"), (i32::MAX, false));
        assert_eq!(building("AMRADR"), (i32::MAX, false));
    }
    #[test]
    fn a_named_superweapon_takes_its_own_limit_and_zero_keeps_it_out() {
        let root = b"[BuildingTypes]\n0=NAMISL\n1=GAIRON\n2=GATECH\n\
            [NAMISL]\nSuperWeapon=NukeSpecial\nBuildLimit=1\n\
            [GAIRON]\nSuperWeapon=IronCurtainSpecial\nBuildLimit=1\n\
            [GATECH]\nSuperWeapon=IonCannonSpecial\nSuperWeapon2=NukeSpecial\n\
            BuildLimit=1\n";
        let limits = |nuke: i32, ion: i32| {
            let mut owner = sources(root)
                .into_owner(Default::default(), Default::default())
                .unwrap();
            let mut limits = std::collections::BTreeMap::new();
            limits.insert("NukeSpecial".to_string(), nuke as u8);
            limits.insert("IonCannonSpecial".to_string(), ion as u8);
            owner.set_superweapon_limits(&limits);
            let (rules, _, _, _) = owner
                .load_scenario(
                    NativeScenarioRulesPrefix::NonCampaign(None),
                    &IniFile::empty(),
                )
                .unwrap()
                .into_parts();
            let building = |name: &str| {
                let object = rules.object(name).unwrap();
                (object.build_limit, object.super_weapon_per_building)
            };
            [building("NAMISL"), building("GAIRON"), building("GATECH")]
        };
        // A named superweapon takes its own value and leaves the ones the page
        // did not name on Superweapon Limit, which is off here.
        assert_eq!(limits(4, 2), [(4, true), (1, false), (2, true)]);
        // Zero keeps that superweapon's building out of the game, and the
        // building that gives two supers follows the narrower of them.
        assert_eq!(limits(0, 3), [(0, false), (1, false), (0, false)]);
    }

    #[test]
    fn crate_and_tiberium_settings_scale_the_scenario_root_rules() {
        let root = IniFile::from_str(
            "[CrateRules]\nCrateMaximum=255\nCrateMinimum=1\nCrateRegen=3\n\
             [Tiberiums]\n0=Riparius\n1=Cruentus\n\
             [Riparius]\nValue=25\nGrowth=2200\nGrowthPercentage=.06\nSpread=2200\nSpreadPercentage=.06\n\
             [Cruentus]\nValue=50\nGrowth=10000\nGrowthPercentage=0\nSpread=10000\nSpreadPercentage=0\n",
        );
        let default = PersonalRules::default();
        assert!(!default.changes_rules());
        assert_eq!(default.compatibility_crc(), None);
        let unchanged = default.scenario_root(&root);
        assert_eq!(unchanged.section("CrateRules").unwrap().read_int("CrateMaximum", 0), 255);
        assert_eq!(unchanged.section("CrateRules").unwrap().read_int("CrateMinimum", 0), 1);
        assert_eq!(unchanged.section("CrateRules").unwrap().read_int("CrateRegen", 0), 3);
        assert_eq!(unchanged.section("Riparius").unwrap().read_int("Value", 0), 25);
        assert_eq!(unchanged.section("Riparius").unwrap().read_int("Growth", 0), 2200);

        let mut doubled = PersonalRules::default();
        doubled.set_crate_maximum(16);
        doubled.set_crate_minimum(4);
        doubled.set_crate_regen_minutes(1);
        doubled.set_tiberium_value_percent(200);
        doubled.set_tiberium_growth_percent(200);
        assert!(doubled.changes_rules());
        let changed = doubled.scenario_root(&root);
        let crates = changed.section("CrateRules").unwrap();
        assert_eq!(crates.read_int("CrateMaximum", 0), 16);
        assert_eq!(crates.read_int("CrateMinimum", 0), 4);
        assert_eq!(crates.read_int("CrateRegen", 0), 1);
        let ore = changed.section("Riparius").unwrap();
        assert_eq!(ore.read_int("Value", 0), 50);
        assert_eq!(ore.read_int("Growth", 0), 1100);
        assert_eq!(ore.read_int("Spread", 0), 1100);
        let blue = changed.section("Cruentus").unwrap();
        assert_eq!(blue.read_int("Value", 0), 100);
        assert_eq!(blue.read_int("Growth", 0), 5000);
        assert_eq!(blue.read_int("Spread", 0), 5000);

        let mut half = PersonalRules::default();
        half.set_tiberium_value_percent(50);
        half.set_tiberium_growth_percent(50);
        let halved = half.scenario_root(&root);
        assert_eq!(halved.section("Riparius").unwrap().read_int("Value", 0), 12);
        assert_eq!(halved.section("Riparius").unwrap().read_int("Growth", 0), 4400);
        assert_eq!(halved.section("Riparius").unwrap().read_int("Spread", 0), 4400);
        assert_ne!(doubled.compatibility_crc(), half.compatibility_crc());
    }

    #[test]
    fn zero_growth_percent_stops_growth_and_spread_without_zero_timers() {
        let root = IniFile::from_str(
            "[Tiberiums]\n0=Riparius\n[Riparius]\nValue=25\nGrowth=2200\n\
             GrowthPercentage=.06\nSpread=2200\nSpreadPercentage=.06\n",
        );
        let mut rules = PersonalRules::default();
        rules.set_tiberium_growth_percent(0);
        let changed = rules.scenario_root(&root);
        let ore = changed.section("Riparius").unwrap();
        assert_eq!(ore.read_int("Growth", 0), 2200);
        assert_eq!(ore.read_int("Spread", 0), 2200);
        assert_eq!(ore.read_double("GrowthPercentage", 1.0), 0.0);
        assert_eq!(ore.read_double("SpreadPercentage", 1.0), 0.0);
        assert_eq!(ore.read_int("Value", 0), 25);
    }

    #[test]
    fn tiberium_scaling_helpers_stay_finite_at_extremes() {
        assert_eq!(scaled_int(0, 300), 0);
        assert_eq!(scaled_int(-10, 50), -5);
        assert_eq!(scaled_int(i32::MAX, 300), i32::MAX);
        assert_eq!(scaled_int(i32::MIN, 300), i32::MIN);

        assert_eq!(inverse_scaled_timer(0, 200), 1);
        assert_eq!(inverse_scaled_timer(-5, 200), 1);
        assert_eq!(inverse_scaled_timer(1, 300), 1);
        assert_eq!(inverse_scaled_timer(i32::MAX, 1), i32::MAX);
        assert_eq!(inverse_scaled_timer(2200, 0), 2200);
    }
}

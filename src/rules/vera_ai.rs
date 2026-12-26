//! VERA AI: computer players that read VERA's own values for some of
//! gamemd's AI keys (docs/en/vera-ai.md).
//!
//! VERA improvement. Each computer house carries the AI it plays
//! ([`AiProfile`]), chosen once by the skirmish launch. A house that plays
//! Original AI reads the match's rules exactly as gamemd does: every consumer
//! keeps its native read and only takes the list it indexes from
//! [`AiRules`].

use std::borrow::Cow;

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::ini_value::parse_read_double;
use crate::rules::ruleset::RuleSet;

/// Which AI plays a house.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub enum AiProfile {
    /// gamemd's AI on the match's rules: every human, campaign and map
    /// house, and a computer whose match turns VERA AI off. The first
    /// variant, so a save from before VERA AI converts its houses to the AI
    /// they played.
    #[default]
    Original,
    /// VERA AI: gamemd's AI with VERA AI's own value for each key
    /// [`VeraAiRules`] sets.
    Vera,
    /// Explicit VERA AI seat. Historical Hard commanders keep the Vera profile.
    Adaptive,
}

/// VERA AI's values, read from the built-in `vera_ai.ini`. Every list runs
/// hardest first, as the rules' own difficulty lists do; `None` keeps the
/// match's value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VeraAiRules {
    team_delays: Option<Vec<i32>>,
    total_ai_team_cap: Option<Vec<i32>>,
    minimum_ai_defensive_teams: Option<Vec<i32>>,
    maximum_ai_defensive_teams: Option<Vec<i32>>,
    /// The Allied, Soviet and third side's base-defense counts.
    base_defense_counts: [Option<Vec<i32>>; 3],
    repair_delay: Option<Vec<f64>>,
    ai_super_defense_probability: Option<Vec<i32>>,
    disabled_disguise_detection_percent: Option<Vec<i32>>,
    ai_auto_deploy_frame_delay: Option<Vec<i32>>,
    /// The money it holds before it plans another war factory.
    extra_factory_credits: Option<Vec<i32>>,
    /// The most war factories it plans, the first included.
    war_factory_counts: Option<Vec<i32>>,
    /// Nonzero where VERA AI's own commander plays the house
    /// (`sim::vera_commander`): it reads the match, chooses what its
    /// factories build and leads its army, in place of the match's AI teams.
    brain: Option<Vec<i32>>,
    /// `[VeraAIBrain]`: the commander's values.
    brain_tuning: BrainTuning,
}

/// `[VeraAIBrain]`: how VERA AI's commander reads a match and leads its army
/// (`sim::vera_commander`, docs/en/vera-ai.md). Distances are in cells; ratios
/// are percent of one side's fighting strength over the other's, as the
/// commander weighs a fight (`sim::vera_commander::model`).
#[derive(Clone, Debug, PartialEq)]
pub struct BrainTuning {
    /// Use the coordinated commander for production and field decisions.
    pub next_gen: bool,
    /// Frames between two looks of the commander at the match.
    pub think_frames: i32,
    /// How far from its base, towards the enemy, its army gathers.
    pub rally_distance: i32,
    /// How close to the gathering point a unit counts as gathered.
    pub rally_radius: i32,
    /// The army waits for its next attack at the edge of its base, towards
    /// the way the enemy comes in: a few cells past its front building, at
    /// most a few past `BaseRadius=` and a third of the way to the enemy,
    /// not out past its base. Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub home_rally: bool,
    /// How far from its own buildings an enemy counts as inside its base.
    pub base_radius: i32,
    /// An attack sets out once the army outweighs what defends the target,
    /// the enemy's army and the defenses around it, by this percent.
    pub attack_percent: i32,
    /// The least the army is worth, in credits, before an attack sets out.
    pub min_attack_value: i32,
    /// An army worth this many credits sets out whenever it is at least
    /// [`Self::full_attack_percent`] as strong as the defense.
    pub full_attack_value: i32,
    pub full_attack_percent: i32,
    /// An attack falls back once the enemy around the army outweighs it by
    /// this percent of the army's strength.
    pub retreat_percent: i32,
    /// Base defenders: the strength sent against an enemy inside the base,
    /// as percent of the intruders'.
    pub defend_percent: i32,
    /// How far around a target its defense is counted.
    pub guard_radius: i32,
    /// How far ahead of the army's middle a unit may run during an attack.
    pub leash: i32,
    /// Percent of the gathered army that must have reached a step before
    /// the army moves on.
    pub step_percent: i32,
    /// Cells between two steps of an advance.
    pub step_cells: i32,
    /// An air strike goes in when the target's anti-aircraft fire is at most
    /// this percent of the strike's strength.
    pub air_percent: i32,
    /// Credits it keeps before its barracks build alongside its war factories.
    pub infantry_credits: i32,
    /// Frames it keeps counting an enemy unit it no longer sees.
    pub memory_frames: i32,
    /// Frames an army that could win gathers before it sets out anyway.
    pub gather_frames: i32,
    /// Frames between two looks for the enemy, while it knows no enemy
    /// building.
    pub scout_frames: i32,
    /// The enemy it plans its first units against, before it has seen any:
    /// type names, each counted once.
    pub prior_enemy: Vec<String>,
    /// What it counts the enemy to have spent, in percent of its own
    /// spending; what it has not seen of that fights for the enemy too.
    pub enemy_spend_percent: i32,
    /// As it weighs a fight, each of its types fires at what it hits best
    /// next to the rest of the force and turns to what is left; else each
    /// spreads its fire over the other side by health.
    pub focus_fire: bool,
    /// As it weighs a fight, each side's fire counts by the `Firepower=` and
    /// `ROF=` its house plays with, as its difficulty and country set them
    /// (`vera_commander::model::ratio`). Off in the stable profile; on for
    /// the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub house_fire: bool,
    /// Credits past which its barracks build infantry whatever share of the
    /// army infantry already is; 0: never.
    pub rich_infantry_credits: i32,
    /// It counts the enemy defenses that stop when the power plants it
    /// breaks leave the enemy short of power.
    pub power_targets: bool,
    /// Its engineers mend broken bridges near its base, not only while its
    /// land army cannot reach the enemy.
    pub mend_bridges: bool,
    /// Its GIs and Guardian GIs deploy where an enemy their deployed weapon
    /// hurts more is in reach, and hold there while one is.
    pub deploy_infantry: bool,
    /// Once it has seen every start place and knows no enemy building, its
    /// fliers search the map for the enemy, and its ships the water.
    pub search_map: bool,
    /// The most transports it keeps to carry its land army over the water:
    /// enough for what waits at home in two trips, two at least.
    pub ferry_transports: i32,
    /// Its infantry garrisons a building it fires on that it may occupy, as
    /// the original AI's does; else it stays with its army.
    pub garrison: bool,
    /// The house's own sales (the economy rebuild's, the fire sale, the
    /// all-to-hunt) leave its Battle Bunker standing while infantry is
    /// inside, so the sale does not pull the crew out. Off in the stable
    /// profile; on for the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub keep_manned_bunkers: bool,
    /// Its units go around the enemy fire they know of, by turns a player
    /// would set: terror drones, engineers, scouts, and the army by the way
    /// its defenses least hurt it.
    pub routes: bool,
    /// With `routes`: its airfield aircraft (Harriers, Black Eagles) strike
    /// where what their bombs are counted to break outweighs the aircraft
    /// the anti-aircraft fire it knows of is counted to take on the way,
    /// over the target and home, and fly out and home around that fire by
    /// turns a player would set. Off: they strike where the anti-aircraft
    /// around the target is weak (`air_percent`) and fly straight. Off in
    /// the stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`).
    pub air_routes: bool,
    /// Once it found the enemy, a cheap unit keeps scouting all match.
    pub keep_scouting: bool,
    /// It finds the land ways into its base from the enemy, posts a cheap
    /// unit at each one its army does not watch, and answers an enemy at
    /// one as a raid.
    pub guard: bool,
    /// The worth it keeps home while it attacks, in percent of the biggest
    /// raid on its base in the last `GUARD_FRAMES`.
    pub guard_percent: i32,
    /// With `guard`, while it attacks, the least worth of ground units it
    /// keeps home, in percent of the attack's ground units, raided lately
    /// or not; with `guard_percent`'s guard at most a third of the attack.
    /// 0: only that guard. Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub home_guard_percent: i32,
    /// While it remembers enemy aircraft it last saw near its buildings,
    /// the anti-aircraft worth it keeps in its base, in percent of theirs,
    /// by the building nearest where it last saw one, at most a third of
    /// its army and none taken from an attack under way. 0: none. Off in
    /// the stable profile; on for the selectable VERA AI.
    pub air_guard_percent: i32,
    /// With `air_guard_percent`, while it remembers enemy aircraft near its
    /// base, it keeps ships that hit them on the water by the building
    /// nearest where it last saw one, out of its navy's attacks; and a navy
    /// with nothing to attack waits on the water on the side of its base
    /// towards those aircraft, else towards the nearest enemy building, not
    /// at the water nearest its base's middle. Off in the stable profile; on
    /// for the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub air_guard_ships: bool,
    /// While enemy aircraft it remembers near its base outweigh its
    /// anti-aircraft defenses, it wants one more of them: its base plan
    /// builds its cheapest anti-aircraft defense next. Off in the stable
    /// profile; on for the selectable VERA AI.
    pub air_defense: bool,
    /// Its base plan holds each kind of base defense to a small count the
    /// threat it has seen sets: those that hit aircraft by the enemy
    /// aircraft that threaten its buildings (1 to 4), the power-hungry ones
    /// (prism towers, tesla coils, psychic towers, grand cannons; 1 to 3)
    /// and the rest (2 to 4) by its biggest raid lately; none without power
    /// for it. Walls, gates and tank bunkers are not capped. `AirDefense=`
    /// keeps within the same cap (`sim::ai_tower_caps`). Off in the stable
    /// profile; on for the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub tower_caps: bool,
    /// While an enemy that may build a spy could have one, the most units
    /// that see through disguises (`DetectDisguise=`: attack dogs, Yuri
    /// Clones) it keeps home, apart from its army, covering its key
    /// buildings (battle lab, war factories, barracks, refineries) and the
    /// ways in; 0: no watch.
    pub spy_watch: i32,
    /// The most its watchers may be worth, in percent of its army's worth
    /// (at least two watchers).
    pub spy_watch_percent: i32,
    /// The frame from which it watches for spies without having seen an
    /// enemy battle lab or spy.
    pub spy_watch_frames: i32,
    /// Credits from which it builds a watcher for any post; below them only
    /// for the far sides of its key buildings.
    pub spy_watch_credits: i32,
    /// Its factories leave out every choice worth less than this percent of
    /// the best one per credit, so a factory that cannot pay for the best
    /// waits for the money instead of taking the cheapest it can pay for
    /// now; where the war factory and the naval yard share one choice, the
    /// list whose best is worth less than this percent of the other's
    /// waits. A barracks then does not wait for `infantry_credits` while
    /// its best is worth as much as the best of those factories. Not while
    /// it defends its base or makes its last stand. 0: off. Off in the
    /// stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`).
    pub save_for_best: i32,
    /// Where the war factory and the naval yard share one choice: while
    /// enemy land units that fight stand within 16 cells of its base's
    /// middle, a land unit goes before a ship, and `save_for_best` does not
    /// leave the land units out for the ships. Off in the stable profile;
    /// on for the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub raid_land_first: bool,
    /// The land units waiting at home that its transports must carry
    /// count only those that cannot cross the water by themselves (not a
    /// Robot Tank or a Navy SEAL), for how many transports it wants and
    /// whether they carry too few. Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub ferry_walkers: bool,
    /// The frame from which a base with its first refineries and a war
    /// factory wants a radar, and the frame from which it wants a battle
    /// lab, while it has money to spare.
    pub radar_frames: i32,
    pub lab_frames: i32,
    /// Its transports cross only with a landing force that outweighs the
    /// enemy it knows near the landing by `attack_percent`.
    pub ferry_odds: bool,
    /// Transports already under way when nothing is left over the water go
    /// on to their landing and unload, and a trip under way keeps its landing
    /// place. Off in the stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`).
    pub finish_crossings: bool,
    /// Its ships go for a target out of sight only from water where they
    /// see it again, and leave a while a target their ships have in sight
    /// range, or have gathered off, yet do not see (`RecheckTargets=`). Its
    /// land attacks leave those be too, and its transports and drops while
    /// out of sight.
    /// Off in the stable profile; on for the selectable VERA AI.
    pub recheck_targets: bool,
    /// Its anti-aircraft units step back from a slower enemy flier that
    /// bombs the ground and that they outrange when it comes over them, and
    /// fire from their reach. Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub kite_air: bool,
    /// Infantry boards its carriers that fire with it aboard (a Battle
    /// Fortress, an IFV) where that adds to the army's edge, and it builds
    /// and weighs those carriers with the infantry they would carry.
    pub fill_carriers: bool,
    /// Infantry weighs a seat in a carrier against walking beside it with a
    /// `Gunner=` carrier (an IFV) firing nothing and the walking infantry
    /// counted by its speed's share of the carrier's; the factories plan a
    /// carrier with a crew, and infantry for a free seat, only where it
    /// boards by that test.
    pub crew_plan: bool,
    /// Its flying transports (Nighthawks) drop infantry by enemy buildings
    /// where that pays, and it builds them for that alone.
    pub air_drops: bool,
    /// A drop's lift follows its way turn by turn, and the commander shuns
    /// for a while a landing where a drop failed or its lift was lost.
    pub drop_lessons: bool,
    /// Its airfield aircraft weigh a target's anti-aircraft cover out to the
    /// reach of its anti-aircraft weapons where that passes the fixed 10
    /// cells, strike nothing whose splash would reach its own buildings, and
    /// learn from strikes that lost aircraft: such a loss over a target that
    /// still stands marks the place as `drop_lessons` marks a failed drop;
    /// while it holds marks its strikes shun them, wait for every aircraft,
    /// and need better odds, and with two or more its airfields build no new
    /// aircraft. Off in the stable profile; on for the selectable VERA AI.
    pub air_lessons: bool,
    /// The enemy army it has not seen is counted from units alone: the
    /// army each enemy started with and `EnemySpendPercent=` of what the
    /// house spent other than on buildings, less the enemy units it knows of
    /// and destroyed. Off: from all it spent, less all it knows of the enemy,
    /// buildings too.
    pub hidden_army: bool,
    /// A building infantry occupies and fires out of counts as a defense of
    /// what its occupants fire (`OccupyWeapon=`, `OccupyDamageMultiplier=`,
    /// `OccupyROFMultiplier=`), behind its armor. Infantry at home also
    /// defends owned bunkers and visible civilian garrisons near the base.
    pub rate_garrisons: bool,
    /// Fill Battle Bunkers, then claim safe civilian buildings and reinforce
    /// occupied ones using the current positions of enemy combat units.
    /// Enabled for the selectable VERA AI only.
    pub claim_each_garrison: bool,
    /// Its base defenses leave out tank bunkers (`Bunker=`), which it never
    /// fills and which stand empty. Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub skip_tank_bunkers: bool,
    /// A unit it mind-controlled that the game sends into its own Grinder or
    /// Bio Reactor (the capture fate, `[General] AICapture*=`) is left to go
    /// there, out of its army, instead of taking orders of its own. Off in
    /// the stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`).
    pub keep_capture_fate: bool,
    /// Its factories weigh the enemy's fliers as a front of their own, by
    /// their share of the worth of the enemy units it knows, so that
    /// anti-air answers the fliers it has seen.
    pub air_front: bool,
    /// Its factories weigh the army's edge on each front by its square root,
    /// a ratio of forces rather than of strengths: a unit that lifts a front
    /// the army is weak on counts for more than one that adds to a front it
    /// already holds, and the first of a kind the army lacks counts as much
    /// as the fifth.
    pub balance_fronts: bool,
    /// Terror drones that hunt nothing keep behind the army, out of reach
    /// of the defenses it knows, instead of going in with it.
    pub hold_drones: bool,
    /// The most terror drones it builds, in percent of the enemy vehicles
    /// it knows, and two at least; negative: no limit.
    pub drone_percent: i32,
    /// It weighs each attack's odds by how its attacks this match traded:
    /// what each broke per what it lost; else attacks that lost more than
    /// they broke raise the odds the next one needs.
    pub trust_odds: bool,
    /// It remembers where its attacks were beaten back and the enemy that
    /// beat them there, a while: the next attacks' targets and ways weigh
    /// that enemy where it stood, so they try another target or way in.
    pub repulses: bool,
    /// It weighs the enemy units it saw lately about each target and the
    /// way to it as it chooses where to attack, so its attacks go for the
    /// weakly held parts of the enemy base.
    pub shun_army: bool,
    /// It fires on a bridge's deck with the enemy on it, with its units
    /// whose shells break bridges, where it reaches the enemy as well
    /// without that bridge.
    pub blow_bridges: bool,
    /// Its engineers mend a broken bridge on the way to the enemy too, not
    /// only one near its base.
    pub mend_ways: bool,
    /// A way cut by a broken bridge an engineer can mend (its repair hut
    /// seen on a bank the engineer gets to, or its ends not yet looked at for
    /// a hut), or by walls, counts as a way it opens: it goes on building its land army,
    /// expanding and planning as on a land map while it mends or breaks
    /// through, and turns to ships, transports and fliers only where no fix
    /// opens the way. Off in the stable profile; on for the selectable VERA
    /// AI (`vera_ai_adaptive.ini`).
    pub repairable_reach: bool,
    /// It looks at whether its land army reaches the enemy at every think,
    /// not once in 900 frames, and once a way opens it tries again the
    /// buildings its attacks could not get at. Off in the stable profile; on
    /// for the selectable VERA AI.
    pub reach_refresh: bool,
    /// Its engineers mend first the bridge that opens the most: the way to
    /// the enemy, then a way to ore or to its refineries, also far from its
    /// base. Off in the stable profile; on for the selectable VERA AI.
    pub mend_routes: bool,
    /// It follows the enemy groups it sees, where each heads and what it is
    /// worth: it meets a group on its way to its buildings or miners before
    /// it gets there, with enough to beat it, and answers each raid apart.
    pub read_groups: bool,
    /// An attack counts the enemy groups it sees far from the target, which
    /// would come back too late to defend it, as only partly there.
    pub strike_away: bool,
    /// Its fast vehicles hunt enemy miners, refineries and small groups
    /// caught far from the enemy army and the defenses it knows.
    pub hunt_exposed: bool,
    /// Scouts only come from free units, wait out their cooldown after death
    /// even when the army is small, respect lethal routes while finding the
    /// enemy, and watch the map only with cheap units.
    pub cheap_scout: bool,
    /// Suppresses native computer auto-hijacks (`RespondToBaseAttack` and
    /// building-step `area_guard_post_off_building`) for commander-led houses.
    pub commander_control: bool,
    /// Keeps air strikes, base defense, pickets, drone hunts and spent
    /// attacks cohesive instead of trickling units 1 by 1.
    pub group_forces: bool,
    /// Techs into Radar, Battle Lab and economy multipliers (Ore Purifier /
    /// Industrial Plant), scales Yuri Slave Miners, skips wall spam, avoids
    /// land-map ship waste, captures tech in parallel, and bounds the unseen
    /// enemy army estimate.
    pub smart_macro: bool,
    /// Relocates or builds an MCV to reach water for a Naval Yard on inland
    /// island starts, expands with a second MCV to rich remote ore fields, and
    /// places new Refineries and Naval Yards at the best Construction Yard.
    pub expand_bases: bool,
    /// A new refinery goes where the most ore that no refinery of its house
    /// serves lies within reach of its construction yards
    /// (`sim::ai_ore_sites`); with no such site, where the base's own search
    /// puts it. Off in the stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`).
    pub refinery_at_ore: bool,
    /// When it wants an MCV its player may not build yet, it builds the
    /// building the MCV's `Prerequisite=` lacks first (a service depot in
    /// the retail rules). Off in the stable profile; on for the selectable
    /// VERA AI (`vera_ai_adaptive.ini`).
    pub mcv_prerequisites: bool,
    /// With no barracks standing once it has its first refineries, it wants
    /// one back ahead of the buildings it brings forward (low power and its
    /// first war factory aside). Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub rebuild_barracks: bool,
    /// With `refinery_at_ore`: besides one more refinery each 6000 frames
    /// (up to 4), past its first two the commander builds one more, ahead of
    /// its radar, battle lab and multipliers, while a site it may build on
    /// holds 4000 of ore that no refinery of it serves, up to 6 standing.
    /// Off in the stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`).
    pub refineries_per_field: bool,
    /// With `refinery_at_ore`: a refinery past its first two that the
    /// clock adds (one more each 6000 frames) waits for a site it may build
    /// on that holds 1500 of ore no refinery of it serves, and ore counts
    /// for a site only where a harvester gets to it from one of its
    /// construction yards. Off in the stable profile; on for the selectable
    /// VERA AI (`vera_ai_adaptive.ini`).
    pub refinery_needs_ore: bool,
    /// With `expand_bases`: it builds an MCV for the shore only when no way
    /// by land to the enemy can be opened (a wall, or a broken bridge that a
    /// repair hut on its side can mend), and takes a shore site only by water
    /// that reaches the enemy. Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub shore_check: bool,
    /// A tech building it builds (one that neither makes units nor
    /// defends, nor gathers, nor serves units: radar, battle lab, ore
    /// purifier, industrial plant, spy satellite, superweapons, a reactor
    /// that explodes) goes where it is safest from what it knows: away from
    /// the side its enemies come from, out of reach of enemy ships from the
    /// water, clear of its construction yards, factories and refineries
    /// (farther for a building that explodes when it dies), near its
    /// defenses (`sim::ai_tech_sites`). Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub tech_siting: bool,
    /// It walls such a building in once it stands (not a Cloning Vats,
    /// whose clones walk out), where it can build walls, has the money and
    /// the ring round it is open and leaves a way round it, away from its
    /// factories' and refineries' doors; a building it sites itself later
    /// keeps a cell free of those walls. Off in the stable profile; on for
    /// the selectable VERA AI.
    pub tech_walls: bool,
    /// Each time one of its harvesters sets out empty, or has stood idle or
    /// works a spent field, it goes to the ore field that brings the most per
    /// frame for its trip: the ore's worth, the way there and back, what its
    /// other harvesters there take first, leaving out fields by the enemy
    /// or where its harvesters were lost lately
    /// (`sim::vera_commander::harvester_route`). Off in the stable profile;
    /// on for the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub harvester_route: bool,
    /// While its land army reaches no enemy (an island map), it plans at
    /// most this many war factories in all, whatever `WarFactoryCounts=`
    /// allows: ships come from naval yards, and the extra war factories only
    /// build land units that must wait for transports. 0: off. Off in the
    /// stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`), together with `island_defenses`.
    pub island_factories: i32,
    /// While its land army reaches no enemy and no enemy that came over the
    /// water (an infantry or land vehicle, not a ship, a flier or a miner)
    /// was seen lately within 8 cells of its buildings, it adds no base
    /// defense to its base plan once
    /// this many stand, whatever its money. Anti-aircraft-only defenses do
    /// not count (one that also hits the ground does), but its next defense
    /// waits whatever kind it would be. While such an enemy is there, the
    /// usual rule holds. 0: off. Off in the stable profile; on
    /// for the selectable VERA AI (`vera_ai_adaptive.ini`), together with
    /// `island_factories`: alone, the money it saves goes into more
    /// defenses.
    pub island_defenses: i32,
    /// A naval yard or war factory it builds where an enemy ship it knows
    /// of (not lost from its last place) would have it within its longest
    /// weapon's reach and 2 cells goes up at the nearest site that no such
    /// ship reaches, if it finds one. A ship that may not fire at land
    /// (`LandTargeting=1`) counts only for a naval yard. Off in the stable profile; on for the
    /// selectable VERA AI (`vera_ai_adaptive.ini`).
    pub safe_factory_sites: bool,
    /// With no way over the water for its land units (its land army reaches
    /// no enemy, and it has no naval yard, no construction yard and no
    /// vehicle that deploys into one), its war factory and barracks build
    /// land units to guard its home until its army is worth this much,
    /// instead of stopping at 6000. 0: off. Off in the stable profile; on
    /// for the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub stranded_army: i32,
    /// Coordinates multi-prong flank wings, adaptive siege production and
    /// standoff (including Siege Chopper deployment and Floating Disc power
    /// drain), commander Iron Curtain / Chronosphere launches, Allied Spy
    /// infiltration, C4 sabotage, synced airstrikes, and defense-routed
    /// harvester hunts.
    pub multi_tactics: bool,
    /// Virtual Ore Purifiers added to the Brutal commander's ore and gems
    /// deposits (each adds `PurifierBonus=`), stacking with real Ore
    /// Purifiers; `0` means no virtual purifiers.
    pub virtual_purifiers: i32,
    /// It drops its paratroopers the moment a drop is ready, by a clear
    /// chance in the enemy's base (the target of an attack under way, or a
    /// refinery without anti-aircraft or guards it knows of), else at
    /// home: by a raid on its base, else where its army gathers. Off: the
    /// House AI drops them on the enemy's base. Off in the stable profile;
    /// on for the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub para_drops: bool,
    /// It keeps spare power: a power plant goes ahead of the base plan's
    /// next building while on low power, or once it has a war factory and
    /// its refineries while its spare power is below its biggest plant's
    /// output (two plants' with a battle lab or defenses draining over 30%)
    /// capped at a quarter of its drain, or below a quarter of its defenses'
    /// drain (`vera_commander::power_margin`).
    /// Off in the stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`).
    pub power_margin: bool,
    /// While it wants spare power (`power_margin`), idle infantry at home
    /// goes into the free seats of its Bio Reactors (`InfantryAbsorb=`,
    /// `ExtraPower=`), the cheapest first, before a power plant: only
    /// infantry costing no more than the power it adds would cost as a new
    /// reactor (`vera_commander::army::bio_reactors`). It builds no infantry
    /// for this. Off in the stable profile; on for the selectable VERA AI
    /// (`vera_ai_adaptive.ini`).
    pub fill_bio_reactors: bool,
    /// Coordinates 2+ mutually allied VERA AI commanders with shared strategic
    /// posture (passive buildup, staged combined assault with dynamic flank/split
    /// roles for 3+ allies, and mutual defense/relief) using intent/status only,
    /// never hidden fog-of-war intel (`vera_commander::team`). Off in the stable
    /// profile; on for the selectable VERA AI (`vera_ai_adaptive.ini`).
    pub team_command: bool,
    /// Allow earlier expansion to remote ore fields, up to three yards.
    /// Only the adaptive profile enables this by default.
    pub expand_early: bool,
    /// For test opponents: the unit types (names) it builds, where a
    /// factory can build one of them; else what the fight model picks.
    /// Empty: no such limit.
    pub favor_units: Vec<String>,
    /// For test opponents: it never attacks; its army stays home and
    /// defends its base.
    pub turtle: bool,
}

impl Default for BrainTuning {
    fn default() -> Self {
        Self {
            think_frames: 30,
            rally_distance: 14,
            rally_radius: 9,
            home_rally: false,
            base_radius: 13,
            attack_percent: 140,
            min_attack_value: 6000,
            full_attack_value: 24000,
            full_attack_percent: 85,
            retreat_percent: 170,
            defend_percent: 150,
            guard_radius: 10,
            leash: 9,
            step_percent: 65,
            step_cells: 14,
            air_percent: 35,
            infantry_credits: 1200,
            memory_frames: 5400,
            gather_frames: 2700,
            scout_frames: 900,
            prior_enemy: Vec::new(),
            enemy_spend_percent: 60,
            focus_fire: true,
            house_fire: false,
            rich_infantry_credits: 5000,
            power_targets: true,
            mend_bridges: true,
            deploy_infantry: true,
            search_map: true,
            ferry_transports: 6,
            garrison: false,
            keep_manned_bunkers: false,
            routes: true,
            air_routes: false,
            keep_scouting: true,
            guard: true,
            guard_percent: 100,
            home_guard_percent: 0,
            air_guard_percent: 0,
            air_guard_ships: false,
            air_defense: false,
            tower_caps: false,
            spy_watch: 0,
            spy_watch_percent: 25,
            spy_watch_frames: 5400,
            spy_watch_credits: 1000,
            save_for_best: 0,
            raid_land_first: false,
            ferry_walkers: false,
            radar_frames: 4500,
            lab_frames: 9000,
            ferry_odds: true,
            finish_crossings: false,
            recheck_targets: false,
            kite_air: false,
            fill_carriers: true,
            crew_plan: false,
            air_drops: false,
            drop_lessons: true,
            air_lessons: false,
            hidden_army: false,
            rate_garrisons: true,
            claim_each_garrison: false,
            skip_tank_bunkers: false,
            keep_capture_fate: false,
            air_front: true,
            balance_fronts: true,
            hold_drones: true,
            drone_percent: 50,
            trust_odds: true,
            repulses: false,
            shun_army: true,
            blow_bridges: false,
            mend_ways: true,
            repairable_reach: false,
            reach_refresh: false,
            mend_routes: false,
            read_groups: true,
            strike_away: true,
            hunt_exposed: true,
            cheap_scout: true,
            commander_control: true,
            group_forces: true,
            next_gen: false,
            smart_macro: true,
            expand_bases: true,
            refinery_at_ore: false,
            mcv_prerequisites: false,
            rebuild_barracks: false,
            refineries_per_field: false,
            refinery_needs_ore: false,
            shore_check: false,
            tech_siting: false,
            tech_walls: false,
            harvester_route: false,
            island_factories: 0,
            island_defenses: 0,
            safe_factory_sites: false,
            stranded_army: 0,
            multi_tactics: false,
            virtual_purifiers: 0,
            para_drops: false,
            power_margin: false,
            fill_bio_reactors: false,
            team_command: false,
            expand_early: false,
            favor_units: Vec::new(),
            turtle: false,
        }
    }
}

impl BrainTuning {
    /// Early production changes require base expansion to be enabled.
    pub fn early_expansion_enabled(&self) -> bool {
        self.expand_bases && self.expand_early
    }

    fn read(section: &IniSection) -> Self {
        let default = Self::default();
        let int = |key: &str, value: i32| section.read_int(key, value);
        Self {
            think_frames: int("ThinkFrames", default.think_frames).max(1),
            rally_distance: int("RallyDistance", default.rally_distance),
            rally_radius: int("RallyRadius", default.rally_radius).max(1),
            home_rally: section.read_bool("HomeRally", default.home_rally),
            base_radius: int("BaseRadius", default.base_radius),
            attack_percent: int("AttackPercent", default.attack_percent),
            min_attack_value: int("MinAttackValue", default.min_attack_value),
            full_attack_value: int("FullAttackValue", default.full_attack_value),
            full_attack_percent: int("FullAttackPercent", default.full_attack_percent),
            retreat_percent: int("RetreatPercent", default.retreat_percent),
            defend_percent: int("DefendPercent", default.defend_percent),
            guard_radius: int("GuardRadius", default.guard_radius),
            leash: int("Leash", default.leash).max(1),
            step_percent: int("StepPercent", default.step_percent),
            step_cells: int("StepCells", default.step_cells).max(2),
            air_percent: int("AirPercent", default.air_percent),
            infantry_credits: int("InfantryCredits", default.infantry_credits),
            memory_frames: int("MemoryFrames", default.memory_frames).max(0),
            gather_frames: int("GatherFrames", default.gather_frames).max(0),
            scout_frames: int("ScoutFrames", default.scout_frames).max(1),
            prior_enemy: section
                .read_list("PriorEnemy", 512)
                .map(|names| names.into_iter().map(str::to_owned).collect())
                .unwrap_or_default(),
            enemy_spend_percent: int("EnemySpendPercent", default.enemy_spend_percent).max(0),
            focus_fire: section.read_bool("FocusFire", default.focus_fire),
            house_fire: section.read_bool("HouseFire", default.house_fire),
            rich_infantry_credits: int("RichInfantryCredits", default.rich_infantry_credits).max(0),
            power_targets: section.read_bool("PowerTargets", default.power_targets),
            mend_bridges: section.read_bool("MendBridges", default.mend_bridges),
            deploy_infantry: section.read_bool("DeployInfantry", default.deploy_infantry),
            search_map: section.read_bool("SearchMap", default.search_map),
            ferry_transports: int("FerryTransports", default.ferry_transports).max(1),
            garrison: section.read_bool("Garrison", default.garrison),
            keep_manned_bunkers: section
                .read_bool("KeepMannedBunkers", default.keep_manned_bunkers),
            routes: section.read_bool("Routes", default.routes),
            air_routes: section.read_bool("AirRoutes", default.air_routes),
            keep_scouting: section.read_bool("KeepScouting", default.keep_scouting),
            guard: section.read_bool("Guard", default.guard),
            guard_percent: int("GuardPercent", default.guard_percent).max(0),
            home_guard_percent: int("HomeGuardPercent", default.home_guard_percent).max(0),
            air_guard_percent: int("AirGuardPercent", default.air_guard_percent).max(0),
            air_guard_ships: section.read_bool("AirGuardShips", default.air_guard_ships),
            air_defense: section.read_bool("AirDefense", default.air_defense),
            tower_caps: section.read_bool("TowerCaps", default.tower_caps),
            spy_watch: int("SpyWatch", default.spy_watch).max(0),
            spy_watch_percent: int("SpyWatchPercent", default.spy_watch_percent).max(0),
            spy_watch_frames: int("SpyWatchFrames", default.spy_watch_frames).max(0),
            spy_watch_credits: int("SpyWatchCredits", default.spy_watch_credits).max(0),
            save_for_best: int("SaveForBest", default.save_for_best).clamp(0, 100),
            raid_land_first: section.read_bool("RaidLandFirst", default.raid_land_first),
            ferry_walkers: section.read_bool("FerryWalkers", default.ferry_walkers),
            radar_frames: int("RadarFrames", default.radar_frames).max(0),
            lab_frames: int("LabFrames", default.lab_frames).max(0),
            ferry_odds: section.read_bool("FerryOdds", default.ferry_odds),
            finish_crossings: section.read_bool("FinishCrossings", default.finish_crossings),
            recheck_targets: section.read_bool("RecheckTargets", default.recheck_targets),
            kite_air: section.read_bool("KiteAir", default.kite_air),
            fill_carriers: section.read_bool("FillCarriers", default.fill_carriers),
            crew_plan: section.read_bool("CrewPlan", default.crew_plan),
            air_drops: section.read_bool("AirDrops", default.air_drops),
            drop_lessons: section.read_bool("DropLessons", default.drop_lessons),
            air_lessons: section.read_bool("AirLessons", default.air_lessons),
            hidden_army: section.read_bool("HiddenArmy", default.hidden_army),
            rate_garrisons: section.read_bool("RateGarrisons", default.rate_garrisons),
            claim_each_garrison: section
                .read_bool("ClaimEachGarrison", default.claim_each_garrison),
            skip_tank_bunkers: section.read_bool("SkipTankBunkers", default.skip_tank_bunkers),
            keep_capture_fate: section.read_bool("KeepCaptureFate", default.keep_capture_fate),
            air_front: section.read_bool("AirFront", default.air_front),
            balance_fronts: section.read_bool("BalanceFronts", default.balance_fronts),
            hold_drones: section.read_bool("HoldDrones", default.hold_drones),
            drone_percent: int("DronePercent", default.drone_percent),
            trust_odds: section.read_bool("TrustOdds", default.trust_odds),
            repulses: section.read_bool("Repulses", default.repulses),
            shun_army: section.read_bool("ShunArmy", default.shun_army),
            blow_bridges: section.read_bool("BlowBridges", default.blow_bridges),
            mend_ways: section.read_bool("MendWays", default.mend_ways),
            repairable_reach: section.read_bool("RepairableReach", default.repairable_reach),
            reach_refresh: section.read_bool("ReachRefresh", default.reach_refresh),
            mend_routes: section.read_bool("MendRoutes", default.mend_routes),
            read_groups: section.read_bool("ReadGroups", default.read_groups),
            strike_away: section.read_bool("StrikeAway", default.strike_away),
            hunt_exposed: section.read_bool("HuntExposed", default.hunt_exposed),
            cheap_scout: section.read_bool("CheapScout", default.cheap_scout),
            commander_control: section.read_bool("CommanderControl", default.commander_control),
            group_forces: section.read_bool("GroupForces", default.group_forces),
            next_gen: section.read_bool("NextGen", default.next_gen),
            smart_macro: section.read_bool("SmartMacro", default.smart_macro),
            expand_bases: section.read_bool("ExpandBases", default.expand_bases),
            refinery_at_ore: section.read_bool("RefineryAtOre", default.refinery_at_ore),
            mcv_prerequisites: section.read_bool("McvPrerequisites", default.mcv_prerequisites),
            rebuild_barracks: section.read_bool("RebuildBarracks", default.rebuild_barracks),
            refineries_per_field: section
                .read_bool("RefineriesPerField", default.refineries_per_field),
            refinery_needs_ore: section.read_bool("RefineryNeedsOre", default.refinery_needs_ore),
            // Older benchmark profiles supply the entire tuning file.
            shore_check: section.read_bool(
                "ShoreCheck",
                section.read_bool("ShorePackCheck", default.shore_check),
            ),
            tech_siting: section.read_bool("TechSiting", default.tech_siting),
            tech_walls: section.read_bool("TechWalls", default.tech_walls),
            harvester_route: section.read_bool("HarvesterRoute", default.harvester_route),
            island_factories: int("IslandFactories", default.island_factories).max(0),
            island_defenses: int("IslandDefenses", default.island_defenses).max(0),
            safe_factory_sites: section.read_bool("SafeFactorySites", default.safe_factory_sites),
            stranded_army: int("StrandedArmy", default.stranded_army).max(0),
            multi_tactics: section.read_bool("MultiTactics", default.multi_tactics),
            virtual_purifiers: int("VirtualPurifiers", default.virtual_purifiers).max(0),
            para_drops: section.read_bool("ParaDrops", default.para_drops),
            power_margin: section.read_bool("PowerMargin", default.power_margin),
            fill_bio_reactors: section.read_bool("FillBioReactors", default.fill_bio_reactors),
            team_command: section.read_bool("TeamCommand", default.team_command),
            expand_early: section.read_bool("ExpandEarly", default.expand_early),
            favor_units: section
                .read_list("FavorUnits", 512)
                .map(|names| {
                    names
                        .into_iter()
                        .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case("none"))
                        .map(str::to_owned)
                        .collect()
                })
                .unwrap_or_default(),
            turtle: section.read_bool("Turtle", default.turtle),
        }
    }
}

/// A development hook for head-to-head tuning: `sim-bench --vera-ai-ini`
/// replaces the built-in `vera_ai.ini` for the whole process before any
/// rules load. The game never sets it, so every machine of a match reads
/// the same built-in values.
static TUNING_OVERRIDE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

/// Install [`TUNING_OVERRIDE`]; only the first call takes effect.
pub fn set_tuning_override(text: String) {
    let _ = TUNING_OVERRIDE.set(text);
}

/// A development hook for head-to-head runs: `sim-bench
/// --seat-vera-ai-ini SEAT:PATH` gives a computer house VERA AI values of
/// its own, a whole `vera_ai.ini`, so two settings play each other in one
/// build. A house reads the one its bench handicap names
/// (`crate::sim::house_state::BenchHandicap::vera_seat`). The game never
/// sets it.
static SEAT_OVERRIDES: std::sync::OnceLock<Vec<VeraAiRules>> = std::sync::OnceLock::new();

/// Install [`SEAT_OVERRIDES`], each text one `vera_ai.ini`; only the first
/// call takes effect.
pub fn set_seat_overrides(texts: &[String]) {
    let _ = SEAT_OVERRIDES.set(
        texts
            .iter()
            .map(|text| VeraAiRules::from_text(text))
            .collect(),
    );
}

/// The values [`set_seat_overrides`] installed `index`th, counted from 1.
pub fn seat_override(index: u8) -> Option<&'static VeraAiRules> {
    SEAT_OVERRIDES
        .get()?
        .get(usize::from(index).checked_sub(1)?)
}

impl VeraAiRules {
    /// The values built into the game.
    pub fn built_in() -> Self {
        Self::from_text(
            TUNING_OVERRIDE
                .get()
                .map_or(include_str!("vera_ai.ini"), String::as_str),
        )
    }

    /// The values a `vera_ai.ini` text sets.
    fn from_text(text: &str) -> Self {
        Self::from_ini(&IniFile::from_str(text))
    }

    /// The adaptive opponent shares the stable profile's defaults, including
    /// income. Only the settings in its overlay differ.
    fn adaptive() -> &'static Self {
        static ADAPTIVE: std::sync::OnceLock<VeraAiRules> = std::sync::OnceLock::new();
        ADAPTIVE.get_or_init(|| Self::adaptive_settings(TUNING_OVERRIDE.get().map(String::as_str)))
    }

    fn adaptive_settings(replacement: Option<&str>) -> Self {
        // sim-bench supplies a complete tuning file, including its choice
        // of NextGen. Do not silently layer shipped values over the trial.
        if let Some(text) = replacement {
            return Self::from_text(text);
        }
        let mut ini = IniFile::from_str(include_str!("vera_ai.ini"));
        ini.merge(&IniFile::from_str(include_str!("vera_ai_adaptive.ini")));
        Self::from_ini(&ini)
    }

    fn from_ini(ini: &IniFile) -> Self {
        let mut rules = ini.section("VeraAI").map_or_else(Self::default, Self::read);
        if let Some(section) = ini.section("VeraAIBrain") {
            rules.brain_tuning = BrainTuning::read(section);
        }
        rules
    }

    /// `[VeraAIBrain]`.
    pub fn brain_tuning(&self) -> &BrainTuning {
        &self.brain_tuning
    }

    /// `[VeraAI]`. Each list reads as the match's own key does
    /// (`DifficultyClass::ReadINI_IntVector @ 0x00475D70`); `RepairDelay=`
    /// reads each comma-separated token as ReadDouble reads one value.
    fn read(section: &IniSection) -> Self {
        let list = |key: &str| section.read_int_list(key);
        Self {
            team_delays: list("TeamDelays"),
            total_ai_team_cap: list("TotalAITeamCap"),
            minimum_ai_defensive_teams: list("MinimumAIDefensiveTeams"),
            maximum_ai_defensive_teams: list("MaximumAIDefensiveTeams"),
            base_defense_counts: [
                list("AlliedBaseDefenseCounts"),
                list("SovietBaseDefenseCounts"),
                list("ThirdBaseDefenseCounts"),
            ],
            repair_delay: section
                .read_list("RepairDelay", 0x200)
                .map(|tokens| tokens.into_iter().map(parse_read_double).collect()),
            ai_super_defense_probability: list("AISuperDefenseProbability"),
            disabled_disguise_detection_percent: list("DisabledDisguiseDetectionPercent"),
            ai_auto_deploy_frame_delay: list("AIAutoDeployFrameDelay"),
            extra_factory_credits: list("ExtraFactoryCredits"),
            war_factory_counts: list("WarFactoryCounts"),
            brain: list("Brain"),
            brain_tuning: BrainTuning::default(),
        }
    }
}

/// Preserve the historical rules root for mods with their own rules.
/// Old recordings can depend on this default and the resulting rules digest.
/// New skirmish choices select their controller independently.
pub(crate) fn mod_scenario_root(root: Cow<'_, IniFile>) -> Cow<'_, IniFile> {
    if root
        .section("General")
        .is_some_and(|general| general.is_present("VeraAI"))
    {
        return root;
    }
    let mut root = root.into_owned();
    root.merge_source_sections(&IniFile::from_str("[General]\nVeraAI=no\n"), true);
    Cow::Owned(root)
}

/// The AI values one house reads: VERA AI's where the house plays VERA AI
/// and VERA AI sets the key, else the match's rules.
#[derive(Clone, Copy)]
pub struct AiRules<'a> {
    pub rules: &'a RuleSet,
    vera: Option<&'a VeraAiRules>,
}

impl<'a> AiRules<'a> {
    pub fn new(rules: &'a RuleSet, profile: AiProfile) -> Self {
        let vera = match profile {
            AiProfile::Original => None,
            AiProfile::Vera => Some(rules.vera_ai()),
            AiProfile::Adaptive => Some(VeraAiRules::adaptive()),
        };
        Self { rules, vera }
    }

    /// A VERA AI house's values where `vera` stands for the built-in ones
    /// (a sim-bench seat's own, [`seat_override`]).
    pub fn with_vera(rules: &'a RuleSet, vera: &'a VeraAiRules) -> Self {
        Self {
            rules,
            vera: Some(vera),
        }
    }

    fn list(&self, vera: fn(&VeraAiRules) -> &Option<Vec<i32>>, own: &'a [i32]) -> &'a [i32] {
        self.vera
            .and_then(|vera_rules| vera(vera_rules).as_deref())
            .unwrap_or(own)
    }

    /// `[General] TeamDelays=`: frames between team-creation checks.
    pub fn team_delays(&self) -> &'a [i32] {
        self.list(|v| &v.team_delays, &self.rules.general.team_delays)
    }

    /// `[General] TotalAITeamCap=`.
    pub fn total_ai_team_cap(&self) -> &'a [i32] {
        self.list(
            |v| &v.total_ai_team_cap,
            &self.rules.general.total_ai_team_cap,
        )
    }

    /// `[General] MinimumAIDefensiveTeams=`.
    pub fn minimum_ai_defensive_teams(&self) -> &'a [i32] {
        self.list(
            |v| &v.minimum_ai_defensive_teams,
            &self.rules.general.minimum_ai_defensive_teams,
        )
    }

    /// `[General] MaximumAIDefensiveTeams=`.
    pub fn maximum_ai_defensive_teams(&self) -> &'a [i32] {
        self.list(
            |v| &v.maximum_ai_defensive_teams,
            &self.rules.general.maximum_ai_defensive_teams,
        )
    }

    /// `[General] AISuperDefenseProbability=`. Original RA2's game.exe
    /// reads no such key, so in RA2 Mode VERA AI keeps the match's.
    pub fn ai_super_defense_probability(&self) -> &'a [i32] {
        let own = &self.rules.general.ai_super_defense_probability;
        if self.rules.ra2() {
            return own;
        }
        self.list(|v| &v.ai_super_defense_probability, own)
    }

    /// `[General] DisabledDisguiseDetectionPercent=`.
    pub fn disabled_disguise_detection_percent(&self) -> &'a [i32] {
        self.list(
            |v| &v.disabled_disguise_detection_percent,
            &self.rules.general.disabled_disguise_detection_percent,
        )
    }

    /// `[General] AIAutoDeployFrameDelay=`.
    pub fn ai_auto_deploy_frame_delay(&self) -> &'a [i32] {
        self.list(
            |v| &v.ai_auto_deploy_frame_delay,
            &self.rules.general.ai_auto_deploy_frame_delay,
        )
    }

    /// VERA AI's base-defense counts for side 0 to 2; `None` where the house
    /// reads the match's (its side's Ares `AI.BaseDefenseCounts=` or the
    /// side-index list).
    pub fn vera_base_defense_counts(&self, side: i32) -> Option<&'a [i32]> {
        let index = usize::try_from(side).ok()?;
        self.vera?.base_defense_counts.get(index)?.as_deref()
    }

    /// VERA AI's `RepairDelay=` list; `None` where the house keeps its
    /// difficulty row's.
    pub fn vera_repair_delay(&self) -> Option<&'a [f64]> {
        self.vera?.repair_delay.as_deref()
    }

    /// VERA AI's `ExtraFactoryCredits=`: the money it holds before it plans
    /// another war factory; `None` for Original AI, which plans one.
    pub fn vera_extra_factory_credits(&self) -> Option<&'a [i32]> {
        self.vera?.extra_factory_credits.as_deref()
    }

    /// VERA AI's `WarFactoryCounts=`: the most war factories it plans, the
    /// first included.
    pub fn vera_war_factory_counts(&self) -> Option<&'a [i32]> {
        self.vera?.war_factory_counts.as_deref()
    }

    /// VERA AI's `Brain=`: nonzero where its commander plays the house;
    /// `None` for Original AI.
    pub fn vera_brain(&self) -> Option<&'a [i32]> {
        self.vera?.brain.as_deref()
    }

    /// `[VeraAIBrain]`: the commander's values; `None` for Original AI.
    pub fn vera_brain_tuning(&self) -> Option<&'a BrainTuning> {
        Some(&self.vera?.brain_tuning)
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    /// Stepping back from slow fliers is VERA AI's: the historical
    /// commanders keep their anti-aircraft as they were, so their replays
    /// and saves stay as they were.
    #[test]
    fn kite_air_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().kite_air);
        assert!(!VeraAiRules::built_in().brain_tuning().kite_air);
        assert!(VeraAiRules::adaptive_settings(None).brain_tuning().kite_air);
    }

    /// Repairable reach, the refresh and the mending by what a bridge opens
    /// are VERA AI's: the historical commanders keep their reach as it was,
    /// so their replays and saves stay as they were.
    #[test]
    fn repairable_reach_keys_are_on_for_vera_ai_only() {
        for tuning in [
            BrainTuning::default(),
            VeraAiRules::built_in().brain_tuning().clone(),
        ] {
            assert!(!tuning.repairable_reach);
            assert!(!tuning.reach_refresh);
            assert!(!tuning.mend_routes);
        }
        let adaptive = VeraAiRules::adaptive_settings(None).brain_tuning().clone();
        assert!(adaptive.repairable_reach);
        assert!(adaptive.reach_refresh);
        assert!(adaptive.mend_routes);
        let custom = VeraAiRules::from_text(
            "[VeraAIBrain]\nRepairableReach=yes\nReachRefresh=no\nMendRoutes=yes\n",
        );
        let tuning = custom.brain_tuning();
        assert!(tuning.repairable_reach);
        assert!(!tuning.reach_refresh);
        assert!(tuning.mend_routes);
    }

    /// Finishing the crossings under way is VERA AI's: the historical
    /// commanders keep their ferries as they were, so their replays and saves
    /// stay as they were.
    #[test]
    fn finish_crossings_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().finish_crossings);
        assert!(!VeraAiRules::built_in().brain_tuning().finish_crossings);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .finish_crossings
        );
    }

    /// Rechecking unseen targets is VERA AI's: the historical commanders
    /// keep their targets as they were.
    #[test]
    fn recheck_targets_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().recheck_targets);
        assert!(!VeraAiRules::built_in().brain_tuning().recheck_targets);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .recheck_targets
        );
    }

    #[test]
    fn vera_seat_respects_the_complete_benchmark_override() {
        let custom =
            "[VeraAI]\nWarFactoryCounts=4,1,1\n[VeraAIBrain]\nNextGen=no\nRallyDistance=23\n";
        let tuned = VeraAiRules::adaptive_settings(Some(custom));
        assert_eq!(tuned, VeraAiRules::from_text(custom));
        assert!(!tuned.brain_tuning().next_gen);
        assert_eq!(tuned.brain_tuning().rally_distance, 23);
        assert!(VeraAiRules::adaptive_settings(None).brain_tuning().next_gen);
    }

    /// Building an MCV's missing prerequisite is VERA AI's: the historical
    /// commanders keep their base plans, so their replays and saves stay as
    /// they were.
    #[test]
    fn mcv_prerequisites_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().mcv_prerequisites);
        assert!(!VeraAiRules::built_in().brain_tuning().mcv_prerequisites);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .mcv_prerequisites
        );
    }

    /// The rally point at the base's edge is VERA AI's
    /// (`vera_ai_adaptive.ini`): the built-in file leaves it off, so the
    /// historical commanders keep their replays and saves.
    #[test]
    fn home_rally_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().home_rally);
        assert!(!VeraAiRules::built_in().brain_tuning().home_rally);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .home_rally
        );
        let on = VeraAiRules::from_text("[VeraAIBrain]\nHomeRally=yes\n");
        assert!(on.brain_tuning().home_rally);
    }

    /// Each key the built-in file sets reads as a list for the three
    /// difficulties.
    #[test]
    fn built_in_file_sets_its_keys_for_three_difficulties() {
        let rules = VeraAiRules::built_in();
        let lists = [
            &rules.team_delays,
            &rules.total_ai_team_cap,
            &rules.base_defense_counts[0],
            &rules.base_defense_counts[1],
            &rules.base_defense_counts[2],
            &rules.ai_super_defense_probability,
            &rules.disabled_disguise_detection_percent,
            &rules.ai_auto_deploy_frame_delay,
            &rules.extra_factory_credits,
            &rules.war_factory_counts,
            &rules.brain,
        ];
        for list in lists {
            assert_eq!(list.as_ref().map(Vec::len), Some(3), "{list:?}");
        }
        assert_eq!(rules.repair_delay.as_ref().map(Vec::len), Some(3));
    }

    /// game.exe reads no `AISuperDefenseProbability=`: in RA2 Mode VERA AI
    /// keeps the match's list.
    #[test]
    fn ra2_vera_ai_keeps_the_matchs_super_defense_probability() {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nAISuperDefenseProbability=1,2,3\n",
        ))
        .unwrap();
        let vera = |rules: &RuleSet| {
            AiRules::new(rules, AiProfile::Vera)
                .ai_super_defense_probability()
                .to_vec()
        };
        assert_ne!(vera(&rules), vec![1, 2, 3]);
        rules.set_ra2_for_test(true);
        assert_eq!(vera(&rules), vec![1, 2, 3]);
    }

    /// The home guard floor and the anti-aircraft guard are VERA AI's: the
    /// historical commanders keep playing without them, so their replays
    /// and saves stay as they were.
    #[test]
    fn home_and_air_guards_are_on_for_vera_ai_only() {
        let default = BrainTuning::default();
        assert_eq!(
            (default.home_guard_percent, default.air_guard_percent),
            (0, 0)
        );
        let built_in = VeraAiRules::built_in();
        let stable = built_in.brain_tuning();
        assert_eq!(
            (stable.home_guard_percent, stable.air_guard_percent),
            (0, 0)
        );
        let adaptive = VeraAiRules::adaptive_settings(None);
        let tuning = adaptive.brain_tuning();
        assert_eq!(
            (tuning.home_guard_percent, tuning.air_guard_percent),
            (15, 100)
        );
        let negative =
            VeraAiRules::from_text("[VeraAIBrain]\nHomeGuardPercent=-5\nAirGuardPercent=-1\n");
        let clamped = negative.brain_tuning();
        assert_eq!(
            (clamped.home_guard_percent, clamped.air_guard_percent),
            (0, 0)
        );
    }

    /// Claiming each nearby garrison is VERA AI's: the historical commanders
    /// keep manning them as before, so their replays and saves stay as they
    /// were.
    #[test]
    fn claim_each_garrison_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().claim_each_garrison);
        assert!(!VeraAiRules::built_in().brain_tuning().claim_each_garrison);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .claim_each_garrison
        );
    }

    /// Ore-side refineries are VERA AI's: the historical commanders keep
    /// placing them as before, so their replays and saves stay as they were.
    #[test]
    fn refinery_at_ore_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().refinery_at_ore);
        assert!(!VeraAiRules::built_in().brain_tuning().refinery_at_ore);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .refinery_at_ore
        );
    }

    /// A refinery per ore field is VERA AI's: the historical commanders keep
    /// the refinery schedule, so their replays and saves stay as they were.
    #[test]
    fn refineries_per_field_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().refineries_per_field);
        assert!(!VeraAiRules::built_in().brain_tuning().refineries_per_field);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .refineries_per_field
        );
    }

    /// Refineries that wait for ore are VERA AI's: the historical
    /// commanders keep the refinery schedule, so their replays and saves
    /// stay as they were.
    #[test]
    fn refinery_needs_ore_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().refinery_needs_ore);
        assert!(!VeraAiRules::built_in().brain_tuning().refinery_needs_ore);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .refinery_needs_ore
        );
    }

    /// The adaptive profile checks land access before building a coastal MCV.
    #[test]
    fn shore_check_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().shore_check);
        assert!(!VeraAiRules::built_in().brain_tuning().shore_check);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .shore_check
        );
    }

    #[test]
    fn shore_check_takes_precedence_over_the_older_benchmark_key() {
        let read = |text: &str| {
            VeraAiRules::adaptive_settings(Some(text))
                .brain_tuning()
                .shore_check
        };
        assert!(read("[VeraAIBrain]\nShorePackCheck=yes\n"));
        assert!(!read("[VeraAIBrain]\nShorePackCheck=yes\nShoreCheck=no\n"));
        assert!(read("[VeraAIBrain]\nShoreCheck=yes\nShorePackCheck=no\n"));
    }

    /// Air routes are VERA AI's: the historical commanders keep striking
    /// as before, so their replays and saves stay as they were.
    #[test]
    fn air_routes_are_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().air_routes);
        assert!(!VeraAiRules::built_in().brain_tuning().air_routes);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .air_routes
        );
    }

    /// Safe tech sites and their walls are VERA AI's: the historical
    /// commanders keep placing their buildings as before, so their replays
    /// and saves stay as they were.
    #[test]
    fn tech_siting_and_walls_are_on_for_vera_ai_only() {
        let default = BrainTuning::default();
        assert!(!default.tech_siting && !default.tech_walls);
        let stable = VeraAiRules::built_in().brain_tuning().clone();
        assert!(!stable.tech_siting && !stable.tech_walls);
        let adaptive = VeraAiRules::adaptive_settings(None).brain_tuning().clone();
        assert!(adaptive.tech_siting && adaptive.tech_walls);
    }

    /// Harvester routes are VERA AI's: the historical commanders' harvesters
    /// keep searching as before, so their replays and saves stay as they were.
    #[test]
    fn harvester_route_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().harvester_route);
        assert!(!VeraAiRules::built_in().brain_tuning().harvester_route);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .harvester_route
        );
    }

    /// Skipping tank bunkers is VERA AI's: the historical commanders keep
    /// building them as before, so their replays and saves stay as they were.
    #[test]
    fn tank_bunkers_are_skipped_by_vera_ai_only() {
        assert!(!BrainTuning::default().skip_tank_bunkers);
        let stable = VeraAiRules::built_in().brain_tuning().clone();
        assert!(!stable.skip_tank_bunkers);
        let adaptive = VeraAiRules::adaptive_settings(None).brain_tuning().clone();
        assert!(adaptive.skip_tank_bunkers);
    }

    /// Keeping the capture fate is VERA AI's: the historical commanders keep
    /// ordering their captured units as before, so their replays and saves
    /// stay as they were.
    #[test]
    fn capture_fates_are_kept_by_vera_ai_only() {
        assert!(!BrainTuning::default().keep_capture_fate);
        let stable = VeraAiRules::built_in().brain_tuning().clone();
        assert!(!stable.keep_capture_fate);
        let adaptive = VeraAiRules::adaptive_settings(None).brain_tuning().clone();
        assert!(adaptive.keep_capture_fate);
    }

    /// The island-map keys are VERA AI's: the historical commanders keep
    /// them off, so their replays and saves stay as they were.
    #[test]
    fn island_keys_are_on_for_vera_ai_only() {
        let read = |tuning: &BrainTuning| {
            (
                tuning.island_factories,
                tuning.island_defenses,
                tuning.safe_factory_sites,
                tuning.stranded_army,
            )
        };
        assert_eq!(read(&BrainTuning::default()), (0, 0, false, 0));
        assert_eq!(
            read(VeraAiRules::built_in().brain_tuning()),
            (0, 0, false, 0)
        );
        assert_eq!(
            read(VeraAiRules::adaptive_settings(None).brain_tuning()),
            (2, 6, true, 15000)
        );
        let negative = VeraAiRules::from_text(
            "[VeraAIBrain]\nIslandFactories=-1\nIslandDefenses=-4\nStrandedArmy=-9\n",
        );
        assert_eq!(read(negative.brain_tuning()), (0, 0, false, 0));
    }

    /// Paradrops are VERA AI's: the historical commanders keep playing
    /// without them, so their replays and saves stay as they were.
    #[test]
    fn para_drops_are_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().para_drops);
        assert!(!VeraAiRules::built_in().brain_tuning().para_drops);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .para_drops
        );
    }

    /// Weighing a gunner's seat against the carrier's hull is VERA AI's: the
    /// historical commanders keep the old weighing, so their replays and
    /// saves stay as they were.
    #[test]
    fn crew_plan_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().crew_plan);
        assert!(!VeraAiRules::built_in().brain_tuning().crew_plan);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .crew_plan
        );
        assert!(
            !VeraAiRules::from_text("[VeraAIBrain]\nCrewPlan=no\n")
                .brain_tuning()
                .crew_plan
        );
    }

    /// Weighing each side's fire by its house is VERA AI's: the historical
    /// commanders keep weighing every house alike, so their replays and
    /// saves stay as they were.
    #[test]
    fn house_fire_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().house_fire);
        assert!(!VeraAiRules::built_in().brain_tuning().house_fire);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .house_fire
        );
        assert!(
            !VeraAiRules::from_text("[VeraAIBrain]\nHouseFire=no\n")
                .brain_tuning()
                .house_fire
        );
    }

    /// The watch against enemy spies is VERA AI's: the historical commanders
    /// keep it off, so their replays and saves stay as they were.
    #[test]
    fn spy_watch_is_on_for_vera_ai_only() {
        assert_eq!(BrainTuning::default().spy_watch, 0);
        assert_eq!(VeraAiRules::built_in().brain_tuning().spy_watch, 0);
        assert_eq!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .spy_watch,
            12
        );
        let negative = VeraAiRules::from_text(
            "[VeraAIBrain]\nSpyWatch=-2\nSpyWatchPercent=-10\nSpyWatchFrames=-5\nSpyWatchCredits=-1\n",
        );
        let tuning = negative.brain_tuning();
        assert_eq!(
            (
                tuning.spy_watch,
                tuning.spy_watch_percent,
                tuning.spy_watch_frames,
                tuning.spy_watch_credits
            ),
            (0, 0, 0, 0)
        );
    }

    /// Spare power is VERA AI's: the historical commanders keep playing
    /// without it, so their replays and saves stay as they were.
    #[test]
    fn power_margin_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().power_margin);
        assert!(!VeraAiRules::built_in().brain_tuning().power_margin);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .power_margin
        );
    }

    /// `RaidLandFirst=`, `RebuildBarracks=` and `KeepMannedBunkers=` are VERA
    /// AI's: the historical commanders keep them off, so their replays and
    /// saves stay as they were.
    #[test]
    fn raid_barracks_and_bunker_fixes_are_on_for_vera_ai_only() {
        let default = BrainTuning::default();
        let built_in = VeraAiRules::built_in();
        let adaptive = VeraAiRules::adaptive_settings(None);
        for tuning in [&default, built_in.brain_tuning()] {
            assert!(!tuning.raid_land_first);
            assert!(!tuning.rebuild_barracks);
            assert!(!tuning.keep_manned_bunkers);
        }
        let on = adaptive.brain_tuning();
        assert!(on.raid_land_first && on.rebuild_barracks && on.keep_manned_bunkers);
    }

    /// Filling Bio Reactors is VERA AI's: the historical commanders keep
    /// playing without it, so their replays and saves stay as they were.
    #[test]
    fn bio_reactors_are_filled_by_vera_ai_only() {
        assert!(!BrainTuning::default().fill_bio_reactors);
        assert!(!VeraAiRules::built_in().brain_tuning().fill_bio_reactors);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .fill_bio_reactors
        );
    }

    /// The production changes for maps where money runs out are VERA AI's:
    /// the historical commanders keep them off, so their replays and saves
    /// stay as they were.
    #[test]
    fn save_for_best_and_ferry_walkers_are_on_for_vera_ai_only() {
        let default = BrainTuning::default();
        assert_eq!((default.save_for_best, default.ferry_walkers), (0, false));
        let built_in = VeraAiRules::built_in();
        let built_in = built_in.brain_tuning();
        assert_eq!((built_in.save_for_best, built_in.ferry_walkers), (0, false));
        let adaptive = VeraAiRules::adaptive_settings(None);
        let adaptive = adaptive.brain_tuning();
        assert_eq!((adaptive.save_for_best, adaptive.ferry_walkers), (50, true));
        let out_of_range = VeraAiRules::from_text("[VeraAIBrain]\nSaveForBest=150\n");
        assert_eq!(out_of_range.brain_tuning().save_for_best, 100);
        let negative = VeraAiRules::from_text("[VeraAIBrain]\nSaveForBest=-3\n");
        assert_eq!(negative.brain_tuning().save_for_best, 0);
    }

    /// The anti-aircraft ships, the wanted anti-aircraft defense and the
    /// air strikes' lessons are VERA AI's: the historical commanders keep
    /// playing without them, so their replays and saves stay as they were.
    #[test]
    fn air_defense_lessons_are_on_for_vera_ai_only() {
        let keys = |tuning: &BrainTuning| {
            (
                tuning.air_guard_ships,
                tuning.air_defense,
                tuning.air_lessons,
            )
        };
        assert_eq!(keys(&BrainTuning::default()), (false, false, false));
        assert_eq!(
            keys(VeraAiRules::built_in().brain_tuning()),
            (false, false, false)
        );
        assert_eq!(
            keys(VeraAiRules::adaptive_settings(None).brain_tuning()),
            (true, true, true)
        );
        let on = VeraAiRules::from_text(
            "[VeraAIBrain]\nAirGuardShips=yes\nAirDefense=yes\nAirLessons=yes\n",
        );
        assert_eq!(keys(on.brain_tuning()), (true, true, true));
    }

    /// Capping towers is VERA AI's: the historical commanders keep building
    /// them as before, so their replays and saves stay as they were.
    #[test]
    fn tower_caps_are_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().tower_caps);
        assert!(!VeraAiRules::built_in().brain_tuning().tower_caps);
        assert!(VeraAiRules::adaptive_settings(None).brain_tuning().tower_caps);
    }

    #[test]
    fn virtual_purifiers_defaults_to_zero_built_in_is_one_and_clamps_invalid() {
        assert_eq!(BrainTuning::default().virtual_purifiers, 0);
        assert_eq!(VeraAiRules::built_in().brain_tuning().virtual_purifiers, 1);
        assert_eq!(
            VeraAiRules::from_text("[VeraAIBrain]\n")
                .brain_tuning()
                .virtual_purifiers,
            0
        );
        assert_eq!(
            VeraAiRules::from_text("[VeraAIBrain]\nVirtualPurifiers=0\n")
                .brain_tuning()
                .virtual_purifiers,
            0
        );
        assert_eq!(
            VeraAiRules::from_text("[VeraAIBrain]\nVirtualPurifiers=-3\n")
                .brain_tuning()
                .virtual_purifiers,
            0
        );
        assert_eq!(
            VeraAiRules::from_text("[VeraAIBrain]\nVirtualPurifiers=invalid\n")
                .brain_tuning()
                .virtual_purifiers,
            0
        );
        assert_eq!(
            VeraAiRules::from_text("[VeraAIBrain]\nVirtualPurifiers=2\n")
                .brain_tuning()
                .virtual_purifiers,
            2
        );
    }

    #[test]
    fn team_command_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().team_command);
        assert!(!VeraAiRules::built_in().brain_tuning().team_command);
        assert!(VeraAiRules::adaptive_settings(None).brain_tuning().team_command);
        assert!(
            VeraAiRules::from_text("[VeraAIBrain]\nTeamCommand=yes\n")
                .brain_tuning()
                .team_command
        );
        assert!(
            !VeraAiRules::from_text("[VeraAIBrain]\nTeamCommand=no\n")
                .brain_tuning()
                .team_command
        );
    }

    #[test]
    fn expand_early_is_on_for_vera_ai_only() {
        assert!(!BrainTuning::default().expand_early);
        assert!(
            !VeraAiRules::from_text("[VeraAIBrain]\nExpandBases=no\nExpandEarly=yes\n")
                .brain_tuning()
                .early_expansion_enabled()
        );
        assert!(!VeraAiRules::built_in().brain_tuning().expand_early);
        assert!(
            VeraAiRules::adaptive_settings(None)
                .brain_tuning()
                .expand_early
        );
        assert!(
            !VeraAiRules::from_text("[VeraAIBrain]\nExpandEarly=no\n")
                .brain_tuning()
                .expand_early
        );
    }
}

# VERA AI

In Skirmish, LAN and online rooms the host can choose **Easy**, **Medium**,
**Brutal** or **VERA AI** for each computer. A team can mix all four.
Bulk Seat Actions can fill the open seats with VERA AI. Random difficulty
still draws from the three original choices.

- **Easy**, **Medium** and **Brutal** use Westwood’s original AI at Easy,
  Normal and Hard difficulty, respectively. They use the match’s AI teams,
  build rules and difficulty bonuses.
- **VERA AI** uses the adaptive commander. It can change production and attack
  plans as the battle unfolds, support an ally or make a last stand. Its
  commander sees the whole map through fog, shroud and gap generators.
  Humans and Original AI keep their own sight rules, even as its allies.

With standard Yuri’s Revenge rules, the same lobby settings give these results
before either side builds an Ore Purifier.

| Opponent | Starting credits for a 10,000-credit game | Income from 1,000 credits of ore | Refund for a 1,000-credit building |
| --- | ---: | ---: | ---: |
| Brutal | 50,000 | 2,000 | 1,000 |
| VERA AI | 10,000 | 1,000 | 500 |

Brutal receives the original Hard starting grant and four virtual Ore
Purifiers. VERA AI uses player rules for starting credits, harvesting,
refunds, combat multipliers and production limits. The 5%
handicap used during development never applies in normal play.

## Which rules apply

Each computer follows the choice in its own slot. Select **VERA AI** for the
adaptive commander, including on maps and mods with their own rules. Pick
**Easy**, **Medium** or **Brutal** for opponents that follow a mod’s AI scripts.
A saved lobby setup starts a new game with these choices. Older player settings
and the historical `[General] VeraAI=` key cannot change them.

Campaign missions and map-defined houses keep their authored behavior.
[Fix Original Gameplay Bugs](original-bug-fixes.md#ai-fixes) applies its
corrections independently of the opponent selected.

## In RA2 Mode

[RA2 Mode](ra2-mode.md) keeps the same choices. Both controllers follow
Red Alert 2’s rules. Two differences affect VERA AI’s settings.

- Red Alert 2 counts base defenses for the Soviets and the Allies only, so a
  computer on any side but the Soviets' takes `AlliedBaseDefenseCounts=`,
  never `ThirdBaseDefenseCounts=`.
- Red Alert 2 reads no `AISuperDefenseProbability=`, so VERA AI keeps the
  match's.

## What it changes

Each key below is a rules key the original AI already reads. A computer that
plays VERA AI reads VERA's value in its place; all else is the original
game's AI and the match's rules. The values are built into the game
(`src/rules/vera_ai.ini`); a mod or map does not change them. Lists run hardest
first, as the rules' own lists do: Brutal, Medium, Easy. Retail writes
`TeamDelays=` easy first, and the difficulty table reads it hardest first.
`RepairDelay=` comes from the difficulty sections, where `SetDifficulty`
(`0x4F6EC0`) gives Hard the `[Easy]` row and Easy the `[Difficult]` row; the
Retail column lists what each difficulty plays, hardest first.

| Key | VERA AI | Retail | What it decides |
| --- | --- | --- | --- |
| `TeamDelays=` | 900,1500,3000 | 2000,2500,3500 | Frames between team-creation checks, so how often teams set out. The first check still adds the house's phase, 175 frames per house. |
| `TotalAITeamCap=` | 45,35,30 | 30,30,30 | The most teams the house runs at once. |
| `AlliedBaseDefenseCounts=` | 30,22,6 | 25,20,6 | Base-defense nodes an Allied base plan inserts. |
| `SovietBaseDefenseCounts=` | 30,24,6 | 25,22,6 | The same for the Soviets. |
| `ThirdBaseDefenseCounts=` | 30,24,6 | 25,22,6 | The same for Yuri. |
| `RepairDelay=` | .01,.015,.05 | .02,.02,.05 | Minutes a damaged building waits before the house decides on its repair again. Retail has one value in each difficulty section. |
| `AISuperDefenseProbability=` | 100,80,25 | 90,50,10 | Percent chance to raise a Force Shield when a superweapon is aimed at its base. |
| `DisabledDisguiseDetectionPercent=` | 40,15,5 | 15,5,2 | When a Mirage Tank fires, a unit without disguise detection can spot it during the blink if its house uses computer targeting rules and a roll from 0 to 99 is at most the listed value. The Brutal VERA AI commander uses player targeting rules and skips this roll. |
| `AIAutoDeployFrameDelay=` | 5,15,60 | 15,25,100 | Frames its guarding infantry wait before they deploy. |

VERA AI also reads `MinimumAIDefensiveTeams=` and `MaximumAIDefensiveTeams=`
from its file, which leaves them at the match's values: retail's 1 and 2 did
better in head-to-head play than keeping fewer or more teams at home. The
base-defense counts take the place of a side's Ares `AI.BaseDefenseCounts=` too.
A commander personality's `TeamDelayPercent=`
([commander personalities](ini-commander-personalities.md)) scales VERA AI's
`TeamDelays=`, and `AIMassTeamPhase=` ([mass team phase](ai-mass-team-phase.md))
wraps its phase as it does the original's.

### More war factories

The original game's AI builds one war factory. A VERA AI computer builds more
when it has money it cannot spend: while it holds `ExtraFactoryCredits=` and
every war factory it has planned stands, it plans one more as its next
building, up to `WarFactoryCounts=` (the first included). The commander builds
one vehicle at a time. Additional war factories apply the same `MultipleFactory=`
bonus a player earns. Under the retail rules, a tank with two war factories
takes 80% of the time it takes with one, and with three it takes 64%.
Medium and Easy keep one war factory. The following comparison shows the
earlier VERA commander retained for replays alongside the selectable VERA AI.

| Key | Earlier VERA commander | VERA AI | What it decides |
| --- | ---: | ---: | --- |
| `ExtraFactoryCredits=` | 5000 | 3800 | Credits needed to plan another war factory. |
| `WarFactoryCounts=` | 3 | 7 | Maximum number of planned war factories, including the first. |

On a map where its land army reaches no enemy, VERA AI
(`IslandFactories=2` in `vera_ai_adaptive.ini`; 0, off, for the historical
commanders) plans at most that many war factories in all: its ships come from
naval yards, and more war factories only build land units that wait for
transports.

These two keys are VERA AI's own; the original game's AI reads neither. A
computer plans no war factory it may not build: none past the build limit the
game holds a player to (`BuildLimit=`) and none without
its prerequisites, since a planned building it may not build stops its base.
One that finds no room waits at the end of its plan, so the rest of its base
still goes up, and it plans no other while that one waits.

The earlier team AI could build tanks in parallel. In its original tuning
round it played headless matches against Original AI
at Brutal, both sides on the same country. On nine two-player maps, each played
from both seats as Soviets, Allies and Yuri, VERA AI won 16 of 54 matches and
Original AI 8 before it built extra war factories, and 22 to 4 with them. Of
the 28 that 60,000 frames then did not decide, half of them as Allies, VERA AI
was ahead in 24. On six more maps (GoldSt, Kaliforn, PowdrKeg, Transylv,
Tsunami and IsleLand) the extra war factories took it from 5 wins against 3 to
12 against 3. That version did better with three factories than four. The adaptive
commander uses the player queue. Only the VERA AI choice can expand to
seven factories on rich maps, spending its own credits on each one.

### Harvesters from its war factory

Once one of the original game's AI's harvesters finds no ore, the computer
chooses no more harvesters for its war factories for the rest of the match,
and its harvesters that stop on guard no longer go back to the ore by
themselves. A harvester leaving the war factory, often its first, marks that
with ore in reach: it looks for ore at once, while the factory still holds its
orders, and the search counts as a miss. From then on the computer seldom
replaces a harvester it loses, and each refinery it builds brings only the
harvester that comes with it.

A VERA AI computer ignores a miss by a harvester that is still leaving its
war factory. Once out, the harvester looks again, so a computer with no ore in
reach still stops building harvesters.

A VERA AI computer that has stopped building harvesters also looks for ore
again every 450 frames: within a harvester's long scan (`TiberiumLongScan=`,
in RA2 Mode `TiberiumFarScan=`, or the harvester's Ares `Harvester.LongScan=`)
of each of its refineries and harvesters, for ore a harvester could drive to
and enter. This also works when it has no harvesters left. Once it finds
some, for example after the ore grows back or a new refinery stands by a
fresh field, it builds harvesters again. Its parked harvesters look for
local ore first. If that fails, they can travel to a field near a refinery
where they can unload. They still need a route to the field. They do not
destroy walls or cross water to reach it. Original AI keeps the original game's
behavior, unless [Fix Original Gameplay Bugs](original-bug-fixes.md#ai-fixes)
is on. With that option every computer ignores the factory miss and looks
for ore again in the same way.

## How VERA AI plays

A VERA AI seat uses the adaptive commander in place of the match’s AI teams.
Easy, Medium and Brutal keep team AI. The commander issues player orders and its
factories build what a player can build. It sees through fog, shroud and
gap generators. Cloaked units still require detection. A disguise hides
identity unless detected or the commander witnesses a hostile drop.
A sensor warning can move a reserve toward an approaching force. When
a sensor reveals a disguised spy, the commander can dispatch a mind
controller. It only directs ordinary defenders to intercept a disguised
spy if they saw the passenger get out of a hostile transport.
A captured spy can put the original owner's guards on alert.
VERA AI starts with the same credits as a player. Ore and gems pay the
same amount for both. Only Ore Purifiers the house builds or captures
increase that income. Recordings made with the former one-purifier
bonus keep that bonus during playback.
Its units use the player's difficulty multipliers, including the weapon
firing interval. Sales pay the player's refund, and each production
category can work on one item at a time. If a factory is lost, its order keeps
its progress while another eligible factory remains. The commander can retry a
shipyard when a suitable shoreline comes within its construction radius.
VERA AI (`KeepMannedBunkers=yes` in `vera_ai_adaptive.ini`; the historical
commanders keep it off) leaves its Battle Bunker standing while infantry is
inside when the house sells buildings on its own (the economy rebuild's sale,
the fire sale, the all-to-hunt): such a sale would pull the crew out.

The commander reevaluates its next actions every `ThinkFrames=` frames.
Commanders first think in house order, starting at frame zero and wrapping
at the configured interval. In large skirmishes, commanders with a
30-frame interval share a survey every 15 frames. Each commander joins
one of the two groups and can wait up to 14 extra frames once to do so.
In a LAN game, turns between command frames run at the next one.

- **Reads the match.** All commanders thinking together share the same
  positions, buildings, bridge huts and ore fields. Each still needs its own
  detectors to identify concealed units. Full map knowledge never reveals
  cells to a human ally, and it does not extend a unit's firing range.
  In large stock Corridor A* battles with at least 12 houses and 32,768
  objects, nearby ground troops of the same type and house share one
  strategic target per 24 by 24 cell area. Group tracking follows those
  targets. When estimating defenders, the commander counts the remaining
  troops at full strength because it cannot confirm they are away.
  Local fights, miner safety, base defense and the Chronosphere use each
  unit's position. Smaller matches retain individual targets.
  On the first turn after loading an older save, the commander refreshes
  stale reports and retires its exploration assignments. A unit that goes
  into hiding does not count as a kill. The commander still follows enemy
  groups and reports their movement every 900 frames (`ReadGroups=`).
- **Weighs a fight.** It rates each side's strength from its units' weapons
  against the other side's armor: damage, rate of fire, range, splash, a
  Gattling's spin-up, mind control, a tank running infantry over, and a
  Terror Drone that keeps hurting the vehicle it latches onto. Each of its
  unit types fires at what it hurts most next to the rest of its force (a
  flak track at infantry while tanks take the tanks) and turns to what is
  left, so a force that hardly hurts one part of the enemy is held up by it
  (`FocusFire=`). A weapon a unit never fires, such as the scanner that lets
  a dog or a Terror Drone look farther for targets, counts for nothing. A V3,
  a Dreadnought, a Boomer or a Carrier counts the blows of the missiles or
  aircraft it launches, not its launcher's. A unit that neither hurts the
  other side nor can be hurt by it, such as a submerged dolphin against
  tanks ashore, takes no part in that fight. A building infantry fires out
  of, such as a Battle Bunker or a garrisoned house, counts as a defense:
  each occupant fires its `OccupyWeapon=` at the rules'
  `OccupyDamageMultiplier=` and `OccupyROFMultiplier=`, and the fire stops
  only when the building falls (`RateGarrisons=`). VERA AI also counts each
  side's fire by the `Firepower=` and `ROF=` its house plays with, as its
  difficulty and country set them (`HouseFire=yes` in
  `vera_ai_adaptive.ini`; the historical commanders keep it off): a Westwood
  Brutal computer plays the `[Easy]` row, whose `ROF=.8` has it fire a
  quarter more often, so its units and defenses count a quarter stronger.
- **Builds.** Its factories build the units that do best against the enemy
  it has seen (`PriorEnemy=` before it has seen any). With `NextGen=yes`
  it limits infantry by headcount and value, including units it started
  with. A nearby threat can reopen the barracks. Spare cash permits a
  larger infantry budget on land (`RichInfantryCredits=`). On an island
  it builds land units only while its transports have room for
  them, and units that swim or hover over the water at any time. VERA AI
  (`RepairableReach=yes` in `vera_ai_adaptive.ini`; the historical
  commanders keep it off) counts a way cut by a fallen bridge as a way it
  opens while an engineer can get to the bridge's repair hut (one on the
  far bank only does not count), or while the bridge's ends are still to be
  looked at for a hut, and a way cut by walls as one its army breaks
  through: it goes on building land units and plans as on a land map, and
  only where nothing it can fix opens the way does it turn to the island
  plan. It also looks at the land way at every think, not once in 900
  frames, and once the way opens it tries again the buildings its attacks
  found it could not get at (`ReachRefresh=`). It builds
  more refineries as the match goes on and, once it has its first
  refineries, a war factory and money to spare (or active economy and army
  under `SmartMacro=`), a radar, a battle lab and economy multipliers such as
  an Ore Purifier or Industrial Plant (`RadarFrames=`, `LabFrames=`,
  `SmartMacro=`: prioritizes the first war factory before the second refinery,
  stages the second refinery as soon as the war factory begins building, scales
  Yuri Slave Miners without double-queuing, skips wall spam, and sends up to
  two engineers in parallel for nearby tech buildings); where no land path leads
  to the enemy, a naval yard, then a radar and a battle lab without waiting for
  money to spare. With `ExpandBases=yes`, a base cut off by water can build
  a second MCV if its Construction Yard cannot reach a site for a Naval Yard.
  It drives the MCV to a suitable shore and reopens naval production. A
  computer house cannot order its own Construction Yard to pack up.
  With `ShoreCheck=yes`, VERA AI first checks whether it can reach the enemy
  by breaking through a wall or repairing a bridge. It orders the coastal MCV
  only if land access remains blocked and the water reaches within 14 cells
  of the enemy base. Older benchmark files can still use `ShorePackCheck=`
  when `ShoreCheck=` is absent. On land, a base with low ore, enough money
  and a strong army sends a second MCV to a safe, rich ore field and places
  its next refineries near the new yard. VERA AI first builds
  the building its MCV's `Prerequisite=` lacks, such as the service depot the
  retail MCVs need and the original AI's base plan leaves out
  (`McvPrerequisites=`). VERA AI (`RebuildBarracks=yes` in
  `vera_ai_adaptive.ini`; the historical commanders keep it off) wants a
  lost barracks back as soon as it has its first refineries: only low power
  and its first war factory go before it. The base plan alone rebuilds it in
  its turn, behind every radar, battle lab, power plant or refinery the
  commander brings forward, so a base under a raid may never get it back,
  and with it its infantry and the prerequisite of a new war factory.
  Where the original AI's search
  finds no place for a building it has built, it puts the building where its
  player could by hand, nearest its base's middle, with room round it for
  units to pass, so a cramped or hilly base still gets its war factory and
  battle lab. With `ExpandBases=yes` and `ExpandEarly=yes`, the adaptive
  commander can expand to safe remote ore fields from frame 7,200, up to
  three Construction Yards in total. It needs its first two refineries,
  a war factory, an army worth at least 3,000 credits and 1,200 frames
  without a raid. The wait starts over when it leaves defense. It skips
  early expansion in a last stand. The usual late expansion rule for low
  home ore remains separate and can still request a second yard.
  For early expansion the commander pauses ordinary combat purchases until
  the MCV enters production, unless income has stopped and the MCV is
  unaffordable. Extra harvesters can go ahead of combat vehicles when the
  house can pay for them. Historical profiles keep early expansion disabled.
  VERA AI
  (`RefineryAtOre=yes` in `vera_ai_adaptive.ini`; the
  historical commanders keep it off) looks for clear ground near ore. The
  site must be within 20 cells on each axis of a construction yard or a
  captured tech building that extends the base, and within 10 cells of one of
  its buildings. A captured building on a cliff can support a refinery on
  legal ground below it. The AI prefers the site with the most unserved ore
  within 7 cells of its middle (ore within 6 cells of an existing refinery's
  middle already counts as served). It uses the ore's current value and
  counts each ore mine or gem drill as 2000. With no site worth 1500, the
  original search places it. Yuri's slave miners deploy where they dig, as
  before.

  The normal schedule adds a refinery every 6000 frames after the first
  two, up to four or up to five with base expansion and multiple yards.
  With `RefineriesPerField=yes`, a new field worth at least 4000 can move
  the next refinery ahead of radar, the battle lab and economy multipliers,
  up to six standing refineries. With `RefineryNeedsOre=yes`, only ore in
  harvester zones around a yard or an eligible outpost counts. A scheduled
  refinery after the first two needs at least 1500 in unserved ore. When both
  `NextGen=yes` and `RefineryNeedsOre=yes` are active, the commander raises
  the minimum after the first two refineries to 4000 plus 1500 for each
  harvester beyond one per refinery. The same minimum applies to refineries
  requested on the regular schedule.

  VERA AI (`TechSiting=yes`
  in `vera_ai_adaptive.ini`; the historical commanders keep it off) puts a
  tech building, one that neither makes units nor defends, nor gathers, nor
  serves units (radar, battle lab, ore purifier, industrial plant, spy
  satellite, cloning vats, superweapons, and a power plant that explodes when
  it dies, as the Nuclear Reactor does), where it is safest from what it
  knows: among the sites within 20 cells of its base's middle where its
  player could build it with a cell free round it, the one farthest past its
  base's middle from the enemy bases it has seen and the start places it has
  not, out of reach of enemy ships from the water where enemy ships can come
  (8 cells, or the longest that the enemy ships it has seen fire on land, up
  to 14), three cells clear of its construction yards, factories and
  refineries (half its death weapon's spread, and clear of its other tech
  buildings, for one that explodes), away from enemy units it saw near its
  base lately, near its defenses and not far from its middle. With
  `TechWalls=yes` it then walls such a building in with its side's wall (not a
  Cloning Vats, whose clones walk out of it), the walls right after the
  building in its plan, where it can legally build the wall, every cell round
  it takes a wall, the next ring is passable and open, no door or dock building
  lies within three cells, no wall of its own lies in line close enough to join
  the ring, and it has its posts' cost and 2000 to spare. It builds the posts
  first, the corners and a cell every `GuardRange=` along each side, and their
  free fill puts up the rest; a cell the fill missed is built after. A wall
  whose ring is closed or whose protected building is gone is not put up
  elsewhere, nor one that would stand, or fill, beside a door or dock, and a
  building it sites later keeps a cell free of those walls. VERA AI
  (`HarvesterRoute=yes` in `vera_ai_adaptive.ini`; the historical commanders
  keep it off) chooses
  the ore field for each trip of its War and Chrono Miners: each time one
  sets out empty, has stood idle 450 frames, or works/searches on a field left
  with less than it has room for while under half full, it chooses the
  field that brings the most per frame for that trip. Commanders deciding
  together share a fresh ore survey. Each commander keeps expansion and
  bridge sites for 90 frames, including across saved games.
  A trip is the bales it would
  load there times their worth (gems twice ore, by `Value=`) over the drive
  there, the loading and the drive back to its nearest refinery (a Chrono
  Miner jumps back), less what its other harvesters there take first and less
  when more of them work the field than it has room for. A field that would
  not fill half its hold is no goal, and a harvester setting out keeps its
  field unless another brings a fifth more. It leaves out ore within an enemy
  defense's reach and 3 cells more, within 16 cells of an enemy building it
  knows, away from its base near enemy fighters it saw lately, where
  two of its harvesters were lost in the last 8100 frames (until 5400 frames
  after the last), and ore its harvesters cannot drive to. With no such
  field it leaves them to their own search. What it notes for this (trips,
  idle time, recent losses) is not saved; a loaded game rebuilds the trips
  from where its harvesters are headed. An engineer goes for a tech
  building near its base, and mends
  a broken bridge near it, since a bridge can be the way to ore or to the
  enemy (`MendBridges=`), or on the way to the enemy, where the mended
  bridge may be a shorter way in (`MendWays=`). Its armies plan their ways
  over a high bridge as soon as anyone's engineer has repaired it. An
  engineer that comes no
  nearer to a bridge's repair hut for 1800 frames gives that hut up, and its
  engineers leave it for 9000 frames. VERA AI (`MendRoutes=yes` in
  `vera_ai_adaptive.ini`; the historical commanders keep it off) mends
  first the bridge that opens the most: the way to the enemy, then a bridge
  that joins its home to an ore field it knows, one of its refineries or
  its miners, however far from its base. It can send an engineer directly to
  the repair hut, even across unexplored terrain. Its factories weigh the
  enemy's fliers as a front of their own, by their share of the enemy units
  it knows, so a fleet of Kirovs draws anti-aircraft by its size
  (`AirFront=`), and weigh the army's edge on each front by its square
  root, so a front the army is weak on draws more than one it already holds
  (`BalanceFronts=`). It builds Terror Drones up to `DronePercent=` of the
  enemy vehicles it knows. VERA AI (the VERA AI seat only, set in
  `vera_ai_adaptive.ini`; the historical commanders keep these off) also
  saves for its best choice once money runs short: a factory leaves out
  every choice worth less than half the best per credit and waits for the
  money for the best. The war factory and naval yard have separate player
  queues. With enough credits to cover both orders and the building reserve,
  VERA AI can start the idle queue while the other builds. When credits run
  short and both factories share a suggestion, the less valuable choice
  waits if it falls below the configured share of the better one
  (`SaveForBest=50`). Base defense and a last stand suspend that saving rule.
  While enemy land units fight within 16 cells of its base's
  middle, a land unit goes before a ship in that shared choice and the
  land units are not left out for the ships (`RaidLandFirst=yes`): a ship
  choice would leave its war factories idle while raiders its ships
  cannot reach stand in its base. Its barracks then do not wait for
  `InfantryCredits=` while their best is worth as much as the best of those
  factories. Where its
  transports carry the land army, it counts only the units at home that
  need them, not Robot Tanks or Navy SEALs that cross by themselves
  (`FerryWalkers=yes`).
- **Leads its army.** The army gathers between its base and the enemy and
  sets out when it outweighs the target and what defends it by
  `AttackPercent=` (`FullAttackPercent=` once it is worth
  `FullAttackValue=`, default `24000`). With `CommanderControl=yes`, the
  commander handles base defense and patrol orders and can redirect
  idle rescue units. In a standard skirmish, opening a construction yard
  leaves units on their existing orders, including patrols assigned by the
  map. Before other players build, the commander looks toward the nearest
  rival MCV or another nearby starting point.
  With `GroupForces=yes`, it batches airfield strikes (`>= 2/3` ready),
  avoids 1-unit defense/intercept
  peels and solo drone trickles, checks real turret weapon ranges, credits
  standing base defenses when sizing the home guard, retreats spent waves
  cleanly, and breaks late-game siege stalls once a `FullAttackValue=` army
  outweighs the enemy's mobile army 2:1. It picks the target worth most for the fight it
  takes, may come in from a flank where the defenses there are no stronger,
  and moves in steps so it stays together. It falls back when the enemy
  around it is stronger by `RetreatPercent=`, and an attack that lost more
  than it broke makes it wait for better odds next time. It sends enough of
  its army home against raiders, carries units over the water in
  transports (as many as two trips need, `FerryTransports=`) once those
  aboard outweigh what it knows near the landing by `AttackPercent=`
  (`FerryOdds=`; VERA AI's transports already out on the water when its
  land army comes to reach the enemy, as when a bridge is mended behind
  them, still land and unload, `FinishCrossings=`), sends its ships
  against what they can reach, and strikes with
  Harriers and Black Eagles where their bombs do the most and anti-aircraft
  fire is weak (VERA AI's anti-aircraft units step back from a slower flier
  that bombs the ground, such as a Kirov, when it comes over them, and fire
  on from their reach, `KiteAir=`), and sends Terror Drones after enemy
  vehicles and miners. It counts the defenses that stop when it breaks the
  power plants feeding them (`PowerTargets=`). A building its land army
  has twice failed to get
  at, such as a naval yard out in the water, is left to its fliers, ships
  and transports. It weighs the enemy units it saw lately about each target
  and the way there, so its attacks go for the weakly held parts of the
  enemy base (`ShunArmy=`), and counts an enemy group it sees far from the
  target, and farther from it than its own army, at 40% of its worth, since
  that group would come back too late (`StrikeAway=`). An attack that lost
  more than it broke makes it trust its odds less, by the root of what it
  broke per what it lost; better trades and time win the trust back
  (`TrustOdds=`). `Repulses=` has it remember where its attacks were beaten
  back and try another target or way in; it is off, since in matches between
  VERA AIs it lost more than it won.
- **Goes around what it knows.** Its army, Terror Drones and
  engineers go around the defenses it remembers and the enemy units it
  sees. They take the way that best weighs the health they would lose
  against the distance, turn by turn, as a player sets waypoints. A drone or
  an engineer that would not get through alive waits, and the army counts
  the defenses on its way in its odds (`Routes=`). VERA AI (`AirRoutes=yes`
  in `vera_ai_adaptive.ini`; the historical commanders keep it off) also
  leads its Harriers and Black Eagles this way. On direct and routed
  strikes they prefer targets they expect to destroy in one sortie.
  Miners and refineries compete on value if no other target qualifies
  for that preference. With routing, they fly around known anti-aircraft
  fire and strike only if the expected damage outweighs the aircraft
  they expect to lose on the way out, over the target and home.
  The commander keeps no record
  of a flight: each think it works out where each aircraft in the air goes
  from the strike's target, the aircraft's ammunition, mission and last
  order, and its airfield, so a loaded game flies on as the saved one would.
- **Guards its base.** It finds the land ways an enemy can take into its
  base: the shortest from the enemy's base, and up to two more not much
  longer. Its army gathers toward the first, a cheap unit keeps watch at
  each way the army does not watch, and an enemy at one counts as a raid.
  When it attacks, it keeps a guard at home worth as much as the biggest
  raid lately (`Guard=`, `GuardPercent=`). VERA AI (`vera_ai_adaptive.ini`;
  the historical commanders keep both off) also leaves ground units worth at
  least 15% of the attack's own at home, raided lately or not, those nearest
  the base, and with the raid guard at most a third of the attack
  (`HomeGuardPercent=`). While it remembers enemy aircraft it last saw within
  20 cells of its buildings, it keeps anti-aircraft units at home worth as
  much as them, at most a third of its army, by the building nearest where
  it last saw one, and takes none from an attack under way: a Harrier or
  Black Eagle flies home before anyone sent after it arrives, so they meet
  the next strike there (`AirGuardPercent=`). VERA AI also keeps ships that
  hit aircraft (Aegis cruisers, Sea Scorpions), worth that share of the
  aircraft it last saw within 40 cells of its buildings and at most a third
  of its navy, on the water by the building nearest where it last saw one,
  out of its navy's attacks; and a navy with nothing to attack waits on the
  side of the base towards those aircraft, else towards the nearest enemy
  building (`AirGuardShips=`). While those within 20 cells outweigh its
  anti-aircraft defenses, its base plan builds its cheapest anti-aircraft
  defense next (`AirDefense=`). Where a broken bridge cuts its
  army off and the enemy guards the bridge's repair hut, the army clears the
  ground there for its engineer first. Each raid is answered apart, by the
  nearest units that beat it by `DefendPercent=`; only the raiders at its
  buildings, miners and ways in call an attack home. An enemy group on its
  way to one of its buildings or miners elsewhere, within 30 cells and come
  closer, is met on its way, out of reach of the enemy's defenses
  (`ReadGroups=`). Up to a third of its infantry at home defends nearby
  garrisons. It fills its own bunkers first, then sends one infantryman to
  take over nearby empty civilian buildings that change hands when occupied
  (`RateGarrisons=`). VERA AI (`ClaimEachGarrison=yes` in
  `vera_ai_adaptive.ini`) fills its Battle Bunkers first. It then sends one
  soldier to each empty civilian building, skipping those with enemy land
  or naval combat units within 10 cells. It favors approaches to its base,
  then refineries and tech buildings, then bridges. Finally it reinforces
  the civilian buildings it holds. It fills those with enemies in the
  garrison's search radius. For quiet buildings it stops assigning soldiers
  once two are inside or on their way. Soldiers already sent can still arrive
  after the danger passes. A mod controlling the house’s Abilities chooses
  its garrisons.
  VERA AI (`vera_ai_adaptive.ini`; the historical commanders keep it off)
  leaves tank bunkers out of its base defenses: it does not drive its
  vehicles into them, so they would stand empty (`SkipTankBunkers=`).
  Its attack-moving infantry passes empty civilian buildings along the route.
  A unit it mind-controls gets the fate the game rolls for a computer house
  (`[General] AICapture*=`). VERA AI (`vera_ai_adaptive.ini`; the historical
  commanders keep it off) lets one sent into its own Grinder or Bio Reactor
  go there instead of ordering it into its army (`KeepCaptureFate=`).
- **Watches for spies (`SpyWatch=`, the VERA AI seat only).** A disguised
  spy is hidden from the commander and from every unit and defense of its
  house that does not see through disguises, as from a player's, so neither
  its army nor its defenses normally stop one. Adaptive infantry and towers
  can fire on an engineer or spy they see leave an identified hostile
  transport within five cells of their buildings. This local observation
  lasts 45 frames and leaves the disguise intact. The original AI's teams answer an
  enemy that owns a spy with attack dogs guarding its buildings; the
  commander has no teams. While an enemy's country may build a spy (the
  lobby shows every country), once that enemy could have one (from
  `SpyWatchFrames=`, or once it saw an enemy battle lab or spy), it keeps
  units that see through disguises (`DetectDisguise=`, the cheapest it can
  build: attack dogs, Yuri Clones for Yuri) at home, apart from its army,
  pickets, raids and transport trips, its barracks building them
  first while it has too few (a barracks that waits for credits still builds
  them), except while it sees a raid among its buildings (enemies that
  fight, worth 1000 or more by cost and health, within `BaseRadius=` of
  one), when what it builds defends the base. A Yuri Clone holding all the
  units it may control is no watcher.
  The watchers cover its key buildings, those a spy costs most in (battle
  lab: the enemy's special unit; war factories and barracks: veteran units;
  refineries: credits): the fewest posts that bring every cell a spy enters
  one by (the corners and the middle of each side) within a watcher's
  reach, the distance from which it still closes on a spy its Area Guard
  scan finds before the spy gets in (from the guard scan, both speeds and
  `GuardAreaTargetingDelay=`: 6 cells for an attack dog against a spy; the
  scan is twice the watcher's `GuardRange=` or else twice its longest weapon
  range, at most 16 cells).
  Neighbouring buildings share posts; the posts by the far sides from the
  base's middle come first, the most worth first. What a disguise-detecting
  building of its own (a Psychic Sensor's `DetectDisguiseRange=`) sees needs
  no post. Cheap watchers (attack dogs) next stand close enough to every
  cell a spy enters by to stop one a transport drops beside the building
  (4 cells for an attack dog: the spy walks 3 cells in), then on the ways
  into the base the enemy comes by and on the side of the base towards it,
  where no post sees; below `SpyWatchCredits=` it builds attack dogs only
  for the far sides (Yuri Clones for all their posts). A dear watcher (a
  Yuri Clone) watches only the refineries and war factories, at most two
  posts a base. It keeps at most `SpyWatch=` watchers, worth at most
  `SpyWatchPercent=` of its army (at least two). A watcher keeps the post it
  was sent to and Area Guards it (again, if it stopped, after 150 frames).
  Outside the interception cases above, a watcher's own guard scan
  (10 cells for a dog) finds nearby spies. A watcher may pursue one
  within 18 cells of its post. Area Guard brings it back. In a last
  stand the watchers fight with the rest.
  When funds and power permit, an additional sensor must cover at least
  three more buildings a spy can enter. The commander gives the economy,
  technology and emergency production priority over extra coverage.
- **Holds its base defenses to the threat it has seen (`TowerCaps=`).**
  VERA AI (`vera_ai_adaptive.ini`; the historical commanders keep it off)
  holds each kind of base defense to a small count the threat it has seen
  sets. Those that hit aircraft (Patriot missiles, flak and gattling
  cannons): one per 1500 of the enemy aircraft that threaten its buildings,
  normally one to four. Two guns in reach of every threatened building
  are usually enough. When a naval missile launcher approaches, the AI
  counts its full salvo even if the ship is damaged. It can request one
  more gun than the number of incoming missiles, up to six in total.
  A building exposed to three or more missiles at once needs three guns.
  Only working guns that can acquire and damage the approaching missiles
  count as cover. The commander checks for a legal site on the incoming
  side and the available power. Only its chosen interceptor can use the
  extra slots. Ordinary defenses keep their usual limits.

  Those that cost 1500 or more and draw
  power (prism towers, tesla coils, psychic towers, grand cannons): one per
  5000 of the raid its home guard is sized by (`Guard=`, the biggest
  lately), for 5400 frames after it saw that raid, one to three. The rest
  (pillboxes, sentry guns, battle bunkers): one per 3000 of that raid, two
  to four. None goes up while the rated power of its plants, less what its
  buildings draw, has no room for it. Walls, gates and tank bunkers are not
  capped. An aircraft threatens a building within its weapon's reach and 3
  cells; one that reloads at an airfield, within 20 cells; rocketeers
  waiting out of reach do not count. A spawned aircraft weighs what its
  launcher costs per spawn if that exceeds its own price. A Hornet counts
  for a third of its Carrier's 2000, a missile half of its Dreadnought's 2000. A
  missile threatens within 3 cells of where it is seen. A defense node past
  the caps waits in the plan. A gattling cannon counts toward both the
  air and ground totals. The base plan can build one if either has room.
  `AirDefense=` picks the cheapest eligible defense that fits both the
  available power and the caps.
- **Uses each unit for what it does.** Its GIs and Guardian GIs deploy
  where an enemy their deployed weapon hurts more is in reach (a Guardian
  GI's missiles: vehicles and aircraft), hold there while one is, and
  undeploy when the army moves on (`DeployInfantry=`). Its infantry does not
  walk into the buildings it fires on to garrison them, as the original AI's
  does, and stays with its army (`Garrison=`). Infantry boards its Battle
  Fortresses and IFVs where it adds more to the army from inside, picked
  for the enemy it knows, and engineers ride in IFVs behind the tanks to
  mend them (`FillCarriers=`). VERA AI (`CrewPlan=yes` in
  `vera_ai_adaptive.ini`; the historical commanders keep it off) weighs a
  seat in an IFV against walking beside it as though the IFV fired nothing,
  and walking infantry by its speed's share of the carrier's: what an IFV's
  missiles give up to its gunner is for its anti-aircraft and unit mix to
  answer, so a Sniper boards its IFV against tanks too. GIs, Guardian GIs,
  Chrono Legionnaires, Snipers and Shock Troopers can man an IFV. Navy
  SEALs and Tanya can too when they have no charge to plant. Engineers
  ride as repairers.
  With more than ten IFVs more than half stay empty for their missiles, and
  the factories pair a carrier only with infantry that would board it.
  Its Terror Drones wait behind the army, out
  of reach of the defenses it knows, and go for the vehicles that come near
  (`HoldDrones=`). Two to six of its fast vehicles hunt enemy miners,
  refineries and small groups out of the defenses' reach and far from the
  enemy army, prey worth at least a third of the hunters, and call the hunt
  off when the enemy around them is stronger by `RetreatPercent=`; for a
  while after, no hunt goes near where that one was called off
  (`HuntExposed=`). With `BlowBridges=yes`, tanks and other units with
  suitable shells can fire on a bridge carrying an enemy force. This is off
  by default. In a 96-match test round, all 15 attempts ended with the
  bridge still standing. `AirDrops=` stages up to 3 Nighthawks loaded with
  combat infantry (GIs, Guardian GIs, SEALs, Tanya — no engineers), randomly
  deciding per phase whether to commit, flying together around known AA fire to
  spaced rear-base landings and unloading simultaneously; `DropLessons=` shuns
  landings where a drop failed. VERA AI's airfield aircraft weigh a target's
  anti-aircraft cover out to the reach of its anti-aircraft weapons where that
  passes the fixed 10 cells, and strike nothing whose splash would reach its own
  buildings; a strike that loses an aircraft while its target stands marks the
  place as a failed drop does. While it holds such marks its strikes keep 8
  cells from them, go only with every aircraft ready and need better odds, and
  with two or more its airfields build no new aircraft (`AirLessons=`).
- **Coordinates multi-tactic play (`MultiTactics=`).** During large advances it
  splits a fast 3–6 unit flanking wing onto an outer secondary target away from
  the main front and varies main-army flanking routes even with `Routes=yes`;
  against heavy defenses or stalled pushes it shifts production toward long-range
  siege units, deploys Siege Choppers into artillery mode over clear land,
  focuses defenses/power plants at standoff range, sends Floating Discs to drain
  enemy Power Plants or Refineries away from heavy anti-air, synchronizes
  airstrikes onto the primary attack point, and routes harvester hunters around
  known defenses. When superweapons are enabled it actively fires Iron Curtain
  (shielding advancing armored spearheads or threatened key buildings, never
  hitting friendly infantry) and Chronosphere (sinking enemy armor clusters into
  water or warping friendly armored strike groups onto clear backdoor landing
  zones). For Allies it also disguises and infiltrates a Spy around enemy
  detectors and orders `C4=` commandos to sabotage adjacent buildings.
- **Varies its play.** Where two choices are about as good (the target, the
  way there, when to set out, where to gather, which unit to build), it rolls
  between them with the match's own random numbers, so the same match
  plays out alike on every machine and in a replay, but two matches seldom
  play the same. A clearly better choice always wins.

Its values are in `[VeraAIBrain]` of `src/rules/vera_ai.ini`, with a comment on
each key. It writes its reasoning to the `vera_ai` log target
(`RUST_LOG=vera_ai=debug`): what it builds and why, each attack with its odds,
each retreat, and a report every 900 frames. Team posture changes stay at
`info` as low-frequency milestones.

### How VERA AI chooses a strategy

Only the VERA AI seat uses the overrides in `src/rules/vera_ai_adaptive.ini`.
They enable `NextGen=yes`, move the rally from 14 to 10 cells, lower the
base attack value from 6,000 to 5,400 credits, keep up to 12 watchers against enemy
spies (`SpyWatch=12`), and save for the best unit once money runs short
(`SaveForBest=50`, `FerryWalkers=yes`). The earlier VERA commander used
`src/rules/vera_ai.ini` alone.

The adaptive commander compares the value of building up,
defending, raiding, counterattacking and breaking through fortifications.
Extra units and credits matter most when the army or treasury is small.
The current plan wins close decisions. It normally stays in place for at
least 600 frames, though a serious threat at home can interrupt it.

On land the commander favors a mobile core. Enemy production can suggest a need for
air cover or a chance for a flying wing. A stalled attack can raise the
value of siege units. Raids favor speed and exposed income sources. After
repelling an attack the commander can prioritize production sites and move
out before the usual formation is complete. It still checks local odds.
When credits fall below 3,000, it defers new defenses after four sites,
or seven after a major raid. It can replace destroyed defenses.
On a map where its land army reaches no enemy, VERA AI
(`IslandDefenses=6` in `vera_ai_adaptive.ini`; 0, off, for the historical
commanders) adds no base defense once six that are not anti-aircraft-only
stand,
whatever its money, while no enemy that came over the water is at its base:
an infantry or a land vehicle (not a ship, a flier or a miner) it saw within 8
cells of one of its buildings in the last 1800 frames and has not lost from
that place. Anti-aircraft-only defenses do not count (one that also hits the
ground, such as Yuri's Gattling Cannon, does), but its next defense waits
whatever kind it would be. It comes with
`IslandFactories=`: alone, the money that saves goes into more defenses.
VERA AI (`SafeFactorySites=yes`) builds a naval yard or war factory away from
the enemy ships it knows of: where the site its base would take lies within
such a ship's longest reach against the ground and 2 cells, it takes the
nearest open site within 20 cells of its base's middle that no such ship
reaches, if there is one. A ship that may not fire at land
(`LandTargeting=1`: a submarine, a dolphin, a squid) counts only for a naval
yard. With no naval yard, no construction yard and no
vehicle that deploys into one on a map where its land army reaches no enemy,
VERA AI (`StrandedArmy=15000`) keeps building land units to guard its home
until its army is worth 15000, where it would otherwise stop at 6000.

A long wait reduces the size required for an ordinary attack gradually. With
recent income, a land route and a vehicle factory, it keeps at least
three quarters of the usual strength threshold. A recent repulse makes
it more cautious.

Mutual allies can announce attack areas and requests for help.
When several allies need help, it weighs the size of the raid, the urgency
of the call, travel distance and whether a response is already underway.
A reserve checks its speed and the time left on the request before
setting out. Only allies present at the fight contribute to the local odds.
These signals use synchronized commander state and require no extra
network messages.

With `TeamCommand=yes` (on in `vera_ai_adaptive.ini`; off for historical
commanders), two or more mutually allied VERA AI seats on the same team run an
alliance-level team coordinator above their individual commanders (leaving
humans, Original AI teammates and 1v1 games untouched). Each member publishes
only high-level intent and status (available force, base distress, coarse front
pings and its own odds), never enemy object IDs, compositions or fog data. The
coordinator aligns the alliance through four shared postures: passive `Buildup`
together (holding premature solo pushes while building up), a short
`Stage` hold, synchronized `Assault` onto a shared focus front (with
arrival-sync launch delays for unequal march distances, combined Lanchester
odds scaling, sector sweeps for fronts without a current target,
and dynamic `Flank` or split-front roles when three or more allies
attack), and mutual `Defend` (anchoring the threatened base while dispatching
reachable `Responder` relief squads, recalling recent outbound pushes if
needed, and swinging into a counter-push window once cleared). The alliance's
canonical leader owns the shared `TeamPlan` inside `CommanderState`, leaving
empty team state unhashed so 1v1 and historical replay hashes remain unchanged.

The rally point stays near home even after a distant capture. With
`HomeRally=yes` in `vera_ai_adaptive.ini`, VERA AI gathers near its defenses
between attacks. It aims three cells beyond the front building, normally
between `RallyDistance` and `BaseRadius` plus three cells from the base
center. It caps the forward distance at 33% of the way to the enemy,
rounded down with a minimum of one cell. The army can gather to either
side, shift to reachable terrain or keep a nearby rally point. A shorter
rally distance also narrows the area the commander counts as home when
assessing its defenders. Historical commanders keep `HomeRally` off.

On long approaches, reinforcements follow the group at the next waypoint
even if a detour leaves others behind. Distant units count less when the
commander decides whether the front can fight safely.

When picking a target, VERA AI weighs the building itself more heavily
than the chance to attack its neighbors. It estimates each opponent’s power
separately from the buildings still standing. A power plant gets extra credit only
when losing that plant would put its owner below the estimated demand
and disable known defenses.

Vehicles and infantry weigh threats in range against the damage already
assigned to them. They keep their aim in close calls and can switch to a
more dangerous target. On the way in, part of the column can fire on
an exposed miner. At the objective, a few units can finish a damaged
refinery or factory while the others fight its defenders. They can do
this even when the building is a target of opportunity. The main attack
keeps its destination. After a breakthrough the army looks for its next
objective nearby.

### VERA AI drops its paratroopers

With `ParaDrops=yes`, VERA AI uses a free paradrop as soon as it is ready
so the next one can start charging. The historical commanders leave this
option off. Paid drops, draining drops and those with Ares AI targeting
stay with the House AI.

With `MultiTactics=yes` or `AirDrops=yes`, an attacking commander first
tries to support an attack when part of its force is within 20 cells of the
target. It avoids known anti-aircraft units and buildings within 10 cells.

With `NextGen=no`, the fallback is the nearest exposed enemy refinery.
An exposed site is clear of known anti-aircraft fire within 10 cells and
has less than 1,000 credits of enemy infantry and vehicles within 8 cells.
The commander also leaves a one-cell margin beyond the ground range of
known base defenses.

With `NextGen=yes`, the commander checks every target for these threats,
including the target of an attack. It also checks longer anti-aircraft
ranges up to 64 cells, the ground range of any armed building and known
occupied firing positions within 10 cells. It only chooses land buildings.
If it cannot support an attack, it compares exposed refineries, construction
yards, factories, power plants and tech buildings. It favors valuable targets,
especially construction yards, with few guards.

Paratroopers raid nearby enemy buildings after landing, then rejoin the army.
If there is no suitable target, or the commander uses `Turtle=yes`, it drops
at home near a raid or at the army's rally point.

### VERA AI keeps spare power

VERA AI (`PowerMargin=yes` in `vera_ai_adaptive.ini`; the historical
commanders keep it off) puts a power plant ahead of the next building in
its base plan while it is on low power. Once it has a war factory and its
second refinery (its first with Yuri's Slave Miners), and `SmartMacro=` or
10,000 credits, it also keeps spare power. The spare must cover its biggest
`[AI] BuildPower=` plant's output, or two plants' with a battle lab or with
defenses drawing over 30% of its power, but no more than a quarter of its
drain, so the spare grows with the base; and at least a quarter of its
defenses' drain. A plant already being built or chosen counts. Such a
plant also goes ahead of the refinery for an open ore field
(`RefineriesPerField=`) and of the building its MCV lacks
(`McvPrerequisites=`). It adds no plant during a blackout or while a
Floating Disc drains one of its plants.
It only holds back power-hungry defenses still waiting in its plan; a
defense already in its factory is not paused.
With `FillBioReactors=yes` (`vera_ai_adaptive.ini`; the historical
commanders keep it off) idle infantry at home goes into the free seats of
its Bio Reactors before such a plant, the cheapest first: each adds the
reactor's `ExtraPower=` at its health. Only infantry that costs no more than
that power would cost as a new reactor goes in (an Initiate or a GI, not a
Brute or a Yuri), and never spies, engineers or C4 carriers. Infantry on its
way counts toward the spare power and leaves the army for up to 900 frames.
With a free barracks and no urgent infantry task, it can train an Initiate
for a cost-effective seat. A working Cloning Vat can supply a second seat.
It still wants a plant when a single batch cannot cover the shortfall.

### VERA AI’s last stand

After losing buildings, VERA AI weighs the forces it can still field
against the threat it sees. Its assessment includes nearby allied support,
cash, recent income, construction capacity and replacements in production.
When several buildings fall in quick succession, the commander expects
less time to finish production. It distinguishes units that threaten
buildings from those that can only threaten the defending army.
The collapse must persist across several decisions. A funded replacement
yard or factory in the queue gives the commander time to recover. A gap
between deposits alone cannot trigger a last stand when the base can
still collect and spend the next load.

Once committed, the commander stops rebuilding and never recalls the army.
It sells a Construction Yard first where the rules permit. A mobile MCV can
deploy for sale. It converts surplus defenses and then support buildings
into credits as the queues need money. It weighs each refund against power,
production requirements and the site's usefulness in the fight. Working
income sources and factories keep paying for fighters. It checks again
after each sale and sells exhausted factories last. New units, passengers
and crews released by sales join the attack. Workers still bound to a
miner cannot take orders. The commander checks again if they are freed.

In Short Game the commander protects the last structure that keeps it in
the match while there are fighters or a funded queue. Otherwise the sale
could eliminate the entire force before it moved.

## Saves, replays and online play

A saved game keeps the controller each computer was using. Replays record
which seats use Original AI and which use a commander. Older recordings
retain their earlier team AI, commander or recorded override, including
the VERA team settings once used for Easy and Medium.

Online rooms and the launcher keep the existing codes. The room sends
`Hard` for Brutal and `Vera` for VERA AI. The launcher and LAN use 0 and 3,
respectively. Both choices use native Hard difficulty. The synchronized
world hash distinguishes the profiles at launch. All players need a compatible
build.

Older diagnostic recordings of island games can report a full-state hash
mismatch where the commander recorded a rejected order to pack up its yard.
Use the recording's original build to verify those hashes.

## Head-to-head matches

`sim-bench` plays a whole skirmish headlessly and can seat one AI against the
other:

```sh
python3 -m tools.cargo_run -- build --profile fast -p vera20k-core --bin sim-bench
sim_bench="$(python3 -m tools.cargo_run --resolve sim-bench --profile fast)"
"$sim_bench" \
  --map Death.mmx --scenario skirmish --computers 2 --watchers 1 \
  --difficulty hard,vera --country Russia --seed 1 --ticks 60000
```

`--difficulty hard,vera` seats Westwood Brutal against VERA AI. Swap their
positions with `--difficulty vera,hard` using the same map, seed and countries.
These selections are recorded in the replay. `--watchers 1` ends the match
when one side is defeated.

For a comparison with the earlier VERA Hard commander, use
`--difficulty vera,hard --legacy-commander 2`. To force the original AI
for a specific seat at its assigned difficulty, use `--original-ai 2`.

`--previous-vera 2` seats `Computer2` as VERA AI without its commander, as VERA
AI played before the commander came (`Brain=0`). `--income-cut 1:10` takes 10
percent from `Computer1`'s starting credits and from every load its harvesters
bring in, so the commander can be tried with less money than the AI it plays.
`--countries Russia,America` gives each computer its own country.
`--vera-ai-ini <path>` reads VERA AI's values from that file in place of the
built-in VERA profiles for the whole run. Original AI always keeps the
match’s own values. Supply
a complete file with `NextGen=yes` to test adaptive tactics. The game never
reads it. `--seat-vera-ai-ini 2:<path>` has `Computer2` alone read VERA AI's
values from that file, so two VERA AIs with different values can play each
other. Targeting a Westwood seat with this flag returns an error. For a
comparison against the earlier Hard commander, select it explicitly with
`--legacy-commander 2`. These options are for testing only.

For a team skirmish give one team number per computer in seat order, with
1 to 15 for teams and zero for an unteamed seat. This records a 2v2 on
Arena and verifies the file by playing it back in a fresh simulation.

```sh
"$sim_bench" --map Arena.mmx --scenario skirmish --watchers 1 --computers 4 \
  --difficulty vera --countries Russia,America,Iraq,Yuri --teams 1,1,2,2 \
  --seed 912 --ticks 6000 --record-skirmish-replay arena.json --verify-recording
```

Replay recording accepts the ordinary country, team and difficulty settings.
A recording cannot carry a benchmark income cut or alternate settings.
Keep the executable that made each replay to verify its
decisions when comparing two revisions. In a head-to-head run, `--previous-vera`
selects the older team AI and a seat INI changes only settings. Comparing two
different commander implementations requires running both versions of the
decision code.

### Development comparisons

The development baseline was the earlier VERA Hard commander. It was distinct
from Westwood Brutal. A comparison build ran each candidate against the archived commander
and settings from `3aee81090f` in the same simulation. Only the adaptive candidate lost
5% of its starting cash and harvester income. In each pair the commanders
and handicap swapped seats while the map, seed and countries stayed fixed.
All scheduled games counted. Each round needed at least 13 wins.

| Candidate | Maps | Seeds | Wins | Losses | Draws | Timeouts |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Round 1 | 8 | 2 | 12 | 8 | 0 | 4 |
| Round 2 | 8 | 2 | 10 | 9 | 0 | 5 |
| Round 3 | 12 | 4 | 8 | 12 | 0 | 4 |

Each revision was fixed before its held-out games began. The schedules
changed between rounds, so the results do not isolate the effect of any
one code change. The last round used six same-faction and six mixed pairs
with seeds 7462925, 7761848, 8455673 and 7472263. Undecided games stopped
at 60,000 frames. Results by faction for Round 3 follow.

| Faction | Wins | Losses | Draws | Timeouts |
| --- | ---: | ---: | ---: | ---: |
| Allies | 3 | 3 | 0 | 2 |
| Soviets | 2 | 5 | 0 | 1 |
| Yuri | 3 | 4 | 0 | 1 |

The normal-economy comparison used the same rosters, seeds and windows
for all commanders. Each entry below gives basic infantry trained around
frame 2,700, samples of sustained pressure and samples of allied pressure,
in that order.

| Scenario | Frozen Hard | Round 1 | Round 2 | Round 3 |
| --- | ---: | ---: | ---: | ---: |
| Dustbowl 1v1, seed 1094, 25,000 frames | 50 / 6 / 0 | 18 / 0 / 0 | 16 / 6 / 0 | 16 / 0 / 0 |
| Irvine 2v2, seed 209, 21,000 frames | 84 / 46 / 0 | 20 / 5 / 0 | 17 / 22 / 0 | 21 / 0 / 0 |
| Last Stand 6v6, seed 1460, 18,000 frames | 266 / 90 / 1 | 172 / 114 / 21 | 192 / 116 / 8 | 174 / 39 / 0 |

Basic infantry counts completed GIs, Conscripts and Initiates. Pressure
required at least three advancing units within 12 cells of visible buildings
belonging to the same opponent. A sustained run covered at least five
consecutive 90-frame samples. Allied pressure counted two allied commanders
pressing the same opponent within 16 cells of each other's objectives.

On Irvine, Round 2 split scouting assignments twice. Its armies never
pressed the same opponent together there. In the 6v6 game six vehicles
reached an ally's rally after a call for help, and two armies attacked
the same front for eight consecutive samples. The later experiment had
less sustained pressure in all three games. Although its advancing units
received no flagged reversal orders on an unchanged objective, sampled
vehicle trajectories still showed frequent turns. Over two consecutive
180-frame intervals with at least six cells of displacement in each,
the heading changed by at least 120 degrees in 289 of 1,809 observations,
compared with 148 of 1,293 for Hard. This includes legitimate maneuvers.
The order check flagged turns of at least 120 degrees within 300 frames
when both destinations were at least six cells away and there had been
no recent major raid.

The last experiment with direct rally moves, extra caution on searches
and infantry weighting was withdrawn. The retained scouting changes
won a diagnostic rematch on Break at frame 31,223 by finding
a surviving naval yard. Two other previously seen cases remained losses.
These three diagnostics are excluded from the table. The changes to relief
timing and recovery after a gap in deposits have focused tests only.
No candidate won more than half of all scheduled games. The selectable
version has no held-out win rate or matched replay measurements, so these
results do not establish that it is stronger than the archived commander.

### Earlier commander comparisons

Earlier tuning rounds typically used about 100 matches on 12 maps. They
covered all three sides from both seats on land, island and naval maps.
The commander played against itself with a change turned off and against
the older team AI with a 10% handicap on the commander. Two Soviet test
opponents used `FavorUnits=` and `Turtle=` in `[VeraAIBrain]`. One built
only Kirovs and the other defended with Apocalypses, flak tracks and flak
troopers. Bridge and bunker maps tested specialist orders.

A 20-map check of the earlier commander used the retail Brutal bonuses and
parallel factories. It played both starting seats. Against Brutal Original AI,
each map used three seeds and rotated through the Soviets, Allies and Yuri.
Against the previous Brutal VERA AI, the commander played both seats on a
fourth seed with 10% less starting cash and harvester income. Games stopped
at 60,000 frames.

| Opponent | Commander wins | Opponent wins | Undecided |
| --- | ---: | ---: | ---: |
| Brutal Original AI | 109 | 0 | 11 |
| Previous Brutal VERA AI | 27 | 5 | 8 |

All eight undecided games against the previous VERA AI were played as Yuri.

## Code

- `src/rules/vera_ai.rs`: `AiProfile`, the built-in values (`VeraAiRules`), and
  `AiRules`, which gives each AI consumer the list its house reads.
- `HouseState::play_ai_profile`: the skirmish launch (`populate_launch_houses`)
  sets each computer's AI once, after `SetDifficulty` (`0x4F6EC0`), and re-arms
  its first team check and `RepairDelay` from VERA AI's values.
- The consumers: team creation (`ai_team_creation.rs`), base plans
  (`base_plan_generation.rs`), extra war factories (`vera_extra_factory` in
  `ai_base_building.rs`), refinery sites by the ore (`refinery_ore_site` in
  `ai_base_building.rs`, with `ai_ore_sites.rs`), superweapon defense
  (`superweapon/fire.rs`),
  disguise detection (`combat/greatest_threat.rs`), infantry auto-deploy
  (`techno_ai/mission_handlers.rs`), the commander's harvest income
  (`effective_purifier_count` in `miner/miner_system.rs`), the war factory
  harvester's no-ore miss (`ignores_factory_miss` in
  `miner/miner_system.rs`) and the no-ore rescan (`miner/no_ore_rescan.rs`, run
  from the house update in `world/house_defeat.rs`); `takes_no_ore_fixes` there
  also gives both to Original AI under Fix Original Gameplay Bugs.
- `SkirmishLaunchSession::computer_profile` selects the controller for each
  seat. The replay loader restores older selections from the recording.
- `src/sim/vera_commander/`: The VERA AI commander. `view.rs` shares a survey
  across the commanders due this frame, `model.rs` weighs forces (`Profile`, `Force`, `ratio`),
  `production.rs` chooses what to build, `army.rs` (with `army/strikes.rs`,
  `army/sorties.rs`, `army/bridges.rs`, `army/transports.rs`,
  `army/expand.rs`, `army/tactics.rs`,
  `army/superweapons.rs`, `army/home_guard.rs`, and
  `army/spy_watch.rs`) leads the army, fliers, ships, engineers, superweapons,
  spies, the watch against enemy spies, and MCV expansion/coastal relocation,
  `groups.rs` follows the enemy groups it sees and leads its hunts, and
  `mod.rs` runs each think and keeps its `CommanderState` in the house, so a
  save keeps it. The thinks share one table of every type's profile
  (`ProfilesCache`), kept until the rules or the interned types change. `BrainTuning` in `vera_ai.rs` reads `[VeraAIBrain]`.
- `src/sim/vera_commander/crew_plan.rs`: what infantry adds aboard a carrier
  it fires from, weighed alike where it boards (`army.rs`, `fill_carriers`)
  and where the factories plan a crew (`CrewPlan=`).
- `src/sim/vera_commander/paradrop.rs`: where VERA AI drops its paratroopers
  (`ParaDrops=`); `commander_bridge::commander_drops_paradrops` keeps the
  House AI from dropping them too.
- `src/sim/vera_commander/power_margin.rs`: the spare power VERA AI keeps
  (`PowerMargin=`); `need` says when a power plant goes first.
  `army/bio_reactors.rs` covers that need with idle infantry in its Bio
  Reactors first (`FillBioReactors=`).
- `src/sim/vera_commander/team.rs`: alliance-level team coordinator above 2+
  mutually allied VERA AI commanders (`TeamCommand=`).

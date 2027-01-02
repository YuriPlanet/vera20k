# Pathfinding at scale

VERA20K uses [Corridor A*](#corridor-a) by default. The original pathfinder
uses cell-level A* with the three-level [zone search](zone_search.rs). Cell admission and cost depend
on direction, layer, the mover, occupancy, bridges and re-path urgency. The first
node generated for a cell and layer owns it, even if a cheaper route appears later.
The [path batch](../movement/path_batch.rs) selects requests by stable id
within each urgency before work begins. Each search has its own expansion
limit. Compare the route, arrival time and waits as well as path length.

| Approach | Where it helps | Fit here |
| --- | --- | --- |
| [Tiled flow fields](https://www.gameaipro.com/GameAIPro/GameAIPro_Chapter23_Crowd_Pathfinding_and_Steering_Using_Flow_Field_Tiles.pdf) | Share a reverse search among movers heading for the same goal or portal. | Best candidate for a separate opt-in mass-order mode. First measure portal/goal reuse with real formation offsets. Key static fields by topology revision, layer and movement profile; retain live cell admission and A* fallback for traffic and special targets. |
| [Weighted Jump Point Search](https://harabor.net/data/papers/cmhse-aaai23-jpsw.pdf) | Prune symmetric paths on a weighted grid. | Preserves an optimal path under its own movement and tie rules, not the stock route. Directed entry, tubes and changing costs require a new pruning proof. |
| [HPA*](https://webdocs.cs.ualberta.ca/~mmueller/ps/2004/hpastar.pdf) | Search a portal graph instead of the full grid. | The engine already narrows the search through zones and repairs them after terrain changes. Measure corridor retries before introducing another hierarchy. |
| [ALT landmarks](https://www.microsoft.com/en-us/research/publication/computing-the-shortest-path-a-search-meets-graph-theory/) | Guide A* around static obstacles using precomputed distance bounds. | Useful for a separate static graph. Even a valid bound changes node order, ties and the stock batch budget; the distance tables also cost memory per graph. |
| [D* Lite](https://dl.acm.org/doi/abs/10.5555/777092.777167) | Reuse work after a small set of edge changes with a stable goal. | Consider it for repeated long routes with sparse topology edits, not as a retained search per Foot in a moving jam. |

Every one of them changes which cell is generated first, so every one of them changes
the route, the ties and the batch's expansion budgets. That is why none of them can
be switched on behind a build feature: they would need their own opt-in, their own
compatibility rules and their own validation, and with retail data the game has to
play as `gamemd.exe` plays it.

## Families that answer a different question

These change what the engine computes rather than how it searches, and the
original engine never asked the question they answer.

| Approach | What it answers | Fit here |
| --- | --- | --- |
| [Conflict-Based Search](https://dl.acm.org/doi/10.1016/j.artint.2014.11.006) (multi-agent path finding) | A set of paths in which no two agents occupy a cell at the same tick. | Not a fit. CBS needs every agent on one shared clock; gamemd gives each Foot its own path and settles the jam in the movement rules. Its low level is a pathfinder, so it could sit on the current one, but the shared clock and the collision-free guarantee are not what VERA simulates. |
| [ORCA](https://gamma.cs.unc.edu/ORCA/publications/ORCA.pdf) | A velocity that avoids the agents around it, without communication. | Not a fit. ORCA is continuous-space steering for robots; VERA's units move cell to cell, and the crowd is settled by the pathfinding and the movement rules. A velocity layer would be a different game. |
| [Symmetry-based search space reduction](https://ijcai.org/papers11/Papers/IJCAI11-480.pdf) (RSR) | Prune the empty rectangles of a map and connect their sides with macro edges. | A candidate for a static map only. The macro edges are a different graph, so the route and the ties change, and VERA's terrain, bridges and occupancy make the rectangles a poor fit. The zone ladder already prunes by topology. |
| [Clearance-based pathfinding and HAA*](https://users.cecs.anu.edu.au/~dharabor/pathfinding.html) | One abstract graph for agents of several sizes and terrain types. | A candidate for the same reason as RSR: a different graph, a different route. The zone ladder already narrows the search and repairs it after a terrain change. |
| Search-free pathfinding (Botea, "Ultra-Fast Optimal Pathfinding without Runtime Search", AIIDE 2011) | A route read from a precomputed portal table instead of searched. | A candidate for a mass-order mode, with the same precondition as flow fields: many movers have to share a goal or a portal. See the flow-field row above. |

## Where the frame time goes

A release profile of the 20,000-unit march (`sample` on the running benchmark, one
millisecond per sample, seven threads of 4,140 samples each) puts the pathfinding
chain at about half of the machine's samples. The parallel path batch takes 2,372
of the main thread's 4,140 samples, and every one of them is `pthread_cond_wait`:
the main thread waits for the workers. Each of the six rayon workers spends 2,271
to 2,372 of its 4,140 samples inside the batch job, and the workers sleep through
the rest (9,893 of 24,840 worker samples), so the machine is idle about 40% of
the time the search runs.

Inside the search, the workers' own samples with the idle and the kernel time
left out:

| Frame | Share of the search | What it is |
| --- | --- | --- |
| `classify_foot_entry` | ~26% | The native `Can_Enter_Cell` ask (`+0x1AC`) for every neighbour of every expanded cell. |
| the kept facts | ~23% | Occupancy, terrain and blocker reads behind the ask: `EntryFacts`, `CellOccupancy::get` and the cell object list. |
| `PathfindWorkspace::with` | ~19% | The per-search workspace accessor, with the part of the search the compiler inlined into it. |
| the open list heap | ~8% | `sift_down` and `push`. |
| `node_costs` | ~7% | g and f, the heuristic included. |
| the zone precheck | ~5% | `search_precheck_level_in`. |
| the terrain reads | ~5% | `native_cell_identity` and `native_cell_lookup`. |

The arithmetic of the heuristic is a small part of the frame, and the search is
bound by how many entry asks it makes and by the memory those asks touch, not by
how many floating-point instructions they use. That is also why the algorithmic
families above cannot pay off here by themselves: they change the number of
nodes, not the price of an ask.

One row is not native-mandated. The entry ask, the heuristic, the zone ladder and
the heap are gamemd's costs, ported. The workspace is VERA's own scratch, but the
measurement says its reset is not where the time goes: a search that cleared
nothing at all measured the same. What the row holds is what the compiler inlined
into the accessor, and the work that reaches the cells is native's shape.

The reset is cheap because of what the batch asks of it. Over the 300 ticks of the
benchmark 2,753,339 path requests wait for an answer, about 9,178 a tick, and the
batch answers 31,957 of them, about 106 a tick; the other 2,721,382, about 9,071
a tick, are left out unsearched. A search clears only the words the last search
wrote, so the clearing is bounded by the searches that ran and by what they
wrote: a few thousand words a pass next to the 2.6 million neighbour tests a
pass makes. A search that cleared nothing would save that much and no more.

The profile is of the flat 250x250 benchmark map, so its entry asks are the plain
path's: a search there floods mostly open ground, and every ask of a neighbour reads
the cell's kept facts. A map with bridges and cliffs asks more per node and reads
more per cell.

## What was tried, and what it measured

Each change below keeps the 300 frame hashes, the batch's answered and deferred
counts and the final state hash identical, and was measured as a release build
against the same machine, the same retail install and the same map, in alternating
pairs so that neither build systematically benefits from running first.

| Change | Result |
| --- | --- |
| Re-path budget checked every 256 expansions instead of 1,024 | Rejected. It removed 0.71% of expansions and did not lower mean frame time. |
| A 3x3 closed-bit stencil read in three row runs | Rejected. It cut expansions by 0.03% and raised p95 by 12.97%. |
| The heuristic's root computed from the integer square, the mantissa table still computed per root | Rejected. The square root left the A* loop, and the fastest of the runs got 2% to 6% slower. |
| The heuristic's root computed from the integer square, with the mantissa table computed once | Landed. Bit-identical output, one square root and one x87 store fewer per node, frame time unchanged. |
| The closed layers' reset replaced by a per-word generation, so a search clears nothing | Rejected. Two rounds of alternating release runs: the variant's fastest run was 2.25% and 1.77% slower than the baseline's. |

The frame time of this benchmark moves by up to 20% with the machine's load, so a
build measured against another build in one sitting proves nothing on its own. Every
number above comes from alternating the two builds and comparing the fastest run of
each, with the 300 frame hashes, the batch's answered and deferred counts and the
final state hash identical in every pair.

The landed change is arithmetic, not speed: `Sqrt_Approx` (`0x004CAC40`) stores its
argument as a binary32 that the chop control word truncates to 24 significant bits,
and the table index reads only the top 14 of them, so the dropped bits never reach
the result. The root of an integer square therefore comes out of the integer alone,
without the x87 load and store the A* used to pay for every node, and the table's
16,384 entries are computed once instead of once per node.
[`util::native_x87::sqrt_approx_square_bits`](../../util/native_x87.rs) is that path;
it is pinned against the x87 model by
`an_integer_square_root_matches_the_x87_stored_root` and
`the_integer_root_matches_the_x87_stored_root_over_its_range`, and against the
original instruction results by the existing `astar_structural_height.json`
node-cost rows. Those rows reach squares below 2²⁴, so they pin the range the
search actually asks of and not the chop above it; the chop is pinned against
the x87 model instead, and the store that decides it is `X87Chop53`'s, which the
new path goes through rather than repeating. The memoized table is pinned
against its own arithmetic by `the_memoized_mantissa_table_is_the_computed_one`,
and the retail table itself by `map::rmg`'s `sqrt_table_matches_retail_at_the_pinned_points`.

The profile above is why no further work on the A* kernel is queued: the frame is
bound by the entry asks and by the memory they touch, so the next lever is the
number of asks a search makes, not the price of an ask. The one place where VERA
pays for something no native instruction asks of it, the per-search workspace,
has now been measured and comes to nothing: clearing it per search is free. The
remaining lever is the shape of the search itself. Changing the search
changes routes, so the two planners have separate compatibility identities.

## Corridor A*

**Game Options → VERA20K Pathfinding** enables Corridor A* by default.
Turn it off for original RA2/YR routing. Skirmish stores this choice as
`[VERA] RetailPathfinding=yes` in VERA.INI. In a LAN or online room the host
chooses for all players. The replay stores the match's choice.

Retail sets the following scenario rule. A map or mode can also select
Retail in offline play. In network rooms the agreed choice always wins.

```ini
[General]
AStarCorridor=no
```

The setting applies to every player and changes the simulation configuration
hash. Use the same build and rules across peers and for replay playback.
Player saves with the previous rules digest can resume under the new default.
An explicit `no` in the saved rules keeps the original routing.

For a direct move, a stationary driver can submit its destination to
the [search batch](../movement/path_batch.rs) when the order is accepted.
The next movement pass can use the route immediately. It still checks
the driver's live state, the batch budget and the path at the next cell.

For a windowed ground route, the [zone search](zone_search.rs) stops one
level above the finest zones. The corridor can widen into another legal
cell. Strict routes and retries keep all three levels.

The [cell search](core.rs) starts inside the selected zone route. At the
edge it keeps untried directions on the heap, with a delay worth two ordinary
steps. When one of those entries wins, the search opens up and continues
from its existing frontier. A tank can take a clear side lane when a queue
makes the direct approach expensive. Every step still needs the mover's
permission. Both parts of a split expansion count against the search limit.

The [priority](corridor.rs) weights eight-way distance by 7/4. For trips
longer than eight cells, changing direction costs an extra 1/16 of a step
to favor straighter approaches to a gap. These are preferences. A unit can
still turn or wait, and two units can choose the same lane.

On clear ground, a long angled order can have many equally short routes.
Units alternate straight and diagonal runs to stay close to the line of
the order. Infantry, hover units and vehicles can try the next step across
a zone boundary. Vehicles with neighbours check for room and oncoming
traffic first. Every step still goes through the full cell entry checks.

Three adjacent drivers with the same remaining displacement give a
vehicle evidence that a formation is moving together. Any oncoming
neighbour cancels that signal. A [clearance check](corridor.rs) looks
one queue ahead for level ground with room on both sides. Only then
can a driver plan on moving traffic ahead clearing its path. This
changes the predicted wait. Actual entry still requires the cell to
be clear. On an urgent retry, the next track can take up to two
steps. A moving neighbour beyond those steps can cost just one extra
step if it has a nearby, distinct destination. Two drivers sharing the
same destination both need that space and cannot assume it will clear.

Tracked and wheeled vehicles look for [passages](passage.rs) up to one
movement queue ahead. They only plan lanes where the order crosses a
barrier or a narrow opening, so a gap to one side of an open road cannot
pull a group off course. When nearby vehicles of the same player have nearby
destinations across a barrier, the search considers the openings together.
A vehicle on the outside of a dense group also looks from the middle
of the group for other openings that its own scan might have missed.
It widens the zone corridor immediately and treats moving traffic ahead as
a short wait. An immediate blockage at maximum urgency usually carries
the full cost of routing around it. On a bridge approach the files can
break up as they merge. A moving ally heading for a nearby, distinct
slot then costs at most a marked traffic jam. A clear side lane can still
win, while a short queue alone seldom justifies a trip to another bridge.

Compact groups approach a barrier in [files](../movement/vehicle_files.rs).
At a single lane the aligned file starts first, followed by alternating
files from either side. At two lanes they enter in pairs. A group
approaching from one side feeds the nearest pair first, in lateral order.
Long files can take up to two path windows to enter. The outer files
can start later, leaving room for vehicles ahead to finish merging. The lead
vehicle can finish a diagonal merge on the normal [turning curve](../movement/track_merge.rs)
if the next cell clears in time. The turn and the diagonal must agree on
position and heading, and both cells must be level ground. A wider approach
uses the available lanes together. Vehicles keep their assigned destinations
and spread out again beyond the exit. A long approach can keep a slot
temporarily occupied by another vehicle of the same player.

Opposing groups prefer separate openings. A central divider takes precedence
over an even split, so an odd number of lanes can all carry traffic.
Groups that already approach from different sides stay on those sides.
Aligned traffic keeps left in each direction. A parked group on the
other side can also prompt a split. Sparse approaches
use destination order without staging departures. The search re-evaluates
the approach on each request.

The movement pass gives the front of a file first use of newly freed cells.
A follower stopped at a step boundary can keep the unspent part of that step
until its next turn. Waiting adds no movement budget. Entry checks, speed,
turns and sustained blockage retries still use the ordinary movement rules.
When an opening closes, drivers using a separate opening keep their place.
A two-lane merge releases both files when one lane closes. Drivers
approaching a closed lane finish the current track. They keep at most
half a file of queued travel and at most half the distance left to the
closure before asking for a new route. This lets the rows turn into the
next opening in order. Other lanes keep their routes. At a diagonal
crossing, the vehicle already moving across the corner gets priority even
when the other vehicle's destination cell is empty.

The [formation spread](../formations/group_destination.rs) keeps the
usual placement probes and the first claim on each slot. When two
ground vehicles from separate cells would share a slot on a plain move,
the later vehicle can use its original offset from the group anchor
at the destination. The search bounds the offset by group size and
tries the neighbouring cells only after trying all original offsets.
Every extra cell must be unclaimed, in play, within the height band,
in the destination zone and clear for the driver. Vehicles sharing
a source cell keep their shared assignment.

A [formation arrival](../movement/formation_arrival.rs) keeps the original
slot for drivers in files and for longer ground moves. It remains active
for a limited time if a driver has to give way near the destination.
If a traffic retry fails far from the slot, the original order can
survive the delay and use the normal path search again. A driver that
went idle can resume that move while the assignment is still live.
An active crossing retains the assignment. Corrections can only start
back on the ground. When the slot opens, the idle driver can make a short
ordinary move back. If a parked row blocks a diagonal
approach to an open slot, the driver can take a clear step along either
axis. When the slot itself is occupied, a driver already in the group
waits. An isolated driver can move a cell closer on clear ground while
keeping the original assignment.
A new order cancels that return. When a driver still has steps from the
previous move, the new slot is saved immediately. The next route search
waits until the current track allows it. The slot carries no exclusive
cell claim.

A free cell can be surrounded by parked vehicles. Outside the last
four cells of fine positioning, a driver beside the group checks for
an opening before reversing away from a nearby destination. The
check visits up to 24 cells from the destination
and treats only parked vehicles of the same owner as obstacles. If they
completely enclose the space with the driver outside, the ordinary
blocked-path retry takes over. A gap, a bridge, a tube or a larger area
keeps the original route available.

Long trips use an adaptation of [partial-refinement A*](https://fileadmin.cs.lth.se/ai/Proceedings/aaai05/PAPERS/AAAI05-221.pdf).
The movement queue holds 24 directions. Beyond two queue lengths, the
search can finish a segment on the marked route once it has gained 24
cells toward the destination. If the first queue would leave the unit no
closer, the search continues to the destination. The unit keeps its order
and plans again as the queue runs out. A moving blocker outside the
positioning radius costs a short wait on a partial route retry. Once a
sparse column is close to an entrance on a long route, local search
finishes the approach. Vehicles leaving the column no longer change
the tail's choice of entrance just by dropping out of the scan.

On an urgent retry more than eight cells from its destination, a driver
away from bridges can queue behind a moving column instead of driving
around the obstacle. The vehicle ahead must be advancing toward a
different slot near the driver's own destination, with a second such
vehicle next to it. The column then costs two jammed steps. A single
blocker, a shorter trip or a neighbour driving the other way still pays
the full avoidance cost outside the bridge queue described above. So does
a column that friendly traffic is about to meet head on. The driver
follows the line of vehicles in front of the column for up to ten of
them. A line that ends in a free cell, or at a stopped vehicle with no
route, still has room to move on. With any other line, and a vehicle up
to sixteen cells ahead travelling the other way, the driver does not
queue. Both rules count the player's own vehicles and allies'.

Columns that still meet head on [back out](../movement/back_out.rs) of the
jam. This covers vehicles that drive on a player's plain move of more than
eight cells, but not miners, which would go and look for ore while they wait.
Such a vehicle pulls over once it has made no headway for 120 frames and
friendly ground traffic that has stood still as long is coming the other way,
within 60 degrees of head on and at most sixteen cells ahead. It drives back
to the nearest free cell that is three cells clear of that traffic's line
and has open ground all round. From a bridge it runs back along the deck to
land. It never waits on ice that can break, or drives from land onto such ice
to pull over. Only a vehicle with free cells behind it can leave, so a jam comes
apart from its outer end. One direction gives way first. The other waits
three times as long before it moves. A vehicle that has pulled over resumes
its order and its formation slot when no such traffic is left within 24 cells
ahead, or after 900 frames at most. Any new order or a Chronosphere warp
cancels the return. Repeating a move in the same direction keeps the time
already waited. Enemies never count as traffic, so a blockade still holds.

## Coordinated moves and corners

With [Move Together](../../../docs/en/formation-line.md#move-together),
each vehicle or infantry unit receives its own move and a group number.
The simulation checks each order independently. The [path batch](../movement/group_pace.rs)
samples progress against the slowest moving members of the same order.
Faster drivers can ease off or catch up within their own normal movement
budgets. A stalled vehicle stops setting the pace. The approach to a
bridge, the deck and the final parking manoeuvre can use the full budget.
Ordinary moves keep their own speeds.

With Corridor A* enabled, a tracked or wheeled vehicle on a plain move
[eases off](../movement/vehicle_follow.rs) when it closes on a slower
vehicle of the same player on the same straight track, along rows,
columns and diagonals. It reads the pace of up to three vehicles ahead,
so the vehicles right behind a slower one slow down with it instead of
stopping and starting. Beyond the nearest vehicle it counts only one in
the very next cell that keeps driving straight on, so the second and
third follower can still close up for a moment. Vehicles farther back
still close up on the ones in front of them. The limit never adds speed.
Turns, new destinations, the final positioning step and a stopped vehicle
ahead keep the ordinary movement and blocked-path rules. A vehicle that
has not been assigned to a file can merge into a bend that opens during a
diagonal approach while it is more than half a movement queue from its
destination. A vehicle waiting behind traffic starts following as soon as
its lane is clearing, without asking for a new route.

With Corridor A* enabled, [turn guidance](corner.rs) uses the outside
faces of an obstacle to estimate the available lanes. The inside file
turns first. Wider files travel farther before turning. The route costs
are preferences. Every step still needs the ordinary entry and collision
checks. A paced group making a small sideways adjustment on open terrain
can line up early so vehicles reach their slots without a last-cell turn.

When a whole group receives a single move to a clear right-angle exit,
[slot assignment](../formations/formation_flow.rs) can rotate the footprint
to match the turn. If the spread would leave vehicles sharing a position,
it can look for a connected set of open cells around the click. Both
operations check the proposed placements for every driver. Explicit line
and formation destinations keep their own assignments.

## High bridges

[Bridge guidance](bridge_route.rs) reads the intact span and its ramps
from the current map. Tracked and wheeled drivers prefer to line up on
the approach. A diagonal merge at the ramp costs less than changing lanes
on the deck. A driver expects moving traffic ahead to clear its lane.
A stationary obstacle can still force a lane change. A friendly vehicle or
soldier parked in the lane costs more than changing lanes and back, as long
as some lane is clear in that row and the next. The driver usually passes
it instead of waiting for it to move. With opposing traffic it can still
wait when only the outer lane against the flow is free. At a crossing,
only units on the driver's own deck count. The driver follows the same
tracks and pays the same turning time as on other moves.

On deck a vehicle can keep its current directions through a brief
blockage behind a friendly driver going the same way. On open ground
this requires a straight queue, matching orders within one cell of
displacement and room on both sides ahead. Both movement passes use
the same check. The vehicle still waits for the cell to be clear and
retries sustained blockages normally. For a nearby destination on the
same bank the route charges a return onto the bridge like a marked
moving blocker on an urgent retry. An exit queue alone should not send
a driver back across the span.

With one-way traffic a compact group wider than the deck can use all
three lanes. The front of each file moves first, including on the deck.
A faster vehicle approaching a slower one in its lane eases off as
the gap closes. It still pays the usual movement and turn costs.

For a shared ground click, a rectangular group can fill its
[landing positions](landing.rs) from the far rows back. Each lane
receives a strip of the original footprint. Every exchanged slot must
pass the driver's own entry checks. Explicit destinations stay with
their drivers.

The search checks for traffic on the deck and up to eight cells past the
far ramp. Aligned spans with up to three cells of flat road at deck
height share this check. On the landing it checks ground traffic. A
broken span over lower ground ends the scan. A column waiting at the
opposite ramp can receive an order after the first group starts moving.
With opposing traffic both groups keep left.
The group travelling toward lower map coordinates also gets the middle
lane. Compact groups merge in files before reaching the deck and start
spreading out beyond the far ramp. Traffic underneath the bridge stays
on the ground layer and does not claim deck lanes.

Each search reads the current orders and bridge geometry. The planner
does not cache lane ownership across searches. The ordinary layer, height
and cell entry rules still decide whether a step is possible. A trip
starting on the deck can use lane costs without partial refinement.
Trains, leaders with followers, movers actively avoiding threats and
orders to a cell on the deck keep their ordinary route search.

## The mass order, and what a shared field would change

A click can give every selected unit the same initial destination cell
([`click_command`](../../app/input/context_order/click_command.rs)).
The [group order handler](../world/group_orders.rs) can spread a group
order across formation slots before individual units ask for a path.
Sharing the middle of a route can still help when the final cells differ.

The batch plans a separate path per unit. The earlier 300-tick profile
above used the previous scheduler. With a single shared goal cell, a
reverse search could instead guide many units down the same gradient.

The benchmark's march gives every unit a formation-offset destination, so
few registrations share an exact goal. A field for a common passage could
guide several units until they split up for the final approach.

That is the flow field of the survey's first row, and it is not a small change:
a field is a different graph, so it gives different routes, and the game has to
ask for it. What it would need:

- A switch of its own, read from the rules or the map, off with retail data.
- One field per (goal cell, movement profile), because the edge cost is the
  mover's own, and the fields keyed by the map's topology revision, so a bridge
  lost or a wall built empties them.
- The unit's own admission kept: the field is a guide over the terrain, and a
  unit the field sends into a wall it cannot enter asks for its own path again,
  which is what the jam machinery already does.
- Its own measurement: the frame hashes are not expected to hold, because the
  routes change. The arrival order, the queue delays and the expansions per
  answered request are what to measure.

To compare release builds from the same machine and retail install:

```sh
python -m tools.scale_map target/scale/flat500.map --size 250
python -m tools.cargo_run -- build --locked --release -p vera20k-core --bin sim-bench
bench=$(python -m tools.cargo_run --resolve sim-bench --profile release)
"$bench" --map target/scale/flat500.map --scenario march --seed 1 \
  --units 20000 --houses 30 --ticks 300 --frame-hashes target/scale/march.hashes
```

Set `RA2_DIR` to the retail install. Preserve each run’s `march.hashes`
and compare every line across thread counts on the same build. Check the
batch’s answer counts, waits and expansions separately. Alternate builds
and report all runs together so machine load is visible.

For both planners, measure shared destinations and formation offsets separately.
Exercise bridge layers and topology changes and measure arrival and queue delays.
Changes to route selection also need replay and multiplayer compatibility checks.

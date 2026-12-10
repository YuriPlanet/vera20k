# Per-factory production queues (experimental)

A VERA rules key, off by default. A mod, mode or map may set it.

```ini
[General]
PerFactoryQueues=no ; boolean
```

Players turn it on with **Experimental → Per-factory production queues** in
Options, under **Enable experimental features (master)** (`[VERA]
ExperimentalMaster=yes` and `[VERA] PerFactoryQueues=yes` in `VERA.INI`). The
box is a rule switch, as Original AI is (`rules/personal_rules.rs`): the next
offline scenario's root gets `[General] PerFactoryQueues=yes`, so the
simulation, saves, replays and the rules hash all read the same value, and a
match keeps what it started with. Network rooms and a launcher's network match
play without the box (`HostRules` leaves it out): the orders that name their
factories have no native event record to travel in yet. Where a map, mode or
mod sets the key in a network match anyway, the sidebar sends stock PRODUCE,
SUSPEND and ABANDON events, which go to any factory (ALL), so every peer plays
the same.

## What changes

- Every Construction Yard, Barracks, War Factory, Airfield and Shipyard
  builds its own product (`FactoryHolder::PlayerBuilding`). A Construction
  Yard has a Building and a Defense slot, as in YR's two structure strips.
- Each factory builds at single-factory speed: `MultipleFactory=` does not
  stack, so more factories mean more builds at once, not faster ones.
- Orders wait in one queue per house, oldest first (`ProductionState::demand`).
  An order is bound to the factories that were selected when it was given,
  or to any factory of its kind (ALL) when none was. Every tick, an idle
  factory takes the oldest order it can build; among idle factories the one
  with the lowest id goes first. A selection none of which can build the type
  refuses the order instead of falling back to another factory.
- Without `[General] BuildingProductionQueue=yes` a yard still builds without
  a queue: a structure order starts at an idle yard in scope or is refused.
- A factory that is offline (EMP, powered off, cut from its `PoweredBy=`)
  takes no order until it is back.
- A unit leaves the factory that built it. An aircraft whose airfield filled
  up while it was building lands at another airfield with a free pad.
- Losing a factory (destroyed, sold or captured) abandons and refunds only
  its own product. An order bound to it alone goes back to ALL.
- `BuildLimit=` counts the waiting orders.
- There is no primary factory: no primary cursor, no `TogglePrimaryFactory`
  and no Rotate Primary hotkey.
- Factories become band-selectable (a band that covers any unit selects only
  the units) and T selects the factories of one type.
- A lost prerequisite cancels the slots' builds and the waiting orders of
  what can no longer be built, as stock's strip recheck does.
- An idle factory starts an order whatever `MaximumQueuedObjects=` is; only
  an order that would wait counts against the queue (that many per factory).
- A product that can never leave its factory is abandoned and refunded, as
  stock's.

## Who it applies to

Only the houses people control, in offline skirmish and campaign games
(`Simulation::plays_per_factory`: the switch is on and the ordering house is
human). Computer houses keep stock production in full: skirmish AI, campaign
houses run by triggers and AI teams, and the orders a Wasm module or a bot
seat gives. A computer house builds one product per kind at a time, and each
extra factory of that kind speeds that one line up by `MultipleFactory=`, so
an AI team that waits for six tanks fills, and attacks, when it does in stock.

Stock AI production asks one line per kind for its next product and has no
factory selection to scope orders with, and maps, campaigns and AI teams are
tuned to stock rates: with several factories building at once, those teams
would fill and attack sooner. Per-factory queues for computer houses would
need a production policy of their own and balance testing.

## The bottom bar

The bar draws in the free part of the command bar, or in a strip above it
when that part is too narrow or the bar is closed. It follows the sidebar's
tab:

- The plate shows the tab's factory kind, the scope (ALL, one factory or a
  group) and how many factories build, idle or wait.
- One tile per factory of the tab, in id order, shows its product, progress,
  time left and state (building, idle, held, blocked, ready, offline). A click
  selects only that factory, Shift+click adds or removes it, and a double
  click also moves the camera to it. A ready structure's tile places it.
- The queue dock lists the waiting orders the scope shows.
- Hovering a tile shows a card with its queue; hovering a cameo marks the
  factory its order would start at.

The map selection is the only owner of the scope: selecting factories on the
map, with the bar or with T scopes the sidebar's cameos and the orders they
give, and selecting only factories switches the sidebar to their tab.

## Where VERA20K owns it

- `rules/ruleset/general.rs` — the `[General]` read; `ruleset/config_hash.rs`
  hashes it only while on.
- `rules/personal_rules.rs` — the Options box composed into the scenario root.
- `sim/production/per_factory.rs` — the demand queue, the idle factories'
  pull, the per-factory QUEUE, cancel and hold orders, deliveries and the
  factory slots the client reads.
- `sim/production/factory.rs`, `factory_lifecycle.rs`, `factory_ai.rs`,
  `production_placement.rs`, `can_build.rs` — the `PlayerBuilding` holder,
  single-factory speed, placement, detaching a lost factory and the factory
  scan's every-candidate form.
- `sim/world/world_commands.rs` — the three per-factory orders, and the stock
  orders routed to the demand queue while the switch is on.
- `sim/snapshot/migration.rs` — older saves convert with no waiting order.
- `ui/per_factory.rs` and `app/presentation/per_factory_bar.rs` — the bar.
- `app/input/` — the scoped orders, Ctrl+click build repeat, band and type
  selection.

## Residuals

- Offline games only, until the three orders have a VERA event record; a
  network match a map sets the key for orders for ALL.
- The computer houses do not use per-factory queues (see
  [Who it applies to](#who-it-applies-to)).

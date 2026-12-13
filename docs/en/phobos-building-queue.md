# Building production queue

Every build reads Phobos' rules key; a mod, mode or map may set it. Default is
`no`.

```ini
[General]
BuildingProductionQueue=no ; boolean
```

Players turn it on with **Gameplay → Building Production Queue** in Options
(`[VERA] BuildingProductionQueue=yes` in `VERA.INI`). That box is a rule
switch, as Terrain Deformation is (`rules/personal_rules.rs`): the next offline
scenario's root gets `[General] BuildingProductionQueue=yes`, so the simulation,
saves, replays and the rules hash all read the same value, and a match keeps
what it started with. A network room plays its host's box instead
(`HostRules`, [room rules](Networking.md#room-rules)), which the host can also
tick in the room's Game Options; a launcher's network match (`tools/spawn`) has
no host and plays without it. The key is read outside `phobos_read`,
so the box does not switch the rest of Phobos on.

With the switch on, a BuildingType cameo press appends behind the category
factory's running or completed product instead of being dropped or replacing
the held building. The queued building's construction starts only after the
current completed building is placed. VERA's existing Shift-Click batch queue
may also append multiple building copies when `[VERA] ShiftQueue=` is enabled.
A computer house whose base planner runs without player rules also keeps a
small tail of its next planned buildings, so the option changes AI pace as
well as a human strip.

Source: `HouseClass_BeginProduction` busy refusal is skipped at `0x4FA520`,
`FactoryClass_QueueProduction`'s held-product abandon is skipped at `0x4C9C7B`,
and `SelectClass::Action`'s busy structure check is skipped at `0x6AB689`
(`src/Ext/Building/Hooks.cpp`).

## Where VERA20K owns it

- `rules/ruleset.rs` — the `[General]` read and its configuration hash.
- `rules/personal_rules.rs` — the Options box composed into the scenario root.
- `app/persistence/options_profile.rs` — the `[VERA]` read/write and default.
- `ui/main_menu_dialogs/options.rs` — the Options checkbox and its event.
- `sim/production/factory_lifecycle.rs` — `enqueue_selected` gates the busy
  refusal and the held-product abandonment; the existing generic queue tail
  already starts the next building after placement.
- `sim/snapshot/migration.rs` — the current layout id and the empty AI tail
  every older save converts with.
- `sim/ai_base_building.rs` — `HouseAiProduction` keeps up to four planned
  building types behind the current choice, and `choose_building` fills that
  tail only while the option is on. `advance_building_choice` promotes the
  next type when the current building leaves the yard; an abandoned computer
  build takes the same step. The queue stays part of the house state, so
  saves and hashes see it.
- `sim/production/factory_ai.rs` — a refused computer building start consumes
  the queued head instead of wiping the tail; with the switch off it is the
  stock clear.
- `app/input/sidebar_eva.rs` — a busy structure strip accepts the press, and
  Shift repeat may append when the switch is on.
- `app/input/dispatch.rs` — passes the rules switch to the click decision.
- `app/presentation/sidebar_build.rs` — opens the Building/Defense queue-count
  badge when the runtime Phobos switch or the rules switch is on. The badge
  lookup is unconditional in a Phobos game, so a default game that only
  turns on the queue reads the same structure factory lookup.
- `sim/production/factory.rs` — `cancel_one` follows Phobos'
  `HouseClass_AbandonProduction_RewriteForBuilding @ 0x004FAAD8`, which replaces
  vanilla's `BuildCat == DontCare` test so a structure cancel removes queued
  copies before the held product. The rewrite is unconditional in Phobos, and
  the rules switch also enables it in a default game: the caller combines
  `rules.phobos()` with `[General] BuildingProductionQueue=`. That is what makes
  Shift + right-click ABANDON_ALL drain every queued copy of the clicked type
  (with `Shift-Click Batch Queue` also on) instead of abandoning only the held
  building.

## Limits

- The computer tail is deliberately four planned building types, not node
  identities: a type is kept while any open plan node still wants it, so two
  nodes of one type share one tail slot. It does not invent new plan nodes, skip
  prerequisites, or raise `MaximumQueuedObjects`; a node it cannot place still
  fails through the ordinary factory path.
- Queued building cameos use the existing generic queue count.
- A single structure cancel with a nonzero BuildCat removes one queued copy
  and keeps the held product. The shared `Abandon_Production` body is tested
  through `cancel_production_for_owner` on a queued structure; the other
  callers keep their native selectors (mobile delivery and failed-delivery
  refund have no BuildCat, and a post-placement abandon has no held product
  and takes the null-held skip).
- Shift-Click batching for buildings is VERA's convenience, not native
  behavior; it remains governed by `[VERA] ShiftQueue=` and
  `[General] MaximumQueuedObjects=`.

## Design stance / 设计立场

The building production queue originates in Phobos, but VERA20K promotes it
to a first-party player option available in **every** build — no feature flag
and no dependence on a Phobos ruleset. It changes how production plays, so it
reaches the simulation as a rule of the scenario that every peer, save and
replay reads, never as one client's preference. It materially improves the
playing experience. A network room plays its host's choice, as it does the
host's Terrain Deformation. This follows the precedent of VERA's Shift-Click
batch queue, which was adopted from Ares and likewise promoted to a normal,
always-available convenience.

建筑生产线虽源自 Phobos，但我们把它转正为所有构建都可用的一方玩家功能：
不依赖 Phobos 编译开关，也不依赖 Phobos 规则集。它会改变生产的玩法，所以
以场景规则的形式进入模拟，所有玩家、存档和录像读到的都一样，而不是某个
客户端自己的偏好。它能显著改善玩家体验。联机房间使用房主的设置，与地形
变形一样。这与 VERA 从 Ares 引入 Shift-Click 批量
队列、并把它转成普通可用功能的先例一致。

# WASM AI development: scope and upstream coordination draft

Status: draft, 2026-12-25. This branch is based directly on upstream `YuriPlanet/vera20k:main`. The initial pull request adds this document only. It is a coordination record, not a request to merge a feature, and it does not claim that a WASM migration or conformance test has passed.

## Why propose this work here

SkyLyn has substantial AutoPlay behavior developed inside a larger native engine tree. Rebuilding, launching and debugging the whole engine for each AI change makes iteration expensive, and subsequent development branches introduced behavior regressions. We want to make the AI an independently buildable WASM module while the VERA20K host continues to own the game rules, simulation, legal observations, commands and actual effects.

This does not propose a second game engine or moving SkyLyn tactics into the upstream host. A stable, independently tested module lets both sides identify the small host features that a real AI needs, rather than combining AI strategy, engine integration and host changes in one large patch.

## Responsibilities and split

- **Upstream VERA20K** owns simulation, rule execution, legal views, ordinary player command admission, native feedback and deterministic scheduling. Existing compatible mechanisms should be reused where possible.
- **WASM SDK** exposes host capabilities clearly and carries their version/error semantics. Exposure of a read or action does not by itself grant fairness or a privilege to the module.
- **SkyLyn's independent AI repository** owns the decision logic, its autonomous behavior and the player-delegation logic for an assistant. Its existing work is another starting point, not a drop-in replacement for a tested migration.
- **Native AP-022** remains a behavior reference; it is not pulled into this PR. The first WASM target is a constrained autonomous AI. Explicit cheat configurations and player-administered assistance remain separate workstreams.

## Scope and staged validation

1. **One real, constrained loop first.** Plan to establish a small standard controller path using ordinary player visibility and economy, verify the controller identity and the actual command outcome, and measure the host cost. Legitimate diagnostic controls or forced commands may test an adapter but are not evidence of autonomous behavior.
2. **Preserve compatibility while making controller permissions explicit.** Do not silently change existing mods, maps or hosted bots. Where the host cannot enforce the advertised standard-player contract, distinguish already-supported capabilities from new protection. Extra information, resources or cheat mechanisms require an explicit game setting and should be observable and reversible.
3. **Make upstream requests evidence-driven.** If an observation, a legal command, feedback or lifecycle case is missing, provide the affected source, a minimal real reproduction and the smallest scope that could fix it. Do not prescribe a new universal ABI from this outline, and do not ask upstream to implement SkyLyn's economy or combat policy.
4. **Compare behavior, not only names.** Use real game outcomes and cost to show which AP-022 capabilities have been ported and that working behavior has not been weakened. A successful compile, task count or earlier native win rate is not a WASM result. A reference candidate should be compared under its recorded rules, initial conditions and permissions rather than switching settings silently.
5. **WIP handoff.** Leave this PR as a draft while the work is exploratory. Move it forward when there is a concrete implementation, reproducible evidence and a clearly defined change to review. Relevant maintainers can then review the actual scope and decide independently whether to merge.

## Points for early feedback

- Which existing WASM observation, command and feedback entry points best support the first small real controller loop?
- How should default compatible modules and an enforceable, restricted standard controller coexist without changing gameplay for unrelated participants?
- What small upstream issues or pull requests would be acceptable if the WASM work exposes a missing capability? Discussion here can start at an interface boundary; it should not expand into a rewrite of the engine.

Related context: [YuriPlanet/vera20k#6400](https://github.com/YuriPlanet/vera20k/issues/6400). That issue and earlier design reviews are discussion evidence, not current implementation or approval. This initial PR deliberately contains no downstream artifacts, private notes, native branch history or untested source changes.

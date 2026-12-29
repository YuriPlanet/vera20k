# Spatial Federation — development plan

Status: experimental, optional. Baseline: upstream `f6e98531778c01784956454277a903eb20a7a837` (#6808). Branch: `feature/spatial-federation`. Design owner: project contributors; do not confuse this with the relay's network federation.

## Product and scope

The first convincing result is a human playing an actual native VERA20k client connected to a local dedicated server against AI, on one continuous world. The server owns rules and heavy computation; the client owns input, rendering, audio and UI, not another full simulation. Aim for a playable 512×512, 1 human + 119 AI battle, then 20,000 active units. Larger maps and 240/480 seats are research targets, not promises. Keep Classic and the merged dedicated lockstep path unchanged. Offline/local play takes priority over 120-human network compatibility. Small documented timing/AI differences are acceptable; no missing mechanics, lost/duplicated entities, incorrect economy or invisible boundaries. Same-build repeatability remains desirable; exact cross-mode hashes are not a release gate.

## Architecture

One global authority writer owns House identity, credits, power, technology, diplomacy, global events, victory, strategic AI state and global entity routing. Heavy strategic analysis may be computed elsewhere and committed by the owner. Local native sub-simulations own entities, occupancy, tactical AI, paths, combat and production execution. A fixed spatial chunk is not a region or a thread. Regions are dynamic groups of chunks, scheduled on a bounded worker pool. Begin with two owners and a strict zero-frame global commit barrier. Add 1–3-frame lookahead only with a defined causal contract, no retroactive mutations and bounded queues. At a congested seam, merge dependent regions before unsafe work; split after dependencies resolve and hysteresis. Keep one global ID and exactly one active owner; transfer complete native state, references and occupancy at safe boundaries. Sparse read-only halos and ordered remote effects for routine seam traffic. A merged hotspot may still benefit from system-level parallelism. Never manufacture independent games to claim a single-world speedup.

## Delivery milestones

| Stage | Increment | Acceptance |
|---|---|---|
| F0 | Clean branch, source audit, matched Classic baseline and handoff | Build and focused tests on real checkout; record baseline before performance claims |
| F1 | Native server + native client, initially one original Simulation | Client plays a real 1vAI match (deploy/build/place/produce/select/move/attack, audio/UI/outcome), no local world ticks in attached mode; server advances without client polling |
| F2 | Two actual regional native simulations on a continuous map | Native client sees both, concurrent worker measurements, strict barrier, no duplicated global state |
| F3 | Native migration, path portals/halo, cross-region combat | Mixed groups cross both ways, fight at seam, preserve state/references/occupancy, include projectiles/cargo |
| F4 | Complete global authority and base-game rules | Shared money/technology/power, one strategic identity, global effects and victory; server handles ordinary skirmish |
| F5 | Dependency-driven merge/split and scheduling | Dense seam engagement merges; later split; unrelated regions still parallel; safe ownership fence; optional bounded frame lead after strict mode |
| F6 | Full playable 120-seat skirmish | Human completes 512×512 1+119 AI game through native client, including meaningful cross-region combat |
| F7 | Profile and optimize 3k/5k/10k/15k/20k active entities | Matched workloads and live demo, aim 45 TPS (22.22 ms) and >=1.25x useful improvement, 2–4x aspirational; no unsupported performance claims |
| F8 | Map/seat expansion | Investigate 1024/2048 maps, 240/480 seats, coordinate/ID/format limits separately |
| F9 | Remote play/watch, persistence/recovery, public service security | Independent milestones; not blockers for local performance |

F1 is a vertical slice, not a reason to build a second engine. Use existing native load, command admission, runtime and presentation seams. A local diagnostic backend adapter is not a graphical client or production wire protocol. Prefer a narrow native projection with stable entity handles, initial map/rules identity, deltas/lifecycle/effect events, factory/sidebar/fog state and explicit resync. Avoid per-frame world saves, synthetic rendering, or a whole mutable replica. A disconnected client must never fall back to locally authoritative ticks. Test end-to-end before scaling.

## Historical references (inspect, do not merge wholesale)

All references refer to the supplied shallow archive; fetch full history if an older SHA is missing.

- `feature/regional-sim-runtime-11g`: independent workers, early migration and benchmark evidence (different workloads, not equivalent gameplay).
- `feature/regional-sim-runtime-12b`: matched partition serial/parallel controls.
- `feature/regional-sim-runtime-12g3` (`5f5e80a3`): frozen 12O.5 descendants; `services/sim-server/src/native_cohort.rs`, `native_map_partition.rs`, `native_global.rs`, `native_lifecycle.rs`, `native_foot_partition.rs`, `playable_socket.rs`, `playable_view.rs`; `src/federation_wire.rs`, `src/app/federation_play_client.rs`, `src/app/federation_client.rs`. Inspect the latter before designing new wire/presentation seams. Old client used bootstrap + replica + custom input/projection hooks, not a drop-in current client.
- `feature/dedicated-server`: `services/dedicated-server/src/{worker,protocol,host,journal,checkpoint,watch}.rs` for lifecycle/error lessons; old snapshot/replication work did not yield maintainable full native gameplay. Do not repeat full-state replication as primary path.
- Main: `src/play_cli/{session,command,observe,protocol}.rs`, `src/bin/vera20k-play.rs` (native GPU-free skirmish, 0–7 opponents); `src/sim/runtime.rs`, `src/app/match_runtime/{sim_host,sim_tick}.rs`; `tools/dedicated_lockstep/` for host/tickets; `services/relay-protocol/src/sequenced.rs` for existing lockstep. Current lockstep relay owns command order, not world state. Its 2–8-slot setup is not the target 120-seat server backend.
- Folia reference: https://docs.papermc.io/folia/reference/region-logic/ and https://docs.papermc.io/folia/reference/overview/. Inspiration, not a claim that RTS dependencies are solved.
- Original issue: https://github.com/YuriPlanet/vera20k/issues/6741. Early 3.73x normalized estimate compared non-equivalent runs; 12O.5 durable comparison ~1.10x with zero cross-receiver/impact/flight records. Do not reuse them as production benchmarks.

## Evidence and operating rules

Follow `AGENTS.md`: isolated branch, native rules, focused tests via shared Cargo runner, independent review before PR, no commits to main. Keep `CHECKPOINT.md` current. Every milestone should leave a usable or measurable increment, not only reports. For profiling use the same build/map/roster/seed/command workload/CPU budget and comparable actual activity, separately report startup, simulation, projection and transport. Compare classic, same partitions serial vs parallel, balanced and concentrated hotspots, repeated crossings and dense combat. Report tick p50/p95/p99, actual committed TPS, frame divergence, queue/migration counts, CPU/RSS, client FPS/input latency. Do not count early match end as full budget. No benchmark substitutes for a real native client match.

Demo: show 1+119 AI on a continuous map, move/attack across seams, live worker/cohort telemetry, matched Classic comparison; later show low-power device offload. Keep original relay/Classic tests intact. Never mark a stage completed without evidence; record blockers and next action.

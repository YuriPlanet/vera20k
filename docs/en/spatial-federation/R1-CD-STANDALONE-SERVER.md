# R1-C continuation / R1-D — independent server workspace candidate

Status: source implementation; not native-accepted. ADR-001 remains binding.
Exact preceding R1-B/C tree: `ec12d600048fcc5dd822aad79c4ed58175a8a3ce`.
P1-J remains the last user-accepted native reference. No remote fetch, main
modification, external publishing, or game rule reimplementation.

## R1-C continuation: navigation physical storage

The real `RegionalPlane<T>` used by PathGrid, retained Zone and hierarchy
rows moves into the dependency-free `vera20k-spatial-core::plane` module.
Dense fast access, global row-major canonical iteration, partial rectangular
buckets, tile-local Arc COW, complete duplicate/out-of-range rejection before
writes, physical worker publication and measured dispatch evidence are moved
rather than reimplemented. The native wrapper retains serde's canonical
sequence encoding, test-only dense materialization seam and native worker
injection. The same existing native pathfinding tests remain; the independent
core gains an explicit partial tile/COW/atomic refusal test. No second worker
pool or altered native game rule. `NativeWorkers` and the read-only core
schedule are exposed through the existing engine-side cohort adapter. A local
pathfinding dependency on Spatial Core is a transitional integration seam.
`ChunkedVec`, terrain/overlay mirrors, global Zone connectivity and bridge
callbacks, actor lifecycle and transaction execution remain native; minimal
upstream patch scope is still not proven. No new full-frame authority.

## R1-D: standalone workspace and host

- `spatial/Cargo.toml` contains only `upstream-adapter` and `services/server`.
  It is excluded from the native root workspace. The neutral core remains a
  separate dependency-free locked workspace, used by native path dependencies.
- `vera20k-spatial-server` depends directly only on `vera20k-spatial-upstream-adapter`.
  The adapter depends on the existing native Play CLI, launch registry and util;
  it handles native launch mapping, retail lookup, stderr logging and native game
  stack size. No direct server access to native mutable Simulation.
- The process runs exactly one native headless Session on the engine-sized
  authority thread, delegates all JSONL reads, ticks, commands, state and quit to
  the existing native protocol, drops the initial observation after publishing
  it, and returns nonzero on fatal failure. No GUI/audio initialization or
  public listener is added. Existing local gateway can use `--play-bin` with
  this binary. No new multiplayer protocol, 120 seats, autonomous wall-clock
  stepping, complete independent regional Tick or secure remote service.
- The current workspace depends on the pinned **patched checkout** by relative
  paths, not arbitrary unmodified upstream. Root workspace manifests and lock
  retain transitional native core dependencies. Independence of the Cargo
  workspace is not independence from these engine extension seams.

## Build and acceptance

From the checkout root, first run:

```sh
python -m tools.spatial_federation.build_server --repo . --bootstrap-lock
```

The tool holds the native shared build lock, uses a distinct Spatial target
folder, seeds a missing server lock from the pinned native lock, lets Cargo
resolve it, rejects unreviewed external package versions, and validates actual
host-filtered Cargo metadata, including only the two intended workspace members,
server-to-adapter-only dependency, pinned native paths and no graphical/audio
closure. A failed initial resolution removes the seed; a successfully resolved
lock is retained for subsequent `--locked` commands. The server lock is **not**
pre-generated here because Cargo is absent. Root lock changes are limited to
local path packages and also require local locked resolution. Check the generated
lock into the Spatial workspace after successful review. No automatic registry
version upgrade or lock replacement on subsequent builds. Use `--offline` if the
cache suffices. A future upstream version change requires a reviewed new lock.

The build script runs adapter and server Rust tests, builds the executable from
this workspace, obtains its exact path from Cargo artifact output (no guessed
binary path), and checks help and invalid-argument rejection. Add `--retail-dir`
for native ready/state/one-tick/quit smoke in separate ordinary and explicit
parallel regional-world processes; require physical installation evidence on
stderr in the parallel process. This is not a speed or full-region Tick gate.
Use `--release` only when requesting an optimized runnable artifact.

Full cumulative verifier (including neutral core, native client compile, server
build, prior native regression gates):

```sh
python -m tools.spatial_federation.verify --repo . --log spatial-r1cd-verification.log
```

With the generated lock, direct standalone build is also possible:

```sh
cargo build --manifest-path spatial/Cargo.toml --locked -p vera20k-spatial-server
```

For controlled builds prefer the shared-lock tool. Runtime uses the existing
native `VERA20K_SPATIAL_*` process configuration; ordinary remains the default.
The gateway remains a loopback development bridge; set mode explicitly before
launching it and give it the executable path reported by the builder. Existing
native Classic, lockstep and client code are not replaced.

## Remaining exit gates

R1-C: complete seam audit/reduction for remaining native map storage and complex
execution/receiver contracts; validate original native semantics and minimize
patches, not merely move files. R1-D: actual Cargo metadata/lock resolution,
standalone build, binary smoke and native retail smoke from a toolchain-enabled
checkout. No local Cargo or rustc was available; Python tests and static graph
checks are not substitutes. R1-E: real upstream revision upgrade and rollback
exercise, before P2/P3. Do not mark R1 complete before these gates.

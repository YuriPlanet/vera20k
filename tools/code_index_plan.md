# Rust code index

The index maps Rust symbols, modules, importers and workspace crates. It uses
Python 3.12 and SQLite. Run these commands in the repository root.

~~~sh
python -m tools.code_index --help
python -m tools.code_index search "PlanningState"
python -m tools.code_index --no-cache pr-assess --base origin/main --head HEAD
python -m tools.code_index --no-cache pr-packet --base origin/main --head HEAD
~~~

The local cache speeds up repeated queries. Use the no-cache option on shared
machines or for a one-off review. A comparison with a base revision starts at
the merge base. For changes in a working tree, pass the changed paths to
`pr-assess --files`.

## Reading a report

The report highlights changed public APIs, possible callers, dependency
direction, performance-sensitive sections and protected paths. It lists up to
five places to start a review. A low score can miss meaningful changes. The
scanner reads source text, so macro expansion and conditional builds can produce
different results. For a change outside Rust it checks paths without calculating
Rust symbol or dependency counts.

## Pull requests

The read-only `PR blast radius` workflow uses the PR merge commit and writes
its findings to the Actions run summary and a short-lived artifact. A separate
default-branch `workflow_run` job downloads that artifact and updates one
sticky PR comment without checking out PR code or exposing write permission to
the PR workflow. The contributor can change the scanner, so reviewers should
verify findings against the diff and the repository's required checks.

## EVA export

~~~sh
python -m tools.code_index --no-cache export-eva --out <dir>
~~~

Produces two deterministic, read-only static artifacts for EVA (Every VERA20K
Answer): `topology.json` (workspace crates, precomputed transitive downstream
blast-radius counts, subsystems, `LAYER_RULES`, monoliths, production file
table, and `HEAD` commit SHA provenance) and `code-index.bin` (`EVACOD01`
4-byte-aligned little-endian binary index of production FTS tokens, `pub`
symbols, `gamemd.exe` VAs, and reverse-importer stems). Test-only files are
excluded, and existing PR triage workflows are unaffected.

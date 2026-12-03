# VERA20k — Project contract

VERA20k is a cross-platform Rust reimplementation of the Command & Conquer:
Yuri's Revenge engine, using original retail rules and assets.

The goal is a reliable game that plays like the original by default, with easy
online play and optional extensions.

## Git

Check actual Git, worktree and process state before mutating, and verify current source
before trusting past conclusions. Never alter another task's files, refs or processes;
find the cause of a failure in a file you didn't touch.

Start `feature/<topic>` from fetched `origin/main` in a checkout of its own and commit
validated increments; never commit or push to `main`. Publishing needs user or goal
authority; PRs target `main`. Remove a worktree or branch only once its work is merged
or saved, with `git worktree remove` and `git branch -d`, never forced. Before merging
someone else's work, follow the
[attribution rule](.agents/skills/review-pr/SKILL.md#contributor-attribution) and
verify the resulting commit.

Run one read-only [critic review](.agents/skills/_shared/review.md) before merging
each PR. Fix confirmed issues in the change and verify the fixes.

After each fetch, fast-forward the main checkout (`merge --ff-only origin/main`) when it
is on `main` with no tracked changes and no Cargo run from it: sessions load this
contract from it. Its `ini/`, config and `LOCAL.md` are machine-local.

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
or saved, with `git worktree remove` and `git branch -d`, never forced.

After each fetch, fast-forward the main checkout (`merge --ff-only origin/main`) when it
is on `main` with no tracked changes and no Cargo run from it: sessions load this
contract from it. Its `ini/`, config and `LOCAL.md` are machine-local.

## Critic review

Run one independent, read-only critic after validation and before merging each PR.
For gameplay or online-play PRs you prepare, run it before opening the PR.

Give the critic the request, exact commit and diff, relevant evidence, and validation
results. The critic reports actionable findings with sources and impact, marks them
confirmed or plausible, and lists coverage gaps. In Ghidra, use read-only calls
such as `disassemble_function`.

The owner handles builds, fixes confirmed issues in the change, and verifies the fixes.

## Contributor attribution

Use each contributor's verified GitHub login as their default public credit, including
numeric logins. Honor explicit public names and trailer preferences from the
contributor or maintainer. Verify that each public commit email belongs to the
credited contributor.

Squash-merge contributor PRs and put integration fixes in ordinary commits. Use
`Co-authored-by` only for verified additional contributors to the work being integrated.

Check the author account, subject, body, and trailers before merging, including
GitHub's defaults. After merging, verify the contributor is the author, `web-flow`
is the committer, and the trailers match the intended credit. Report and
resolve mismatches before the next merge. Get explicit user authorization to
rewrite shared history.

---
name: goal-prompt
description: >
  Draft or revise a self-contained VERA20k /goal prompt or continuation for
  Codex or Claude Code. Produce paste-ready text without starting the work.
---

# Goal Prompt

Write one paste-ready prompt, normally a compact paragraph in a code block.
Use a few short paragraphs when needed. Do not start the work, create a goal,
schedule it or save a prompt file unless separately asked.

## Give direction and a finish line

Lead with the result the user wants. Write for someone opening a fresh chat in
the repository. Replace “as discussed” with the essential decisions, observed
problem or a precise reference they can open. Preserve the user's corrections,
invocation, exact values, paths and explicit model or budget choices. Leave
implementation open unless specified. Brainstormed ideas stay optional unless
the user adopted them.

End with **DONE WHEN**. Pair each requested outcome with evidence the executor
can show. Check project facts that affect what the evidence proves. Flag material
assumptions briefly outside the block and make the proposed interpretation clear
inside it. Never silently invent a target.

## Choose evidence that fits

- For comparisons, name the baseline, the change under test and the success
  measure. Keep workload and scoring comparable, account for failures and
  inconclusive runs, and check tuned gains on fresh cases. Separate benchmark
  conditions from shipped behavior.
- For player experience, ask for observable before-and-after examples. Leave
  subjective judgments to players. An AI that never attacks can cut retreats
  to zero. Check for fewer pointless reversals while it still exploits openings
  and withdraws from losing fights.
- For iterative work, ask the executor to learn from failures, change approach
  when progress stalls and keep improving the first working version until every
  requested outcome is verified. Respect stated limits. If genuinely blocked,
  identify what remains unverified and what would unlock it.

## Keep the user's scope

Use [recent prompts](references/recent-prompts.md) for matching style examples.
For exhaustive class/function parity use the prime example, and for mechanism
parity use the generic template. Preserve the full requested scope and required
dependencies. Keep bounded work bounded. Never restore clauses the user removed.

The [project contract](../../../AGENTS.md) already covers builds, reviews, Git
and ownership. Repeat only what the user wants emphasized. Carry through the
actual delivery authority. When authorized, “Commit, publish and merge validated
chains” is enough. Historical examples grant no such authority.

For parity, name active-retail `gamemd.exe`. Ask the executor to port missing
behavior, fix mismatches and complete dependencies. Require native comparisons
and production validation across the requested scope. Keep any requested Ghidra
annotation and save instructions brief.

For refactors or tooling, use the actual maintenance or workflow outcome. Avoid
adding parity, performance or unchanged state hash requirements on your own.

For continuations, include the objective, “Resume from …” with the supplied
checkpoint, and any later scope changes. Leave detailed history in the checkpoint.

## Check the draft before returning it

Read only the paste-ready block. Could a fresh agent tell what to deliver and
how to verify it? Could it pass by skipping work, weakening checks or optimizing
a proxy while the original problem remains? Close the specific loophole with
the smallest useful check. Omit this review and any irrelevant procedure from
the output.

---
name: goal-prompt
description: >
  Draft or revise a concise VERA20k /goal prompt or continuation for Codex or
  Claude Code. Produce paste-ready text without starting the work.
---

# Goal Prompt

Write one paste-ready prompt, normally a compact paragraph in a code block.
Use a few short paragraphs when needed. Do not start the work, create a goal,
schedule it or save a prompt file unless separately asked.

## Give direction and a finish line

Lead with the result the user wants. Preserve their corrections, scope, invocation,
exact values, paths and explicit model or budget choices. Keep only the constraints
that matter to this job. Leave implementation and decomposition to the executor.
Ideas from brainstorming stay optional unless the user adopted them.

End with **DONE WHEN**. For each requested outcome, name the evidence someone
could inspect to tell whether it happened. Check the relevant project facts when
they change what a test or benchmark can prove. If a necessary assumption changes
the assignment, flag it briefly outside the prompt. Never silently invent a target.

## Choose evidence that fits

- For comparisons, name the baseline, what changes and how to judge the result.
  Separate test conditions from changes to the shipped game. When tuning, check
  that gains hold on cases set aside from tuning.
- For player experience, describe what players should see. Use before-and-after
  examples to show the change and leave subjective judgments to players. For
  example, an AI that never attacks can cut retreats to zero. Ask for fewer
  pointless reversals while it still takes openings and retreats from losing fights.
- For iterative work, let failures guide the next attempt. When a real dependency
  might prevent verification, say what to report as unverified if blocked.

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

For continuations, point to the supplied checkpoint with “Resume from …” and
retain consequential scope changes. Leave detailed history in the checkpoint.

Before returning, ask whether the executor could satisfy **DONE WHEN** while the
user's original problem remains. If so, fix the missing check. Cut any procedure
that would rule out a good solution without protecting a requested outcome.

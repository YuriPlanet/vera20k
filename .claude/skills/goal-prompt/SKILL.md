---
name: goal-prompt
description: >
  Draft or revise a short, self-contained VERA20k /goal prompt or continuation
  for Codex or Claude Code. Produce paste-ready text without starting the work.
---

# Goal Prompt

Write one paste-ready prompt in a code block: a direction and a finish line in
one paragraph of 50 to 80 words, the length of the user's own prompts. Go past
80 only for requested scope, delivery authority or a limit the user set, and
never past 120. Only a scope list the user gave may take it to 160, in up to
three short paragraphs. Do not start the work, create a goal, schedule it or
save a prompt file unless separately asked.

## Leave out what the executor can find

The executor is a capable model with the repository open. Give it the result
wanted, any authority or limit the standing rules do not already give, and the
finish line. Leave out:

- what the conversation found: measurements, causes and how the request arose.
  Keep one figure only when the finish line is measured against it.
- rules the project contract or the user's standing instructions already state.
- lists of files, tools and starting points, beyond the main parts in a clause
  or one path to open.
- second safeguards, and instructions for cases that may never arise.

Never cut requested scope, delivery authority or the finish line. If they do not
fit, say so outside the block. If you cut something the user may want, name it
there in one line.

## Give direction and a finish line

Lead with the result the user wants. Write for someone opening a fresh chat in
the repository. Replace “as discussed” with one clause: the decision, the
observed problem or a path they can open. Preserve the user's corrections,
invocation, exact values, paths and explicit model or budget choices. Leave
implementation open unless specified. Brainstormed ideas stay optional unless
the user adopted them.

End with **DONE WHEN** in one sentence. The guard line that closes the examples
may follow it. Pair the requested outcomes with evidence the executor can show,
folding related outcomes into one whole-scope check. Check project facts that
affect what the evidence proves. Flag material assumptions outside the block in
at most three short lines and make the proposed interpretation clear inside it.
Never silently invent a target.

## Choose evidence that fits

These choose the one check DONE WHEN names. The executor works out the rest.

- For comparisons, name the baseline and the success measure, on comparable
  workloads and fresh cases, counting failed and inconclusive runs, so a tuned
  or benchmark-only gain cannot pass.
- For player experience, ask for observable before-and-after examples and leave
  subjective judgments to players. Pick a measure that doing nothing cannot
  satisfy: an AI that never attacks cuts retreats to zero.
- For iterative work, the finish line is every requested outcome verified, not
  the first working version.

## Keep the user's scope

Use [recent prompts](references/recent-prompts.md) for matching style and length.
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
a proxy while the original problem remains? Close the most likely loophole with
the smallest useful check, in a clause. Then count the words. Over 80, cut
findings first, then restated rules, then extra safeguards, and stop at
requested scope, delivery authority and the finish line. Omit this review and
any irrelevant procedure from the output.

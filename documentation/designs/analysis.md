# What a changed call site tells us

A change to a surrounding statement can affect a call even when its name
and arguments stay the same. A test run may never exercise the affected
path. The analyzer compares syntax to identify a concrete question for
review. It does not establish a change in runtime behavior.

## Pairing

Git mode uses modified files and renames detected by Git among tracked
regular `.py` and `.pyw` files. Added and deleted files have no counterpart.
Both paths and contents must be UTF-8.
`git --worktree` compares the base commit (HEAD by default) with tracked
files on disk. It includes staged and unstaged edits. A commit supplied
with `--head` and the worktree cannot both be the later snapshot.
Untracked files have no base version and are skipped. The CLI reads committed blobs directly and
buffers reports until every comparison succeeds. File mode compares the
two supplied files regardless of extension.

Within each file pair, the analyzer groups calls by dotted name and qualified
scope. A single occurrence on each side pairs even when the arguments change.
For repeated names, the complete call expression must be unique on both sides
and match structurally. Whitespace and quote style can change. For example,
two calls to send with different arguments can trade places without confusing
the matcher. Identical duplicates remain unpaired.

The same spelling can refer to different objects. Scope changes, renames and
changed arguments on repeated calls can hide changes. Nested functions start
with a fresh context. `--stats` counts paired calls once and reports unpaired
calls separately on each side, including additions, deletions and ambiguous
names within compared files. It excludes syntax the collector skips.

## Evidence

| Rule | What the comparison sees | How to check |
| --- | --- | --- |
| SB101 | Handler types and order around a try body, including bare except and except* | Make the call raise a matching error and observe the fallback or propagation. |
| SB102 | Branch depth and polarity for if, elif, else, conditional expressions, short-circuit operands and simple early exits | Exercise both paths and check whether the operation occurs. |
| SB103 | Loop depth and kind, including async for and while tests | Check the number and order of calls with zero and two iterations. |
| SB104 | Context manager depth and sync or async form | Observe resource state at the call and after failure. |

A try block's handlers exclude its own except, else and finally suites.
An iterator expression runs outside its for body. Context managers enter
left to right. A simple if without alternatives ending in return, raise,
continue or break constrains subsequent statements in its suite. For
example, after `if not ready: return`, a call has the same guard as a call
inside `if ready:`.

Each rule compares its own outer-to-inner sequence. The report shows the
call line and a preview of each relevant expression, capped at 90 characters.
An empty sequence means no **modeled** context of that kind.

## Limits

Handler types and changes of comparison operator on structurally identical
operands in a branch or loop are compared. Other expression-only changes
are silent. Renaming
a loop variable or changing a mock argument would otherwise flag every
enclosed call. Substituting a different same-polarity condition, changing a
handler body or reordering different kinds of boundaries can be missed.
Renaming an exception can still produce a finding.

The analysis skips decorators, defaults, annotations, lambdas, comprehensions,
generator expressions and computed callees. It does not model all paths,
including match arms, or follow calls into helpers. A validation extracted
into a helper can appear to remove a guard. Look for that validation before
rewriting the caller. A clean run cannot prove equivalence.

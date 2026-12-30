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
scope. Single occurrences pair even when arguments change, unless the exact
old call appears in a new scope or the reverse. For example, if a manifest
read moves into a helper, a new examples read in the original function
does not take its place.
For repeated names, the complete call expression must be unique on both sides
and match structurally. Whitespace and quote style can change. For example,
two calls to send with different arguments can trade places without confusing
the matcher. Identical duplicates remain unpaired except for a recognizable retry.
When the same call assigns the same name immediately before a while loop
and at the end of its body, and the next if repeats the leading loop test,
the two retry sites can pair across versions.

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
| SB105 | An unchanged call moves into or out of a finally suite. | Verify that running it after a failure is safe and that necessary cleanup still runs. |
| SB106 | Expanded only. A local list filter disappears before the same call with unpacked arguments. | Test a previously excluded item and verify the callee accepts it. |

A try block's handlers exclude its own except, else and finally suites.
An iterator expression runs outside its for body. Context managers enter
left to right. A simple if without alternatives ending in return, raise,
continue or break constrains subsequent statements in its suite. For
example, after `if not ready: return`, a call has the same guard as a call
inside `if ready:`.

A final call to a local helper annotated with `typing.NoReturn` also
ends the path. The scan recognizes module-level typing imports and aliases,
same-file functions and methods, and awaited async helpers. It trusts the
annotation and does not resolve dynamic dispatch or shadowed names.
When a catch widens to `Exception` and both sides end in a bare raise or
a non-returning helper, expanded mode flags uncertainty about the helper’s
exception type. A bare re-raise on both sides needs no such review.

Each rule compares its own outer-to-inner sequence. The report shows the
call line and a preview of each relevant expression, capped at 90 characters.
An empty sequence means no **modeled** context of that kind.

Calls share a finding when the same rule in the same file and scope identifies
the same changed boundary sites on both sides. The report trims matching outer
and inner conditions from the boundary locations it shows. Both outcomes of
one branch share a site, while repeated tests on different source lines have
distinct sites. For example, a change to a condition around several calls
produces one finding with the condition's line and the calls it affects.
Independent changes and changes to different rules have separate findings.

File and inline ignores apply to individual calls before grouping. The JSON
`change.before` and `change.after` arrays contain boundary lines and previews
in their respective files. The top-level call and any `related_calls` retain
their full modeled contexts. `--per-call` repeats the boundary locations
for each individual call in text and JSON. `--stats` counts report entries as findings and counts all
individual diagnostics as call findings.

## Review modes

Strict and expanded report SB105 when an identical call changes between
being inside any `finally` suite and outside all of them. The boundary
points to the `finally` keyword. Moving a call into the suite can run it
even after a failure. For example, `close()` is usually safe, while
`commit()` can persist partial work. The analyzer makes no assumptions
based on those names. Other guards and earlier exits can still skip the call.
Moving between two finally suites is outside this rule.

Strict and expanded scans skip new recovery handlers, including logging,
retries and fallback returns. They flag an existing fallback that gains
another call, as in the README. A paired call in the same scope must remain
under the same handler type and body, with a direct return, assignment,
break or continue. This can miss bugs in new recovery code, such as using
an unassigned variable after a failed operation.

For a simple return, SB101 shows the fallback expression. For a direct
translation, it names the exception types when available. An error leaving
one handler may still meet another handler higher up the call stack.

Strict and expanded skip an extracted exception translation when an
unchanged call enters a local synchronous `@contextlib.contextmanager`
whose single bare `yield` has the same ordered handlers. For example,
`with self._raise_if_exists():` may take over the old conversion of
`ClientError` to `FileExistsError`. The helper takes no arguments beyond
the receiver. Its handlers contain raises and optional branching. A return
inside the helper would suppress the error instead of returning from the
caller, so it does not qualify. The comparison checks syntax and obvious
local dependencies. It cannot prove dynamic dispatch or global bindings.
The broad scan still shows the structural change.

A replacement of a single named catch by a known subclass is a strict
finding. For example, changing `ImportError` to `ModuleNotFoundError`
lets other import failures escape this handler. Resolution uses built-in
ancestry and module-level classes and aliases. The original name is
resolved in the base file and the new name in the head file. Expanded
includes uncertain or unrelated named replacements. Dynamic bindings
and external class definitions can limit this inference.

Strict also selects removed handlers containing a conditional or return,
replacements involving `Exception`, and switches from single types to tuples
that drop the original type. Keeping the original type in a larger tuple
counts as added coverage even if another entry is unpacked. This heuristic
can miss changes to the handler body. Use `--all-changes` to inspect those
coverage extensions.

When a bare `except` becomes `except Exception` with the same body,
ordinary exceptions retain the same fallback. Interrupts, process exits
and asyncio cancellation can bypass it. Strict reports direct awaits,
calls to a parameter or its `run` method, and calls named `input`, `eval`,
`exec`, `exit` or `run_cell`. These names are heuristics for interactive
input and code execution. Expanded includes the other calls. A changed
handler body still warrants strict review.

Expanded keeps several uncertain recovery changes out of the default report.

- An unchanged call now uses a shared handler with ordered `isinstance`
  checks for previously separate catches. The scan compares each branch,
  including conditions, return values or exception construction, and the
  final fallback. It allows a leading `close()`, explicit cause metadata
  and some changes to unpacking. Verify that cleanup cannot mask the
  failure and that external types really inherit from the shared type.
- A type conversion or copy moves immediately before an otherwise
  unchanged try. The local helper still has the same body and uses the
  annotated result type. An override can still raise.
- Several handlers merge and imported exception types change, but the
  handlers still call the same fallback. Check whether the callee translates
  all old errors into the new types.
- A missing value now triggers the same return through an explicit check
  after a formerly unpacked call. A negated early exit can also replace a
  test that used to be inside the try. Failures during those calls can still
  escape even when ordinary missing values get the old result.

For a removed handler containing just an `if` with one raise and no else,
the warning names the condition and explains when execution continued.
A check moved before a call may still leave failures during the call exposed.
A removed single-raise wrapper around an unchanged call can expose the
original exception. The report names both types. A newly added explicit
raise outside the simple translation pattern can also qualify.

An added single-raise wrapper around an unchanged call, or a new
`if node is None` or `if not node` raise before an unchanged `node.method()`,
requires evidence of a handler that distinguishes the types. Validation
assumes an absent receiver would raise `AttributeError`. A false value
can still be a valid receiver. Chaining with `from` is optional.
File mode checks the same file, including direct calls and same-class
`self` or `cls` calls. Git also searches tracked Python files for direct
imports of top-level functions, including aliases in unchanged files.
This matches exception names and explicit tuples. It can miss indirect
dispatch, inheritance and external callers, or confuse identical names.

Guard selection detects a returned method call that becomes an earlier
assignment before a fallback and an extra requirement on a callback
with a single changed positive guard comparing that callback. These are
syntactic clues. A caller may already enforce a condition or an earlier check may prevent the distinguishing input.

`--expanded` includes interior terms added to or removed from an `and`
chain and callback changes spanning multiple guards. It also adds removed
explicit raises, keyword-only parameters newly
guarding assignments and single guard extensions around `append`, `pop`
and `yield from`. A new `and is_alive(item)` or `and is_valid(item)`
on `append(item)` is treated as defensive filtering by name. Expanded also
reports a new return of a retry result inside the loop that skips the next
attempt and the check after the loop.

Expanded also reports an unchanged call when a two-part `and` guard loses
one requirement. An equivalent enclosing branch or earlier exit that
still enforces the requirement can silence the finding.

Experimental SB106 runs only in `--expanded`. For example, removing
`fields = [field for field in fields if field not in deferred]` before
`query.select_related(*fields)` can send deferred fields to the callee.
The source expression and call must match across revisions. The scan
recognizes adjacent assignments, an optional conditional filter and a
simple name or assignment expression guarding the call. It reports the
old filter line and both call lines. It skips intervening statements,
aliases and comprehensions that transform the items.

`--all-changes` runs the broad SB101–SB105 comparison. This is
the mode for loops and context managers, or for investigating omitted
guards. Its original expression matching can miss same-depth guard edits
that strict and expanded detect. A mode sets the candidate pool before rule
ignores and grouping. The modes are mutually exclusive.

### Experimental focus mode

`--focus` uses a separate SB102 selection for interactive review. Other rules
run normally. The focused comparison checks for a guard becoming the first
operand of a longer `and` or `or` expression or the reverse at equal depth.
For example, when `if visible` becomes `if visible or shared`, exercise the
call with `visible` false and `shared` true. It also keeps comparison boundary
changes and polarity reversals on matching expressions at equal depth.

For depth changes, the shortlist skips direct `print(..., file=sys.stderr)`
diagnostics. It includes a name or attribute guarding a previously unguarded call
or vice versa. It also includes structurally unchanged calls used directly
as statements, returns, raises or yields (including awaited calls) when
one side has no guards or guard depth differs by one. Assignments, nested
calls, changing arguments and multiple new guards can hide real side effects.
All modes use syntax alone. The focused view is advisory and cannot be
combined with `--fail-on-change`. Counts refer to the selected mode.

## Limits

Handler types and changes of comparison operator on structurally identical
operands in a branch or loop are compared. Other expression-only changes
are silent in the original broad comparison. Renaming
a loop variable or changing a mock argument would otherwise flag every
enclosed call. Substituting a different same-polarity condition, changing a
handler body or reordering different kinds of boundaries can be missed.
Renaming an exception can still produce a finding.

The analysis skips decorators, defaults, annotations, lambdas, comprehensions,
generator expressions and computed callees. It does not model all paths,
including match arms, or follow calls into helpers. A validation extracted
into a helper can appear to remove a guard. Look for that validation before
rewriting the caller. A clean run cannot prove equivalence.

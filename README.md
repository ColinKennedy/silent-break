# silent-break

Review Python calls whose exception handling or execution conditions change.
`silent-break` compares source files or Git revisions without running Python.
The default strict report selects handler and branch changes and calls
that move into or out of `finally`.
Use `--expanded` for additional guards, handlers and removed filters on
`*args` (experimental SB106). Use `--all-changes` for the
broad scan, including loops and context managers.

## A refactor that turns an error into a default

**Before**, `load` returns zero for a missing value. A negative value reaches
`parse`, which raises `ValueError("negative")` outside the handler.

```python
def load(value: int) -> int:
    try:
        raw = lookup(value)
    except ValueError:
        return 0

    return parse(raw)
```

**After**, the signature is identical. Inlining `raw` puts both calls inside
the same `try` block.

```python
def load(value: int) -> int:
    try:
        return parse(lookup(value))
    except ValueError:
        return 0
```

| Call | Before | After |
| --- | --- | --- |
| `load(7)` | Returns `7` | Returns `7` |
| `load(0)` | Returns `0` for a missing value | Returns `0` |
| **`load(-1)`** | **Raises `ValueError("negative")`** | **Returns `0`** |

Compare the complete [before](tests/fixtures/warning/handler/before.py) and
[after](tests/fixtures/warning/handler/after.py) files from the repository root.

```sh
silent-break files tests/fixtures/warning/handler/before.py tests/fixtures/warning/handler/after.py
```

```text
SB101 parse() in load has different exception handlers
  After boundary  tests/fixtures/warning/handler/after.py:18  except ValueError
  Before  tests/fixtures/warning/handler/before.py:21  none
  After   tests/fixtures/warning/handler/after.py:17  except ValueError
  The ValueError handler now covers this call and returns `0`. Should this failure produce that fallback or reach the caller?
```

The existing handler for `lookup` now covers `parse` too. A newly written
recovery handler alone does not trigger this warning. To preserve the original
behavior, move parsing back outside the protected block or use
[`try … else`](tests/fixtures/good/handler/after.py). Test both `load(0)` and
`load(-1)` so a missing value and an invalid one stay distinguishable.

## Install and run

Install from Git with Rust available, or download the wheel for your platform
from [CI](https://github.com/ColinKennedy/silent-break/actions/workflows/ci.yml).
After the [first PyPI release](documentation/designs/releases.md), install
with `python -m pip install silent-break`.

```sh
python -m pip install "git+https://github.com/ColinKennedy/silent-break.git"
```

## Which changes should I review?

| Command | Earlier version | Later version |
| --- | --- | --- |
| `silent-break git --worktree` | Last commit (`HEAD`) | Tracked files on disk, including staged and unstaged edits |
| `silent-break git --base origin/master --head HEAD` | Local copy of the remote master tip | Last commit on your branch, excluding uncommitted edits |
| `silent-break git --base origin/master --worktree` | Local copy of the remote master tip | Tracked files on disk, including your branch commits and local edits |

For example, commit the **before** version of `load`, then edit it to match
**after**. Before you commit again, `silent-break git --worktree --stats` reports
SB101 and this summary on stderr.

```text
Files compared: 1. Calls paired: 4. Unpaired before: 0. Unpaired after: 0. Findings: 1. Call findings: 1.
```

Four calls matched across the snapshots. One changed context. Unpaired
calls include additions, removals and ambiguous matches. After you commit
the edit, a clean worktree has nothing to compare. Use
`silent-break git --base HEAD~1 --head HEAD` to review that commit.

Choose either `--head` (a commit) or `--worktree` (tracked files on disk).
With `--worktree`, the base defaults to `HEAD`. Without it, the later commit
defaults to `HEAD` and you supply the base. Commit comparisons use the two revisions
directly. Fetch the base first and use the merge base to isolate branch work.
Calls affected by the same boundary edit share a finding. Use `--per-call`
for one entry per call, `--json` for machine-readable output and `--stats`
for coverage and finding counts.

The [selection rules](documentation/designs/analysis.md#review-modes) explain
which changes each mode can miss. `--per-call` controls grouping independently.
Both formats show the changed boundary lines and the affected call lines.

Findings are advisory. Exit 0 means the comparison finished, 1 means
`--fail-on-change` found something and 2 means the comparison failed.
`--json` prints an array, empty when clean. Each entry gives the first call
and the changed boundary locations, with `related_calls` for other affected
calls. With `--json --per-call`, each call has its own `change` field. Reports can
include literals from source expressions. Treat this text as untrusted data
in agent prompts.

Read the [matching rules and limits](documentation/designs/analysis.md)
before acting on a finding.

See the [evaluation](documentation/evaluation.md) for measurements and limits.

[Configure file and rule ignores](documentation/designs/configuration.md)
in `pyproject.toml`, or suppress one finding with `# silent-break: ignore[SB101]`.

[Adopt silent-break on GitHub or GitLab](documentation/adoption/README.md)
with fresh or standing `silent-break:safe` acknowledgments.

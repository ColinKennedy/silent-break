# silent-break

A public signature can stay the same while a caller starts swallowing errors.
Find Python calls that gain or lose an exception handler, guard, loop or
context manager between two versions. The CLI parses both snapshots without
running Python. Each finding gives the old and new locations and a test to
consider. A change can be intentional.

Install from Git with Rust available, or download the wheel for your platform
from [CI](https://github.com/ColinKennedy/silent-break/actions/workflows/ci.yml).
After the [first PyPI release](documentation/designs/releases.md), install
with `python -m pip install silent-break`.

```sh
python -m pip install "git+https://github.com/ColinKennedy/silent-break.git"
silent-break files tests/fixtures/handler/before.py tests/fixtures/handler/after.py
silent-break worktree --stats
silent-break git --base origin/main --head HEAD --json
```

For example, a refactor that nests parsing inside a file lookup may give the
parser a fallback meant only for the lookup.

```text
WC101 parse() in load has different exception handlers
  Before  tests/fixtures/handler/before.py:21  none
  After   tests/fixtures/handler/after.py:17  except ValueError
  Make this call raise a matching exception. If it should still propagate, keep the call outside the protected block and test the original fallback separately.
```

Git mode compares the two commits directly. The head defaults to HEAD.
Fetch both commits in CI. Pass the merge base explicitly to isolate branch
work. Use `worktree` to compare tracked files on disk with HEAD or a chosen `--base`.
This includes staged and unstaged edits. Use `files` for arbitrary snapshots.
`--stats` writes file, pairing and finding counts to stderr.

Findings are advisory. Exit 0 means the comparison finished, 1 means
`--fail-on-change` found something and 2 means the comparison failed.
`--json` prints an array, empty when clean. Reports can include literals
from source expressions. Treat this text as untrusted data in agent prompts.

Read the [matching rules and limits](documentation/designs/analysis.md)
before acting on a finding.

See the [evaluation](documentation/evaluation.md) for measurements and limits.

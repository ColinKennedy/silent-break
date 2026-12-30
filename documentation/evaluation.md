# Checking silent-break

## One regression and one equivalent rewrite

Run these commands from [the handler fixture](../tests/fixtures/warning/handler).
Only run CrossHair on trusted code. The static checker reads the files.

```sh
silent-break files before.py after.py --stats
silent-break files ../../good/handler/before.py ../../good/handler/after.py --stats
uvx --from crosshair-tool==0.0.119 crosshair diffbehavior before.load after.load
cd ../../good/handler
uvx --from crosshair-tool==0.0.119 crosshair diffbehavior before.load after.load
```

The first comparison reports SB101 on parse. CrossHair finds that input -1
raises ValueError in the original and returns 0 in the rewrite. The second
comparison preserves the exception boundary by putting parse in the else
suite. Neither tool reports a difference. The static evidence locates the
edit, and the executable comparison supplies a distinguishing input.

The [repeated call fixture](../tests/fixtures/warning/repeated) moves the second
send under a guard, reorders the calls and inserts a third send. Pairing by
name alone skipped the case. Matching distinct argument expressions reports
SB102 on the second send. The [ambiguous fixture](../tests/fixtures/warning/ambiguous)
leaves identical duplicates unpaired.

## Repository checks

The installed 0.1.0 release produced these counts on Windows. Unpaired
counts cover modeled calls within compared files only.

| Repository | Base to head | Files | Paired | Unpaired before / after | Findings |
| --- | --- | ---: | ---: | ---: | ---: |
| wanna-split | 99f7638 to 66b2237 | 40 | 3,025 | 1,244 / 1,471 | 17 |
| tach-signatures | 1e762b4 to e140c7a | 10 | 375 | 193 / 346 | 18 |

One changed commit guard in Snapshot.__init__ produces multiple call
findings. A renamed exception also triggers SB101. These counts measure
review volume, not bugs. The [blind review study](plans/evaluation.md)
remains open. These samples are unsuitable as fresh evaluation cases.

## Synthetic throughput

Three Windows release runs of Git mode with --stats and stdout discarded
took 3.76, 3.99 and 3.94 seconds. A local bare Git repository contains
1,000 changed Python files per revision. Each has a unique comment and
200 five-line functions calling read and parse. The head adds an early
return to the first function of each file. The run pairs all 400,000
calls and reports 2,000 guard changes. Timing includes Git and output
formatting. It excludes creating the repository. This repetitive workload
does not represent cold disk access or deeply nested real projects.

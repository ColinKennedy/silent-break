# Evaluate whether call-context reports improve reviews

Give the same before and after source to independent editors with and without
the CLI report. Ask each to review a refactor for behavior changes. Include
a preserved fallback, an accidentally widened handler, a validation moved
into a helper and a deliberate product change with a test.

Use fresh repositories for scoring. Check the failure path and call order
on both revisions. Count unnecessary edits, missed regressions and useful
regression tests. Review anonymous results in both orders. Keep examples
used for tuning out of the score, including wanna-split 99f7638 to 66b2237.
A warning that causes an agent to undo intentional behavior is a loss.

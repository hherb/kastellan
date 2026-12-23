"""The calls to `kastellan-cli memory l1`, against a fake with an L1 store behind it."""
from __future__ import annotations

from subprocess import CompletedProcess

from kbench import l1
from kbench.asking import RunError

from .runs import HEAD, Case

class L1Test(Case):
    def test_every_row_is_removed_also_with_a_body_of_several_lines(self):
        self.l1 = [(4, "one\n12 apples\n\n77"), (19, "two")]
        l1.empty(self.ctx)
        self.assertEqual(self.l1, [])
        self.assertEqual([c[3] for c in self.cli_calls if c[2] == "remove"], ["4", "19"])

    def test_an_unknown_format_or_a_failure_stops_the_run(self):
        for done, pattern in ((CompletedProcess([], 0, "none\n", ""), "heading"),
                              (CompletedProcess([], 0, HEAD + "x\n", ""), "are left"),
                              (CompletedProcess([], 1, "", "no database"), "no database")):
            ctx = self.context(lambda argv, **kw: done)
            with self.assertRaisesRegex(RunError, pattern):
                l1.empty(ctx)

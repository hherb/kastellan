"""The calls to `kastellan-cli memory l1`, against a fake with an L1 store behind it."""
from __future__ import annotations

from subprocess import CompletedProcess

from kbench import l1
from kbench.asking import RunError

from .runs import BASE, HEAD, MEMORY, SEEDED, Case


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


class RestoreTest(Case):
    """`l1.restore`: after it L1 holds the world's lines and nothing else."""

    def bodies(self):
        return [body for _, body in self.l1]

    def test_it_leaves_exactly_the_lines_in_order_whatever_was_there(self):
        for before in ([], [(3, "an insight the agent raised")], [(5, SEEDED[0])],  # the very words of a line
                       [(7, SEEDED[1])],  # half of a restore that was cut short
                       [(3, "one\nof two lines"), (5, SEEDED[1]), (6, SEEDED[0]), (9, "more")]):
            self.l1 = list(before)
            self.assertEqual(l1.restore(self.ctx, MEMORY, BASE), 2, before)
            self.assertEqual(self.bodies(), SEEDED, before)
            # Every row is a new one: none of an earlier question is kept, whatever it says.
            self.assertFalse({n for n, _ in self.l1} & {n for n, _ in before}, before)

    def test_the_address_of_the_web_server_replaces_its_token(self):
        l1.restore(self.ctx, MEMORY, "http://[::1]:20000")
        self.assertEqual(self.bodies()[1], "Alderwick Plumbing keeps its price list at "
                                           "http://[::1]:20000/alderwick/pricelist.html.")
        self.assertNotIn("{{", "".join(self.bodies()))

    def test_it_empties_then_adds_each_line_then_looks_at_the_prompts_slice(self):
        self.l1 = [(4, "old")]
        l1.restore(self.ctx, MEMORY, BASE)
        calls = [call[2:] for call in self.cli_calls]
        self.assertEqual(calls, [["list", "--all"], ["remove", "4"], ["list", "--all"],
                                 ["add", SEEDED[0]], ["add", SEEDED[1]], ["list"]])

    def test_no_lines_leave_an_empty_memory(self):
        self.l1 = [(4, "old")]
        self.assertEqual(l1.restore(self.ctx, [], BASE), 0)
        self.assertEqual(self.l1, [])

    def refused(self, lines, pattern):
        with self.assertRaisesRegex(RunError, pattern) as refused:
            l1.restore(self.ctx, lines, BASE)
        # A line can hold a value of a key: an error names it by its number and never repeats it.
        for line in SEEDED:
            self.assertNotIn(line, str(refused.exception))
        self.assertNotIn("QRS-123-45", str(refused.exception))

    def test_a_line_the_daemon_takes_for_one_it_has_is_an_error_that_names_its_number(self):
        self.refused(MEMORY + MEMORY[:1], "^memory line 3 was not added: `memory l1 add` said skipped_duplicate$")

    def test_a_line_the_daemon_refuses_is_an_error_that_names_its_number_and_not_its_text(self):
        self.l1_refused = (SEEDED[1],)
        self.refused(MEMORY, "^memory line 2 was not added: `memory l1 add` ended with status 1$")

    def test_an_add_that_cannot_be_run_or_says_something_else_is_an_error_too(self):
        real = self.call

        def no_program(argv, **kwargs):
            if "add" in argv:
                raise OSError("no such file: " + argv[-1])
            return real(argv, **kwargs)

        def chatty(argv, **kwargs):
            if "add" in argv:
                return CompletedProcess(argv, 0, "stored " + argv[-1] + "\n", "")
            return real(argv, **kwargs)

        for call, pattern in ((no_program, "^memory line 1 was not added: OSError$"),
                              (chatty, "^memory line 1 was not added: `memory l1 add` said something else "
                                       "than `inserted id=`$")):
            self.ctx = self.context(call)
            self.refused(MEMORY, pattern)

    def test_a_slice_that_does_not_hold_every_line_is_an_error(self):
        """The daemon puts only so much of L1 into a prompt; a line past that would be asked about unseen."""
        self.l1_slice = 1
        self.refused(MEMORY, "^the prompt's slice of L1 holds 1 rows after 2 memory lines were added$")

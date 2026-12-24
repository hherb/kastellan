"""Whether a pre-check failed only because the model's server gave no answer in time."""
from __future__ import annotations

import socket
import unittest

from kbench import precheck


class BusyTest(unittest.TestCase):
    def test_the_sentence_for_no_answer_is_the_one_a_time_out_gives(self):
        def post(url, body):
            raise socket.timeout()

        problems, _, only_shape = precheck._ask("http://h/v1/chat/completions", "planner", {}, post)
        self.assertEqual(problems, [precheck.NO_ANSWER])
        self.assertFalse(only_shape)
        self.assertEqual(precheck.NO_ANSWER, "no answer within 180 seconds")

    def test_busy_is_a_failure_that_is_nothing_but_requests_without_an_answer(self):
        no_answer, shape = [precheck.NO_ANSWER], ["the reply is no JSON object"]
        for results, busy in (
                ([("a", no_answer)], True),
                ([("a", []), ("b", no_answer), ("c", no_answer)], True),
                ([("a", []), ("b", [])], False),  # nothing failed
                ([], False),  # no fixture: a failure of another kind
                ([("a", no_answer), ("b", shape)], False),  # mixed: the model answered, and wrongly
                ([("a", shape)], False),
                ([("a", no_answer + shape)], False),
                ([("a", ["the connection failed: refused"])], False)):  # no server: waiting does not help
            self.assertIs(precheck.busy(results), busy, results)


if __name__ == "__main__":
    unittest.main()

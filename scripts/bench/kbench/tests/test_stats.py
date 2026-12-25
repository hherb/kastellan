"""Means, bootstrap intervals and the difference of two samples."""
from __future__ import annotations

import unittest

from kbench import stats


class MeanTest(unittest.TestCase):
    def test_the_mean_of_points(self):
        self.assertEqual(stats.mean([1, 1, 0, -0.5]), 0.375)
        self.assertIsNone(stats.mean([]))

    def test_the_spread_is_the_mean_of_the_groups_means_so_that_each_group_counts_the_same(self):
        self.assertEqual(stats.spread([[1, 0], [0.5]]), 0.5)
        self.assertEqual(stats.spread([[1, 1, 1, 1, 1, 1], [0]]), 0.5)
        self.assertEqual(stats.spread([[1, 1, 0, -0.5]]), 0.375)

    def test_a_group_without_a_point_or_no_group_has_no_spread(self):
        for groups in ([], [[]], [[1], []]):
            self.assertIsNone(stats.spread(groups), groups)


class IntervalTest(unittest.TestCase):
    POINTS = [1, 1, 0.5, 0, 0, -0.5, 1, 0, 1, 0.5]

    def test_the_same_points_under_the_same_name_give_the_same_interval(self):
        self.assertEqual(stats.interval([self.POINTS], "a"), stats.interval([list(self.POINTS)], "a"))

    def test_another_name_draws_other_resamples(self):
        found = {stats.interval([self.POINTS], name, 200) for name in "abcdefgh"}
        self.assertGreater(len(found), 1)

    def test_it_lies_within_the_smallest_and_the_largest_point_and_around_the_mean(self):
        low, high = stats.interval([self.POINTS], "a")
        self.assertLessEqual(-0.5, low)
        self.assertLess(low, stats.mean(self.POINTS))
        self.assertLess(stats.mean(self.POINTS), high)
        self.assertLessEqual(high, 1)

    def test_one_point_or_points_that_are_all_alike_give_an_interval_of_no_width(self):
        self.assertEqual(stats.interval([[0.5]], "a"), (0.5, 0.5))
        self.assertEqual(stats.interval([[1, 1, 1]], "a"), (1, 1))
        self.assertEqual(stats.interval([[1, 1], [-0.5]], "a"), (0.25, 0.25))

    def test_without_a_point_there_is_no_interval(self):
        for groups in ([], [[]], [[1, 0], []]):
            self.assertIsNone(stats.interval(groups, "a"), groups)

    def test_many_points_give_a_narrow_interval_that_holds_the_mean(self):
        low, high = stats.interval([[1] * 100 + [0] * 100], "many", 1000)
        self.assertLess(low, 0.5)
        self.assertLess(0.5, high)
        self.assertLess(high - low, 0.2)
        self.assertGreater(high - low, 0.08)  # about four standard errors of 0.035

    def test_each_group_is_resampled_within_itself(self):
        """A group of one point never changes, so only the other group's draws move the mean of the two."""
        low, high = stats.interval([[1, 0, 1, 0, 1, 0], [1]], "a")
        self.assertGreaterEqual(low, 0.5)
        self.assertLessEqual(high, 1)

    def test_the_bounds_leave_a_fortieth_of_the_resamples_outside_on_each_side(self):
        """Of 4 000 sorted values the 100 smallest and the 100 largest lie outside: one index more or
        less on either side is another interval, and no other test would see it."""
        self.assertEqual(stats._bounds(list(range(4000))), (100, 3899))
        self.assertEqual(stats._bounds(list(reversed(range(40)))), (1, 38))

    def test_the_numbers_of_one_interval_are_pinned(self):
        """A change to the stream, to the percentile or to the rounding shows here: reports made before
        it would no longer be made again with the same numbers."""
        self.assertEqual(stats.interval([self.POINTS], "pin"), PINNED)
        self.assertEqual((stats.RESAMPLES, stats.LEVEL), (4000, 0.95))


class DifferenceTest(unittest.TestCase):
    def test_a_sample_held_against_itself_differs_by_nothing(self):
        ours = [[1, 0, 0.5, -0.5], [1, 1]]
        self.assertEqual(stats.difference(ours, ours, True, "a"), (0, 0, 0))

    def test_paired_it_is_the_interval_of_the_differences_question_by_question(self):
        ours, theirs = [[1, 1, 1, 1, 0]], [[0, 0, 0, 0, 0]]
        found = stats.difference(ours, theirs, True, "a")
        self.assertEqual(found[0], 0.8)
        self.assertEqual(found[1:], stats.interval([[1, 1, 1, 1, 0]], "a"))

    def test_the_sign_is_ours_minus_theirs(self):
        ours, theirs = [[1] * 12], [[0] * 12]
        for paired in (True, False):
            self.assertEqual(stats.difference(ours, theirs, paired, "a"), (1, 1, 1))
            self.assertEqual(stats.difference(theirs, ours, paired, "a"), (-1, -1, -1))

    def test_not_paired_both_samples_are_drawn_and_the_interval_is_wider(self):
        ours, theirs = [[1, 0] * 10], [[1, 0] * 10]
        difference, low, high = stats.difference(ours, theirs, False, "a", 1000)
        self.assertEqual(difference, 0)
        self.assertLess(low, -0.1)
        self.assertGreater(high, 0.1)
        self.assertEqual(stats.difference(ours, theirs, True, "a", 1000), (0, 0, 0))

    def test_not_paired_the_two_may_have_different_numbers_of_points(self):
        difference, low, high = stats.difference([[1, 1, 1]], [[0, 0, 0, 0, 0, 0, 1]], False, "a", 500)
        self.assertEqual(difference, round(1 - 1 / 7, 3))
        self.assertLessEqual(low, difference)
        self.assertLessEqual(difference, high)

    def test_not_paired_another_name_draws_other_resamples(self):
        """The draws are named, so that two comparisons are not the same sample of resamples twice."""
        ours, theirs = [[1, 0, 0.5, -0.5, 1, 0, 1]], [[0, 1, 0, 0, 1, -0.5]]
        first = stats.difference(ours, theirs, False, "a", 200)
        self.assertEqual(first, stats.difference(ours, theirs, False, "a", 200))
        self.assertNotEqual(first[1:], stats.difference(ours, theirs, False, "b", 200)[1:])

    def test_without_points_on_a_side_there_is_no_difference(self):
        self.assertIsNone(stats.difference([[1]], [[]], False, "a"))
        self.assertIsNone(stats.difference([], [], True, "a"))


PINNED = (0.1, 0.75)  # the mean is 0.45


if __name__ == "__main__":
    unittest.main()

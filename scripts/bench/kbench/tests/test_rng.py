"""The seeded stream is pinned: a changed value here changes every generated world."""
from __future__ import annotations

import unittest

from kbench.rng import Stream


class StreamTest(unittest.TestCase):
    def test_u32_is_pinned(self):
        s = Stream(1, "a")
        self.assertEqual([s.u32(), s.u32(), s.u32()], [210463409, 3048987438, 3356486519])
        self.assertEqual(Stream(2, "a").u32(), 1500875071)
        self.assertEqual(Stream(1, "b").u32(), 4041013977)

    def test_below_is_pinned(self):
        s = Stream(7, "pick")
        self.assertEqual([s.below(10) for _ in range(8)], [7, 4, 8, 6, 1, 7, 2, 3])

    def test_cents_never_whole_units(self):
        s = Stream(3, "c")
        self.assertTrue(all(s.cents(10000, 500000) % 100 for _ in range(2000)))

    def test_shuffle_keeps_the_items_and_the_input(self):
        src = list(range(50))
        out = Stream(5, "s").shuffle(src)
        self.assertEqual(sorted(out), src)
        self.assertEqual(src, list(range(50)))
        self.assertNotEqual(out, src)

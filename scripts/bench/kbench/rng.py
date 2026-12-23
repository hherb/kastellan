"""The seeded stream all generator choices come from.

The stream is defined by SHA-256, not by the `random` module, so it gives the
same values on every Python version and host. The i-th `u32` is the first four
bytes, big-endian, of sha256("<seed>/<name>/<i>"). Changing any of this changes
every generated world.
"""
from __future__ import annotations

import hashlib


class Stream:
    """An independent sequence of values, identified by (seed, name)."""

    def __init__(self, seed: int, name: str) -> None:
        self._prefix = "{}/{}/".format(seed, name)
        self._index = 0

    def u32(self) -> int:
        block = hashlib.sha256((self._prefix + str(self._index)).encode()).digest()
        self._index += 1
        return int.from_bytes(block[:4], "big")

    def below(self, n: int) -> int:
        """A uniform value in range(n), for 1 <= n <= 2**32."""
        if not 1 <= n <= 2**32:
            raise ValueError("n must be in 1..2**32, got {}".format(n))
        # Redraw above the last whole multiple of n, so no residue is favoured.
        limit = (2**32 // n) * n
        value = self.u32()
        while value >= limit:
            value = self.u32()
        return value % n

    def pick(self, seq):
        return seq[self.below(len(seq))]

    def shuffle(self, seq) -> list:
        """A shuffled copy (Fisher-Yates from the last index down)."""
        out = list(seq)
        for i in range(len(out) - 1, 0, -1):
            j = self.below(i + 1)
            out[i], out[j] = out[j], out[i]
        return out

    def cents(self, lo: int, hi: int) -> int:
        """An amount in cents in range(lo, hi) that is never a whole unit."""
        value = lo + self.below(hi - lo)
        while value % 100 == 0:
            value = lo + self.below(hi - lo)
        return value

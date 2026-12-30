import unittest
from itertools import product

from model import R, U, Trade, best, choose, net, screened


class InternalHedgeTests(unittest.TestCase):
    def test_depth_against_exhaustive_search(self):
        for a, b, ci, co in product((0, 3, 10), (0, 5, 9), (0, 1, 3), (0, 1, 4)):
            for x in (R // 10, R // 2, 9 * R // 10):
                candidates = []
                for i, o in product(range(a+1), range(b+1)):
                    t = Trade(x, i, o)
                    li, lo = t.debits()
                    if li <= ci and lo <= co:
                        candidates.append(i+o)
                actual = best(x, a, b, ci, co)
                self.assertEqual(actual.i + actual.o, max(candidates))

    def test_spent_allowance_stays_spent(self):
        a = 250000*U
        g = 100000*U
        first = choose(g, a, a, 9)
        self.assertEqual(first.debits(), (225*U, 225*U))
        second = choose(g, a, a, 9, used=first.debits())
        self.assertEqual(second, Trade(net(g), 0, 0))
        self.assertEqual(screened(g,a,a,used=first.debits()), second)

    def test_missing_vault_never_pays(self):
        for i, o in ((0, 0), (0, 500000*U), (500000*U, 0)):
            t = screened(100000*U,i,o,hold_mark=True)
            self.assertEqual(t.debits()[0], 0)
            if not o:
                self.assertEqual(t.debits()[1], 0)

    def test_asset_conservation(self):
        for a, b in product((1, 500, 250000, 499500), repeat=2):
            for size in (1, 1000, 50000, 167000, 300000):
                t = Trade(net(size*U), a*U, b*U)
                _, excess, shortage = t.audit()
                self.assertGreater(excess,0)
                self.assertGreater(shortage,0)


if __name__ == "__main__":
    unittest.main()

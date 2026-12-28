import unittest
from fractions import Fraction as Q

from swap_cost import Q64, ONE, loss_at_end, rate, vault_credit


class SwapCostTest(unittest.TestCase):
    def test_price_direction(self):
        self.assertEqual(rate(3*ONE, 0, 1), 3)
        self.assertEqual(rate(3*ONE, 1, 0), Q(1, 3))
        self.assertEqual(rate(3*ONE, 1, 1), 1)

    def test_publication_cancels_old_receivable(self):
        # Three old waiting atoms publish over seven holders while this
        # swap credits two whole atoms and half an atom from fee growth.
        growth, carry = divmod(3*Q64, 7)
        fields = [0,7,3,2,0,0,0,0,growth,carry,Q64//2,Q64//2,0,Q64//2,7]
        self.assertEqual(vault_credit(fields, 1, 2), Q(5, 2))
        for pos in (3, 8, 9, 10, 11, 14):
            changed = fields.copy()
            changed[pos] += 1
            with self.assertRaises(ValueError):
                vault_credit(changed, 1, 2)

    def test_prior_growth_is_excluded(self):
        fields = [0,3,0,3,0,0,0,0,0,0,0,2*Q64,Q64,2*Q64,3]
        self.assertEqual(vault_credit(fields, 1, 1), 2)

    def test_forfeited_whole_atoms_are_separate(self):
        # No share is affordable. Of three whole atoms, one is live and
        # two are forfeited. The fractional cost is just one tenth of an atom.
        a = [1000,1,31,0,1,10,10,10**9,10**9,ONE,50,100,0,0]
        values = [0,0,0,0,0,0,1,0,0,0]
        self.assertEqual(loss_at_end(a, values, 0), (1, 11))
        values[6] = 2
        with self.assertRaises(ValueError):
            loss_at_end(a, values, 0)

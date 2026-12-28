"""Small deterministic checks, without the generated replay directory."""
from collections import Counter
from fractions import Fraction as Q
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
import json

from review_admission import residual
from review_integrated import entries, controls, baseline_delta
from closeout import digest
from review_hedge import Book, indexed, refit, reverse, verify, intervals, possible, depth_witness
from settlement_counts import NAD, ONE


class ReviewEvidenceTest(unittest.TestCase):
    def test_reference_cases_remain_pinned_when_other_rows_change(self):
        with TemporaryDirectory() as folder:
            p = Path(folder)
            old, work = p / "old", p / "new"
            for dest in (old, work):
                (dest / "seed1").mkdir(parents=True)
            key = "seed1/a.txt"
            rows = [f"f {n} = err" for n in range(58)]
            (old / key).write_text("\n".join(rows))
            (work / key).write_text("\n".join(rows + ["g 1 = 1"]))
            csv = old / "decisions.csv"
            csv.write_text("file,line,current_sha256\n" + "".join(
                f"{key},{i},{digest(row.encode())}\n" for i, row in enumerate(rows, 1)))
            corpus = digest(json.dumps({key: digest((old / key).read_bytes())}).encode())
            report = old / "decisions.json"
            report.write_text(json.dumps(dict(corpus=corpus, cases=digest(csv.read_bytes()))))
            frozen = dict(corpus_sha256=corpus, decision_sha256=digest(report.read_bytes()))
            def compare():
                return baseline_delta(work, {key: digest((work / key).read_bytes())}, old, frozen)
            self.assertEqual(compare()["row_delta_by_family"], {"g": 1})
            (work / key).write_text("\n".join(rows[:-1] + ["g 1 = 1"]))
            with self.assertRaisesRegex(ValueError, "reviewed case changed"):
                compare()
            (old / key).write_text("different")
            with self.assertRaisesRegex(ValueError, "unknown reference corpus"):
                compare()

    def test_controls_require_the_positive_and_changed_runs(self):
        with TemporaryDirectory() as folder:
            work = Path(folder)
            rows = [str(i) for i in range(22)]
            (work / "input-control.json").write_text(json.dumps({"detected": rows}))
            for n in range(2):
                (work / f"input-control-{n}.txt").write_text("\n".join(rows))
            (work / "input-control-0.log").write_text("f: 22 equal")
            (work / "input-control-1.log").write_text("\n".join("FAILED " + r for r in rows))
            groups = {"primary": {"f": 1170}, "extra": {"g": 1}}
            (work / "sensitivity.json").write_text(json.dumps(groups))
            for group, sample in groups.items():
                for key, n in sample.items():
                    (work / f"sensitivity-{group}-0.log").write_text(f"{key}: {n} equal")
                    (work / f"sensitivity-{group}-1.log").write_text(f"{key}: 0 equal, {n} DIFFERENT")
            def verify():
                return controls(work, {k: {"outputs": [1]} for k in "fg"}, {"input_controls": sorted(rows)})
            self.assertEqual(verify()["changed_outputs"], 1171)
            for path in work.glob("*.log"):
                content = path.read_text()
                path.write_text("unrelated")
                with self.assertRaises(ValueError):
                    verify()
                path.write_text(content)


class InstalledHedgeTest(unittest.TestCase):
    def setUp(self):
        # Balanced vaults. Each holds 10/100 of a 1000:1000 pool, owing 100.
        self.leg = [1000, 0, 0, 0, 0, 1000, 100, 10, 100, 100, NAD, 0, 50]
        self.book = Book([0]*4+[80, 1, 1, NAD, NAD]+[0]*6, self.leg*2, ONE, [])
        self.pair = [self.book.leg(i, True) for i in range(2)]
        vault = [10, 100, 100, 0, 1000, 50, 1000, 0, 0]
        self.obs = [1, ONE, ONE, 800, 800, 800, 800, 1, 1, 100] + vault*2 + [800, 800, 0, 0]

    def test_no_dilution(self):
        verify(self.book, self.obs, self.pair, Counter())
        self.assertEqual(self.pair, [(10, 100, 0)]*2)
        with self.assertRaisesRegex(ValueError, "diluted"):
            self.book.verify_value(self.book.state([(11, 100, 0), self.pair[1]]))

    def test_modified_snapshots(self):
        for column in (1, 5, 6, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 28, 31):
            bad = self.obs.copy()
            bad[column] += 1
            with self.subTest(column=column), self.assertRaises(ValueError):
                verify(self.book, bad, self.pair, Counter())

    def test_duplicate_key(self):
        with TemporaryDirectory() as folder:
            p = Path(folder)/"probe.tsv"
            p.write_text("9 1\n9 2\n")
            with self.assertRaisesRegex(ValueError, "duplicate"):
                indexed(p)

    def test_small_raw_gap_still_checks_the_mark_and_disposition(self):
        args = [0]*4 + [80, 1, 1, NAD, NAD] + [0]*6
        mark = [ONE, 9, 0, 100, 100, "Settled", "Settled"]

        def check(row):
            return residual(args, [0]*8+[1000, 1000], 1, self.leg*2, "active", Counter(), {}, row)

        self.assertFalse(check(mark))
        for i, value in [(0, 0), (3, 101), (5, "unsettled")]:
            changed = mark.copy()
            changed[i] = value
            with self.assertRaises(ValueError):
                check(changed)

    def test_missing_entry_seed_is_not_replaced_by_other_seeds(self):
        counts = Counter({("seed1/hlp.txt", "entry_v2"): 5772})
        with self.assertRaisesRegex(ValueError, "repeat deposit coverage"):
            entries(Path("."), counts)

    def test_ray_is_inward(self):
        self.assertEqual(refit((9, 5), (20, 10)), (9, 5))
        self.assertEqual(refit((9, 5), (7, 8)), (7, 3))
        self.assertEqual(refit((9, 5), (8, 2)), (3, 2))

    def test_inverse_crosses_burn_and_mint(self):
        for hold in range(6, 15):
            n = reverse(self.book, 0, hold)
            self.assertGreaterEqual(self.book.leg(0, True, Q(n))[0], hold)
            self.assertLess(self.book.leg(0, True, Q(n-1))[0], hold)

    def test_depth_witness(self):
        # First seed, positions line 9356. The two assets use different scales.
        a = [0]*4+[41601, 10**10, 10**12, 1336000083, 2472666823]+[0]*6
        b = [0]*26
        b[5:10] = [14541343, 2164626, 3050, 6, 14]
        b[18:23] = [11502, 2164626, 2119975, 10659702, 14241362]
        book = Book(a, b, 7872915372214573055, [1])
        w = depth_witness(book, [34304275815297, 223236095608626])
        self.assertGreater(w["min_drop_pct"], 0.17)
        with self.assertRaisesRegex(ValueError, "not excluded"):
            depth_witness(book, [34304275815297, 221000000000000])

    def test_prefix_envelope_contains_balanced_book(self):
        bounds = intervals(self.book, True)[-1]
        for lo, hi in bounds:
            self.assertTrue(lo <= 100 <= hi)
        self.assertTrue(all(100 in debts for _, debts in possible(self.book)))


if __name__ == "__main__":
    unittest.main()

"""Regression tests for the V12 replay handoff."""
from collections import Counter
from pathlib import Path
import csv
import tempfile
import unittest

from closeout import digest, expected_spec
from review_v12 import changes, replay_decisions, reviewed_breaker
from settlement_counts import EXPECTED, V12_EXPECTED, coverage


class ReplayReview(unittest.TestCase):
    def test_ceiling_cannot_raise_inherited_share(self):
        call = b"breaker 10 10 0 1000000000000 1 1000 2000 0 0 101 = "
        old = call + b"0 1000000000000 1 200000000000 200000000000 200 1"
        new = call + b"0 1000000000000 1 100000000000 100000000000 100 0"
        self.assertTrue(reviewed_breaker(old, True)[1])
        self.assertFalse(reviewed_breaker(new, False)[1])
        for row in (old, new[:-1] + b"1", new.replace(b"100 0", b"101 0")):
            with self.assertRaises(ValueError):
                reviewed_breaker(row, False)

    def test_limited_baseline_update(self):
        old = dict(seed_counts=dict(seed1=1, seed2=2), refusals={}, families={"exit": [2, 1]})
        update = dict(seed_counts=dict(seed1=48, seed2=2), source_sha256="s",
                      decision_sha256="d", corpus_sha256="c")
        self.assertEqual(expected_spec(old, update)["families"], old["families"])
        for wrong in (dict(update, refusals={}), dict(update, families={}),
                      dict(update, seed_counts=dict(seed1=48, seed2=3))):
            with self.assertRaises(ValueError):
                expected_spec(old, wrong)

    def test_reordering_and_repeated_inputs(self):
        row = b"entry_v2 1 = 1 2 3 4 5 6"
        other = b"exit 9 = 7"
        result = changes([row, row, other], [other, row, row[:-1] + b"5"])
        self.assertEqual(result, dict(identical=2, reduced_mints=1,
                                      removed_inputs=Counter(), added_inputs=Counter()))

    def test_input_churn_keeps_both_counts(self):
        result = changes([b"exit 1 = 9", b"exit 1 = 9"], [b"exit 2 = 9"])
        self.assertEqual(result["removed_inputs"], {"exit": 2})
        self.assertEqual(result["added_inputs"], {"exit": 1})

    def test_changed_output_requires_a_positive_mint_reduction_only(self):
        row = b"entry_v2 1 = 1 2 3 4 5 6"
        for changed in (row[:-1]+b"7", row[:-1]+b"0", row.replace(b" 4 ", b" 9 "),
                        row.replace(b" 5 6", b" 2"), b"entry_v2 1 = err"):
            with self.subTest(changed=changed), self.assertRaises(ValueError):
                changes([row], [changed])
        with self.assertRaises(ValueError):
            changes([b"exit 1 = 2"], [b"exit 1 = 1"])
        with self.assertRaises(ValueError):
            changes([row, row], [row[:-1]+b"3"])

    def test_settlement_replays_are_not_interchangeable(self):
        self.assertEqual(coverage(V12_EXPECTED, v12=True), V12_EXPECTED)
        with self.assertRaises(ValueError):
            coverage(EXPECTED, v12=True)
        with self.assertRaises(ValueError):
            coverage(V12_EXPECTED)
        for k, v in V12_EXPECTED.items():
            with self.subTest(k=k), self.assertRaises(ValueError):
                coverage(dict(V12_EXPECTED, **{k:v+1}), v12=True)

    def test_decision_trace_rejects_a_different_line_before_running_lean(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            with (root / "decisions.csv").open("w", newline="") as stream:
                writer = csv.writer(stream)
                writer.writerow(["file", "line", "current_sha256"])
                for line in range(1, 59):
                    writer.writerow(["calls.txt", line, digest(b"exit 2 = 3")])
            (root / "calls.txt").write_bytes(b"exit 2 = 4\n" * 58)
            with self.assertRaisesRegex(ValueError, "decision row changed"):
                replay_decisions(root, root, {})


if __name__ == "__main__":
    unittest.main()

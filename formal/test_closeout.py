"""Regression tests for the evidence checker. No Lean or Rust build required."""
from collections import Counter
from pathlib import Path
import tempfile
import unittest

from closeout import differential, fingerprint, scan, trade_errors, decision_evidence, price_passed, price_evidence
from closeout import BOUNDARY_MARKERS, boundary_evidence, digest, kani_changes_since_run, kani_evidence
from closeout import SHARE_MARKERS, share_evidence, liquidity_evidence, DIRECT_ROUTES, DIRECT_COUNTS, GUIDED_EXIT_TEST
from settlement_counts import coverage as settlement_coverage, EXPECTED, replay as settlement_replay, rescue, reserves, debt_gaps
from observations import entry_values
from entry_entitlement import entitlement
from refusal_audit import original
from review_settlements import survivor, terminal


class EvidenceTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.work = Path(tmp.name)
        self.primary = self.work / 'final-diff.log'
        self.secondary = self.work / 'final-diffnew.log'
        self.counts = Counter({('seed1/rescue.txt','rescue'): 1,
                               ('seed1/limb.txt','div_rem'): 1})
        self.primary.write_text('== seed1/rescue.txt\nrescue: 1 equal, 0 rejected by both\n')
        self.secondary.write_text('== seed1/limb.txt\ndiv_rem: 1 equal\n')

    def test_kani_requires_the_exact_suite_and_every_verdict(self):
        folder = self.work / "programs/dusk/src/tests/kani"
        folder.mkdir(parents=True)
        (folder / "toy.rs").write_text("dusk_proof! { fn a() {} }\ndusk_proof! { fn b() {} }")
        log = self.work / "kani.log"
        rows = self.work / "kani.tsv"
        text = ("Thread 1: Checking harness proof::b...\nThread 0: Checking harness proof::a...\n"
                "Manual Harness Summary:\nComplete - 2 successfully verified harnesses, 0 failures, 2 total.\n")
        log.write_text(text)
        first, second = "a\tverified\t1.0\n", "b\tverified\t0.3\n"
        rows.write_text(first + second)
        self.assertEqual(kani_evidence(self.work, self.work), 2)
        for bad in (first, first + first, first + second.replace("verified", "vacuous"),
                    first + second.replace("b", "c"), first + second + second):
            rows.write_text(bad)
            with self.assertRaises(ValueError):
                kani_evidence(self.work, self.work)
        rows.write_text(first + second)
        for bad in (text.replace("::a", "::b"), text.replace("2 total", "1 total"), text + text):
            log.write_text(bad)
            with self.assertRaises(ValueError):
                kani_evidence(self.work, self.work)

    def test_liquidity_evidence_needs_real_complete_transfers(self):
        rows = []
        for op, names in DIRECT_ROUTES.items():
            for name in sorted(names):
                for i in range(DIRECT_COUNTS[name]):
                    held = i < {"HlpOpened": 40, "LiquidityAdded": 39, "HlpClosed": 2}.get(name, 0)
                    check = dict(name=name, problems=[], fee=held, orphan=name=="OrphanedHlpClosed",
                                 side="both" if name.startswith("Liquidity") else "base")
                    if name == "HlpOpened":
                        check["funding"] = "guidedDeposit" if i < 48 else "native"
                        check["side"] = "base" if i < 26 or 48 <= i < 166 else "quote"
                    if name == "HlpClosed":
                        check["funding"] = "guidedRelease" if i < 2 else "native"
                        check["side"] = "quote" if i in (1, 18) else "base"
                    rows.append(dict(ops=[op], failed=False, simulated=False, liquidity=check))
        self.assertEqual(sum(liquidity_evidence({"records": rows})["checked"].values()), 591)
        guided = next(r["liquidity"] for r in rows if r["liquidity"].get("funding") == "guidedRelease")
        for key, value in (("funding", "native"), ("funding", None), ("side", "quote"), ("fee", False)):
            old = guided[key]
            guided[key] = value
            with self.assertRaises(ValueError):
                liquidity_evidence({"records": rows})
            guided[key] = old
        first = rows[0]
        for update in (dict(failed=True), dict(simulated=True), dict(liquidity=None),
                       dict(ops=["add_liquidity", "swap"]), dict(ops=["remove_liquidity"]),
                       dict(liquidity={**first["liquidity"], "problems": ["supply"]}),
                       dict(liquidity={**first["liquidity"], "fee": False})):
            with self.assertRaises(ValueError):
                liquidity_evidence({"records": [{**first, **update}] + rows[1:]})
        with self.assertRaises(ValueError):
            liquidity_evidence({"records": rows[:-1]})

    def test_new_sources_stale_an_old_kani_run(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            program = root / 'programs/dusk/src'
            program.mkdir(parents=True)
            name = 'programs/dusk/src/lib.rs'
            (root / name).write_bytes(b'first')
            known = {name: digest(b'first')}
            self.assertEqual(kani_changes_since_run(root, known), [])
            (program / 'new.rs').write_bytes(b'new')
            self.assertEqual(kani_changes_since_run(root, known), ['programs/dusk/src/new.rs'])
            (root / name).write_bytes(b'other')
            known['programs/dusk/src/removed.rs'] = digest(b'old')
            self.assertEqual(kani_changes_since_run(root, known), sorted([name,
                'programs/dusk/src/new.rs', 'programs/dusk/src/removed.rs']))

    def test_rejects_legacy_mint_on_fractional_equity(self):
        # 504 / 5 before the deposit and 1004 / 5 after. Feeding the
        # floor back into both sides would permit 100 receipts.
        args = [0,10**18,1,1,1,100,0,1,0,0,100,100,0,0]
        for reserve in (504,1004):
            args += [reserve,0,5,1,0,10**9]
        row = 'entry_v2 ' + ' '.join(map(str,args)) + ' = 0 100 100 200 0 '
        for seed in range(1,5):
            folder = self.work / f'seed{seed}'
            folder.mkdir()
            (folder/'hlp.txt').write_text(row + '97\n')
        self.assertEqual(entitlement(self.work)['live_value_down'],0)
        (folder/'hlp.txt').write_text(row + '100\n')
        with self.assertRaisesRegex(ValueError, 'mint mismatch'):
            entitlement(self.work)
        for seed in range(1,5):
            (self.work/f'seed{seed}'/'hlp.txt').write_text(row+'100\n')
        self.assertEqual(entitlement(self.work,legacy=True)['live_value_down'],4)

    def test_precise_entry_requires_real_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            # At a mark of two and a half-share, two units of the opposite
            # reserve become one, one unit of debt costs two, 5 + 2 - 2 = 5.
            args = [1,2*10**18,1,1,1,1,0,1,0,1,1,1,0,0] + [10,2,2,1,1,10**9]*2
            row = 'entry_v2 ' + ' '.join(map(str,args)) + ' = 0 1 5 6 0 1\n'
            for seed in range(1,5):
                folder = root / f'seed{seed}'
                folder.mkdir()
                (folder / 'hlp.txt').write_text(row)
            self.assertEqual(entry_values(root, expected=4)['at_backing'], 4)
            (folder / 'hlp.txt').write_text(row.replace('5 6','5 7'))
            with self.assertRaisesRegex(ValueError, 'NAV mismatch'):
                entry_values(root, expected=4)

    def test_boundary_evidence_requires_all_checks(self):
        with tempfile.TemporaryDirectory() as tmp:
            w = Path(tmp)
            log = w / 'rounding-boundaries.log'
            summary = 'test result: ok. 4 passed; 0 failed; 0 ignored;'
            full = '\n'.join([*BOUNDARY_MARKERS, summary])
            log.write_text(full)
            self.assertTrue(boundary_evidence(w))
            for marker in (*BOUNDARY_MARKERS, summary):
                for replacement in ('', marker + '\n' + marker):
                    log.write_text(full.replace(marker, replacement))
                    with self.assertRaises(ValueError):
                        boundary_evidence(w)

    def test_share_moves_and_each_payout_required(self):
        with tempfile.TemporaryDirectory() as tmp:
            w = Path(tmp)
            data = {
                'share-replay.log': [*SHARE_MARKERS, 'test result: ok. 4 passed; 0 failed; 0 ignored;'],
                'mocha.log': ['FV_PAYOUT 223 90', 'FV_PAYOUT 224 90', 'FV_PAYOUT 225 2',
                              'FV_PAYOUT 226 90', 'FV_PAYOUT 227 90', GUIDED_EXIT_TEST, '231 passing (40s)'],
            }
            for name, rows in data.items():
                (w/name).write_text('\n'.join(rows))
            self.assertTrue(share_evidence(w))
            for name, rows in data.items():
                for marker in rows:
                    wrong = marker + '0' if marker.startswith('FV_') else marker.replace('passing', 'failing').replace('ok.', 'FAILED.')
                    if marker == GUIDED_EXIT_TEST:
                        wrong = 'unrelated case'
                    for replacement in ('', marker + '\n' + marker, wrong):
                        (w/name).write_text('\n'.join(rows).replace(marker, replacement))
                        with self.assertRaises(ValueError):
                            share_evidence(w)
                (w/name).write_text('\n'.join(rows))

    def test_settlement_replay_rejects_wrong_credit(self):
        with tempfile.TemporaryDirectory() as tmp:
            w = Path(tmp)
            (w/'seed1').mkdir()
            # Both target equities are zero. Reporting one token is inconsistent.
            (w/'seed1/hlp.txt').write_text('settled ' + ' '.join(['0']*9 + [str(10**18)] + ['0']*15)
                + ' = 0 0 0 0 0 0 1 0 0 0\n')
            with self.assertRaisesRegex(ValueError, 'settled'):
                settlement_replay(w)

    def test_rescue_ownership_and_reserve_controls(self):
        # Base vault has 2/10 shares, no debt. A one-unit debit leaves
        # one equity and eight in the base book. Paid quote goes to its book.
        a = [0]*8 + [1,1] + [0]*8 + [1,10,20,10,10**9,10**9,10**18,0] + [2,0,0,0,2,2] + [0]*6
        out = [1,1,1,1,0,0,1,1,1,1,0,8,21,8,21] + [0]*8 + [9,21]
        snapshot, result = rescue(a,out)
        reserves(snapshot,'rescue_settled_v2',result)
        for index in range(7,15):
            wrong = out.copy()
            wrong[index] += 1
            with self.assertRaisesRegex(ValueError,'rescue ownership'):
                rescue(a,wrong)
        for index in (8,9):
            wrong = result.copy()
            wrong[index] -= 1
            with self.assertRaisesRegex(ValueError,'planned reserve'):
                reserves(snapshot,'rescue_settled_v2',wrong)

    def test_plan_differences_are_directional_and_strict(self):
        # 9 static shares plus 1 newly issued. At 10 atoms the claim is 1.
        # The allowance is 1 share atom plus 1 indexed debt atom.
        a = [9,9,1,0,9,1,1,10**9,10**9,10**18,1,1,0,0,0]
        for debt in (3,4):
            counts = Counter()
            debt_gaps(a,[1,0,0,debt,0,0,0,0,10,10],counts,'rebuilt')
            self.assertEqual(counts['debt_above_allowance'], int(debt==4))
            self.assertEqual(counts['claim_above_allowance'], 0)
        # A claim-side difference is not a debt-side shortage.
        counts = Counter()
        debt_gaps(a,[6,0,0,0,0,0,0,0,15,15],counts,'settled')
        self.assertEqual(counts['claim_above_allowance'], 1)
        self.assertEqual(counts['debt_above_allowance'], 0)

    def test_three_whole_units_before_ownership_split(self):
        # Seed 2, terminal.txt:36917. All values here use the record's
        # thousandths of an atom, until the final whole-atom conversion.
        from fractions import Fraction
        from math import ceil
        from settlement_counts import settle
        price = Fraction(10**18, 27206711865828833734267)
        args = (9952219,272265384204,94781,2521,1000,1000000,1000600000,price)
        result, _, retained = settle(*args, 50,100)
        self.assertEqual(result, (23,2482,2483,1))
        outside = args[0] + ceil(args[1]*price)
        net = ceil(Fraction(23*outside,2521)) - int(2483*10**6*price)
        self.assertEqual((net, divmod(args[2]-net,1000)), (90834,(3,947)))
        self.assertEqual(retained, 2)
        # No burned receipts: all three whole units are credited.
        self.assertEqual(settle(*args, 100,100)[0][-1], 3)

    def test_settlement_coverage_checks_each_branch(self):
        self.assertEqual(settlement_coverage(EXPECTED), EXPECTED)
        for key in EXPECTED:
            with self.assertRaises(ValueError):
                settlement_coverage({**EXPECTED, key: EXPECTED[key]-1})

    def test_survivor_at_limit_and_over(self):
        # 20 / 10 + 1 = 3. Three units of drift are allowed, four rebuild.
        keep = 'terminal_survivor 0 0 1 4 30 2 12 20 1 10 3 3 0 7 1 = 0 0 5 7 7 1 1 0'
        rebuild = 'terminal_survivor 0 0 1 4 30 2 12 20 1 10 3 2 0 7 1 = 1 1 5 7 0 0 1 0'
        self.assertEqual(survivor(keep), (0, 5))
        self.assertEqual(survivor(rebuild), (1, 5))
        for wrong in (rebuild[:-1] + '1', rebuild.replace('5 7 0 0', '5 7 7 1'),
                      keep.replace('5 7 7 1', '5 8 7 1')):
            with self.assertRaises(ValueError):
                survivor(wrong)

    def test_flash_decision_requires_companion(self):
        route = 'terminal_survivor 0 1 0 5 30 2 12 20 1 10 3 3 0 7 1 = 2 0 5 0 0 0 0 0'
        close = 'terminal_close 1 1 1 3 2 5 8 = 0'
        flash = 'terminal_flash 1 1 1 3 2 8 0 0 0 5 = 0'
        self.assertEqual(terminal([route, close, flash]), Counter(flash=1, cash_ok=1))
        for wrong in ([route, close], [route, close, flash, flash], [close, flash],
                      [route, close, flash.replace('8 0', '7 0')], [flash.replace('5 =', '4 =')]):
            with self.assertRaises(ValueError):
                terminal(wrong)

    def test_projection_preserves_results_and_original_inputs(self):
        row = 'solve 1 2 3 4 5 999 6 = 13 17'
        self.assertEqual(original(row), 'solve 1 2 3 4 5 6 = 13 17')
        for change in (row.replace('5 ', '7 '), row.replace('13 17','err')):
            self.assertNotEqual(original(change), original(row))

    def test_stale_decision_review(self):
        (self.work/'decisions.json').write_text('{"corpus":"previous"}')
        with self.assertRaisesRegex(ValueError, 'different corpus'):
            decision_evidence(self.work,'new',1,{})

    def test_no_diagnostic_release(self):
        ok = 'test result: ok. 41 passed; 0 failed; 0 ignored; 0 measured;'
        ok = 'PI_RUN mode=net seed=2 cases=120\n'+ok
        self.primary.write_text(ok)
        self.assertTrue(price_passed(self.primary, 'net', 2))
        self.assertFalse(price_passed(self.primary, 'verified', 2))
        self.assertFalse(price_passed(self.primary, 'net', 3))
        for bad in ('DIAGNOSTIC '+ok, 'FAILED '+ok, ok+ok, ok.replace('41','1'), ok.replace('0 ignored','1 ignored')):
            self.primary.write_text(bad)
            self.assertFalse(price_passed(self.primary, 'net', 2))

    def test_cannot_relabel_strict_or_skip_verified_rounding(self):
        result = 'test result: ok. 41 passed; 0 failed; 0 ignored;'
        for seed in range(1,7):
            for mode in ('net','verified','strict'):
                evidence = f'PI_RUN mode={mode} seed={seed} cases=120\n'
                if mode == 'verified' and seed <= 2:
                    kind = 'fee floors' if seed == 1 else 'settlement'
                    evidence += f'VERIFIED {kind}, 3 controls passed: fixture\n'
                summary = result if mode != 'strict' else 'test result: FAILED. 40 passed; 1 failed; 0 ignored;'
                (self.work/f'pi-{mode}-{seed}.log').write_text(evidence+summary)
        self.assertEqual(len(price_evidence(self.work)),18)
        strict = self.work/'pi-strict-1.log'
        original_run = strict.read_text()
        for partial in ('0 passed', '39 passed', '41 passed'):
            strict.write_text(original_run.replace('40 passed', partial))
            with self.assertRaises(ValueError):
                price_evidence(self.work)
        strict.write_text(original_run)
        p = self.work/'pi-verified-1.log'
        good = p.read_text()
        for bad in (good.replace('3 controls','2 controls'),good.replace('fee floors','settlement'),
                    good.replace('verified','strict'),good.replace('120','12'),good.splitlines()[0]+'\n'+result):
            p.write_text(bad)
            with self.assertRaises(ValueError):
                price_evidence(self.work)

    def test_control(self):
        totals, refuses = differential(self.work, self.counts)
        self.assertEqual(totals['seed1']['equal'], 1)
        self.assertFalse(refuses)

    def test_missing_family(self):
        self.secondary.write_text('')
        with self.assertRaises(ValueError):
            differential(self.work, self.counts)

    def test_changed_calls_with_same_count(self):
        self.assertNotEqual(fingerprint(['rescue 1 = err']), fingerprint(['rescue 2 = err']))
        self.assertNotEqual(fingerprint(['rescue 1 = err']), fingerprint(['rescue 1 = err']*2))

    def test_unmatched_rejection(self):
        self.primary.write_text('== seed1/rescue.txt\nrescue: 0 equal, 1 rejected by the program only\n')
        with self.assertRaises(ValueError):
            differential(self.work, self.counts)

    def test_panic_is_not_an_error(self):
        self.primary.write_text('== seed1/rescue.txt\nrescue: 0 equal, 1 rejected by the program only\n'
                                'rejected by the program only: rescue 0 = panic\n')
        with self.assertRaises(ValueError):
            differential(self.work, self.counts)

    def test_stale_settlement_schema(self):
        (self.work / 'seed1').mkdir()
        (self.work / 'seed1/rescue.txt').write_text('rescue_settled_v2 1 = 2\n')
        with self.assertRaisesRegex(ValueError, 'schema drift'):
            scan(self.work)

    def test_trade_errors_bound_to_actual_rows(self):
        folder = self.work / 'seed1'
        folder.mkdir()
        (folder / 'positions.txt').write_text('position_trade 1 = 1\nposition_trade 2 = err\n')
        errors = folder / 'trade-errors.tsv'
        row = '2\terror_name: "InsufficientLiquidity", error_code_number: 6010\n'
        errors.write_text(row)
        expected = trade_errors(self.work)
        self.assertEqual(expected['seed1']['count'], 1)
        errors.write_text(row.replace('InsufficientLiquidity', 'BrokenInvariant'))
        self.assertNotEqual(expected, trade_errors(self.work))
        for invalid in ('', row + row, '1' + row[1:], '2\tmissing reason\n'):
            with self.subTest(invalid=invalid), self.assertRaises(ValueError):
                errors.write_text(invalid)
                trade_errors(self.work)

    def test_old_admission_schema_is_not_a_v2_with_fewer_inputs(self):
        (self.work / 'seed1').mkdir()
        (self.work / 'seed1/leverage.txt').write_text('admission_v2 1 2 = 3\n')
        with self.assertRaisesRegex(ValueError, 'schema drift'):
            scan(self.work)

    def test_skipped_or_different_is_not_a_pass(self):
        for message in ['1 skipped (no model here)', '1 DIFFERENT']:
            with self.subTest(message=message):
                self.secondary.write_text('== seed1/limb.txt\ndiv_rem: 0 equal, ' + message + '\n')
                with self.assertRaises(ValueError):
                    differential(self.work, self.counts)


if __name__ == '__main__':
    unittest.main()

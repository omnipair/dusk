"""Offline diagnostics for the existing 19 settlement regressions only.
Instrument a scratch source copy. Match each replay to the original complete
vector files, then extract only the previously recorded mismatches.
"""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
from collections import Counter

ROOT = Path(__file__).resolve().parents[2]
BASE = ROOT / 'target/fv'
WORK = ROOT / 'target/fv-settlements'
CODE = WORK / 'scratch'
SRC = CODE / 'programs/dusk/src'
NAMES = ('position_trade', 'recovery_settled', 'terminal_flash')


if not __debug__:
    raise SystemExit("This verifier requires Python assertions.")


def select():
    # Historical diagnostics have their own fixed baseline. The current
    # closeout register follows the newer replay and has different hashes.
    registered = json.loads(Path(__file__).with_name('controls-0827da58.json').read_text())
    evidence = json.loads((BASE / 'evidence.json').read_text())
    if evidence['head'] != registered['head']:
        raise ValueError('Historical diagnostic for 0827da58. Use formal/review_settlements.py on newer evidence.')
    refused = json.loads((BASE / 'refusals.json').read_text())
    hashes = evidence['vectors']
    assert hashlib.sha256(json.dumps(hashes, sort_keys=True).encode()).hexdigest() == registered['corpus_sha256']
    targets = Counter()
    for kind in NAMES:
        calls = refused[kind]['calls']
        assert len(calls) == registered['refusals'][kind]['count']
        assert hashlib.sha256('\n'.join(sorted(calls)).encode()).hexdigest() == registered['refusals'][kind]['sha256']
        targets.update(calls)
    result = {}
    for seed in range(1, 5):
        for suite in ('positions', 'terminal'):
            file = f'seed{seed}/{suite}.txt'
            assert hashlib.sha256((BASE / file).read_bytes()).hexdigest() == hashes[file], file
            with (BASE / file).open() as stream:
                for n, line in enumerate(stream, 1):
                    key = file + ' ' + line.strip()
                    if targets[key]:
                        targets[key] -= 1
                        result[seed, suite, n] = line.strip()
    assert len(result) == 19 and not +targets
    return result


def stage():
    files = subprocess.check_output(['git','ls-files','Cargo.toml','Cargo.lock','programs','tests/fixtures',
        'analysis/op-gamm-implementation-2026-10-30'], cwd=ROOT, text=True).splitlines()
    for item in files:
        if Path(item).suffix not in {'.rs','.toml','.lock','.bin','.csv','.md','.json'}:
            continue
        dest = CODE / item
        dest.parent.mkdir(exist_ok=True, parents=True)
        shutil.copyfile(ROOT / item, dest)


def replace(path, old, new):
    file = SRC / path
    body = file.read_text(encoding='utf-8')
    assert body.count(old) == 1, (path, old, body.count(old))
    file.write_text(body.replace(old, new), encoding='utf-8')


def instrument():
    # The test harness is single threaded and selected by file and line.
    with (SRC/'lib.rs').open('a', encoding='utf-8') as lib:
        lib.write("""
#[cfg(test)]
pub(crate) static FV_TRACE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
pub(crate) fn fv_trace() -> bool { FV_TRACE.load(std::sync::atomic::Ordering::Relaxed) }
""")
    with (SRC/'tests/formal/vectors.rs').open('a', encoding='utf-8') as out:
        out.write("""
impl Vectors {
    fn begin_trace(&self, suite:&str) {
        let key = format!("{suite}:{}",self.row+1);
        let selected = std::env::var("FV_CASES").unwrap().split(',').any(|s| s==key);
        crate::FV_TRACE.store(selected, std::sync::atomic::Ordering::Relaxed);
        if selected { eprintln!("FV BEGIN {key}"); }
    }
    fn end_trace(&self) {
        if crate::fv_trace() { eprintln!("FV END"); }
        crate::FV_TRACE.store(false, std::sync::atomic::Ordering::Relaxed);
    }
}
""")
    pos = 'tests/formal/positions.rs'
    term = 'tests/formal/terminal.rs'
    # A generated repayment need not correspond to an actual quote. Compute
    # the normal no-transfer-fee terms before settlement at the same state.
    def scheduled(suite, debit, payment):
        return '''
    if std::env::var("FV_CASES").unwrap().split(',').any(|s| s==format!("SUITE:{}", v.row+1)) {
        let fee = LeverageCollateralFee::default();
        let open = position.as_ref();
        let terms = market.quote_flash_liquidation(&open, asset, u64::MAX, full, fee, fee, fee)
            .and_then(|q| market.flash_amm_settlement_terms(&open, asset, q, fee)
                .map(|t| (q.collateral_debit,t)));
        match terms {
            Ok((take,t)) => eprintln!("FV SCHEDULE SUITE {} {} {} {} {} {} {} {} {} {}",
                v.row+1,take,DEBIT,t.repayment,PAYMENT,t.obligation,t.allocation.shares,burned,slot,market.current_risk_slot()),
            Err(e) => eprintln!("FV SCHEDULE_ERR SUITE {} {e:?}",v.row+1),
        }
    }
'''.replace('SUITE',suite).replace('DEBIT',debit).replace('PAYMENT',payment)
    bind = '    swap.bind_liquidation(market, policy).ok()?;'
    sale = scheduled('positions','sold','repayment').replace('match terms {', '''
        if let Ok((take,t)) = terms.as_ref() {
            assert_eq!((*take,t.allocation),(sold,allocation));
            assert!(swap.quote.amount_out>=t.obligation);
            let mut shadow = market.clone();
            let mut alternate = swap.clone();
            let standard = SwapCashPolicy::SettleLiquidation {
                debt_asset: asset, isolated: matches!(position,Position::Leverage(_)), full,
                shares: burned, principal_removed: allocation.principal, debt_reduced: allocation.debt,
                repayment: t.repayment, junior_loss_cap: None,
            };
            alternate.bind_liquidation(&shadow,standard).unwrap();
            let credit = LeverageSwapFeeCredit::from_total_actual_credit(&alternate.leverage_quote(),
                alternate.quote.fee.claimable_fee_debit).unwrap();
            eprintln!("FV STANDARD_BEGIN");
            crate::FV_TRACE.store(true,std::sync::atomic::Ordering::Relaxed);
            let result = alternate.apply(&mut shadow,standard,credit,slot,PROTOCOL_FEE_BPS,
                ProtocolAuctionSplit::default(), None);
            crate::FV_TRACE.store(false,std::sync::atomic::Ordering::Relaxed);
            eprintln!("FV STANDARD_END {:?}",result.as_ref().err());
        }
        match terms {''')
    replace(pos,bind,sale + bind)
    settle = '    let settled = market.settle_flash_recovery('
    replace(term,settle,scheduled('terminal','debit','recovery') + settle)
    replace(pos, '    let applied = apply(market);', '''
    v.begin_trace("positions");
    if crate::fv_trace() {
        eprintln!("FV TRADE {} {} {} {} {} {} {} {} {} {}", inventory as u8,
            before.assert_market_invariants().is_ok() as u8, before.curve_wiped() as u8,
            before.amm.frozen_hlp_mask, before.amm.hlp_funding_base_pricing_offset_nad,
            before.amm.hlp_funding_quote_pricing_offset_nad, quote.asset_in.code(), quote.amount_out,
            quote.asset_in.opposite().code(), before.amm.initialized as u8);
        let i = before.ordinary_inventory_point_nad().unwrap();
        eprintln!("FV START {} {}",i.base_reserve,i.quote_reserve);
    }
    let applied = apply(market);
    if crate::fv_trace() { eprintln!("FV RESULT {:?}", applied.as_ref().err()); }
    v.end_trace();''')
    replace(term, '    let settled = market.settle_flash_recovery(', '''
    v.begin_trace("terminal");
    if crate::fv_trace() {
        eprintln!("FV RECOVERY {} {} {} {} {} {}", market.assert_market_invariants().is_ok() as u8,
            market.curve_wiped() as u8, market.amm.frozen_hlp_mask, asset.code(), full as u8, debt);
    }
    let settled = market.settle_flash_recovery(''')
    replace(term, '    let done = settled.is_ok();', '''
    if crate::fv_trace() { eprintln!("FV RESULT {:?}",settled.as_ref().err()); }
    v.end_trace();
    let done = settled.is_ok();''')
    replace(term, '    // Any payment settles;', '''    let original = quote;
    // Any payment settles;''')
    replace(term, '    let settled = after.settle_terminal_hlp_flash(quote, u64::MAX, slot);', '''
    v.begin_trace("terminal");
    if crate::fv_trace() {
        eprintln!("FV FLASH {} {} {} {} {} {} {}",market.assert_market_invariants().is_ok() as u8,
            before.curve_wiped() as u8, before.amm.frozen_hlp_mask, target.code(),
            original.reserve_credit, quote.reserve_credit, before.assert_market_invariants().is_ok() as u8);
    }
    let settled = after.settle_terminal_hlp_flash(quote, u64::MAX, slot);
    if crate::fv_trace() {
        eprintln!("FV RESULT {:?}",settled.as_ref().err());
        let mut exact = before.clone();
        let check = exact.settle_terminal_hlp_flash(original, u64::MAX,slot);
        eprintln!("FV ORIGINAL {:?}",check.as_ref().err());
    }
    v.end_trace();''')
    amm = 'transitions/amm/mod.rs'
    curve = 'transitions/amm/curve.rs'
    swap = 'transitions/amm/swap.rs'
    lev = 'transitions/leverage.rs'
    integ = 'transitions/liquidity/hlp/integrated.rs'
    def trace(file, before, expr):
        replace(file, before, 'if crate::fv_trace() { eprintln!("FV ' + expr + '); }\n        ' + before)
    replace(curve, '    pub(crate) fn shifted(self,', '    #[track_caller]\n    pub(crate) fn shifted(self,')
    trace(curve, 'let quote_reserve = self\n            .quote_reserve\n            .checked_add_signed(quote)',
          'SHIFT {} {} {} {} {}",std::panic::Location::caller().line(), self.base_reserve,self.quote_reserve,base,quote')
    trace(amm,'require!(\n            ordinary_base > 0 && ordinary_quote > 0,',
          'BASIS {} {} {} {} {} {} {} {} {}",reserves.base,reserves.quote,supply,base_srlp_shares,quote_srlp_shares,base_hlp_quote_backing,quote_hlp_base_backing,ordinary_base,ordinary_quote')
    trace(amm,'require!(base > 0 && quote > 0, ErrorCode::InsufficientLiquidity);',
          'FROZEN {} {} {} {} {} {} {} {} {}",self.amm.frozen_hlp_mask,frozen_base_offset,frozen_quote_offset,base_live,quote_live,base_adjustment,quote_adjustment,base,quote')
    trace(amm,'require!(\n            (full_base_equity >= 0 || self.hlp_frozen(MarketAsset::Base))',
          'EQUITY {} {} {} {} {} {} {} {}",self.amm.frozen_hlp_mask,price,base_hlp_quote_debt,quote_hlp_base_debt,full_base_equity,full_quote_equity,base_book_claim,quote_book_claim')
    trace(integ,'let add_offset = |amount: u128, offset: i128| -> Result<u128> {',
          'BOOK {} {} {} {}",self.ordinary_base,self.ordinary_quote,self.ordinary_base_book_offset,self.ordinary_quote_book_offset')
    trace(swap,'let rebase = market.apply_leverage_socialized_loss(',
          'APPLY {} {} {} {} {}",lifecycle.socialized_principal_loss,lifecycle.interest_written_off,lifecycle.protocol_written_off,pricing_before.as_ref().map_or(0, |p|p.0.base_reserve),pricing_before.as_ref().map_or(0, |p|p.0.quote_reserve)')
    trace(swap,'fresh_transition = prepare_concentrated_hlp_transition_at_current_state(market)?;', 'REHEDGE"')
    trace(lev,'let start_price = self\n            .current_concentrated_spot_price_e18()?\n            .ok_or(ErrorCode::BrokenInvariant)?;', 'START_MARK"')
    trace(lev,'self.side_mut(debt_asset).reserves.live_reserve = post_loss_live_reserve;', 'LOSS"')
    trace(amm,'let inventory = self.ordinary_inventory_point_nad()?;\n        let point = point.within_inventory(inventory)?;',
          'KEEP {} {}",point.base_reserve,point.quote_reserve')
    flash = 'transitions/liquidity/hlp/flash_terminal.rs'
    trace(flash,'require_gte!(cash, loss.surplus, ErrorCode::InsufficientLiquidity);',
          'CASH {} {} {} {} {} {} {}",cash,loss.surplus,quote.borrowed_claim,debt,held_use.value,loss.interest_paid,loss.principal_written_off')


def run():
    targets = select()
    stage()
    instrument()
    from checkpoints import comparisons
    comparisons(SRC, replace)
    env = dict(os.environ, CARGO_NET_OFFLINE='true', CARGO_TARGET_DIR=str(ROOT/'target/fv-triage/build'),
               CARGO_BUILD_JOBS='4', CARGO_PROFILE_TEST_DEBUG='0', CARGO_PROFILE_TEST_OPT_LEVEL='2',
               RUST_MIN_STACK='67108864')
    log = WORK / 'build.log'
    with log.open('wb') as out:
        subprocess.run(['cargo','test','--offline','--locked','-p','dusk','--lib','--no-run',
                        '--message-format=json-render-diagnostics'],cwd=CODE,env=env,stdout=out,stderr=out,check=True)
    exe = next(obj['executable'] for row in log.read_text(encoding='utf-8').splitlines()
        if row.startswith('{') and (obj:=json.loads(row)).get('executable') and obj['target']['name']=='dusk')
    env.pop('PI_EQUAL_NET', None)
    for seed in range(1,5):
        folder = WORK / f'seed{seed}'
        folder.mkdir(exist_ok=True)
        selection = ','.join(f'{suite}:{n}' for i,suite,n in targets if i==seed)
        with (folder/'trace.log').open('wb') as out:
            subprocess.run([exe,'formal::positions','formal::terminal','--ignored','--nocapture','--test-threads=1'],
                cwd=CODE,env=dict(env,DUSK_VECTOR_SEED=str(seed),DUSK_VECTOR_DIR=str(folder),
                DUSK_VECTOR_SCALE='1',FV_CASES=selection),stdout=out,stderr=out,check=True)
        for kind in ('positions','terminal'):
            assert (folder/f'{kind}.txt').read_bytes()==(BASE/f'seed{seed}/{kind}.txt').read_bytes()
        print(f'seed {seed}: both complete files identical',flush=True)


if __name__ == '__main__':
    run()

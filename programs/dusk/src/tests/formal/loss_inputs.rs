// Observe numeric inputs before the inventory and book checks on a recorder
// thread. No return codes, acceptance bits or computed margins are recorded.
use super::*;

macro_rules! observe_loss {
    ($name:ident($($arg:expr),*)) => {
        $crate::transitions::amm::loss_inputs::$name($($arg),*)
    };
}

#[derive(Default)]
pub(crate) struct Inputs {
    pub(crate) inventory: [u128; 12],
    pub(crate) book: [u128; 11],
    awaiting_mark: bool,
    credited: [u128; 2],
    pub(crate) installed_credits: [u64; 2],
}

std::thread_local! {
    static OBSERVER: std::cell::RefCell<Option<Inputs>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn capture<T>(f: impl FnOnce() -> T) -> (T, Inputs) {
    OBSERVER.with(|cell| {
        assert!(cell.replace(Some(Inputs::default())).is_none());
        let value = f();
        (value, cell.take().unwrap())
    })
}

fn observe(f: impl FnOnce(&mut Inputs) -> Result<()>) {
    OBSERVER.with(|cell| {
        if let Some(inputs) = cell.borrow_mut().as_mut() {
            f(inputs).expect("invalid loss observation");
        }
    });
}

fn legs(m: &Market) -> Result<[u128; 7]> {
    let r = m.curve_reserves_nad()?;
    Ok([
        r.base,
        r.quote,
        m.base_side.shares.srlp_supply.into(),
        m.base_hlp_vault.srlp_shares.into(),
        m.quote_hlp_vault.srlp_shares.into(),
        m.normalize_amount(
            m.base_hlp_vault.hlp_live_reserve(MarketAsset::Quote).into(),
            m.quote_side.asset_decimals,
        )?,
        m.normalize_amount(
            m.quote_hlp_vault.hlp_live_reserve(MarketAsset::Base).into(),
            m.base_side.asset_decimals,
        )?,
    ])
}

pub(crate) fn inventory(m: &Market) {
    observe(|inputs| {
        let [x, y, supply, base, quote, by, qx] = legs(m)?;
        let (dx, dy) = m.frozen_curve_offsets()?;
        // Inventory settlement can checkpoint again after consuming the
        // rebuild. The first checkpoint is the input to the loss decision.
        if inputs.inventory[2] != 0 {
            return Ok(());
        }
        inputs.inventory = [
            x,
            y,
            supply,
            base,
            quote,
            by,
            qx,
            m.amm.frozen_hlp_mask.into(),
            dx.max(0) as u128,
            dx.min(0).unsigned_abs(),
            dy.max(0) as u128,
            dy.min(0).unsigned_abs(),
        ];
        Ok(())
    });
}

pub(crate) fn begin_book() {
    observe(|inputs| {
        inputs.awaiting_mark = true;
        Ok(())
    });
}

pub(crate) fn book(m: &Market, mark: u128) {
    observe(|inputs| {
        if !inputs.awaiting_mark {
            return Ok(());
        }
        inputs.awaiting_mark = false;
        let [x, y, supply, base, quote, by, qx] = legs(m)?;
        let dy = Debt::shares_to_debt(m.base_hlp_vault.debt_shares, m.debt.quote_borrow_index_nad)?;
        let dx = Debt::shares_to_debt(m.quote_hlp_vault.debt_shares, m.debt.base_borrow_index_nad)?;
        assert_eq!(inputs.book, [0; 11]);
        inputs.book = [
            x,
            y,
            supply,
            base,
            quote,
            m.normalize_amount(dy, m.quote_side.asset_decimals)?,
            m.normalize_amount(dx, m.base_side.asset_decimals)?,
            mark,
            m.amm.frozen_hlp_mask.into(),
            by,
            qx,
        ];
        Ok(())
    });
}

pub(crate) fn before_match(m: &Market, plan: &crate::transitions::liquidity::ConcentratedHlpTransition) {
    plan.assert_installed(m);
    observe(|s| {
        s.credited = [m.base_side.fees.ledger.credited, m.quote_side.fees.ledger.credited];
        Ok(())
    });
}

pub(crate) fn after_match(m: &Market) {
    observe(|s| {
        for (i, side) in [&m.base_side, &m.quote_side].into_iter().enumerate() {
            s.installed_credits[i] = u64::try_from(side.fees.ledger.credited - s.credited[i]).unwrap();
        }
        Ok(())
    });
}

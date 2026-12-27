use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::price -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn price() {
    let mut v = Vectors::new("price");
    for _ in 0..2_000 * v.scale {
        let (a, b, up) = (v.int(128), v.int(128), v.rng.gen::<bool>());
        let rounding = if up { Rounding::Up } else { Rounding::Down };
        let flag = u8::from(up);
        vector!(v, "price_of", [a, b, flag], Price::from_reserves(a, b, rounding)? => out => [out]);
        vector!(v, "amount_for", [a, b, flag], Price::amount_for(a, b, rounding)? => out => [out]);
        vector!(v, "value_at", [a, b, flag], Price::value_at(a, b, rounding)? => out => [out]);
        vector!(v, "invert", [a, flag], Price::invert(a, rounding)? => out => [out]);
        vector!(v, "price_sqrt", [a], Price::sqrt(a) => out => [out]);
        // Prices of the market sizes in use: both sides fit u64.
        let (a, b) = (v.int(64), v.int(64));
        vector!(v, "price_of", [a, b, flag], Price::from_reserves(a, b, rounding)? => out => [out]);
        // Prices next to a square, above and below the one-product path.
        let root = v.int(64);
        for price in [root * root, (root * root).saturating_sub(1), root * root + 1] {
            vector!(v, "price_sqrt", [price], Price::sqrt(price) => out => [out]);
        }
    }
}

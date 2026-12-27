use super::*;

include!("vectors.rs");

/// `cargo test -p dusk --lib formal::interval -- --ignored`
#[test]
#[ignore = "writes vectors for formal/lean/Differential.lean"]
fn interval() {
    let mut v = Vectors::new("interval");
    for _ in 0..1_500 * v.scale {
        let (a, b, d, up) = (v.signed(127), v.signed(127), v.signed(127), v.rng.gen::<bool>());
        let near = v.pick(&[a, b, ONE]);
        for d in [d, near, ONE] {
            vector!(v, "rounded_ratio", [a, b, d, i128::from(up)], rounded_ratio(a, b, d, up)? => out => [out]);
            vector!(v, "rounded_ratio", [a, ONE, d, i128::from(up)], rounded_ratio(a, ONE, d, up)? => out => [out]);
        }
        let (n, d) = (v.int(128), v.int(128));
        vector!(v, "interval_ratio", [n, d], Interval::ratio(n, d)? => out => [out.lo, out.hi]);

        let (a, b) = (operand(&mut v), operand(&mut v));
        let n = v.signed(70);
        let ends = [a.lo, a.hi, b.lo, b.hi];
        vector!(v, "interval_add", [a.lo, a.hi, b.lo, b.hi], a.add(b)? => out => [out.lo, out.hi]);
        vector!(v, "interval_sub", [a.lo, a.hi, b.lo, b.hi], a.sub(b)? => out => [out.lo, out.hi]);
        vector!(v, "interval_mul", [a.lo, a.hi, b.lo, b.hi], a.mul(b)? => out => [out.lo, out.hi]);
        vector!(v, "interval_div", [a.lo, a.hi, b.lo, b.hi], a.div(b)? => out => [out.lo, out.hi]);
        vector!(v, "interval_scale", [ends[0], ends[1], n], a.scale(n)? => out => [out.lo, out.hi]);
        vector!(v, "interval_divide", [ends[0], ends[1], n], a.divide_integer(n)? => out => [out.lo, out.hi]);
        vector!(v, "interval_widen", [ends[0], ends[1], n], a.widen(n)? => out => [out.lo, out.hi]);
        vector!(v, "interval_ln", [a.lo, a.hi], a.ln()? => out => [out.lo, out.hi]);
        vector!(v, "interval_sqrt", [a.lo, a.hi], a.sqrt()? => out => [out.lo, out.hi]);
        // Exponents within the range the program uses, about e^44 either way.
        let (point, width) = (v.signed(62), v.small(56));
        for e in [
            a,
            Interval {
                lo: point,
                hi: point + i128::from(width),
            },
        ] {
            vector!(v, "interval_exp", [e.lo, e.hi], e.exp()? => out => [out.lo, out.hi]);
        }
    }
}

/// A valid interval: a point, a narrow one, or one with free ends.
fn operand(v: &mut Vectors) -> Interval {
    let bits = v.pick(&[57, 64, 90, 127]);
    let (x, y) = (v.signed(bits), v.signed(bits));
    let narrow = x.saturating_add(v.int(40) as i128);
    let special = v.pick(&[(0, 0), (ONE, ONE), (0, ONE), (x, x)]);
    let (lo, hi) = v.pick(&[(x.min(y), x.max(y)), (x, narrow), special]);
    Interval { lo, hi }
}

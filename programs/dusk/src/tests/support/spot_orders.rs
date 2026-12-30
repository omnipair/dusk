// Counterfactual replay. Clock time schedules buyers only. Each market
// keeps its own fixed opening token scales, including in the spot subset.
#[derive(Clone, Copy)]
struct Order {
    ms: u64,
    slot: u64,
    side: usize,
    gross: u64,
}

fn orders(prefix: &str, spot_only: bool, depth: u64) -> Vec<Order> {
    // The initial LiquidityAdded event in each market, before the first swap.
    let anchor = match prefix {
        "GWrm" => [729_927_000, 100_000_000],
        "Bruf" => [206_886_115_500_000_000, 413_772_231],
        "HyDX" => [83_052_231_500_000_000, 166_104_463],
        _ => panic!("missing opening reserves"),
    };
    let mut last = 0;
    let mut orders = vec![];
    for row in include_str!("../support/historical_swaps.csv").lines().skip(1) {
        let fields: Vec<_> = row.split(',').collect();
        assert_eq!(fields.len(), 14);
        if !fields[0].starts_with(prefix) {
            continue;
        }
        let read = |n: usize| fields[n].parse::<u64>().unwrap();
        let ms = read(1);
        assert!(ms > last);
        let side = read(4) as usize;
        last = ms;
        if spot_only && fields[3] != "Spot" {
            continue;
        }
        let gross = share(read(5), RESERVE, anchor[side] * depth);
        assert!(gross > 0);
        orders.push(Order {
            ms,
            slot: read(2),
            side,
            gross,
        });
    }
    orders
}

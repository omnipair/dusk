# Replay only public swap fields. Pin the deployment and snapshot, excluding actors.
$ErrorActionPreference = 'Stop'
$api = 'https://api.dusk.omnipair.fi/api/dusk/v1'
$markets = [ordered]@{
    'GWrmPqBcmBgX3fcE3GPA6xgCUP3Cbd4DRvXHyfwu1795' = 148
    'Bruf5jNidVgj6PffZjQFDj31qhNPs5fBT39kt6Thww7V' = 87
    'HyDXX2Yd4PQZjNizJthhhw9a4zMhwTAjkr3gcyr7mmG9' = 1
}
$lines = [Collections.Generic.List[string]]::new()
$lines.Add('market,time_ms,slot,origin,side,amount_in,amount_out,start_price_nad,base_live,quote_live,gap,matched,bonus,signature')
foreach ($market in $markets.Keys) {
    $items = @()
    do {
        $url = "$api/markets/$market/events?events=SwapExecuted&limit=100&offset=$($items.Count)&until=2026-12-23T00:00:00Z"
        $r = Invoke-RestMethod -Uri $url -TimeoutSec 30
        if (!$r.success -or $r.deployment.network -ne 'mainnet-beta' -or
            $r.deployment.programId -ne 'DuskWhswJYrzABDn8GqQD191X9RobRi5jhgGntXEdnKj' -or
            $r.data.pagination.total -ne $markets[$market] -or !$r.data.events.Count) {
            throw "Unexpected deployment or event count for $market"
        }
        $items += $r.data.events
    } while ($items.Count -lt $markets[$market])
    [array]::Reverse($items)
    $url = "$api/markets/$market/events?events=LiquidityAdded&limit=100&until=2026-12-23T00:00:00Z"
    $liquidity = (Invoke-RestMethod -Uri $url -TimeoutSec 30).data
    $first = $liquidity.events[-1]
    if ($liquidity.pagination.total -ne $liquidity.events.Count -or [long]$first.slot -ge [long]$items[0].slot) {
        throw 'Opening liquidity missing or truncated'
    }
    $url = "$api/markets/$market/events?events=HlpFlashSettled&limit=1&until=2026-12-23T00:00:00Z"
    $rescues = (Invoke-RestMethod -Uri $url -TimeoutSec 30).data.pagination.total
    Write-Output "$market opened with $($first.payload.base_live_reserve) / $($first.payload.quote_live_reserve) atoms at slot $($first.slot), $rescues indexed flash settlements"
    $slot = 0
    foreach ($e in $items) {
        if ($e.market -ne $market -or $e.eventName -ne 'SwapExecuted' -or [long]$e.slot -lt $slot) {
            throw "Unexpected event order or identity for $market"
        }
        $slot = [long]$e.slot
        $p = $e.payload
        $row = @($market, ([DateTimeOffset]$e.time).ToUnixTimeMilliseconds(), $slot, $p.origin.variant,
            $p.asset_in_side, $p.amount_in, $p.amount_out, $p.start_price_nad, $p.base_live_reserve,
            $p.quote_live_reserve, $p.hlp_recovery_funding_gap, $p.hlp_recovery_matched_input,
            $p.hlp_recovery_bonus_output, $e.signature) -join ','
        if ($row.Contains(',,') -or $row.Split(',').Count -ne 14) { throw 'Missing field' }
        $lines.Add($row)
    }
}
$path = Join-Path $PSScriptRoot '../../programs/dusk/src/tests/support/historical_swaps.csv'
[IO.File]::WriteAllText($path, ($lines -join [char]10) + [char]10, [Text.UTF8Encoding]::new($false))

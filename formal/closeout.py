"""Offline verification evidence. Run from the repository root after the local checks.

'collect' writes a candidate, never updates the reviewed expectations. 'check'
also enforces exact comparison coverage and refusal/panic fingerprints. 'release'
additionally requires a clean tree and no open acceptance decisions or failed suites.
"""
import argparse
import csv
from collections import Counter, defaultdict
import hashlib
import json
from pathlib import Path
import re
import subprocess

from invariants import verify as verify_claim_names
from settlement_counts import replay as settlement_replay

ROOT = Path(__file__).resolve().parents[1]
HERE = ROOT / 'formal'
MODEL = HERE / 'lean'
REGISTRY = HERE / 'closeout-baseline.json'
V12_REGISTRY = HERE / 'closeout-v12.json'
FILES = {'limb.txt', 'fee_math.txt', 'divergence.txt'}
REASONS = {
    'retention_target': 'machine range', 'reference': 'machine range',
    'hlp_exit': 'machine range', 'hedge': 'machine range', 'entry_limit': 'machine range',
    'kept_point': 'machine range', 'interest_split': 'machine range',
    'solve': 'iteration ceiling', 'delta': 'signed interval range',
    'terminal_flash': 'TF1 cash requirement review',
    'position_trade': 'F9 review', 'guided_reshape': 'guided rounding or domain review',
    'recovery_settled': 'F9 ordinary inventory review',
}
INVENTORY = 'invX invY invSupply invBase invQuote baseLeg quoteLeg mask xPlus xMinus yPlus yMinus'
BOOK = 'bookX bookY bookSupply bookBase bookQuote debtY debtX bookMark bookMask bookBy bookQx'
FIELDS = {
    'guided_reshape': (
        'amplification core fade center x y whole ordinary tail layers seenTail seenSupply observed average admission last slot half reference lambda cap',
        'newTail newSupply newObserved newAverage newAdmission',
        'Rebuild the curve and certify the new mark before refreshing depth. Oracle configuration is an input.'),
    'position_trade': (
        'code n1 n2 n3 n4 n5 n6 '
        'indexIn liveIn cashIn isoIn isoPIn fixIn fixPIn fundIn credIn unpaidIn pendIn fracIn legIn '
        'indexOut liveOut cashOut isoOut isoPOut fixOut fixPOut fundOut credOut unpaidOut pendOut fracOut legOut '
        'markup bucket paid out gross onInput retained claimable roundIn roundOut '
        'paidIn newIn leftIn paidOut newOut leftOut fresh ' + INVENTORY + ' ' + BOOK,
        'liveIn cashIn isoIn isoPIn fixIn fixPIn fundIn credIn unpaidIn pendIn fracIn legIn '
        'liveOut cashOut isoOut isoPOut fixOut fixPOut fundOut credOut unpaidOut pendOut fracOut legOut '
        'bucketChange lost protocolLost feeCustody',
        'Ledger movement conditioned on quote and hLP fields. Actual or planned hedge data is supplied by Rust. '
        'The fresh flag is provenance only. Numeric snapshots precede the loss inventory and rebuild checks.'),
    'terminal_survivor': (
        'oldWipe newWipe fitsBook cash reserve closed supply remaining unit left shares leg frozen exempt anchor',
        'route pending targetClaim ordinary remainingExemption bucketAnchor retired residualAfterRebuild',
        'Model uses original cash and target principal, plus post-waterfall observations. '
        'The integrated book and distress freeze remain Rust inputs.'),
    'terminal_close': (
        'unitTarget unitBorrowed price debt principal target borrowed sale heldTarget heldBorrowed '
        'cash rate live receipts toProtocol protocolLost cashTarget',
        'usedTarget usedBorrowed value interestPaid interestLost bounty socialized holdersBorrowed '
        'holdersTarget protocolBorrowed protocolTarget',
        'Waterfall through the loss rebase. Protocol split and recovery quote are observed.'),
    'terminal_flash': (
        'unitTarget unitBorrowed price debt principal borrowed credit heldTarget heldBorrowed cash live receipts toProtocol',
        'principalPaid interestPaid principalLost interestLost surplus credited forfeited',
        'Checks the pre-payment cash guard and surplus allocation.'),
    'recovery_settled': (
        'isolated shares principal index held owed burned collateral debit recovery exposure ' + INVENTORY,
        'principalPaid interestPaid principalLost interestLost remainingShares remainingPrincipal remainingCollateral totalShares totalPrincipal exposureAfter',
        'Debt settlement and first loss inventory. Generated inputs can bypass quote eligibility.'),
    'admission_v2': (
        'collateral exposure debt required feeRate feeCap closeout average directional unit debtUnit '
        'admitted settlement scaledWhole wholeOut scaledOthers othersOut',
        'closeout', 'separate transfer credits and admission rules. Rust supplies prices, depths, closeout and sale quotes'),
    'withdraw_liquidity_v2': (
        'base quote supply shares cashBase cashQuote baseCredit quoteCredit',
        'baseOut quoteOut supply base quote', 'withdrawal from a pool whose live reserves are principal plus credits'),
    'seed_compound_v2': (
        'price unitBase unitQuote base quote supply waitingBase waitingQuote b q backing receipts permanent '
        'generation average initialized',
        'basePaid quotePaid minted supply baseLeft quoteLeft backing receipts permanent',
        'compound using observed price, reserves and initialization flag'),
    'rescue_v2': (
        'claim borrowed debt exempt rounding live frozen atom pay reference price least feeRate feeCap '
        'pendingRate pendingCap otherRate otherCap direction baseEMA quoteEMA baseDirectional quoteDirectional',
        'debit received payment credit discount referenceEquity equity',
        'frozen price band and partial rescue. Rust supplies risk snapshot, claims, prices and minimum payment'),
    'rescue_settled_v2': (
        'claim opposite debtShares debtIndex exempt rounding underlying frozen atom payAtom ema live cash protocol '
        'feeRate feeCap pendingRate pendingCap direction baseReserve quoteReserve supply baseIndex quoteIndex mark mask '
        'baseShares baseDebt basePrincipal baseFunded baseReceipts basePrincipalSupply '
        'quoteShares quoteDebt quotePrincipal quoteFunded quoteReceipts quotePrincipalSupply',
        'debit received gross credit discount nav resumed removed paid baseEquity quoteEquity baseBook quoteBook '
        'ownBase ownQuote baseShares quoteShares baseDebtShares baseDebt quoteDebtShares quoteDebt '
        'baseLeftover quoteLeftover baseReserve quoteReserve',
        'quote and settlement across two snapshots. Risk observations, protocol share, rounding and mark supplied'),
    'entry_v2': (
        'direction mark unit otherUnit precision deposit bucket reserve rounding leftover live supply baseFee quoteFee '
        'ownBefore otherBefore totalBefore sharesBefore debtBefore indexBefore '
        'ownAfter otherAfter totalAfter sharesAfter debtAfter indexAfter',
        'premium backing navBefore navAfter fees minted',
        'two-snapshot valuation and mint. Observed post-balances, rounding and leftover supplied'),
}


def git(*args):
    return subprocess.check_output(['git', *args], cwd=ROOT, text=True).strip()


def digest(data):
    return hashlib.sha256(data).hexdigest()


def save(path, obj):
    path.write_text(json.dumps(obj, sort_keys=True, indent=2) + '\n', encoding='utf-8')


def fingerprint(rows):
    return {'count': len(rows), 'sha256': digest('\n'.join(sorted(rows)).encode())}


def scan(work, *, historical=None):
    inputs = defaultdict(set)
    outputs = defaultdict(set)
    counts = Counter()
    panics, files = defaultdict(list), {}
    for seed in range(1, 5):
        for f in sorted((work / f'seed{seed}').glob('*.txt')):
            ident = f'{f.parent.name}/{f.name}'
            h = hashlib.sha256()
            with f.open('rb') as file:
                for raw in file:
                    h.update(raw)
                    row = raw.decode().strip()
                    call, result = row.split(' = ')
                    name, *args = call.split()
                    inputs[name].add(len(args))
                    counts[ident, name] += 1
                    if result == 'panic':
                        panics[name].append(ident + ' ' + row)
                    elif result != 'err':
                        outputs[name].add(len(result.split()))
            files[ident] = h.hexdigest()
    if not counts:
        raise ValueError('No vectors')
    if historical is not None:
        if digest(historical) != '5787e179384c8b9e9ba57f40a64926d5235b48ec63f971bd524ad730e84240e4':
            raise ValueError('unrecognized historical schema')
        frozen = json.loads(historical)
        schemas = {name: [sorted(inputs[name]),sorted(outputs[name])] for name in inputs}
        if schemas != frozen['families'] or digest(json.dumps(files, sort_keys=True).encode()) != frozen['corpus_sha256']:
            raise ValueError('historical schema or input drift')
        return counts, panics, files, {}
    inventory = {}
    # Recover positional names from explicit Lean list patterns. This is syntax
    # evidence only. Neither a name nor an underscore proves semantic dependence.
    patterns = defaultdict(dict)
    for model in ('Differential.lean', 'DifferentialNew.lean'):
        source = (MODEL / model).read_text(encoding='utf-8')
        for family, body in re.findall(r'\| "(\w+)", \[([^\[\]]*)\]\s*=>',source):
            names = [field.strip() for field in body.split(',') if field.strip()]
            if names and all(re.fullmatch(r"[A-Za-z_][\w']*", name) for name in names):
                patterns[family][len(names)] = names
    for name in sorted(inputs):
        item = dict(inputs=sorted(inputs[name]), outputs=sorted(outputs[name]),
                    scope='helper or composition, field provenance requires review')
        item['patterns'] = {str(n):patterns[name][n] for n in inputs[name] if n in patterns[name]}
        item['ignored_by_name'] = sorted({v for fields in item['patterns'].values() for v in fields if v.startswith('_')})
        if name in FIELDS:
            args, out, scope = FIELDS[name]
            if inputs[name] != {len(args.split())} or outputs[name] != {len(out.split())}:
                raise ValueError(f'{name} schema drift')
            item.update(scope=scope, arguments=args.split(), results=out.split())
            # This classification describes the recorder boundary. A risk or
            # mark observation computed in Rust remains a trust assumption.
            categories = {}
            for key in item['arguments']:
                role = 'original state'
                if name in {'position_trade','recovery_settled'} and key in (INVENTORY + ' ' + BOOK).split():
                    role = 'observed loss checkpoint'
                elif name == 'position_trade':
                    if key in {'code','n1','n2','n3','n4','n5','n6'}:
                        role = 'policy parameter'
                    elif key in {'paid','out','gross','onInput','retained','claimable','roundIn','roundOut'}:
                        role = 'Rust quote'
                    elif key in {'paidIn','newIn','leftIn','paidOut','newOut','leftOut','fresh'}:
                        role = 'observed or planned hedge'
                elif name == 'terminal_survivor':
                    if key in {'newWipe','fitsBook','remaining','left','shares','leg','frozen','exempt','anchor'}:
                        role = 'observed post-waterfall state'
                    elif key == 'unit':
                        role = 'environment'
                elif name in {'terminal_close','terminal_flash'}:
                    if key in {'price','debt','target','borrowed','sale','toProtocol','protocolLost'}:
                        role = 'Rust intermediate'
                    elif key == 'credit':
                        role = 'fixture payment'
                    elif key in {'unitTarget','unitBorrowed','rate'}:
                        role = 'environment'
                elif name == 'recovery_settled' and key in {'burned','debit','recovery'}:
                    role = 'fixture input'
                elif name == 'entry_v2':
                    if key.endswith('After') or key in {'baseFee','quoteFee'}:
                        role = 'observed post-state'
                    if key in {'precision','bucket','reserve','rounding','leftover','mark'}:
                        role = 'Rust intermediate'
                elif name == 'admission_v2' and key in {'debt', 'closeout', 'average', 'directional', 'unit',
                        'debtUnit', 'admitted', 'settlement', 'scaledWhole', 'wholeOut', 'scaledOthers', 'othersOut'}:
                    role = 'Rust intermediate'
                elif name == 'withdraw_liquidity_v2' and key == 'shares':
                    role = 'instruction input'
                elif name in {'withdraw_liquidity_v2', 'seed_compound_v2'} and key in {
                        'price', 'unitBase', 'unitQuote', 'base', 'quote'}:
                    role = 'Rust intermediate'
                elif name == 'rescue_v2' and key in {'borrowed', 'debt', 'reference', 'price', 'least', 'baseEMA',
                        'quoteEMA', 'baseDirectional', 'quoteDirectional', 'atom', 'pay'}:
                    role = 'Rust intermediate'
                elif key in {'claim','opposite','rounding','underlying','protocol','live','mark'}:
                    role = 'Rust intermediate'
                elif key in {'feeRate','feeCap','pendingRate','pendingCap','otherRate','otherCap','ema'}:
                    role = 'environment'
                if key in {'direction','deposit'}:
                    role = 'instruction input'
                categories[key] = role
            item['provenance'] = categories
        if name == 'solve':
            item['scope'] = 'Search from the configured curve, reserves, input, direction, required delta and output quantum. Recorded candidate suffix is checked after search.'
        inventory[name] = item
    return counts, panics, files, inventory


def differential(work, counts):
    seen, failures, refuses, totals = Counter(), [], defaultdict(list), defaultdict(Counter)
    first = {}
    for log in ('final-diff.log', 'final-diffnew.log'):
        ident = None
        for line in (work / log).read_text(encoding='utf-8').splitlines():
            if line.startswith('== '):
                f = line[3:].replace('\\', '/').split('/')
                ident = '/'.join(f[-2:])
                if (f[-1] in FILES) != (log == 'final-diffnew.log'):
                    raise ValueError(f'wrong comparator {ident}')
                continue
            if line.startswith('rejected by the program only: '):
                row = line.split(': ', 1)[1]
                name = row.split()[0]
                if not row.endswith(' = err') or name not in REASONS:
                    raise ValueError(f'unclassified rejection or panic {name}')
                refuses[name].append(f'{ident} {row}')
                continue
            if line.startswith('note:') or not line.strip():
                continue
            matched = re.fullmatch(r'(\w+): (\d+) equal(.*)', line)
            if not matched or not ident or 'DIFFERENT' in line or 'skipped' in line:
                failures.append(line[:110])
                continue
            name, equal, tail = matched.groups()
            stats = Counter(equal=int(equal))
            for title, field in [('rejected by both','both'), ('rejected by the program only','rust_only'),
                                 ('equal but outside','outside')]:
                m = re.search(r'(\d+) ' + title, tail)
                if m:
                    stats[field] += int(m[1])
            seen[ident, name] += sum(stats.values())
            key = ident.split('/')[0] + ('-extra' if log == 'final-diffnew.log' else '')
            totals[key].update(stats)
            first.setdefault((ident, name), stats['rust_only'])
    if failures or seen != counts:
        raise ValueError(f'unmatched or missing comparisons {failures[:3]} {list((counts-seen).items())[:3]}')
    actual = Counter((r.split()[0], name) for name, rows in refuses.items() for r in rows)
    if actual != Counter(first):
        raise ValueError('missing rejection details, pass --all to Differential.lean')
    return totals, refuses


def trade_errors(work):
    """Bind each refusal to its original error without including host paths."""
    fingerprints = {}
    for file in sorted(work.glob('seed[1-4]/positions.txt')):
        lines = {n for n, row in enumerate(file.read_text().splitlines(), 1)
                 if row.startswith('position_trade ') and row.endswith(' = err')}
        entries = []
        for row in file.with_name('trade-errors.tsv').read_text().splitlines():
            number, detail = row.split('\t', 1)
            error = re.search(r'error_name: "(\w+)", error_code_number: (\d+)', detail)
            if not error or int(number) not in lines:
                raise ValueError(f'bad trade error at {file}:{number}')
            lines.remove(int(number))
            entries.append(f'{number} {error[1]} {error[2]}')
        if lines:
            raise ValueError(f'missing trade errors for {file}: {sorted(lines)}')
        fingerprints[file.parent.name] = fingerprint(entries)
    return fingerprints


# Direct successes only. A bundled wallet delta cannot be attributed
# to one component instruction.
DIRECT_ROUTES = {
    "add_liquidity": {"LiquidityAdded"},
    "remove_liquidity": {"LiquidityRemoved"},
    "deposit_single_sided": {"HlpOpened"},
    "withdraw_single_sided": {"HlpClosed", "OrphanedHlpClosed"},
}
DIRECT_COUNTS = {"LiquidityAdded": 304, "LiquidityRemoved": 22, "HlpOpened": 245,
                 "HlpClosed": 19, "OrphanedHlpClosed": 1}
GUIDED_EXIT_TEST = "reconciles oracle-guided hLP withdrawals and transfer fees in both directions"


def liquidity_evidence(frames):
    checked, fees, funding = Counter(), Counter(), Counter()
    for row in frames["records"]:
        ops = row["ops"]
        record = row.get("liquidity")
        if row["simulated"] or row["failed"] or len(ops) != 1 or ops[0] not in DIRECT_ROUTES:
            if record is not None:
                raise ValueError("liquidity evidence assigned to the wrong transaction")
            continue
        if (not record or record.get("name") not in DIRECT_ROUTES[ops[0]]
                or record.get("problems") != []):
            raise ValueError("missing or inconsistent liquidity evidence for " + ops[0])
        name = record["name"]
        checked[name] += 1
        if name == "OrphanedHlpClosed":
            if record.get("orphan") is not True:
                raise ValueError("missing orphan closure checks")
        else:
            sides = ("both",) if name.startswith("Liquidity") else ("base", "quote")
            if record.get("side") not in sides or type(record.get("fee")) is not bool:
                raise ValueError("missing transfer details")
            if record["fee"]:
                fees[name] += 1
            if name in ("HlpOpened", "HlpClosed"):
                basis = record.get("funding")
                guided = "guidedDeposit" if name == "HlpOpened" else "guidedRelease"
                if basis not in ("native", guided):
                    raise ValueError("missing or inconsistent funding calculation")
                if basis == "guidedRelease" and not record["fee"]:
                    raise ValueError("missing fee-bearing guided release")
                funding[basis + "_" + record["side"]] += 1
    if funding != {"native_base": 134, "native_quote": 80,
                   "guidedDeposit_base": 26, "guidedDeposit_quote": 22,
                   "guidedRelease_base": 1, "guidedRelease_quote": 1}:
        raise ValueError("unexpected funding coverage")
    if checked != DIRECT_COUNTS or fees != {"LiquidityAdded": 39, "HlpOpened": 40, "HlpClosed": 2}:
        raise ValueError("unexpected liquidity coverage")
    return {"checked": dict(checked), "with_transfer_fee": dict(fees), "funding": dict(funding)}


def matrix(work, *, binary=None):
    frames = json.loads((work / 'frames.json').read_text())
    if frames['violations'] or not frames['rollback'] or not frames['neutral']:
        raise ValueError('missing or failed transaction evidence')
    if frames['transactions'] != sum(not row['simulated'] for row in frames['records']):
        raise ValueError('incomplete transaction record')
    if binary is None:
        binary = ROOT / 'target/deploy/dusk.so'
    if frames['binary'] != digest(binary.read_bytes()):
        raise ValueError('LiteSVM binary changed')
    rows = {}
    for line in (ROOT / 'docs/PRICE_INTEGRITY.md').read_text(encoding='utf-8').splitlines():
        if not re.match(r'^\| \d', line):
            continue
        cells = [c.strip() for c in line.split('|')]
        if len(cells) < 10:
            continue
        for op in cells[2].replace('create/update/close_leverage_delegation',
                'create_leverage_delegation, update_leverage_delegation, close_leverage_delegation').split(', '):
            rows[op.split(' ')[0]] = dict(frame=cells[4], transition=cells[3], effect=cells[5],
                reference=cells[9], success=0, refused_transaction=0, bundled=0, checked_rollback=0,
                simulated_success=0, simulated_failure=0, bundled_success=0)
    names = re.findall(r'^\s*pub fn (\w+)', (ROOT / 'programs/dusk/src/lib.rs').read_text(), re.M)
    legacy = names[names.index('freeze_legacy_market'):]
    for op in legacy:
        rows[op] = dict(rows['legacy'], scope='legacy-retirement only')
    for op in ('init_futarchy_authority', 'update_futarchy_authority', 'update_protocol_auction_config',
               'update_protocol_auction_recipients', 'update_protocol_revenue', 'update_revenue_recipients'):
        rows[op] = dict(rows['configure_protocol_auction'])
    missing = set(names) - set(rows)
    if missing:
        raise ValueError(f'classify new handlers {sorted(missing)}')
    for tx in frames['records']:
        for op in tx['ops']:
            row = rows[op]
            if tx.get('simulated'):
                row['simulated_failure' if tx['failed'] else 'simulated_success'] += 1
            elif len(tx['ops']) > 1:
                if not tx['failed']:
                    row['bundled_success'] += 1
                row['bundled'] += 1
            elif tx['failed']:
                row['refused_transaction'] += 1
                row['checked_rollback'] += len(tx['markets'])
            else:
                row['success'] += 1
    return {op: rows[op] for op in names}


def decision_evidence(work, corpus, rows, totals):
    report = json.loads((work/'decisions.json').read_bytes())
    expected = {'iteration exhaustion':23, 'last-round success':8, 'uncertified positive mark':11,
                'ordinary inventory':4, 'frozen inventory':1, 'negative ordinary book':2, 'surplus exceeds cash':9}
    if report['corpus'] != corpus or report['original'] != '288a4db6c218e01b9475b6af678b7baafbacbb61db897c5acee060576fe99fcc':
        raise ValueError('decision review is for a different corpus')
    if (report['rows'] != rows or report['rust_only'] != 0 or report['compared'] != sum(totals.values(),Counter())
            or report['reasons'] != expected or report['unchanged_files'] != 116
            or sorted(report['augmented_files']) != [f'seed{i}/{f}.txt' for i in range(1,5)
                                                       for f in ('center','op_gamm','positions','terminal')]):
        raise ValueError('decision review coverage changed')
    for name, key in [('decisions.csv','cases'), ('decision-controls.txt','trace')]:
        if digest((work/name).read_bytes()) != report[key]:
            raise ValueError('stale decision evidence: ' + name)
    with (work/'decisions.csv').open(encoding='utf8',newline='') as f:
        evidence = list(csv.DictReader(f))
    labels = [l[8:] for l in (work/'decision-controls.log').read_text(encoding='utf8').splitlines()
              if l.startswith('checked ')]
    if (len(set((r['file'],r['line']) for r in evidence)) != 58 or Counter(labels) != expected
            or [r['reason'] for r in evidence] != labels
            or any(r['previous'] != ('success' if r['reason']=='last-round success' else 'Rust only')
                   for r in evidence)
            or len((work/'decision-controls.txt').read_bytes().splitlines()) != 58):
        raise ValueError('expected all 50 prior refusals and 8 final-round successes')
    return digest((work/'decisions.json').read_bytes())


def price_passed(log, mode, seed):
    """Only verified gross and equal-net runs can serve as release evidence."""
    if mode not in ('verified', 'net') or seed not in range(1,7) or not log.is_file():
        return False
    output = log.read_text(encoding='utf-8')
    run = re.findall(r'PI_RUN mode=(\w+) seed=(\d+) cases=(\d+)', output)
    if run != [(mode,str(seed),'120')] or 'FAILED' in output or output.count('test result:') != 1:
        return False
    # Require both approved attribution paths to run on their regression seeds.
    # No seed number is consulted by the Rust acceptance predicate.
    expected = {1: ['fee floors'], 2: ['settlement']}.get(seed, []) if mode == 'verified' else []
    controls = re.findall(r'VERIFIED (fee floors|settlement), 3 controls passed:', output)
    return (controls == expected and output.count('VERIFIED ') == len(controls)
            and 'DIAGNOSTIC' not in output
            and bool(re.search(r'test result: ok\. 41 passed; 0 failed; 0 ignored;', output)))


BOUNDARY_MARKERS = (
    'FV_PREFIX [60, 144, 24, 60] rates=576',
    'FV_DEPTH 18 4', 'FV_FUNDING 240', 'FV_FEES 384',
)


def kani_changes_since_run(root, inputs):
    """Account for newly added Rust files as well as edits and deletions."""
    present = {src.relative_to(root).as_posix() for src in (root / 'programs').rglob('*.rs')
               if 'target' not in src.relative_to(root).parts}
    changed = {name for name, expected in inputs.items()
               if not (root / name).is_file() or digest((root / name).read_bytes()) != expected}
    return sorted(changed | (present - inputs.keys()))


def kani_evidence(work, root=ROOT):
    """Check the individual proofs as well as Kani's final count."""
    folder = root / "programs/dusk/src/tests/kani"
    expected = []
    for source in sorted(folder.glob("*.rs")):
        text = source.read_text(encoding="utf-8")
        names = re.findall(r"dusk_proof!\s*\{[^{}]*?\bfn\s+(\w+)\s*\(", text)
        if len(names) != text.count("dusk_proof!"):
            raise ValueError(f"unrecognized Kani proof declaration in {source.name}")
        expected.extend(names)
    if not expected or len(expected) != len(set(expected)):
        raise ValueError("missing or ambiguous Kani proof declarations")
    log = (work / "kani.log").read_text(encoding="utf-8")
    started = re.findall(r"^(?:Thread \d+: )?Checking harness (?:\w+::)*(\w+)\.\.\.$", log, re.M)
    n = len(expected)
    summary = f"Complete - {n} successfully verified harnesses, 0 failures, {n} total."
    if (Counter(started) != Counter(expected) or log.count("Manual Harness Summary:") != 1
            or not log.rstrip().endswith(summary)):
        raise ValueError("incomplete Kani log or unexpected harness list")
    rows = (work / "kani.tsv").read_text(encoding="utf-8").splitlines()
    results = [line.split("\t") for line in rows]
    if (any(len(row) != 3 or row[1] != "verified" for row in results)
            or Counter(row[0] for row in results) != Counter(expected)):
        raise ValueError("incomplete, duplicate or unverified Kani results")
    return n


def boundary_evidence(work):
    """Require observable comparisons, including both sides of each prefix decision."""
    path = work / 'rounding-boundaries.log'
    output = path.read_text(encoding='utf-8')
    if (any(output.count(m) != 1 for m in BOUNDARY_MARKERS)
            or output.count('test result:') != 1
            or 'test result: ok. 4 passed; 0 failed; 0 ignored;' not in output):
        raise ValueError('missing or incomplete rounding boundary runs')
    return digest(path.read_bytes())


SHARE_MARKERS = (
    'FV_RESET 6', 'FV_BASIS [288, 18, 972, 864]',
    'FV_MOVE [84, 204, 8, 24, 576, 288, 12]', 'FV_SLOT [576, 576, 576]',
)


def host_share_evidence(work):
    output = (work/'share-replay.log').read_text(encoding='utf-8')
    rows = [row[row.index('FV_'):].strip() for row in output.splitlines() if 'FV_' in row]
    if (sorted(rows) != sorted(SHARE_MARKERS) or output.count('test result:') != 1 or
            'test result: ok. 4 passed; 0 failed; 0 ignored;' not in output):
        raise ValueError('incomplete share replay')
    return digest((work/'share-replay.log').read_bytes())


def share_evidence(work, *, emulator=None):
    host_share_evidence(work)
    mocha = ((emulator or work)/'mocha.log').read_text(encoding='utf-8')
    payouts = [row.strip() for row in mocha.splitlines() if 'FV_PAYOUT' in row]
    expected = [f'FV_PAYOUT {seed} {2 if seed == 225 else 90}' for seed in range(223,228)]
    if (sorted(payouts) != expected or re.findall(r'(?m)^\s*(\d+) passing\b', mocha) != ['231']
            or mocha.count(GUIDED_EXIT_TEST) != 1
            or re.search(r'(?m)^\s*\d+ failing\b', mocha)):
        raise ValueError('incomplete per-mint payout replay')
    return True


def price_evidence(work):
    results = {}
    for seed in range(1,7):
        for mode in ('verified','net'):
            name = f'pi-{mode}-{seed}.log'
            if not price_passed(work/name,mode,seed):
                raise ValueError(f'missing or failed price run {mode}/{seed}')
            results[name] = digest((work/name).read_bytes())
        # The diagnostic may fail an assertion. Absence or a crashed test
        # binary is not a completed diagnostic.
        name = f'pi-strict-{seed}.log'
        output = (work/name).read_text(encoding='utf8')
        result = re.search(r'test result: (ok|FAILED)\. (\d+) passed; (\d+) failed; 0 ignored;', output)
        if (f'PI_RUN mode=strict seed={seed} cases=120' not in output
                or output.count('PI_RUN ') != 1 or 'VERIFIED ' in output
                or output.count('test result:') != 1
                or not result or int(result[2]) + int(result[3]) != 41
                or (result[1] == 'ok') != (int(result[3]) == 0)):
            raise ValueError(f'incomplete strict diagnostic for seed {seed}')
        results[name] = digest((work/name).read_bytes())
    return results


def expected_spec(previous, update):
    """Preserve every original constraint outside the four reviewed changes."""
    fields = {"source_sha256", "decision_sha256", "corpus_sha256", "seed_counts"}
    if set(update) != fields or update["seed_counts"] != dict(previous["seed_counts"],
                                                             seed1=previous["seed_counts"]["seed1"] + 47):
        raise ValueError("unexpected V12 baseline changes")
    return {**previous, **update}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('mode', choices=['collect', 'check', 'release'])
    parser.add_argument('--work', type=Path, default=ROOT / 'target/fv')
    parser.add_argument('--previous', type=Path, help='V12 only: compare with the prior reviewed corpus')
    args = parser.parse_args()
    work = args.work.resolve()
    if args.previous and args.previous.resolve() == work:
        parser.error('keep the previous evidence separate from the candidate')
    counts, panics, files, inventory = scan(work)
    totals, refuses = differential(work, counts)
    prices = price_evidence(work)
    if prices != json.loads((work/'price-evidence.json').read_bytes()):
        raise ValueError('price evidence did not match the last run')
    boundary_evidence(work)
    share_evidence(work)
    plans = settlement_replay(work, v12=args.previous is not None)
    save(work / 'settlement-counts.json', plans)
    print('Open plan comparisons above the rounding allowance:',
          plans['debt_above_allowance'], 'debt-side,', plans['claim_above_allowance'], 'claim-side')
    coverage = matrix(work)
    claims = verify_claim_names()
    save(work / 'invariants.json', claims)
    kani_inputs = json.loads((work/'kani-files.json').read_bytes())
    if not kani_inputs or not any('/tests/kani/' in f for f in kani_inputs):
        raise ValueError('missing Kani source manifest')
    kani_changes = kani_changes_since_run(ROOT, kani_inputs)
    save(work / 'kani-source-diff.json', kani_changes)
    save(work / 'matrix.json', coverage)
    save(work / 'inventory.json', inventory)
    save(work / 'refusals.json', {k: {'review': REASONS[k], 'calls': v} for k,v in refuses.items()})
    # Bind the exact rejection set to the versioned comparison schema and
    # proof inputs. Compare names, arities and call counts for every seed.
    spec = dict(seed_counts={f'seed{n}':sum(v for (f,_),v in counts.items() if f.startswith(f'seed{n}/')) for n in range(1,5)},
                families={name:[i['inputs'], i['outputs']] for name,i in inventory.items()},
                files=sorted(files), trade_errors=trade_errors(work), panics={k:fingerprint(v) for k,v in panics.items()},
                refusals={k:{**fingerprint(v), 'review': REASONS[k]} for k,v in refuses.items()})
    source = sorted({*git('ls-files', 'programs', 'formal', 'Cargo.lock', 'Cargo.toml').splitlines(),
                     *git('ls-files','--others','--exclude-standard','formal','programs').splitlines()})
    extra = ('tests/v2-final-smoke.test.ts', 'scripts/check_one_use_helpers.js')
    hashes = {f:digest((ROOT/f).read_bytes()) for f in source + list(extra) if (ROOT/f).is_file()}
    # Pin the actual tested source, not just HEAD. Keep generated fingerprints
    # out of their own inputs and keep review data separate from release approval.
    tracked = {k:v for k,v in hashes.items() if k in extra or k.startswith(('programs/', 'formal/lean/', 'formal/z3/'))
               or k in ('Cargo.lock','Cargo.toml','formal/coverage.toml','formal/frames.cjs','formal/sensitivity.py',
                        'formal/closeout.py','formal/verify_local.py','formal/input_controls.py','formal/review_replay.py',
                        'formal/review_settlements.py','formal/test_closeout.py','formal/observations.py',
                        'formal/review_admission.py','formal/installed_books.py','formal/entry_entitlement.py',
                        'formal/settlement_counts.py','formal/refusal_audit.py','formal/invariants.py','formal/source.py','formal/coverage.py',
                        'formal/liquidity_frames.cjs','formal/review_integrated.py','formal/review_hedge.py','formal/test_review_hedge.py',
                        'formal/capture_swap_cost.py','formal/swap_cost.py','formal/test_swap_cost.py')}
    if args.previous:
        for key in ('formal/review_v12.py', 'formal/test_review_v12.py', 'formal/closeout-baseline.json'):
            tracked[key] = hashes[key]
    spec['source_sha256'] = digest(json.dumps(tracked, sort_keys=True).encode())
    spec['corpus_sha256'] = digest(json.dumps(files, sort_keys=True).encode())
    if args.previous:
        from review_v12 import reconcile
        spec['decision_sha256'] = reconcile(work, args.previous, files, counts, totals, inventory)
    else:
        spec['decision_sha256'] = decision_evidence(work, spec['corpus_sha256'], sum(counts.values()), totals)
    controls = json.loads((work / 'input-control.json').read_text())['detected']
    if len(set(controls)) != 22 or len(controls) != 22:
        raise ValueError('incomplete v2 input controls')
    spec['input_controls'] = sorted(controls)
    save(work / 'candidate.json', spec)
    log_paths = sorted(work.glob('*.log'))
    statuses = {f.name:digest(f.read_bytes()) for f in log_paths if f.name.startswith(
        ('final-diff','lake-final','audit','mocha','sensitivity','pi-verified-','pi-net-','pi-strict-','current-','kani','widths','sites',
         'coverage','round2-rust','input-control','decision-controls','refusal-audit','latest-','claims',
         'test_--locked','clippy-','fmt_','check_--locked','historical-19','controls-unit','sbf-','price-summary','rounding-boundaries','share-replay'))}
    save(work / 'evidence.json', dict(head=git('rev-parse','HEAD'), changes=git('status','--short'),
         vectors=files, trade_errors=spec['trade_errors'], sources=hashes, totals=totals, logs=statuses,
         invariants=claims, settlement_plans=plans, kani_changed_inputs=kani_changes,
         binaries={f.name:digest(f.read_bytes()) for f in (ROOT/'target/deploy').glob('*.so')}))
    print(json.dumps(totals, indent=2))
    print(len(inventory),'families,',sum(counts.values()),'rows,',sum(map(len,refuses.values())),'Rust-only refusals')
    print(len(coverage),'handlers,',sum(r['success'] > 0 for r in coverage.values()),'with standalone success')
    if args.mode == 'collect':
        return
    expected = json.loads(REGISTRY.read_bytes())
    if args.previous:
        expected = expected_spec(expected, json.loads(V12_REGISTRY.read_bytes()))
    if expected != spec:
        raise ValueError('Changed schemas, files, refusal cases or panics. Inspect candidate.json, do not auto-accept.')
    mutations = json.loads((work/'sensitivity.json').read_text())
    exercised = set(mutations['primary']) | set(mutations['extra'])
    if set(k for k, v in inventory.items() if v['outputs']) != exercised:
        raise ValueError('missing output sensitivity coverage')
    kani_evidence(work)
    for file, marker in [('audit.log', r'[1-9]\d* theorems checked'), ('lake-final.log', 'Build completed successfully'),
                         ('widths.log','0 failed'), ('sites.log','each with a proof or a reason'),
                         ('mocha.log', r'[1-9]\d* passing')]:
        if not re.search(marker, (work/file).read_text(encoding='utf-8')):
            raise ValueError(f'incomplete verification evidence {file}')
    if args.mode == 'release':
        liquidity_evidence(json.loads((work / 'frames.json').read_bytes()))
        blockers = []
        if refuses:
            blockers.append('open Rust-only refusals, including owner decisions')
        if kani_changes:
            blockers.append('Kani source changed since the recorded run')
        if git('status', '--porcelain'):
            blockers.append('uncommitted source')
        if blockers:
            raise SystemExit('Release checks incomplete: ' + ', '.join(blockers))


if __name__ == '__main__':
    main()

import { readdirSync, readFileSync, statSync } from "node:fs";
import path from "node:path";

const PROGRAM_ROOTS = [
  "programs/dusk/src",
  "programs/leverage_delegate/src",
  "programs/faucet/src",
];

function rustFiles(directory) {
  const files = [];
  for (const entry of readdirSync(directory)) {
    // The repository paths used for caller matching and exceptions use '/' on every OS.
    const fullPath = path.posix.join(directory, entry);
    if (statSync(fullPath).isDirectory()) {
      if (entry !== "tests" && entry !== "proptest-regressions") {
        files.push(...rustFiles(fullPath));
      }
    } else if (entry.endsWith(".rs")) {
      files.push(fullPath);
    }
  }
  return files;
}

function blankNonCode(source) {
  const output = [...source];
  let state = "code";
  let blockDepth = 0;
  let rawHashes = 0;

  for (let index = 0; index < source.length; index += 1) {
    const current = source[index];
    const next = source[index + 1];

    if (state === "line-comment") {
      if (current === "\n") state = "code";
      else output[index] = " ";
      continue;
    }
    if (state === "block-comment") {
      output[index] = current === "\n" ? "\n" : " ";
      if (current === "/" && next === "*") {
        output[index + 1] = " ";
        blockDepth += 1;
        index += 1;
      } else if (current === "*" && next === "/") {
        output[index + 1] = " ";
        blockDepth -= 1;
        index += 1;
        if (blockDepth === 0) state = "code";
      }
      continue;
    }
    if (state === "string" || state === "char") {
      output[index] = current === "\n" ? "\n" : " ";
      if (current === "\\") {
        if (index + 1 < source.length) output[index + 1] = " ";
        index += 1;
      } else if ((state === "string" && current === '"') || (state === "char" && current === "'")) {
        state = "code";
      }
      continue;
    }
    if (state === "raw-string") {
      output[index] = current === "\n" ? "\n" : " ";
      if (current === '"' && source.slice(index + 1, index + 1 + rawHashes) === "#".repeat(rawHashes)) {
        for (let offset = 1; offset <= rawHashes; offset += 1) output[index + offset] = " ";
        index += rawHashes;
        state = "code";
      }
      continue;
    }

    if (current === "/" && next === "/") {
      output[index] = output[index + 1] = " ";
      state = "line-comment";
      index += 1;
    } else if (current === "/" && next === "*") {
      output[index] = output[index + 1] = " ";
      state = "block-comment";
      blockDepth = 1;
      index += 1;
    } else if (current === '"') {
      output[index] = " ";
      state = "string";
    } else if (current === "r") {
      const rawMatch = source.slice(index).match(/^r(#+)?"/);
      if (rawMatch) {
        rawHashes = rawMatch[1]?.length ?? 0;
        for (let offset = 0; offset < rawMatch[0].length; offset += 1) output[index + offset] = " ";
        index += rawMatch[0].length - 1;
        state = "raw-string";
      }
    } else if (current === "'" && /['\\]/.test(source[index + 2] ?? "")) {
      output[index] = " ";
      state = "char";
    }
  }
  return output.join("");
}

function blankCfgTestFunctionsAndModules(source) {
  const output = [...source];
  const attribute = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/g;
  for (const match of source.matchAll(attribute)) {
    let cursor = match.index + match[0].length;
    while (/\s/.test(source[cursor] ?? "")) cursor += 1;
    while (source.startsWith("#[", cursor)) {
      const end = source.indexOf("]", cursor + 2);
      if (end < 0) break;
      cursor = end + 1;
      while (/\s/.test(source[cursor] ?? "")) cursor += 1;
    }
    const header = source.slice(cursor, cursor + 160);
    if (!/^(?:(?:pub(?:\([^)]*\))?|const|async|unsafe)\s+)*(?:fn|mod|impl)\b/.test(header)) continue;

    const open = source.indexOf("{", cursor);
    const semicolon = source.indexOf(";", cursor);
    let end;
    if (semicolon >= 0 && (open < 0 || semicolon < open)) {
      end = semicolon + 1;
    } else if (open >= 0) {
      let depth = 1;
      end = open + 1;
      while (end < source.length && depth > 0) {
        if (source[end] === "{") depth += 1;
        else if (source[end] === "}") depth -= 1;
        end += 1;
      }
    } else {
      continue;
    }
    for (let index = match.index; index < end; index += 1) {
      output[index] = source[index] === "\n" ? "\n" : " ";
    }
  }
  return output.join("");
}

const files = PROGRAM_ROOTS.flatMap(rustFiles).sort();
const originalSources = new Map(
  files.map((file) => [file, readFileSync(file, "utf8")])
);
const sources = new Map(
  [...originalSources].map(([file, source]) => [
    file,
    blankCfgTestFunctionsAndModules(blankNonCode(source)),
  ])
);

const architecturePlacementErrors = [];
for (const [file, source] of originalSources) {
  if (!file.startsWith("programs/dusk/src/")) continue;
  if (file.startsWith("programs/dusk/src/state/")) {
    const relativeStatePath = file.slice("programs/dusk/src/state/".length);
    if (relativeStatePath.includes("/")) {
      architecturePlacementErrors.push(
        `${file}: state is account-shaped; production state files must live directly under state/`
      );
    } else if (relativeStatePath !== "mod.rs") {
      const accountCount = [...blankNonCode(source).matchAll(/^\s*#\[account(?:\([^\]]*\))?\]/gm)].length;
      if (accountCount !== 1) {
        architecturePlacementErrors.push(
          `${file}: expected exactly one #[account] declaration, found ${accountCount}`
        );
      }
    }
  }
  if (file.includes("/state/market/transitions/")) {
    architecturePlacementErrors.push(
      `${file}: checked mutations belong to their owning domain, not a generic transitions module`
    );
  }
  if (/\bstate::market::transitions\b/.test(source)) {
    architecturePlacementErrors.push(
      `${file}: import the owning domain facade instead of transition internals`
    );
  }
  if (/\btrait\s+Transition\b/.test(blankNonCode(source))) {
    architecturePlacementErrors.push(
      `${file}: persistent lifecycles may use explicit statuses, but atomic operations must not use a generic Transition trait`
    );
  }
  if (
    /#\s*\[\s*cfg\s*\([^\]]*\bbenchmark\b[^\]]*\)\s*\]\s*(?:(?:pub(?:\([^)]*\))?|const|async|unsafe)\s+)*(?:fn|impl)\b/.test(
      source
    )
  ) {
    architecturePlacementErrors.push(
      `${file}: benchmark-only implementations belong under programs/dusk/benchmark/; keep only a conditional include bridge in src/`
    );
  }
  if (file.startsWith("programs/dusk/src/state/")) {
    for (const line of source.split("\n").map((value) => value.trim()).filter((value) => value.includes("crate::transitions::"))) {
      architecturePlacementErrors.push(
        `${file}: persistent-state dependency on transition-owned types is forbidden; move the type to state/`
      );
    }
  }
}

const testPlacementErrors = [];
for (const [file, originalSource] of originalSources) {
  const source = blankNonCode(originalSource);
  if (/#\s*\[\s*test\s*\]/.test(source) || /\bproptest\s*!/.test(source)) {
    testPlacementErrors.push(
      `${file}: test bodies belong under that program's src/tests directory`
    );
  }
  const cfgTest = /#\s*\[\s*cfg\s*\(\s*test\s*\)\s*\]/g;
  for (const match of originalSource.matchAll(cfgTest)) {
    let cursor = match.index + match[0].length;
    while (/\s/.test(originalSource[cursor] ?? "")) cursor += 1;
    const attributeStart = cursor;
    while (originalSource.startsWith("#[", cursor)) {
      const end = originalSource.indexOf("]", cursor + 2);
      if (end < 0) break;
      cursor = end + 1;
      while (/\s/.test(originalSource[cursor] ?? "")) cursor += 1;
    }
    const attributes = originalSource.slice(attributeStart, cursor);
    const tail = originalSource.slice(cursor);
    const directInclude = tail.match(/^include!\s*\(\s*"([^"]+)"\s*\)\s*;/);
    if (directInclude) {
      if (!/(?:^|\/)tests\/support\//.test(directInclude[1])) {
        testPlacementErrors.push(
          `${file}: direct #[cfg(test)] includes must come from src/tests/support`
        );
      }
      continue;
    }

    const module = tail.match(/^(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*([;{])/);
    if (!module) {
      testPlacementErrors.push(
        `${file}: #[cfg(test)] may only introduce an external test module or support include`
      );
      continue;
    }
    if (module[2] === ";") {
      if (!/#\[path\s*=\s*"[^"]*tests\//.test(attributes)) {
        testPlacementErrors.push(
          `${file}: test-only modules must use #[path] into src/tests`
        );
      }
      continue;
    }

    const open = originalSource.indexOf("{", cursor);
    let close = open + 1;
    let depth = 1;
    while (open >= 0 && close < originalSource.length && depth > 0) {
      if (originalSource[close] === "{") depth += 1;
      else if (originalSource[close] === "}") depth -= 1;
      close += 1;
    }
    const moduleSource = open >= 0 ? originalSource.slice(open, close) : "";
    const bridgePattern = /^\{\s*include!\s*\(\s*"[^"]*tests\/[^"]+\.rs"\s*\)\s*;\s*\}$/;
    if (depth !== 0 || !bridgePattern.test(moduleSource)) {
      testPlacementErrors.push(
        `${file}: test module ${module[1]} must contain only one include from src/tests`
      );
    }
  }
}

const previewPlacementErrors = [];
for (const [file, originalSource] of originalSources) {
  const instructionRoot = [
    "programs/dusk/src/instructions/",
    "programs/leverage_delegate/src/instructions/",
  ].find((root) => file.startsWith(root));
  if (!instructionRoot || file === `${instructionRoot}preview.rs`) continue;
  const source = blankNonCode(originalSource);
  if (
    /\b(?:struct|enum|type)\s+Preview[A-Za-z0-9_]*\b/.test(source) ||
    /\bimpl(?:<[^>]*>)?\s+Preview[A-Za-z0-9_]*\b/.test(source) ||
    /\bfn\s+preview_[A-Za-z0-9_]*\b/.test(source)
  ) {
    previewPlacementErrors.push(
      `${file}: preview instruction types and helpers belong in ${instructionRoot}preview.rs`
    );
  }
}

function implContextAt(source, offset) {
  const blocks = [];
  let headerStart = 0;
  for (let index = 0; index < offset; index += 1) {
    if (source[index] === "{") {
      const header = source.slice(headerStart, index);
      const implMatch = [...header.matchAll(/\bimpl\b/g)].at(-1);
      if (implMatch) {
        const signature = header.slice(implMatch.index);
        const beforeWhere = signature.split(/\bwhere\b/, 1)[0];
        blocks.push(/\bfor\b/.test(beforeWhere) ? "trait-impl" : "impl");
      } else if (/\btrait\b/.test(header)) {
        blocks.push("trait-definition");
      } else {
        blocks.push("other");
      }
      headerStart = index + 1;
    } else if (source[index] === "}") {
      blocks.pop();
      headerStart = index + 1;
    } else if (source[index] === ";") {
      headerStart = index + 1;
    }
  }
  if (blocks.includes("trait-definition")) return "trait-definition";
  if (blocks.includes("trait-impl")) return "trait-impl";
  return blocks.includes("impl") ? "impl" : "free";
}

function bodyRange(source, declarationEnd) {
  const open = source.indexOf("{", declarationEnd);
  const semicolon = source.indexOf(";", declarationEnd);
  if (open < 0 || (semicolon >= 0 && semicolon < open)) return undefined;
  let close = open + 1;
  let depth = 1;
  while (close < source.length && depth > 0) {
    if (source[close] === "{") depth += 1;
    else if (source[close] === "}") depth -= 1;
    close += 1;
  }
  return depth === 0 ? { open, close } : undefined;
}

const declarations = [];
const allDeclarations = [];
const declarationPattern = /^([ \t]*)(pub(?:\([^)]*\))?\s+)?(?:(?:const|async|unsafe)\s+)*(?:extern\s+"[^"]+"\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\b/gm;

for (const [file, source] of sources) {
  for (const match of source.matchAll(declarationPattern)) {
    const visibility = (match[2] ?? "").trim();
    const line = source.slice(0, match.index).split("\n").length;
    const name = match[3];
    const declaration = {
      file,
      line,
      name,
      nameOffset: match.index + match[0].lastIndexOf(name),
      visibility: visibility || "private",
      crateRoot: PROGRAM_ROOTS.find((root) => file.startsWith(`${root}/`)),
      implContext: implContextAt(source, match.index),
      body: bodyRange(source, match.index + match[0].length),
    };
    allDeclarations.push(declaration);
    if (
      visibility !== "pub" &&
      declaration.implContext !== "trait-impl" &&
      declaration.implContext !== "trait-definition"
    ) {
      declarations.push(declaration);
    }
  }
}

const callSources = new Map([...sources].map(([file, source]) => [file, [...source]]));
for (const declaration of allDeclarations) {
  const source = callSources.get(declaration.file);
  for (let offset = 0; offset < declaration.name.length; offset += 1) {
    source[declaration.nameOffset + offset] = " ";
  }
}
for (const [file, source] of callSources) callSources.set(file, source.join(""));

function callPositions(source, name, implContext) {
  const callPattern = new RegExp(`\\b${name}\\s*(?:::<[^(){};]*>)?\\s*\\(`, "g");
  return [...source.matchAll(callPattern)]
    .filter((match) => {
      let previous = match.index - 1;
      while (previous >= 0 && /\s/.test(source[previous])) previous -= 1;
      const methodSyntax = source[previous] === ".";
      return implContext === "free" ? !methodSyntax : methodSyntax || source[previous] === ":";
    })
    .map((match) => match.index);
}

for (const declaration of allDeclarations) {
  const fileCallPositions = callPositions(
    callSources.get(declaration.file),
    declaration.name,
    declaration.implContext
  );
  declaration.fileCalls = fileCallPositions.length;
  declaration.crateCalls = [...callSources]
    .filter(([file]) => file.startsWith(`${declaration.crateRoot}/`))
    .reduce(
      (total, [, source]) =>
        total + callPositions(source, declaration.name, declaration.implContext).length,
      0
    );
  declaration.globalCalls = [...callSources].reduce(
    (total, [, source]) =>
      total + callPositions(source, declaration.name, declaration.implContext).length,
    0
  );
  declaration.recursive =
    declaration.body !== undefined &&
    fileCallPositions.some(
      (position) =>
        position > declaration.body.open && position < declaration.body.close
    );
}

const maximumCalls = process.argv.includes("--broad") ? 2 : 1;
const candidates = declarations.filter(({ visibility, fileCalls, crateCalls }) =>
  visibility === "private" ? fileCalls <= maximumCalls : crateCalls <= maximumCalls
);

const actionable = candidates.filter(({ recursive }) => !recursive);
const internalDead = declarations.filter(({ crateCalls, recursive }) => crateCalls === 0 && !recursive);
// These helpers are intentional domain boundaries in the current predeployment
// architecture. Keep the exact names here so this check remains a regression
// gate: new one-use helpers and stale exceptions both fail. Placement errors
// are never baselined.
const acceptedOneUseHelpers = new Map([
  // The outflow breaker's single commit runs from the metering wrappers in
  // lib.rs (one macro body), and the operator's instant cap cut is the
  // lower_outflow_cap boundary, and the swap's reserve observation runs at
  // the end of the swap handler; all are exercised directly by the breaker
  // unit tests without Anchor account fixtures. Releasing a parked payout
  // moves the position and its side's liability together, beside the
  // parking that books them, so the two counters cannot drift apart.
  ["programs/dusk/src/transitions/outflow.rs", new Set(["commit_outflows", "lower_outflow_operator_caps", "observe_swap_reserves", "release_parked_payout"])],
  // Keep the shared index capacity search and exact fractional-growth kernel
  // separate from market writes. Boundary tests exercise index overflow,
  // exhausted LP units, fee conservation, repayment, and liquidation recovery.
  ["programs/dusk/src/transitions/lending/accrual.rs", new Set(["unbounded_accrual_index"])],
  // A curve-sold liquidation settles its trade's own hLP plan before the
  // write-off in its own SBF frame, out of `PreparedSwap::apply`, whose
  // host suite overflowed a 64 MB test stack when such a step was inlined.
  ["programs/dusk/src/transitions/amm/swap.rs", new Set(["settle_trade_before_write_off"])],
  // All derived hedge fields must move with a fee-adjusted endpoint; keep the
  // refresh beside the endpoint materialization and signed rounding rules.
  // Bounded fixed-point exp2/log2 kernels are kept separate so their precision,
  // iteration limits and overflow behavior can be reviewed independently of
  // the controller's economic branches. apply is the debt-index carry boundary.
  ["programs/dusk/src/math/borrow_controller.rs", new Set(["fractional_factor", "half_life_crossing_ms"])],
  ["programs/dusk/src/transitions/tranches/risk_rate_book.rs", new Set(["apply"])],
  // The junior-conversion gate is one authenticated predicate (flash
  // sessions, frozen hLP debt, EMA insolvency) tested without the Anchor
  // ConvertTranche accounts it guards.
  // Junior receipt metadata derivation is a pure, length-bounded naming
  // rule tested without the Metaplex accounts initialize_junior passes.
  ["programs/dusk/src/instructions/market/initialization.rs", new Set(["junior_lp_metadata"])],
  // Pure event construction is tested without Anchor account fixtures; the
  // instruction helper emits the result through the shared self-CPI path.
  // Each accrual chunk and the vault netting step run in their own SBF frames
  // (u128 split, index and debt-share locals). Accrual is the only recognition
  // that nets, through its own entry point, so a prepared hLP plan never sees
  // its vault debt change between preparation and consumption. The paid-interest
  // booking order (referral carved before anything else books) is a pure kernel
  // exercised natively for every settlement path without Anchor referral accounts.
  // The swap cash floor's protocol-share bound is a ledger rounding rule tested
  // against every settlement order on its own.
  [
    "programs/dusk/src/transitions/interest_ledger.rs",
    new Set([
      "credit_interest_chunk",
      "net_vault_funding",
      "recognize_accrued_interest",
      "book_paid_protocol_interest",
      "protocol_share_bound",
    ]),
  ],
  // Flash session boundaries are pure accounting kernels, separately exercised
  // without token CPIs; instructions bind them to custody and atomic settlement.
  // The frozen-vault rescue's quote band keeps its own SBF frame off the large
  // quote body and is tested directly.
  [
    "programs/dusk/src/transitions/liquidity/hlp/flash.rs",
    new Set([
      "begin_hlp_flash_recovery",
      "settle_hlp_flash_recovery",
      "require_frozen_hlp_rescue_price",
    ]),
  ],
  ["programs/dusk/src/transitions/liquidity/hlp/flash_terminal.rs", new Set(["settle_terminal_hlp_flash"])],
  // Emergency inventory preparation must remain separate from executable
  // swaps: a virtual pricing endpoint must never become an hLP/reserve plan.
  // The EMA reference curve keeps its own SBF frame and is tested directly
  // against freshly built and refreshed reference copies.
  ["programs/dusk/src/transitions/amm/liquidation.rs", new Set(["prepare_ema_liquidation", "ema_liquidation_curve"])],
  // Keep the pure, clock-bound hLP admission and fee-boundary calculations
  // independently testable from Anchor account deserialization and sysvars.
  ["programs/dusk/src/instructions/preview.rs", new Set(["preview_hlp_funding_limit", "gross_funding_limit"])],
  [
    "programs/dusk/src/transitions/amm/curve.rs",
    // Oracle geometry construction has independent price/depth inputs, unlike
    // live-reserve reconstruction, and is exercised across concentration tiers.
    new Set(["concentrated_total_liquidity_root", "fit_concentrated_curve_at_depth",
      // A nested branch's wide quadratic needs its own SBF frame: inlined into
      // the reconstruction loop it overflows the 4 KiB frame by 320 bytes.
      // The exact Newton square root behind the confirmed root estimate is an
      // independent algorithm: the estimate may decline at any step with
      // `None`, and the fallback alone owns the closed form's error codes.
      // Built by value in the reconstruction's frame, the solver overflows it.
      "nested_total_liquidity_root", "sqrt_floor_u512", "build_in",
      // The range's boundary prices are a geometry query the preview reports
      // and the curve tests pin at every shape; point placement compares exact
      // reserves instead of these floored prices.
      "range_prices_e18"]),
  ],
  [
    "programs/dusk/src/transitions/amm/fees.rs",
    new Set(["gross_path_divergence_fee_raw"]),
  ],
  [
    "programs/dusk/src/transitions/amm/mod.rs",
    new Set([
      // Complete swaps now have one caller for these AMM-owned ledger/observation kernels.
      // These freeze a complete book/curve quote and isolate temporary geometry
      // so neither routine's caller exceeds the SBF stack-frame limit.
      // The rare distress retry stays in its own SBF frame; placing the
      // returned integrated quote and error on the swap frame overflows it.
      "prepare_current_hlp_quote_with_distress_freeze",
      "prepare_book_curve_mark",
      "advance_one_concentrated_controller_target",
      "apply_concentrated_curve_parameter_update",
      // Oracle/tranche integration exceeds the SBF 4 KiB frame when the
      // ordinary-only and hLP accounting branches share one function body.
      "integrated_curve_state_without_hlp",
      "integrated_hlp_curve_state_with_mark_nad",
      "commit_concentrated_recenter",
    ]),
  ],
  [
    "programs/dusk/src/transitions/market_config.rs",
    new Set([
      "effective_market_cap_fee_bps_at",
      "assert_liquidity_seeding_available_with_futarchy",
      // The runtime handler and native replay must enforce the same first-LP
      // signer policy; keeping the guard here prevents the two paths drifting.
      "require_initial_liquidity_authority",
    ]),
  ],
  [
    "programs/dusk/src/transitions/lending/preview.rs",
    new Set([
      "lending_side_preview",
      "borrow_capacity_quote_with_market_fees",
      "position_debt_side_quote",
      "position_capacity_quote_with_market_fees",
    ]),
  ],
  // Repayment is a complete accounting transition shared by the instruction,
  // native replay, and test support. Its curve, debt, reserve, risk, referral,
  // and health updates stay atomic and independently reviewable.
  [
    "programs/dusk/src/transitions/lending/mod.rs",
    new Set([
      // The instruction supplies Clock; native regressions exercise the same
      // complete update at explicit idle slots without global syscall mocks.
      "update_at_slot",
      "repay_with_finalization_and_fee",
      // The runtime reference-price path and analysis liquidation path share
      // one pessimistic curve reconstruction and its conservative rounding.
      "pessimistic_concentrated_curve",
    ]),
  ],
  [
    "programs/dusk/src/transitions/leverage.rs",
    new Set([
      // The shared AMM transition is the sole caller of the debt and quote kernels.
      // Keep leverage debt settlement and loss application owned by this
      // domain instead of embedding their accounting in the AMM swap module.
      "apply_leverage_lifecycle_transition",
      "apply_leverage_socialized_loss",
      "validate_leverage_swap_quote",
      "require_leverage_entry_limit",
      "commit_leverage_lifecycle_state",
      "derive_leverage_lifecycle_plan_from_state",
      "apply_leverage_lifecycle_plan",
      "post_swap_closeout_value",
      // Repayment now has one handler after margin withdrawal was removed.
      // Keep its hLP/risk checkpoint boundary independently parity-tested.
      "prepare_leverage_margin_operation",
    ]),
  ],
  [
    "programs/dusk/src/transitions/liquidity/hlp/engine.rs",
    new Set([
      // The terminal close's settlement after its loss (refusal for a flash
      // close, the survivor's freeze and rebuild) keeps its own SBF frame
      // out of the close's.
      "settle_after_terminal_close",
      // The recorder evaluates this exact pre-rebuild state even on a
      // close that subsequently requires flash. Keep one implementation.
      "consume_waterfall",
      "apply_concentrated_hlp_recovery",
      "target_asset",
      "prepare_terminal_hlp_waterfall",
      // Preserve a single definition of marked share value and of the
      // two repeat-entry cohort constraints, checked against rational replays.
      "hlp_share_nav_nad_with_prices",
      "hlp_repeat_mint",
      // A trade that also writes off debt settles the plan's own state before
      // the loss; the plan's fields stay private to it.
      "consume_before_write_off",
      // The oracle solver prices a trade at the plan's private, unscaled
      // spot-preserving point.
      "trade_pricing_point_nad",
      "hlp_valuation_from_values",
      "signed_value_difference",
      // A deficit market freezes vaults on the terminal close's own EMA marks,
      // which stay private to the waterfall; the curve-free AMM observation
      // calls it and keeps the deficit-only work off its stack frame.
      "freeze_ema_insolvent_hlp_vaults",
      // A solvent wind-down's in-kind remainder runs in its own SBF frame so
      // the terminal waterfall's frame stays under the 4 KB limit.
      "return_wind_down_remainder",
    ]),
  ],
  [
    "programs/dusk/src/transitions/liquidity/hlp/integrated.rs",
    new Set([
      "apply_hlp_recovery_bonus",
      "quote_integrated_exact_in",
    ]),
  ],
  ["programs/dusk/src/transitions/liquidity/hlp/recovery.rs", new Set(["quote_hlp_recovery"])],
  [
    "programs/dusk/src/transitions/revenue.rs",
    new Set(["quote_protocol_auction_settlement"]),
  ],
  ["programs/dusk/src/math/risk.rs", new Set(["ema_u128_including_zero"])],
  // The carried referral quote is a pure rounding kernel, exercised natively
  // for split repayments without Anchor referral accounts.
  ["programs/dusk/src/state/referral_partner.rs", new Set(["with_protocol_revenue_and_carry"])],
  [
    "programs/leverage_delegate/src/instructions/entry/common.rs",
    // Expiry admission is a pure launch-window rule tested without accounts.
    new Set(["verify_opened_position", "entry_order_executable_before_expiry"]),
  ],
  [
    "programs/leverage_delegate/src/instructions/hlp/common.rs",
    new Set(["withdraw_hlp_order_position"]),
  ],
]);
// Dedicated CPI frames keep the protection executor within the SBF stack limit.
acceptedOneUseHelpers.set("programs/leverage_delegate/src/instructions/protection/payment.rs", new Set(["make_payment"]));
acceptedOneUseHelpers.set("programs/leverage_delegate/src/instructions/protection/redeem.rs", new Set(["redeem_lp"]));
// A fee order's execution makes up to six Dusk CPIs; its checks, band, claim
// estimate (on copies of a market side) and reinvest each keep their own SBF
// frame. The value, rebalancing and deposit rules are pure arithmetic tested
// without accounts.
acceptedOneUseHelpers.set("programs/leverage_delegate/src/instructions/fee/execute.rs", new Set(["validate", "price_in_band", "reinvest", "sweep"]));
acceptedOneUseHelpers.set("programs/leverage_delegate/src/instructions/fee/math.rs", new Set(["base_value", "rebalancing_swap", "proportional_srlp"]));
acceptedOneUseHelpers.set("programs/leverage_delegate/src/instructions/fee/mod.rs", new Set(["payable_to_holder"]));
// Alternate flash settlement has its own CPI frame; merging it into the
// external settle handler would overlap two large SBF settlement frames.
// The paired-AMM preview and settle paths live together so they share the same
// final-payout accounting boundary.
acceptedOneUseHelpers.set(
  "programs/dusk/src/instructions/flash_amm_settlement.rs",
  new Set(["quote_flash_amm_liquidation", "settle_with_amm"])
);
// Keep the hLP trigger CPI in a separate SBF frame while centralizing all
// preview ownership in the delegate preview module.
acceptedOneUseHelpers.set(
  "programs/leverage_delegate/src/instructions/preview.rs",
  new Set(["fetch_hlp_order_trigger_preview"])
);
// Keep the complete emergency market/position mutation directly testable
// without Anchor custody accounts, using the same transition as execution.
// Candidate construction, which holds the prepared swap, is a separate SBF
// frame from the instruction.
acceptedOneUseHelpers.set("programs/dusk/src/transitions/amm_liquidation.rs", new Set([
  "apply_emergency_liquidation", "prepare_emergency_candidate",
]));
// Market cloning and curve preparation keep their own SBF frame. Sharing the
// caller's frame exceeded the 4 KiB stack limit.
acceptedOneUseHelpers.set("programs/dusk/src/transitions/liquidation_sizing.rs", new Set(["liquidation_scratch"]));
// A liquidation's read cache keeps its keys private: the EMA curve is rebuilt
// unless every input that builds it repeats, and the one market mutation
// between the full-sale permission quote and the execution quote states which
// reads it invalidates.
// The flash collateral debit owns a rounding contract (at most one atom over
// the fractional quote) that tests pin directly at low prices.
acceptedOneUseHelpers.set("programs/dusk/src/transitions/flash_liquidation.rs", new Set([
  "ema_curve", "market_changed", "flash_collateral_debit_at_price",
]));
// The retired-cohort decoder needs its own SBF frame. Inlining it into the
// generic transfer-hook account mutation exceeded the 4 KiB stack limit.
acceptedOneUseHelpers.set("programs/dusk/src/instructions/transfer_hook.rs", new Set(["retired_hlp_yield_contexts"]));
// Bounded invariant construction is separated from evaluation: shape bands,
// cached coordinates/primitives, elementary antiderivatives, and the Taylor
// remainder certificate each have an independent mathematical contract.
// Taylor arrays and the output seed also require separate SBF stack frames.
acceptedOneUseHelpers.set("programs/dusk/src/math/op_gamm.rs", new Set([
  "raw_coefficients", "build_bands", "coordinate_uncached", "native_geometry_at",
  "historical_mark_nad", "native_primitive_uncached", "analytic_residual",
  "cpmm_integral", "taylor_cell", "elasticity", "native_seed", "solve_output", "taylor_quotient_integral",
  // Inverts the bounded mark and composes the invariant from the curve's
  // private coordinate, primitive and integral; tested against the swap
  // engine's endpoint.
  "invariant_point_at_price_e18",
  // The book memo is a private field: a native fit made outside the curve
  // (the trade's final cache) reaches it only through this write.
  "remember_native_geometry",
]));
// Keep the rare four-limb path out of inlined Q56 arithmetic (the combined
// SBF body exceeded LLVM branch range). Log range reduction owns its series
// enclosure and is tested separately from interval endpoint composition.
acceptedOneUseHelpers.set("programs/dusk/src/math/op_gamm/interval.rs", new Set(["unsigned_ratio_wide", "ln_point"]));
// Source equivalence defines replay-history continuity across governance.
// observation is the authority boundary for price-free repayment, also tested
// directly to ensure deserialization cannot restore execution authority.
acceptedOneUseHelpers.set("programs/dusk/src/oracle.rs", new Set(["read", "assert_not_before", "bind"]));
// The 256-by-128 division is tested against 256-bit reference arithmetic
// apart from the multiply that feeds it.
for (const [file, names] of [
  ["programs/dusk/src/math/arithmetic.rs", ["div_rem_wide"]],
  // The closed-form cap is proven against a search over the rate it bounds, so
  // both stay callable on their own.
  ["programs/dusk/src/transitions/amm/fees.rs", ["capped_divergence_outward_raw", "uncapped_divergence_marginal_rate_raw_nad"]],
  // Isolate the post-payment projection and its bounded integer steps
  // from the write phase. The host ledger replay checks each outcome.
  ["programs/dusk/src/transitions/liquidity/hlp/installed_hedge.rs",
    ["from_ledger", "nearest", "conditional", "project", "choose", "inventory", "match_settled_book"]],
  // States what a whole-atom settlement can leave; valued only when the
  // residual exceeds dust.
  ["programs/dusk/src/transitions/liquidity/hlp/engine.rs", ["hlp_settlement_rounding_nad"]],
  // The vault's exact settlement, tested on its own over random vaults, and the
  // debt it rounds first.
  ["programs/dusk/src/transitions/liquidity/hlp/engine.rs", ["settle_hlp_equity", "hlp_debt_within"]],
  // One rule in parts, each tested on its own: what a trade pays, which trades
  // pay, and the ledger entry that keeps a vault's part backed.
  ["programs/dusk/src/transitions/liquidity/hlp/rounding.rs", ["trade_rounding"]],
  ["programs/dusk/src/transitions/liquidity/mod.rs", ["settlements_paid"]],
  ["programs/dusk/src/transitions/revenue.rs", ["credit_vault_swap_fee"]],
  // The rule for a frozen vault's fixed amount lives beside the freeze, and the
  // one for a quote's priced point beside the state it anchors.
  ["programs/dusk/src/transitions/amm/mod.rs", ["scale_frozen_hlp_carve_out"]],
  ["programs/dusk/src/transitions/liquidity/hlp/integrated.rs", ["anchor_pricing_point"]],
  // Keep the exit's owner-authorized second transfer in its own CPI
  // frame. The signed balance and reserve deltas are checked together.
  ["programs/dusk/src/instructions/liquidity/hlp/withdraw_single_sided.rs", ["settle_opposite"]],
  // The historical comparator and live quote share the same ordinary
  // planner. Only the spot policy opts into customer inventory.
  ["programs/dusk/src/transitions/amm/swap.rs", ["prepare_book"]],
  // Read the pending shares, invert the curve and checkpoint fee custody
  // separately. The inversion crosses bands in its own SBF frame.
  ["programs/dusk/src/transitions/amm/maturity.rs",
    ["maturity_charge", "maturity_fee", "commit_spot_flow", "deferred_spot_fees"]],
  // The route freezes participation before the solve. Price and carry use
  // its endpoint, and only the completed transition exposes the composite
  // fill. Exits retire an independently rounded signed position.
  ["programs/dusk/src/transitions/amm/spot_inventory.rs",
    ["resumed_this_slot", "spot_route", "partition", "price", "include_spot_fills", "take_spot_position"]],
  // Authenticated begin and settlement have different custody obligations.
  ["programs/dusk/src/transitions/liquidity/hlp/spot_flash.rs", ["price_spot_flash", "settle_spot_flash"]],
  // Historical untagged governance updates still checkpoint the outgoing
  // schedule. Deposits and withdrawals no longer meter it.
  ["programs/dusk/src/transitions/lending/mod.rs", ["daily_limit_for_side"]],
  // Junior's ledger stays private to the module that owns its growth indexes.
  ["programs/dusk/src/transitions/tranches/tranche_income.rs", ["sure_senior_swap_fee"]],
]) {
  acceptedOneUseHelpers.set(file, new Set([...(acceptedOneUseHelpers.get(file) ?? []), ...names]));
}
// The launch-resolution check re-reads the private feed sources, which only
// the policy can parse; markets bind it before their first deposit.
acceptedOneUseHelpers.get("programs/dusk/src/oracle.rs").add("require_launch_resolution");
// A reference market keeps the checked curve policy, a private runtime field.
acceptedOneUseHelpers.get("programs/dusk/src/oracle.rs").add("native_reference");
// A native fit outside the oracle module reaches the curve this invocation
// already built only through this read of the private runtime context.
acceptedOneUseHelpers.get("programs/dusk/src/oracle.rs").add("built_curve");
// The full quote a value-only liquidation sale is tested against.
acceptedOneUseHelpers.get("programs/dusk/src/transitions/amm/liquidation.rs").add("quote_ema_liquidation");
// The quote finisher owns fees and final ownership certification in a separate
// SBF frame; merging it with the solver exceeded the 4 KiB stack contract.
acceptedOneUseHelpers.get("programs/dusk/src/transitions/amm/mod.rs").add("finish_concentrated_swap");
// A native valuation's 696-byte quote needs its own SBF frame. On the swap
// evaluation frame it overlapped the stack-argument slots of that frame's calls.
acceptedOneUseHelpers.get("programs/dusk/src/transitions/amm/mod.rs").add("native_valuation_amount_out_nad");
// Keep the full-order price comparison and the oracle certificate temporary
// in a separate SBF frame from settlement of the smaller ordinary leg.
acceptedOneUseHelpers.get("programs/dusk/src/transitions/amm/mod.rs").add("ordinary_spot_output");
// The settled-endpoint certificate check keeps its own SBF frame, apart from
// the quote finisher that calls it.
acceptedOneUseHelpers.set(
  "programs/dusk/src/transitions/amm/oracle.rs",
  new Set(["quote_oracle_integrated", "oracle_endpoint_within_certificate"]),
);
// Authenticate the immutable oracle policy before the atomic operator update.
acceptedOneUseHelpers.get("programs/dusk/src/transitions/market_config.rs").add("execute_parameter_updates_authenticated");
// Historical marks measure volatility only. The repayment boundary explicitly
// separates price-free debt reduction from authenticated price-sensitive risk.
acceptedOneUseHelpers.set("programs/dusk/src/transitions/oracle.rs", new Set(["update_for_debt_reduction"]));
// These boundaries isolate independently tested configuration rollback, guarded
// ramp candidates and centering loss calculations from the callers' SBF frames.
acceptedOneUseHelpers.get("programs/dusk/src/transitions/market_config.rs").add("copy_fee_profile_fields");
acceptedOneUseHelpers.get("programs/dusk/src/transitions/market_config.rs").add("execute_parameter_updates_inner");
acceptedOneUseHelpers.set("programs/dusk/src/transitions/curve_ramp.rs",new Set(["advance_concentration_ramp"]));
const unexpectedActionable = actionable.filter(
  ({ file, name }) => !acceptedOneUseHelpers.get(file)?.has(name)
);
const acceptedAudit = actionable.filter(({ file, name }) => acceptedOneUseHelpers.get(file)?.has(name));
const actionableKeys = new Set(actionable.map(({ file, name }) => `${file}:${name}`));
const staleAccepted = [...acceptedOneUseHelpers].flatMap(([file, names]) =>
  [...names]
    .filter((name) => !actionableKeys.has(`${file}:${name}`))
    .map((name) => ({ file, name }))
);
const publicDead = allDeclarations.filter(
  ({ file, name, visibility, implContext, globalCalls, recursive }) =>
    visibility === "pub" &&
    implContext !== "trait-impl" &&
    implContext !== "trait-definition" &&
    globalCalls === 0 &&
    !recursive &&
    !file.endsWith("/src/lib.rs") &&
    file !== "programs/dusk/src/benchmark_api.rs" &&
    file !== "programs/dusk/src/instructions/accounts.rs" &&
    !["bounded_swap_probe", "bounded_invariant_probe"].includes(name)
);
const publicAudit = process.argv.includes("--public")
  ? allDeclarations.filter(
      ({ visibility, implContext, crateCalls, recursive }) =>
        visibility === "pub" &&
        implContext !== "trait-impl" &&
        implContext !== "trait-definition" &&
        crateCalls <= 1 &&
        !recursive
    )
  : [];

for (const error of architecturePlacementErrors) console.error(error);
for (const error of testPlacementErrors) console.error(error);
for (const error of previewPlacementErrors) console.error(error);
for (const { file, name } of staleAccepted) {
  console.error(`${file}: stale accepted one-use helper ${name}`);
}
for (const { file, line, name } of publicDead) {
  console.error(`${file}:${line}: public fn ${name} has no production caller`);
}
for (const { file, line, name } of internalDead) {
  console.error(`${file}:${line}: internal fn ${name} has no production caller`);
}

for (const candidate of process.argv.includes("--broad") ? actionable : unexpectedActionable) {
  console.log(
    `${candidate.file}:${candidate.line}: ${candidate.visibility} fn ${candidate.name} ` +
      `(file calls=${candidate.fileCalls}, crate calls=${candidate.crateCalls})`
  );
}

if (process.argv.includes("--accepted")) {
  for (const candidate of acceptedAudit) {
    const source = sources.get(candidate.file);
    const bodyLines = candidate.body === undefined
      ? 0
      : source.slice(candidate.body.open, candidate.body.close + 1).split("\n").length;
    const prefix = source.slice(Math.max(0, candidate.nameOffset - 240), candidate.nameOffset);
    const inlineNever = /#\s*\[\s*inline\s*\(\s*never\s*\)\s*\]/.test(prefix);
    console.log(
      `${candidate.file}:${candidate.line}: ${candidate.name} ` +
        `(body lines=${bodyLines}, inline(never)=${inlineNever}, crate calls=${candidate.crateCalls})`
    );
  }
}

for (const candidate of publicAudit) {
  console.log(
    `${candidate.file}:${candidate.line}: public fn ${candidate.name} ` +
      `(file calls=${candidate.fileCalls}, crate calls=${candidate.crateCalls})`
  );
}

if (process.argv.includes("--accepted")) {
  console.log(`Accepted one-use audit entries: ${acceptedAudit.length}.`);
} else if (process.argv.includes("--public")) {
  console.log(`Public low-use audit candidates: ${publicAudit.length}.`);
} else if (process.argv.includes("--broad")) {
  console.log(`Broad one-use audit candidates: ${actionable.length}; internal declarations scanned: ${declarations.length}.`);
} else if (
  architecturePlacementErrors.length > 0 ||
  testPlacementErrors.length > 0 ||
  previewPlacementErrors.length > 0 ||
  staleAccepted.length > 0 ||
  publicDead.length > 0 ||
  internalDead.length > 0 ||
  unexpectedActionable.length > 0
) {
  console.error(
    `Code-shape check failed: ${architecturePlacementErrors.length} architecture placement error(s); ` +
      `${testPlacementErrors.length} misplaced test module(s); ` +
      `${previewPlacementErrors.length} misplaced preview declaration(s); ` +
      `${staleAccepted.length} stale one-use exception(s); ` +
      `${publicDead.length} public function(s) without production callers; ` +
      `${internalDead.length} internal function(s) without production callers; ` +
      `${unexpectedActionable.length} unreviewed private/internal production function(s) have at most one call.`
  );
  process.exit(1);
} else {
  console.log(
    `One-use helper check passed (${declarations.length} internal production functions scanned; ` +
      `${actionable.length} reviewed domain helper(s)).`
  );
}

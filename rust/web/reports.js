"use strict";

// Use text nodes for all saved content, including model-written Markdown.
const reports = (() => {
  const get = (id) => document.getElementById(id);
  const type = get("report-type"),
    picker = get("report-picker"),
    list = get("report-list");
  const detail = get("report-detail"),
    status = get("report-status");
  const fmt = new Intl.DateTimeFormat("en-GB", { timeZone: "UTC", dateStyle: "medium", timeStyle: "short" });
  const date = (ms) =>
    Number.isFinite(new Date(ms).getTime()) ? fmt.format(ms) + " UTC" : "Time unavailable";
  const number = (n) => (Number.isFinite(n) ? n.toLocaleString("en-US") : "—");
  const basis = (n) => (Number.isFinite(n) ? n.toFixed(2) + " bps" : "—");
  const label = (r) => (r.automatic ? "Automatic" : "Manual");
  const title = (r) =>
    r.title || (r.decision ? "Decision report" : r.automatic ? "WETH/USDC price gaps" : "Manual research");
  const path = (id) => "#/reports/" + id;
  let archive = [],
    selected,
    previous,
    version = 0,
    timer;

  function add(parent, tag, text, cls) {
    const el = document.createElement(tag);
    if (text != null) el.textContent = text;
    if (cls) el.className = cls;
    parent.append(el);
    return el;
  }
  function metric(parent, value, name) {
    const box = add(parent, "div");
    add(box, "strong", value);
    add(box, "small", name);
  }
  function replay(parent, result, phase) {
    const { idea, strategy: s } = result;
    if (!s || !idea) return;
    const box = add(parent, "div", null, "replay");
    add(box, "div", phase, "report-label");
    add(box, "h4", idea.name);
    const terms =
      Array.isArray(idea.news_terms) && idea.news_terms.length
        ? " · News terms " + idea.news_terms.join(", ")
        : "";
    add(
      box,
      "p",
      idea.size_weth +
        " WETH · " +
        (idea.min_net_bps === 0 ? "Positive spread" : "At least " + idea.min_net_bps + " bps") +
        " after costs · " +
        (result.horizon_seconds % 60 === 0
          ? result.horizon_seconds / 60 + " min"
          : result.horizon_seconds + "s") +
        " follow-up" +
        terms,
    );
    const stats = add(box, "div", null, "report-metrics");
    metric(stats, number(s.signals), "Signals");
    metric(stats, number(s.observed), "Follow-ups");
    metric(stats, number(s.missing), "Missing");
    metric(stats, s.observed ? number(s.positive) : "—", "Still positive");
    const empty = {
      insufficient_market_history: "No market observations were available for this period.",
      insufficient_news_history: "The news archive did not cover enough of this period to evaluate the rule.",
      no_market_signals: "No initial quote met the spread threshold.",
      no_matching_news: "No signals matched the news filter.",
    };
    let takeaway = empty[result.status];
    if (s.observed > 0) {
      takeaway =
        s.positive +
        " of " +
        s.observed +
        " measured spreads were still positive after costs. Mean spread at follow-up was " +
        basis(s.mean_net_bps) +
        ".";
    } else if (s.signals > 0) {
      takeaway =
        "No matching quote was recorded " +
        result.horizon_seconds +
        "–" +
        (result.horizon_seconds + (result.max_lag_seconds || 0)) +
        " seconds later. Whether the gap lasted is unknown.";
    }
    add(box, "p", takeaway || "No follow-up results available.", "takeaway");
  }
  function notes(parent, entry) {
    const text = String(entry.text || "").trim();
    for (const line of text.split(/\n/)) {
      if (!line.trim() || (/^IDEA\s+\{/.test(line) && entry.discovery)) continue;
      const p = add(parent, "p");
      for (const [i, part] of line
        .replace(/^#+\s+/, "")
        .replace(/^[-*] /, "• ")
        .split("**")
        .entries()) {
        if (i % 2) add(p, "strong", part);
        else p.append(document.createTextNode(part));
      }
    }
  }
  function quoteHistory(total, news, overview) {
    const range = [overview?.earliest, overview?.latest].map(
      (t) => new Date(Number.isFinite(t) ? t * 1000 : NaN),
    );
    const period = range.every((d) => Number.isFinite(d.getTime()))
      ? " · " +
        range.map((d) => d.toLocaleDateString("en-GB", { dateStyle: "medium", timeZone: "UTC" })).join(" – ")
      : "";
    add(detail, "small", "Base · Uniswap and PancakeSwap · Saved WETH/USDC quotes" + period);
    const counts = [overview?.positive_counts?.small_bps, overview?.positive_counts?.large_bps];
    const source = number(total) + " scheduled quotes · " + number(news) + " news versions";
    if (
      !Number.isInteger(total) ||
      total <= 0 ||
      !counts.every((n) => Number.isInteger(n) && n >= 0 && n <= total)
    ) {
      add(detail, "p", source);
      return;
    }
    const figure = add(detail, "figure", null, "quote-history");
    add(figure, "figcaption", "How often did the price gap cover gas?");
    add(figure, "small", source);
    const peak = Math.max(1, ...counts);
    const step = Math.max(1, 10 ** (Math.floor(Math.log10(peak)) - 1));
    const limit = Math.ceil(peak / (2 * step)) * 2 * step;
    const axis = add(figure, "div", null, "frequency-axis");
    add(axis, "span", "0");
    add(axis, "span", number(limit / 2));
    add(axis, "span", number(limit) + " quotes");
    counts.forEach((count, i) => {
      const row = add(figure, "div", null, "frequency");
      add(row, "span", i === 0 ? "0.07 WETH" : "0.70 WETH");
      const track = add(row, "span");
      track.setAttribute("aria-hidden", "true");
      add(track, "i").style.width = (100 * count) / limit + "%";
      const rate = (100 * count) / total;
      const percent = rate > 0 && rate < 0.01 ? "<0.01%" : rate.toFixed(2) + "%";
      add(row, "strong", number(count) + " (" + percent + ")");
    });
    add(
      figure,
      "small",
      "Each bar counts quotes with a positive gap after gas. A later quote can show whether the gap lasted.",
    );
  }
  const human = (s) =>
    String(s ?? "Unknown")
      .replaceAll("_", " ")
      .replaceAll("-", " ")
      .toLowerCase();
  const pool = (s) =>
    ({ U1: "Uniswap · U1", U5: "Uniswap · U5", P1: "PancakeSwap · P1", P5: "PancakeSwap · P5" })[s] || s;
  const money = (n) => (Number.isFinite(n) ? n.toFixed(6) : "—");
  const yes = (v, pass, fail) => (v === true ? pass : v === false ? fail : "Not recorded");
  const heading = (name) => add(detail, "h4", name, "report-heading");
  function disclosure(parent, name, data) {
    const box = add(parent, "details");
    add(box, "summary", name);
    add(box, "pre", typeof data === "string" ? data : JSON.stringify(data, null, 2));
  }
  function timeline() {
    heading("Run timeline");
    return { events: [], sessions: [] };
  }
  function event(log, stamp, title, body, kind = "", lane = null) {
    const content = document.createElement("div");
    content.className = "event-copy";
    add(content, "b", title);
    if (body) add(content, "p", body);
    const entry = { at: Date.parse(stamp), content, kind, lane };
    log.events.push(entry);
    return entry;
  }
  function draw(log) {
    const list = add(detail, "div", null, "trace");
    const dated = log.events.filter((e) => Number.isFinite(e.at));
    const dates = new Set(dated.map((e) => new Date(e.at).toISOString().slice(0, 10)));
    const clock = (ms) => new Date(ms).toISOString().slice(11, 19);
    const day = (ms) => new Date(ms).toLocaleDateString("en-GB", { timeZone: "UTC", dateStyle: "medium" });
    if (dated.length)
      add(
        list,
        "small",
        (dates.size === 1 ? day(dated[0].at) + " · " : "") +
          "All times UTC" +
          (log.events.length > dated.length ? " · Dashes mark missing timestamps." : ""),
        "zone",
      );
    const line = (parent, e) => {
      const row = add(parent, "div", null, "event " + e.kind);
      const stamp = add(row, "time", Number.isFinite(e.at) ? clock(e.at) : "—");
      if (Number.isFinite(e.at)) {
        stamp.dateTime = new Date(e.at).toISOString();
        stamp.title = stamp.dateTime;
        if (dates.size > 1) add(stamp, "span", day(e.at));
      }
      row.append(e.content);
    };
    for (const group of timelineGroups(log.events, log.sessions)) {
      if (group.event) {
        line(list, group.event);
        continue;
      }
      const block = add(list, "div", null, "overlap");
      const head = add(block, "div", null, "overlap-title");
      add(head, "time", clock(group.start) + " – " + clock(group.end));
      add(head, "b", group.lanes.size + " sessions in parallel");
      const lanes = add(block, "div", null, "lanes");
      for (const lane of group.lanes.values()) {
        const col = add(lanes, "div", null, "lane");
        add(col, "b", lane.name);
        for (const e of lane.events) line(col, e);
        if (lane.end > group.end) add(col, "small", "Still running at " + clock(group.end), "continues");
      }
    }
  }
  function exchanges(log, name, runtime, trace, lane) {
    const model = runtime?.model_alias || runtime?.model_id || "Model unavailable";
    const requests = trace?.requests || [];
    if (!requests.length) {
      const tools = runtime?.tools?.join?.(", ");
      event(
        log,
        null,
        name + " · " + model,
        (tools ? "Tools reported · " + tools + ". " : "") +
          "Individual calls and results were not saved for this run.",
        "agent",
        lane,
      );
      return;
    }
    const helpers = new Map();
    for (const [i, req] of requests.entries()) {
      const helper = req.session !== runtime?.session_id;
      if (helper && !helpers.has(req.session)) helpers.set(req.session, "Helper " + (helpers.size + 1));
      const actor = helper ? helpers.get(req.session) : name;
      for (const tool of req.tools) {
        const ops = tool.operations
          ?.map((op) => (op === "--limits" ? "review limits" : human(op)))
          .join(", ");
        let action = tool.file || ops;
        if (tool.arguments) {
          try {
            const args = JSON.parse(tool.arguments);
            const command = typeof args.command === "string" ? args.command : "";
            if (/\bcat\s+\/sandbox\/inputs\/study\.json\b/.test(command))
              action = "Requested the study brief and quote summary.";
            action ||= args.title || args.path || command.split("\n")[0]?.slice(0, 120);
          } catch {} // A clipped excerpt may be incomplete JSON.
        }
        const summary = tool.limits
          ? yes(tool.limits.review_allowed, "Review allowed", "Review blocked") +
            " · " +
            basis(tool.limits.expected_edge_bps) +
            " after costs · " +
            yes(tool.limits.fits_portfolio, "Portfolio passed", "Portfolio failed")
          : tool.question || action || number(tool.bytes) + " bytes returned";
        const row = event(
          log,
          req.at,
          tool.helper || tool.question
            ? "Helper reply received"
            : actor + " received " + tool.tool + " results",
          summary,
          "tool",
          lane,
        ).content;
        if (tool.limits && ops) add(row, "small", "Checked " + ops);
        if (tool.arguments)
          disclosure(row, "Call arguments" + (tool.arguments_clipped ? " (excerpt)" : ""), tool.arguments);
        if (tool.result)
          disclosure(row, "Returned text" + (tool.result_clipped ? " (excerpt)" : ""), tool.result);
        else disclosure(row, "Call ID and result fingerprint", tool);
      }
      const duration = Number.isFinite(req.latency_ms)
        ? " · " + (req.latency_ms / 1000).toFixed(2) + " s"
        : "";
      const row = event(
        log,
        req.at,
        actor + " → " + model,
        "Model call " + (i + 1) + " of " + requests.length + duration,
        "agent",
        lane,
      ).content;
      if (!i && trace.task) disclosure(row, "Task sent to OpenClaw", trace.task);
      if (!i && trace.triage)
        add(row, "small", "Private tool results are summarized when they reach the model.");
      if (i === requests.length - 1 && trace.truncated)
        add(row, "small", "Some tool details exceeded the recording limit.");
    }
  }
  function snapshot(data) {
    const { card: c, evidence: e } = data;
    const n = c.authoritative_numbers || {},
      a = c.alpha_metrics || {};
    const s = e?.snapshot;
    const base = !!n.route;
    const leg = s?.sizes?.[n.matched_size_weth?.toFixed?.(2)];
    const match =
      leg &&
      leg.buy_pool === n.route?.buy_pool &&
      leg.sell_pool === n.route?.sell_pool &&
      leg.net_usdc === n.net_usdc;
    heading("Data snapshot");
    const box = add(detail, "div", null, "snapshot");
    const mode = s?.source_mode || c.source_mode;
    const source =
      {
        "live-openshell-a": "Live collection",
        archive: "Archive replay",
        "pinned-openshell-a": "Historical block",
      }[mode] ||
      mode ||
      "Source unavailable";
    add(
      box,
      "b",
      [
        source,
        base ? "Base · Block " + c.block : c.asset_class,
        c.observed_utc && date(Date.parse(c.observed_utc)),
      ]
        .filter(Boolean)
        .join(" · "),
    );
    if (base && match) {
      const grid = add(box, "div", null, "report-metrics formula");
      metric(grid, money(leg.sell_usdc), "Sell · USDC");
      metric(grid, money(leg.buy_usdc), "Buy · USDC");
      metric(grid, money(leg.gas_usdc), "Gas · USDC");
      metric(grid, money(n.net_usdc), "Net · USDC");
      grid.lastChild.className = n.net_usdc > 0 ? "positive" : "negative";
    } else {
      const grid = add(box, "div", null, "report-metrics figures");
      metric(grid, basis(a.gross_edge_bps), "Before costs");
      metric(grid, basis(a.modeled_cost_bps), "Costs");
      metric(grid, basis(a.expected_edge_bps), "After costs");
      metric(
        grid,
        base ? money(n.net_usdc) : number(n.instrument_count),
        base ? "Net · USDC" : "Instruments",
      );
    }
    if (!s) add(box, "small", "Original snapshot unavailable. Only the saved decision figures are shown.");
    if (s?.instruments?.length)
      add(
        box,
        "p",
        s.instruments
          .map((x) => [x.symbol, x.price, x.currency].filter((v) => v != null).join(" "))
          .join(" · "),
      );
    if (s) {
      const news =
        s.news_source && s.news_source !== "none"
          ? s.news_source + " · " + number(s.posts) + " posts · " + number(s.quarantined) + " quarantined"
          : "No news source recorded";
      add(
        box,
        "small",
        news +
          (s.cached_headlines ? " · " + number(s.cached_headlines) + " cached headlines" : "") +
          (c.asset_class === "crypto" ? " · Network status " + yes(s.status_available, "available", "unavailable").toLowerCase() : ""),
      );
      if (s.feed_errors?.length) add(box, "p", "Collection issues · " + s.feed_errors.join(" · "));
    }
    add(box, "small", "Snapshot · " + (c.snapshot_id || "ID unavailable"));
    if (s) disclosure(box, "Inspect snapshot data", s);
  }
  function relatedStudies(data) {
    const c = data.card;
    if (
      c?.source_mode !== "live-openshell-a" ||
      c.asset_class !== "crypto" ||
      c.strategy_id !== "watch" ||
      !c.block
    )
      return [];
    return archive.filter(
      (r) =>
        r.automatic && r.trigger_block === c.block && (!r.trigger_card_id || r.trigger_card_id === data.id),
    );
  }
  function historicalTest(spec) {
    const button = add(detail, "button", "Test this finding against historical data", "historical-test");
    button.type = "button";
    button.setAttribute("aria-haspopup", "dialog");
    button.onclick = () => validation.open(spec);
  }
  function decision(data) {
    const { card: c, evidence: e, delivery: d, settlement: settled } = data;
    const n = c.authoritative_numbers || {},
      a = c.alpha_metrics || {},
      rt = c.runtime;
    detail.replaceChildren();
    const meta = add(detail, "div", null, "line");
    add(meta, "a", "← Findings", "report-link").href = "#/findings";
    add(meta, "span", date(data.completed));
    add(meta, "span", c.verdict || "Unknown", c.verdict === "REVIEW" ? "tag good" : "tag neutral");
    if (c.mandate_name) add(detail, "small", c.mandate_name);
    add(detail, "h3", n.route ? "WETH/USDC · " + n.matched_size_weth + " WETH" : title(data));
    if (n.route) add(detail, "p", pool(n.route.buy_pool) + " → " + pool(n.route.sell_pool), "route");
    add(detail, "small", "Analyst recommendation · " + (c.model_verdict || "Unavailable"));
    add(detail, "p", c.analyst_summary || "No analyst summary was recorded.", "takeaway");
    for (const gap of a.evidence_gaps || []) add(detail, "p", "Evidence gap · " + gap);
    if (data.comparisons?.length) {
      heading("Recorded comparisons");
      for (const line of data.comparisons) add(detail, "p", line);
    }
    if (data.historical_test) historicalTest(data.historical_test);
    snapshot(data);
    const log = timeline(),
      trace = e?.trace;
    event(
      log,
      c.first_seen_utc,
      "Host received the snapshot",
      (c.snapshot_id || "Snapshot ID unavailable") + " · " + (c.source_mode || "Collection mode unknown"),
    );
    const score = event(
      log,
      trace?.scored_utc,
      "Host scored the opportunity",
      "Score " +
        number(a.alpha_score) +
        " / 100 · " +
        human(a.conviction_tier) +
        " · " +
        basis(a.expected_edge_bps) +
        " after costs. " +
        (n.reasons || []).join(" "),
    ).content;
    if (e?.rules) {
      add(
        score,
        "small",
        "Minimum edge " +
          basis(e.rules.min_edge_bps) +
          " · Minimum edge / cost ratio " +
          number(e.rules.min_edge_to_cost_ratio) +
          " · " +
          number(e.lessons) +
          " prior lessons staged",
      );
      disclosure(score, "Scoring rules and prior record", {
        rules: e.rules,
        track_record: e.track_record,
        oms_connected: e.oms_connected,
      });
    }
    if (trace?.triage) {
      const t = trace.triage;
      const decision = {
        REJECT_NEGATIVE_EDGE: "Triage flagged a non-positive edge",
        ESCALATE_TO_ANALYST: "Triage requested analyst review",
        FLAG_HOSTILE_SOURCE: "Triage flagged a potentially hostile source",
      }[t.decision];
      event(
        log,
        trace.triaged_utc,
        decision || human(t.decision),
        t.backend + (t.specialist_unavailable ? " · Specialist unavailable" : ""),
        "agent",
      );
    }
    exchanges(log, "Analyst", rt, trace);
    const response = event(
      log,
      trace?.returned_utc,
      "Analyst recommended " + (c.model_verdict || "an unknown verdict"),
      c.analyst_summary,
      "agent",
    ).content;
    if (c.strongest_objection) add(response, "p", "Objection · " + c.strongest_objection);
    if (c.next_check) add(response, "p", "Next check · " + c.next_check);
    const flags = c.validator_flags || [];
    const verdict = event(
      log,
      c.created_utc,
      "Host decision · " + (c.verdict || "Unknown"),
      (c.model_verdict && c.model_verdict !== c.verdict ? "Changed from " + c.model_verdict + ". " : "") +
        (flags.join(" ") || yes(c.rejected_by_validator, "Validation failed.", "No validation flags.")),
    ).content;
    if (c.model_verdict === "INSUFFICIENT_EVIDENCE" && c.verdict === "REJECT" && !flags.length)
      add(verdict, "p", "The candidate did not meet the eligibility requirements for review.");
    if (e?.review_checks) {
      const gates = add(verdict, "div", null, "checks");
      for (const [key, label] of Object.entries({
        snapshot: "Snapshot",
        block: "Block",
        positive_edge: "Positive edge",
        conviction: "Conviction",
        portfolio: "Portfolio",
      })) {
        const passed = e.review_checks[key];
        add(gates, "span", yes(passed, "✓ ", "✕ ") + label, passed ? "pass" : "fail");
      }
    }
    if (c.validator_sandbox) add(verdict, "p", "Independent check · OpenShell C · " + c.validator_sandbox);
    if (c.validation) disclosure(verdict, "Base validation · " + c.validation.report.status, c.validation);
    const checks = add(verdict, "div", null, "checks");
    for (const [key, value] of [
      ["Portfolio", !e?.review_checks && yes(n.fits_portfolio, "Passed", "Failed")],
      ["Funding", n.usdc_balance_status],
      ["Sandbox checks", yes(c.sandbox_checks_matched, "Matched", "Disagreed")],
      ["Limits result", yes(rt?.limits_result_seen, "Seen", "Not seen")],
    ]) {
      if (value) add(checks, "span", key + " · " + value);
    }
    if (e?.citation)
      disclosure(verdict, "Citation and sandbox checks", { citation: e.citation, sandbox: e.sandbox_checks });
    const screen = d?.dex_screen;
    if (screen) {
      const row = event(
        log,
        d.rechecked_utc,
        "Host checked a later quote",
        screen.rechecked
          ? "Block " +
              screen.recheck_block +
              " · " +
              yes(screen.recheck_positive, "Positive", "Non-positive") +
              " after costs."
          : "No qualifying follow-up was recorded.",
      ).content;
      if (screen.stage && screen.stage !== "sent")
        add(row, "p", "First unmet condition · " + human(screen.stage));
      disclosure(row, "Alert checks", screen);
    }
    if (settled)
      event(
        log,
        settled.settled_utc,
        "Paper outcome · " + human(settled.outcome_class),
        basis(settled.realized_edge_bps) +
          " · " +
          human(settled.verification) +
          ". " +
          (settled.market_note || ""),
      );
    event(
      log,
      d?.checked_utc,
      "Notification",
      !d
        ? "No delivery record is available."
        : d.reason === "digest-queued"
          ? "Queued for the daily digest"
          : ["pending", "unconfirmed"].includes(d.reason)
            ? "Delivery " + d.reason
            : d.sent === true
              ? "Sent"
              : yes(d.sent, "Sent", "Not sent") + " · " + human(d.reason),
    );
    draw(log);
    for (const r of relatedStudies(data))
      add(
        detail,
        "a",
        (r.trigger_card_id ? "Study triggered by this finding" : "Related study at block " + c.block) + " →",
        "report-link",
      ).href = path(r.id);
    disclosure(detail, "Full decision report (JSON)", data);
  }
  function studyTrace(data) {
    const r = data.report,
      d = r.discovery,
      log = timeline();
    const input = event(
      log,
      d.ready_utc,
      "Host prepared the study",
      number(data.quotes) +
        " scheduled quotes and " +
        number(d.news_versions) +
        " news versions were available. Follow-up quotes stayed with the host.",
    ).content;
    if (d.files) disclosure(input, "Input file fingerprints (SHA-256)", d.files);
    for (const n of r.contributions) {
      const name = "Researcher " + n.worker;
      const id = n.session || n.id || n.round + "-" + n.worker;
      const start = Date.parse(n.started_utc),
        end = Date.parse(n.finished_utc);
      log.sessions.push({ id, name, start, end });
      const available = n.boards?.length;
      const task = event(
        log,
        n.started_utc,
        name + " started round " + n.round,
        available == null
          ? "Peer note availability was not recorded."
          : available
            ? available +
              (available === 1 ? " earlier note was available." : " earlier notes were available.")
            : "No earlier notes were available.",
        "agent",
        id,
      );
      if (available) disclosure(task.content, "Available notes", n.boards);
      exchanges(log, name, n.runtime, n.trace, id);
      const test = n.discovery;
      const summary =
        String(n.text || "")
          .split(/\n+/)
          .filter((s) => s.trim() && !s.startsWith("#") && !s.startsWith("IDEA "))
          .map((s) => s.replaceAll("**", "").trim())
          .sort((a, b) => Number(b.length > 90) - Number(a.length > 90))[0] || "";
      const response = event(
        log,
        n.finished_utc,
        name + " returned " + (n.rule_source === "host" ? "an interpretation" : test ? "a proposal" : "notes"),
        test && n.rule_source !== "host"
          ? "Proposed “" + test.idea.name + "”."
          : summary.length > 215
            ? summary.slice(0, 212) + "…"
            : summary,
        "agent",
        id,
      );
      response.finish = true;
      const note = add(response.content, "details");
      add(note, "summary", n.text_clipped ? "Researcher response (excerpt)" : "Researcher response");
      notes(add(note, "div", null, "analyst-notes"), n);
      if (n.proposal_error) add(response.content, "small", n.proposal_error);
      event(
        log,
        n.posted_utc,
        "Host saved " + name + "’s notes",
        test
          ? human(test.status) +
              " · " +
              number(test.strategy?.signals) +
              " signals, " +
              number(test.strategy?.observed) +
              " measured."
          : n.proposal_error || "No replay rule was requested.",
      );
    }
    if (r.frozen_sha256 && r.tests_requested) {
      const locked = event(
        log,
        r.frozen_utc,
        r.plan ? "Host recorded the scheduled rule" : "Host froze the proposed rules",
        number(r.tests_requested) +
          (r.tests_requested === 1 ? " rule" : " rules") +
          " locked before any holdout test.",
      );
      disclosure(locked.content, "Frozen file SHA-256", r.frozen_sha256);
    }
    for (const h of r.holdout || [])
      event(
        log,
        h.tested_utc,
        "Host tested the holdout period",
        h.idea.name + " · " + human(h.status) + " · " + number(h.strategy?.observed) + " measured.",
      );
    event(
      log,
      r.completed_utc || new Date(data.completed).toISOString(),
      "Host saved the report",
      r.holdout?.length
        ? "Discovery and holdout results are recorded separately."
        : r.tests_requested
          ? "Discovery only. There was no separate holdout replay."
          : "The study produced notes only. No rule was replayed.",
    );
    draw(log);
  }
  function review(r) {
    if (!r.review) return;
    heading("Scientific review");
    add(detail, "small", human(r.knowledge) + " · " +
      (r.review.text ? "Same model in a fresh read-only session before holdout scoring." : human(r.review.status)));
    if (r.review.text) notes(add(detail, "div", null, "analyst-notes"), r.review);
    if (r.memory) disclosure(detail, "Prior evidence · " + r.memory.status, r.memory);
  }
  function panel(r) {
    const { rule, holdout } = r.panel;
    add(detail, "p", [rule.signal, rule.target, rule.controls].join(" "));
    for (const [name, s] of [["Discovery", r.discovery.evidence], ["Historical holdout", holdout]]) {
      if (!s) continue;
      heading(name);
      if (s.conclusion) {
        add(detail, "p", s.conclusion);
        add(detail, "small", "Paired p " + (s.paired_p == null ? "unavailable" : s.paired_p.toPrecision(3)) +
          " · " + s.missing_signal + " missing signals · " + s.missing_price + " missing price sets (may overlap)");
      }
      const stats = add(detail, "div", null, "report-metrics");
      const count = (n) => number(n) + " / " + number(s.observed);
      metric(stats, count(s.signal_correct), "Signal correct");
      metric(stats, count(s.momentum_correct), "Momentum correct");
      metric(stats, count(s.always_up_correct), "Always up correct");
      add(detail, "small", number(s.dates) + " dates · " + number(s.missing) + " missing · " +
        number(s.ties) + " ties · On disagreements the signal won " + number(s.signal_alone_correct) +
        " times and momentum won " + number(s.momentum_alone_correct) + " times.");
    }
    heading("Model interpretation of discovery data");
    for (const n of r.contributions) notes(add(detail, "div", null, "analyst-notes"), n);
    review(r);
    disclosure(detail, "Full report JSON", r);
  }
  function render(data) {
    if (data.decision) return decision(data);
    const { report: r, overview: o } = data;
    detail.replaceChildren();
    const meta = add(detail, "div", null, "line");
    add(meta, "span", label(data), "tag good");
    add(meta, "span", date(data.completed));
    add(meta, "span", "Exploratory", "tag");
    add(detail, "h3", data.automatic ? "WETH/USDC price gaps" : title(data));
    if (data.question) add(detail, "p", data.question);
    if (r.panel) return panel(r);
    if (data.trigger_card_id)
      add(detail, "a", "View the triggering decision →", "report-link").href = path(data.trigger_card_id);
    if (r.plan?.evidence?.total) {
      const plan = r.plan;
      heading("Why this study ran");
      add(detail, "p", human(plan.reason) + " · The host selected the test before asking the model to interpret it.");
      const evidence = plan.evidence;
      const stats = add(detail, "div", null, "report-metrics");
      metric(stats, number(evidence.total.observed), "Observed");
      metric(stats, number(evidence.total.missing), "Missing");
      metric(stats, number(evidence.total.positive), "Positive again");
      metric(stats, number(evidence.observed_utc_days), "Dates with outcomes");
      for (const prior of Array.isArray(plan.recent) ? plan.recent : []) {
        const c = prior?.counts;
        if (!c) continue;
        add(detail, "small", prior.rule + " · " + number(c.positive) + " positive again out of " +
          number(c.observed) + " observed · " + number(c.missing) + " missing");
      }
      add(detail, "p", "These reviews can share entry blocks. Their counts cannot be added together.");
      disclosure(detail, "Coverage and research history at the decision cutoff", plan);
      for (const n of r.contributions) {
        heading("Model interpretation");
        notes(add(detail, "div", null, "analyst-notes"), n);
        if (n.nomination) disclosure(detail, "Suggested follow-up, subject to coverage and novelty checks", n.nomination);
      }
    }
    review(r);
    heading("Data snapshot");
    const d = r.discovery;
    const stats = add(detail, "div", null, "report-metrics overview");
    metric(stats, number(data.quotes), "Scheduled quotes");
    metric(stats, number(d.news_versions), "News versions");
    metric(stats, number(new Set(r.contributions.map((n) => n.worker)).size), "Researchers");
    metric(stats, number(r.contributions.length), "Contributions");
    if (d.exclusive_cutoff)
      add(
        detail,
        "small",
        "Discovery cutoff · " +
          date(1000 * d.exclusive_cutoff) +
          (r.trigger_block ? " · Trigger block " + r.trigger_block : ""),
      );
    if (d.news_sources && d.news_versions)
      add(
        detail,
        "small",
        Object.entries(d.news_sources)
          .map(([src, n]) => src + " · " + number(n))
          .join(" / ") +
          " · " +
          number(d.withdrawn) +
          " withdrawals",
      );
    if (d.follow_only_quotes != null)
      add(detail, "small", number(d.follow_only_quotes) + " follow-up quotes reserved for host replay.");
    quoteHistory(data.quotes, d.news_versions, o);
    studyTrace(data);
    const tests = r.contributions.filter((n) => n.discovery);
    if (tests.length) {
      add(detail, "h4", "Replay results", "report-heading");
      for (const [i, note] of tests.entries()) {
        replay(detail, note.discovery, "Discovery · Round " + note.round + " · Researcher " + note.worker);
        if (r.validation?.reports[i])
          disclosure(
            detail,
            "Independent validation · " + r.validation.reports[i].status,
            r.validation.reports[i],
          );
        if (note.discovery.idea) {
          historicalTest({
            idea: note.discovery.idea,
            from: r.holdout_from || r.exclusive_end,
            end: r.holdout_from ? r.exclusive_end : null,
            id: r.validation?.ids?.[i],
          });
        }
      }
      for (const [i, test] of (r.holdout || []).entries())
        replay(
          detail,
          test,
          "Holdout" + (tests[i] ? " · Round " + tests[i].round + " · Researcher " + tests[i].worker : ""),
        );
      add(
        detail,
        "small",
        "The replay checks later quotes on the same route and size. No trades were placed. One basis point is 0.01%.",
      );
    }
    const evidence = add(detail, "details");
    add(evidence, "summary", "Full report JSON");
    add(evidence, "pre", JSON.stringify(data, null, 2));
  }

  function rows(items = archive) {
    return items.filter(
      (r) =>
        type.value === "all" ||
        type.value === (r.decision ? "decision" : r.automatic ? "automatic" : "manual"),
    );
  }
  function fill(items, id) {
    get("report-count").textContent = items.length;
    const position = list.scrollTop;
    list.replaceChildren();
    picker.replaceChildren();
    for (const r of items) {
      const link = add(list, "a");
      link.href = path(r.id);
      if (r.id === id) link.setAttribute("aria-current", "page");
      add(link, "small", date(r.completed));
      add(link, "strong", title(r));
      add(
        link,
        "small",
        r.decision
          ? "Decision · " + (r.verdict || "Unknown") + " · " + (r.block || "No block")
          : label(r) +
              " · " +
              (r.tests ? number(r.tests) + (r.tests === 1 ? " replay" : " replays") : "Notes only"),
      );
      picker.add(
        new Option(date(r.completed) + " · " + title(r) + (r.decision ? " · " + r.verdict : ""), r.id),
      );
    }
    picker.disabled = !items.length;
    picker.value = id || "";
    list.scrollTop = position;
    const current = list.querySelector("[aria-current]");
    if (
      current &&
      (current.offsetTop < list.scrollTop ||
        current.offsetTop + current.offsetHeight > list.scrollTop + list.clientHeight)
    )
      list.scrollTop = current.offsetTop;
  }
  async function refresh(id, seq, force = false) {
    if (document.hidden && !force) return;
    try {
      const data = await request("/api/reports");
      if (seq !== version) return;
      let saved;
      if (id && !data.some((r) => r.id === id)) {
        // Older decision URLs outlive the limited archive window.
        // Keep the archive navigable even when an individual URL has expired.
        if (force) fill(rows(data), null);
        saved = await request("/api/reports/" + encodeURIComponent(id));
        if (seq !== version) return;
        data.push({
          id,
          completed: saved.completed,
          title: saved.title,
          decision: saved.decision,
          verdict: saved.verdict,
          block: saved.block,
        });
        data.sort((a, b) => b.completed - a.completed);
      }
      const targetChanged = JSON.stringify(data) !== JSON.stringify(archive);
      if (!force && !targetChanged && !selected?.startsWith("card-")) return;
      archive = data;
      const chosen = archive.find((r) => r.id === id);
      if (chosen && !rows().includes(chosen)) type.value = "all";
      const items = rows();
      const target = id || items[0]?.id;
      if (force || targetChanged) fill(items, target);
      if (!target) {
        status.textContent = "No reports in this view.";
        detail.textContent = archive.length
          ? "Choose another filter to see the other reports."
          : "Decisions and completed studies will appear here.";
        return;
      }
      status.textContent = "Review the evidence behind a finding or see what a saved study discovered.";
      if (force || selected !== target) detail.textContent = "Loading report…";
      const report = saved || (await request("/api/reports/" + encodeURIComponent(target)));
      if (seq !== version) return;
      // Preserve expanded evidence when an unrelated report arrives.
      const content = JSON.stringify([report, relatedStudies(report)]);
      if (!force && previous === content && selected === target) return;
      previous = content;
      render(report);
      selected = target;
    } catch (e) {
      if (seq !== version) return;
      archive = [];
      status.textContent = "Could not load reports. " + e.message;
      detail.textContent = "Select another report or retry in a moment.";
      selected = null;
    }
  }
  function show(active, id) {
    clearInterval(timer);
    const seq = ++version;
    if (!active) return;
    refresh(id, seq, true);
    timer = setInterval(() => refresh(id, seq), 15000);
  }
  type.onchange = () => {
    if (location.hash === "#/reports") show(true);
    else location.hash = "/reports";
  };
  picker.onchange = () => {
    location.hash = path(picker.value);
  };
  return { show };
})();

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
  const date = (ms) => fmt.format(ms) + " UTC";
  const number = (n) => (Number.isFinite(n) ? n.toLocaleString("en-US") : "—");
  const basis = (n) => (Number.isFinite(n) ? n.toFixed(2) + " bps" : "—");
  const label = (r) => (r.automatic ? "Automatic" : "Manual");
  const title = (r) => r.title || (r.automatic ? "WETH/USDC price gaps" : "Manual research");
  const path = (id) => "#/reports/" + id;
  let archive = [],
    selected,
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
  function notes(parent, entry, multiple) {
    if (multiple) add(parent, "h4", "Round " + entry.round + " · Researcher " + entry.worker);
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
    if (entry.proposal_error) add(parent, "small", entry.proposal_error);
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
  function render(data) {
    const { report: r, overview: o } = data;
    detail.replaceChildren();
    const meta = add(detail, "div", null, "line");
    add(meta, "span", label(data), "tag good");
    add(meta, "span", date(data.completed));
    add(meta, "span", "Exploratory", "tag");
    add(detail, "h3", data.automatic ? "WETH/USDC price gaps" : data.question || title(data));
    if (data.automatic && data.question) add(detail, "p", data.question);
    quoteHistory(data.quotes, r.discovery.news_versions, o);
    const tests = r.contributions.filter((n) => n.discovery);
    if (tests.length) {
      add(detail, "h4", "Replay results", "report-heading");
      for (const note of tests) replay(detail, note.discovery, "Discovery");
      for (const test of r.holdout || []) replay(detail, test, "Holdout");
      add(
        detail,
        "small",
        "The replay checks later quotes on the same route and size. No trades were placed. One basis point is 0.01%.",
      );
    } else {
      add(detail, "p", "This study produced notes only. No rule was replayed.", "takeaway");
    }
    add(detail, "h4", "Analyst notes", "report-heading");
    const body = add(detail, "div", null, "analyst-notes");
    for (const n of r.contributions) notes(body, n, r.contributions.length > 1);
    const evidence = add(detail, "details");
    add(evidence, "summary", "Full report JSON");
    add(evidence, "pre", JSON.stringify(r, null, 2));
  }

  function rows() {
    return archive.filter((r) => type.value === "all" || (type.value === "automatic") === r.automatic);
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
        label(r) +
          " · " +
          (r.tests ? number(r.tests) + (r.tests === 1 ? " replay" : " replays") : "Notes only"),
      );
      picker.add(new Option(date(r.completed) + " · " + title(r), r.id));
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
      if (!force && JSON.stringify(data) === JSON.stringify(archive)) return;
      archive = data;
      const chosen = archive.find((r) => r.id === id);
      if (chosen && !rows().includes(chosen)) type.value = "all";
      const items = rows();
      const target = id || items[0]?.id;
      fill(items, target);
      if (id && !chosen) {
        detail.textContent = "This study is unavailable. Select another report.";
        status.textContent = "Report not found.";
        return;
      }
      if (!target) {
        status.textContent = "No completed studies in this view.";
        detail.textContent = archive.length
          ? "Choose another filter to see the other reports."
          : "Completed automatic studies and manual research will appear here.";
        return;
      }
      status.textContent = "Completed studies, newest first.";
      if (!force && selected === target) return;
      detail.textContent = "Loading report…";
      const report = await request("/api/reports/" + encodeURIComponent(target));
      if (seq !== version) return;
      render(report);
      selected = target;
    } catch (e) {
      if (seq !== version) return;
      archive = [];
      status.textContent = "Could not load reports. " + e.message;
      detail.textContent = "Select another study or retry in a moment.";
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

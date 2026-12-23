"use strict";

const validation = (() => {
  const el = (name) => document.getElementById("v-" + name);
  const dialog = document.getElementById("validation");
  const form = document.getElementById("validation-form");
  const field = (key) => form.elements.namedItem(key);
  const state = (text) => (el("state").textContent = text);
  const utc = (ms) => new Date(ms).toISOString().slice(0, 19);
  const timestamp = (value) => new Date(value + "Z").toISOString().replace(".000", "");
  const fixed = (v, n = 4) => (Number.isFinite(v) ? v.toFixed(n) : "—");
  const label = (v) => v.replaceAll("_", " ").toLowerCase();
  let saved,
    proposal,
    runs = [],
    timer,
    version = 0;
  function open(spec = {}) {
    form.reset();
    saved = null;
    el("save").disabled = el("submit").disabled = true;
    el("history").replaceChildren();
    el("result").replaceChildren();
    for (const details of dialog.querySelectorAll("details")) details.open = false;
    idea(spec.idea, spec.from, spec.end);
    state("Loading test settings…");
    dialog.showModal();
    dialog.scrollTop = 0;
    show(spec.id);
  }
  el("close").onclick = () => dialog.close();
  dialog.onclose = () => {
    clearTimeout(timer);
    ++version;
  };
  function idea(value, start, end) {
    proposal = value;
    el("proposal").hidden = !value;
    el("custom").hidden = !!value;
    if (value) {
      const gap = value.min_net_bps ? "a gap of at least " + value.min_net_bps + " bps" : "a positive price gap";
      const terms = value.news_terms?.length ? " News filter · " + value.news_terms.join(", ") : "";
      el("summary").textContent =
        "For " + fixed(value.size_weth, 2) + " WETH, how often did " + gap +
        " still cover costs on the same route " + value.horizon_seconds + " seconds later?" + terms;
    }
    el("question").disabled = !!value;
    el("question").hidden = !!value;
    el("rule").textContent = value ? JSON.stringify(value, null, 2) : "";
    el("from").value = utc(start ? start * 1000 : Date.now() - 30 * 86400000);
    el("end").value = end ? utc(end * 1000) : "";
  }
  el("clear").onclick = () => {
    idea(null);
    el("question").focus();
  };
  el("example").onclick = () =>
    idea(
      { name: "Recorded small gap", size_weth: 0.07, min_net_bps: 0.5, horizon_seconds: 60 },
      Date.parse("2026-12-05T00:45:00Z") / 1000,
      Date.parse("2026-12-05T00:47:00Z") / 1000,
    );
  function mandate() {
    return Object.fromEntries(
      Object.entries(saved).map(([k, v]) => [
        k,
        typeof v === "number" ? Number(field(k).value) : field(k).value,
      ]),
    );
  }
  el("save").onclick = async () => {
    try {
      for (const k of Object.keys(saved)) if (!field(k).reportValidity()) return;
      saved = await request("/api/validation/mandate", { mandate: mandate(), previous: saved });
      state("Saved for future validations.");
    } catch (err) {
      state(err.message);
    }
  };
  function add(parent, tag, text, cls) {
    const node = document.createElement(tag);
    if (text != null) node.textContent = text;
    if (cls) node.className = cls;
    parent.append(node);
    return node;
  }
  function render() {
    const root = el("result");
    root.replaceChildren();
    const run = runs.find((r) => r.id === el("history").value);
    if (!run) {
      if (el("history").value) return add(root, "p", "This test is unavailable in recent history.");
      if (!runs.length) add(root, "p", "No historical tests yet.");
      return;
    }
    const box = add(root, "article");
    if (!run.report)
      return add(
        box,
        "p",
        run.error || (run.status === "RUNNING" ? "Testing the hypothesis…" : "Run interrupted."),
      );
    const r = run.report,
      spec = run.frozen.case,
      rule = spec.idea;
    const head = add(box, "div", null, "line");
    add(head, "b", rule.name);
    add(head, "span", label(run.status), run.status === "PASS" ? "tag good" : "tag neutral");
    add(
      box,
      "p",
      (run.mode === "host-only" ? "Host only" : "OpenShell C + host") +
        " · Historical replay · " +
        rule.size_weth +
        " WETH · " +
        rule.min_net_bps +
        " bps minimum · " +
        rule.horizon_seconds +
        "s",
    );
    if (run.question) add(box, "p", run.question);
    for (const reason of r.exclusions || []) add(box, "p", reason);
    if (run.designer) add(box, "p", "Validator objection · " + run.designer.objection);
    add(box, "small", r.invalidation + ". Paper quotes only.");
    const grid = add(box, "div", null, "report-metrics");
    for (const [name, value] of [
      ["Observed / signals", r.observed + " / " + r.signals],
      ["Mean net · USDC", fixed(r.mean_net_usdc)],
      ["Median net · USDC", fixed(r.median_net_usdc)],
      ["Hits", r.hit_rate == null ? "—" : fixed(r.hit_rate * 100, 1) + "%"],
      ["Drawdown · USDC", fixed(r.max_drawdown_usdc)],
      ["Sharpe per observation", fixed(r.sharpe_per_observation, 2)],
      ["Missing outcomes", r.missing],
      ["Brier score", fixed(r.brier)],
    ]) {
      const metric = add(grid, "div");
      add(metric, "strong", value);
      add(metric, "small", name);
    }
    const checks = add(box, "div", null, "checks");
    for (const [k, v] of Object.entries(r.checks))
      add(
        checks,
        "span",
        label(k) + " · " + (v == null ? "unknown" : v ? "pass" : "fail"),
        v ? "tag good" : "tag neutral",
      );
    const d = r.diagnostics;
    add(
      box,
      "p",
      d.initial_matches +
        " initial matches · " +
        (d.below_z ?? "—") +
        " below |Z| 2 · " +
        d.unknown_baseline +
        " without baseline · " +
        d.overlapping +
        " overlapping · minimum " +
        spec.mandate.min_samples +
        " complete outcomes.",
    );
    if (d.last_match) {
      const q = d.examples[0] || d.last_match;
      add(
        box,
        "p",
        (d.examples[0] ? "Qualifying signal" : "Initial match") +
          " · block " +
          q.block +
          " · " +
          q.buy +
          " → " +
          q.sell +
          " · Z " +
          fixed(q.z, 2) +
          " · " +
          fixed(q.initial_net_usdc) +
          " → " +
          fixed(q.later_quoted_net_usdc) +
          " USDC before extra slippage.",
      );
    }
    for (const [day, value] of Object.entries(run.forward || {}))
      add(
        box,
        "p",
        day +
          "d forward · " +
          value.observed +
          " measured · mean " +
          fixed(value.mean_net_usdc) +
          " USDC · Brier " +
          fixed(value.brier),
      );
    const details = add(box, "details");
    add(details, "summary", "Frozen hypothesis, checks and observations");
    add(details, "pre", JSON.stringify(run, null, 2));
  }
  el("history").onchange = render;
  async function show(id) {
    clearTimeout(timer);
    const ticket = ++version;
    if (!dialog.open) return;
    try {
      const data = await request("/api/validation");
      if (ticket !== version) return;
      if (!saved) {
        saved = data.mandate;
        el("save").disabled = false;
        for (const [k, v] of Object.entries(saved)) field(k).value = v;
      }
      runs = data.runs;
      const picker = el("history"),
        selected = id || picker.value;
      // History is capped. Never show an unrelated result when the linked
      // test is missing, even while polling another test in progress.
      const placeholder = new Option(selected ? "Linked test unavailable" : "Choose a saved test", selected);
      placeholder.disabled = true;
      picker.replaceChildren(
        ...(runs.some((r) => r.id === selected) ? [] : [placeholder]),
        ...runs.map(
          (r) =>
            new Option(
              utc(r.created * 1000).replace("T", " ") + " · " + (r.frozen?.case.idea.name || label(r.status)),
              r.id,
            ),
        ),
      );
      picker.value = selected;
      picker.hidden = !runs.length;
      const busy = runs.some((r) => r.status === "RUNNING");
      el("submit").disabled = busy;
      state(busy ? "Test in progress. You can close this window." : "");
      render();
      if (busy) timer = setTimeout(show, 2500);
    } catch (err) {
      if (ticket !== version) return;
      state(err.message);
      el("submit").disabled = !saved;
    }
  }
  form.onsubmit = async (event) => {
    event.preventDefault();
    const ticket = version;
    el("submit").disabled = true;
    try {
      const data = await request("/api/validation", {
        ...(proposal ? { idea: proposal } : { question: el("question").value.trim() }),
        holdout_from: timestamp(el("from").value),
        as_of: el("end").value ? timestamp(el("end").value) : null,
        mandate: mandate(),
      });
      if (ticket !== version || !dialog.open) return;
      el("past").open = true;
      await show(data.id);
      if (dialog.open) el("past").scrollIntoView({ block: "nearest" });
    } catch (err) {
      if (ticket !== version) return;
      state(err.message);
      el("submit").disabled = false;
    }
  };
  return { open };
})();

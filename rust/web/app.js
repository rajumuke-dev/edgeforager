"use strict";
const $ = (id) => document.getElementById(id);
const form = $("public-form"),
  privateForm = $("private-form");
const mo = $("mo"),
  animate = moMotion(mo);
let original,
  instructions,
  revision,
  lead,
  previewVersion = 0;
let previewTimer, celebration;
async function request(path, payload) {
  const options = payload
    ? {
        method: "POST",
        headers: {
          "Content-Type": "application/json",
          "X-EdgeForager": document.querySelector("meta[name=session]").content,
        },
        body: JSON.stringify(payload),
      }
    : {};
  const response = await fetch(path, { ...options, signal: AbortSignal.timeout(10000) });
  const data = await response.json();
  if (!response.ok) throw Error(data.error || "Request failed");
  return data;
}
function message(text, error = false) {
  const el = $("message");
  el.textContent = text;
  el.className = error ? "error" : "";
  el.hidden = !text;
  if (text) el.scrollIntoView({ block: "nearest" });
}
function alertPanel() {
  const form = $("a-form");
  const modes = [...$("a-mode").querySelectorAll("button")];
  const descriptions = {
    instant: "Send one alert per market, then wait for its cooldown before sending another.",
    daily: "Summarise qualifying markets on the first scan after 08:00 UTC. Skip empty days.",
    muted: "Keep research on this device. Automatic Telegram alerts are paused.",
  };
  let saved, mode;
  function preview() {
    const quiet = mode === "muted", daily = mode === "daily", privateOnly = $("a-private").checked;
    for (const b of modes) b.setAttribute("aria-pressed", String(b.dataset.mode === mode));
    $("a-description").textContent = descriptions[mode];
    $("a-minutes").disabled = mode !== "instant";
    $("a-private").disabled = $("a-score").disabled = quiet;
    $("a-text").textContent = quiet ? "No automatic messages" :
      privateOnly ? (daily ? "Daily digest · " : "") + saved.preview.replace(/^EdgeForager · /, "") :
      daily ? "Daily digest · 3 markets qualified in the past 24 hours. Review them on your local dashboard." :
      "Research alert · NVDA · $150.00\nThe latest quote is up 2.40% from the chart’s reference close. The move passed the cost screen.";
    $("a-disclosure").textContent = quiet ? "You can still send a manual test." :
      privateOnly ? "The timing of this reminder can still reveal activity." :
      daily ? "Example only. The digest shares a market count and the time." :
      "Illustrative quote. Telegram will receive public market facts and the time.";
  }
  function render(data) {
    saved = data;
    mode = data.delivery;
    $("a-state").className = data.authorized ? "tag good" : "tag neutral";
    $("a-state").textContent = data.authorized ? "Owner only · Private chat" : data.configured ? "Delivery blocked" : "Setup needed";
    $("a-route").textContent = !data.authorized ? "Pair a private Telegram chat from your local terminal to enable alerts." :
      data.dedicated ? "Dedicated bot · EdgeForager sends alerts and ignores replies." :
      "Your existing OpenClaw bot sends alerts to the owner’s private chat. This bot can also receive commands.";
    $("a-pair").open = !data.authorized;
    $("a-receipt").textContent = data.test ?
      (data.test.sent ? "Telegram accepted a test on " : "Unconfirmed test on ") +
      new Date(data.test.at).toUTCString().replace("GMT", "UTC") + "." :
      data.authorized ? "No test recorded for this chat yet." : "The sender needs a verified owner.";
    $("a-receipt").className = data.test?.sent ? "good" : "";
    form.hidden = $("a-card").hidden = $("a-test").hidden = !data.authorized;
    if (!data.authorized) return;
    $("a-score").value = data.min_score;
    $("a-minutes").value = data.cooldown_seconds / 60;
    $("a-private").checked = data.private;
    preview();
  }
  for (const b of modes) b.onclick = () => { mode = b.dataset.mode; preview(); };
  $("a-private").onchange = preview;
  form.onsubmit = async (event) => {
    event.preventDefault();
    $("a-save").disabled = true;
    const result = $("a-result");
    result.textContent = "";
    try {
      const payload = {
        revision: saved.revision, code: $("a-code").value.trim(), delivery: mode,
        min_score: $("a-score").valueAsNumber, private: $("a-private").checked,
        cooldown_seconds: Math.round($("a-minutes").valueAsNumber * 60),
      };
      $("a-code").value = "";
      render(await request("/api/alerts", payload));
      result.className = "good";
      result.textContent = "Alert settings saved.";
    } catch (error) {
      result.className = "error";
      result.textContent = error.message;
    } finally {
      $("a-save").disabled = false;
    }
  };
  return async (visible) => {
    $("a-code").value = "";
    if (!visible) return;
    $("a-result").textContent = "";
    try { render(await request("/api/alerts")); }
    catch (error) {
      $("a-state").textContent = "Unavailable";
      $("a-route").textContent = error.message;
      form.hidden = $("a-card").hidden = $("a-test").hidden = true;
      $("a-pair").open = true;
    }
  };
}
const showAlerts = alertPanel();
function showTab(name) {
  const [page, reportId] = name.split("/");
  name = page;
  const sections = [...document.querySelectorAll("main section")];
  if (!sections.some((s) => s.id === name)) name = "findings";
  document.body.dataset.page = name;
  validation.show(name === "validation");
  showAlerts(name === "alerts");
  reports.show(name === "reports", reportId);
  window.scrollTo(0, 0);
  for (const s of sections) s.hidden = s.id !== name;
  // Preserve direct links to reports, notifications and private settings.
  let parent = name;
  for (const group of document.querySelectorAll(".subnav")) {
    const current = group.querySelector('a[href="#/' + name + '"]');
    group.hidden = !current;
    group.querySelector("[aria-current]")?.removeAttribute("aria-current");
    if (current) {
      current.setAttribute("aria-current", "page");
      parent = group.dataset.parent;
    }
  }
  for (const b of document.querySelectorAll("nav button")) {
    b.classList.toggle("on", b.dataset.view === parent);
    b.setAttribute("aria-pressed", String(b.dataset.view === parent));
  }
  message("");
}
document.querySelectorAll("nav button").forEach(
  (b) =>
    (b.onclick = () => {
      location.hash = "/" + b.dataset.view;
    }),
);
window.addEventListener("hashchange", () => showTab(location.hash.replace(/^#\/?/, "")));
showTab(location.hash.replace(/^#\/?/, ""));
function row(container, title, value, tag = "article") {
  const wrap = document.createElement(tag);
  const label = document.createElement("b"),
    content = document.createElement("p");
  label.textContent = title;
  content.textContent = value;
  wrap.append(label, content);
  container.append(wrap);
}
function current() {
  const data = new FormData(form),
    result = {};
  for (const [key, before] of Object.entries(original)) {
    const raw = data.get(key);
    if (["markets", "rss", "extras"].includes(key)) {
      const selected = data.getAll(key);
      result[key] = before.filter((x) => selected.includes(x)).concat(selected.filter((x) => !before.includes(x)));
    }
    else if (Array.isArray(before))
      result[key] = (raw || "")
        .split(",")
        .map((t) => t.trim())
        .filter(Boolean);
    else if (typeof before === "boolean") result[key] = data.has(key);
    else result[key] = Number(raw);
  }
  for (const k of ["stocks", "commodities"]) result[k] = result[k].map((s) => s.toUpperCase());
  // A hidden field cannot receive a validation prompt. Retain its last saved value
  // when switching off a market with a partially edited field.
  if (!result.markets.includes("prediction-markets")) {
    result.event_limit = original.event_limit;
    result.event_ids = original.event_ids;
  }
  for (const k of ["stocks", "commodities"]) if (!result.markets.includes(k)) result[k] = original[k];
  if (!result.hacker_news) result.topics = original.topics;
  return result;
}
function preview() {
  if (!original) return;
  const settings = current(),
    version = ++previewVersion;
  document
    .querySelectorAll("[data-for]")
    .forEach((el) => (el.hidden = !settings.markets.includes(el.dataset.for)));
  form.elements.event_limit.disabled = !settings.markets.includes("prediction-markets");
  $("topics").hidden = !settings.hacker_news;
  $("dirty").textContent = JSON.stringify(original) === JSON.stringify(settings) ? "" : "Unsaved changes";
  const out = $("preview");
  clearTimeout(previewTimer);
  previewTimer = setTimeout(async () => {
    try {
      const { plan: p } = await request("/api/preview", { settings });
      if (version !== previewVersion) return;
      out.replaceChildren();
      for (const [label, items] of [
        ["Stocks", p.stocks],
        ["Futures", p.commodities],
      ]) {
        if (items.length) row(out, label, items.join(", "), "div");
      }
      if (p.event_limit)
        row(
          out,
          "Polymarket",
          "Up to " +
            p.event_limit +
            " events" +
            (p.event_ids.length ? " · IDs " + p.event_ids.join(", ") : ""),
          "div",
        );
      if (p.base) {
        row(out, "Base", "WETH/USDC · Both sizes" + (p.base_status ? " · Network status" : ""), "div");
        row(out, "Public price gap", "Up to 5 extra quotes in 45 seconds", "div");
        if (!p.stocks.length && !p.commodities.length && !p.event_limit)
          row(out, "Live checks", "Both sizes for up to 5 minutes after a scan", "div");
      }
      if (p.extras?.length) row(out, "Additional measurements", p.extras.map((s) => feedLabels[s]).join(", "), "div");
      if (p.topics.length) row(out, "Hacker News", p.topics.join(", "), "div");
      if (p.rss.length)
        row(
          out,
          "RSS",
          p.rss.map((s) => feedLabels[s]).join(", "),
          "div",
        );
    } catch (e) {
      if (version === previewVersion) out.textContent = e.message;
    }
  }, 170);
}
function fill(s) {
  original = s;
  for (const el of form.elements) {
    const val = s[el.name];
    if (val === undefined) continue;
    if (el.type === "checkbox") el.checked = Array.isArray(val) ? val.includes(el.value) : val;
    else el.value = Array.isArray(val) ? val.join(", ") : val;
  }
  preview();
}
const feedLabels = {
  fed: "Federal Reserve", markets: "CNBC", jobs: "BLS jobs", cpi: "BLS CPI", hn: "Hacker News",
  releases: "BLS monthly data", macro: "Treasury yields and dollar index",
  reference: "Independent spot quotes", books: "Event books and trades", execution: "Base quotes and receipts",
};
let evidenceTimer, evidenceVersion = 0, lastDraft, savedQuestion;
function planEvidence(retry = false) {
  if (!original) return;
  const question = privateForm.elements.mandate.value.trim(), settings = current(),
    draft = JSON.stringify([question, settings]);
  if (draft === lastDraft && retry !== true) return;
  lastDraft = draft;
  const version = ++evidenceVersion, out = $("evidence-plan"), apply = $("apply-evidence");
  apply.disabled = true;
  clearTimeout(evidenceTimer);
  out.replaceChildren();
  if (!question) return;
  evidenceTimer = setTimeout(async () => {
    try {
      const result = await request("/api/evidence", {question, settings, saved: savedQuestion === question, retry: retry === true});
      if (version !== evidenceVersion) return;
      const n = result.needs;
      const targets = [...n.stocks, ...n.commodities];
      if (n.events) targets.push("Polymarket " + n.event_ids.join(", "));
      if (n.base) targets.push("Base WETH/USDC");
      row(out, "Targets", targets.join(" · ") || "Check the selected markets", "div");
      const feeds = [...n.extras, ...n.rss].map((s) => feedLabels[s]);
      if (feeds.length) row(out, "Sources", feeds.join(" · "), "div");
      if (n.missing.length) row(out, "Still needed", n.missing.join(" "), "div");
      if (n.checks.length) row(out, "Checks", n.checks.join(" "), "div");
      if (!result.changed && targets.length) row(out, "Collection", "These feeds are already selected in the draft. Verify coverage after collecting.", "div");
      if (result.pending) {
        row(out, "Local model", "Checking the saved question for other data needs…", "div");
        evidenceTimer = setTimeout(() => { lastDraft = null; planEvidence(); }, 3000);
      } else if (result.fallback) {
        row(out, "Local model", "Unavailable. Showing keyword suggestions only.", "div");
        const again = document.createElement("button");
        again.type = "button";
        again.textContent = "Retry local analysis";
        again.onclick = () => planEvidence(true);
        out.append(again);
      }
      else if (result.semantic) row(out, "Local model", "Check suggested symbols and missing sources before use.", "div");
      apply.disabled = !result.changed;
      apply.onclick = () => {
        if (draft !== JSON.stringify([privateForm.elements.mandate.value.trim(), current()])) return planEvidence();
        const saved = original;
        fill(result.settings);
        original = saved;
        preview();
        planEvidence();
        location.hash = "/collection";
      };
    } catch (err) {
      if (version === evidenceVersion) out.textContent = err.message;
    }
  }, 300);
}
privateForm.elements.mandate.addEventListener("input", planEvidence);
form.oninput = () => { preview(); planEvidence(); };
form.onreset = (e) => {
  e.preventDefault();
  fill(original);
  planEvidence();
  message("");
};
form.onsubmit = async (e) => {
  e.preventDefault();
  try {
    const settings = current();
    if (
      settings.retention_days &&
      settings.retention_days !== original.retention_days &&
      !confirm(
        "After a successful scan, delete eligible public history older than " +
          settings.retention_days +
          " days?",
      )
    )
      return;
    const result = await request("/api/collection", { settings, previous: original });
    fill(result.settings);
    message("Collection saved. The next scan uses these settings unless the command overrides them.");
    await update();
  } catch (err) {
    message(err.message, true);
  }
};
privateForm.onsubmit = async (e) => {
  e.preventDefault();
  try {
    const result = await request("/api/mandate", {
      mandate: privateForm.elements.mandate.value,
      previous: instructions,
    });
    instructions = result.mandate;
    savedQuestion = instructions;
    lastDraft = null;
    privateForm.elements.mandate.value = instructions;
    planEvidence();
    message("Private instructions saved. Restart any active watcher to use them.");
  } catch (err) {
    message(err.message, true);
  }
};
function motion(state) {
  mo.dataset.state = state;
  mo.toggleAttribute("data-team", state === "team");
  animate(state);
}
async function update() {
  const data = await request("/api/summary");
  if (!original || (!$("dirty").textContent && JSON.stringify(original) !== JSON.stringify(data.settings))) {
    fill(data.settings);
  }
  if (instructions === undefined || privateForm.elements.mandate.value === (instructions || "")) {
    instructions = data.mandate;
    privateForm.elements.mandate.value = data.mandate || "";
    privateForm.querySelector("button").disabled = !data.model;
    planEvidence();
    $("private-hint").textContent = data.model
      ? "Model · " + data.model
      : "Create a profile with ./edgeforager setup first.";
  }
  revision = data.activity.revision;
  hosted = data.models.some((m) => m.id === data.model && m.backend === "bedrock");
  if (lead !== undefined && data.lead && data.lead !== lead) {
    motion("found");
    clearTimeout(celebration);
    celebration = setTimeout(() => {
      celebration = null;
      motion("idle");
    }, 3200);
  }
  lead = data.lead;
  $("count").textContent = data.count;
  $("markets").textContent = data.settings.markets
    .map((m) => (m === "prediction-markets" ? "prediction markets" : m))
    .join(" · ");
  // Only the Rust renderer supplies HTML. It escapes every variable.
  const cards = $("cards");
  const expanded = new Map();
  for (const card of cards.querySelectorAll(".finding")) {
    if (card.querySelector(".evidence").open)
      expanded.set(card.dataset.key, card.querySelector(".raw").open);
  }
  cards.innerHTML = data.html;
  for (const card of cards.querySelectorAll(".finding")) {
    if (!expanded.has(card.dataset.key)) continue;
    card.querySelector(".evidence").open = true;
    card.querySelector(".raw").open = expanded.get(card.dataset.key);
  }
  const copy = $("copy");
  if (copy)
    copy.onclick = async () => {
      const code = copy.querySelector("code");
      try {
        await navigator.clipboard.writeText(code.textContent);
        message("Command copied.");
      } catch {
        window.getSelection().selectAllChildren(code);
        message("Command selected. Use your keyboard to copy it.");
      }
    };
  const out = $("metrics"),
    r = data.resources;
  out.replaceChildren();
  const last = data.last || {},
    cap = last.request_capture;
  row(
    out,
    "Last collection",
    last.ts
      ? new Date(last.ts * 1000).toLocaleString() + " · " + (cap ? cap.request_count + " requests" : "Replay")
      : "No collection yet",
  );
  row(
    out,
    "Latest symbols",
    [
      ...(last.request_descriptor?.symbols || []),
      ...(last.request_descriptor?.has_base_dex ? ["WETH/USDC"] : []),
    ].join(", ") || "—",
  );
  row(out, "Feed errors", last.errors?.join(", ") || "None recorded");
  row(
    out,
    "Watch cycles",
    (data.watch.completed || 0) + " completed · " + (data.watch.failed || 0) + " failed",
  );
  row(out, "Latest Base alert check", data.dex?.stage || "No check recorded");
  row(out, "Automatic research", data.study?.reason || "No automatic study recorded");
  if (data.study?.last_decision) row(out, "Last research decision", data.study.last_decision);
  row(out, "Latest outcome", data.memory?.outcome_class || "No outcomes recorded");
  row(
    out,
    "Host resources",
    Math.round(r.memory_available_bytes / 2 ** 30) +
      " GiB free · GPU " +
      (r.gpu_temperature_c ?? "—") +
      " °C",
  );
  $("models").replaceChildren();
  for (const m of data.models) row($("models"), m.name, m.backend + (m.installed ? " · Installed" : ""));
}
const pitch = document.querySelector(".pitch"),
  toggle = $("research-toggle"),
  stopResearch = $("research-stop");
let pending = false,
  controlVersion = 0,
  hosted = false;
function displayRunStatus([state, label, detail]) {
  $("run-status").dataset.state = state;
  if ($("run-label").textContent !== label) $("run-label").textContent = label;
  if ($("run-detail").textContent !== detail) $("run-detail").textContent = detail;
}
function showActivity(a) {
  displayRunStatus(researchStatus(a));
  const { mode, scheduled, watching, workers, configured } = a.research;
  const busy = a.scans || a.study || (a.collecting && watching);
  const stopping = mode === "stopped" && (workers || watching || busy);
  const active = scheduled || watching || workers || busy;
  const action = mode === "paused" ? "resume" : mode === "stopped" ? "restart" : active ? "pause" : "start";
  const labels = { pause: "Pause", resume: "Resume", restart: "Restart", start: "Start" };
  pitch.dataset.mode = mode;
  toggle.value = action;
  toggle.textContent =
    (hosted && !watching && mode !== "enabled" ? "Enable" : labels[action]) + " research";
  if (action === "pause") toggle.title = "Finish current work, then pause scans and studies.";
  else if (watching) toggle.title = "Continue the current watcher.";
  else if (hosted) toggle.title = "Allow new runs from the terminal.";
  else
    toggle.title = scheduled
      ? "Run a scan now and keep the current schedule."
      : "Start a continuous watcher with saved settings.";
  toggle.hidden = (!configured && !active) || (hosted && action === "start");
  toggle.disabled = stopping;
  stopResearch.disabled = false;
  stopResearch.hidden = mode === "stopped" || action === "start";
  stopResearch.title = "Cancel current work and prevent new scans and studies.";
  let status;
  if (mode === "stopped") {
    status = stopping ? "Stopping research…" : "Research stopped. Your findings are saved.";
  } else if (mode === "paused") {
    status = busy
      ? "Pausing after the current work finishes…"
      : "Research paused. No new scans or studies will start.";
  } else if (a.scans) {
    status = "Mo is checking the latest snapshot…";
  } else if (a.study) {
    status = "Mo is researching past observations…";
  } else if (a.collecting) {
    status = "Mo is collecting public market data…";
  } else if (!configured) {
    status = "Create a profile to start research.";
  } else if (hosted && !watching) {
    status = "Start Bedrock research in a terminal with --bedrock-region.";
  } else if (watching || scheduled) {
    status = lead
      ? "Research on · A validated finding is ready for review."
      : "Research on · Waiting for the next scan.";
  } else {
    status = workers ? "Mo is preparing research…" : "Start monitoring with your saved collection.";
  }
  $("system-status").textContent = a.research.validating ? "Testing an idea against saved quotes. " + status : status;
  if ($("activity").textContent !== status) $("activity").textContent = status;
  if (!celebration) motion(a.study || a.scans > 1 ? "team" : busy ? "searching" : "idle");
}
async function changeResearch(action) {
  if (pending) return;
  const previous = pitch.dataset.mode;
  pending = true;
  controlVersion++;
  const transition = { start: "Starting", resume: "Resuming", restart: "Restarting", stop: "Stopping", pause: "Pausing" };
  displayRunStatus(["pending", transition[action], "Updating research"]);
  toggle.disabled = stopResearch.disabled = true;
  message("");
  try {
    showActivity(await request("/api/research", { action, previous }));
  } catch (e) {
    displayRunStatus(researchStatus(null));
    message(e.message, true);
    toggle.disabled = false;
  } finally {
    stopResearch.disabled = false;
    pending = false;
  }
}
toggle.onclick = () => changeResearch(toggle.value);
stopResearch.onclick = () => changeResearch("stop");

async function poll() {
  const version = controlVersion;
  try {
    if (!document.hidden && !pending) {
      const a = await request("/mo.json");
      if (version === controlVersion) showActivity(a);
      if (version === controlVersion && (!original || a.revision !== revision)) {
        try {
          await update();
          if (version === controlVersion) showActivity(a);
        } catch (error) {
          if (version === controlVersion) $("activity").textContent = "Dashboard refresh failed. " + error.message;
        }
      }
    }
  } catch (e) {
    if (version === controlVersion) {
      displayRunStatus(researchStatus(null));
      $("system-status").textContent = $("activity").textContent = "Cannot reach the dashboard. Retrying…";
      toggle.disabled = stopResearch.disabled = true;
      if (!celebration) motion("idle");
    }
  }
  setTimeout(poll, 2000);
}
poll();

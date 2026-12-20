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
function showTab(name) {
  const [page, reportId] = name.split("/");
  name = page;
  const sections = [...document.querySelectorAll("main section")];
  if (!sections.some((s) => s.id === name)) name = "findings";
  document.body.dataset.page = name;
  reports.show(name === "reports", reportId);
  window.scrollTo(0, 0);
  for (const s of sections) s.hidden = s.id !== name;
  for (const b of document.querySelectorAll("nav button")) {
    b.classList.toggle("on", b.dataset.view === name);
    b.setAttribute("aria-pressed", String(b.dataset.view === name));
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
    if (["markets", "rss"].includes(key)) result[key] = data.getAll(key);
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
      if (p.base)
        row(out, "Base", "WETH/USDC · Both sizes" + (p.base_status ? " · Network status" : ""), "div");
      if (p.topics.length) row(out, "Hacker News", p.topics.join(", "), "div");
      if (p.rss.length)
        row(
          out,
          "RSS",
          p.rss.map((s) => (s === "fed" ? "Federal Reserve" : "Hacker News")).join(", "),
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
form.oninput = preview;
form.onreset = (e) => {
  e.preventDefault();
  fill(original);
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
    privateForm.elements.mandate.value = instructions;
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
    $("private-hint").textContent = data.model
      ? "Model · " + data.model
      : "Create a profile with ./edgeforager setup first.";
  }
  revision = data.activity.revision;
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
  row(out, "Alerts", data.alerts || "Local only");
  row(out, "Automatic research", data.study?.reason || "No automatic study recorded");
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
async function poll() {
  try {
    if (!document.hidden) {
      const a = await request("/mo.json");
      if (!original || a.revision !== revision) await update();
      const busy = a.scans || a.study;
      if (!celebration) motion(a.study || a.scans > 1 ? "team" : busy ? "searching" : "idle");
      $("activity").textContent = a.scans
        ? "Mo is checking the latest snapshot…"
        : a.study
          ? "Mo is researching past observations…"
          : lead
            ? "A validated finding is ready for review."
            : "Review findings or choose what Mo collects.";
    }
  } catch (e) {
    $("activity").textContent = e.message;
  }
  setTimeout(poll, 2000);
}
poll();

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
  let saved, mode, refresh;
  function preview() {
    const quiet = mode === "muted", daily = mode === "daily", privateOnly = $("a-private").checked;
    for (const b of modes) b.setAttribute("aria-pressed", String(b.dataset.mode === mode));
    $("a-description").textContent = descriptions[mode];
    $("a-minutes").disabled = mode !== "instant";
    $("a-private").disabled = $("a-score").disabled = quiet;
    const bubble = $("a-text");
    bubble.replaceChildren();
    const key = privateOnly ? (daily ? "private_daily" : "private") : mode;
    const lines = quiet ? [[true, "No automatic messages"]] : saved.examples[key];
    for (const [bold, line] of lines) {
      if (bubble.childNodes.length) bubble.append("\n");
      const part = document.createElement(bold ? "strong" : "span");
      part.textContent = line;
      bubble.append(part);
    }
    $("a-disclosure").textContent = quiet ? "You can still send a manual test." :
      privateOnly ? "The timing of this reminder can still reveal activity." :
      daily ? "Example only. The digest shares a market count and the time." :
      "Illustrative quote. Telegram will receive public market facts and the time.";
  }
  function receipt(data) {
    $("a-receipt").textContent = data.test ?
      (data.test.sent ? "Telegram accepted a test on " : "Unconfirmed test on ") +
      new Date(data.test.at).toUTCString().replace("GMT", "UTC") + "." :
      data.authorized ? "No test recorded for this chat yet." : "The sender needs a verified owner.";
    $("a-receipt").className = data.test?.sent ? "good" : "";
  }
  function render(data) {
    saved = data;
    $("a-pair").hidden = Boolean(data.needs_profile);
    if (data.needs_profile) {
      $("a-state").textContent = "Optional";
      $("a-route").textContent = "Open Findings → Add research and phone alerts to create a profile first.";
      $("a-receipt").textContent = "Public quotes work without Telegram.";
      form.hidden = $("a-card").hidden = $("a-test").hidden = true;
      return;
    }
    telegramState = data;
    renderAlertMandates();
    mode = data.delivery;
    $("a-state").className = data.authorized ? "tag good" : "tag neutral";
    $("a-state").textContent = data.authorized ? "Owner only · Private chat" : data.configured ? "Delivery blocked" : "Setup needed";
    $("a-route").textContent = !data.authorized ? "Pair a private Telegram chat from your local terminal to enable alerts." :
      data.dedicated ? "Dedicated bot · EdgeForager sends alerts and ignores replies." :
      "Your existing OpenClaw bot sends alerts to the owner’s private chat. This bot can also receive commands.";
    $("a-pair").open = !data.authorized;
    receipt(data);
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
    clearInterval(refresh);
    $("a-code").value = "";
    if (!visible) return;
    // Update after terminal pairing or a test without discarding a draft.
    refresh = setInterval(async () => {
      if (document.hidden || $("alerts").hidden) return;
      try {
        const data = await request("/api/alerts");
        if ($("alerts").hidden) return;
        if (!saved || saved.needs_profile !== data.needs_profile || saved.authorized !== data.authorized || $("a-state").textContent === "Unavailable") render(data);
        else if (data.revision === saved.revision) receipt(data);
      } catch { /* Keep the last receipt while disconnected. */ }
    }, 4000);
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
let runHealth = {}, roster = [], lastChecks = {}, selected, currentModel, telegramState, savingMandate = false;
const showAlerts = alertPanel();
document.addEventListener("click", async (event) => {
  const copy = event.target.closest(".copy-command");
  if (!copy) return;
  const code = copy.querySelector("code");
  try {
    await navigator.clipboard.writeText(code.textContent);
    message("Command copied.");
  } catch {
    window.getSelection().selectAllChildren(code);
    message("Command selected. Use your keyboard to copy it.");
  }
});
function commandButton(label, command) {
  const btn = document.createElement("button");
  btn.type = "button";
  btn.className = "copy-command";
  btn.title = "Copy command";
  const code = document.createElement("code");
  code.textContent = "./edgeforager " + command;
  btn.append("Copy · " + label, code);
  return btn;
}
function hostedCommands() {
  const out = $("aws-commands");
  out.replaceChildren();
  const region = $("aws-region").value.trim();
  if (!hosted || !/^[a-z0-9-]+$/.test(currentModel)) return;
  if (!/^(?!cn-)[a-z]{2}-[a-z]+-[1-9][0-9]?$/.test(region)) {
    out.textContent = "Enter your AWS region to see the probe and scan commands.";
    return;
  }
  out.append(commandButton("Test model", "models probe " + currentModel + " --bedrock-region " + region),
    commandButton("Run one scan", "run --live --model " + currentModel + " --bedrock-region " + region));
}
$("aws-region").oninput = hostedCommands;
const refreshQuotes = $("refresh-quotes");
refreshQuotes.onclick = async () => {
  refreshQuotes.disabled = true;
  try {
    message("");
    showActivity(await request("/api/refresh-quotes", {}));
    await update();
  } catch (err) {
    refreshQuotes.disabled = false;
    message(err.message, true);
  }
};
function starterModels(models) {
  const select = $("starter-model"), previous = select.value;
  const choices = models.filter(m => m.role === "chat" && /^[a-z0-9.-]+$/.test(m.id) &&
    (m.backend === "bedrock" || m.installed || m.backend === "external-openai"));
  select.replaceChildren(...choices.map(m => new Option(m.name, m.id)));
  select.value = choices.some(m => m.id === previous) ? previous :
    (choices.find(m => m.installed)?.id || choices[0]?.id || "");
  select.onchange = () => {
    const model = choices.find(m => m.id === select.value);
    if (!model) return;
    $("starter-hint").textContent = model.backend === "bedrock"
      ? "Scans require an authorized Bedrock role or profile and may incur charges." +
        (model.id === "bedrock-ergo" ? " Ergo requests can be processed worldwide." : "")
      : "Use your local model server for analysis. No AWS permissions required.";
    $("starter-command").replaceChildren(commandButton("Create profile",
      "setup --non-interactive --model " + model.id + " --no-decision-model"));
  };
  select.onchange();
}
function movesOnly(data) {
  const active = data.mandates.filter((m) => m.enabled);
  return active.length > 0 && active.every((m) => m.settings.extras.includes("event-moves"));
}
function firstRun(data) {
  const quotes = data.quotes || [];
  const strip = $("quote-strip");
  strip.replaceChildren();
  for (const q of quotes) {
    const cell = document.createElement("div");
    const symbol = document.createElement("small"), price = document.createElement("b"), time = document.createElement("small");
    symbol.textContent = q.symbol;
    price.textContent = q.price.toLocaleString(undefined, {maximumFractionDigits: 6}) + (q.currency ? " " + q.currency : "");
    time.textContent = new Date(q.time).toLocaleString();
    cell.append(symbol, price, time);
    strip.append(cell);
  }
  if (movesOnly(data)) {
    strip.replaceChildren();
    $("welcome-title").textContent = "Polymarket and Kalshi";
    $("welcome-note").textContent = "Start research to watch both venues. The first scan records prices. Open Alerts for moves over 15% with at least $100 at each best ask. Edit, pause or delete the watch in Settings → Private instructions.";
    for (const id of ["quote-tools", "profile-options", "command-note", "aws-guide"]) $(id).hidden = true;
    $("welcome-phone").hidden = !currentModel;
    $("first-commands").replaceChildren(commandButton("Check once", "watch --cycles 1"));
    return;
  }
  const preview = data.activity.preview;
  const busy = preview === "collecting";
  $("welcome-title").textContent = busy ? "Fetching public quotes…" :
    quotes.length ? "Latest public snapshot" : "Start with a public snapshot";
  $("welcome-note").textContent = preview === "failed"
    ? "Couldn’t refresh quotes. Check OpenShell and the host terminal, then retry. Any quotes shown are from an earlier collection."
    : (preview ? "Refresh uses your saved public feeds. Providers can see symbols and search terms." :
      "Collect public quotes without an AI model. Providers can see requested symbols and topics.") +
      (data.last?.errors?.length ? " Some feeds failed. Check Activity." : "");
  $("quote-tools").hidden = !preview;
  refreshQuotes.disabled = busy;
  refreshQuotes.textContent = busy ? "Refreshing…" : preview === "failed" ? "Retry collection" : "Refresh quotes";
  $("welcome-phone").hidden = !currentModel;
  $("profile-options").hidden = Boolean(currentModel);
  if (!currentModel) starterModels(data.models);
  const cmds = $("first-commands");
  cmds.replaceChildren();
  if (!preview) cmds.append(commandButton(quotes.length ? "Refresh quotes" : "Get quotes", "collect"));
  if (currentModel && !hosted) cmds.append(commandButton("Run one scan", "run --live"));
  $("command-note").hidden = Boolean(preview && !currentModel);
  $("aws-guide").hidden = !hosted;
  $("aws-model").textContent = data.models.find(m => m.id === currentModel)?.name || "";
  $("global-warning").hidden = currentModel !== "bedrock-ergo";
  hostedCommands();
}
function renderCards(cards, html) {
  // Only the Rust renderer supplies HTML. It escapes every variable.
  const expanded = new Map();
  for (const card of cards.querySelectorAll(".finding")) {
    if (card.querySelector(".evidence").open)
      expanded.set(card.dataset.key, card.querySelector(".raw").open);
  }
  cards.innerHTML = html;
  for (const card of cards.querySelectorAll(".finding")) {
    if (!expanded.has(card.dataset.key)) continue;
    card.querySelector(".evidence").open = true;
    card.querySelector(".raw").open = expanded.get(card.dataset.key);
  }
}
$("cards").addEventListener("click", (event) => {
  const button = event.target.closest("[data-test-spec]");
  if (button) validation.open(JSON.parse(button.dataset.testSpec));
});
const findingMandate = $("finding-mandate");
let findingPage = 1, findingRequest = 0, ranked, reviewCounts;
function findingOptions(data) {
  ranked = { html: data.html, count: data.count, preview: data.activity.preview };
  const selectedId = findingMandate.value;
  const options = new Map(data.mandates.map(m => [m.id, m.name + (m.enabled ? "" : " (paused)")]));
  reviewCounts = new Map([["", data.filters.reviews]]);
  for (const m of data.filters.mandates) {
    reviewCounts.set(m.id, m.reviews);
    if (!options.has(m.id)) options.set(m.id, m.id === "unassigned" ? "No recorded mandate" : m.name + " (archived)");
  }
  findingMandate.replaceChildren(new Option("All mandates", ""),
    ...Array.from(options, ([id, label]) => new Option(label, id)));
  if (options.has(selectedId)) findingMandate.value = selectedId;
}
async function loadFindings(page = 1) {
  if (!ranked) return;
  const version = ++findingRequest;
  const reviews = document.body.dataset.page === "reviews";
  const mandate = findingMandate.value;
  const status = $("finding-status"), cards = $("cards");
  $("review-count").textContent = reviewCounts.get(mandate) || 0;
  findingPage = page;
  const filtered = reviews || Boolean(mandate);
  $("welcome").hidden = filtered || (ranked.count > 0 && !ranked.preview);
  const query = new URLSearchParams({ reviews, mandate, page }).toString();
  if (filtered && cards.dataset.query !== query) {
    cards.hidden = true;
    $("finding-pages").hidden = true;
    status.textContent = "Loading findings…";
  }
  try {
    const data = filtered ? await request("/api/findings?" + query) : ranked;
    if (version !== findingRequest) return;
    cards.dataset.query = query;
    cards.hidden = false;
    $("count").textContent = data.count;
    findingPage = data.page || 1;
    $("finding-pages").hidden = !(data.pages > 1);
    $("finding-prev").disabled = findingPage === 1;
    $("finding-next").disabled = findingPage === data.pages;
    if (reviews) $("review-count").textContent = data.count;
    status.textContent = !filtered ? (roster.length > 1 ? "Latest decision per active mandate · Choose a mandate for history" : "") : !data.count
      ? reviews ? "No findings flagged for review." : "No findings for this mandate."
      : (reviews ? "Newest first" : "Complete evidence first, then highest score") +
        (data.pages > 1 ? " · Page " + findingPage + " of " + data.pages : "");
    renderCards(cards, data.html);
  } catch (error) {
    if (version !== findingRequest) return;
    status.textContent = "Couldn’t load findings. " + error.message;
    cards.replaceChildren();
    revision = undefined;
  }
}
findingMandate.onchange = () => loadFindings();
$("finding-prev").onclick = () => loadFindings(findingPage - 1);
$("finding-next").onclick = () => loadFindings(findingPage + 1);
function showTab(name) {
  const [page, reportId] = name.split("/");
  name = page;
  const sections = [...document.querySelectorAll("main section")];
  if (name !== "reviews" && !sections.some((s) => s.id === name)) name = "findings";
  const previousPage = document.body.dataset.page;
  document.body.dataset.page = name;
  $("mandate-panel").hidden = !["private", "collection"].includes(name);
  // Keep old bookmarks working without adding a fourth navigation tab.
  if (page === "validation") {
    history.replaceState(null, "", "#/findings");
    validation.open();
  } else if ($("validation").open) $("validation").close();
  showAlerts(name === "alerts");
  if (name === "reviews" || name === "findings") {
    loadFindings(previousPage === "reports" ? findingPage : 1);
  }
  reports.show(name === "reports", reportId);
  window.scrollTo(0, 0);
  for (const s of sections) s.hidden = s.id !== (name === "reviews" ? "findings" : name);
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

const titleField = privateForm.elements.namedItem("title");
function draftChanged() {
  return selected && (titleField.value !== selected.name ||
    privateForm.elements.mandate.value !== selected.question || $("dirty").textContent);
}
function marketNames(m) {
  const s = m.settings, labels = [];
  if (s.markets.includes("commodities")) labels.push(...s.commodities);
  if (s.markets.includes("prediction-markets")) {
    if (s.extras?.includes("event-moves")) {
      labels.push(feedLabels["event-moves"]);
      if (s.extras.includes("event-news")) labels.push("Related news");
    } else labels.push("Polymarket " + s.event_ids.join(", "));
  }
  if (s.markets.includes("crypto")) labels.push("Base WETH/USDC");
  if (s.markets.includes("stocks")) labels.push(...s.stocks);
  return labels.join(" · ");
}
function renderAlertMandates() {
  const list = $("alert-mandate-list");
  list.replaceChildren();
  for (const m of roster) {
    const line = document.createElement("div"), name = document.createElement("strong"),
      state = document.createElement("span");
    line.className = "line";
    name.textContent = m.name;
    state.className = "tag neutral";
    state.textContent = !m.enabled ? "Paused" : !telegramState?.authorized ? "No authorized chat" :
      telegramState.delivery === "muted" ? "Muted" : telegramState.delivery === "daily" ? "Daily digest" : "Immediate";
    if (m.enabled && telegramState?.authorized && telegramState.delivery !== "muted") state.className = "tag good";
    const detail = document.createElement("div"), check = lastChecks[m.id];
    detail.append(name);
    if (m.settings.extras?.includes("event-moves")) {
      const run = runHealth[m.id], v = run?.event_moves, note = document.createElement("small");
      note.textContent = v ? new Date(run.time).toLocaleString() + " · " + v.polymarket + " Polymarket · " + v.kalshi + " Kalshi · " + v.compared + " compared · " + v.triggered + " qualified · " + (v.thin ?? 0) + " below $100 · " + (v.depth_unavailable ?? 0) + " books unavailable · " + v.sent + " messages sent" : run?.status || "Waiting for initial prices";
      detail.append(note);
    } else if (check) {
      const link = document.createElement("a");
      link.className = "report-link";
      link.href = "#/reports/" + encodeURIComponent(check.id);
      const reason = check.sent ? "Sent" : !check.reason ? "Delivery unconfirmed" :
        check.reason === "not-validated" ? "No alert" : check.reason.replaceAll("-", " ");
      link.textContent = new Date(check.time).toLocaleString() + " · " +
        check.verdict.replaceAll("_", " ").toLowerCase() + " · " + reason + " →";
      detail.append(link);
    } else if (m.enabled) {
      const waiting = document.createElement("small");
      waiting.textContent = "Waiting for a review with these settings";
      detail.append(waiting);
    }
    line.append(detail, state);
    list.append(line);
  }
}
$("mandate-search").oninput = () => drawMandates();
function drawMandates() {
  const list = $("mandate-list");
  list.replaceChildren();
  const search = $("mandate-search");
  search.hidden = roster.length <= 6;
  if (search.hidden) search.value = "";
  const term = search.value.trim().toLowerCase();
  const visible = term ? roster.filter(m =>
    [m.name, marketNames(m), m.question].some(s => s.toLowerCase().includes(term))) : roster;
  $("mandate-count").textContent = roster.filter(m => m.enabled).length + " of " + roster.length + " enabled";
  if (!visible.length) list.textContent = "No matching mandates.";
  for (const m of visible) {
    const button = document.createElement("button"), line = document.createElement("span"),
      name = document.createElement("strong"), status = document.createElement("span"),
      detail = document.createElement("small");
    button.type = "button";
    button.setAttribute("aria-pressed", String(selected?.id === m.id));
    line.className = "mandate-info";
    name.textContent = m.name;
    status.className = "tag " + (m.enabled ? "good" : "neutral");
    status.textContent = m.enabled ? "Enabled" : "Paused";
    detail.textContent = marketNames(m);
    line.append(name, detail);
    button.append(line, status);
    button.onclick = () => {
      if (savingMandate || m.id === selected?.id) return;
      if (draftChanged() && !confirm("Discard unsaved changes and switch mandates?")) return;
      chooseMandate(m);
    };
    list.append(button);
  }
  $("mandate-new").disabled = !currentModel;
  $("mandate-toggle").disabled = !currentModel;
  $("mandate-toggle").textContent = selected?.enabled ? "Pause mandate" : "Enable mandate";
  $("mandate-delete").hidden = selected?.id === "default";
  $("mandate-scope").textContent = selected?.enabled ?
    "Editing " + selected.name + "." :
    selected.name + " is paused. Check the public feeds before enabling.";
  renderAlertMandates();
}
function chooseMandate(m) {
  selected = m;
  $("mandate-search").value = "";
  instructions = m.question;
  savedQuestion = undefined;
  lastDraft = null;
  privateForm.elements.mandate.value = m.question;
  titleField.value = m.name;
  privateForm.querySelector("button").disabled = !currentModel;
  const shared = m.id !== "default";
  form.elements.interval.readOnly = false;
  form.elements.news_interval.readOnly = false;
  form.elements.retention_days.readOnly = shared;
  $("schedule-note").textContent = shared ?
    "Scan and news intervals apply to this mandate. History retention is shared in " + roster[0].name + "." :
    "Scan and news intervals apply to this mandate. History retention applies to every mandate.";
  fill(m.settings);
  drawMandates();
  const active = $("mandate-list").querySelector('[aria-pressed="true"]');
  const list = $("mandate-list");
  if (active && !$("mandate-panel").hidden &&
      (active.offsetTop < list.scrollTop || active.offsetTop + active.offsetHeight > list.scrollTop + list.clientHeight)) {
    list.scrollTop = active.offsetTop;
  }
  planEvidence();
}
async function changeMandate(action, fields = {}) {
  if (savingMandate) throw new Error("A save is already in progress.");
  savingMandate = true;
  try {
    const result = await request("/api/mandates", {
      id: selected.id, revision: selected.revision, action, ...fields
    });
    const oldId = selected.id;
    if (action !== "create" && result.revision !== selected.revision) delete lastChecks[oldId];
    if (action === "delete") roster = roster.filter((m) => m.id !== oldId);
    if (action === "create") roster.push(result);
    roster = roster.map((m) => m.id === result.id ? result : m);
    if (action === "feeds") {
      selected = result;
      fill(result.settings);
      drawMandates();
      planEvidence();
    } else if (action === "edit") {
      selected = result;
      instructions = result.question;
      titleField.value = result.name;
      privateForm.elements.mandate.value = result.question;
      savedQuestion = result.question;
      lastDraft = null;
      drawMandates();
      planEvidence();
    } else {
      chooseMandate(result);
    }
    return result;
  } finally { savingMandate = false; }
}
$("mandate-new").onclick = () => {
  if (draftChanged()) return message("Save or reset your changes before creating a mandate.", true);
  $("mandate-create").reset();
  $("copy-source").textContent = "Starts paused. If no market is identified or suggestions are off, the draft copies feeds from " + selected.name + ". Review before enabling.";
  $("create-error").textContent = "";
  $("new-mandate").showModal();
};
$("create-cancel").onclick = () => $("new-mandate").close();
$("mandate-create").onsubmit = async (e) => {
  e.preventDefault();
  const data = new FormData(e.currentTarget);
  try {
    await changeMandate("create", {from: selected.id, name: data.get("title"), question: data.get("question"), suggest_feeds: data.has("suggest")});
    $("new-mandate").close();
    location.hash = "/private";
    savedQuestion = selected.question;
    lastDraft = null;
    planEvidence();
  } catch (err) { $("create-error").textContent = err.message; }
};
$("mandate-toggle").onclick = async () => {
  if (draftChanged()) return message("Save or reset your changes before changing the mandate status.", true);
  if (!selected.enabled && !confirm("Enable " + selected.name + " with these public markets?\n" + marketNames(selected) + "\nReview Data feeds first if you need to change the requests.")) return;
  try {
    await changeMandate("enable", {enabled: !selected.enabled});
    message(selected.enabled ? "Enabled for the next scan." : "Paused. Any current scan may finish.");
  } catch (err) { message(err.message, true); }
};
$("mandate-delete").onclick = async () => {
  if (!confirm("Delete " + selected.name + " and its feed settings? Saved findings and evidence will remain.")) return;
  try { await changeMandate("delete"); message("Mandate deleted."); }
  catch (err) { message(err.message, true); }
};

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
  if (!result.markets.includes("prediction-markets"))
    result.extras = result.extras.filter((id) => id !== "event-moves");
  if (!result.extras.includes("event-moves"))
    result.extras = result.extras.filter((id) => id !== "event-news");
  if (!result.markets.includes("prediction-markets") || result.extras.includes("event-moves")) {
    result.event_limit = original.event_limit;
    result.event_ids = result.extras.includes("event-moves") ? [] : original.event_ids;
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
  form.elements.event_ids.disabled = form.elements.event_limit.disabled = !settings.markets.includes("prediction-markets") || settings.extras.includes("event-moves");
  $("eventNewsOption").hidden = !settings.extras.includes("event-moves");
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
      if (p.event_limit && !p.extras?.includes("event-moves"))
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
      if (settings.interval === 1200 && p.extras?.includes("reference") && p.commodities.some(s => ["GC=F","SI=F"].includes(s)))
        row(out, "Metals timer", "When installed, one extra spot quote per selected metal midway between scans.", "div");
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
  "tech-index": "QQQ benchmark", downloads: "Hugging Face model downloads",
  "openai": "OpenAI news",
  anthropic: "Anthropic newsroom",
  "google-ai": "Google AI news",
  "huggingface": "Hugging Face blog",
  "coreweave": "CoreWeave investor news",
  "oracle": "Oracle investor news",
  "lab-usage": "AI usage headlines via Google News",
  fed: "Federal Reserve", markets: "CNBC", jobs: "BLS jobs", cpi: "BLS CPI", hn: "Hacker News",
  releases: "BLS monthly data", macro: "Treasury yields and dollar index",
  "event-news": "Google News · fixed topics on every catalogue scan",
  "event-moves": "Polymarket and Kalshi · Politics, AI and macro · YES moves over 15% · Both prices from 10¢ to under 90¢ · $100 at each best ask",
  reference: "Independent spot quotes", books: "Event books and trades", execution: "Base quotes and receipts",
};
let evidenceTimer, evidenceVersion = 0, lastDraft, savedQuestion;
function planEvidence(retry = false) {
  if (!original) return;
  const question = privateForm.elements.mandate.value.trim(), settings = current(),
    draft = JSON.stringify([selected?.id, question, settings]);
  if (draft === lastDraft && retry !== true) return;
  lastDraft = draft;
  const version = ++evidenceVersion, out = $("evidence-plan"), apply = $("apply-evidence");
  apply.disabled = true;
  clearTimeout(evidenceTimer);
  out.replaceChildren();
  if (!question) return;
  evidenceTimer = setTimeout(async () => {
    try {
      const result = await request("/api/evidence", {question, settings, id: selected?.id, saved: savedQuestion === question, retry: retry === true});
      if (version !== evidenceVersion) return;
      const n = result.needs;
      const targets = [...n.stocks, ...n.commodities];
      if (n.events) targets.push(n.extras.includes("event-moves") ? "Polymarket and Kalshi" : "Polymarket " + n.event_ids.join(", "));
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
        if (draft !== JSON.stringify([selected?.id, privateForm.elements.mandate.value.trim(), current()])) return planEvidence();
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
    if (currentModel) await changeMandate("feeds", {settings});
    else fill((await request("/api/collection", {settings, previous: original})).settings);
    message("Collection saved. The next scan uses these settings unless the command overrides them.");
    await update();
  } catch (err) {
    message(err.message, true);
  }
};
privateForm.onsubmit = async (e) => {
  e.preventDefault();
  try {
    await changeMandate("edit", {name: titleField.value, question: privateForm.elements.mandate.value});
    message("Private instructions saved. Enabled mandates use them on the next scan.");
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
  currentModel = data.model;
  if (!savingMandate) {
    roster = data.mandates;
    lastChecks = data.mandate_checks || {};
    runHealth = data.mandate_runs || {};
    const match = roster.find((m) => m.id === selected?.id) || roster.find((m) => m.enabled) || roster[0];
    if (!selected || (!draftChanged() && selected.revision !== match.revision)) chooseMandate(match);
    else drawMandates();
    $("private-hint").textContent = currentModel ? "Model · " + currentModel : "Create a profile with ./edgeforager setup first.";
  }
  revision = data.activity.revision;
  const pricesOnly = movesOnly(data);
  $("desk-title").textContent = pricesOnly ? "Prediction" : "Market";
  $("desk-focus").textContent = pricesOnly ? "markets." : "research.";
  hosted = !pricesOnly && data.models.some((m) => m.id === data.model && m.backend === "bedrock");
  if (lead !== undefined && data.lead && data.lead !== lead) {
    motion("found");
    clearTimeout(celebration);
    celebration = setTimeout(() => {
      celebration = null;
      motion("idle");
    }, 3200);
  }
  lead = data.lead;
  $("markets").textContent = [...new Set(data.mandates.filter((m) => m.enabled).flatMap((m) => m.settings.markets))]
    .map((m) => (m === "prediction-markets" ? "prediction markets" : m))
    .join(" · ");
  if (!data.count || data.activity.preview) firstRun(data);
  findingOptions(data);
  if ($("findings").hidden) {
    $("count").textContent = data.count;
  } else {
    loadFindings(findingPage);
  }
  renderActivity(data);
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
const hoursForm = $("hours-form"),
  limitHours = $("hours-limit"),
  startTime = $("hours-start"),
  endTime = $("hours-end"),
  saveHours = $("hours-save");
let savedWindow, editingHours = false;
function hoursInputs() {
  startTime.disabled = endTime.disabled = !limitHours.checked;
  const overnight = limitHours.checked && endTime.value && endTime.value < startTime.value;
  $("hours-result").textContent = overnight ? "Ends the following day." : "";
  endTime.setCustomValidity(limitHours.checked && startTime.value === endTime.value ?
    "Choose different start and end times." : "");
}
hoursForm.oninput = () => {
  editingHours = true;
  hoursInputs();
};
function showHours({ hours, mode, scheduled, watching }) {
  const w = hours.window;
  $("hours-clock").textContent = "Research host time · " + hours.host_time;
  $("hours-current").textContent = w ? w.start + " – " + w.end + " daily" : "No daily limit";
  $("hours-state").textContent = mode !== "enabled" ? "Research is manually " + mode + "." :
    !watching && (!scheduled || hosted) ? "Saving hours does not start a watcher." :
    !hours.open ? "Outside working hours. Research can resume from " + w.start + "." :
    w ? "Research is allowed until " + w.end + "." : "Research can run at any time.";
  if (editingHours || (savedWindow !== undefined && savedWindow?.start === w?.start && savedWindow?.end === w?.end)) return;
  savedWindow = w;
  limitHours.disabled = saveHours.disabled = false;
  limitHours.checked = Boolean(w);
  startTime.value = w?.start || "08:00";
  endTime.value = w?.end || "20:00";
  hoursInputs();
}
hoursForm.onsubmit = async (event) => {
  event.preventDefault();
  if (pending || savedWindow === undefined) return;
  pending = true;
  controlVersion++;
  saveHours.disabled = limitHours.disabled = startTime.disabled = endTime.disabled = true;
  $("hours-result").textContent = "Saving…";
  const nextWindow = limitHours.checked ? { start: startTime.value, end: endTime.value } : null;
  try {
    const a = await request("/api/research", { action: "hours", previous: savedWindow, window: nextWindow });
    editingHours = false;
    savedWindow = undefined;
    showActivity(a);
    $("hours-result").textContent = nextWindow ? "Working hours saved." : "Daily limit removed.";
  } catch (error) {
    $("hours-result").textContent = error.message;
  } finally {
    pending = false;
    saveHours.disabled = limitHours.disabled = false;
    startTime.disabled = endTime.disabled = !limitHours.checked;
  }
};
function showActivity(a) {
  showHours(a.research);
  displayRunStatus(researchStatus(a));
  const { mode, scheduled, watching, workers, configured, hours } = a.research;
  const busy = a.scans || a.study || (a.collecting && watching);
  const stopping = mode === "stopped" && (workers || watching || busy);
  const active = (scheduled && configured && !hosted) || watching || workers || busy;
  const action = mode === "paused" ? "resume" : mode === "stopped" ? "restart" : active ? "pause" : "start";
  const labels = { pause: "Pause", resume: "Resume", restart: "Restart", start: "Start" };
  pitch.dataset.mode = mode;
  toggle.value = action;
  toggle.textContent =
    (hosted && !watching && mode !== "enabled" ? "Enable" : labels[action]) + " research";
  if (action === "pause") toggle.title = "Finish current work, then pause scans and studies.";
  else if (!hours.open) toggle.title = "Allow research during working hours.";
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
  let status, activitySummary;
  if (mode === "stopped") {
    status = stopping ? "Stopping research…" : "Research stopped. Your findings are saved.";
  } else if (mode === "paused") {
    status = busy
      ? "Pausing after the current work finishes…"
      : "Research paused. No new scans or studies will start.";
  } else if (configured && !hours.open) {
    status = busy ? "Working hours ended. Finishing cleanup…" :
      "Outside working hours. Research is allowed from " + hours.window.start + " to " + hours.window.end + " daily.";
  } else if (a.scans) {
    status = "Mo is checking the latest snapshot…";
  } else if (a.study) {
    status = "Mo is researching past observations…";
  } else if (a.collecting) {
    status = "Mo is collecting public market data…";
  } else if (!configured) {
    if (a.preview === "failed") activitySummary = "Collection failed. Retry from Findings or check your data feeds.";
    status = a.preview ? "Explore public quotes without AWS or a model." : "Create a profile to start research.";
  } else if (hosted && !watching) {
    status = ranked?.count && !ranked?.preview ? "Start Bedrock research in a terminal with --bedrock-region." : "Choose a region in Findings to test your model.";
  } else if (watching || scheduled) {
    const failed = roster.filter(m => m.enabled && runHealth[m.id] && !["Completed", "Waiting for market"].includes(runHealth[m.id].status));
    if (failed.length) activitySummary = "Research on · Some checks need attention.";
    status = failed.length ? "Research on · Check Activity for " + failed.map(m => m.name).join(", ") : lead
      ? "Research on · A validated finding is ready for review."
      : "Research on · Waiting for the next scan.";
  } else {
    status = workers ? "Mo is preparing research…" : "Start monitoring with your saved collection.";
  }
  const hoursWindow = hours.window;
  $("activity-hours").textContent = (hoursWindow ? hoursWindow.start + "–" + hoursWindow.end + " daily" : "No daily limit") +
    " · Host time " + hours.host_time;
  const live = (a.research.validating ? "Running a historical test. " : "") + (activitySummary || status);
  if ($("system-status").textContent !== live) $("system-status").textContent = live;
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
          if (version === controlVersion) {
            $("activity").textContent = $("system-status").textContent = "Dashboard refresh failed. " + error.message;
          }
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

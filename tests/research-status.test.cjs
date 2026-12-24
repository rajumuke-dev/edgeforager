const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const context = {};
vm.runInNewContext(fs.readFileSync(require.resolve("../rust/web/research-status.js"), "utf8"), context);
const state = (research, work = {}) =>
  context.researchStatus({ research: { configured: true, mode: "enabled", ...research }, ...work });
test("waiting between scans is distinct from running, idle and lost connection", () => {
  assert.equal(state({ scheduled: true })[0], "waiting");
  assert.equal(state({ workers: true, watching: true })[0], "waiting");
  assert.equal(state({})[1], "Idle");
  assert.equal(state({ configured: false })[1], "Setup needed");
  assert.equal(context.researchStatus(null)[0], "unknown");
});
test("actual work identifies its stage", () => {
  for (const [work, detail] of [
    [{ collecting: true }, "Collecting data"],
    [{ scans: 1 }, "Analysing a scan"],
    [{ study: true }, "Studying history"],
    [{ scans: 1, study: true }, "Scan and study"],
  ]) {
    const result = state({ watching: true }, work);
    assert.equal(result[1], "Running");
    assert.equal(result[2], detail);
  }
  assert.equal(state({ validating: true })[2], "Testing an idea");
});
test("pausing and stopping remain visible until workers finish", () => {
  assert.equal(state({ mode: "paused", watching: true }, { collecting: true })[1], "Pausing");
  assert.equal(state({ mode: "paused", scheduled: true, watching: true })[1], "Paused");
  assert.equal(state({ mode: "stopped", workers: true })[1], "Stopping");
  assert.equal(state({ mode: "stopped", scheduled: true })[1], "Stopped");
});
test("public preview is usable without a research profile", () => {
  assert.equal(state({configured:false, scheduled:true}, {preview:"ready"})[1], "Preview");
  assert.equal(state({configured:false}, {preview:"failed"})[1], "Retry needed");
  assert.equal(state({configured:false}, {preview:"collecting", collecting:true})[1], "Running");
});
test("working hours show the opening time and preserve manual holds", () => {
  const hours = { open: false, window: { start: "08:00", end: "20:00" } };
  assert.equal(state({ hours, scheduled: true })[2], "Opens at 08:00");
  assert.equal(state({ hours, watching: true }, { scans: 1 })[1], "Pausing");
  assert.equal(state({ hours, mode: "paused" })[1], "Paused");
  assert.equal(state({ hours, mode: "stopped" })[1], "Stopped");
  assert.equal(state({ hours: { open: true }, scheduled: true })[1], "Monitoring");
});

test("movement controls require a profile and an enabled movement-only roster", () => {
  const moves = {enabled: true, settings: {extras: ["event-moves", "event-news"]}};
  const other = {enabled: true, settings: {extras: []}};
  const show = (configured, ...mandates) =>
    context.movesOnly({ activity: { research: { configured } }, mandates });
  assert.equal(show(false, moves), false);
  assert.equal(show(true, {...other, enabled: false}, moves), true);
  assert.equal(show(true, {...moves, enabled: false}), false);
  assert.equal(show(true, other, moves), false);
});

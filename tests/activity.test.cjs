const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const context = {};
vm.runInNewContext(fs.readFileSync(require.resolve("../rust/web/activity.js"), "utf8"), context);
const result = context.activityResult;
const check = { id: "card-1", reason: "not-validated", stage: "costs", verdict: "REJECT" };

test("describe a rejection only when the alert record matches the decision", () => {
  const run = { status: "Completed", card_id: "card-1", verdict: "REJECT" };
  assert.match(result(run, check).detail, /didn’t cover costs/);
  assert.equal(result(run, check).report, "card-1");
  const newer = { ...run, card_id: "card-2", verdict: "REVIEW" };
  assert.equal(result(newer, check).detail, "");
  assert.equal(result(newer, check).label, "For review");
  assert.equal(result({ status: "Completed" }, check).report, undefined);
  assert.equal(result(null, check).report, "card-1");
  assert.equal(result(null, null).label, "No checks yet");
});

test("alert sent, digest queued and failed delivery remain distinct", () => {
  const run = { status: "Completed", card_id: "card-1", verdict: "REVIEW" };
  assert.equal(result(run, { ...check, sent: true }).detail, "Alert sent.");
  assert.match(result(run, { ...check, reason: "digest-queued" }).detail, /Queued/);
  assert.match(result(run, { ...check, reason: "failed" }).detail, /delivery failed/);
});

test("market closure and failures show the previous fresh decision separately", () => {
  const run = { status: "Waiting for market", stale: ["ORCL", "QQQ"], last_fresh_card: "card-old" };
  const waiting = result(run, check);
  assert.equal(waiting.report, "card-old");
  assert.ok(waiting.previous);
  assert.match(waiting.detail, /ORCL, QQQ/);
  assert.equal(waiting.tone, "");
  const missing = result({ ...run, status: "Missing prices", missing: ["AMD"], failures: 3 }, check);
  assert.equal(missing.tone, "neutral");
  assert.match(missing.detail, /AMD.*ORCL.*3 consecutive/);
  const deferred = result({ status: "Deferred", deferred: { reason: "Memory pressure", retry_at: 1796000000 } });
  assert.match(deferred.detail, /Memory pressure.*Retry after/);
  assert.doesNotMatch(deferred.detail, /Invalid Date/);
});

test("a price check without a decision reports its own counts", () => {
  const event_moves = { compared: 42, triggered: 0, thin: 3, sent: 0 };
  const row = result({ status: "Completed", event_moves }, check);
  assert.match(row.detail, /42 prices compared.*3 lacked sufficient liquidity/);
  assert.equal(row.report, undefined);
  assert.equal(row.label, "No alerts sent");
});

test("a price check uses singular wording for one price or one missing order book", () => {
  const one = result({ status: "Completed", event_moves: { compared: 1, triggered: 0, sent: 0, depth_unavailable: 1 } }, check);
  assert.match(one.detail, /^1 price compared · 0 qualified · 1 missing order book$/);
  const many = result({ status: "Completed", event_moves: { compared: 2, triggered: 0, sent: 0, depth_unavailable: 3 } }, check);
  assert.match(many.detail, /^2 prices compared · 0 qualified · 3 missing order books$/);
  const none = result({ status: "Completed", event_moves: { compared: 0, triggered: 0, sent: 0, depth_unavailable: 0 } }, check);
  assert.equal(none.detail, "0 prices compared · 0 qualified");
});

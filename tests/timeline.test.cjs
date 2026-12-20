const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const context = {};
vm.runInNewContext(fs.readFileSync(require.resolve("../rust/web/timeline.js"), "utf8"), context);
const { timelineGroups } = context;
const sessions = [
  { id: "A", start: 1000, end: 5000 },
  { id: "B", start: 2500, end: 6000 },
];
test("split on actual overlap, then merge the remaining work into time order", () => {
  const groups = timelineGroups(
    [
      { lane: "B", at: 3000 },
      { lane: "A", at: 1000, begin: true },
      { lane: "A", at: 3500 },
      { lane: "A", at: 5000, finish: true },
      { at: 7000 },
      { lane: "B", at: 5800 },
    ],
    sessions,
  );
  assert.equal(groups.length, 4);
  assert.equal(groups[0].event.at, 1000);
  assert.equal(groups[1].start, 2500);
  assert.equal(groups[1].end, 5000);
  assert.equal(groups[1].lanes.get("A").events.length, 2);
  assert.equal(groups[1].lanes.get("B").events.length, 1);
  assert.equal(groups[2].event.at, 5800);
  assert.equal(groups[3].event.at, 7000);
});
test("touching intervals and missing timestamps never imply overlap", () => {
  const rows = timelineGroups(
    [
      { lane: "A", at: 5000, finish: true },
      { lane: "B", at: 5000, begin: true },
      { lane: "B", at: NaN },
    ],
    [sessions[0], { id: "B", start: 5000, end: 8000 }],
  );
  assert(rows.every((r) => r.event));
  assert(Number.isNaN(rows.at(-1).event.at));
});

test("three concurrent workers can split, converge and continue individually", () => {
  const events = [
    { at: 2500, lane: "B", begin: true },
    { at: 3000, lane: "C", begin: true },
    { at: 3500, lane: "C", finish: true },
    { at: 4000, lane: "A" },
    { at: 5000, lane: "A", finish: true },
    { at: 6000, lane: "B", finish: true },
  ];
  const rows = timelineGroups(events, [...sessions, { id: "C", start: 3000, end: 3500 }]);
  assert.equal(rows.map((r) => r.lanes?.size || 1).join(), "2,3,2,1");
  assert.equal(rows[0].end, 3000);
  assert.equal(rows[2].start, 3500);
});

test("events in the same second stay outside a later overlap", () => {
  const rows = timelineGroups(
    [
      { at: 1000, lane: "A", begin: true },
      { at: 1050, lane: "B", begin: true },
      { at: 2000, lane: "A" },
    ],
    [sessions[0], { ...sessions[1], start: 1050 }],
  );
  assert.equal(rows[0].event.at, 1000);
  assert.equal(rows[1].start, 1050);
  assert.equal(rows[1].lanes.get("A").events[0].at, 2000);
});

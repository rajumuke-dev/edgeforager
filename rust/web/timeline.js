"use strict";

// Session boundaries come from the run. A common round, a shared tool result
// timestamp or two adjacent log lines do not establish concurrency.
function timelineGroups(events, sessions) {
  const spans = sessions.filter((s) => Number.isFinite(s.start) && Number.isFinite(s.end) && s.start < s.end);
  // Preserve the position of older untimed records without assigning them a
  // displayed timestamp or using them to establish overlap.
  let last = -Infinity;
  const sorted = events
    .map((event) => {
      if (Number.isFinite(event.at)) last = event.at;
      return { event, order: last };
    })
    .sort((a, b) => a.order - b.order);
  const groups = [];
  for (const { event } of sorted) {
    const active =
      event.lane && Number.isFinite(event.at)
        ? spans.filter((s) =>
            event.finish ? s.start < event.at && event.at <= s.end : s.start <= event.at && event.at < s.end,
          )
        : [];
    if (active.length < 2 || !active.some((s) => s.id === event.lane)) {
      groups.push({ event });
      continue;
    }
    let group = groups.at(-1);
    if (!group?.lanes || active.length !== group.lanes.size || !active.every((s) => group.lanes.has(s.id))) {
      // A third session may enter or leave in the middle of an overlap.
      // Limit the range to the period with exactly these participants.
      const boundaries = spans.flatMap((s) => [s.start, s.end]);
      const earlier = (t) => (event.finish ? t < event.at : t <= event.at);
      group = {
        start: Math.max(...boundaries.filter(earlier)),
        end: Math.min(...boundaries.filter((t) => !earlier(t))),
        lanes: new Map(active.map((s) => [s.id, { name: s.name, end: s.end, events: [] }])),
      };
      groups.push(group);
    }
    group.lanes.get(event.lane).events.push(event);
  }
  return groups;
}

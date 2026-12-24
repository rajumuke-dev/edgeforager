"use strict";

// A scheduled timer or a parked watcher is not evidence of a scan in progress.
function researchStatus(activity) {
  if (!activity) return ["unknown", "Status unavailable", "Check connection"];
  const { mode, scheduled, watching, workers, configured, validating, hours } = activity.research;
  const { scans, study, collecting } = activity;
  if (mode === "stopped" && (workers || watching || scans || study))
    return ["pending", "Stopping", "Finishing cleanup"];
  const closed = mode === "enabled" && hours?.open === false;
  if (closed && (scans || study || (collecting && watching)))
    return ["pending", "Pausing", "Finishing cleanup"];
  if (mode === "paused" && (scans || study || (collecting && watching)))
    return ["pending", "Pausing", "Finishing current work"];
  if (validating) return ["running", "Running", "Testing an idea"];
  if (scans && study) return ["running", "Running", "Scan and study"];
  if (scans) return ["running", "Running", "Analysing a scan"];
  if (study) return ["running", "Running", "Studying history"];
  if (collecting) return ["running", "Running", "Collecting data"];
  if (mode === "stopped") return ["off", "Stopped", "Research off"];
  if (mode === "paused") return ["paused", "Paused", "Research on hold"];
  if (closed && configured)
    return ["paused", "Outside hours", "Opens at " + hours.window.start];
  if (workers && !watching) return ["pending", "Preparing", "Research worker"];
  if (!configured && activity.preview) return activity.preview === "failed"
    ? ["unknown", "Retry needed", "Quote unavailable"]
    : ["off", "Preview", "Public quotes"];
  if (!configured) return ["off", "Setup needed", "No profile"];
  if (watching || scheduled) return ["waiting", "Monitoring", "Between scans"];
  return ["off", "Idle", "Ready to start"];
}

function movesOnly(data) {
  // A public preview can have saved feeds before a profile exists.
  if (!data.activity.research.configured) return false;
  const active = data.mandates.filter((m) => m.enabled);
  return active.length > 0 && active.every((m) => m.settings.extras.includes("event-moves"));
}

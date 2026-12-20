// The server supplies fixed status text. Never infer a finding from model prose.
(() => {
  const banner = document.querySelector(".banner");
  const mo = document.querySelector("#mo");
  const animate = moMotion(mo);
  const activity = document.querySelector("#activity");
  let report = document.querySelector("#report");
  let celebration;

  function show(state, message = "", team = false) {
    mo.toggleAttribute("data-team", team);
    animate(team ? "team" : state);
    if (mo.dataset.state !== state) mo.dataset.state = state;
    if (activity.textContent !== message) activity.textContent = message;
    activity.hidden = !message;
    report.hidden = Boolean(message);
  }

  async function read(path) {
    const response = await fetch(path, {signal: AbortSignal.timeout(8000)});
    if (!response.ok) throw new Error("Dashboard unavailable");
    return response;
  }

  async function update() {
    const {scans, study, revision} = await (await read("/mo.json")).json();
    if (scans > 0) {
      clearTimeout(celebration);
      const together = scans > 1 || study;
      show("searching", together ? "We’re looking for opportunities…" : "I’m looking for opportunities…", together);
      return;
    }
    if (revision !== banner.dataset.revision) {
      // Only refresh the cards and other panels after a write. Keep the SVG mounted.
      const html = await (await read("/")).text();
      const page = new DOMParser().parseFromString(html, "text/html");
      const next = page.querySelector("#report");
      const isNew = next.dataset.lead && next.dataset.lead !== report.dataset.lead;
      document.querySelector("main").replaceWith(page.querySelector("main"));
      banner.querySelector("a").replaceWith(page.querySelector(".banner a"));
      report.replaceWith(next);
      report = next;
      banner.dataset.revision = page.querySelector(".banner").dataset.revision;
      clearTimeout(celebration);
      if (isNew) {
        show("found");
        celebration = setTimeout(() => show("idle"), 3200);
        return;
      }
    } else if (mo.dataset.state === "found") {
      return;
    }
    if (study) show("studying", "We’re comparing ideas in the research vault…", true);
    else show("idle");
  }

  async function poll() {
    try {
      if (!document.hidden) await update();
    } catch {
      clearTimeout(celebration);
      show("idle", "I can’t reach the local dashboard. Retrying…");
    } finally {
      setTimeout(poll, 1200);
    }
  }
  poll();
})();

// Project the eyes separately onto the curved face, keeping both pupils on one target.
// The SVG's own pose is the still frame used without JavaScript or with reduced motion.
function moMotion(svg) {
  const part = name => svg.querySelector("#mo-" + name);
  const eyes = [part("left"), part("right")];
  const pupils = eyes.map(eye => eye.querySelector("use"));
  const mouth = part("mouth"), head = part("nod"), curl = part("curl");
  const body = part("float"), shadow = part("shadow"), arm = part("point");
  const star = part("light"), sparks = part("sparks");
  const reduced = matchMedia("(prefers-reduced-motion: reduce)");
  const translate = (x, y) => `translate(${x} ${y})`;
  const move = (node, transform) => node.setAttribute("transform", transform);
  const smooth = x => (1 - Math.cos(Math.PI * Math.min(1, Math.max(0, x)))) / 2;
  const pulse = (t, a, b, c, d) => smooth((t-a)/(b-a)) - smooth((t-c)/(d-c));

  function look(yaw, gaze, down, blink, smile) {
    const turn = yaw * yaw;
    eyes.forEach((eye, i) => {
      const side = i ? 1 : -1;
      const angle = .66 * yaw + side * .45;
      const x = 172 * Math.sin(angle) + 4 * yaw;
      const y = 44 - 30 * turn - side * yaw * 30 + down * 6;
      const width = Math.cos(angle) + .04;
      const height = (1 - .08 * turn) * (1 - .97 * blink);
      const tilt = -side * 14 * turn + 4 * yaw;
      move(eye, translate(x, y) + `rotate(${tilt}) scale(${width} ${height})`);
      // Compensate for the rotation of each eye, especially the far eye in profile.
      const r = tilt * Math.PI / 180;
      const dx = 39 * gaze - side * 3, dy = down * 31 - 5 * turn + side * yaw * 5;
      move(pupils[i], translate(dx * Math.cos(r) + dy * Math.sin(r),
                               dy * Math.cos(r) - dx * Math.sin(r)));
    });
    move(mouth, translate(108 * yaw, 125 - 23 * turn + down * 4) +
      `rotate(${-28 * yaw}) scale(${.91 + smile * .28} ${.76 + smile * .95})`);
  }

  function pose(state, seconds) {
    const search = state === "searching", found = state === "found";
    const t = seconds % 4.8;
    const left = search ? pulse(t, .08, .86, 1.84, 2.67) : 0;
    const low = search ? pulse(t, 3.39, 3.86, 4.15, 4.76) : 0;
    const yaw = 1 - left * 1.92 - low * .94;
    const gaze = search ? 1 - 2 * pulse(t, 0, .48, 1.71, 2.24) - .9 * low : 1;
    const down = low - .53 * pulse(t, .95, 1.3, 1.64, 1.93) * left;
    const blink = search ? pulse(t, 1.86, 1.95, 1.98, 2.07) + pulse(t, 4.2, 4.28, 4.31, 4.4) : 0;
    const hop = found ? pulse(t, .1, .44, .46, .78) + .48 * pulse(t, .78, 1, 1.02, 1.35) : 0;
    const lift = search ? 15 * Math.sin(t * Math.PI / 1.2) : 64 * hop;
    const reach = search ? 47 + 13 * left - 44 * pulse(t, 2.23, 2.89, 3.32, 3.97)
                         : found ? 48 * (1 - smooth(t / .42)) + 12 * hop : 0;
    look(yaw, gaze, down, blink, search ? 0 : found ? 1 : .6);
    move(body, translate(548 - 25 * left, 548 - lift));
    move(head, `rotate(${-4 * left + 3 * low - 4 * hop})`);
    move(curl, translate(-22 * left, 0) + `rotate(${-6 * hop - 4 * left} 0 -112)`);
    const extension = search ? .69 - .25 * left + .31 * pulse(t, 2.23, 2.89, 3.32, 3.97) : 1;
    move(arm, `translate(100 120) rotate(${reach}) scale(${extension} 1) translate(-100 -120)`);
    move(shadow, translate(545 - 19 * left, 862) + `rotate(-14) scale(${1 - .003 * lift})`);
    const glow = found ? pulse(t, .12, .42, .43, .8) : 0;
    move(star, translate(910, 535) + `scale(${found ? smooth(t/.34) + .22 * glow : 1})`);
    move(sparks, translate(910, 535) + `scale(${.2 + smooth((t-.22)/.89)}) rotate(${25 * t})`);
    sparks.setAttribute("opacity", found ? pulse(t, .22, .45, .61, 1.14) : 0);
  }

  let state, frame;
  function play(next, force = false) {
    if (!force && next === state) return;
    cancelAnimationFrame(frame);
    state = next;
    if (state === "team") return; // The group has its own independent SVG animation.
    if (reduced.matches || state === "idle") {
      pose(state, 1.8);
      return;
    }
    const start = performance.now();
    let last = -Infinity;
    function tick(now) {
      const elapsed = Math.max(0, (now - start) / 1000);
      // Keep rendering work bounded on high refresh rate displays.
      if (now - last >= 30 || (state !== "searching" && elapsed >= 1.5)) {
        last = now;
        pose(state, elapsed);
      }
      if (state === "searching" || elapsed < 1.5) frame = requestAnimationFrame(tick);
    }
    frame = requestAnimationFrame(tick);
  }
  play("idle");
  reduced.addEventListener("change", () => play(state, true));
  return play;
}

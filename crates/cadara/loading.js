// The page sends progress while the program downloads, then the position of the
// app's mark on its first frame. The worker keeps drawing while the page is busy.
function startLoadingAnimation(loading) {
  const canvas = loading.querySelector("canvas");
  const size = () => ({ width: innerWidth, height: innerHeight, ratio: Math.min(2, devicePixelRatio || 1) });
  let worker;
  const resize = () => worker.postMessage(size());
  function stop() {
    removeEventListener("resize", resize);
    worker?.terminate();
    worker = null;
  }
  try {
    const code = "const receive = (" + model + ")(); onmessage = (e) => receive(e.data);";
    const url = URL.createObjectURL(new Blob([code], { type: "text/javascript" }));
    try {
      worker = new Worker(url);
    } finally {
      URL.revokeObjectURL(url);
    }
    worker.onmessage = remove;
    worker.onerror = (error) => {
      error.preventDefault();
      stop();
      if (loading.classList.contains("landing")) remove();
    };
    const drawing = canvas.transferControlToOffscreen();
    worker.postMessage({ canvas: drawing, still: matchMedia("(prefers-reduced-motion: reduce)").matches, ...size() }, [drawing]);
    addEventListener("resize", resize);
  } catch {
    stop();
  }

  function remove() {
    stop();
    loading.remove();
  }

  function land(at) {
    if (!worker || matchMedia("(prefers-reduced-motion: reduce)").matches) return remove();
    loading.classList.add("landing");
    worker.postMessage({ land: at });
    setTimeout(remove, 4000);
  }

  return { progress: (part) => worker?.postMessage({ progress: part }), land, stop, remove };

  // Sent to the worker as source, so everything it uses lives inside this function.
  function model() {
    const INK = "#141414", TEAL = "#1f6f78", WALL = "#e8e5dc", PAPER = "#efeeeb";
    // The corners of an H from the top left: its width, height, legs, and where its bar begins and how thick it is.
    const letter = (w, h, leg, top, bar) => [
      [0, 0], [leg, 0], [leg, top], [w - leg, top], [w - leg, 0], [w, 0],
      [w, h], [w - leg, h], [w - leg, top + bar], [leg, top + bar], [leg, h], [0, h],
    ];
    const placed = (corners, scale, x, y) => corners.map((p) => [p[0] * scale + x, p[1] * scale + y]);
    // site/logo.svg, 64 units wide: a big H with depth and a small one in its doorway.
    const SMALL = 0.34, LINE = 0.55, DEPTH = [9, -7], FLOOR = 59.8;
    const shape = letter(42, 46, 10.5, 10, 8.5);
    // Center the small H in the opening, including its right side in the width.
    const left = 6.5 + (42 - (42 + DEPTH[0]) * SMALL) / 2;
    const solid = { big: placed(shape, 1, 6.5, FLOOR - 46), small: placed(shape, SMALL, left, FLOOR - 46 * SMALL) };
    // crates/icara/marks/hinagata.svg, the flat one the app draws in its header.
    const flat = { big: letter(58, 60, 14, 12, 12).map((p) => [p[0] + 3, p[1] + 2]), small: placed(letter(58, 60, 15, 20, 16), 0.4, 20.4, 38) };
    // The sides that show, farthest first, as the corners they start and end at.
    const SIDES = [[9, 10], [2, 3], [1, 2], [0, 1], [4, 5], [5, 6]];
    const clamp = (t) => Math.max(0, Math.min(1, t));
    const mix = (a, b, t) => a + (b - a) * t;
    const smooth = (t) => t * t * t * (t * (6 * t - 15) + 10);
    const out = (t) => 1 - (1 - t) ** 3;
    let context, width, height, ratio, still, begun, before;
    let target = 0, drawn = 0, landing = null, loaded = null, pending = false;

    // Where the 64 units lie on screen: on the floor while it loads, on the logo at the end.
    function pose(t) {
      const fit = Math.min(width / 88, height / 108, 9);
      const start = { x: width / 2 - 32 * fit, y: floor() - FLOOR * fit, scale: fit };
      const at = landing && landing.at;
      const end = at ? { x: at.x, y: at.y, scale: at.width / 64 } : { x: width / 2, y: height / 2, scale: 0 };
      return { x: mix(start.x, end.x, t), y: mix(start.y, end.y, t), scale: mix(start.scale, end.scale, t) };
    }

    const floor = () => Math.round(height * 0.72);

    function trace(points, closed) {
      context.beginPath();
      points.forEach((p, i) => (i ? context.lineTo(p[0], p[1]) : context.moveTo(p[0], p[1])));
      if (closed) context.closePath();
    }

    function stroke(points, size, color) {
      if (points.length < 2 || size <= 0) return;
      trace(points);
      context.lineWidth = size;
      context.strokeStyle = color;
      context.stroke();
    }

    function fill(points, color) {
      trace(points, true);
      context.fillStyle = color;
      context.fill();
    }

    const far = (a, b) => Math.hypot(b[0] - a[0], b[1] - a[1]);
    const long = (points) => points.slice(1).reduce((sum, p, i) => sum + far(points[i], p), 0);

    // The first `part` of a line of points, from 0 to 1.
    function begin(points, part) {
      let left = long(points) * clamp(part);
      const made = [points[0]];
      for (let i = 1; i < points.length && left > 0; i += 1) {
        const step = far(points[i - 1], points[i]);
        const t = Math.min(1, left / step);
        made.push([mix(points[i - 1][0], points[i][0], t), mix(points[i - 1][1], points[i][1], t)]);
        left -= step;
      }
      return made;
    }

    function draw(now) {
      begun ??= now;
      const step = Math.min(50, now - (before ?? now));
      before = now;
      const age = still ? 1e4 : now - begun;
      pending = false;
      // Trace the profile during download. The depth is a separate step while Wasm starts.
      drawn = still ? target : mix(drawn, target, 1 - Math.exp(-step / (landing ? 55 : 165)));
      if (target - drawn < 0.001) drawn = target;
      const ready = loaded === null ? 0 : clamp((now - loaded) / 550);
      // Counted in steps, so a stall as the app starts pauses the flight and doesn't skip it.
      if (landing) landing.flown += step;
      const fly = landing ? clamp(landing.flown / 500) : 0;
      const t = smooth(fly);
      const depth = still ? 1 : smooth(Math.max(ready, clamp(fly * 4)));
      const view = pose(t);
      const on = (points) => points.map((p) => [view.x + p[0] * view.scale, view.y + p[1] * view.scale]);

      context.setTransform(ratio, 0, 0, ratio, 0, 0);
      context.clearRect(0, 0, width, height);
      context.lineCap = context.lineJoin = "round";
      // Uncover the app as the drawing folds into the mark on its header.
      if (landing?.at) {
        const { x, y, width, height } = landing.at;
        context.fillStyle = PAPER;
        context.fillRect(x, y, width, height);
      }
      context.globalAlpha = 1 - smooth(clamp(fly / 0.6));
      context.fillStyle = WALL;
      context.fillRect(0, 0, width, height);
      context.fillStyle = PAPER;
      context.fillRect(0, floor(), width, height);
      context.fillStyle = INK;
      context.fillRect(0, floor() - 1, width, 2);
      context.globalAlpha = 1;

      const between = (name) => solid[name].map((p, i) => [mix(p[0], flat[name][i][0], t), mix(p[1], flat[name][i][1], t)]);
      const deep = DEPTH.map((v) => v * (1 - t) * view.scale);
      const back = (p, size = 1) => [p[0] + deep[0] * size, p[1] + deep[1] * size];
      const [big, grown] = [on(between("big")), still ? 1 : out(clamp(age / 520))];
      // The small one grows out of the floor before the pen starts.
      const base = on([[31.7, FLOOR]])[0];
      const small = on(between("small")).map((p) => p.map((v, k) => mix(base[k], v, grown)));

      const pen = LINE * view.scale * (1 - t);
      const front = [...big, big[0]];
      const edge = still ? 1 : Math.max(drawn, smooth(clamp(fly * 5)));
      if (depth > 0) {
        for (const [a, b] of SIDES) {
          const side = [big[a], big[b], back(big[b], depth), back(big[a], depth)];
          fill(side, a === 1 || a === 5 || a === 9 ? "#cedad8" : "#f8f8f5");
          stroke([...side, side[0]], pen * depth, INK);
        }
      }
      fill(big, WALL);
      context.globalAlpha = depth;
      fill(big, "#fff");
      context.globalAlpha = 1;
      // Its lines grow inwards until it is solid.
      if (t > 0) {
        context.save();
        trace(big, true);
        context.clip();
        stroke(front, 32 * t * view.scale, INK);
        context.restore();
      }
      if (!still && depth < 1) {
        // Light construction lines show which corners of the two models correspond.
        context.globalAlpha = 0.24 * grown * (1 - depth);
        context.setLineDash([4, 5]);
        stroke(front, 1.5, INK);
        for (const i of [0, 1, 4, 5]) stroke([small[i], big[i]], 1, INK);
        context.setLineDash([]);
        context.globalAlpha = 1;
      }
      const part = begin(front, edge);
      stroke(part, pen, INK);
      if (edge < 1) {
        context.beginPath();
        context.arc(...part.at(-1), Math.max(3, pen * 1.45), 0, 2 * Math.PI);
        context.fillStyle = TEAL;
        context.fill();
      }
      for (const [a, b] of SIDES) fill([small[a], small[b], back(small[b], SMALL * grown), back(small[a], SMALL * grown)], INK);
      fill(small, TEAL);

      if (fly === 1) {
        postMessage("arrived");
      } else if (landing || (!still && (age < 520 || drawn < target || (loaded !== null && ready < 1)))) {
        schedule();
      }
    }

    function schedule() {
      if (!pending) requestAnimationFrame(draw);
      pending = true;
    }

    return function receive(message) {
      if (message.canvas) {
        context = message.canvas.getContext("2d");
        still = message.still;
      }
      if (message.width) {
        [width, height, ratio] = [message.width, message.height, message.ratio];
        context.canvas.width = Math.round(width * ratio);
        context.canvas.height = Math.round(height * ratio);
      }
      if (message.progress !== undefined) {
        target = Math.max(target, message.progress);
        if (message.progress >= 1) loaded ??= performance.now();
      }
      if (message.land !== undefined && !landing) {
        landing = { at: message.land, flown: 0 };
        target = 1;
      }
      schedule();
    };
  }
}

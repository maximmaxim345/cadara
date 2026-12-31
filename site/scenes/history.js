// Reshape the shade and rewind its history to the first sketch.
import { OUTLINE, widened } from "../lamp.js";
import { apply } from "../render.js";
import { between, during, fit, mix, ramp } from "./motion.js";
import { model } from "./model.js";
import { fade, line } from "./overlay.js";

export function history(at, layout, lamp, final) {
  const { room, front, whole } = layout;
  const [x, y, z] = lamp.move;
  // Seen from above, so the outline of the rim shows. What the app asks fits below it.
  const asked = Math.min(90, room.h * 0.2);
  const close = fit({ ...room, y: room.y - asked / 2, h: room.h - asked }, [x + 6, y, z - 6], [400, 370], -52, 27);
  const back = ramp(at, 5.12, 5.5) - ramp(at, 5.68, 5.96);
  const pin = lamp.move;
  let look = between(layout, front, close, ramp(at, 4.02, 4.28), pin);
  if (at > 4.86) look = between(layout, close, whole, ramp(at, 4.86, 5.08), pin);
  // The timeline lies below the lamp.
  const sketch = fit(room, [x + 40, y, z], [330, 380], 0, 0);
  if (back > 0) look = between(layout, whole, sketch, ramp(back, 0.42, 0.8), pin);
  // On the way back the shade is square until its corners return to the circle.
  const square = final.square * (1 - ramp(back, 0.04, 0.18));
  const early = ramp(back, 0.04, 0.24);
  const view = model(lamp, look, {
    wide: mix(final.wide, 105, early),
    deep: mix(final.deep, 1, early),
    foot: mix(final.foot, 1, early),
    square,
    back,
    quiet: during(at, 4.1, 4.86, 0.16),
  });
  return { views: [view], back };
}

export function sketch(at, room, seen, overlay) {
  const { at3, mark, tag, tags, touch, stage } = overlay;
  // The first sketch of the shade changes from a circle to a square.
  {
    const rim = mark("rim");
    const shown = during(at, 4.24, 4.62, 0.07);
    if (fade(rim, shown)) {
      const view = seen.views[0];
      const radius = widened(105, -69, view.wide) + 3;
      const points = Array.from({ length: 96 }, (_, i) => {
        const angle = (i / 96) * 2 * Math.PI;
        const [c, s] = [Math.cos(angle), Math.sin(angle)];
        const reach = radius * mix(1, Math.min(1, 0.7518 / Math.max(Math.abs(c), Math.abs(s))), view.square);
        return at3(view, apply(view.stand, [reach * c, reach * s, 1 - 70 * view.deep]));
      });
      rim.setAttribute("d", `${line(...points)}Z`);
    }
  }
  {
    // The only step that asks, at the edge it is about.
    const asks = ramp(at, 4.62, 4.66) - ramp(at, 4.8, 4.84);
    const view = seen.views[0];
    if (asks > 0 && view) {
      // Hidden it has no height.
      fade(tags.check, asks);
      const edge = at3(view, apply(view.stand, [0, -0.76 * view.wide, 1 - 60 * view.deep]));
      const below = Math.min(edge[1] + 54, room.y + room.h / 2 - tags.check.offsetHeight);
      tag("check", asks, [edge[0], below], [0.5, 0]);
      const button = tags.check.querySelector("b");
      const [box, own] = [stage.getBoundingClientRect(), button.getBoundingClientRect()];
      touch("tap", during(at, 4.72, 4.79, 0.02), [own.left - box.left + own.width * 0.6, own.top - box.top + own.height * 0.6], ramp(at, 4.745, 4.765));
    } else {
      tag("check", 0);
      touch("tap", 0);
    }
  }

  // The sketch the shade began with.
  {
    const view = seen.views[0];
    const inked = seen.back ? ramp(seen.back, 0.72, 0.92) : 0;
    const on = (r, h) => at3(view, apply(view.stand, [r, 0, h]));
    if (fade(mark("sketch"), inked)) mark("sketch").setAttribute("d", `${line(...OUTLINE.map(([r, h]) => on(r, h)))}Z`);
    if (fade(mark("axis"), inked)) mark("axis").setAttribute("d", line(on(0, -88), on(0, 116)));
  }

  // The first sketch belongs to the part, whose history starts before the assembly's.
  tag("history", ramp(seen.back ?? 0, 0.48, 0.68), [room.x, room.y + room.h / 2 - 33], [0.5, 1]);
}

export function timeline(at, room, back, { mark }) {
  // One line with a mark for every change, and later a second one beside it.
  const track = mark("track");
  const [marks, past, handle, side, sideMarks] = ["marks", "past", "handle", "side", "side-marks"].map((name) => mark(name));
  const shown = ramp(at, 5.02, 5.1) - ramp(at, 6.81, 6.96);
  const visible = [track, marks, past, handle].map((element) => fade(element, shown));
  const steps = 26;
  const long = Math.min(room.w * 0.9, 640);
  const [x, y] = [room.x - long / 2, room.y + room.h / 2 - (at < 6 ? 10 : mix(10, 26, ramp(at, 6.02, 6.14)))];
  const step = (i) => x + (long * i) / steps;
  if (visible[0]) {
    const here = steps * (1 - 0.985 * back);
    const dots = (from, to) => Array.from({ length: Math.max(0, to - from) }, (_, i) => `M${step(from + i).toFixed(1)} ${y}h0`).join("");
    const until = Math.floor(here + 0.001) + 1;
    track.setAttribute("d", line([x, y], [x + long, y]));
    past.setAttribute("d", dots(0, until));
    marks.setAttribute("d", dots(until, steps + 1));
    handle.setAttribute("d", line([step(here), y - 15], [step(here), y + 15]));
  }
  // The new branch leaves the line in the middle and stays separate.
  const drawnTo = ramp(at, 6.1, 6.5);
  const branch = fade(side, drawnTo > 0 ? shown : 0);
  fade(sideMarks, branch ? shown : 0);
  const under = y + 24;
  if (branch) {
    const [from, to] = [step(12), mix(step(14), step(23), drawnTo)];
    side.setAttribute("d", `M${from} ${y}C${from + 18} ${y} ${from + 12} ${under} ${from + 34} ${under}H${to}`);
    const count = Math.floor(8 * drawnTo);
    sideMarks.setAttribute("d", Array.from({ length: count }, (_, i) => `M${step(15 + i).toFixed(1)} ${under}h0`).join(""));
  }
}

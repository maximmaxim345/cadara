// Shared timing and camera moves. One unit of "at" is one chapter.
import { camera, project } from "../render.js";

export const clamp = (t, low = 0, high = 1) => Math.max(low, Math.min(high, t));
export const mix = (a, b, t) => a + (b - a) * t;
export const blend = (a, b, t) => a.map((v, i) => mix(v, b[i], t));
const ease = (t) => t * t * (3 - 2 * t);
export const ramp = (at, from, to) => ease(clamp((at - from) / (to - from)));
// There and back: 1 between `on` and `off`.
export const during = (at, on, off, lasts = 0.08) => ramp(at, on, on + lasts) - ramp(at, off, off + lasts);

/** A camera that shows `size` millimetres around `target` in a part of the free space. */
export function fit(box, target, size, yaw, pitch) {
  return { target, distance: 1500, yaw, pitch, scale: Math.min(box.w / size[0], box.h / size[1]), center: [box.x, box.y] };
}

/** The camera on the way from `a` to `b`, whose foot of the lamp goes straight from its spot on the screen to the next one. */
export function between({ width, height }, a, b, t, pin = [0, 0, 0]) {
  if (t <= 0) return a;
  if (t >= 1) return b;
  const spot = (view) => project(camera(view, width, height), pin, width, height);
  const now = { scale: Math.exp(mix(Math.log(a.scale), Math.log(b.scale), t)), target: blend(a.target, b.target, t), center: [0, 0] };
  for (const key of ["distance", "yaw", "pitch"]) now[key] = mix(a[key], b[key], t);
  const off = spot(now);
  now.center = blend(spot(a), spot(b), t).map((v, i) => v - off[i]);
  return now;
}

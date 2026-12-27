// Keep the wall mount on its own branch and return to the desk lamp for the render.
import { between, during, mix, ramp } from "./motion.js";
import { model } from "./model.js";

export function branches(at, layout, lamp, final) {
  const { room, whole, photo } = layout;
  const views = [];
  const apart = ramp(at, 6.04, 6.32) - ramp(at, 6.71, 7.03);
  const mount = ramp(at, 6.18, 6.5);
  const stacked = room.h > room.w * 1.16;
  const scale = stacked ? Math.min(room.w / 1020, (room.h - 56) / 1160) : Math.min(room.w / 1680, (room.h - 56) / 710);
  const left = { ...whole, scale, center: [room.x - (stacked ? 0 : 490) * scale, room.y - 20 - (stacked ? 245 * scale : 0)] };
  const right = { ...whole, scale, target: [-408 * mount, 0, 250 - 228 * mount], center: [room.x + (stacked ? 44 : 393) * scale, room.y - 20 + (stacked ? 320 * scale : 0)] };
  const restore = ramp(at, 6.72, 7.04);
  const desk = between(layout, whole, left, apart);
  const look = between(layout, desk, photo, restore);
  views.push(model(lamp, look, {
    wide: mix(final.wide, 105, restore),
    deep: mix(final.deep, 1, restore),
    foot: mix(final.foot, 1, restore),
    square: 1 - restore,
  }));
  const branch = during(at, 6.1, 6.71, 0.17);
  if (branch > 0) {
    const other = between(layout, whole, right, ramp(at, 6.04, 6.32));
    views.push(model(lamp, other, { ...final, mount, solid: branch }));
  }
  return { views };
}

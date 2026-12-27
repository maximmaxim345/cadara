// Match the camera to the ray traced pictures, then return to the opening pose.
import { PHOTO, SCREEN } from "../photos.js";
import { between, blend, clamp, during, mix, ramp } from "./motion.js";
import { model } from "./model.js";
import { fade } from "./overlay.js";

export const PHONE_FADE = [7.95, 8.14];

/** The photo covers the stage, with its lamp in the free space as far as its edges allow. */
export function photoFrame(width, height, room) {
  const { size, lamp: box } = PHOTO;
  const scale = Math.max(width / size[0], height / size[1], Math.min(room.w / (box[2] - box[0]), (room.h - 62) / (box[3] - box[1])) * 0.98);
  const top = Math.min(room.y - 31 - ((box[1] + box[3]) / 2) * scale, height - 10 - box[3] * scale);
  return {
    scale,
    left: clamp(room.x - ((box[0] + box[2]) / 2) * scale, width - size[0] * scale, 0),
    top: clamp(top, height - size[1] * scale, 0),
  };
}

export function photoLook({ scale, left, top }) {
  const { look } = PHOTO;
  return { ...look, scale: look.scale * scale, center: [left + look.center[0] * scale, top + look.center[1] * scale] };
}

/** Move the phone into the light with the center of the model over the opening drawing. */
function handset(at, { room, tall, start }) {
  const shape = SCREEN.size[0] / SCREEN.size[1];
  const high = room.h * (tall ? 0.96 : 0.92);
  // The frame retreats more slowly than it travels. Keep its bottom on the way to the
  // floor so the lamp is still large when it leaves the screen and continues down to the desk.
  const travel = ramp(at, 7.85, 8.36);
  const h = mix(high, start.scale * 530, ramp(at, 7.85, 8.56));
  const x = mix(room.x, start.foot[0] - start.scale * 87, travel);
  const bottom = mix(room.y + high / 2, start.foot[1], travel);
  return [x - h * shape / 2, bottom - h, h * shape, h];
}

function phoneLook([x, y, w]) {
  const { look, size } = SCREEN;
  const ratio = w / size[0];
  return { ...look, scale: look.scale * ratio, center: [x + look.center[0] * ratio, y + look.center[1] * ratio] };
}

export function ending(at, layout, lamp, developed) {
  const { front, start, photo } = layout;
  if (developed && at < PHONE_FADE[0]) return { views: [] };
  // The phone fades over a solid model seen through the exact camera on its screen. Only
  // once the photo is gone does the camera turn back to the front, pivoting about the lamp.
  const opening = { ...front, scale: start.scale, center: start.foot };
  const from = developed ? phoneLook(handset(at, layout)) : photo;
  const turn = ramp(at, developed ? PHONE_FADE[1] : 7.88, 8.5);
  const look = between(layout, from, opening, turn, SCREEN.look.target);
  return { views: [model(lamp, look, { line: mix(0.65, 1.5, turn) })] };
}

/** The photo comes in behind a line, over the drawing it matches, then turns out to be on a phone. */
export function photograph(at, layout, developed, { shot, photo, screen }) {
  const { width, height, cover } = layout;
  const open = developed ? ramp(at, 7.21, 7.39) : 0;
  if (!fade(shot, open > 0 ? 1 - ramp(at, ...PHONE_FADE) : 0)) return;
  const out = ramp(at, 7.42, 7.64);
  const { size } = PHOTO;
  const hand = handset(at, layout);
  const frame = blend([0, 0, width, height], hand, out);
  // On the phone the lamp lies where the app has it on its screen, so the two pictures become one.
  const local = phoneLook([0, 0, hand[2]]);
  const inner = local.scale / PHOTO.look.scale;
  const scale = mix(cover.scale, inner, out);
  const [left, top] = [cover.left, cover.top].map((v, i) => mix(v, local.center[i] - PHOTO.look.center[i] * inner, out));
  screen.style.opacity = ramp(at, 7.62, 7.7);
  Object.assign(shot.style, {
    left: `${frame[0]}px`,
    top: `${frame[1]}px`,
    width: `${frame[2]}px`,
    height: `${frame[3]}px`,
    borderRadius: `${hand[2] * 0.12 * out}px`,
    boxShadow: `0 0 0 ${Math.max(2, hand[2] * 0.022) * out}px #141414`,
    clipPath: open < 1 ? `inset(0 0 0 ${(1 - open) * 100}%)` : "none",
  });
  Object.assign(photo.style, { width: `${size[0] * scale}px`, height: `${size[1] * scale}px`, transform: `translate(${left}px, ${top}px)` });
}

export function viewMenu(at, room, { tag, tags, touch }) {
  // The choice is optional. Only the button and selected row of the View menu appear.
  const choice = during(at, 6.96, 7.19, 0.08);
  const spot = [room.x, room.y + room.h / 2 - 10];
  tag("choice", choice, spot, [0.5, 1]);
  tags.choice.lastElementChild.classList.toggle("picked", at >= 7.16);
  touch("select", during(at, 7.06, 7.18, 0.04), [spot[0] + 63, spot[1] - 14], ramp(at, 7.11, 7.16));
}

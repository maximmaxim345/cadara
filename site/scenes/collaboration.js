// From the drawing into the two screens, through the edits and back to the assembly.
import { widened } from "../lamp.js";
import { apply, times, turned } from "../render.js";
import { between, blend, clamp, during, mix, ramp } from "./motion.js";
import { model, PAPER } from "./model.js";
import { fade } from "./overlay.js";

export const WALL = [232, 229, 220];
const LIGHT = [255, 250, 240];
const SLATE = [[0.27, 0.285, 0.33], [0.47, 0.495, 0.58]];
const VIOLET = [0.48, 0.24, 0.78];

// The screens of the app in media/: their shape, and where the lamp's foot and how large a millimetre is on them.
const SCREENS = {
  laptop: { shape: 1440 / 900, foot: [0.634, 0.835], scale: 0.000724 },
  phone: { shape: 390 / 844, foot: [0.62, 0.66], scale: 0.001371 },
};

/** Match the lamp to the app's viewport inside the device. */
const inside = (screen, box) => ({
  target: [0, 0, 0],
  distance: 1500,
  yaw: 0,
  pitch: 0,
  scale: screen.scale * box[2],
  center: [box[0] + screen.foot[0] * box[2], box[1] + screen.foot[1] * box[3]],
});

/** The screen that shows the lamp with its foot at `foot` and `scale` pixels to a millimetre. */
function around(screen, foot, scale) {
  const wide = scale / screen.scale;
  const high = wide / screen.shape;
  return [foot[0] - screen.foot[0] * wide, foot[1] - screen.foot[1] * high, wide, high];
}

/** Where the two devices stand in the free space. */
function devices(room, tall) {
  // Leave space for the connection above the screens and the draft label below them.
  const share = tall ? 0.48 : 0.39;
  const wide = Math.min(room.w / (1.23 + share), Math.max(60, room.h - 84) * SCREENS.phone.shape / share);
  const high = wide / SCREENS.laptop.shape;
  const hand = wide * share;
  const left = room.x - (1.04 * wide + hand * 1.03) / 2;
  // Match the top edges of the bezels so both names sit the same distance above them.
  const top = room.y + 2 - hand / SCREENS.phone.shape / 2;
  const laptopTop = top - hand * 0.03 + wide * 0.009;
  return {
    laptop: [left, laptopTop, wide, high],
    phone: [left + wide * 1.12, top, hand, hand / SCREENS.phone.shape],
  };
}

/** A box on the way from `a` to `b` that grows evenly around the lamp's foot. */
function resized(a, b, t) {
  const foot = (box) => [box[0] + SCREENS.laptop.foot[0] * box[2], box[1] + SCREENS.laptop.foot[1] * box[3]];
  const scale = Math.exp(mix(Math.log(a[2]), Math.log(b[2]), t)) * SCREENS.laptop.scale;
  return around(SCREENS.laptop, blend(foot(a), foot(b), t), scale);
}

/** The next scene starts from the same front view the laptop leaves behind. */
export function deskLayout(room, tall) {
  const scale = Math.min(room.w / 640, room.h / 560);
  const near = around(SCREENS.laptop, [room.x + 95 * scale, room.y + 250 * scale], scale);
  return { spots: devices(room, tall), near, front: inside(SCREENS.laptop, near) };
}

/** What everyone has changed by a place in the story. The laptop and the phone differ until the changes arrive. */
export function changes(at) {
  const dragged = mix(105, 138, ramp(at, 1.3, 1.68));
  const landed = mix(105, 138, ramp(at, 1.74, 1.84));
  const merged = ramp(at, 2.81, 2.95);
  const offline = ramp(at, 2.32, 2.54);
  return {
    phone: { wide: dragged, deep: 1 + 0.5 * offline, foot: 1 + 0.32 * merged },
    laptop: { wide: landed, deep: 1 + 0.5 * merged, foot: 1 + 0.32 * offline },
    ghost: { wide: dragged },
  };
}

/** The part open on each device. Zoom into the shade together, then open the foot on the laptop. */
function detail(layout, lamp, view, box, focus, { base = false, mobile = false } = {}) {
  if (!focus) return view;
  const [x, y, w, h] = box;
  const center = [x + w * (mobile ? 0.5 : 0.585), y + h * 0.52];
  const target = base ? [0, 0, 12] : lamp.move;
  const scale = w / (mobile ? 324 : base ? 430 : 550);
  const close = { ...view.look, target, center, scale, pitch: base ? 26 : 0 };
  view.look = between(layout, view.look, close, focus, target);
  view.stand = times(view.stand, turned(1, -lamp.tilt * focus));
  view.pieces.forEach((piece, i) => {
    const { name } = lamp.parts[i];
    if (name !== (base ? "Plinth" : "Reflector")) piece.solid *= 1 - clamp(focus * 2);
    if (piece.solid === 0) view.pieces[i] = null;
  });
  return view;
}

export function collaboration(at, layout, lamp, now) {
  const { spots, near, start, width } = layout;
  const seen = { views: [], foot: now.laptop.foot };
  // Into the light of the big lamp, and back out of a laptop's screen. At the end of the third scene the lamp steps out of it.
  const [into, out, leave] = [ramp(at, 0.18, 0.5), ramp(at, 0.56, 0.88), ramp(at, 3.4, 3.8)];
  const away = 1 - out + leave;
  const box = away <= 0 ? spots.laptop : resized(spots.laptop, near, away);
  const screen = Math.min(ramp(at, 0.54, 0.72), 1 - ramp(at, 3.28, 3.44));
  const own = inside(SCREENS.laptop, box);
  const look = between(layout, { ...own, scale: start.scale, center: start.foot }, own, into);
  const tone = PAPER.map((color, i) => blend(color, SLATE[i], screen));
  seen.big = 1 - ramp(at, 0.24, 0.48);
  seen.look = look;
  seen.wall = blend(WALL, LIGHT, ramp(at, 0.22, 0.46) - ramp(at, 0.56, 0.8));
  const focus = ramp(at, 1.02, 1.25) - ramp(at, 2.79, 2.97);
  const base = ramp(at, 2.17, 2.3);
  seen.laptop = screen > 0 ? { box, alpha: screen, focus, base } : null;
  const laptopView = { ...now.laptop, tone, line: mix(1.5, 1.1, screen), clip: screen > 0.9 ? box : null };
  // Switch tabs without flying the camera through the rest of the assembly.
  if (base < 1) seen.views.push(detail(layout, lamp, model(lamp, look, { ...laptopView, solid: 1 - base }), box, focus));
  if (base > 0) seen.views.push(detail(layout, lamp, model(lamp, look, { ...laptopView, solid: base }), box, focus, { base: true }));

  // Both have the Reflector open. On the laptop the drag is a violet preview until Mia accepts it.
  const ghost = during(at, 1.26, 1.73, 0.08);
  if (ghost > 0) {
    const outline = model(lamp, look, { ...now.ghost, solid: ghost, pen: VIOLET, veil: 0.16, tone: [VIOLET, VIOLET], line: 1.6, clip: box });
    seen.views.push(detail(layout, lamp, outline, box, focus));
  }

  const [come, go] = [ramp(at, 0.76, 1), ramp(at, 3.24, 3.56)];
  if (come > 0 && go < 1) {
    const [x, y, w, h] = spots.phone;
    const hand = [x + (width - x + 20) * (1 - come + go), y, w, h];
    seen.phone = { box: hand, alpha: 1, focus };
    const phoneView = model(lamp, inside(SCREENS.phone, hand), { ...now.phone, tone: SLATE, line: 1, clip: hand });
    seen.views.push(detail(layout, lamp, phoneView, hand, focus, { mobile: true }));
  }
  return seen;
}

export function device(element, shown) {
  element.style.display = shown ? "" : "none";
  if (!shown) return;
  const [x, y, w, h] = shown.box;
  const [shade, foot] = element.querySelectorAll(".part");
  shade.style.opacity = shown.focus;
  if (foot) foot.style.opacity = shown.focus * shown.base;
  Object.assign(element.style, { width: `${w}px`, height: `${h}px`, transform: `translate(${x}px, ${y}px)`, opacity: shown.alpha });
  element.style.setProperty("--w", `${w}px`);
}

export function editors(at, spots, seen, overlay) {
  const { tags, tag, touch, mark, at3 } = overlay;
  // The names stay over their respective devices. The connection changes in place.
  const { laptop: l, phone: p } = spots;
  const linked = during(at, 1, 3.14, 0.1);
  const editors = tags.editors;
  // The screens hold still while the connection breaks and again while it returns.
  const apart = ramp(at, 1.94, 2.04) - ramp(at, 2.65, 2.76);
  editors.dataset.state = at < 2 ? 0 : at < 2.65 ? 1 : 2;
  editors.style.setProperty("--joined", 1 - apart);
  const [you, mia] = [l[0] + l[2] / 2, p[0] + p[2] / 2];
  editors.style.setProperty("--distance", `${mia - you}px`);
  tag("editors", linked, [(you + mia) / 2, p[1] - 18], [0.5, 1]);
  tag("draft", during(at, 1.26, 1.73, 0.08), [you, l[1] + l[3] + l[2] * 0.04 + 13], [0.5, 0]);

  // The finger on the phone drags the rim of the shade, later its height.
  if (!seen.phone) {
    fade(mark("pointer"), 0);
    fade(mark("finger", "circle"), 0);
  } else {
    const own = seen.views.at(-1);
    const [first, second] = [during(at, 1.26, 1.68, 0.06), during(at, 2.3, 2.54, 0.04)];
    const edge = widened(105, -69, own.wide);
    const rim = at3(own, apply(own.stand, [-edge, 0, 1 - 64 * own.deep]));
    const low = at3(own, apply(own.stand, [0, 0, 1 - 70 * own.deep]));
    touch("finger", Math.max(first, second), first > 0 ? rim : low, 1);
    // On the laptop a pointer widens the foot at the same time.
    const view = seen.views[0];
    const foot = at3(view, [94 * seen.foot, 0, 14]);
    const pointer = mark("pointer");
    if (fade(pointer, second)) pointer.setAttribute("transform", `translate(${foot[0]} ${foot[1]})`);
    pointer.setAttribute("d", "M0 0L0 19L5 14.5L8.5 22L12 20.4L8.6 13.2L15 12.6Z");
  }
}

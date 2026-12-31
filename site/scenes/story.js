// The nine scenes in a row, for the page and for the pictures it shows before the lamp is there.
import { branches } from "./branches.js";
import { changes, collaboration, deskLayout } from "./collaboration.js";
import { ending, photoFrame, photoLook } from "./ending.js";
import { history } from "./history.js";
import { fit, ramp } from "./motion.js";

/** The moment of each chapter that its picture shows. make-pictures.mjs draws them. */
export const REST = [0, 1.56, 2.52, 3.12, 4.7, 5.55, 6.62, 7.78, 8.6];

/** Where everything lies, read off the stage. Its style sheet decides how much space there is. */
export function measured(stage, tall) {
  const [from, free, spot] = [stage, stage.querySelector(".room"), stage.querySelector(".small")].map((element) => element.getBoundingClientRect());
  const [width, height] = [stage.clientWidth, stage.clientHeight];
  const room = { x: free.left - from.left + free.width / 2, y: free.top - from.top + free.height / 2, w: free.width, h: free.height };
  // The picture of the small lamp is 620 mm wide, 558 mm high, and has the middle of the foot at 394.7 mm.
  const start = { scale: spot.width / 620, foot: [spot.left - from.left + spot.width * (394.7 / 620), spot.bottom - from.top] };
  const cover = photoFrame(width, height, room);
  return {
    width, height, tall, room, start, cover,
    ...deskLayout(room, tall),
    whole: fit(room, [-92, 0, 250], [700, 640], -26, 13),
    photo: photoLook(cover),
  };
}

export function scene(at, layout, lamp) {
  if (at >= 7.4) return ending(at, layout, lamp);
  const now = changes(at);
  if (at < 4) return collaboration(at, layout, lamp, now);
  const final = { ...now.laptop, square: ramp(at, 4.34, 4.58) };
  if (at < 6) return history(at, layout, lamp, final);
  return branches(at, layout, lamp, final);
}

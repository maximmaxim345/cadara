// Pose the four assemblies and their parts for a WebGL view.
import { JOINTS } from "../lamp.js";
import { apply, times, turned } from "../render.js";
import { clamp, mix, ramp } from "./motion.js";

export const PAPER = [[0.79, 0.785, 0.76], [1, 0.998, 0.99]];
const INK = [0.08, 0.08, 0.08];

// When the parts of each assembly leave as the lamp goes back in time, down to the shade.
const LEAVES = [[0.2, 0.36], [0.24, 0.42], [0.32, 0.48], [0.4, 0.54]];
// Where they go, in millimetres. Parts on one side of the lamp also leave to that side.
const AWAY = [[0, 0, -110], [120, 0, 60], [70, 0, 150], [110, 0, 60]];

/** Plans the way of each part once, as it only depends on the lamp. */
export function plan(lamp) {
  const tilt = turned(1, lamp.tilt);
  for (const part of lamp.parts) {
    const group = lamp.parts.filter(({ group, name }) => group === part.group && name !== "Reflector");
    part.rank = group.indexOf(part) / Math.max(1, group.length - 1);
    const [x, y, z] = AWAY[part.group];
    part.away = [x, Math.abs(part.middle[1]) > 6 ? y + 70 * Math.sign(part.middle[1]) : y, z];
    // The bulb and its socket slide along the shade, through its two openings.
    if (part.name === "Globe") part.away = apply(tilt, [0, 0, -140]);
    if (part.name === "Lampholder") part.away = apply(tilt, [0, 0, 130]);
  }
}

/**
 * The lamp as a scene of the renderer. `back` goes to 1 as it returns to its first sketch, `quiet` lets all
 * but the shade step back. On the branch the base turns into a wall plate. The elbow opens as the
 * first arm swings to the left, so the shade stays upright.
 */
export function model(lamp, look, { wide = 105, deep = 1, foot = 1, square = 0, back = 0, quiet = 0, mount = 0, solid = 1, ...rest } = {}) {
  const base = turned(1, -90 * mount);
  const places = [times(base, [foot, 0, 0, 0, 0, foot, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1])];
  const joints = [0, 48 * mount, 42 * mount];
  JOINTS.forEach((joint, k) => places.push(times(k ? places[k] : base, turned(joint.axis, joints[k], joint.at))));
  const [x, y, z] = lamp.move;
  const straight = ramp(back, 0.5, 0.66);
  const stand = times(times(places[3], [1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, x, y, z, 1]), turned(1, lamp.tilt * (1 - straight)));
  return {
    look,
    places,
    head: base,
    stand,
    mount,
    pieces: lamp.parts.map((part) => {
      if (part.name === "Reflector") return { shift: [0, 0, 0], solid };
      const [from, to] = LEAVES[part.group];
      const lasts = (to - from) * 0.72;
      const begin = from + (1 - part.rank) * (to - from - lasts);
      const gone = ramp(back, begin, begin + lasts);
      return gone >= 1 ? null : { shift: part.away.map((v) => v * gone), solid: solid * (1 - 0.72 * quiet) * clamp((1 - gone) / 0.5) };
    }),
    round: 1 - ramp(back, 0.66, 0.9),
    // Above this height the shade has its slots. They close before it unwinds.
    slotted: mix(-10, 110, ramp(back, 0.54, 0.64)),
    wide,
    deep,
    square,
    line: 1.5,
    tone: PAPER,
    pen: INK,
    veil: 1,
    ...rest,
  };
}

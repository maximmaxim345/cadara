// The desk lamp of the example project: its parts as pack-lamp.mjs wrote them, the outline its shade
// is spun from, and the joints its four assemblies turn on.

/** The sketch "Bell and rolled rim" of the Reflector: radius and height in millimetres, all the way round. */
export const OUTLINE = [
  33.69, 5.67, 34.09, 0.32, 34.67, -0.93, 35.4, -1.65, 44.67, -5.8, 52.95, -9.99, 60.51, -14.33, 68.57, -19.57, 76.32, -25.25,
  83.35, -31.04, 90.18, -37.31, 96.79, -44.08, 102, -50, 102.95, -51.54, 103.78, -53.81, 104, -55, 105, -69, 103, -69,
  101.98, -54.77, 101.75, -53.77, 101.41, -53.02, 100.93, -52.33, 100, -51.5, 95.51, -46.2, 91.71, -42.06, 87.37, -37.67,
  82.4, -33.03, 77.72, -29, 72.39, -24.79, 67.39, -21.16, 62.26, -17.72, 55.93, -13.87, 48.87, -10.03, 42.2, -6.81, 35, -3.75,
  33.54, -2.68, 32.52, -1.19, 32.2, -0.34, 32, 1, 25.92, 91.78, 25.53, 92.89, 24.83, 93.83, 24.22, 94.33, 23.16, 94.83, 22, 95,
  15, 95, 15, 97, 22.94, 96.92, 24.55, 96.42, 25.89, 95.56, 26.56, 94.89, 27.34, 93.72, 27.83, 92.4, 27.98, 91.47,
].reduce((points, v, i) => (i % 2 ? points[points.length - 1].push(v) : points.push([v]), points), []);

/** Below this height the shade's bell begins, whose width the page lets you change. */
export const NECK = { radius: 34, height: 1 };

/** Between these heights the shade's neck has its cooling slots. */
export const SLOTS = [8, 88];

/** What turns where: `axis` 2 is up, 1 points away from the viewer. Each moves its group and those after it. */
export const JOINTS = [
  { name: "Base swivel", group: 1, axis: 2, at: [0, 0, 45] },
  { name: "Elbow lift", group: 2, axis: 1, at: [170, 0, 334] },
  { name: "Shade tilt", group: 3, axis: 1, at: [-194, 0, 424] },
];

/** The radius the shade gets where the sketch has `radius`, when its rim is `wide` instead of 105 mm. */
export const widened = (radius, height, wide) =>
  height > NECK.height || radius < NECK.radius ? radius : NECK.radius + ((radius - NECK.radius) * (wide - NECK.radius)) / (105 - NECK.radius);

/** The positions, corners and normals from the small numbers `squeezed` in pack-lamp.mjs made of them. */
function unpacked(bytes, count, corners) {
  const [places, index, normals] = [new Int16Array(count * 3), new Uint16Array(corners), new Int8Array(count * 3)];
  const at = (from, i, long) => bytes[from + i] | (bytes[from + long + i] << 8);
  let newest = 0;
  for (let i = 0; i < corners; i += 1) {
    const back = at(count * 6, i, corners);
    index[i] = newest - back;
    if (!back) newest += 1;
  }
  const rest = count * 6 + corners * 2;
  for (let i = 0; i < count * 3; i += 1) {
    const [step, before] = [at(0, i, count * 3), i % count ? i - 1 : -1];
    places[i] = ((step >> 1) ^ -(step & 1)) + (before < 0 ? 0 : places[before]);
    normals[i] = bytes[rest + i] + (before < 0 ? 0 : normals[before]);
  }
  return { places, index, normals };
}

export async function load(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`${url}: ${response.status}`);
  let bytes = await response.arrayBuffer();
  // Some servers have the browser unpack the file already.
  if (new Uint8Array(bytes, 0, 2).join() === "31,139") {
    bytes = await new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream("gzip"))).arrayBuffer();
  }
  const length = new DataView(bytes).getUint32(0, true);
  const head = JSON.parse(new TextDecoder().decode(new Uint8Array(bytes, 4, length)));
  const [count, corners] = [head.vertices, head.parts.reduce((sum, part) => sum + part.count, 0)];
  const { places, index, normals } = unpacked(new Uint8Array(bytes, 4 + length), count, corners);
  // Position in millimetres and normal, point by point.
  const data = new Float32Array(count * 6);
  for (let i = 0; i < count; i += 1) {
    for (let k = 0; k < 3; k += 1) {
      data[i * 6 + k] = places[k * count + i] / head.units;
      data[i * 6 + 3 + k] = normals[k * count + i] / 127;
    }
  }
  // The shade is kept upright, the way its part is drawn, and `shade` says where it sits in the lamp.
  const { first, count: used } = head.parts.find((part) => part.name === "Reflector");
  const [x, y, z, move] = head.shade;
  const back = (v) => [x, y, z].map((axis) => axis[0] * v[0] + axis[1] * v[1] + axis[2] * v[2]);
  for (const i of new Set(index.subarray(first, first + used))) {
    const [spot, normal] = [data.subarray(i * 6, i * 6 + 3), data.subarray(i * 6 + 3, i * 6 + 6)];
    spot.set(back(spot.map((v, k) => v - move[k])));
    normal.set(back(normal));
  }
  return { parts: head.parts, move, tilt: (Math.atan2(-x[2], x[0]) * 180) / Math.PI, data, index };
}

const area = (a, b, c) => (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);

/** Triangles that fill a closed outline, by cutting off one corner after the other. */
function fill(points) {
  const left = points.map((_, i) => i);
  const sign = Math.sign(points.reduce((sum, p, i) => sum + p[0] * points[(i + 1) % points.length][1] - points[(i + 1) % points.length][0] * p[1], 0));
  const triangles = [];
  while (left.length > 3) {
    const ear = left.findIndex((b, i) => {
      const [a, c] = [left.at(i - 1), left[(i + 1) % left.length]];
      const [p, q, r] = [points[a], points[b], points[c]];
      if (sign * area(p, q, r) <= 0) return false;
      return !left.some((k) => k !== a && k !== b && k !== c && [[p, q], [q, r], [r, p]].every(([s, t]) => sign * area(s, t, points[k]) >= 0));
    });
    const i = Math.max(0, ear);
    triangles.push(left.at(i - 1), left[i], left[(i + 1) % left.length]);
    left.splice(i, 1);
  }
  return [...triangles, ...left];
}

/**
 * The shade spun from its outline: radius, height, their normal, and how far round from 0 to 1, which the
 * shader turns. After `walls` indices come the two ends it has until it is all the way round.
 */
export function spun(steps = 96) {
  const data = [];
  const index = [];
  OUTLINE.forEach((a, i) => {
    const b = OUTLINE[(i + 1) % OUTLINE.length];
    const length = Math.hypot(b[0] - a[0], b[1] - a[1]) || 1;
    const normal = [(a[1] - b[1]) / length, (b[0] - a[0]) / length];
    const first = data.length / 6;
    for (let s = 0; s <= steps; s += 1) data.push(...a, ...normal, s / steps, 0, ...b, ...normal, s / steps, 0);
    for (let s = 0; s < steps; s += 1) {
      const k = first + s * 2;
      index.push(k, k + 1, k + 2, k + 1, k + 3, k + 2);
    }
  });
  const walls = index.length;
  for (const [round, facing] of [[0, -1], [1, 1]]) {
    const first = data.length / 6;
    for (const p of OUTLINE) data.push(...p, 0, 0, round, facing);
    index.push(...fill(OUTLINE).map((i) => first + i));
  }
  return { data: new Float32Array(data), index: new Uint16Array(index), walls };
}

/** Two hexagonal screw heads on the wall plate, in the coordinates of the original foot. */
export function fasteners() {
  const data = [];
  const index = [];
  for (const x of [-68, 68]) {
    const point = (i, z) => [x + 9 * Math.cos(i * Math.PI / 3), 9 * Math.sin(i * Math.PI / 3), z];
    for (let i = 0; i < 6; i += 1) {
      const first = data.length / 6;
      const angle = (i + 0.5) * Math.PI / 3;
      for (const j of [i, i + 1]) {
        for (const z of [18, 30]) data.push(...point(j, z), Math.cos(angle), Math.sin(angle), 0);
      }
      index.push(first, first + 2, first + 1, first + 1, first + 2, first + 3);
      data.push(x, 0, 30, 0, 0, 1, ...point(i, 30), 0, 0, 1, ...point(i + 1, 30), 0, 0, 1);
      index.push(first + 4, first + 5, first + 6);
    }
  }
  return { data: new Float32Array(data), index: new Uint16Array(index) };
}

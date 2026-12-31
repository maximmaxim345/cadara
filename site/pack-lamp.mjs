// Packs the desk lamp of the example project into site/media/lamp.bin.gz for the page.
//
//   npm install --no-save meshoptimizer
//   node site/pack-lamp.mjs LAMP REFLECTOR
//
// LAMP and REFLECTOR are the `3D/3dmodel.model` files inside 3MF exports of the Desk lamp assembly
// and of the Reflector part. The first gives the parts in place, the second the shade upright.
import { readFileSync, writeFileSync } from "node:fs";
import { gzipSync } from "node:zlib";
import { MeshoptSimplifier } from "meshoptimizer";

// Millimetres to the units the positions are written in.
const UNITS = 40;
// Edges between faces that meet at a wider angle stay sharp.
const CREASE = Math.cos((32 * Math.PI) / 180);
// The first part of each of the four assemblies, in the order the lamp lists them.
const FIRST = ["Plinth", "Saddle", "Boom", "Reflector"];

function objects(file) {
  const text = readFileSync(file, "utf8");
  const found = [];
  for (const [, name, body] of text.matchAll(/<object id="\d+" name="([^"]*)"[^>]*>([^]*?)<\/object>/g)) {
    const points = [...body.matchAll(/<vertex x="([^"]*)" y="([^"]*)" z="([^"]*)"\/>/g)].map((m) => [+m[1], +m[2], +m[3]]);
    const index = [...body.matchAll(/<triangle v1="(\d+)" v2="(\d+)" v3="(\d+)"/g)].flatMap((m) => [+m[1], +m[2], +m[3]]);
    found.push({ name, points, index });
  }
  return found;
}

const minus = (a, b) => a.map((v, i) => v - b[i]);
const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a, b) => a.reduce((sum, v, i) => sum + v * b[i], 0);
const unit = (a) => a.map((v) => v / (Math.hypot(...a) || 1));

// One point for all corners that lie together, then as few triangles as `error` in millimetres allows.
function simplify({ points, index }, error) {
  const at = new Map();
  const welded = [];
  const map = points.map((p) => {
    const key = p.map((v) => Math.round(v * 500)).join();
    if (!at.has(key)) at.set(key, welded.push(p) - 1);
    return at.get(key);
  });
  const flat = new Float32Array(welded.flat());
  const all = new Uint32Array(index.map((i) => map[i]));
  const [less] = MeshoptSimplifier.simplify(all, flat, 3, 0, error, ["ErrorAbsolute"]);
  return { points: welded, index: [...less] };
}

// Corners with the normal of the faces around them, split where the faces meet at a crease.
function corners({ points, index }) {
  const faces = [];
  const around = new Map();
  for (let i = 0; i < index.length; i += 3) {
    const [a, b, c] = [index[i], index[i + 1], index[i + 2]];
    const normal = cross(minus(points[b], points[a]), minus(points[c], points[a]));
    const face = { corners: [a, b, c], normal, facing: unit(normal) };
    if (Math.hypot(...normal) === 0) continue;
    faces.push(face);
    for (const p of face.corners) around.set(p, [...(around.get(p) ?? []), face]);
  }
  const at = new Map();
  const vertices = [];
  const triangles = faces.flatMap((face) =>
    face.corners.map((p) => {
      const near = around.get(p).filter((other) => dot(other.facing, face.facing) > CREASE);
      const normal = unit(near.reduce((sum, other) => sum.map((v, k) => v + other.normal[k]), [0, 0, 0]));
      const vertex = [...points[p].map((v) => Math.round(v * UNITS)), ...normal.map((v) => Math.round(v * 127))];
      const key = vertex.join();
      if (!at.has(key)) at.set(key, vertices.push(vertex) - 1);
      return at.get(key);
    }),
  );
  return { vertices, triangles };
}

/**
 * What packs well: small numbers, so the step from one point to the next, one coordinate after the other. A corner is
 * how far its point lies behind the newest one so far, as the points come in the order the triangles use them. Numbers
 * of 16 bits have all their low bytes first. `unpacked` in lamp.js turns it back.
 */
function squeezed(vertices, triangles) {
  const steps = (k) => vertices.map((v, i) => v[k] - (i ? vertices[i - 1][k] : 0));
  const bytes = (values) => Buffer.from([...values.map((v) => v & 255), ...values.map((v) => (v >> 8) & 255)]);
  let newest = 0;
  const corners = triangles.map((v) => {
    const back = newest - v;
    if (back < 0) throw new Error("The points are not in the order of the triangles.");
    if (!back) newest += 1;
    return back;
  });
  const places = [0, 1, 2].flatMap(steps).map((v) => (v << 1) ^ (v >> 31));
  return [bytes(places), bytes(corners), Buffer.from([3, 4, 5].flatMap(steps).map((v) => v & 255))];
}

await MeshoptSimplifier.ready;
const [lamp, [upright]] = [objects(process.argv[2]), objects(process.argv[3])];
const parts = [];
const vertices = [];
const triangles = [];
let group = -1;
for (const object of lamp) {
  if (object.name === FIRST[group + 1]) group += 1;
  // The springs may be coarser, their coils are drawn as lines anyway.
  const error = /Tension|Balance/.test(object.name) ? 0.25 : 0.12;
  const mesh = corners(simplify(object, error));
  const size = [0, 1, 2].map((k) => [Math.min(...mesh.vertices.map((v) => v[k])), Math.max(...mesh.vertices.map((v) => v[k]))]);
  parts.push({
    name: object.name,
    group,
    first: triangles.length,
    count: mesh.triangles.length,
    middle: size.map(([a, b]) => Math.round((a + b) / 2 / UNITS)),
  });
  triangles.push(...mesh.triangles.map((i) => i + vertices.length));
  vertices.push(...mesh.vertices);
}
// Where the shade sits in the lamp, so the page can stand it upright: both exports list its points
// in the same order.
const placed = lamp.find((o) => o.name === "Reflector");
const [from, to] = [upright.points, placed.points];
const far = (points) => {
  const x = points.findIndex((p, i) => Math.hypot(...minus(from[i], from[0])) > 100);
  const y = points.findIndex((p, i) => Math.hypot(...cross(unit(minus(from[x], from[0])), unit(minus(from[i], from[0])))) > 0.7);
  const e = unit(minus(points[x], points[0]));
  const n = unit(cross(e, minus(points[y], points[0])));
  return [e, cross(n, e), n];
};
const [a, b] = [far(from), far(to)];
// Columns of the turn, then the move.
const turn = [0, 1, 2].map((c) => [0, 1, 2].map((r) => a.reduce((sum, axis, k) => sum + axis[c] * b[k][r], 0)));
const move = to[0].map((v, r) => v - turn.reduce((sum, column, c) => sum + column[r] * from[0][c], 0));
const worst = Math.max(...from.map((p, i) => Math.hypot(...to[i].map((v, r) => v - move[r] - turn.reduce((s, c, k) => s + c[r] * p[k], 0)))));

const head = Buffer.from(JSON.stringify({ units: UNITS, vertices: vertices.length, shade: [...turn, move].map((v) => v.map((x) => +x.toFixed(5))), parts }));
const padded = Buffer.concat([head, Buffer.alloc((4 - (head.length % 4)) % 4, 32)]);
const size = Buffer.alloc(4);
size.writeUInt32LE(padded.length);
const packed = gzipSync(Buffer.concat([size, padded, ...squeezed(vertices, triangles)]), { level: 9 });
writeFileSync(new URL("media/lamp.bin.gz", import.meta.url), packed);
console.log(`${parts.length} parts, ${vertices.length} points, ${triangles.length / 3} triangles, ${packed.length} bytes, the shade fits to ${worst.toFixed(3)} mm`);
if (process.env.LIST) console.log(parts.map((p) => `${p.group} ${p.name} ${p.count / 3} ${p.middle}`).join("\n"));

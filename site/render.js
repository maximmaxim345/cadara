// Draws the lamp of lamp.js with WebGL 2 the way the app draws its models: paper faces with ink where
// they end. A first pass draws the parts with their normals, a second one inks the edges it finds there.
import { NECK, SLOTS, fasteners, spun } from "./lamp.js";

const RAD = Math.PI / 180;

const PARTS = `#version 300 es
precision highp float;
precision highp int;
uniform mat4 view, place;
uniform vec3 shift;
uniform float round, wide, deep, square;
uniform int kind;
layout(location = 0) in vec3 a;
layout(location = 1) in vec3 b;
out vec3 at, normal;
out float high;
// 0: a part. 1: the part of the shade. 2: the shade spun from its outline.
float widened(float radius, float height) {
  return height > ${NECK.height.toFixed(1)} || radius < ${NECK.radius.toFixed(1)} ? radius : ${NECK.radius.toFixed(1)} + (radius - ${NECK.radius.toFixed(1)}) * wide;
}
// The bell turns from round to square on its way down, with corners cut like those the app leaves of the circle.
float cornered(vec2 way, float radius) {
  float reach = min(1.0, 0.7518 / max(abs(way.x), abs(way.y)));
  return mix(1.0, reach, square * clamp((radius - ${NECK.radius.toFixed(1)}) / ${(105 - NECK.radius).toFixed(1)}, 0.0, 1.0));
}
void main() {
  vec3 p = a, n = b;
  high = kind == 2 ? a.y : a.z;
  if (kind == 2) {
    float turn = b.y * round * ${(2 * Math.PI).toFixed(6)};
    vec2 way = vec2(cos(turn), sin(turn));
    float low = a.y < ${NECK.height.toFixed(1)} ? ${NECK.height.toFixed(1)} + (a.y - ${NECK.height.toFixed(1)}) * deep : a.y;
    p = vec3(widened(a.x, a.y) * cornered(way, a.x) * way, low);
    n = b.z == 0.0 ? vec3(a.z * way, b.x) : b.z * vec3(-way.y, way.x, 0.0);
  }
  vec4 world = place * vec4(p, 1.0) + vec4(shift, 0.0);
  at = world.xyz;
  normal = mat3(place) * n;
  gl_Position = view * world;
}`;

const FACES = `#version 300 es
precision highp float;
precision highp int;
uniform vec3 eye;
uniform float cut, part, hatch, slotted, square;
uniform vec3 dark, light;
uniform int kind;
in vec3 at, normal;
in float high;
layout(location = 0) out vec4 color;
layout(location = 1) out vec4 facing;
void main() {
  // Only the neck with its slots comes from the part, and only from the height it is cut down to. The rest is spun.
  bool neck = high > ${SLOTS[0].toFixed(1)} && high < ${SLOTS[1].toFixed(1)} && high >= slotted;
  if (at.y < cut || (kind == 1 && !neck) || (kind == 2 && neck)) discard;
  vec3 n = normalize(normal), away = normalize(at - eye);
  // The flat sides have no normals of their own, so they are read off the surface.
  if (kind == 2 && square > 0.0 && high < ${NECK.height.toFixed(1)}) n = normalize(cross(dFdx(at), dFdy(at)));
  bool back = dot(n, away) > 0.0;
  if (back && cut > -900.0) {
    // The first thing behind the cut is the inside of a part, so the cut goes through it here.
    vec3 on = eye + (at - eye) * (cut - eye.y) / (at.y - eye.y);
    n = vec3(-1.0);
    float way = mod(part, 2.0) < 0.5 ? on.x + on.z : on.x - on.z;
    float line = abs(fract(way / hatch) - 0.5) * hatch;
    float soft = fwidth(way);
    color = vec4(mix(vec3(0.08), vec3(1.0), smoothstep(0.32 * soft, 1.25 * soft, line * 0.9 - 0.12)), 1.0);
  } else {
    if (back) n = -n;
    float lit = smoothstep(-0.55, 0.95, dot(n, normalize(vec3(-0.45, -0.62, 0.78))));
    color = vec4(mix(dark, light, lit), 1.0);
  }
  facing = vec4(n * 0.5 + 0.5, (part + 1.0) / 255.0);
}`;

const CORNERS = `#version 300 es
void main() { gl_Position = vec4(vec2(gl_VertexID & 1, gl_VertexID >> 1) * 4.0 - 1.0, 0.0, 1.0); }`;

const INK = `#version 300 es
precision highp float;
precision highp int;
uniform sampler2D colors, facings, depths;
uniform vec2 texel;
uniform float reach, grain;
// How solid each part looks, by its number in the second texture. The first one is the empty background.
uniform float solid[COUNT];
// The color of the lines, and how much of the faces shows between them.
uniform vec3 pen;
uniform float veil;
out vec4 color;
float solidity(float part) { return solid[int(part * 255.0 + 0.5)]; }
vec4 inked(vec2 at, float radius) {
  vec4 here = texture(facings, at);
  float deep = texture(depths, at).x;
  float ink = 0.0, own = solidity(here.a), most = own;
  vec4 side[4];
  float depth[4];
  // The faces of a cut have no normal of their own, and lie in one plane whatever is behind them.
  bool cut = here.a > 0.0 && here.xyz == vec3(0.0);
  for (int i = 0; i < 4; i++) {
    vec2 way = (i < 2 ? vec2(1.0, 0.0) : vec2(0.0, 1.0)) * (i % 2 == 0 ? 1.0 : -1.0) * texel * radius;
    side[i] = texture(facings, at + way);
    depth[i] = texture(depths, at + way).x;
    most = max(most, solidity(side[i].a));
    if (abs(side[i].a - here.a) > 0.002) ink = 1.0;
    else if (here.a > 0.0 && cut != (side[i].xyz == vec3(0.0))) ink = 1.0;
    else if (here.a > 0.0 && !cut) ink = max(ink, smoothstep(0.93, 0.78, dot(side[i].xyz * 2.0 - 1.0, here.xyz * 2.0 - 1.0)));
  }
  // A plane's depth changes evenly over the screen, so a step in it is an edge.
  if (!cut) for (int i = 0; i < 4; i += 2) ink = max(ink, smoothstep(0.0011, 0.0019, abs(depth[i] + depth[i + 1] - 2.0 * deep)));
  // An edge is as solid as the more solid of the parts that share it.
  return mix(texture(colors, at) * own * veil, vec4(pen, 1.0) * most, ink);
}
// Normals and part numbers use nearest sampling. Blend the ink at the two
// neighboring radii so a fractional change never thickens every edge at once.
vec4 stroke(vec2 at) {
  float radius = floor(reach);
  vec4 thin = inked(at, radius);
  if (radius == reach) return thin;
  return mix(thin, inked(at, radius + 1.0), reach - radius);
}
void main() {
  if (grain == 1.0) {
    color = stroke(gl_FragCoord.xy * texel);
    return;
  }
  vec2 base = floor(gl_FragCoord.xy) * grain;
  vec4 sum = vec4(0.0);
  for (int i = 0; i < 4; i++) sum += stroke((base + vec2(i & 1, i >> 1) + 0.5) * texel);
  color = sum / 4.0;
}`;

const cross = (a, b) => [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
const minus = (a, b) => [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
const unit = (a) => a.map((v) => v / (Math.hypot(...a) || 1));

/** Where the eye of a camera is that looks at `target` from `distance`, turned by `yaw` and `pitch` degrees from the front. */
export function eye({ target, distance, yaw, pitch }) {
  const [y, p] = [yaw * RAD, pitch * RAD];
  return [target[0] + distance * Math.sin(y) * Math.cos(p), target[1] - distance * Math.cos(y) * Math.cos(p), target[2] + distance * Math.sin(p)];
}

/**
 * The matrix of a camera. `scale` is the size of a millimetre at its target in CSS pixels and `center`
 * where the target lands on the canvas, so a photo of the same camera can lie over the drawing.
 */
export function camera(look, width, height) {
  const from = eye(look);
  const back = unit(minus(from, look.target));
  const right = unit(cross([0, 0, 1], back));
  const top = cross(back, right);
  const focal = look.scale * look.distance;
  const [near, far] = [Math.max(20, look.distance - 900), look.distance + 900];
  const [sx, sy] = [(2 * focal) / width, (2 * focal) / height];
  const [ox, oy] = [(2 * look.center[0]) / width - 1, 1 - (2 * look.center[1]) / height];
  const [zz, zw] = [-(far + near) / (far - near), (-2 * far * near) / (far - near)];
  const row = (axis) => [...axis, -dot(axis, from)];
  const [r, u, b] = [row(right), row(top), row(back)];
  const m = new Float32Array(16);
  for (let i = 0; i < 4; i += 1) {
    m[i * 4] = sx * r[i] - ox * b[i];
    m[i * 4 + 1] = sy * u[i] - oy * b[i];
    m[i * 4 + 2] = zz * b[i] + (i === 3 ? zw : 0);
    m[i * 4 + 3] = -b[i];
  }
  return m;
}

/** Where a point in millimetres lands on the canvas, in CSS pixels. */
export function project(m, [x, y, z], width, height) {
  const at = (i) => m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i];
  return [(at(0) / at(3) / 2 + 0.5) * width, (0.5 - at(1) / at(3) / 2) * height];
}

/** Matrices are columns, like WebGL wants them. */
export const times = (a, b) => a.map((_, i) => [0, 1, 2, 3].reduce((sum, k) => sum + a[k * 4 + (i % 4)] * b[(i >> 2) * 4 + k], 0));
export const apply = (m, [x, y, z]) => [0, 1, 2].map((i) => m[i] * x + m[4 + i] * y + m[8 + i] * z + m[12 + i]);

/** A turn by `degrees` about the up axis (2) or the one that points away (1), through `at`. */
export function turned(axis, degrees, at = [0, 0, 0]) {
  const [c, s] = [Math.cos(degrees * RAD), Math.sin(degrees * RAD)];
  const m = axis === 2 ? [c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1] : [c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, 0, 0, 0, 1];
  const moved = apply(m, at);
  for (let i = 0; i < 3; i += 1) m[12 + i] = at[i] - moved[i];
  return m;
}

export class Renderer {
  /** What to ask a canvas for. There is none where the browser would draw without a graphics card. */
  static context = { antialias: false, depth: false, alpha: true, premultipliedAlpha: true, powerPreference: "low-power", failIfMajorPerformanceCaveat: true };

  constructor(gl, lamp) {
    Object.assign(this, { canvas: gl.canvas, gl, lamp });
    const program = (vertex, fragment) => {
      const p = gl.createProgram();
      for (const [kind, text] of [[gl.VERTEX_SHADER, vertex], [gl.FRAGMENT_SHADER, fragment]]) {
        const shader = gl.createShader(kind);
        gl.shaderSource(shader, text);
        gl.compileShader(shader);
        if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) throw new Error(gl.getShaderInfoLog(shader));
        gl.attachShader(p, shader);
      }
      gl.linkProgram(p);
      if (!gl.getProgramParameter(p, gl.LINK_STATUS)) throw new Error(gl.getProgramInfoLog(p));
      const uniforms = {};
      for (let i = 0; i < gl.getProgramParameter(p, gl.ACTIVE_UNIFORMS); i += 1) {
        const { name } = gl.getActiveUniform(p, i);
        uniforms[name] = gl.getUniformLocation(p, name);
      }
      return { p, uniforms };
    };
    const mesh = ({ data, index, walls }) => {
      const array = gl.createVertexArray();
      gl.bindVertexArray(array);
      gl.bindBuffer(gl.ARRAY_BUFFER, gl.createBuffer());
      gl.bufferData(gl.ARRAY_BUFFER, data, gl.STATIC_DRAW);
      gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, gl.createBuffer());
      gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, index, gl.STATIC_DRAW);
      for (const location of [0, 1]) {
        gl.enableVertexAttribArray(location);
        gl.vertexAttribPointer(location, 3, gl.FLOAT, false, 24, location * 12);
      }
      return { array, count: index.length, walls };
    };
    this.faces = program(PARTS, FACES);
    this.ink = program(CORNERS, INK.replace("COUNT", lamp.parts.length + 2));
    this.parts = mesh(lamp);
    this.shade = mesh(spun());
    this.fasteners = mesh(fasteners());
    this.textures = [0, 1, 2].map(() => gl.createTexture());
    this.target = gl.createFramebuffer();
  }

  resize(width, height, ratio) {
    const { gl } = this;
    // Screens with coarse pixels get the first pass twice as fine, so the ink has smooth edges.
    this.grain = ratio < 1.5 ? 2 : 1;
    Object.assign(this, { width, height, ratio });
    this.canvas.width = Math.round(width * ratio);
    this.canvas.height = Math.round(height * ratio);
    const size = [this.canvas.width * this.grain, this.canvas.height * this.grain];
    this.size = size;
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.target);
    this.textures.forEach((texture, i) => {
      gl.bindTexture(gl.TEXTURE_2D, texture);
      if (i < 2) gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, ...size, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
      else gl.texImage2D(gl.TEXTURE_2D, 0, gl.DEPTH_COMPONENT24, ...size, 0, gl.DEPTH_COMPONENT, gl.UNSIGNED_INT, null);
      for (const filter of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, filter, gl.NEAREST);
      for (const wrap of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, wrap, gl.CLAMP_TO_EDGE);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, i < 2 ? gl.COLOR_ATTACHMENT0 + i : gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, texture, 0);
    });
  }

  /** Draws each scene over the ones before it, inside its `clip` in CSS pixels if it has one. */
  draw(scenes) {
    const { gl } = this;
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.disable(gl.SCISSOR_TEST);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);
    for (const scene of scenes) this.view(scene);
  }

  /** Resolves once everything asked for is drawn. The page goes on meanwhile. */
  async drawn() {
    const { gl } = this;
    const mark = gl.fenceSync(gl.SYNC_GPU_COMMANDS_COMPLETE, 0);
    gl.flush();
    do await new Promise((next) => setTimeout(next, 4));
    while (gl.getSyncParameter(mark, gl.SYNC_STATUS) !== gl.SIGNALED && !gl.isContextLost());
    gl.deleteSync(mark);
  }

  /** Blocks until everything asked for is drawn. */
  finish() {
    this.gl.readPixels(0, 0, 1, 1, this.gl.RGBA, this.gl.UNSIGNED_BYTE, new Uint8Array(4));
  }

  clip(box, scale) {
    const { gl } = this;
    if (!box) return gl.disable(gl.SCISSOR_TEST);
    const [x, y, w, h] = box;
    gl.enable(gl.SCISSOR_TEST);
    gl.scissor(Math.floor(x * scale), Math.floor((this.height - y - h) * scale), Math.ceil(w * scale), Math.ceil(h * scale));
  }

  /**
   * `scene.places` has a matrix for each of the four assemblies, `scene.stand` the one that puts the shade there
   * and `scene.head` the one for what sits on the base below them.
   * `scene.pieces` has how far each part is from its place and how solid it looks, or null where it isn't shown.
   */
  view(scene) {
    const { gl, lamp, faces, ink } = this;
    const look = camera(scene.look, this.width, this.height);
    const reflector = lamp.parts.findIndex((part) => part.name === "Reflector");
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.target);
    gl.drawBuffers([gl.COLOR_ATTACHMENT0, gl.COLOR_ATTACHMENT1]);
    gl.viewport(0, 0, ...this.size);
    this.clip(scene.clip, this.ratio * this.grain);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT);
    gl.enable(gl.DEPTH_TEST);
    gl.disable(gl.BLEND);
    gl.useProgram(faces.p);
    gl.uniformMatrix4fv(faces.uniforms.view, false, look);
    gl.uniform3fv(faces.uniforms.eye, eye(scene.look));
    gl.uniform3fv(faces.uniforms.dark, scene.tone[0]);
    gl.uniform3fv(faces.uniforms.light, scene.tone[1]);
    gl.uniform1f(faces.uniforms.cut, scene.cut ?? -999);
    gl.uniform1f(faces.uniforms.hatch, 7 / scene.look.scale);
    gl.uniform1f(faces.uniforms.wide, (scene.wide - NECK.radius) / (105 - NECK.radius));
    gl.uniform1f(faces.uniforms.deep, scene.deep);
    gl.uniform1f(faces.uniforms.square, scene.square);
    gl.uniform1f(faces.uniforms.round, scene.round);
    gl.uniform1f(faces.uniforms.slotted, scene.round < 1 ? 999 : scene.slotted);
    gl.bindVertexArray(this.parts.array);
    lamp.parts.forEach((part, i) => {
      const shade = i === reflector;
      const piece = scene.pieces[i];
      if (!piece || (shade && scene.round < 1)) return;
      gl.uniform3fv(faces.uniforms.shift, piece.shift);
      gl.uniform1i(faces.uniforms.kind, shade ? 1 : 0);
      gl.uniform1f(faces.uniforms.part, i);
      const place = shade ? scene.stand : part.group || part.name === "Plinth" ? scene.places[part.group] : scene.head;
      gl.uniformMatrix4fv(faces.uniforms.place, false, place);
      gl.drawElements(gl.TRIANGLES, part.count, gl.UNSIGNED_SHORT, part.first * 2);
    });
    gl.uniform3f(faces.uniforms.shift, 0, 0, 0);
    if (scene.round > 0.002 && scene.pieces[reflector]) {
      gl.bindVertexArray(this.shade.array);
      gl.uniform1i(faces.uniforms.kind, 2);
      gl.uniform1f(faces.uniforms.part, reflector);
      gl.uniformMatrix4fv(faces.uniforms.place, false, scene.stand);
      // All the way round it has no ends.
      gl.drawElements(gl.TRIANGLES, scene.round < 1 ? this.shade.count : this.shade.walls, gl.UNSIGNED_SHORT, 0);
    }
    if (scene.mount) {
      gl.bindVertexArray(this.fasteners.array);
      gl.uniform1i(faces.uniforms.kind, 0);
      gl.uniform1f(faces.uniforms.part, lamp.parts.length);
      gl.uniformMatrix4fv(faces.uniforms.place, false, scene.places[0]);
      gl.drawElements(gl.TRIANGLES, this.fasteners.count, gl.UNSIGNED_SHORT, 0);
    }

    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, this.canvas.width, this.canvas.height);
    this.clip(scene.clip, this.ratio);
    gl.disable(gl.DEPTH_TEST);
    gl.enable(gl.BLEND);
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
    gl.useProgram(ink.p);
    ["colors", "facings", "depths"].forEach((name, i) => {
      gl.activeTexture(gl.TEXTURE0 + i);
      gl.bindTexture(gl.TEXTURE_2D, this.textures[i]);
      gl.uniform1i(ink.uniforms[name], i);
    });
    const solid = scene.pieces.map((piece) => piece?.solid ?? 0);
    gl.uniform1fv(ink.uniforms["solid[0]"], [0, ...solid, solid[0] * scene.mount]);
    gl.uniform3fv(ink.uniforms.pen, scene.pen);
    gl.uniform1f(ink.uniforms.veil, scene.veil);
    gl.uniform2f(ink.uniforms.texel, 1 / this.size[0], 1 / this.size[1]);
    gl.uniform1f(ink.uniforms.grain, this.grain);
    gl.uniform1f(ink.uniforms.reach, Math.max(1, scene.line * this.ratio * this.grain * 0.5));
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.disable(gl.SCISSOR_TEST);
  }
}

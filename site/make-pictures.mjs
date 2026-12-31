// Draws the pictures in site/media/ that the page shows before the lamp is there, with the page's own scenes.
//
//   npm install --no-save playwright && npx playwright install chromium-headless-shell
//   node site/make-pictures.mjs
//   node site/make-pictures.mjs --check
//
// The first run prints what index.html needs to know about each picture. With --check the script compares every
// chapter of the page before and after the lamp takes over, on screens of several sizes, and fails if they differ.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, extname, join } from "node:path";
import { fileURLToPath } from "node:url";

const { chromium } = await import(process.env.PLAYWRIGHT ?? "playwright").then((module) => module.default ?? module);
const site = dirname(fileURLToPath(import.meta.url));
const marks = { "/mark.svg": "../crates/icara/marks/hinagata.svg", "/favicon.svg": "../crates/cadara/favicon.svg" };
const types = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".webp": "image/webp", ".woff2": "font/woff2", ".gz": "application/gzip" };
const HOME = "http://site.test/";

// The screens the pictures are drawn for: a laptop, and a phone for windows up to 600 pixels wide or 520 high. The
// lines of the two branches would look thick on a large screen, so those get their own from 2200 pixels.
const SCREENS = [
  { suffix: "", size: [1440, 900], ratio: 2 },
  { suffix: "-small", size: [390, 844], ratio: 3 },
  { suffix: "-large", size: [2560, 1440], ratio: 1.5, only: ["branch-desk", "branch-wall"] },
];

const browser = await chromium.launch({ args: ["--enable-gpu", "--ignore-gpu-blocklist", ...(process.platform === "darwin" ? ["--use-angle=metal"] : [])] });

/** Opens the page straight from this folder, with or without the lamp. */
async function visit(page, { block } = {}) {
  if (!block) page.on("pageerror", (error) => console.error(error));
  await page.route("**/*", (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname === block) return route.abort();
    const file = join(site, marks[pathname] ?? (pathname === "/" ? "index.html" : pathname));
    try {
      return route.fulfill({ body: readFileSync(file), contentType: types[extname(file)] });
    } catch {
      return route.fulfill({ status: 404 });
    }
  });
  await page.goto(HOME);
}

/** Runs in the page. Draws parts of the scenes and returns them as pictures. */
async function drawAll(ratio) {
  const [{ load }, { Renderer, apply }, { plan }, { measured, REST, scene }, { OUTLINE }, { createOverlay }] = await Promise.all(
    ["lamp.js", "render.js", "scenes/model.js", "scenes/story.js", "lamp.js", "scenes/overlay.js"].map((name) => import(`/${name}`)),
  );
  const lamp = await load("/media/lamp.bin.gz");
  plan(lamp);
  const stage = document.querySelector(".stage");
  stage.hidden = false;
  // The longest words decide how much space the pictures have on a phone.
  await Promise.all([document.fonts.ready, stage.querySelector(".small").decode().catch(() => {})]);
  const layout = measured(stage, matchMedia("(max-aspect-ratio: 1/1)").matches);
  const { at3, resize } = createOverlay(stage);
  resize(layout.width, layout.height);
  const canvas = document.createElement("canvas");
  const renderer = new Renderer(canvas.getContext("webgl2", Renderer.context), lamp);
  const [pictures, notes] = [{}, {}];
  // Each picture is the part of the stage inside `box`.
  const draw = async (name, views, [x, y, w, h], fine = 1) => {
    renderer.resize(w, h, ratio * fine);
    renderer.draw(views.map((view) => ({ ...view, clip: null, look: { ...view.look, center: [view.look.center[0] - x, view.look.center[1] - y] } })));
    const image = await new Promise((done) => canvas.toBlob(done, "image/webp", 0.8));
    pictures[name] = { size: [canvas.width, canvas.height], data: [...new Uint8Array(await image.arrayBuffer())] };
  };
  const at = (k) => scene(REST[k], layout, lamp);
  // A box in millimetres of the model around the point the camera looks at, for the style sheet's --x, --y and --n.
  const framed = async (name, view, [x, y, w, h], fine) => {
    const { scale, center } = view.look;
    await draw(name, [view], [center[0] + x * scale, center[1] + y * scale, w * scale, h * scale], fine);
    notes[name] = `--x: ${x}; --y: ${y}; --n: ${w}`;
  };
  const share = (box, spot) => `--x: ${((spot[0] - box[0]) / box[2]).toFixed(4)}; --y: ${((spot[1] - box[1]) / box[2]).toFixed(4)}`;

  const opening = at(0).views[0];
  const { scale, foot } = layout.start;
  await draw("model", [opening], [foot[0] - 394.7 * scale, foot[1] - 558 * scale, 620 * scale, 558 * scale]);
  for (const [name, k] of [["live", 1], ["offline", 2], ["yours", 3]]) {
    const seen = at(k);
    await draw(`${name}-laptop`, seen.views.slice(0, -1), seen.laptop.box);
    await draw(`${name}-phone`, seen.views.slice(-1), seen.phone.box);
    const hand = seen.views.at(-1);
    const low = at3(hand, apply(hand.stand, k === 1 ? [-(34 + ((105 - 34) * (hand.wide - 34)) / (105 - 34)), 0, 1 - 64 * hand.deep] : [0, 0, 1 - 70 * hand.deep]));
    if (k < 3) notes[`finger, ${name}`] = share(seen.phone.box, low);
    if (k === 2) notes.pointer = share(seen.laptop.box, at3(seen.views[0], [94 * seen.foot, 0, 14]));
  }
  const square = at(4).views[0];
  // The faint lines around the shade take a lot of space, and nobody looks at them.
  await framed("change", square, [-180, -125, 440, 420], 0.7);
  const edge = at3(square, apply(square.stand, [0, -0.76 * square.wide, 1 - 60 * square.deep]));
  notes.check = `--x: ${((edge[0] - square.look.center[0]) / square.look.scale).toFixed(2)}; --y: ${((edge[1] - square.look.center[1]) / square.look.scale).toFixed(2)}`;
  const [desk, wall] = at(6).views;
  await framed("branch-desk", desk, [-335, -290, 600, 575]);
  await framed("branch-wall", wall, [-490, -210, 915, 450]);
  // The first sketch has no lamp, only lines.
  const first = at(5).views[0];
  const on = ([r, h]) => at3(first, apply(first.stand, [r, 0, h])).map((v, i) => ((v - first.look.center[i]) / first.look.scale).toFixed(1));
  notes.sketch = `M${OUTLINE.map((point) => on(point).join(" ")).join("L")}Z`;
  notes.axis = `M${on([0, -88]).join(" ")}L${on([0, 116]).join(" ")}`;
  return { pictures, notes };
}

async function make() {
  mkdirSync(join(site, "media"), { recursive: true });
  for (const { suffix, size, ratio, only } of SCREENS) {
    const page = await browser.newPage({ viewport: { width: size[0], height: size[1] }, deviceScaleFactor: ratio });
    await visit(page, { block: "/main.js" });
    const { pictures, notes } = await page.evaluate(drawAll, ratio);
    // The app's screens for a phone, where the laptop is small.
    if (suffix === "-small") {
      for (const name of ["app-wide", "reflector-wide", "plinth-wide"]) {
        pictures[name] = await page.evaluate(async (name) => {
          const image = Object.assign(new Image(), { src: `/media/${name}.webp` });
          await image.decode();
          const size = [720, 450];
          const canvas = new OffscreenCanvas(...size);
          const context = canvas.getContext("2d");
          context.imageSmoothingQuality = "high";
          context.drawImage(image, 0, 0, ...size);
          const data = await (await canvas.convertToBlob({ type: "image/webp", quality: 0.8 })).arrayBuffer();
          return { size, data: [...new Uint8Array(data)] };
        }, name);
      }
    }
    console.log(size.join(" by "));
    for (const [name, { size, data }] of Object.entries(pictures)) {
      if (only && !only.includes(name)) continue;
      writeFileSync(join(site, "media", `${name}${suffix}.webp`), Buffer.from(data));
      console.log(`  ${name}${suffix}.webp ${size.join("x")} ${data.length} bytes ${notes[name] ?? ""}`);
    }
    for (const [name, note] of Object.entries(notes)) if (!(name in pictures)) console.log(`  ${name}: ${note}`);
    await page.close();
  }
}

// How far apart a picture and the lamp may be in percent. A picture three pixels off is at least 1.4.
const LIMIT = 0.6;
// Laptop, larger screens, small and low windows, tablet, three phones, and a phone on its side.
const CHECKS = [
  [1440, 900, 2], [1920, 1080, 1], [2560, 1440, 1], [3440, 1440, 1], [1100, 640, 2], [1280, 400, 2], [820, 1180, 2],
  [390, 844, 3], [360, 640, 3], [844, 390, 3],
  // The branches are so small here that their lines are thinner in the picture.
  [320, 568, 2, 1.2],
];

/** How far a screen of the page is from another one: the share of its pixels that look different, in percent. */
async function apart(page, a, b) {
  return page.evaluate(async (files) => {
    const [one, two] = await Promise.all(files.map(async (data) => {
      const image = Object.assign(new Image(), { src: `data:image/png;base64,${data}` });
      await image.decode();
      // Small enough that a softer line counts as the same, and a moved one doesn't.
      const canvas = new OffscreenCanvas(innerWidth / 2, innerHeight / 2);
      const context = canvas.getContext("2d");
      context.imageSmoothingQuality = "high";
      context.drawImage(image, 0, 0, canvas.width, canvas.height);
      return context.getImageData(0, 0, canvas.width, canvas.height).data;
    }));
    let count = 0;
    for (let i = 0; i < one.length; i += 4) if (Math.max(...[0, 1, 2].map((k) => Math.abs(one[i + k] - two[i + k]))) > 60) count += 1;
    return (count * 400) / one.length;
  }, [a, b].map((shot) => shot.toString("base64")));
}

async function check() {
  let wrong = 0;
  await Promise.all(CHECKS.map(async ([width, height, ratio, limit = LIMIT]) => {
    const page = await browser.newPage({ viewport: { width, height }, deviceScaleFactor: ratio });
    // Several pages at once may be too slow for the lamp, so here every device counts as fast enough.
    await page.addInitScript(() => (performance.now = () => 0));
    await visit(page);
    const result = [];
    for (let k = 0; k < 9; k += 1) {
      await page.goto(HOME);
      // Its panels come in slowly at the first scroll.
      await page.addStyleTag({ content: "header { visibility: hidden; }" });
      // The lamp takes over once the page holds still, so the picture is taken with the lamp held back.
      await page.evaluate((k) => {
        const chapter = document.querySelectorAll(".chapter")[k];
        scrollTo(0, chapter.offsetTop + (k % 8 ? innerHeight / 4 : 0));
        return Promise.all([document.fonts.ready, ...[...chapter.querySelectorAll("img")].map((image) => ((image.loading = "eager"), image.decode()))]);
      }, k);
      if (await page.evaluate(() => document.documentElement.classList.contains("live"))) throw new Error("the lamp was too early");
      const still = await page.screenshot();
      await page.waitForFunction(() => document.documentElement.classList.contains("live") && !document.querySelector(".now"), null, { timeout: 15000 });
      const live = await page.screenshot();
      const share = await apart(page, still, live);
      if (process.env.SHOTS) for (const [name, shot] of [["still", still], ["live", live]]) writeFileSync(join(process.env.SHOTS, `${width}-${k}-${name}.png`), shot);
      if (share > limit) wrong += 1;
      result.push(share.toFixed(2));
    }
    console.log(`${width} by ${height}: ${result.join(" ")} percent apart`);
    await page.close();
  }));
  if (wrong) process.exitCode = 1;
}

await (process.argv.includes("--check") ? check() : make());
await browser.close();

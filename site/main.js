// Scroll position drives the whole tour. Each scene can be visited in either direction.
// The page is complete without this file, which index.html loads last. Once the lamp is here and the device draws
// it fast enough, the stage takes the place of the still pictures.
import { load } from "./lamp.js";
import { Renderer } from "./render.js";
import { device, editors, WALL } from "./scenes/collaboration.js";
import { PHONE_FADE, photograph, viewMenu } from "./scenes/ending.js";
import { sketch, timeline } from "./scenes/history.js";
import { plan } from "./scenes/model.js";
import { clamp, mix, ramp } from "./scenes/motion.js";
import { createOverlay } from "./scenes/overlay.js";
import { measured, REST, scene } from "./scenes/story.js";

const root = document.documentElement;
const footer = document.querySelector("footer");
const story = document.querySelector(".story");
const stage = document.querySelector(".stage");
const chapters = [...document.querySelectorAll(".chapter")];
const captions = chapters.map((chapter) => chapter.querySelector(".caption"));
const [big, floor, laptop, phone, canvas, shot] = [".big", ".floor", ".laptop", ".phone", "canvas", ".shot"].map((name) =>
  stage.querySelector(name),
);
const [photo, screen] = shot.querySelectorAll("img");
const pictures = { shot, photo, screen };
const overlay = createOverlay(stage);
const calm = matchMedia("(prefers-reduced-motion: reduce)");
// The same line the style sheet draws between a stage beside the words and one below them.
const upright = matchMedia("(max-aspect-ratio: 1/1)");

// How long the picture of a chapter and the stage take to change places.
const FADE = 350;
// A frame may take this long in milliseconds, so the browser keeps some of the 16 it has.
const BUDGET = 13;

// Scroll position in chapters. For example, 2.5 is halfway through Offline.
let place = 0;
let layout;
let [lamp, renderer] = [null, null];
// Where the big lamp lies in the stage.
let corner = [0, 0];
// What the last frame showed. The same again is not drawn again.
let drawn = "";
let scheduled = false;
let live = false;
// Whether the pictures are back, or on their way, for the rest of the visit.
let leaving = false;
// The picture and the stage changing places.
let fading = Promise.resolve();

function redraw() {
  if (scheduled || !live) return;
  scheduled = true;
  requestAnimationFrame(frame);
}

function measure() {
  if (stage.hidden) return;
  // Moved it could not be measured, and hidden neither. The next frame puts it back.
  big.style.transform = big.style.display = "";
  layout = measured(stage, upright.matches);
  corner = [big.offsetLeft, big.offsetTop];
  renderer.resize(layout.width, layout.height, Math.min(2, devicePixelRatio || 1));
  overlay.resize(layout.width, layout.height);
  drawn = "";
  scrolled();
}

function scrolled() {
  if (!live) return;
  let next = 0;
  chapters.forEach((chapter, i) => {
    const box = chapter.getBoundingClientRect();
    if (box.top <= 1) next = i + clamp(-box.top / box.height, 0, 0.999);
  });
  place = next;
  const { tall } = layout;
  const final = captions.length - 1;
  captions.forEach((caption, k) => {
    const at = place - k;
    // The words before the last picture wait until the phone shows where it runs.
    let enter = k ? ramp(at, 0.01, 0.09) : 1;
    if (k === 2) enter = ramp(at, 0.09, 0.17);
    if (k === 7) enter = tall ? ramp(at, 0.64, 0.72) : ramp(at, 0.54, 0.62);
    if (k === final && tall) enter = ramp(place, PHONE_FADE[1], 8.25);
    const leave = k === final ? 0 : k ? ramp(at, 0.91, 0.99) : ramp(at, 0.16, 0.3);
    const seen = at < 0 || (at >= 1 && k !== final) ? 0 : enter * (1 - leave);
    caption.style.opacity = seen;
    caption.classList.toggle("faint", seen < 0.5);
  });
  redraw();
}

/** The big lamp and the floor are part of the same picture, so they grow with the small one. */
function surround(at, seen) {
  const { start } = layout;
  const end = ramp(at, 8.08, 8.42);
  stage.style.backgroundColor = `rgb(${(seen.wall ?? WALL).map(Math.round)})`;
  const shown = Math.max(seen.big ?? 0, end);
  big.style.display = floor.style.display = shown > 0 ? "" : "none";
  if (!shown) return;
  big.style.opacity = floor.style.opacity = shown;
  if (end) {
    big.style.transform = floor.style.transform = "";
    return;
  }
  const [dx, dy] = seen.look.center.map((v, i) => v - start.foot[i]);
  big.style.transformOrigin = start.foot.map((v, i) => `${v - corner[i]}px`).join(" ");
  big.style.transform = `translate(${dx}px, ${dy}px) scale(${seen.look.scale / start.scale})`;
  floor.style.transform = `translateY(${Math.max(0, dy)}px)`;
}

let before = 0;
let position = null;
// How long the last frames took that followed right after another one, and whether the next one does.
let pace = [];
let moving = false;
function frame(now) {
  scheduled = false;
  if (!live) return;
  const elapsed = now - before;
  before = now;
  if (story.getBoundingClientRect().bottom <= 0) return;
  // Ease small wheel steps, but jump straight to a place far away.
  if (moving) watch(elapsed);
  if (position === null || Math.abs(position - place) > 0.6 || Math.abs(position - place) < 0.0002) position = place;
  else position = mix(position, place, 1 - Math.exp(-Math.min(80, elapsed) / 75));
  moving = position !== place;
  if (moving) redraw();
  draw(position);
}

function draw(at) {
  if (`${at}` === drawn) return;
  drawn = `${at}`;
  // The links appear on the floor of the drawing without moving the lamp.
  const links = ramp(at, 8.44, 8.55);
  footer.style.opacity = links;
  footer.hidden = !links;
  const seen = scene(at, layout, lamp);
  renderer.draw(seen.views);
  device(laptop, seen.laptop);
  device(phone, seen.phone);
  surround(at, seen);
  photograph(at, layout, pictures);
  // Overlays can span scenes. Let each one hide its marks even when scrolling past a chapter.
  editors(at, layout.spots, seen, overlay);
  sketch(at, layout.room, seen, overlay);
  viewMenu(at, layout.room, overlay);
  timeline(at, layout.room, seen.back ?? 0, overlay);
}

/** Goes back to the pictures when a third of the last frames came late. A phone that saves power has 33 ms for each. */
function watch(elapsed) {
  pace = [...pace.slice(-29), elapsed];
  if (pace.length === 30 && pace.filter((time) => time > 45).length > 10) stepBack();
}

/** Draws busy moments of the story out of sight and returns how long a frame takes, or Infinity if far too long. */
async function trial() {
  const cost = (at) => {
    const from = performance.now();
    renderer.draw(scene(at, layout, lamp).views);
    // Reading a pixel waits until the picture is done.
    renderer.finish();
    return performance.now() - from;
  };
  const next = () => new Promise(requestAnimationFrame);
  // The first drawing also gets the shaders ready, so nothing waits for it. A small one shows where all of it is slow.
  renderer.resize(layout.width / 4, layout.height / 4, 1);
  renderer.draw(scene(6.4, layout, lamp).views);
  await renderer.drawn();
  await next();
  if (cost(1.4) > 100) return Infinity;
  measure();
  renderer.draw(scene(6.4, layout, lamp).views);
  await renderer.drawn();
  const costs = [];
  for (const at of [1.3, 1.4, 1.5, 6.3, 6.4, 6.5, 5.2, 5.3, 1.4, 6.4]) {
    await next();
    costs.push(cost(at));
    if (costs.length > 2 && Math.min(...costs) > BUDGET * 3) return Infinity;
  }
  return costs.sort((a, b) => a - b)[Math.floor(costs.length / 2)];
}

/** Whether the device keeps up. One that nearly does may only be busy, so it gets another try. */
async function fast() {
  for (let tries = 0; tries < 3; tries += 1) {
    const time = await trial();
    if (time < BUDGET) return true;
    if (time > BUDGET * 3) return false;
    await new Promise((done) => setTimeout(done, 1500));
  }
  return false;
}

/** The chapter whose picture fills the screen, or -1 between two of them. */
const settled = () => chapters.findIndex((chapter) => Math.abs(chapter.querySelector(".page").getBoundingClientRect().top) < 1);

// Whether a finger or mouse button is down. A press can be older than this file, and then only the element tells.
let held = null;
for (const [type, down] of [["pointerdown", true], ["touchstart", true], ["pointerup", false], ["touchend", false], ["touchcancel", false], ["dragend", false]]) {
  addEventListener(type, () => (held = down), { passive: true });
}
addEventListener("pointermove", ({ buttons }) => (held = buttons > 0), { passive: true });

/** Calls `then` once nothing has moved for a moment, and after every later scroll until it returns true. */
function whenStill(then) {
  let timer;
  const end = "onscrollend" in window ? "scrollend" : "scroll";
  const wait = () => {
    clearTimeout(timer);
    timer = setTimeout(attempt, 300);
  };
  const hold = () => clearTimeout(timer);
  const attempt = () => {
    if (held ?? document.querySelector(":active")) return wait();
    if (!then()) return;
    removeEventListener(end, wait);
    removeEventListener("scroll", hold);
  };
  // Holding comes first, as without its own event the end of a scroll is guessed from the pause after it.
  addEventListener("scroll", hold, { passive: true });
  addEventListener(end, wait, { passive: true });
  // Nobody has scrolled yet at the top.
  if (scrollY) wait();
  else attempt();
}

const go = (top) => scrollTo({ top, behavior: "instant" });

/** The stage takes over with the same picture. The page gets longer, so it scrolls to where the stage shows it. */
function takeOver() {
  // The event that tells of a lost context can come later than this.
  if (leaving || calm.matches || renderer.gl.isContextLost()) return true;
  const k = settled();
  if (k < 0) return false;
  live = true;
  chapters[k].classList.add("now");
  root.classList.add("live");
  const { offsetTop, offsetHeight } = chapters[k];
  // The first scene holds still for a while, so the page can stay where it is.
  go(k ? offsetTop + (REST[k] - k) * offsetHeight : Math.min(scrollY, offsetHeight * 0.14));
  scrolled();
  position = place;
  before = performance.now();
  draw(k ? REST[k] : 0);
  fading = chapters[k].querySelector(".still").animate({ opacity: [1, 0] }, FADE).finished.then(() => chapters[k].classList.remove("now"));
  return true;
}

/** The chapter on the stage. */
const current = () => Math.max(0, chapters.findLastIndex((chapter) => chapter.getBoundingClientRect().top <= 1));

/** Back to the pictures for the rest of the visit, once the page holds still. */
async function stepBack() {
  if (leaving) return;
  leaving = true;
  if (!live) {
    stage.hidden = true;
    return;
  }
  await fading;
  whenStill(() => {
    live = false;
    const k = current();
    chapters[k].classList.add("now");
    captions[k].animate({ opacity: [captions[k].style.opacity, 1] }, { duration: FADE, fill: "forwards" });
    chapters[k].querySelector(".still").animate({ opacity: [0, 1] }, FADE).finished.then(() => {
      // The reader may have moved on during the fade.
      const here = chapters[current()];
      const { top } = here.getBoundingClientRect();
      root.classList.remove("live");
      chapters[k].classList.remove("now");
      captions.forEach((caption) => {
        caption.getAnimations().forEach((animation) => animation.cancel());
        caption.removeAttribute("style");
        caption.classList.remove("faint");
      });
      footer.hidden = false;
      footer.removeAttribute("style");
      stage.hidden = true;
      // Somewhere on the page's way the picture stays, so nothing moves.
      go(here.offsetTop + Math.min(-top, innerHeight / 4));
    });
    return true;
  });
}

// A link in words that are out of sight brings its scene into view when reached with Tab.
story.addEventListener("focusin", (event) => {
  if (!event.target.closest(".caption.faint")) return;
  go(event.target.id === "open-lamp" ? root.scrollHeight : 0);
});
addEventListener("scroll", scrolled, { passive: true });
addEventListener("resize", measure);
calm.addEventListener("change", stepBack);

async function start() {
  const context = canvas.getContext("webgl2", Renderer.context);
  if (!context) return;
  canvas.addEventListener("webglcontextlost", () => {
    // Browsers show a broken picture in its place.
    canvas.style.visibility = "hidden";
    stepBack();
  });
  const screens = [...stage.querySelectorAll("img")];
  for (const image of screens) image.loading = "eager";
  lamp = await load("media/lamp.bin.gz");
  plan(lamp);
  if (leaving) return;
  renderer = new Renderer(context, lamp);
  stage.hidden = false;
  await Promise.all([document.fonts.ready, ...screens.map((image) => image.decode())]);
  measure();
  if (!(await fast()) || leaving) return;
  measure();
  whenStill(takeOver);
}

if (!calm.matches) {
  start().catch((error) => {
    console.warn("The lamp can't be drawn here:", error);
    stepBack();
  });
}

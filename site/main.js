// Scroll position drives the whole tour. Each scene can be visited in either direction.
import { load } from "./lamp.js";
import { Renderer } from "./render.js";
import { branches } from "./scenes/branches.js";
import { changes, collaboration, deskLayout, device, editors, WALL } from "./scenes/collaboration.js";
import { ending, PHONE_FADE, photoFrame, photograph, photoLook, viewMenu } from "./scenes/ending.js";
import { history, sketch, timeline } from "./scenes/history.js";
import { plan } from "./scenes/model.js";
import { clamp, fit, mix, ramp } from "./scenes/motion.js";
import { createOverlay } from "./scenes/overlay.js";

const header = document.querySelector("header");
const footer = document.querySelector("footer");
const story = document.querySelector(".story");
const stage = document.querySelector(".stage");
const chapters = [...document.querySelectorAll(".chapter")];
const captions = chapters.map((chapter) => chapter.querySelector(".caption"));
const [big, small, floor, laptop, phone, canvas, shot] = [".big", ".small", ".floor", ".laptop", ".phone", "canvas", ".shot"].map((name) =>
  stage.querySelector(name),
);
const [photo, screen] = shot.querySelectorAll("img");
const pictures = { shot, photo, screen };
const overlay = createOverlay(stage);
const calm = matchMedia("(prefers-reduced-motion: reduce)");
// The same line the style sheet draws between a stage beside the words and one below them.
const upright = matchMedia("(max-aspect-ratio: 1/1)");

// With reduced motion each chapter is a still picture, taken at this point of it.
const REST = [0, 1.56, 2.56, 3.2, 4.7, 5.55, 6.62, 7.78, 8.6];

// Scroll position in chapters. For example, 2.5 is halfway through Offline.
let place = 0;
let layout;
let [lamp, renderer] = [null, null];
// Where the big lamp lies in the stage.
let corner = [0, 0];
let developed = false;
// What the last frame showed. The same again is not drawn again.
let drawn = "";
let scheduled = false;

function redraw() {
  if (scheduled || !renderer || stage.classList.contains("plain")) return;
  scheduled = true;
  requestAnimationFrame(frame);
}

function measure() {
  if (!renderer) return;
  const [width, height] = [stage.clientWidth, stage.clientHeight];
  const tall = upright.matches;
  renderer.resize(width, height, Math.min(2, devicePixelRatio || 1));
  overlay.resize(width, height);
  const gap = height < 520 ? 8 : 24;
  const ceiling = header.offsetHeight + gap * 0.67;
  // One space for all scenes, so the model never jumps because the next words are longer.
  const words = captions.slice(1).map((caption) => {
    const [box, last] = [caption.getBoundingClientRect(), caption.lastElementChild.getBoundingClientRect()];
    return { right: box.right, end: last.bottom - box.top, bottom: caption.clientHeight };
  });
  // The part of the screen that stays visible while a phone's address bar is there.
  const bottom = words[0].bottom;
  let room;
  if (tall) {
    const top = Math.max(...words.slice(0, 7).map(({ end }) => end)) + 12;
    room = { x: width / 2, y: (top + bottom - 14) / 2, w: width - 28, h: Math.max(120, bottom - 14 - top) };
  } else {
    const [left, right] = [Math.max(...words.map(({ right }) => right)) + gap, width - Math.max(20, width * 0.03)];
    room = { x: (left + right) / 2, y: (ceiling + bottom - gap) / 2, w: Math.max(120, right - left), h: Math.max(120, bottom - gap - ceiling) };
  }
  // Hidden or moved it could not be measured. The next frame puts it back.
  big.style.transform = big.style.display = "";
  const [from, spot] = [stage.getBoundingClientRect(), small.getBoundingClientRect()];
  const start = { scale: spot.width / 588, foot: [spot.left - from.left + spot.width * 0.644, spot.bottom - from.top] };
  corner = [big.offsetLeft, big.offsetTop];
  const cover = photoFrame(width, height, room);
  layout = {
    width, height, tall, room, start, cover,
    ...deskLayout(room, tall),
    whole: fit(room, [-92, 0, 250], [700, 640], -26, 13),
    photo: photoLook(cover),
  };
  loadPhoto();
  drawn = "";
  scrolled();
}

function scrolled() {
  let next = 0;
  chapters.forEach((chapter, i) => {
    const box = chapter.getBoundingClientRect();
    if (box.top <= 1) next = i + clamp(-box.top / box.height, 0, 0.999);
  });
  place = next;
  document.documentElement.classList.toggle("scrolled", scrollY > 30);
  if (document.documentElement.classList.contains("live")) {
    const { tall } = layout;
    const final = captions.length - 1;
    captions.forEach((caption, k) => {
      const at = place - k;
      // The words before the last picture wait until the phone shows where it runs.
      let enter = k ? ramp(at, 0.01, 0.09) : 1;
      if (k === 2 && !calm.matches) enter = ramp(at, 0.09, 0.17);
      if (k === 7) enter = tall && !calm.matches ? ramp(at, 0.64, 0.72) : ramp(at, 0.54, 0.62);
      if (k === final && tall && !calm.matches) enter = ramp(place, PHONE_FADE[1], 8.25);
      const leave = k === final ? 0 : k ? ramp(at, 0.91, 0.99) : ramp(at, 0.16, 0.3);
      const seen = at < 0 || (at >= 1 && k !== final) ? 0 : enter * (1 - leave);
      caption.style.opacity = seen;
      caption.classList.toggle("faint", seen < 0.5);
    });
  }
  redraw();
}

function scene(at) {
  if (at >= 7.4) return ending(at, layout, lamp, developed);
  const now = changes(at);
  if (at < 4) return collaboration(at, layout, lamp, now);
  const final = { ...now.laptop, square: ramp(at, 4.34, 4.58) };
  if (at < 6) return history(at, layout, lamp, final);
  return branches(at, layout, lamp, final);
}

/** The page works without the photo until it is there. */
async function loadPhoto() {
  if (photo.getAttribute("src")) return;
  photo.src = "media/ray.webp";
  screen.src = "media/ray-phone.webp";
  try {
    await Promise.all([photo.decode(), screen.decode()]);
  } catch {
    return;
  }
  developed = true;
  drawn = "";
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
function frame(now) {
  scheduled = false;
  if (stage.classList.contains("plain")) return;
  const elapsed = Math.min(80, now - before);
  before = now;
  if (story.getBoundingClientRect().bottom <= 0) return;
  // Ease small wheel steps, but jump straight to a place far away.
  if (position === null || calm.matches || Math.abs(position - place) > 0.6 || Math.abs(position - place) < 0.0002) position = place;
  else position = mix(position, place, 1 - Math.exp(-elapsed / 75));
  if (position !== place) redraw();
  const at = calm.matches ? REST[Math.floor(place)] : position;
  const key = `${at} ${developed}`;
  if (key === drawn) return;
  drawn = key;
  // The links appear on the floor of the drawing without moving the lamp.
  const links = ramp(at, 8.44, 8.55);
  footer.style.opacity = links;
  footer.hidden = !links;
  const seen = scene(at);
  renderer.draw(seen.views);
  device(laptop, seen.laptop);
  device(phone, seen.phone);
  surround(at, seen);
  photograph(at, layout, developed, pictures);
  // Overlays can span scenes. Let each one hide its marks even when scrolling past a chapter.
  editors(at, layout.spots, seen, overlay);
  sketch(at, layout.room, seen, overlay);
  viewMenu(at, layout.room, overlay);
  timeline(at, layout.room, seen.back ?? 0, overlay);
}

/** Without WebGL 2 the page keeps its text and the picture it starts with. */
function plain() {
  document.documentElement.classList.remove("live");
  stage.classList.add("plain");
  footer.hidden = false;
  for (const element of [footer, big, floor, stage, ...captions]) element.removeAttribute("style");
  for (const element of [shot, laptop, phone]) element.style.display = "none";
  overlay.clear();
  captions.forEach((caption) => caption.classList.remove("faint"));
}

// A link in words that are out of sight brings its scene into view when reached with Tab.
story.addEventListener("focusin", (event) => {
  if (!event.target.closest(".caption.faint")) return;
  scrollTo(0, event.target.id === "open-lamp" ? document.documentElement.scrollHeight : 0);
});
addEventListener("scroll", scrolled, { passive: true });
addEventListener("resize", measure);
calm.addEventListener("change", redraw);
document.fonts.ready.then(measure);
try {
  lamp = await load("media/lamp.bin.gz");
  plan(lamp);
  renderer = new Renderer(canvas, lamp);
  canvas.addEventListener("webglcontextlost", plain);
  document.documentElement.classList.add("live");
  measure();
} catch (error) {
  console.warn("The lamp can't be drawn here:", error);
  plain();
}

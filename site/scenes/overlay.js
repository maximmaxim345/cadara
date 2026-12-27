// The HTML labels and SVG marks share one layer over the WebGL canvas.
import { camera, project } from "../render.js";
import { clamp, mix } from "./motion.js";

const NS = "http://www.w3.org/2000/svg";

export const fade = (element, alpha) => {
  element.style.opacity = alpha;
  element.style.display = alpha > 0.01 ? "" : "none";
  return alpha > 0.01;
};

export const line = (...points) => points.map((p, i) => `${i ? "L" : "M"}${p[0].toFixed(1)} ${p[1].toFixed(1)}`).join("");

export function createOverlay(stage) {
  const notes = stage.querySelector(".notes");
  const tags = Object.fromEntries([...stage.querySelectorAll("[data-tag]")].map((tag) => [tag.dataset.tag, tag]));
  const made = new Map();

  /** An element of the overlay, made the first time it is asked for. */
  function mark(name, tag = "path") {
    if (!made.has(name)) {
      const element = document.createElementNS(NS, tag);
      element.setAttribute("class", name);
      notes.append(element);
      made.set(name, element);
    }
    return made.get(name);
  }

  /** Puts a label on the stage by one of its corners: `[0, 0]` its top left, `[1, 1]` its bottom right one. */
  function tag(name, alpha, spot, [dx, dy] = [0, 0]) {
    const element = tags[name];
    if (!fade(element, alpha)) return;
    const x = clamp(spot[0] - element.offsetWidth * dx, 10, width - element.offsetWidth - 10);
    element.style.transform = `translate(${x}px, ${spot[1] - element.offsetHeight * dy}px)`;
  }

  /** Where a finger or a pointer touches, and how firmly from 0 to 1. */
  function touch(name, alpha, spot, pressed) {
    const element = mark(name, "circle");
    if (!fade(element, alpha)) return;
    element.setAttribute("cx", spot[0]);
    element.setAttribute("cy", spot[1]);
    element.setAttribute("r", mix(17, 11, pressed));
  }

  let width, height;
  function resize(w, h) {
    width = w;
    height = h;
    notes.setAttribute("viewBox", `0 0 ${w} ${h}`);
  }
  const at3 = (view, point) => project(camera(view.look, width, height), point, width, height);

  function clear() {
    notes.replaceChildren();
    made.clear();
    for (const element of Object.values(tags)) element.style.display = "none";
  }

  return { stage, tags, resize, clear, mark, tag, touch, at3 };
}

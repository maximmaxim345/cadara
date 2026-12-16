# The web app

Scope: what is particular to CADara running in a browser: the page and its
canvas, the safe area, the on-screen keyboard, tools the web lacks, leaving
the page, browsers that can't run it and the loading line. Builds in the browser run in a
Web Worker (`background-rebuild.md`), the keyboard bridge is in
`ux-core.md` section 6.3 and what leaving the page writes in
`saved-format.md` section 10.

## Page and canvas

- The canvas covers the visual viewport, so the layout follows the window
  and the on-screen keyboard (`web.rs`).
- The page covers the whole screen (`viewport-fit=cover`) and the view runs
  under the notch and the home indicator, while panels, buttons, the view
  cube and framing keep inside the safe area (`web::safe_area`, read from
  `env(safe-area-inset-*)`, without its bottom while the on-screen keyboard
  shows), and so does the Projects page.

## The on-screen keyboard

- A text field wrapped in `icara::system_keyboard` and focused after a
  finger focuses a hidden `<input>` the browser opens its keyboard for, and
  takes its edits and caret moves.
- A finger focuses a field on lift, so a drag starting on a field scrolls.
- Browsers open the keyboard only for a focus inside the `touchend`
  handler, so the page focuses the input there when the finger lifts on
  the field the app last placed it over, or when the tap asked the app to
  focus a field (`icara::system_keyboard::focus`, used for every
  programmatic focus of such a field, such as Rename or a dimension value).
- Text typed while no field has the keyboard is dropped.

## Tools the web lacks

The Interference tool of an Assembly is greyed with the tip "Interference
runs only in the desktop app" (`interference.md`).

## Leaving the page

When the page hides or goes away (`visibilitychange`, `pagehide`,
`web::hides`) the app writes what autosave holds and the shown camera at
once (`App::save_now`, `saved-format.md` section 10).

## Ray traced view

[Ray traced](ray-traced-view.md) requires WebGPU with compute support.
On WebGL 2 the View menu keeps Modeling and disables Ray traced.
On WebGPU a separate worker builds the acceleration structures. The
page transfers each new source's triangles once while that source
remains in the scene. Modeling stays available while a build runs.

## Browsers that can't run it

- A browser without WebAssembly exception handling (exnref), or with
  neither WebGL 2 nor a WebGPU adapter, gets a plain page from
  `index.html` naming the versions that work (Chrome and Edge 137, Firefox
  131, Safari 18.4, from MDN's compat data) and the app never starts.
- Until the app draws, the page shows a loading line, which says the app
  could not start when a download or the start fails, and that it takes
  long after 2 minutes, both with reload or another browser to try.

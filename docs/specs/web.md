# The web app

Scope: what is particular to Hinagata running in a browser: the page and its
canvas, the safe area, the on-screen keyboard, leaving the page, browsers
that can't run it, the loading animation, the website around the app, the
notice when the app stopped and the one file build. Builds in the browser run
in a Web Worker (`background-rebuild.md`), an Interference check runs in one
of its own (`interference.md`), the keyboard bridge is in `ux-core.md` section
6.3 and what leaving the page writes in `saved-format.md` section 10.

## Page and canvas

- The canvas covers the visual viewport, so the layout follows the window
  and the on-screen keyboard (`web.rs`). The page asks the browser to resize
  the content when the keyboard opens (`interactive-widget=resizes-content`).
  This lets the canvas use the space a bottom toolbar vacates. Browsers that
  resize only the visual viewport keep using that smaller area.
- The page covers the whole screen (`viewport-fit=cover`) and the view runs
  under the notch and the home indicator, while panels, buttons, the view
  cube and framing keep inside the safe area (`web::safe_area`, read from
  `env(safe-area-inset-*)`, without its bottom while the on-screen keyboard
  shows), and so does the Projects page.

## The on-screen keyboard

- A text field wrapped in `icara::system_keyboard` and focused after a
  finger focuses a hidden `<input>` the browser opens its keyboard for, and
  takes its edits and caret moves. For the relay password this input uses
  the browser's password mode. Dismissing the keyboard or closing the box
  clears the input and its selection. Moving to a plain text field clears
  the password before switching modes. A tap that reopens the keyboard for
  the same field keeps the text.
- A finger focuses a field on lift. A drag starting on a field or beside
  it scrolls without giving the canvas the focus or reopening the keyboard,
  even if the finger comes back to the field before it lifts.
- Browsers open the keyboard only for a focus inside the `touchend`
  handler, so the page focuses the input there when the finger taps
  the field the app last placed it over, or when the tap asked the app to
  focus a field (`icara::system_keyboard::focus`, used for every
  programmatic focus of such a field, such as Rename or a dimension value).
- Text typed while no field has the keyboard is dropped.
- On a Mac, Cmd does in every text field what Ctrl does elsewhere, such as
  select all, copy, paste and undo. For a field focused with a mouse, the
  browser handles Copy, Cut and Paste as plain text. A failed cut or a
  paste without text leaves the selection alone. Passwords cannot be
  copied or cut.
- The text of a comment gets a `<textarea>` instead, so Enter starts a new
  line. Ctrl+Enter and Cmd+Enter reach the app, which posts it, and so do Up
  and Down, since the app wraps its lines elsewhere than the browser.

## Tab and F6

- The canvas keeps every key while it has the focus, so Tab goes around in the
  app and never reaches the browser's own buttons (`ux-core.md` 6.5).
- While a text field has the hidden `<input>`, F6 goes to the browser.

## Share

No assistant connects to the app in a browser, so the button Share would open
a menu with one line. It opens the Invite box instead (`ux-core.md` section
5.5), and the Learning Center has no card for assistants.

## Reading files

The project's Web Worker reads STEP files. The page itself reads images and
`.hinagata` files, so it stands still for a moment on a large one and shows no
`Cancel`. The picker leaves a file too large for a single buffer in the
web app (more than 2,147,483,647 bytes) unread. If the file cannot be
read in full, the import does not start.

## Leaving the page

When the page hides, shows again or goes away (`visibilitychange`,
`pagehide`, `web::hides`) the app writes what autosave holds and the shown
camera at once (`App::save_now`, `saved-format.md` section 10). A log that
has not landed yet is also set aside in `localStorage`, and the next tab
that opens or shows the project joins it.

An export ends with the page, and nothing is downloaded, not even a part of
the file. So its notice says "Closing this page stops it." under the name
of the file and its Stop, and while the export runs the browser asks before
it closes or reloads the page (`beforeunload`, `web::ask_before_leaving`).
The words of that question are the browser's own. Browsers ask only once
the page took a press, which Export is, and those on a phone often leave
without asking. `export.md` describes the notice.

## Storage the browser may delete

- At its start the app asks the browser for lasting storage
  (`navigator.storage.persist`). A browser that declines may delete the
  projects when space runs low or when the user stays away for long, and
  says nothing then.
- After a no the Projects page says so above its projects: "This browser may
  delete your projects when space runs low or when you don't visit for a
  while. Export them to keep a backup." with `Export all projects` and a
  button that closes it. It does not show while the example is the only
  project, in a browser that granted it or gave no answer, or on the desktop.
- Closed or answered with an export, it stays away for at least a week, and
  after that until a project was written since. When that was is
  in the library state (`saved-format.md` section 9).
- `Export all projects` downloads `Hinagata projects <date>.zip`, which holds
  a `.cadara` file for each project in a folder for each collection. Import
  takes the `.cadara` files, not the zip file.
- A project whose latest changes could not be saved goes along with them, and
  one that fails takes nothing from the others. A message says when a project
  is not in the file, when one that can't be opened went along as it is
  stored without its attached files, when attached files are missing, and when
  steps or sketches that are not finished stayed out.
- The note goes away in every tab once one of them answers it.

## A lost connection to the storage

- A browser can end the app's connection to its storage while the page is
  open. Safari does when its storage process ends, and every browser when the
  user deletes the data of the website.
- The app then opens the storage again by itself. When that works, what
  waited is stored as after any failed write, so a log another tab saved
  meanwhile is joined and not overwritten.
- When the storage came back without the projects this tab knows, also when
  another tab put a new example project there, or another tab upgraded it, nothing is
  written any more, since what waits would only make pieces of projects.
  After that, after 3 failed tries or after 5 seconds without an answer every page says "This
  tab lost its connection to the browser's storage, so your latest changes
  aren't saved. Export your projects first, then reload this tab." with
  `Export all projects` below. The tab keeps everything in
  memory until then. Where the storage was not gone the app goes on trying,
  and the message goes away once a try works.

## Upgrades and other tabs

- The page asks the server whether its program files are still the newest each
  time it loads, so it never runs files of two versions the browser kept.
- A page left open while a new version is deployed goes on as the version it
  loaded. It asks the server for no program file after its start, also for the
  workers it starts later, so builds, exports, Interference and Measure stay
  off the page. The next reload loads the new version.
- When the browser starts no worker for a build, an export or an Interference
  check, the page does that work itself and a banner says: "Some work no longer
  runs in the background, so this page may stand still for a while. Your
  projects are saved. Reload the page to fix this." It shows once no change
  waits to be saved and no other error shows. An error that takes its place,
  such as a failed save, ends it, and it comes back once all is saved again.
  Closed, it stays away until the next load.
- A server whose `Content-Security-Policy` allows no scripts from `blob:`
  addresses still runs the app, but its workers load the glue from the server
  each time, so a page left open over a deployment starts none.
- Opening the editor checks the connection settings in their own read and
  write transaction in version 2 of the `cadara` IndexedDB database. It
  removes the old relay password, keeping the address, username, signaling
  choice and local network setting. An address containing `@` is discarded
  because it may contain a password. Connections wait for the user to
  repair or remove that relay, including after a reload. If cleanup fails,
  connections stay paused and the old password may remain. Projects and
  drafts still open and save. Reload to try again.
- A connection record missing its file bytes also pauses connections.
  In `Connection settings…`, replace the relay or clear its address and
  press `Save` to replace the damaged settings. The browser checks that the
  same damaged record is still there. A change or deletion by another tab
  wins, even if the new record is also damaged.
- Save checks the current connection file in the transaction that would
  replace it. Entering only the password checks without rewriting the file.
  A change by another tab stops the save and pauses new connections in the
  stale tab. Reload it to see the other tab's settings. Tabs already
  connected keep their connections. Settings do not update live across tabs.
- Older tabs keep their database handles and can finish saving projects.
  They can still write passwords. Close them and reload the current editor
  to clean up again. Save also checks for such writes. Cleanup replaces a
  record, without erasing backups or copies held by the browser.
- Rolling back leaves projects readable. Older releases do not understand
  the new relay settings and may reconnect a returning guest directly.
  Use a build with the connection checks for sessions. After a rollback,
  close older tabs, reopen the updated editor and check the settings before
  joining. Replace any password previously saved if it may have been exposed.

- The copy of a project's log that an upgrade keeps (`saved-format.md`
  section 3) is a record `backups/<date>.log` in the project's place in
  browser storage, stored in the same transaction as the upgraded log. The
  page has no way to show or export it yet, so the notice only says the old
  version is kept in this browser.
- Two tabs saving one project keep both their edits: a tab whose write finds
  the log another tab stored joins it, also when the tab is closed before
  it learns of that (`saved-format.md` sections 10 and 12). The
  check is on the markers the writes leave, so a log a tab of a build from
  before this check stored is overwritten, and tabs of those builds still
  write without it.
- A project another tab renamed or moved goes on at its new place with the
  changes of both, and one another tab deleted is stored again when this tab
  has changes to it. The tab says so (`saved-format.md` section 12).
  If there is no room to copy a closed tab's log to the new path, the
  browser keeps it at the old path for another try.
- Two tabs that create a project or collection of the same name at once, or
  rename to it, both keep theirs, and the later one gets the next number
  (`saved-format.md` section 12).
- Two tabs with drafts open in one project keep both
  (`saved-format.md` section 12).
- Two tabs keep each other's recents, collection details and settings, and a
  tab lists the recents of the others when its Projects page shows
  (`saved-format.md` section 9). A project another tab created since this one
  started is not listed until a reload.

## Keys the browser keeps

Browsers keep Ctrl/Cmd+W and Ctrl/Cmd+Shift+T for their own tabs, so the
tab bar's menu shows no key beside `Close` and `Reopen closed document`
there. The menu and the document switcher reopen a closed document
(`projects.md`, Document tabs).

Ctrl/Cmd with `+`, `-` and `0` zoom the page, as on any other page. The app
gets none of them and draws at the new size.

## Ray traced view

[Ray traced](ray-traced-view.md) requires WebGPU with compute support.
On WebGL 2 the View menu disables Ray traced.
On WebGPU a separate worker builds the acceleration structures. The
page transfers each new source's triangles once while that source
remains in the scene. Modeling stays available while a build runs.

## Out of memory

- When the modeling kernel gets no memory in the build worker, the worker
  ends at once and a new one with empty memory runs the build again. A step
  that ends the worker twice gets the mark of a crashed step
  (`pending-nodes.md`, "Stopping a build"), and the next edit builds as
  usual.
- On the page the kernel still writes exports, meshes sketch regions,
  measures and draws thumbnails. There a request it gets no memory for
  stays an error, so an export too large for the browser says "Export
  failed." with the reason and the app goes on.

## One file build

`cargo make bundle-web` writes the release web app as one HTML file,
`target/web-bundle/cadara-<commit>.html`, holding the program, its
JavaScript, the page's scripts and the licenses of the fonts. It runs opened from disk or served,
with the build workers, the ray traced view's worker and the build id of
the served app.

- It keeps projects in the browser under the same database name as the
  served app, which the browser keeps apart per origin: a bundle opened
  from disk, the same file served over http and the public app each have
  their own projects, and so does each address and port it is served from.
- In Chrome every bundle opened from disk shares one project store,
  whatever its file name or folder. A newer bundle opens the projects an
  older one saved. An older bundle meeting a project with a step it does
  not know lists it as "Can't be opened. The file is not a valid Hinagata
  project: unknown variant `Coil`, expected one of ..." and leaves it
  unchanged, so the newer bundle still opens it. A newer format or module
  version or an unknown module reads as "This project was saved by a newer
  Hinagata. Reload the page to open it." instead (`saved-format.md` section
  2). Reloading updates the served app, a bundle is replaced by hand.
- A tester who switches between builds serves each one from its own
  address or port, or exports the project as `.hinagata` first and imports
  it in the other build.

## Browsers that can't run it

- A browser without WebAssembly exception handling (exnref), or with
  neither WebGL 2 nor a WebGPU adapter, gets a plain page from
  `index.html` naming the versions that work (Chrome and Edge 137, Firefox
  131, Safari 18.4, from MDN's compat data) and the app never starts.
- Until the app draws, the page shows the loading animation (next section)
  with a line of text, which says the app could not start when a download
  or the start fails, and that it takes long after 2 minutes, both with
  reload or another browser to try. While another tab blocks a browser
  storage upgrade, the line asks the user to close other Hinagata tabs
  instead. Startup continues when those tabs close.
- The app tells the page once that its first frame is on screen, with a
  `cadara-ready` event on `window` (`web::ready`). The first frame is the
  first one laid out for the size the window reported, whatever page or
  size class it shows. The event's `detail` is where the mark of the
  wordmark lies, `{x, y, width, height}` in CSS pixels from the top left of
  the page, read from the layout on screen. It is null where no wordmark
  shows, as in a document tab.

## The loading animation

- A small teal H stands on the floor, centered in the opening of a larger
  H with a gap on each side. A pen follows the larger outline as the
  program downloads. The status sits just above the middle of the space
  below the floor line. When the total size is known, the percentage
  beside "Loading Hinagata" shows how much has arrived. Once the download
  finishes the outline gains depth and the label reads "Starting Hinagata".
- The hosted editor and downloadable web package use `ci/assemble-web.py` to
  write the program's unpacked size into the `program-bytes` meta element.
  Without it the page uses the response's length. If neither size is
  available, the animation slows down towards the end.
- On `cadara-ready` the background fades out. The H folds flat and lands on
  the mark in the app's header, or shrinks in place if there is no mark.
  This takes about half a second, the app shows through from its start and
  already takes clicks and touches. When the browser stalls meanwhile, the
  flight pauses and goes on from there.
- The animation never holds the app back. It runs in a worker of its own on
  an `OffscreenCanvas`, so it moves on while the program starts and keeps
  the page busy. Without those only the line of text shows.
- Six seconds after the canvas appears the animation leaves even when the
  event never came. An unrelated error during startup cannot keep a
  working editor covered. If the animation script is missing, the browser
  check and the text status still work.
- With `prefers-reduced-motion` the mark stays still and disappears as
  soon as the app is ready.
- `crates/cadara/index.html` reports download progress and tells
  `crates/cadara/loading.js` when the app is ready. The latter runs the
  worker and draws the two shapes. Keep its outlines in sync with
  `site/logo.svg` and `crates/icara/marks/hinagata.svg`.
  Development serves the script separately. Both `ci/assemble-web.py` and
  `cargo make bundle-web` put it inline so drawing can start without
  another request.

## The website

- `site/` holds the website at `hinagata.app`. Run `cargo make site` for a
  local preview. The editor runs at `cad.hinagata.app`. The lamp link opens
  `https://cad.hinagata.app/?open=lamp`.
- A release deploys the editor, so it is the same version as the desktop
  app. "Deploy Web App" puts the tip of `main` there by hand, for
  emergencies (`docs/release-workflow.md`).
- Download in the header opens a panel with the packages of the last
  release. It shows the visitor's system first and says how to open an app
  that Apple and Microsoft don't know. `https://hinagata.app/#download`
  opens it too. The page reads the version and the files from
  `https://cad.hinagata.app/release.json`, which every deploy writes, and
  shows neither the link nor the panel without it. Phones, which have no
  package, show no link.
- The last two links in the footer and in the hosted editor's App settings
  open [Privacy](https://hinagata.app/privacy/) and
  [Impressum](https://hinagata.app/impressum/). The English privacy notice
  links to [Datenschutz](https://hinagata.app/datenschutz/). The downloadable
  web package and desktop app omit both links.
- The [website workflow](https://github.com/maximmaxim345/hinagata-site)
  builds a selected revision of this repository. A preview uses fictional
  contact details. A public build reads the website repository's Actions
  secrets before uploading the Pages artifact. Both that artifact and
  the page contain the public contact details. The editor build never
  needs those secrets.
- Keep the page out of sitemaps and allow crawlers to fetch it. Blocking it
  in `robots.txt` would hide the [noindex directive](https://developers.google.com/search/docs/crawling-indexing/block-indexing)
  from Google. Check the deployed URL in Search Console. Anyone with the
  URL can still read or copy the page.
- The site and app share `crates/cadara/favicon.svg`. At 16 pixels the
  favicon leaves a quarter pixel more space on each side of the small H
  than the header mark. When the browser prefers dark colors, the two Hs
  switch to off-white and light teal. The header mark keeps its original
  colors. The single HTML build embeds the same favicon.
- The editor has a separate library on the new domain. The old CADara
  links open [recovery](https://maximmaxim345.github.io/cadara-recovery/)
  on the original host. On the original device and browser profile, open
  CADara there, export each project and import the copies in Hinagata.
  Edits to one copy do not update the other.
- The page draws the Desk lamp of the example project with WebGL 2. Its parts
  are in `site/media/lamp.bin.gz`, which `site/pack-lamp.mjs` makes from two
  3MF exports. The lampshade is spun on the page itself, from the outline of
  its sketch in `site/lamp.js`.
- The page is complete before any of that is loaded. Each chapter is a page of
  its own with its words and a picture of its scene, which stays for half a
  screen of scrolling. `site/style.css` places the pictures by the same rules as
  the scenes, in the free space `.room`. The browser loads what is on
  the screen first, then the pictures of all chapters, and then the code and
  the lamp. No picture or font moves anything when it arrives.
- The live lamp takes the place of the pictures when three things hold:
  - The device draws busy moments of the story, out of sight, in 13 ms or less
    each (`trial` in `site/main.js`). One that doesn't keeps the pictures.
  - The page has held still for 300 ms and nothing is pressed.
  - The picture of one chapter fills the screen. Between two of them the lamp
    waits for the next one.

  The page then gets longer and scrolls to the moment of the story the picture
  shows (`REST` in `site/scenes/story.js`), so the reader sees the same as
  before. The picture fades out within 350 ms.
- When more than a third of the last 30 frames in a row took over 45 ms, or the
  browser takes WebGL away, the pictures come back for the rest of the visit,
  again once the page holds still. When WebGL goes before the lamp is live, the
  pictures just stay.
- A reload, Back, Forward and a turned phone return to the same place, which
  the browser's history entry remembers as the chapter and how much of it had
  passed. Where the lamp came or went in between, they return to the same
  chapter. The address loses its `#` part once the reader has left that
  chapter, as Safari would go there on a reload. The page stores nothing.
- The last chapter is as tall as the window, also while a phone shows its
  address bar, so its heading stays clear of the header.
- `node site/make-pictures.mjs` draws the pictures from the scenes and
  prints the numbers `site/index.html` holds for each. Run it after a change to
  a scene, then again with `--check`. That compares each chapter before and
  after the lamp takes over on eleven screen sizes and fails when they differ.
  Windows up to 600 pixels wide or 520 high get smaller pictures, and those from
  2200 pixels wide larger ones of the two branches.
  `site/media/hero-small.webp` is `hero.webp` at 720 pixels, from
  `cwebp -m 6 -q 80 -alpha_q 30 -resize 720 0`.
- `site/main.js` runs the scroll animation. In `site/scenes/`, `story.js` puts
  the scenes in a row and reads the free space off the page.
  `collaboration.js`, `history.js`, `branches.js` and `ending.js` each draw a
  stretch of the story. They share the camera moves in `motion.js`, lamp poses
  in `model.js` and labels and marks in `overlay.js`.
- The page tells one story in nine chapters while the visitor scrolls. The
  scene of each depends on the scroll position alone, so nothing moves by
  itself and scrolling back plays it in reverse:
  1. A large desk lamp shines on a small drawing of itself.
  2. The view goes into the light and out of the screen of a laptop with a
     phone beside it. The names sit just above the two screens, "You"
     over the laptop and "Mia" over the phone. Both open the Reflector.
     Mia widens its rim and you see the violet draft until she
     accepts it.
  3. The screens hold still as the line between the names breaks and the
     label changes to "Offline". You widen the foot while
     Mia deepens the shade. The screens pause again as "Back online"
     appears and the line rejoins. Then both return to the assembly with
     both changes.
  4. The lamp steps out of the screen and stays.
  5. The first sketch of the shade turns from a circle into a square. The
     steps after it follow, one asks for a check, and a tap on "Looks right"
     answers it, as the app does for a region that changed.
  6. The timeline goes back through the assembly, then through the
     Reflector to its first sketch, and returns.
  7. A branch tries a wall mount. The foot turns into a mounting plate
     and the arms swing out. The original stays beside it. The two
     branches stay separate as the view returns to the original desk lamp.
  8. The View button and the Ray traced choice appear. A picture of the
     desk lamp, ray traced in the app from the same camera
     (`site/photos.js`), wipes over the drawing, shrinks into a phone and
     becomes the screen of the app there, with its controls.
  9. The phone fades as it moves into the light. The drawing lines up
     with the lamp on its screen, then turns and settles into the same
     pose as at the start. "Open the lamp" opens the example
     project in the app (`docs/specs/projects.md`, Example project). The
     five footer links appear below the lamp on the same screen. The
     page ends here. "Skip the animation" goes straight to "Open the lamp".
- The screens of the laptop and the phone are pictures of the app without a
  model. The page draws the lamp into them, so it moves there too.
  To refresh the screens in `site/media/`, capture the assembly and the
  open parts with the model hidden at 1440 by 900 and 390 by 844 (the
  phone at double resolution). If the viewport moves, adjust `SCREENS` in
  `site/scenes/collaboration.js`. For the two ray traced pictures, keep the same viewing
  angle and record the camera and crop in `site/photos.js`. Check the
  outline against the picture halfway through each fade.
- With `prefers-reduced-motion`, and without WebGL 2 or scripts, the page keeps
  the pictures.
- A line below the chapter about working together says that the server only
  brings devices together and that some networks need a relay of the user's own
  (`docs/specs/joining.md`).

## When the app stopped

- When the app on the page stops for good, after a crash or an error it
  can't go on from, a notice opens over the last picture. It says what
  happened, what is saved and what to do: "Hinagata has stopped working",
  "Your project is saved. Only what you did in the last second may be
  missing. Reload the page, then open your project again." and a `Reload
  page` button. A reloaded page starts on the Projects page. The page never
  reloads on its own. The reason is in the browser's console.
- When the last save failed, the notice says "Your last changes could not be
  saved and will be missing." instead of calling the project saved. The app
  marks the page (`data-saving-fails` on its root element) from a failed
  save until one works, also after the banner of the failed save was
  dismissed or gave way to another error. A failed browser write counts as
  saved only when its retry finishes, even if the tab hides and shows.
- It also opens when the browser takes the WebGL context away, because the
  app can't draw again without a reload, even when the context comes back.
- The page finds out by asking. After an uncaught error or rejected promise
  it asks the app twice, one second apart, and opens the notice when both
  questions stay without an answer. An error the app survives, a failed
  build worker or a page that was busy for long opens nothing.
- The notice is a modal dialog of `index.html`, so the one file build has it
  too. `Reload page` has the keyboard focus and is at least 44 px high, Esc
  does not close the notice, and it fits a phone. Its role is
  `alertdialog`, so a screen reader reads title and text as it opens.

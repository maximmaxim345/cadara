# Debug driver

The app has a built-in automation driver so agents can verify GUI behavior
without OS-level screen recording or accessibility permissions: launch the
app, drive it, screenshot it and look at the screenshot. The lessons learned
using it are in `CLAUDE.md`.

`msg NAME` lines in a `CADARA_DEBUG_DRIVER` command file dispatch application
messages by name. See `debug_message` in `crates/cadara/src/debug_commands.rs`
for the shell's messages, `run_debug_message` in
`crates/part-workspace/src/debug.rs` for the Part workspace's,
`debug_assembly_message` in `crates/assembly-workspace/src/debug.rs` for the
Assembly workspace's and `debug_drawing_message` in
`crates/drawing-workspace/src/debug.rs` for the Drawing workspace's, which the
shell asks for every name it does not know. On macOS the driver keeps the
system from throttling the app while it idles, so commands and shots stay fast with a hidden window.

Only native builds with debug assertions (`cargo build -p cadara --all-features`) or the
`debug-driver` feature of the `cadara` crate
(`cargo build --release -p cadara --features debug-driver`) compile the
driver. Other builds, the web builds included, ignore `CADARA_DEBUG_DRIVER`
and `CADARA_BACKGROUND`.

Debug builds also read `CADARA_DEBUG_NEWER_VERSIONS=1`, which counts the
Part and Assembly modules one version newer, so every project opened loads
as upgraded and its first write keeps the old log under `backups/`
(`saved-format.md` section 3). Release builds ignore it.

## Protocol

Launch with `CADARA_DEBUG_DRIVER=<path>` pointing at a command file. Every
20 ms tick the app reads the file, deletes it, and executes its lines in file
order (lines after `ui*` or `key` lines wait a tick for their replay, and
`shot`, `dump` and `meshdump` wait a tick after other lines, so they see
those lines drawn):

- `move X Y` / `press` / `release` / `rpress` / `rrelease`: synthetic mouse
  events in window-logical coordinates, injected through the same pipeline as
  real input. These reach only the viewport, never iced widgets, and count
  as the last pointer input like `touch` does.
- `press`, `release`, `rpress` and `rrelease` take an optional point and
  move there first, and `click [X Y]` presses and releases the left
  button. Each of them and `move` take `sketch X Y` in place of `X Y`: a
  point in millimeters in the plane of the sketch being edited, placed at
  that exact point (not at the nearest pixel), with snapping as for a real
  click (`msg tool:rect`, then `click sketch 0 0` and
  `click sketch 40 25` draw a 40 x 25 mm rectangle on the origin).
  Automatic constraints apply to such a click as to a mouse click. A later
  line without a point keeps the exact point only while the camera and the
  sketch stay, else it acts at the pixel under the cursor. A point outside
  the view, or outside the part of it the floating panels leave free (their
  insets, so a point beside a short panel counts too), still gets the line
  and logs a warning (`debug click: sketch (60, 10) at 1106.73 319.19 lies
  outside the view`). `world X Y Z` in place of `X Y` names a point of the
  model in millimeters, aimed at through the camera on screen like `where`
  (`click world 40 0 8` clicks the front top edge of a plate 80 x 50 x 8 mm
  on the origin), with the same warning.
- `where X Y Z` / `where sketch X Y`: log where a world point, or a point
  of the sketch being edited, lies in the window through the camera on
  screen, in window-logical coordinates, and whether it lies inside the
  view (`debug where: world (40.0000, 25.0000, 10.0000) at 1392.44 502.41
  in_view=true`).
- `uimove X Y` / `uipress` / `uirelease` / `uirpress` / `uirrelease` /
  `uiscroll DY`: synthetic mouse events replayed into the whole widget
  tree, so real buttons, pills, text inputs, and context menus are clickable
  (use these to test UI controls end to end). Overlays such as a number
  field's floating suggestion list take each event first, as the runtime
  hands them, and the widgets under an overlay see no cursor; `uitouch`
  reaches them the same way.
- `key NAME [cmd|ctrl|shift|alt]...`: key press (`Escape`, `Delete`,
  `Backspace`, `Enter`, `Tab`, `ArrowUp`, `ArrowDown`, `ArrowLeft`,
  `ArrowRight`, `Home`, `End`, `F2`, `F6`, `F10`, `Menu`, `Space` (which types
  a space into a focused field), or a character, e.g. `key f`) replayed into the
  whole widget tree, then to the app's shortcuts when no widget captured it.
- `hold [cmd|ctrl|shift]...`: holds these modifiers for the viewport and
  the widget tree until the next `hold` (`hold` alone lets go), so a
  `press`, `move` or `release` runs with them held.
- `scroll DY`: wheel scroll (zoom).
- `pixelscroll DX DY [ctrl|shift]`: pixel scroll in physical pixels, as
  a touchpad sends, with the modifiers held for it.
- `touch ID down|move|up|lost [X Y]`: synthetic fingers in window-logical
  coordinates, viewport only like `press`. `uitouch` takes the same
  arguments and replays into the whole widget tree (see Touch below).
- `pinch M` (macOS): a native touchpad pinch of magnification M.
- `resize W H`: resize the window to W x H pixels of the system, which
  `msg interfacesize` doesn't change. `wait`, `shot`
  and the other lines that wait do so until the window has that size and the
  view drew it. A system that keeps another size ends that after 2 s
  (`debug resize: the window kept Size { width: 1440.0, height: 900.0 }`).
- `shot PATH`: write a screenshot, taken via `iced::window::screenshot`
  right after the window drew its next frame, and the lines after it wait
  until it is taken, however long a software renderer draws. A window that
  begins no frame within 5 s ends that (`debug shot: no frame was drawn for
  PATH`). iced draws a screenshot from its last frame but without the texts
  the app changed since, so one taken at another moment can lack a name or
  a time the window shows. A PATH ending in `.png` gets a PNG whose text chunks record the scale
  factor, the renderer of the tab on screen (`rasterizer`,
  `ray tracer (Metal)` or `ray tracer (compute)`), whether a ray traced view
  still refined and the build. Any other PATH gets raw RGBA (`u32le width,
  u32le height, pixels`). A shot holds physical pixels, so divide a point
  read from it by its width over the window width the layout dump logs (2
  on a Retina screen) before a `move` or `uimove` to it.
- `dump`: log the version and commit of the build (`debug dump build:
  0.0.0-dev (b587a80fc, 2026-12-12)`), the data of the tab on screen and its
  kind, the material library of the shown project (Materials), pick and selection state (`active_field`, `pick_mode`, selection
  count) and the open draft's undo and redo depth at ERROR level. It logs the camera of
  the view (`debug dump camera: pos=(...) target=(...) yaw=... pitch=...
  roll=... projection=...`), in a Part also every step with an error or a
  warning badge, numbered like `msg row:<n>`, with its message
  (`debug dump step: 2 Fillet 1 error: The fillet is larger than ...`),
  and every info line its dialog shows (`debug dump step: 3 Extrude 2
  info: Doesn't touch the body, so this becomes a separate part.`). A
  new step whose dialog is open has no `msg row:<n>` yet and shows `draft`
  in place of the number (`debug dump step: draft Pattern 1 warning: ...`),
  a step being edited keeps its number. While a step other than a sketch
  is selected it also logs every line of its dialog's status block in
  order (`debug dump status: error: ...`, then `warning:` and `info:`).
  While a step dialog is open it logs what blocks its Accept
  (`debug dump accept: blocked=Some("Pick the face or plane to extrude up
  to.")`, `Some("")` for a number field whose text it does not take,
  `None` when Accept works), and for an Extrude how its Flip shows (`debug
  dump flip: pressed`, `off` or `greyed`).
- `wait [S]`: wait until no build runs, the view draws its mesh, the
  camera stands still and a ray traced view stopped refining, at most S
  seconds (10 without S), then log how long
  it took (`debug wait: settled after 0.29 s`) or what still runs
  (`debug: wait waited 2.00 s, still running: model builds of Untitled 1`).
  Lines after it wait for it (`msg value:count=90`, `wait 30`, `shot ...`).
  It also waits for a running export, which `shot` and `dump` do not, so
  they show the dialog or the notice while it runs.
  On the Projects page it doesn't wait for the camera or the ray traced view
  of the tab behind it, which move on only while the tab is on screen.
- `tick [N]`: run the lines after it N ticks later (1 without N, at once
  with 0), so the
  lines of one file spread over frames like a gesture of a hand
  (`press 700 400`, `move 706 400`, `tick`, `move 712 400`, `tick`, ...).
- `timing start` / `timing stop PATH`: measure how long the view's frames
  take and write the report to PATH (see Frame timing below). Both wait
  like `shot`.
- `meshdump`: log the pickable faces and edges of the current document, and
  the unnamed edges it draws but never picks, at ERROR level.
- `msg NAME`: dispatch an application message by name, listed by area
  below. The message runs to the end of the line, spaces included
  (`msg docname:Desk Lamp`, `msg export:stl:/tmp/my parts/lamp.stl`). In
  a name or a label `_` also types a space (`msg docname:Desk_Lamp`,
  `msg value:counterbore_depth=3`): names of documents, steps, parts,
  instances, joints, projects, collections and folders, search and
  keyboard text, and the labels of number fields and limits. File paths,
  parameter names, numbers and expressions keep `_` as written
  (`msg dimval:base_height + 6 mm`, `msg addparam:top_width=base_width/2`).

Write commands atomically (write to a temp file, then `mv` onto the command
path), then poll until the file disappears plus about 0.3 s for the tick to
apply.

## A typical session

The app starts on the Projects page and autosaves every opened project into
its folder in the projects root (`<name>/project.log`). Point
`CADARA_PROJECTS_DIR` at a scratch folder so debug sessions never write into
the user's `~/Hinagata` or `~/CADara`. An empty projects folder starts with the example
project `Examples` (`ui::example`, `docs/specs/projects.md`), so a fresh
scratch folder lists one project. `msg save` forces pending changes to disk,
`msg hidepage` does what the web app does when the browser hides its page. Set
`CADARA_BACKGROUND=1` alongside the driver to keep the window hidden, so the
app never takes focus from the user. It still renders, `shot` still
captures real pixels, and all driver input still works.

```bash
S=/tmp/cadara-debug
mkdir -p "$S/projects"
cargo build -p cadara --all-features
CADARA_DEBUG_DRIVER="$S/cmds" CADARA_PROJECTS_DIR="$S/projects" CADARA_BACKGROUND=1 ./target/debug/hinagata &
sleep 4
printf 'msg newproject:Personal\nmsg newdoc\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'msg add:sketch\nmsg plane:xy\nmsg tool:rect\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'move 450 350\npress\nrelease\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'move 600 450\npress\nrelease\n' > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
sleep 0.6
printf 'shot %s/shot.raw\n' "$S" > "$S/c.tmp" && mv "$S/c.tmp" "$S/cmds"
```

`msg newdoc` creates and opens a Part, `msg newassembly` an Assembly and
`msg newdrawing` a drawing of the Part, inline part or Assembly on screen.
Sketches are drafts: `msg add:sketch` asks for a plane, and `msg finish`
accepts the sketch and leaves sketch editing, so draw before it. The
rectangle tool takes two clicks (or one drag), one per corner.

Name the shot `.png` to get a PNG, or convert a raw one with
`cargo make shots png --scale 2 shot.raw` (see Picture comparison), then
read the PNG to inspect the UI state.

## General

`shot` captures the window once it drew again after its line.
`shot`, `dump` and `meshdump` wait for the next tick when a line ran
before them in this one, then until no model build runs in the background,
no measurement computes, no interference check runs, no reference image decodes, the tab draws no stand-in for a background
output such as the mesh, and
the last one to land had a tick to show, at most 5 s, so they see the
model of the commands before them, also in the same command file. After
5 s they run anyway and log what still runs (`debug: shot waited 5.00 s,
still running: model builds of Untitled 1, running the line anyway`), so a
shot taken while a build hangs misses notices that last less than 5 s.
`wait S` waits the same way with its own limit. `where` and mouse lines
at `sketch` or `world` coordinates also wait like `shot`, and for the
camera to stand still, so they aim through the camera the view ends on.
Lines at `sketch` coordinates also wait until the view knows the plane of
the sketch being edited. All of them wait for the view to draw two frames
after the lines before them, since what those start, such as a preview
build, only shows from the view's next frame on (`debug: shot waited 5.00
s, still running: the view drawing the lines before it`). On the Projects
page, where no view draws, they skip that and wait instead until the
thumbnails of the shown project, or of the cards shown, are drawn.

`msg build:stop` stops the build of the tab on screen like the Stop of its
notice, which shows once a build runs 0.3 s and offers Stop from 2 s on.
`msg build:again` presses Build again in the notice of the steps left out
since the app closed while it built them.

`msg add:sketch`, `msg plane:yz`, `msg tool:circle`, `msg value:0.8`,
`msg extent:blind`, `msg field:edges`, `msg clear:profiles`, `msg finish` (or
`msg accept`), `msg cancel`, `msg escape`, `msg undo`, `msg redo`, `msg save`,
`msg fit`, `msg lookat`, `msg view:<front|back|top|bottom|left|right|iso>`.

`msg value:X` types into the draft dialog's first number field,
`msg value:NAME=X` into the field labelled NAME (e.g. `value:spacing=5`,
`value:rotate_z=45`, `_` types a space).

`msg field:NAME` and `msg clear:NAME` take the selection field names
`profiles`, `endface`, `edges`, `faces`, `axis` (the Axis or Direction field
of a Revolve, Pattern, Coil or Angle datum, the Line or First line of the
other datums), `secondaxis` (the Second line of a datum point), `points`, `point` and `cylinder` (of the Datum types of those names), `centers`, `references`, `plane` (the Plane field of a Datum,
Mirror or Image), `secondplane` (the Second plane of a Midway datum or a datum axis), `features`, `bodies`, `path`, `guide` (a sweep's Guide
rail), `sections`, `centerline` (a loft's Centerline), `body`, `target`,
`tools`, `curve` (a rib's or contour flange's Curve) and `set<n>` (the Edges of the n-th set of
a Fillet with several radii, counted from 1), and `from` and `to` of an
Align. `msg pickagain:NAME` and `msg removelost:NAME` press Pick again and
Remove beside the warning or error of that field.

`msg field:center` picks into a Gear's Center, and `msg clear:center` puts
it back on the origin.

`dump` logs what each pick field of the open dialog holds as the dialog
shows it (`debug dump fields: Profiles=Some("2 profiles")`, `None` while
empty), and the text of its number fields as they show it (`debug dump
numbers: Depth="6"`). For a Loft it gives the number each section
shows and where it lies in the window (`debug dump sections: 1=(620, 410)`), and the
rows of its section list, the selected one starred (`debug dump section list:
"1. Sketch 1" "2. Sketch 3 point"*`). The counts in the `debug dump:` line are the view's own picks
(`selected` faces and edges, `picked_regions`, `picked_curves`), which a
dialog may hold elsewhere.

`dump` logs how the document and the selection fit each tool
(`debug dump tools:`): `Complete` or `Partial` with what the tool drops of
the selection, or `Invalid` with why its button is greyed.

## Touch

`touch ID down X Y`, `touch ID move X Y`, `touch ID up` and
`touch ID lost` drive a finger in the viewport, `uitouch` with the same
arguments replays it into the whole widget tree like the `ui*` mouse lines.
A line naming no position takes the finger's last one. A tap needs `down`
and `up` in one command file, since a press held for 0.5 s becomes a long
press. A long press is `down`, a `sleep` of at least 0.6 s, then `move`
lines or `up`.

`msg motion:reduced` makes the camera jump as for a user who asked their system
for less motion, `msg motion:full` makes it fly whatever the system says, and
`msg motion:system` asks the system again (`ux-core.md` 6.8).

`msg density:on` turns `Touch-sized controls` of the app's settings on,
`msg density:off` turns it off and forgets the touches of the session, so
only a Compact or Phone window keeps touch density. `dump` logs the size
class, the orientation, the size of the page, how large the interface is
drawn (`interface 150%`), whether touch density is on, the
side panels (`column`, `hidden`, `drawer open`, `drawer closed`), how step
dialogs show (`dialog`, `bottom sheet`, `side sheet`, `collapsed bottom
sheet`, `collapsed side sheet`, and `chip open` or `chip closed` while the
open dialog shows as a chip) and the tool gallery
(`closed`, `open from All tools`, `open from More`) (`debug dump layout:`).

## Box selection

A box starts from a press on empty space held for 0.4 s, so a command file
holds `press` (or `touch 1 down X Y`), then a `sleep` of at least 0.5 s,
then `move` lines and `release` in later files. `hold cmd` (`hold ctrl`
off macOS) before `press` draws one without the hold, and `hold shift`
before `release` adds to the selection. `msg boxselect`, like `Box
select` in the Select button's menu, disarms the armed tool and makes the
next drag draw a box from wherever it starts, `msg escape` cancels a box being
dragged. `dump` logs whether Box select waits for the next drag, the held
press (where, on empty space, armed) and the box with what it takes
(`debug dump box:`).

## Layout

`resize W H` moves the window between size classes. `msg drawer` presses the
panel button: it hides or shows the column on Wide and Medium and opens or
closes the drawer on Compact and Phone, on the Projects page too.
`msg sheet:full` and `msg sheet:short` set the height of an open bottom
sheet, also opening a collapsed one, `msg sheet:collapse` collapses a bottom or side sheet to its title
row and footer, a `uipress` on its grab bar followed by `uimove` lines and
`uirelease` drags it. On Phone the sketch shows as a chip at the top left:
`msg chip:open` and `msg chip:close` open and close its popover, and the
layout dump names whether it is open. Its tool strip on the suggestion bar
sends `msg toolbutton:<tool>` and takes `uitouch` taps (two taps in one
command file lock a tool), and `Finish` in its bottom row
sends `msg finish`. `msg gallery` opens the tool gallery as `All tools`
in the toolbar does or closes it, `msg gallery:more` opens it as the suggestion bar's
`More` does and `msg gallery:close` closes it. `msg toolsearch` opens the tool search
like Space or the toolbar's Search button on a document tab, `msg toolsearch:type:TEXT` sets its
text (`_` types a space), in the gallery's field while the gallery is open, `msg toolsearch:run` runs its highlighted tool like Enter and
`msg toolsearch:close` closes it. `key Space` (or `key s`), letters, `key ArrowDown`,
`key Enter` and `key Escape` drive it like a keyboard. `dump` logs its
text (`debug dump tool search: "fil"`, followed by `in the gallery` when it is the gallery's field) and each row, `>` before the
highlighted one, `greyed:` with the reason of a tool that can't run
(`debug dump tool search row: > Fillet greyed: Make a body first`) and
`key:` with the key of one that can (`Extrude key: E`).
`msg searchbutton` presses
the search button of the Projects page on Phone. The document switcher at
the bottom left takes `uitouch` taps and swipes like any widget.
`msg safearea:L,T,R,B` keeps the pages clear of these edges in logical
pixels as a notch or rounded corners would on the web, `msg safearea:0,0,0,0`
ends it.

Debug sessions install a stand-in for the system keyboard that the web
build opens for text fields: a field focused after a finger logs
`debug keyboard: show X Y W H`, each change of its text or selection
`debug keyboard: sync "TEXT" START..END` (byte offsets), and losing focus
`debug keyboard: hide`. Password fields skip the sync log. A finger down on such a field logs
`debug keyboard: prepare Some(BOUNDS)` (`prepare None` once it won't
focus it), and a focus the app asks for logs `debug keyboard: expect`.
`msg kbtype:<text>` types the field's whole text
with the caret at its end (`_` types a space), `msg kbdismiss` closes the
keyboard and unfocuses the field. Both log
`debug keyboard: no field has the keyboard` and do nothing while no field
shows the keyboard.

## Camera

`msg cube:<region>` clicks the view cube through real viewport input, naming
a face, edge or corner by its faces joined with `-` (`front`, `top-front`,
`top-front-right`). It logs an error when the region faces away. `dump` logs
the cube's square, the region under the cursor and the camera's yaw, pitch,
roll and projection. Cube clicks and `msg view:` animate the camera for a third of
a second, so wait before a `shot`. A face (`msg cube:front`, `msg view:top`)
ends orthographic until the next orbit. `msg projection` (or key `o`)
switches to the other projection than the one on screen and makes it the
choice, outside sketch mode, and `msg perspective` and `msg orthographic`
pick one. `msg viewmenu` opens or closes the `View ▾` menu.
`msg scrollinput:<auto|wheel|touchpad>` sets the Scroll input setting,
saved in the library state of the projects root.

`msg language:test` has the app speak the test language until it quits: English
with accents, longer by about 40 percent, each text between ‹ and ›. A text
without its › is cut off, one without accents is not in the catalog
(`docs/specs/texts.md`). `msg language:en` goes back to English.

On desktop, `msg assistants` opens the [assistant controls](specs/mcp.md).
`msg assistants:on` and `msg assistants:off` turn local connections on and
off. In a scratch run, start the stdio client after turning connections on.
Once it called `status`, a card asks for access. These messages answer it
without waiting for its grey buttons, and each first shows the request of
`LABEL`, the one `status` gave: `msg assistants:select=LABEL=1` chooses a
project (one-based in the displayed order), `msg assistants:choose=LABEL=main`
(or `own`, `view`) an access without letting it in, and
`msg assistants:own=LABEL`, `msg assistants:view=LABEL` or
`msg assistants:main=LABEL` let it in. Main needs
`msg assistants:confirm=LABEL` too, or `msg assistants:back`.
`msg assistants:next` shows the next request, `msg assistants:fold` folds the
card on a small window or opens it, and `msg assistants:answer=LABEL` does
what `Answer its request` in the box does. `msg assistants:changes` and
`msg assistants:later` press the buttons of the card of an assistant that is
done. `msg share` opens or closes the menu of Share, or opens the request that
waits there after `Decline`. `dump` logs a
`debug dump assistant:` line per connection, for the request on the card and
for each assistant that is done. `msg assistants:stop=LABEL` disconnects
one helper. With the box open, `msg assistants:export=LABEL=PATH`
approves the pending export to a new absolute scratch path ending in
`.step`, `.stl`, `.3mf`, `.obj` or `.pdf`, skipping the native picker. The client must still call
`export_file`. For a debug build on macOS or Linux, set `CADARA_MCP_DIR` on
both processes to a new short path under the scratch directory to isolate
the test from other windows. Use the normal `CADARA_PROJECTS_DIR` and
`CADARA_BACKGROUND` precautions on the app.

`msg settings` opens the settings of the app and `msg settings:close` closes
them (`docs/specs/settings.md`). `msg settingsname:<name>` types the display
name (`_` for a space), and while the box is open the messages of the printer
(`printsize`, `printtyped`, `printsizes`, `printslicers`, `printslicer`) go to
it. `msg interfacesize:<100|125|150|200>` sets the `Size of the interface`, also
without the box. Every place the driver takes or logs then counts in the
larger pixels of the page: at 200% a window of 1440 x 900 is 720 x 450, which
`dump` says. A shot has the pixels of the screen as always. `dump` then
logs what it shows (`debug dump settings: new documents=mm scroll=Automatic
touch=false printer=220 x 220 x 250 slicer=None name="Alex" error=None interface=100%`).

`hold [cmd|ctrl|shift]...` holds modifiers until the next `hold`, which
`hold` alone ends: the viewport and the widget tree see them held for every
`move`, `press` and `release` between (`hold cmd` drags a sketch point
without snapping on macOS, `hold ctrl` elsewhere).

`touch` lines (see Touch) drive fingers in the viewport,
`pixelscroll DX DY [ctrl|shift]` scrolls by physical pixels like a touchpad
and `pinch M` (macOS) feeds a native pinch, which acts only while the last
`move` or `uimove` left the pointer on the free part of the viewport. With
Scroll input on Automatic a pixel scroll zooms until a plain one moves
along both axes (`pixelscroll 4 2`), then pixel scrolls pan, with shift
orbit and with ctrl zoom. The recognizer
reads two fingers once both reported a move, so move both in each step.

After an orbit `dump` logs its pivot (`debug dump pivot:`) with where it
lies (`on the model`, `in the air at the middle of the view` or `in the
air at the camera target`) and whether its dot shows.

## Ray traced view

`msg renderer:ray` and `msg renderer:modeling` choose the view in the
current Part or Assembly. `msg previewfinish:<satin|aluminium|brass|plastic>`
changes its fallback finish. `msg studio:<on|off>` switches the floor and
backdrop. `msg guides:<on|off>` switches ordinary edges and the ground grid.
`dump` reports the choices and renderer status, including the backend,
physical viewport size, stationary frames and whether the view is refining.
`wait` waits for model builds and for the view to stop refining, so `wait`
before `shot` captures a settled still. Traced pictures differ between the
Metal and the compute backend, so compare them only within one backend.

In a native build with the debug driver, `CADARA_FORCE_COMPUTE=1` bypasses
Metal ray queries. `CADARA_SAMPLES=N` sets the stationary frame limit.
`CADARA_REFERENCE=N` instead traces a longer path at every model pixel
for N frames, without denoising, adaptive skipping or reprojection.
Both counts are limited to 1-2048. `CADARA_TRACE_TIMING=1` with
`RUST_LOG=modeling_workspace=info` logs the backend, stationary frame
number (0 in motion), sampling stride, time to submit the ray work and
time until the queue callback, both in microseconds. The latter includes
queueing and polling time.

## Frame timing

`timing start` starts a measurement of the view's frames and `timing stop
PATH` ends it and writes its report to PATH, logging a summary
(`debug timing: 61 frames, cpu median 0.248 ms p90 0.273 ms max 0.333 ms,
wrote /tmp/orbit.txt`). Both wait like `shot`, so a measurement starts on a
settled view and ends after the frames of the lines before it, so the
frames drawn while it waits count too (a few after the last move of a
gesture, more while a ray traced view refines). Lines of one
file run in one tick, which draws one frame, so a gesture to time spreads
its moves over ticks with `tick`. Measure a release build with the driver
(`cargo build --release -p cadara --features debug-driver`): a debug build
spends about twice as long or more in every stage. Builds without the
driver have none of this code, and while no measurement runs each timed
stage costs one atomic load and each frame one atomic add, which counts
the frames drawn for the waits of the driver (see General).

The report holds, in this order: the build and whether it is a debug or
release build, the document on screen and its kind, how many frames and
events it measured over how long, the window in physical pixels with its
scale factor and the view in logical pixels (when the document or the window
changed during the measurement, `changed,` and each with its frames, such as
`window: changed, 2800x1800 physical, ... (8 frames), 2000x1400 physical,
... (7 frames)`), each renderer that drew and how
many frames (`rasterizer`, `ray tracer (Metal)` or `ray tracer (compute)`)
and the triangles of the shown mesh (a range when they changed). Then a
table in milliseconds with count, median, 90th percentile (both by nearest
rank) and maximum of each series, and the raw times of each series in order
as `raw NAME: ...` lines:

- `update`: each event the view handled, the synthetic ones of the driver
  and the redraw iced sends every frame included.
- `scene`: running the scene graph to the frame's primitive.
- `prepare`: the primitive's `prepare`, uploads and the renderer's work for
  the frame. In the ray traced view it encodes and submits the ray work.
- `render`: the primitive's `render`, encoding the draw commands.
- `cpu`: `scene`, `prepare` and `render` of a frame together.
- `interval`: from the start of one frame's `prepare` to the next, which
  follows the ticks while the driver moves things, else the display.
- `ray_submit` and `ray_done` (ray traced frames only): from the start of
  encoding the ray work to its submission, and to the queue's callback that
  the work is done, which includes queueing and polling.

The times are CPU times on the drawing thread. The GPU time of the
rasterizer, iced's own layout and drawing of the panels, and presenting the
frame are not in them. `ray_done` is the only bound on GPU work it gives.
`CADARA_TRACE_TIMING=1` (see Ray traced view) logs the same ray times for
every ray frame with its stationary frame number and sampling stride, also
outside a measurement.

Timing an orbit of a plate with four holes (right drag, in one command file):

```
timing start
move 1100 650
rpress
move 1104 650
tick
move 1108 650
tick
...
rrelease
timing stop /tmp/track-123-dbg/orbit.txt
```

writes, in a release build on an M-series Mac with a Retina screen (raw
lines cut short here):

```
# CADara frame timing
build: 0.0.0-dev (8f1dccfd4-dirty, 2026-12-16) release
document: Untitled 1 (Part)
measured: 61 frames, 124 events in 1.228 s
window: 2800x1800 physical, scale factor 2, viewport 1400x900 logical
renderer: rasterizer (61 frames)
triangles: 1036

ms           count     median        p90        max
update         124      0.058      0.085      0.105
scene           61      0.026      0.028      0.029
prepare         61      0.214      0.238      0.297
render          61      0.008      0.009      0.010
cpu             61      0.248      0.273      0.333
interval        60     19.873     26.552     31.309

raw update: 0.102 0.025 0.029 ...
raw scene: 0.024 0.023 0.023 ...
raw prepare: 0.204 0.197 0.213 ...
raw render: 0.009 0.007 0.007 ...
raw cpu: 0.237 0.228 0.243 ...
raw interval: 31.309 11.758 27.883 ...
```

The same orbit in the ray traced view (`msg renderer:ray`) drew 147 frames
in the same 1.2 s with the `ray tracer (Metal)` renderer, as the view
redraws for its refinement: cpu median 0.743 ms, `ray_submit` 0.392 ms and
`ray_done` 8.662 ms at the median.

## Picture comparison

The `shots` crate (`crates/shots`) turns shots into PNG files, compares two sets
of shots and runs a driver script that takes a set, through
`cargo make shots` (a release build of the crate, run from the repository
root):

- `cargo make shots png [--scale S] FILE.raw...` writes `FILE.png` beside
  each raw shot, recording the scale S.
- `cargo make shots compare [--tolerance N] [--out DIR] TIP BASE [BASE2]`
  compares every shot in the folder TIP with the shot of the same name
  (without extension, a PNG before a raw shot) in BASE and, given BASE2, in
  a second run of the base. Per shot it prints the size and scale, the
  renderer, for each base the number of pixels whose largest channel
  differs by more than N (0 without `--tolerance`) and the largest channel
  difference, the two base runs against each other, and a verdict:
  `matches a base run` when it is the same picture as either base run,
  `within tolerance N of a base run` when no pixel differs from one by more
  than N but some differ, `differs from both`, or `unchecked` when a set
  lacks the shot or the shots cannot be compared. It refuses to compare
  shots of different sizes, or whose PNG files record different scales or
  renderers (ray traced shots of two backends among them), and notes a ray
  traced shot taken while the view still refined. For a shot that differs
  it notes the rectangle of the differing pixels and writes a difference
  image `NAME.vs-a.png` (`vs-b` for the second base) into DIR (`TIP/diff`
  without `--out`), after removing the difference images an earlier
  comparison wrote there: the tip faded, pixels above the tolerance red,
  pixels that differ within it amber. It exits with 0 when every shot
  matches a base run, also within the tolerance, 1 when one differs from
  all and 2 when one is unchecked.
- `cargo make shots run --app BIN [--out DIR] [--projects FOLDER] SCRIPT`
  starts the app BIN with the driver, the projects folder `DIR/driver/projects`
  (a copy of FOLDER without its thumbnails, which each run draws anew, or
  empty) and a hidden window, sends SCRIPT one command file after another
  (blank lines end a command file, `#` starts a comment, `{out}` stands for
  DIR), waits for each to be taken and for the shots and timing reports it
  names to be written, and once it ran the last one lets the app quit like
  `msg quit`, which saves its projects. The app's log goes to
  `DIR/app.log`. It refuses a `DIR/driver` that an earlier run did not make.

Two scripts in `crates/shots/scripts` shoot the states a change to what the
view draws most likely affects. `drawing-models.txt` builds the models once
with the driver: a plate with four holes and a dimensioned sketch, an
Assembly placing it twice apart and one placing it twice overlapping.
`drawing-states.txt` starts from a copy of that projects folder and shoots
the plate with its top face selected and its front face hovered, its front
top edge hovered, its sketch with the dimension and a constraint glyph, a
sketch on its top face over the body, the Fillet preview of an edge, a
Section across the selected face, a datum plane, a phone sized window, the
ray traced view, a joint between two holes in its dialog, an interference
check with the overlap drawn, and the Projects page with the thumbnails of
the example project. For a pull request that changes drawing, build the
models once, shoot the states twice with the base build and once with the
tip, and compare:

```bash
cargo build -p cadara --all-features  # on the base, then copy target/debug/hinagata to /tmp/cadara-base
cargo make shots run --app /tmp/cadara-base --out /tmp/shots/models crates/shots/scripts/drawing-models.txt
M=/tmp/shots/models/driver/projects
S=crates/shots/scripts/drawing-states.txt
cargo make shots run --app /tmp/cadara-base --projects $M --out /tmp/shots/base1 $S
cargo make shots run --app /tmp/cadara-base --projects $M --out /tmp/shots/base2 $S
cargo make shots run --app target/debug/hinagata --projects $M --out /tmp/shots/tip $S
cargo make shots compare /tmp/shots/tip /tmp/shots/base1 /tmp/shots/base2
```

The base build makes the models, since a later build opens what an earlier
one saved. Two runs of one debug build from one models folder, compared
(`cargo make shots compare /tmp/shots/run1 /tmp/shots/run2`):

```
tip: /tmp/shots/run1
base a: /tmp/shots/run2
tolerance: 0 (a pixel differs when a channel differs by more)

shot                  size          renderer            vs a         verdict
01-part-hover-select  2800x1800 @2  rasterizer          0 px, max 0  matches the base
02-edge-hover         2800x1800 @2  rasterizer          0 px, max 0  matches the base
03-sketch-dimension   2800x1800 @2  rasterizer          0 px, max 0  matches the base
04-sketch-over-body   2800x1800 @2  rasterizer          0 px, max 0  matches the base
05-fillet-preview     2800x1800 @2  rasterizer          0 px, max 0  matches the base
06-section-selection  2800x1800 @2  rasterizer          0 px, max 0  matches the base
07-datum-plane        2800x1800 @2  rasterizer          0 px, max 0  matches the base
08-phone              780x1688 @2   rasterizer          0 px, max 0  matches the base
09-ray-traced         2800x1800 @2  ray tracer (Metal)  0 px, max 0  matches the base
10-assembly-joint     2800x1800 @2  rasterizer          0 px, max 0  matches the base
11-interference       2800x1800 @2  rasterizer          0 px, max 0  matches the base
12-projects-page      2800x1800 @2  ?                   0 px, max 0  matches the base

12 shots: 12 match, 0 differ, 0 unchecked
```

Runs from one models folder match, in debug and in release builds with
the driver. Runs that each build their models do not: every run gives its
sketch entities new random ids, the sketch orders the curves of its
profile by those ids (`crates/modeling-module/src/profile.rs`), so the
faces of a body, and the triangles and strokes drawn from them, come in
another order, and strokes that overlap blend in another order, one level
apart at a few pixels. A saved project keeps its ids, so it draws the same
in every run. The Projects page shows how long ago each example was
edited, so a set shot on another day can differ there.

## Steps

`msg add:NAME` takes `sketch`, `extrude`, `fillet`, `chamfer`, `hole`, `thread`,
`datum`, `shell`, `draft`, `combine`, `split`, `revolve`, `sweep`, `loft`, `coil`, `gear`, `rib`, `contourflange`, `flange`, `converttosheet`, `pattern`, `move`, `deleteface`, `offsetface`, `moveface`, `thicken`, `lid` and `scale`,
and `pipe` for a Sweep with a round profile, like the tool search's `Pipe or tube`. The Move dialog starts on the picked or only body,
`msg field:body` then takes the body of the next face clicked, and the
manipulator or `msg value:x=<mm>` / `msg value:rotate_z=<deg>` place it.
`msg mtype:<free|align>` sets its Type and `msg add:align` opens it as an
Align. `msg field:from` and `msg field:to` take the snap clicked next, `msg
plane:<xy|yz|xz>` puts To on that origin plane, `msg flip` presses its Flip
and `msg value:offset=<mm>` types its Offset.
`msg plane:<xy|yz|xz|face>` puts the sketch being placed, or else the open
dialog's Plane field (Datum, Mirror, Image, Draft), on that origin plane or the
picked face.
`msg extent:<blind|symmetric|through|toface|tonext>` and
`msg emode:<add|subtract|newbody>` set the Extrude options, `msg flip`
presses its Flip and `msg value:taper_angle=<deg>` types its Taper angle.
`msg htype:<simple|counterbore|countersink|hexagon|dshaft>`,
`msg hextent:<distance|toface|all>` and `msg htip:<flat|angle>` set the Hole
options (`toface` then picks its End face), `msg flip` presses its Flip,
`msg field:centers` takes the face, cylinder or sketch points clicked next,
`msg field:references` its edges and `msg field:endface` the face it drills
to. `msg hsize:<m5|m3x5.7|4mm|m3nut|5x4.5mm|...|custom>` picks its Size, `msg hsize:list`
opens or closes the list of sizes, `msg hsizes:<screw|insert|wood|nut>` presses
one of its tabs, `msg moreoptions` presses the More options line of the
Hole, Sweep and Coil dialogs, and `msg hfit:<close|normal|loose|tap>` sets its
Fit, `msg hthread:<on|off>` its Threaded and `msg hprint` presses its
Make printable. `dump` logs the first two
(`debug dump size: M5 Normal`, `M3 x 5.7 Normal`, `M3 nut`,
`5 x 4.5 mm D shaft`, `custom`) and the thread
(`debug dump thread: M5 x 0.8`, `none`), and for a hexagon or D the direction
in its plane its first flat ran along at an angle of 0 when it was placed and
whether the edge it follows is stored
(`debug dump pocket: along=(1.000, 0.000) edge=stored`, `along=none`). Its
numbers type by label, such as `msg value:counterbore_depth=3` or
`msg value:from_edge_1=4`, and `msg value:from_end=20` and
`msg value:angle_around=90` on a cylinder.
`msg sweepprofile:<sketch|round>` sets the Sweep's Profile, and `msg hollow`
toggles Hollow of a round one, whose sizes type as `msg value:diameter=<mm>`
and `msg value:thickness=<mm>`.
`msg tkind:<screw|jarlid>` picks a Thread's Type,
`msg tsize:<m5|...|custom>` its Size and `msg tsize:list` opens or closes
its list, `msg tlength:<whole|distance>` sets its Extent, `msg tleft`
presses Left hand and `msg flip` its Flip. `msg field:faces` takes the
round faces clicked next, and its numbers type by label, such as
`msg value:play=0.2`. `dump` logs its size (`debug dump size: M10`,
`custom`) and the thread (`debug dump thread: M10 x 1.5`,
`M10 x 1.5 left hand`, `Jar lid, 4 mm pitch`).
`msg sweeptype:<path|guide>` sets the Sweep's Type (`guide` also starts
picking its Guide rail), `msg orientation:<perpendicular|parallel>` its
Orientation and `msg scaling:<none|scale>` the Profile scaling of a guide rail
sweep. `msg value:taper_angle=<deg>` and `msg value:twist_angle=<deg>` type
into its Taper and Twist angles.
`msg sweepextent:<whole|distance|share>` sets the Sweep's Extent, `msg flip`
presses its Flip, and `msg value:distance=<mm>` or `msg value:percent=<percent>`
types its number.
`msg axis:<x|y|z>` puts that origin axis into the Axis field of a Revolve,
Coil, Pattern or Angle datum, and `msg flip` presses the field's Flip.
`msg coilsize:<pitch|height>` sets the Coil's Size by and
`msg coilsection:<circle|square|sketch>` its Section, `sketch` picking into
its Profiles (`msg field:profiles`, regions picked by clicks). Its numbers type by label,
such as `msg value:revolutions=10` or `msg value:section_size=1.5`, and
`msg emode:<add|subtract|newbody>` sets its Operation.
`msg ribside:<both|one|other>` sets the Rib's Side, `msg flip` presses its
Flip and `msg value:thickness=<mm>` types its Thickness.
A Draft takes the faces clicked next with `msg field:faces`, its Neutral plane
with `msg field:plane` or `msg plane:<xy|yz|xz>`, `msg flip` presses its Flip and
`msg value:angle=<deg>` types its Angle.
`msg flip` also presses the Contour flange's Flip, `msg widthside:<one|symmetric|other>`
sets its Direction, `msg emode:` its Operation, and its numbers type as
`msg value:width=<mm>`, `msg value:thickness=<mm>` and `msg value:inside_radius=<mm>`.
`msg position:<beyond|flush>` sets a Flange's Position and
`msg relief:<square|round|none>` its Relief, `msg field:edges` takes the edges
clicked next, and its numbers type as `msg value:length=<mm>`, `angle` (degrees),
`inside_radius`, `start_inset`, `end_inset`, `relief_width`, `relief_depth` and
`corner_gap`. In Convert to sheet `msg field:face` and `msg field:edges` pick into
its two fields, and its numbers type as `inside_radius`, `corner_gap` and `relief`.
A Gear's numbers type by label, such as `msg value:teeth=40` or
`msg value:play=0.3`, `msg geartype:<outside|ring|rack>` sets its Type,
`msg emode:<add|newbody>` its Operation and
`msg partnerteeth:<n>` types the teeth of the second gear. `dump` logs the
width of the gear or ring or the length of the rack and the line about the
second gear (`debug dump gear: outer diameter=44 partner=Some("Put its center
...")`, `length=` for a rack).
`msg rextent:<oneside|symmetric|twosides>` sets the Revolve Extent, and
`msg value:second_angle=<deg>` types its Second angle. `dump` logs the drafted
axis, the axes drawn in the view (`shown`) and the one under the cursor
(`debug dump axis:`).
`msg field:rim` picks the Rim of a Lid, `msg gap:<tight|sliding|loose>` presses a
button under its Gap, `msg snapfit` toggles its Snap fit, and its numbers type
by label, such as `msg value:lip_height=6` or `msg value:snap_size=0.6`.
`msg connected` presses the Connected faces checkbox of the Delete face and
Move face dialogs, whose Faces `msg field:faces` picks, as in the Offset face
and Thicken dialogs. `msg mtype:<along|turn>` sets the Type of Move face,
`msg axis:<x|y|z>`, `msg flip` and `msg field:axis` its Direction or Axis, and
`msg value:<n>` its Distance in mm or its Angle in degrees.
`msg side:<outside|inside>` sets the Side of a Thicken.
`msg dgroup:<plane|axis|point>` sets the Type of a Datum and
`msg dtype:<offset|angle|midway|points|edgepoint|tangent|axis|axispoints|axisplanes|point|pointlines|pointplane>`
its Method, the first six of a plane, then three of an axis and of a point (and picks into its
first empty field), `msg axis:<x|y|z>` and `msg flip` set an Angle datum's
Axis, `msg value:angle=<deg>` its Angle, `msg field:secondplane` picks a
Midway datum's Second plane and `msg plane2:<xy|yz|xz>` puts it on that
origin plane, `msg axis2:<x|y|z>` puts the Second line of a datum point on that origin axis. `msg field:points`, `msg field:point` and
`msg field:cylinder` pick into the fields of the other types, `msg flip`
presses their Flip, and `dump` logs the points the dialog holds
(`debug dump held points:`) and the one a click takes
(`debug dump point under cursor:`).
`msg ptype:<mirror|linear|circular>` sets the Pattern type,
`msg psource:<features|bodies>` what it copies (and picks into that field),
and `msg pnewbody` toggles New body for copied bodies.
`msg psecond:<on|off>` ticks Second direction of a Linear one, whose Direction 2
`msg field:secondaxis` picks into, `msg axis2:<x|y|z>` puts on an origin axis and
`msg flip2` turns around.
`msg cmode:<join|cut|intersect>` sets the Combine mode, `msg keeptools`
toggles its Keep the other bodies too, `msg gap:<tight|sliding|loose>` picks one of its
gaps for a Subtract (`msg value:gap=<mm>` types one), and `msg field:target` and `msg field:tools` pick
into its Body to keep and Other bodies (a face click or `msg part:<n>` picks a body).
`msg field:splitter` picks into a Split's "Split with", which a click
on a plane or face or `msg plane:<xy|yz|xz>` fills.
`msg scaleabout:<bodies|origin|vertex>` sets the point a Scale keeps in
place (`vertex` picks into its Vertex field, like `msg field:vertex`).
`msg chain` toggles Chain selection under the Sweep dialog's Path field,
`msg closed` the Closed checkbox of the Loft dialog, whose section list
`msg sectionup:<n>` and `msg sectiondown:<n>` click the arrows of row n of, counted
from 0. `key ArrowUp` and `key ArrowDown` select a row there, with `alt` they move it.
`msg loftstart:<free|tangent>` and `msg loftend:<free|tangent>` set the Start
and End of the Loft dialog, `msg value:start_weight=<factor>` and
`msg value:end_weight=<factor>` type their weights.
A press held in place for 0.5 s or a right click (`rpress`, `rrelease`)
outside sketch mode opens the pick list when more than one face, edge,
region, sketch curve or plane the pick mode takes lies under it (`press`,
wait, `release`). `msg picklist` opens it
at the cursor without waiting, `msg pickhover:<n>` shows its n-th entry in
the view, `msg pickchoose:<n>` picks that entry like a click and Esc closes
it. `dump` logs its entries (`debug dump pick list:`).
A click on a shown datum plane where no face, edge, curve or region lies
selects it in plain selection and Measure, and picks it into the End face
field of an Extrude or Hole (`msg field:endface`, `dump` then reads
`EndFace=Some("Datum plane")`), where `msg row:<n>` on the datum's row
does the same. `dump` logs the selected datums
and the plane the cursor lights (`debug dump datums: selected=["Datum 1"]
hover=Some("Datum 1")`).
`msg looksright` presses Looks right beside the selected step's
"A pick was repaired from its neighbors" (or "its position"), "A picked edge was cut and its nearest piece is used" or "A picked region changed, so the
shape may be wrong" warning, keeping the repaired picks, and `msg looksright:<n>`
presses the n-th Looks right of the step, counted from 0.

Value handles: a previewed Extrude (Distance or Symmetric), Revolve, Fillet,
Chamfer, Shell, Lid, Draft, Offset face, Move face, Thicken or Flange shows a drag handle on its number (an arrow, or a knob
on the arc of a Revolve, a Draft or a turned face). `dump` logs the label and value its box shows and its `grab` point: drag it
with `move`/`press`/`move`/`release` split over several command files. Drags
snap to steps by the distance dragged, the value and zoom (see `docs/specs/ux-core.md` section 2.5), Shift drags freely. The
same line names the handle on the selection (`Selection(Extrude)` or
`Selection(Edge)`) with its anchor and step while no draft is open.
`dump` logs where the value box sits and whether it is typed into
(`debug dump value box:`), and `msg valuebox` clicks it.
`key 1`, `key .` and `key -` type into the open step dialog's number that
takes typing like a real key press, `key Tab` keeps it and moves the
ring to the dialog's next control and typing to the next number (`key Tab
shift` moves the ring back), `msg tabkey` only moves typing to the next
number, `key Space` and `key Enter` press the control
with the ring, and without one `key Enter` keeps the typed value or, with
nothing typed, finishes the dialog. `dump` logs the control with the ring
(`debug dump ring: "Flip" in Dialog`, or `none`). It logs the number typing goes to, whether its value box or its
dialog field shows it ready and what is typed into
(`debug dump typing: target=Some("Depth") ready=box edit=None`), then the
open sketch pattern dialog's number that takes typing, the one whose
field has the focus and the one typed into
(`pattern=Some("Count") pattern_focused=None pattern_edit=None`). In the
sketch pattern dialog `key Escape` puts back the number typed into, `key
Tab` moves the ring on and typing to its next number and `key Enter` keeps the typed value
or, with nothing typed, accepts the pattern.
While a sketch is open `dump` logs the text of its dialog's Offset field
(`debug dump sketch offset: "40"`).
`msg edgekind:<fillet|chamfer>` presses the Fillet or Chamfer switch of the
open edge dialog.
`msg chamfertype:<equal|two|angle>` presses the Chamfer type of the open
Chamfer dialog and `msg flip` its Flip. The second number is `Distance 2`
(`msg value:distance_2=5`) or `Angle` in degrees (`msg value:angle=30`).
`msg addradius` presses `Add another radius` in the Fillet dialog and `msg
removeradius:<n>` the `Remove` of its n-th set. With several sets their radii
are labelled `Set 1 radius`, `Set 2 radius` and so on (`msg
value:set_2_radius=5`), and `dump` lists the Edges of the further sets as
`Set2`, `Set3` among the fields.
`msg changeradius:<n>` presses `Change along the edge` of the n-th set (1
without sets), `msg oneradius:<n>` its `Use one radius` and `msg
swapends:<n>` its `Swap ends`. The radii of a changing set are labelled
`Start radius` and `End radius` (`msg value:end_radius=5`), with several sets
`Set 2 start radius` and so on.

`dump` logs the suggestion bar (`debug dump suggestions:`): the selection's
name or the armed tool's, the line under it, the tiles in order, the armed
tool's pick chips and the tiles that are greyed. `msg suggest:<n>` presses
the n-th tile, counted from 1, and `msg suggest:done` presses the `Done` of
an armed tool.

While the dialog tells about an open outline, `dump` also logs how many
ends the view rings (`debug dump open outline: 2 loose ends`).

## Design panel

`n` counts steps from 0 at the top. `msg row:<n>` selects a row (a selected
sketch draws through the model), `msg hoverrow:<n>` rests the pointer on its
row and `msg hoverrow:off` takes it away again. `msg addrow:<n>` adds a row
to the selection or takes it out like Ctrl/Cmd+click, `msg rowsto:<n>`
selects the rows from the last clicked one like Shift+click,
`msg selectmore:<n>` presses `Select more` in the menu of a row and
`msg selectdone` presses `Done`. `dump` lists the selected rows and whether
`Select more` is on (`debug dump selected rows:`). `msg eye:<n>` clicks its eye, `msg select:<n>`
or `msg edit:<n>` opens its step like Edit in its menu (a sketch in sketch
mode), `msg menu:<n>` opens its context menu, `msg rename:<n>`, `msg renametext:<text>` and
`msg renamecommit` rename it, and
`msg treekey:<up|down|shiftup|shiftdown|left|right|enter|f2|delete|h|group|ungroup>`
sends a tree key. `msg delete` deletes the selected rows, `msg confirmstep`
answers its question. `msg rollback:<n>` puts the rollback marker below step `n` and `msg rollback:end` at the end.
`msg suppress:<n>`
and `msg unsuppress:<n>` suppress or unsuppress step `n` like its menu,
and `dump` lists the suppressed steps.

`f<n>` names the n-th folder of the tree, counted from 0, in place of a step
in `msg row`, `addrow`, `rowsto`, `selectmore`, `menu` and `rename`
(`msg row:f0`). `msg group` puts the selected steps into a folder and opens
its name for typing like Ctrl/Cmd+G, `msg ungroup:f<n>` removes a folder and
`msg togglefolder:f<n>` clicks its triangle. `msg moverow:<row>:<to>` drops
the row of a step or folder into the gap below `to` steps, with `:f<n>`
behind it inside that folder (`msg moverow:4:2:f0`). `dump` lists the rows of
the tree from the top, each folder with its number of steps, whether it is
open, held open or collapsed and the sign it shows, the steps in one
indented (`debug dump tree:`).

`msg title_menu`
opens the document title menu, `msg docrename`, `msg docname:<text>` and
`msg doccommit` rename the document (`msg docname:Desk lamp`). `msg part:<n>`, `msg parthide:<n>`,
`msg partrename:<n>` and `msg partmenu:<n>` select, hide or show, rename, or
open the menu of the part at `n`, counted from 0. `msg partisolate:<n>`
presses `Isolate` (or `Show all`) in that part's menu. `dump` logs what is
hidden in a Part (`debug dump hidden: steps=["Sketch 1"] parts=["Part 1"]`).

## Projects tab

Drags of explorer rows and project cards need no messages: `uimove` onto the
row or card, `uipress`, `uimove` in steps across the target, `uirelease`.
A document row dragged onto an Assembly tab the same way places it there,
held over the tab for 0.5 s (a `sleep` between `uimove` lines) it goes on
into the tab's view. `dump` logs the row drag: what it places and where,
or why the target refuses it.

`msg branch:new:<name>` creates a branch of the project of the tab on
screen (else of the shown project) from its open branch at the newest
point and switches to it, `msg branch:switch:<name>` switches every tab of
that project to the branch, closing those whose data it lacks until the
branch they came from opens again, and `msg branch:merge:<name>` merges
that branch into the open one, one step of the project's Undo
(`docs/specs/branches.md`). Each tab that stays open keeps its camera.
`msg branch:rename:<name>=<new>` renames a branch and
`msg branch:delete:<name>` deletes one that isn't open, with the drafts
kept on it. Names ignore case, two branches of one name take the first
listed, and `_` types a space.
`dump` logs the branches with their authors, the open one starred
(`debug dump branches: Main by -, *Tall by Robin`, `-` for no display
name).

`msg newproject:<collection>` (creates and shows an empty project),
`msg newdoc` (new Part in the shown project, opened in a tab,
`msg newdoc:<folder>` inside that folder), `msg newassembly` and
`msg newassembly:<folder>` (the same for a new Assembly), `msg newemptydrawing`
and `msg newemptydrawing:<folder>` (the same for a new Drawing without a sheet), `msg newdocmenu` and `msg newdocmenu:<folder>` (open the
`+ New document` menu at the cursor, Enter then picks Part), `msg openproject:<n>` (n-th listed
project, a fresh projects folder lists the example project `Examples`), `msg openlamp` (opens its Desk lamp like the link of the website, adding the project to a library without it), `msg renameproject:<n>` (starts renaming the n-th listed project,
then `msg draft:<name>` and `msg submitdraft`), `msg projectmenu:<n>` (opens the
menu of the n-th listed project at the cursor), `msg delproject:<n>` (asks to delete the
n-th listed project, `msg confirmdelproject` confirms), `msg collectionmenu:<name>` (opens
the menu of the collection at the cursor), `msg renamecollection:<name>` (starts renaming it,
then `msg draft:<name>` and `msg submitdraft`), `msg delcollection:<name>` (asks to delete it,
`msg confirmdelcollection` confirms, `_` types a space in each), `msg movetocollection:<n>:<collection>`
(moves the n-th listed project into the collection, `_` types a space), `msg newfolder:<name>`, `msg expand:<folder>` (toggles a folder
row), `msg openfolder:<folder>` (shows a folder on its own page), `msg opendoc:<n>` (n-th document of the shown project by name), `msg seldoc:<n>`
(selects its row, so Enter, F2 and Del act on it),
`msg opendata:<n>` (n-th data of the document on screen, in its tab),
`msg nav:<breadcrumb index>`, `msg home`, `msg recent` (opens or closes the recent documents),
`msg tab:<n>` (0 is Projects), `msg closetab:<n>`, `msg reopentab` (opens the document closed last again),
`msg switcher` (opens or closes the document switcher's list on Compact and
Phone), `msg draft:<text>` and `msg submitdraft` for in-place
name fields (`_` types a space), `msg leavedraft` (a press outside the field
of a new collection, project or folder, of a collection being renamed or of
a description), `msg editdescription` (starts writing the description of the
shown project or collection, then `msg draft:<text>` and `msg submitdraft`),
`msg newtag` (opens the field that adds tags to the shown project, also
filled with `msg draft:<text>` and `msg submitdraft`), `msg removetag:<tag>`,
`msg tagfilter:<tag>` (presses a tag of the Filter panel of a collection),
`msg pagefilter:<text>` (the filter field of the shown page), `msg search:<text>`, `msg searchdown` and
`msg searchenter` for the header search. `msg exportproject:<n>:<path>`
writes the `.hinagata` archive of the n-th listed project to `path` without
the save dialog, `msg copyproject:<n>` chooses its `Save a copy`, `msg exportall:<path>` writes
the zip file of `Export all projects`, `msg browserstorage:maygo`, `:lost` and `:back` have
the app take its storage for one the browser may delete, lost or reached
again (`web.md`), `msg dismissbackupnote` closes the note of the first, and
`msg importproject:<path>` imports a `.hinagata` archive
without the picker and opens it once it is read, which `shot` and `dump` wait for. `msg quit` closes the window like the close button,
writing pending changes and open drafts first. `msg importstep:<path>`
imports a STEP or STL file as a new document in the shown project and folder,
like `Import STEP or STL…`, and opens it once it is read, which `shot` and `dump` wait
for. A file with several parts opens its import dialog instead: `msg stepimport:assembly` and
`msg stepimport:part` choose what it becomes, and an STL file one whose unit
`msg stepimport:unit=mm` (`cm`, `m`, `in`) presses. `msg stepimport:accept` presses Import and
`msg stepimport:cancel` Cancel. `msg stepimport:open` opens the dialog of the oldest file that waits
in a notice. `msg replaceassembly:<path>` reads the file at `path` as the new file of the imported
Assembly on screen, like `Replace file…` in its title menu. Its dialog takes the same `accept` and
`cancel`, and `msg stepimport:gone=<n>` checks or unchecks the n-th thing the file no longer holds,
counted from 0, and `msg stepimport:take=<n>` the n-th part that keeps a file of its own. `msg importinto:<path>` imports a file into the document on screen instead, like
`Import` of a Part and `From file…` in the Insert dialog of an Assembly. `msg stopread` stops the oldest file being read. `msg attach:<path>` adds the bytes of a file as an
attachment of the shown project, logging its id, and `dump` lists the shown
project's attachments as held or missing and logs the data of the tab on
screen with its kind (`Part`, `Assembly`, or `none` for a document that lost
its content), the assembly holding it when it is an inline part, and the
tab's label.

`msg renamerow:<n>` starts renaming the n-th document of the shown project
in its row, and `msg draft:<name>` types the name, `_` for a space.
`msg duplicaterow:<n>` duplicates the n-th document of the shown project,
counted as `msg opendoc:<n>` counts, like `Duplicate` in its row menu, and
`msg duplicate` duplicates the document of the tab on screen from its
title menu (`docs/specs/duplicate.md`). `msg docmenu:<n>` opens the n-th
document's row menu at the cursor and `msg filter:<text>` sets the page's
filter (empty clears it). `dump` logs `debug dump page: selected document
"<name>" <id> in "<folder>" filter "<text>"` on the Projects page (or the
selected folder or inline part, or `nothing`), and `debug dump document:
"<name>" <id> in "<folder>" duplicated <true|false>` in a document tab,
`true` when Duplicate opened it.

`msg copyto:<n>` opens the dialog of `Copy to project…` for the n-th document
of the shown project and `msg copyto` for the document of the tab on screen
(`docs/specs/copy-to-project.md`). There `msg copydialog:project=<name>`
chooses a project, `copydialog:new` a new one, which `copydialog:name=<name>`
names, `copydialog:filter=<text>` filters the list,
`copydialog:accept` copies and `copydialog:cancel` closes. While it is open
`dump` logs `debug dump copy dialog: "<what it says>" projects [<names>] chosen
"<name>" blocked "<why>"`, a new project as `chosen "New project: <name>"`.

`msg movedoc:<n>:<folder>` moves the n-th document of the shown project
into the folder like `Move to` (no folder after the colon moves it to the
top level), and `msg pagemenu` opens the menu of the page's empty space at the
cursor. `msg undo` and `msg redo` step the project page while it shows, and
two fingers tap it with four `uitouch` lines in one command file (`1 down`,
`2 down`, `1 up`, `2 up`). `dump` there logs `debug dump page undo:
next=Some("deleting Block") notice=Some(("Deleted Block.", Some("Undo")))`,
what Undo reaches, and the notice at the bottom with its button.

Inline parts on the Projects page count by assembly name, then part name.
`msg docparts:<n>` toggles the inline parts under the n-th document,
`msg inlinepart:<n>` selects one (Enter, F2 and Del then act on it),
`msg inlinepartmenu:<n>` opens its menu at the cursor, `msg owndoc:<n>`
moves it to its own document, `msg delinline:<n>` asks to delete it with
its instances and joints, `msg deldoc:<n>` asks to delete the n-th
document and `msg delfolder:<folder>` a folder with its documents, each
confirmed by `msg confirmdel`. In an inline part's tab
`msg owndoc` moves it to its own document and `msg showassembly` opens its
assembly. `msg showinproject` shows the tab's document on the Projects page.

## Sketch

`msg tool:<select|line|rect|rect-center|rect-3pt|circle|circle-2pt|circle-3pt|ellipse|ellipse-arc|arc|arc-center|arc-tangent|spline|text|slot|polygon|polygon-out|point|trim|project|extend>`
picks a tool (a Rect, Circle, Arc or Polygon variant also becomes its button's
remembered variant), `msg selecttool` presses the `Select` button of the
toolbar on screen (in a Part or an Assembly outside a sketch it closes
Measure, Section and the Insert picker), `msg done` sends Done (it ends the
armed tool, also a running Line chain), `msg toolbutton:<tool>` presses
that tool's toolbar button (the `tool:` names or a constraint name, two in
one command file lock it), `msg toolmenu:<rect|circle|arc|polygon>` opens that button's
variant menu at the top left of the panels (a real one opens from its
chevron with `uipress`, and the menu of the tools that left a narrow toolbar
from its group's `more` button with `uimove`, `uipress` and `uirelease`),
`msg constraint:<name>` presses a Constrain button (e.g.
`constraint:parallel`, `constraint:collinear`, `constraint:concentric`, `constraint:fix`), `msg dim:<n>` opens the n-th dimension's value,
`msg dimval:<value>` and `msg dimcommit` type and commit it, `msg dimdrag:<n>:<x>:<y>`
drops the n-th dimension's value at window point `x y` like a drag of its
pill (one undo step, a real drag is `uipress` on the pill, then `uimove`s in
separate files and `uirelease`), `msg selcon:<n>`
selects the n-th constraint and `msg delcon` deletes it. `msg hovercon:<n>`
hovers the glyph of the n-th constraint of the active sketch, highlighting
its geometry like a real hover. `dump` lists each constraint of the active
sketch with its number, kind, the elements it holds and `auto` (with
`snapped:` naming the element that snapped onto the others), `user` or
`driven`, then `conflict` when it over defines the sketch, as `debug dump points:` every stored point with its position,
as `model_picks` in `debug dump sketch:` how many model vertices and edges
not stored yet the hover, the armed constraint's picks or the typed
dimension use,
as `debug dump glyphs:` the shown glyphs, each with its tooltip, the element
it sits beside, the window point of its center for `uimove` and `uitouch`
and `selected`, the ones drawn on top last,
and as `debug dump inferred:` the kinds of the constraints the drawing
tool's next click at the last `move` adds (`Point on curve`,
`Coincident`, ...), one glyph each. `debug dump live pills:` gives the
window box of their tip (`tip`) and of each value pill of the shape being
drawn (`pills`). During a point drag (`press` on a
point, then `move`s in separate files) `debug dump drag:` logs the dragged
point, where the preview put it, `gap_px` to the cursor, the `tentative`
snaps, the constraints `broken` so far, the one `holding` the point and the
tentative snaps a release now drops (`dropping`: outside their catch zone
or held under 120 ms) and whether a dimension keeps the pulled end of a
spline's arm from the cursor (`locked`). During a curve drag (`press` on a line, circle or
arc away from its points) `debug dump curve drag:` logs the curve,
`gap_px`, the constraints `broken` so far and the one `holding` it.
`key Escape` cancels the drag. `msg selcon:<n>` on an automatic constraint
clicks its glyph, which selects it and offers Keep and Remove beside it.
`msg keepcon` presses Keep, keeping it as `msg constraint:<name>` on its
geometry does, and `msg delcon` presses Remove.

While a line, a 2-point or center rectangle or a center circle follows the cursor,
`key 4` types into its first size (length, width, diameter), `key Tab` moves typing
to the next, `msg drawsize:<n>` types into size `n` like a click on its
pill, `key Enter` places the shape (or types into a size still at 0) and
`key Escape` puts the size typed into back to live, else every held size. `dump` logs `debug dump drawsize:` with the size typing
goes to (`target`), the text typed into it and each size's value, `typed`
when it holds a typed value, and `joined=true` while both sizes show in one
pill.

`msg value:offset=<mm>` types into the sketch dialog's Offset field (an
expression works too) and `msg offsetcommit` commits it, like Enter.

Sketches slice the model at their plane (the dialog's Slice checkbox,
`msg slice` / `msg slice:off`, kept for the session). The dialog's Snap
checkbox (`msg snap` / `msg snap:off`, kept for the session) turns snapping
off for drawing and point drags, like holding Cmd (`hold cmd`, `hold ctrl`
off macOS).

`msg showfree` ticks Show what is still free (`docs/specs/sketch.md`
section 2), or unticks it while the free geometry shows. `dump`
logs `debug dump free:` with `shown=` and every free point of the active
sketch with where it slides (`along (x, y)` or `anywhere`), then each group
of points that only move together with where it slides (`still` when it
only turns) and `turns`, then the arm ends of splines marked as free in the
view (`arms=`).

`msg deletelost` presses Delete on the open sketch's line for its lost
projections, removing them with their constraints as one draft step.

`msg tool:project` (or key `p`) arms Project: clicking a model edge projects
it into the active sketch, a planar face all its edge loops. It stays armed
until Esc.

Patterns: `msg spattern:<mirror|linear|circular>` presses a Pattern button
(opening the pattern dialog, or switching the type of a new pattern), `msg
spfield:<curves|direction|direction2|center|line>` activates a pick field
(a new dialog opens with Curves active unless curves were selected before,
and on the active field it stops picking once the field holds a pick), then clicks on sketch geometry go to it, and a click inside a region
picks the curves bounding it while Curves is active. `msg value:count=5`,
`msg value:spacing=8`, `msg value:count_2=3`, `msg value:spacing_2=6` and
`msg value:angle=90` type into its number fields, `msg flip` presses Flip,
`msg spsecond` / `msg spsecond:off` toggles Second direction and
`msg spspread:<total|step>` sets Angle is, In total or Per copy. `msg accept` and `msg cancel` close
the pattern dialog first. `msg selpat:<n>` selects the glyph of the n-th
pattern of the active sketch (then `msg delcon` deletes the pattern) and
`msg editpat:<n>` reopens its dialog. `dump` logs every pattern with its
copy count, and the open dialog's field, whether it edits a stored pattern
(`existing`) and what blocks Accept. While the dialog shows handles, `dump`
logs each one (`debug dump pattern handle:`) with its value, the screen
point to press for a drag (`grab`) and where its value box sits, and `msg
patbox:<count|spacing|count_2|spacing_2|angle>` clicks that box to type
into it.

Polygons: `msg tool:polygon` and `msg tool:polygon-out` arm the inscribed
and circumscribed variants. While one follows the cursor `msg drawsize:0`
and `msg drawsize:1` type into its diameter and Sides pills, and
`msg value:sides=<n>` types into the Sides field of the open Polygon
dialog, as `key 5` does like a step dialog's first number (`key Enter`
keeps it, a second accepts, `key Escape` puts it back). `msg
toolmenu:polygon` opens the button's variant menu. `msg editpoly:<n>` opens the dialog of the n-th polygon of the
active sketch (from 0), like a double click on it, `msg polyfit:<in|out>`
sets Fit and `msg polycontrol` presses Take control. `msg accept` and
`msg cancel` close the dialog first. `dump` logs every polygon with its
center, sides and fit, the side count of the next one (`next_sides`,
remembered per user) and the open
dialog's values, what blocks Accept and the warning of what its side
count removes (`drops`) (`debug dump polygons:`).

Texts: `msg tool:text` arms the Text tool and a click opens the dialog.
`msg text:<words>` types into its text field, `msg value:height=<text>` into
Height, `msg textfont:<sans|serif|stencil|mono>`,
`msg openfont:<path>` with the font file at `path`, `msg textturn`,
`msg textalign:<left|center|right>` and `msg textstands:<on|middle|under>`
press the choices, and `msg edittext:<n>` opens the dialog of the n-th text
(from 0). `dump` logs the texts and the open dialog's blocker and missing
letters (`debug dump texts:`).

Offsets: `msg spattern:offset` presses Offset and opens its dialog (Curves
picks while nothing was selected before). A click on a curve picks its
connected chain, a click on a picked chain drops it, and a click inside a
region picks or drops the curves bounding it. `msg value:distance=<mm>` types
the distance (negative puts the copy on the other side), `msg flip` negates
it, and `msg valuebox` clicks the value box beside the distance handle,
after which `key` lines type into it and `key Enter` keeps the value. `dump`
logs the offset's `distance=` with its copies and logs its box under
`debug dump value box:`. `msg editpat:<n>` reopens a stored offset like a
pattern.

Fillets and chamfers (`docs/specs/sketch-fillets.md`): `msg
sfillet:<fillet|chamfer>` presses Fillet or Chamfer in the Modify group,
`msg sfcorner:<n>` toggles the corner at the sketch's n-th stored point and
`msg sfcurve:<n>` picks its n-th stored entity (two curves sharing an end
toggle their corner), like clicks while Corners picks. `msg sfpick` clicks
the Corners field (it stops picking only once it holds a corner), `msg sfkind:<equal|two|angle>` sets the chamfer type,
`msg sfvalue:<radius|distance|distance2|angle>=<text>` types into a number
field, `msg sfflip` presses Flip, `msg sfaccept` and `msg sfcancel` close
the dialog. While it is open `msg value:` and `msg flip` do the same as
`msg sfvalue:` and `msg sfflip`, and `msg accept` and `msg cancel` close it
first. `msg selfillet:<n>` selects the glyph of the n-th fillet of the
active sketch, `msg editfillet:<n>` reopens its dialog, `msg
releasefillet:<n>` takes control of it and `msg delfillet:<n>` deletes it
and puts its corners back. `dump` logs every fillet with its corner and
constraint count, and the open dialog's shape, corners, values and what
blocks Accept.

The Move tool of a sketch (`docs/specs/sketch-transform.md`): `msg smove`
presses it. `msg smcurve:<n>` and `msg smpoint:<n>` toggle the sketch's n-th
stored entity or point like clicks while `Curves and points` picks, `msg
smpick:<geometry|center>` clicks that field or `Center`, `msg
smcenter:<middle|origin|n|x,y>` sets the center to the middle, the origin,
the n-th stored point or a place in mm, `msg smvalue:<x|y|angle|scale>=<text>`
types into a number field (`msg value:` does the same while it is open),
`msg smcopy:<0|1>` ticks Copy, and `msg smaccept` and `msg smcancel` close
the dialog, as `msg accept` and `msg cancel` do first. `dump` logs how much
is picked, the values, the center, what the dialog says it removes and what
blocks Accept.

## Assemblies

In an Assembly tab, `n` counts from 0: instances in the Parts panel and
joints in the Joints panel from the top, and documents by name (`msg
partparams:0` opens the Parameters dialog of the first instance).

`msg partslist` switches the Parts panel between the placements and the
quantities of whole parts across all the assemblies inside this one.

`msg add:insert` (or `msg insert`, key `i`) opens the Insert picker,
`msg insert:<n>` opens it with the n-th document selected (Enter inserts it),
`msg insertfilter:<text>` types into its filter,
`msg insertsrc:<n>` opens the Insert draft of that document right away and
`msg insert:file` presses `From file…`, which opens the file picker.
`msg value:x=<mm>` / `msg value:rotate_z=<deg>` type into the placement
fields, the manipulator drags with `move`/`press`/`move`/`release`, and
`msg accept` / `msg cancel` close the draft. `msg move` (key `m`) opens the
Move draft of the selected instance, `msg move:<n>` that of the n-th one,
both only while that instance is free (its menu names what holds it).
`msg ground` (key `g`) grounds or ungrounds the selected instance,
`msg ground:<n>` the n-th one. `msg part:<n>` selects a row,
`msg parthide:<n>` clicks its eye, `msg partopen:<n>` opens its source,
`msg partdelete:<n>` deletes it (asking first when joints go with it, then
`msg confirmdelete`), `msg partmenu:<n>` opens its menu and
`msg partrename:<n>`, `msg renametext:<text>`, `msg renamecommit` rename it.
`msg partowndoc:<n>` moves the inline part of the n-th instance to its own
document. `msg partparams:<n>` opens the Parameters dialog of the n-th
instance, and `msg override:<name>=<text>` types into the field of the
part parameter `name` in the open Insert, Move or Parameters dialog (empty
text resets it), and `msg overridereset:<name>` presses its Reset.

`msg partflexible:<n>` makes the n-th instance, a placed assembly, flexible
or rigid again. `msg partpositions:<n>` opens the Positions dialog of a
flexible one, `msg position:<joint>=<text>` types into the field of the
joint of that name (`_` for a space, `Hinge/offset` or `Hinge/x_offset` for
one of several numbers, else the first, empty text resets it) and `msg positionreset:<joint>`
clicks its `Reset`. `dump` logs a line per flexible instance with each
position and the document's (`debug dump positions: Door 2 ["Hinge
angle=90 in document=0"] note=Some("flexible, 90°") fails=None`), what the
open dialog says of a typed value (`said=Held at the maximum, 110°.` after
the document's) and what `fails` with the positions, and one per part in
it that drags, with where it stands (`debug dump inside: Door 2 Leaf
moves=joint origin=...`).

`msg newpart` makes a new inline part placed beside the others and edits it in
place. `msg partopen:<n>` opens the n-th placed part, counted like `part:<n>`, in
its own tab. Inline parts count from 0 at the top of the assembly's own parts:
`msg place:<n>` opens the Insert draft of the n-th one, `msg inlinemenu:<n>`
opens the menu of its greyed row (shown while no instance places it) and
`msg deletepart:<n>` asks to delete it with its instances and joints, then
`msg confirmdelete`.

`msg add:joint` (or `msg joint`, key `j`) opens the Joint dialog picking
Snap 1, or with two parts selected (a box) on both parts' origins, snaps
are picked with `move`/`press`/`release`.
`msg field:<first|second>` and `msg clear:<first|second>` pick into or
empty a snap, `msg jface:<first|second>` puts an edge snap on the other face
along its edge, `msg
jtype:<rigid|revolute|slider|cylindrical|planar|ball>` sets the motion, `msg jaxis:<x|y|z>` the axis, `msg value:offset=<mm>` and
`msg value:angle=<deg>` the numbers, and `msg flip` toggles Flip. The
arrow on the joint axis drags the Offset with `move`/`press`/`move`/`release`,
and `msg offsetbox` clicks the value box at its tip, which then takes typing
(`dump` logs the box's center, the offset it shows and whether it is typed
into, and the window point the arrow drags from: `debug dump offset arrow:
grab=Some((740.0, 402.0))`).
`msg jlimit:<minimum_angle|maximum_angle|minimum_offset|maximum_offset>`
turns a limit of the motion on at the current value or off, and
`msg value:maximum_angle=<deg>` (or `minimum_offset=<mm>`, ...) types into
a limit that is on. `msg limits` presses the Limits line they stand under.
A Planar joint also takes `value:x_offset=<mm>` and
`jlimit:minimum_x_offset`, named after the two axes across its own, a Ball
joint `value:tilt=<deg>`, `value:direction=<deg>` and `jlimit:maximum_tilt`.
`msg editjoint:<n>` opens the n-th joint, `msg hoverjoint:<n>` hovers its
row (`msg hoverjoint` ends it), `msg selectjoint:<n>` selects its row like a
press (`key Delete` then deletes it), `msg deljoint:<n>` deletes it,
`msg jointmenu:<n>` and `msg jointrename:<n>` open its menu or rename it.
`msg solvetogether` picks `Solve joints together` in that menu, and `dump`
says for each joint whether it has it (`together=true`), and what the warning
badge of its row says where it has one (`warning="..."`).

`msg fillholes` puts copies of the selected part into the free holes like
the one it is joined in, as its tile does. `msg pattern` opens the Pattern
dialog on the selected parts, `msg ptype:<linear|circular|holes>` sets its
type, `msg pjoint:<n>` fills the holes like the one the n-th joint holds a part in, `msg pjoin`
its `Joint` button, `msg paxis:<x|y|z>` an origin axis,
`msg pfield:<parts|axis>` and `msg pclear:<parts|axis>` pick into or empty a
field, `msg value:count=<n>`, `value:spacing=<mm>` and `value:angle=<deg>`
type the numbers, and `msg flip` toggles Flip. Patterns count from 0 in the
order they were added: `msg patternrow:<n>` selects the copies of the n-th
one like a press on its row, `msg patternopen:<n>` clicks its arrow,
`msg patternhide:<n>` its eye, `msg editpattern:<n>` opens it,
`msg delpattern:<n>` deletes it, `msg patternmenu:<n>` and
`msg patternrename:<n>` open its menu or rename it. Copies count from 0 over
all patterns, as `dump` lists them: `msg copy:<n>` selects one,
`msg copyhide:<n>` clicks its eye, `msg copyout:<n>` leaves it out, `msg
copytake:<n>` takes it out as a part of its own and `msg copymenu:<n>` opens
its menu. `msg patternbreak:<n>` breaks a pattern up, and `msg
restoreplaces` clicks `Restore` in the dialog. While the dialog shows
handles, `dump` logs each as for a sketch pattern (`debug dump pattern
handle:`), with whether it is hovered, dragged or typed into, and `msg
patbox:<count|spacing|angle>` clicks its value box.

`msg motionlink` opens the Motion link dialog on what is selected,
`msg motionlink:<n>` on the n-th joint. `msg field:<first|second>` and
`msg clear:<first|second>` pick into or empty a joint field, and while one
picks `msg selectjoint:<n>`, or a click on a part the joint moves, fills it.
`msg value:Joint_1_turns=<deg>` (or `Joint_1_slides=<mm>`, `Joint_2_...`) sets
how far a joint moves, `msg linkmotion:<first|second>=<angle|offset>` which
motion of a Cylindrical joint is meant and `msg reverse` toggles Flip.
For two gears `msg interlock` presses `Interlock teeth`, `msg useteeth` the
`Use them` or `Update` of the line about their teeth, and
`msg updatelink:<n>` the `Update` in the n-th link's row.
`msg editlink:<n>` opens the n-th link, `msg hoverlink:<n>`,
`msg selectlink:<n>` and `msg dellink:<n>` hover, select and delete its row,
`msg linkmenu:<n>` and `msg linkrename:<n>` open its menu or rename it. `dump`
logs each link with its joints, their motions, values and where they were
linked, the teeth its numbers came from, and for two gears their teeth, what
keeps them from meshing and whether they interlock (`debug dump motion link:
Motion link 1 ["Revolute 1 Angle per=40 at=0", "Revolute 2 Angle per=20
at=4.5"] reversed=true teeth=Some([20, 40]) gears=Some(([20, 40], None,
Some(true))) error=None`), and while the dialog is open or a row hovered, the
way each arrow points (`debug dump way arrow: slides along=[1.0, 0.0, 0.0]
at=[0.0, 30.0, 5.0]`, the axis against the clock for one that turns).

What lies inside a placed Assembly is named by indices from 0 with `/`
between them: `1/0` is the first part of what the second instance places,
`1/0/2` the third part of that. Instances count in the order of the Parts
panel, copies of patterns after them. `msg inside:<path>` clicks the row of
such a part, `msg insidefold:<path>` the arrow of a placed Assembly
(`msg insidefold:1`), `msg insidehide:<path>` its eye, `msg
insideopen:<path>` opens the part's document and `msg insidemenu:<path>` its
row's menu. `dump` logs the selected and the hidden parts inside and the
unfolded rows (`debug dump inside: selected=["Bolt 2 in Gearbox"] hidden=[]
unfolded=["Gearbox"]`). `msg picklist`, `msg pickhover:<n>` and
`msg pickchoose:<n>` drive the pick list as in a Part (see Steps), with the
same `debug dump pick list:` line. While no dialog or tool is open the list is
part of the menu of the part under the cursor, and `dump` logs the menu's
entries too (`debug dump part menu: ["Bolt 2", "Open Gearbox", ...]`, with
"(greyed)" behind those that do nothing). `dump` logs the suggestion bar
(`debug dump suggestions:`).

A part drags with `move`/`press`/`move`/`release` on it while no dialog is
open (`touch` with one finger the same), `key Escape` cancels the drag.
A part selected with `msg part:<n>` shows its handles, which drag the same
way: the manipulator of a free part opens its Move draft, the turn arc,
knob and arrow of a part that moves by a joint, or is fixed by Rigid
joints to one that does, set that joint's Angle or Offset.

`msg animate:<n>` plays the n-th joint through its motion (its row menu's
`Animate joint`), `msg animatemodel` every joint that can move, `msg
janimate` toggles the Joint dialog's Animate, `msg stopanimation` stops
(the suggestion bar's Stop). A click or tap in the view, `key Escape` and
any other action stop it too.

`msg explode` opens the Explode dialog with the selected parts,
`msg explode:<n>` the n-th exploded view, counted from 0 in the Views
panel. In the dialog `msg part:<n>` and clicks on parts take parts
into the open step or out of it, `msg along:<x|y|z>` sets the direction,
`msg along` picks it from an edge or face (again stops picking), `msg flip`
turns it, `msg value:distance=<mm>` types the distance, `msg nextstep`
starts a step, `msg step:<n>` opens one, and `msg stepup:<n>`,
`msg stepdown:<n>`, `msg stepdelete:<n>` and `msg stepmenu:<n>` are its
row menu. The arrows drag with `move`/`press`/`move`/`release`, and `dump`
logs where each one is grabbed. `msg explosioneye:<n>` clicks an eye,
`msg explosionmenu:<n>` opens a row's menu, and `msg explosioncopy:<n>`,
`msg explosionrename:<n>` and `msg explosiondelete:<n>` are its actions.
`msg traillines` toggles the dialog's `Trail lines`, `msg evenly` the open
step's `Space evenly`, and `msg suggeststeps` is `Suggest steps`. While a view shows,
`msg slide:<0..1000>` slides it from together to apart, `msg playexploded`
is its Play and Stop, `msg playframe:<seconds>` shows a running play that
far after its start, and `msg puttogether` is `Put together`. `dump` logs
each exploded view with its steps, whether it shows and how far
(`debug dump exploded view: ...`), the arrows (`debug dump explode
arrow: ...`) and the slider with the points of each trail line
(`debug dump slide: ...`).

`dump` logs each instance with its grounding, freedom (`held`, `free`,
`turns`, `slides`, `turns+slides`, `turns+slides across`, `turns every way`, `linkage` on a loop that moves),
placement, world bounds, stored overrides and the Parts row note they give, and errors, each
joint with its kind, axis, offset, angle (and tilt and direction of a Ball), limits, both snaps (kind, instance, world
origin, X and Z), the instance it moved and its error, the hovered snap
candidate with its pick's kind, the kind of what lights up, its distance from
the cursor in px and its frame, the manipulator, the part drag (how many parts
drag, for a part on a loop the joint that places it with its angle and
offset, the dragged instance, the angle and offset it sets, its shift and the
joint handle it grabbed, and the label beside the cursor, whose left, top, right and
bottom in the window `debug dump drag label:` gives next to the lock mark's), the selected part's
joint handles, the hovered one and the lock mark with its part and what holds
it, the animation (what plays,
whether it plays the dialog's joint, and each played joint with the angle
and offset it shows), each pattern with its parts, kind, expressions,
error, warning and the note of its row (`debug dump pattern:`), each copy with its pattern, freedom and placement
(`debug dump copy:`), the open draft and pick fields, the Insert picker's
selected document and filter, the lines of the open dialog's status block
(`debug dump status: error: ...`) and what blocks its Accept (`debug dump
accept: blocked=...`, as for a step) and, while the Export dialog is open,
what the file will lack of failing parts (`debug dump export gap: ...`), and
the name and tiles of the suggestion bar while it shows (`debug dump
suggestions:`).
It also logs each inline part with its data id and how many instances place
it.

`msg partinplace:<n>` (or `msg embedpart:<n>`) edits the part the n-th
instance places in place, like `Edit in place` in its row menu
(`docs/specs/edit-in-place.md`), and does nothing where that is greyed.
`msg partinplace:<path>` edits a part inside a placed Assembly, named like
in `msg inside:<path>` (`msg partinplace:1/0`).
The tab shows the part's workspace with the assembly drawn see-through around
it from a second plugin chain (`ViewportPipeline::set_host`). The part's
own chain draws, picks and sketches in the part's coordinates, with the
instance's overrides, the assembly lying around it moved by the inverse of
the instance's placement, without that instance. Its other instances
show the part's open draft built to the end with their own overrides.
The assembly takes no clicks. `msg backtohost` goes back to the assembly
as `‹ Back to Table` does. `dump` adds where the tab's data is edited
(`debug dump data: <uuid> kind Part in place in Assembly <uuid> at
instance <id> (Leg 2) tab Table`).
While a part is edited in place, `dump` also logs each placement of the
part with the overrides it previews with (`debug dump in place placement:
Leg 2 edited=true overrides=["length=80"]`), the builds to the end the
open draft runs once they landed, the part's own values and each set of
overrides with the placements that share it and their errors (`debug dump
in place build: own values errors=[]`, `debug dump in place build: values
of Leg 3 errors=["Fillet 1: ..."]`), the note of a failed step that builds
with the part's own values (`debug dump in place step: Fillet 1 Leg builds
with its own values.`), the open dialog's status lines for the other
builds (`debug dump in place status: error: With Leg 3's values: Fillet 1
fails. ...`) and the notes under each row of the Parameters panel (`debug
dump in place parameter: length: Leg 2 (this one) uses 80 mm`). Back in
the Assembly, `dump` logs each instance whose part keeps a draft
(`debug dump kept draft: Leg 2 under Leg`).

## Drawings

`msg newdrawing` makes a drawing of the Part, inline part or Assembly on
screen like `New drawing` in its title menu. In a Drawing: `msg baseview` and `msg sideview`
(open the View dialog for a new view), `msg viewlist:<sources|exploded|parts|views|scales|papers>`
(toggles a list of the dialog), `msg viewsource:<n>` (what the view shows, the
n-th of the list, from 0: documents in the order of the project page, each
Assembly followed by its inline parts), `msg viewexploded:<n|off>` (the n-th exploded view of that
Assembly or its parts together), `msg viewpart:<n|all>` (leaves out the n-th part of the
Assembly or brings it back, or shows all of them), `msg viewfrom:<direction>` (`front`, `back`, `top`, `bottom`,
`left`, `right`, `iso`), `msg viewof:<n>` and `msg viewside:<side>` (`right`,
`above`, `left`, `below`) for a side view, `msg hidden:<on|off>`,
`msg tangent:<on|off>`, `msg centers:<on|off>`, `msg axes:<on|off>`, `msg scale:<paper>:<model>` (`msg scale` takes that of
the sheet or the view it belongs to), `msg typescale:<text>` and
`msg submitscale` (Enter in the field of a typed scale), `msg newsheet`
(opens the dialog for the first view of another sheet), `msg showsheet:<n>`,
`msg deletesheet:<n>` and `msg movesheet:<n>` (puts the sheet on screen at that
place; sheets count from 0), `msg editsheet` or `msg editsheet:<n>`
(opens the Sheet dialog, which takes `scale` too), `msg typesheetname:<text>`,
`msg paper:<name>` (`A4`,
`ANSI B`, `custom`), `msg landscape:<on|off>`, `msg typewidth:<text>` and
`msg typeheight:<text>` for custom paper, `msg angle:<first|third>`,
`msg lengths:<mm|inch>`,
`msg edittitle` (opens the Title block dialog),
`msg typetitle:<title|number|author|date|material>=<text>`,
`msg accept`, `msg cancel`, `msg selectview:<n>`, `msg editview:<n>`, `msg deleteview:<n>`,
`msg opensource:<n>` (opens what the n-th view shows, views count from 0 over
all sheets) and `msg fit`. Mouse and touch lines drag views and pan the sheet.

`msg section` opens the dialog of a new section, whose line two clicks on the sheet draw.
`msg sectionline:<n> <x>,<y> <x>,<y>` draws it on the n-th view instead, between two places in
millimeters of the model, `msg sectionflip` looks the other way, `msg sectiondraw` waits for the
line again and `msg viewpart:<n|all>` leaves the n-th part whole or cuts it again, or cuts all.

`msg dimension` opens the dialog of a new dimension, which clicks on the sheet
pick for and place. `msg dimkind:<aligned|horizontal|vertical|diameter|radius|angle>`,
`msg decimals:<auto|0..4>`, `msg looksright` and `msg pickagain` press its
buttons. `msg dimensionmore` folds its rows for a tolerance and own text in or out,
`msg tolerance:<none|symmetric|limits|fit>` and `msg dimnumber:<measured|own>` choose
in them, and `msg typedimension:<field>=<text>` types into the field `symmetric`,
`upper`, `lower`, `fit`, `before`, `after` or `text`. `msg selectdimension:<n>`, `msg editdimension:<n>`,
`msg deletedimension:<n>`, `msg looksright:<n>` and `msg pickagain:<n>` act on the
n-th dimension, counted from 0 over all sheets. `msg note` opens the dialog of a
new note, `msg typenote:<line>=<text>` types a line of it, counted from 1, and
`msg selectnote:<n>`, `msg editnote:<n>` and `msg deletenote:<n>` act on the n-th.

`msg partslist` opens the dialog of a new parts list, `msg balloons:<on|off>` sets whether the view
shows its numbers, and `msg listtoblock` and `msg arrangeballoons` press its buttons.
`msg selectpartslist:<n>`, `msg editpartslist:<n>` and `msg deletepartslist:<n>` act on the n-th list.
`dump` prints a line for each list on the sheet, with its texts, columns, rows without room and
area, and one for each number on a view (`balloon 1 at=(..) to=(..) screen=(..)`).

`msg export` opens the Export dialog of a drawing and `msg cancel` closes it.
`msg exportformat:<pdf|dxf>`, `msg exportsheets:<all|shown>` (what a PDF holds),
`msg exportlist` (toggles the list of contents),
`msg exportcontents:<sheet|n>` (the n-th view at full size) and
`msg exporttext:<text|lines>` set its choices, and `msg export:<pdf|dxf>:<path>`
writes the file right away with them. Put a `wait` before it, since it refuses a
sheet whose lines are still worked out. The lines of the sheets that are not on
screen are worked out once the dialog is open, so with several sheets open it
first. `msg exportto:<path>` keeps the dialog open and lets its `Export` button
and `key Enter` write there without asking.

`dump` prints the number of sheets, the size of the one on screen in
millimeters, the zoom in pixels per millimeter, how often the tab asked for
lines, which dragging a view must not raise, and how many pictures of them it
keeps, one per view on screen:

    sheets=1 shown=[297.0, 210.0] zoom=3.271 line asks=1 pictures=1

the texts of the title block and beside the border as the sheet shows them:

    texts=["Author", "Date", "Material", "Number", "Scale", "1:1", ...]

why the open Export dialog makes no file, while it says so with the mark of an
error:

    export error="Front shows no lines. Untitled 1 has no shape yet. Open it and model it."

and a line per view of that sheet with its scale, its middle and size in
millimeters of paper, its number of strokes, where its middle shows in the
window, and `label=` (its scale written below it), `side of`, `exploded=` (the
exploded view it shows or `"gone"`, with its number of `trails=`), `selected`,
`misfit=` (what the sheet says of a view it has no room for) or `trouble=` where
they apply:

    view Front scale=2:1 at=(148.50, 105.00) size=(80.00, 40.00) strokes=14 screen=(800.0, 450.0)

then a line per dimension, the one being added too, with how far its number can be
trusted (`Sure`, `Repaired` or `Lost`) and where that number shows, and one per
note:

    dimension "Ø16" of Front kind=Diameter trust=Sure at=(191.10, 154.38) screen=(985.0, 321.8) selected
    note ["Deburr all edges"] screen=(420.0, 610.0)

## DXF import

`msg dxf:<path>` imports the DXF file at `path` into the open sketch, without
the file picker, or into a new one that then takes `msg plane:<xy|yz|xz>`.
`msg drawingunit:<mm|cm|m|in|ft>` (or the name of the unit the file is in) and
`msg drawingplace:<file|centered>` set the dialog's unit and position,
`msg drawinglayer:<name>` checks or unchecks a layer, and `msg accept` and
`msg cancel` close it. `dump` logs its choices, how many points, curves and
loose ends come in, and what stops Accept (`debug dump drawing:`).

## Reference images

`msg replacefile:<path>` reads the STEP file at `path` as the new file of the open Import dialog,
like `Replace file…`, which `shot` and `dump` wait for, `msg replacefile:drop` goes back to the file
the step has, and `msg replacepart:<n>` picks the n-th part of the new file, counted from 0. `dump`
lists what the dialog says of it.

`msg image:<path>` opens an Image draft with the PNG or JPEG file at `path`,
without the file picker, once it is read, which `shot` and `dump` wait for, and offers planes: `msg plane:<xy|yz|xz>` or a click
on a planar face picks one. `msg value:<x|y|rotation|width|opacity>=<value>`
sets the numbers and `msg flip` toggles Flip. Once it has a plane, the draft
shows the manipulator in the image's plane: its two arrows, the ring about
the normal and the center square drag with `move`/`press`/`move`/`release`.
`msg calibrate` starts or stops calibrating: two clicks on the image's plane,
then `msg value:distance=<mm>` (or `key` lines with the digits, since the
Distance field has the focus) and `key Enter` scale the image about the first
click. `dump` logs each image's corners and opacity and the calibration's
points and measured distance.

## Lessons

A debug session starts without the offer of the first lesson, so an
empty part shows no card. `msg lesson:offer` turns the offer on as a
first launch does, `msg lesson:start` presses its `Show me` (it starts
the lesson in the part on screen also without the offer) and `msg
lesson:decline` its `No thanks`. `msg lesson:open` presses the lesson's
card in the Learning Center. Both take the first lesson, the key tag, or
the one named behind them: `shelf-bracket`, `wall-plate`, `knob` or
`hinge` (`msg lesson:start:knob`). The hinge needs an Assembly, which `msg
lesson:open:hinge` makes. `msg lesson:skip`, `msg lesson:hide` and
`msg lesson:done` press `Skip`, the cross and `Done` of the card, `msg
lesson:show` sends `Show lesson` of the title menu, `msg lesson:unfold`
and `msg lesson:fold` open and fold the card on a phone, and `msg
lesson:showme` presses its `Show me`, which draws a ring around the
control the step names. `dump` logs `debug dump lesson:` with `none`,
`offer`, `hidden`, or the lesson, the step on screen and the steps done
(`key-tag at hole, done start-sketch outline`, `again` behind the step
that comes up a second time).

## Sessions

`CADARA_SESSIONS_HERE=1`
keeps every connection within this device and the local network off, so two
instances with a projects folder each can meet over a `cadara-signaling` on
this device (`docs/signaling.md`). Set it in every debug session that doesn't
test the network itself. The messages act on the project of the tab on
screen, else on the shown project, `_` types a space in a name, and people
and requests count from 0 as `dump` lists them.

- `msg signaling:<address>` uses this signaling service
  (`ws://127.0.0.1:8900`), without an address none, `msg
  relay:<address>:<user>:<password>` a relay (`msg relay:` none), and `msg localnetwork:on` or
  `:off` the local network. The projects folder keeps them.
- `msg invite`, `msg join` and `msg connection` open the Invite or session box
  of the project, the Join box and the connection settings. `msg
  boxtype:<field>:<text>` fills a field of the open box: `code`,
  `hostservice`, `name`, `service`, `relay`, `relayuser` or `relaypassword`.
  A `code` is read like a pasted one. Its buttons take `ui*` clicks, and `key Escape` closes it. After `msg browserboxes` the boxes say
  what they say in a browser. `msg noway:<host>` shows in the Join box what it
  says when the devices could not reach each other, without a name before the
  host's is known.
- `msg invite:<name>` hosts a session of the project under this name of the
  user, `msg replacecode` gives it a new code and `msg endsession` ends it.
  `msg sessioncode:<path>` writes its code to a file. A code lets people in,
  so the log never holds it.
- `msg join:<code>:<name>` asks to join, `msg canceljoin` gives up. Once
  admitted, the project shows as soon as all of it arrived.
- `msg admit:<n>:<view|own|shared>` lets the n-th request in to view, with a
  branch of its own or to edit shared branches, with `:same` after it as the
  person with the same user id from before. `msg decline:<n>` declines it.
- `msg access:<n>:<view|own|shared>` changes what the n-th person may do and
  `msg removeguest:<n>` removes them.
- `msg disconnect` ends the connection of a guest until `msg reconnect`,
  which also takes a session back that another browser tab or a window with
  a lock of its own took. While another window holds it that does nothing.
- `msg hidedraft:<n>` hides the n-th draft of somebody else in the shown
  tab, or shows it again.

- `msg losttext:copy` and `msg losttext:close` press the buttons of the notice
  about a text typed for something another person deleted. `dump` logs it as
  `debug dump lost text: “Extrude 1” was deleted by Robin. typed="Riser" more=0`.

`dump` logs the open box, the request on screen with the role chosen for it,
whether its buttons take presses (`ready`) and whether it is folded,
and a line for each service, request and person, how far a guest is
and what this copy may write. `looks` counts how often it looked for refused
changes to move into a copy. `returns` says whether a person comes back by
themselves, which nobody does after the session ended. `draft` is the label
of a draft somebody else has open in the shown tab. `status` is what the
card and the title box of the shown project say, with its tip after it:

```text
debug dump session: box session
debug dump session: box request code=HNC-PG5 role=ViewOnly before=None ready=true folded=false
debug dump session: hosting runs=true code=true elsewhere=false stored=true
debug dump session: request 0 Robin code=HNC-PG5
debug dump session: person 0 Kim code=K4W-7TR access=own connected=true removed=false returns=true
debug dump session: guest host=Alex arrived=true stage=In
debug dump session: sync waiting=0 refused=0 looks=1
debug dump session: draft 0 Alex: Adding Extrude 2 hidden=false
debug dump session: status "Up to date": Connected to Alex
```

## Goals

`msg goal:open:<title>` opens the card of the goal with that title as its
row in the tool search does, `msg goal:show:<name>` presses the name of a
tool or button, any the goals name while a card is open, which draws the ring (`_` types a space in both),
and `msg goal:close`, `msg goal:fold` and `msg goal:unfold` close, fold and
open the card, the last two on a phone. `dump` logs `debug dump goal:` with
`none` or the title, what comes before the first step, a pressed name the
page doesn't show and where the ring lies (`"Make a hollow box", ring around
Shell at 318 700`), which for `History` is what the user presses next to get
to it. The tool search logs the goals it lists as rows
like the tools.

## Section, Measure and Export

`msg section` (or key `v`) opens the Section Analysis panel on a new
section, or closes the open panel keeping its section. `msg section:<xy|yz|xz>`
cuts the open panel's section along that origin plane like its XY, XZ and YZ
buttons, or opens the panel on a new section cut along it, and `msg section:pick`
picks the plane in the view again. While it is open, `msg value:offset=<mm>`
sets the offset, `msg flip` hides the other side, `msg section:ok` saves the
section and `msg section:cancel` drops the panel's changes. Saved sections
count from 0 as their rows list them: `msg section:edit:<n>` opens the panel
on one, `msg section:eye:<n>` clicks its eye, `msg section:menu:<n>` opens
its row menu and `msg section:delete:<n>` deletes it.

`msg measure` (or key `u`) opens or closes the Measure panel. Its picks use
`PickMode::Measure`: faces and edges, or a snap point when the cursor is
within 16 px of it, except an edge's midpoint or a flat face's center,
which pick the edge or face. On a face the snap points are the ends and
circle centers of its edges. A
pick after two clears them and starts a new measurement. While it is open
`msg part:<n>` picks the n-th part as a whole or drops it when it is
picked beside another pick, `msg inside:<path>` does the same for a part
inside a placed Assembly, and `msg pickchoose:<n>` on the pick list's entry
for a body, part or Assembly. `dump` logs the picks
and quantities (`debug dump measure:`), whether they still compute and
whether an exploded view shows the two picks apart, so they measure
nothing.
Two picks log the ΔX, ΔY, ΔZ row as `Components`, Plane distance as
`PlaneDistance` and Axis distance as `AxisDistance`, also where the panel
leaves a row out (`debug dump measure: picks=2
quantities=[Distance(26.248809496813376), Components([17.0, 0.0, 20.0]),
PlaneDistance(20.0), Angle(0.0)] mass=None computing=false apart=false`).

In a Part or an Assembly tab `msg interference` opens or closes the
Interference panel on the selected parts, and `msg interference:gap:<text>`
types into its `Gaps below`. Rows count from 0 as the panel lists them,
the overlaps, then the gaps, then the touching pairs:
`msg interference:hover:<n>` hovers a row and `msg interference:unhover`
ends it, `msg interference:select:<n>` presses a row,
`msg interference:stop` and `msg interference:again` press Stop and Check
again, and `msg interference:touching` folds or unfolds the touching pairs. `dump` logs the parts, the pairs compared of those to compare, how
many the kernel compared rather than reused, whether it runs, stopped or
waits for a drag or an open step, each overlapping pair with its volume, the
size of `Gaps below` in mm, each gap below it with its distance (`at most`
when the search gave up), the touching pairs, whether they are folded, and
whether a row is hovered and selected (`debug dump interference:
parts=4 pairs=3/3 compared=3 ... overlaps=[Block+Pin:785.398163] limit=0.2
gaps=[Block+Lid:0.100000] touching=[Pin+Lid] folded=false hovered=false
selected=true`). It logs every row, also those the panel leaves out after
the first 100 of a list.

Section, Measure, `msg fit`, `msg projection` and `msg view:` work the same
in Part and Assembly tabs (`crates/workspace-kit/src/analysis.rs`).

Named views (`docs/specs/named-views.md`) work the same in Part and
Assembly tabs (`crates/workspace-kit/src/views.rs`) and act on a view by
the name its row shows: `msg saveview` saves what the view shows as the
next "View N" and opens its name for typing, `msg recallview:<name>`
recalls it into the free area of the window now, `msg updateview:<name>`
saves what the view shows into it, `msg renameview:<name>=<new>` renames
it, `msg deleteview:<name>` deletes it and `msg viewsmenu:<name>` opens its
row menu. In a sketch they do nothing, as the greyed entries. `dump` logs
the views of the document (`debug dump views: owns=true setup=<id>
owner=Some(<document>) last_number=3 views=3 renaming=None`), one line per
view with its stored content (`debug dump view: Iso id=<id>
content={"camera":{...},"lens":0.61086524,"frame":[326.0,140.0,944.0,658.0],"shown":{...}}`)
and what the user sees now in the same terms (`debug dump view user:
camera={...} shown={...}`). An inline part's tab logs `owns=false`.

`msg export` opens the Export dialog and `msg cancel` closes it like its
Cancel, `msg export:<step|stl|3mf|obj|dxf>:<path>`
starts to write that file right away with the open dialog's other choices,
without a dialog the shown parts in one file, and a `wait` after it waits
for the file. Then a notice names it ("Exported Untitled 1.stl"). `dxf`
writes the selected flat face or sketch, with neither the view from the top,
for whose lines it waits up to 5 s. `msg cancel` stops an export in its
first half second. One that takes longer leaves the dialog and goes on in a
notice, on every page, and `msg export:stop` presses its Stop. While it runs
no other export starts, and `msg quit` asks before it closes the window:
`msg closing:keep` presses `Keep open` and `msg closing:close` `Close now`.
In the open dialog `msg exportformat:<step|stl|3mf|obj|dxf>` picks the
format, `msg exportformats` opens or closes its list of formats,
`msg exportcontents:<selection|view>`,
`msg exportview:<top|bottom|front|back|left|right>` and
`msg exporthidden:<on|off>` pick what a DXF file holds (`shot` and `wait`
wait for the lines of the view), `msg exportviews` opens or closes the list
of sides, `msg
exportpart:<n>` adds or removes the n-th part, counted from 0 as the Parts
panel lists them, `msg exportparts:<all|none>` picks every part, hidden
ones too, or none, and `msg exportfiles:<one|each>` picks `One file` or
`One per part`. A click in the view or `msg part:<n>` adds or removes a
part as well. While the dialog is open `dump` logs what the file will lack of a
Part, too (`debug dump export gap: ...`).
With one file per part `msg export:<format>:<path>` takes the folder to
write into. When that has files of these names the dialog asks, and
`msg exportreplace` presses its `Replace`.
They work the same in an Assembly tab, which exports its instances in place.

`msg flatpattern` presses the Flat pattern tool of a Part and `msg accept` and
`msg cancel` its buttons. In the open dialog `msg flatpattern:base` presses
the Base face field, which a face click or `msg part:<n>` then answers,
`msg flatpattern:largest` its `x`, `msg flatpattern:k:<text>` sets the
K factor, which counts at once, `msg flatpattern:bendlines:<on|off>` sets
Bend lines and `msg flatpattern:dxf:<path>` writes the file there without
asking.
`msg flatpattern:hover:<n>` rests on the n-th bend and
`msg flatpattern:hoverline:<n>` on the n-th warning or reason, counted from
0, `msg flatpattern:unhover` on neither, and `msg flatpattern:select:<n>`
presses the row of a bend. `dump` logs the part, the choices, whether the
sheet is `ready` to be saved and exported, its size and bends and the lines
the dialog shows (`debug dump flat pattern: part="Part 1" base=largest
picking=false k="0.44" bendlines=true file="Bracket flat pattern" ready=true
lit=None size="96.52 x 30 mm" thickness=2.000 bends=[90° down radius 2.000]
lines=[]`), with `file` the name the file picker offers. `shot` and `dump`
wait for the sheet to be laid flat, but not for a K factor typed into the
field to count.

`msg print` opens the 3D print dialog and `msg cancel` closes it. In it
`msg printface:<body>:<face>` puts a face down like a click in the picture,
`msg printflat` presses `Lay flat`, `msg printapart:<bodies>` and
`msg printtogether:<bodies>` lay bodies that hold each other side by side or
as one again (`printapart:0,1`), `msg printsize:<width|depth|height>:<text>`
types a size, which shows the fields of `Custom size`, and `msg printtyped`
leaves the field, `msg printsizes` and `msg printslicers` open or close the
lists of printers and slicers, `msg exportpart:<n>`
and `msg exportparts:<all|none>` pick parts, and `msg printopen` presses
`Open in slicer`. `msg printbreak:<body>` has the kernel make no triangles
of a body, like a broken one. `msg printslicer:<path>` chooses a slicer
without the file picker, without a path `System default`. Under the driver the
system's program is never started: there is none until
`msg printsystem:<path>` names a program that stands in for it. `dump` logs the printer, how each body lies
(`debug dump print body: "Part 1" down=Some(4) chosen=false size=60 x 40 x 8
at=72.5, 87.5 ...`, `flat` its flat faces, and `in` the piece of a body that
others hold, whose size and place the line then gives), what holds each other
(`debug dump print held: Kept together: Pin, Leaf bodies=[0, 1]`) and every
warning.

## Comments

These work in a Part and an Assembly (`docs/specs/comments.md`). `msg comment`
presses the tool, which comments on the picked face, edge or placed part or
waits for a face or an edge, and `msg
commentwhole` takes the whole document. `msg commenttext:<text>` pastes into
the field of the open card (`\n` starts a line), `msg commentpost` posts or
saves it. `msg commentopen:<n>` opens thread n by its number, `msg
commentclose` closes the card, and `msg commentresolve`, `commentreopen`,
`commentaccept` (Looks right), `commentrepick` (Pick again),
`commentlook` (Look at) and `commentbranch` (Open branch, whose question
takes `branchaccept` or `branchcancel`) press its buttons. `msg commentmenu:<n>`,
`commentedit:<n>` and `commentdelete:<n>` mean the n-th comment of the open
thread, from 1, and `msg commentdeletenow` confirms the question. `msg
commentpins:<on|off>` ticks `Pins shown`, `msg commentmine:<on|off>` presses
`Mine` or `All`, `msg commentpanel` folds the panel and `msg
commentresolved` its Resolved rows.

`dump` logs the open card, what waits for a pick and the unposted text
(`debug dump comments: threads=3 card=Some("2") waiting=None pins=true
mine=false text=Some("")`), then every thread with what it sits on, the
state of its pin, where the pin shows and whether the model hides it (`debug
dump comment 2: "Edge of Hole 1" state=Unsure { at: [22.5, 12.0, 8.0] }
screen=Some((904.0, 603.0)) behind=false resolved=false comments=1
first="Which screw goes in here?"`).

## History

`msg history` opens History on the tab on screen, like `History` in the
title menu (it shows "Finish the sketch first" while a sketch is open),
and `msg present` leaves it like `Back to present` or `Close History`.
`msg historypoint:<n>` selects change n (1 is the document's creation) and
`msg historypoint:present` goes to `Present`. `msg historyprev` and `msg
historynext` step like the timeline's arrows. `msg historydrag:<n>` passes
change n like a drag along the line, which builds a model not kept only
once it rests there, and `msg historyrest` lets go. `msg historyzoom:<factor>`
zooms the timeline around the selected point, and `msg historytools`
presses `Tools`, which opens the gallery with the tools History allows.
On desktop `msg historyrevert` invokes Revert for the selected assistant
batch. Wait for the background check before inspecting the result.
The keys Left, Right, Home and End step too.

`shot` and `dump` wait until the changes on the timeline are read. `msg
historyhold:on`, before or in History, keeps what is read from landing, so
they show what stands in for it, and `msg historyhold:off` lets it land.

History shows a row for each branch. `msg branchmenu` opens the branch menu
and `msg branchpick:<name>` picks a branch in it. The dump names the branch
under preview, the open branch and the one the arrows follow.
`msg branchfromhere`, `msg branchrename:<name>`, `msg switchproject` (the
previewed branch) and `msg branchdelete:<name>` open their dialogs, `msg
branchname:<name>` types into the open one's name field, `_` for a space,
and `msg branchaccept` and `msg branchcancel` press its buttons.

`msg reviewmerge` opens the review of the merge of the previewed branch into
the open one, like `Review merge…`. `msg reviewstate:<dest|source|result>`
presses one of its three buttons, `msg reviewitem:<n>` presses item n of the
list (1 is the first), and `msg reviewchoose:<n>=<value>` presses an input of
it, by its text with `_` for a space (`msg reviewchoose:1=20_mm`) or by its
number, which takes the choice back when it is the chosen one. `msg
mergeaccept` and `msg mergecancel` press `Merge` and `Cancel`. `shot` and
`dump` wait until the merge is worked out and its models are checked.

`msg reviewleft` presses `Review 1 item`, while the open branch has items left
to review. There `msg reviewitem` and `msg reviewchoose` work the same, a
choice is written at once, and `msg mergecancel` presses `Close`.

`dump` logs the selected point with its description, time, log position
and the view's tag (`debug dump history: selected change 3 of 11 "Sketch
1" 20 Dec, 01:15 position 3 tag "Read only · 20 Dec, 01:15"`), the point
whose model is on screen while another one builds (`debug dump history: on
screen ...`), the log position of `Present` and whether it is a point of
its own, the timeline's zoom and offset, what such a `Present` holds beyond
the newest mark (`debug dump history: present Includes later changes of
other documents`), and each mark with its kind (`Own`, `Used`,
`Merge`, `Fork` or `Present`), log position and description (`debug dump history
mark 2: Own position 2 "Renamed to Bracket"`). With multiple branches a line
names the branch in view, the open branch and the path through forks
(`debug dump history: branch Tall, the project on Main, arrows follow Narrow`).
Another says when the document doesn't exist at the point. One
counts the items the open branch has left (`debug dump history: 1 item left to
review`). The last line counts the models kept for the points visited in all
projects (`debug dump history: keeps 3 models of points visited, about 120
kB`). In the present it logs no History lines. While a review is open its lines take their place: the merge
with the label of `Merge` (`grey` while it takes no press) and the view's
tag (`debug dump review: merge Tall into Main, action "Merge (1 open)",
tag "Result preview"`) or the items left (`debug dump review: items left on
Main, tag "Main"`), what the dialog says below, and each item with its
document, object and text, a field with its label and its inputs, the chosen
one starred (`debug dump review item 1: Leg · Extrude 1 "Both branches
changed this. The result uses 30 mm." selected Depth [*20 mm | 30 mm]`).

## Parameters

`msg addparam:<name>=<expression>` adds a row through the panel's own editing
(`msg addparam:height=base_height + 6 mm`), `msg editparam:<name>` opens a row for editing with its
name selected (a double click on the row), `msg editparamvalue:<name>` with
its value selected (a click on the value),
`msg paramname:<text>`, `msg paramexpr:<text>` and `msg paramcommit` type
into and save it (`key Enter` with the name focused moves on to the value of a
new row), `msg delparam:<name>` deletes (or asks first when steps use
it, `msg confirmdelparam` answers), `msg showuses:<name>` highlights the using
steps and `msg parammenu:<name>` opens the row menu. `msg openparams` opens
the panel like a press on its folded title row, `msg openviews` the Views
panel, and `dump` logs the
selected row (`debug dump parameters: selected=Some("width")`). Number fields take
expressions: `msg value:depth*2`, `msg dimval:width`, then `key Tab` takes
the first completion shown under the field. `msg units:<mm|cm|m|in|deg|rad>`
sets the units of the document, in an inline part those of its Assembly, `msg newdocunits:<mm|cm|m|in>` picks the unit new
documents start in.

The same messages work in an Assembly tab on its own table, `msg showuses`
selecting the rows of the instances and joints that read the parameter and
`msg delparam` naming the steps of inline parts too. There the placement and
joint numbers take expressions: `msg value:x=gap*2` or `msg value:offset=gap`,
and `key Tab` takes the first completion. `dump` logs each parameter, each
instance's and joint's expressions and each number that does not evaluate
(`input error`).

## Materials

`msg material` opens the Material dialog of a Part on the selection
(`docs/specs/materials.md`). While it is open, `msg
part:<n>` and clicks on bodies add and remove bodies, and:

- `msg material:<name>` chooses a listed material and `msg material:none`
  no material, `_` typing a space in every name.
- `msg materialsearch:<text>` types into the search field, `msg
  materialmenu:<name>` opens the menu of a row.
- `msg materialedit` shows or hides the fields of the chosen material. `msg
  materialname:<name>`, `msg materialcolor:<#RRGGBB>`, `msg
  value:density=<number>`, `msg value:metalness=<number>` and `msg
  value:roughness=<number>` type into them, `msg
  densityunit:<g/cm3|kg/m3|lb/in3>` switches the unit and `msg
  materialpicker` shows or hides the color picker.
- `msg materialnew` adds a material, `msg materialduplicate:<name>` copies
  one, `msg materialdelete:<name>` deletes one or asks first, `msg
  confirmdelete` answers.
- `msg materialown` adds a material in the color the bodies show from their
  imported file.
- `msg accept` and `msg cancel` press the footer.

`dump` logs the dialog, the listed materials and the open fields with what
they refuse: `debug dump material dialog: bodies=["Part 1"] chosen="PLA"
changed=true accept=true deleting=false` (`chosen="open"` while the bodies
have different ones), `debug dump listed material: "PLA" 1.24 g/cm³
(project)`, `debug dump material fields: Name="PLA" Density="1.24" ...` and
`debug dump material also used by: ["Part 2", "Lid"]`. While the bodies show
the color of their imported file, `debug dump material color: "From
gearbox.step" #C81E1E` says so, with `several` for bodies of several colors.
With Measure open on one body its `debug dump measure:` line holds the mass
or why it is unknown, `mass=Some(Ok("1.24 g"))`.

These messages act without the dialog, on the library of the project the
tab on screen shows, else the one the Projects page shows. A material is
named by its id, by the name of a project material, or by the name of a
built in one, `_` typing a space.

- `msg material:add:<material>` uses a material: a built in one the
  library lacks is copied in with its built in values, a deleted one comes
  back with the values it holds, one the library lists changes nothing.
  Any other name adds a new material of that name with no density and the
  default look (`msg material:add:Shop_resin`). The first add creates the
  library. An add is its own entry, which no Undo takes back.
- `msg material:edit:<material>:<field>:<value>` sets one field: `name`,
  `density` in kg/m³ or `none`, `color` as `#RRGGBB` in sRGB or `r,g,b`
  linear, `metalness` or `roughness` (`msg material:edit:PLA:density:1250`).
  A built in material the library lacks is copied in first. The edit goes
  in the undo history of the tab on screen, `msg undo` there takes it back.
- `msg material:delete:<material>` deletes it, keeping its values, in the
  undo history of the tab on screen. The same change clears it from every
  body of every Part that holds it, logging `debug material: the delete
  clears <n> parts` when any did.
- `msg material:assign:<n>:<material>` gives body `n` (from 0, in the
  order the Design tree lists the bodies of the model on screen) a
  material, using it first like `add` does, and `none` sets no material,
  also on a body that inherits one (`msg material:assign:0:PLA`). The
  assignment goes in the undo history of the Part tab on screen, under the
  id it is stored under when the body was renamed or assigned before.

Each logs `debug material: <command> done`, or `refused:` with the reason
(`A density is above 0 and at most 50,000 kg/m³.`). `dump` logs the
library, `debug dump materials: none, library <id> not created` before the
first add, else `debug dump materials: <n> in library <id>, <n> listed` and
one line per material in the order added:
`debug dump material: <id> name="PLA" shown="PLA" density=1250
color=(0.791, 0.761, 0.687) srgb=#E6E2D8 metalness=0 roughness=0.45
built_in=true deleted=false`, `shown` being the name the lists show
("PLA (2)", "Steel (deleted)").

On a Part tab `dump` logs one line per body before the library:
`debug dump body material: 1 "Part 2" "PLA" <id> (inherited from Part 1)`,
the material being `no material` or `missing <id>` when the library lacks
it, and the end `own`, `own none` for a body set to no material, `inherited
from <body>` for a split piece or a copy that takes the material of the
body it came from, or `none`. The color an imported file gives the body
follows inside the brackets: `(none, #C81E1E from gearbox.step)`.

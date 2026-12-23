# Projects browser and document tabs

Scope: the Projects tab as a file explorer (home, collections, projects,
folders, search, thumbnails, Learning Center), real document tabs, and the UX
of one document type that holds part features and assembly content.

Visual direction: `docs/mockups/projects.png` (home), `collection.png`,
`project.png`, and the tab strip of `modeling.png`. Builds on work in
progress: autosave with no Save button, and the app opening on the Projects
tab. Stays at the UX level, no data model.

Replaces from the prototype (`a1.png`, `g2.png`): the hard-coded part and
assembly lists, `New part` / `New assembly`, the page-local search that only
filters, documents without thumbnails, a single document slot behind a
decorative tab, and the missing collection and folder UI.

## Navigation model

Hierarchy shown by breadcrumbs: `CADara / Collection / Project / Folder /
Folder`. Home is `CADara`. Collections hold projects. Projects hold folders and
documents, folders nest. Documents open in tabs.

Header on every Projects page (`collection.png`):

```
 ‹  ›   CADara / Personal / 6 cylinder inline engine / Parts     ⟲   [🔍 Search          ]
```

- `‹` `›`: history back and forward within the Projects tab (Alt+Left,
  Alt+Right, mouse buttons 4 and 5). Greyed at the ends.
- Breadcrumb segments are clickable, the last one is the current page and is
  plain text. `CADara` uses the logo wordmark (serif CAD + small ara).
- `⟲` Recent: dropdown of the 10 most recently opened documents across all
  projects, with thumbnail, name and `in Project` secondary text.
- Search: see below.

## Home page

Layout as `projects.png`, sections with serif headings, cards in a
responsive grid (3 columns on Wide, 2 on Medium and Compact, 1 on Phone,
`ux-core.md` section 5.6).

```
 Recent projects                                         
 ┌─────────────────┐ ┌─────────────────┐ ┌─────────────────┐
 │▣ 6 Cylinder ... │ │▣ Smartphone ... │ │▣ Drone Frame .. │   ▣ = thumbnail of the
 │ description     │ │ description     │ │ description     │       last edited doc
 │      in Personal│ │      in Personal│ │   in Experiments│
 └─────────────────┘ └─────────────────┘ └─────────────────┘
 Collections                                   [ + New collection ]
 ┌ Personal  (icon) ┐ ┌ Experiments (icon)┐ ┌ Education (icon) ┐
```

- Recent projects: while there are none, a line says what a project holds
  above a `New project` button, which starts the New project flow below
  for Personal in its place. Up to 6 most recently opened projects. Card: small
  thumbnail (the most recently edited document, 72x48 px, top right), name,
  description (2 lines, ellipsis), `in <Collection>` bottom right. The card
  follows each change of the project at once: a document created, deleted,
  restored by Undo, renamed or moved on the project page changes its count
  and thumbnail on the way back home. Click opens the project page. Right-click: `Open`, `Rename`, `Move to collection ▸`,
  `Remove from recents`, `Delete`. Delete asks first, naming the project
  and how many documents it holds, moves its folder to the Trash (on the
  web it removes it, and the confirm says it can't be undone), closes its
  tabs and drops it from the recents and the page history. A project that
  can't be opened deletes the same way.
- Collections: one card per collection with a line icon, a person on
  Personal and a stack of cards on the others. Click opens the collection page. The last card is a
  `+ New collection` card: click turns its title into a text field, Enter
  creates (see "New names" below). Right-click or long press on a
  collection card: `Open`, `Rename`, `Delete`. Rename turns its title into a
  text field like a project's, a taken name is refused with an error. Delete
  asks first, naming the collection and how many projects it holds, and
  moves its folder with the projects to the Trash (on the web it removes it,
  and the confirm says it can't be undone), closing their tabs and dropping
  them from the recents. Personal is the projects folder itself, so its
  `Rename` and `Delete` are greyed and say so.
- Starter designs: finished designs to copy, resize and print, see
  "Starter designs" below. Always there, after Collections and before the
  Learning Center.
- Learning Center: hidden until it has tutorials to show.
- Below the sections, a caption in `DISABLED_INK` names the build:
  `CADara 0.1.0 (b587a80fc, 2026-12-12)`, the version, then the short
  commit it was built from and that commit's date. `-dirty` follows the
  commit when the sources of the build differed from it, and a build made
  outside a git checkout shows the version alone. The same on desktop and
  on the web.

## Example project

A new user finds a finished design to open, orbit and edit before drawing
their own, like the sample data Fusion 360 ships.

- On the first launch of a fresh library (a projects root holding nothing
  but hidden files, such as `.DS_Store`), the Personal collection gets a
  project `Examples` holding an articulated desk lamp: the Assembly
  document `Desk lamp`, the four Assembly documents it places and 28 Part
  documents. It lists under Recent Projects and on the Personal page like
  any project.
- It ships with the app as a project log modeled and assembled with the
  app's tools, so every step opens and edits normally, Undo can't take it
  back, and it saves in the project's log like any other. Adding it builds
  nothing: its first build runs when it opens or its thumbnails render,
  like any project's. It is written under a new project id, so each
  library's example is a project of its own.
- Its thumbnails render right after the first launch, so the cards show the
  lamp before it was ever opened.
- The parts, in mm, are sketches revolved or extruded, and the flutes of
  `Collar` are a circular pattern: `Axle`, `Balance`, `Boom`, `Bushing`,
  `Collar`, `Elbow`, `Eye`, `Ferrule`, `Fork`, `Globe`, `Grommet`,
  `Kingpin`, `Lampholder`, `Lead`, `Plinth`, `Reflector`, `Rivet`,
  `Saddle`, `Sleeve`, `Spine`, `Spring-pin`, `Stile`, `Strap`, `Stud`,
  `Tension`, `Tie`, `Trunnion` and `Yoke`. Screws, springs and the cable
  are simplified.
- The four subassemblies hold their parts grounded where they sit:
  `Pedestal` (the foot and its collar), `Riser` (the lower arm with its
  springs), `Reach` (the upper arm with its springs) and `Lantern` (the
  shade, bulb and holder).
- `Desk lamp` places one instance of each subassembly, `Pedestal`
  grounded, joined by three revolute joints: `Base swivel` turns `Riser`
  on `Pedestal` about Z, `Elbow lift` turns `Reach` on `Riser`, limited
  to -32 to 35 degrees, and `Shade tilt` turns `Lantern` on `Reach`,
  limited to -60 to 20 degrees and set to -16 degrees.
- Libraries that got the earlier example, the Part `Mounting plate`, keep
  it.
- Only the first launch adds it. Deleting or renaming the project or its
  documents never brings it back, and a projects root holding anything else
  (a folder, its `.library` folder, a file that is not hidden) never gets
  one, nor one that can't be listed. Nothing extra is stored: the
  `.library` folder the first launch writes is what tells later launches
  apart.
- The same on desktop and on the web (its browser storage counts as the
  projects root).

Left out: more examples, a way to add the example again, and marking it
as an example in the UI.

## Starter designs

Someone who wants to print something now picks a design close to it,
changes its sizes in the Parameters panel and exports it.

- The section shows a tile per design: its picture, its name, the sizes it
  has and `Use` at the bottom right. A line under the heading says what
  `Use` does. Four tiles beside each other, two in a window narrower than
  760 px. On Phone the tiles leave out the sizes.
- The whole tile is the button `Use` names, for a click or a tap. A finger
  that scrolls the page from a tile uses nothing.
- `Use` makes a new project in Personal named like the design, `Wall
  bracket (2)` when the name is taken, and opens its one Part in a tab with
  the Parameters panel unfolded, on Phone and Compact in the open drawer.
  From then on it is a project like any other. The designs themselves are
  no projects: they are in no list until used, and nothing about them is
  stored.
- `msg usestarter:<n>` presses the n-th tile (`docs/debug-driver.md`).
- The designs, all sizes in mm, each lying as it prints:

| Design | Parameters and their usual values | Proven from | to |
| --- | --- | --- | --- |
| `Wall bracket` | `arm_out` and `arm_up` 60 | 30 | 200 |
| | `width` 25 | 15 | 60 |
| | `thickness` 5 | 3 | 10 |
| | `screw_hole` 4.5 | 3 | 6 |
| `Knob for a D shaft` | `diameter` 30 | 20 | 60 |
| | `height` 16 | 12 | 30 |
| | `shaft` 6 | 4 | 8 |
| | `shaft_flat` `shaft*3/4` | 3.1 | 5.9 |
| | `play` 0.1 | 0.05 | 0.2 |
| `Print-in-place hinge` | `length` 50 | 30 | 120 |
| | `leaf` 25 | 15 | 50 |
| | `thickness` 4 | 3 | 6 |
| | `pin` 4 | 3 | 6 |
| | `play` 0.3 | 0.2 | 0.5 |
| | `screw_hole` 4 | 3 | 5 |
| `Box with loose lid` | `inside_width` 60, `inside_depth` 40 | 20 | 200 |
| | `inside_height` 30 | 10 | 100 |
| | `wall` 2 | 1.2 | 4 |
| | `lid_play` 0.2 | 0.1 | 0.5 |

- `play` and `lid_play` are the gap on each side, so a shaft of 6 gets a
  bore of 6.2. `shaft_flat` is the shaft measured across its flat side.
  The hinge also has `barrel`, the width of its knuckles, which follows
  from `pin`, `play` and `thickness`.
- The range is what `crates/cadara/tests/starter_designs.rs` builds, each
  size alone and several at their ends together: no error, no warning, the
  volume the sizes give and the gap between the two bodies. It is no
  limit. A size past it builds as far as it goes, and one no design can
  have fails its step with what is wrong, like in any Part.
- A design ships as the log of a project modeled with the app's tools by
  the debug driver lines in `crates/cadara/tests/data/starters/`, with
  named steps and parts and no imported shape. A copy gets a project id of
  its own. Saved projects keep building, so a shipped log is a baseline of
  `saved-format.md` section 11.
- The pictures ship with the app, drawn like thumbnails, so the page shows
  them at once and builds nothing. The same test fails when one no longer
  shows its design.
- The same on desktop and on the web.

Left out: a design with a part from the shop such as a board case, a snap
fit lid, designs of the user's own in the section, and a preview of the
sizes before `Use`.

## Collection page

Layout as `collection.png`: left column of panels, right content area.

- Left `Collection` panel: collection card (name, description, icon) and
  `✎ Edit description` (inline multi-line edit, Enter or click away saves,
  Esc reverts). `Collection Members` is hidden for local collections in
  phase 1 (no accounts yet), not shown greyed.
- Left `Filter` panel: tag pills of all tags used in this collection. Click
  toggles a tag filter (active pill uses `ACTIVE_FILL`). Multiple tags are
  AND. Hidden when no project has tags.
- Right: `Personal · 2 Projects` serif heading (a click on the name renames
  the collection, a right-click or long press on it or on its breadcrumb
  segment opens its menu, as on its card), `Filter projects` field right
  aligned (filters cards in place as you type), project card grid, a trailing
  `+ New project` card.

New project flow:
1. Click `+ New project`. The card shows a focused name field with "New
   project" selected.
2. Enter creates the project and opens its project page (empty state below).
   See "New names" below for Esc and a press outside.

## Project page (the file explorer)

Layout as `project.png`: left `Project` panel (name, description, tags,
`✎ Edit description`, add tag `+`), right the document explorer.

```
 6 cylinder inline engine                 [+ New document] [+ New folder]  🔍 Filter documents
 ─────────────────────────────────────────────────────────────────────────
 ⌄ 📁 Parts                                            3 items
     ▣  Crankshaft                          edited 2 h ago
     ▣  Engine block                        edited yesterday
   ▸ 📁 Fasteners                                      12 items
   ▣  Engine assembly                       edited 5 min ago
```

- A tree list (Finder list view, VS Code explorer): folders first, then
  documents, each group sorted by name. Row 44 px for documents (thumbnail
  64x40 px, `project.png`), 36 px for folders. Hairline separators, no boxes.
- Folder row: disclosure chevron, folder glyph, name, item count. Click the
  chevron or double-click the row toggles it inline. Expanded state is
  remembered per user.
- Document row: thumbnail, name, `edited <relative time>` right aligned.
  Double-click or Enter opens it in a tab (focuses the tab if already open).
  Single click selects.
- A name too long for its row ends in an ellipsis, so the item count or
  edited time stays in view.
- Multi-select: Ctrl/Cmd+click, Shift+click.
- Dragging a document or folder row (more than 4 px) shows it faded beside
  the cursor and outlines the folder it drops into: the folder row under
  the cursor, or the folder holding the row under it, open or collapsed, or
  the whole listing for the page's own folder. The folder it is already in
  never lights up. A thin line marks where a dragged document lands among
  that folder's documents, which stay sorted by name ignoring case, like
  every listing of documents and folders. Hovering a collapsed folder for
  0.5 s opens it, Esc cancels the drag. A document or folder dropped
  where its name is taken stays where it was, and the page says "Moving
  failed. A document or folder with this name already exists here."
  Moving is undoable with Ctrl/Cmd+Z
  while on the page (phase 2, see decision 3).
- Each tree level draws a faint guide line under its parent's chevron,
  inline parts included.
- A finger drag on a row or card scrolls the page, a long press opens its
  menu and moving on from there drags it.
- Project cards drag onto the collection cards of the home page, and the
  project menu's `Move to collection` does the same. A taken name gets a
  numeric suffix, and a free one drops it.
- A click or tap on the project page's title renames the project, and a
  right press on it or on the project's breadcrumb segment (a long press on
  the title) opens the project's menu, as on its card.
- Context menu on documents: `Open`, `Rename` (F2), `Duplicate`
  (`duplicate.md`), `Move to ▸`, `Delete`. On folders: `New document
  here`, `New folder here`, `Rename`, `Delete`. On empty space: `New
  document`, `New folder`.
- Rename: inline, same rules as the design tree (Enter commits, Esc reverts).
- Delete: confirm dialog "Delete Crankshaft? Engine assembly uses it." (the
  second sentence only if referenced, `ProjectView::users`), `Cancel` /
  `Delete`. Deleting a folder lists how many documents it contains and
  names the documents that use them.
- A document whose primary data is gone shows greyed and its menu offers
  only Delete.
- `+ New document`: opens a menu of the document kinds, Part first and
  picked by Enter (`document-kinds.md` section 5), creates `Untitled N` in
  the selected folder (or root) and opens it in a new tab immediately
  without focusing the title.
- `+ New folder`: inserts a folder row with an inline name field. Enter
  creates it. A new folder's name gets a numeric suffix when taken.
- Empty project: centered empty state "This project has no documents yet.
  Start with a part." with `New part` and `New assembly` pills.

New names: the name of a new collection, project or folder is kept by
Enter or a press or tap outside its field, Esc drops it, and so does a
press outside while the name can't name it.

## Thumbnails

- Rendered from the document's viewport: isometric standard view, fit to all
  visible parts, transparent background, no grid, triad or panels.
- Refreshed when a document tab is closed, when switching away from its tab,
  and at most once every 60 s after an autosave while it stays open.
- Documents with no geometry show an outline cube placeholder in
  `DISABLED_OUTLINE`. A document that fails to build shows its last good
  thumbnail.

## Search

Two search surfaces, as the mockups draw both:

- `Filter ...` field on a page: narrows the visible list or cards in place,
  case-insensitive substring on name, description and tags. Esc clears.
- Header `Search`: finds projects, folders, documents and starter designs
  across everything, scoped. When on a collection or project page, the field shows a scope chip
  (`in 6 cylinder inline engine ✕`, macOS Finder convention). Removing the chip
  searches all collections. On Home there is no chip.
- Typing shows a results dropdown under the field, grouped `Projects`,
  `Folders`, `Documents`, `Starter designs`, max 5 per group, each with
  thumbnail and its breadcrumb path in `DISABLED_INK`, a design with its
  sizes instead. A design is also found by other words for it, such as
  `case`, `angle` or `dial`, and only without a scope chip, since it is in
  no collection. Up/Down move, Enter opens the highlighted
  result (documents open in a tab, a design is used, others navigate), Esc clears the text and
  closes the dropdown, leaving the page clears it too. Ctrl/Cmd+F focuses the
  field when the Projects tab is active.

## Document tabs

```
 ┌ Projects ┐┌ ▣ Engine block   ✕ ┐┌ ▣ Crankshaft  ✕ ┐┌ ▣ Engine assembly ✕ ┐  ⌄
```

- `Projects` is always the first tab, not closable, not movable.
- Each document gets one tab: small thumbnail or document glyph, name
  truncated in the middle ("6 cylinder inline...grabcad", as in the mockup),
  close `✕` always visible (mockup), tooltip with full name and
  `Collection / Project / Folder` path.
- Click: switch to that document. Its camera, selection, open draft and
  cursor position are kept per tab.
- Close: `✕`, middle-click, or Ctrl/Cmd+W. Autosave means no save prompt,
  and closing never asks: an open draft stays open, and its dialog shows
  again when the document opens, also after a restart (`saved-format.md`
  section 7). After closing, the tab to the right becomes active (the left
  one if it was last, `Projects` if none).
- Ctrl/Cmd+Shift+T reopens the last closed document.
- Ctrl/Cmd+Tab and Ctrl/Cmd+Shift+Tab cycle tabs, Ctrl/Cmd+1..9 jump.
- Drag a document tab horizontally to reorder (4 px threshold, insertion gap
  animates). Esc cancels.
- Overflow: tabs shrink from 240 px to a minimum of 120 px (Chrome). Beyond
  that the strip scrolls horizontally with the wheel, and a `⌄` button at the
  right end lists all open tabs with thumbnails (VS Code "open editors"
  menu).
- Documents from different projects may be open at once.
- A renamed document updates its tab label live.

## Unified documents

Replaced by `document-kinds.md` sections 1 and 5: a document has a kind,
Part or Assembly, set by the module of its primary data.

## icara mapping

Existing: `card`, `card_row`, `display_heading` (page headings),
`panel` (Collection, Project panels), `tab`, `tab_strip`,
`pill_button` (tag pills, New buttons), `icon_button` (back, forward, recent,
chevrons), `panel` and `dialog_footer` (confirm dialogs), theme colors.

NEW:
- `breadcrumb`: clickable path segments with `/` separators and a logo first
  segment.
- `search_field`: outlined field with a magnifier, optional removable scope
  chip, and a results dropdown slot.
- `results_dropdown`: grouped list of results with thumbnails and paths,
  keyboard navigation.
- `file_row`: explorer row (chevron, glyph or thumbnail, name, trailing meta),
  selection and drop-target states.
- `thumbnail`: image widget with placeholder cube and fixed aspect ratio.
- `document_tab`: close button, middle-click, drag reorder, min and max width,
  middle ellipsis. Plus a `tab_overflow_menu` (not built yet).
- `tag_pill`: toggleable pill for tag filters (not built yet).
- `empty_state`: centered message over a row of pill actions.
- Reuse `inline_text`, `context_menu`, `tooltip` from design-panel.md.

## Phasing

Phase 1: breadcrumbs and history, Home with recents, collections and greyed
Learning Center, collection page with project grid and New project,
project page tree with folders, thumbnails, open, rename, new document, new
folder, delete with confirm, header search with scope chip, real multi-tab
documents with close, reorder, overflow shrink, unified `New document`, Parts
panel link badges.

Phase 2: drag to move in the explorer, tags and tag filter, descriptions
editing everywhere, `Move to collection`, reopen closed tab, overflow menu,
per-user expanded folder state, recent dropdown `⟲`.

Out of scope: collection members and roles (needs accounts), sharing, trash
and restore, custom window chrome. A document's version history is in
`history.md`.

## Acceptance criteria

New debug messages needed: `msg newdoc`, `msg newfolder:<name>`, `msg closetab:<n>`, `msg tab:<n>`,
`msg nav:<breadcrumb index>`.

1. App start, `shot`: the Projects tab is active and shows Recent projects
   and Collections, without a Learning Center.
2. Open a project page, `shot`: a breadcrumb `CADara / <collection> /
   <project>` is visible, and no `New part` or `New assembly` button exists.
3. `msg newfolder:Parts`, then move or create a document inside it: the tree
   shows `Parts` with a chevron and the document indented under it.
4. After editing a document and switching to the Projects tab, `shot`: its row
   shows a thumbnail of the model (non-placeholder pixels in the thumbnail
   rect).
5. Open two documents: the tab strip shows three tabs. `msg tab:1` and
   `msg tab:2` switch the viewport content. `msg closetab:2` leaves two tabs
   and the remaining document tab is active.
6. With a draft open, `msg closetab:1` closes the tab without a dialog, and
   opening the document again shows the draft's dialog.
7. Open 12 documents in a 1280 px window: no tab is narrower than 120 px and
   the strip does not overflow the window (scrolls).
8. Type a document name into the header search on Home: the dropdown lists
   it under `Documents` with its path, Enter opens it in a tab.
9. `msg newdoc`: the new document opens as a Part, without the Assemble
    group.

## Decisions

Every recommendation below was accepted.

1. Keep both the page filter and the header search? Recommendation: yes for
   now, as drawn, since they answer different needs (narrow this list vs find
   anything). Revisit after users try it.
2. Folders expand inline (tree, as `project.png` indents) or navigate into
   (breadcrumb grows)? Recommendation: inline tree, plus `Open folder` in the
   context menu that navigates into it for deep projects.
3. Should explorer operations (move, rename, delete) be undoable? They live
   outside a document's history. Recommendation: rename and move undoable
   within the Projects tab session, delete confirmed instead of undoable until
   a trash exists.
4. Should the tab or explorer row mark documents that contain inserted parts
   (a small assembly badge), even though there is one type? Recommendation:
   no badge in phase 1, the thumbnail already shows it. Add a filter
   "Contains inserts" to `Filter documents` later if users ask. Replaced
   by the kind glyph of `document-kinds.md` section 5.

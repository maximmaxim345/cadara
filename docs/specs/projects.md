# Projects browser, document tabs, unified documents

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

Layout as `projects.png`, three sections with serif headings, cards in a
responsive grid (3 columns at 1200 px and above, 2 below, 1 under 700 px).

```
 Recent Projects                                         
 ┌─────────────────┐ ┌─────────────────┐ ┌─────────────────┐
 │▣ 6 Cylinder ... │ │▣ Smartphone ... │ │▣ Drone Frame .. │   ▣ = thumbnail of the
 │ description     │ │ description     │ │ description     │       last edited doc
 │      in Personal│ │      in Personal│ │   in Experiments│
 └─────────────────┘ └─────────────────┘ └─────────────────┘
 Collections                                   [ + New collection ]
 ┌ Personal  (icon) ┐ ┌ Experiments (icon)┐ ┌ Education (icon) ┐
 Learning Center
 ┌ Getting Started ┐ ┌ Assembly Design  ┐ ┌ Sketch Like a Pro┐
 │ (greyed)        │ │ (greyed)         │ │ (greyed)         │
 │ Under construction                    ...                  │
 └─────────────────┘ └──────────────────┘ └──────────────────┘
```

- Recent Projects: up to 6 most recently opened projects. Card: small
  thumbnail (the most recently edited document, 72x48 px, top right), name,
  description (2 lines, ellipsis), `in <Collection>` bottom right. Click opens
  the project page. Right-click: `Open`, `Rename`, `Move to collection ▸`,
  `Remove from recents`, `Delete`. Delete asks first, naming the project
  and how many documents it holds, moves its folder to the Trash (on the
  web it removes it, and the confirm says it can't be undone) and closes
  its tabs. A project that can't be opened deletes the same way.
- Collections: one card per collection with its line icon (`projects.png`
  person, bulb, graduate). Click opens the collection page. The last card is a
  `+ New collection` card: click turns its title into a text field, Enter
  creates, Esc or a click elsewhere cancels.
- Learning Center: the three mockup cards, whole card `DISABLED_INK` text and
  `DISABLED_OUTLINE`, a small `Under construction` pill at the bottom right,
  not clickable, tooltip "Tutorials are coming in a later version". Wording
  follows the owner ("under construction", not "coming soon").

## Collection page

Layout as `collection.png`: left column of panels, right content area.

- Left `Collection` panel: collection card (name, description, icon) and
  `✎ Edit description` (inline multi-line edit, Enter or click away saves,
  Esc reverts). `Collection Members` is hidden for local collections in
  phase 1 (no accounts yet), not shown greyed.
- Left `Filter` panel: tag pills of all tags used in this collection. Click
  toggles a tag filter (active pill uses `ACTIVE_FILL`). Multiple tags are
  AND. Hidden when no project has tags.
- Right: `Personal · 2 Projects` serif heading, `Filter projects` field right
  aligned (filters cards in place as you type), project card grid, a trailing
  `+ New project` card.

New project flow:
1. Click `+ New project`. The card shows a focused name field with "New
   project" selected.
2. Enter creates the project and opens its project page (empty state below).
   Esc or a click elsewhere cancels, nothing is created.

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
- Multi-select: Ctrl/Cmd+click, Shift+click.
- Drag documents or folders onto a folder row to move them (row highlights in
  `HOVER_FILL`, 500 ms hover over a collapsed folder expands it). Drop on the
  project root area moves to top level. Esc cancels the drag. Moving is
  undoable with Ctrl/Cmd+Z while on the page (phase 2, see decision 3).
- Context menu on documents: `Open`, `Rename` (F2), `Duplicate`, `Move to ▸`,
  `Delete`. On folders: `New document here`, `New folder here`, `Rename`,
  `Delete`. On empty space: `New document`, `New folder`.
- Rename: inline, same rules as the design tree (Enter commits, Esc reverts).
- Delete: confirm dialog "Delete Crankshaft? Engine assembly uses it." (the
  second sentence only if referenced), `Cancel` / `Delete`. Deleting a folder
  lists how many documents it contains.
- `+ New document`: creates `Untitled N` in the selected folder (or root),
  opens it in a new tab immediately without focusing the title. There is no
  document type choice.
- `+ New folder`: inserts a folder row with an inline name field. Enter
  creates it, Esc or a click elsewhere cancels.
- Empty project: centered empty state "This project has no documents yet"
  with a primary `+ New document` pill.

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
- Header `Search`: finds projects, folders and documents across everything,
  scoped. When on a collection or project page, the field shows a scope chip
  (`in 6 cylinder inline engine ✕`, macOS Finder convention). Removing the chip
  searches all collections. On Home there is no chip.
- Typing shows a results dropdown under the field, grouped `Projects`,
  `Folders`, `Documents`, max 5 per group, each with thumbnail and its
  breadcrumb path in `DISABLED_INK`. Up/Down move, Enter opens the highlighted
  result (documents open in a tab, others navigate), Esc clears the text and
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
  `Project / Folder` path.
- Click: switch to that document. Its camera, selection, open draft and
  cursor position are kept per tab.
- Close: `✕`, middle-click, or Ctrl/Cmd+W. Autosave means no save prompt. If
  the document has an open draft, a dialog asks "Discard the open Extrude 4?"
  with `Cancel` and `Discard and close`. After closing, the tab to the right
  becomes active (the left one if it was last, `Projects` if none).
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

Owner direction: one document type that can be whatever the user needs (Fusion
360), not separate part and assembly types (CATIA, SolidWorks).

What the user sees:
- The project explorer and `New document` never ask for a type. Rows show a
  thumbnail, never a part or assembly badge.
- Every document opens in the same view: title, Design timeline, Parts panel,
  header with Document, Create and Assemble groups.
- Create group: part features (Sketch, Extrude, Fillet, ...). Assemble group:
  `Insert`, `Joint`, `Ground` (see assembly.md). Both are always available.
- The Design timeline is one chronological list mixing feature rows and
  assembly rows (`Insert Bracket`, `Revolute 1`), all with the same rail,
  cursor, rollback and draft rules. Fusion 360 does the same in one timeline.
- The Parts panel lists everything solid in the document at the cursor:
  - own parts (bodies made in this document): cube glyph, as in the mockup
  - inserted parts: cube glyph with a small link badge, secondary text with
    the source document name ("from Crankshaft")
  - an inserted document with several parts shows as one expandable row
    (chevron), its parts indented below it
  - grounded rows show a pin glyph before the eye
- Double-click an inserted row opens the source document in its own tab
  (Fusion "Open", Onshape "Switch to").
- A document with only insert and joint rows is what users call an assembly.
  A document with only features is a part. Mixed is allowed and normal (a
  frame modeled in place plus bought parts inserted).
- Existing assembly documents open as unified documents whose timeline holds
  their inserts and mates (mates shown per assembly.md mapping).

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
- `under_construction_card` (in `cadara`): disabled card with a pill badge.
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

Out of scope: collection members and roles (needs accounts), sharing, version
history UI, trash and restore, import and export flows, custom window chrome.

## Acceptance criteria

New debug messages needed: `msg newdoc` (replaces `newpart` and
`newassembly`), `msg newfolder:<name>`, `msg closetab:<n>`, `msg tab:<n>`,
`msg nav:<breadcrumb index>`.

1. App start, `shot`: the Projects tab is active and shows Recent Projects,
   Collections and Learning Center, and the Learning Center cards are grey with
   "Under construction" visible.
2. `uipress` on a Learning Center card: nothing changes (same screenshot).
3. Open a project page, `shot`: a breadcrumb `CADara / <collection> /
   <project>` is visible, and no `New part` or `New assembly` button exists.
4. `msg newfolder:Parts`, then move or create a document inside it: the tree
   shows `Parts` with a chevron and the document indented under it.
5. After editing a document and switching to the Projects tab, `shot`: its row
   shows a thumbnail of the model (non-placeholder pixels in the thumbnail
   rect).
6. Open two documents: the tab strip shows three tabs. `msg tab:1` and
   `msg tab:2` switch the viewport content. `msg closetab:2` leaves two tabs
   and the remaining document tab is active.
7. With a draft open, `msg closetab:1` shows the discard dialog, and the tab
   stays open until `Discard and close`.
8. Open 12 documents in a 1280 px window: no tab is narrower than 120 px and
   the strip does not overflow the window (scrolls).
9. Type a document name into the header search on Home: the dropdown lists
   it under `Documents` with its path, Enter opens it in a tab.
10. `msg newdoc`: the new document opens with the Create and Assemble groups
    both visible in the header.

## Decisions

The owner accepted every recommendation below on 2026-09-28.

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
   "Contains inserts" to `Filter documents` later if users ask.

# Projects browser and document tabs

Scope: the Projects tab as a file explorer (home, collections, projects,
folders, search, thumbnails, Learning Center) and the document tabs. The
kinds of documents are in `document-kinds.md`.

Visual direction: `docs/mockups/projects.png` (home), `collection.png`,
`project.png`, and the tab strip of `modeling.png`. Builds on work in
progress: autosave with no Save button, and the app opening on the Projects
tab. Stays at the UX level, no data model.

Replaces from the prototype (`a1.png`, `g2.png`): the hard-coded part and
assembly lists, `New part` / `New assembly`, the page-local search that only
filters, documents without thumbnails, a single document slot behind a
decorative tab, and the missing collection and folder UI.

## Navigation model

Hierarchy shown by breadcrumbs: `Hinagata / Collection / Project / Folder /
Folder`. Home is `Hinagata`. Collections hold projects. Projects hold folders and
documents, folders nest. Documents open in tabs.

Header on every Projects page (`collection.png`):

```
 ‹  ›   Hinagata / Personal / 6 cylinder inline engine / Parts    [Join with a code] [Import]  ⟲   [🔍 Search          ]
```

- `Join with a code` opens the Join box (`sessions.md` section 2) and
  `Import` picks a file to bring in (`attachments-and-step-import.md`). On
  Phone, which has no header, both sit under the heading of the home page.

- Names too long for the header, for the heading of a page or for the scope
  chip of the search end in an ellipsis and show whole in their tip, the
  longest names of the breadcrumb first and the last one no shorter than
  about 12 letters while the others have room to give. The buttons and
  fields beside them keep their place and size. On Phone the heading wraps
  instead.
- The search field is 340 px wide. Where the window has no room for about 12
  letters of each name beside it, as on a tablet held upright, it narrows
  down to 200 px first, then `Join with a code` and after it `Import` leave
  the header. The first page shows what left it under Recent projects. The
  width depends on the window and how deep the page is, not on the names
  (`App::search_width`).
- `‹` `›`: history back and forward within the Projects tab (Alt+Left,
  Alt+Right, mouse buttons 4 and 5). Greyed at the ends. Both wait while
  the page asks a question. Leaving the page, also for a document
  tab, cancels a pending deletion.
- Breadcrumb segments are clickable, the last one is the current page and is
  plain text. `Hinagata` is the wordmark: the mark in its own colors,
  then the name in serif. The name goes and the mark alone stays where the
  names of the path need its room even beside the 200 px search field, as
  on the page of a project on an upright tablet (`App::header_names_app`).
  On Phone, which has no header, the wordmark heads the home page.
- `⟲` Recent: dropdown of the 10 most recently opened documents across all
  projects, with thumbnail, name and `in Project` secondary text. A deleted
  document leaves it, and is back in its place when Undo brings it back.
- `Import` and `Settings`, the settings of the app (`settings.md`). On Phone,
  which has no header, they sit under Recent projects.
- Search: see below.

## Home page

Layout as `projects.png`, three sections with serif headings, cards in a
responsive grid (3 columns on Wide, 2 on Medium and Compact, 1 on Phone,
`ux-core.md` section 5.6).

```
 Recent projects                                         
 ┌─────────────────┐ ┌─────────────────┐ ┌─────────────────┐
 │▣ 6 Cylinder ... │ │▣ Smartphone ... │ │▣ Drone Frame .. │   ▣ = thumbnail of the
 │ description     │ │ description     │ │ description     │       main document
 │      in Personal│ │      in Personal│ │   in Experiments│
 └─────────────────┘ └─────────────────┘ └─────────────────┘
 Collections                                   [ + New collection ]
 ┌ Personal  (icon) ┐ ┌ Experiments (icon)┐ ┌ Education (icon) ┐
```

- In a browser that may delete the projects a note above them says so, with
  `Export all projects` (`web.md`, "Storage the browser may delete").
- Recent projects: up to 5 most recently opened projects and, always last, a
  `+ New project` card with the line "Holds parts, assemblies and drawings.", which
  starts the New project flow below for Personal. While there are no projects
  that card stands alone. Card: small
  thumbnail (that of the main document, see "The main document", 72x48 px, top
  right), name,
  description (2 lines, ellipsis, no line without one), how many documents
  it holds, its tags bottom left (three, then how many more, such as `+2`, those
  the page is filtered by first),
  `in <Collection>` bottom right, and above these where its changes stand
  while it is in a session (`sessions.md` section 5). The card
  follows each change of the project at once: a document created, deleted,
  restored by Undo, renamed or moved on the project page changes its count
  and thumbnail on the way back home, a description or tag written there its
  text. So does closing its last tab: a document whose dialog was open then
  has its pencil at once. Click opens the project page. Right-click: `Open`, `Rename`, `Move to collection ▸`,
  `Invite…` (`Session…` while a session runs, `sessions.md`), `Export project…`, `Save a copy`, `Remove from recents`, `Delete`. `Save a
  copy`, also on the project page under `Export project…`, makes an
  independent project `<name> (<YYYY-MM-DD HH-MM>)` beside it with the whole
  history and opens it. It also works for a project that takes no more
  changes (`saved-format.md` section 14.11), and leaves open drafts behind. Delete asks first, naming the project
  and how many documents it holds, moves its folder to the Trash (on the
  web it removes it, and the confirm says it can't be undone), closes its
  tabs and drops it from the recents and the page history. A project that
  can't be opened deletes the same way. If another window put another
  project at its place or changed how many documents it holds while the
  question was open, Delete stops and asks to check the list again.
- Collections: one card per collection with a line icon, a person on
  Personal and a stack of cards on the others. Click opens the collection page. The last card is a
  `+ New collection` card: click turns its title into a text field, Enter
  creates (see "New names" below). Right-click or long press on a
  collection card: `Open`, `Rename`, `Delete`. Rename turns its title into a
  text field like a project's, a taken name is refused with an error. Delete
  asks first, naming the collection and how many projects it holds, and
  moves its folder with the projects to the Trash (on the web it removes it,
  and the confirm says it can't be undone), closing their tabs and dropping
  them from the recents. It stops the same way if the collection or a
  project in it is another one since. Personal is the projects folder itself, so its
  `Rename` and `Delete` are greyed and say so.
- Learning Center: one card per guided lesson (`lessons.md` section 5), the
  last section, and the first one while a new user is offered a lesson.
- Below the sections, a caption in `DIMMED_INK` names the build:
  `Hinagata 0.2.0 (b587a80fc, 2026-12-12)`, the version, then the short
  commit it was built from and that commit's date. `-dirty` follows the
  commit when the sources of the build differed from it, and a build made
  outside a git checkout shows the version alone. Only a release has a
  version (`docs/release-workflow.md`), any other build shows `Hinagata
  development build (b587a80fc, 2026-12-12)`. The same on desktop and on
  the web.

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
- Only the first launch adds it on its own. Deleting or renaming the project or its
  documents never brings it back, and a projects root holding anything else
  (a folder, its `.library` folder, a file that is not hidden) never gets
  one, nor one that can't be listed. Nothing extra is stored: the
  `.library` folder the first launch writes is what tells later launches
  apart.
- The same on desktop and on the web (its browser storage counts as the
  projects root).

- In the browser the address `?open=lamp`, which the website links to, opens
  the Assembly `Desk lamp` in a tab. It opens the one the library has, also
  in a renamed project and with the user's changes, else it adds the example
  project first, as `Examples (2)` when the name is taken. The query leaves
  the address right away, so reloading the page doesn't bring back an
  example deleted since.

Left out: more examples, a way to add the example again from inside the app,
and marking it as an example in the UI.

## The main document

What a project is about, shown on its card and listed first on its page.

- The main document is the assembly no other document of the project places,
  on the branch that is open. A drawing of it does not count as placing it.
- Of several it is the one that holds the most parts and assemblies, directly
  or through others, each counted once however often it is placed. Then the
  first by name, so an edit never picks another one.
- Without such an assembly it is the part edited last, and a drawing only in
  a project that holds nothing else.
- Its thumbnail renders first of its project, after the rows and cards on
  screen. The card shows it and no other: until it is ready the card keeps
  its last thumbnail, or the outline when it had none. After a restart it
  keeps that of the document edited last that has one.
- Once a main document is known to have no thumbnail, because it can't be
  built or is empty, the card shows the document edited last that has one.
  It waits for a newer one in the same way.

## Collection page

Layout as `collection.png`: left column of panels, right content area.

- Left `Collection` panel: collection card (name, description, icon) and
  `✎ Edit description` ("Descriptions" below). `Collection Members` is
  hidden for local collections in phase 1 (no accounts yet), not shown
  greyed.
- Left `Filter` panel, "Filter projects by tags": tag pills of all tags used
  in this collection, sorted by name. Click toggles a tag filter (active
  pill uses `ACTIVE_FILL`). Multiple tags are AND, and also with the text of
  `Filter projects`. Esc and leaving the page clear them, and a pressed tag
  goes with the last project that has it, so nothing is filtered by a tag
  the panel does not show. Hidden when no project has tags.
- Right: `Personal · 2 Projects` serif heading (a click on the name renames
  the collection, a right-click or long press on it or on its breadcrumb
  segment opens its menu, as on its card), `Filter projects` field right
  aligned (filters cards in place as you type), project card grid, a trailing
  `+ New project` card.

New project flow:
1. Click `+ New project`. The card shows a focused name field with "New
   project" selected.
2. Enter creates the project and opens its project page (empty state below).
   See "New names" below for Esc and a press outside. A taken name gets the
   next free number, `New project (2)`.

Two windows or browser tabs can use one name at the same moment, and
nothing of either is lost. On the desktop the second project created,
imported or moved there, and the second collection, gets the next number
at once, and a second rename is refused like any taken name. A browser tab
learns of the other tab's project or collection a moment later, so its own
gets the next number then, also after a rename, and the tab says so
(`saved-format.md` section 12).

## Project page (the file explorer)

Layout as `project.png`: left `Project` panel (name, description,
`✎ Edit description`, tags, `+ Add tag`, how many documents it holds,
`Export project…`, `Save a copy` and `Import STEP or STL…`), right the
document explorer.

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
  documents. Folders sort by name. The documents of a folder sort into
  the main one when it is an assembly, the others no other document places,
  other assemblies, parts, then drawings, each by name. Only a change of what
  is placed where, a new name or a move moves a row, never an edit or a
  finished thumbnail. Row 44 px for documents (thumbnail 64x40 px,
  `project.png`), 36 px for folders. Hairline separators, no boxes.
- Folder row: disclosure chevron, folder glyph, name, item count. Click the
  chevron or double-click the row toggles it inline. A collapsed folder
  shows the pencil mark of a kept draft (`saved-format.md` section 7) when
  a document inside it or in a folder below holds one, and so does an
  assembly whose inline parts are hidden for a draft of one of them.
  Expanded state is remembered per user (not built yet): every folder
  starts collapsed when the app starts.
- Document row: thumbnail, name, the count of its open comments
  (`comments.md` section 5.7), `edited <relative time>` right aligned.
  Double-click or Enter opens it in a tab (focuses the tab if already open).
  Single click selects.
- A name too long for its row ends in an ellipsis, so the item count or
  edited time stays in view. A page narrower than 360 px leaves out the word
  `edited` for the sake of the name.
- Multi-select: Ctrl/Cmd+click, Shift+click.
- Dragging a document or folder row (more than 4 px) shows it faded beside
  the cursor and outlines the folder it drops into: the folder row under
  the cursor, or the folder holding the row under it, open or collapsed, or
  the whole listing for the page's own folder. The folder it is already in
  never lights up. A thin line marks where a dragged document lands among
  that folder's documents, which keep their order. Names sort ignoring case,
  like in every listing of documents and folders. Hovering a collapsed folder for
  0.5 s opens it, Esc cancels the drag. A document or folder dropped
  where its name is taken stays where it was, and the page says "Moving
  failed. A document or folder with this name already exists here."
  Moving is undoable, see "Undo on the page" below.
- Each tree level draws a faint guide line under its parent's chevron,
  inline parts included.
- A finger drag on a row or card scrolls the page, a long press opens its
  menu and moving on from there drags it. Menus and submenus stay inside
  the window and scroll when their rows do not fit.
- Project cards drag onto the collection cards of the home page, and the
  project menu's `Move to collection` does the same. A taken name gets a
  numeric suffix, and a free one drops it. If the destination is gone
  or another window put something else in place of the project, Move stops and
  refreshes the list. So do Move and New project where the destination is a
  project now.
- A click or tap on the project page's title renames the project, and a
  right press on it or on the project's breadcrumb segment (a long press on
  the title) opens the project's menu, as on its card.
- Context menu on documents: `Open`, `Rename` (F2), `Duplicate`
  (`duplicate.md`), `Copy to project…` (`copy-to-project.md`), `Move to ▸`, `Delete`. On an inline part: `Open`,
  `Rename`, `Move to own document`, `Delete`. On folders: `New part here`,
  `New assembly here`, `New drawing here`, `New folder here`, `Import STEP or
  STL here…`, `Open folder`, `Rename`, `Delete`. On empty space the same up
  to the import and, last after a line, `Undo <what>` and `Redo <what>`, by
  a right click or a long press anywhere on the page that no row, button or
  field takes, down to its edges.
- Rename: inline, same rules as the design tree (Enter commits, Esc reverts).
- Delete: confirm dialog "Delete Crankshaft? Engine assembly uses it." (the
  second sentence only if referenced, `ProjectView::users`), `Cancel` /
  `Delete`. Deleting a folder lists how many documents it contains and
  names the documents that use them. A long warning scrolls above the
  two buttons, which stay in view.
- Every delete confirm of the Projects tab (a document, folder, inline
  part, project or collection) answers Enter with Delete and Esc with
  Cancel, like the Design tree's, and while it shows no key reaches the row
  behind it.
- A document whose primary data is gone shows greyed and its menu offers
  only Delete.
- `+ New document`: opens a menu of the document kinds, Part first and
  picked by Enter (`document-kinds.md` section 5), creates `Untitled N` in
  the selected folder (or root) and opens it in a new tab immediately
  without focusing the title.
- The first Part of a project gets the project's name in place of `Untitled
  1`, since a project named `Hook` most often starts with the hook. A project
  that still has the name it started with, `New project` or one with a
  number, gives its first Part `Untitled 1`, and so does a Part made after
  another document.
- `+ New folder`: inserts a folder row with an inline name field. Enter
  creates it. A new folder's name gets a numeric suffix when a document or
  folder beside it has it, as in `Parts (2)`.
- An empty project shows "Create your first document." above `New part`,
  `New assembly` and `New drawing`. This stays in place while editing the
  project title or panel. A new folder row takes its place.
- While the project has no Part and no Assembly, `New drawing` there, in the
  `+ New document` menu and in the context menus is greyed with "Make a part
  or an assembly first", as a tip on the button and under the entry.

### Undo on the page

What was done on the page in this session is undone there, step by step:
creating, renaming, moving and deleting documents and folders,
duplicating documents (`duplicate.md` section 6.1), copies from another
project (`copy-to-project.md` section 3), and renaming,
deleting and moving out inline parts. So is a merge of a branch into the
open one (`branches.md` section 8), which reads `Undo merge of Tall`.
Changes inside a document belong to that document's own Undo.
It reaches back to when Hinagata was started and only takes back what this
person did, the newest step first. Leaving for Home and returning keeps
Undo and Redo even without a document tab. If another window changed the
saved project while it was closed, it opens with fresh history for Undo.
What another person deleted, or what
was deleted before a restart, comes back with `Create branch from here` in
History (`branches.md` section 4). With view only access it does nothing.

- Undo takes back a new, imported or copied document only while nobody
  worked in it, this person included. Otherwise the document stays and the
  page says "Bracket was changed since it was made, so Undo can't take it
  back. Delete it instead.". What counts as work is in `duplicate.md`
  section 6.1: a change by anyone that is still in effect and an open draft.
  An empty document goes. For a part moved to its own document only what
  Undo would lose counts, such as a comment on the new document, since the
  part goes back into its assembly with all that was done in it. If that
  assembly is gone, the work in the part counts too. Renaming or moving the
  document, or placing it in an assembly, does not count.
- Redo of a delete, of a document, a folder or an inline part, deletes
  nothing once somebody worked in what it would delete after the delete was
  made, this person included. What came back stays, and the page says
  "Bracket was changed since it came back, so Redo can't delete it again.
  Use Delete instead.". A draft that was open before the delete and did not
  change since does not count.
- Ctrl/Cmd+Z undoes, Ctrl/Cmd+Shift+Z and Ctrl/Cmd+Y redo. They do nothing
  while a delete confirm, the import dialog or `Copy to project` is open.
- A tap of two fingers anywhere on the page undoes, as on the view of a
  document (`ux-core.md` section 1.4), and presses nothing under the
  fingers. It does nothing while a menu, a question, a name field, a
  dropdown or the drawer is open. With nothing left the notice reads
  "Nothing to undo".
- The menu of empty space ends with `Undo <what>`, such as `Undo deleting
  Block (2)`, `Undo moving Block`, `Undo renaming to Bracket` or `Undo
  creating Parts`. With nothing left it is a greyed `Undo`. While
  something can be brought back, `Redo <what>` follows it, so a finger gets
  back what an Undo took also once the notice is gone.
- What takes something away or moves it says so at the bottom of the page,
  with an `Undo` button: "Deleted Block (2).", "Moved Block to Parts.",
  "Moved Block to the top level.", "Moved Leg to its own document.".
- Every undo and redo on the page names itself the same way, "Undid
  deleting Block (2)" or "Redid deleting Block (2)", with a button for the
  way back, `Redo` or `Undo`.
- A notice with a button shows for 5 s, longer while the pointer or the ring is
  on it (`ux-core.md` 6.8), and goes at once when anything
  else changes in the project. Its button never takes back a later change.
  It shows on every page of its project, above the floating buttons on
  Compact and Phone, and under an open menu or question.
- An undone or redone move or rename of the folder on screen keeps showing
  that folder. When the folder on screen is gone, the page above it shows.
- The first page and the collection pages have no Undo: a deleted project
  or collection lies in the Trash, and on the web its question says that it
  can't be undone.

New names: the name of a new collection, project or folder is kept by
Enter or a press or tap outside its field, Esc drops it, and so does a
press outside while the name can't name it. A finger counts only when it
lifts in a tap. Scrolling keeps the name being typed. A tap outside a
usable new project or collection name creates and opens the one being
named, even on another card, the parent link or a heading. Holding a
card to open a menu keeps the name being typed. Dismissing the menu
keeps it too. Tapping a command counts as a tap outside the name.
An unusable name closes and the tapped control acts. A tap that finishes
a project or collection rename does so before opening another field or
project. A menu command, including Save a copy, follows the new name.
Choosing Rename on a folder while naming a new one creates the new
folder first and then edits the folder the user held. Move follows a
renamed destination too, including a folder inside it. Enter closes
a menu opened while renaming. A right press that finishes the rename
opens its menu at the new name. If the rename fails, the pending menu
command stops and the menu closes. The Project panel acts on the
project under its new name after a tap finishes renaming its heading.
Tapping the button that opens the drawer also finishes the name first.
The drawer then shows the renamed project or collection. Creating a
project opens its page instead of the drawer.
The hint below the field says "Enter to create. Esc to cancel." After a
touch it says "Tap outside the field to create it."

## Listing without opening projects

- A card shows what the project's folder keeps in `card.cache`
  (`saved-format.md` section 1), read from the stored log, so the Projects
  page lists 100 projects without replaying any of them. Autosave keeps it
  after each write, and a listing keeps it for every project it had to read.
  It names the user whose open branch it shows (`branches.md` section 2).
- A project whose log changed since, by another window, another build or
  an outside tool, is read again on the next listing, which writes the
  file anew. A user sees that only as a slower listing.
- As the app starts, after an update or when every `card.cache` is
  deleted, the page shows at once and each project has to be read. A card
  shows its name and what the file of the older build says, else
  "Reading…" in place of the number of documents, and opens like any
  other. The cards of the page on screen are read first and show together
  once all of them are read, so they keep their order and the page moves
  at most once. The browser reads one project per frame. A lesson is
  offered only once all are read.
- What is decided by a project is decided by its log: Delete reads it
  before it asks, so the question always counts the documents, `Continue`
  of a lesson reads the project of the lesson, and adding a tag reads all
  that still wait, for their spelling.
- Two windows on one projects root each keep the
  cards of the logs they write, and a card one kept for a log the other
  replaced since is read again.
- A card that can't be written, on a full disk or a browser storage that
  refuses it, shows no error: listings read that project's log each time.
- A project this build can't open, such as one saved by a newer Hinagata,
  keeps its card saying so: the file names the versions of the build that
  read it, and none is written for a project that can't be opened.
- A `card.cache` that came with a folder copied in from elsewhere, was
  made by hand or is damaged is read again from the log, since it names
  the log hashed with a key only this projects root keeps. Someone who
  edits the files of the root can still write a card the log does not
  match (`saved-format.md` section 1), and opening the project shows the
  log.

## Descriptions

A project and a collection each have a description: a few words on what it
is for, written on its page and shown on its card.

- The side panel of the page shows all of it under the name, and below it
  `✎ Edit description`, or `✎ Add description` while there is none. A click
  or tap on the button or on a project's description turns the text into a
  field over several lines, the cursor at its end, with "Enter to save.
  Esc to cancel." under it.
- Enter or a press or tap outside the field saves, Esc keeps the text from
  before. On a window narrow enough for the drawer, Esc leaves the field
  first and closes the drawer next. After a touch `Cancel` stands beside
  "Tap Done to save." Done is a key on the on-screen keyboard.
- A press outside saves on its release, so what it hit, such as `Export
  project…`, keeps its place under the pointer and acts too, with the text
  saved before.
- What is typed is also saved when the window closes, when Ctrl/Cmd+F moves
  to the header search, when the page changes without a press and when the
  keyboard opens another field, such as `+ Add tag`. A name
  being typed for an item that does not exist yet is dropped then. In the
  browser a page that hides saves the text and leaves the field open, and
  Esc then goes back to the text saved last.
- A field left with the text it opened with saves nothing, so a description
  another window or user wrote meanwhile stays.
- A description is one paragraph, so Enter can save it: line breaks, control
  characters and runs of spaces in a pasted text become one space, and
  spaces around it go. Saving an empty field removes the description.
- On a touch screen in the browser the field opens the system keyboard,
  whose Enter saves too.
- A project's description belongs to the project (`saved-format.md` section
  17): it goes along when the project moves to another collection, is
  exported or opened on another device, and every branch shows the same one.
  Writing it is undone and redone with Ctrl/Cmd+Z on the project page. While
  a description is being written, Undo leaves the project alone.
- A `.hinagata` export holds the whole history, so a description that was
  changed or removed leaves with it too. Exporting from the card includes
  the edits recovered from a closed tab even before the project is opened.
- A collection is a folder on this device, so its description stays on
  this device (`saved-format.md` section 9) and has no Undo. It goes along
  when the collection is renamed. Personal starts with "Your private
  project space." and shows it again once its own is removed.
- A project that can't be opened has no description to show or edit.
- Members wait for accounts.

## Tags

A project has tags, words it is found by across collections, such as
`3D printing`. Collections have none.

- The `Project` panel shows all of them under the description, each with a
  cross that takes it off, and below them `+ Add tag`. It opens a field.
  Enter adds the tag and leaves the field open for the next one, Enter or a
  press outside while it is empty closes it, and so does Esc, dropping what
  is typed ("Enter to add. Esc to close."). After a touch `Cancel`
  stands beside "Tap Done to add the tag." A press outside adds
  what is typed on its release, so a
  press on the cross of a tag takes off that tag. Closing the window,
  Ctrl/Cmd+F and a page that hides keep what is typed as they do for a
  description. After a page that hid, the tag is added and the field is
  open and empty for the next one.
- A comma separates several tags typed or pasted at once. A `#` before a
  tag is dropped, and control characters and runs of spaces become one
  space.
- Case makes no other tag: a tag the project has already is not added again,
  and one another project has is spelled like there, so a filter lists it
  once.
- Tags show sorted by name, not in the order they were added.
- Like the description they belong to the project and go along with every
  copy and export, a removed one as part of the history. Adding and removing
  is undone with Ctrl/Cmd+Z on the project page. While a tag is being typed,
  Undo leaves the project alone.
- Left out: tags suggested while typing, renaming a tag in every project at
  once, tags on collections and documents, colors.

## Keyboard

What the ring is and how menus work is in `steps.md`, Keyboard and Menus, how
Tab and F6 go from part to part in `ux-core.md` 6.5.

- The parts of a page are its header, the `Collection` or `Project` panel, the
  heading with its buttons and filter, the cards or rows (recent projects,
  collections and lessons apart on the home page), on Compact and Phone the floating
  buttons, and the document tabs. Each is one stop of Tab, and the arrow keys
  move inside.
- Cards: all four arrows move through the grid. Enter opens the card, Space,
  Shift+F10 or the Menu key opens its menu, F2 renames it and Delete asks as
  its menu does. `+ New project` and `+ New collection` start on Enter or Space.
  Personal can't be renamed or deleted. Enter or Space on the card of a lesson
  starts it or goes on with it.
- Rows of a project: Up and Down move and select, Right opens a folder or the
  parts of an assembly, Left closes it. Enter opens the document or folder,
  Space its menu, F2 and Delete work on the selected row, also after a click.
- On the name of a collection or project in the heading Enter or F2 renames it
  and Space opens its menu.
- In the `Project` panel the arrows reach the cross of each tag, and Space or
  Enter takes the tag off.
- Tab leaves the filter and search fields. Out of the header's `Search` it, or
  F6, also clears the text, which closes the results. It closes the recent
  documents like a menu. A name being typed keeps the caret until Enter or Esc.
- `+ New document` opens its menu under the button with the ring in it.
- While the panel is open as a drawer (`ux-core.md` 5.6), Tab and F6 stay in it
  and its floating buttons, and Enter, F2 and Delete leave the row selected
  under it alone.
- Esc takes the ring first, and only the next one closes, clears or drops
  something. A menu or dialog closes at once and gives the ring back.

## Thumbnails

- Rendered from the document's viewport: isometric standard view, fit to all
  visible parts, transparent background, no grid, triad or panels. That of a
  Drawing is its first sheet (`drawings.md`).
- Refreshed when a document tab is closed, when switching away from its tab,
  and at most once every 60 s after an autosave while it stays open. A
  change of a material's color also refreshes every other document showing
  it, open or not (`materials.md`).
- Deleting a document, a folder or an inline part on the project page, and
  Undo and Redo there, refresh every document whose model changes with it:
  the assemblies that placed what went or came back, directly or through
  another assembly, also when their tab is open behind the page. So do the
  changes another window saved, once they are joined.
- Documents with no geometry show an outline cube placeholder in
  `DISABLED_OUTLINE`. A document that fails to build shows its last good
  thumbnail.
- Each project has its own, also next to a copy or an import of it. They move
  along when the project is renamed or moved and go when it is deleted.
- After the app closed while it built a step, that document and those placing
  it keep their last thumbnail or the outline until Build again, or until a
  tab showing one of them is closed after a change that builds
  (`pending-nodes.md`, After the app closed during a build). A model without
  one of its steps never makes a thumbnail.
- Quitting renders none, so it stays instant. A thumbnail that quitting, a
  crash or closing the browser page left older than its document renders again
  while the Projects page shows, from the next start on: one after the other,
  first those on screen (an open dropdown, then the cards from top to bottom),
  then those of the other cards. The old one shows until the new one is there.
  The page of a project renders the missing and outdated ones of all its
  documents: first the rows in view from top to bottom, after scrolling those
  that came into view, then the other documents of the open folder, then those
  of the rest of the project, its main document first.
- What the user waits for goes first: no thumbnail starts while the document on
  screen builds or has a draft open. In the browser, where one runs at a time,
  the parts of an assembly are built one by one before its thumbnail, so
  opening a document waits for one part at most.
- Outdated means that the thumbnail shows something else than the document
  holds now, not that it is older: undoing back to what it shows renders
  nothing, and neither does moving the camera or renaming. The color of a
  material its bodies have counts, its name and density don't.
- A model that fails to build is not tried again until it changes or the app
  is updated. A render that three starts in a row did not finish, as one that
  never ends or takes the app down, waits until the page of its project opens.
- After an update from a version that did not note what a thumbnail shows,
  every card renders once.

## Search

Two search surfaces, as the mockups draw both:

- `Filter ...` field on a page: narrows the visible list or cards in place,
  case-insensitive substring on name, description and tags. Esc clears.
- Header `Search`: finds projects, folders, documents and inline parts (`Leg in
  Table`, under `Documents`) across everything, scoped. A project is found by its description and tags too, listed after those
  found by name. When on a collection or project page, the field shows a scope chip
  (`in 6 cylinder inline engine ✕`, macOS Finder convention). Removing the chip
  searches all collections and leaves the cursor in the field, so typing goes
  on. On Home there is no chip.
- Typing shows a results dropdown under the field, grouped `Projects`,
  `Folders`, `Documents`, max 5 per group, each with thumbnail and its
  breadcrumb path in `DIMMED_INK`. A document whose whole name was typed comes
  first, the others in the order of the project page. Up/Down move, Enter opens the highlighted
  result (documents open in a tab, others navigate), Esc clears the text and
  closes the dropdown, leaving the page clears it too. Ctrl/Cmd+F focuses the
  field when the Projects tab is active.

## Document tabs

```
 ┌ Projects ┐┌ ▣ Engine block   ✕ ┐┌ ▣ Crankshaft  ✕ ┐┌ ▣ Engine assembly ✕ ┐
```

- `Projects` is always the first tab, not closable, not movable.
- Each document gets one tab: small thumbnail or document glyph, name
  truncated in the middle ("6 cylinder inline...grabcad", as in the mockup),
  close `✕` always visible (mockup), tooltip with full name,
  `Collection / Project / Folder` path and, once the project has two
  branches, the open one ("Branch Tall", `branches.md` section 1). The name
  is cut only where it doesn't
  fit the room before the close button, and tabs narrower than 150 px leave
  out the thumbnail or glyph, so "Untitled 12" reads whole on the narrowest
  tab.
- Click: switch to that document. Its camera, selection, open draft and
  cursor position are kept per tab.
- Close: `✕`, middle-click, or Ctrl/Cmd+W. Autosave means no save prompt,
  and closing never asks: an open draft stays open, and its dialog shows
  again when the document opens, also after a restart (`saved-format.md`
  section 7). After closing, the tab to the right becomes active (the left
  one if it was last, `Projects` if none).
- Ctrl/Cmd+Shift+T opens the document closed last again, at its old place in
  the tab bar, and shows it. Each further press goes one back through those
  closed since the app started. Its project opens first when it was closed
  too, and a project this app renamed or moved is followed. A document
  deleted since is passed over, and one opened again some other way is no
  longer a closed one. An Assembly closed while it edited a part in place
  comes back as the Assembly, and a document in History in the present.
- A right click or a long press on a document tab opens its menu with
  `Close` and `Reopen closed document`, which does the same as the key. On
  the Projects tab and the empty part of the bar the menu holds only
  `Reopen closed document`. With nothing to reopen the entry is greyed and
  says "No closed document to reopen". Esc closes the menu. On Compact and
  Phone the entry ends the document switcher's list (`ux-core.md` 5.4).
- Ctrl+Tab and Ctrl+Shift+Tab cycle tabs, also on a Mac, Ctrl/Cmd+1..9 jump
  to the first nine documents.
- Drag a document tab horizontally to reorder (4 px threshold, insertion gap
  animates). Esc cancels.
- Overflow: tabs shrink from 240 px to a minimum of 124 px (about Chrome's). Beyond
  that the strip scrolls horizontally with the wheel. A `⌄` button at the
  right end that lists all open tabs with thumbnails (VS Code "open editors"
  menu) is not built yet. Compact and Phone have the document switcher
  (`ux-core.md` 5.4).
- Documents from different projects may be open at once. Even when two
  imports of the same document are open, Esc keeps the dragged tab selected
  and Close acts on the tab whose menu was opened.
- A renamed document updates its tab label live.

## Unified documents

Replaced by `document-kinds.md` sections 1 and 5: a document has a kind,
Part, Assembly or Drawing, set by the module of its primary data.

## icara mapping

Existing: `card`, `card_row`, `display_heading` (page headings),
`panel` (Collection, Project panels), `tab`, `tab_strip`,
`pill_button` (tag pills, New buttons), `icon_button` (back, forward, recent,
chevrons), `panel` and `dialog_footer` (confirm dialogs), theme colors.

NEW:
- `breadcrumb`: clickable path segments with `/` separators and a logo first
  segment, the longest names cut where the path doesn't fit.
- `search_field`: outlined field with a magnifier, optional removable scope
  chip, and a results dropdown slot.
- `results_dropdown`: grouped list of results with thumbnails and paths,
  keyboard navigation.
- `file_row`: explorer row (chevron, glyph or thumbnail, name, trailing meta),
  selection and drop-target states.
- `thumbnail`: image widget with placeholder cube and fixed aspect ratio.
- `document_tab`: close button, middle-click, drag reorder, min and max width,
  middle ellipsis. Plus a `tab_overflow_menu` (not built yet).
- `tag_pill`: toggleable pill for tag filters. `removable_tag` is one with a
  cross, `tag_labels` the small ones of a card and `tag_row` wraps them.
- `empty_state`: centered message over a row of pill actions.
- `paragraph_field`: a field of several lines for one paragraph, Enter
  submits.
- `ellipsized_lines`: text over a few lines, the last one ending in an
  ellipsis.
- Reuse `inline_text`, `context_menu`, `tooltip` from design-panel.md.

## Phasing

Phase 1: breadcrumbs and history, Home with recents, collections and the
Learning Center, collection page with project grid and New project,
project page tree with folders, thumbnails, open, rename, new document, new
folder, delete with confirm, header search with scope chip, real multi-tab
documents with close, reorder, overflow shrink, unified `New document`, Parts
panel link badges.

Phase 2: drag to move in the explorer, tags and tag filter, descriptions, `Move to collection`, overflow menu,
per-user expanded folder state, recent dropdown `⟲`.

Out of scope: collection members and roles (needs accounts), restoring from
the Trash, custom window chrome. A document's version history is in
`history.md`, working on a project together in `sessions.md`.

## Acceptance criteria

New debug messages needed: `msg newdoc`, `msg newfolder:<name>`, `msg closetab:<n>`, `msg tab:<n>`,
`msg nav:<breadcrumb index>`.

1. App start, `shot`: the Projects tab is active and shows Recent projects,
   Collections and the Learning Center.
2. Open a project page, `shot`: a breadcrumb `Hinagata / <collection> /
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
7. Open 12 documents in a 1280 px window: no tab is narrower than 124 px and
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
   a trash exists. Built further since: a delete on the project page is
   confirmed and undoable, see "Undo on the page".
4. Should the tab or explorer row mark documents that contain inserted parts
   (a small assembly badge), even though there is one type? Recommendation:
   no badge in phase 1, the thumbnail already shows it. Add a filter
   "Contains inserts" to `Filter documents` later if users ask. Replaced
   by the kind glyph of `document-kinds.md` section 5.

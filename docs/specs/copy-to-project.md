# Copying a document into another project

Scope: `Copy to project…` on a document of any kind, from the project page
and from the title menu of an open document: what comes along, what stays,
what the copy is called and what Undo does with it. A copy in the same
project is `Duplicate` (`duplicate.md`).

The copy stays fully editable, with its steps, sketches and parameters. From
then on the two have nothing to do with each other: a change of one never
reaches the other.

## 1. Where it is

- `Copy to project…` follows `Duplicate` in the row menu of a document and
  in its title menu, and is missing where Duplicate is missing.
- It is offered with view only access too, since it only reads the project.
  With an earlier state from History on screen it is greyed, "Read only in
  History", since it copies the document as it is now.
- The dialog lists the user's other projects under their collections, by
  name. On Phone it is a sheet at the bottom edge. From 8 projects on, a
  field filters them by name and has the caret. A project that is the only one
  left is chosen, so Enter copies there, and one the filter hides is not chosen
  any more, nor is a new project. Above the keyboard the sheet keeps room
  for a row. Its explanation and filter scroll with the rows when needed.
- It says what comes along: "This copies Lamp and the 3 documents it uses."
  or "This copies Lamp.", then "A STEP file of 3 MB comes along with all its
  parts." when a STEP file of any size does, "An imported file of 98 MB comes
  along." when another file of 10 MB or more does, and "Comments stay here."
  when one of the documents has any. For several files in either group,
  it gives the count and total size of that group.
- Tab reaches the list and the arrow keys move between rows. A click
  chooses a project, a double click or Enter on its row copies.
  Enter presses `Copy`, Esc presses `Cancel`. The only other project is
  chosen from the start. If another window put another project in place of
  the chosen one, the dialog shows the whole list again and asks for a new
  choice.
- `New project…` is the first row, also over a filtered list. A click on it
  chooses it and makes the row a field for the name, all of it selected. The
  name offered is that of the document, cut where it is too long for a folder,
  with the next free number when a project there has it, as in `Lamp (2)`. The
  new project goes into the collection of the document's own, which the row
  names. A long collection name ends in an ellipsis to leave room for
  typing. Its tip shows the whole name. A name no project can have says
  why above the buttons and `Copy` stays grey. With no other project this
  row is chosen from the start.
- A project that can't be read, or that takes no change from this user, has
  a grey name. Choosing it says why above the buttons and `Copy` stays grey.

Then the page of the other project shows with the copy selected and scrolled
into view, and a notice with `Undo`: "Copied Lamp and 3 more documents." The
tab the document was copied from stays open.

## 2. What comes along

| | |
| --- | --- |
| Documents | The chosen one and every document it uses, directly or through others: the parts and assemblies an Assembly places, the models a Drawing shows. For a part modeled inside an Assembly that is the whole Assembly. Each once |
| In each | Everything saved in it: steps, sketches, parameters, folders, inline parts, joints, motion links, exploded views, sheets, named views |
| This user's view | The camera, what is hidden and the sections, as `Duplicate` copies them |
| Files | The STEP files, images and fonts the documents use, and no others |
| Materials | The ones the documents use, see below |

A part from an imported STEP file reads that file, so it brings the whole file
with every other part in it and their names, also when it is the only part
copied. Everybody who gets the other project gets that file.

A file the project only shows, because somebody named it whose bytes never
came from them (`docs/specs/saved-format.md` section 14.16), is only shown by
the copy too: it stays on this device.

What stays behind:

- The history. The copy starts with one change, as with `Duplicate`.
- An open draft. The notice then adds "Only accepted changes were copied."
- Comments. They were written for the people of the first project.
- What other people see (their cameras and hidden parts).
- Named views that were deleted, and files whose parts were all deleted.

A material of the other project with the same name, density and look is used
in place of the copied one. Any other is added to its library, under its name
or, when that is taken, the next free one, as in `Steel (2)`.

Documents keep the folder they are in, which is made when it is missing. A
document whose name is taken there gets the next free number, `Arm (2)`, as
with `Duplicate`.

Copying the same document twice makes two copies, each with parts of its own.

## 3. Undo

The copy is one change of the other project. Undo on its page takes all of it
back, and Redo brings it again. A project made for the copy stays, empty. Once
one of the copied documents was changed or has a draft open, Undo leaves the
copy and says so, as with `Duplicate`. Added materials stay, as after any use
of a material. When only a merge brought the other project a material the copy
uses, it is added there again with the values it has, so the copy keeps it when
that merge is undone (`history-semantics.md` section 14).

The project copied from is never written.

## 4. When it can't be copied

Either everything is copied or nothing is written, and the page says "Copying
failed." with one of these reasons:

- "The document no longer exists."
- "Hinagata couldn't copy all the data in Lamp. The original project hasn't changed."
- "A file Lamp uses is missing or still loading. Try again in a moment."
- "Sketch 2 in Lamp holds changes that contradict each other. Fix the sketch
  first." This happens to a sketch two people changed at the same time.
- "The document and what it uses are too large to copy at once." The limit is
  what a live session can send in one piece: 16 MB without the files, 4096
  files and 1 GB in them.
- "Lamp can't be copied without changing it.", "The project holds a value that
  can't be copied." or "The name of a material is too long." for a damaged
  project.

A new project is made only with `Copy`, and removed again when the copy fails.
It is saved with the copy right away.
A copy that fails again says so again, also after its message was closed.

A project that isn't open is opened as usual, so one that is damaged or was
saved by a newer Hinagata says so as it does when it is opened, and its files
stay as they are. On a full disk the copy is there and Autosave says that it
fails and tries again, as after every change.

In a session with edit access the copy reaches the others like any change.

## 5. How it is stored

The saved format knows nothing of it. `DuplicateDocument` names a history of
its own project, so it can't name one of another. The other project gets one
entry of ordinary changes instead: each document with its data, and the
transactions that write each state from nothing.

- Every document and data gets a new random id, and a render setup the id
  fixed for its owner ([History semantics, section 14](history-semantics.md#14-data-created-on-first-use-and-the-branch-list)). References among
  the copied documents point at the copies. A reference to something that was
  deleted gets a new id too, so it stays missing. An inline part an Assembly
  lists without its document holding it is left out.
- Ids inside a data, such as those of steps, stay, since they count only
  there.
- Which transactions write a state is up to its module (`WritesState`).
  Before anything is written they run on empty data and have to give exactly
  the state taken, and the entry has to pass the bounds a peer checks. No id
  of a document or data of either project may be anywhere in the entry, or the
  copy is refused, whichever module holds it. Both projects are treated as data
  from a stranger.
- Data of a module without `WritesState` stays behind. A test lists the
  modules for which that is meant.

## 6. Tests

- `crates/modules/tests/copy_to_project.rs` copies every document of every
  baseline project and compares what is saved, and three Assemblies also by
  the triangles they build. It covers edits on both sides, copying twice and
  back, a Drawing with its models, files, materials, also one only a
  merge brought the other project, and the refusals.
- `crates/project/tests/copying.rs` covers the ids and the number of files for
  a module that says nothing of them.
- `crates/cadara/tests/copy_to_project.rs` drives the menus, the dialog, Undo
  and a live session.

`msg copyto:<n>` opens the dialog for the n-th document of the shown project,
`msg copyto` for the document of the tab on screen (`debug-driver.md`).

## Left out

Copying a folder or several documents at once, copying an inline part on its
own (`Move to own document` first), choosing the folder, and using parts again
that were copied before.

# Comments

Status: built in a Part and in an Assembly (`crates/annotations`,
`crates/workspace-kit/src/comments.rs`, `comments.rs` in
`crates/part-workspace/src` and `crates/assembly-workspace/src`), also on a
part edited in place.

Scope: comments people write on a document, pinned to a face, an edge, a
placed part or the whole document, with answers and a mark that they are
settled.

Builds on: names of faces and edges (`naming.md`), data with a fixed id
(`saved-format.md` section 14.6), copies of a document (`duplicate.md`) and
merged histories (`history-semantics.md`).

## 1. What a comment is

- A comment starts a thread: one pin, the first comment and the answers
  below it, in the order of the project's log.
- Every thread has a number, its place among all threads the document ever
  had. Deleting a thread renumbers none. Two people who both write a
  comment offline can see their numbers change once when their copies meet.
- Everyone who opens the project sees the same threads. Who wrote a comment
  and when is saved with it. The time is the clock of the writer's device.
- A person's name is the one they last opened the project with, from the
  sessions of the log (`Project::user_names`). One no session would take
  (`sessions.md` section 2), as a file from elsewhere may hold, shows as
  nobody's name.

## 2. What is saved

Each document has at most one more data, of the module Annotations, at the
id fixed by the purpose `annotations` and the document. It is created with
the first comment, so two people who both write the first one offline end
up in one list. A project without comments saves exactly what it saved
before.

- A thread holds its id, its pin, its comments and the comments a Resolve
  settled.
- A comment holds its id, its writer, its time, its text, and whether it was
  edited or deleted.
- A pin holds the data it is about (the Part, the Assembly or an inline part)
  and where on it: the whole document, a placed part, or a face or edge with
  its name, its measurements and the clicked point in the frame of its part,
  laid onto the exact face or edge, since the triangles a click hits stray from
  a very large round one. On a placed part it also names the placement, so
  moving the part cannot hurt the pin.

The changes:

| Change | What it does |
| --- | --- |
| Comment | Starts a thread. |
| Answer | Adds a comment to a thread. A resolved thread is open again. |
| Edit | Replaces a comment's text and marks it as edited. |
| Delete | Takes a comment's text away. Its place stays while other comments of the thread are left, a thread with none left no longer shows. An answer somebody else was typing to it stays in a notice (`sessions.md` section 4). |
| Pin again | Pins the thread to something else. |
| Resolve | Settles the comments its writer saw. |
| Reopen | Opens a resolved thread. |

- A thread is resolved while every comment that is not deleted is settled.
  When Ben resolves offline while Ana answers offline, the thread is open
  after the two copies meet, in either order, so nobody misses her answer.
  Two people who both resolve settle what either of them saw.
- Two edits of one comment, or two new pins of one thread: the later one in
  the log wins. A deleted comment stays deleted whatever is edited after.
  None of it shows in the merge review, since no geometry depends on it.
- A blank text and a pin with a number that is not finite are refused.
- A deleted text stays in the project's history.

Writing a comment never builds or meshes a model. The change lies in an
undo history of its own that no button shows: Undo in a tab never takes a
comment back, and writing one clears no Redo. It makes no mark on the
History timeline.

## 3. When something else changes

| Change | The comment |
| --- | --- |
| The document is renamed or moved | Nothing. |
| The document is duplicated | The copy has the threads too, pinned to the copy's own part and its inline parts. From then on the two lists are separate. Comments about a part that moved to its own document stay with the original, and the others keep their numbers. |
| The document is copied into another project | The comments stay behind (`copy-to-project.md`). |
| The document is deleted | Goes with it and comes back with Undo. Comments it holds on a part that moved to its own document go too, and the question before says how many (`Also deletes 2 comments on Leg.`). The part's own comments, which counted on from those, then count from 1 again. The question says that too (`Later ones get new numbers.`). |
| An inline part moves to its own document | Its comments stay where they are saved, and its tab goes on showing them with their numbers. New ones are saved in its own document and count on from there. An answer goes to the document of its thread. |
| Undo takes that move back | The comments written since stay with the part, after those of its Assembly, and can still be answered. No document owns them until Redo. A later comment in the Assembly can raise their numbers, and so can one on the part after it moved out again. |
| A branch is merged | The comments written on it come along. |
| STEP, STL and 3MF export | Never holds comments. The `.hinagata` file does. |
| An older version opens the project | It refuses a project with a comment, as for every module it does not know (`saved-format.md` section 14.18). |

## 4. How a pin follows its face

Where a pin sits is worked out from the finished model each time and never
saved, so a face that comes back brings its comment back
(`crates/annotations/src/look_up.rs`). The model with every step built
counts, not what a rolled back or half edited tab shows.

| The look-up says | When |
| --- | --- |
| Found | The model has the face or edge under its name, and no edit gave its name to another one. |
| Unsure | Its name is gone and its neighbors or its position point at another one, it was cut in pieces and it is not clear which piece was meant, or the numbers in its name were given anew and it no longer is where it was. |
| Gone | The step that made it is deleted or suppressed, or nothing in the model fits. |
| Not shown | Its part is hidden, or its step lies after the rollback bar or an open draft. |
| Not built | It is not in the model while a step fails, which can be why. |

- A pin never moves onto the face of another step because its own step is
  gone. A piece of a cut face whose cut is gone is the whole face again.
- A face cut in pieces: the pin takes the piece touching the most of the
  faces it touched before, the nearest to the clicked point among equals.
  That is sure when the clicked point lies nearest to this piece, or when
  it alone touches all of them and no other piece holds the clicked point,
  else Unsure. When the pieces join again the pin is on the whole face.
- Some names differ only in a number: the holes of one Hole step count its
  centers, the bodies a cut leaves count from the first, the edges between
  two faces count in an order. An edit can give such a number to another
  one, so a pin also stores the middles of all that shared its name but for
  the number, and those of the holes its name counts (`saved-format.md`
  section 14.18).
  - While there are as many as before and they moved about no farther than
    to the closest ones, only a number of the design changed: the pin
    follows its number and is sure. When some of them stand exactly where
    another one stood it is Unsure.
  - Else the numbers were given anew. The pin is sure on the one that lies
    exactly where it was or still holds the clicked point, never on one
    that was another one before, and Unsure on what is left. It is gone
    when only the others are left.
  - A direction in which all of them share one place doesn't count, so a
    thicker plate moves no pin of a hole's rim.
  - Of more than 300 only their number is stored. Once it changed the pin
    is Unsure, unless its face lies exactly where it was.
- The copies of a pattern count the same way, and a pin stores how many
  there were. With as many as before it follows its copy, whatever the
  spacing or the angle. When their number changed it is sure on the copy
  that stands where its own stood, in a circle of 4 made one of 8 the one
  still at 180 degrees, and Unsure when none does. For a pattern of a
  pattern either number counts.
- Known limits, where a pin can be sure on another one:
  - The last or only hole of a Hole step deleted and another one drawn,
    however far away, saves the same as the hole moved there, so the pin
    goes to the new hole. In a Hole step from before drills with a
    counterbore any hole drawn again nearby reads like that.
  - The seam line of a sweep along a round profile lies elsewhere on the
    same surface once the profile is cut.
  - Of two pieces of a cut face, one keeps the name. Another cut can hand
    that name to the other piece.
  - Two edges on either side of a bore join when the bore goes. While another
    edge takes the free number, the pin of the second can follow it there.
  - Where two holes or threads grow into each other, edges join and vanish,
    and a pin on one can end on its neighbor.
- Two faces merged into one keep the pins of both.
- The point: on a face that kept its size it moves as far as the middle of
  the face. On a resized face it stays where it is while the face still
  covers it, else it moves as far as the middle and to the nearest point of
  the face.
- Accepting an unsure pin stores the name, the measurements and the point
  of what it sits on now.

Tried on 20 designs built with the driver, also with two more slots cut
through them: every face and edge pinned, every number changed, and hole
centers, sketch curves, pattern copies and slots removed, added and drawn
anew, steps swapped and blind cuts made through. Each found pin was compared
with what became of its face without looking at a name. Of 277,683 found pins
91 were on another one, 0.3 in 1,000. 1.8% of all pins were unsure, or gone
though their face was still there. That counts one edit at a time. After
three in a row on five designs with holes and patterns 4 of 6,867 found pins
were on another one.

200 pins whose names were lost, on a part with 1,200 faces and 2,400 edges,
take 0.05 s in the desktop app and under 0.1 s in a browser build. 100 pins
on a step with 300 holes take 2 to 10 ms after a rebuild.

### 4.1 On placed parts

- A comment belongs to the document it was written in. One on a face of
  Leg 2 in the Assembly Table shows on that leg only, and only in Table. A
  comment written in the Part Leg shows in Leg's own tab. The comments of an
  inline part show in the inline part's tab, numbered with those of its
  Assembly, since both are in one document.
- The pin holds the point in the frame of its part, so it goes where the
  part goes: with a move, a joint, an open dialog, a drag and a playing
  joint. It is looked up in the model the view shows
  (`crates/annotations/src/placed.rs`), also while a newer one builds. Where
  the project is ahead of that model, like for a part just deleted, the pin
  waits for the new one.
- Within the part the rules above hold, with the values this placement
  gives the part.
- A part inside a placed assembly works the same. The pin names every
  placement on the way to it.
- A pin on a whole part sits on the middle of its top.
- When its part or an assembly it is in is no longer placed, the pin says
  `Its part is gone`. Undo brings it back. On a hidden part it is not shown.
- The row of a placed part in the Parts panel counts the open comments in the
  part's own tab, with `2 comments on Leg` in its tip. A press on the count
  opens that tab with `All` on (5.4). Without any the row shows no count.

### 4.2 On a part edited in place

- The part shows its own comments, as in its tab. The Assembly's show again
  after Back.
- A new comment is the part's and is saved with it, with its place measured
  with the part's own values.
- A pin shows where this placement's values put its face. When they leave
  the face out, the comment says `Not shown now`.
- A face or edge only this placement's values make takes no comment. A
  notice says `This face is only in Leg 2. Comment on it in Table.`, and a
  comment that waits for its pick goes on waiting.
- Which face of the part a face of the placement is goes by its name, since
  both models come from the same steps
  (`crates/annotations/src/look_up/counterpart.rs`). The third block of a
  pattern is the third in both, whatever the spacing, though another one
  stands where it stood.
  - A hole at a sketch point is the one at the same point, also when the
    values leave out points before it and its number changes. One placed by
    a click keeps its number.
  - Edges with only an order between them keep it while there are as many
    and none took the place of another. When one did, the order and the
    clicked point have to name the same edge. With more or fewer of them
    nothing decides, also for the near rim of a hole that has a far one only
    in one of the two.
  - The pieces of a cut face are told apart by their place: it is the piece
    over or under the clicked point, or the only one touching all the faces
    it touched. No piece is one just because no other is left.
  - Faces that the values merge into one have a name each. The clicked point
    has to lie over or under the one the comment goes to, unless both models
    have them as one.
- When none of this decides, the pin is not shown, and a new comment is not
  taken: `The part has more than one face this could be. Comment on it in
  Table.` An unsure pin stays unsure at every placement.

## 5. What the user sees

### 5.1 Writing one

- `Comment` sits in the `Inspect` group of the toolbar and in the suggestion
  bar of one face or one edge. With one of them picked it opens a card
  beside the pick with the caret in it, named after what it sits on (`Face
  of Extrude 1`).
- In an Assembly the toolbar has it, and the bar of a selected part has no
  room for it. A selected part takes the comment as a whole (`Leg 2`), a
  picked face or edge of it is named with the part (`Face of Leg 2`, `Face
  of Bolt in Gearbox` in a placed assembly).
- With nothing picked the tool waits: the bar says `Click a face or an edge`
  and offers `Whole document`. `Done`, Esc or a second press on the tool
  ends the wait, and so does starting a step, a sketch, Section or Measure,
  and in an Assembly Insert, Joint, Move, Pattern and Interference. With several
  faces or edges picked it takes the one picked last.
- While it waits in an Assembly, a click takes the face or edge at once, not
  the part first, and drags no part. A press on a row of the Parts panel
  takes that part as a whole.
- A copy that a Pattern of placed parts makes takes no comment, by its row,
  its face or its edge. A notice says to comment on the part it copies, and
  the wait goes on.
- `Post` or Ctrl+Enter (Cmd+Enter on a Mac) posts, Enter starts a new line.
  The card of a new comment closes, the one of an answer stays open and
  scrolls to it.
- The field grows with its text and scrolls once it is 140 px tall. Ctrl+Z
  in it (Cmd+Z on a Mac, also in a browser) takes typing back and never a
  design step.
- Text not posted yet stays when the card, the tab or the document closes,
  until the app closes.
- The tool is off while a step dialog or a sketch is open.

### 5.2 Pins

- A pin is a numbered drop with its corner on the point, blue, or amber when
  the look-up is Unsure. Resolved threads show a pin only while their card
  is open.
- Pins closer than their own size become one with a count (`×3`). A press on
  it opens its threads in turn.
- A pin behind the model or cut away by a section is faint. That is looked
  for in the model the view draws, once the camera rested for 0.12 s, and
  never waits for a changed model.
- While a step dialog, a sketch, Section, Measure, Interference, the Insert
  picker or a comment waiting for its pick takes clicks in the view, all
  pins are faint and clicks go through them.
- Until a changed model is built the pins stay where the last one had them,
  and those on placed parts go with the model the view shows (4.1).

### 5.3 The card

- A press on a pin or on a row of the panel opens the card beside the pin,
  inside the free part of the view. It takes no keyboard focus, so the keys
  of the app go on working. The camera stays.
- It shows who wrote what and when, an answer field, `Resolve` or `Reopen`,
  and `Look at`. A comment of someone who never set a name says `Someone`,
  an own one `You`.
- With an answer typed, `Resolve` reads `Post and resolve` and does both.
- `Look at` moves the camera sideways to the pin, and turns it to the face
  only when the model hides the pin. Both keep the zoom.
- `...` on an own comment holds `Edit` and `Delete`, on the first comment
  still in a pinned thread `Pick again`. Delete asks first, since Undo
  doesn't bring a comment back.
- An unsure pin says `This may be another face now.` with `Looks right`,
  which keeps what it found, and `Pick again`. A lost one says `Its face is
  gone.` with `Pick again`, or `Its part is gone.` An edge is called an edge.
  One that is not built says `The model is still building`, or that a step
  fails.
- A new comment follows its pin while it is being written. If its face,
  edge or part goes, the card says so, keeps the text and still lets the
  writer press `Post`.
- `Pick again` is grey while a dialog, a sketch, Section, Measure or
  Interference is open, and its tip says what to close. `Looks right` is
  grey until the finished model is built.
- Esc closes a menu, a question or an edit first, then the card. A card that
  waits behind a dialog (5.5) keeps its place, Esc goes to the dialog.

### 5.4 The Comments panel

- It comes with the first comment, above Parameters, and counts the open
  threads.
- Order: the open threads, `Needs a look` with those whose pin is unsure or
  gone, then `Resolved`, folded at first. A thread that is not shown or not
  built is grey and says so.
- `Pins shown` hides and shows the pins of every Part for this session. The
  pin of an open card always shows.
- `All` and `Mine` come once there is a thread the user wrote nothing in.
  `Mine` lists the threads the user started or answered, also below
  `Resolved`, and hides the pins of the others. The title says how many of
  the open ones that are, `Comments (1 of 3)`, and with none a line says
  `You wrote none of the comments here`.
  - It holds for all tabs of the same kind until the app closes. It starts
    at `All`, so nobody misses what others wrote.
  - There is no choice for open ones, since `Resolved` is folded at first.
  - A user is an install of the app. What somebody wrote on another
    computer is somebody else's here.

### 5.5 On a phone

- The card is a bottom sheet, in a landscape window a side sheet, in the
  place of the step dialogs. `Close` and `Post` stay at its bottom. All
  other dialogs go before it: the sheet comes back when they close.
- The browser opens its keyboard for the field, and Enter on it starts a new
  line (`web.md`).

### 5.6 History

An earlier state in History shows the comments as they were then: one
written later is not there, and one resolved later is open. The panel comes
with the other side panels, `All` and `Mine` work, threads open to read and
`Look at` works, but nothing can be written.

### 5.7 On the project page

- The row of a document counts its open comments before its edited time,
  those on its inline parts too, so none is missed while the parts are
  folded. The row of an inline part counts its own. Without any no count
  shows, and a long name leaves the count its room.
- A press on the count opens the tab that lists them with `All` on (5.4):
  the document's, or that of its first commented part when only parts have
  some. A tab left in History or editing a part in place stays so. The tip says
  what they are on and that a press opens it (`3 comments on Table and its
  parts`).
- The count comes from the project the page has open and is not saved. The
  project cards of the home page show none, since that would have to read
  each project.

### 5.8 Answered on another branch

- When somebody answered a thread on another branch, its card shows the
  answer among the comments, with its author, time and text. A line before it
  says `Answered on the branch Assistant Codex`, with `Open branch`, which
  asks before it switches the project there, with the question of
  `Switch to` in History (`branches.md` section 3). This is how an answer of
  an assistant that works on a branch of its own is found where the question
  stands (`mcp.md`, Comments).
- Answers stand where a merge would put them, in the order of the log among
  the comments of this branch. Several in a row from one branch share one line.
  A long one shows in full and the card scrolls, as with every comment.
- They can only be read here. They have no menu, and Resolve settles only the
  comments of this branch.
- An answer reads as on the branch it was written on, also after an edit
  there. A merge brings it here and the line goes. It no longer shows once the
  answer is deleted on that branch or the branch itself is, also when a third
  branch that started from it still has the answer.
- The row in the panel only says `Answered on the branch Assistant Codex`,
  with the branch of the newest answer this one lacks.
- It is read from the project's log and saves nothing. New threads on another
  branch are not announced. A copy of a document shows no answers to the
  original.
- An earlier state in History and view-only access show none of it.

## 6. Tests

- `crates/annotations/tests/`: the changes, two replicas in both orders,
  a merged branch, and the look-up over changed numbers, cuts, merged faces,
  removed and added holes, slots and grooves, deleted, suppressed and failing
  steps.
- `crates/cadara/tests/comments.rs`: writing, answering, resolving, editing
  and deleting through the app, Undo and Redo, a dialog that picks, a
  removed face, an unsure pin, pins on one spot, signatures, what ends the
  wait for a pick, `Mine`, an earlier point of History, the phone sheet, and
  that no comment builds a model or renders a thumbnail.
  `crates/icara/tests/text_area.rs`: the field.
- `crates/annotations/tests/elsewhere.rs`: which answers other branches hold,
  their order, after an edit, a delete, a merge and a deleted branch, and none
  in a copy. `crates/cadara/tests/comments.rs` reads them in the card, also as
  they arrive, and opens their branch.
- `crates/modeling-workspace/tests/pins.rs`: which pins the model or a
  section hides, and where `Look at` moves the camera.
- `crates/cadara/tests/assembly_comments.rs`: one leg of four, a moved, a
  jointed, a hidden and a deleted part, a part of a placed assembly, also a
  turned one, an inline part, a whole part, a click that takes the face at
  once, a press on a row, a new comment whose part goes, pins while newer
  models build, and the phone sheet.
- `crates/annotations/tests/other_values.rs`: pins between two models of one
  part with other values: spacing, height, number and size of copies, holes
  at clicks and at sketch points, cut and merged faces, rims, and every face
  and edge of a model with the same values.
- `crates/cadara/tests/comments_in_place.rs`: a comment written in place and
  in the part's tab, also on a copy, a face only one placement has or lacks,
  Esc, Undo and Back while writing, the counts on the rows and on the
  project page, a part moved to its own document, Undo of that move and the
  delete question.
- `crates/modules/tests/comments.rs`: a reload, a `.hinagata` archive, a copy
  of the document, a copy of an Assembly and a merge that takes the part
  away, a part moved to its own document, Undo of the move, an older build,
  and that writing builds nothing.
- `crates/cadara/tests/every_change.rs` and the baseline `comments`
  (`saved-format.md` section 11): what older builds saved replays alike on
  every platform.

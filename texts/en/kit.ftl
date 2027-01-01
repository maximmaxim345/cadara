### Texts that a Part, an Assembly and other pages say alike: lists of names, dates, what is asked
### before something is deleted, comments, saved views, materials and what went wrong with a stored
### file. A Part is a document in which one design is modeled step by step, an Assembly is a document
### in which parts are placed and joined. A step is one operation in the history of a part, such as an
### extrusion, and has a name such as "Extrude 1", which is the same in every language.

## Lists of names, which other sentences take as a whole

# Sentence part, the end of a list of names or of entries like them: "a and b", "a, b and c". The
# list goes into other sentences as one gap.
# $names: the names before the last, with commas between them, for example "Bracket, Leg".
# $last: the last name, for example "Lid".
kit-list = { $names } and { $last }

# Sentence part, a long list of names cut short. It goes into other sentences as one gap.
# $first: a name, for example "Bracket".
# $second: another name, for example "Leg".
# $count (number): how many names are left out, at least 2, for example 3.
kit-list-short = { $first }, { $second } and { $count } others

# Name of a part that lies inside an assembly placed in another one, for example "Bolt 2 in Gearbox".
# It shows where the name alone could mean several parts, such as under the title or in a list.
# $name: the name of the part, for example "Bolt 2".
# $assembly: the name of the assembly it lies in, for example "Gearbox", or "Gearbox in Table" when
# that lies in another one itself.
kit-placed-in = { $name } in { $assembly }

## Days and times, in the timeline of History and beside comments

# Name of January, short, right after or before a day as in "17 Jan". Three letters, up to five are fine.
kit-month-1 = Jan

# Name of February, short, right after or before a day as in "17 Feb". Three letters, up to five are fine.
kit-month-2 = Feb

# Name of March, short, right after or before a day as in "17 Mar". Three letters, up to five are fine.
kit-month-3 = Mar

# Name of April, short, right after or before a day as in "17 Apr". Three letters, up to five are fine.
kit-month-4 = Apr

# Name of May, short, right after or before a day as in "17 May". Three letters, up to five are fine.
kit-month-5 = May

# Name of June, short, right after or before a day as in "17 Jun". Three letters, up to five are fine.
kit-month-6 = Jun

# Name of July, short, right after or before a day as in "17 Jul". Three letters, up to five are fine.
kit-month-7 = Jul

# Name of August, short, right after or before a day as in "17 Aug". Three letters, up to five are fine.
kit-month-8 = Aug

# Name of September, short, right after or before a day as in "17 Sep". Three letters, up to five are fine.
kit-month-9 = Sep

# Name of October, short, right after or before a day as in "17 Oct". Three letters, up to five are fine.
kit-month-10 = Oct

# Name of November, short, right after or before a day as in "17 Nov". Three letters, up to five are fine.
kit-month-11 = Nov

# Name of December, short, right after or before a day as in "17 Dec". Three letters, up to five are fine.
kit-month-12 = Dec

# Name of Monday, short, in front of a date as in "Mon 15 Dec". Three letters.
kit-monday = Mon

# Name of Tuesday, short, in front of a date as in "Tue 15 Dec". Three letters.
kit-tuesday = Tue

# Name of Wednesday, short, in front of a date as in "Wed 15 Dec". Three letters.
kit-wednesday = Wed

# Name of Thursday, short, in front of a date as in "Thu 15 Dec". Three letters.
kit-thursday = Thu

# Name of Friday, short, in front of a date as in "Fri 15 Dec". Three letters.
kit-friday = Fri

# Name of Saturday, short, in front of a date as in "Sat 15 Dec". Three letters.
kit-saturday = Sat

# Name of Sunday, short, in front of a date as in "Sun 15 Dec". Three letters.
kit-sunday = Sun

# Label with a date of this year. The other dates below are built around it. Little room.
# $day: the day of the month, for example "17".
# $month: the short name of the month, for example "Dec".
kit-date = { $day } { $month }

# Label with a date of another year, under the timeline. Little room.
# $date: the day and the month, for example "17 Dec".
# $year: the year, for example "2025".
kit-date-year = { $date } { $year }

# Label with a date and the day of the week, under the timeline. Little room.
# $weekday: the short name of the day of the week, for example "Tue".
# $date: the day and the month, for example "15 Dec".
kit-date-weekday = { $weekday } { $date }

# Label with a time of this year, in History and beside a comment. Little room.
# $date: the day and the month, for example "17 Dec".
# $time: the time of the day, for example "10:38".
kit-date-time = { $date }, { $time }

# Label with a time of another year, in History and beside a comment. Little room.
# $date: the day and the month, for example "17 Dec".
# $year: the year, for example "2025".
# $time: the time of the day, for example "10:38".
kit-date-year-time = { $date } { $year }, { $time }

# Label with a time of the current day, in History and beside a comment. Little room.
# $time: the time of the day, for example "10:38".
kit-today-time = Today { $time }

# Label under the part of the timeline that was made on the current day. One word.
kit-today = Today

# Label under the part of the timeline that was made the day before. One word.
kit-yesterday = Yesterday

## The question before a part or document is deleted. It starts with "Delete Bracket?", and those of
## the other sentences that are true follow, each a whole sentence.

# Question in a small box, before a part of an assembly is deleted. Sentences about what goes with it
# can follow. Below it are the buttons Cancel and Delete.
# $name: the name of the part, for example "Bracket".
kit-delete = Delete { $name }?

# Sentence after "Delete Bracket?". "It" is the part that is deleted. What is named here is deleted
# as well.
# $count (number): how many names there are, for example 2.
# $names: the names of placed parts, joints, motion links and patterns, for example "Bracket 1 and
# Hinge 2".
kit-delete-with = { $count ->
    [one] { $names } goes with it.
   *[other] { $names } go with it.
}

# Sentence after "Delete Bracket?" or after another of these sentences. "It" is the placed part that is
# deleted. The patterns stay, but have nothing left to copy.
# $count (number): how many patterns there are, for example 1.
# $names: the names of the patterns, for example "Pattern 1".
kit-delete-empties = { $count ->
    [one] { $names } follows it and will place no copies.
   *[other] { $names } follow it and will place no copies.
}

# Sentence after "Delete Bracket?" or after another of these sentences. "It" is the part that is
# deleted, and the documents named here show it.
# $count (number): how many documents there are, for example 1.
# $names: the names of the documents, for example "Drawing 1".
kit-delete-used = { $count ->
    [one] { $names } uses it.
   *[other] { $names } use it.
}

# Sentence after "Delete Bracket?" or after another of these sentences. The part has an open dialog
# whose values were not accepted yet, and those are lost.
kit-delete-draft = Its unfinished edit goes too.

# Sentence after "Delete Bracket?" or after another of these sentences. The comments are on other
# parts, but are saved in what is deleted.
# $comments: a list whose entries are the text below, for example "2 comments on Leg and 1 comment on
# Lid".
kit-delete-comments = Also deletes { $comments }.

# Sentence part, an entry of the list in the text above, after "Also deletes".
# $count (number): how many comments are deleted, for example 2.
# $name: the name of the part they are on, for example "Leg".
kit-delete-comments-on = { $count ->
    [one] { $count } comment on { $name }
   *[other] { $count } comments on { $name }
}

# Sentence right after the one with "Also deletes". Comments show with a number that counts them, so
# those written after the deleted ones get lower numbers. "Ones" are comments.
kit-delete-comments-renumbered = Later ones get new numbers.

## Materials and mass

# Label in the place of a density such as "1.24 g/cm³", in the list of materials, for a material whose
# density nobody entered. Two short words.
kit-no-density = No density

# Tip on a part in a list, with the name of its material, whose density nobody entered.
# $material: the name of the material, for example "PLA".
kit-material-no-density = { $material }, no density

# Tip on a part in a list, with its material.
# $material: the name of the material, for example "PLA".
# $density: the density with its unit, for example "1.24 g/cm³".
kit-material-density = { $material }, { $density }

# Tip on a part in a list. It was given a material that this project does not hold.
kit-material-missing = Its material is missing in this project

# Tip on a part in a list. It was given a material that this project does not hold, so it shows the
# color it had in the file it was imported from.
# $file: the name of the file, for example "gearbox.step".
kit-material-missing-color = Its material is missing in this project, color from { $file }

# Tip on a part in a list, which was given no material.
kit-no-material = No material

# Tip on a part in a list. It was given no material, so it shows the color it had in the file it was
# imported from.
# $file: the name of the file, for example "gearbox.step".
kit-no-material-color = No material, color from { $file }

# Sentence in the panel Measure, in the place of the mass of what is picked, which has no material and
# so no known weight.
# $where: a whole sentence that says where to set one, for example "Set one in Bracket."
kit-mass-no-material = Mass: no material. { $where }

# Sentence in the panel Measure, in the place of the mass of what is picked. The density of its
# material was not entered, so the weight is not known.
# $material: the name of the material, for example "PLA".
kit-mass-no-density = Mass: { $material } has no density.

## The list of what lies under the pointer, and other names for a spot on a model

# Label for something on a model: an entry of the list that opens where several things lie on each
# other, and the heading of a comment.
# $kind: what it is, a word that can start a line, for example "Edge".
# $name: the name of the step or part it belongs to, for example "Extrude 1".
kit-of = { $kind } of { $name }

# Label in the list that opens where several things lie on each other, for one of several that would
# read the same without the number.
# $kind: what it is, a word that can start a line, for example "Edge".
# $number: which of them it is, for example "2".
# $name: the name of the step or part it belongs to, for example "Extrude 1".
kit-of-numbered = { $kind } { $number } of { $name }

# Name of a kind of thing at the start of the label "Face of Extrude 1", or alone as a heading. A face
# is one of the surfaces that bound a solid. One word.
kit-face = Face

# Name of a kind of thing at the start of the label "Edge of Extrude 1", or alone as a heading. An edge
# is the line where two faces of a solid meet. One word.
kit-edge = Edge

# Name of a kind of thing at the start of the label "Corner of Extrude 1", or alone as a heading. A
# corner is the point where edges of a solid meet. One word.
kit-corner = Corner

## Comments, notes of people that are pinned on a face, an edge or a part of the model

# Button in the toolbar, in the group Inspect. It starts a comment on what is picked next. One word.
kit-comment-tool = Comment

# Search words for the tool Comment. Other words somebody may type to find it, with commas between
# them.
kit-comment-search = note, annotation, remark, review

# Tip on what waits for a pick for a comment, while the tool Section or Measure is open and takes the
# picks. Section and Measure are the names of these tools.
kit-comment-blocked = Close Section or Measure first

# Heading of the sheet on a phone in which a new comment is written. Two short words.
kit-comment-new = New comment

# Heading of the sheet on a phone that shows a comment and its answers.
# $number: the number of the comment, as on its pin, for example "3".
kit-comment-number = Comment { $number }

# Placeholder in the empty field for the text of a comment, new or changed. Room for about 35
# characters.
kit-comment-write = Write a comment

# Placeholder in the empty field below the comments on a card, for an answer to them. Room for about 35
# characters.
kit-comment-answer = Answer

# Button that posts the text in the field above it as a comment, for all people in the project to read.
# One short word.
kit-comment-post = Post

# Button that keeps the changed text of a comment. One short word.
kit-comment-save = Save

# Button below a comment. The comment is dealt with and moves to the resolved ones. One short word,
# it shares a narrow line with two other buttons.
kit-comment-resolve = Resolve

# Button in the place of "Resolve" once something is typed in the field for an answer. It posts the
# answer and marks the comment as dealt with. Short, it shares a narrow line with two other buttons.
kit-comment-post-resolve = Post and resolve

# Button below a comment that was dealt with. It is an open one again. One short word.
kit-comment-reopen = Reopen

# Link below a comment. It turns the view to where the comment sits on the model. Two short words, it
# shares a narrow line with two buttons.
kit-comment-look = Look at

# Notice above an answer on the card of a comment, and under the comment in the list of comments.
# Somebody, often an assistant, wrote the answer on another branch of the project, so it can only be
# read here. A button that opens the branch follows on the card.
# $branch: the name of the branch, for example "Assistant Codex".
kit-comment-elsewhere = Answered on the branch { $branch }

# Button after "Answered on the branch Assistant Codex". The project switches to that branch, where
# the answer shows. Two short words.
kit-comment-elsewhere-open = Open branch

# Button beside a comment of the user, after the three dots. Its text can be changed then. One short
# word.
kit-comment-edit = Edit

# Label in the place of the text of a comment that its writer deleted. Two short words.
kit-comment-deleted = Comment deleted

# Label beside the name of the writer of a comment whose text was changed later. Little room.
# $when: when it was written, for example "17 Dec, 10:38".
kit-comment-edited = { $when }, edited

# Name in the place of the name of the writer of a comment, when it is the user and has not given a
# name. One word.
kit-comment-you = You

# Name in the place of the name of the writer of a comment, when that person has not given a name. One
# word.
kit-comment-someone = Someone

# Question on the card of a comment, before it is deleted. Its text can still be found in an earlier
# state of the project. Beside it are the buttons Cancel and Delete.
kit-comment-delete = Delete this comment? Its text stays in the history of the project.

## What is wrong with the spot a comment is pinned on, on its card

# Notice on the card of a comment. The design changed, and the app is not sure that the pin still sits
# on the face it was put on.
kit-pin-unsure-face = This may be another face now.

# Notice on the card of a comment. The design changed, and the app is not sure that the pin still sits
# on the edge it was put on.
kit-pin-unsure-edge = This may be another edge now.

# Button after "This may be another face now." or the same with an edge. The user confirms that the
# comment sits in the right place. Two short words.
kit-pin-right = Looks right

# Button after a notice such as "Its face is gone.", and below a comment after the three dots. The user
# then picks a new spot on the model for the comment. Two short words.
kit-pin-again = Pick again

# Notice on the card of a comment whose face is no longer in the design.
kit-pin-gone-face = Its face is gone.

# Notice on the card of a comment whose edge is no longer in the design.
kit-pin-gone-edge = Its edge is gone.

# Notice on the card of a comment whose part is no longer in the assembly.
kit-pin-gone-part = Its part is gone.

# Notice on the card of a comment whose face is in the design but not in view, for example since its
# part is hidden.
kit-pin-hidden-face = Its face is not shown now.

# Notice on the card of a comment whose edge is in the design but not in view, for example since its
# part is hidden.
kit-pin-hidden-edge = Its edge is not shown now.

# Notice on the card of a comment whose part is in the assembly but hidden.
kit-pin-hidden-part = Its part is not shown now.

# Notice on the card of a comment whose face is not in the model. A step of the design fails, which can
# be the reason.
kit-pin-failed-face = Its face is missing while a step fails.

# Notice on the card of a comment whose edge is not in the model. A step of the design fails, which can
# be the reason.
kit-pin-failed-edge = Its edge is missing while a step fails.

# Notice on the card of a comment whose part is not in the model. A step of the design fails, which can
# be the reason.
kit-pin-failed-part = Its part is missing while a step fails.

# Notice on the card of a comment, and tip on its button "Looks right", while the app still computes
# the model and can't tell where the comment sits.
kit-pin-building = The model is still building

## The panel Comments, beside the view

# Heading of the panel that lists the comments, while none of them is open. One word.
kit-comments = Comments

# Heading of the panel that lists the comments.
# $count (number): how many are not resolved yet, for example 3.
kit-comments-count = Comments ({ $count })

# Heading of the panel that lists the comments, while it shows only those of the user.
# $count (number): how many of the open ones it shows, for example 3.
# $total (number): how many are open, for example 5.
kit-comments-count-of = Comments ({ $count } of { $total })

# Label of a checkbox at the top of the panel. On, each comment shows as a pin on the model. Two short
# words.
kit-comments-pins = Pins shown

# Button, the left of two of which one is on: the panel lists the comments of all people. One short
# word.
kit-comments-all = All

# Button, the right of two of which one is on: the panel lists only comments of the user. One short
# word.
kit-comments-mine = Mine

# Tip on the button "Mine".
kit-comments-mine-tip = Comments you wrote or answered

# Hint in the empty list of the panel, while the button "Mine" is on.
kit-comments-none-mine = You wrote none of the comments here

# Heading in the panel, over the comments whose spot on the model is gone or not certain. Short.
kit-comments-look = Needs a look

# Heading in the panel that shows and hides the comments that are dealt with.
# $count (number): how many there are, for example 4.
kit-comments-resolved = Resolved ({ $count })

# Notice below the first line of a comment in the panel. The app is not sure that the comment still
# sits on its face. Little room.
kit-pin-row-unsure-face = May be on another face

# Notice below the first line of a comment in the panel. The app is not sure that the comment still
# sits on its edge. Little room.
kit-pin-row-unsure-edge = May be on another edge

# Notice below the first line of a comment in the panel. Its face is no longer in the design. Little
# room.
kit-pin-row-gone-face = Its face is gone

# Notice below the first line of a comment in the panel. Its edge is no longer in the design. Little
# room.
kit-pin-row-gone-edge = Its edge is gone

# Notice below the first line of a comment in the panel. Its part is no longer in the assembly. Little
# room.
kit-pin-row-gone-part = Its part is gone

# Notice below the first line of a comment in the panel. What it is on is in the design but hidden.
# Little room.
kit-pin-row-hidden = Not shown now

# Notice below the first line of a comment in the panel. What it is on is not in the model yet, since
# the app still computes it or a step fails. Little room.
kit-pin-row-not-built = Not built now

# Tip on the small mark with a number beside a part in a list, which opens its comments.
# $count (number): how many open comments are on the part, for example 2.
# $name: the name of the part, for example "Bracket".
kit-comments-mark = { $count ->
    [one] { $count } comment on { $name }. Click to open it
   *[other] { $count } comments on { $name }. Click to open it
}
    .touch = { $count ->
        [one] { $count } comment on { $name }. Tap to open it
       *[other] { $count } comments on { $name }. Tap to open it
    }

## Views, camera positions the user saves under a name to come back to them

# Heading of the panel that lists the saved views. One word.
kit-views = Views

# Menu entry in the menu View. It saves what the user sees now as a new view. Two short words.
kit-view-save = Save view

# Menu entry in the menu of a saved view. It shows the model as the view was saved. One short word.
kit-view-recall = Recall

# Menu entry in the menu of a saved view. What the user sees now takes the place of what was saved.
# Room for about 25 characters.
kit-view-update = Update to this view

# Tip on what can't be used while a sketch is open. A sketch is the flat drawing a solid is made from,
# and Finish is the button that ends it.
kit-finish-sketch-first = Finish the sketch first

# Tip on tools and buttons that can't be used while the dialog of a step is open. Accept and Cancel are
# the buttons that end it.
kit-end-dialog-first = Press Accept or Cancel in the open dialog first

# Sentence part, what is undone or done again, after the word Undo or Redo: "Undo saving View 1".
# $view: the name of the saved view, for example "View 1".
kit-undo-saving-view = saving { $view }

# Sentence part, what is undone or done again, after the word Undo or Redo: "Undo updating View 1". The
# view was changed to what the user saw.
# $view: the name of the saved view, for example "View 1".
kit-undo-updating-view = updating { $view }

# Sentence part, what is undone or done again, after the word Undo or Redo, when the name of the view
# is not known. The view was changed to what the user saw.
kit-undo-updating-a-view = updating a view

# Sentence part, what is undone or done again, after the word Undo or Redo, when the name of the view
# is not known.
kit-undo-deleting-a-view = deleting a view

# Sentence part, what is undone or done again, after the word Undo or Redo: "Undo restoring View 1". A
# deleted view came back.
# $view: the name of the saved view, for example "View 1".
kit-undo-restoring-view = restoring { $view }

# Sentence part, what is undone or done again, after the word Undo or Redo, when the name of the view
# is not known. A deleted view came back.
kit-undo-restoring-a-view = restoring a view

## Drawing tools of a sketch, the flat drawing a solid is made from. Each is a menu entry under the
## arrow beside the buttons Rect, Circle, Arc and Polygon, and the heading of the tip of its button.
## Room for about 25 characters.

# Name of the tool that draws a rectangle between two opposite corners.
kit-draw-rectangle = 2-point rectangle

# Name of the tool that draws a rectangle from its center to a corner.
kit-draw-center-rectangle = Center rectangle

# Name of the tool that draws a rectangle, which can stand at an angle, from one side and its width.
kit-draw-three-point-rectangle = 3-point rectangle

# Name of the tool that draws a circle from its center to a point on it.
kit-draw-circle = Center circle

# Name of the tool that draws a circle between two opposite points on it.
kit-draw-two-point-circle = 2-point circle

# Name of the tool that draws a circle through three points.
kit-draw-three-point-circle = 3-point circle

# Name of the tool that draws an ellipse. One word.
kit-draw-ellipse = Ellipse

# Name of the tool that draws a piece of an ellipse.
kit-draw-elliptical-arc = Elliptical arc

# Name of the tool that draws an arc, a piece of a circle, through three points.
kit-draw-arc = 3-point arc

# Name of the tool that draws an arc, a piece of a circle, from its center, its start and its end.
kit-draw-center-arc = Center arc

# Name of the tool that draws an arc that goes on smoothly from the end of another line.
kit-draw-tangent-arc = Tangent arc

# Name of the tool that draws a polygon with equal sides, whose corners lie on a circle.
kit-draw-inscribed-polygon = Inscribed polygon

# Name of the tool that draws a polygon with equal sides, whose sides touch a circle from outside.
kit-draw-circumscribed-polygon = Circumscribed polygon

## Files that could not be written, read or opened again

# Error after an export or another file the user saves.
# $why: the reason in the words of the system, for example "No space left on device (os error 28)".
kit-save-failed = Writing the file failed: { $why }

# Error in the Export dialog, before a file is made. The model is written as triangles, whose number
# depends on the chosen quality. The sentence after it says what to do instead.
# $quality: the chosen quality as the dialog names it, for example "High".
# $count: how many million triangles, for example "35" or "2.4".
kit-export-too-many = { $quality } quality would take about { $count } million triangles, too many to export.

# Error in the Export dialog, before a file is made, when a part is very large and its surface would be
# followed so closely that no memory is large enough. The sentence after it says what to do instead.
# $quality: the chosen quality as the dialog names it, for example "High".
kit-export-too-fine = { $quality } quality is too fine for a part this large.

# Sentence after one of the two errors before this one, which says what to do instead. "Export" is the
# dialog of that name, which the reader may have to open first. "It" is the file.
# $quality: a lower quality as the dialog names it, for example "Medium".
# $count: how many million triangles that takes, for example "7" or "0.4".
kit-export-lower = Choose { $quality } quality in Export, where it takes about { $count } million.

# Sentence like the one before this one, when the number of triangles is not known well enough to name it.
# $quality: a lower quality as the dialog names it, for example "Medium".
kit-export-lower-quality = Choose { $quality } quality in Export.

# Sentence after the error that an export takes too many triangles, which says what to do instead when
# no lower quality helps. STEP is a file format that keeps the exact shape without triangles.
kit-export-fewer = Export fewer parts at once or choose STEP.

# Sentence in the same place when only one part is exported.
kit-export-step = Choose STEP.

# Error in the Export dialog in a browser, which packs the files of several parts into one zip file.
kit-export-zip-too-large = All files together are too large for the browser. Export fewer parts at once or choose a lower quality.

# Notice in the dialog of a step that was open when the app last ended by itself while it computed the
# preview, the picture of what the step will make. "It" is the preview.
kit-preview-held = The preview did not finish last time, so it starts off. Change a value to turn it back on.

# Error after the start. The dialog of a step was open when the app was closed, and the document it
# belongs to was deleted since.
kit-reopen-document-gone = A step dialog kept from last time could not reopen because its document was deleted.

# Error after the start. The dialog of a step was open when the app was closed, and the branch it
# belongs to was deleted since. A branch is another line of changes in the project.
kit-reopen-branch-gone = A step dialog kept from last time could not reopen because its branch was deleted.

# Error after the start. Drafts are the dialogs that were open when the app was closed, which it keeps
# in a file.
# $why: the reason in the words of the system, for example "expected value at line 1 column 1".
kit-reopen-damaged = The kept drafts are damaged: { $why }.

# Error, the reason why the settings of the user could not be stored. The app is open in another window
# or tab, which wrote a file this one can't read. The user is who the app thinks works here.
kit-user-unusable = Another window saved a user ID this window can't read.

# Notice after the start, on a computer. The user is who the app thinks works here, a number in a file
# that says whose cameras and hidden parts are whose.
# $file: where the unreadable file is, for example ".library/user.unreadable.json".
kit-user-reset-kept = Hinagata couldn't read your local user ID and made a new one. Your models are unchanged, but your saved cameras, sections and hidden parts are no longer used. The file is kept as { $file }.

# Notice after the start, in a browser, where the user can't see the unreadable file. The user is who
# the app thinks works here, a number in a file that says whose cameras and hidden parts are whose.
kit-user-reset = Hinagata couldn't read your local user ID and made a new one. Your models are unchanged, but your saved cameras, sections and hidden parts are no longer used.

# Notice after the start, on a computer. Recents are the projects opened last.
# $file: where the unreadable file is, for example ".library/state.unreadable.json".
kit-state-reset-kept = Some settings and recents could not be read and were reset. The file is kept as { $file }.

# Notice after the start, in a browser, where the user can't see the unreadable file. Recents are the
# projects opened last.
kit-state-reset = Some settings and recents could not be read and were reset.

# Notice after the start. Recents are the projects opened last. The app also could not put the
# unreadable file aside.
# $why: the reason in the words of the system, for example "Permission denied (os error 13)".
kit-state-reset-lost = Some settings and recents could not be read and were reset. Keeping the file failed: { $why }.

# Error, shown when the file with them could not be written. A collection is a group of projects.
# $why: the reason in the words of the system, for example "Permission denied (os error 13)".
kit-state-not-saved = Your recent projects, collections and settings could not be saved: { $why }.

## Collections, groups of projects on the Projects page. Each is a folder on the disk. "Personal" is
## the name of the first one, which is the same in every language.

# Error after a project was moved into another collection.
# $why: the reason in the words of the system, for example "Permission denied (os error 13)".
kit-project-not-moved = The project folder could not be moved: { $why }.

# Error below the field for the name of a collection, new or renamed.
kit-collection-exists = A collection with this name already exists.

# Error below the field for the name of a collection, new or renamed. A dot is the sign "." and slashes
# are "/" and "\".
kit-collection-bad-name = Collection names can't be empty, start with a dot or contain slashes.

# Error after a new collection got its name.
# $why: the reason in the words of the system, for example "Permission denied (os error 13)".
kit-collection-not-created = The collection could not be created: { $why }.

# Error when the user gives the collection Personal another name. "It" is Personal.
kit-personal-keeps-name = Personal holds the projects of the projects folder itself, so it keeps its name.

# Error after a collection got another name.
# $why: the reason in the words of the system, for example "Permission denied (os error 13)".
kit-collection-not-renamed = The collection folder could not be renamed: { $why }.

# Error when the user deletes the collection Personal. "It" is Personal.
kit-personal-stays = Personal holds the projects of the projects folder itself, so it can't be deleted.

# Error after the user deleted a collection.
# $why: the reason in the words of the system, for example "Permission denied (os error 13)".
kit-collection-not-deleted = The collection folder could not be deleted: { $why }.

# Sentence below the heading of the collection Personal, until the user writes another description.
kit-personal-description = Your private project space.

# Name that stands in for a step, joint or part whose own name is not known any more, at the start
# of notices like "Something of Table failed, …".
kit-nameless = Something

# Notice in the Export dialog and the View dialog of a drawing, also the tip of a view in the list
# of sheets. The view shows a part one step of which failed.
# $step: the name of the step, for example "Hole 1".
# $part: the name of the part, for example "Bracket".
kit-wrong-step = { $step } of { $part } failed, so the view may miss something. Open { $part } to see why.

# Notice in the same places. The view shows an assembly that could not place one of its parts.
# $part: the name of the part in the assembly, for example "Leg 2".
# $assembly: the name of the assembly, for example "Table".
kit-wrong-unplaced = { $part } of { $assembly } could not be placed, so the view may miss something. Open { $assembly } to see why.

# Notice in the same places, in the Export and 3D print dialogs of an assembly that holds this one,
# and in the tip of its row in the panel Parts. A joint holds two parts together.
# $joint: the name of the joint or of a link between two joints, for example "Revolute 1".
# $assembly: the name of the assembly the joint is in, for example "Table".
kit-wrong-joint = { $joint } of { $assembly } failed, so parts may stand in the wrong place. Open { $assembly } to see why.

# Notice in the same places. An assembly can place another one and set its joints to positions of
# their own, here to ones the joints can't hold.
# $part: the name of the placed assembly, for example "Hinge 2".
# $assembly: the name of the assembly that places it, for example "Door".
kit-wrong-positions = The joints of { $part } in { $assembly } don't hold at their positions, so parts may stand in the wrong place. Open { $assembly } to see why.

# Notice in the same places. A pattern repeats a part in a row or a circle.
# $pattern: the name of the pattern, for example "Pattern 1".
# $assembly: the name of the assembly it is in, for example "Table".
kit-wrong-pattern = { $pattern } of { $assembly } places no copies, so parts are missing. Open { $assembly } to see why.

# Notice in the same places. A number there is typed as a formula, such as "width / 2", that can't
# be worked out, so an old value stands in for it.
# $name: the name of the part, joint or pattern with the formula, for example "Leg 2".
# $assembly: the name of the assembly it is in, for example "Table".
kit-wrong-input = A formula of { $name } in { $assembly } gives no usable value, so parts may stand in the wrong place. Open { $assembly } to see why.

# Notice in the Export dialogs of a drawing or an assembly, in the 3D print dialog and in the tip of
# a row in the panel Parts. The steps worked, but the shape may be another one than wanted, for
# example since an edge they used is gone.
# $steps: the names of one or more steps, for example "Hole 1" or "Hole 1 and Fillet 2".
# $part: the name of the part they are in, for example "Bracket".
kit-doubt-steps = { $steps } of { $part } may not be as meant. Open { $part } to check.

# Notice in the same places. The place a joint held on to is gone, and it took the nearest one.
# $joint: the name of the joint, for example "Revolute 1".
# $assembly: the name of the assembly it is in, for example "Table".
kit-doubt-snap = { $joint } of { $assembly } may hold in the wrong place. Open { $assembly } to check.

# Notice in the same places. The axis a pattern runs along is gone, and it took the nearest one.
# $pattern: the name of the pattern, for example "Pattern 1".
# $assembly: the name of the assembly it is in, for example "Table".
kit-doubt-axis = { $pattern } of { $assembly } may follow the wrong axis. Open { $assembly } to check.

# Error in Export when a link would make two parts overwrite the same file.
# $first: the file name of one part, for example "Base.step".
# $second: the file name of the other part, for example "Lid.step".
kit-export-same-file = { $first } and { $second } point to the same file. Choose another folder.

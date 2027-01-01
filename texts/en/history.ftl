### History lets you look at an earlier version of a document without changing it.
### A branch is a version of the whole project that you can edit independently.

## Finding and leaving History

# Menu entry under the document title and tool name in search.
history-open = History

# Search words for the timeline of changes. Separate alternatives with commas.
history-search = timeline, version, branch, earlier, changes, previous version, older version, earlier version, version history

# Tip for History in the list of tools.
history-help = Preview an earlier version of this document without changing it. You can export it or start a branch from that point.

# Tip on the disabled History command while drawing a sketch.
history-sketch = Finish the sketch first

# Tip on the disabled History command while editing a part inside an assembly.
history-in-place = Go back to the assembly first

# Button to leave an earlier version or the preview of another branch. Keep short.
history-back = Return to latest

# Button to leave the timeline while looking at the current version. Keep short.
history-close = Close History

# Hint when the current version is the only point on this timeline.
history-first = No earlier versions.

# Hint below the latest change on a narrow screen. One short line.
history-hint = Pick a change to preview.

# Hint below the latest change when there is room for both sentences.
history-hint-wide = Select a change to preview it. Close History to edit.

## Timeline

# State in place of the timeline while its changes are read, which takes a moment in a large project.
history-reading = Reading the changes…

# State beside the selected change while newer changes are read, which are not on the timeline yet.
history-reading-new = Reading new changes…

# Notice when History closes because the changes of the project could not be read.
history-unreadable = History could not read the changes of this project.

# Tip on the arrow that goes one change back.
history-previous = Previous change

# Tip on the arrow that goes one change forward.
history-next = Next change

# Label on the rightmost point of the timeline, the latest version. One word.
history-present = Present

# Tip on the latest point when it has its own mark.
# $change: what the point represents, for example No changes.
history-present-tip = { history-present } · { $change }

# Label under the selected change in the timeline.
# $position (number): position on the branch, counting from one, for example 3.
# $count (number): total number of changes on this branch, for example 12.
history-position = Change { $position } of { $count }

# Label at the present when later changes are in other documents.
history-others = Includes later changes of other documents

# Label at the present when later changes have no mark on this timeline.
history-unmarked = Includes later changes without a mark here

# Label for an empty timeline or a branch with no changes to this document.
history-empty = No changes

# Label over the model in History. The document is here just to look at.
# $point: time or Present, sometimes with a branch name, for example Tall · 10:32.
history-read-only = Read only · { $point }

# Label while the selected model builds and a different version still shows.
# $shown: label of the model on screen, for example Read only · 10:32.
# $selected: time of the selected version, for example 10:41.
history-building = { $shown } · Building { $selected }

# Error when the selected version cannot be built. An earlier preview stays visible.
# $shown: label of the model on screen, for example Read only · 10:32.
# $selected: time of the selected version, for example 10:41.
history-failed = { $shown } · { $selected } did not build

# Name used in place of a branch that is gone, in a description of a merge.
history-deleted = a deleted branch

## Branch controls and legend

# Button and heading of the dialog to start a branch at the selected point.
history-start = Create branch from here

# Button to ask about switching all tabs to the branch being previewed.
# $target: branch to open, for example Tall. Its name may be shortened.
history-switch-to = Switch to { $target }

# Button to confirm switching all tabs after the question names the branch.
history-switch = Switch branch

# Button to compare the previewed branch with the open one before merging.
# $target: branch that would receive the changes, for example Main.
history-review = Review merge into { $target }…

# Button to settle changes to the same field from a merge or other writers.
# $count (number): number of unresolved conflicts on the open branch, for example 2.
history-left = { $count ->
    [one] Resolve { $count } conflict
   *[other] Resolve { $count } conflicts
}

# Notice below the timeline when previewing another branch.
# $open: name of the branch still open for editing, for example Main.
history-preview = Preview only. The active branch is { $open }.

# Label for a hollow circle marking a change to a part used by this document.
history-used = Used parts

# Label for the diamond marking where a branch began.
history-origin = Branch start

# Label for the square marking a merge of branches.
history-merge = Merge

# Label beside the name of the branch currently open for editing.
history-current = open

# Label beside a branch name in the menu.
# $author: display name of the person who made the branch, for example Mara.
history-author = Made by { $author }

# Menu entry and dialog heading to rename the selected branch.
# $branch: current name, for example Tall.
history-rename = Rename { $branch }

# Menu entry opening the confirmation for deleting a branch.
# $branch: name of the branch, for example Tall.
history-delete = Delete { $branch }

# Tip on Delete for the branch currently open for editing.
history-switch-first = Switch to another branch first.

# Menu entry to compare branches before merging the preview into the open branch.
# $source: branch to take changes from, for example Tall.
# $target: branch that would receive the changes, for example Main.
history-merge-into = Merge { $source } into { $target }…

# Notice in place of the model when the selected version lacks this document.
# $document: document name, for example Bracket.
# $branch: branch being viewed, for example Tall.
history-absent = { $document } doesn't exist at this point of { $branch }.

## Branch dialogs

# Label above the field for a new or changed name.
history-name = Branch name

# Error under the name field if the name is not available.
history-name-taken = Enter a name no other branch of this project has.

# Sentence in the new branch dialog when the latest version is selected.
# $project: project name, for example Workshop.
# $source: branch to copy, for example Main.
history-copy = The new branch starts with the whole project "{ $project }" as it is now on { $source }.

# Sentence in the new branch dialog when an earlier version is selected.
# $project: project name, for example Workshop.
# $source: branch to copy, for example Main.
# $time: date and time of the selected change, for example 16 Dec, 10:38.
history-copy-at = The new branch starts with the whole project "{ $project }" as it was on { $source } at { $time }.

# Sentence after the explanation when there are drafts on the open branch.
# $open: branch where drafts stay, for example Main.
history-drafts = Your drafts stay on { $open }.

# Button to create the branch and open it in every tab of this project.
history-create = Create and switch

# Question above the explanation of switching branches.
# $project: project name, for example Workshop.
# $target: branch to open, for example Tall.
history-switch-question = Switch { $project } to { $target }?

# Sentence explaining what switching branches does to the other tabs.
# $target: branch to open, for example Tall.
history-switch-effect = All tabs in this project switch to the latest version of { $target }.

# Question asking for confirmation before deleting a branch.
# $branch: name of the branch being deleted, for example Tall.
history-delete-question = Delete the branch { $branch }?

# Notice below the question about deleting a branch.
history-delete-effect = Deleting this branch also deletes its drafts. Changes already merged into other branches stay there.

# Notice when switching branches ends a review of outstanding items.
history-review-closed = The review closed because the project switched branches.

# Notice when switching branches interrupts a merge review.
history-merge-closed = { history-review-closed } Nothing was merged.

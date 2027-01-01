### Reviewing a merge in History, or settling differences on the open branch.

## The dialog and its buttons

# Heading of the preview before merging one branch into another.
# $source: the branch whose changes will be brought in, for example Tall.
# $target: the open branch that will receive the changes, for example Main.
merge-title = Merge { $source } into { $target }

# Heading when reviewing outstanding items without starting another merge.
# $branch: the open branch where choices take effect, for example Main.
merge-review = Review { $branch }

# Button beside the two branch names to preview the merged model. One short word.
merge-result = Result

# Button to accept the merge. Leave room for Cancel beside it on phones.
# $count (number): differences left for later, for example 2.
merge-accept = { $count ->
    [0] Merge
   *[other] Merge ({ $count } open)
}

# Button to run the same review again after an error.
merge-retry = Try again

# Heading for changes to folders rather than individual documents.
merge-folders = Folders

# Heading for changes to materials, which all documents of the project share.
merge-materials = Materials

# Button to settle a difference by keeping a value entered since the merge.
# $value: the current value with its unit, for example 760 mm.
merge-keep = Keep { $value }

# Label for the value of a parameter that a placed part takes from its part again, where another
# branch set one for this placement alone.
# $value: the value in the part with its unit, for example 10 mm.
# $part: the part that is placed, for example Bar.
merge-parameter-own = { $value }, as in { $part }

# Button to keep the current setting when it has no short name, such as a saved view.
# $branch: the open branch with that setting, for example Main.
merge-keep-current = Keep the current value on { $branch }

# Hint above competing values in a merge preview. Each conflict shows the value the result uses.
# Leaving it open lets the user choose a different value in History after merging.
# $target: the branch that will receive the chosen values, for example Main.
merge-choices = Your choices apply to { $target } when you merge. If you leave a conflict unresolved, the merged design uses the value shown here. You can change it later in { history-open }.

# Hint when reviewing outstanding items on one branch. No confirmation follows.
# $branch: the open branch that will change, for example Main.
merge-choices-now = Each choice updates { $branch } immediately.

# Sentence below the name of a part placed in an assembly, before a merge. One branch placed the
# part while the other deleted it, so after the merge its row in the assembly has nothing to show.
# $part: the name of the deleted part or assembly, for example Peg.
# $branch: the branch it was deleted on, for example Main.
merge-placed-deleted = { $part } was deleted on { $branch }, so this placement shows nothing.

# Sentence below the name of a view of a drawing, before a merge. One branch made the view while the
# other deleted what it shows, so after the merge the view is empty.
# $source: the name of the deleted part or assembly, for example Peg.
# $branch: the branch it was deleted on, for example Main.
merge-view-deleted = { $source } was deleted on { $branch }, so this view shows nothing.

# Name above that sentence when the drawing has several sheets, to find the view.
# $view: the name of the view, for example Front.
# $sheet: the name of its sheet, for example "Sheet 2".
merge-view-on-sheet = { $view } on { $sheet }

# Sentence in place of one for each view when many views of one drawing are empty after a merge, all
# for the same reason.
# $count (number): how many views, at least 4, for example 6.
# $source: the name of the deleted part or assembly they show, for example Peg.
# $branch: the branch it was deleted on, for example Main.
merge-views-deleted = { $count ->
   *[other] { $count } views show nothing, since { $source } was deleted on { $branch }.
}

# Sentence like the one before, when the views show several parts or assemblies that were deleted.
# $count (number): how many views, at least 4, for example 6.
# $branch: the branch they were deleted on, for example Main.
merge-views-deleted-several = { $count ->
   *[other] { $count } views show nothing, since what they show was deleted on { $branch }.
}

## The model visible behind the dialog

# Label on the model before applying the proposed merge.
# $branch: the open branch receiving the changes, for example Main.
merge-before = { $branch } before merge

# Label on the model showing the proposed result.
merge-preview = Result preview

# Label while the first model is being built.
# $state: a branch name or the label of the preview, for example Tall.
merge-building = { $state } · Building

# Label when the first model could not be built.
# $state: a branch name or the label of the preview, for example Tall.
merge-build-failed = { $state } · did not build

# Label while the previous model remains visible during a build.
# $visible: the model still on screen, for example Tall.
# $state: the requested model, for example Result preview.
merge-building-next = { $visible } · Building { $state }

# Label when the previous model remains visible after a failed build.
# $visible: the model still on screen, for example Tall.
# $state: the requested model, for example Result preview.
merge-next-failed = { $visible } · { $state } did not build

# Label when the selected object is missing from the proposed merge.
# $object: the selected step or part, for example Fillet 2.
merge-missing-result = { $object } doesn't exist in the result

# Label when the selected object is missing from the branch shown.
# $object: the selected step or part, for example Fillet 2.
# $branch: the branch being shown, for example Tall.
merge-missing = { $object } doesn't exist in { $branch }

# Label when the selected object is missing before the merge.
# $object: the selected step or part, for example Fillet 2.
# $branch: the branch receiving the changes, for example Main.
merge-missing-before = { $object } doesn't exist in { $branch } before merge

# Sentence on the empty view when the proposed merge lacks the document.
# $document: the document being reviewed, for example Table.
merge-absent-result = { $document } doesn't exist in the result.

# Sentence on the empty view when the branch shown lacks the document.
# $document: the document being reviewed, for example Table.
# $branch: the branch being shown, for example Tall.
merge-absent = { $document } doesn't exist in { $branch }.

# Sentence on the empty view when the document was absent before the merge.
# $document: the document being reviewed, for example Table.
# $branch: the branch receiving the changes, for example Main.
merge-absent-before = { $document } doesn't exist in { $branch } before merge.

## Progress and counts

# Error above the footer when the open branch's items could not be listed.
merge-list-failed = Could not load the items for review.

# Error above the footer when preparing a merge failed.
merge-failed = Could not preview the merge. Nothing was merged.

# State while finding outstanding items on the open branch.
merge-listing = Loading items…

# State while preparing a preview of the merge.
merge-working = Preparing merge preview…

# State above the footer while checking models for problems.
# $checked (number): models already checked, for example 2.
# $total (number): all models to check, for example 5.
merge-checking = Checking models ({ $checked } of { $total }).

# Notice when some models could not be checked.
# $names: names of the models that failed to build, for example Table, Lamp.
# $count (number): how many models failed to build, for example 2.
merge-unbuilt = { $count ->
    [one] { $names } did not build, so problems in it may be missing here.
   *[other] { $names } did not build, so problems in them may be missing here.
}

# State after settling the last outstanding difference on the open branch.
merge-done = No items left to review.

# State when the merge needs no attention.
merge-empty = No items to review.

# State while model checks are still running and have found no items yet.
merge-empty-so-far = No items to review so far.

# Label for the number of outstanding differences in History.
# $count (number): outstanding items, for example 3.
merge-items = { $count ->
    [one] { $count } item
   *[other] { $count } items
}

# Hint above Close when some outstanding items are out of view on a phone.
# $count (number): items left on the open branch, for example 3.
merge-left = { $count ->
    [one] { $count } item left to review.
   *[other] { $count } items left to review.
}

# Hint above the merge buttons when some items are out of view on a phone.
# $total (number): all items, including warnings, for example 3.
# $left (number): items still awaiting a choice, for example 1.
merge-count = { $total ->
    [one] { $total } item
   *[other] { $total } items
}{ $left ->
    [0] .
    [one] , { $left } choice open.
   *[other] , { $left } choices open.
}

## Changes and recovery

# Label identifying the setting affected by a choice.
# $field: the name of the setting, for example Depth.
# $object: the object that owns it, for example Extrude 1.
merge-field = { $field } of { $object }

# Notice when a change to the destination updated the preview.
# $target: the branch receiving the merge, for example Main.
merge-changed = { $target } changed. Check the new result before merging.

# Notice when a choice no longer applies after another change.
# $field: the setting the user chose, for example Depth of Extrude 1.
merge-dropped = Your choice for { $field } no longer applies.

# Hint on a disabled merge action in History.
# $source: the branch being previewed, for example Tall.
# $target: the open branch, for example Main.
merge-up-to-date = { $target } already has all changes from { $source }.

# Notice after Escape when the preview holds choices.
merge-discard = Press { common-cancel } to discard your choices.

# Notice when deletion of the source interrupts a merge review.
# $source: the branch that was deleted, for example Tall.
# $target: the branch that would have received the changes, for example Main.
merge-deleted = { $source } was deleted. The review closed without merging into { $target }.

# Notice after a merge. Undo on the Projects page reverses the merge itself.
# $source: the branch whose changes were taken, for example Tall.
# $target: the branch that received the changes, for example Main.
# $count (number): field conflicts left unresolved by this merge, for example 1.
merge-merged = { $count ->
    [0] Merged { $source } into { $target }. Undo the merge on the Projects page.
    [one] Merged { $source } into { $target }. Resolve { $count } conflict in { history-open }. Undo the merge on the Projects page.
   *[other] Merged { $source } into { $target }. Resolve { $count } conflicts in { history-open }. Undo the merge on the Projects page.
}

# Notice after a choice in the review of outstanding items.
# $field: the setting that was chosen, for example Offset of Datum 1.
# $document: the document whose Undo reverses this choice, for example Bracket. For a material, which no document holds, the one on screen.
merge-settled = Applied your choice for { $field }. Undo it in { $document }.

# Notice after a choice in a part modeled inside an assembly.
# $field: the setting that was chosen, for example Offset of Datum 1.
# $part: the inline part where Undo reverses this choice, for example Leg.
# $assembly: the assembly that contains the part, for example Table.
merge-settled-inline = Applied your choice for { $field }. Undo it in { $part } (in { $assembly }).

## A material one branch deleted while the other branch worked with it

# Notice in a merge review. The other branch gave the material to bodies. They keep it, and lists show it with the word deleted behind its name.
# $material: the name of the material, for example PLA.
# $branch: the branch that deleted it, for example Main.
# $other: the other branch, for example Tall.
# $count (number): how many bodies got it, for example 2.
merge-material-in-use = { $count ->
    [one] { $material } was deleted on { $branch } and given to a body on { $other }. The body keeps it as { $material } (deleted).
   *[other] { $material } was deleted on { $branch } and given to { $count } bodies on { $other }. The bodies keep it as { $material } (deleted).
}

# Notice in a merge review. The other branch changed the material, for example its density.
# $material: the name of the material, for example PLA.
# $branch: the branch that deleted it, for example Main.
# $other: the other branch, for example Tall.
merge-material-changed = { $material } was deleted on { $branch } and changed on { $other }. It stays deleted.

# Notice in a merge review. The other branch added the same built in material to the project.
# $material: the name of the material, for example PLA.
# $branch: the branch that deleted it, for example Main.
# $other: the other branch, for example Tall.
merge-material-added = { $material } was deleted on { $branch } and added on { $other }. It stays deleted.

# Notice in a merge review. The other branch added the same built in material to the project later, so the lists show it.
# $material: the name of the material, for example PLA.
# $branch: the branch that deleted it, for example Main.
# $other: the other branch, for example Tall.
merge-material-back = { $material } was deleted on { $branch } and added on { $other }. The result has it.

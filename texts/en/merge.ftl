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
   *[other] Merge, { $count } left open
}

# Button to run the same review again after an error.
merge-retry = Try again

# Heading for changes to folders rather than individual documents.
merge-folders = Folders

# Button to settle a difference by keeping a value entered since the merge.
# $value: the current value with its unit, for example 760 mm.
merge-keep = Keep { $value }

# Button to keep the current setting when it has no short name, such as a saved view.
# $branch: the open branch with that setting, for example Main.
merge-keep-current = Keep what { $branch } has now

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
merge-list-failed = Listing the items failed.

# Error above the footer when preparing a merge failed.
merge-failed = Working out the merge failed. Nothing was changed.

# State while finding outstanding items on the open branch.
merge-listing = Listing the items…

# State while preparing a preview of the merge.
merge-working = Working out the merge…

# State above the footer while checking models for problems.
# $checked (number): models already checked, for example 2.
# $total (number): all models to check, for example 5.
merge-checking = Checking the models, { $checked } of { $total }.

# Notice when some models could not be checked.
# $names: names of the models that failed to build, for example Table, Lamp.
# $count (number): how many models failed to build, for example 2.
merge-unbuilt = { $count ->
    [one] { $names } did not build, so problems in it may be missing here.
   *[other] { $names } did not build, so problems in them may be missing here.
}

# State after settling the last outstanding difference on the open branch.
merge-done = Nothing is left to review.

# State when the merge needs no attention.
merge-empty = Nothing needs a look.

# State while model checks are still running and have found no items yet.
merge-empty-so-far = Nothing to look at so far.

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
    [one] { $total } thing to look at
   *[other] { $total } things to look at
}{ $left ->
    [0] .
    [one] , { $left } waits for a choice.
   *[other] , { $left } wait for a choice.
}

## Changes and recovery

# Label identifying the setting affected by a choice.
# $field: the name of the setting, for example Depth.
# $object: the object that owns it, for example Extrude 1.
merge-field = { $field } of { $object }

# Notice when a change to the destination updated the preview.
# $target: the branch receiving the merge, for example Main.
merge-changed = { $target } changed, review the result again.

# Notice when a choice no longer applies after another change.
# $field: the setting the user chose, for example Depth of Extrude 1.
merge-dropped = The choice for { $field } was given back.

# Hint on a disabled merge action in History.
# $source: the branch being previewed, for example Tall.
# $target: the open branch, for example Main.
merge-up-to-date = { $source } has no changes { $target } doesn't have.

# Notice after Escape when the preview holds choices.
merge-discard = Press { common-cancel } to discard the choices.

# Notice when deletion of the source interrupts a merge review.
# $source: the branch that was deleted, for example Tall.
merge-deleted = { $source } was deleted, so its review closed. Nothing was merged.

# Notice after a merge. Undo on the Projects page reverses the merge itself.
# $source: the branch whose changes were taken, for example Tall.
# $target: the branch that received the changes, for example Main.
# $count (number): items left to decide in History, for example 1.
merge-merged = { $count ->
    [0] Merged { $source } into { $target }. Undo it on the Projects page.
    [one] Merged { $source } into { $target }. { $count } item left to review in History. Undo it on the Projects page.
   *[other] Merged { $source } into { $target }. { $count } items left to review in History. Undo it on the Projects page.
}

# Notice after a choice in the review of outstanding items.
# $field: the setting that was chosen, for example Offset of Datum 1.
# $document: the document whose Undo reverses this choice, for example Bracket.
merge-settled = { $field } is settled. Undo it in { $document }.

# Notice after a choice in a part modeled inside an assembly.
# $field: the setting that was chosen, for example Offset of Datum 1.
# $part: the inline part where Undo reverses this choice, for example Leg.
# $assembly: the assembly that contains the part, for example Table.
merge-settled-inline = { $field } is settled. Undo it in { $part } (in { $assembly }).

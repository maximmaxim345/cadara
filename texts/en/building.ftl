### The notice at the bottom while the model of a document is built, which can take seconds or minutes.
### Its first line reads "Building Shell 1, 4 s" beside the button "Stop". A step is one operation in
### the history of a part, such as an extrusion. More texts of the notice follow.

## What a press on "Stop" does, on the line below

# Hint while a step is built. "It" is the step that is built.
building-stop-step = Stop leaves this step out until it or a step before it changes.

# Hint while no single step is built, as when the finished model is made ready to be drawn.
building-stop-change = Stop shows the model from before this change.

# Hint in the same case while the first model of the document is built, so the view shows nothing
# yet. "Change" is the next edit of the document.
building-stop-first = Stop leaves the view empty until the next change.

# Hint in History, where the user looks at an earlier state of the document. A point is one change on
# its timeline, and the one shown before stays in the view.
building-stop-point = Stop keeps the point on screen.

# Hint while the user looks through the changes of a merge, before it is made.
building-stop-merge = Stop keeps the model on screen.

## After a crash while building the model

# Notice above the model when the app left out steps it was building when it closed.
# $steps: one or more step names, for example Shell 1 and Fillet 2.
building-closed = Hinagata closed while building { $steps }.

# Button beside the notice to retry all the steps that were left out.
building-again = Build again

# Hint below the notice when one step was left out.
building-left-out-one = It is left out. You can also edit, suppress or delete it.

# Hint below the notice when several steps were left out.
building-left-out-many = They are left out. You can also edit, suppress or delete them.

# Notice in read-only History, where the steps cannot be retried.
# $steps: one or more step names, for example Shell 1 and Fillet 2.
# $count (number): how many steps were left out, for example 2.
building-history-left-out = { $count ->
    [one] Hinagata closed while building { $steps }. It is left out.
   *[other] Hinagata closed while building { $steps }. They are left out.
}

## When the web app has to be loaded again

# Notice at the bottom of the page in the browser, when the app can't start a helper that builds,
# exports or checks models beside the page. It goes on working, but holds up the page meanwhile.
# About four lines on a phone.
building-reload-page = Some work no longer runs in the background, so this page may stand still for a while. Your projects are saved. Reload the page to fix this.

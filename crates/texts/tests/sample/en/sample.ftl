# Button that closes a box. One word.
sample-close = Close

# Question before a project is deleted.
# $project: the name of the project, for example "Desk lamp".
# $count (number): how many documents are in it, for example 3.
sample-delete = { $count ->
    [0] Delete the project { $project }?
    [one] Delete the project { $project } and the document inside it?
   *[other] Delete the project { $project } and the { $count } documents inside it?
}

# Sentence that names the button above.
sample-names-a-button = Press [{ sample-close }] to go on.

# Tip on a face, where little room is.
sample-click = Click a face, or press Enter
    .touch = Tap a face, or tap Done on the keyboard

# Tip on a tool, with its name as a heading.
sample-tool = Rounds an edge.
    .title = Fillet

# Label of a row that no translation has.
sample-only-english = Not translated

# Sentence whose translation asks for a gap that doesn't exist.
# $name: the name of a part, for example "Leg".
sample-wrong-gap = { $name } is hidden.

# Sentence whose translation chooses by a name.
# $name: the name of a part, for example "Leg".
sample-chooses-by-name = { $name } is shown.

# Sentence whose translation leaves out the name.
# $name: the name of a part, for example "Leg".
sample-leaves-out = { $name } was moved.

# Tip whose translation has no words for a finger.
sample-no-touch = Click it
    .touch = Tap it

# Label whose translation is no Fluent.
sample-broken = Broken

# Label whose translation uses a function.
sample-function = Date

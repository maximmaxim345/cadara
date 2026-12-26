### The Projects page, which shows all projects of the user (docs/specs/projects.md). A project is a
### folder with documents, a document is a Part, an Assembly or a Drawing, and a collection is a
### group of projects.

# Button at the top of the Projects page, the one people press most. It makes a project and opens an
# empty part in it to draw in. A part is one thing to make, such as a bracket. Two or three short
# words after the plus.
projects-new-part = + New part

# Button in the middle of the Projects page while there are no projects, beside the button New
# project. It does the same as the button "+ New part". Two or three short words.
projects-empty-new-part = New part

# Heading of the small box over the page that asks before something is deleted. One word.
projects-delete-heading = Delete

# Button that deletes what the question above it names, beside the button Cancel. One word.
projects-delete = Delete

# Question in a small box over the page, before a project is deleted on a computer. Below it are the
# buttons Cancel and Delete. "The Trash" is the one of the system.
# $project: the name of the project, for example "Desk lamp".
# $count (number): how many documents are in the project, for example 3.
projects-delete-project = { $count ->
    [0] Delete the project { $project }? It moves to the Trash.
    [one] Delete the project { $project } and the document inside it? It moves to the Trash.
   *[other] Delete the project { $project } and the { $count } documents inside it? It moves to the Trash.
}

# Question in a small box over the page, before a project is deleted in the browser, which has no
# Trash. Below it are the buttons Cancel and Delete.
# $project: the name of the project, for example "Desk lamp".
# $count (number): how many documents are in the project, for example 3.
projects-delete-project-for-good = { $count ->
    [0] Delete the project { $project }? This can't be undone.
    [one] Delete the project { $project } and the document inside it? This can't be undone.
   *[other] Delete the project { $project } and the { $count } documents inside it? This can't be undone.
}

# Question in a small box over the page, before a collection is deleted on a computer. Below it are
# the buttons Cancel and Delete. "The Trash" is the one of the system.
# $collection: the name of the collection, for example "Workshop".
# $count (number): how many projects are in the collection, for example 3.
projects-delete-collection = { $count ->
    [0] Delete the collection { $collection }? It moves to the Trash.
    [one] Delete the collection { $collection } and the project inside it? The collection and its projects move to the Trash.
   *[other] Delete the collection { $collection } and the { $count } projects inside it? The collection and its projects move to the Trash.
}

# Question in a small box over the page, before a collection is deleted in the browser, which has no
# Trash. Below it are the buttons Cancel and Delete.
# $collection: the name of the collection, for example "Workshop".
# $count (number): how many projects are in the collection, for example 3.
projects-delete-collection-for-good = { $count ->
    [0] Delete the collection { $collection }? This can't be undone.
    [one] Delete the collection { $collection } and the project inside it? This can't be undone.
   *[other] Delete the collection { $collection } and the { $count } projects inside it? This can't be undone.
}

### What the app says about moving a row of the Design tree in the app for designing 3D parts. The
### tree lists the steps that make a part, such as Sketch 1 and Extrude 1, from the first to the last.
### Steps can stand in folders with a name. The user drags a row to put a step or a folder somewhere
### else in the list.

# Notice above the bar at the bottom of the window, after a folder was dropped into another folder of
# the Design tree. The rows stay where they were.
tree-folder-in-folder = A folder can't go inside another folder.

# Notice above the bar at the bottom of the window, after a row was dropped where a step would come
# before one it is made from. The rows stay where they were.
# $later: the name of the step that uses the other one, for example Extrude 1.
# $earlier: the name of the step it uses, for example Sketch 1.
tree-uses-earlier = { $later } uses { $earlier }, so it must stay after it.

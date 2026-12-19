# Ray traced view

In a Part or Assembly, open **View** under the view cube and choose
**Ray traced**. On a short screen, scroll the menu to reach it.
The first image shows the current camera and model. Move
the camera or keep editing as usual. Once the view holds still, reflections
and soft shadows get cleaner over the next frames. Refinement stops on its
own. Choose **Modeling** to return to the ordinary shaded view.

## What changes in the view

- **Studio floor** starts on. A neutral backdrop and a floor under the
  lowest point of the shown mesh catch the model's shadow. Polished
  surfaces can reflect the floor. Turn it off to keep the lights and
  reflections against the plain modeling background.
- **Edges and grid** starts off. Turn it on to draw the model's ordinary
  edges and the ground grid over the shaded image. Selected and hovered
  geometry, section hatching, dimensions, handles, previews and the view
  cube remain visible with either choice.
- **Preview finish** starts at Satin. Choose Aluminium, Brass or Blue
  plastic to preview another finish. Each body with a material in the
  scene uses its own finish. All other bodies and loose faces share
  the preview finish.
- While sketching, the floor and backdrop disappear. The model's edges,
  the sketch plane and the dimmed view work as in Modeling. Leaving the
  sketch restores the tab's choices.

Each new tab starts in Modeling. Switching between tabs or returning to
Modeling keeps that tab's choices until it closes. Choosing Ray traced
again after Modeling traces at once while the model is unchanged. These
controls change only the view. They leave the project, Undo, thumbnails,
measurements and exported geometry alone.

## Editing and availability

The camera, projection, clipping, visible triangles and the surface
normals that shade them are the same in both views. Orbiting under the
model reveals its underside. The floor
never hides a face, enters a selection, provides a snap or changes Fit.
A click on a shadow behaves like a click on empty space. The regular
modeling view stays usable while new geometry is prepared. A model change
must never leave the old model's lighting on a new mesh. While an edit
builds, the traced image of the model on screen stays and keeps refining.
It changes once the new model lands.

With no faces to show, as in an empty Part or Assembly, with every part
hidden or with only sketches and datums, Ray traced still traces. The
studio backdrop fills the view, or the plain modeling background with
Studio floor off, under the usual overlays, and refinement stops at
once. The first face that shows traces like any model change, and hiding
the last one returns to the empty view.

Ray tracing needs a compatible compute device using Metal, Vulkan or
Direct3D 12 on desktop, or WebGPU in the browser. OpenGL and WebGL keep
the modeling view.
When the device lacks support, the View menu disables Ray traced. If a
view exceeds the device's limits, Modeling stays visible and the menu
explains that the view is too large to trace. Reducing the view size or
hiding parts can bring the traced image back. When the device on the
desktop has no memory left for the traced view, Modeling stays visible
with the same note, and resizing the window or choosing Ray traced again
tries once more.

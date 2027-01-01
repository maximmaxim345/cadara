#pragma once
#include <IMeshTools_Parameters.hxx>
#include <TopoDS_Shape.hxx>

// Meshes `shape` as `BRepMesh_IncrementalMesh` does until it would make too many triangles.
//
// The kernel makes triangles of about equal sides, so a face that curves tightly one way and runs far the
// other takes millions. When all curved faces together take more than a bound, those that need the most get
// rows of points instead, each way as far apart as the face curves that way. When the rows take too many as
// well, these faces get a larger deflection. An edge with too many points gets a larger one too.
void mesh_bounded(const TopoDS_Shape &shape, const IMeshTools_Parameters &parameters);

// About how many triangles a shape takes.
struct PlannedMesh {
  double all = 0.0;
  // The memory the largest faces take, which are meshed at the same time.
  double gigabytes = 0.0;
  // Whether most of them lie on faces that cover little of the box around them, so that `all` can be far off.
  bool guessed = false;
};

// Meshes `shape` like `mesh_bounded` from a higher bound on, but never coarser than `parameters` say.
// Makes no triangles when they are more than `most`. A shape with so many points around a flat face that
// they alone take gigabytes counts as more than any number.
PlannedMesh mesh_exact(const TopoDS_Shape &shape, const IMeshTools_Parameters &parameters, double most);

// Whether `mesh_bounded` meshed a face that `shape` holds other than the kernel does, in any run.
bool holds_bounded(const TopoDS_Shape &shape);

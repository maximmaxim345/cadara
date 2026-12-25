#pragma once
#include <TopoDS_Shape.hxx>

namespace occara::shape {

// Rebuilds the edges of `result`, a fillet of `before`, that wind around a cylinder they only touch at its seam.
void unwind_corner_edges(const TopoDS_Shape &before, const TopoDS_Shape &result);

} // namespace occara::shape

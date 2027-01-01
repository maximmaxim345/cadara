#pragma once
#include "shape.hpp"

namespace occara::shape {

// A copy of `solid` that the kernel hollows the same way every time.
//
// `BRepOffset_MakeOffset::BuildOffsetByArc` walks a hash map of the faces, edges and corners it offsets, which hashes
// them by their address. So the allocator decides in which order the offset faces are crossed and joined, and with it
// the order of the faces in the result and sometimes whether there is one. The copy puts each of them at an address
// that falls into a bucket chosen by its place in the solid.
//
// `opened` are the faces the hollow is open at, `offset` and `tolerance` those given to `MakeThickSolidByJoin`.
// `order` picks one of the orders the kernel can take them in, 0 that of the solid.
// `most_probes` bounds the addresses it looks at. Shapes without a fitting one by then lie anywhere in the copy, which
// the kernel hollows as well, but in an order of its own.
TopologyCopy steady_copy(const TopoDS_Shape &solid, const NCollection_List<TopoDS_Shape> &opened, double offset,
                         double tolerance, unsigned order, size_t most_probes);

} // namespace occara::shape

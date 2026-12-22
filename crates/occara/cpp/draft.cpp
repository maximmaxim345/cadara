#include "draft.hpp"
#include "failure.hpp"
#include <BRep_Builder.hxx>
#include <BRepAdaptor_Curve2d.hxx>
#include <BRepTools.hxx>
#include <BRep_Tool.hxx>
#include <ChFi3d.hxx>
#include <Draft_ErrorStatus.hxx>
#include <Draft_Modification.hxx>
#include <Geom2dInt_GInter.hxx>
#include <NCollection_IndexedDataMap.hxx>
#include <Standard_ConstructionError.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <TopoDS_Iterator.hxx>
#include <gp_Pln.hxx>
#include <vector>

namespace occara::shape {

namespace {
struct SmoothEdge {
  TopoDS_Edge edge;
  TopoDS_Face first;
  TopoDS_Face second;
};

// The edges joining two faces smoothly that don't carry the mark for it.
std::vector<SmoothEdge> unmarked_smooth_edges(const TopoDS_Shape &shape) {
  NCollection_IndexedDataMap<TopoDS_Shape, NCollection_List<TopoDS_Shape>, TopTools_ShapeMapHasher> faces;
  TopExp::MapShapesAndAncestors(shape, TopAbs_EDGE, TopAbs_FACE, faces);
  std::vector<SmoothEdge> unmarked;
  for (int i = 1; i <= faces.Extent(); ++i) {
    const NCollection_List<TopoDS_Shape> &owners = faces(i);
    if (owners.Extent() != 2) {
      continue;
    }
    const TopoDS_Edge &edge = TopoDS::Edge(faces.FindKey(i));
    const TopoDS_Face &first = TopoDS::Face(owners.First());
    const TopoDS_Face &second = TopoDS::Face(owners.Last());
    if (first.IsSame(second) || BRep_Tool::Degenerated(edge)) {
      continue;
    }
    if (BRep_Tool::Continuity(edge, first, second) < GeomAbs_G1 &&
        ChFi3d::IsTangentFaces(edge, first, second)) {
      unmarked.push_back({edge, first, second});
    }
  }
  return unmarked;
}

std::vector<TopoDS_Edge> seams(const TopoDS_Shape &wire, const TopoDS_Face &face) {
  std::vector<TopoDS_Edge> found;
  for (TopoDS_Iterator edges(wire); edges.More(); edges.Next()) {
    const TopoDS_Edge &edge = TopoDS::Edge(edges.Value());
    if (BRepTools::IsReallyClosed(edge, face)) {
      found.push_back(edge);
    }
  }
  return found;
}

// Whether a loop of a face of `shape` crosses the seam of the face, which another loop holds.
bool loop_crosses_seam(const TopoDS_Shape &shape) {
  constexpr double TOLERANCE = 1e-7;
  for (TopExp_Explorer faces(shape, TopAbs_FACE); faces.More(); faces.Next()) {
    const TopoDS_Face &face = TopoDS::Face(faces.Current());
    if (face.NbChildren() < 2) {
      continue;
    }
    for (TopoDS_Iterator holder(face); holder.More(); holder.Next()) {
      for (const TopoDS_Edge &seam : seams(holder.Value(), face)) {
        const BRepAdaptor_Curve2d sides[] = {{seam, face}, {TopoDS::Edge(seam.Reversed()), face}};
        for (TopoDS_Iterator loop(face); loop.More(); loop.Next()) {
          if (loop.Value().IsSame(holder.Value())) {
            continue;
          }
          for (TopoDS_Iterator edges(loop.Value()); edges.More(); edges.Next()) {
            const BRepAdaptor_Curve2d edge(TopoDS::Edge(edges.Value()), face);
            for (const BRepAdaptor_Curve2d &side : sides) {
              const Geom2dInt_GInter crossing(side, edge, TOLERANCE, TOLERANCE);
              if (crossing.IsDone() && !crossing.IsEmpty()) {
                return true;
              }
            }
          }
        }
      }
    }
  }
  return false;
}

// Of the two rims a round hole leaves in a round wall the kernel takes the one at the seam of the
// wall for both, and `BRepOffsetAPI_DraftAngle` reads past the end of a list splitting the seam there.
class DraftMaker : public BRepOffsetAPI_DraftAngle {
public:
  using BRepOffsetAPI_DraftAngle::BRepOffsetAPI_DraftAngle;

  void Build(const Message_ProgressRange &range = Message_ProgressRange()) override {
    const occ::handle<Draft_Modification> tilt = occ::down_cast<Draft_Modification>(myModification);
    tilt->Perform();
    if (!tilt->IsDone()) {
      NotDone();
      return;
    }
    DoModif(myInitialShape);
    if (loop_crosses_seam(myShape)) {
      throw StdFail_NotDone("The kernel moved a hole onto the seam of a tilted face");
    }
    BRepOffsetAPI_DraftAngle::Build(range);
  }
};
} // namespace

FaceDraft FaceDraft::create(const Shape &solid, const ShapeList &faces,
                            const geom::Direction &pull, double angle,
                            const geom::Point &neutral) {
  FaceDraft draft;
  TopExp::MapShapes(solid.shape, draft.subshapes);
  const std::vector<SmoothEdge> unmarked = unmarked_smooth_edges(solid.shape);
  if (!unmarked.empty()) {
    // The marks lie on the edges, which other shapes share, so they go on a copy.
    draft.marked = std::make_shared<BRepBuilderAPI_Copy>(solid.shape, false, false);
    if (!draft.marked->IsDone()) {
      throw_not_done(*draft.marked);
    }
    BRep_Builder builder;
    for (const SmoothEdge &smooth : unmarked) {
      builder.Continuity(TopoDS::Edge(draft.input(smooth.edge)),
                         TopoDS::Face(draft.input(smooth.first)),
                         TopoDS::Face(draft.input(smooth.second)), GeomAbs_G1);
    }
  }
  draft.maker = std::make_shared<DraftMaker>(draft.input(solid.shape));
  const gp_Pln plane(neutral.point, pull.direction);
  int32_t place = 0;
  for (const Shape &face : faces.shapes) {
    if (!draft.subshapes.Contains(face.shape)) {
      throw Standard_ConstructionError("A face to tilt is not part of the solid");
    }
    // A face may be reversed against its place in the solid, whose side the kernel reads itself.
    const TopoDS_Shape &own = draft.subshapes(draft.subshapes.FindIndex(face.shape));
    draft.maker->Add(TopoDS::Face(draft.input(own)), pull.direction, angle, plane);
    if (draft.stopped()) {
      draft.stopped_on = place;
      return draft;
    }
    ++place;
  }
  draft.maker->Build();
  if (!draft.maker->IsDone()) {
    if (!draft.stopped()) {
      throw_not_done(*draft.maker);
    }
    return draft;
  }
  draft.result = draft.maker->Shape();
  if (draft.result.IsNull()) {
    throw StdFail_NotDone("The kernel tilted the faces into no shape");
  }
  return draft;
}

Shape FaceDraft::shape() const { return Shape{result}; }

TopoDS_Shape FaceDraft::input(const TopoDS_Shape &sub) const {
  return marked ? marked->ModifiedShape(sub) : sub;
}

// Whether the maker gave up, keeping where.
bool FaceDraft::stopped() {
  if (maker->AddDone()) {
    return false;
  }
  switch (maker->Status()) {
  case Draft_EdgeRecomputation:
    status = DraftStatus::Edge;
    break;
  case Draft_VertexRecomputation:
    status = DraftStatus::Vertex;
    break;
  default:
    status = DraftStatus::Face;
  }
  const TopoDS_Shape stopped_at = maker->ProblematicShape();
  for (int i = 1; i <= subshapes.Extent(); ++i) {
    if (input(subshapes(i)).IsSame(stopped_at)) {
      problem = subshapes(i);
      break;
    }
  }
  return true;
}

Shape FaceDraft::image(const Shape &sub) const {
  if (result.IsNull() || !subshapes.Contains(sub.shape)) {
    return Shape{TopoDS_Shape()};
  }
  return Shape{maker->ModifiedShape(input(sub.shape))};
}

} // namespace occara::shape

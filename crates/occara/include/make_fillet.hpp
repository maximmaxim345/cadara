#pragma once
#include <BRepBuilderAPI_MakeShape.hxx>
#include <ChFi3d_FilBuilder.hxx>
#include <NCollection_Map.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <TopoDS_Edge.hxx>
#include <TopoDS_Vertex.hxx>

namespace occara::shape {

// The kernel's fillet algorithm, which also closes corners where two arcs meet at a very sharp or nearly smooth angle.
class ArcCornerFillet : public ChFi3d_FilBuilder {
public:
  using ChFi3d_FilBuilder::ChFi3d_FilBuilder;

protected:
  void PerformTwoCorner(const int index) override;
};

// BRepFilletAPI_MakeFillet on top of ArcCornerFillet, since the kernel's class keeps its algorithm private.
class MakeFillet : public BRepBuilderAPI_MakeShape {
public:
  explicit MakeFillet(const TopoDS_Shape &shape);

  void Add(double radius, const TopoDS_Edge &edge);
  void Add(const TopoDS_Edge &edge) { builder.Add(edge); }
  void SetRadius(double radius, int contour, const TopoDS_Vertex &vertex) {
    builder.SetRadius(radius, contour, vertex);
  }

  void Build(const Message_ProgressRange &range = Message_ProgressRange()) override;
  const NCollection_List<TopoDS_Shape> &Generated(const TopoDS_Shape &sub) override;
  const NCollection_List<TopoDS_Shape> &Modified(const TopoDS_Shape &sub) override;
  bool IsDeleted(const TopoDS_Shape &sub) override;

  int NbContours() const { return builder.NbElements(); }
  int Contour(const TopoDS_Edge &edge) const { return builder.Contains(edge); }
  bool Closed(int contour) const { return builder.Closed(contour); }
  TopoDS_Vertex FirstVertex(int contour) const { return builder.FirstVertex(contour); }
  TopoDS_Vertex LastVertex(int contour) const { return builder.LastVertex(contour); }
  int NbEdges(int contour) const;
  const TopoDS_Edge &Edge(int contour, int index) const;
  int NbFaultyVertices() const { return builder.NbFaultyVertices(); }
  TopoDS_Vertex FaultyVertex(int index) const { return builder.FaultyVertex(index); }

private:
  ArcCornerFillet builder;
  NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher> result_faces;
};

} // namespace occara::shape

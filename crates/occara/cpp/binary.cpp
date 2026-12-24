// Shapes as bytes: whether triangles follow, the kernel's own form without them,
// then the triangulations of the faces, which the kernel's form streams one
// number at a time, most of the time either way.

#include "shape.hpp"
#include <BRep_Builder.hxx>
#include <BRep_Tool.hxx>
#include <BinTools.hxx>
#include <NCollection_IndexedMap.hxx>
#include <NCollection_Map.hxx>
#include <Poly_PolygonOnTriangulation.hxx>
#include <Poly_Triangulation.hxx>
#include <Poly_TriangulationParameters.hxx>
#include <Standard_Failure.hxx>
#include <TopExp.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <TopoDS.hxx>
#include <cstring>
#include <sstream>

namespace occara::shape {

namespace {
using ShapeMap = NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher>;
using Polygon = occ::handle<Poly_PolygonOnTriangulation>;

// Stands for a face without triangulation, or one that came before elsewhere.
constexpr int NONE = -1;

struct Bytes {
  std::string all;

  template <typename T> void put(const T &value) {
    all.append(reinterpret_cast<const char *>(&value), sizeof(T));
  }
};

struct Reading {
  const char *at;
  size_t left;

  const char *take(size_t count) {
    if (count > left) {
      throw Standard_Failure("The bytes of a shape are cut short.");
    }
    const char *start = at;
    at += count;
    left -= count;
    return start;
  }

  template <typename T> T get() {
    T value;
    std::memcpy(&value, take(sizeof(T)), sizeof(T));
    return value;
  }

  // A count of things that take at least `size` bytes each.
  int count(size_t size) {
    const int count = get<int>();
    if (count < 0 || static_cast<size_t>(count) > left / size) {
      throw Standard_Failure("The bytes of a shape are cut short.");
    }
    return count;
  }
};

ShapeMap subshapes(const TopoDS_Shape &shape, TopAbs_ShapeEnum kind) {
  ShapeMap map;
  TopExp::MapShapes(shape, kind, map);
  return map;
}

void put_polygon(Bytes &bytes, const Polygon &polygon) {
  bytes.put(polygon->NbNodes());
  bytes.put<int>(polygon->HasParameters());
  bytes.put(polygon->Deflection());
  for (int i = 1; i <= polygon->NbNodes(); ++i) {
    bytes.put(polygon->Node(i));
    if (polygon->HasParameters()) {
      bytes.put(polygon->Parameter(i));
    }
  }
}

Polygon get_polygon(Reading &bytes) {
  const int nodes = bytes.count(sizeof(int));
  const bool parameters = bytes.get<int>() != 0;
  Polygon polygon = new Poly_PolygonOnTriangulation(nodes, parameters);
  polygon->Deflection(bytes.get<double>());
  for (int i = 1; i <= nodes; ++i) {
    polygon->SetNode(i, bytes.get<int>());
    if (parameters) {
      polygon->SetParameter(i, bytes.get<double>());
    }
  }
  return polygon;
}

void put_triangulations(Bytes &bytes, const TopoDS_Shape &shape) {
  NCollection_Map<const TopoDS_TShape *> written;
  for (const TopoDS_Shape &face : subshapes(shape, TopAbs_FACE)) {
    TopLoc_Location place;
    const occ::handle<Poly_Triangulation> &triangulation =
        BRep_Tool::Triangulation(TopoDS::Face(face), place);
    if (triangulation.IsNull() || !written.Add(face.TShape().get())) {
      bytes.put(NONE);
      continue;
    }
    bytes.put(triangulation->NbNodes());
    bytes.put(triangulation->NbTriangles());
    bytes.put<int>(triangulation->HasUVNodes());
    bytes.put(triangulation->Deflection());
    const occ::handle<Poly_TriangulationParameters> &made =
        triangulation->Parameters();
    bytes.put<int>(!made.IsNull());
    if (!made.IsNull()) {
      bytes.put(made->Deflection());
      bytes.put(made->Angle());
      bytes.put(made->MinSize());
    }
    for (int i = 1; i <= triangulation->NbNodes(); ++i) {
      bytes.put(triangulation->Node(i));
      if (triangulation->HasUVNodes()) {
        bytes.put(triangulation->UVNode(i));
      }
    }
    for (int i = 1; i <= triangulation->NbTriangles(); ++i) {
      bytes.put(triangulation->Triangle(i));
    }
    for (const TopoDS_Shape &edge : subshapes(face, TopAbs_EDGE)) {
      const auto along = [&](TopAbs_Orientation orientation) {
        return BRep_Tool::PolygonOnTriangulation(
            TopoDS::Edge(edge.Oriented(orientation)), triangulation, place);
      };
      const Polygon forward = along(TopAbs_FORWARD);
      const Polygon reversed = along(TopAbs_REVERSED);
      const int count = forward.IsNull() ? 0 : forward == reversed ? 1 : 2;
      bytes.put(count);
      if (count > 0) {
        put_polygon(bytes, forward);
      }
      // A seam runs along its face twice.
      if (count > 1) {
        put_polygon(bytes, reversed);
      }
    }
  }
}

void get_triangulations(Reading &bytes, const TopoDS_Shape &shape) {
  const BRep_Builder builder;
  for (const TopoDS_Shape &face : subshapes(shape, TopAbs_FACE)) {
    const int nodes = bytes.get<int>();
    if (nodes == NONE) {
      continue;
    }
    const int triangles = bytes.get<int>();
    const bool with_uv = bytes.get<int>() != 0;
    if (nodes < 0 || triangles < 0 ||
        static_cast<size_t>(nodes) > bytes.left / sizeof(gp_Pnt) ||
        static_cast<size_t>(triangles) > bytes.left / sizeof(Poly_Triangle)) {
      throw Standard_Failure("The bytes of a shape are cut short.");
    }
    const occ::handle<Poly_Triangulation> triangulation =
        new Poly_Triangulation(nodes, triangles, with_uv);
    triangulation->Deflection(bytes.get<double>());
    if (bytes.get<int>() != 0) {
      const double deflection = bytes.get<double>();
      const double angle = bytes.get<double>();
      const double min_size = bytes.get<double>();
      triangulation->Parameters(
          new Poly_TriangulationParameters(deflection, angle, min_size));
    }
    for (int i = 1; i <= nodes; ++i) {
      triangulation->SetNode(i, bytes.get<gp_Pnt>());
      if (with_uv) {
        triangulation->SetUVNode(i, bytes.get<gp_Pnt2d>());
      }
    }
    for (int i = 1; i <= triangles; ++i) {
      triangulation->SetTriangle(i, bytes.get<Poly_Triangle>());
    }
    builder.UpdateFace(TopoDS::Face(face), triangulation);
    for (const TopoDS_Shape &edge : subshapes(face, TopAbs_EDGE)) {
      const TopoDS_Edge forward = TopoDS::Edge(edge.Oriented(TopAbs_FORWARD));
      const int count = bytes.get<int>();
      if (count == 1) {
        builder.UpdateEdge(forward, get_polygon(bytes), triangulation,
                           face.Location());
      } else if (count == 2) {
        const Polygon first = get_polygon(bytes);
        builder.UpdateEdge(forward, first, get_polygon(bytes), triangulation,
                           face.Location());
      }
    }
  }
}
} // namespace

std::string Shape::write_binary(bool triangles) const {
  std::ostringstream out(std::ios::binary);
  BinTools::Write(shape, out, false, false, BinTools_FormatVersion_CURRENT);
  Bytes bytes;
  bytes.put(triangles);
  bytes.all += out.str();
  if (triangles) {
    put_triangulations(bytes, shape);
  }
  return std::move(bytes.all);
}

Shape Shape::read_binary(const char *bytes, size_t size) {
  Reading reading{bytes, size};
  const bool triangles = reading.get<char>() != 0;
  std::istringstream in(std::string(reading.at, reading.left),
                        std::ios::binary);
  TopoDS_Shape shape;
  BinTools::Read(shape, in);
  // Where the kernel's form ends, or -1 when it read past the last byte.
  const std::streamoff end = in.tellg();
  if (end < 0) {
    throw Standard_Failure("The bytes of a shape are cut short.");
  }
  reading.take(static_cast<size_t>(end));
  if (triangles) {
    get_triangulations(reading, shape);
  }
  return Shape{shape};
}

} // namespace occara::shape

#include "tangent_loft.hpp"
#include "loft_sides.hpp"
#include "loft_skin.hpp"
#include "section_match.hpp"
#include <BRepGProp.hxx>
#include <BRep_Tool.hxx>
#include <GCPnts_AbscissaPoint.hxx>
#include <GProp_GProps.hxx>
#include <GeomAdaptor_Curve.hxx>
#include <NCollection_Array2.hxx>
#include <StdFail_NotDone.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <algorithm>
#include <cmath>
#include <math_Matrix.hxx>
#include <optional>

namespace occara::shape {

namespace {

using Curves = std::vector<occ::handle<Geom_BSplineCurve>>;

gp_Pnt middle(const TopoDS_Shape &section) {
  if (section.ShapeType() == TopAbs_VERTEX) {
    return BRep_Tool::Pnt(TopoDS::Vertex(section));
  }
  GProp_GProps props;
  BRepGProp::LinearProperties(section, props);
  return props.CentreOfMass();
}

// A curve that stays at `point`, the section a point is and the slope of a free end.
occ::handle<Geom_BSplineCurve> still(const gp_Pnt &point) {
  NCollection_Array1<gp_Pnt> poles(1, 2);
  poles.Init(point);
  NCollection_Array1<double> knots(1, 2);
  knots(1) = 0.0;
  knots(2) = 1.0;
  NCollection_Array1<int> multiplicities(1, 2);
  multiplicities.Init(2);
  return new Geom_BSplineCurve(poles, knots, multiplicities, 1);
}

// How far section `i` lies from the next on average, whatever pieces their outlines are cut into.
double gap(const std::vector<Curves> &sides, size_t i) {
  constexpr int SAMPLES = 32;
  double total = 0.0;
  double around = 0.0;
  for (const Curves &side : sides) {
    const double length = GCPnts_AbscissaPoint::Length(GeomAdaptor_Curve(side[i])) +
                          GCPnts_AbscissaPoint::Length(GeomAdaptor_Curve(side[i + 1]));
    around += length;
    for (int k = 0; k <= SAMPLES; ++k) {
      const double part = static_cast<double>(k) / SAMPLES;
      const double share = (k == 0 || k == SAMPLES ? 0.5 : 1.0) / SAMPLES;
      total += side[i]->Value(part).Distance(side[i + 1]->Value(part)) * length * share;
    }
  }
  if (total <= Precision::Confusion() * around) {
    throw StdFail_NotDone("two sections of the loft lie in the same place");
  }
  return total / around;
}

// The slope at section `i` of the cubic spline through points `gaps` apart is the sum of `shares(i, j)` times
// point `j`, and of the last two columns times the slopes given at its ends. An end without one runs out straight.
math_Matrix slope_shares(const std::vector<double> &gaps, const std::array<bool, 2> &given) {
  const int count = static_cast<int>(gaps.size()) + 1;
  math_Matrix bend(1, count, 1, count, 0.0);
  math_Matrix pull(1, count, 1, count + 2, 0.0);
  for (int i = 1; i <= count; ++i) {
    if ((i == 1 && given[0]) || (i == count && given[1])) {
      bend(i, i) = 1.0;
      pull(i, i == 1 ? count + 1 : count + 2) = 1.0;
      continue;
    }
    if (i > 1) {
      const double back = 1.0 / gaps[i - 2];
      bend(i, i - 1) += back;
      bend(i, i) += 2.0 * back;
      pull(i, i - 1) -= 3.0 * back * back;
      pull(i, i) += 3.0 * back * back;
    }
    if (i < count) {
      const double on = 1.0 / gaps[i - 1];
      bend(i, i + 1) += on;
      bend(i, i) += 2.0 * on;
      pull(i, i) -= 3.0 * on * on;
      pull(i, i + 1) += 3.0 * on * on;
    }
  }
  bend.Invert();
  return bend * pull;
}

SideSurface side_surface(const Strip &strip, const std::vector<double> &gaps, const math_Matrix &shares,
                         const std::array<double, 2> &weights) {
  const int count = static_cast<int>(gaps.size()) + 1;
  const int across = strip.rows.front().Length();
  NCollection_Array2<gp_Pnt> poles(1, across, 1, 2 * count);
  for (int u = 1; u <= across; ++u) {
    for (int i = 0; i < count; ++i) {
      const gp_XYZ at = strip.rows[i](u).XYZ();
      gp_XYZ slope(0.0, 0.0, 0.0);
      for (int j = 0; j < count; ++j) {
        slope += strip.rows[j](u).XYZ() * shares(i + 1, j + 1);
      }
      for (int end = 0; end < 2; ++end) {
        slope += strip.rows[count + end](u).XYZ() * (weights[end] * shares(i + 1, count + 1 + end));
      }
      poles(u, 2 * i + 1) = i == 0 ? gp_Pnt(at) : gp_Pnt(at - slope * (gaps[i - 1] / 3.0));
      poles(u, 2 * i + 2) = i == count - 1 ? gp_Pnt(at) : gp_Pnt(at + slope * (gaps[i] / 3.0));
    }
  }
  NCollection_Array1<double> knots(1, count);
  NCollection_Array1<int> multiplicities(1, count);
  double along = 0.0;
  for (int i = 0; i < count; ++i) {
    knots(i + 1) = along;
    multiplicities(i + 1) = i == 0 || i == count - 1 ? 4 : 2;
    along += i < count - 1 ? gaps[i] : 0.0;
  }
  return new Geom_BSplineSurface(poles, strip.knots, knots, strip.multiplicities, multiplicities, strip.degree, 3);
}

// `value` rounded down to what a dialog shows, with some room to the weight at which a side stands still.
double shown_below(double value) {
  return value >= 0.2 ? std::floor((value - 0.05) * 10.0 + 1e-6) / 10.0 : std::floor(value * 90.0) / 100.0;
}

// The weights to go down to so that `folds` is false again, 0 for an end that can stay as it is. Both are 0 when no
// weight helps.
template <typename Folds> std::array<double, 2> unfolded(const std::array<double, 2> &weights, const Folds &folds) {
  constexpr double LEAST = 0.01;
  const size_t heavier = weights[1] > weights[0] ? 1 : 0;
  using Set = std::array<bool, 2>;
  std::vector<Set> ways{Set{heavier == 0, heavier == 1}};
  if (weights[1 - heavier] > 0.0) {
    ways.push_back(Set{heavier == 1, heavier == 0});
    ways.push_back(Set{true, true});
  }
  for (const Set &lowered : ways) {
    const auto with = [&](double most) {
      std::array<double, 2> lower = weights;
      for (size_t end = 0; end < 2; ++end) {
        lower[end] = lowered[end] ? std::min(most, lower[end]) : lower[end];
      }
      return lower;
    };
    if (folds(with(LEAST))) {
      continue;
    }
    // Up from the least one, as sections of nearly the same size also have weights further up that don't fold.
    const double all = std::max(weights[0], weights[1]);
    double below = LEAST;
    double above = all;
    for (double next = 0.25; next < all; next += std::max(0.25, next / 8.0)) {
      if (folds(with(next))) {
        above = next;
        break;
      }
      below = next;
    }
    while (above - below > 1e-3) {
      const double middle = (above + below) / 2.0;
      (folds(with(middle)) ? above : below) = middle;
    }
    const double most = std::max(shown_below(below), LEAST);
    return {lowered[0] ? most : 0.0, lowered[1] ? most : 0.0};
  }
  return {0.0, 0.0};
}

} // namespace

TangentLoft TangentLoft::through(const ShapeList &sections, const Shape &body, double start_weight, double end_weight,
                                 bool cuts) {
  const size_t count = sections.shapes.size();
  if (count < 2) {
    throw StdFail_NotDone("a loft needs at least two sections");
  }
  const std::array<double, 2> weights{start_weight, end_weight};
  const std::array<size_t, 2> ends{0, count - 1};
  const std::array<size_t, 2> beside{1, count - 2};
  std::vector<TopoDS_Wire> wires;
  std::vector<gp_Pnt> middles;
  // Which of `wires` each section is, none for a point.
  std::vector<std::optional<size_t>> wire_of(count);
  for (size_t i = 0; i < count; ++i) {
    const TopoDS_Shape &section = sections.shapes[i].shape;
    middles.push_back(middle(section));
    if (section.ShapeType() == TopAbs_WIRE) {
      wire_of[i] = wires.size();
      wires.push_back(TopoDS::Wire(section));
    }
  }

  TangentLoft loft;
  std::array<std::optional<SideFaces>, 2> tangent;
  SectionMatch::Ends normals;
  for (size_t end = 0; end < 2; ++end) {
    if (weights[end] <= 0.0 || !wire_of[ends[end]]) {
      continue;
    }
    std::vector<TopoDS_Edge> edges;
    for (TopExp_Explorer edge(wires[*wire_of[ends[end]]], TopAbs_EDGE); edge.More(); edge.Next()) {
      edges.push_back(TopoDS::Edge(edge.Current()));
    }
    const gp_Vec way(middles[ends[end]], middles[beside[end]]);
    tangent[end] = SideFaces::beside(edges, body.shape, way, cuts);
    loft.problems[end] = tangent[end]->problem;
    loft.unclear[end] = tangent[end]->unclear;
    normals[end] = end == 0 ? tangent[end]->out : tangent[end]->out.Reversed();
  }
  const auto stuck = [&] {
    return loft.problems[0] != SideFaces::Problem::None || loft.problems[1] != SideFaces::Problem::None;
  };
  if (stuck()) {
    return loft;
  }

  const SectionMatch match = SectionMatch::between(wires, normals);
  const size_t side_count = match.edges.front().size();
  // The curves of each side, one per section, and then its slopes at the two ends.
  std::vector<Curves> curves(side_count);
  for (size_t side = 0; side < side_count; ++side) {
    for (size_t i = 0; i < count; ++i) {
      curves[side].push_back(wire_of[i] ? section_curve(match.edges[*wire_of[i]][side]) : still(middles[i]));
    }
  }
  std::vector<double> gaps;
  for (size_t i = 0; i + 1 < count; ++i) {
    gaps.push_back(gap(curves, i));
  }
  for (size_t end = 0; end < 2; ++end) {
    Curves slopes(side_count, still(gp::Origin()));
    if (tangent[end]) {
      const size_t wire = *wire_of[ends[end]];
      Curves outline;
      Curves next;
      for (const Curves &side : curves) {
        outline.push_back(side[ends[end]]);
        next.push_back(side[beside[end]]);
      }
      std::vector<TopoDS_Shape> faces(side_count);
      size_t cut = 0;
      for (TopExp_Explorer edge(wires[wire], TopAbs_EDGE); edge.More(); edge.Next(), ++cut) {
        for (const TopoDS_Shape &piece : match.pieces.Find(edge.Current())) {
          for (size_t side = 0; side < side_count; ++side) {
            if (match.edges[wire][side].IsSame(piece)) {
              faces[side] = tangent[end]->faces[cut];
            }
          }
        }
      }
      for (const TopoDS_Shape &face : faces) {
        if (face.IsNull()) {
          throw StdFail_NotDone("a side of the loft follows no edge of its tangent section");
        }
      }
      tangent[end]->faces = faces;
      slopes = tangent[end]->slopes(outline, next, end == 1);
      loft.problems[end] = tangent[end]->problem;
      if (stuck()) {
        return loft;
      }
    }
    for (size_t side = 0; side < side_count; ++side) {
      curves[side].push_back(slopes[side]);
    }
  }

  std::vector<Strip> strips;
  for (const Curves &side : curves) {
    strips.push_back(Strip::of(side));
  }
  const math_Matrix shares = slope_shares(gaps, {tangent[0].has_value(), tangent[1].has_value()});

  const auto folds_with = [&](const std::array<double, 2> &tried) {
    return std::any_of(strips.begin(), strips.end(),
                       [&](const Strip &strip) { return folds(side_surface(strip, gaps, shares, tried)); });
  };
  loft.folded = folds_with(weights);
  if (loft.folded) {
    loft.lighter = unfolded(weights, folds_with);
    return loft;
  }

  std::vector<SideSurface> surfaces;
  for (const Strip &strip : strips) {
    surfaces.push_back(side_surface(strip, gaps, shares, weights));
  }
  const LoftSkin skin = LoftSkin::of(surfaces, {!wire_of[0], !wire_of[count - 1]});
  loft.result = skin.solid;
  loft.caps = {skin.caps[0], skin.caps[1]};
  for (size_t i = 0; i < wires.size(); ++i) {
    for (TopExp_Explorer edge(wires[i], TopAbs_EDGE); edge.More(); edge.Next()) {
      NCollection_List<TopoDS_Shape> through;
      for (const TopoDS_Shape &piece : match.pieces.Find(edge.Current())) {
        for (size_t side = 0; side < side_count; ++side) {
          if (match.edges[i][side].IsSame(piece)) {
            through.Append(skin.sides[side]);
          }
        }
      }
      loft.faces.Bind(edge.Current(), through);
    }
  }
  return loft;
}

ShapeList TangentLoft::generated(const Shape &section_sub) const {
  ShapeList list;
  if (const NCollection_List<TopoDS_Shape> *found = faces.Seek(section_sub.shape)) {
    for (const TopoDS_Shape &face : *found) {
      list.shapes.push_back(Shape{face});
    }
  }
  return list;
}

} // namespace occara::shape

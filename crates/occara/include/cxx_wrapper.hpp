#pragma once
#include "closed_loft.hpp"
#include "draft.hpp"
#include "failure.hpp"
#include "flat_sides.hpp"
#include "geom.hpp"
#include "hidden_lines.hpp"
#include "matching.hpp"
#include "pipe_shell.hpp"
#include "shape.hpp"
#include "step.hpp"
#include "tangent_loft.hpp"
#include <BOPAlgo_ArgumentAnalyzer.hxx>
#include <BRepAlgoAPI_Section.hxx>
#include <BRepBndLib.hxx>
#include <BRepCheck_Analyzer.hxx>
#include <BRepClass3d_SolidClassifier.hxx>
#include <Bnd_Box.hxx>
#include <IntCurvesFace_ShapeIntersector.hxx>
#include <gp_Lin.hxx>
#include <BRepCheck_Shell.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS.hxx>
#include <BRepTopAdaptor_FClass2d.hxx>
#include <Precision.hxx>
#include <Standard_Failure.hxx>
#include <Standard_NullObject.hxx>
#include <Standard_OutOfRange.hxx>
#include <StdFail_NotDone.hxx>
#include <gp_Circ.hxx>
#include <rust/cxx.h>
#include <exception>
#include <memory>
#include <stdexcept>
#include <string>
#include <typeinfo>

// This file provides wrappers that adapt the existing C++ API to work with cxx
// by returning std::unique_ptr instead of values

// Every bridge function declared `Result` runs inside this, so a Standard_Failure or any
// other throw reaches Rust as an error naming the exception's type.
namespace rust {
namespace behavior {
template <typename Try, typename Fail>
static void trycatch(Try &&func, Fail &&fail) noexcept try {
    func();
} catch (const Standard_Failure &failure) {
    fail(occara::describe(failure));
} catch (const std::exception &exception) {
    fail(occara::type_name(typeid(exception)) + ": " + exception.what());
} catch (...) {
    fail("An unknown C++ exception");
}
} // namespace behavior
} // namespace rust

namespace occara {
namespace geom {

// Point wrappers
inline std::unique_ptr<Point> Point_create(double x, double y, double z) {
    return std::make_unique<Point>(Point::create(x, y, z));
}

inline std::unique_ptr<Point> Point_clone(const Point& p) {
    return std::make_unique<Point>(p.clone());
}

inline void Point_get_coordinates(const Point& p, double& x, double& y, double& z) {
    p.get_coordinates(x, y, z);
}

inline double Point_x(const Point& p) { return p.x(); }
inline double Point_y(const Point& p) { return p.y(); }
inline double Point_z(const Point& p) { return p.z(); }

// Point2D wrappers
inline std::unique_ptr<Point2D> Point2D_create(double x, double y) {
    return std::make_unique<Point2D>(Point2D::create(x, y));
}

inline std::unique_ptr<Point2D> Point2D_clone(const Point2D& p) {
    return std::make_unique<Point2D>(p.clone());
}

inline void Point2D_get_coordinates(const Point2D& p, double& x, double& y) {
    p.get_coordinates(x, y);
}

inline double Point2D_x(const Point2D& p) { return p.x(); }
inline double Point2D_y(const Point2D& p) { return p.y(); }

// Vector wrappers
inline std::unique_ptr<Vector> Vector_create(double x, double y, double z) {
    return std::make_unique<Vector>(Vector::create(x, y, z));
}

inline std::unique_ptr<Vector> Vector_clone(const Vector& v) {
    return std::make_unique<Vector>(v.clone());
}

// Direction wrappers
inline std::unique_ptr<Direction> Direction_create(double x, double y, double z) {
    return std::make_unique<Direction>(Direction::create(x, y, z));
}

inline std::unique_ptr<Direction> Direction_clone(const Direction& d) {
    return std::make_unique<Direction>(d.clone());
}

inline void Direction_get_components(const Direction& d, double& x, double& y, double& z) {
    d.get_components(x, y, z);
}

// Direction2D wrappers
inline std::unique_ptr<Direction2D> Direction2D_create(double x, double y) {
    return std::make_unique<Direction2D>(Direction2D::create(x, y));
}

inline std::unique_ptr<Direction2D> Direction2D_clone(const Direction2D& d) {
    return std::make_unique<Direction2D>(d.clone());
}

inline void Direction2D_get_components(const Direction2D& d, double& x, double& y) {
    d.get_components(x, y);
}

// Axis wrappers
inline std::unique_ptr<Axis> Axis_create(const Point& origin, const Direction& direction) {
    return std::make_unique<Axis>(Axis::create(origin, direction));
}

inline std::unique_ptr<Axis> Axis_clone(const Axis& a) {
    return std::make_unique<Axis>(a.clone());
}

inline std::unique_ptr<Point> Axis_location(const Axis& a) {
    return std::make_unique<Point>(a.location());
}

inline std::unique_ptr<Direction> Axis_direction(const Axis& a) {
    return std::make_unique<Direction>(a.direction());
}

// Axis2D wrappers
inline std::unique_ptr<Axis2D> Axis2D_create(const Point2D& origin, const Direction2D& direction) {
    return std::make_unique<Axis2D>(Axis2D::create(origin, direction));
}

inline std::unique_ptr<Axis2D> Axis2D_clone(const Axis2D& a) {
    return std::make_unique<Axis2D>(a.clone());
}

inline std::unique_ptr<Point2D> Axis2D_location(const Axis2D& a) {
    return std::make_unique<Point2D>(a.location());
}

inline std::unique_ptr<Direction2D> Axis2D_direction(const Axis2D& a) {
    return std::make_unique<Direction2D>(a.direction());
}

// PlaneAxis wrappers
inline std::unique_ptr<PlaneAxis> PlaneAxis_create(const Point& origin, const Direction& direction) {
    return std::make_unique<PlaneAxis>(PlaneAxis::create(origin, direction));
}

inline std::unique_ptr<PlaneAxis> PlaneAxis_create_with_x(const Point& origin, const Direction& direction, const Direction& x) {
    return std::make_unique<PlaneAxis>(PlaneAxis::create_with_x(origin, direction, x));
}

inline std::unique_ptr<PlaneAxis> PlaneAxis_clone(const PlaneAxis& a) {
    return std::make_unique<PlaneAxis>(a.clone());
}

inline std::unique_ptr<Point> PlaneAxis_location(const PlaneAxis& a) {
    return std::make_unique<Point>(a.location());
}

inline std::unique_ptr<Direction> PlaneAxis_direction(const PlaneAxis& a) {
    return std::make_unique<Direction>(a.direction());
}

// SpaceAxis wrappers
inline std::unique_ptr<SpaceAxis> SpaceAxis_create(const Point& origin, const Direction& direction) {
    return std::make_unique<SpaceAxis>(SpaceAxis::create(origin, direction));
}

inline std::unique_ptr<SpaceAxis> SpaceAxis_clone(const SpaceAxis& a) {
    return std::make_unique<SpaceAxis>(a.clone());
}

inline std::unique_ptr<Point> SpaceAxis_location(const SpaceAxis& a) {
    return std::make_unique<Point>(a.location());
}

inline std::unique_ptr<Direction> SpaceAxis_direction(const SpaceAxis& a) {
    return std::make_unique<Direction>(a.direction());
}

// TrimmedCurve wrappers
inline std::unique_ptr<TrimmedCurve> TrimmedCurve_arc_of_circle(const Point& p1, const Point& p2, const Point& p3) {
    return std::make_unique<TrimmedCurve>(TrimmedCurve::arc_of_circle(p1, p2, p3));
}

inline std::unique_ptr<TrimmedCurve> TrimmedCurve_line(const Point& p1, const Point& p2) {
    return std::make_unique<TrimmedCurve>(TrimmedCurve::line(p1, p2));
}

inline std::unique_ptr<TrimmedCurve> TrimmedCurve_clone(const TrimmedCurve& c) {
    return std::make_unique<TrimmedCurve>(c.clone());
}

// TrimmedCurve2D wrappers
inline std::unique_ptr<TrimmedCurve2D> TrimmedCurve2D_line(const Point2D& p1, const Point2D& p2) {
    return std::make_unique<TrimmedCurve2D>(TrimmedCurve2D::line(p1, p2));
}

inline std::unique_ptr<TrimmedCurve2D> TrimmedCurve2D_clone(const TrimmedCurve2D& c) {
    return std::make_unique<TrimmedCurve2D>(c.clone());
}

// Curve2D wrappers
inline std::unique_ptr<Curve2D> Curve2D_from_trimmed_curve2d(const TrimmedCurve2D& curve) {
    return std::make_unique<Curve2D>(Curve2D::from_trimmed_curve2d(curve));
}

inline std::unique_ptr<Curve2D> Curve2D_clone(const Curve2D& c) {
    return std::make_unique<Curve2D>(c.clone());
}

inline std::unique_ptr<TrimmedCurve2D> Curve2D_trim(const Curve2D& c, double u1, double u2) {
    return std::make_unique<TrimmedCurve2D>(c.trim(u1, u2));
}

// Ellipse2D wrappers
inline std::unique_ptr<Ellipse2D> Ellipse2D_create(const Axis2D& axis, double major_radius, double minor_radius) {
    return std::make_unique<Ellipse2D>(Ellipse2D::create(axis, major_radius, minor_radius));
}

inline std::unique_ptr<Ellipse2D> Ellipse2D_clone(const Ellipse2D& e) {
    return std::make_unique<Ellipse2D>(e.clone());
}

inline std::unique_ptr<Point2D> Ellipse2D_value(const Ellipse2D& e, double u) {
    return std::make_unique<Point2D>(e.value(u));
}

inline std::unique_ptr<Curve2D> Ellipse2D_curve(const Ellipse2D& e) {
    return std::make_unique<Curve2D>(e.curve());
}

// Plane wrappers
inline std::unique_ptr<Plane> Plane_clone(const Plane& p) {
    return std::make_unique<Plane>(p.clone());
}

inline std::unique_ptr<Point> Plane_location(const Plane& p) {
    return std::make_unique<Point>(p.location());
}

inline std::unique_ptr<Direction> Plane_axis(const Plane& p) {
    return std::make_unique<Direction>(p.axis());
}

inline std::unique_ptr<Direction> Plane_surface_normal(const Plane& p) {
    return std::make_unique<Direction>(p.surface_normal());
}

// Surface wrappers
inline std::unique_ptr<Surface> Surface_from_cylindrical_surface(const CylindricalSurface& surface) {
    return std::make_unique<Surface>(Surface::from_cylindrical_surface(surface));
}

inline std::unique_ptr<Surface> Surface_clone(const Surface& s) {
    return std::make_unique<Surface>(s.clone());
}

inline bool Surface_is_plane(const Surface& s) {
    return s.is_plane();
}

inline std::unique_ptr<Plane> Surface_as_plane(const Surface& s) {
    return std::make_unique<Plane>(s.as_plane());
}

// Transformation wrappers
inline std::unique_ptr<Transformation> Transformation_new() {
    return std::make_unique<Transformation>();
}

inline std::unique_ptr<Transformation> Transformation_clone(const Transformation& t) {
    return std::make_unique<Transformation>(t.clone());
}

inline void Transformation_mirror_plane(Transformation& t, const PlaneAxis& plane) {
    t.mirror_plane(plane);
}

inline void Transformation_translate(Transformation& t, const Vector& vector) {
    t.translate(vector);
}

inline void Transformation_rotate(Transformation& t, const Axis& axis, double angle) {
    t.rotate(axis, angle);
}

inline void Transformation_scale(Transformation& t, const Point& center, double factor) {
    t.scale(center, factor);
}

inline void Transformation_mirror(Transformation& t, const Axis& axis) {
    t.mirror(axis);
}

// CylindricalSurface wrappers
inline std::unique_ptr<CylindricalSurface> CylindricalSurface_create(const PlaneAxis& axis, double radius) {
    return std::make_unique<CylindricalSurface>(CylindricalSurface::create(axis, radius));
}

inline std::unique_ptr<CylindricalSurface> CylindricalSurface_clone(const CylindricalSurface& s) {
    return std::make_unique<CylindricalSurface>(s.clone());
}

} // namespace geom

namespace shape {

// Vertex wrappers
inline std::unique_ptr<Vertex> Vertex_create(const geom::Point& point) {
    return std::make_unique<Vertex>(Vertex::create(point));
}

inline std::unique_ptr<Vertex> Vertex_clone(const Vertex& v) {
    return std::make_unique<Vertex>(v.clone());
}

inline std::unique_ptr<geom::Point> Vertex_point(const Vertex& v) {
    return std::make_unique<geom::Point>(v.point());
}

// Shape wrappers
inline std::unique_ptr<Shape> Shape_clone(const Shape& s) {
    return std::make_unique<Shape>(s.clone());
}

inline std::unique_ptr<Shape> Shape_deep_copy(const Shape& s) {
    return std::make_unique<Shape>(s.deep_copy());
}

inline std::unique_ptr<ShapeState> Shape_state(const Shape& s) {
    return std::make_unique<ShapeState>(ShapeState::create(s));
}

inline void ShapeState_restore(const ShapeState& state) {
    state.restore();
}

inline std::unique_ptr<std::string> Shape_write_binary(const Shape& s, bool triangles) {
    return std::make_unique<std::string>(s.write_binary(triangles));
}

inline std::unique_ptr<Shape> Shape_read_binary(rust::Slice<const std::uint8_t> bytes) {
    return std::make_unique<Shape>(
        Shape::read_binary(reinterpret_cast<const char*>(bytes.data()), bytes.size()));
}

inline std::unique_ptr<Shape> Shape_planar_solid(
    rust::Slice<const double> corners, rust::Slice<const double> tolerances,
    rust::Slice<const double> planes, rust::Slice<const std::uint32_t> loops,
    rust::Slice<const std::uint32_t> shells) {
    const auto point = [](const rust::Slice<const double>& from, std::size_t at) {
        return gp_Pnt(from[at], from[at + 1], from[at + 2]);
    };
    std::vector<gp_Pnt> points;
    for (std::size_t i = 0; i + 2 < corners.size(); i += 3) {
        points.push_back(point(corners, i));
    }
    std::vector<gp_Pln> flat;
    for (std::size_t i = 0; i + 5 < planes.size(); i += 6) {
        flat.emplace_back(point(planes, i), gp_Dir(point(planes, i + 3).XYZ()));
    }
    return std::make_unique<Shape>(Shape::planar_solid(
        points, {tolerances.begin(), tolerances.end()}, flat, {loops.begin(), loops.end()},
        {shells.begin(), shells.end()}));
}

inline std::unique_ptr<FilletBuilder> Shape_fillet(const Shape& s) {
    return std::make_unique<FilletBuilder>(s.fillet());
}

inline std::unique_ptr<Shape> Shape_fuse(const Shape& s, const Shape& other) {
    return std::make_unique<Shape>(s.fuse(other));
}

inline std::unique_ptr<Shape> Shape_subtract(const Shape& s, const Shape& other) {
    return std::make_unique<Shape>(s.subtract(other));
}

inline std::unique_ptr<Shape> Shape_intersect(const Shape& s, const Shape& other) {
    return std::make_unique<Shape>(s.intersect(other));
}

inline std::unique_ptr<Shape> Shape_common(const Shape& s, const Shape& other) {
    return std::make_unique<Shape>(s.common(other));
}

inline std::unique_ptr<Shape> Shape_cylinder(const geom::PlaneAxis& axis, double radius, double height) {
    return std::make_unique<Shape>(Shape::cylinder(axis, radius, height));
}

inline std::unique_ptr<Shape> Shape_cone(const geom::PlaneAxis& axis, double radius1, double radius2, double height) {
    return std::make_unique<Shape>(Shape::cone(axis, radius1, radius2, height));
}

inline std::unique_ptr<Mesh> Shape_mesh(const Shape& s) {
    return std::make_unique<Mesh>(s.mesh());
}

inline uint32_t Shape_shape_type(const Shape& s) {
    return static_cast<uint32_t>(s.shape_type());
}

inline bool Shape_is_null(const Shape& s) {
    return s.is_null();
}

inline bool Shape_is_closed(const Shape& s) {
    return s.is_closed();
}

inline double Shape_volume(const Shape& s) {
    return s.volume();
}

inline void Shape_measures(const Shape& s, rust::Slice<double> out) {
    if (out.size() != 5) {
        throw std::invalid_argument("Shape_measures takes five numbers");
    }
    s.measures(out.data());
}

inline double Shape_area(const Shape& s) {
    return s.area();
}

inline bool Shape_is_valid(const Shape& s) {
    return BRepCheck_Analyzer(s.shape).IsValid();
}

// Whether every vertex, edge and face lies at points that are numbers a length can have.
inline bool Shape_is_finite(const Shape& s) {
    const auto finite = [](const gp_Pnt& point) {
        // False for a coordinate that is no number too.
        return point.XYZ().Modulus() < Precision::Infinite();
    };
    NCollection_IndexedMap<TopoDS_Shape, TopTools_ShapeMapHasher> parts;
    TopExp::MapShapes(s.shape, parts);
    for (int i = 1; i <= parts.Extent(); ++i) {
        const TopoDS_Shape& part = parts(i);
        TopLoc_Location location;
        double first = 0.0, last = 0.0;
        if (part.ShapeType() == TopAbs_VERTEX && !finite(BRep_Tool::Pnt(TopoDS::Vertex(part)))) {
            return false;
        }
        if (part.ShapeType() == TopAbs_EDGE) {
            const auto curve = BRep_Tool::Curve(TopoDS::Edge(part), location, first, last);
            const auto bounded = !Precision::IsInfinite(first) && !Precision::IsInfinite(last);
            if (!curve.IsNull() && bounded) {
                for (const double at : {first, (first + last) / 2.0, last}) {
                    if (!finite(curve->Value(at))) {
                        return false;
                    }
                }
            }
        }
        if (part.ShapeType() == TopAbs_FACE) {
            const auto surface = BRep_Tool::Surface(TopoDS::Face(part), location);
            if (!surface.IsNull()) {
                double u, v, u_end, v_end;
                surface->Bounds(u, u_end, v, v_end);
                if (!finite(surface->Value(Precision::IsInfinite(u) ? 0.0 : u, Precision::IsInfinite(v) ? 0.0 : v))) {
                    return false;
                }
            }
        }
    }
    return true;
}

// The state of `point` from the faces a ray from it crosses, TopAbs_UNKNOWN when the ray grazes a face or an edge.
inline TopAbs_State ray_state(IntCurvesFace_ShapeIntersector& faces, const gp_Pnt& point, const gp_Dir& direction, double tolerance) {
    faces.Perform(gp_Lin(point, direction), -tolerance, RealLast());
    if (!faces.IsDone()) {
        return TopAbs_UNKNOWN;
    }
    int crossed = 0;
    for (int i = 1; i <= faces.NbPnt(); ++i) {
        if (std::abs(faces.WParameter(i)) <= tolerance) {
            return TopAbs_ON;
        }
        if (faces.State(i) != TopAbs_IN || faces.Transition(i) == IntCurveSurface_Tangent) {
            return TopAbs_UNKNOWN;
        }
        ++crossed;
    }
    return crossed % 2 == 1 ? TopAbs_IN : TopAbs_OUT;
}

inline bool Shape_classify_points(const Shape& s, rust::Slice<const double> points, double tolerance, rust::Slice<uint8_t> out) {
    if (points.size() != 3 * out.size()) {
        throw std::invalid_argument("Shape_classify_points takes whole points");
    }
    // Skewed so that rays rarely run along a face or through an edge.
    const gp_Dir directions[] = {gp_Dir(0.5257, 0.3412, 0.7795), gp_Dir(-0.6123, 0.7071, 0.3536), gp_Dir(0.2673, -0.8018, 0.5345)};
    std::fill(out.begin(), out.end(), uint8_t(2));
    for (TopExp_Explorer ex(s.shape, TopAbs_SOLID); ex.More(); ex.Next()) {
        Bnd_Box box;
        BRepBndLib::Add(ex.Current(), box);
        box.Enlarge(tolerance);
        IntCurvesFace_ShapeIntersector faces;
        faces.Load(ex.Current(), tolerance);
        std::unique_ptr<BRepClass3d_SolidClassifier> classifier;
        for (size_t i = 0; i < out.size(); ++i) {
            gp_Pnt point(points[3 * i], points[3 * i + 1], points[3 * i + 2]);
            if (out[i] == 0 || box.IsOut(point)) {
                continue;
            }
            // A ray can miss a face it crosses, so the rays must agree.
            TopAbs_State state = ray_state(faces, point, directions[0], tolerance);
            for (size_t d = 1; d < 3 && state != TopAbs_UNKNOWN && state != TopAbs_ON; ++d) {
                if (ray_state(faces, point, directions[d], tolerance) != state) {
                    state = TopAbs_UNKNOWN;
                }
            }
            if (state == TopAbs_UNKNOWN) {
                if (!classifier) {
                    classifier = std::make_unique<BRepClass3d_SolidClassifier>(ex.Current());
                }
                classifier->Perform(point, tolerance);
                state = classifier->State();
            }
            switch (state) {
            case TopAbs_IN:
                out[i] = 0;
                break;
            case TopAbs_ON:
                out[i] = 1;
                break;
            case TopAbs_OUT:
                break;
            default:
                if (out[i] == 2) {
                    out[i] = 3;
                }
            }
        }
    }
    return true;
}

// Where each of `lines`, six numbers for a point and a direction, crosses a face. `ends` says how many
// crossings `out` holds after each line and `clean` whether none of them grazes a face or an edge.
inline bool Shape_line_crossings(const Shape& s, rust::Slice<const double> lines, double tolerance, rust::Vec<double>& out, rust::Vec<uint32_t>& ends, rust::Vec<uint8_t>& clean) {
    if (lines.size() % 6 != 0) {
        throw std::invalid_argument("Shape_line_crossings takes points and directions");
    }
    IntCurvesFace_ShapeIntersector faces;
    faces.Load(s.shape, tolerance);
    for (size_t at = 0; at < lines.size(); at += 6) {
        const double* line = lines.data() + at;
        faces.Perform(gp_Lin(gp_Pnt(line[0], line[1], line[2]), gp_Dir(line[3], line[4], line[5])), RealFirst(), RealLast());
        if (!faces.IsDone()) {
            return false;
        }
        bool sharp = true;
        for (int i = 1; i <= faces.NbPnt(); ++i) {
            out.push_back(faces.WParameter(i));
            sharp = sharp && faces.State(i) == TopAbs_IN && faces.Transition(i) != IntCurveSurface_Tangent;
        }
        ends.push_back(static_cast<uint32_t>(out.size()));
        clean.push_back(sharp ? 1 : 0);
    }
    return true;
}

inline bool Shape_has_two_sided_face(const Shape& s, double step) {
    return s.has_two_sided_face(step, nullptr);
}

inline bool Shape_has_new_two_sided_face(const Shape& s, const Shape& before, double step) {
    return s.has_two_sided_face(step, &before);
}

inline bool Shape_shells_are_closed(const Shape& s) {
    for (TopExp_Explorer ex(s.shape, TopAbs_SHELL); ex.More(); ex.Next()) {
        BRepCheck_Shell check(TopoDS::Shell(ex.Current()));
        if (check.Closed() != BRepCheck_NoError) {
            return false;
        }
    }
    return true;
}

inline size_t Shape_hollows(const Shape& s) {
    size_t hollows = 0;
    for (TopExp_Explorer solid(s.shape, TopAbs_SOLID); solid.More(); solid.Next()) {
        size_t shells = 0;
        for (TopExp_Explorer shell(solid.Current(), TopAbs_SHELL); shell.More(); shell.Next()) {
            ++shells;
        }
        hollows += shells > 1 ? shells - 1 : 0;
    }
    return hollows;
}

inline bool Shape_is_closed_solid(const Shape& s) {
    if (!TopExp_Explorer(s.shape, TopAbs_SOLID).More()
        || TopExp_Explorer(s.shape, TopAbs_FACE, TopAbs_SOLID).More()) {
        return false;
    }
    return Shape_shells_are_closed(s);
}

inline bool Face_is_spline(const Face& f) {
    return f.is_spline();
}

inline bool Shape_meets(const Shape& a, const Shape& b) {
    if (!is_within_reach(a.shape) || !is_within_reach(b.shape)) {
        return false;
    }
    BRepAlgoAPI_Section section(a.shape, b.shape, false);
    section.Approximation(false);
    section.ComputePCurveOn1(false);
    section.ComputePCurveOn2(false);
    section.Build();
    return section.IsDone() && TopExp_Explorer(section.Shape(), TopAbs_VERTEX).More();
}

inline double Shape_shell_distance(const Shape& s, const Shape& other) {
    return s.shell_distance(other);
}

inline bool Shape_closes_by(const Shape& s, double distance) {
    return s.closes_by(distance);
}

inline std::unique_ptr<Shape> Shape_without_hollows(const Shape& s) {
    return std::make_unique<Shape>(s.without_hollows());
}

inline bool Shape_self_intersects(const Shape& s) {
    BOPAlgo_ArgumentAnalyzer analyzer;
    analyzer.SetShape1(s.shape);
    analyzer.ArgumentTypeMode() = false;
    analyzer.SelfInterMode() = true;
    analyzer.Perform();
    for (const BOPAlgo_CheckResult& result : analyzer.GetCheckResult()) {
        if (result.GetCheckStatus() == BOPAlgo_SelfIntersect) {
            return true;
        }
    }
    if (analyzer.HasFaulty()) {
        throw StdFail_NotDone("BOPAlgo_ArgumentAnalyzer stopped before it could tell");
    }
    return false;
}

inline bool Shape_bounding_box(const Shape& s, rust::Slice<double> out) {
    return out.size() == 6 && s.bounding_box(out.data());
}

inline bool Shape_enclosing_box(const Shape& s, rust::Slice<double> out) {
    return out.size() == 6 && s.enclosing_box(out.data());
}

inline bool Shape_exact_box(const Shape& s, rust::Slice<double> out) {
    return out.size() == 6 && s.exact_box(out.data());
}

inline bool Shape_distance(const Shape& s, const Shape& other, rust::Slice<double> out) {
    return out.size() == 7 && s.distance(other, out.data());
}

inline bool Shape_distance_within(const Shape& s, const Shape& other, double reach, rust::Slice<double> out) {
    return out.size() == 7 && s.distance_within(other, reach, out.data());
}

inline bool Shape_has_freeform_face(const Shape& s) {
    return s.has_freeform_face();
}

inline bool Shape_closest(const Shape& s, const Shape& other, rust::Slice<double> out) {
    return out.size() == 8 && s.closest(other, out.data());
}

inline std::unique_ptr<StopSignal> StopSignal_create() {
    return std::make_unique<StopSignal>();
}

inline void StopSignal_stop(const StopSignal& stop) {
    stop.stop();
}

inline bool Shape_distance_until(const Shape& s, const Shape& other, const StopSignal& stop, rust::Slice<double> out) {
    return out.size() == 7 && s.distance(other, out.data(), &stop);
}

inline std::unique_ptr<ShapeList> Shape_solids(const Shape& s) {
    return std::make_unique<ShapeList>(s.solids());
}

inline std::unique_ptr<ShapeList> Shape_children(const Shape& s) {
    return std::make_unique<ShapeList>(s.children());
}

inline bool Shape_is_same(const Shape& s, const Shape& other) {
    return s.is_same(other);
}

inline bool Shape_is_equal(const Shape& s, const Shape& other) {
    return s.is_equal(other);
}

inline std::unique_ptr<ShapeList> Shape_differences(const Shape& s, const Shape& other) {
    return std::make_unique<ShapeList>(s.differences(other));
}

inline bool Shape_new_faces_bound(const Shape& s, const Shape& before, const ShapeList& cuts, double tolerance) {
    return s.new_faces_bound(before, cuts, tolerance);
}

inline bool Shape_is_smooth_edge(const Shape& s, const Edge& edge) {
    return s.is_smooth_edge(edge);
}

inline std::unique_ptr<ShapeList> Shape_smooth_edges(const Shape& s) {
    return std::make_unique<ShapeList>(s.smooth_edges());
}

inline std::uint64_t Shape_identity_hash(const Shape& s) {
    return std::hash<TopoDS_Shape>{}(s.shape);
}

inline std::unique_ptr<Shape> Shape_solid_of_faces(const ShapeList& faces) {
    return std::make_unique<Shape>(Shape::solid_of_faces(faces));
}

inline std::unique_ptr<Shape> Shape_from_face(const Face& face) {
    return std::make_unique<Shape>(Shape::from_face(face));
}

inline std::unique_ptr<Shape> Shape_from_edge(const Edge& edge) {
    return std::make_unique<Shape>(Shape::from_edge(edge));
}

inline std::unique_ptr<Shape> Shape_from_wire(const Wire& wire) {
    return std::make_unique<Shape>(Shape{wire.wire});
}

inline std::unique_ptr<Shape> Shape_from_vertex(const Vertex& vertex) {
    return std::make_unique<Shape>(Shape::from_vertex(vertex));
}

inline std::unique_ptr<Face> Shape_as_face(const Shape& s) {
    return std::make_unique<Face>(s.as_face());
}

inline std::unique_ptr<Edge> Shape_as_edge(const Shape& s) {
    return std::make_unique<Edge>(s.as_edge());
}

inline std::unique_ptr<Wire> Shape_as_wire(const Shape& s) {
    return std::make_unique<Wire>(s.as_wire());
}

inline std::unique_ptr<Vertex> Shape_as_vertex(const Shape& s) {
    return std::make_unique<Vertex>(s.as_vertex());
}

// FilletBuilder wrappers
inline std::unique_ptr<FilletBuilder> FilletBuilder_clone(const FilletBuilder& f) {
    return std::make_unique<FilletBuilder>(f.clone());
}

inline void FilletBuilder_add_edge(FilletBuilder& f, double radius, const Edge& edge) {
    f.add_edge(radius, edge);
}

inline void FilletBuilder_add_changing(FilletBuilder& f, double first, double last, const Edge& edge) {
    f.add_changing(first, last, edge);
}

inline std::unique_ptr<Shape> FilletBuilder_build(FilletBuilder& f) {
    return std::make_unique<Shape>(f.build());
}

inline std::unique_ptr<ShapeList> FilletBuilder_modified(const FilletBuilder& f, const Shape& sub) {
    return std::make_unique<ShapeList>(modified(&f.make_fillet, sub));
}

inline std::unique_ptr<ShapeList> FilletBuilder_generated(const FilletBuilder& f, const Shape& sub) {
    return std::make_unique<ShapeList>(generated(&f.make_fillet, sub));
}

inline bool FilletBuilder_is_deleted(const FilletBuilder& f, const Shape& sub) {
    return is_deleted(&f.make_fillet, sub);
}

inline std::unique_ptr<ShapeList> FilletBuilder_faulty_vertices(const FilletBuilder& f) {
    auto list = std::make_unique<ShapeList>();
    for (int i = 1; i <= f.make_fillet.NbFaultyVertices(); ++i) {
        list->shapes.push_back(Shape{f.make_fillet.FaultyVertex(i)});
    }
    return list;
}

inline int32_t FilletBuilder_contour_count(const FilletBuilder& f) {
    return f.make_fillet.NbContours();
}

inline std::unique_ptr<ShapeList> FilletBuilder_contour(const FilletBuilder& f, int32_t ic) {
    // NbEdges and Edge walk the contour list unchecked past its end.
    if (ic < 1 || ic > f.make_fillet.NbContours()) {
        throw Standard_OutOfRange("FilletBuilder_contour got no contour at this index");
    }
    auto list = std::make_unique<ShapeList>();
    for (int j = 1; j <= f.make_fillet.NbEdges(ic); ++j) {
        list->shapes.push_back(Shape{f.make_fillet.Edge(ic, j)});
    }
    return list;
}

inline std::unique_ptr<ShapeList> FilletBuilder_contour_ends(const FilletBuilder& f, int32_t ic) {
    // FirstVertex and LastVertex give a null vertex past the end of the contour list.
    if (ic < 1 || ic > f.make_fillet.NbContours()) {
        throw Standard_OutOfRange("FilletBuilder_contour_ends got no contour at this index");
    }
    auto list = std::make_unique<ShapeList>();
    if (!f.make_fillet.Closed(ic)) {
        list->shapes.push_back(Shape{f.make_fillet.FirstVertex(ic)});
        list->shapes.push_back(Shape{f.make_fillet.LastVertex(ic)});
    }
    return list;
}

inline int32_t ChamferBuilder_contour_count(const ChamferBuilder& c) {
    return c.make_chamfer.NbContours();
}

inline std::unique_ptr<ShapeList> ChamferBuilder_contour(const ChamferBuilder& c, int32_t ic) {
    // NbEdges and Edge walk the contour list unchecked past its end.
    if (ic < 1 || ic > c.make_chamfer.NbContours()) {
        throw Standard_OutOfRange("ChamferBuilder_contour got no contour at this index");
    }
    auto list = std::make_unique<ShapeList>();
    for (int j = 1; j <= c.make_chamfer.NbEdges(ic); ++j) {
        list->shapes.push_back(Shape{c.make_chamfer.Edge(ic, j)});
    }
    return list;
}

// ShapeList wrappers
inline std::unique_ptr<ShapeList> ShapeList_new() {
    return std::make_unique<ShapeList>();
}

inline void ShapeList_push_wire(ShapeList& list, const Wire& wire) {
    list.shapes.push_back(Shape{wire.wire});
}

inline void ShapeList_push_shape(ShapeList& list, const Shape& shape) {
    list.shapes.push_back(shape);
}

inline const std::vector<Shape>& ShapeList_shapes(const ShapeList& list) {
    return list.shapes;
}

// SameDomainUnion wrappers
inline std::unique_ptr<SameDomainUnion> Shape_unify_same_domain(const Shape& s) {
    return std::make_unique<SameDomainUnion>(SameDomainUnion::create(s));
}

inline std::unique_ptr<Shape> SameDomainUnion_shape(const SameDomainUnion& u) {
    return std::make_unique<Shape>(Shape{u.result});
}

inline bool SameDomainUnion_is_refused(const SameDomainUnion& u, FaceVolumes& volumes) {
    return u.is_refused(volumes);
}

inline std::unique_ptr<FaceVolumes> FaceVolumes_create() {
    return std::make_unique<FaceVolumes>();
}

inline double FaceVolumes_volume(FaceVolumes& volumes, const Shape& s) {
    return volumes.volume(s.shape);
}

inline void SameDomainUnion_put(const SameDomainUnion& u, bool merged) {
    u.put(merged);
}

inline std::unique_ptr<ShapeList> SameDomainUnion_modified(const SameDomainUnion& u, const Shape& sub) {
    return std::make_unique<ShapeList>(u.modified(sub));
}

inline std::unique_ptr<ShapeList> SameDomainUnion_generated(const SameDomainUnion& u, const Shape& sub) {
    return std::make_unique<ShapeList>(u.generated(sub));
}

inline bool SameDomainUnion_is_deleted(const SameDomainUnion& u, const Shape& sub) {
    return u.is_deleted(sub);
}

// ShapeOperation wrappers
inline std::unique_ptr<ShapeOperation> Shape_copy_op(const Shape& s) {
    return std::make_unique<ShapeOperation>(ShapeOperation::copy(s));
}

inline std::unique_ptr<Shape> ShapeOperation_copied(const ShapeOperation& op, const Shape& sub) {
    return std::make_unique<Shape>(op.copied(sub));
}

inline std::unique_ptr<ShapeOperation> Shape_fuse_op(const Shape& a, const Shape& b) {
    return std::make_unique<ShapeOperation>(ShapeOperation::fuse(a, b));
}

inline std::unique_ptr<ShapeOperation> Shape_subtract_op(const Shape& a, const Shape& b) {
    return std::make_unique<ShapeOperation>(ShapeOperation::subtract(a, b));
}

inline std::unique_ptr<ShapeOperation> Shape_intersect_op(const Shape& a, const Shape& b) {
    return std::make_unique<ShapeOperation>(ShapeOperation::intersect(a, b));
}

inline std::unique_ptr<ShapeOperation> Shape_fuse_all_op(const Shape& a, const ShapeList& tools) {
    return std::make_unique<ShapeOperation>(ShapeOperation::fuse_all(a, tools));
}

inline std::unique_ptr<ShapeOperation> Shape_subtract_all_op(const Shape& a, const ShapeList& tools) {
    return std::make_unique<ShapeOperation>(ShapeOperation::subtract_all(a, tools));
}

inline std::unique_ptr<ShapeOperation> Shape_fuse_all_fuzzy_op(const Shape& a, const ShapeList& tools, double fuzzy) {
    return std::make_unique<ShapeOperation>(ShapeOperation::fuse_all(a, tools, fuzzy));
}
inline std::unique_ptr<ShapeOperation> Shape_fuse_all_intact_op(const Shape& a, const ShapeList& tools, double fuzzy) {
    return std::make_unique<ShapeOperation>(ShapeOperation::fuse_all_intact(a, tools, fuzzy));
}

inline std::unique_ptr<ShapeOperation> Shape_subtract_all_fuzzy_op(const Shape& a, const ShapeList& tools, double fuzzy) {
    return std::make_unique<ShapeOperation>(ShapeOperation::subtract_all(a, tools, fuzzy));
}

inline std::unique_ptr<ShapeOperation> Shape_intersect_all_op(const Shape& a, const ShapeList& tools) {
    return std::make_unique<ShapeOperation>(ShapeOperation::intersect_all(a, tools));
}

inline std::unique_ptr<ShapeOperation> Shape_intersect_all_fuzzy_op(const Shape& a, const ShapeList& tools, double fuzzy) {
    return std::make_unique<ShapeOperation>(ShapeOperation::intersect_all(a, tools, fuzzy));
}

inline std::unique_ptr<ShapeOperation> Shape_split_op(const Shape& a, const ShapeList& tools) {
    return std::make_unique<ShapeOperation>(ShapeOperation::split(a, tools));
}

inline std::unique_ptr<ShapeOperation> Shape_grow_op(const Shape& solid, double distance, const Growth& how, const StopCheck& stop) {
    return std::make_unique<ShapeOperation>(ShapeOperation::grow(solid, distance, how, stop));
}

inline std::unique_ptr<ShapeOperation> Shape_remove_faces_op(const Shape& solid, const ShapeList& faces) {
    return std::make_unique<ShapeOperation>(ShapeOperation::remove_faces(solid, faces));
}

inline std::unique_ptr<ShapeList> ShapeOperation_unremoved_faces(const ShapeOperation& op) {
    return std::make_unique<ShapeList>(op.unremoved_faces());
}

inline std::unique_ptr<ShapeOperation> Shape_offset_faces_op(const Shape& solid, const ShapeList& faces, double distance) {
    return std::make_unique<ShapeOperation>(ShapeOperation::offset_faces(solid, faces, distance));
}

inline std::unique_ptr<ShapeOperation> Shape_offset_patch_op(const Shape& solid, const ShapeList& faces, double distance) {
    return std::make_unique<ShapeOperation>(ShapeOperation::offset_patch(solid, faces, distance));
}

inline std::unique_ptr<ShapeOperation> Shape_offset_split_op(const Shape& solid, const ShapeList& faces, double distance) {
    return std::make_unique<ShapeOperation>(ShapeOperation::offset_split(solid, faces, distance));
}

inline std::unique_ptr<ShapeOperation> thicken_op(const ShapeList& faces, double thickness) {
    return std::make_unique<ShapeOperation>(ShapeOperation::thicken(faces, thickness));
}

inline std::unique_ptr<ShapeOperation> Shape_move_faces_op(const Shape& solid, const ShapeList& faces, const geom::Axis& axis, double amount, bool turns) {
    return std::make_unique<ShapeOperation>(ShapeOperation::move_faces(solid, faces, axis, amount, turns));
}

inline std::unique_ptr<ShapeOperation> Shape_transform_op(const Shape& s, const geom::Transformation& t) {
    return std::make_unique<ShapeOperation>(ShapeOperation::transform(s, t));
}

inline std::unique_ptr<ShapeOperation> Shape_moved_op(const Shape& s, const geom::Transformation& t) {
    return std::make_unique<ShapeOperation>(ShapeOperation::moved(s, t));
}

inline std::unique_ptr<ShapeOperation> Face_pipe_op(const Face& f, const Wire& spine) {
    return std::make_unique<ShapeOperation>(ShapeOperation::pipe(f, spine));
}

inline std::unique_ptr<PipeShell> Face_pipe_shell(const Face& f, const Wire& spine, bool parallel, double twist, double taper) {
    return std::make_unique<PipeShell>(PipeShell::sweep(f, spine, parallel, twist, taper));
}

inline std::unique_ptr<PipeShell> Face_guided_pipe_shell(const Face& f, const Wire& spine, const Wire& guide, bool scale) {
    return std::make_unique<PipeShell>(PipeShell::guided(f, spine, guide, scale));
}

inline std::unique_ptr<PipeShell> Face_coil(const Face& f, const geom::Axis& axis, const geom::Direction& start, double radius, double pitch, double turns) {
    return std::make_unique<PipeShell>(PipeShell::coil(f, axis, start, radius, pitch, turns));
}

inline std::unique_ptr<PipeShell> PipeShell_loft(const ShapeList& sections, const Wire& spine) {
    return std::make_unique<PipeShell>(PipeShell::loft(sections, spine));
}

inline std::unique_ptr<TangentLoft> TangentLoft_through(const ShapeList& sections, const Shape& body,
                                                        double start_weight, double end_weight, bool cuts) {
    return std::make_unique<TangentLoft>(
        TangentLoft::through(sections, body, start_weight, end_weight, cuts));
}

inline uint8_t TangentLoft_problem(const TangentLoft& l, bool end) {
    return l.problem(end);
}

inline bool TangentLoft_is_unclear(const TangentLoft& l, bool end) {
    return l.is_unclear(end);
}

inline bool TangentLoft_is_folded(const TangentLoft& l) {
    return l.is_folded();
}

inline double TangentLoft_lighter_weight(const TangentLoft& l, bool end) {
    return l.lighter_weight(end);
}

inline std::unique_ptr<Shape> TangentLoft_shape(const TangentLoft& l) {
    return std::make_unique<Shape>(l.shape());
}

inline std::unique_ptr<Shape> TangentLoft_cap(const TangentLoft& l, bool end) {
    return std::make_unique<Shape>(l.cap(end));
}

inline std::unique_ptr<ShapeList> TangentLoft_generated(const TangentLoft& l, const Shape& sub) {
    return std::make_unique<ShapeList>(l.generated(sub));
}

inline std::unique_ptr<FlatSides> FlatSides_of(const Shape& solid) {
    return std::make_unique<FlatSides>(FlatSides::of(solid));
}

inline std::unique_ptr<Shape> FlatSides_shape(const FlatSides& s) {
    return std::make_unique<Shape>(s.shape());
}

inline bool FlatSides_any(const FlatSides& s) {
    return !s.swaps.IsEmpty();
}

inline std::unique_ptr<ShapeList> FlatSides_modified(const FlatSides& s, const Shape& sub) {
    return std::make_unique<ShapeList>(s.modified(sub));
}

inline bool FlatSides_is_deleted(const FlatSides& s, const Shape& sub) {
    return s.is_deleted(sub);
}

inline std::unique_ptr<ClosedLoft> ClosedLoft_through(const ShapeList& sections) {
    return std::make_unique<ClosedLoft>(ClosedLoft::through(sections));
}

inline std::unique_ptr<Shape> ClosedLoft_shape(const ClosedLoft& l) {
    return std::make_unique<Shape>(l.shape());
}

inline std::unique_ptr<ShapeList> ClosedLoft_generated(const ClosedLoft& l, const Shape& sub) {
    return std::make_unique<ShapeList>(l.generated(sub));
}

inline uint8_t PipeShell_status(const PipeShell& p) {
    return static_cast<uint8_t>(p.status);
}

inline std::unique_ptr<Shape> PipeShell_shape(const PipeShell& p) {
    return std::make_unique<Shape>(p.shape());
}

inline std::unique_ptr<ShapeList> PipeShell_generated(const PipeShell& p, const Shape& sub) {
    return std::make_unique<ShapeList>(p.generated(sub));
}

inline std::unique_ptr<Shape> PipeShell_first_shape(const PipeShell& p) {
    return std::make_unique<Shape>(p.first_shape());
}

inline std::unique_ptr<Shape> PipeShell_last_shape(const PipeShell& p) {
    return std::make_unique<Shape>(p.last_shape());
}

inline std::unique_ptr<Matches> Matches_between(const Shape& before, const Shape& after, double tolerance) {
    return std::make_unique<Matches>(Matches::between(before, after, tolerance));
}

inline const std::vector<size_t>& Matches_faces(const Matches& m) {
    return m.faces;
}

inline const std::vector<size_t>& Matches_edges(const Matches& m) {
    return m.edges;
}

inline const std::vector<size_t>& Matches_vertices(const Matches& m) {
    return m.vertices;
}

inline std::unique_ptr<FaceDraft> FaceDraft_create(const Shape& solid, const ShapeList& faces, const geom::Direction& pull, double angle, const geom::Point& neutral) {
    return std::make_unique<FaceDraft>(FaceDraft::create(solid, faces, pull, angle, neutral));
}

inline uint8_t FaceDraft_status(const FaceDraft& d) {
    return static_cast<uint8_t>(d.status);
}

inline int32_t FaceDraft_stopped_on(const FaceDraft& d) {
    return d.stopped_on;
}

inline std::unique_ptr<Shape> FaceDraft_problem(const FaceDraft& d) {
    return std::make_unique<Shape>(Shape{d.problem});
}

inline std::unique_ptr<Shape> FaceDraft_shape(const FaceDraft& d) {
    return std::make_unique<Shape>(d.shape());
}

inline std::unique_ptr<Shape> FaceDraft_image(const FaceDraft& d, const Shape& sub) {
    return std::make_unique<Shape>(d.image(sub));
}

inline std::unique_ptr<ShapeList> ShapeOperation_generated_pipe(const ShapeOperation& op, const Shape& spine_sub, const Shape& profile_sub) {
    return std::make_unique<ShapeList>(op.generated_pipe(spine_sub, profile_sub));
}

inline std::unique_ptr<ShapeOperation> Face_revolve_op(const Face& f, const geom::Axis& axis, double angle) {
    return std::make_unique<ShapeOperation>(ShapeOperation::revolve(f, axis, angle));
}

inline std::unique_ptr<ShapeOperation> Face_offset_outline_op(const Face& f, double distance) {
    return std::make_unique<ShapeOperation>(ShapeOperation::offset_outline(f, distance));
}

inline std::unique_ptr<ShapeOperation> Shape_ridges_op(const Shape& s, const ShapeList& edges, const geom::Vector& down, rust::Slice<const double> numbers) {
    return std::make_unique<ShapeOperation>(ShapeOperation::ridges(s, edges, down, std::vector<double>(numbers.begin(), numbers.end())));
}

inline std::unique_ptr<ShapeOperation> Face_extrude_op(const Face& f, const geom::Vector& v) {
    return std::make_unique<ShapeOperation>(ShapeOperation::extrude(f, v));
}

inline std::unique_ptr<Shape> ShapeOperation_shape(const ShapeOperation& op) {
    return std::make_unique<Shape>(op.shape());
}

inline bool ShapeOperation_is_done(const ShapeOperation& op) {
    return op.is_done();
}

inline std::unique_ptr<ShapeList> ShapeOperation_modified(const ShapeOperation& op, const Shape& sub) {
    return std::make_unique<ShapeList>(modified(op.maker.get(), sub));
}

inline std::unique_ptr<ShapeList> ShapeOperation_generated(const ShapeOperation& op, const Shape& sub) {
    return std::make_unique<ShapeList>(generated(op.maker.get(), sub));
}

inline bool ShapeOperation_is_deleted(const ShapeOperation& op, const Shape& sub) {
    return is_deleted(op.maker.get(), sub);
}

inline std::unique_ptr<Shape> ShapeOperation_first_shape(const ShapeOperation& op) {
    return std::make_unique<Shape>(op.first_shape());
}

inline std::unique_ptr<Shape> ShapeOperation_last_shape(const ShapeOperation& op) {
    return std::make_unique<Shape>(op.last_shape());
}

// ChamferBuilder wrappers
inline std::unique_ptr<ChamferBuilder> Shape_chamfer(const Shape& s) {
    return std::make_unique<ChamferBuilder>(s.chamfer());
}

inline std::unique_ptr<ChamferBuilder> ChamferBuilder_clone(const ChamferBuilder& c) {
    return std::make_unique<ChamferBuilder>(c.clone());
}

inline void ChamferBuilder_add_edge(ChamferBuilder& c, double distance, const Edge& edge) {
    c.add_edge(distance, edge);
}

inline void ChamferBuilder_add_two_distances(ChamferBuilder& c, double on_face, double other, const Edge& edge,
                                             const Face& face) {
    c.add_two_distances(on_face, other, edge, face);
}

inline void ChamferBuilder_add_angle(ChamferBuilder& c, double on_face, double angle, const Edge& edge,
                                     const Face& face) {
    c.add_angle(on_face, angle, edge, face);
}

inline std::unique_ptr<Shape> ChamferBuilder_build(ChamferBuilder& c) {
    return std::make_unique<Shape>(c.build());
}

inline std::unique_ptr<ShapeList> ChamferBuilder_modified(const ChamferBuilder& c, const Shape& sub) {
    return std::make_unique<ShapeList>(modified(&c.make_chamfer, sub));
}

inline std::unique_ptr<ShapeList> ChamferBuilder_generated(const ChamferBuilder& c, const Shape& sub) {
    return std::make_unique<ShapeList>(generated(&c.make_chamfer, sub));
}

inline bool ChamferBuilder_is_deleted(const ChamferBuilder& c, const Shape& sub) {
    return is_deleted(&c.make_chamfer, sub);
}

// ShellBuilder wrappers
inline std::unique_ptr<ShellBuilder> ShellBuilder_create(const Shape& shape) {
    return std::make_unique<ShellBuilder>(ShellBuilder::create(shape));
}

inline std::unique_ptr<ShellBuilder> ShellBuilder_clone(const ShellBuilder& s) {
    return std::make_unique<ShellBuilder>(s.clone());
}

inline void ShellBuilder_add_face_to_remove(ShellBuilder& s, const Face& face) {
    s.add_face_to_remove(face);
}

inline void ShellBuilder_set_offset(ShellBuilder& s, double offset) {
    s.set_offset(offset);
}

inline void ShellBuilder_set_tolerance(ShellBuilder& s, double tolerance) {
    s.set_tolerance(tolerance);
}

inline void ShellBuilder_set_intersect_all(ShellBuilder& s, bool intersect_all) {
    s.set_intersect_all(intersect_all);
}

inline void ShellBuilder_set_sharp_joins(ShellBuilder& s, bool sharp_joins) {
    s.set_sharp_joins(sharp_joins);
}

inline std::unique_ptr<Shape> ShellBuilder_build(ShellBuilder& s) {
    return std::make_unique<Shape>(s.build());
}

inline std::unique_ptr<ShapeList> ShellBuilder_modified(const ShellBuilder& s, const Shape& sub) {
    return std::make_unique<ShapeList>(modified(s.maker.get(), sub));
}

inline std::unique_ptr<ShapeList> ShellBuilder_generated(const ShellBuilder& s, const Shape& sub) {
    return std::make_unique<ShapeList>(generated(s.maker.get(), sub));
}

inline bool ShellBuilder_is_deleted(const ShellBuilder& s, const Shape& sub) {
    return is_deleted(s.maker.get(), sub);
}

// Edge wrappers
inline std::unique_ptr<Edge> Edge_from_curve(const geom::TrimmedCurve& curve) {
    return std::make_unique<Edge>(Edge::from_curve(curve));
}

inline std::unique_ptr<Edge> Edge_from_cubics(rust::Slice<const double> controls, rust::Slice<const double> spans) {
    if (spans.empty() || controls.size() != 9 * spans.size() + 3) {
        throw std::invalid_argument("Edge_from_cubics takes three control points a piece and one more");
    }
    return std::make_unique<Edge>(Edge::from_cubics(controls.data(), spans.data(), spans.size()));
}

inline std::unique_ptr<Edge> Edge_from_ellipse(rust::Slice<const double> places, double from, double to) {
    if (places.size() != 9 || !(to > from)) {
        throw std::invalid_argument("Edge_from_ellipse takes a center, the ends of two axes and a range");
    }
    return std::make_unique<Edge>(Edge::from_ellipse(places.data(), from, to));
}

inline rust::Vec<double> Edge_ellipse_axes(const Edge& e) {
    rust::Vec<double> out;
    double places[9];
    if (e.ellipse_axes(places)) {
        for (const double value : places) {
            out.push_back(value);
        }
    }
    return out;
}

inline std::unique_ptr<Edge> Edge_clone(const Edge& e) {
    return std::make_unique<Edge>(e.clone());
}

inline std::unique_ptr<Edge> Edge_from_2d_curve(const geom::Curve2D& curve, const geom::Surface& surface) {
    return std::make_unique<Edge>(Edge::from_2d_curve(curve, surface));
}

inline std::unique_ptr<geom::Point> Edge_centroid(const Edge& e) {
    return std::make_unique<geom::Point>(e.centroid());
}

inline void Edge_length(const Edge& e, double& length) {
    length = e.length();
}

inline void Edge_centroid_and_length(const Edge& e, rust::Slice<double> out) {
    if (out.size() != 4) {
        throw std::invalid_argument("Edge_centroid_and_length takes four numbers");
    }
    e.centroid_and_length(out.data());
}

inline double Edge_looseness(const Edge& e) {
    return std::max(BRep_Tool::Tolerance(e.edge), BRep_Tool::MaxTolerance(e.edge, TopAbs_VERTEX));
}

inline bool Edge_is_line(const Edge& e) {
    return e.is_line();
}

inline std::unique_ptr<geom::Axis> Edge_circle_axis(const Edge& e) {
    geom::Axis axis;
    if (!e.circle_axis(axis)) {
        return nullptr;
    }
    return std::make_unique<geom::Axis>(axis);
}

inline int32_t Edge_curve_type(const Edge& e, rust::Slice<double> out) {
    if (out.size() != 4) {
        throw std::invalid_argument("Edge_curve_type takes four numbers");
    }
    return e.curve_type(out.data());
}

inline bool Edge_sample(const Edge& e, rust::Slice<double> out) {
    if (out.size() % 3 != 0) {
        throw std::invalid_argument("Edge_sample takes whole points");
    }
    return e.sample(out.data(), out.size() / 3);
}

inline bool Edge_ends(const Edge& e, rust::Slice<double> out) {
    return out.size() == 6 && e.ends(out.data());
}

inline rust::Vec<double> Edge_cubics(const Edge& e, double gap) {
    if (!(gap > 0.0)) {
        throw std::invalid_argument("Edge_cubics takes a gap above zero");
    }
    rust::Vec<double> out;
    for (const double value : e.cubics(gap)) {
        out.push_back(value);
    }
    return out;
}

inline bool Edge_circle_radius(const Edge& e, double& radius) {
    return e.circle_radius(radius);
}

inline bool Edge_curve_ends(const Edge& e, rust::Slice<double> out) {
    if (out.size() != 14) {
        throw std::invalid_argument("Edge_curve_ends takes fourteen numbers");
    }
    return e.curve_ends(out.data());
}

inline std::unique_ptr<Edge> Edge_part(const Edge& e, double from, double to) {
    Edge part;
    if (!e.part(from, to, part)) {
        return nullptr;
    }
    return std::make_unique<Edge>(part);
}

inline rust::Vec<double> Edge_crossings(
    const Edge& e,
    const geom::Point& origin,
    const geom::Direction& normal) {
    rust::Vec<double> lengths;
    for (double length : e.crossings(origin, normal)) {
        lengths.push_back(length);
    }
    return lengths;
}

inline std::unique_ptr<Vertex> Edge_first_vertex(const Edge& e) {
    Vertex first, last;
    e.endpoints(first, last);
    return std::make_unique<Vertex>(first);
}

inline std::unique_ptr<Vertex> Edge_last_vertex(const Edge& e) {
    Vertex first, last;
    e.endpoints(first, last);
    return std::make_unique<Vertex>(last);
}

inline std::unique_ptr<Edge> Edge_circle(
    const geom::Point& center,
    const geom::Direction& normal,
    double radius) {
    if (radius < 0.0) {
        throw Standard_ConstructionError("A circle's radius must not be negative");
    }
    gp_Ax2 ax(center.point, normal.direction);
    gp_Circ circ(ax, radius);
    BRepBuilderAPI_MakeEdge builder(circ);
    return std::make_unique<Edge>(edge_of(builder));
}

inline std::unique_ptr<Edge> Edge_circle_from(
    const geom::Point& center,
    const geom::Direction& normal,
    const geom::Point& start) {
    gp_Vec x(center.point, start.point);
    if (x.CrossMagnitude(gp_Vec(normal.direction)) <= Precision::Confusion()) {
        return nullptr;
    }
    gp_Ax2 ax(center.point, normal.direction, gp_Dir(x));
    gp_Circ circ(ax, x.Magnitude());
    BRepBuilderAPI_MakeEdge builder(circ);
    return std::make_unique<Edge>(edge_of(builder));
}

inline std::unique_ptr<Edge> Edge_arc_around(
    const geom::Point& center,
    const geom::Direction& normal,
    const geom::Point& start,
    const geom::Point& end) {
    gp_Vec x(center.point, start.point);
    if (x.CrossMagnitude(gp_Vec(normal.direction)) <= Precision::Confusion()) {
        return nullptr;
    }
    gp_Ax2 ax(center.point, normal.direction, gp_Dir(x));
    gp_Circ circ(ax, x.Magnitude());
    BRepBuilderAPI_MakeEdge builder(circ, start.point, end.point);
    return std::make_unique<Edge>(edge_of(builder));
}

// EdgeIterator wrappers
inline std::unique_ptr<EdgeIterator> EdgeIterator_create(const Shape& shape) {
    // Use the static create method and move the result
    auto it_value = EdgeIterator::create(shape);
    // Create unique_ptr by copying (EdgeIterator should be copyable)
    return std::make_unique<EdgeIterator>(std::move(it_value));
}

inline std::unique_ptr<EdgeIterator> EdgeIterator_create_from_face(const Face& face) {
    return std::make_unique<EdgeIterator>(EdgeIterator::create_from_face(face));
}

inline std::unique_ptr<EdgeIterator> EdgeIterator_clone(const EdgeIterator& it) {
    return std::make_unique<EdgeIterator>(it.clone());
}

inline bool EdgeIterator_more(const EdgeIterator& it) {
    return it.more();
}

inline std::unique_ptr<Edge> EdgeIterator_next(EdgeIterator& it) {
    return std::make_unique<Edge>(it.next());
}

// Face wrappers
inline std::unique_ptr<Face> Face_clone(const Face& f) {
    return std::make_unique<Face>(f.clone());
}

inline std::unique_ptr<Shape> Face_extrude(const Face& f, const geom::Vector& vector) {
    return std::make_unique<Shape>(f.extrude(vector));
}

inline std::unique_ptr<geom::Surface> Face_surface(const Face& f) {
    return std::make_unique<geom::Surface>(f.surface());
}

inline std::unique_ptr<geom::Point> Face_centroid(const Face& f) {
    return std::make_unique<geom::Point>(f.centroid());
}

inline void Face_area(const Face& f, double& area) {
    area = f.area();
}

inline void Face_centroid_and_area(const Face& f, rust::Slice<double> out) {
    if (out.size() != 4) {
        throw std::invalid_argument("Face_centroid_and_area takes four numbers");
    }
    f.centroid_and_area(out.data());
}

inline bool Face_is_reversed(const Face& f) {
    return f.is_reversed();
}

inline size_t Face_triangle_count(const Face& f) {
    return f.triangle_count();
}

inline int32_t Face_surface_type(const Face& f, rust::Slice<double> out) {
    if (out.size() != 5) {
        throw std::invalid_argument("Face_surface_type takes five numbers");
    }
    return f.surface_type(out.data());
}

inline bool Face_cylinder_radius(const Face& f, double& radius) {
    return f.cylinder_radius(radius);
}

inline std::unique_ptr<geom::Axis> Face_revolution_axis(const Face& f) {
    geom::Axis axis;
    if (!f.revolution_axis(axis)) {
        return nullptr;
    }
    return std::make_unique<geom::Axis>(axis);
}

inline std::unique_ptr<Wire> Face_outer_wire(const Face& f) {
    Wire wire;
    if (!f.outer_wire(wire)) {
        return nullptr;
    }
    return std::make_unique<Wire>(wire);
}

inline std::unique_ptr<geom::Point> Face_outer_centroid(const Face& f) {
    geom::Point centroid;
    if (!f.outer_centroid(centroid)) {
        return nullptr;
    }
    return std::make_unique<geom::Point>(centroid);
}

inline double Face_tightest_radius(const Face& f, bool outward) {
    return f.tightest_radius(outward);
}

inline std::unique_ptr<geom::Direction> Face_normal_at(const Face& f, const geom::Point& point) {
    geom::Direction normal;
    if (!f.normal_at(point, normal)) {
        return nullptr;
    }
    return std::make_unique<geom::Direction>(normal);
}

inline bool Face_is_seam(const Face& f, const Edge& edge) {
    return f.is_seam(edge);
}

inline bool Face_edge_ends(const Face& f, const Edge& edge, rust::Slice<double> out) {
    if (out.size() != 6) {
        return false;
    }
    return f.edge_ends(edge, out.data());
}

inline bool Face_cylinder_span(const Face& f, rust::Slice<double> out) {
    return out.size() == 7 && f.cylinder_span(out.data());
}

inline std::unique_ptr<Face> Face_whole_surface(const Face& f, const Shape& around) {
    Face whole;
    if (!f.whole_surface(around, whole)) {
        return nullptr;
    }
    return std::make_unique<Face>(whole);
}

inline bool Face_sphere_axes(const Face& f, rust::Slice<double> out) {
    return out.size() == 10 && f.sphere_axes(out.data());
}

inline bool Face_edge_tangent(const Face& f, const Edge& edge, const Vertex& vertex, rust::Slice<double> out) {
    return out.size() == 3 && f.edge_tangent(edge, vertex, out.data());
}
inline std::unique_ptr<std::vector<double>> Face_edge_curve_points(const Face& f, const Edge& edge, std::size_t per) {
    return std::make_unique<std::vector<double>>(f.edge_curve_points(edge, per));
}

inline bool Face_contains_point(const Face& f, const geom::Point& point) {
    return f.contains_point(point);
}

// Builds one planar face from an outer wire and hole wires.
inline std::unique_ptr<Face> Face_from_wires(const Wire& outer, const ShapeList& holes) {
    // MakeFace accepts an open wire, so closure is checked first.
    if (!BRep_Tool::IsClosed(outer.wire)) {
        throw StdFail_NotDone("The outer wire is open");
    }
    BRepBuilderAPI_MakeFace make_face(outer.wire);
    if (!make_face.IsDone()) {
        throw_not_done(make_face);
    }
    const Handle(Geom_Surface) surface = BRep_Tool::Surface(make_face.Face());
    for (const Shape& hole : holes.shapes) {
        if (hole.shape.IsNull()) {
            throw Standard_NullObject("A hole wire is null");
        }
        TopoDS_Wire wire = TopoDS::Wire(hole.shape);
        // Holes run clockwise on the surface, so reverse a wire that alone bounds a finite area.
        BRepBuilderAPI_MakeFace alone(surface, wire, false);
        if (!alone.IsDone()) {
            throw_not_done(alone);
        }
        BRepTopAdaptor_FClass2d classifier(alone.Face(), Precision::PConfusion());
        if (classifier.PerformInfinitePoint() == TopAbs_OUT) {
            wire.Reverse();
        }
        make_face.Add(wire);
    }
    if (!make_face.IsDone()) {
        throw_not_done(make_face);
    }
    return std::make_unique<Face>(Face{make_face.Face()});
}

// FaceIterator wrappers
inline std::unique_ptr<FaceIterator> FaceIterator_create(const Shape& shape) {
    return std::make_unique<FaceIterator>(FaceIterator::create(shape));
}

inline std::unique_ptr<FaceIterator> FaceIterator_clone(const FaceIterator& it) {
    return std::make_unique<FaceIterator>(it.clone());
}

inline bool FaceIterator_more(const FaceIterator& it) {
    return it.more();
}

inline std::unique_ptr<Face> FaceIterator_next(FaceIterator& it) {
    return std::make_unique<Face>(it.next());
}

// VertexIterator wrappers
inline std::unique_ptr<VertexIterator> VertexIterator_create(const Shape& shape) {
    return std::make_unique<VertexIterator>(VertexIterator::create(shape));
}

inline std::unique_ptr<VertexIterator> VertexIterator_clone(const VertexIterator& it) {
    return std::make_unique<VertexIterator>(it.clone());
}

inline bool VertexIterator_more(const VertexIterator& it) {
    return it.more();
}

inline std::unique_ptr<Vertex> VertexIterator_next(VertexIterator& it) {
    return std::make_unique<Vertex>(it.next());
}

// Wire wrappers
inline std::unique_ptr<Wire> Wire_create(WireBuilder& make_wire) {
    return std::make_unique<Wire>(Wire::create(make_wire));
}

inline std::unique_ptr<Wire> Wire_clone(const Wire& w) {
    return std::make_unique<Wire>(w.clone());
}

inline std::unique_ptr<Wire> Wire_transform(const Wire& w, const geom::Transformation& transformation) {
    return std::make_unique<Wire>(w.transform(transformation));
}

// `out` takes how far the wire runs on past the point, then the point level with its end.
inline void Wire_end_by(const Wire& w, const geom::Point& point, rust::Slice<double> out) {
    const SpineEnd end = SpineEnd::by(w.wire, point.point);
    const std::array<double, 4> values{end.past, end.level.X(), end.level.Y(), end.level.Z()};
    std::copy_n(values.begin(), std::min(out.size(), values.size()), out.begin());
}

inline void Wire_build_curves_3d(Wire& w) {
    w.build_curves_3d();
}

// WireBuilder wrappers
inline std::unique_ptr<WireBuilder> WireBuilder_new() {
    return std::make_unique<WireBuilder>();
}

inline std::unique_ptr<WireBuilder> WireBuilder_clone(const WireBuilder& w) {
    return std::make_unique<WireBuilder>(w.clone());
}

inline void WireBuilder_add_edge(WireBuilder& w, const Edge& edge) {
    w.add_edge(edge);
}

inline void WireBuilder_add_wire(WireBuilder& w, const Wire& wire) {
    w.add_wire(wire);
}

// Loft wrappers
inline std::unique_ptr<Loft> Loft_create_solid() {
    return std::make_unique<Loft>(Loft::create_solid());
}

inline std::unique_ptr<Loft> Loft_clone(const Loft& l) {
    return std::make_unique<Loft>(l.clone());
}

inline void Loft_add_wire(Loft& l, const Wire& wire) {
    l.add_wire(wire);
}

inline void Loft_add_vertex(Loft& l, const Vertex& vertex) {
    l.add_vertex(vertex);
}

inline void Loft_ensure_wire_compatibility(Loft& l, bool check) {
    l.ensure_wire_compatibility(check);
}

inline void Loft_follow_turns(Loft& l, bool follow) {
    l.follow_turns(follow);
}

inline std::unique_ptr<Shape> Loft_build(Loft& l) {
    return std::make_unique<Shape>(l.build());
}

inline std::unique_ptr<ShapeList> Loft_modified(const Loft& l, const Shape& sub) {
    return std::make_unique<ShapeList>(modified(&l.loft, sub));
}

inline std::unique_ptr<ShapeList> Loft_generated(const Loft& l, const Shape& sub) {
    return std::make_unique<ShapeList>(l.generated(sub));
}

inline bool Loft_is_deleted(const Loft& l, const Shape& sub) {
    return is_deleted(&l.loft, sub);
}

inline std::unique_ptr<Shape> Loft_first_shape(const Loft& l) {
    return std::make_unique<Shape>(l.first_shape());
}

inline std::unique_ptr<Shape> Loft_last_shape(const Loft& l) {
    return std::make_unique<Shape>(l.last_shape());
}

// Compound wrappers
inline std::unique_ptr<Compound> Compound_new() {
    return std::make_unique<Compound>();
}

inline void Compound_init(Compound& c) {
    c.init();
}

inline void Compound_add_shape(Compound& c, const Shape& shape) {
    c.add_shape(shape);
}

inline std::unique_ptr<Shape> Compound_build(Compound& c) {
    return std::make_unique<Shape>(c.build());
}

// Mesh wrappers
inline size_t Mesh_indices_size(const Mesh& m) {
    return m.indices_size();
}

inline size_t Mesh_vertices_size(const Mesh& m) {
    return m.vertices_size();
}

inline size_t Mesh_indices_at(const Mesh& m, size_t index) {
    return m.indices_at(index);
}

inline std::unique_ptr<geom::Point> Mesh_vertices_at(const Mesh& m, size_t index) {
    return std::make_unique<geom::Point>(m.vertices_at(index));
}

// MappedMesh wrappers
inline std::unique_ptr<MappedMesh> Shape_mesh_mapped(const Shape& s, double deflection, bool with_normals) {
    return std::make_unique<MappedMesh>(s.mesh_mapped(deflection, with_normals));
}

inline void Shape_triangulate(const Shape& s, double deflection) {
    s.triangulate(deflection);
}

inline bool Shape_triangulated(const Shape& s, double deflection) {
    return s.triangulated(deflection);
}

inline const std::vector<double>& MappedMesh_vertices(const MappedMesh& m) {
    return m.vertices;
}

inline const std::vector<float>& MappedMesh_normals(const MappedMesh& m) {
    return m.normals;
}

inline const std::vector<size_t>& MappedMesh_indices(const MappedMesh& m) {
    return m.indices;
}

inline const std::vector<size_t>& MappedMesh_face_starts(const MappedMesh& m) {
    return m.face_starts;
}

inline const std::vector<size_t>& MappedMesh_face_counts(const MappedMesh& m) {
    return m.face_counts;
}

inline const std::vector<double>& MappedMesh_edge_points(const MappedMesh& m) {
    return m.edge_points;
}

inline const std::vector<size_t>& MappedMesh_edge_starts(const MappedMesh& m) {
    return m.edge_starts;
}

inline const std::vector<size_t>& MappedMesh_edge_counts(const MappedMesh& m) {
    return m.edge_counts;
}

inline std::unique_ptr<HiddenLines> HiddenLines_of(const Shape& s, rust::Slice<const double> right, rust::Slice<const double> up, double deflection) {
    if (right.size() != 3 || up.size() != 3) {
        throw std::out_of_range("HiddenLines_of got no 3D directions");
    }
    return std::make_unique<HiddenLines>(HiddenLines::of(s, right.data(), up.data(), deflection));
}
inline const std::vector<double>& HiddenLines_points(const HiddenLines& l) { return l.points; }
inline const std::vector<size_t>& HiddenLines_starts(const HiddenLines& l) { return l.starts; }
inline const std::vector<size_t>& HiddenLines_counts(const HiddenLines& l) { return l.counts; }
inline const std::vector<std::uint8_t>& HiddenLines_kinds(const HiddenLines& l) { return l.kinds; }
inline const std::vector<std::uint8_t>& HiddenLines_hidden(const HiddenLines& l) { return l.hidden; }

} // namespace shape

namespace step {

inline std::unique_ptr<StepWatch> StepWatch_new(rust::Fn<void(std::uint8_t)> report) {
    return std::make_unique<StepWatch>(report);
}

inline std::uint8_t StepWatch_percent(const StepWatch& watch) { return watch.percent; }

// The half keeps a percent from rounding down to the one before.
inline void StepWatch_reach(const StepWatch& watch, std::uint8_t percent) {
    watch.reach((percent + 0.5) / 100.0);
}

inline void StepWatch_stop(const StepWatch& watch) { watch.stopped = true; }

inline bool StepWatch_stopped(const StepWatch& watch) { return watch.stopped; }

// Its three codes, nothing for no color.
inline rust::Vec<std::uint8_t> StepColor_codes(const StepColor& color) {
    rust::Vec<std::uint8_t> codes;
    if (color) {
        std::copy(color->begin(), color->end(), std::back_inserter(codes));
    }
    return codes;
}

inline std::unique_ptr<StepTree> StepTree_read(rust::Slice<const std::uint8_t> bytes,
                                               const StepWatch& watch, bool as_kernel) {
    return read_tree(bytes.data(), bytes.size(), watch, as_kernel);
}

inline bool StepTree_distorts(const StepTree& tree) { return tree.distorts; }

inline std::unique_ptr<StepModel> StepTree_flat(const StepTree& tree) { return flat(tree); }

inline std::size_t StepTree_products(const StepTree& tree) { return tree.products.size(); }

inline rust::String StepTree_product_name(const StepTree& tree, std::size_t product) {
    return rust::String::lossy(tree.products.at(product).name);
}

inline bool StepTree_is_assembly(const StepTree& tree, std::size_t product) {
    return tree.products.at(product).assembly;
}

inline const std::vector<occara::shape::Shape>& StepTree_solids(const StepTree& tree,
                                                                std::size_t product) {
    return tree.products.at(product).solids;
}

inline rust::Vec<std::uint8_t> StepTree_solid_color(const StepTree& tree, std::size_t product,
                                                    std::size_t index) {
    return StepColor_codes(tree.products.at(product).colors.at(index));
}

inline std::size_t StepTree_skipped(const StepTree& tree, std::size_t product) {
    return tree.products.at(product).skipped;
}

// What the product at `parent` places, or the file itself for the number of products.
inline const std::vector<StepOccurrence>& StepTree_placed(const StepTree& tree,
                                                          std::size_t parent) {
    return parent == tree.products.size() ? tree.roots : tree.products.at(parent).occurrences;
}

inline std::size_t StepTree_occurrences(const StepTree& tree, std::size_t parent) {
    return StepTree_placed(tree, parent).size();
}

inline rust::String StepTree_occurrence_name(const StepTree& tree, std::size_t parent,
                                             std::size_t index) {
    return rust::String::lossy(StepTree_placed(tree, parent).at(index).name);
}

inline std::size_t StepTree_occurrence_product(const StepTree& tree, std::size_t parent,
                                               std::size_t index) {
    return StepTree_placed(tree, parent).at(index).product;
}

inline rust::Vec<std::uint8_t> StepTree_occurrence_color(const StepTree& tree, std::size_t parent,
                                                         std::size_t index) {
    return StepColor_codes(StepTree_placed(tree, parent).at(index).color);
}

// The rows of the rigid part of the placement, its last column the translation, then its scale.
inline rust::Vec<double> StepTree_occurrence_placement(const StepTree& tree, std::size_t parent,
                                                       std::size_t index) {
    const gp_Trsf trsf = StepTree_placed(tree, parent).at(index).placement.Transformation();
    const gp_Mat& turned = trsf.HVectorialPart();
    rust::Vec<double> values;
    for (int row = 1; row <= 3; ++row) {
        for (int column = 1; column <= 3; ++column) {
            values.push_back(turned.Value(row, column));
        }
        values.push_back(trsf.TranslationPart().Coord(row));
    }
    values.push_back(trsf.ScaleFactor());
    return values;
}

inline rust::Vec<rust::String> StepTree_missing_files(const StepTree& tree) {
    rust::Vec<rust::String> files;
    for (const std::string& file : tree.missing_files) {
        files.push_back(rust::String::lossy(file));
    }
    return files;
}

inline const std::vector<occara::shape::Shape>& StepModel_solids(const StepModel& model) {
    return model.solids;
}

inline rust::String StepModel_name(const StepModel& model, std::size_t index) {
    return rust::String(model.names.at(index));
}

inline rust::Vec<std::uint8_t> StepModel_color(const StepModel& model, std::size_t index) {
    return StepColor_codes(model.colors.at(index));
}

inline std::size_t StepModel_skipped(const StepModel& model) {
    return model.skipped;
}

inline std::unique_ptr<StepWriter> StepWriter_new() {
    return std::make_unique<StepWriter>();
}

inline std::size_t StepWriter_part(StepWriter& writer, rust::Str name, const occara::shape::Shape& shape,
                                   rust::Slice<const double> color) {
    writer.products.push_back(
        StepProduct{std::string(name), shape.shape, {color.begin(), color.end()}, {}});
    return writer.products.size() - 1;
}

inline std::size_t StepWriter_assembly(StepWriter& writer, rust::Str name) {
    writer.products.push_back(StepProduct{std::string(name), TopoDS_Shape(), {}, {}});
    return writer.products.size() - 1;
}

// Throws when an index is out of range or the rows are no rigid placement.
inline void StepWriter_place(StepWriter& writer, std::size_t assembly, std::size_t product,
                             rust::Slice<const double> rows) {
    if (assembly >= writer.products.size() || product >= writer.products.size() ||
        rows.size() != 12) {
        throw std::out_of_range("StepWriter_place got an unknown product or no 3x4 placement");
    }
    gp_Trsf trsf;
    trsf.SetValues(rows[0], rows[1], rows[2], rows[3], rows[4], rows[5], rows[6], rows[7],
                   rows[8], rows[9], rows[10], rows[11]);
    writer.products[assembly].components.emplace_back(product, trsf);
}

inline rust::Vec<std::uint8_t> StepWriter_write(const StepWriter& writer) {
    rust::Vec<std::uint8_t> bytes;
    for (const std::uint8_t byte : write(writer)) {
        bytes.push_back(byte);
    }
    return bytes;
}

} // namespace step
} // namespace occara

// MakeBottle wrapper (in global namespace)
#include "internal/MakeBottle.hpp"

inline std::unique_ptr<occara::shape::Shape> MakeBottle_wrapper(double theWidth, double theHeight, double theThickness) {
    return std::make_unique<occara::shape::Shape>(MakeBottle(theWidth, theHeight, theThickness));
}

#include "geom.hpp"
#include <gp.hxx>
#include <gp_Pln.hxx>
#include "GC_MakeSegment2d.hxx"
#include <Standard_ConstructionError.hxx>
#include <Standard_DomainError.hxx>
#include <Standard_TypeMismatch.hxx>
#include <StdFail_NotDone.hxx>
#include <cmath>
#include <string>

namespace occara::geom {

// Point

Point Point::create(double x, double y, double z) {
  return Point{gp_Pnt(x, y, z)};
}

Point Point::clone() const { return *this; }

void Point::get_coordinates(double &x, double &y,
                            double &z) const {
  x = point.X();
  y = point.Y();
  z = point.Z();
}

double Point::x() const { return point.X(); }
double Point::y() const { return point.Y(); }
double Point::z() const { return point.Z(); }

// Point2D

Point2D Point2D::create(double x, double y) {
  return Point2D{gp_Pnt2d(x, y)};
}

Point2D Point2D::clone() const { return *this; }

void Point2D::get_coordinates(double &x, double &y) const {
  x = point.X();
  y = point.Y();
}

double Point2D::x() const { return point.X(); }
double Point2D::y() const { return point.Y(); }

// Vector

Vector Vector::create(double x, double y, double z) {
  return Vector{gp_Vec(x, y, z)};
}

Vector Vector::clone() const { return *this; }

// Direction

Direction Direction::create(double x, double y, double z) {
  if (x * x + y * y + z * z <= gp::Resolution() * gp::Resolution()) {
    throw Standard_ConstructionError("The vector is too short to have a direction");
  }
  return Direction{gp_Dir(x, y, z)};
}

Direction Direction::clone() const { return *this; }

void Direction::get_components(double &x, double &y,
                               double &z) const {
  x = direction.X();
  y = direction.Y();
  z = direction.Z();
}

// Direction2D

Direction2D Direction2D::create(double x, double y) {
  if (x * x + y * y <= gp::Resolution() * gp::Resolution()) {
    throw Standard_ConstructionError("The vector is too short to have a direction");
  }
  return Direction2D{gp_Dir2d(x, y)};
}

Direction2D Direction2D::clone() const { return *this; }

void Direction2D::get_components(double &x, double &y) const {
  x = direction.X();
  y = direction.Y();
}

// Axis

Axis Axis::create(const Point &origin, const Direction &direction) {
  return Axis{gp_Ax1(origin.point, direction.direction)};
}

Axis Axis::clone() const { return *this; }

Point Axis::location() const { return Point{axis.Location()}; }

Direction Axis::direction() const { return Direction{axis.Direction()}; }

// Axis2D

Axis2D Axis2D::create(const Point2D &origin, const Direction2D &direction) {
  return Axis2D{gp_Ax2d(origin.point, direction.direction)};
}

Axis2D Axis2D::clone() const { return *this; }

Point2D Axis2D::location() const { return Point2D{axis.Location()}; }

Direction2D Axis2D::direction() const { return Direction2D{axis.Direction()}; }

// PlaneAxis

PlaneAxis PlaneAxis::create(const Point &origin, const Direction &direction) {
  return PlaneAxis{gp_Ax2(origin.point, direction.direction)};
}

PlaneAxis PlaneAxis::create_with_x(const Point &origin,
                                   const Direction &direction,
                                   const Direction &x) {
  if (direction.direction.IsParallel(x.direction, 1e-12)) {
    throw Standard_ConstructionError("The x axis runs along the direction");
  }
  return PlaneAxis{gp_Ax2(origin.point, direction.direction, x.direction)};
}

PlaneAxis PlaneAxis::clone() const { return *this; }

Point PlaneAxis::location() const { return Point{axis.Location()}; }

Direction PlaneAxis::direction() const { return Direction{axis.Direction()}; }

// SpaceAxis

SpaceAxis SpaceAxis::create(const Point &origin, const Direction &direction) {
  return SpaceAxis{gp_Ax3(origin.point, direction.direction)};
}

SpaceAxis SpaceAxis::clone() const { return *this; }

Point SpaceAxis::location() const { return Point{axis.Location()}; }

Direction SpaceAxis::direction() const { return Direction{axis.Direction()}; }

// TrimmedCurve

namespace {
// Value() of a maker that found nothing throws without saying why.
template <typename Maker> const auto &value_of(const Maker &maker, const char *name) {
  if (!maker.IsDone()) {
    throw StdFail_NotDone((std::string(name) + " found no curve through these points").c_str());
  }
  return maker.Value();
}
} // namespace

TrimmedCurve TrimmedCurve::arc_of_circle(const Point &p1, const Point &p2,
                                         const Point &p3) {
  return TrimmedCurve{value_of(GC_MakeArcOfCircle(p1.point, p2.point, p3.point),
                               "GC_MakeArcOfCircle")};
}

TrimmedCurve TrimmedCurve::line(const Point &p1, const Point &p2) {
  // GC_MakeSegment trims its line unchecked, which is null for points gce_MakeLin calls confused.
  if (!(p1.point.Distance(p2.point) > gp::Resolution())) {
    throw StdFail_NotDone("GC_MakeSegment found no line through these points");
  }
  return TrimmedCurve{GC_MakeSegment(p1.point, p2.point).Value()};
}

TrimmedCurve TrimmedCurve::clone() const { return *this; }

// TrimmedCurve2D

TrimmedCurve2D TrimmedCurve2D::line(const Point2D &p1, const Point2D &p2) {
  return TrimmedCurve2D{value_of(GC_MakeSegment2d(p1.point, p2.point), "GC_MakeSegment2d")};
}

TrimmedCurve2D TrimmedCurve2D::clone() const { return *this; }

// Curve2D
Curve2D Curve2D::from_trimmed_curve2d(const TrimmedCurve2D &curve) {
  return Curve2D{const_cast<TrimmedCurve2D &>(curve).curve};
}

Curve2D Curve2D::clone() const { return *this; }

TrimmedCurve2D Curve2D::trim(double u1, double u2) const {
  // Geom2d_TrimmedCurve::SetTrim and Reverse call each other forever on a NaN bound.
  if (std::isnan(u1) || std::isnan(u2)) {
    throw Standard_DomainError("Geom2d_TrimmedCurve got a parameter that is not a number");
  }
  return TrimmedCurve2D{new Geom2d_TrimmedCurve(curve, u1, u2)};
}

// Ellipse2D

Ellipse2D Ellipse2D::create(const Axis2D &axis, double major_radius,
                            double minor_radius) {
  return Ellipse2D{new Geom2d_Ellipse(axis.axis, major_radius, minor_radius)};
}

Ellipse2D Ellipse2D::clone() const { return *this; }

Point2D Ellipse2D::value(double u) const {
  return Point2D{ellipse->Value(u)};
}

Curve2D Ellipse2D::curve() const {
  return Curve2D{const_cast<Ellipse2D &>(*this).ellipse};
}

// Plane

Plane Plane::clone() const { return *this; }

Point Plane::location() const { return Point{plane->Location()}; }

Direction Plane::axis() const {
  return Direction{plane->Pln().Axis().Direction()};
}

Direction Plane::surface_normal() const {
  const gp_Ax3 &position = plane->Position();
  return Direction{position.XDirection().Crossed(position.YDirection())};
}

// Surface

Surface Surface::from_cylindrical_surface(const CylindricalSurface &surface) {
  return Surface{const_cast<CylindricalSurface &>(surface).surface};
}

Surface Surface::clone() const { return *this; }

bool Surface::is_plane() const {
  return !surface.IsNull() && surface->DynamicType() == STANDARD_TYPE(Geom_Plane);
}

Plane Surface::as_plane() const {
  Handle(Geom_Plane) plane = Handle(Geom_Plane)::DownCast(surface);
  if (plane.IsNull()) {
    throw Standard_TypeMismatch("The surface is not a Geom_Plane");
  }
  return Plane{plane};
}

// Transformation

Transformation Transformation::clone() const { return *this; }

void Transformation::mirror(const Axis &axis) {
  transformation.SetMirror(axis.axis);
}

void Transformation::mirror_plane(const PlaneAxis &plane) {
  transformation.SetMirror(plane.axis);
}

void Transformation::translate(const Vector &vector) {
  transformation.SetTranslation(vector.vector);
}

void Transformation::rotate(const Axis &axis, double angle) {
  transformation.SetRotation(axis.axis, angle);
}

void Transformation::scale(const Point &center, double factor) {
  transformation.SetScale(center.point, factor);
}

// CylindricalSurface

CylindricalSurface CylindricalSurface::create(const PlaneAxis &axis,
                                              double radius) {
  return CylindricalSurface{new Geom_CylindricalSurface(axis.axis, radius)};
}

CylindricalSurface CylindricalSurface::clone() const { return *this; }

} // namespace occara::geom

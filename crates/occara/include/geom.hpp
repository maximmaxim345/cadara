#pragma once
#include "GC_MakeArcOfCircle.hxx"
#include "GC_MakeSegment.hxx"
#include "Geom2d_Ellipse.hxx"
#include "Geom2d_TrimmedCurve.hxx"
#include "Geom_CylindricalSurface.hxx"
#include "Geom_Plane.hxx"
#include "Geom_Surface.hxx"
#include "Geom_TrimmedCurve.hxx"
#include "gp_Ax1.hxx"
#include "gp_Ax2.hxx"
#include "gp_Dir2d.hxx"
#include "gp_Pnt.hxx"
#include "gp_Pnt2d.hxx"

namespace occara::geom {

// Forward declarations
struct Point;
struct Point2D;
struct Vector;
struct Direction;
struct Direction2D;
struct Axis;
struct Axis2D;
struct PlaneAxis;
struct SpaceAxis;
struct TrimmedCurve;
struct TrimmedCurve2D;
struct Curve2D;
struct Ellipse2D;
struct Plane;
struct Surface;
struct Transformation;
struct CylindricalSurface;

struct Point {
  gp_Pnt point;

  static Point create(double x, double y, double z);
  Point clone() const;

  void get_coordinates(double &x, double &y,
                       double &z) const;
  double x() const;
  double y() const;
  double z() const;
};

struct Point2D {
  gp_Pnt2d point;

  static Point2D create(double x, double y);
  Point2D clone() const;

  void get_coordinates(double &x, double &y) const;
  double x() const;
  double y() const;
};

struct Vector {
  gp_Vec vector;

  static Vector create(double x, double y, double z);
  Vector clone() const;
};

struct Direction {
  gp_Dir direction;

  static Direction create(double x, double y, double z);
  Direction clone() const;

  void get_components(double &x, double &y,
                      double &z) const;
};

struct Direction2D {
  gp_Dir2d direction;

  static Direction2D create(double x, double y);
  Direction2D clone() const;

  void get_components(double &x, double &y) const;
};

struct Axis {
  gp_Ax1 axis;

  static Axis create(const Point &origin, const Direction &direction);
  Axis clone() const;

  Point location() const;
  Direction direction() const;
};

struct Axis2D {
  gp_Ax2d axis;

  static Axis2D create(const Point2D &origin, const Direction2D &direction);
  Axis2D clone() const;

  Point2D location() const;
  Direction2D direction() const;
};

struct PlaneAxis {
  gp_Ax2 axis;

  static PlaneAxis create(const Point &origin, const Direction &direction);
  static PlaneAxis create_with_x(const Point &origin, const Direction &direction,
                                 const Direction &x);
  PlaneAxis clone() const;

  Point location() const;
  Direction direction() const;
};

struct SpaceAxis {
  gp_Ax3 axis;

  static SpaceAxis create(const Point &origin, const Direction &direction);
  SpaceAxis clone() const;

  Point location() const;
  Direction direction() const;
};

struct TrimmedCurve {
  Handle(Geom_TrimmedCurve) curve;

  static TrimmedCurve arc_of_circle(const Point &p1, const Point &p2,
                                    const Point &p3);
  static TrimmedCurve line(const Point &p1, const Point &p2);
  TrimmedCurve clone() const;
};

struct TrimmedCurve2D {
  Handle(Geom2d_TrimmedCurve) curve;

  static TrimmedCurve2D line(const Point2D &p1, const Point2D &p2);
  TrimmedCurve2D clone() const;
};

struct Curve2D {
  Handle(Geom2d_Curve) curve;

  static Curve2D from_trimmed_curve2d(const TrimmedCurve2D &curve);
  Curve2D clone() const;

  TrimmedCurve2D trim(double u1, double u2) const;
};

struct Ellipse2D {
  Handle(Geom2d_Ellipse) ellipse;

  static Ellipse2D create(const Axis2D &axis, double major_radius,
                          double minor_radius);
  Ellipse2D clone() const;

  Point2D value(double u) const;
  Curve2D curve() const;
};

struct Plane {
  Handle(Geom_Plane) plane;

  Plane clone() const;

  Point location() const;
  Direction axis() const;
  Direction surface_normal() const;
};

struct Surface {
  Handle(Geom_Surface) surface;

  static Surface from_cylindrical_surface(const CylindricalSurface &surface);
  Surface clone() const;

  bool is_plane() const;
  Plane as_plane() const;
};

struct Transformation {
  gp_Trsf transformation;

  Transformation clone() const;

  void mirror(const Axis &axis);
  void mirror_plane(const PlaneAxis &plane);
  void translate(const Vector &vector);
  void rotate(const Axis &axis, double angle);
  void scale(const Point &center, double factor);
};

struct CylindricalSurface {
  Handle(Geom_CylindricalSurface) surface;

  static CylindricalSurface create(const PlaneAxis &axis, double radius);
  CylindricalSurface clone() const;
};

} // namespace occara::geom

#include "step.hpp"
#include <BRepBuilderAPI_Copy.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <BRepGProp.hxx>
#include <GProp_GProps.hxx>
#include <IFSelect_ReturnStatus.hxx>
#include <Interface_EntityIterator.hxx>
#include <Interface_Graph.hxx>
#include <Interface_InterfaceModel.hxx>
#include <Message_ProgressIndicator.hxx>
#include <STEPCAFControl_Reader.hxx>
#include <STEPCAFControl_Writer.hxx>
#include <STEPConstruct_ExternRefs.hxx>
#include <Standard_Failure.hxx>
#include <StdFail_NotDone.hxx>
#include <StepBasic_Document.hxx>
#include <StepBasic_DocumentFile.hxx>
#include <StepBasic_ExternalIdentificationAssignment.hxx>
#include <StepBasic_ExternalSource.hxx>
#include <StepBasic_ProductDefinition.hxx>
#include <StepBasic_ProductDefinitionWithAssociatedDocuments.hxx>
#include <StepBasic_SourceItem.hxx>
#include <StepData_SelectNamed.hxx>
#include <StepGeom_CartesianPoint.hxx>
#include <StepGeom_CartesianTransformationOperator3d.hxx>
#include <StepGeom_Direction.hxx>
#include <StepRepr_NextAssemblyUsageOccurrence.hxx>
#include <TCollection_HAsciiString.hxx>
#include <NCollection_DataMap.hxx>
#include <NCollection_Sequence.hxx>
#include <Quantity_Color.hxx>
#include <TDF_Label.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Document.hxx>
#include <TopExp_Explorer.hxx>
#include <TopoDS_Iterator.hxx>
#include <TransferBRep.hxx>
#include <Transfer_TransientProcess.hxx>
#include <NCollection_Map.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <UnitsMethods_LengthUnit.hxx>
#include <XCAFApp_Application.hxx>
#include <XCAFDoc_ColorTool.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <XSControl_TransferReader.hxx>
#include <XSControl_WorkSession.hxx>
#include <gp.hxx>
#include <gp_XYZ.hxx>
#include <algorithm>
#include <cmath>
#include <sstream>
#include <streambuf>
#if !defined(__wasm__)
#include <atomic>
#include <chrono>
#include <memory>
#include <mutex>
#endif

namespace occara::step {

namespace {

#if !defined(__wasm__)
// The XCAF application and the STEP translators share unguarded global state.
std::timed_mutex translating;
// Whether a read holds the lock, which takes as long as the file is large.
std::atomic<bool> reading{false};
#endif

std::string label_name(const TDF_Label &label) {
  Handle(TDataStd_Name) name;
  if (!label.FindAttribute(TDataStd_Name::GetID(), name)) {
    return {};
  }
  const TCollection_ExtendedString &text = name->Get();
  std::string utf8(text.LengthOfCString(), '\0');
  Standard_PCharacter buffer = utf8.data();
  utf8.resize(text.ToUTF8CString(buffer));
  return utf8;
}

// The color set on `label` itself.
StepColor surface_color(const TDF_Label &label) {
  Quantity_Color color;
  if (!XCAFDoc_ColorTool::GetColor(label, XCAFDoc_ColorSurf, color) &&
      !XCAFDoc_ColorTool::GetColor(label, XCAFDoc_ColorGen, color)) {
    return std::nullopt;
  }
  double red = 0.0;
  double green = 0.0;
  double blue = 0.0;
  color.Values(red, green, blue, Quantity_TOC_sRGB);
  // A value halfway between two codes, like the common 0.5, goes up whatever way the platform rounds.
  const auto code = [](double value) {
    return static_cast<std::uint8_t>(std::clamp(value, 0.0, 1.0) * 255.0 + 0.501);
  };
  return std::array{code(red), code(green), code(blue)};
}

using ShapeColors =
    NCollection_DataMap<TopoDS_Shape, StepColor, TopTools_ShapeMapHasher>;

// The colors set on solids and faces of the part of `label`.
ShapeColors inner_colors(const TDF_Label &label) {
  ShapeColors colors;
  NCollection_Sequence<TDF_Label> inner;
  XCAFDoc_ShapeTool::GetSubShapes(label, inner);
  for (NCollection_Sequence<TDF_Label>::Iterator each(inner); each.More(); each.Next()) {
    if (const StepColor color = surface_color(each.Value())) {
      colors.Bind(XCAFDoc_ShapeTool::GetShape(each.Value()), color);
    }
  }
  return colors;
}

// The color most of the surface of `solid` has, none where most of it has none or a face can't
// be measured.
StepColor face_color(const TopoDS_Shape &solid, const ShapeColors &colors) {
  std::vector<std::pair<StepColor, double>> areas;
  std::vector<std::pair<TopoDS_Shape, std::size_t>> faces;
  for (TopExp_Explorer face(solid, TopAbs_FACE); face.More(); face.Next()) {
    const StepColor *own = colors.Seek(face.Current());
    const StepColor color = own != nullptr ? *own : std::nullopt;
    const auto known = std::find_if(areas.begin(), areas.end(),
                                    [&](const auto &area) { return area.first == color; });
    faces.emplace_back(face.Current(), known - areas.begin());
    if (known == areas.end()) {
      areas.emplace_back(color, 0.0);
    }
  }
  if (areas.size() < 2) {
    return areas.empty() ? std::nullopt : areas.front().first;
  }
  try {
    for (const auto &[face, color] : faces) {
      GProp_GProps properties;
      BRepGProp::SurfaceProperties(face, properties);
      const double area = std::abs(properties.Mass());
      if (!std::isfinite(area)) {
        return std::nullopt;
      }
      areas[color].second += area;
    }
  } catch (const Standard_Failure &) {
    return std::nullopt;
  }
  // Areas equal but for rounding give the color of the first face, on every platform.
  constexpr double ROUNDING = 1e-6;
  const auto *widest = &areas.front();
  for (const auto &area : areas) {
    if (area.second > widest->second * (1.0 + ROUNDING)) {
      widest = &area;
    }
  }
  return widest->first;
}

// Shares of the read each stage takes, measured on files of 5 to 200 MB.
constexpr double PARSED = 0.13;
constexpr double LOADED = 0.4;

// The bytes of a file in windows, so the parser can be stopped and its progress seen.
class WatchedBytes : public std::streambuf {
public:
  WatchedBytes(const std::uint8_t *data, std::size_t len, const StepWatch &watch)
      : next(const_cast<char *>(reinterpret_cast<const char *>(data))),
        end(next + len), len(len), watch(watch) {}

protected:
  int_type underflow() override {
    if (next == end || watch.stopped) {
      return traits_type::eof();
    }
    const std::ptrdiff_t window = std::min<std::ptrdiff_t>(end - next, 1 << 16);
    setg(next, next, next + window);
    next += window;
    watch.reach(PARSED * (1.0 - static_cast<double>(end - next) / static_cast<double>(len)));
    return traits_type::to_int_type(*gptr());
  }

private:
  char *next;
  char *end;
  std::size_t len;
  const StepWatch &watch;
};

class TransferProgress : public Message_ProgressIndicator {
public:
  explicit TransferProgress(const StepWatch &watch) : watch(watch) {}

  bool UserBreak() override { return watch.stopped; }

  void Show(const Message_ProgressScope &, bool) override {
    watch.reach(LOADED + (1.0 - LOADED) * GetPosition());
  }

private:
  const StepWatch &watch;
};

gp_XYZ ratios(const Handle(StepGeom_Direction) & direction) {
  gp_XYZ read(0.0, 0.0, 0.0);
  for (int i = 1; i <= std::min(direction->NbDirectionRatios(), 3); ++i) {
    read.SetCoord(i, direction->DirectionRatiosValue(i));
  }
  const double length = read.Modulus();
  return length > gp::Resolution() ? read / length : read;
}

Handle(StepGeom_Direction) direction(const gp_XYZ &along) {
  const Handle(StepGeom_Direction) written = new StepGeom_Direction();
  written->Init3D(new TCollection_HAsciiString(""), along.X(), along.Y(), along.Z());
  return written;
}

// Whether the axes of an operator mirror, and then its first and third axis.
bool mirrors(const Handle(StepGeom_CartesianTransformationOperator3d) & op, gp_XYZ &x, gp_XYZ &z) {
  constexpr double FLAT = 1e-7;
  if (op->Axis2().IsNull()) {
    return false;
  }
  x = op->Axis1().IsNull() ? gp_XYZ(1.0, 0.0, 0.0) : ratios(op->Axis1());
  const gp_XYZ y = ratios(op->Axis2());
  // A third axis left out is the Z axis, but files that turn a part this way mean a right handed frame.
  if (op->Axis3().IsNull() && (std::abs(x.Z()) > FLAT || std::abs(y.Z()) > FLAT)) {
    return false;
  }
  z = op->Axis3().IsNull() ? gp_XYZ(0.0, 0.0, 1.0) : ratios(op->Axis3());
  return x.Crossed(y).Dot(z) < -FLAT;
}

// The kernel reads an operator without the mirror its second axis tells, and divides by its
// scale. The operator is rewritten so that this gives the placement the file means. A mirror is
// a turned frame scaled by a negative factor. Says whether the model holds such operators, and
// leaves them as they are unless `rewrite`.
bool correct_operators(const Handle(Interface_InterfaceModel) & model, bool rewrite) {
  bool found = false;
  for (int i = 1; i <= model->NbEntities(); ++i) {
    const auto op = Handle(StepGeom_CartesianTransformationOperator3d)::DownCast(model->Value(i));
    if (op.IsNull() || op->LocalOrigin().IsNull()) {
      continue;
    }
    double scale = op->HasScale() ? op->Scale() : 1.0;
    if (std::abs(scale) <= gp::Resolution()) {
      continue;
    }
    gp_XYZ x;
    gp_XYZ z;
    const bool mirrored = mirrors(op, x, z);
    if (!mirrored && scale == 1.0) {
      continue;
    }
    found = true;
    if (!rewrite) {
      continue;
    }
    if (mirrored) {
      op->SetAxis1(direction(x.Reversed()));
      op->SetAxis3(direction(z.Reversed()));
      scale = -scale;
    }
    if (scale == 1.0) {
      continue;
    }
    gp_XYZ origin(0.0, 0.0, 0.0);
    for (int axis = 1; axis <= std::min(op->LocalOrigin()->NbCoordinates(), 3); ++axis) {
      origin.SetCoord(axis, op->LocalOrigin()->CoordinatesValue(axis) / scale);
    }
    const Handle(StepGeom_CartesianPoint) point = new StepGeom_CartesianPoint();
    point->Init3D(new TCollection_HAsciiString(""), origin.X(), origin.Y(), origin.Z());
    op->SetLocalOrigin(point);
    op->SetScale(1.0 / scale);
  }
  return found;
}

// The kernel names a placement without a name by its id, which counts the placements.
void clear_unnamed_placements(const Handle(Interface_InterfaceModel) & model) {
  const Handle(TCollection_HAsciiString) none = new TCollection_HAsciiString("");
  for (int i = 1; i <= model->NbEntities(); ++i) {
    const auto placed = Handle(StepRepr_NextAssemblyUsageOccurrence)::DownCast(model->Value(i));
    if (!placed.IsNull() && (placed->Name().IsNull() || placed->Name()->UsefullLength() == 0)) {
      placed->SetId(none);
    }
  }
}

bool given(const Handle(TCollection_HAsciiString) & text) {
  return !text.IsNull() && !text->IsEmpty();
}

// The name of the file `document` stands for, as the kernel reads it, whose own function also
// looks the name up on this machine.
std::string file_name(const Handle(StepBasic_DocumentFile) & document,
                      const Interface_Graph &graph) {
  Interface_EntityIterator sharings = graph.Sharings(document);
  for (sharings.Start(); sharings.More(); sharings.Next()) {
    const auto external =
        Handle(StepBasic_ExternalIdentificationAssignment)::DownCast(sharings.Value());
    if (external.IsNull()) {
      continue;
    }
    // Some files give the reference of an entity here.
    if (given(external->AssignedId()) && external->AssignedId()->Value(1) != '#') {
      return external->AssignedId()->ToCString();
    }
    if (!external->Source().IsNull()) {
      const auto source =
          Handle(StepData_SelectNamed)::DownCast(external->Source()->SourceId().Value());
      if (!source.IsNull() && source->Kind() == 6 && source->String()[0] != '\0') {
        return source->String();
      }
    }
    break;
  }
  if (given(document->Id())) {
    return document->Id()->ToCString();
  }
  return given(document->Name()) ? document->Name()->ToCString() : "";
}

struct ExternalFile {
  std::string name;
  Handle(StepBasic_ProductDefinition) product;
};

// The files the products of the model refer to, taken out of it, since the reader would open
// those it finds on this machine and the same project would build differently on another.
std::vector<ExternalFile> take_external_files(const Handle(XSControl_WorkSession) & session) {
  STEPConstruct_ExternRefs references(session);
  references.LoadExternRefs();
  std::vector<ExternalFile> files;
  if (references.NbExternRefs() == 0) {
    return files;
  }
  for (int i = 1; i <= references.NbExternRefs(); ++i) {
    const Handle(StepBasic_ProductDefinition) product = references.ProdDef(i);
    if (product.IsNull()) {
      continue;
    }
    std::string name;
    const auto documents =
        Handle(StepBasic_ProductDefinitionWithAssociatedDocuments)::DownCast(product);
    if (!references.DocFile(i).IsNull()) {
      name = file_name(references.DocFile(i), references.Graph());
    } else if (!documents.IsNull() && !documents->DocIds().IsNull()) {
      for (int id = 1; id <= documents->NbDocIds() && name.empty(); ++id) {
        if (given(documents->DocIdsValue(id)->Name())) {
          name = documents->DocIdsValue(id)->Name()->ToCString();
        }
      }
    }
    if (!name.empty()) {
      files.push_back({name, product});
    }
  }
  const Handle(TCollection_HAsciiString) none = new TCollection_HAsciiString("");
  const Handle(Interface_InterfaceModel) model = session->Model();
  for (int i = 1; i <= model->NbEntities(); ++i) {
    const Handle(Standard_Transient) &entity = model->Value(i);
    if (const auto document = Handle(StepBasic_Document)::DownCast(entity);
        !document.IsNull()) {
      document->SetId(none);
      document->SetName(none);
    } else if (const auto external =
                   Handle(StepBasic_ExternalIdentificationAssignment)::DownCast(entity);
               !external.IsNull()) {
      external->SetAssignedId(none);
      external->SetSource(Handle(StepBasic_ExternalSource)());
    }
  }
  return files;
}

// The names of `files` whose product came in without a shape. A product with one refers to a
// drawing or the like.
std::vector<std::string> missing_files(const std::vector<ExternalFile> &files,
                                       const Handle(XSControl_WorkSession) & session) {
  std::vector<std::string> missing;
  for (const ExternalFile &file : files) {
    const TopoDS_Shape shape = TransferBRep::ShapeResult(
        session->TransferReader()->TransientProcess(), file.product);
    const bool empty = shape.IsNull() || !TopoDS_Iterator(shape).More();
    if (empty && std::find(missing.begin(), missing.end(), file.name) == missing.end()) {
      missing.push_back(file.name);
    }
  }
  return missing;
}

// `solid` moved by `location`. A scale or a mirror goes into its geometry, since the modeling
// algorithms expect locations that only move, unless the tree is `as_kernel` reads it.
occara::shape::Shape moved(const TopoDS_Shape &solid, const TopLoc_Location &location,
                           bool as_kernel) {
  const TopLoc_Location placed = location * solid.Location();
  const gp_Trsf trsf = placed.Transformation();
  if (as_kernel || std::abs(trsf.ScaleFactor() - 1.0) <= TopLoc_Location::ScalePrec()) {
    return occara::shape::Shape{solid.Moved(location)};
  }
  return occara::shape::Shape{
      BRepBuilderAPI_Transform(solid.Located(TopLoc_Location()), trsf, true).Shape()};
}

using Indices = NCollection_DataMap<TDF_Label, std::size_t>;

StepOccurrence collect(const TDF_Label &label, StepTree &tree, Indices &indices) {
  TDF_Label part = label;
  TopLoc_Location placement;
  StepColor color;
  if (XCAFDoc_ShapeTool::IsReference(label)) {
    XCAFDoc_ShapeTool::GetReferredShape(label, part);
    placement = XCAFDoc_ShapeTool::GetLocation(label);
    color = surface_color(label);
  }
  const std::string name = label_name(label);
  if (const std::size_t *known = indices.Seek(part)) {
    return {name, *known, placement, color};
  }
  const std::size_t index = tree.products.size();
  indices.Bind(part, index);
  tree.products.emplace_back();
  StepTreeProduct product;
  product.name = label_name(part);
  product.assembly = XCAFDoc_ShapeTool::IsAssembly(part);
  if (product.assembly) {
    NCollection_Sequence<TDF_Label> components;
    XCAFDoc_ShapeTool::GetComponents(part, components);
    for (int i = 1; i <= components.Length(); ++i) {
      product.occurrences.push_back(collect(components.Value(i), tree, indices));
    }
  } else {
    const TopoDS_Shape shape = XCAFDoc_ShapeTool::GetShape(part);
    const StepColor whole = surface_color(part);
    const ShapeColors inner = inner_colors(part);
    for (TopExp_Explorer solid(shape, TopAbs_SOLID); solid.More(); solid.Next()) {
      StepColor own = whole;
      if (const StepColor *set = inner.Seek(solid.Current())) {
        own = *set;
      } else if (!own && !inner.IsEmpty()) {
        own = face_color(solid.Current(), inner);
      }
      product.colors.push_back(own);
      product.solids.push_back(moved(solid.Current(), TopLoc_Location(), tree.as_kernel));
    }
    for (TopExp_Explorer shell(shape, TopAbs_SHELL, TopAbs_SOLID); shell.More();
         shell.Next()) {
      ++product.skipped;
    }
    for (TopExp_Explorer face(shape, TopAbs_FACE, TopAbs_SHELL); face.More();
         face.Next()) {
      ++product.skipped;
    }
  }
  tree.products[index] = std::move(product);
  return {name, index, placement, color};
}

// Adds what `occurrence` places, in the color `around` where an occurrence around it has one.
void place(const StepTree &tree, const StepOccurrence &occurrence,
           const TopLoc_Location &location, const StepColor &around, StepModel &model) {
  const StepTreeProduct &product = tree.products[occurrence.product];
  const TopLoc_Location placed = location * occurrence.placement;
  const StepColor color = around ? around : occurrence.color;
  for (const StepOccurrence &inner : product.occurrences) {
    place(tree, inner, placed, color, model);
  }
  for (std::size_t i = 0; i < product.solids.size(); ++i) {
    model.solids.push_back(moved(product.solids[i].shape, placed, tree.as_kernel));
    model.names.push_back(product.name);
    model.colors.push_back(color ? color : product.colors[i]);
  }
  model.skipped += product.skipped;
}

} // namespace

void StepWatch::reach(double fraction) const {
  const auto reached = static_cast<std::uint8_t>(std::clamp(fraction, 0.0, 1.0) * 100.0);
  if (reached > percent) {
    percent = reached;
    report(reached);
  }
}

std::unique_ptr<StepTree> read_tree(const std::uint8_t *data, std::size_t len,
                                    const StepWatch &watch, bool as_kernel) {
#if !defined(__wasm__)
  std::unique_lock<std::timed_mutex> lock(translating, std::defer_lock);
  while (!lock.try_lock_for(std::chrono::milliseconds(50))) {
    if (watch.stopped) {
      throw StdFail_NotDone("The read was stopped before it started");
    }
  }
  reading = true;
  const std::unique_ptr<std::atomic<bool>, void (*)(std::atomic<bool> *)> read(
      &reading, [](std::atomic<bool> *held) { *held = false; });
#endif
  Handle(XCAFApp_Application) app = XCAFApp_Application::GetApplication();
  Handle(TDocStd_Document) document;
  try {
    STEPCAFControl_Reader reader;
    reader.SetColorMode(true);
    reader.SetLayerMode(false);
    reader.SetNameMode(true);
    WatchedBytes bytes(data, len, watch);
    std::istream stream(&bytes);
    if (reader.ReadStream("import.step", stream) != IFSelect_RetDone) {
      throw StdFail_NotDone("STEPCAFControl_Reader read no STEP model from the bytes");
    }
    if (watch.stopped) {
      throw StdFail_NotDone("The read was stopped while it parsed");
    }
    watch.reach(LOADED);
    auto tree = std::make_unique<StepTree>();
    const Handle(XSControl_WorkSession) session = reader.Reader().WS();
    tree->as_kernel = as_kernel;
    tree->distorts = correct_operators(session->Model(), !as_kernel);
    clear_unnamed_placements(session->Model());
    const std::vector<ExternalFile> external = take_external_files(session);
    app->NewDocument("BinXCAF", document);
    const Handle(TransferProgress) progress = new TransferProgress(watch);
    if (!reader.Transfer(document, progress->Start()) || watch.stopped) {
      throw StdFail_NotDone("STEPCAFControl_Reader transferred no shapes");
    }
    tree->missing_files = missing_files(external, session);
    NCollection_Sequence<TDF_Label> shapes;
    XCAFDoc_DocumentTool::ShapeTool(document->Main())->GetFreeShapes(shapes);
    Indices indices;
    for (int i = 1; i <= shapes.Length(); ++i) {
      tree->roots.push_back(collect(shapes.Value(i), *tree, indices));
    }
    app->Close(document);
    return tree;
  } catch (...) {
    if (!document.IsNull()) {
      app->Close(document);
    }
    throw;
  }
}

std::unique_ptr<StepModel> flat(const StepTree &tree) {
  auto model = std::make_unique<StepModel>();
  for (const StepOccurrence &root : tree.roots) {
    place(tree, root, TopLoc_Location(), std::nullopt, *model);
  }
  return model;
}

std::vector<std::uint8_t> write(const StepWriter &writer) {
#if !defined(__wasm__)
  std::unique_lock<std::timed_mutex> lock(translating, std::defer_lock);
  while (!lock.try_lock_for(std::chrono::milliseconds(50))) {
    if (reading) {
      return {};
    }
  }
#endif
  Handle(XCAFApp_Application) app = XCAFApp_Application::GetApplication();
  Handle(TDocStd_Document) document;
  try {
    app->NewDocument("BinXCAF", document);
    XCAFDoc_DocumentTool::SetLengthUnit(document, 1.0,
                                        UnitsMethods_LengthUnit_Millimeter);
    Handle(XCAFDoc_ShapeTool) tool =
        XCAFDoc_DocumentTool::ShapeTool(document->Main());
    Handle(XCAFDoc_ColorTool) colors =
        XCAFDoc_DocumentTool::ColorTool(document->Main());
    const auto name = [](const TDF_Label &label, const std::string &text) {
      TDataStd_Name::Set(label, TCollection_ExtendedString(text.c_str(), true));
    };
    std::vector<TDF_Label> labels;
    NCollection_Map<TopoDS_Shape, TopTools_ShapeMapHasher> added;
    for (const StepProduct &product : writer.products) {
      if (product.shape.IsNull()) {
        labels.push_back(tool->NewShape());
      } else {
        TopoDS_Shape shape = product.shape;
        if (!shape.Location().IsIdentity()) {
          // The translator names no product of a located shape, so the location moves into the geometry.
          shape = BRepBuilderAPI_Transform(shape.Located(TopLoc_Location()),
                                           shape.Location().Transformation(), true)
                      .Shape();
        } else if (!added.Add(shape)) {
          // The translator writes one product per shape, so a repeated shape is copied to keep its name.
          shape = BRepBuilderAPI_Copy(shape).Shape();
        }
        labels.push_back(tool->AddShape(shape, false, false));
      }
      name(labels.back(), product.name);
      if (!product.color.empty()) {
        colors->SetColor(labels.back(),
                         Quantity_Color(product.color.at(0), product.color.at(1),
                                        product.color.at(2), Quantity_TOC_RGB),
                         XCAFDoc_ColorSurf);
      }
    }
    for (std::size_t i = 0; i < writer.products.size(); ++i) {
      for (const auto &[placed, trsf] : writer.products[i].components) {
        name(tool->AddComponent(labels[i], labels[placed],
                                TopLoc_Location(trsf)),
             writer.products[placed].name);
      }
    }
    tool->UpdateAssemblies();
    STEPCAFControl_Writer step;
    step.SetColorMode(true);
    step.SetLayerMode(false);
    step.SetNameMode(true);
    std::ostringstream stream;
    const bool written = step.Transfer(document, STEPControl_AsIs) &&
                         step.WriteStream(stream) == IFSelect_RetDone;
    if (!written) {
      throw StdFail_NotDone("STEPCAFControl_Writer wrote no STEP file");
    }
    app->Close(document);
    const std::string bytes = stream.str();
    return {bytes.begin(), bytes.end()};
  } catch (...) {
    if (!document.IsNull()) {
      app->Close(document);
    }
    throw;
  }
}

} // namespace occara::step

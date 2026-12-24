#include "step.hpp"
#include <BRepBuilderAPI_Copy.hxx>
#include <BRepBuilderAPI_Transform.hxx>
#include <IFSelect_ReturnStatus.hxx>
#include <STEPCAFControl_Reader.hxx>
#include <STEPCAFControl_Writer.hxx>
#include <StdFail_NotDone.hxx>
#include <NCollection_Sequence.hxx>
#include <Quantity_Color.hxx>
#include <TDF_Label.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Document.hxx>
#include <TopExp_Explorer.hxx>
#include <NCollection_Map.hxx>
#include <TopTools_ShapeMapHasher.hxx>
#include <UnitsMethods_LengthUnit.hxx>
#include <XCAFApp_Application.hxx>
#include <XCAFDoc_ColorTool.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <sstream>
#if !defined(__wasm__)
#include <mutex>
#endif

namespace occara::step {

namespace {

#if !defined(__wasm__)
// The XCAF application and the STEP translators share unguarded global state.
std::mutex translating;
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

// The color of the whole part of `label`, empty for none.
std::vector<double> surface_color(const TDF_Label &label) {
  Quantity_Color color;
  if (!XCAFDoc_ColorTool::GetColor(label, XCAFDoc_ColorSurf, color) &&
      !XCAFDoc_ColorTool::GetColor(label, XCAFDoc_ColorGen, color)) {
    return {};
  }
  return {color.Red(), color.Green(), color.Blue()};
}

void collect(const TDF_Label &label, const TopLoc_Location &location,
             StepModel &model) {
  TDF_Label part = label;
  TopLoc_Location placed = location;
  if (XCAFDoc_ShapeTool::IsReference(label)) {
    XCAFDoc_ShapeTool::GetReferredShape(label, part);
    placed = location * XCAFDoc_ShapeTool::GetLocation(label);
  }
  if (XCAFDoc_ShapeTool::IsAssembly(part)) {
    NCollection_Sequence<TDF_Label> components;
    XCAFDoc_ShapeTool::GetComponents(part, components);
    for (int i = 1; i <= components.Length(); ++i) {
      collect(components.Value(i), placed, model);
    }
    return;
  }
  const TopoDS_Shape shape = XCAFDoc_ShapeTool::GetShape(part).Moved(placed);
  const std::string name = label_name(part);
  const std::vector<double> color = surface_color(part);
  for (TopExp_Explorer solid(shape, TopAbs_SOLID); solid.More(); solid.Next()) {
    model.solids.push_back(occara::shape::Shape{solid.Current()});
    model.names.push_back(name);
    model.colors.push_back(color);
  }
  for (TopExp_Explorer shell(shape, TopAbs_SHELL, TopAbs_SOLID); shell.More();
       shell.Next()) {
    ++model.skipped;
  }
  for (TopExp_Explorer face(shape, TopAbs_FACE, TopAbs_SHELL); face.More();
       face.Next()) {
    ++model.skipped;
  }
}

} // namespace

std::unique_ptr<StepModel> read(const std::uint8_t *data, std::size_t len,
                                bool colors) {
#if !defined(__wasm__)
  const std::lock_guard<std::mutex> lock(translating);
#endif
  Handle(XCAFApp_Application) app = XCAFApp_Application::GetApplication();
  Handle(TDocStd_Document) document;
  try {
    STEPCAFControl_Reader reader;
    reader.SetColorMode(colors);
    reader.SetLayerMode(false);
    reader.SetNameMode(true);
    std::istringstream stream(
        std::string(reinterpret_cast<const char *>(data), len));
    if (reader.ReadStream("import.step", stream) != IFSelect_RetDone) {
      throw StdFail_NotDone("STEPCAFControl_Reader read no STEP model from the bytes");
    }
    app->NewDocument("BinXCAF", document);
    if (!reader.Transfer(document)) {
      throw StdFail_NotDone("STEPCAFControl_Reader transferred no shapes");
    }
    NCollection_Sequence<TDF_Label> shapes;
    XCAFDoc_DocumentTool::ShapeTool(document->Main())->GetFreeShapes(shapes);
    auto model = std::make_unique<StepModel>();
    for (int i = 1; i <= shapes.Length(); ++i) {
      collect(shapes.Value(i), TopLoc_Location(), *model);
    }
    app->Close(document);
    return model;
  } catch (...) {
    if (!document.IsNull()) {
      app->Close(document);
    }
    throw;
  }
}

std::vector<std::uint8_t> write(const StepWriter &writer) {
#if !defined(__wasm__)
  const std::lock_guard<std::mutex> lock(translating);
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

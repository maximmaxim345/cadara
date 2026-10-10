#include "step.hpp"
#include <IFSelect_ReturnStatus.hxx>
#include <STEPCAFControl_Reader.hxx>
#include <Standard_Failure.hxx>
#include <TDF_LabelSequence.hxx>
#include <TDataStd_Name.hxx>
#include <TDocStd_Document.hxx>
#include <TopExp_Explorer.hxx>
#include <XCAFApp_Application.hxx>
#include <XCAFDoc_DocumentTool.hxx>
#include <XCAFDoc_ShapeTool.hxx>
#include <sstream>
#if !defined(__wasm__)
#include <mutex>
#endif

namespace occara::step {

namespace {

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

void collect(const TDF_Label &label, const TopLoc_Location &location,
             StepModel &model) {
  TDF_Label part = label;
  TopLoc_Location placed = location;
  if (XCAFDoc_ShapeTool::IsReference(label)) {
    XCAFDoc_ShapeTool::GetReferredShape(label, part);
    placed = location * XCAFDoc_ShapeTool::GetLocation(label);
  }
  if (XCAFDoc_ShapeTool::IsAssembly(part)) {
    TDF_LabelSequence components;
    XCAFDoc_ShapeTool::GetComponents(part, components);
    for (int i = 1; i <= components.Length(); ++i) {
      collect(components.Value(i), placed, model);
    }
    return;
  }
  const TopoDS_Shape shape = XCAFDoc_ShapeTool::GetShape(part).Moved(placed);
  const std::string name = label_name(part);
  for (TopExp_Explorer solid(shape, TopAbs_SOLID); solid.More(); solid.Next()) {
    model.solids.push_back(occara::shape::Shape{solid.Current()});
    model.names.push_back(name);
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

std::unique_ptr<StepModel> read(const std::uint8_t *data, std::size_t len) {
#if !defined(__wasm__)
  // The XCAF application and the STEP translator share unguarded global state.
  static std::mutex reading;
  const std::lock_guard<std::mutex> lock(reading);
#endif
  Handle(XCAFApp_Application) app = XCAFApp_Application::GetApplication();
  Handle(TDocStd_Document) document;
  try {
    STEPCAFControl_Reader reader;
    reader.SetColorMode(false);
    reader.SetLayerMode(false);
    reader.SetNameMode(true);
    std::istringstream stream(
        std::string(reinterpret_cast<const char *>(data), len));
    if (reader.ReadStream("import.step", stream) != IFSelect_RetDone) {
      return nullptr;
    }
    app->NewDocument("BinXCAF", document);
    if (!reader.Transfer(document)) {
      app->Close(document);
      return nullptr;
    }
    TDF_LabelSequence shapes;
    XCAFDoc_DocumentTool::ShapeTool(document->Main())->GetFreeShapes(shapes);
    auto model = std::make_unique<StepModel>();
    for (int i = 1; i <= shapes.Length(); ++i) {
      collect(shapes.Value(i), TopLoc_Location(), *model);
    }
    app->Close(document);
    return model;
  } catch (const Standard_Failure &) {
    if (!document.IsNull()) {
      app->Close(document);
    }
    return nullptr;
  }
}

} // namespace occara::step

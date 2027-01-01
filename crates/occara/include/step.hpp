#pragma once
#include "rust/cxx.h"
#include "shape.hpp"
#include <TopLoc_Location.hxx>
#include <gp_Trsf.hxx>
#include <array>
#include <atomic>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <optional>
#include <string>
#include <vector>

namespace occara::step {

// Red, green and blue as sRGB codes, none where the file gives no color.
using StepColor = std::optional<std::array<std::uint8_t, 3>>;

struct StepModel {
  // Those that are damaged have no faces.
  std::vector<occara::shape::Shape> solids;
  // Part name of each solid, empty when the file names none.
  std::vector<std::string> names;
  // Color of each solid where the file places it.
  std::vector<StepColor> colors;
  // Shells and faces outside any solid, which are not imported.
  std::size_t skipped = 0;
  // Names of the parts the kernel made no solid of, which have none here, each once.
  std::vector<std::string> unmade;
  // Names of the products at the origin of what places them, as the file doesn't say where they
  // lie, each once.
  std::vector<std::string> misplaced;
};

// A product placed at the top of the file or in an assembly.
struct StepOccurrence {
  std::string name;
  // Index into the products of the tree.
  std::size_t product;
  TopLoc_Location placement;
  // Color of all it places, over what that has itself.
  StepColor color;
  // Whether the file says where. `placement` is the origin where its numbers are not usable.
  bool placed = true;
};

struct StepTreeProduct {
  std::string name;
  bool assembly = false;
  // Whether the kernel made none of its solids. One without faces then stands for them, only here
  // and not among the solids of the whole file.
  bool unmade = false;
  // Solids of a part, where the part has them. One with a number that is none or too large to work
  // with has no faces.
  std::vector<occara::shape::Shape> solids;
  // Color of each solid: its own, else that of the part, else the one most of its surface has.
  std::vector<StepColor> colors;
  std::size_t skipped = 0;
  std::vector<StepOccurrence> occurrences;
};

// The products of a STEP file, each once, in the order the file places them first.
struct StepTree {
  std::vector<StepTreeProduct> products;
  std::vector<StepOccurrence> roots;
  // Files of the products left without a shape, as the file names them.
  std::vector<std::string> missing_files;
  // Whether a placement of the file mirrors or scales.
  bool distorts = false;
  // Whether those placements are kept as the kernel reads them, which is not as the file means them.
  bool as_kernel = false;
};

// How far a read got, and whether it is asked to stop, both read and set from any thread.
struct StepWatch {
  explicit StepWatch(rust::Fn<void(std::uint8_t)> hears) : report(hears) {}

  mutable std::atomic<std::uint8_t> percent{0};
  mutable std::atomic<bool> stopped{false};
  rust::Fn<void(std::uint8_t)> report;

  // Notes that `fraction` of the read is done, telling `report` of each new percent.
  void reach(double fraction) const;
};

// Whether each number `shape` holds is one the kernel can work with.
bool is_usable(const occara::shape::Shape &shape);

std::unique_ptr<StepTree> read_tree(const std::uint8_t *data, std::size_t len,
                                    const StepWatch &watch, bool as_kernel);

// Every solid of the tree where the file places it, in file order.
std::unique_ptr<StepModel> flat(const StepTree &tree);

struct StepProduct {
  std::string name;
  // Null for an assembly.
  TopoDS_Shape shape;
  // Linear red, green and blue from 0 to 1, empty for none.
  std::vector<double> color;
  // Index of each product the assembly places, with its placement.
  std::vector<std::pair<std::size_t, gp_Trsf>> components;
};

// The products of a STEP file. Its top level holds those no assembly places.
struct StepWriter {
  std::vector<StepProduct> products;
};

// The STEP file of `writer`, empty while another thread reads one.
std::vector<std::uint8_t> write(const StepWriter &writer);

} // namespace occara::step

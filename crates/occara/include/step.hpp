#pragma once
#include "shape.hpp"
#include <gp_Trsf.hxx>
#include <cstddef>
#include <cstdint>
#include <memory>
#include <string>
#include <vector>

namespace occara::step {

struct StepModel {
  std::vector<occara::shape::Shape> solids;
  // Part name of each solid, empty when the file names none.
  std::vector<std::string> names;
  // Shells and faces outside any solid, which are not imported.
  std::size_t skipped = 0;
};

// Returns null when the bytes are no readable STEP file.
std::unique_ptr<StepModel> read(const std::uint8_t *data, std::size_t len);

struct StepProduct {
  std::string name;
  // Null for an assembly.
  TopoDS_Shape shape;
  // Index of each product the assembly places, with its placement.
  std::vector<std::pair<std::size_t, gp_Trsf>> components;
};

// The products of a STEP file. Its top level holds those no assembly places.
struct StepWriter {
  std::vector<StepProduct> products;
};

// Returns no bytes when OCCT cannot write the products.
std::vector<std::uint8_t> write(const StepWriter &writer);

} // namespace occara::step

#pragma once
#include "shape.hpp"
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

} // namespace occara::step

#include "failure.hpp"
#include <cstdlib>
#include <memory>
#ifndef _MSC_VER
#include <cxxabi.h>
#endif

namespace occara {

std::string describe(const Standard_Failure &failure) {
  std::string text = failure.DynamicType()->Name();
  const char *message = failure.GetMessageString();
  if (message != nullptr && *message != '\0') {
    text += ": ";
    text += message;
  }
  return text;
}

std::string type_name(const std::type_info &type) {
#ifdef _MSC_VER
  // MSVC has no cxxabi.h and its names are readable as they are.
  return type.name();
#else
  int status = 0;
  const std::unique_ptr<char, decltype(&std::free)> demangled(
      abi::__cxa_demangle(type.name(), nullptr, nullptr, &status), &std::free);
  return status == 0 && demangled ? demangled.get() : type.name();
#endif
}

} // namespace occara

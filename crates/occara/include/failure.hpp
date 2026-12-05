#pragma once
#include <Standard_Failure.hxx>
#include <string>
#include <typeinfo>

namespace occara {

// The OCCT type of the failure, followed by its message when it has one.
std::string describe(const Standard_Failure &failure);

std::string type_name(const std::type_info &type);

} // namespace occara

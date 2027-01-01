#include "crash.hpp"

#if defined(_MSC_VER)
#include <eh.h>
#include <windows.h>

namespace occara {

// MSVC calls it before it looks for a handler, so before any `catch (...)`. C++ exceptions don't
// come here.
static void __cdecl end(unsigned int code, _EXCEPTION_POINTERS *) {
  // The code tells whoever started the process of the crash, as without a handler.
  TerminateProcess(GetCurrentProcess(), code);
}

EndsOnCrash::EndsOnCrash() : before(_set_se_translator(end)) {}
EndsOnCrash::~EndsOnCrash() { _set_se_translator(before); }

} // namespace occara
#else
namespace occara {

EndsOnCrash::EndsOnCrash() = default;
EndsOnCrash::~EndsOnCrash() = default;

} // namespace occara
#endif

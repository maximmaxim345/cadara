#pragma once

#if defined(_MSC_VER)
struct _EXCEPTION_POINTERS;
#endif

namespace occara {

// While one lives, a crash of the kernel on this thread ends the process on Windows too, as it does
// on every other system. MSVC hands an access violation to `catch (...)`, since the kernel needs
// `/EHa`. The bridge would return it as an ordinary error, and the program would go on with whatever
// the crash left behind.
class EndsOnCrash {
public:
  EndsOnCrash();
  ~EndsOnCrash();
  EndsOnCrash(const EndsOnCrash &) = delete;
  EndsOnCrash &operator=(const EndsOnCrash &) = delete;

private:
#if defined(_MSC_VER)
  // What `_set_se_translator` had before, from `eh.h`.
  void(__cdecl *before)(unsigned int, _EXCEPTION_POINTERS *);
#endif
};

} // namespace occara

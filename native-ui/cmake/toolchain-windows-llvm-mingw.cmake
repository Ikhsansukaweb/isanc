set(CMAKE_SYSTEM_NAME Windows)
set(CMAKE_SYSTEM_PROCESSOR x86_64)

set(LLVM_MINGW_ROOT "/home/ikhsan/.local/opt/llvm-mingw" CACHE PATH "llvm-mingw root")

set(CMAKE_C_COMPILER   "${LLVM_MINGW_ROOT}/bin/x86_64-w64-mingw32-clang")
set(CMAKE_CXX_COMPILER "${LLVM_MINGW_ROOT}/bin/x86_64-w64-mingw32-clang++")
set(CMAKE_RC_COMPILER  "${LLVM_MINGW_ROOT}/bin/x86_64-w64-mingw32-windres")
set(CMAKE_AR           "${LLVM_MINGW_ROOT}/bin/x86_64-w64-mingw32-ar")
set(CMAKE_RANLIB       "${LLVM_MINGW_ROOT}/bin/x86_64-w64-mingw32-ranlib")
set(CMAKE_STRIP        "${LLVM_MINGW_ROOT}/bin/x86_64-w64-mingw32-strip")

set(CMAKE_FIND_ROOT_PATH "${LLVM_MINGW_ROOT}/x86_64-w64-mingw32")
set(CMAKE_FIND_ROOT_PATH_MODE_PROGRAM NEVER)
set(CMAKE_FIND_ROOT_PATH_MODE_LIBRARY ONLY)
set(CMAKE_FIND_ROOT_PATH_MODE_INCLUDE ONLY)

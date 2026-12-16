cmake_minimum_required(VERSION 3.16)
project(isanc-desktop CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)

option(ISANC_HARDEN "Enable standard release hardening (LTO, strip, visibility=hidden, prefix-map)" ON)
option(ISANC_OLLVM "Enable selective OLLVM/Hikari Clang passes (-fla -sub -bcf) on isanc_guard only" OFF)
set(ISANC_OLLVM_PLUGIN "" CACHE FILEPATH "Optional Clang -fpass-plugin path (Pluto/Hikari) applied selectively to isanc_guard")
set(ISANC_PREBUILT_GUARD_LIB "" CACHE FILEPATH "Optional pre-obfuscated libisanc_guard.a built with Hikari/Pluto LLVM-18 pass plugin")

set(ISANC_CORE_LIB "" CACHE FILEPATH "Path to Rust static library libisanc_core.a")
set(ISANC_CORE_INCLUDE "${CMAKE_CURRENT_SOURCE_DIR}/../rust-core/isanc-core/include")

# === Layer 1 + Layer 3: Dedicated Selective Hardened Guard Static Library ===
# Hikari/Pluto LLVM IR passes (split/bcf/fla/sub/mba/constenc) are isolated to this target
# so ImGui/OpenGL/SDL2 stay fast & compact.
if(ISANC_PREBUILT_GUARD_LIB AND EXISTS "${ISANC_PREBUILT_GUARD_LIB}")
    add_library(isanc_guard STATIC IMPORTED)
    set_target_properties(isanc_guard PROPERTIES
        IMPORTED_LOCATION "${ISANC_PREBUILT_GUARD_LIB}"
        INTERFACE_INCLUDE_DIRECTORIES "${CMAKE_CURRENT_SOURCE_DIR}/src"
    )
else()
    add_library(isanc_guard STATIC
        src/isanc_guard.cpp
    )
    target_include_directories(isanc_guard PUBLIC src)
    target_compile_options(isanc_guard PRIVATE
        -O3
        -Wall
        -Wextra
        -Wno-unused-parameter
    )
    if(WIN32)
        target_compile_definitions(isanc_guard PRIVATE WIN32_LEAN_AND_MEAN NOMINMAX)
    endif()
    if(ISANC_HARDEN)
        target_compile_options(isanc_guard PRIVATE
            -fvisibility=hidden
            -fno-rtti
            -fdata-sections
            -ffunction-sections
            -ffile-prefix-map=${CMAKE_CURRENT_SOURCE_DIR}/..=/isanc
            -ffile-prefix-map=/home/ikhsan=/u
        )
        if(NOT WIN32 AND NOT ISANC_OLLVM AND NOT ISANC_OLLVM_PLUGIN)
            target_compile_options(isanc_guard PRIVATE -flto)
        endif()
    endif()
    if(ISANC_OLLVM_PLUGIN AND EXISTS "${ISANC_OLLVM_PLUGIN}")
        target_compile_options(isanc_guard PRIVATE "-fpass-plugin=${ISANC_OLLVM_PLUGIN}")
    endif()
    if(ISANC_OLLVM)
        target_compile_options(isanc_guard PRIVATE
            -mllvm -fla
            -mllvm -sub
            -mllvm -bcf
        )
    endif()
endif()

set(IMGUI_SOURCES
    imgui/imgui.cpp
    imgui/imgui_draw.cpp
    imgui/imgui_tables.cpp
    imgui/imgui_widgets.cpp
    imgui/imgui_impl_sdl2.cpp
    imgui/imgui_impl_opengl3.cpp
)

add_executable(isanc-desktop
    ${IMGUI_SOURCES}
    src/sfx_engine.cpp
    src/theme.cpp
    src/image_loader.cpp
    src/net_client.cpp
    src/world_renderer_3d.cpp
    src/page_bots.cpp
    src/page_pages.cpp
    src/main.cpp
)

if(WIN32)
    set(SDL2_MINGW_DIR "/home/ikhsan/.local/opt/sdl2-mingw" CACHE PATH "Path to MinGW SDL2 root")
    target_include_directories(isanc-desktop PRIVATE
        src
        imgui
        "${ISANC_CORE_INCLUDE}"
        "${SDL2_MINGW_DIR}/include"
        "${SDL2_MINGW_DIR}/include/SDL2"
    )
    target_compile_definitions(isanc-desktop PRIVATE SDL_MAIN_HANDLED WIN32_LEAN_AND_MEAN NOMINMAX)
    if(NOT ISANC_CORE_LIB)
        set(ISANC_CORE_LIB "${CMAKE_CURRENT_SOURCE_DIR}/../target/x86_64-pc-windows-gnullvm/release/libisanc_core.a")
    endif()

    target_link_libraries(isanc-desktop PRIVATE
        isanc_guard
        "${ISANC_CORE_LIB}"
        "${SDL2_MINGW_DIR}/lib/libSDL2.a"
        opengl32
        ws2_32
        bcrypt
        userenv
        ntdll
        crypt32
        secur32
        iphlpapi
        ole32
        oleaut32
        uuid
        imm32
        setupapi
        version
        winmm
        gdi32
        user32
        shell32
        advapi32
        cfgmgr32
        -static-libgcc
        -static-libstdc++
    )
else()
    set(SDL2_INC "")
    if(EXISTS "/usr/include/SDL2/SDL.h")
        set(SDL2_INC "/usr/include/SDL2")
    elseif(EXISTS "/home/linuxbrew/.linuxbrew/include/SDL2/SDL.h")
        set(SDL2_INC "/home/linuxbrew/.linuxbrew/include/SDL2")
    endif()

    set(SDL2_LIB "")
    if(EXISTS "/usr/lib/x86_64-linux-gnu/libSDL2-2.0.so.0")
        set(SDL2_LIB "/usr/lib/x86_64-linux-gnu/libSDL2-2.0.so.0")
    else()
        find_package(PkgConfig REQUIRED)
        pkg_check_modules(SDL2 REQUIRED sdl2)
        set(SDL2_INC ${SDL2_INCLUDE_DIRS})
        set(SDL2_LIB ${SDL2_LIBRARIES})
    endif()

    set(GL_LIB "")
    if(EXISTS "/usr/lib/x86_64-linux-gnu/libGL.so")
        set(GL_LIB "/usr/lib/x86_64-linux-gnu/libGL.so")
    elseif(EXISTS "/usr/lib/x86_64-linux-gnu/libGL.so.1")
        set(GL_LIB "/usr/lib/x86_64-linux-gnu/libGL.so.1")
    else()
        set(GL_LIB GL)
    endif()

    if(NOT ISANC_CORE_LIB)
        set(ISANC_CORE_LIB "${CMAKE_CURRENT_SOURCE_DIR}/../target/release/libisanc_core.a")
    endif()

    target_include_directories(isanc-desktop PRIVATE
        src
        imgui
        "${ISANC_CORE_INCLUDE}"
        ${SDL2_INC}
        /usr/include
    )

    target_link_libraries(isanc-desktop PRIVATE
        isanc_guard
        "${ISANC_CORE_LIB}"
        ${SDL2_LIB}
        ${GL_LIB}
        -lpthread
        -ldl
        -lm
    )
endif()

target_compile_options(isanc-desktop PRIVATE
    -O3
    -Wall
    -Wextra
    -Wno-unused-parameter
    -Wno-missing-field-initializers
)

if(ISANC_HARDEN)
    target_compile_options(isanc-desktop PRIVATE
        -fvisibility=hidden
        -fno-rtti
        -fdata-sections
        -ffunction-sections
        -ffile-prefix-map=${CMAKE_CURRENT_SOURCE_DIR}/..=/isanc
        -ffile-prefix-map=/home/ikhsan=/u
    )
    target_link_options(isanc-desktop PRIVATE
        -Wl,--gc-sections
        -s
    )
    if(NOT WIN32)
        target_compile_options(isanc-desktop PRIVATE -flto)
        target_link_options(isanc-desktop PRIVATE -flto)
    endif()
endif()

# === Owner Offline Licenser GUI (Linux + Windows .exe) ===
set(ISANC_KEYGEN_LIB "" CACHE FILEPATH "Path to Rust static library libisanc_keygen.a")
set(ISANC_KEYGEN_INCLUDE "${CMAKE_CURRENT_SOURCE_DIR}/../rust-core/isanc-license-cli/include")

if(NOT ISANC_KEYGEN_LIB)
    if(WIN32)
        set(ISANC_KEYGEN_LIB "${CMAKE_CURRENT_SOURCE_DIR}/../target/x86_64-pc-windows-gnullvm/release/libisanc_keygen.a")
    else()
        set(ISANC_KEYGEN_LIB "${CMAKE_CURRENT_SOURCE_DIR}/../target/release/libisanc_keygen.a")
    endif()
endif()

if(EXISTS "${ISANC_KEYGEN_LIB}")
    add_executable(isanc-licenser
        ${IMGUI_SOURCES}
        src/sfx_engine.cpp
        src/licenser_main.cpp
    )
    target_include_directories(isanc-licenser PRIVATE
        src
        imgui
        "${ISANC_KEYGEN_INCLUDE}"
        ${SDL2_INC}
    )
    if(WIN32)
        target_include_directories(isanc-licenser PRIVATE
            "${SDL2_MINGW_DIR}/include"
            "${SDL2_MINGW_DIR}/include/SDL2"
        )
        target_compile_definitions(isanc-licenser PRIVATE SDL_MAIN_HANDLED WIN32_LEAN_AND_MEAN NOMINMAX)
        target_link_libraries(isanc-licenser PRIVATE
            isanc_guard
            "${ISANC_KEYGEN_LIB}"
            "${SDL2_MINGW_DIR}/lib/libSDL2.a"
            opengl32 ws2_32 bcrypt userenv ntdll synchronization ole32 oleaut32 uuid imm32 setupapi version winmm gdi32 user32 shell32 advapi32 cfgmgr32
            -static-libgcc -static-libstdc++
        )
    else()
        target_include_directories(isanc-licenser PRIVATE /usr/include)
        target_link_libraries(isanc-licenser PRIVATE
            isanc_guard
            "${ISANC_KEYGEN_LIB}"
            ${SDL2_LIB}
            ${GL_LIB}
            -lpthread -ldl -lm
        )
    endif()
    target_compile_options(isanc-licenser PRIVATE -O3 -Wall -Wno-unused-parameter)
    if(ISANC_HARDEN)
        target_compile_options(isanc-licenser PRIVATE
            -fvisibility=hidden
            -fno-rtti
            -fdata-sections
            -ffunction-sections
            -ffile-prefix-map=${CMAKE_CURRENT_SOURCE_DIR}/..=/isanc
            -ffile-prefix-map=/home/ikhsan=/u
        )
    endif()
    target_link_options(isanc-licenser PRIVATE -Wl,--gc-sections -s)
endif()

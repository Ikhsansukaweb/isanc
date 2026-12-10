cmake_minimum_required(VERSION 3.16)
project(isanc-desktop CXX)

set(CMAKE_CXX_STANDARD 17)
set(CMAKE_CXX_STANDARD_REQUIRED ON)
set(CMAKE_CXX_COMPILER "/usr/bin/g++")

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
    src/theme.cpp
    src/image_loader.cpp
    src/net_client.cpp
    src/world_renderer_3d.cpp
    src/page_bots.cpp
    src/page_pages.cpp
    src/main.cpp
)

target_include_directories(isanc-desktop PRIVATE
    src
    imgui
    ${SDL2_INC}
    /usr/include
    /usr/include/libpng16
)

find_library(PNG16_LIB png16 HINTS /usr/lib/x86_64-linux-gnu)

target_link_libraries(isanc-desktop PRIVATE
    ${SDL2_LIB}
    ${GL_LIB}
    ${PNG16_LIB}
    -lpthread
    -ldl
    -lm
)

target_compile_options(isanc-desktop PRIVATE -O2 -Wall -Wextra -Wno-unused-parameter)

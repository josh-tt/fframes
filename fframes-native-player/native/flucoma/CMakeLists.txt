cmake_minimum_required(VERSION 3.28)
project(fframes_flucoma LANGUAGES CXX)
include(FetchContent)
# Same core commit as the pinned flucoma-rs dependency. Keep both in sync.
FetchContent_Declare(core GIT_REPOSITORY https://github.com/flucoma/flucoma-core.git
  GIT_TAG 0626d7a3438060965231f034eca07b981ec36fc4 EXCLUDE_FROM_ALL)
FetchContent_MakeAvailable(core)
add_library(fframes_descriptors STATIC descriptors.cpp)
target_link_libraries(fframes_descriptors PRIVATE FLUID_DECOMPOSITION)
target_compile_definitions(fframes_descriptors PRIVATE FMT_HEADER_ONLY)
if(MSVC)
  target_compile_options(fframes_descriptors PRIVATE /EHsc /bigobj)
endif()
install(TARGETS fframes_descriptors ARCHIVE DESTINATION lib)

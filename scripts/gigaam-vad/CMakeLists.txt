cmake_minimum_required(VERSION 3.20)
project(dictee_gigaam_vad LANGUAGES C CXX)

# amx-community/audio.cpp at 8dfad6339e4b3e4053e7a58ba1d3794bc1362a6d.
set(AUDIOCPP_SOURCE "" CACHE PATH "Path to the pinned audio.cpp fork source")
set(AUDIOCPP_MODEL_SET custom CACHE STRING "" FORCE)
set(AUDIOCPP_MODELS gigaam_asr CACHE STRING "" FORCE)
add_subdirectory("${AUDIOCPP_SOURCE}" audiocpp EXCLUDE_FROM_ALL)

add_library(gigaam_vad SHARED bridge.cpp)
target_compile_features(gigaam_vad PRIVATE cxx_std_17)
target_link_libraries(gigaam_vad PRIVATE engine_runtime ggml)

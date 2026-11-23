cmake_minimum_required(VERSION 3.22)
project(uimremote_bridge CXX)

set(REPO_ROOT "${CMAKE_CURRENT_SOURCE_DIR}/../../../" CACHE PATH "Repository root")
get_filename_component(REPO_ROOT "${REPO_ROOT}" ABSOLUTE)
set(SDK_ROOT "$ENV{ANDROID_SDK_ROOT}" CACHE PATH "Android SDK root")
if(NOT SDK_ROOT)
  set(SDK_ROOT "$ENV{HOME}/Android/Sdk")
endif()
set(AOSP_ROOT "$ENV{AOSP_ROOT}" CACHE PATH "AOSP checkout root")
if(NOT AOSP_ROOT)
  set(AOSP_ROOT "$ENV{HOME}/Projects/aosp")
endif()
set(SOFTSIM_CORE_STATIC
  "${REPO_ROOT}/core/softsim/target/aarch64-linux-android/release/libsoftsim_core.a"
  CACHE FILEPATH "Path to libsoftsim_core.a")

set(AIDL_ROOT "${REPO_ROOT}/frontends/qti/aidl/aidl")
set(GEN_DIR "${CMAKE_CURRENT_BINARY_DIR}/generated")
file(MAKE_DIRECTORY "${GEN_DIR}")

if(NOT AIDL)
  file(GLOB AIDL_CANDIDATES "${SDK_ROOT}/build-tools/*/aidl")
  if(AIDL_CANDIDATES)
    list(SORT AIDL_CANDIDATES COMPARE NATURAL)
    list(GET AIDL_CANDIDATES -1 AIDL)
  endif()
endif()
if(NOT AIDL OR NOT EXISTS "${AIDL}")
  message(FATAL_ERROR "Set AIDL to the Android SDK aidl binary or ANDROID_SDK_ROOT")
endif()
file(GLOB AIDL_FILES "${AIDL_ROOT}/vendor/qti/hardware/radio/*/*.aidl")
execute_process(
  COMMAND "${AIDL}" --lang=ndk --structured --stability=vintf
          -I "${AIDL_ROOT}" -o "${GEN_DIR}" -h "${GEN_DIR}" ${AIDL_FILES}
  RESULT_VARIABLE AIDL_RESULT)
if(NOT AIDL_RESULT EQUAL 0)
  message(FATAL_ERROR "AIDL generation failed: ${AIDL_RESULT}")
endif()
file(GLOB GENERATED_SOURCES "${GEN_DIR}/vendor/qti/hardware/radio/*/*.cpp")

function(add_bridge_target name source)
  add_executable(${name} ${source} ${GENERATED_SOURCES})
  target_compile_features(${name} PRIVATE cxx_std_20)
  target_compile_definitions(${name} PRIVATE BINDER_STABILITY_SUPPORT)
  target_include_directories(${name} PRIVATE
    "${GEN_DIR}"
    "${REPO_ROOT}/interfaces"
    "${SDK_ROOT}/platforms/android-36/optional/libbinder_ndk_cpp"
    "${AOSP_ROOT}/frameworks/native/libs/binder/ndk/include_platform")
  target_link_libraries(${name} PRIVATE "${SOFTSIM_CORE_STATIC}")
  find_library(BINDER_NDK_LIBRARY binder_ndk REQUIRED)
  find_library(LOG_LIBRARY log REQUIRED)
  target_link_libraries(${name} PRIVATE "${BINDER_NDK_LIBRARY}" "${LOG_LIBRARY}")
endfunction()

# bridge: device-side qmicli backend. bridge_net: TCP physical-card backend.
add_bridge_target(uimremote_bridge bridge.cpp)
add_bridge_target(uimremote_bridge_net bridge_net.cpp)

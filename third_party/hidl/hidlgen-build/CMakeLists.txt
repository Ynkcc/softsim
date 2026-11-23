cmake_minimum_required(VERSION 3.22)
project(hidlgen CXX)

set(CMAKE_CXX_STANDARD 17)
set(AOSP /home/ynk/Projects/aosp)

file(GLOB_RECURSE HIDL_SRCS "${AOSP}/system/tools/hidl/*.cpp")
file(GLOB_RECURSE BASE_SRCS "${AOSP}/system/libbase/*.cpp")
file(GLOB_RECURSE LOG_SRCS "${AOSP}/system/logging/liblog/*.cpp")
list(FILTER HIDL_SRCS EXCLUDE REGEX ".*(_test|test)\\.cpp$")
list(FILTER HIDL_SRCS EXCLUDE REGEX ".*/test/.*")
list(FILTER HIDL_SRCS EXCLUDE REGEX ".*/(hidl2aidl|c2hal|build|lint|metadata)/.*")
list(FILTER BASE_SRCS EXCLUDE REGEX ".*(_test|test_main)\\.cpp$")
list(FILTER BASE_SRCS EXCLUDE REGEX ".*(windows|benchmark|posix_strerror_r|utf8|_test_constraint).*\\.cpp$")
list(FILTER LOG_SRCS EXCLUDE REGEX ".*_test\\.cpp$")

add_executable(hidl-gen
    ${HIDL_SRCS}
    ${BASE_SRCS}
    hidl-gen_l.cpp
    hidl-gen_y.cpp
    posix_strerror_r.cpp
    log_stub.cpp)

target_include_directories(hidl-gen PRIVATE
    ${CMAKE_CURRENT_SOURCE_DIR}
    ${AOSP}/system/tools/hidl
    ${AOSP}/system/tools/hidl/hashing/include
    ${AOSP}/system/tools/hidl/host_utils
    ${AOSP}/system/tools/hidl/host_utils/include
    ${AOSP}/system/tools/hidl/host_utils/include/hidl-util
    ${AOSP}/system/tools/hidl/lint
    ${AOSP}/system/tools/hidl/lint/lints
    ${AOSP}/system/tools/hidl/utils/include
    ${AOSP}/system/tools/hidl/utils/include/hidl-util
    ${AOSP}/system/libbase/include
    ${AOSP}/system/core/include
    ${AOSP}/frameworks/native/libs/binder/include
    ${AOSP}/frameworks/native/include
    ${AOSP}/system/libhwbinder/include
    ${AOSP}/system/logging/liblog/include
    ${AOSP}/system/logging/liblog/include/log
    ${AOSP}/external/jsoncpp/include)

target_compile_options(hidl-gen PRIVATE -include ${CMAKE_CURRENT_SOURCE_DIR}/force.h)
target_link_libraries(hidl-gen PRIVATE jsoncpp crypto pthread dl)

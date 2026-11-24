LOCAL_PATH := $(call my-dir)
include $(CLEAR_VARS)
LOCAL_MODULE    := vsim_switch
LOCAL_SRC_FILES := main.cpp
LOCAL_CFLAGS    += -Wall -Wextra -Os -fvisibility=hidden -fvisibility-inlines-hidden
LOCAL_CPPFLAGS  += -std=c++17 -fexceptions -frtti
LOCAL_LDLIBS    += -llog
include $(BUILD_SHARED_LIBRARY)

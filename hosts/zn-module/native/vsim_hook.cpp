/*
 * ZygiskNext module injected into qcrilNrd: observe/override property_set.
 *
 * Goal: determine whether `gsm.vsim.status` is written through qcrilNrd's UIM
 * property channel (UimServiceModule::handleQcrilUimSetProperty), and if so,
 * rewrite value "0" -> "-1" when /data/adb/modules/softsim/config/vsim_mode
 * is -1.
 *
 * scope: name=qcrilNrd  (see zn_modules.txt)
 */
#include <android/log.h>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <dlfcn.h>
#include <fcntl.h>
#include <sys/system_properties.h>
#include <unistd.h>

#include "zygisk_next_api.h"

#define LOG_TAG "ZnVsimHook"
#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, LOG_TAG, __VA_ARGS__)

static ZygiskNextAPI g_api;
static void *g_self = nullptr;
using PropSetFn = int (*)(const char *, const char *);
static PropSetFn g_orig_property_set = nullptr;

static int read_mode() {
    // Config via property (rild domain cannot read /data/adb/modules files).
    char buf[32] = {0};
    __system_property_get("persist.softsim.vsim.mode", buf);
    int v = std::atoi(buf);
    return (v == -1) ? -1 : 0;
}

// Record observed property writes into a module-owned file (qcrilNrd runs as
// root/vendor domain and can write its own module dir via our sepolicy rule).
static void record(const char *key, const char *val, const char *tag) {
    FILE *f = fopen("/data/local/tmp/zn_vsim_props.log", "a");
    if (!f) return;
    fprintf(f, "%s key=%s val=%s mode=%d\n", tag, key ? key : "(null)",
            val ? val : "(null)", read_mode());
    fclose(f);
}

static int my_property_set(const char *key, const char *val) {
    if (key && (std::strstr(key, "vsim") || std::strstr(key, "softsim"))) {
        record(key, val, "before");
        if (read_mode() == -1 && val && std::strcmp(val, "0") == 0 &&
            std::strcmp(key, "gsm.vsim.status") == 0) {
            LOGI("override gsm.vsim.status 0 -> -1");
            return g_orig_property_set(key, "-1");
        }
    }
    return g_orig_property_set(key, val);
}

void onModuleLoaded(void *self_handle, const struct ZygiskNextAPI *api) {
    memcpy(&g_api, api, sizeof(g_api));
    g_self = self_handle;
    LOGI("module loaded (self=%p)", self_handle);
    { FILE *f = fopen("/data/local/tmp/zn_vsim_loaded", "a");
      if (f) { fputs("1\n", f); fclose(f); } }
    // Apply the configured mode at load time.
    int mode = read_mode();
    __system_property_set("gsm.vsim.status", mode == -1 ? "-1" : "0");
    LOGI("initial mode=%d applied", mode);

    auto resolver = g_api.newSymbolResolver("libcutils.so", nullptr);
    if (!resolver) resolver = g_api.newSymbolResolver("libc.so", nullptr);
    if (!resolver) { LOGI("no resolver for property_set"); return; }

    void *addr = g_api.symbolLookup(resolver, "property_set", false, nullptr);
    g_api.freeSymbolResolver(resolver);
    if (!addr) { LOGI("property_set not found"); return; }

    LOGI("property_set at %p", addr);
    if (g_api.inlineHook(addr, (void *)my_property_set,
                         (void **)&g_orig_property_set) == ZN_SUCCESS) {
        LOGI("inline hook success orig=%p", (void *)g_orig_property_set);
    } else {
        LOGI("inline hook failed");
    }
}

__attribute__((visibility("default"), unused))
struct ZygiskNextModule zn_module = {
    .target_api_version = ZYGISK_NEXT_API_VERSION_1,
    .onModuleLoaded = onModuleLoaded
};

static void onCompanionLoaded() {}
static void onModuleConnected(int fd) { (void)fd; close(fd); }

__attribute__((visibility("default"), unused))
struct ZygiskNextCompanionModule zn_companion_module = {
    .target_api_version = ZYGISK_NEXT_API_VERSION_1,
    .onCompanionLoaded = onCompanionLoaded,
    .onModuleConnected = onModuleConnected,
};

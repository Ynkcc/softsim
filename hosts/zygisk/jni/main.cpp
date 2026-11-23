// Pure Zygisk softsim: no Android app, no Xposed.
// Companion (root) binds the vendor UIM Remote AIDL HAL directly and drives
// softsim-core. ModuleBase only keeps the companion alive.
#include <android/log.h>
#include <jni.h>
#include <cstdio>
#include <cstring>
#include <string>
#include <thread>
#include <utility>
#include <unistd.h>

#include <android/binder_ibinder.h>

#include "zygisk.hpp"
#include "softsim.h"

// Zygisk softsim companion is disabled by default: it binds the same UIM
// Remote HAL as the bridge frontend, which competes for uimRemoteClient0.
// Set -DSOFTSIM_ZYGISK_ENABLED=1 to build the companion back in.
#ifndef SOFTSIM_ZYGISK_ENABLED
#define SOFTSIM_ZYGISK_ENABLED 0
#endif

void run_softsim();

extern "C" AIBinder *AServiceManager_getService(const char *name) __attribute__((weak));
extern "C" void ABinderProcess_setThreadPoolMaxThreadCount(uint32_t count) __attribute__((weak));
extern "C" void ABinderProcess_startThreadPool() __attribute__((weak));

#define LOG_TAG "ZygiskSoftsim"
#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, LOG_TAG, __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, __VA_ARGS__)

static void write_all(int fd, const void *buf, size_t len) {
    const char *p = static_cast<const char *>(buf);
    while (len > 0) {
        ssize_t n = write(fd, p, len);
        if (n <= 0) return;
        p += n;
        len -= static_cast<size_t>(n);
    }
}

static void companion_handler(int client) {
    char cmd;
    if (read(client, &cmd, 1) != 1) { close(client); return; }
#if !SOFTSIM_ZYGISK_ENABLED
    // Companion deliberately inert: do not bind HAL / start the card loop.
    write_all(client, "DISABLED\n", 9);
    close(client);
    return;
#endif
    static bool done = false;
    if (done) { write_all(client, "HAL_OK SS_0\n", 12); close(client); return; }
    done = true;
    LOGI("companion entered cmd=%c", cmd);

    // Verify that the companion (root) can see and bind the vendor AIDL HAL.
    const char *svc = "vendor.qti.hardware.radio.uim_remote_client.IUimRemoteServiceClient/uimRemoteClient0";
    AIBinder *binder = AServiceManager_getService != nullptr
                       ? AServiceManager_getService(svc) : nullptr;
    if (binder == nullptr) {
        LOGE("companion cannot get HAL service %s", svc);
        write_all(client, "NO_HAL\n", 7);
        close(client);
        return;
    }
    LOGI("companion got HAL binder=%p; SELinux/permission OK", (void *)binder);
    write_all(client, "HAL_OK ", 7);

    // Bind to softsim-core availability sanity check.
    SoftSimSession *session = nullptr;
    static const uint8_t kKi[16] = {
            0x46,0x5B,0x5C,0xE8,0xB1,0x99,0xB4,0x9F,
            0xAA,0x5F,0x0A,0x2E,0xE2,0x38,0xA6,0xBC};
    static const uint8_t kOpc[16] = {
            0xCD,0x63,0xCB,0x71,0x95,0x4A,0x9F,0x4E,
            0x48,0xA5,0x99,0x4E,0x37,0xA0,0x2B,0xAF};
    static const uint8_t kSqn[6] = {0xFF,0x9B,0xB4,0xD0,0xB6,0x07};
    int rc = softsim_session_create_with_milenage(kKi, kOpc, kSqn, &session);
    LOGI("companion softsim create rc=%d session=%p", rc, (void *)session);
    if (rc == SOFTSIM_OK && session != nullptr) softsim_session_destroy(session);

    char detail[32];
    snprintf(detail, sizeof(detail), "SS_%d\n", rc);
    write_all(client, detail, strlen(detail));
    close(client);

    if (rc == SOFTSIM_OK) {
        LOGI("starting softsim runner thread");
        std::thread([] { run_softsim(); }).detach();
    }
}

class SoftsimModule : public zygisk::ModuleBase {
public:
    void onLoad(zygisk::Api *api, JNIEnv *env) override {
        this->api = api; this->env = env;
        LOGI("onLoad");
    }

    void preAppSpecialize(zygisk::AppSpecializeArgs *args) override {
#if !SOFTSIM_ZYGISK_ENABLED
        (void)args;
        return;  // do not connect companion at all when disabled
#endif
        // connectCompanion must be called in preAppSpecialize (before sandbox).
        // Companion is idempotent; only the first call binds HAL/creates card.
        if (args != nullptr && args->nice_name != nullptr) {
            const char *name = env->GetStringUTFChars(args->nice_name, nullptr);
            if (name != nullptr) {
                LOGI("preAppSpecialize name=%s", name);
                env->ReleaseStringUTFChars(args->nice_name, name);
                env->ExceptionClear();
            }
        }
        int fd = api->connectCompanion();
        if (fd < 0) { LOGE("connectCompanion failed"); return; }
        char c = 's';
        write_all(fd, &c, 1);
        char buf[16] = {0};
        ssize_t n = read(fd, buf, sizeof(buf) - 1);
        close(fd);
        LOGI("companion reply: %s", buf);
    }

    void postAppSpecialize(const zygisk::AppSpecializeArgs *) override {}

private:
    zygisk::Api *api = nullptr;
    JNIEnv *env = nullptr;
};

REGISTER_ZYGISK_MODULE(SoftsimModule)
REGISTER_ZYGISK_COMPANION(companion_handler)

// Pure Zygisk softsim: no Android app, no Xposed.
// Companion (root) binds the vendor UIM Remote AIDL HAL directly and drives
// softsim-core. ModuleBase only keeps the companion alive.
#include <android/log.h>
#include <jni.h>
#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <thread>
#include <utility>
#include <unistd.h>

#include <android/binder_ibinder.h>
#include <sys/system_properties.h>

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

/* --- live vSIM mark toggle (target: vendor Java bridge) --- */
// Hook both processes that can issue setVsimStatus on ColorOS:
//  - com.qualcomm.uimremoteclient: the vendor Java bridge (historical proof).
//  - com.android.phone: system telephony process.
static const char *kBridgeProc = "com.qualcomm.uimremoteclient";
static const char *kPhoneProc = "com.android.phone";
static const char *kVsimModePath = "/data/adb/modules/softsim/config/vsim_mode";

static int read_vsim_mode() {
    // Preferred: read the persist property. The phone process (radio uid) is
    // SELinux-restricted from opening /data/adb/modules files, so the file
    // mirror below is often unreadable from here and silently returns 0.
    // softsim-cli writes BOTH the property (via resetprop through property
    // service) and the file mirror.
    char buf[32] = {0};
    int n = __system_property_get("persist.softsim.vsim.mode", buf);
    if (n > 0) {
        int v = std::atoi(buf);
        return (v == -1 || v == 0) ? v : 0;
    }
    // Fallback: file mirror (works when injected into an unconfined process).
    FILE *f = fopen(kVsimModePath, "r");
    if (!f) return 0;  // default: leave vendor behaviour intact
    size_t fn = fread(buf, 1, sizeof(buf) - 1, f);
    fclose(f);
    buf[fn] = '\0';
    int v = std::atoi(buf);
    return (v == -1 || v == 0) ? v : 0;
}

// Return the live Application Context via ActivityThread.currentApplication().
// On ColorOS com.android.phone this is com.android.phone.shell.DecouplingPhoneApp,
// which OplusTelephonyManager.getInstance(Context) accepts. Passing null (the
// old code) always returns null in postAppSpecialize.
static jobject current_context(JNIEnv *env) {
    jclass at = env->FindClass("android/app/ActivityThread");
    if (!at) { env->ExceptionClear(); return nullptr; }
    jmethodID cur = env->GetStaticMethodID(at, "currentApplication", "()Landroid/app/Application;");
    jobject app = cur ? env->CallStaticObjectMethod(at, cur) : nullptr;
    env->DeleteLocalRef(at);
    if (env->ExceptionCheck()) { env->ExceptionClear(); return nullptr; }
    return app;  // caller owns the local ref
}

// Apply vsim mark. Frida-verified working sequence on PLQ110/ColorOS:
//   ctx = ActivityThread.currentApplication()
//   otm = OplusTelephonyManager.getInstance(ctx)
//   otm.setVsimStatus(v)  // signature (I)I — returns int, NOT void
//   otm.setVsimId(v)      // signature (I)I
static bool apply_vsim_mode(JNIEnv *env, int v) {
    char mark[160];
    snprintf(mark, sizeof(mark),
             "/data/adb/modules/softsim/run/vsim_entered_%d", v);
    FILE *ef = fopen(mark, "w");
    if (ef) { fputs("1", ef); fclose(ef); }

    jobject ctx = current_context(env);
    if (!ctx) {
        LOGE("currentApplication() null; vsim_mode=%d not applied", v);
        return false;
    }
    // Diagnostic: log the concrete Context class we obtained.
    jclass ctxCls = env->GetObjectClass(ctx);
    jclass clsClass = env->FindClass("java/lang/Class");
    jmethodID getName = clsClass ? env->GetMethodID(clsClass, "getName", "()Ljava/lang/String;") : nullptr;
    if (ctxCls && getName) {
        jstring cname = static_cast<jstring>(env->CallObjectMethod(ctxCls, getName));
        const char *cs = cname ? env->GetStringUTFChars(cname, nullptr) : nullptr;
        LOGI("ctx class=%s", cs ? cs : "?");
        if (cs) env->ReleaseStringUTFChars(cname, cs);
        if (cname) env->DeleteLocalRef(cname);
    }
    if (ctxCls) env->DeleteLocalRef(ctxCls);
    if (clsClass) env->DeleteLocalRef(clsClass);

    // Use FindClass (system classloader) instead of Class.forName (caller's
    // classloader, which is unreliable on an AttachCurrentThread background
    // thread). This matches how Frida resolved the class successfully.
    jclass otm = env->FindClass("android/telephony/OplusTelephonyManager");
    if (!otm) {
        env->ExceptionClear();
        LOGE("FindClass OplusTelephonyManager failed; vsim_mode=%d not applied", v);
        env->DeleteLocalRef(ctx);
        return false;
    }

    // getInstance uses a covariant return type: the declared signature is
    // (Context)Landroid/telephony/OplusTelephonyManager; NOT (Context)Object.
    // GetStaticMethodID matches the return type strictly; using Object here
    // returns null even though the method exists.
    jmethodID getInstance = env->GetStaticMethodID(
            otm, "getInstance",
            "(Landroid/content/Context;)Landroid/telephony/OplusTelephonyManager;");
    jobject inst = nullptr;
    if (getInstance) {
        inst = env->CallStaticObjectMethod(otm, getInstance, ctx);
        if (env->ExceptionCheck()) {
            // Capture the exception class/message for diagnosis.
            jthrowable ex = env->ExceptionOccurred();
            env->ExceptionDescribe();
            env->ExceptionClear();
            LOGE("getInstance threw exception (cleared)");
            if (ex) env->DeleteLocalRef(ex);
        }
    } else {
        env->ExceptionClear();
        LOGE("getInstance method ID null");
    }
    env->DeleteLocalRef(ctx);
    if (!inst) {
        LOGE("OTM getInstance(ctx) failed; vsim_mode=%d not applied", v);
        env->DeleteLocalRef(otm);
        return false;
    }
    jclass ic = env->GetObjectClass(inst);

    bool ok = true;
    // Correct signature: (I)I — return type is int, verified via Frida.
    jmethodID setStatus = env->GetMethodID(ic, "setVsimStatus", "(I)I");
    if (setStatus) {
        jint r = env->CallIntMethod(inst, setStatus, static_cast<jint>(v));
        if (env->ExceptionCheck()) { env->ExceptionClear(); LOGE("setVsimStatus(%d) threw", v); ok = false; }
        else LOGI("setVsimStatus(%d) -> %d applied", v, r);
    } else { env->ExceptionClear(); LOGE("setVsimStatus (I)I not found"); ok = false; }

    jmethodID setId = env->GetMethodID(ic, "setVsimId", "(I)I");
    if (setId) {
        jint r = env->CallIntMethod(inst, setId, static_cast<jint>(v));
        if (env->ExceptionCheck()) { env->ExceptionClear(); LOGE("setVsimId(%d) threw", v); ok = false; }
        else LOGI("setVsimId(%d) -> %d applied", v, r);
    } else { env->ExceptionClear(); LOGE("setVsimId (I)I not found"); ok = false; }

    char applied[128];
    snprintf(applied, sizeof(applied), "/data/adb/modules/softsim/run/vsim_applied_%d", v);
    FILE *mf = fopen(applied, "w");
    if (mf) { fputs(ok ? "1" : "0", mf); fclose(mf); }

    env->DeleteLocalRef(ic); env->DeleteLocalRef(inst);
    env->DeleteLocalRef(otm);
    return ok;
}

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
        { FILE *pf = fopen("/data/adb/modules/softsim/run/zygisk_onload_called", "a");
          if (pf) { fputs("1\n", pf); fclose(pf); } }
        LOGI("onLoad");
    }

    void preAppSpecialize(zygisk::AppSpecializeArgs *args) override {
        bridge_target_ = false;
        if (args != nullptr && args->nice_name != nullptr) {
            const char *name = env->GetStringUTFChars(args->nice_name, nullptr);
            if (name != nullptr) {
                // Only com.android.phone owns OplusTelephonyManager and the
                // UIM state machine. Injecting everywhere (old DIAG code)
                // wasted work and spammed logs with getInstance failures.
                bridge_target_ = (std::strcmp(name, "com.android.phone") == 0);
                if (bridge_target_) LOGI("preAppSpecialize vsim target=%s", name);
                env->ReleaseStringUTFChars(args->nice_name, name);
                env->ExceptionClear();
            }
        }
#if !SOFTSIM_ZYGISK_ENABLED
        // softsim companion disabled; do not connect it. vSIM toggle still
        // runs in postAppSpecialize for the phone process.
        return;
#endif
        int fd = api->connectCompanion();
        if (fd < 0) { LOGE("connectCompanion failed"); return; }
        char c = 's';
        write_all(fd, &c, 1);
        char buf[16] = {0};
        ssize_t n = read(fd, buf, sizeof(buf) - 1);
        close(fd);
        LOGI("companion reply: %s", buf);
    }

    void postAppSpecialize(const zygisk::AppSpecializeArgs *) override {
        { FILE *pf = fopen("/data/adb/modules/softsim/run/zygisk_post_called", "a");
          if (pf) { fputs("1\n", pf); fclose(pf); } }
        if (!bridge_target_) return;
        if (env->GetJavaVM(&jvm_) != JNI_OK) {
            LOGE("GetJavaVM failed; live toggle disabled");
            return;
        }
        // Apply runs on a background thread that retries until the Application
        // object exists. In postAppSpecialize currentApplication() is still
        // null; the first successful apply happens a few seconds later once
        // the phone process has finished binding its Application.
        int initial = read_vsim_mode();
        last_mode_.store(initial);
        LOGI("vsim toggle attached, initial mode=%d", initial);
        std::thread([this]() {
            bool applied_once = false;
            int consecutive_fail = 0;
            for (;;) {
                sleep(1);
                int v = read_vsim_mode();
                bool mode_changed = (v != last_mode_.load());
                // Retry every 3s until first success; afterwards only act on
                // config changes (WebUI writes config/vsim_mode).
                if (!mode_changed && applied_once) continue;
                if (!mode_changed && !applied_once && ++consecutive_fail % 3 != 0) continue;

                if (mode_changed) LOGI("vsim_mode %d -> %d", last_mode_.load(), v);
                JNIEnv *tenv = nullptr;
                JavaVMAttachArgs a{};
                a.version = JNI_VERSION_1_6;
                a.name = const_cast<char *>("vsimswitch");
                a.group = nullptr;
                if (jvm_->AttachCurrentThread(&tenv, &a) == JNI_OK && tenv) {
                    bool ok = apply_vsim_mode(tenv, v);
                    jvm_->DetachCurrentThread();
                    if (ok) {
                        last_mode_.store(v);
                        applied_once = true;
                        consecutive_fail = 0;
                    } else {
                        LOGI("apply deferred (Application not ready), retrying");
                    }
                }
            }
        }).detach();
    }

private:
    zygisk::Api *api = nullptr;
    JNIEnv *env = nullptr;
    JavaVM *jvm_ = nullptr;
    bool bridge_target_ = false;
    std::atomic<int> last_mode_{0};
};

REGISTER_ZYGISK_MODULE(SoftsimModule)
REGISTER_ZYGISK_COMPANION(companion_handler)

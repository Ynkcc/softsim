// Zygisk module: keep gsm.vsim.status=0 while the Qualcomm UIM Remote Java
// bridge is alive, so ColorOS promotes a remote/physical-backed SIM to READY
// and establishes the PS data call.
//
// Why a Zygisk module instead of plain `resetprop`:
//   - `uimremoteclient` is a system-signed process; `verifyAuthenticity()`
//     only allows whitelisted packages to call uimRemoteEvent().
//   - The missing state transition happens inside that process via
//     OplusTelephonyManager.setVsimStatus(0) (see OplusUimRemoteClientService
//     .setSoftsimStatus). We cannot call it from our own app, but we can run
//     code inside the bridge process and invoke it with JNI reflection.
//   - Companion (root) is used only as a fallback to set the property via
//     resetprop, in case the in-process reflection is blocked.
//
// Target process: com.qualcomm.uimremoteclient
#include <android/log.h>
#include <jni.h>
#include <cstdio>
#include <cstring>
#include <string>
#include <unistd.h>

#include "zygisk.hpp"

#define LOG_TAG "VsimStatus"
#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, LOG_TAG, __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, __VA_ARGS__)

static const char *kTargetProc = "com.qualcomm.uimremoteclient";
static const char *kPropName = "gsm.vsim.status";

static void write_all(int fd, const void *buf, size_t len) {
    const char *p = static_cast<const char *>(buf);
    while (len > 0) {
        ssize_t n = write(fd, p, len);
        if (n <= 0) return;
        p += n;
        len -= static_cast<size_t>(n);
    }
}

static int read_line(int fd, char *buf, int cap) {
    int n = 0;
    while (n < cap - 1) {
        char c;
        if (read(fd, &c, 1) != 1) { buf[n] = 0; return -1; }
        if (c == '\n') break;
        buf[n++] = c;
    }
    buf[n] = 0;
    return n;
}

// Companion runs as root. It can set the property directly in the property
// area (bypassing property_service) using resetprop from APatch/Magisk/KernelSU.
static void companion_handler(int client) {
    char cmd;
    if (read(client, &cmd, 1) != 1) { close(client); return; }
    if (cmd != 's') { close(client); return; }

    const char *candidates[] = {
        "/data/adb/ap/bin/resetprop",
        "/data/adb/magisk/resetprop",
        "/data/adb/ksu/bin/resetprop",
        nullptr
    };
    bool ok = false;
    for (int i = 0; candidates[i] != nullptr; ++i) {
        char path[256];
        snprintf(path, sizeof(path), "%s -n %s 0", candidates[i], kPropName);
        if (system(path) == 0) { ok = true; break; }
    }
    write_all(client, ok ? "OK\n" : "FAIL\n", ok ? 3 : 5);
    close(client);
}

class VsimStatusModule : public zygisk::ModuleBase {
public:
    void onLoad(zygisk::Api *api, JNIEnv *env) override {
        this->api = api;
        this->env = env;
        LOGI("onLoad loaded");
    }

    void preAppSpecialize(zygisk::AppSpecializeArgs *args) override {
        target_ = false;
        LOGI("preAppSpecialize entered");
        if (args == nullptr || args->nice_name == nullptr) {
            LOGI("preAppSpecialize no nice_name");
            return;
        }
        const char *name = env->GetStringUTFChars(args->nice_name, nullptr);
        if (name == nullptr) return;
        target_ = (strcmp(name, kTargetProc) == 0);
        LOGI("nice_name=%s target=%d", name, target_ ? 1 : 0);
        env->ReleaseStringUTFChars(args->nice_name, name);
        env->ExceptionClear();

        if (!target_) return;

        // Ask root companion to set gsm.vsim.status=0 via resetprop.
        // This is the fallback path; the in-process reflection below is
        // preferred because it matches what the Java bridge itself does.
        int fd = api->connectCompanion();
        if (fd >= 0) {
            char c = 's';
            write_all(fd, &c, 1);
            char result[16] = {0};
            read_line(fd, result, sizeof(result));
            close(fd);
            LOGI("companion setprop result=%s", result);
        } else {
            LOGE("connectCompanion failed");
        }

        // By default the module library stays loaded after specialization;
        // postAppSpecialize needs JNIEnv for OplusTelephonyManager reflection.
    }

    void postAppSpecialize(const zygisk::AppSpecializeArgs *args) override {
        (void)args;
        if (!target_) return;

        // Reflectively call:
        //   Class.forName("android.telephony.OplusTelephonyManager")
        //     .getDeclaredMethod("getInstance", Context.class)
        //     .invoke(null, this)
        //     .getClass().getDeclaredMethod("setVsimStatus", int.class)
        //     .invoke(instance, 0)
        // This runs inside the bridge process, so it has the framework
        // permissions that our own app lacks.
        jclass cls = env->FindClass("java/lang/Class");
        if (cls == nullptr) { env->ExceptionClear(); LOGE("Class not found"); return; }

        jmethodID forName = env->GetStaticMethodID(cls, "forName", "(Ljava/lang/String;)Ljava/lang/Class;");
        jstring className = env->NewStringUTF("android.telephony.OplusTelephonyManager");
        jclass otm = static_cast<jclass>(env->CallStaticObjectMethod(cls, forName, className));
        env->DeleteLocalRef(className);
        if (otm == nullptr) { env->ExceptionClear(); LOGE("OplusTelephonyManager not found"); return; }

        // getInstance(Context) needs a Context. In postAppSpecialize the
        // Application object is not created yet, so pass null; most OPlus
        // implementations accept null for the singleton. If this fails,
        // the companion resetprop fallback already covers the property.
        jmethodID getInstance = env->GetStaticMethodID(otm, "getInstance", "(Landroid/content/Context;)Ljava/lang/Object;");
        jobject instance = nullptr;
        if (getInstance != nullptr) {
            instance = env->CallStaticObjectMethod(otm, getInstance, static_cast<jobject>(nullptr));
        }
        if (instance == nullptr) {
            env->ExceptionClear();
            LOGI("getInstance(null) failed; relying on companion resetprop");
            env->DeleteLocalRef(otm);
            return;
        }

        jclass instCls = env->GetObjectClass(instance);
        jmethodID setVsimStatus = env->GetMethodID(instCls, "setVsimStatus", "(I)V");
        if (setVsimStatus != nullptr) {
            env->CallVoidMethod(instance, setVsimStatus, 0);
            env->ExceptionClear();
            LOGI("called setVsimStatus(0)");
        } else {
            env->ExceptionClear();
            LOGE("setVsimStatus not found");
        }

        jmethodID setVsimId = env->GetMethodID(instCls, "setVsimId", "(I)V");
        if (setVsimId != nullptr) {
            env->CallVoidMethod(instance, setVsimId, 0);
            env->ExceptionClear();
            LOGI("called setVsimId(0)");
        }

        env->DeleteLocalRef(instCls);
        env->DeleteLocalRef(instance);
        env->DeleteLocalRef(otm);
    }

private:
    zygisk::Api *api = nullptr;
    JNIEnv *env = nullptr;
    bool target_ = false;
};

REGISTER_ZYGISK_MODULE(VsimStatusModule)
REGISTER_ZYGISK_COMPANION(companion_handler)

// Zygisk module: live-toggle ColorOS vSIM marking for the UIM Remote slot.
//
// Target: com.qualcomm.uimremoteclient (system-signed vendor Java bridge).
// Reads /data/adb/modules/softsim/config/vsim_mode every 1s; when it changes,
// reflectively calls OplusTelephonyManager.setVsimStatus(v) + setVsimId(v):
//   v = 0  -> VSIM_STATUS_REDTEA: "全球上网/ORoaming" UI (default)
//   v = -1 -> VSIM_STATUS_NONE:   no vSIM mark, aims for regular-SIM UI
//
// Resident in the bridge process for live toggling. No companion.
// CLI: softsim-cli vsim mode 0|-1 ; softsim-cli vsim status
#include <android/log.h>
#include <jni.h>

#include <atomic>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <thread>
#include <unistd.h>

#include "zygisk.hpp"

#define LOG_TAG "VsimSwitch"
#define LOGI(...) __android_log_print(ANDROID_LOG_INFO, LOG_TAG, __VA_ARGS__)
#define LOGE(...) __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, __VA_ARGS__)

static const char *kTargetProc = "com.qualcomm.uimremoteclient";
static const char *kModePath = "/data/adb/modules/softsim/config/vsim_mode";

static int read_mode() {
    FILE *f = fopen(kModePath, "r");
    if (!f) return 0;
    char buf[32] = {0};
    size_t n = fread(buf, 1, sizeof(buf) - 1, f);
    fclose(f);
    buf[n] = '\0';
    int v = std::atoi(buf);
    return (v == -1 || v == 0) ? v : 0;
}

static void apply_mode(JNIEnv *env, int v) {
    jclass classCls = env->FindClass("java/lang/Class");
    if (!classCls) { env->ExceptionClear(); return; }
    jmethodID forName = env->GetStaticMethodID(classCls, "forName", "(Ljava/lang/String;)Ljava/lang/Class;");
    jstring name = env->NewStringUTF("android.telephony.OplusTelephonyManager");
    jclass otm = static_cast<jclass>(env->CallStaticObjectMethod(classCls, forName, name));
    env->DeleteLocalRef(name);
    if (!otm) { env->ExceptionClear(); env->DeleteLocalRef(classCls); return; }

    jmethodID getInstance = env->GetStaticMethodID(otm, "getInstance", "(Landroid/content/Context;)Ljava/lang/Object;");
    jobject inst = getInstance ? env->CallStaticObjectMethod(otm, getInstance, static_cast<jobject>(nullptr)) : nullptr;
    if (!inst) {
        env->ExceptionClear();
        LOGE("getInstance(null) failed; cannot apply vsim_mode=%d", v);
        env->DeleteLocalRef(otm); env->DeleteLocalRef(classCls);
        return;
    }
    jclass instCls = env->GetObjectClass(inst);

    jmethodID setStatus = env->GetMethodID(instCls, "setVsimStatus", "(I)V");
    if (setStatus) {
        env->CallVoidMethod(inst, setStatus, v);
        if (env->ExceptionCheck()) { env->ExceptionClear(); LOGE("setVsimStatus(%d) threw", v); }
        else LOGI("setVsimStatus(%d) applied", v);
    } else { env->ExceptionClear(); LOGE("setVsimStatus not found"); }

    jmethodID setId = env->GetMethodID(instCls, "setVsimId", "(I)V");
    if (setId) {
        env->CallVoidMethod(inst, setId, v);
        if (env->ExceptionCheck()) { env->ExceptionClear(); LOGE("setVsimId(%d) threw", v); }
        else LOGI("setVsimId(%d) applied", v);
    } else { env->ExceptionClear(); }

    env->DeleteLocalRef(instCls);
    env->DeleteLocalRef(inst);
    env->DeleteLocalRef(otm);
    env->DeleteLocalRef(classCls);
}

class VsimSwitchModule : public zygisk::ModuleBase {
public:
    void onLoad(zygisk::Api *api, JNIEnv *env) override {
        api_ = api; env_ = env;
    }

    void preAppSpecialize(zygisk::AppSpecializeArgs *args) override {
        target_ = false;
        if (!args || !args->nice_name) return;
        const char *name = env_->GetStringUTFChars(args->nice_name, nullptr);
        if (!name) return;
        target_ = (std::strcmp(name, kTargetProc) == 0);
        env_->ReleaseStringUTFChars(args->nice_name, name);
        env_->ExceptionClear();
    }

    void postAppSpecialize(const zygisk::AppSpecializeArgs *args) override {
        (void)args;
        if (!target_) return;
        int initial = read_mode();
        last_.store(initial);
        LOGI("attached, initial vsim_mode=%d", initial);
        apply_mode(env_, initial);

        if (env_->GetJavaVM(&jvm_) != JNI_OK) {
            LOGE("GetJavaVM failed; live toggle disabled");
            return;
        }
        std::thread([this]() {
            for (;;) {
                sleep(1);
                int v = read_mode();
                if (v != last_.load()) {
                    LOGI("vsim_mode %d -> %d", last_.load(), v);
                    last_.store(v);
                    JNIEnv *tenv = nullptr;
                    JavaVMAttachArgs aargs{};
                    aargs.version = JNI_VERSION_1_6;
                    aargs.name = const_cast<char *>("vsimswitch");
                    aargs.group = nullptr;
                    jint rc = jvm_->AttachCurrentThread(&tenv, &aargs);
                    if (rc == JNI_OK && tenv) {
                        apply_mode(tenv, v);
                        jvm_->DetachCurrentThread();
                    } else {
                        LOGE("AttachCurrentThread failed rc=%d", rc);
                    }
                }
            }
        }).detach();
    }

private:
    zygisk::Api *api_ = nullptr;
    JNIEnv *env_ = nullptr;
    JavaVM *jvm_ = nullptr;
    bool target_ = false;
    std::atomic<int> last_{0};
};

REGISTER_ZYGISK_MODULE(VsimSwitchModule)

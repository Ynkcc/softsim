// Full softsim AIDL client running inside the Zygisk root companion.
// No Android app / Xposed. API mirrors bindings/native/uimremote/probe.cpp.
#include <android/binder_ibinder.h>
#include <android/log.h>
#include <dlfcn.h>
#include <chrono>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <string>
#include <thread>
#include <vector>

#include "aidl/vendor/qti/hardware/radio/uim_remote_client/BnUimRemoteServiceClientIndication.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_client/BnUimRemoteServiceClientResponse.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_client/IUimRemoteServiceClient.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_client/UimRemoteEventReqType.h"
#include "softsim.h"

extern "C" AIBinder *AServiceManager_getService(const char *name) __attribute__((weak));
extern "C" void ABinderProcess_setThreadPoolMaxThreadCount(uint32_t count) __attribute__((weak));
extern "C" void ABinderProcess_startThreadPool() __attribute__((weak));

// VINTF AIDL generated code calls this; forward to the platform implementation
// (same shim as bindings/native/uimremote/probe.cpp).
extern "C" void AIBinder_markVintfStability(AIBinder *binder) {
    using Fn = void (*)(AIBinder *);
    static Fn fn = reinterpret_cast<Fn>(dlsym(RTLD_NEXT, "AIBinder_markVintfStability"));
    if (fn != nullptr) fn(binder);
}

namespace qti = aidl::vendor::qti::hardware::radio::uim_remote_client;
using qti::BnUimRemoteServiceClientIndication;
using qti::BnUimRemoteServiceClientResponse;
using qti::IUimRemoteServiceClient;
using qti::UimRemoteEventReqType;

#define LOG_TAG "ZSRunner"

static void zsLog(const char *fmt, ...);

#define LOGI(...) do { __android_log_print(ANDROID_LOG_INFO, LOG_TAG, __VA_ARGS__); zsLog(__VA_ARGS__); } while (0)
#define LOGE(...) do { __android_log_print(ANDROID_LOG_ERROR, LOG_TAG, __VA_ARGS__); zsLog(__VA_ARGS__); } while (0)

static void zsLog(const char *fmt, ...) {
    FILE *f = std::fopen("/data/local/tmp/zygisk-softsim.log", "a");
    if (f == nullptr) return;
    va_list ap;
    va_start(ap, fmt);
    std::vfprintf(f, fmt, ap);
    va_end(ap);
    std::fprintf(f, "\n");
    std::fclose(f);
}

// Golden CMCC physical-card ATR (matches the SIM currently in the device).
static const uint8_t kAtr[] = {
        0x3B, 0x9F, 0x94, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xE0, 0x73,
        0xFE, 0x21, 0x1B, 0x63, 0x62, 0x13, 0x4E, 0x83, 0x00, 0x90, 0x00, 0xFA};

std::string zsToHex(const std::vector<uint8_t> &d) {
    static const char k[] = "0123456789ABCDEF";
    std::string s;
    s.reserve(d.size() * 2);
    for (uint8_t b : d) { s.push_back(k[b >> 4]); s.push_back(k[b & 0xF]); }
    return s;
}

class ZsResponse final : public BnUimRemoteServiceClientResponse {
public:
    ::ndk::ScopedAStatus uimRemoteServiceClientApduResp(int32_t slot, int32_t status) override {
        LOGI("APDU_RESP slot=%d status=%d", slot, status);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceClientEventResp(int32_t slot, int32_t status) override {
        LOGI("EVENT_RESP slot=%d status=%d", slot, status);
        return ::ndk::ScopedAStatus::ok();
    }
};

class ZsIndication final : public BnUimRemoteServiceClientIndication {
public:
    ZsIndication(std::shared_ptr<IUimRemoteServiceClient> service, SoftSimSession *session)
        : service_(std::move(service)), session_(session) {}

    ::ndk::ScopedAStatus uimRemoteServiceClientApduInd(const std::vector<uint8_t> &cmd) override {
        LOGI("APDU_IND %s", zsToHex(cmd).c_str());
        std::vector<uint8_t> rsp(1024);
        size_t len = 0;
        int rc = softsim_apdu_transmit(session_, cmd.data(), cmd.size(), rsp.data(), rsp.size(), &len);
        if (rc != SOFTSIM_OK) { LOGE("transmit failed %d", rc); return ::ndk::ScopedAStatus::ok(); }
        rsp.resize(len);
        LOGI("APDU_RSP %s", zsToHex(rsp).c_str());
        service_->uimRemoteServiceClientApduReq(0, 0, rsp);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientCardInitStatusInd(
            const qti::UimRemoteClientCardInitStatusType &status) override {
        LOGI("cardInitStatus slots=%u apps=%zu", status.numOfActiveSlots, status.appInfo.size());
        for (size_t i = 0; i < status.appInfo.size(); ++i) {
            LOGI("app[%zu] type=%d state=%d", i,
                 static_cast<int>(status.appInfo[i].appType),
                 static_cast<int>(status.appInfo[i].appState));
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientConnectInd() override { sendReset("connect"); return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus uimRemoteServiceClientDisconnectInd() override { return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus uimRemoteServiceClientPowerDownInd(bool, int32_t) override { return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus uimRemoteServiceClientPowerUpInd(bool, int32_t, bool, int32_t) override { sendReset("powerup"); return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus uimRemoteServiceClientResetInd() override { sendReset("reset"); return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus uimRemoteServiceClientServiceInd(bool) override { return ::ndk::ScopedAStatus::ok(); }
    ::ndk::ScopedAStatus uimRemoteServiceClientRadioStateIndication(int32_t, int32_t) override { return ::ndk::ScopedAStatus::ok(); }

    void sendReset(const char *reason) {
        softsim_session_reset(session_);
        UimRemoteEventReqType event{};
        event.event = 5; // CARD_RESET
        event.atr.assign(kAtr, kAtr + sizeof(kAtr));
        event.has_transport = true; event.transport = 2;
        event.has_usage = true; event.usage = 1;
        service_->uimRemoteServiceClientEventReq(0, event);
        LOGI("CARD_RESET after %s", reason);
    }

private:
    std::shared_ptr<IUimRemoteServiceClient> service_;
    SoftSimSession *session_;
};

static void setVsimStatusProp() {
    // Root companion: use resetprop -n so the property is set in the
    // in-memory area (bypassing property_service restrictions).
    const char *candidates[] = {
        "/data/adb/ap/bin/resetprop",
        "/data/adb/magisk/resetprop",
        "/data/adb/ksu/bin/resetprop",
        nullptr
    };
    for (int i = 0; candidates[i] != nullptr; ++i) {
        char cmd[256];
        snprintf(cmd, sizeof(cmd), "%s -n gsm.vsim.status 0", candidates[i]);
        if (std::system(cmd) == 0) { LOGI("gsm.vsim.status=0 via %s", candidates[i]); return; }
    }
    LOGE("resetprop failed for gsm.vsim.status");
}

void run_softsim() {
    LOGI("run_softsim start");
    setVsimStatusProp();
    if (ABinderProcess_setThreadPoolMaxThreadCount != nullptr) {
        ABinderProcess_setThreadPoolMaxThreadCount(4);
    }
    if (ABinderProcess_startThreadPool != nullptr) {
        ABinderProcess_startThreadPool();
    }
    LOGI("binder threadpool started");
    std::string instance = std::string(IUimRemoteServiceClient::descriptor) + "/uimRemoteClient0";
    ndk::SpAIBinder binder(AServiceManager_getService(instance.c_str()));
    if (binder.get() == nullptr) { LOGE("no binder %s", instance.c_str()); return; }
    auto service = IUimRemoteServiceClient::fromBinder(binder);
    if (service == nullptr) { LOGE("fromBinder failed"); return; }

    static const uint8_t kKi[16] = {
            0x46,0x5B,0x5C,0xE8,0xB1,0x99,0xB4,0x9F,
            0xAA,0x5F,0x0A,0x2E,0xE2,0x38,0xA6,0xBC};
    static const uint8_t kOpc[16] = {
            0xCD,0x63,0xCB,0x71,0x95,0x4A,0x9F,0x4E,
            0x48,0xA5,0x99,0x4E,0x37,0xA0,0x2B,0xAF};
    static const uint8_t kSqn[6] = {0xFF,0x9B,0xB4,0xD0,0xB6,0x07};
    SoftSimSession *session = nullptr;
    if (softsim_session_create_with_milenage(kKi, kOpc, kSqn, &session) != SOFTSIM_OK) {
        LOGE("session create failed"); return;
    }

    auto response = ndk::SharedRefBase::make<ZsResponse>();
    auto indication = ndk::SharedRefBase::make<ZsIndication>(service, session);
    auto st = service->setCallback(response, indication);
    if (!st.isOk()) { LOGE("setCallback failed"); softsim_session_destroy(session); return; }
    LOGI("setCallback OK");

    UimRemoteEventReqType conn{};
    conn.event = 1; // CONN_AVAILABLE
    conn.has_transport = true; conn.transport = 2;
    conn.has_usage = true; conn.usage = 1;
    service->uimRemoteServiceClientEventReq(0, conn);
    LOGI("CONN_AVAILABLE sent");

    // Some ROMs need an explicit CARD_RESET to kick off APDU flow.
    std::this_thread::sleep_for(std::chrono::milliseconds(500));
    UimRemoteEventReqType reset{};
    reset.event = 5;
    reset.atr.assign(kAtr, kAtr + sizeof(kAtr));
    reset.has_transport = true; reset.transport = 2;
    reset.has_usage = true; reset.usage = 1;
    service->uimRemoteServiceClientEventReq(0, reset);
    LOGI("CARD_RESET sent proactively");

    for (;;) std::this_thread::sleep_for(std::chrono::seconds(1));
}

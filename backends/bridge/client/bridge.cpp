#include <android/binder_ibinder.h>
#include <dlfcn.h>

extern "C" AIBinder *AServiceManager_getService(const char *name) __attribute__((weak));

extern "C" void AIBinder_markVintfStability(AIBinder *binder) {
    using Fn = void (*)(AIBinder *);
    static Fn fn = reinterpret_cast<Fn>(dlsym(RTLD_NEXT, "AIBinder_markVintfStability"));
    if (fn != nullptr) {
        fn(binder);
    }
}
extern "C" void ABinderProcess_setThreadPoolMaxThreadCount(uint32_t count) __attribute__((weak));
extern "C" void ABinderProcess_startThreadPool() __attribute__((weak));

#include <atomic>
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <cstdlib>
#include <memory>
#include <string>
#include <thread>
#include <vector>

#include "softsim.h"

#include "aidl/vendor/qti/hardware/radio/uim_remote_client/BnUimRemoteServiceClientIndication.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_client/BnUimRemoteServiceClientResponse.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_client/IUimRemoteServiceClient.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_client/UimRemoteEventReqType.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_server/BnUimRemoteServiceServerIndication.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_server/BnUimRemoteServiceServerResponse.h"
#include "aidl/vendor/qti/hardware/radio/uim_remote_server/IUimRemoteServiceServer.h"

namespace qti = aidl::vendor::qti::hardware::radio::uim_remote_client;
namespace qti_server = aidl::vendor::qti::hardware::radio::uim_remote_server;

using qti::BnUimRemoteServiceClientIndication;
using qti::BnUimRemoteServiceClientResponse;
using qti::IUimRemoteServiceClient;
using qti::UimRemoteEventReqType;

namespace {

constexpr int32_t kEventConnUnavailable = 0;
constexpr int32_t kEventConnAvailable = 1;
constexpr int32_t kEventCardInserted = 2;
constexpr int32_t kEventCardReset = 5;
// 一加物理卡（slot2）的真实 ATR，来自实体卡 golden 数据。
constexpr uint8_t kAtr[] = {
        0x3B, 0x9F, 0x94, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xE0, 0x73,
        0xFE, 0x21, 0x1B, 0x63, 0x62, 0x13, 0x4E, 0x83, 0x00, 0x90, 0x00, 0xFA};

constexpr const char *kQmicli = "/data/local/tmp/libqmi-android/bin/qmicli";
constexpr const char *kLdPath = "LD_LIBRARY_PATH=/data/local/tmp/libqmi-android/lib";
constexpr int kPhysSlot = 2;
constexpr const char *kUsimAid = "A0000000871002FF86FFFF89FFFFFFFF";
int g_channel = 1;

std::string toHex(const std::vector<uint8_t> &data);

std::string runCommand(const std::string &cmd) {
    std::string out;
    FILE *pipe = popen(cmd.c_str(), "r");
    if (pipe == nullptr) return out;
    char buf[512];
    while (fgets(buf, sizeof(buf), pipe) != nullptr) out += buf;
    pclose(pipe);
    return out;
}

int openPhysicalChannel() {
    std::string cmd = std::string(kLdPath) + " " + kQmicli +
            " -d qrtr://0 --uim-open-logical-channel=" + std::to_string(kPhysSlot) +
            "," + kUsimAid + " 2>/dev/null";
    std::string out = runCommand(cmd);
    std::fprintf(stderr, "[bridge] open channel: %s", out.c_str());
    auto pos = out.find("completed:");
    if (pos != std::string::npos) {
        int ch = std::atoi(out.c_str() + pos + 10);
        if (ch > 0) return ch;
    }
    return 1;
}

int bridgeApduTransmit(const uint8_t *cmd, size_t cmdLen,
                       uint8_t *rsp, size_t rspCap, size_t *rspLen) {
    if (cmdLen == 0 || rspCap == 0) return -1;
    std::vector<uint8_t> apdu(cmd, cmd + cmdLen);
    // 把 CLA 的低 2 位改成物理卡逻辑通道号，保留原始类别位。
    apdu[0] = static_cast<uint8_t>((apdu[0] & 0xFC) | (g_channel & 0x03));
    std::string cmdHex = toHex(apdu);
    std::string command = std::string(kLdPath) + " " + kQmicli +
            " -d qrtr://0 --uim-send-apdu=" + std::to_string(kPhysSlot) + "," +
            std::to_string(g_channel) + "," + cmdHex + " 2>/dev/null";
    std::string out = runCommand(command);
    auto pos = out.find("completed:");
    if (pos == std::string::npos) {
        std::fprintf(stderr, "[bridge] APDU failed: %s", out.c_str());
        return -1;
    }
    const char *p = out.c_str() + pos + 10;
    size_t n = 0;
    auto nibble = [](char c) -> int {
        if (c >= '0' && c <= '9') return c - '0';
        if (c >= 'a' && c <= 'f') return c - 'a' + 10;
        if (c >= 'A' && c <= 'F') return c - 'A' + 10;
        return -1;
    };
    while (*p != '\0' && n < rspCap) {
        while (*p == ' ' || *p == ':' || *p == '\t' || *p == '\n' || *p == '\r') ++p;
        int hi = nibble(p[0]);
        int lo = nibble(p[1]);
        if (hi < 0 || lo < 0) break;
        rsp[n++] = static_cast<uint8_t>((hi << 4) | lo);
        p += 2;
    }
    *rspLen = n;
    return 0;
}

std::atomic<bool> g_seen_indication{false};
std::atomic<bool> g_waiting_radio{false};

std::string toHex(const std::vector<uint8_t> &data) {
    static const char digits[] = "0123456789ABCDEF";
    std::string out;
    out.reserve(data.size() * 2);
    for (uint8_t byte : data) {
        out.push_back(digits[byte >> 4]);
        out.push_back(digits[byte & 0x0F]);
    }
    return out;
}

class ServerResponse final : public qti_server::BnUimRemoteServiceServerResponse {
public:
    ::ndk::ScopedAStatus uimRemoteServiceServerApduResponse(int32_t token, int32_t result, const std::vector<uint8_t> &) override {
        std::fprintf(stderr, "[server] apduResp token=%d result=%d\n", token, result);
        return ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceServerConnectResponse(int32_t token, int32_t sap, int32_t max) override {
        std::fprintf(stderr, "[server] connectResp token=%d sap=%d max=%d\n", token, sap, max);
        return ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceServerDisconnectResponse(int32_t token) override {
        std::fprintf(stderr, "[server] disconnectResp token=%d\n", token);
        return ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceServerErrorResponse(int32_t token) override {
        std::fprintf(stderr, "[server] errorResp token=%d\n", token);
        return ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceServerPowerResponse(int32_t token, int32_t result) override {
        std::fprintf(stderr, "[server] powerResp token=%d result=%d\n", token, result);
        return ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceServerResetSimResponse(int32_t token, int32_t result) override {
        std::fprintf(stderr, "[server] resetResp token=%d result=%d\n", token, result);
        return ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceServerTransferAtrResponse(int32_t token, int32_t result, const std::vector<uint8_t> &) override {
        std::fprintf(stderr, "[server] atrResp token=%d result=%d\n", token, result);
        return ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceServerTransferCardReaderStatusResponse(int32_t, int32_t, int32_t) override { return ok(); }
    ::ndk::ScopedAStatus uimRemoteServiceServerTransferProtocolResponse(int32_t, int32_t) override { return ok(); }

private:
    static ::ndk::ScopedAStatus ok() { return ::ndk::ScopedAStatus::ok(); }
};

class ServerIndication final : public qti_server::BnUimRemoteServiceServerIndication {
public:
    ::ndk::ScopedAStatus uimRemoteServiceServerDisconnectIndication(int32_t type) override {
        std::fprintf(stderr, "[server] disconnect type=%d\n", type);
        return ::ndk::ScopedAStatus::ok();
    }
    ::ndk::ScopedAStatus uimRemoteServiceServerStatusIndication(int32_t status) override {
        std::fprintf(stderr, "[server] status=%d\n", status);
        return ::ndk::ScopedAStatus::ok();
    }
};

class Response final : public BnUimRemoteServiceClientResponse {
public:
    ::ndk::ScopedAStatus uimRemoteServiceClientApduResp(int32_t slot, int32_t status) override {
        std::fprintf(stderr, "[resp] apdu slot=%d status=%d\n", slot, status);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientEventResp(int32_t slot, int32_t status) override {
        std::fprintf(stderr, "[resp] event slot=%d status=%d\n", slot, status);
        return ::ndk::ScopedAStatus::ok();
    }
};

class Indication final : public BnUimRemoteServiceClientIndication {
public:
    Indication(std::shared_ptr<IUimRemoteServiceClient> service, SoftSimSession *session, int32_t slot)
        : service_(std::move(service)), session_(session), slot_(slot) {}

    ::ndk::ScopedAStatus uimRemoteServiceClientApduInd(const std::vector<uint8_t> &command) override {
        g_seen_indication.store(true);
        std::fprintf(stderr, "[ind] apdu %zu bytes: %s\n", command.size(), toHex(command).c_str());
        std::vector<uint8_t> response(1024);
        size_t response_length = 0;
        int32_t rc = bridgeApduTransmit(
                command.data(),
                command.size(),
                response.data(),
                response.size(),
                &response_length);
        if (rc != 0) {
            std::fprintf(stderr, "[ind] bridgeApduTransmit failed: %d\n", rc);
            return ::ndk::ScopedAStatus::ok();
        }
        response.resize(response_length);
        std::fprintf(stderr, "[ind] apdu response: %s\n", toHex(response).c_str());
        auto status = service_->uimRemoteServiceClientApduReq(slot_, 0, response);
        if (!status.isOk()) {
            std::fprintf(stderr, "[ind] apduReq failed: %s\n", status.getMessage());
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientCardInitStatusInd(
            const qti::UimRemoteClientCardInitStatusType &status) override {
        g_seen_indication.store(true);
        std::fprintf(stderr, "[ind] cardInitStatus slots=%u apps=%zu\n",
                     status.numOfActiveSlots, status.appInfo.size());
        for (size_t i = 0; i < status.appInfo.size(); ++i) {
            std::fprintf(stderr, "[ind] cardInitStatus app[%zu] type=%d state=%d\n",
                         i, static_cast<int>(status.appInfo[i].appType),
                         static_cast<int>(status.appInfo[i].appState));
        }
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientConnectInd() override {
        g_seen_indication.store(true);
        std::fprintf(stderr, "[ind] connect\n");
        sendCardReset();
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientDisconnectInd() override {
        g_seen_indication.store(true);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientPowerDownInd(bool, int32_t) override {
        g_seen_indication.store(true);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientPowerUpInd(
            bool, int32_t slot, bool, int32_t) override {
        g_seen_indication.store(true);
        std::fprintf(stderr, "[ind] powerUp slot=%d\n", slot);
        sendCardReset();
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientResetInd() override {
        g_seen_indication.store(true);
        std::fprintf(stderr, "[ind] reset\n");
        sendCardReset();
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientServiceInd(bool) override {
        g_seen_indication.store(true);
        return ::ndk::ScopedAStatus::ok();
    }

    ::ndk::ScopedAStatus uimRemoteServiceClientRadioStateIndication(
            int32_t, int32_t state) override {
        if (state == 0) {
            g_waiting_radio.store(true);
        } else if (g_waiting_radio.exchange(false)) {
            sendConnAvailable();
        }
        return ::ndk::ScopedAStatus::ok();
    }

private:
    void sendConnAvailable() {
        UimRemoteEventReqType conn;
        conn.event = kEventConnAvailable;
        service_->uimRemoteServiceClientEventReq(slot_, conn);
    }

    void sendCardReset() {
        UimRemoteEventReqType reset;
        reset.event = kEventCardReset;
        reset.atr.assign(kAtr, kAtr + sizeof(kAtr));
        reset.has_transport = true;
        reset.transport = 2;
        reset.has_usage = true;
        reset.usage = 1;
        auto status = service_->uimRemoteServiceClientEventReq(slot_, reset);
        if (!status.isOk()) {
            std::fprintf(stderr, "[ind] eventReq(CARD_RESET) failed: exception=%d\n",
                         static_cast<int>(status.getExceptionCode()));
        }
    }

    std::shared_ptr<IUimRemoteServiceClient> service_;
    SoftSimSession *session_;
    int32_t slot_;
};

std::string service_name(int32_t slot) {
    std::string instance = slot == 0 ? "uimRemoteClient0" : "uimRemoteClient1";
    return std::string(IUimRemoteServiceClient::descriptor) + "/" + instance;
}

}  // namespace

int main(int argc, char **argv) {
    int32_t slot = argc > 1 ? std::atoi(argv[1]) : 0;
    std::string name = service_name(slot);
    std::fprintf(stderr, "service=%s\n", name.c_str());

    if (ABinderProcess_setThreadPoolMaxThreadCount != nullptr) {
        ABinderProcess_setThreadPoolMaxThreadCount(1);
    }
    if (ABinderProcess_startThreadPool != nullptr) {
        ABinderProcess_startThreadPool();
    }

    ndk::SpAIBinder binder;
    for (int attempt = 0; attempt < 10; ++attempt) {
        binder = ndk::SpAIBinder(AServiceManager_getService(name.c_str()));
        if (binder.get() != nullptr) {
            break;
        }
        std::this_thread::sleep_for(std::chrono::seconds(1));
    }
    if (binder.get() == nullptr) {
        std::fprintf(stderr, "service not found\n");
        return 1;
    }

    auto service = IUimRemoteServiceClient::fromBinder(binder);
    if (service == nullptr) {
        std::fprintf(stderr, "fromBinder failed\n");
        return 1;
    }
    g_channel = openPhysicalChannel();
    std::fprintf(stderr, "[bridge] using physical slot=%d channel=%d\n", kPhysSlot, g_channel);

    // 3GPP TS 35.208 test-set 1 credentials; override with real Ki/OPc for production.
    static const uint8_t kKi[16] = {
            0x46, 0x5B, 0x5C, 0xE8, 0xB1, 0x99, 0xB4, 0x9F,
            0xAA, 0x5F, 0x0A, 0x2E, 0xE2, 0x38, 0xA6, 0xBC};
    static const uint8_t kOpc[16] = {
            0xCD, 0x63, 0xCB, 0x71, 0x95, 0x4A, 0x9F, 0x4E,
            0x48, 0xA5, 0x99, 0x4E, 0x37, 0xA0, 0x2B, 0xAF};
    static const uint8_t kSqn[6] = {0xFF, 0x9B, 0xB4, 0xD0, 0xB6, 0x07};
    SoftSimSession *session = nullptr;
    if (softsim_session_create_with_milenage(kKi, kOpc, kSqn, &session) != SOFTSIM_OK) {
        std::fprintf(stderr, "softsim_session_create_with_milenage failed\n");
        return 1;
    }

    auto response = ndk::SharedRefBase::make<Response>();
    auto indication = ndk::SharedRefBase::make<Indication>(service, session, slot);
    auto status = service->setCallback(response, indication);
    if (!status.isOk()) {
        std::fprintf(stderr, "setCallback failed: exception=%d message=%s\n",
                     static_cast<int>(status.getExceptionCode()),
                     status.getMessage() == nullptr ? "" : status.getMessage());
        softsim_session_destroy(session);
        return 1;
    }
    std::fprintf(stderr, "registered, waiting for APDUs\n");
    std::this_thread::sleep_for(std::chrono::milliseconds(200));

    const bool use_server = argc <= 2 || std::strcmp(argv[2], "no-server") != 0;
    if (use_server) {
    std::string server_name = std::string(qti_server::IUimRemoteServiceServer::descriptor)
                              + "/uimRemoteServer" + std::to_string(slot);
    std::fprintf(stderr, "server=%s\n", server_name.c_str());
    ndk::SpAIBinder server_binder;
    for (int attempt = 0; attempt < 10; ++attempt) {
        server_binder = ndk::SpAIBinder(AServiceManager_getService(server_name.c_str()));
        if (server_binder.get() != nullptr) {
            break;
        }
        std::this_thread::sleep_for(std::chrono::seconds(1));
    }
    if (server_binder.get() == nullptr) {
        std::fprintf(stderr, "server service not found\n");
        softsim_session_destroy(session);
        return 1;
    }
    auto server = qti_server::IUimRemoteServiceServer::fromBinder(server_binder);
    if (server == nullptr) {
        std::fprintf(stderr, "server fromBinder failed\n");
        softsim_session_destroy(session);
        return 1;
    }
    auto server_response = ndk::SharedRefBase::make<ServerResponse>();
    auto server_indication = ndk::SharedRefBase::make<ServerIndication>();
    status = server->setCallback(server_response, server_indication);
    if (!status.isOk()) {
        std::fprintf(stderr, "server setCallback failed: exception=%d\n",
                     static_cast<int>(status.getExceptionCode()));
        softsim_session_destroy(session);
        return 1;
    }
    server->uimRemoteServiceServerSetTransferProtocolReq(0, 1);
    server->uimRemoteServiceServerConnectReq(1, 0x1000);
    server->uimRemoteServiceServerPowerReq(2, true);
    server->uimRemoteServiceServerResetSimReq(3);
    server->uimRemoteServiceServerTransferAtrReq(4);
    std::fprintf(stderr, "server connect/power/reset/atr sent\n");
    }

    UimRemoteEventReqType conn;
    conn.event = kEventConnAvailable;
    conn.has_transport = true;
    conn.transport = 2;
    conn.has_usage = true;
    conn.usage = 1;
    status = service->uimRemoteServiceClientEventReq(slot, conn);
    if (!status.isOk()) {
        std::fprintf(stderr, "initial CONN_AVAILABLE failed: exception=%d\n",
                     static_cast<int>(status.getExceptionCode()));
    }
    UimRemoteEventReqType inserted;
    inserted.event = kEventCardInserted;
    status = service->uimRemoteServiceClientEventReq(slot, inserted);
    UimRemoteEventReqType reset;
    reset.event = kEventCardReset;
    reset.atr.assign(kAtr, kAtr + sizeof(kAtr));
    reset.has_transport = true;
    reset.transport = 2;
    reset.has_usage = true;
    reset.usage = 1;
    status = service->uimRemoteServiceClientEventReq(slot, reset);
    if (!status.isOk()) {
        std::fprintf(stderr, "initial CARD_RESET failed: exception=%d\n",
                     static_cast<int>(status.getExceptionCode()));
    }

    auto last_retry = std::chrono::steady_clock::now();
    int retries = 0;
    for (;;) {
        std::this_thread::sleep_for(std::chrono::seconds(1));
        if (g_seen_indication.load() || retries >= 3) {
            continue;
        }
        auto elapsed = std::chrono::duration_cast<std::chrono::seconds>(
                std::chrono::steady_clock::now() - last_retry);
        if (elapsed.count() < 10) {
            continue;
        }
        std::fprintf(stderr, "retry %d: CONN_UNAVAILABLE\n", retries + 1);
        UimRemoteEventReqType unavailable;
        unavailable.event = kEventConnUnavailable;
        service->uimRemoteServiceClientEventReq(slot, unavailable);
        std::this_thread::sleep_for(std::chrono::seconds(3));
        std::fprintf(stderr, "retry %d: CONN_AVAILABLE\n", retries + 1);
        service->uimRemoteServiceClientEventReq(slot, conn);
        last_retry = std::chrono::steady_clock::now();
        ++retries;
    }
}

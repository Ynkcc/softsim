#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <string>
#include <thread>
#include <vector>

#include <hidl/HidlTransportSupport.h>

#include "IUimRemoteServiceClient.h"
#include "IUimRemoteServiceClientIndication.h"
#include "IUimRemoteServiceClientResponse.h"
#include "softsim.h"

namespace qti = vendor::qti::hardware::radio::uim_remote_client::V1_0;

namespace {

int32_t g_slot = 0;
using EventStatus = qti::UimRemoteClientEventStatusType;
// RedTea com.redteamobile.roaming Card.reset() ATR (oneplus-proven).
const uint8_t kDefaultAtr[] = {
        0x3B, 0x97, 0x97, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xA0, 0x73, 0xBE, 0x21, 0x13, 0xB6};
uint8_t g_atr[64];
size_t g_atrLen = 0;
constexpr const char* kTraceFile = "/data/local/tmp/uimremote-hidl-trace.log";

size_t parse_atr_env() {
    const char* s = std::getenv("UIM_ATR");
    if (s == nullptr) return 0;
    size_t len = std::strlen(s);
    if (len == 0 || (len % 2) != 0 || len / 2 > sizeof(g_atr)) return 0;
    auto nibble = [](char c) -> int {
        if (c >= '0' && c <= '9') return c - '0';
        if (c >= 'a' && c <= 'f') return c - 'a' + 10;
        if (c >= 'A' && c <= 'F') return c - 'A' + 10;
        return -1;
    };
    size_t n = len / 2;
    for (size_t i = 0; i < n; ++i) {
        int hi = nibble(s[2 * i]);
        int lo = nibble(s[2 * i + 1]);
        if (hi < 0 || lo < 0) return 0;
        g_atr[i] = static_cast<uint8_t>((hi << 4) | lo);
    }
    return n;
}

std::string toHex(const std::vector<uint8_t>& data) {
    static const char digits[] = "0123456789ABCDEF";
    std::string out;
    out.reserve(data.size() * 2);
    for (uint8_t byte : data) {
        out.push_back(digits[byte >> 4]);
        out.push_back(digits[byte & 0x0F]);
    }
    return out;
}

void trace(const std::string& msg) {
    std::fprintf(stderr, "[trace] %s\n", msg.c_str());
    FILE* f = std::fopen(kTraceFile, "a");
    if (f == nullptr) {
        return;
    }
    char ts[32];
    std::time_t now = std::time(nullptr);
    std::tm local{};
    localtime_r(&now, &local);
    std::strftime(ts, sizeof(ts), "%m-%d %H:%M:%S", &local);
    std::fprintf(f, "%s %s\n", ts, msg.c_str());
    std::fclose(f);
}

class Response final : public qti::IUimRemoteServiceClientResponse {
public:
    ::android::hardware::Return<void> UimRemoteServiceClientApduResp(
            int32_t token, qti::UimRemoteClientApduRsp status) override {
        trace("APDU_RESP_ACK token=" + std::to_string(token)
              + " status=" + std::to_string(static_cast<int>(status)));
        return ::android::hardware::Return<void>();
    }

    ::android::hardware::Return<void> UimRemoteServiceClientEventResp(
            int32_t token, qti::UimRemoteClientEventRsp status) override {
        trace("EVENT_RESP token=" + std::to_string(token)
              + " status=" + std::to_string(static_cast<int>(status)));
        return ::android::hardware::Return<void>();
    }
};

class Indication final : public qti::IUimRemoteServiceClientIndication {
public:
    Indication(::android::sp<qti::IUimRemoteServiceClient> service, SoftSimSession* session)
        : service_(std::move(service)), session_(session) {}

    ::android::hardware::Return<void> UimRemoteServiceClientApduInd(
            const ::android::hardware::hidl_vec<uint8_t>& apduInd) override {
        std::vector<uint8_t> input(apduInd.begin(), apduInd.end());
        trace("APDU_IND slot=" + std::to_string(g_slot) + " apdu=" + toHex(input));
        std::vector<uint8_t> output(1024);
        size_t output_length = 0;
        int rc = softsim_apdu_transmit(session_, input.data(), input.size(),
                                       output.data(), output.size(), &output_length);
        if (rc != SOFTSIM_OK) {
            trace("APDU_TRANSMIT_FAILED rc=" + std::to_string(rc));
            return ::android::hardware::Return<void>();
        }
        output.resize(output_length);
        trace("APDU_RESP slot=" + std::to_string(g_slot) + " rsp=" + toHex(output));
        service_->UimRemoteServiceClientApduReq(
                g_slot, qti::UimRemoteClientApduStatus::UIM_REMOTE_SUCCESS, output);
        return ::android::hardware::Return<void>();
    }

    ::android::hardware::Return<void> UimRemoteServiceClientConnectInd() override {
        trace("CONNECT_IND slot=" + std::to_string(g_slot));
        sendCardReset("connect");
        return ::android::hardware::Return<void>();
    }

    ::android::hardware::Return<void> UimRemoteServiceClientDisconnectInd() override {
        trace("DISCONNECT_IND slot=" + std::to_string(g_slot));
        return ::android::hardware::Return<void>();
    }

    ::android::hardware::Return<void> UimRemoteServiceClientPowerDownInd(
            bool, qti::UimRemoteClientPowerDownMode) override {
        trace("POWER_DOWN_IND slot=" + std::to_string(g_slot));
        return ::android::hardware::Return<void>();
    }

    ::android::hardware::Return<void> UimRemoteServiceClientPowerUpInd(
            bool, int32_t, bool, qti::UimRemoteClientVoltageClass) override {
        trace("POWER_UP_IND slot=" + std::to_string(g_slot));
        sendCardReset("powerUp");
        return ::android::hardware::Return<void>();
    }

    ::android::hardware::Return<void> UimRemoteServiceClientResetInd() override {
        trace("RESET_IND slot=" + std::to_string(g_slot));
        sendCardReset("reset");
        return ::android::hardware::Return<void>();
    }

    void sendCardReset(const char* reason) {
        softsim_session_reset(session_);
        qti::UimRemoteEventReqType event{};
        event.event = EventStatus::UIM_REMOTE_STATUS_CARD_RESET;
        event.atr.resize(g_atrLen);
        std::memcpy(event.atr.data(), g_atr, g_atrLen);
        service_->UimRemoteServiceClientEventReq(g_slot, event);
        trace("CARD_RESET_SENT after " + std::string(reason));
    }

private:
    ::android::sp<qti::IUimRemoteServiceClient> service_;
    SoftSimSession* session_;
};

}  // namespace

int main(int argc, char** argv) {
    g_atrLen = parse_atr_env();
    if (g_atrLen == 0) {
        std::memcpy(g_atr, kDefaultAtr, sizeof(kDefaultAtr));
        g_atrLen = sizeof(kDefaultAtr);
    }
    const char* instance = argc > 1 ? argv[1] : "uimRemoteClient0";
    g_slot = argc > 2 ? std::atoi(argv[2]) : 0;
    FILE* f = std::fopen(kTraceFile, "w");
    if (f != nullptr) {
        std::fprintf(f, "START service=%s slot=%d\n", instance, g_slot);
        std::fclose(f);
    }
    trace(std::string("BOOT service=") + instance + " slot=" + std::to_string(g_slot) +
          " atr=" + toHex(std::vector<uint8_t>(g_atr, g_atr + g_atrLen)));
    ::android::hardware::configureRpcThreadpool(4, false);
    std::thread([] { ::android::hardware::joinRpcThreadpool(); }).detach();

    auto service = qti::IUimRemoteServiceClient::getService(instance);
    if (service == nullptr) {
        trace("service not found");
        return 1;
    }

    SoftSimSession* session = nullptr;
    // 3GPP TS 35.208 test-set 1 credentials (same as the JNI adapter).
    static const uint8_t kKi[16] = {
            0x46, 0x5B, 0x5C, 0xE8, 0xB1, 0x99, 0xB4, 0x9F,
            0xAA, 0x5F, 0x0A, 0x2E, 0xE2, 0x38, 0xA6, 0xBC};
    static const uint8_t kOpc[16] = {
            0xCD, 0x63, 0xCB, 0x71, 0x95, 0x4A, 0x9F, 0x4E,
            0x48, 0xA5, 0x99, 0x4E, 0x37, 0xA0, 0x2B, 0xAF};
    static const uint8_t kSqn[6] = {0xFF, 0x9B, 0xB4, 0xD0, 0xB6, 0x07};
    // Use the same RedTea ATR as the host sends in CARD_RESET.
    if (softsim_session_create_with_atr(kKi, kOpc, kSqn, g_atr, g_atrLen, &session)
        != SOFTSIM_OK) {
        trace("softsim_session_create_with_atr failed");
        return 1;
    }

    auto response = new Response();
    auto indication = new Indication(service, session);
    auto status = service->setCallback(response, indication);
    if (!status.isOk()) {
        trace(std::string("setCallback failed: ") + status.description().c_str());
        return 1;
    }
    trace("REGISTERED waiting for APDUs");

    // Correct sequence per refs4 iUICC client: CONN_AVAILABLE only.
    // Do NOT send CARD_INSERTED for normal power-on (only used for swapCard).
    qti::UimRemoteEventReqType conn{};
    conn.event = EventStatus::UIM_REMOTE_STATUS_CONN_AVAILABLE;
    auto connStatus = service->UimRemoteServiceClientEventReq(g_slot, conn);
    trace(std::string("CONN_AVAILABLE_SENT: ") + connStatus.description().c_str());

    // Optional CARD_INSERTED for HAL paths that need an explicit insert event.
    const char* withInsert = std::getenv("UIM_SEND_INSERTED");
    if (withInsert != nullptr && std::strcmp(withInsert, "1") == 0) {
        qti::UimRemoteEventReqType inserted{};
        inserted.event = EventStatus::UIM_REMOTE_STATUS_CARD_INSERTED;
        inserted.atr.resize(g_atrLen);
        std::memcpy(inserted.atr.data(), g_atr, g_atrLen);
        auto st = service->UimRemoteServiceClientEventReq(g_slot, inserted);
        trace(std::string("CARD_INSERTED_SENT: ") + st.description().c_str());
    }

    // Optional proactive CARD_RESET (no indication received case).
    const char* withReset = std::getenv("UIM_SEND_RESET");
    if (withReset != nullptr && std::strcmp(withReset, "1") == 0) {
        qti::UimRemoteEventReqType reset{};
        reset.event = EventStatus::UIM_REMOTE_STATUS_CARD_RESET;
        reset.atr.resize(g_atrLen);
        std::memcpy(reset.atr.data(), g_atr, g_atrLen);
        auto st = service->UimRemoteServiceClientEventReq(g_slot, reset);
        trace(std::string("CARD_RESET_SENT(proactive): ") + st.description().c_str());
    }

    for (;;) {
        std::this_thread::sleep_for(std::chrono::seconds(1));
    }
}

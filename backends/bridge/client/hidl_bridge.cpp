// HIDL UIM Remote front-end + TCP physical-card back-end.
// Runs on lmi (Lineage): receives APDUs via HIDL uimRemoteClient, forwards
// them to lmi_qmi_card_server.py on the PC, which serves the lmi physical
// SIM in slot 2 over qmicli/QMI. No softsim-core session is involved.
#include <arpa/inet.h>
#include <atomic>
#include <chrono>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <netinet/in.h>
#include <string>
#include <sys/socket.h>
#include <thread>
#include <unistd.h>
#include <vector>

#include <hidl/HidlTransportSupport.h>

#include "IUimRemoteServiceClient.h"
#include "IUimRemoteServiceClientIndication.h"
#include "IUimRemoteServiceClientResponse.h"

namespace qti = vendor::qti::hardware::radio::uim_remote_client::V1_0;
using EventStatus = qti::UimRemoteClientEventStatusType;

namespace {

int32_t g_slot = 0;
int g_sock = -1;
int g_channel = 2;

// lmi physical card (CMCC, slot 2) ATR from the golden trace.
const uint8_t kAtr[] = {
        0x3B, 0x9F, 0x94, 0x80, 0x1F, 0xC7, 0x80, 0x31, 0xE0, 0x73,
        0xFE, 0x21, 0x1B, 0x63, 0x62, 0x13, 0x4E, 0x83, 0x00, 0x90, 0x00, 0xFA};
constexpr const char* kTrace = "/data/local/tmp/uimremote-hidl-bridge.log";

std::string toHex(const std::vector<uint8_t>& d) {
    static const char k[] = "0123456789ABCDEF";
    std::string s;
    s.reserve(d.size() * 2);
    for (uint8_t b : d) { s.push_back(k[b >> 4]); s.push_back(k[b & 0xF]); }
    return s;
}

void trace(const std::string& msg) {
    std::fprintf(stderr, "[bridge] %s\n", msg.c_str());
    FILE* f = std::fopen(kTrace, "a");
    if (f != nullptr) { std::fprintf(f, "%s\n", msg.c_str()); std::fclose(f); }
}

std::string recvLine() {
    std::string line;
    char buf[512];
    while (true) {
        ssize_t n = recv(g_sock, buf, sizeof(buf), 0);
        if (n <= 0) break;
        line.append(buf, static_cast<size_t>(n));
        auto pos = line.find('\n');
        if (pos != std::string::npos) {
            std::string r = line.substr(0, pos);
            return r;
        }
    }
    return line;
}

bool connectServer() {
    const char* env = std::getenv("BRIDGE_SERVER");
    std::string addr = env != nullptr ? env : "192.168.0.104:9999";
    auto colon = addr.find(':');
    std::string host = addr.substr(0, colon);
    int port = colon == std::string::npos ? 9999 : std::atoi(addr.c_str() + colon + 1);
    g_sock = socket(AF_INET, SOCK_STREAM, 0);
    if (g_sock < 0) return false;
    sockaddr_in sa{};
    sa.sin_family = AF_INET;
    sa.sin_port = htons(static_cast<uint16_t>(port));
    inet_pton(AF_INET, host.c_str(), &sa.sin_addr);
    if (connect(g_sock, reinterpret_cast<sockaddr*>(&sa), sizeof(sa)) != 0) {
        trace("connect " + addr + " failed");
        close(g_sock); g_sock = -1; return false;
    }
    std::string greeting = recvLine();
    trace("server greeting: " + greeting);
    if (greeting.rfind("OK ", 0) == 0) {
        int ch = std::atoi(greeting.c_str() + 3);
        if (ch > 0) g_channel = ch;
    }
    trace("using physical card channel=" + std::to_string(g_channel));
    return true;
}

std::vector<uint8_t> bridgeApdu(const std::vector<uint8_t>& cmd) {
    std::vector<uint8_t> out;
    if (cmd.empty() || g_sock < 0) return out;
    std::vector<uint8_t> apdu = cmd;
    apdu[0] = static_cast<uint8_t>((apdu[0] & 0xFC) | (g_channel & 0x03));
    std::string line = "APDU " + toHex(apdu) + "\n";
    if (send(g_sock, line.data(), line.size(), 0) != static_cast<ssize_t>(line.size())) return out;
    std::string answer = recvLine();
    if (answer.rfind("RSP ", 0) != 0) {
        trace("APDU failed: " + answer);
        return out;
    }
    std::string hex = answer.substr(4);
    auto nibble = [](char c) -> int {
        if (c >= '0' && c <= '9') return c - '0';
        if (c >= 'a' && c <= 'f') return c - 'a' + 10;
        if (c >= 'A' && c <= 'F') return c - 'A' + 10;
        return -1;
    };
    for (size_t i = 0; i + 1 < hex.size(); i += 2) {
        int hi = nibble(hex[i]), lo = nibble(hex[i + 1]);
        if (hi < 0 || lo < 0) break;
        out.push_back(static_cast<uint8_t>((hi << 4) | lo));
    }
    return out;
}

class Response final : public qti::IUimRemoteServiceClientResponse {
public:
    ::android::hardware::Return<void> UimRemoteServiceClientApduResp(
            int32_t token, qti::UimRemoteClientApduRsp status) override {
        trace("APDU_RESP_ACK token=" + std::to_string(token) + " status=" + std::to_string(static_cast<int>(status)));
        return ::android::hardware::Return<void>();
    }
    ::android::hardware::Return<void> UimRemoteServiceClientEventResp(
            int32_t token, qti::UimRemoteClientEventRsp status) override {
        trace("EVENT_RESP token=" + std::to_string(token) + " status=" + std::to_string(static_cast<int>(status)));
        return ::android::hardware::Return<void>();
    }
};

class Indication final : public qti::IUimRemoteServiceClientIndication {
public:
    explicit Indication(::android::sp<qti::IUimRemoteServiceClient> service) : service_(std::move(service)) {}

    ::android::hardware::Return<void> UimRemoteServiceClientApduInd(
            const ::android::hardware::hidl_vec<uint8_t>& apduInd) override {
        std::vector<uint8_t> input(apduInd.begin(), apduInd.end());
        trace("APDU_IND apdu=" + toHex(input));
        std::vector<uint8_t> output = bridgeApdu(input);
        trace("APDU_RESP rsp=" + toHex(output));
        service_->UimRemoteServiceClientApduReq(
                g_slot, qti::UimRemoteClientApduStatus::UIM_REMOTE_SUCCESS, output);
        return ::android::hardware::Return<void>();
    }

    ::android::hardware::Return<void> UimRemoteServiceClientConnectInd() override {
        trace("CONNECT_IND");
        sendCardReset("connect");
        return ::android::hardware::Return<void>();
    }
    ::android::hardware::Return<void> UimRemoteServiceClientDisconnectInd() override {
        trace("DISCONNECT_IND"); return ::android::hardware::Return<void>();
    }
    ::android::hardware::Return<void> UimRemoteServiceClientPowerDownInd(
            bool, qti::UimRemoteClientPowerDownMode) override {
        trace("POWER_DOWN_IND"); return ::android::hardware::Return<void>();
    }
    ::android::hardware::Return<void> UimRemoteServiceClientPowerUpInd(
            bool, int32_t, bool, qti::UimRemoteClientVoltageClass) override {
        trace("POWER_UP_IND"); sendCardReset("powerUp"); return ::android::hardware::Return<void>();
    }
    ::android::hardware::Return<void> UimRemoteServiceClientResetInd() override {
        trace("RESET_IND"); sendCardReset("reset"); return ::android::hardware::Return<void>();
    }

    void sendCardReset(const char* reason) {
        qti::UimRemoteEventReqType event{};
        event.event = EventStatus::UIM_REMOTE_STATUS_CARD_RESET;
        event.atr.resize(sizeof(kAtr));
        std::memcpy(event.atr.data(), kAtr, sizeof(kAtr));
        event.has_transport = true;
        event.transport = qti::UimRemoteClientTransportType::UIM_REMOTE_TRANSPORT_IP;
        event.has_usage = true;
        event.usage = qti::UimRemoteClientUsageType::UIM_REMOTE_USAGE_NORMAL;
        service_->UimRemoteServiceClientEventReq(g_slot, event);
        trace(std::string("CARD_RESET_SENT after ") + reason);
    }

private:
    ::android::sp<qti::IUimRemoteServiceClient> service_;
};

}  // namespace

int main(int argc, char** argv) {
    const char* instance = argc > 1 ? argv[1] : "uimRemoteClient0";
    g_slot = argc > 2 ? std::atoi(argv[2]) : 0;
    FILE* f = std::fopen(kTrace, "w");
    if (f != nullptr) { std::fprintf(f, "START service=%s slot=%d\n", instance, g_slot); std::fclose(f); }
    trace(std::string("BOOT service=") + instance + " slot=" + std::to_string(g_slot));

    if (!connectServer()) return 1;

    ::android::hardware::configureRpcThreadpool(4, false);
    std::thread([] { ::android::hardware::joinRpcThreadpool(); }).detach();
    auto service = qti::IUimRemoteServiceClient::getService(instance);
    if (service == nullptr) { trace("service not found"); return 1; }

    auto response = new Response();
    auto indication = new Indication(service);
    auto status = service->setCallback(response, indication);
    if (!status.isOk()) { trace(std::string("setCallback failed: ") + status.description().c_str()); return 1; }
    trace("REGISTERED waiting for APDUs");

    qti::UimRemoteEventReqType conn{};
    conn.event = EventStatus::UIM_REMOTE_STATUS_CONN_AVAILABLE;
    conn.has_transport = true;
    conn.transport = qti::UimRemoteClientTransportType::UIM_REMOTE_TRANSPORT_IP;
    conn.has_usage = true;
    conn.usage = qti::UimRemoteClientUsageType::UIM_REMOTE_USAGE_NORMAL;
    auto st = service->UimRemoteServiceClientEventReq(g_slot, conn);
    trace(std::string("CONN_AVAILABLE_SENT: ") + st.description().c_str());

    for (;;) std::this_thread::sleep_for(std::chrono::seconds(1));
}

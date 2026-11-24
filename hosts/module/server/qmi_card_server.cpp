/*
 * qmi-card-server - physical-card TCP backend, runs on the target device.
 *
 * Exposes the device's physical SIM over TCP using the qmicli binary shipped
 * inside the softsim module. Wire protocol (byte-for-byte compatible with the
 * former Python servers):
 *   server -> client on connect : "OK <channel>\n"
 *   client -> server            : "APDU <hex>\n" | "PING\n" | "BYE\n"
 *   server -> client            : "RSP <hex>\n" | "ERR <msg>\n" | "PONG\n"
 *
 * QRTR URI / slot / AID are auto-discovered via `qmicli --uim-get-card-status`
 * and can be overridden by env or CLI options. Built as a static arm64 binary
 * and stripped at link time (see build.sh).
 */
#include <algorithm>
#include <arpa/inet.h>
#include <csignal>
#include <fcntl.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

#include <cctype>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <mutex>
#include "secure_channel.h"
#include <regex>
#include <sstream>
#include <string>
#include <thread>

namespace {

struct Config {
    // On-device tool paths: module-shipped first, legacy /data/local/tmp fallback.
    std::string qmicli = "/data/adb/modules/softsim/bin/qmicli";
    std::string libpath = "/data/adb/modules/softsim/lib";
    std::string qmicli_fallback = "/data/local/tmp/libqmi-android/bin/qmicli";
    std::string libpath_fallback = "/data/local/tmp/libqmi-android/lib";
    std::string uri = "auto";
    std::string slot = "auto";
    std::string aid = "auto";
    int port = 9999;
    int timeout = 12;
    // Default to the base logical channel 1, which is always live and does
    // not need --uim-open-logical-channel. Opening a new channel on each
    // start exhausts modem resources (InsufficientResources) and yields a
    // channel ID the modem rejects. Set 0 to force opening a new channel.
    int channel = 1;
    std::string password;  // if non-empty, require encrypted HELLO handshake
    bool discovered = false;
};

std::string env_or(const char *key, const std::string &def) {
    const char *v = std::getenv(key);
    return (v && *v) ? std::string(v) : def;
}
int env_or_int(const char *key, int def) {
    const char *v = std::getenv(key);
    return (v && *v) ? std::atoi(v) : def;
}

void load_env(Config &c) {
    c.qmicli = env_or("QMI_QMICLI", env_or("LMI_QMICLI", env_or("ONEPLUS_QMICLI", c.qmicli)));
    c.libpath = env_or("QMI_LIBPATH", env_or("LMI_LIBPATH", env_or("ONEPLUS_LIBPATH", c.libpath)));
    c.uri = env_or("QMI_URI", env_or("LMI_QMI_URI", env_or("ONEPLUS_QMI_URI", c.uri)));
    c.slot = env_or("QMI_SLOT", env_or("LMI_CARD_SLOT", env_or("ONEPLUS_CARD_SLOT", c.slot)));
    c.aid = env_or("QMI_AID", env_or("LMI_AID", env_or("ONEPLUS_AID", c.aid)));
    c.port = env_or_int("QMI_PORT", env_or_int("LMI_SERVER_PORT",
                        env_or_int("ONEPLUS_SERVER_PORT", c.port)));
    c.timeout = env_or_int("QMI_TIMEOUT", c.timeout);
    c.channel = env_or_int("QMI_CHANNEL", c.channel);
    c.password = env_or("QMI_PASSWORD", env_or("SOFTSIM_PASSWORD", ""));
}

int run_shell(const std::string &cmd, std::string &out) {
    out.clear();
    FILE *fp = popen(cmd.c_str(), "r");
    if (!fp) return -1;
    char buf[4096];
    size_t n;
    while ((n = fread(buf, 1, sizeof(buf), fp)) > 0) out.append(buf, n);
    int st = pclose(fp);
    return WIFEXITED(st) ? WEXITSTATUS(st) : -1;
}

// The module directory is only reachable from the su domain; all qmicli
// calls run root-on-device via su -c. No adb hop in this mode.
std::string shell_for(const Config &c, const std::string &inner) {
    std::string cmd = "su -c '" + inner + "'";
    return c.timeout > 0
        ? "timeout " + std::to_string(c.timeout) + " sh -c \"" + cmd + "\""
        : cmd;
}

bool path_exists(Config &c, const std::string &path) {
    std::string out;
    run_shell(shell_for(c, "test -e " + path + " && echo yes"), out);
    return out.find("yes") != std::string::npos;
}

bool ensure_tool_paths(Config &c) {
    if (!path_exists(c, c.qmicli)) c.qmicli = c.qmicli_fallback;
    if (!path_exists(c, c.libpath + "/libqmi-glib.so")) c.libpath = c.libpath_fallback;
    return path_exists(c, c.qmicli);
}

std::string qmi_prefix(const Config &c) {
    return "LD_LIBRARY_PATH=" + c.libpath + " " + c.qmicli + " -d " + c.uri;
}

std::string upper(std::string s) {
    for (char &ch : s) ch = static_cast<char>(std::toupper(static_cast<unsigned char>(ch)));
    return s;
}

// Scan QRTR nodes 0..15, pick the slot with a ready USIM and read its AID.
bool discover(Config &c) {
    std::string out;
    for (int node = 0; node <= 15; ++node) {
        std::string uri = "qrtr://" + std::to_string(node);
        std::string inner = "LD_LIBRARY_PATH=" + c.libpath + " " + c.qmicli +
                            " -d " + uri + " --uim-get-card-status 2>/dev/null";
        run_shell(shell_for(c, inner), out);
        if (out.find("Successfully got card status") == std::string::npos) continue;
        static const std::regex slot_line(R"(Slot\s*\[(\d+)\]:)");
        static const std::regex aid_re(R"((?:[0-9A-Fa-f]{2}:){5,}[0-9A-Fa-f]{2})");
        std::istringstream iss(out);
        std::string line, cur;
        bool usim = false, ready = false, aid_done = false;
        std::string aid;
        while (std::getline(iss, line)) {
            std::smatch m;
            if (std::regex_search(line, m, slot_line)) {
                cur = m[1].str();
                usim = ready = aid_done = false;
                aid.clear();
                continue;
            }
            if (line.find("usim (2)") != std::string::npos) usim = true;
            if (line.find("'ready'") != std::string::npos) ready = true;
            if (!aid_done && std::regex_search(line, m, aid_re)) {
                aid = m.str();
                aid.erase(std::remove(aid.begin(), aid.end(), ':'), aid.end());
                aid_done = true;
            }
            if (usim && ready && aid_done) {
                c.uri = uri;
                c.slot = cur;
                c.aid = upper(aid);
                c.discovered = true;
                return true;
            }
        }
    }
    return false;
}

std::string parse_rsp(const std::string &out) {
    size_t pos = out.find("completed:");
    if (pos == std::string::npos) return "";
    std::string tail = out.substr(pos + strlen("completed:"));
    static const std::regex hex2("[0-9A-Fa-f]{2}");
    std::string r;
    for (std::sregex_iterator it(tail.begin(), tail.end(), hex2), end; it != end; ++it)
        r += it->str();
    return upper(r);
}

int open_channel(const Config &c) {
    // If a channel is explicitly configured, reuse it as-is (do not open a
    // new one). Useful when a base channel is already live and qmicli's
    // open-logical-channel would return a higher ID that the modem rejects.
    if (c.channel > 0) {
        std::fprintf(stderr, "[*] reusing configured channel=%d\n", c.channel);
        return c.channel;
    }
    std::string inner = qmi_prefix(c) + " --uim-open-logical-channel=" + c.slot + "," + c.aid;
    std::string out;
    run_shell(shell_for(c, inner), out);
    static const std::regex num(R"(completed:\s*(\d+))");
    std::smatch m;
    if (std::regex_search(out, m, num)) {
        int ch = std::atoi(m[1].str().c_str());
        if (ch > 0) return ch;
    }
    // open failed (e.g. InsufficientResources because a logical channel is
    // already open). Fall back to channel 1, the base logical channel that
    // stays valid across restarts — NOT 2, which the modem rejects.
    std::fprintf(stderr, "[!] open logical channel failed; falling back to channel=1\n");
    return 1;
}

struct ApduResult { bool ok; std::string rsp, err; };
ApduResult send_apdu(const Config &c, int channel, const std::string &hex) {
    std::string inner = qmi_prefix(c) + " --uim-send-apdu=" + c.slot + "," +
                        std::to_string(channel) + "," + hex + " 2>/dev/null";
    std::string out;
    int rc = run_shell(shell_for(c, inner), out);
    std::string rsp = parse_rsp(out);
    if (!rsp.empty()) return {true, rsp, ""};
    std::string flat;
    for (char ch : out) flat += (ch == '\n' || ch == '\r') ? ' ' : ch;
    if (flat.size() > 160) flat.resize(160);
    return {false, "", "rc=" + std::to_string(rc) + " " + flat};
}

std::mutex g_log_mu;
void log_line(const std::string &s) {
    std::lock_guard<std::mutex> lk(g_log_mu);
    std::cout << s << std::endl;
}

// Read one newline-terminated line from fd. Returns false on EOF/error.
static bool read_line(int fd, std::string &pending, std::string &line) {
    char buf[8192];
    for (;;) {
        size_t nl = pending.find('\n');
        if (nl != std::string::npos) {
            line = pending.substr(0, nl);
            pending.erase(0, nl + 1);
            if (!line.empty() && line.back() == '\r') line.pop_back();
            return true;
        }
        ssize_t n = recv(fd, buf, sizeof(buf), 0);
        if (n <= 0) return false;
        pending.append(buf, static_cast<size_t>(n));
        if (pending.size() > 1024 * 1024) return false;  // avoid unbounded growth
    }
}

void handle_client(int fd, const Config &c, int channel) {
    using namespace secure_channel;
    std::unique_ptr<Session> session;
    std::string pending;

    if (!c.password.empty()) {
        // Wait for "HELLO <nonce_hex> <tag_hex>" before greeting.
        std::string hello;
        if (!read_line(fd, pending, hello)) { close(fd); return; }
        if (hello.rfind("HELLO ", 0) != 0) {
            log_line("[!] client did not send HELLO (encrypted mode)");
            close(fd); return;
        }
        std::istringstream iss(hello.substr(6));
        std::string nonceHex, tagHex;
        iss >> nonceHex >> tagHex;
        std::vector<uint8_t> nonce, tag;
        if (!unhex(nonceHex, nonce) || nonce.size() != 16 ||
            !unhex(tagHex, tag) || tag.size() != 32) {
            log_line("[!] malformed HELLO");
            close(fd); return;
        }
        session.reset(new Session(c.password, nonce.data()));
        if (!session->verifyHelloTag(nonce.data(), tag.data())) {
            log_line("[!] HELLO auth failed (wrong password)");
            close(fd); return;
        }
        log_line("[+] client authenticated");
    }

    std::string greet = "OK " + std::to_string(channel);
    if (session) greet = session->seal(greet);  // greeting is first encrypted frame
    greet += "\n";
    if (send(fd, greet.data(), greet.size(), 0) < 0) { close(fd); return; }
    for (;;) {
        std::string line;
        if (!read_line(fd, pending, line)) break;
        if (session) {
            std::string plain;
            if (!session->open(line, plain)) {
                log_line("[!] bad encrypted frame (HMAC mismatch)");
                break;
            }
            line = plain;
        }
        if (line.rfind("APDU ", 0) == 0) {
            ApduResult r = send_apdu(c, channel, line.substr(5));
            std::string reply = r.ok ? "RSP " + r.rsp : "ERR " + r.err;
            if (session) reply = session->seal(reply);
            reply += "\n";
            send(fd, reply.data(), reply.size(), 0);
        } else if (line == "PING") {
            std::string reply = session ? session->seal("PONG") : "PONG";
            reply += "\n";
            send(fd, reply.data(), reply.size(), 0);
        } else if (line == "BYE") {
            break;
        }
    }
    close(fd);
}

const char *PID_PATH = "/data/adb/modules/softsim/run/server.pid";
const char *LOG_PATH = "/data/adb/modules/softsim/run/server.log";

std::string read_file(const char *path) {
    FILE *f = fopen(path, "r");
    if (!f) return "";
    char buf[64] = {0};
    size_t n = fread(buf, 1, sizeof(buf) - 1, f);
    fclose(f);
    buf[n] = '\0';
    std::string s(buf);
    while (!s.empty() && (s.back() == '\n' || s.back() == '\r')) s.pop_back();
    return s;
}
pid_t read_pid() {
    std::string s = read_file(PID_PATH);
    if (s.empty()) return -1;
    pid_t pid = static_cast<pid_t>(std::atoi(s.c_str()));
    if (pid <= 0) return -1;
    if (access(("/proc/" + std::to_string(pid)).c_str(), F_OK) != 0) return -1;
    return pid;
}

int run_server(Config &c) {
    if (!ensure_tool_paths(c)) log_line("[!] qmicli not found (module path + /data/local/tmp)");
    bool need = (c.uri == "auto" || c.uri.empty() || c.slot == "auto" || c.slot.empty() ||
                 c.aid == "auto" || c.aid.empty());
    if (need) {
        if (discover(c))
            log_line("[*] auto: uri=" + c.uri + " slot=" + c.slot + " aid=" + c.aid);
        else
            log_line("[!] auto-discovery failed; override with --uri/--slot/--aid");
    }
    int channel = open_channel(c);
    log_line("[*] qmi-card-server slot=" + c.slot + " uri=" + c.uri +
             " channel=" + std::to_string(channel));

    // Dual-stack listener: IPv6 socket with IPV6_V6ONLY=0 accepts both
    // IPv6 (DDNS AAAA) and IPv4-mapped clients on the same port.
    int srv = socket(AF_INET6, SOCK_STREAM, 0);
    if (srv < 0) { perror("socket(AF_INET6)"); return 1; }
    int one = 1;
    setsockopt(srv, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
    int v6only = 0;
    setsockopt(srv, IPPROTO_IPV6, IPV6_V6ONLY, &v6only, sizeof(v6only));
    sockaddr_in6 addr{};
    addr.sin6_family = AF_INET6;
    addr.sin6_addr = in6addr_any;
    addr.sin6_port = htons(static_cast<uint16_t>(c.port));
    if (bind(srv, reinterpret_cast<sockaddr *>(&addr), sizeof(addr)) < 0) {
        perror("bind"); close(srv); return 1;
    }
    if (listen(srv, 8) < 0) { perror("listen"); close(srv); return 1; }
    log_line("[*] listening on [::]:" + std::to_string(c.port) + " (dual-stack)");
    for (;;) {
        sockaddr_in6 peer{};
        socklen_t pl = sizeof(peer);
        int fd = accept(srv, reinterpret_cast<sockaddr *>(&peer), &pl);
        if (fd < 0) { perror("accept"); continue; }
        char ip[INET6_ADDRSTRLEN];
        inet_ntop(AF_INET6, &peer.sin6_addr, ip, sizeof(ip));
        log_line("[+] client " + std::string(ip));
        std::thread(handle_client, fd, std::cref(c), channel).detach();
    }
    close(srv);
    return 0;
}

int daemonize(Config &c) {
    pid_t old = read_pid();
    if (old > 0) { std::cout << "server already running (pid=" << old << ")\n"; return 0; }
    pid_t pid = fork();
    if (pid < 0) { perror("fork"); return 1; }
    if (pid == 0) {
        setsid();
        int nul = open("/dev/null", O_RDONLY);
        if (nul >= 0) { dup2(nul, STDIN_FILENO); if (nul > 2) close(nul); }
        int lg = open(LOG_PATH, O_WRONLY | O_CREAT | O_APPEND, 0644);
        if (lg >= 0) {
            dup2(lg, STDOUT_FILENO);
            dup2(lg, STDERR_FILENO);
            if (lg > 2) close(lg);
        }
        for (int i = 3; i < 256; ++i) close(i);
        run_server(c);
        _exit(0);
    }
    FILE *f = fopen(PID_PATH, "w");
    if (f) { fprintf(f, "%d\n", static_cast<int>(pid)); fclose(f); }
    std::cout << "server started pid=" << pid << "\n";
    return 0;
}
int stop_daemon() {
    pid_t pid = read_pid();
    if (pid <= 0) { unlink(PID_PATH); std::cout << "server not running\n"; return 0; }
    if (kill(pid, SIGTERM) != 0) { perror("kill"); unlink(PID_PATH); return 1; }
    for (int i = 0; i < 20; ++i) { if (kill(pid, 0) != 0) break; usleep(100000); }
    if (kill(pid, 0) == 0) kill(pid, SIGKILL);
    unlink(PID_PATH);
    std::cout << "server stopped pid=" << pid << "\n";
    return 0;
}

void usage(const char *prog) {
    std::cerr << "Usage: " << prog << " [run|start|status|stop] [options]\n"
              << "  run               foreground (default)\n"
              << "  start / stop / status   daemon control (device module)\n"
              << "Options (env QMI_* > defaults; uri/slot/aid default to auto):\n"
              << "  --port N          TCP port (QMI_PORT, default 9999)\n"
              << "  --uri URI|auto    QRTR URI (QMI_URI)\n"
              << "  --slot N|auto     physical slot (QMI_SLOT)\n"
              << "  --aid AID|auto    USIM AID (QMI_AID)\n"
              << "  --qmicli PATH     on-device qmicli (QMI_QMICLI)\n"
              << "  --libpath PATH    on-device LD_LIBRARY_PATH (QMI_LIBPATH)\n"
              << "  --channel N       reuse channel N (default 1; 0=open new; QMI_CHANNEL)\n"
              << "  --timeout N       command timeout (QMI_TIMEOUT, default 12)\n";
}

}  // namespace

int main(int argc, char **argv) {
    std::string cmd = "run";
    int opt = 1;
    if (argc > 1) {
        std::string a = argv[1];
        if (a == "run" || a == "start" || a == "status" || a == "stop") { cmd = a; opt = 2; }
    }
    Config c;
    load_env(c);
    for (int i = opt; i < argc; ++i) {
        std::string a = argv[i];
        auto next = [&](int &i) -> std::string { return (i + 1 < argc) ? argv[++i] : ""; };
        if (a == "--port") c.port = std::atoi(next(i).c_str());
        else if (a == "--uri") c.uri = next(i);
        else if (a == "--slot") c.slot = next(i);
        else if (a == "--aid") c.aid = next(i);
        else if (a == "--qmicli") c.qmicli = next(i);
        else if (a == "--libpath") c.libpath = next(i);
        else if (a == "--channel") c.channel = std::atoi(next(i).c_str());
        else if (a == "--timeout") c.timeout = std::atoi(next(i).c_str());
        else if (a == "-h" || a == "--help") { usage(argv[0]); return 0; }
        else { std::cerr << "unknown option: " << a << "\n"; usage(argv[0]); return 1; }
    }
    if (cmd == "stop") return stop_daemon();
    if (cmd == "status") {
        pid_t pid = read_pid();
        std::cout << (pid > 0 ? "running pid=" + std::to_string(pid)
                              : std::string("stopped")) << "\n";
        return 0;
    }
    if (cmd == "start") return daemonize(c);
    return run_server(c);
}

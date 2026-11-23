/*
 * qmi-card-server - C++ replacement for the Python physical-card servers
 *
 * Exposes a physical SIM as a TCP backend using `qmicli` over adb/qrtr.
 * Wire protocol is byte-for-byte compatible with the Python server:
 *   server -> client on connect : "OK <channel>\n"
 *   client -> server            : "APDU <hex>\n" | "PING\n" | "BYE\n"
 *   server -> client            : "RSP <hex>\n" | "ERR <msg>\n" | "PONG\n"
 *
 * Builds for both the host (x86_64, default) and Android arm64 (see build.sh).
 */
#include <algorithm>
#include <arpa/inet.h>
#include <csignal>
#include <fcntl.h>
#include <netinet/in.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

#include <atomic>
#include <cctype>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <mutex>
#include <regex>
#include <sstream>
#include <string>
#include <thread>
#include <vector>

namespace {

struct Config {
    std::string adb = "adb";
    std::string target = "192.168.0.103:5555";
    // On-device tool paths. Prefer the tools shipped inside the softsim module;
    // fall back to the legacy /data/local/tmp layout when not installed.
    std::string qmicli = "/data/adb/modules/softsim/bin/qmicli";
    std::string libpath = "/data/adb/modules/softsim/lib";
    std::string qmicli_fallback = "/data/local/tmp/libqmi-android/bin/qmicli";
    std::string libpath_fallback = "/data/local/tmp/libqmi-android/lib";
    // "auto" = discover from `qmicli --uim-get-card-status`.
    std::string uri = "auto";
    std::string slot = "auto";
    std::string aid = "auto";
    int port = 9999;
    int timeout = 12;
    bool discovered = false;  // set after successful auto-discovery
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
    // Every field is overridable. Generic QMI_* take precedence over the
    // legacy LMI_* / ONEPLUS_* names; all of them over the built-in defaults.
    c.target = env_or("QMI_ADB", env_or("LMI_ADB", env_or("ONEPLUS_ADB", c.target)));
    c.qmicli = env_or("QMI_QMICLI", env_or("LMI_QMICLI",
                      env_or("ONEPLUS_QMICLI", c.qmicli)));
    c.libpath = env_or("QMI_LIBPATH", env_or("LMI_LIBPATH",
                      env_or("ONEPLUS_LIBPATH", c.libpath)));
    c.uri = env_or("QMI_URI", env_or("LMI_QMI_URI", env_or("ONEPLUS_QMI_URI", c.uri)));
    c.slot = env_or("QMI_SLOT", env_or("LMI_CARD_SLOT", env_or("ONEPLUS_CARD_SLOT", c.slot)));
    c.aid = env_or("QMI_AID", env_or("LMI_AID", env_or("ONEPLUS_AID", c.aid)));
    c.port = env_or_int("QMI_PORT", env_or_int("LMI_SERVER_PORT",
                        env_or_int("ONEPLUS_SERVER_PORT", c.port)));
    c.timeout = env_or_int("QMI_TIMEOUT", c.timeout);
}

// Run a shell command, capture stdout. Returns -1 on spawn failure.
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

std::string adb_shell(const Config &c, const std::string &inner) {
    // inner is executed as root on the device; quote it into `su -c '...'`.
    std::string su = "su -c '" + inner + "'";
    std::string full = "\"" + c.adb + " -s " + c.target + " shell " + su + "\"";
    return "timeout " + std::to_string(c.timeout) + " sh -c " + full;
}

// Pick executable tool paths that actually exist on the device. Tries the
// module-shipped tools first, then the legacy /data/local/tmp location.
bool ensure_tool_paths(Config &c) {
    auto exists = [&](const std::string &path) {
        std::string out;
        run_shell(adb_shell(c, "test -e " + path + " && echo yes"), out);
        return out.find("yes") != std::string::npos;
    };
    if (!exists(c.qmicli)) c.qmicli = c.qmicli_fallback;
    if (!exists(c.libpath + "/libqmi-glib.so")) c.libpath = c.libpath_fallback;
    std::string out;
    run_shell(adb_shell(c, "test -e " + c.qmicli + " && echo yes"), out);
    return out.find("yes") != std::string::npos;
}

// Build the on-device qmicli prefix using the resolved tool paths.
std::string qmi_prefix(const Config &c) {
    return "LD_LIBRARY_PATH=" + c.libpath + " " + c.qmicli + " -d " + c.uri;
}

std::string upper(std::string s) {
    for (char &ch : s) ch = static_cast<char>(std::toupper(static_cast<unsigned char>(ch)));
    return s;
}

// Auto-discover QRTR URI, physical slot and USIM AID from
// `qmicli --uim-get-card-status`. Returns true if a ready USIM was found.
bool discover(Config &c) {
    std::string status_out;
    // Try a range of QRTR node ids; the UIM service usually lives on 0..15.
    for (int node = 0; node <= 15; ++node) {
        std::string uri = "qrtr://" + std::to_string(node);
        Config probe = c;
        probe.uri = uri;
        std::string inner = "LD_LIBRARY_PATH=" + c.libpath + " " + c.qmicli +
                            " -d " + uri + " --uim-get-card-status 2>/dev/null";
        run_shell(adb_shell(probe, inner), status_out);
        if (status_out.find("Successfully got card status") == std::string::npos) continue;

        // Line-oriented parse (std::regex ECMAScript lacks lookahead):
        //   Slot [N]:  -> start a new slot block
        //   usim (2) + 'ready' + "Application ID:" -> candidate
        //   A0:00:... colon-separated hex -> AID
        static const std::regex slot_line(R"(Slot\s*\[(\d+)\]:)");
        static const std::regex aid_re(R"((?:[0-9A-Fa-f]{2}:){5,}[0-9A-Fa-f]{2})");
        std::istringstream iss(status_out);
        std::string line, cur_slot;
        bool is_usim = false, is_ready = false;
        std::string aid_hex;
        auto reset_slot = [&]() { is_usim = is_ready = false; aid_hex.clear(); };
        while (std::getline(iss, line)) {
            std::smatch sm;
            if (std::regex_search(line, sm, slot_line)) {
                cur_slot = sm[1].str();
                reset_slot();
                continue;
            }
            if (line.find("usim (2)") != std::string::npos) is_usim = true;
            if (line.find("'ready'") != std::string::npos) is_ready = true;
            if (line.find("Application ID") != std::string::npos) {
                // AID is printed on the following line; collect it there.
                continue;
            }
            if (aid_hex.empty() && std::regex_search(line, sm, aid_re)) {
                aid_hex = sm.str();
                aid_hex.erase(std::remove(aid_hex.begin(), aid_hex.end(), ':'), aid_hex.end());
            }
            if (is_usim && is_ready && !aid_hex.empty()) {
                c.uri = uri;
                c.slot = cur_slot;
                c.aid = upper(aid_hex);
                c.discovered = true;
                return true;
            }
        }
    }
    return false;
}

// Extract all two-hex-digit tokens appearing after the marker "completed:".
std::string parse_rsp(const std::string &out) {
    size_t pos = out.find("completed:");
    if (pos == std::string::npos) return "";
    std::string tail = out.substr(pos + strlen("completed:"));
    static const std::regex hex2("[0-9A-Fa-f]{2}");
    std::string result;
    for (std::sregex_iterator it(tail.begin(), tail.end(), hex2), end; it != end; ++it) {
        result += it->str();
    }
    return upper(result);
}

int open_channel(const Config &c) {
    std::string inner = qmi_prefix(c) + " --uim-open-logical-channel=" + c.slot + "," + c.aid;
    std::string out;
    run_shell(adb_shell(c, inner), out);
    static const std::regex num(R"(completed:\s*(\d+))");
    std::smatch m;
    if (std::regex_search(out, m, num)) return std::atoi(m[1].str().c_str());
    return 2;  // fallback, same as Python
}

struct ApduResult { bool ok; std::string rsp; std::string err; };

ApduResult send_apdu(const Config &c, int channel, const std::string &apdu_hex) {
    std::string inner = qmi_prefix(c) + " --uim-send-apdu=" + c.slot + "," +
                        std::to_string(channel) + "," + apdu_hex + " 2>/dev/null";
    std::string out;
    int rc = run_shell(adb_shell(c, inner), out);
    std::string rsp = parse_rsp(out);
    if (!rsp.empty()) return {true, rsp, ""};
    std::string flat;
    for (char ch : out) flat += (ch == '\n' || ch == '\r') ? ' ' : ch;
    if (flat.size() > 160) flat.resize(160);
    return {false, "", "rc=" + std::to_string(rc) + " " + flat};
}

std::mutex g_log_mu;
void log(const std::string &line) {
    std::lock_guard<std::mutex> lk(g_log_mu);
    std::cout << line << std::endl;
}

void handle_client(int fd, const Config &c, int channel) {
    std::string greeting = "OK " + std::to_string(channel) + "\n";
    if (send(fd, greeting.data(), greeting.size(), 0) < 0) { close(fd); return; }
    char buf[8192];
    std::string pending;
    for (;;) {
        ssize_t n = recv(fd, buf, sizeof(buf), 0);
        if (n <= 0) break;
        pending.append(buf, static_cast<size_t>(n));
        size_t nl;
        while ((nl = pending.find('\n')) != std::string::npos) {
            std::string line = pending.substr(0, nl);
            pending.erase(0, nl + 1);
            if (!line.empty() && line.back() == '\r') line.pop_back();
            if (line.rfind("APDU ", 0) == 0) {
                std::string hex = line.substr(5);
                ApduResult r = send_apdu(c, channel, hex);
                std::string reply = r.ok ? ("RSP " + r.rsp + "\n") : ("ERR " + r.err + "\n");
                send(fd, reply.data(), reply.size(), 0);
            } else if (line == "PING") {
                const char *pong = "PONG\n";
                send(fd, pong, 5, 0);
            } else if (line == "BYE") {
                close(fd);
                return;
            }
        }
    }
    close(fd);
}

void usage(const char *prog) {
    std::cerr << "Usage: " << prog << " [command] [options]\n"
              << "Commands (host only):\n"
              << "  run               run in foreground (default)\n"
              << "  start             daemonize, write PID to /tmp/qmi-card-server.pid\n"
              << "  stop              stop the daemon\n"
              << "  status            show daemon status\n"
              << "Options (all overridable by env; generic QMI_* > LMI_* > ONEPLUS_*):\n"
              << "  --port N          TCP port (default 9999; QMI_PORT/LMI_SERVER_PORT/ONEPLUS_SERVER_PORT)\n"
              << "  --adb TARGET      adb target (QMI_ADB/LMI_ADB/ONEPLUS_ADB)\n"
              << "  --uri URI         QRTR URI or 'auto' (QMI_URI/LMI_QMI_URI/ONEPLUS_QMI_URI)\n"
              << "  --slot N|auto     physical SIM slot or 'auto' (QMI_SLOT/LMI_CARD_SLOT/ONEPLUS_CARD_SLOT)\n"
              << "  --aid AID|auto    USIM AID or 'auto' (QMI_AID/LMI_AID/ONEPLUS_AID)\n"
              << "  --qmicli PATH     on-device qmicli (QMI_QMICLI/LMI_QMICLI/ONEPLUS_QMICLI)\n"
              << "  --libpath PATH    on-device LD_LIBRARY_PATH (QMI_LIBPATH/LMI_LIBPATH/ONEPLUS_LIBPATH)\n"
              << "  --timeout N       per-command timeout seconds (QMI_TIMEOUT, default 12)\n"
              << "\nDefault tool paths prefer the tools shipped in the softsim module,\n"
              << "falling back to /data/local/tmp/libqmi-android. 'auto' discovers\n"
              << "URI/slot/AID from `qmicli --uim-get-card-status`.\n";
}

const char *PID_PATH = "/tmp/qmi-card-server.pid";
const char *LOG_PATH = "/tmp/qmi-card-server.log";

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
    if (!ensure_tool_paths(c)) {
        log("[!] qmicli not found on device (tried module path and /data/local/tmp)");
    }
    bool need_uri = (c.uri == "auto" || c.uri.empty());
    bool need_slot = (c.slot == "auto" || c.slot.empty());
    bool need_aid = (c.aid == "auto" || c.aid.empty());
    if (need_uri || need_slot || need_aid) {
        if (discover(c)) {
            log("[*] auto-discovered uri=" + c.uri + " slot=" + c.slot + " aid=" + c.aid);
        } else {
            log("[!] auto-discovery failed; using uri=" + c.uri + " slot=" + c.slot +
                " aid=" + c.aid + " (override with --uri/--slot/--aid)");
        }
    }
    int channel = open_channel(c);
    log("[*] qmi-card-server target=" + c.target + " slot=" + c.slot +
        " uri=" + c.uri + " channel=" + std::to_string(channel));

    int srv = socket(AF_INET, SOCK_STREAM, 0);
    if (srv < 0) { perror("socket"); return 1; }
    int one = 1;
    setsockopt(srv, SOL_SOCKET, SO_REUSEADDR, &one, sizeof(one));
    sockaddr_in addr{};
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_ANY);
    addr.sin_port = htons(static_cast<uint16_t>(c.port));
    if (bind(srv, reinterpret_cast<sockaddr *>(&addr), sizeof(addr)) < 0) {
        perror("bind"); close(srv); return 1;
    }
    if (listen(srv, 8) < 0) { perror("listen"); close(srv); return 1; }
    log("[*] listening on 0.0.0.0:" + std::to_string(c.port));

    for (;;) {
        sockaddr_in peer{};
        socklen_t plen = sizeof(peer);
        int fd = accept(srv, reinterpret_cast<sockaddr *>(&peer), &plen);
        if (fd < 0) { perror("accept"); continue; }
        char ip[INET_ADDRSTRLEN];
        inet_ntop(AF_INET, &peer.sin_addr, ip, sizeof(ip));
        log("[+] client " + std::string(ip));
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
        int log = open(LOG_PATH, O_WRONLY | O_CREAT | O_APPEND, 0644);
        if (log >= 0) {
            dup2(log, STDOUT_FILENO);
            dup2(log, STDERR_FILENO);
            if (log > 2) close(log);
        }
        for (int i = 3; i < 256; ++i) close(i);
        run_server(c);
        _exit(0);
    }
    FILE *f = fopen(PID_PATH, "w");
    if (f) { fprintf(f, "%d\n", static_cast<int>(pid)); fclose(f); }
    std::cout << "server started pid=" << pid << " log=" << LOG_PATH << "\n";
    return 0;
}

int stop_daemon() {
    pid_t pid = read_pid();
    if (pid <= 0) { unlink(PID_PATH); std::cout << "server not running\n"; return 0; }
    if (kill(pid, SIGTERM) != 0) { perror("kill"); unlink(PID_PATH); return 1; }
    for (int i = 0; i < 20; ++i) {
        if (kill(pid, 0) != 0) break;
        usleep(100000);
    }
    if (kill(pid, 0) == 0) kill(pid, SIGKILL);
    unlink(PID_PATH);
    std::cout << "server stopped pid=" << pid << "\n";
    return 0;
}

}  // namespace

int main(int argc, char **argv) {
    std::string cmd = "run";
    int opt_start = 1;
    if (argc > 1) {
        std::string first = argv[1];
        if (first == "run" || first == "start" || first == "stop" || first == "status") {
            cmd = first;
            opt_start = 2;
        }
    }

    Config c;
    load_env(c);
    for (int i = opt_start; i < argc; ++i) {
        std::string a = argv[i];
        auto next = [&](int &i) -> std::string {
            return (i + 1 < argc) ? argv[++i] : std::string();
        };
        if (a == "--port") c.port = std::atoi(next(i).c_str());
        else if (a == "--adb") c.target = next(i);
        else if (a == "--uri") c.uri = next(i);
        else if (a == "--slot") c.slot = next(i);
        else if (a == "--qmicli") c.qmicli = next(i);
        else if (a == "--libpath") c.libpath = next(i);
        else if (a == "--aid") c.aid = next(i);
        else if (a == "--timeout") c.timeout = std::atoi(next(i).c_str());
        else if (a == "-h" || a == "--help") { usage(argv[0]); return 0; }
        else { std::cerr << "unknown option: " << a << "\n"; usage(argv[0]); return 1; }
    }

    if (cmd == "stop") return stop_daemon();
    if (cmd == "status") {
        pid_t pid = read_pid();
        if (pid > 0) std::cout << "running pid=" << pid << " log=" << LOG_PATH << "\n";
        else std::cout << "stopped\n";
        return 0;
    }
    if (cmd == "start") return daemonize(c);
    return run_server(c);
}

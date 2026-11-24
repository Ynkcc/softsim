/*
 * softsim-cli - control tool for the unified SoftSIM Magisk/KernelSU/APatch module.
 *
 * Invoked by WebUI through the `ksu.exec` JavaScript bridge (root shell), and
 * usable directly from a root shell. All state lives inside the module dir:
 *   <MODDIR>/config/softsim.conf   configuration (key=value)
 *   <MODDIR>/run/bridge.pid        bridge front-end pid
 *   <MODDIR>/run/bridge.log        bridge front-end output
 *
 * Built for aarch64-linux-android with the NDK clang (see build.sh).
 */
#define _GNU_SOURCE
#include <ctype.h>
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <sys/wait.h>
#include <unistd.h>

#define VERSION "0.2.0"
#define MOD_ROOT_HINT "/data/adb/modules/softsim"
#define CONF_REL "config/softsim.conf"
#define PID_REL "run/bridge.pid"
#define LOG_REL "run/bridge.log"
#define BRIDGE_BIN_REL "bin/uimremote_bridge_net"
#define SERVER_BIN_REL "bin/qmi-card-server"
#define ZYGISK_SO_REL "zygisk/arm64-v8a.so"

static char g_mod[512] = MOD_ROOT_HINT;

static void detect_moddir(void) {
    char path[512];
    ssize_t n = readlink("/proc/self/exe", path, sizeof(path) - 1);
    if (n <= 0) return;
    path[n] = '\0';
    char *slash = strrchr(path, '/');
    if (!slash) return;
    *slash = '\0';
    slash = strrchr(path, '/');   /* parent of bin/ */
    if (!slash) return;
    *slash = '\0';
    if (access(path, F_OK) == 0) {
        snprintf(g_mod, sizeof(g_mod), "%s", path);
    }
}

static void path_of(const char *rel, char *out, size_t cap) {
    snprintf(out, cap, "%s/%s", g_mod, rel);
}

static int ensure_dir(const char *rel) {
    /* walk and mkdir each component starting from g_mod */
    char tmp[512];
    snprintf(tmp, sizeof(tmp), "%s", g_mod);
    const char *part = rel;
    while (*part) {
        const char *next = strchr(part, '/');
        size_t len = next ? (size_t)(next - part) : strlen(part);
        if (len && len < sizeof(tmp) - strlen(tmp) - 2) {
            strcat(tmp, "/");
            strncat(tmp, part, len);
            mkdir(tmp, 0755);
        }
        if (!next) break;
        part = next + 1;
    }
    return 0;
}

static int run_cmd(const char *cmd, char *out, size_t cap) {
    if (!out || cap == 0) return -1;
    out[0] = '\0';
    FILE *fp = popen(cmd, "r");
    if (!fp) return -1;
    size_t used = 0;
    int c;
    while ((c = fgetc(fp)) != EOF && used + 1 < cap) out[used++] = (char)c;
    out[used] = '\0';
    /* trim trailing CR/LF */
    while (used > 0 && (out[used - 1] == '\n' || out[used - 1] == '\r')) out[--used] = '\0';
    int st = pclose(fp);
    return WIFEXITED(st) ? WEXITSTATUS(st) : -1;
}

/* ---------- configuration ---------- */

static int conf_get(const char *key, char *out, size_t cap) {
    if (!out || cap == 0) return -1;
    out[0] = '\0';
    char p[512];
    path_of(CONF_REL, p, sizeof(p));
    FILE *f = fopen(p, "r");
    if (!f) return -1;
    char line[1024];
    int found = -1;
    while (fgets(line, sizeof(line), f)) {
        char *eq = strchr(line, '=');
        if (!eq || line[0] == '#') continue;
        *eq = '\0';
        char *k = line;
        while (*k && isspace((unsigned char)*k)) k++;
        char *v = eq + 1;
        while (*v && isspace((unsigned char)*v)) v++;
        size_t vl = strlen(v);
        while (vl && (v[vl-1] == '\n' || v[vl-1] == '\r')) v[--vl] = '\0';
        if (strcmp(k, key) == 0) {
            snprintf(out, cap, "%s", v);
            found = 0;
            break;
        }
    }
    fclose(f);
    return found;
}

static const char *conf_get_default(const char *key, const char *def) {
    static char buf[512];
    if (conf_get(key, buf, sizeof(buf)) == 0 && buf[0]) return buf;
    return def;
}

static int conf_set(const char *key, const char *value) {
    if (!key || !value || strchr(key, '=') || strchr(key, '\n') || strchr(value, '\n')) return -1;
    ensure_dir("config");
    char p[512], tmp[532];
    path_of(CONF_REL, p, sizeof(p));
    snprintf(tmp, sizeof(tmp), "%s.tmp", p);
    FILE *in = fopen(p, "r");
    FILE *out = fopen(tmp, "w");
    if (!out) { if (in) fclose(in); return -1; }
    int found = 0;
    char line[2048];
    if (in) {
        while (fgets(line, sizeof(line), in)) {
            char *eq = strchr(line, '=');
            if (eq && line[0] != '#') {
                *eq = '\0';
                char *k = line;
                while (*k && isspace((unsigned char)*k)) k++;
                if (strcmp(k, key) == 0) {
                    fprintf(out, "%s=%s\n", key, value);
                    found = 1;
                    continue;
                }
            }
            /* restore original line: we truncated at '='; rewrite it */
            if (eq) *eq = '=';
            fputs(line, out);
        }
        fclose(in);
    }
    if (!found) fprintf(out, "%s=%s\n", key, value);
    fclose(out);
    if (rename(tmp, p) != 0) { unlink(tmp); return -1; }
    chmod(p, 0644);
    return 0;
}

/* ---------- process management ---------- */

/* Run a module binary with argv, inheriting stdio, and wait for it. The
 * qmi-card-server handles its own daemonization/PID via start|stop|status. */
static int run_module_binary(const char *rel, char *const argv[], int argc) {
    char bin[512];
    path_of(rel, bin, sizeof(bin));
    if (access(bin, X_OK) != 0) {
        fprintf(stderr, "not found or not executable: %s\n", bin);
        return 2;
    }
    char *full[16];
    int n = 0;
    if (argc >= (int)(sizeof(full) / sizeof(full[0])) - 1) return 2;
    full[n++] = bin;
    for (int i = 0; i < argc; i++) full[n++] = argv[i];
    full[n] = NULL;
    pid_t pid = fork();
    if (pid < 0) { perror("fork"); return 3; }
    if (pid == 0) {
        execv(bin, full);
        _exit(127);
    }
    int st = 0;
    waitpid(pid, &st, 0);
    return WIFEXITED(st) ? WEXITSTATUS(st) : 1;
}

static int server_ctl(const char *action) {
    /* Pass the shared password to the server daemon (fork inherits env). */
    char pass[256];
    snprintf(pass, sizeof(pass), "%s", conf_get_default("BRIDGE_PASSWORD", ""));
    if (pass[0]) setenv("QMI_PASSWORD", pass, 1);
    char *a[] = { (char *)action };
    return run_module_binary(SERVER_BIN_REL, a, 1);
}

static pid_t bridge_pid(void) {
    char p[512];
    path_of(PID_REL, p, sizeof(p));
    FILE *f = fopen(p, "r");
    if (!f) return -1;
    int pid = -1;
    if (fscanf(f, "%d", &pid) != 1 || pid <= 0) { fclose(f); return -1; }
    fclose(f);
    char proc[64];
    snprintf(proc, sizeof(proc), "/proc/%d", pid);
    if (access(proc, F_OK) != 0) return -1;
    return (pid_t)pid;
}

static int bridge_start(void) {
    pid_t old = bridge_pid();
    if (old > 0) {
        printf("bridge already running (pid=%d)\n", (int)old);
        return 0;
    }
    ensure_dir("run");
    char bin[512], log[512], pidfile[512];
    path_of(BRIDGE_BIN_REL, bin, sizeof(bin));
    path_of(LOG_REL, log, sizeof(log));
    path_of(PID_REL, pidfile, sizeof(pidfile));
    if (access(bin, X_OK) != 0) {
        fprintf(stderr, "bridge binary not found or not executable: %s\n", bin);
        return 2;
    }
    /* conf_get_default uses a shared static buffer: copy both values before
     * the second call overwrites the first. */
    char server[512], slot[32], password[256];
    snprintf(server, sizeof(server), "%s", conf_get_default("BRIDGE_SERVER", "192.168.0.104:9999"));
    snprintf(slot, sizeof(slot), "%s", conf_get_default("SLOT", "0"));
    snprintf(password, sizeof(password), "%s", conf_get_default("BRIDGE_PASSWORD", ""));

    pid_t pid = fork();
    if (pid < 0) { perror("fork"); return 3; }
    if (pid == 0) {
        /* Detach completely: a new session + all three standard fds
         * redirected, otherwise `adb shell su -c` / ksu.exec wait forever
         * for the inherited pipe to close. */
        setsid();
        int nullfd = open("/dev/null", O_RDONLY);
        if (nullfd >= 0) { dup2(nullfd, STDIN_FILENO); if (nullfd > STDERR_FILENO) close(nullfd); }
        int fd = open(log, O_WRONLY | O_CREAT | O_APPEND, 0644);
        if (fd >= 0) {
            dup2(fd, STDOUT_FILENO);
            dup2(fd, STDERR_FILENO);
            if (fd > STDERR_FILENO) close(fd);
        }
        /* drop any other inherited descriptors (e.g. the adb/ksu.exec pipe) */
        for (int i = 3; i < 256; i++) close(i);
        setenv("BRIDGE_SERVER", server, 1);
        if (password[0]) setenv("BRIDGE_PASSWORD", password, 1);
        char *argv[] = { bin, (char *)slot, "no-server", NULL };
        execv(bin, argv);
        _exit(127);
    }
    FILE *f = fopen(pidfile, "w");
    if (f) { fprintf(f, "%d\n", (int)pid); fclose(f); chmod(pidfile, 0644); }
    printf("bridge started pid=%d server=%s slot=%s\n", (int)pid, server, slot);
    return 0;
}

static int bridge_stop(void) {
    pid_t pid = bridge_pid();
    char p[512];
    path_of(PID_REL, p, sizeof(p));
    if (pid <= 0) {
        unlink(p);
        printf("bridge not running\n");
        return 0;
    }
    if (kill(pid, SIGTERM) != 0) {
        perror("kill");
        unlink(p);
        return 1;
    }
    for (int i = 0; i < 20; i++) {
        if (kill(pid, 0) != 0) break;
        usleep(100000);
    }
    if (kill(pid, 0) == 0) kill(pid, SIGKILL);
    unlink(p);
    printf("bridge stopped pid=%d\n", (int)pid);
    return 0;
}

static int bridge_status(void) {
    pid_t pid = bridge_pid();
    if (pid > 0) printf("running pid=%d\n", (int)pid);
    else printf("stopped\n");
    return 0;
}

/* ---------- data policy ---------- */

static const char *find_resetprop(void) {
    static const char *cands[] = {
        "/data/adb/ap/bin/resetprop",
        "/data/adb/ksu/bin/resetprop",
        "/data/adb/magisk/resetprop",
        "/system/bin/resetprop",
        "resetprop",
        NULL
    };
    for (int i = 0; cands[i]; i++) {
        if (strchr(cands[i], '/')) {
            if (access(cands[i], X_OK) == 0) return cands[i];
        } else {
            return cands[i]; /* rely on PATH */
        }
    }
    return "resetprop";
}

static int policy_apply(void) {
    const char *rp = find_resetprop();
    const char *slot = conf_get_default("SLOT", "0");
    char cmd[768];
    int rc = 0;
    snprintf(cmd, sizeof(cmd), "%s -n gsm.vsim.status 0", rp);
    if (system(cmd) != 0) rc = 1;
    /* RedTea-style data policy: slot0+data = 5 */
    if (system("settings put global softsim_state 5") != 0) rc = 1;
    snprintf(cmd, sizeof(cmd), "settings put global oplus_customize_multi_sim_network_primary_slot %s", slot);
    if (system(cmd) != 0) rc = 1;
    if (system("settings put global mobile_data 1") != 0) rc = 1;
    printf("policy applied (vsim_status=0 softsim_state=5 slot=%s)\n", slot);
    return rc;
}

static int policy_show(void) {
    char buf[256];
    run_cmd("getprop gsm.vsim.status", buf, sizeof(buf));
    printf("gsm.vsim.status=%s\n", buf[0] ? buf : "(unset)");
    run_cmd("settings get global softsim_state", buf, sizeof(buf));
    printf("softsim_state=%s\n", buf[0] ? buf : "(unset)");
    run_cmd("settings get global mobile_data", buf, sizeof(buf));
    printf("mobile_data=%s\n", buf[0] ? buf : "(unset)");
    return 0;
}

/* ---------- JSON status ---------- */

static void json_str(const char *s) {
    if (!s) { printf("null"); return; }
    putchar('"');
    for (const unsigned char *p = (const unsigned char *)s; *p; p++) {
        switch (*p) {
            case '"':  printf("\\\""); break;
            case '\\': printf("\\\\"); break;
            case '\n': printf("\\n"); break;
            case '\r': printf("\\r"); break;
            case '\t': printf("\\t"); break;
            default:
                if (*p < 0x20) printf("\\u%04x", *p);
                else putchar(*p);
        }
    }
    putchar('"');
}

static void json_field_from_cmd(const char *name, const char *cmd, int comma) {
    char buf[512];
    run_cmd(cmd, buf, sizeof(buf));
    json_str(name); printf(":"); json_str(buf);
    if (comma) putchar(',');
}

static int cmd_status(void) {
    pid_t pid = bridge_pid();
    char so[512];
    path_of(ZYGISK_SO_REL, so, sizeof(so));

    printf("{");
    printf("\"version\":"); json_str(VERSION); putchar(',');
    printf("\"moddir\":"); json_str(g_mod); putchar(',');
    printf("\"config\":{");
    printf("\"backend\":"); json_str(conf_get_default("BACKEND", "bridge")); putchar(',');
    printf("\"frontend\":"); json_str(conf_get_default("FRONTEND", "aidl")); putchar(',');
    printf("\"bridge_server\":"); json_str(conf_get_default("BRIDGE_SERVER", "")); putchar(',');
    printf("\"slot\":"); json_str(conf_get_default("SLOT", "0"));
    printf("},");
    printf("\"bridge\":{\"running\":%s,\"pid\":%d},",
           pid > 0 ? "true" : "false", pid > 0 ? (int)pid : 0);
    char sp[512];
    path_of("run/server.pid", sp, sizeof(sp));
    FILE *sf = fopen(sp, "r");
    int spid = -1;
    if (sf) { if (fscanf(sf, "%d", &spid) != 1) spid = -1; fclose(sf); }
    if (spid > 0) {
        char proc[64];
        snprintf(proc, sizeof(proc), "/proc/%d", spid);
        if (access(proc, F_OK) != 0) spid = -1;
    }
    printf("\"card_server\":{\"running\":%s,\"pid\":%d},",
           spid > 0 ? "true" : "false", spid > 0 ? spid : 0);
    printf("\"zygisk_so\":%s,", access(so, F_OK) == 0 ? "true" : "false");
    printf("\"device\":{");
    json_field_from_cmd("sim_state", "getprop gsm.sim.state", 1);
    json_field_from_cmd("vsim_status", "getprop gsm.vsim.status", 1);
    json_field_from_cmd("network", "getprop gsm.network.type", 1);
    json_field_from_cmd("operator", "getprop gsm.sim.operator.numeric", 1);
    json_field_from_cmd("data_state", "timeout 3 dumpsys telephony.registry 2>/dev/null | grep -m1 mDataConnectionState | tr -dc '0-9-'", 0);
    printf("}}");
    printf("\n");
    return 0;
}

static int cmd_log(int lines) {
    char p[512], cmd[640];
    path_of(LOG_REL, p, sizeof(p));
    snprintf(cmd, sizeof(cmd), "tail -n %d %s 2>/dev/null", lines, p);
    FILE *fp = popen(cmd, "r");
    if (!fp) return 1;
    char buf[1024];
    while (fgets(buf, sizeof(buf), fp)) fputs(buf, stdout);
    pclose(fp);
    return 0;
}

static void usage(void) {
    printf("softsim-cli %s - unified SoftSIM module control\n\n", VERSION);
    printf("Usage:\n");
    printf("  softsim-cli status                     JSON status for WebUI\n");
    printf("  softsim-cli config get <key>           read a config value\n");
    printf("  softsim-cli config set <key> <value>   write a config value\n");
    printf("  softsim-cli server start|stop|status   control physical-card server\n");
    printf("  softsim-cli bridge start|stop|status   control bridge frontend\n");
    printf("  softsim-cli vsim mode 0|-1             set vSIM mark (0=roaming, -1=none)\n");
    printf("  softsim-cli vsim status                show current vSIM mode\n");
    printf("  softsim-cli policy apply|show          data policy (vsim_status/APN slot)\n");
    printf("  softsim-cli log [lines]                tail bridge log (default 50)\n");
    printf("  softsim-cli version\n");
}

int main(int argc, char **argv) {
    detect_moddir();
    if (argc < 2) { usage(); return 1; }
    const char *cmd = argv[1];

    if (strcmp(cmd, "status") == 0) return cmd_status();
    if (strcmp(cmd, "version") == 0) { printf("%s\n", VERSION); return 0; }
    if (strcmp(cmd, "server") == 0 && argc >= 3) return server_ctl(argv[2]);
    if (strcmp(cmd, "vsim") == 0) {
        char p[512];
        path_of("config/vsim_mode", p, sizeof(p));
        if (argc >= 4 && strcmp(argv[2], "mode") == 0) {
            int v = atoi(argv[3]);
            if (v != 0 && v != -1) { fprintf(stderr, "mode must be 0 or -1\n"); return 1; }
            char cmd[256];
            /* persist.* must go through property_service (no -n) to actually
             * survive reboot; non-persist test props above use -n. */
            snprintf(cmd, sizeof(cmd), "%s persist.softsim.vsim.mode %d",
                     find_resetprop(), v);
            if (system(cmd) != 0) { fprintf(stderr, "failed to set persist.softsim.vsim.mode\n"); return 1; }
            /* Keep the file mirror for WebUI status display. */
            ensure_dir("config");
            FILE *f = fopen(p, "w");
            if (f) { fprintf(f, "%d\n", v); fclose(f); chmod(p, 0644); }
            printf("vsim_mode=%d (Zygisk phone hook applies live via persist.softsim.vsim.mode)\n", v);
            return 0;
        }
        if (argc >= 3 && strcmp(argv[2], "status") == 0) {
            char buf[32] = {0};
            run_cmd("getprop persist.softsim.vsim.mode", buf, sizeof(buf));
            printf("vsim_mode=%s\n", buf[0] ? buf : "0");
            return 0;
        }
        usage(); return 1;
    }
    if (strcmp(cmd, "config") == 0) {
        if (argc >= 4 && strcmp(argv[2], "get") == 0) {
            char v[512];
            if (conf_get(argv[3], v, sizeof(v)) == 0) { printf("%s\n", v); return 0; }
            return 1;
        }
        if (argc >= 5 && strcmp(argv[2], "set") == 0)
            return conf_set(argv[3], argv[4]) == 0 ? 0 : 1;
        usage(); return 1;
    }
    if (strcmp(cmd, "bridge") == 0) {
        if (argc >= 3 && strcmp(argv[2], "start") == 0) return bridge_start();
        if (argc >= 3 && strcmp(argv[2], "stop") == 0) return bridge_stop();
        if (argc >= 3 && strcmp(argv[2], "status") == 0) return bridge_status();
        usage(); return 1;
    }
    if (strcmp(cmd, "policy") == 0) {
        if (argc >= 3 && strcmp(argv[2], "apply") == 0) return policy_apply();
        if (argc >= 3 && strcmp(argv[2], "show") == 0) return policy_show();
        usage(); return 1;
    }
    if (strcmp(cmd, "log") == 0) {
        int lines = (argc >= 3) ? atoi(argv[2]) : 50;
        if (lines <= 0) lines = 50;
        return cmd_log(lines);
    }
    usage();
    return 1;
}

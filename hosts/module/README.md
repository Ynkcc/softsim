# 统一 SoftSIM 模块（KernelSU / APatch / Magisk）

一个模块搞定 softsim 本体（Zygisk companion）+ 桥接物理 SIM 前端 + WebUI。
模块 id 固定为 `softsim`，所有二进制与数据都在模块内。

## 目录 / 打包

```
module.prop / customize.sh / service.sh
bin/       softsim-cli(C)  uimremote_bridge_net  uimremote_bridge
config/    softsim.conf（key=value）
run/       bridge.pid  bridge.log（运行时生成）
webroot/   index.html  app.js  style.css（WebUI）
zygisk/    arm64-v8a.so（softsim-core companion）
```

构建：`./products/build.sh module` → `hosts/module/out/softsim.zip`。
单独构建组件：`products/build.sh core|bridge-server|module`。

## WebUI API 决策（KernelSU / APatch 实测）

两者都通过 `addJavascriptInterface(webViewInterface, "ksu")` 注入全局对象 `ksu`：

| API | KernelSU | APatch | 本 WebUI |
|---|---|---|---|
| `ksu.exec(cmd, optionsJSON, cbName)` → `cb(code, stdout, stderr)` | ✓ | ✓ | **使用** |
| `ksu.toast(msg)` / `ksu.fullScreen(bool)` | ✓ | ✓ | 使用（失败静默降级） |
| `ksu.moduleInfo()` / `ksu.io()` / `ksu.pm()` | ✓ | ✗ | 不使用 |

`app.js` 内联了一层与官方 `kernelsu` npm 包 `exec()` 等价的 Promise 封装
（该包底层即 `ksu.exec(command, JSON.stringify(options), cbName)`），因此无需
parcel/node_modules，离线即可在模块 webroot 内运行。

## CLI（`bin/softsim-cli`，C 实现）

```
softsim-cli status                    # JSON 状态，供 WebUI 直接解析
softsim-cli config get|set <k> [v]    # 读写 config/softsim.conf
softsim-cli server start|stop|status  # 启停设备本机物理卡服务端
softsim-cli bridge start|stop|status  # 启停桥接前端（后台化、PID 管理）
softsim-cli policy apply|show         # gsm.vsim.status / softsim_state / 数据槽
softsim-cli log [lines]               # 查看 run/bridge.log
```

- 通过 `/proc/self/exe` 自定位模块根，不硬编码 `/data/adb/modules/softsim`。
- `bridge start` 会 `setsid()` + 重定向三个标准 fd + 关闭继承的额外 fd，
  因此通过 `adb shell su -c` 或 `ksu.exec` 调用时**不会卡住**（曾因持有管道 fd 卡死）。
- `status` 里的 `dumpsys` 带 `timeout 3`，避免偶发阻塞。

## 物理卡服务端（C++，设备本机运行）

服务端**只在目标设备上运行**（不再有 PC/adb 模式，也没有 local 开关），通过模块内
`bin/qmicli` 读本机物理卡，CLI/WebUI 均可管理：

```
softsim-cli server start           # 或 bin/qmi-card-server start
softsim-cli server stop
softsim-cli server status
```

参数可覆盖（命令行 > `QMI_*` > `LMI_*`/`ONEPLUS_*` > 默认值）：
`--uri` / `--slot` / `--aid` / `--qmicli` / `--libpath` / `--port` / `--timeout`。

**自动探测**：`uri` / `slot` / `aid` 默认 `auto`，通过 `qmicli --uim-get-card-status`
扫描 QRTR 节点（0..15），找到带 `usim (2)` 且 `ready` 的卡槽，读取其 AID。
因此**不必手写 `qrtr://3` 或 AID**。slot 是 QMI UIM 卡槽号，**并非固定 0/1**
（实测设备为 slot 2；不同机型/ROM 差异大），自动探测可规避。

**依赖工具随模块分发**：模块内 `bin/qmicli` + `lib/`（13 个 arm64 库，含
`libglib-2.0.so.0` 等）由 `third_party/qmi-android/` 打入；server 默认用模块内路径，
不存在时回退 `/data/local/tmp/libqmi-android`。

协议与 Python 版逐字节兼容：`OK <channel>` / `APDU <hex>` → `RSP <hex> | ERR <msg>` /
`PING` → `PONG` / `BYE`。源码 `server/qmi_card_server.cpp`，
`products/build.sh bridge-server` 产出 **arm64 静态二进制**。

**体积**：静态链接避免 `libc++_shared.so` 依赖；链接期 `llvm-strip --strip-all`
把 14 MB 降到 **1.5 MB**（实测）。若仍需更小，可改用 `-Os -flto` + 精简 C++ 用法
（`std::regex` 是主要体积来源），但 1.5 MB 已满足模块分发。

## 部署流程

1. 设备安装 `softsim.zip`（KernelSU/APatch/Magisk），重启。
2. 打开管理器里的 SoftSIM WebUI：服务端下拉选「启动」→ 客户端下拉选「启动」
   （或「一键启动」）→ 必要时「应用数据策略」。
3. 本机桥接时 `BRIDGE_SERVER` 用 `127.0.0.1:9999`；跨设备时填对方 IP。
4. 等效命令行：`softsim-cli server start; softsim-cli bridge start`。

## 实测结论（2026-11-24，一加前端 + lmi 物理卡后端）

C++ server + CLI：`READY,LOADED`、`NR_SA`、`46007`，754 条 APDU、7 条 AUTHENTICATE，
`softsim-cli status` 返回合法 JSON，`bridge start` 经 `adb shell su -c` 0 秒返回。

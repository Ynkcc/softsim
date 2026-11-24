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

## 物理卡服务端（Rust，设备本机运行）

服务端**只在目标设备上运行**，通过 `rm-qmi` 直接走 QMI/QRTR 访问本机物理卡，
不再依赖 `qmicli` / `libqmi` 外部工具，CLI/WebUI 均可管理：

```
softsim-cli server start           # 或 bin/qmi-card-server start
softsim-cli server stop
softsim-cli server status
```

参数可覆盖（命令行 > `QMI_*` > `LMI_*`/`ONEPLUS_*` > 默认值）：
`--port` / `--slot` / `--aid` / `--channel` / `--password`。
旧参数 `--uri` / `--qmicli` / `--libpath` / `--timeout` 仍可接受但会被忽略。

**自动探测**：`slot` 默认 `auto`，通过 UIM Get Card Status 找 `present && ready`
的卡槽。QMI 卡槽号**并非固定 0/1**（实测设备为 slot 2），可用 `--slot` 覆盖。
`channel` 默认 1（基础逻辑通道，不需要 open）；设为 0 时才调用
Open Logical Channel，失败会回退到 1。

**加密兼容**：设置 `QMI_PASSWORD` / `SOFTSIM_PASSWORD` 后要求 HELLO 握手，
ChaCha20 + HMAC-SHA256 行协议与 `interfaces/secure_channel.h` 逐字节兼容。

协议与既有客户端逐字节兼容：`OK <channel>` / `APDU <hex>` →
`RSP <hex> | ERR <msg>` / `PING` → `PONG` / `BYE`。源码 `server-rs/`，
`products/build.sh bridge-server-rs` 产出 arm64 二进制（strip 后约 500 KB）。
旧 C++ 实现保留在 `server/`，可通过 `products/build.sh bridge-server` 单独构建，
但不再打入模块。

## 部署流程

1. 设备安装 `softsim.zip`（KernelSU/APatch/Magisk），重启。
2. 打开管理器里的 SoftSIM WebUI：服务端下拉选「启动」→ 客户端下拉选「启动」
   （或「一键启动」）→ 必要时「应用数据策略」。
3. 本机桥接时 `BRIDGE_SERVER` 用 `127.0.0.1:9999`；跨设备时填对方 IP。
4. 等效命令行：`softsim-cli server start; softsim-cli bridge start`。

## 实测结论（2026-11-24，一加前端 + lmi 物理卡后端）

C++ server + CLI：`READY,LOADED`、`NR_SA`、`46007`，754 条 APDU、7 条 AUTHENTICATE，
`softsim-cli status` 返回合法 JSON，`bridge start` 经 `adb shell su -c` 0 秒返回。

上述为 C++ 服务端的实测记录；Rust 服务端已完成加密向量与 arm64 交叉编译验证，真机链路待复测。

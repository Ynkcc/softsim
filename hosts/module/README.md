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
softsim-cli bridge start|stop|status  # 启停桥接前端（后台化、PID 管理）
softsim-cli policy apply|show         # gsm.vsim.status / softsim_state / 数据槽
softsim-cli log [lines]               # 查看 run/bridge.log
```

- 通过 `/proc/self/exe` 自定位模块根，不硬编码 `/data/adb/modules/softsim`。
- `bridge start` 会 `setsid()` + 重定向三个标准 fd + 关闭继承的额外 fd，
  因此通过 `adb shell su -c` 或 `ksu.exec` 调用时**不会卡住**（曾因持有管道 fd 卡死）。
- `status` 里的 `dumpsys` 带 `timeout 3`，避免偶发阻塞。

## PC 侧物理卡服务端（C++，替代 Python）

```
qmi-card-server start --adb 192.168.0.103:5555          # URI/slot/AID 全部自动探测
qmi-card-server status
qmi-card-server stop
qmi-card-server run    # 前台
```

**全部参数可覆盖**（命令行 > `QMI_*` > `LMI_*`/`ONEPLUS_*` > 默认值）：
`--adb` / `--uri` / `--slot` / `--aid` / `--qmicli` / `--libpath` / `--port` / `--timeout`。

**自动探测**：`uri` / `slot` / `aid` 默认 `auto`，通过 `qmicli --uim-get-card-status`
扫描 QRTR 节点（0..15），找到带 `usim (2)` 且 `ready` 的卡槽，读取其 AID。
因此**不必手写 `qrtr://3` 或 AID**。slot 是 QMI UIM 卡槽号，**并非固定 0/1**
（实测设备为 slot 2；不同机型/ROM 差异大），自动探测可规避。

**依赖工具随模块分发**：模块内 `bin/qmicli` + `lib/`（13 个 arm64 库，含
`libglib-2.0.so.0` 等）由 `third_party/qmi-android/` 打入；server 默认用模块内路径，
不存在时回退 `/data/local/tmp/libqmi-android`。

协议与 Python 版逐字节兼容：`OK <channel>` / `APDU <hex>` → `RSP <hex> | ERR <msg>` /
`PING` → `PONG` / `BYE`。源码 `server/qmi_card_server.cpp`，
`products/build.sh bridge-server` 同时产出 host(x86_64) 与 android(arm64) 版本。

## 部署流程

1. PC：`products/build.sh bridge-server`，然后
   `products/out/bridge-server/host/qmi-card-server start --adb <物理卡设备> --slot N`。
2. 设备安装 `softsim.zip`（KernelSU/APatch/Magisk），重启。
3. 打开管理器里的 SoftSIM WebUI → 配置服务地址与 slot → 点「启动」→ 必要时「应用数据策略」。
4. 等效命令行：`softsim-cli config set BRIDGE_SERVER <ip:port>; softsim-cli bridge start`。

## 实测结论（2026-11-24，一加前端 + lmi 物理卡后端）

C++ server + CLI：`READY,LOADED`、`NR_SA`、`46007`，754 条 APDU、7 条 AUTHENTICATE，
`softsim-cli status` 返回合法 JSON，`bridge start` 经 `adb shell su -c` 0 秒返回。

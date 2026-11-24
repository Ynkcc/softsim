# SoftSIM

一个面向 Android 的软件 SIM / UIM Remote 工程。目标是用可插拔的**前端**（与基带通信的接口）和**后端**（卡的应答来源）组合，覆盖：

- 桥接物理 SIM（已实测可用，含跨设备 TCP 后端）
- softsim 本体（Rust APDU/COS 核心，仍在对齐物理卡行为）
- softsim 承载的 eSIM（规划中，让无 eSIM 硬件的设备用上 eSIM）

## 逻辑分层

```
hosts/zygisk  →  L4 宿主：root companion、binder、resetprop、模块打包
core/control  →  L3 主体：会话、前后端路由、卡生命周期、数据策略、控制接口
frontends/*   →  L2 前端：QTI AIDL / QTI HIDL / MTK（占位）
backends/*    →  L2 后端：softsim / bridge（物理卡）/ esim
core/softsim  →  L1 核心：Rust APDU、USIM 文件系统、MILENAGE、simrs 协议栈
third_party/  →  外部源码：simrs（入库）、libqmi/libqrtr（bootstrap 拉取）
```

层间契约在 `interfaces/`：`card_backend.h`（后端）、`uim_front.h`（前端）、`host_api.h`（宿主）。`softsim.h` 是兼容转发头。

## 当前可用组合

| 前端 | 后端 | 状态 |
|---|---|---|
| QTI AIDL | 桥接物理 SIM（TCP） | 高通 ColorOS + Zygisk，READY / PDN 通 |
| QTI HIDL | 桥接物理 SIM（TCP） | Lineage，AUTH + PDN 通 |
| QTI AIDL | softsim 本体 | APDU 链路通，`appState=4`，`gsm.sim.state` 仍 NOT_READY |
| QTI AIDL | softsim 承载 eSIM | profile 解析/软 eUICC APDU 骨架已就绪，RSP 下载待实现 |

## 快速开始

```bash
./products/build.sh help          # 查看所有构建目标
./products/build.sh core          # 构建 Rust 核心
./products/build.sh zygisk        # 构建 Zygisk 模块 ZIP
./products/build.sh bridge-server-rs  # 设备侧 Rust 物理卡服务端（rm-qmi 直连 QRTR）
./products/build.sh esim              # eSIM profile 解析 CLI（esim-cli）
python3 ui/daemon/control_server.py   # WebUI 控制服务
```

WebUI：浏览器打开 `ui/web/index.html`。

## 文档

- `docs/design/架构与依赖.md`：分层、依赖方向、迁移说明
- `docs/softsim/阶段的推进/`：softsim 本体推进记录（阶段 1–9）
- `docs/verification/`：真机 PDN 验证、`真机调试环境要点.md`（Zygisk/ZN 验证方式、
  soft-reboot 兼容性、vsim 切换前置条件）、`vsim标记-ZN模块实验.md`（ZN 注入
  qcrilNrd 实验与结论）
- `docs/research/`：厂商方案分析
- `docs/esim-on-vsim/`：eSIM on vSim 调研

## 许可

核心代码 MIT；第三方源码见各自目录的许可文件。

# QTI AIDL 前端

面向高通 `vendor.qti.hardware.radio.uim_remote_client.IUimRemoteServiceClient`（Android 16 / ColorOS）。

- `aidl/`：上游 AIDL 定义，构建期由 Android SDK 的 `aidl` 生成 C++ NDK 源码。
- 生成码不入库（在各自构建的 `generated/` 目录）。
- 使用方：`hosts/zygisk`（Zygisk companion）、`backends/bridge/client`、`tools/probe`。

# QTI HIDL 前端

面向 `vendor.qti.hardware.radio.uim_remote_client@1.0`（Lineage / POCO F2 Pro）。

- `defs/`：HIDL 接口定义副本。
- `vendor/qti/hardware/radio/uim_remote_client/1.0/`：hidl-gen 所需的目录布局。
- 生成码与 prebuilt 头文件在 `third_party/hidl/`，构建脚本：`backends/bridge/client/build-bridge.sh`、
  `tools/probe/build-probe.sh`。Lineage 不需要 `gsm.vsim.status`。

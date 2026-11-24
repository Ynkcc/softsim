# backends/bridge（桥接物理 SIM，已实测可用）

- client/：设备侧。AIDL/HIDL 前端收到 APDU 后经 TCP 转发给物理卡服务端；
  bridge.cpp 直连设备 qmicli，bridge_net.cpp 走 TCP，hidl_bridge.cpp 是 HIDL 版本。
- client-rs/：上述两个 AIDL 客户端的 Rust 版本，构建期由 AIDL 生成 Rust binder 绑定，
  不依赖 C++ NDK AIDL 生成码；详见该目录的 README.md。
- server/：旧 PC/远端侧实现，Python 脚本通过 adb shell qmicli -d qrtr://N 读取物理卡；现仅作协议参考。
- hosts/module/server-rs/：当前默认服务端，设备侧用 rm-qmi 直连 QMI/QRTR，不再依赖 qmicli。
- qmi/：QMI/QRTR 交互适配的历史开关；Rust 服务端已把该能力编入独立二进制。

协议：APDU:<hex> / RSP:<hex> 文本行，详见 server/ 脚本。

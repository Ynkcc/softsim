# backends/bridge（桥接物理 SIM，已实测可用）

- client/：设备侧。AIDL/HIDL 前端收到 APDU 后经 TCP 转发给物理卡服务端；
  bridge.cpp 直连设备 qmicli，bridge_net.cpp 走 TCP，hidl_bridge.cpp 是 HIDL 版本。
- server/：PC/远端侧。Python 脚本通过 adb shell qmicli -d qrtr://N 读取真实物理卡，暴露 TCP 服务。
- qmi/：QMI/QRTR 交互适配，保留为可编译进/出的开关；设备侧体积敏感时可排除。

协议：APDU:<hex> / RSP:<hex> 文本行，详见 server/ 脚本。

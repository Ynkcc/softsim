# MTK 前端（留坑）

MTK 平台走 `IVMTKServiceCallback.uimRemoteApduIndication()`，直接返回 `apdutransmit()` 结果，
与高通 UIM Remote 的 indication/response 模型不同。依赖
`vendor.xiaomi.hardware.vsimapp@1.0::IVSIMService`，基本绕不开厂商件。

此处只保留接口占位，待高通路径稳定后接入。

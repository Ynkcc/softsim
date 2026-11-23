# 构建说明

统一入口：`./products/build.sh <target>`。目标：`core`、`core-test`、`bridge-server`、
`bridge-client-aidl`、`bridge-client-hidl`、`probe`、`zygisk`、`webui`、`all`。

## 环境

- Rust：`core/softsim/rust-toolchain.toml`（edition 2024），目标 `aarch64-linux-android`
- Android NDK：`ANDROID_NDK_HOME`（默认 `/opt/android-ndk`）
- Android SDK：`ANDROID_SDK_ROOT`（需含 build-tools 的 `aidl` 与 `platforms/android-36`）
- AOSP 源码：`AOSP_ROOT`（默认 `$HOME/Projects/aosp`），供 HIDL/binder 头文件使用
- Python 3：PC 侧物理卡服务端与 WebUI 控制服务

## 依赖方向（编译期）

```
backends/bridge/client  ─┐
tools/probe             ─┼─▶ frontends/qti/aidl（AIDL 生成码）─▶ interfaces/
hosts/zygisk            ─┘        │
                                  └─▶ core/softsim/target/.../libsoftsim_core.a
                                             └─▶ third_party/simrs

backends/bridge/client/build-bridge.sh ─▶ frontends/qti/hidl + third_party/hidl
                                          （不链接 softsim core）
```

先运行 `products/build.sh core` 生成 `libsoftsim_core.a`，再构建需要它的目标。

## 迁移后的路径变更

| 旧仓库 | 新位置 |
|---|---|
| `softsim-rs/crates/**` | `core/softsim/crates/` |
| `softsim-rs/vendor/simrs` | `third_party/simrs/` |
| `softsim-rs/bindings/native/.../bridge*.cpp` | `backends/bridge/client/` |
| `softsim-rs/bindings/native/.../probe.cpp` | `tools/probe/` |
| `softsim-rs/bindings/native/.../aidl` | `frontends/qti/aidl/aidl/` |
| `zygisk-softsim/**` | `hosts/zygisk/` |
| `archive/zygisk-vsim-status/**` | `hosts/zygisk/vsim-status/`（复制，archive 未改动） |
| `hidl-work/hidl-defs*/**` | `frontends/qti/hidl/` |
| `hidl-work/hidl-bridge/bridge.cpp` | `backends/bridge/client/hidl_bridge.cpp` |
| `hidl-work/hidl-probe/probe.cpp` | `tools/probe/hidl_probe.cpp` |
| `tools/frida/*_qmi_card_server.py` | `backends/bridge/server/` |
| `tools/frida/*` (trace) | `tools/trace/` |
| `docs/**` | `docs/{softsim,esim-on-vsim,research,verification}/` |

已移除 `softsim-rs/bindings/android`（JNI Android App 路线），统一走 `hosts/zygisk`。
所有硬编码绝对路径已改为仓库相对路径或环境变量。

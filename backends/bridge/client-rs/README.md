# Rust AIDL bridge clients

`bridge.cpp` 和 `bridge_net.cpp` 的 Rust 版本。两者复用同一套 AIDL 定义
（`softsim/frontends/qti/aidl/aidl/`），由 `build.rs` 通过 `rsbinder-aidl` 在构建期生成
Rust binder 绑定；不生成、不链接 C++ NDK AIDL 代码。

| C++ 二进制 | Rust 二进制 | 物理卡访问方式 |
| --- | --- | --- |
| `uimremote_bridge` | `bridge` | 设备上 `qmicli` 直连 QRTR |
| `uimremote_bridge_net` | `bridge-net` | TCP 转发到物理卡服务端 |

## 构建

宿主机检查：

```bash
cargo test
cargo build --release
```

Android arm64 设备（需要 `cargo-ndk` 与 `ANDROID_NDK_HOME`）：

```bash
./build-rust.sh
```

产物为 `../uimremote_bridge_rs` 和 `../uimremote_bridge_net_rs`，可直接 push 到设备。

## 运行

参数与 C++ 版本一致：

```bash
adb push ../uimremote_bridge_net_rs /data/local/tmp/
adb shell /data/local/tmp/uimremote_bridge_net_rs 0          # slot 0，驱动 server HAL
adb shell /data/local/tmp/uimremote_bridge_net_rs 1 no-server # slot 1，仅 client HAL
```

`bridge-net` 环境变量：

- `BRIDGE_SERVER`：`host:port`，默认 `192.168.0.104:9999`，支持 IPv6 `[::1]:9999`
- `BRIDGE_PASSWORD`：非空时启用 `secure_channel.h` 兼容的 HMAC-ChaCha20 加密帧

`bridge` 固定使用物理 slot 2 和 `/data/local/tmp/libqmi-android` 下的 `qmicli`。

## 说明

- AIDL 生成的 Rust 接口与 NDK 后端共用 transaction code / parcel 布局，可直接与设备上
  的 QTI HAL 互通；`@VintfStability` 由生成代码声明。
- `rsbinder` 直接走内核 binder，无需 `libbinder_ndk.so`；默认连接 `/dev/binder`。
- C++ 版本创建的 `SoftSimSession` 在回调中从未使用，因此 Rust 版本不再创建它。

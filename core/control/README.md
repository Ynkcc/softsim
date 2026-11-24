# core/control（L3 主体）

**实现**：`core/softsim/crates/softsim-control/`（Rust crate `softsim-control`）
**C 契约**：`interfaces/control.h`

## 职责

- 会话生命周期：启动、停止、每槽位状态
- 前端↔后端路由：APDU indication → 卡后端 → APDU response，前端不直接接触后端
- 卡生命周期事件：CONN_AVAILABLE / CARD_RESET / CARD_INSERTED 与断链重推、空闲重试
- 数据策略：APN / 默认数据槽 / `gsm.vsim.status`，全部经宿主 API 执行
- WebUI 控制接口：`status()` 生成 JSON（无需 serde 依赖）

## 边界（与架构文档一致）

- 本 crate 不依赖 Android NDK / binder / Zygisk，可纯 `cargo test`
- 特权操作一律经 `HostApi` 委托 `hosts/zygisk`，不在此直接调用 root 命令
- 前端不得直接调用 `softsim_apdu_transmit`；统一由 `Control::on_apdu_indication` 路由

## 源码结构

| 文件 | 内容 |
|---|---|
| `src/types.rs` | 事件常量、前后端类型、配置、数据策略、卡状态 |
| `src/error.rs` | `ControlError` 与稳定 C ABI 错误码 |
| `src/backend.rs` | `CardBackend` trait：ATR / reset / transmit |
| `src/front.rs` | `UimFront` trait：send_apdu / send_event |
| `src/host.rs` | `HostApi` trait、数据策略应用、测试用 `RecordingHost` |
| `src/control.rs` | `Control` 编排器、可注入时钟、卡生命周期状态机 |
| `src/status.rs` | 状态快照与 JSON 序列化 |
| `src/abi.rs` | C ABI 适配层，对齐 `interfaces/control.h` |

## Rust 使用方式

```rust
use softsim_control::*;

let control = Control::new(ControlConfig::default());
control.set_front(front);    // Arc<dyn UimFront>
control.set_backend(backend); // Arc<dyn CardBackend>
control.set_host(host);      // Arc<dyn HostApi>

control.start()?;            // CONN_AVAILABLE + 延时 CARD_RESET
loop {
    control.tick()?;         // 约每秒一次：重推卡、空闲重试、失败收敛
    std::thread::sleep(std::time::Duration::from_secs(1));
}
```

## C++ 集成

```cpp
#include "control.h"

ControlConfig cfg;
control_config_default(&cfg);
Control *handle = nullptr;
control_create(&cfg, &handle);
control_set_front(handle, &front_callbacks);   // AIDL/HIDL 适配
control_set_backend(handle, &backend_callbacks);
control_set_host(handle, &host_callbacks);     // Zygisk root companion
control_start(handle);
// AIDL onApduIndication -> control_on_apdu_indication(handle, slot, cmd, len)
// 主循环每秒 control_tick(handle)
// WebUI -> control_status_json(handle, buf, cap, &len)
control_destroy(handle);
```

回调必须在其注册期间保持有效且线程安全（binder 线程池会并发调用）。

## 测试

```bash
cd core/softsim && cargo test -p softsim-control
```

覆盖：启动事件时序、APDU 路由、后端失败、链路重连重推、电台恢复、空闲重试与失败收敛、策略仅经宿主 API、C ABI 往返与状态 JSON。

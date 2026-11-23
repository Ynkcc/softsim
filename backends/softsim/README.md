# backends/softsim

把 core/softsim 的 C ABI 适配为 interfaces/card_backend.h：创建 session、注入 profile/凭证、
把 APDU 交给 Rust 核心应答。对前端而言，它与 bridge/esim 后端可互换。

当前实现位于 core/softsim/crates/softsim-core；本目录是后端适配层的落点。

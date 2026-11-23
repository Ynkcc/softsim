# core/control（L3 主体）

职责：会话生命周期、前端↔后端路由、卡生命周期事件（CONN_AVAILABLE / CARD_RESET 等）、
数据策略（APN、默认数据槽、gsm.vsim.status）以及供 WebUI 使用的控制接口。

当前状态：接口契约在 interfaces/；本目录将承载把这些契约串起来的编排逻辑。
特权操作一律通过 interfaces/host_api.h 交给 hosts/zygisk，不要在此直接调用 root 命令。

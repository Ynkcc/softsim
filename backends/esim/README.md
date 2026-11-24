# backends/esim（esim on vsim）

目标：让没有 eSIM 硬件的设备通过 softsim 承载 eUICC 使用 eSIM。

关键路径：LPA（lpac / OpenEUICC）↔ SoftSIM eUICC APDU ↔ SGP.22 profile 解析 ↔ USIM 文件集。
先行条件：TS.48 / SGP.22 profile 解析并归一化到 gen_golden_profile.py 的结构化清单，
鉴权密钥经 TEE/SKB 保护。调研见 docs/esim-on-vsim/。

## 当前进度（2026-11-24）

先行条件的第一部分已落地为独立 Rust crate `softsim-esim`
（`core/softsim/crates/softsim-esim/`，见 `products/build.sh esim`）：

- `ActivationCode`：SGP.22 §4.1 激活码解析；
- `saip::parse_profile`：TS.48 / SAIP v3 profile 解析，导出 ICCID / IMSI / K / OPc + 88 个 EF 文件；
- `ProfileManifest`：归一化 JSON，供 `gen_golden_profile.py` / 软卡凭证注入消费；
- `euicc::EuiccCard`：软 eUICC ES10x APDU 骨架（ISD-R SELECT、EID、逻辑通道、STORE DATA 分片、GET RESPONSE）。

`esim-cli inspect/manifest <TS48*.der>` 已在 `refs-maybe/pysim/smdpp-data/upp/TS48v2_SAIP2.3_BERTLV.der` 上验证通过。

运行时 profile 注入已接通：`softsim-core` 提供 `RuntimeProfile` / `SoftSim::with_esim_manifest()` /
C ABI `softsim_session_create_with_esim_manifest()`，`softsim-esim` 的 manifest JSON 可直接建卡，
端到端测试 `DER → SAIP → manifest → SoftSim → APDU` 通过。

尚缺：RSP 下载（ES9+ MutualAuth / ES10b DownloadAndInstall）的密码学流程、
真机 vSIM 联调、数据策略（`gsm.vsim.status` / APN / 默认数据槽）。

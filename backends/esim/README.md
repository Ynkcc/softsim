# backends/esim（esim on vsim，规划）

目标：让没有 eSIM 硬件的设备通过 softsim 承载 eUICC 使用 eSIM。

关键路径：LPA（lpac / OpenEUICC）↔ SoftSIM eUICC APDU ↔ SGP.22 profile 解析 ↔ USIM 文件集。
先行条件：TS.48 / SGP.22 profile 解析并归一化到 gen_golden_profile.py 的结构化清单，
鉴权密钥经 TEE/SKB 保护。调研见 docs/esim-on-vsim/。

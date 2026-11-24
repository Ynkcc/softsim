# tools/trace

调试与差分工具（不进产品二进制）：
- `uim_trace_diff.py`：softsim trace 与物理卡 golden trace 对齐/差分（`--full` 输出全部分歧）。
- `hook_*.js` / `run_*.py`：Frida hook 与 UIM Remote / QCI 动态跟踪。
- 日志文件不入库（见 `.gitignore`）。

## Frida 17 适配

Frida 17 起 `frida-{objc,swift,java}-bridge` 不再内置于 GumJS runtime。Python API
直接注入裸 JS 时没有全局 `Java`；CLI（`frida` / `frida-trace`）仍自带 bridge。

因此本目录的 Python 运行脚本统一通过 `frida_agent.build_source()` 生成注入源码：

- Java hook（`redtea_profile_hook.js`、`redtea_key_hook.js`、
  `redtea_combined.js`、`redtea_dump_keys.js`、`redtea_softsim_hook.js` 以及
  `redtea_trigger.py` 的内联脚本）会在 Frida 17+ 上自动编译进
  `frida-java-bridge`；
- 原生 hook（`hook_lmi_physical_qci.js`、`hook_lmi_uimremote.js`、
  `patch_lmi_app_type.js`）不依赖 bridge，按原样透传；
- `redtea_combined.js` 仍可直接用 `frida -U -l` 加载；如改由 Python 加载，把路径
  传给 `build_source()` 即可。

首次在 Frida 17+ 环境使用，需在本目录安装 npm 依赖：

```bash
cd softsim/tools/trace
npm install
```

Frida 16 及以下无需 npm 依赖，脚本仍按旧方式直接拼接后注入。

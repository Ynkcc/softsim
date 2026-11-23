# tools/trace

调试与差分工具（不进产品二进制）：
- `uim_trace_diff.py`：softsim trace 与物理卡 golden trace 对齐/差分（`--full` 输出全部分歧）。
- `hook_*.js` / `run_*.py`：Frida hook 与 UIM Remote / QCI 动态跟踪。
- 日志文件不入库（见 `.gitignore`）。

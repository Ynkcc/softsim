# hosts/zygisk（L4 宿主）

Zygisk/Magisk/APatch 模块，提供 root companion：绑定 vendor AIDL HAL、启动 binder 线程池、
设置 `gsm.vsim.status`、运行主体控制循环。无 Android App、无 Xposed。

- `jni/`：模块入口、`softsim_runner.cpp`（AIDL client + 核心主循环）、`zygisk.hpp`。
- `module/`：Magisk 模块元数据。
- `vsim-status/`：原 `archive/zygisk-vsim-status` 的复制，补 `gsm.vsim.status` 的独立模块，
  可按需合并进 companion。archive 原目录未改动。

`build.sh` 产出 `out/zygisk_softsim.zip`。AIDL 生成码在构建期产生，核心静态库来自
`core/softsim/target/aarch64-linux-android/release/libsoftsim_core.a`。

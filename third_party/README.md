# third_party

外部源码，禁止日常改动：
- `simrs/`：Rust SIM/USIM 协议栈，vendored 入库（含针对 golden FCP/AID padding 的本地改动），
  原始修订 `f7277be3ebde78272c05eb32a99df260940a9e8d`。
- `libqmi/` `libqrtr-glib/`：上游 clone，按固定 revision 由 `tools/bootstrap/fetch-deps.sh` 拉取，
  不入库源码。
- `hidl/`：HIDL prebuilt 头文件、hidl-gen 工具与生成脚手架。生成物 `hidl-gen-out/` 被忽略。

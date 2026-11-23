# 桥接物理卡服务端

```bash
python3 lmi_qmi_card_server.py            # POCO F2 Pro / Lineage，slot 2，端口 9999
python3 oneplus_qmi_card_server.py        # 一加 PLQ110，slot 2，端口 9998
```

均通过环境变量覆盖设备地址、slot、QRTR 节点与监听端口。需要 PC 上构建好的 qmicli
（tools/bootstrap/fetch-deps.sh 拉取 libqmi / libqrtr-glib）。

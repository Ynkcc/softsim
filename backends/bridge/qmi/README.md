# QMI 适配开关

当前 QMI 交互在 PC 侧 Python 服务端通过 qmicli 完成，设备侧 binary 不链接 libqmi。

后续如需设备侧直连物理卡，可在此放 libqmi/qrtr 封装，用构建选项决定是否编入：
编入可减少一跳 TCP，代价是 binary 体积增大；不编入则维持现状。

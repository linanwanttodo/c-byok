# 版本保持器

Cursor 的 Agent 循环在云端执行，本地安装的只是界面。保持一个可用的 grok-build
版本不会影响 Agent 能力，却能避免客户端更新后本地后端、模型目录或协议不匹配。

- 查看当前安装的 grok-build / Cursor 版本。
- 开启保持后：
  - Linux 使用 `apt-mark hold cursor`，会弹出系统密码框；
  - 三个平台同时写入 Cursor 用户设置的 `update.mode = none`，关闭客户端内更新。
- 关闭保持会撤销上述两项设置，恢复自动更新。

插件本身不包含 provider；操作由宿主执行，因此不需要网络权限。

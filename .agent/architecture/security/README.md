# 安全与隐私

- 活跃判定只读系统 idle，不监听键鼠，也不记录按键序列或鼠标坐标
- 数据库文件保存在 `app_data_dir/catrace.db`，不上传
- 应用启动时向 UpgradeLink 上报 `app_start`（版本号、平台、架构、匿名设备标识），用于统计分析；不上传活动记录
- 系统 idle（Windows/macOS/Linux）不需要读取输入内容

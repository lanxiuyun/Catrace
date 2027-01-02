codex 跳转APP对话 https://github.com/bohu8264/N-Agent-Bridge/releases/tag/v0.15.0-development
sms活跃提醒有bug，我那一分钟前30秒活跃了，后30秒去厕所了，可能就错过了这个通知。所有活跃提醒都有这个bug
api 调整为 webhook? 先了解一下先
让插件也支持使用 React，并且支持第三方包
添加类似 rubick 的启动器功能？
整个框架重构，像 DSH 一样，把所有的页面设置、信息统计面板都做成插件化？
发小红书
要支持电脑也能发送通知到手机
将“活跃时通知”修改成“在这个设备上活跃的时候才通知”，而不是检测到这一分钟活跃就通知
将toast小窗回退成之前的全屏隐藏然后背后能穿透的窗口。
toast小窗支持调整位置，可以拖动出来成子窗口，可以放在上，下，左右
支持灵动岛模式

一些黑丝关键词，可以自动隐藏消息
QQ通知甚至可以直接回复，不用再打开QQ
通知也是人机的一种交互，用户在通知上输入？要花里胡哨的功能呢,比如显示diff
后续全链路打通，甚至电脑不用登录qq，也能直接回复qq,你手机和电脑都装了我的这个软件。手机上接收到 QQ 通知时，会直接弹出一个小窗，你直接在这里输入就可以回复了，不需要在电脑上再登 QQ。

![ce91294ca97e968fb424e39532760469](ce91294ca97e968fb424e39532760469.png)
甚至可以接什么 QQ 农场收菜，什么 API 提醒你去签到。
你后面甚至可以接AI点一下，直接让AI帮你去签。

你在看电影，右小角有个常驻的小的agent，一直在工作,然后你可以直接交互,
就是你把codex缩成小块，然后你看b站，直接交互。

## Catrace Link
对于一些广告的通知，应该去屏蔽它。
识别隐藏词

## 已完成
用React来重构
dsh 通知，dsh小窗模式
测试 toast window 弹出是否会影响全屏游戏
测试 toast window 弹出是否会影响输入法是否正在输入
toast window 光标穿透，并且能交互卡片（已完成）
优化toast卡片的消失速度（已完成）
toast window 使用 n-scrollbar 来显示滚动高度(已废弃，当前版本的滚动区域更简洁。)
优化sms插件描述
更新版本号，安装新版本测试
特殊日通知
app黑名单自动排序：输入新项后，下次进入设置页自动排序（已做：失焦排序 + localeCompare zh 拼音排序）
锁屏时通知 package name 是 com.android.mms，一旦添加，后续锁屏短信不会推送；需增加 title 黑名单过滤：包名是 com.android.mms 时按 title 匹配黑名单
定时提醒， 护眼提醒的 toast 颜色，允许设置颜色,允许设置提示音，自定义提示音
本机进程tag去掉
agent通知抽离
久坐提醒抽离
插件页面支持设置图标（已完成）
node自动安装
agent通知，完善opencode 以及 opencode小窗计划
轻量模式（issue #82，两期已落地，PR #83 已合并进 main）
windows 通知劫持 → 系统通知转发（#87 已上线；26.10.2 补通知本体点击跳转）
ReminderToast.vue 重构
log 日志瘦身 + 全窗口 F12 DevTools + 插件日志全链路可见（PR #92 已合并进 main 3e9c128；Toast 窗点卡片拿焦点后按 F12 可看 [plugin:xxx] 日志；全量排查设 CATRACE_LOG_LEVEL=debug）

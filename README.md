<p align="center">
  <img src="src-tauri/icons/icon.png" width="128" height="128" alt="Catrace Logo">
</p>

<h1 align="center">Catrace</h1>

<p align="center">
  <strong>交互式桌面通知工具</strong><br>
  可交互的小窗，在上面直接查看和处理。
</p>

<p align="center">
  <a href="https://github.com/lanxiuyun/Catrace/releases/latest">
    <img src="https://img.shields.io/github/v/release/lanxiuyun/Catrace?style=flat-square&color=7C3AED&label=%E6%9C%80%E6%96%B0%E7%89%88%E6%9C%AC" alt="Latest Release">
  </a>
  <a href="https://github.com/lanxiuyun/Catrace/releases">
    <img src="https://img.shields.io/github/downloads/lanxiuyun/Catrace/total?style=flat-square&color=7C3AED&label=%E4%B8%8B%E8%BD%BD%E6%AC%A1%E6%95%B0" alt="Downloads">
  </a>
  <img src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-blue?style=flat-square" alt="Platform">
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/license-AGPL--3.0-blue?style=flat-square" alt="License">
  </a>
</p>

<p align="center">
  <a href="https://github.com/lanxiuyun/Catrace/releases/latest">下载</a> ·
  <a href="https://github.com/lanxiuyun/catrace-plugin">插件仓库</a> ·
  <a href="https://lanxiuyun.github.io/Catrace">官网</a> ·
  <a href="README_EN.md">English</a>
</p>

![Catrace Dashboard](.readme/dashboard.png)

## Catrace 是什么

Catrace 是一款支持插件扩展的**交互式桌面通知工具**，把提醒、消息和任务进度呈现在桌面小窗中，让你直接查看和处理。

AI 通知、手机验证码、久坐提醒——相关消息会出现在桌面小窗里，你可以查看结果、复制验证码，或点击按钮执行操作。

Catrace 提供小窗与交互支持，插件接入不同来源的消息和事件，并决定小窗展示什么、可以做什么。

## 小窗可以是什么

<table>
  <thead>
    <tr>
      <th align="center">DSH 对话</th>
      <th align="center">AI 助手进度</th>
      <th align="center">手机消息</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td align="center"><img src=".readme/plugin-dsh-chat.png" width="210" alt="DSH 对话小窗"></td>
      <td align="center"><img src=".readme/plugin-agent-notify.png" width="210" alt="AI 助手进度小窗"></td>
      <td align="center"><img src=".readme/plugin-sms.png" width="210" alt="手机消息小窗"></td>
    </tr>
    <tr>
      <td align="center">在 DSH 标题栏点一下，当前会话就落到小窗。</td>
      <td align="center">Claude Code 干完一轮，改了哪些、要不要授权，都写在卡上。</td>
      <td align="center">短信、验证码、App 通知转发过来，一键复制。</td>
    </tr>
  </tbody>
  <tbody>
    <tr>
      <th align="center">蓝牙耳机</th>
      <td></td>
      <td></td>
    </tr>
  </tbody>
  <tbody>
    <tr>
      <td align="center"><img src=".readme/plugin-bt-music.webp" width="210" alt="蓝牙耳机连接小窗"></td>
      <td></td>
      <td></td>
    </tr>
    <tr>
      <td align="center">耳机一连上就弹卡，点一下打开音乐软件。</td>
      <td></td>
      <td></td>
    </tr>
  </tbody>
</table>

除了图上这四种，小窗里还能出现：

- **久坐提醒** — 忙满一个工作窗口（比如 45 分钟），弹窗/全屏提醒。
- **定时提醒** — 每小时喝口水、下午三点看一眼数据、下班前记得打卡，间隔或固定时刻都行。
- **GitHub 动态** — 有人提 issue、点 star，第一时间知道。

## 下载

Windows / macOS / Linux，可开机自启，装上即用。插件无需编译，从**文件夹或 zip 安装**即可。

**[下载最新版本](https://github.com/lanxiuyun/Catrace/releases/latest)**

对于AOSC OS用户，可直接使用以下命令安装：
```
oma install catrace
```

## 怎么判断你是否活跃

- 首次碰到键鼠时开始计时
- 只要鼠标键盘有动作，就认为你在活跃
- 看视频、听音乐时键鼠半天不动，它会听系统声音，认为你还在活跃

## 插件与社区

插件仓库在 [catrace-plugin](https://github.com/lanxiuyun/catrace-plugin)：内置功能开箱即用，想装的插件从本地文件夹或压缩包安装，想关随时关。想自己动手写插件，协议与示例都在那边。

## 特别感谢

<table>
  <tbody>
    <tr>
      <td align="center" valign="top" width="14.28%">
        <a href="https://space.bilibili.com/67079745?spm_id_from=333.337.0.0"><img src="https://i0.hdslb.com/bfs/face/8a70069e1dc9ab89c1d688c2cefd3596864315ea.jpg@152w_152h_1c_1s.webp" width="100px;" alt="玄离199"/><br /><sub><b>玄离199</b></sub></a>
      </td>
      <td align="center" valign="top" width="14.28%">
        <a href="https://linux.do/"><img src="https://www.boltp.com/favicon/linux.do.png" width="100px;" alt="linux.do"/><br /><sub><b>linux.do</b></sub></a>
      </td>
      <td align="center" valign="top" width="14.28%">
        <a href="https://github.com/Romic77"><img src="https://avatars.githubusercontent.com/u/14304457?s=100&amp;v=4" width="100px;" alt="Romic77"/><br /><sub><b>Romic77</b></sub></a>
      </td>
      <td align="center" valign="top" width="14.28%">
        <a href="https://github.com/vladelaina"><img src="https://avatars.githubusercontent.com/u/182907634?s=100&amp;v=4" width="100px;" alt="vladelaina"/><br /><sub><b>vladelaina</b></sub></a>
      </td>
      <td align="center" valign="top" width="14.28%">
        <a href="https://github.com/MBriad"><img src="https://avatars.githubusercontent.com/u/179799720?s=100&amp;v=4" width="100px;" alt="MBriad"/><br /><sub><b>MBriad</b></sub></a>
      </td>
      <td align="center" valign="top" width="14.28%">
        <a href="https://github.com/YHQY-Dev"><img src="https://avatars.githubusercontent.com/u/147677145?s=100&amp;v=4" width="100px;" alt="YHQY-Dev"/><br /><sub><b>YHQY-Dev</b></sub></a>
      </td>
    </tr>
    <tr>
      <td align="center" valign="top" width="14.28%">
        <a href="https://github.com/yywangchn"><img src="https://avatars.githubusercontent.com/u/20510892?s=100&amp;v=4" width="100px;" alt="yywangchn"/><br /><sub><b>yywangchn</b></sub></a>
      </td>
      <td align="center" valign="top" width="14.28%">
        <a href="https://github.com/zai-org"><img src="https://avatars.githubusercontent.com/u/223098841?s=100&amp;v=4" width="100px;" alt="Z.ai"/><br /><sub><b>Z.ai</b></sub></a>
      </td>
    </tr>
  </tbody>
</table>

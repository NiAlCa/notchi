<p align="center"><img src="app/res/notchi.svg" width="96" alt=""></p>

<h1 align="center">Notchi</h1>

<p align="center"><b>Windows 上会动的刘海。</b><br>
音乐、计时器、任务、文件和电量，在屏幕顶部一眼就能看到。</p>

<p align="center">
<a href="https://github.com/NiAlCa/notchi/releases/latest"><img src="https://img.shields.io/github/v/release/NiAlCa/notchi?label=%E6%9C%80%E6%96%B0%E7%89%88%E6%9C%AC&color=ff8a3d" alt="最新版本"></a>
<a href="https://github.com/NiAlCa/notchi/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI 状态"></a>
<img src="https://img.shields.io/badge/Windows-10%20%7C%2011-7b5cff" alt="Windows 10 和 11">
<img src="https://img.shields.io/badge/x64%20%7C%20arm64-2fbeb4" alt="x64 和 arm64">
<a href="LICENSE"><img src="https://img.shields.io/badge/%E8%AE%B8%E5%8F%AF%E8%AF%81-MIT-lightgrey" alt="MIT 许可证"></a>
</p>

<p align="center"><a href="README.md">English</a> · <a href="README.es.md">Español</a> · <b>简体中文</b></p>

<p align="center"><img src=".github/readme/notchi-en.webp" width="780" alt="刘海从时钟展开，依次经过音乐、番茄钟、喝水、置物架和任务，再收起，并显示耳机已连接"></p>

收起时，它是一个带电量的小时钟。把指针移到上面就会展开，转动滚轮可以切换页面。有事情发生时，比如插上充电器，它会短暂提示一下，然后变回时钟。

- **轻巧。** 一个约 2 MB 的 Rust 程序，内部没有浏览器引擎。刘海收起且没有动画时，CPU 占用为 0%，内存约 10 MB。
- **注重隐私。** 除了查询歌词（而且只在你打开歌词时），没有任何数据离开你的电脑。
- **不挡事。** 它从不主动抢占键盘，在全屏游戏、视频和演示时也会自动隐藏。

## 安装

1. 打开 [**Rusty Files**](https://github.com/gelenmedya/rustyfiles) → **插件** → **Notchi** → **安装**。
2. 点击 **打开**。
3. 刘海会询问 **“随 Windows 启动？”**。选择是或否，之后随时可以更改。

Rusty Files 会负责保持更新；Notchi 不会自行更新。点击展开刘海上的齿轮，或在任务栏托盘中右键点击它的图标，即可打开设置。

<details>
<summary><b>不使用 Rusty Files</b></summary>

从[最新版本](https://github.com/NiAlCa/notchi/releases/latest)下载适合你电脑的压缩包（大多数用 `x64`，ARM 设备用 `arm64`），解压到你喜欢的文件夹，然后打开 `notchi.exe`。

- 程序没有代码签名，因此 Windows 在打开前可能会警告你。发布页附有 `SHA256SUMS.txt`，可用于校验下载的文件。
- 这样打开时，首次运行会自动开启**随 Windows 启动**。可在 设置 → 通用 中关闭。
- 更新由你自己负责：下载新的压缩包并替换文件即可。

</details>

## 功能一览

<table>
<tr>
<td width="50%"><img src=".github/readme/music-en.webp" alt="音乐页面：封面、标题、进度条和播放按钮"><br><b>音乐</b><br>封面、可点击的进度条、播放控制和音量。支持 Spotify、浏览器里的 YouTube，以及任何会出现在 Windows 媒体控件中的播放器。</td>
<td width="50%"><img src=".github/readme/lyrics-en.webp" alt="播放器旁的歌词，当前句高亮显示"><br><b>歌词</b><br>歌词与歌曲同步滚动。点击某一句即可跳转到那里。</td>
</tr>
<tr>
<td><img src=".github/readme/video-en.webp" alt="视频页面：宽幅缩略图和快进快退 10 秒按钮"><br><b>视频</b><br>完整的缩略图、快进和快退 10 秒的按钮，以及一个把视频窗口带到最前的按钮。</td>
<td><img src=".github/readme/pomodoro-en.webp" alt="番茄钟页面：圆环、倒计时、休息和专注"><br><b>番茄钟</b><br>专注和休息，时长可自行设置。一个阶段结束时会有声音，刘海也会短暂展开。</td>
</tr>
<tr>
<td><img src=".github/readme/shelf-en.webp" alt="置物架页面：一张图片、两个文档和一个文件夹"><br><b>置物架</b><br>把文件和文件夹拖到刘海上，之后可以从这里拖到任何地方。移除项目不会删除文件。</td>
<td><img src=".github/readme/clipboard-en.webp" alt="剪贴板页面：最近复制的文本，其中一条已置顶"><br><b>剪贴板</b><br>你最近复制的文本。点击即可再次复制，常用的可以置顶。密码管理器标记为私密的内容不会被保存。</td>
</tr>
<tr>
<td><img src=".github/readme/water-en.webp" alt="喝水页面：今日饮水量、喝水按钮和每小时图表"><br><b>喝水</b><br>今天的饮水量与目标对比、每小时图表，以及可选提醒。</td>
<td><img src=".github/readme/devices-en.webp" alt="设备页面：手柄、鼠标、耳机和键盘的电量"><br><b>设备</b><br>蓝牙耳机和鼠标、Xbox 手柄以及部分无线鼠标和键盘的电量。默认关闭，需要手动开启。</td>
</tr>
</table>

### 任务与日历

输入任务并按回车。打开日历可以查看整月，把任务拖到其他日期，并为它设置时间、备注、颜色列表或重复规则。

<p align="center"><img src=".github/readme/planner-en.webp" width="780" alt="日历：左侧是 12 月月历，右侧是当天的任务和无日期任务"></p>

### 提示一下，然后离开

耳机、充电器、低电量、任务到期、喝水、网络断开和恢复，还有音量、亮度、大写锁定和键盘语言的小提示。不需要的可以随时关掉。

<p align="center"><img src=".github/readme/notices-en.webp" width="830" alt="六种提示：耳机已连接、正在充电、鼠标电量低、任务到期、该喝水了和音量"></p>

### 离开电脑时

**Bolitas** 会接替时钟的位置：它会眨眼、东张西望、打盹，并在你回来时打招呼。

<p align="center"><img src=".github/readme/closed-en.webp" width="830" alt="收起的刘海：显示时间、Bolitas 醒着和 Bolitas 睡着"></p>

## 个性设置

五种样式，从纯黑到液态玻璃，还有一种会跟随 Rusty Files 自己的背景和强调色。你可以选择显示器、大小（80% 到 160%）、显示哪些页面以及它们的顺序，或者把收起的刘海缩成一条细线。所有更改都会立即生效。

<p align="center">
<picture>
<source media="(prefers-color-scheme: dark)" srcset=".github/readme/settings-dark-en.webp">
<img src=".github/readme/settings-light-en.webp" width="700" alt="设置的外观页面：五种样式和液态玻璃的滑块">
</picture>
</p>

<details>
<summary><b>全部设置</b></summary>

| 分组 | 可以更改的内容 |
| --- | --- |
| **通用** | 随 Windows 启动 · 悬停时打开（快、正常、慢）或点击打开 · 悬停时放大 · 右键点击的行为 · 语言 |
| **显示器** | 刘海显示在哪块屏幕，或跟随主显示器 · 刘海大小 |
| **外观** | 样式；玻璃样式还可以调整模糊、透明度、边缘、颜色和阴影 · 极简模式 · 日期和时间格式 · 在截图、屏幕共享和全屏时隐藏 |
| **页面** | 开启或关闭每个页面并调整顺序 · 关闭后保留剪贴板历史记录 |
| **通知和 HUD** | 充电器、耳机和网络 · 音量、亮度、大写锁定和键盘语言 |
| **设备** | 读取无线设备电量 · 在顶栏中显示 · 低电量提醒及其阈值 |
| **吉祥物** | 是否显示 Bolitas，以及多久后出现 |
| **音乐和视频** | 同步歌词 · 收起刘海上的均衡器和视频缩略图 |
| **番茄钟** | 预设或自定义时长和名称 · 哪些阶段自动开始 · 声音 |
| **喝水** | 每日目标和单次饮水量 · 提醒：从几点到几点、每隔多久 |
| **任务** | “时间到了”提醒，以及稍后提醒的等待时间 |

</details>

## 隐私

- Notchi 唯一的网络连接是访问 [LRCLIB](https://lrclib.net)，用于查询歌曲歌词（标题、艺术家、专辑和时长），并且只在你打开歌词时才会发生。
- 它从不请求管理员权限。
- 它从不记录你输入的内容。为了显示大写锁定和键盘语言，它会查看每个按键并原样放行；关闭这两项后，它完全不会查看键盘。
- 你的设置和数据保存在 `%APPDATA%\Notchi`。

## 常见问题

<details>
<summary><b>支持我的音乐播放器吗？</b></summary>

只要它出现在 Windows 自带的媒体控件中（快速设置里音量条上方的那个），就支持。
</details>

<details>
<summary><b>玻璃样式会更耗资源吗？</b></summary>

会。磨砂和液态需要复制刘海背后的内容，并让显卡保持工作：大约占用 75 MB 内存和一定的 CPU。经典、烟熏和浅色则很轻巧。
</details>

<details>
<summary><b>它挡住我要点的东西了。</b></summary>

右键点击刘海，把它缩成一条细线；在 设置 → 显示器 中调小尺寸；或者把它移到另一块屏幕。只有刘海本身会接收鼠标，周围的点击都会穿透过去。
</details>

<details>
<summary><b>如何卸载？</b></summary>

Rusty Files → 插件 → Notchi → 移除。你的设置仍留在 `%APPDATA%\Notchi`，如果不需要，删除该文件夹即可。
</details>

还有其他问题，或者遇到了故障？[提交 Issue](https://github.com/NiAlCa/notchi/issues)。

## 许可证

[MIT](LICENSE)。如果你在自己的项目中使用了 Notchi 的任何部分，必须保留其许可证声明，其中署名 **NiAlCa** 和 **Notchi** 并链接到本仓库。上方图片均由程序本身使用虚构数据绘制。

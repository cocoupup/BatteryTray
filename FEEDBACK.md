# 没有 GitHub 账号，怎么反馈

不用注册 GitHub 也能反馈。你把三份诊断文件发给我：
`scan_bt.txt`、`read.txt`、`probe_raw.txt`。
有这三份原始报文，我就能判断帧格式和电量偏移。

**一键入口：[腾讯文档收集表](https://docs.qq.com/form/page/DV0tycVFadE14ZXhK) · QQ 群 `1020635872`**

## 选一个渠道

| 渠道 | 适合你的情况 | 好处 | 注意 |
| --- | --- | --- | --- |
| 腾讯文档「收集表」 | 大多数用户 | 微信/QQ 打开就能填，可匿名，能直接上传三个 txt | 需要你填清设备型号和现在显示什么 |
| QQ 群 | 想追问、想远程确认 | 直接发 txt，能当场聊 | 消息会被刷走，发完最好再传一次收集表 |
| 酷安 / 贴吧 / B 站评论区 | 只是路过 | 曝光高，容易遇到同款设备用户 | 反馈容易散落，建议同时走收集表 |

推荐：**收集表提交，QQ 群找我追问**。

## 一、腾讯文档收集表（推荐）

我建好了收集表：<https://docs.qq.com/form/page/DV0tycVFadE14ZXhK>

你可以：

- 匿名填写，不用登录腾讯文档
- 不用先加好友
- 直接上传 `scan_bt.txt` / `read.txt` / `probe_raw.txt`
- 必填：设备型号、设备类型、连接方式、现在显示什么、诊断文件
- 选填：厂商驱动电量、联系方式

## 二、QQ 群

- **群号：`1020635872`**，QQ 搜索群号加入。
- 群公告里有三步命令和[收集表链接](https://docs.qq.com/form/page/DV0tycVFadE14ZXhK)。
- 直接把三个 txt 发到群里；群文件会过期，重要文件同时传一份到收集表，我会看。

## 三、你要做的三步

不想敲命令行：右键托盘图标 → **设置 → 设备检测**，一键生成合并诊断日志
（内容覆盖下面三份文件，另加版本与系统信息），完成后自动打开所在文件夹，
直接上传即可；上传入口用 **设置 → 反馈**。之后随时可用 **设置 → 打开诊断文件夹**
到数据目录里找之前生成的报告。

1. 下载 `BatteryTray.exe`，放到一个空文件夹。
2. 在文件夹地址栏输入 `cmd` 回车，依次运行：

   ```bat
   BatteryTray.exe --scan
   BatteryTray.exe --read
   BatteryTray.exe --probe
   ```

3. 把生成的 `scan_bt.txt`、`read.txt`、`probe_raw.txt` 上传到[收集表](https://docs.qq.com/form/page/DV0tycVFadE14ZXhK)，
   或直接发到 QQ 群 `1020635872`。

三个文件各自用来看什么：

- `scan_bt.txt`：接口、VID:PID、产品名和当前识别结果
- `read.txt`：现有协议能不能直接读到电量，含原始应答
- `probe_raw.txt`：认不出协议时最关键，逐个协议族发只读帧后的原始报文

## 四、隐私

可能被上传的诊断产物（全部为纯文本，除非另有说明）：

- 一键入口：`diag.txt`（命令行 `--diag`）或 `%LOCALAPPDATA%\BatteryTray\diag-<时间戳>.txt`（菜单「设置 → 设备检测」）
- 分项命令：`scan_bt.txt` / `scan.txt`（`--scan`）、`read.txt`（`--read`）、`probe_raw.txt`（`--probe`）、`feat.txt`（`--feat`）、`sniff.txt`（`--sniff`）、`bt.txt`（`--bt`）、`rules.txt`（`--rules`）
- 仅开发者 debug 构建（`cargo run -- ...`）才会生成、发布版没有对应入口的文件：`kbraw.txt`、`kbcmd.txt`、`kbfeat.txt`、`trace.txt`、`probe_debug.txt` 以及 `card_debug.bmp` / `card_1x.bmp` / `icon_debug.bmp` / `font_*.bmp` 调试图

隐私承诺：

- 发布版能生成的诊断产物只包含设备产品名、VID:PID、HID 接口描述、设备枚举与原始报文、规则内容，以及本地缓存（`devices.txt` 只有 `VID:PID|槽位|协议|子通道`，`last.txt` 只有电量/充电/时间戳）；**不包含**本机文件路径、用户名、GitHub 账号。`--rules` 只显示「exe 同目录 / 用户数据目录」位置标签，不显示完整路径；诊断日志同样不显示路径。
- 仅开发者 debug 构建才会生成的 `probe_debug.txt` 会列出 HID 设备接口路径（形如 `\\?\hid#vid_...`，系统设备路径，不含用户名），这属于开发调试产物，不要随反馈上传。
- `--feat` / 诊断日志的 feature 扫描只探测厂商私有页接口（`usage_page >= 0xFF00`），并跳过音频 / 摄像头 / 触摸等无关外设，不会读取标准 HID 页外设的 feature 数据。
- 蓝牙报告里会出现蓝牙设备名称，公开前先看一眼。
- 截图里如果有桌面文件名，先打码。
- 匿名提交的内容如果要转到 GitHub issue，我会先征得你同意再公开设备名和报文。

## 五、提交之后

1. 我会把反馈汇总到置顶 issue「设备适配请求汇总」。
2. 能直接写 `protocols.json` 的，我会回你一条规则，请你用自己的设备验证。
3. 需要改代码的，我会开 `device` + `protocol` issue，附脱敏后的报文。
4. 适配成功后我会回复版本号，请你更新到 Release 复测。

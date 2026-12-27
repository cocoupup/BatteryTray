<p align="center"><img src="docs/logo.png" width="120" alt="BatteryTray logo"></p>

# BatteryTray

**任务栏里的键鼠电量：两块电池，一眼看清。**

**下载：[最新版 BatteryTray.exe](https://github.com/cocoupup/BatteryTray/releases/latest)** · Windows 10 / 11 · 免安装 · 单文件

Windows 自带的电池图标只管笔记本，无线键盘和鼠标还剩多少电，系统从来不告诉你。  
这个小工具把两块电池放进托盘，鼠标移上去，电量立刻浮现。

![演示](docs/demo.gif)

![界面截图](docs/screenshot-2026-11-29.png)

## 特性

|          |                                   |
| -------- | --------------------------------- |
| **够小**   | 单文件约 375 KB，私有内存约 3 MB，工作集约 20 MB |
| **零依赖**  | 手写 Win32 FFI，不引任何第三方 crate        |
| **免驱动**  | 直接读接收器的 vendor HID 报表，不装驱动、不起服务   |
| **悬停即见** | 白色磨砂卡片，移开自动收起，不挡视线                |
| **充电识别** | 充电时电量条变琥珀色、中央显示闪电，卡片标注「充电中」 |
| **低电量提醒** | 键盘或鼠标电量降到 20% 时弹出一次系统通知            |
| **充满提醒** | 充电到 100% 时弹出一次系统通知，提示可以拔线          |
| **一键诊断** | 右键「设置 → 设备检测」生成诊断日志，反馈不用敲命令行 |
| **开机自启** | 写入 `HKCU\...\Run`，并清掉 Windows「启动应用」里的禁用标记；右键菜单可关 |
| **不联网**  | 没有网络代码，不写日志，纯本地读取                 |

## 快速开始

1. 到 [Releases](../../releases) 下载 `BatteryTray.exe`
2. 双击运行，托盘出现双电池图标
3. 鼠标移上去看电量

免安装、免解压，只有一个 exe。首次运行会写入开机自启项，可在右键菜单里关掉；移动 exe 后请在菜单里重设开机自启。

## 使用

- **悬停图标** — 弹出卡片，显示键盘和鼠标的电量
- **低电量提醒** — 任一设备降到 20% 时提醒一次；充电或回升到 25% 以上后复位
- **充满提醒** — 设备充电到 100% 时提醒一次；拔电后电量低于 100% 即复位，下次充满会再提醒
- **右键图标** — 立即刷新 / 开机自启 / 设置（设备检测 / 打开诊断文件夹 / 反馈 / 当前版本） / 退出
- 图标若被折叠进托盘的 `^` 里，拖出来固定即可

## 支持的设备

分两档：**实测** = 真机读到过电量；**未实测** = 协议已实现、型号来自参考项目的真机记录，
我手头没有同款硬件复测。卡片对两档一视同仁，只有这份名单分档。

| 设备 | 类型 | 接收器 VID:PID | 协议 | 状态 |
| --- | --- | --- | --- | --- |
| 前行者 X99 V2 | 键盘 | `3554:FA09` | Compx / AULA | 实测 |
| 阿斯盾 AUSDOM G04 | 鼠标 | `248A:FA02` / `FB01`（有线） | Telink | 实测 |
| 泰坦精英 F2 | 鼠标 | `249A:5C2F` | AJAZZ 249A | 实测 |
| CHERRY MX 3.0S Wireless | 键盘 | `046A:00EA` / `00E3` | CHERRY | 未实测 |
| 黑爵 AK820 MAX、AK980 V2 | 键盘 | `05AC:024F` / `0C45:FEFE` | SONiX | 未实测 |
| Attack Shark X98、黑爵 AK820 Max Plus | 键盘 | `1A2C:8FFF` / `A034` / `A036` | Semico | 未实测 |
| ATK V75X | 键盘 | `320F:5088` / `5055` | ATK V75X | 未实测 |
| ATK / VXE 星闪（NK NANO dongle） | 鼠标 | `373B:1216` | ATK 星闪 | 未实测 |
| MCHOSE L7 / M7 / A7 / K7、A5 V2 Ultra | 鼠标 | `5253:*` / `3837:100C` 等 | MCHOSE | 未实测 |
| YJX-CHIP 接收器鼠标（AJAZZ AJ139 V2 / MCHOSE G7 / Smailwolf RS7 等） | 鼠标 | `A8A5:2255` / `A8A4:2255`（有线） | YJX-CHIP | 实测 |
| 罗技全系（Unifying / Bolt / LIGHTSPEED / 有线 / 蓝牙） | 键盘鼠标 | `046D:*` | HID++ 1.0 / 2.0 | 未实测 |
| 雷蛇无线键鼠（PID 表 126 个键盘 + 鼠标） | 键盘鼠标 | `1532:*` | Razer | 未实测 |
| Attack Shark、黑爵、部分 MSI 的 2.4G 接收器 | 键盘 + 鼠标 | 81 个 VID:PID | 荣源双槽 | 未实测 |
| 任意设备（自己写规则） | 键盘鼠标 | 任意 | `protocols.json` | 看你的验证 |

### 协议族一览

| 协议 | 通道特征 | 查询帧 | 电量位置 |
| --- | --- | --- | --- |
| Compx / AULA | `FF02` / `FF04`，20 字节 | `13 4A …`（末字节 `0x55-sum`） | `byte[5]`，`byte[6]` 高四位充电 |
| Telink | `0001:0000`，33 字节 | `05 24 FA 48` | `byte[4..6]` 小端电压 |
| AJAZZ 249A | `0001:0000`，33 字节无编号报表 | `00 10` | `byte[13]`，`byte[12]` 充电、`byte[14]` 在线 |
| ATK 64B | `FF05`，64 字节 | `08 7D 72 02 00 01 07 01` | `72…07` 锚点 +6 |
| ATK 17B | `FF02`，17 字节 | `08 04 …` | `byte[6]` |
| ATK 星闪 | `FF05:0001`，64 字节 | `08 sum 72 02 00 01 07 01` | 应答 `byte[7]`，cmd `0x0F` 为充电 |
| ATK V75X | `FF1C:0092`，32 字节 | `04 seq 1A` | `byte[8]`，`byte[9]` 充电态 |
| SONiX | `FF60:0061`，33 字节 | `00 20 01 … sum` | `byte[4]` |
| Semico | `FF02:0002`，65 字节 | `00 AA 55 CC 33 0E` | `byte[6]`，`byte[7]` 在线态 |
| CHERRY | `FF1C:0092`，64 字节 | `04 crc 1A 03 00 00 55` | `byte[8]`，`byte[9]` 供电 |
| MCHOSE 鼠标 | `FF01:0001`，feature 65 | `12 F9`（载荷整段取反） | 取反后 `p[9]` |
| 雷蛇 | 91 字节 feature | class `07` id `80` | `args[1]` ×100/255 |
| 罗技 HID++ | `FF00:0001/0002` | 特性 `0x1004` → `0x1000` → `0x1001` | 见下 |
| 荣源双槽 | `FFFF:0002`，feature | `00 F7 00 …` | `[2]` 键盘、`[3]` 鼠标 |

### 识别链

识别不依赖写死的 VID/PID，五级判定，任何一级命中就绑定：

1. **声明式规则** — `protocols.json`（你的型号优先，可覆盖内置判断）
2. **罗技 HID++** — 按 VID 分组，一个接收器挂在序号 1..6 的多台设备逐个认领
3. **已知型号 / 雷蛇 PID 表 / 荣源接收器表** — 精确 `VID:PID` 或产品名关键字
4. **学习缓存** — `%LOCALAPPDATA%\BatteryTray\devices.txt`，上次的结论直接用
5. **协议探针** — 直接发只读电量帧，收到合法应答就认，结论写回缓存

未列出的型号不代表不能用：探针命中就会显示电量。反过来说，探针打不中的
（厂商通道只写不回、或走蓝牙但系统没缓存电量）读不到，属固件限制。

## 从源码构建

需要 Windows + Rust 稳定版（MSVC 工具链）：

```bash
cargo build --release
# 产物：target/release/BatteryTray.exe
```

`Cargo.lock` 里只有本包自己——没有任何依赖，编译不需要联网拉 crate。

## 工作原理

### 键盘：Compx / AULA 系

- vendor 集合：`0xFF02` / `0x0002`
- 输出报表：20 字节，报表 ID `0x13`，命令 `0x4A`
- 末尾校验：`(0x55 - sum(bytes[0..=18])) & 0xFF`
- 应答：`byte[5]` = 电量百分比，`byte[6]` 高半字节 = 是否充电
- 设备休眠时会丢包，需要在时间窗口内重发几次

### 鼠标：Telink 系

- vendor 集合 usage：`0001:0000`
- 输出报表：33 字节，报表 ID `0x05`
- 请求：`05 24 FA 48`
- 应答：`05 xx FA 48 lo hi charging`
- 电压：`mV = raw * 990 / 240`，按锂电曲线换算（4186→100%、3811→50%、3717→20%、3500→0%）。
  低端刻意保守：电压法在 3.7 V 附近本来就不准，宁可提前提示充电，也不要把「快没电」显示成一半。

### 蓝牙通道（兜底）

设备不走接收器、直接用蓝牙连时，私有 vendor 报表不存在。此时读系统缓存的设备属性：

- 枚举 `Bluetooth` 设备类，读 `DEVPKEY_Bluetooth_Battery`
- 只读，不配对、不改设备状态
- 20 秒缓存一次，避免频繁枚举设备树

### 诊断命令

| 命令 | 产物 | 用途 |
| --- | --- | --- |
| `BatteryTray.exe --diag` | `diag.txt` | 一键诊断：合并扫描、读数、探针、feature 扫描、被动监听等报告，另加版本与系统信息（右键菜单「设备检测」同款）；被动监听前会弹窗提示摇鼠标 / 敲键盘，自动化可加 `--no-prompt` |
| `BatteryTray.exe --read` | `read.txt` | 两个槽位各读一次，打印电量与原始应答，用来确认某型号到底通不通 |
| `BatteryTray.exe --scan` | `scan_bt.txt` | 列出全部 HID 接口（VID:PID / usage / 长度 / 产品名）＋识别结果＋内置型号表 |
| `BatteryTray.exe --probe` | `probe_raw.txt` | 对候选接口逐族发只读帧，输出原始应答，用来定位新协议；输入报表不足 8 字节的厂商接口不写帧，单列在后 |
| `BatteryTray.exe --feat` | `feat.txt` | feature 报表全 ID 扫描（只扫厂商私有页 `usage_page >= 0xFF00` 的接口，并跳过音频/摄像头/触摸等无关外设），输入报表太短、写不了命令的接口靠它拿数据 |
| `BatteryTray.exe --sniff` | `sniff.txt` | 并行被动监听厂商接口 6 秒（期间摇鼠标 / 敲键盘），看有没有主动推送的电量 |
| `BatteryTray.exe --bt` | `bt.txt` | 蓝牙设备电量＋SetupAPI 通道自检（区分「没有蓝牙设备」和「程序读不到」） |
| `BatteryTray.exe --rules` | `rules.txt` | 列出 `protocols.json` 的加载位置标签（exe 同目录 / 用户数据目录，不显示本机路径）与每条规则（加型号先看这个） |

> 诊断命令会直接访问 HID 设备：托盘程序或另一个诊断命令正在运行时请先退出/等它结束再执行，否则会提示并返回退出码 2（`--rules`、`--bt` 只读枚举，不受限制）。表中 8 条诊断命令（`--diag`、`--read`、`--scan`、`--probe`、`--feat`、`--sniff`、`--bt`、`--rules`）的产物写入失败时会报错并返回非零退出码。
>
> 隐私：上述诊断产物只包含设备产品名、VID:PID、HID 接口描述、原始报文与规则/缓存内容，**不含本机文件路径和用户名**；蓝牙报告会出现蓝牙设备名称，公开前先看一眼。诊断日志附带的缓存节也只含 `VID:PID|槽位|协议|子通道` 与电量/时间。仅 debug 构建的 `probe_debug.txt` 会列出 HID 设备接口路径（系统设备路径，不含用户名），属开发产物，不要随反馈上传。
>
> 调试入口：`--kbraw`、`--kbcmd`、`--kbfeat`、`--dump`、`--fonttest` 只在 debug 构建（`cargo run -- ...`）中提供，发布版遇到会提示并返回退出码 2。其中 `--kbcmd 0x05` 能向键盘发送任意命令字节，**不是只读入口**，仅用于自有设备的协议调试；debug 构建的 `trace.txt` / `probe_debug.txt` 写入 `%LOCALAPPDATA%\BatteryTray\`。

### 界面

不用任何 UI 框架，全部自绘：

- 圆角用 SDF 抗锯齿，文字走 GDI ClearType 渲染后换算成 alpha 蒙版，最后 `UpdateLayeredWindow` 贴到屏幕
- 卡片背景是抓屏 → 1/4 降采样 → 三次 box blur → 双线性上采样，再按 `(248,246,243)` 混合 80%，做出暖白磨砂感
- 托盘图标按 `SM_CXSMICON` 以 4 倍尺寸绘制再降采样，保证 16px 下边缘干净

## 适配新设备

三种方式，从「不改代码」到「写协议」。

### 1. `protocols.json` —— 加型号不重新编译

适合「发一包请求、电量在回复的某个字节」的协议，覆盖绝大多数国产 2.4G 键鼠。
程序启动时读两个位置，后读到的同型号规则覆盖前面的：

- exe 同目录的 `protocols.json`（源码运行时是项目根目录，仓库里有 `protocols.example.json`）
- `%LOCALAPPDATA%\BatteryTray\protocols.json`

```json
{
  "rules": [
    {
      "name": "某品牌 X1 键盘", "slot": "keyboard",
      "vid": "3554", "pid": "FA09", "usage_page": "FF02",
      "mode": "output", "report_length": 20,
      "request": "13 4A 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 00 55",
      "expect": {"0": "13"},
      "level_offset": 5, "charging_offset": 6, "charging_mask": 16,
      "verified": false
    }
  ]
}
```

| 字段 | 含义 |
| --- | --- |
| `vid` / `pid` | `vid` 必填（十六进制）；`pid` 省略 = 同 VID 全认 |
| `usage_page` | `--scan` 里看到的 page；省略 = 该型号的厂商私有接口都试 |
| `mode` | `output`（写 Output Report 等 Input 回复）/ `feature`（SetFeature 后 GetFeature） |
| `report_length` | 请求补齐长度，1..=512 的整数（feature 至少 2）；省略 = 20（output）/ 65（feature），且 `request` 不能比它长 |
| `request` | 请求报文，十六进制、空格分隔，第 0 字节是 Report ID |
| `expect` | 回复过滤 `{下标: 期望值}`，只认符合的那条（防止收到厂商软件的包） |
| `level_offset` | 电量字节下标，从 0 算起（0 是 Report ID；该接口的 Report ID 为 0 时没有 ID 字节，0 就是第一个数据字节） |
| `scale` / `level_max` | 电量 = 字节 × scale；超过 level_max 视为无效 |
| `charging_offset` / `charging_mask` | 充电位字节与位掩码 |
| `verified` | 是否实机验证过，只影响名单标注 |

生效条件：规则只对 `vid` 相同、且属于厂商私有接口（`usage_page >= 0xFF00` 或接口带 feature 通道）的设备生效；`output` 模式要求接口有输出报表、`feature` 模式要求有 feature 通道，请求帧长都不能超过对应报表长度。缺 `vid`、`report_length` 越界或接口不满足的规则不会加载/不会生效，`--rules` 和诊断日志会逐条列出原因。

改完 `BatteryTray.exe --rules` 确认被读到，再 `--read` 看读数。

### 2. 认得出、但名字显示成「键盘 / 鼠标」

把型号补进 `src/profiles.rs` 的 `PROFILES`：

```rust
Profile {
    name: "V75X",
    full: "ATK V75X 键盘",
    slot: Slot::Keyboard,
    proto: Proto::AtkV75,
    ids: &[(0x320F, 0x5088), (0x320F, 0x5055)],
    hints: &["v75x"],
    note: "协议按参考项目真机记录",
    verified: false,          // 真机读到过再改 true
}
```

### 3. 全新协议族

在 `Proto` 加变体 → 写 `read_xxx` → 在 `read()` 里接上 → 在 `probe()` 里加识别条件。
提 PR 时**附上 `--probe` 的 `probe_raw.txt` 原文**，否则没法判断偏移对不对。

诊断顺序：

```bash
BatteryTray.exe --scan     # 1. 看接口：VID:PID / page / 长度 / 产品名
BatteryTray.exe --read     # 2. 看现有协议能不能直接读（read.txt 含原始应答）
BatteryTray.exe --probe    # 3. 认不出：逐族发只读帧，看哪一族有应答
BatteryTray.exe --feat     # 4. feature 通道：全 Report ID 扫一遍
BatteryTray.exe --sniff    # 5. 被动监听（期间摇鼠标 / 敲键盘），看有没有主动推送的电量
```

## 参与共建

我一个人测试不过来，这个项目最缺的是「你手上的那只键鼠」：

- **读不到电量 / 型号不对**：按[设备适配模板](.github/ISSUE_TEMPLATE/device_report.yml)提交
  `scan_bt.txt` + `probe_raw.txt`，不用会写代码
- **想聊天 / 问配置**：去 [Discussions](https://github.com/cocoupup/BatteryTray/discussions)
  的「使用交流」；设备适配讨论在「设备适配」分类
- **没有 GitHub 账号**：[腾讯文档收集表](https://docs.qq.com/form/page/DV0tycVFadE14ZXhK)直接填，
  或加 QQ 群 `1020635872`；详见 [FEEDBACK.md](FEEDBACK.md)
- **会写 Rust**：协议族、深浅色主题、多设备槽位都在路线图里，先开 issue 认领
- **会写 `protocols.json`**：一条规则就能加一个型号，见上面「自己的型号不在列表里」
- **只是路过**：点个 Star，把 issue 转给用同款设备的人，也能让需要的人找到它

提交前看 [CONTRIBUTING.md](CONTRIBUTING.md)。

## 已知限制

- 只支持 Windows 10 / 11（蓝牙通道需要 1709 及以上）
- 结构上只有「一键盘一鼠标」两个槽位；同类多设备只取第一个，同一接收器上的
  第二只鼠标不会单独显示
- 罗技、雷蛇、荣源、SONiX、Semico、MCHOSE、CHERRY、ATK、AJAZZ 249A 这批协议按参考项目的
  真机记录实现，我手头没有同款硬件，**首次读数请用 `--read` 核对**，对不上就开 issue
- 雷蛇部分型号与厂商 Synapse 抢同一条 feature 通道，Synapse 开着时偶尔读不到
- 设备休眠时读不到，卡片沿用上次读数；探针失败后有 60 秒冷却再试
- `protocols.json` 只支持「一包请求、一包应答」，需要多步握手 / 校验链的协议仍要写代码

## 路线图

- [x] 键鼠型号适配（现在是五级：规则 → HID++ → 型号表 → 学习缓存 → 协议探针）
- [x] 蓝牙设备电量获取方案（DEVPKEY_Bluetooth_Battery）
- [x] 声明式协议表（protocols.json），加型号不用重新编译
- [x] 罗技 HID++ / 雷蛇 / 荣源双槽 / SONiX / Semico / CHERRY / MCHOSE / ATK / AJAZZ 249A 协议族
- [ ] 卡片跟随系统深浅色主题
- [ ] 支持 3 台以上设备
- [ ] 标准 HID 电量字段兜底（usage `0x06:0x20` / `0x85:0x65`）
- [ ] 雷柏 VT 系列的被动推送采集
- [x] 贡献指南、设备报告模板、PR 模板

## 协议来源与致谢

各厂商的电量协议都是私有的，帧格式来自公开逆向成果、厂商网页驱动与本项目实机抓包：

- **HID++ 1.0 / 2.0**：Logitech HID++ 规范草案、[Solaar](https://github.com/pwr-Solaar/Solaar)、
  [HeadsetControl](https://github.com/Sapd/HeadsetControl)
- **Razer**：[OpenRazer](https://github.com/openrazer/openrazer) 的 `razerkbd` / `razermouse` 驱动注释
- **SONiX / Semico / CHERRY / MCHOSE / ATK / 荣源 / AJAZZ 249A 等**：
  [Wireless-Device-Battery-Monitor-CN](https://github.com/fuyue521/Wireless-Device-Battery-Monitor-CN)
  各驱动文件头的协议说明（其上游为 krisgfx9/Wireless-Device-Battery-Monitor，GPLv3）
- 另参考：[HaloBattery](https://github.com/HeyOkay/HaloBattery)、
  [Device-Battery-Info](https://github.com/PyFlat/Device-Battery-Info)、
  [mchose-linux](https://github.com/alexfrih/mchose-linux)、
  [aj179-linux](https://github.com/Rockeyxx/aj179-linux)

驱动分层、声明式设备表、「未实测」标注这套思路也来自上面这些项目。
本项目的实现是独立写的 Rust 代码（手写 Win32 FFI、零第三方 crate），没有引入它们的源码；
协议描述若有出入，欢迎带着 `probe_raw.txt` 纠正。

## 贡献

Issue 和 PR 都欢迎。没有 GitHub 账号？[腾讯文档收集表](https://docs.qq.com/form/page/DV0tycVFadE14ZXhK)
或 QQ 群 `1020635872`。提 PR 前请确认 `cargo build --release` 能过，代码风格保持一致（无第三方依赖这条要守住）。

## License

[MIT](LICENSE)

---

如果这个小工具帮你省了一次"游戏打到一半断连"，点个 Star 就够了。

# BatteryTray

**任务栏里的键鼠电量：两块电池，一眼看清。**

Windows 自带的电池图标只管笔记本，无线键盘和鼠标还剩多少电，系统从来不告诉你。  
这个小工具把两块电池放进托盘，鼠标移上去，电量立刻浮现。

![演示](docs/demo.gif)

![界面截图](docs/screenshot.png)

## 特性

|          |                                   |
| -------- | --------------------------------- |
| **够小**   | 单文件 265 KB，私有内存 2.5 MB，工作集约 19 MB |
| **零依赖**  | 手写 Win32 FFI，不引任何第三方 crate        |
| **免驱动**  | 直接读接收器的 vendor HID 报表，不装驱动、不起服务   |
| **悬停即见** | 白色磨砂卡片，移开自动收起，不挡视线                |
| **充电识别** | 插线充电时电量条变琥珀色，并标注「充电」              |
| **开机自启** | 写入 `HKCU\...\Run`，右键菜单可关          |
| **不联网**  | 没有网络代码，不写日志，纯本地读取                 |

## 快速开始

1. 到 [Releases](../../releases) 下载 `BatteryTray.exe`
2. 双击运行，托盘出现双电池图标
3. 鼠标移上去看电量

免安装、免解压，只有一个 exe。首次运行会写入开机自启项，可在右键菜单里关掉。

## 使用

- **悬停图标** — 弹出卡片，显示键盘和鼠标的电量
- **右键图标** — 立即刷新 / 开机自启 / 退出
- 图标若被折叠进托盘的 `^` 里，拖出来固定即可

## 支持的设备

只有实机验证过读数的型号才列在这里：

| 设备 | 类型 | 接收器 VID:PID | 协议系 | 状态 |
| --- | --- | --- | --- | --- |
| 前行者 X99 V2 | 键盘 | `3554:FA09` | Compx / AULA | 实测通过 |
| 阿斯盾 AUSDOM G04 | 鼠标 | `248A:FA02` | Telink | 实测通过 |

识别不依赖写死的 VID/PID，走二级判定：

1. **型号表** — `src/profiles.rs` 里登记的精确 `VID:PID` 与产品名关键字
2. **协议探针** — 直接发只读电量帧，收到合法应答就认，结果写入
   `%LOCALAPPDATA%\BatteryTray\devices.txt`，下次启动直接命中

已实现的协议族：Compx/AULA（`13 4A`）、Telink（`05 24 FA 48`）、
ATK 私有（`0x08` / `FF05` 64 字节）。同方案的键鼠插上就能读，不需要重新编译。

未列出的型号不代表不能用：探针命中就会显示电量，只是没有逐个型号验证过。
反过来说，探针打不中的型号（例如松翰 Sonix 方案的磁轴键盘，厂商通道只写不回）
读不到电量，属固件限制，不是程序缺陷。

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
- 末尾校验：`(0x55 - sum(bytes[0..18])) & 0xFF`
- 应答：`byte[5]` = 电量百分比，`byte[6]` 高半字节 = 是否充电
- 设备休眠时会丢包，需要在时间窗口内重发几次

### 鼠标：Telink 系

- vendor 集合 usage：`0001:0000`
- 输出报表：33 字节，报表 ID `0x05`
- 请求：`05 24 FA 48`
- 应答：`05 xx FA 48 lo hi charging`
- 电压：`mV = raw * 990 / 240`，再按 10% 档位换算（4200→100%、3900→70% … 3200→20%）

### 蓝牙通道（兜底）

设备不走接收器、直接用蓝牙连时，私有 vendor 报表不存在。此时读系统缓存的设备属性：

- 枚举 `Bluetooth` 设备类，读 `DEVPKEY_Bluetooth_Battery`
- 只读，不配对、不改设备状态
- 20 秒缓存一次，避免频繁枚举设备树

### 诊断命令

| 命令 | 产物 | 用途 |
| --- | --- | --- |
| `BatteryTray.exe --read` | `read.txt` | 两个槽位各读一次，打印电量与原始应答，用来确认某型号到底通不通 |
| `BatteryTray.exe --scan` | `scan_bt.txt` | 列出全部 HID 接口（VID:PID / usage / 长度 / 产品名）＋识别结果＋内置型号表 |
| `BatteryTray.exe --probe` | `probe_raw.txt` | 对候选接口逐族发只读帧，输出原始应答，用来定位新协议 |
| `BatteryTray.exe --bt` | `bt.txt` | 蓝牙设备电量＋SetupAPI 通道自检（区分「没有蓝牙设备」和「程序读不到」） |
| `BatteryTray.exe --kbraw` | `kbraw.txt` | 连续读键盘应答，核对电量字段可信度 |
| `BatteryTray.exe --kbcmd 0x05` | `kbcmd.txt` | 向键盘发任意只读命令并打印应答 |

### 界面

不用任何 UI 框架，全部自绘：

- 圆角用 SDF 抗锯齿，文字走 GDI ClearType 渲染后换算成 alpha 蒙版，最后 `UpdateLayeredWindow` 贴到屏幕
- 卡片背景是抓屏 → 1/4 降采样 → 三次 box blur → 双线性上采样，再按 `(248,246,243)` 混合 80%，做出暖白磨砂感
- 托盘图标按 `SM_CXSMICON` 以 4 倍尺寸绘制再降采样，保证 16px 下边缘干净

## 适配新设备

三步，前两步不用改代码：

```bash
# 1. 插上接收器，看能不能自动认出来
BatteryTray.exe --scan      # 看 scan_bt.txt 的「识别结果」

# 2. 没认出来就抓报文
BatteryTray.exe --probe     # 看 probe_raw.txt 里哪一族有应答
```

3. 认出来了但名字显示成「键盘/鼠标」——把型号补进 `src/profiles.rs` 的 `PROFILES`：

```rust
Profile {
    name: "MINI60HE",
    full: "狼蛛 AULA MINI60HE 三模磁轴键盘",
    slot: Slot::Keyboard,
    proto: Proto::Compx,
    ids: &[],                       // 不知道就留空，靠产品名 + 探针
    hints: &["mini60", "aula", "狼蛛"],
    note: "同 Compx/AULA 协议系",
},
```

4. 探针也没应答 → 说明是新的协议族，在 `Proto` 里加变体并实现读函数
   （参考 `read_compx` / `read_telink`），提 PR 时**附上 `probe_raw.txt` 原文**。

设备枚举在 `src/hid.rs` 的 `enumerate()`，识别与协议在 `src/profiles.rs`，
刷新循环在 `main.rs` 的 `refresh_once()`。

## 已知限制

- 只支持 Windows 10 / 11（蓝牙通道需要 1709 及以上）
- 协议层实测的只有 X99 V2 与 G04；MINI60HE 与蜻蜓 A9 走的是同一套判定与探针，
  需要在实机上确认一次（`--scan` + `--probe`）
- 依赖接收器暴露 vendor 定义报表；只有蓝牙连接时才走系统电量属性
- 键盘休眠时首帧会丢，探针失败后有 60 秒冷却再重试
- 只做「一键盘一鼠标」两个槽位，同类型多设备只取第一个

## 路线图

- [x] 键鼠型号适配（型号表 + 产品名 + 协议探针三级识别）
- [x] 蓝牙设备电量获取方案（DEVPKEY_Bluetooth_Battery）
- [ ] 卡片跟随系统深浅色主题
- [ ] 支持 3 台以上设备

## 贡献

Issue 和 PR 都欢迎。提 PR 前请确认 `cargo build --release` 能过，代码风格保持一致（无第三方依赖这条要守住）。

## License

[MIT](LICENSE)

---

如果这个小工具帮你省了一次"游戏打到一半断连"，点个 Star 就够了。

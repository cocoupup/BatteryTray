# 参与共建 BatteryTray

这个项目只有两个槽位（一键盘一鼠标），但市面上的键鼠型号有几千个。
最有价值的贡献不是代码，是**你手上那只设备的报文**。

## 不用会写代码也能帮上忙

1. 下载 Release 里的 `BatteryTray.exe`，在 exe 旁边打开终端，依次运行：

   ```bat
   BatteryTray.exe --scan
   BatteryTray.exe --read
   BatteryTray.exe --probe
   ```

2. 把生成的 `scan_bt.txt`、`read.txt`、`probe_raw.txt` 拖进设备适配 issue。
3. 说明设备型号、连接方式（2.4G 接收器 / 蓝牙 / 有线）、厂商驱动显示的电量。

有这三份原始产物，别人才能判断帧格式和电量偏移；没有它们，只能猜。

会写 `protocols.json` 的话更好：一条「发一包、回一包」的规则就能加一个型号，
格式和示例见 README 的「自己的型号不在列表里」。

## 可以认领的方向

- **新设备适配**：按 issue 里的 `probe_raw.txt` 加 `Proto` 变体或型号档案
- **协议修正**：读数偏低/偏高、充电位不对、休眠后读不到
- **界面**：卡片跟随系统深浅色主题、高 DPI、更多设备槽位
- **工程**：启动耗时、内存、枚举稳定性、CI
- **文档**：README、使用说明、英文翻译

路线图里标了未完成项；想做什么先在 issue 里说一声「我来」，避免两个人同时改同一块。

## 本地开发

```bat
cargo test
cargo build --release
```

- 只支持 Windows 10 / 11，手写 Win32 FFI，**零第三方 crate**，不要为了几行代码加依赖。
- 提交前跑 `cargo test` 和 `cargo build --release --locked`；改协议再加一个针对回包布局的用例。
- 只发只读查询帧，不要引入会改设备配置（灯光、宏、DPI）的写入。
- 匹配周围代码风格；注释只写代码看不出的「为什么」。

## 提交 PR

1. 一个 PR 只做一件事，标题用 `fix:` / `feat:` / `docs:` 前缀。
2. 改识别或协议时，附上 `probe_raw.txt` / `read.txt`，并注明是否在真机上读到电量。
3. 在 PR 描述里写清楚：改了什么、怎么验证、影响哪些型号。
4. 新增型号把 `verified` 保持 `false`，除非你自己在真机上读到了正确电量。

## 发布版本

1. 更新 `Cargo.toml`、`Cargo.lock` 和 `CHANGELOG.md` 中的版本号。
2. 新建 `release-notes/vX.Y.Z.md`，写清楚本次版本的新增、修复、兼容性或已知限制。
3. 推送版本提交后创建同版本 tag，例如 `v1.3.4`。

发布说明不能依赖 GitHub 自动生成的 `Full Changelog`。缺少对应文件或文件为空时，
CI 会阻止 Release 发布。

## 许可

本项目是 MIT。提交的代码和协议描述默认按 MIT 发布；请只提交你有权公开的抓包与逆向结论，
不要贴厂商驱动源码或未公开的私有文档。

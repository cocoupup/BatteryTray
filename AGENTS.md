# AGENTS.md
## 项目一句话

BatteryTray：Windows 托盘里显示一把无线键盘和一只无线鼠标电量的单文件工具（Rust，手写 Win32 FFI），代码版本 1.3.9（未发版），已发布 v1.3.8。

## 硬约束

- 只支持 Windows 10 / 11（蓝牙通道需 1709+），不做其他平台。
- 零第三方 crate（`Cargo.lock` 只有本包）、单文件免安装：无安装器 / 后台服务 / 网络请求；FFI 手写在 `src/ffi.rs`。
- Rust edition 2021，稳定版工具链；无 `rust-toolchain` 文件，版本跟 CI 走。
- 覆盖正在运行的 `BatteryTray.exe` 前先退出托盘程序，Windows 会锁住 exe。
- 打版本 tag 前必须有非空的 `release-notes/vX.Y.Z.md`，否则 CI 在「检查发布说明」失败。

## 关键路径

- `src/main.rs` — 入口、托盘窗口、右键菜单、刷新线程、低电量提醒、悬浮卡片；`src/diag.rs` — 诊断日志（菜单与 `--diag` 共用）
- `src/profiles.rs` — 设备识别链与各厂商电量协议；`src/hid.rs` / `src/hidpp.rs` / `src/bt.rs` / `src/rules.rs` / `src/canvas.rs` / `src/ffi.rs`
- `.github/workflows/build.yml` — 构建、体积检查、tag 发布
- `%LOCALAPPDATA%\BatteryTray\` — 运行时数据（last.txt / devices.txt / diag-*.txt）

## 常用命令

```bash
cargo test --locked                        # CONTRIBUTING.md
cargo build --release --locked             # CONTRIBUTING.md、CI
target/release/BatteryTray.exe --diag      # README 诊断命令；端到端验收
```

## 禁区

- 不要全量 `cargo fmt`（仓库未统一格式，会重排无关文件）或 `cargo clean`（自启指向 exe 绝对路径）。
- 不要 `git push --all` / `--mirror`，不要改写已发布的 tag 与 Release。
- 不要引入网络请求或遥测，「不联网」是产品承诺。
- 删除、推送、发版之前先确认。

## 约定

- 回复与文档用中文；注释只写「为什么」，不写「做了什么」；匹配周围风格，只改相关区域。
- 改协议时补一条针对回包布局的单元测试（`src/profiles.rs` 的 tests）。
- 发版同步五处：`Cargo.toml`、`Cargo.lock`、`CHANGELOG.md`、`使用说明.txt` 顶部、新增发布说明。

## 文档索引

| 文件 | 什么时候看 |
| --- | --- |
| `docs/HANDOVER.md`（本地，已不入库） | 维护者必读，当前状态快照 |
| `README.md` | 使用说明、协议说明、诊断命令 |
| `CONTRIBUTING.md` / `FEEDBACK.md` | 提交与测试要求；反馈渠道与诊断文件隐私承诺 |
| `CHANGELOG.md` / `release-notes/` | 版本变更；每个 tag 的发布说明（CI 必需） |
| `HANDOVER.md`（根目录，未入库） | 早期详细说明，仅参考 |

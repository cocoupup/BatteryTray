# 没有 GitHub 账号，怎么反馈

不用注册 GitHub 也能反馈。目标只有一个：**拿到 `scan_bt.txt` / `read.txt` / `probe_raw.txt`**。
拿到这三份文件，任何人都能照着适配。

**一键入口：[腾讯文档收集表](https://docs.qq.com/form/page/DV0tycVFadE14ZXhK) · QQ 群 `1020635872`**

## 推荐组合

| 渠道 | 适合 | 优点 | 缺点 |
| --- | --- | --- | --- |
| 腾讯文档「收集表」 | 大多数普通用户 | 微信/QQ 打开就能填，可匿名，支持文件题，后台自动汇总 | 需要维护者定期看后台 |
| QQ 群 | 愿意多聊两句的用户 | 直接丢 txt，能追问、能远程确认 | 消息会刷走，需要人值守 |
| 酷安 / 贴吧 / B 站评论区 | 路人 | 曝光高，能带来同款设备用户 | 反馈散落，需要手动搬进 issue |

建议：**腾讯文档收集表做入口，QQ 群做深聊**。

## 一、腾讯文档收集表（已建好，推荐）

**填写入口：<https://docs.qq.com/form/page/DV0tycVFadE14ZXhK>**

已设置：

- 允许匿名填写，不用登录腾讯文档
- 所有人可填写（不要求先加好友）
- 文件题可直接上传 `scan_bt.txt` / `read.txt` / `probe_raw.txt`
- 必填：设备型号、设备类型、连接方式、现在显示什么、诊断文件
- 选填：厂商驱动电量、联系方式

维护方式：登录腾讯文档 → 打开「BatteryTray 设备反馈收集表」→ 「统计」看结果，
「编辑」改问题；不要打开「公开填写结果」。导出结果前先脱敏设备名与截图。

## 二、QQ 群

- **群号：`1020635872`**，QQ 搜索群号加入。
- 群公告固定三步命令和[收集表链接](https://docs.qq.com/form/page/DV0tycVFadE14ZXhK)。
- 把群文件里收到的 txt 转存到「群文件 → 长期保存」，否则会过期。

## 三、用户侧三步

1. 下载 `BatteryTray.exe`，放到一个空文件夹。
2. 在文件夹地址栏输入 `cmd` 回车，依次运行：

   ```bat
   BatteryTray.exe --scan
   BatteryTray.exe --read
   BatteryTray.exe --probe
   ```

3. 把生成的 `scan_bt.txt`、`read.txt`、`probe_raw.txt` 上传到[收集表](https://docs.qq.com/form/page/DV0tycVFadE14ZXhK)，
   或直接发到 QQ 群 `1020635872`。

## 四、隐私

- 这三个文件包含设备产品名、VID:PID、HID 接口描述和原始报文，**不包含**文件路径、用户名、GitHub 账号。
- 蓝牙报告里会出现蓝牙设备名称，建议用户先看一眼再公开。
- 收集表不要开「结果公开」；截图里如果有桌面文件名，提醒用户打码。
- 把匿名反馈转成 GitHub issue 前，先问一句能不能公开设备名和原始报文。

## 五、收到之后

1. 汇总到置顶 issue「设备适配请求汇总」。
2. 能直接写 `protocols.json` 的，回一条规则让用户自己验证。
3. 需要改代码的，开 `device` + `protocol` issue，附脱敏后的报文。
4. 适配成功后在原反馈下回复版本号，并请对方更新到 Release 复测。

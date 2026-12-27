# Windows 原生桌面版验证记录

对应[任务台账](../tasks/windows-desktop.md)。Windows 11 x64 构建 26300 与 WSL2 采用隔离工作树，以下各阶段分别记录实际覆盖范围。

## D01

2026-12-27，R08 原程序使用新用例在无主根 setup 返回 1。原版用例清空 PATH 后仍能识别已注册桌面包，改用不可运行的隔离入口验证探测失败。

| 条件 | 结果和证据 |
| --- | --- |
| 启动和兼容 | PASS。Windows MSVC 1.97，`cargo build --offline --locked -j 1` 与 `python -X utf8 tests/windows_setup.py target/debug/jmux.exe` 通过。覆盖无主根绑定回环端口、重复配置、环境覆盖、旧单根与附加根、无效值不落盘 |
| 权限和能力 | PASS。`cargo test --offline --locked -j 1 --bin jmux -- workspace::windows windows_contract windows_account_contract desktop_auto_policy desktop_fallback --test-threads=1` 9/9，覆盖未登录、非所有者、旧客户端 409、无历史授权及控制端探测。隔离请求显式使用测试 HTTPS Origin |
| 兼容回归 | PASS。Web 构建修订 `a6be5677` 与 R08 一致，Vite 有大分块提示。WSL2 Rust 1.99.1 格式与严格 Clippy 通过，67 项测试通过。Windows 有原有未使用代码警告。未修改日常桌面或真实代理 |

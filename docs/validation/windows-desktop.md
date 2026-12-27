# Windows 原生桌面版验证记录

对应[任务台账](../tasks/windows-desktop.md)。Windows 11 x64 构建 26300 与 WSL2 采用隔离工作树，以下各阶段分别记录实际覆盖范围。

## D01

2026-12-27，R08 原程序使用新用例在无主根 setup 返回 1。原版用例清空 PATH 后仍能识别已注册桌面包，改用不可运行的隔离入口验证探测失败。

| 条件 | 结果和证据 |
| --- | --- |
| 启动和兼容 | PASS。Windows MSVC 1.97，`cargo build --offline --locked -j 1` 与 `python -X utf8 tests/windows_setup.py target/debug/jmux.exe` 通过。覆盖无主根绑定回环端口、重复配置、环境覆盖、旧单根与附加根、无效值不落盘 |
| 权限和能力 | PASS。`cargo test --offline --locked -j 1 --bin jmux -- workspace::windows windows_contract windows_account_contract desktop_auto_policy desktop_fallback --test-threads=1` 9/9，覆盖未登录、非所有者、旧客户端 409、无历史授权及控制端探测。隔离请求显式使用测试 HTTPS Origin |
| 兼容回归 | PASS。Web 构建修订 `a6be5677` 与 R08 一致，Vite 有大分块提示。WSL2 Rust 1.99.1 格式与严格 Clippy 通过，67 项测试通过。Windows 有原有未使用代码警告。未修改日常桌面或真实代理 |

## D02

2026-12-27，Windows 原生 `cargo test --offline --locked -j 2 --bin jmux -- workspace::windows windows_account_contract windows_contract --test-threads=2` 通过 10/10（30.77 秒），格式和差异检查通过。

| 条件 | 结果与证据 |
| --- | --- |
| 慢盘不阻塞、替换拒绝 | PASS。`slow_disk_does_not_block_others` 在模拟 30 秒挂起期间从另一盘获得结果，旧响应不覆盖。`account_drives` 在真实临时目录重命名和同名重建后收到 409，伪造旧卷也收到 409 |
| 边界与兼容 | PASS。`windows_account_contract` 经鉴权路由列盘；授权根保持空。`account_drives` 覆盖盘根、中文、敏感目录、错误输入与受限拒绝，原分页和联接测试通过。`volume_policy_and_mapping_identity` 用模拟卷类型和不同映射目标核对身份 |

Windows 增量缓存完成时出现系统错误 5 提示，测试进程退出 0。实物 USB 和网络盘单列 D12，不以模拟结果替代。

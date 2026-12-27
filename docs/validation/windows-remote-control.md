# Windows 远程控制试用版 R02

2026-12-27。目标为已保存 SSH 工作区内的已有 Codex 会话。用户在手机上依次选择远程、工作区、会话，再显式接入控制。[启用和撤销](../DEVELOPMENT.md#试用远程控制)保留原启动命令。此单元不改变 P12、P15、P17、P20、P21 的验收结果。

## 实现和权限

- 普通浏览仍使用短连接。控制时在单独的 SSH 连接上保持 App Server 订阅，按所有者、工作区和会话区分连接。工作区必须同时列入浏览和控制范围。每个视图绑定设备与会话版本。
- 复用现有任务的事件接收、操作队列、版本和权限校验。远程只处理指定会话的文本、停止、审批与工具提问，不接收前端提供的 SSH 参数或本地文件路径。
- 写前核验项目映射、远端当前账号、线程、工作目录、轮次和视图。等待原端处理的问题在订阅后可能晚于接入回复送达。读取期间控制状态发生变化时，重新读快照，避免把问题补发误判成接入失败。发送和审批不自动重试。
- 控制页可见时约每 4 秒刷新。退出控制释放视图。连接丢失时旧视图失效，操作结果未知时保留草稿并等待用户核对。重新连接需再次主动接入。

## 自检

| 条件 | 结果 | 证据 |
| --- | --- | --- |
| 电脑先开始，手机接续 | 通过 | 官方 TUI 先发起一轮，手机经 Axum 路由追加并停止。独立 RPC 查到同一线程唯一原轮次为 interrupted |
| 电脑已在等待输入或审批 | 通过 | 手机迟加入后看到原请求。选项回复被模型桩接收一次，审批取消使原轮中断。关闭审批能力及重复回应均被拒绝 |
| 历史会话续写 | 通过 | 隔离服务重启后从 notLoaded 接回，保留原轮并完成新一轮。相同操作 ID 重放未增加轮次，复用 ID 改变内容返回 409 |
| 授权和失效 | 通过 | 只读授权无法接入，其他设备不能使用原视图，旧轮次、释放后的视图、撤销设备均被拒绝。全程未创建专用终端 |
| 手机浏览器 | 通过 | 模拟接口覆盖接入、追加、停止二次确认、审批选项、问答、慢网络下继续编辑、后台暂停、跨项目迟到回执、操作结果未知和过期版本 |
| 真实 SSH 写入及手机端到端 | BLOCKED | [R01](windows-remote.md) 已实测两台 SSH 主机的只读访问。R02 只在隔离端点派发操作。实际远端写入需明确可操作的测试会话与试用入口，未向现有配对设备追加授权 |

## 验证环境

- Windows 11 x64，Cargo 1.97.0。运行 `cargo test --offline --locked --bin jmux -- codex::remote windows_contract` 通过 5 项。另行运行 embedded_asset_contract、health_passes_full_middleware_stack、stale_build_cannot_save_preferences，通过 3 项。Windows Clippy 保留既有未使用导入和未使用代码等警告。
- 分别使用官方独立 CLI 和正在使用的桌面包内置 Codex 0.180.0-alpha.5.1，执行 `python -X utf8 tests/windows_remote_control.py --cli <对应程序>`。两套各通过 steer、questions、approval、stored 四项。测试使用临时 CODEX_HOME、本地模型桩和独立数据库，以官方本机代理替代 SSH，测试入口仅编入测试程序。
- WSL2 的独立源码副本执行 `npm ci --no-audit --no-fund && npm run build`，Vite 保留大分块提示。Web 修订为 `20b7e20f32627f8e00d52c0fdb94c6868df9c8c521ca3fb2e6d71a156c83f7e3`。运行 `node web/tests/<用例>.mjs` 通过 windows-remote-control、windows-remote、projects、windows-projects、windows-live-status、task-interactions、windows-task-terminal、codex-archive 八组。预览图来自中文示例数据。
- WSL2 的 `cargo fmt --check`、`cargo clippy --offline --locked --all-targets -- -D warnings`、`cargo test --offline --locked --bin jmux` 通过，67 项测试成功。仅使用待提交的实现和页面构建试用程序。

## 候选与限制

`cargo build --offline --release --locked` 生成 Windows x64 独立程序。压缩包标识 R02，程序沿用仓库版本 1.0.0。程序的 `version` 和 `codex-remote list` 已实际运行，后者列出 7 项。已逐项核对 19 个文件的 SHA-256、EXE 中的原始字节及 Web 修订，另核对压缩包 CRC 和解压后二进制摘要。

| 文件 | SHA-256 |
| --- | --- |
| jmux.exe | `f23d034832b095b63eb564df7d822fad2626163d1dc176a0b11d6bcb33933a61` |
| JMux-Windows-x64-remote-R02.zip | `5d713647c3c95ec900c7ab9dd2e945421bf7937ecc1f29192a449a26f417edbf` |

P21 保持 BLOCKED。执行 `python -X utf8 web/tests/binary.py <exe> candidate` 时，临时程序的 127.0.0.1 健康检查连接超时。未修改防火墙、现有试用实例或代理，未生成安装器。Windows 回环 HTTP、真实 SSH 写入和已配对手机操作仍需独立验证。

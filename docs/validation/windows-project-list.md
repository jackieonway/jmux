# Windows 项目列表 R03

2026-12-27。按用户提供的项目行示例调整 Codex 页。已授权的本地和远程工作区在未归档列表内展示，去掉来源切换和工作区下拉框。R01 的读取范围与 R02 的写入授权保持不变。配置见[开发文档](../DEVELOPMENT.md#windows-桌面远程项目)。

## 界面与行为

- 本地项目显示普通文件夹。远程文件夹右下角有地球角标，项目名右侧显示简短的桌面主机名。显示名缺失、与地址相同、包含路径或重复时用原有主机代号。颜色辅助识别，同色不表示同一主机。
- 远程项目存在时先显示折叠的项目行，点击展开。远程目录清单来自桌面配置，首次展开项目才发起该工作区的 SSH 会话查询。已加载的会话共用搜索、状态筛选和任务卡片。未加载的远程项目能按项目名和主机名查找。统计不包括未读取的会话。
- 控制页标题下保留项目名和主机标识，接入仍需主动点击。远程会话不会获得本地归档按钮。归档列表保留原本的本地范围。

## 验证

| 检查 | 结果 | 证据 |
| --- | --- | --- |
| 同名和切换 | 通过 | 两台远程主机与本地存在同名项目和相同会话 ID。延迟返回的旧会话未出现在新项目中，没有向本地发送远程操作 |
| 小屏和状态 | 通过 | 中英文 320 像素宽度、深色模式长名称、地球角标、主机筛选、运行中标记、收起、空列表、未连接、失败后重试 |
| 远程接续 | 通过 | 使用 Windows 桌面内置 Codex、隔离 HOME 和本地模型桩验证追加与停止、审批取消、回答问题和历史会话续写。使用本机代理代替 SSH |
| 真实远端写入、配对手机 | 未验证 | 本次未替换试用服务、操作现有远程会话或变更防火墙 |

独立源码副本从本次改动与 R02 提交构建，排除既有未提交工作。手机预览图为 393 × 852 CSS 像素下的模拟数据。

- 在 web 目录执行 `npm ci --no-audit --no-fund && npm run build`。TypeScript 和 Vite 通过，保留大分块提示。分别运行 `node web/tests/<名称>.mjs`。windows-remote、windows-remote-control、windows-projects、projects、windows-live-status、task-interactions、windows-task-terminal、codex-archive 八组通过。
- WSL2 执行 `cargo fmt --check`、`cargo clippy --locked --offline --all-targets -- -D warnings` 和 `cargo test --locked --offline --bin jmux`，67 项通过。
- Windows 11 原生执行 `cargo test --offline --locked --bin jmux -- codex::remote windows_contract embedded_asset_contract health_passes_full_middleware_stack`，8 项通过。另用 `python -X utf8 tests/windows_remote_control.py --cli <桌面内置程序>` 单独执行需要隔离环境的 4 个场景，全部通过。Windows 保留原有未用导入与未使用代码警告。

## Windows x64 试用包

`cargo build --release --offline --locked` 完成。实际执行 `jmux.exe codex-remote list` 读取 7 个项目，其中 6 个使用桌面主机显示名。版本命令仍为 1.0.0，试用包以 R03 区分。核对 19 个内嵌资源、Web 修订、ZIP CRC 与解压后的程序摘要通过。

| 内容 | SHA-256 |
| --- | --- |
| Web 修订 | `ca160725508d820abbf87d87760eab02cb7b67a276e04e5a1d7646b8936be36c` |
| jmux.exe | `d6315bd06427f1c6132b34ebbd89a3365cbb0e7deae705ebbe33b885d11e55c4` |
| JMux-Windows-x64-remote-R03.zip | `7b91b19aec4cdd6c15f7e8b1126917e3f53040b9592d3dc79a7c24c7e1863d7f` |

P21 保持 BLOCKED。执行 `python -X utf8 web/tests/binary.py target/release/jmux.exe candidate` 时临时程序的回环 HTTP 检查仍超时。进程内接口和资源校验不能替代真实网络与手机验收。未变更服务或生成安装器。

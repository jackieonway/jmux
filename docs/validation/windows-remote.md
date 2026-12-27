# Windows 桌面远程项目浏览

2026-12-27，R01。范围为 Codex 项目页的工作区选择、未归档会话列表、状态和最近对话文本。配置和撤销步骤见[开发文档](../DEVELOPMENT.md#windows-桌面远程项目)。

## Windows 11 实测

1. 仅解析当前 Windows 用户的桌面配置。7 个项目有不同的主机与目录组合。6 个项目对应两个由 Codex 管理的 SSH 连接，另一个项目没有匹配连接。未将配置里的线程标记计作会话。
2. 在实现前，使用 Windows 系统 SSH 对这两个目标的既有 App Server 执行只读握手和列表查询，分别抽查一条对话。项目目录与返回会话的 cwd 一致。一个连接需要登录 shell 才能找到 Codex。临时验证只打印汇总值。
3. 在待提交源码的隔离副本中，使用临时数据库、测试配对、进程内 Axum 路由和试验进程独立的工作区授权，调用实际 OpenSSH 和远程代理。按项目查询分别得到 2、75、4、16、6、1 条，均无下一页。共 104 条，其中 1 条运行中。两台主机抽查的历史分别返回 5、10 条文本。将第一台主机的会话标识交到第二台的工作区，返回 404。未配置连接的项目不可打开。一次复测发生连接失败，服务返回 503，后续隔离复测恢复。
4. 使用 `jmux codex-remote list` 确认 7 个项目均生成标识。未向试用实例写入授权，未修改桌面配置、SSH 信任、代理、防火墙或登录状态，未发送提示词或响应审批。临时实机测试不进入 CI。

## 验收与回归

| 条件 | 结果 | 证据 |
| --- | --- | --- |
| 先按来源再选工作区 | 通过 | 浏览器以中文、英文和 320 像素视口验证同名项目、筛选、空列表、失联与重试 |
| 不混用任务 | 通过 | 跨主机 404，快速往返切换及延迟返回均未复用旧卡片或消息。远程模式仅请求专属 GET 接口 |
| 配对与范围 | 通过 | 原生测试覆盖未登录、无配对、设备撤销、未授权目录、主机变更、缺少连接、多硬链、错误标识和写方法拒绝 |
| 本地兼容 | 通过 | 未开启能力时沿用原项目页。已复测浏览、归档、任务状态、会话终端与交互 |
| 手机实机及公网入口 | 未验证 | 本单元未切换已有试用程序，未对外开放远程工作区 |

- Windows 11 x64 原生 `cargo test --offline --locked --bin jmux -- codex::remote windows_contract` 通过 5 项。Windows 的 Clippy 检查完成，保留既有未用导入、未使用代码等警告。临时构建的增量缓存未能全部写入，不影响测试结果。
- 用待提交源码独立运行 `cd web && npm ci --no-audit --no-fund && npm run build`。Node 24.22.1，Web 修订 `d59b27f31ade2c17fb6ba044b6f5aa2a85461a63dfca320cf4415b61fab09a8c`。Vite 保留大于 500 kB 的分块提示。使用模拟接口分别运行 `node web/tests/<名称>.mjs`，通过 windows-remote、projects、windows-projects、codex-archive、windows-live-status、windows-task-terminal、task-interactions。
- WSL2 的 Cargo 1.99.1 执行 `cargo fmt --check`、`cargo clippy --offline --locked --all-targets -- -D warnings`、`cargo test --offline --locked --bin jmux` 通过，隔离副本 67 项测试通过。执行 `cargo build --release --offline --locked` 和 `python3 web/tests/binary.py target/release/jmux candidate`，19 项静态资源及负例通过。

## 限制

仅支持桌面保存的、显式批准的 Codex 管理型 SSH 项目。独立短连接复用远端运行中的服务，登录依赖 Windows 现有主机信任和可非交互使用的用户身份文件。桌面配置结构变化后需复核。项目标识绑定目标和目录，远程线程标识不能作为本地 UUID。查询限当前远端账号与精确目录，状态手动刷新。历史最多 20 轮、500 条、512 KiB 用户和助手文本。远程列表和对话不接入本机文件、终端、新建、发送、审批及归档。

# Windows Codex 线程终端与归档

2026-12-26，P07 在 `9a64814` 的隔离副本实现。Windows 11 x64 构建 26300，普通账号，MSVC，Rust / Cargo 1.97.0，原生 Codex 0.180.0。只使用临时用户目录、私有 CODEX_HOME、独立官方 App Server、合成线程及本机回环模型桩。未对用户已有的会话、数据库、归档或服务发送操作。

## 复验

在已构建 Web 的 Windows 副本根目录运行。离线方式需先备好 Cargo 缓存。原生控制台保持标准流直连，本次由 PowerShell `Start-Process -WindowStyle Hidden` 创建隔离控制台。

```powershell
cargo test --offline --locked --bin jmux windows_contract
cargo test --offline --locked --bin jmux legacy_commands_do_not_reach_handlers
python -X utf8 tests/windows_task_terminal.py
```

前两项各 1/1，检查未授权开关和旧协议。脚本检查两个测试入口确实列在原生测试程序中，分别启动干净的夹具。最终两项均退出 0。MSVC 测试构建有 20 条未使用项等警告，最后一轮 Cargo 提示增量缓存目录无法完成改名，编译和运行成功。

|步骤|实测结果|
|---|---|
|同目录区分|官方 TUI 建立第一条已保存线程，重启临时控制服务后 JMux 经正式路由新建第二条命名线程。使用两个真实 ConPTY 分别恢复，回放只含各自测试标记。已加载列表均含目标 UUID，各一轮，目录总数仍为两条线程。|
|复用与隔离|每个线程两次并发、再一次独立打开，得到同一终端 UUID。两个线程的终端不同。占用 2，普通列表为空。其他账号、错误根目录、旧视图和释放视图后原操作编号重放均拒绝。|
|归档操作|关闭两棵测试进程树，未归档删除返回 409。第二条线程先归档并恢复，再归档并确认删除。错误账号、旧视图、错误归档版本和未确认删除均被拒绝。最后已归档为空、活动目录仅第一条，名称索引中无目标记录。|
|重叠目录|初轮将工作区和 CODEX_HOME 设为同一路径时，上游删除报告共享冲突，归档文件消失而名称索引仍保留。延迟三秒仍复现。分离目录后通过。保留工作区逐级只读共享锁，在项目位于配置目录内时提前返回 409 CODEX_HOME_CONFLICT。独立负例确认归档目标仍在。|

浏览器使用 WSL2 Chromium 与合成响应，检查同名目录中的任务跳转、点击去重、错误线程拒绝、普通终端过滤、取消和确认删除，以及目录冲突和删除结果未确认时的提示。失败后仅刷新，不自动重发。以下命令在隔离副本通过，Rust 单测 65/65，Vite 提示较大资源分块。

```sh
(cd web && npm ci --no-audit --no-fund && npm run build)
for name in windows-task-terminal projects codex-archive terminal-entry windows-projects windows-tasks capabilities
do
    node "web/tests/$name.mjs" || exit 1
done
cargo fmt --check
cargo test --locked --bin jmux
cargo clippy --locked --all-targets -- -D warnings
```

## 集成复验

叠加 P10、P06 后的隔离副本再次运行前述 Web 构建、浏览器七组、Rust 格式、单测和严格 Clippy，追加 `prompts.mjs`、`task-interactions.mjs`，均通过。Web 修订 `6e37690a…`。Windows 11 重新编译原生测试程序，21 条未使用项等告警，`python -X utf8 tests/windows_task_terminal.py` 两例再次退出 0。同步到 `b32b7a0` 后逐文件核对 src、web/src 及两份 Python 驱动与此轮受测副本一致。

## 作用范围和回退

任务终端与归档分别依赖终端写、任务写，另需已授权工作区、当前设备和可核验的控制端点。撤销对应写入开关并按当前退出流程重启即可停用，无数据迁移。独立代理和服务重启接回另由 P17 验收。本阶段未验证 Windows 10、真实手机或用户的日常模型账号。

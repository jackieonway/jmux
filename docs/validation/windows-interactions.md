# Windows 交互验收 · P06

2026-12-26，Windows 11 26300，普通账号，Codex 0.180.0。使用临时 CODEX_HOME、私有控制端点、本机回环模型桩和临时数据库。未使用日常 Codex 会话。

## 复测

先在 web 目录执行 `npm ci --no-audit --no-fund` 和 `npm run build`。在仓库根目录用 Windows 原生 Python 执行 `python -X utf8 tests/windows_interactions.py`。可通过 `--cli` 指定官方 codex.exe。脚本复用 tests/windows_control.py，需有离线 Cargo 依赖和本机官方 CLI。

## 原生控制端

- 四种组合分别为任务写与审批均开启、全局只读、仅任务写、仅审批。每次从官方 TUI 完成首轮后，使用真实 Axum 路由与设备会话读取线程。
- 任务写开启时，分别创建、修改、暂停、继续和删除目标。逐次用原视图 GET goal 核对线程、文本、状态及删除后的 null。旧轮次变更返回 409。只读和仅审批时修改目标、启动审查均返回 403，目标保持为空。
- `/clear` 新建同目录空白线程并保留原线程。`/review` 返回原线程与新轮次 ID，重复相同 operationId 返回相同回执。按回执 ID 回读 thread/turns/list，仅该 ID 的一条记录完成。实测还出现另一条 interrupted 辅助轮次，故不能用总轮次数推断派发次数。

## 原生协议夹具

- 同一 Windows 测试进程内另建独立双工 WebSocket，使用真实路由、视图、授权及派发器，读取对端收到的协议帧。两视图并发答同一请求，分别得到 204 和 409。核对原请求 ID 101 同意、102 拒绝、104 单选加显式多选及文字答复各一次。103 已被另一端解决，过期令牌、错误轮次、额外字段、重复或非法选项和未经允许的数组均无派发。
- 助手消息问题由任务写授权。同轮旧题、替换题目及重复答复被拒绝。两视图并发仅收到一次原线程、原轮次的 turn/steer，且正文与答复一致。审批关闭仍可回复助手问题，任务写关闭仍可处理原请求，全局只读均拒绝。最终以有序读取确认没有多余帧。
- Codex 0.180.0 的 ToolRequestUserInputQuestion 模式没有 multiSelect 字段，只有协议夹具明确授权多选。真实控制端的验收范围为目标、清空新建和审查。审批和两类问题使用合成事件，没有向真实命令授予权限。

## WSL2 与浏览器

Rust 格式、严格 Clippy、65 项测试通过。Web 构建通过，运行 web/tests 下 prompts.mjs、task-interactions.mjs、windows-projects.mjs、windows-tasks.mjs，验证草稿保留、原请求轮次、异步问题令牌、Windows 独立授权、目标回执不符时保留编辑稿，以及项目、任务和能力开关回归。浏览器使用 Chromium 模拟触屏。

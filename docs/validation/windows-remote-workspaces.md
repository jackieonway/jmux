# Windows 远程项目、对话与目录验证

2026-12-27，起点 R03 `275aa8c`。范围见[方案](../plans/windows-remote-workspaces.md)和[台账](../tasks/windows-parity.md)。试用版沿用 `jmux start`、已配对设备和本地工作区配置，新增开关见[开发文档](../DEVELOPMENT.md#新建任务时选择目录)。

## 实际数据与界面

| 需求 | 复现及修复 | 已核验的范围 |
| --- | --- | --- |
| R07 项目缺失 | 桌面旧 JSON 中有 6 个可连接项目，当前 SQLite 有 7 个。改为只读查询当前全局配置，桌面尚未迁移时才用 JSON | 对照两台 Linux 的现有连接，只读查询时共 127 条未归档会话，其中 4 条运行。用户报告遗漏的项目当时有 23 条，其中 1 条运行。统计随任务状态变化 |
| R07 折叠项目 | R03 首次展开后才请求会话。新版进入列表时按主机查询，前台每 12 秒刷新，展示数量、运行和待处理标记 | 每个项目最多显示最近 100 条，截断显示加号。失联显示未知，空项目显示 0。验证同名隔离、重试和迟到响应 |
| R04 控制 | 可控制的会话自动接入，复用对话时间线、Markdown、底部输入和键盘辅助。失联保留输入及审批回答并允许重新核对 | 浏览器验证只读、发送、追加、中断、审批、提问、版本变化和设备撤销 |
| R05 状态 | Windows 按盘符独立列出容量 | Windows 11 枚举与状态结果均为 2 个盘符。浏览器覆盖无介质、慢盘、增加和移除 |
| R06 目录 | 新建 Codex 任务先选本地或远程。Windows 从盘符进入，授权盘根可直接选。Linux 支持主目录、上级及授权根 | 两台真实 Linux 的元数据、目录列表及根目录只读探测通过。远程 Windows 的盘符和目录交互使用浏览器模拟，缺少独立 Windows SSH 主机 |

## 验证方式

- 从独立源码副本构建，排除已有未提交改动。Web 执行 `npm ci --no-audit --no-fund` 和 `npm run build`，TypeScript 和 Vite 通过，保留大分块提示。
- 依次运行 `node web/tests/<名称>.mjs`。windows-remote、windows-remote-control、windows-remote-new、windows-workspaces、windows-tasks、windows-terminal、windows-files、windows-disks 八组通过。
- 合成数据预览位于本地交付目录 `target/x86_64-pc-windows-msvc/remote-control-R07/preview`。对照 393×852 的 remote-02-conversation 和 remote-05-projects、new-local-drives 和 new-remote-linux 的工作区面板以及 390×844 的 windows-disks。横屏和 320 宽状态页另有截图。截图不纳入 Git。
- 独立 R07 副本的 TypeScript、Vite、两组远程浏览器测试和 Windows 11 的 10 项原生测试通过。合入目录功能的独立副本另跑 Windows 原生 `codex::remote windows_disks windows_contract workspace::windows embedded_asset_contract`，16 项通过。覆盖只读路径脱敏、额外根另行授权、撤权和重叠目录去重。
- 通过 `python -X utf8 tests/windows_remote_control.py --cli <桌面内置程序>` 单独运行需要隔离的测试。官方 TUI 发起首轮，手机路由追加与中断、回答问题、处理审批、重启后接回历史会话四个场景均通过。历史场景还验证了子目录新建、旧目录拒绝、重复请求去重、列表回读和再次接入。使用本机代理、隔离 HOME 和本地模型桩。
- WSL2 的 `cargo fmt --check`、`cargo clippy --offline --locked --all-targets -- -D warnings`、`cargo test --offline --locked --bin jmux` 通过，67 项测试成功。Windows 构建保留平台原有的未使用导入和未使用代码警告。

## 临时手机验证

北京时间 2026-12-27，用户将截止时间延期至 22:00，并要求本次直接部署验证。R03 的原定监护在 15:26:36 到期，随后核实旧隧道与动态规则已撤销。旧实例仍在监听，确认无终端、无活动连接、控制台独占后，向该试用窗口发送正常关闭请求。保留 ChatGPT、桌面 App Server、独立的 WSL2 入口、原配对和历史。

15:31 启动同一源码的 Windows x64 试用构建，使用 dev 配置并关闭调试符号。核对原配对 1 条、当前桌面的 7 个项目指纹及两台 Linux 的独立根标识。按授权开放现有项目的浏览和控制、两台 Linux 的根目录及本机固定盘根，保留原工作区。新增授权仅在本次进程环境生效。临时规则仅允许指定程序、回环两端地址 127.0.0.1、TCP 17443。到期撤销代理和动态规则，正常退出时保留终端保护。

本机与 HTTPS 健康检查的启动标识一致。核对 19 项内嵌资源与 Web 修订，HTTPS 入口 HTML、脚本和样式与试用程序一致。未登录时能力、远程项目、汇总、目录、任务、WS 和 Shell 均返回 401。真实配对手机上的操作、现有远程任务写入、独立 Windows SSH 主机与四环境同版验收尚待验证，P21 保持 BLOCKED。

| 内容 | SHA-256 |
| --- | --- |
| Web 修订 | `2a019c9b8b4d0d3ef90ec64b9a90db05b7edc1ea4b6da8509700e1a7a5bf3e5c` |
| 手机试用 jmux-trial.exe | `359c6b2f184c98e6752ca5003ea0f18ea1ed9a5990ac8b52cc0c72da3cbef291` |
| 独立 release 候选 jmux.exe | `e453747d5c97d835caaee86835471661ed9a82e4b89a59bcd718f39db8f1cfa6` |

另运行 `cargo build --release --locked --offline`，本地试用构建参数为 LTO 关闭、优化等级 1、16 个代码生成单元。候选程序核对同一批 19 项资源通过，未切换正在使用的验证实例。

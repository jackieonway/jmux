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

## R08 远程对话

2026-12-27。按手机上同一时间的本地与远程运行中页面对照，R04 的精简控制页缺少模型、强度、目标和输入工具。新版可写远程会话共用本地 Conversation。浏览和写入仍由远端工作区、设备、当前视图及轮次约束。前台每 1.5 秒串行刷新，操作前等待已有刷新结束。结果未知只重新读取，禁止自动重发。

| 检查 | 结果 |
| --- | --- |
| Windows 11 原生 | 21 项通过。覆盖已有边界和路由、目录、链接、私有文件、文件大小、读后替换、预览及附件名。另有隔离场景单独执行 |
| Windows 11 官方 App Server + 隔离 HOME、临时工作区和模型桩 | 追加及中断、提问、审批、重启后历史续写四个场景通过。运行轮次验证目标新建、编辑、暂停、恢复、删除。另验模型与技能读取、无效模型拒绝、工作区预览、越界拒绝、普通附件发送、重复请求、空白会话接回和撤权 |
| 浏览器 | TypeScript、Vite 和十组回归通过。运行 windows-remote-parity、windows-remote、windows-remote-control、windows-remote-new、windows-tasks、windows-workspaces、windows-files、task-interactions、windows-task-terminal 和 codex-archive。覆盖历史翻页、命令与思考摘要、模型和强度选择、目标、图片、文件引用、技能、审批、失败后禁止误发本机 |
| WSL2 | 格式、严格 Clippy 和 67 项 Rust 测试通过 |
| 合成截图 | 本地 `target/x86_64-pc-windows-msvc/remote-control-R08/preview` 下 remote-parity-01-chat 至 07-approval，人工对照了运行中底栏、时间线和文件预览 |

空闲会话设置目标可能触发新轮次。测试观察到立即使用上一轮凭据暂停会收到 409，保留过期校验。新建空白会话可能尚未进入账号索引，仅限本连接刚创建的线程，核对标识、目录、创建时间、模型提供方和状态，进入索引后不再使用临时依据。

远程文件只在当前工作目录内逐段检查。远程协议无法提供本地的句柄锁、硬链接计数或 ACL 证据，仍有并发替换风险。图片内联发送，普通附件成功后保留在远端随机子目录。老版协议缺少必要元数据时限制预览。独立远程终端、归档、下载和工作区外的文件不在本次授权中。真实现有任务的写入、不同版本的远程服务与真实手机对照仍待验证。未代答或修改任何用户任务。

15:58 沿用原地址和配对切换 R08。已核实旧实例正常退出，共享桌面服务保持运行，原 7 个远程项目的连接指纹不变。19 项内嵌资源、启动标识、HTTPS 脚本与样式一致。未登录的能力、模型、目标、统计、目录、任务、WS 和 Shell 均返回 401。沿用原程序路径及单端口回环动态规则，截止时间保持北京时间 22:00。回退需先确认试用实例空闲并正常退出，恢复上版程序与原授权，未获新授权不得在截止后重开。

| 内容 | SHA-256 |
| --- | --- |
| Web 修订 | `a6be56777e792c74135fda20c67c7f4b1f81a1c224f4e3dc8586b668b2035f27` |
| Windows x64 R08 试用 jmux.exe | `5d003e01ae23441e11c84a4dd68c35a8b7e6fa1044c78926fd77d5d681be0cca` |

## R09 会话工作区盘符

2026-12-27，R08 `3860926` 基线。手机截图中工作区面板的上箭头在当前会话目录已禁用。修复后初始位置不变，点路径逐级返回，到盘根继续点可选盘符。部分授权先列允许的目录，未授权不可进入。

- Codex 和 Claude 文件请求继续传原会话目录 `expectedRoot`。切盘的列表和预览另传 `browseRootId`，按主机与配置的根标识核验。Windows 本机持有根目录句柄并复核身份。远程 Windows 只使用同一连接中另行授权的根。新增浏览范围不会扩大下载权限。
- 390×844 浏览器回归覆盖两级返回、盘根、跨盘预览与插入、部分授权、不可用盘、重新打开、旧服务及关闭文件权限。远端 Windows 模拟另测跨盘预览和插入，未走本机接口。windows-files、windows-remote-new、windows-remote-parity、windows-workspaces、windows-tasks 五组通过。合成截图保留在本地 `target/x86_64-pc-windows-msvc/remote-control-R09/preview`。
- Windows 11 原生 20 项通过。多工作区测试覆盖盘根枚举、切换授权、过期目录、越界、无效根标识和目录外环境文件拒绝。另在临时 HOME 和本地模型桩下运行桌面内置 Codex 的 stored 场景，核对根列表、错误标识拒绝、正确标识预览和原会话接续。使用本机代理模拟远程传输。
- WSL2 格式、严格 Clippy 和 67 项测试通过。Windows x64 试用程序采用 release 配置，关闭 LTO，优化等级 0，16 个代码生成单元。保留 Windows 既有未使用项及 Vite 分块告警。核对 19 项内嵌资源，Web 修订 `2bc1cbfa38c4de6a5f4bbb7867165df2fc92796b94c73ef9dcca9e5bcb70446a`，程序 SHA-256 为 `1c2c11b628677fb17658456e8f0e0217c9947d2f438775c19500d48eb169e1c4`。配对手机实际点按和独立远程 Windows 主机仍待核验。

16:40:22 在 Windows 上正常切换到本次程序。旧版已退出，桌面服务、原配对和授权范围保持不变。16:50 检查时 Windows 管理员确认仍未完成，程序监听回环端口，手机 HTTPS 入口尚未恢复。入口监护只在指定程序、入站规则、监听地址和内嵌页面摘要符合本次配置后启动临时代理。原截止时间为北京时间 22:00。该项属于 P21，不能据此认定手机通过。

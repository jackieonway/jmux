# Windows 配额与采集设置验证

2026-12-26，独立副本基于 `d87d4bb`。本阶段原生测试使用 Windows 11 x64 26300、普通用户、Rust 1.97.0、Codex CLI 0.180.0。测试目录、CLI 配置、数据库和配额样本均独立，未使用日常登录态，未调整防火墙。

## 数据与权限边界

- 当前 JMux 实例所有者通过 `GET /api/jmux/status` 查看两类窗口。其他账号保留自身容量和系统资源，不能读取或修改本机配额。Claude 采集更新沿用偏好授权、全局只读、设备版本、来源、启动标识、资源修订和操作标识检查。
- Codex 使用已核验的当前用户 App Server，调用 `account/rateLimits/read` 并省略重置额度明细，最多等待 3 秒。Windows 官方客户端的 `app-server generate-json-schema` 确认 `rateLimits.primary/secondary`、`windowDurationMins`、`usedPercent` 及 `resetsAt` 字段。服务不返回账号 ID、原始错误、模型或上游负载。无登录态、无端点、格式异常、上游未提供窗口分别显示对应状态。
- 仅在用户确认启用时创建或更新 `CLAUDE_CONFIG_DIR/settings.json`，未指定时使用 CLI 用户主目录下的 `.claude/settings.json`。已有自定义 `statusLine` 时保留设置并提示用户检查。配置目录、文件和私有运行目录都要通过本地路径、身份与 ACL 核验。
- 本机 `jmux.exe --claude-quota` 内部入口从标准输入提取五小时和七天的数值、重置时间，保存采集时刻及异常标记。每次最多读取 1 MiB。采集入口不加载服务配置或数据库。CLI 传入的目录、转录路径和其他字段不会写入配额数据。
- 仅在私有数据目录保存 `claude-quota-owner.json`、`claude-quota-<代次>.json` 和空的 `claude-quota.lock`。接入前必须无其他状态栏，回退记录仅保留安装项、配置目录身份及原文件存在性，不复制完整用户配置。未发生外部编辑时按字节恢复原文件，原本无文件且未添加其他设置时删除本次新建文件。

## 验证

在独立 Windows 工作目录先构建 Web，再运行以下命令。最后的 Python 夹具只在新建的临时 CODEX_HOME 启动官方 App Server，限制代理、模型地址为本机回环并在结束时回收。

```powershell
cargo build --offline --locked -j 4
$env:JMUX_TEST_QUOTA_EXE = (Resolve-Path target/debug/jmux.exe).Path
cargo test --offline --locked --bin jmux -- windows_quota windows_contract workspace::windows
python -X utf8 tests/windows_quota.py
```

| 覆盖项 | 结果 |
| --- | --- |
| 原生接口和文件 | 6 项通过，1 项隔离端点测试另跑。覆盖缺授权、其他账号、偏好禁用、全局只读、旧页面、重复操作标识、重复启停、中文空格路径、错误 JSON、硬链接、配置冲突、外部编辑和带 BOM 原文件恢复。 |
| 原生采集入口 | 在临时目录中模拟已安装程序更换路径，真实调试二进制处理合成标准输入，写出限定字段，拒绝失效代次。路径变化需显式确认。 |
| 当前用户 Codex 官方控制端点 | 独立测试 1/1 通过。未登录响应识别为 `unauthorized`，不返回额度。有效用量与过期、重置、缺失、异常和耗尽使用官方结构的合成数据验证。 |
| 浏览器 | Node 24.22.1 下 `npm ci --no-audit --no-fund`、`npm run build` 通过。逐项运行 `node web/tests/` 下的 `windows-quota.mjs`、`windows-terminal.mjs`、`status.mjs`、`capabilities.mjs`、`notifications.mjs` 通过。首次双击确认会重复后退，已加入同步锁并复测。 |
| WSL2 | Web 修订 `8e99005f0c1f6faf2a0a2bf020a829edaac42d3a8bf7fea03708efd062381656`。Cargo 1.99.1 的 `cargo fmt --check`、`cargo clippy --locked --offline --all-targets -- -D warnings`、`cargo test --offline --locked --bin jmux` 65/65、`cargo build --locked --offline` 和 `python3 web/tests/binary.py target/debug/jmux candidate` 的 19 项资源及负例均通过。 |

首轮替换文件遇系统错误 32，现仅对配额文件所在目录保留写共享，继续禁止共享删除。原有浏览和启动目录的共享模式保持不变。首次官方端点测试将未登录错误归作来源异常，补充识别实际返回的认证提示后复测通过。仍有原生未使用和不可达代码告警及 Vite 大分块提示。

整合至 P05 后复测发现控制端隐藏了认证错误原文，现于脱敏前生成固定错误码，保留路径保密措施。新增脱敏断言后 Windows 7 项及独立未登录测试 1 项通过。浏览器复测 windows-quota、status、capabilities、windows-tasks、windows-projects 及 WSL2 65 项、嵌入资源 19 项通过。另以 Claude 2.1.358 试跑，隔离账号在 15 秒内未完成首次启动，未观察到 CLI 自动触发。上表原生采集结论仅涵盖实际二进制处理合成输入。登录后的真实用量与自动触发留待 P21。

## 关闭、升级与回退

升级后若程序位置改变，请从设置中确认修复采集路径。切换 CLI 配置目录、实例数据目录、卸载或退回旧程序前先停用采集并确认状态栏已恢复。用户后续替换的状态栏不会被回写。配置目录身份不匹配、无法验证或记录损坏时须先核实原目录和状态栏，保留用户修改。没有新增服务环境变量、表或数据迁移。

补充验证用原生 ConPTY 启动 2.1.358 的隔离 CLI。临时配置目录继承权限过宽时拒绝接入，单独限制新建测试目录权限后通过配置检查。15 秒内未观察到 CLI 就绪和自动采集，保留为待验。本轮未使用真实付费账号读取配额，也未在日常 Claude 进程启用状态栏。实际付费额度、原生 CLI 自动触发、手机展示、升级安装和四环境同版交付仍由 P21 单列。

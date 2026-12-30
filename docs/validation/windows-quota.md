# Windows 配额与采集设置验证

## 手动刷新和 WSL 采样

手动刷新请求带 `refreshQuota=1`。在隔离控制端测试中，即使本地记录未过期，也要核对实时查询失败原因和原始采样时间。实时响应优先读取 Codex 主额度池，忽略其他池。浏览器回归检查独立的 Windows、WSL 卡片和只提供单个窗口的发行版。

安装版仅检查已授权且运行中的 WSL。固定脚本只读默认用户最近 21 天内最多 12 个会话的末尾各 2 MiB，跳过符号链接、硬链接和其他用户的文件。各发行版使用最新事件，不用旧记录补齐窗口。WSL 采样与 Windows 查询并行，各限 3 秒。

## Q 版采样和窗口重置

Windows 在本地事件超过 15 分钟、时间超前超过 1 分钟或任一窗口到达重置时间时，会在同一 3 秒预算内查询控制端。成功时显示实时窗口。失败时保留原采样时间和诊断原因。未重置的旧数据标注「上次已用」，不计算剩余量、不触发告警。已重置窗口隐藏上周期用量，等待新周期数据。Claude 仍通过状态栏采集。

在 `tests/windows_quota.py` 的两种隔离环境下，分别检查空目录、当前事件和 16 分钟前的事件。当前事件只走本地读取，旧事件应附带控制端返回的未登录或服务商诊断。浏览器回归使用 `node web/tests/windows-quota.mjs` 和 `node web/tests/status.mjs`。

## L 版对齐 windows-parity · 2026-12-29

以 `feature/windows-parity` 的 `c75ec4c` 为准，取代 K 版的实时优先顺序。实例所有者访问状态页时，先按控制端的 `CODEX_HOME` 查本地记录，取最新额度事件，不按 `limit_id` 丢弃窗口。没有可用窗口时查询官方 `rateLimits`，最后才诊断账号。接口返回的数据保留来源标记，本地重置时间兼容秒和毫秒。网页继续区分窗口周期和剩余时间。

验证使用隔离的官方 App Server。默认服务未登录和自定义服务不需要登录两种环境都先验证空目录的诊断，再在同一目录加入本地模拟记录，核对 5 小时与 7 天的百分比和来源。不使用日常登录态。

Windows x64 原生定向测试 7 项通过。使用 release 测试程序调用 `tests/windows_quota.py` 的两种隔离环境，空目录和有记录各执行一次，共 4 次通过。浏览器 320 像素宽度下，本地样本分别展示已用 23.5% 和 57.0%，剩余 76.5% 和 43.0%，两个重置时间分别属于当天和次日。WSL2 格式、严格 Clippy、70 项 Rust 测试与两组状态页浏览器测试通过。以上均为测试数据，未核验真实用量。

## K 版 Codex 窗口复验 · 2026-12-29

本节更新下方历史验证中的查询顺序。原先 Windows 优先采用最近一次本地事件，实时配额变化可能被旧记录掩盖。浏览器又把距重置的剩余时间用作标题，百分比没有标明是已用还是剩余。

- 官方 0.180.0 在隔离环境生成的协议包含 `rateLimitsByLimitId` 和兼容 `rateLimits`。Windows 先读取当前账号的 Codex 主额度池，保留官方窗口长度、已用比例与重置时间。只在实时来源离线、超时、响应异常或不支持此接口时回退本地，不借用其他模型或代码审查的额度。无登录、访问被拒、无法确认控制端点身份时保留诊断信息。
- 页面标出来源和采样时间，按返回的窗口分钟数生成标题。已用和剩余分别显示，以服务器时钟计算倒计时，重置时刻使用浏览器本地时区。样本超过 15 分钟或窗口已过期时隐藏比例。进度条对应已用比例。
- `web/tests/status.mjs`、`web/tests/windows-quota.mjs` 覆盖 5 小时和 7 天、手机时钟偏差、重置边界、采样过期、限流、窄屏和英文。Windows 原生测试覆盖多额度池、旧协议、毫秒和秒转换、脱敏、本机记录回退与控制端未登录场景。测试数据来自隔离环境，未使用真实账户数值。

## 首轮验证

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

## 额度诊断复验

Windows 11 和官方 Codex 0.180.0 的两个全新测试目录均在额度接口收到认证错误。服务在此类错误后调用同一已验证控制端的 `account/read`，使用 `refreshToken: false`，两次读取共用三秒超时。只区分账号类型和认证要求，不向前端发送账号资料。正常额度响应不额外读取账号。

- 默认服务要求 OpenAI 登录，空账号显示“需要登录 Codex”。自定义服务无需 OpenAI 登录，空账号显示“请在服务商后台查看额度”。API 密钥及其他受支持的外部账号类型由服务商提供用量。以上状态不显示进度和百分比。
- 查询被拒绝、身份校验失败、控制端点归属不可信、离线、超时、未提供窗口与数据异常分别显示处理提示。未读取第三方服务用量，不自动登录或修改账号。
- `python -X utf8 tests/windows_quota.py` 自动建立并清理两个隔离环境，Windows 11 两项通过。另运行 `cargo test --offline --locked --bin jmux -- windows_quota::tests::codex_windows_filter_private_fields windows_quota::tests::account_diagnosis_is_redacted redacted_quota_error`，三项通过。WSL2 格式、严格 Clippy、Rust 67 项、Web 构建以及 windows-quota、status、capabilities 浏览器回归通过，包含 320 像素宽度和中英文文案。

## Windows 本地额度与 Linux 对齐

Windows 首先读取当前 Codex 控制端对应的 `CODEX_HOME/sessions`，与 Linux 共用最近一次 `token_count.rate_limits` 的解析、采集时间、重置、过期及耗尽判定。只展示窗口字段。若最新记录无可用窗口，继续查询官方额度接口，认证错误才执行上节的只读账号诊断。历史记录不覆盖最新的空额度事件。整个查询共享三秒预算。

- 逐级固定本地目录，拒绝重解析点、硬链接、跨用户会话、非日期目录和不符合 Codex 文件名格式的记录。若 CODEX_HOME 本身不归当前用户，必须再核验同根控制目录及 AF_UNIX 端点的用户身份和私有 ACL。sessions、下级日期目录及每个文件仍须归当前用户所有。只检查最多 21 个日期目录、12 个文件及每个文件末尾 2 MiB，另设 96 个目录句柄、8192 个目录项及两个并发读取上限。
- Windows 11 原生 `cargo test --offline --locked --bin jmux -- windows_rollout_contract rollout_windows_only_and_latest_record codex_windows_filter_private_fields account_diagnosis_is_redacted redacted_quota_error` 五项通过。包括私有字段过滤、无端点读取、拒绝硬链接、目录联接、错误文件名及尾部上限。首次联接夹具使用混合斜杠导致 mklink 失败，改用本机分隔符后通过。独立 `python -X utf8 tests/windows_quota.py` 两种无本地记录的账号诊断通过。WSL2 格式、严格 Clippy、68 项 Rust 测试通过。
- 经授权在本机执行 `windows_quota::rollout::tests::local_windows_metadata` 的只读核验，近期记录含 token_count、可读 rate_limits，且最新事件存在可用窗口。未输出原文、用量数值、用户标识或路径。该忽略测试需显式设置 `JMUX_TEST_LOCAL_QUOTA_METADATA=1`，普通测试无需使用真实目录。

# Windows 独立终端宿主验证

2026-12-26，Windows 11 x64 构建 26300，普通账号，MSVC x64，Rust 与 Cargo 1.97.0，Node 24.22.1。使用隔离目录、合成的 npm CLI 与子进程。没有修改防火墙、用户配置或真实会话。

## 复验命令

在 Windows 原生控制台用同一 Web 构建运行。过滤器包含两个仅供子进程执行的测试入口，主要断言在 `boundaries` 与 `frame_contract`。

```powershell
cargo test --locked --bin jmux windows_sessions::agent
cargo build --locked --bin jmux
$env:JMUX_TEST_AGENT_BINARY = (Resolve-Path .\target\debug\jmux.exe).Path
try {
    cargo test --locked --bin jmux windows_sessions::agent
} finally {
    Remove-Item Env:JMUX_TEST_AGENT_BINARY
}
```

`JMUX_TEST_AGENT_BINARY` 仅供测试程序指定本地候选的绝对路径。正式程序固定启动当前 exe，不接受替代路径。本次使用离线 Cargo 缓存。WSL 调用的标准流有重定向，原有依赖控制台的回归通过 `Start-Process -WindowStyle Hidden` 在 Windows 控制台内执行。

## Windows 11 证据

| 断言 | 实测 |
| --- | --- |
| 两个相互独立的 CLI 和后代 | 两侧均写出 35,000 行中文及转义序列。断开再接入后 PID 一致，回放限于 224 KiB 并避开 UTF-8 续字节。两边调整至 119 × 35，均收到 119 列报告，输入“中”均回显对应字节。 |
| 独占与权限 | 在已有连接时第二次打开得到 ERROR_PIPE_BUSY。当前用户管道 DACL 经 Windows 受限令牌验证，限制 SID 为 Guests 时得到权限拒绝。另测错误 JMux 账号、实例 UUID、随机密钥、进程句柄及过期会话，均不能接入。未使用第二个真实 Windows 登录账号。 |
| 回收与容量 | 过期目录标识启动失败，预留释放。A 明确关闭后其两级进程回收，B 仍能输入“文”。B 的 CLI 自行退出，后代与代理回收，预留归零。 |
| HTTP 进程退出 | 独立子进程运行仅监听随机回环端口的 Axum 夹具。父测试先取代理、CLI、后代的进程句柄，再令 HTTP 进程以 42 退出。原 CLI 和后代均存活。终止代理后两者在 5 秒内退出。 |
| 内部协议 | 缺少引导材料时 `jmux.exe --pty-agent` 以 1 退出。独立 PowerShell 夹具验证双向握手，声明长度超过 128 KiB 的帧被拒绝。首次夹具连接超时，显式输出 JSON 字节数组后可连接。账号初用大端编码时认证失败，改为协议约定的小端整数后通过。 |

在 P02 和 P13 之后，在本次工作树运行 `cargo fmt --check` 通过。原生测试程序使用默认代理入口时 `windows_sessions::agent` 4/4 通过。用 `JMUX_TEST_AGENT_BINARY` 指向非测试版 debug 程序复跑同一组，4/4 通过，含双树和 HTTP 退出。该 exe 的 SHA-256 为 `d08f7ed211ae9384405c0bc5c84adf2ee5abdc19eab6fec287aab1e984e247f8`。Windows 编译仍有未使用项和不可达代码告警，普通二进制包含暂未切换为默认策略的代理调用端。另在独立 Windows 控制台分别执行 `windows_sessions::`、`conpty::tests`、`windows_shell_test::`、`windows_contract` 四组过滤器，均退出 0，包含原进程内终端容量、宿主退出回收、独占、设备撤销及关闭能力的回归。

## 启用与回退边界

`Sessions::launch_isolated` 按账号先占用名额。代理使用独立控制台，无继承句柄，不监听 TCP。管道拒绝远程连接，当前用户 DACL 与进程句柄检查之外，双向挑战还绑定实例、账号和会话。密钥经私有子进程环境传递，启动参数经鉴权管道传递。CLI 夹具核实其环境没有 JMux 私有键。代理共用原会话实现的输入队列、独占租约、目录复核和 Job 回收。

默认 HTTP 入口仍使用进程内策略。没有新增用户配置、登记文件或数据库变更。P17 前不声明重启恢复，也不能以代理内部重接结果代替 HTTP 服务重启、设备重新鉴权、注销、安装或回退验收。

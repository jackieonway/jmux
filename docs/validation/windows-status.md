# P13 状态页验证

2026-12-26，基于 `3195082` 的独立副本，只叠加 P13。Web 修订为 `fa738e1d619db429a25836a4d7e4470373f7dbbc7d61fd0341a6d01072a20933`。未修改防火墙、安装实例或采集设置。

| 环境 | 验证命令 | 结果 |
| --- | --- | --- |
| Windows 11 x64，内部版本 26300，普通用户，Rust 1.97.0 | `cargo test --locked --offline --bin jmux -j 4 windows_live_network -- --ignored` | 1/1。原生 IP Helper 首次未知，第二次读取真实网卡时双向速率有效。此项需活动硬件网卡，单独运行。 |
| 同一 Windows 11 | `cargo test --locked --offline --bin jmux -j 4 -- windows_contract network_baselines windows_sessions::tests::capacity` | 3/3。覆盖已登录状态接口、跨账号容量边界、并发预留与释放、计数器回退、换卡和过期。MSVC 保留首版的 18 项编译告警。 |
| WSL2，内核 6.18.58.1，Cargo 1.99.1 | `cargo fmt --check`、`cargo test --locked --offline --bin jmux -j 4`、`cargo clippy --locked --offline --all-targets -j 4 -- -D warnings` | 64/64，格式和静态检查通过。独立 HOME、数据库和 Unix 套接字测试了 0、2、16 个占用，含归档和任务绑定，排除跨账号及已退出终端。 |
| WSL2，Node 24.22.1，Chromium 模拟 | 在 web 目录执行 `npm ci --no-audit --no-fund && npm run build`，仓库根目录执行 `node web/tests/status.mjs`、`node web/tests/windows-terminal.mjs` | 构建通过，保留 Vite 大分块提示。三平台以同数据核对卡片顺序、单位、阈值和容量，包含未知网络、零占用、缺 CLI、过期、刷新失败及恢复。Windows 无配额时保留终端容量。 |

网络异常只在有前后两个可比样本时解除。无新增配置、表或迁移，回退原版本时沿用原状态响应。以上分别是原生采样、接口和浏览器模拟验证。四环境同一候选的交付验收仍归 P21。

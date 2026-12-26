# JMux 项目规则

本文件适用于 `jmux/` 独立仓库。执行 Git 操作前确认当前目录和工作区状态，保留已有改动；不修改同级项目，也不复制 DodoMux 的源码、素材或品牌标识。

## 分支与合并

`main` 是稳定发布分支，不直接在上面开发或提交。`dev` 用于日常开发和集成。创建分支前先获取远端引用，核对本地基线与对应远端分支是否同步；若缺少远端或所需基线，先说明情况，不将本地分支当作已同步基线。

| 场景 | 起点与合并路径 |
| --- | --- |
| 日常开发 | 小改动可直接在 `dev` 完成。独立功能和常规修复从最新 `dev` 创建 `feature/<名称>` 或 `fix/<名称>`，相关测试通过后合入 `dev`。 |
| 稳定版 Bug 修复 | 可从最新 `main` 创建 `fix/<名称>`。先在修复分支验证，再将同一修复合入 `dev` 做集成验证。**两处均通过后，可将修复分支直接合入 `main`**，无需等待 `dev` 整体发版。 |
| 常规发版 | 在 `dev` 汇总版本变更和更新日志，测试及部署验证通过后再合入 `main`，优先通过 `dev → main` PR。 |

- 稳定版修复不要把 `dev` 的其他未发布改动带回修复分支。验证后若又改动修复内容，需在修复分支和 `dev` 重新验证。
- 测试失败或尚未验证的改动不得进入 `main`。合并与发布分开执行，发布要求见下文。

## 实现边界

- 保持 Rust 单二进制交付与唯一的 React/TypeScript/Vite/Tailwind 前端。Rust 构建依赖 `web/dist`，前端变动后先构建 Web，再构建二进制验证实际嵌入的资源。不提交 `target/`、`web/node_modules/` 或 `web/dist/`。
- 既有共享 tmux 窗格只读，不注入按键、不改变尺寸、不代答审批。Codex 共享控制走 App Server，写操作绑定正确的线程、轮次和视图；交互式终端输入只发往 JMux 创建并独占的专用 PTY。
- 改动 API、实时连接、审批或终端控制时，保留 Passkey 会话、Origin 检查、设备撤销、能力开关和版本检查等既有约束；服务端是写权限的最终判定方，不以界面显隐代替鉴权。
- 行为、配置或运维步骤发生变化时，同步更新相应文档：[ARCHITECTURE.md](docs/ARCHITECTURE.md)、[DEVELOPMENT.md](docs/DEVELOPMENT.md) 或 [DEPLOYMENT.md](docs/DEPLOYMENT.md)。不提交本地数据库、私有配置、密钥、证书、配对码或私有验证截图。

## 构建与验证

- 按改动范围选择回归用例。前端使用 `cd web && npm ci --no-audit --no-fund && npm run build`（包含 TypeScript 检查）；从仓库根目录运行 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings` 和 `cargo test --locked --bin jmux` 检查 Rust。
- 验证交付产物时，先更新 Web 资源，再运行 `cargo build --release --locked`，并通过 `python3 web/tests/binary.py target/release/jmux candidate` 校验嵌入资源。合入 `main` 前要求候选改动通过适用的回归与 [CI](.github/workflows/ci.yml)。
- 端到端测试使用隔离 HOME、临时端口、临时数据库和 tmux socket；需要时使用本地模型桩和虚拟 Passkey。CI 不连接真实用户服务、在线模型或生产代理。
- 移动输入、PWA、Passkey 或代理相关变更，按影响范围验证键盘弹出和收起、刷新与升级、配对和撤销、真实 HTTPS/WSS。分别记录本地模拟、实机和部署验证结果，未执行的项目标为未验证。

## 发布与部署

- 按 [开发文档的发布流程](docs/DEVELOPMENT.md#6-发布流程)准备发布；核对版本与更新日志，在隔离部署中按 [部署验证清单](docs/DEPLOYMENT.md#12-验证清单)检查受影响的链路。涉及升级、持久化或配置兼容性时，另验证备份与回退。
- 合入 `main` 不等于发布。只有明确获得发布授权后，才为已验证的 `main` 提交创建并推送 `v*` 标签，触发 [发布工作流](.github/workflows/build-release.yml)。发布后核对四个 Linux 架构包和 `SHA256SUMS`；手动触发工作流可用于仅验证制品。
- 发布不等于部署。未经授权不改动线上实例；获准部署时按部署文档执行并报告实际验证结果。

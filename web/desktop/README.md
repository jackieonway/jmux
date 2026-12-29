# Windows 本机管理页

在 web 目录运行 `npm ci --no-audit --no-fund`、`npm run build` 和 `npm run build:desktop`。手机页生成在 dist，管理页生成在 desktop-dist。不要把管理页加入手机的 bundle.json、PWA 缓存或 HTTP 路由。Tauri 使用本地资源，调用入口在 bridge.ts，窗口、来源与参数校验在 src/windows_tray/desktop 下。

在 Windows 11 x64、WebView2、MSVC 开发环境及可交互的隔离账号下，从仓库根目录执行以下命令。

```powershell
cargo build --locked -j 1
node web/tests/windows-desktop.mjs
node web/tests/windows-permissions.mjs
python.exe -X utf8 tests/windows_tauri.py target/debug/jmux.exe
python.exe -X utf8 tests/windows_tray.py target/debug/jmux.exe
```

首次配置只需手机访问地址、本机端口和通行密钥域名。之后可在“环境变量”页编辑手机入口、监听与代理配置及 CLI 搜索路径。“会话”页展示本机服务与运行中的专用终端，也可由此打开 Codex 共享桌面。

浏览器测试使用合成的 IPC 数据。Windows 测试用 UI Automation 通过本次 PID 和窗口句柄定位 WebView2 的控件。不要在测试中手动操作。设置 JMux 专用的 `JMUX_CAPTURE_DIR` 后，测试需要 Pillow，可采集空状态概览、深色概览、会话页及退出确认窗口。兼容窗口的测试显式使用 `tray --native`。首次配置、暂停、恢复和退出均在临时目录内运行，不修改现有代理、用户设备或系统防火墙。

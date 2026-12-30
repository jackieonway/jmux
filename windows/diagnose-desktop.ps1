# 只读检查。仅输出版本、进程关系和当前桌面实例日志中的故障类别，不输出路径、参数或原始日志。
$ErrorActionPreference = 'Stop'
$pkg = Get-AppxPackage -Name OpenAI.Codex | Select-Object -First 1
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\JMux.Windows.x64_is1'
$version = (Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).DisplayVersion
$apps = @(Get-CimInstance Win32_Process -Filter "Name='jmux.exe' OR Name='ChatGPT.exe' OR Name='codex.exe'")
$tray = @($apps | Where-Object { $_.Name -eq 'jmux.exe' -and $_.CommandLine -match '\s+tray(\s|$)' })
$desktop = @($apps | Where-Object { $_.Name -eq 'ChatGPT.exe' -and $_.CommandLine -notmatch '--type=' })
$children = @($apps | Where-Object { $tray.ProcessId -contains $_.ParentProcessId })
$linked = @($desktop | Where-Object { $tray.ProcessId -contains $_.ParentProcessId })
$target = if ($linked.Count -eq 1) { $linked[0] } elseif ($desktop.Count -eq 1) { $desktop[0] }
$proxy = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings' -ErrorAction SilentlyContinue
$summary = [ordered]@{
    DiagnosticVersion = 4
    JMux = $version
    ChatGPT = [string]$pkg.Version
    Tray = $tray.Count
    Desktop = $desktop.Count
    LaunchedByJMux = $linked.Count
    ServerStartedByJMux = @($children | Where-Object { $_.Name -eq 'codex.exe' -and $_.CommandLine -match 'app-server\s+--listen\s+unix://' }).Count
    SystemProxy = ($proxy.ProxyEnable -eq 1)
    ProxyScript = [bool]$proxy.AutoConfigURL
    ProxyEnvironment = [bool]($env:HTTP_PROXY -or $env:HTTPS_PROXY -or $env:ALL_PROXY)
}
# 无法确定目标进程时，不把之前成功启动的日志当作当前连接证据。
if (!$target) {
    $summary.LogScope = 'NoUniqueDesktop'
    [PSCustomObject]$summary | ConvertTo-Json
    return
}
$started = $target.CreationDate.ToUniversalTime()
$hosts = @($target) + @($apps | Where-Object {
    $_.Name -eq 'ChatGPT.exe' -and $_.ParentProcessId -eq $target.ProcessId -and $_.CreationDate -ge $target.CreationDate
})
$local = @($apps | Where-Object {
    $hosts.ProcessId -contains $_.ParentProcessId -and $_.CreationDate -ge $target.CreationDate -and
    $_.CommandLine -match '\bapp-server\b' -and $_.CommandLine -notmatch '--startup-oauth|--print-startup-config|--startup-sign-out'
})
$bridge = @($local | Where-Object Name -eq 'jmux.exe')
$summary.BridgeRunning = $bridge.Count
$shared = @($apps | Where-Object {
    $_.Name -eq 'codex.exe' -and $bridge.ProcessId -contains $_.ParentProcessId -and
    $_.CreationDate -ge $target.CreationDate -and $_.CommandLine -match '\bapp-server\b.*--listen\s+unix://'
})
$summary.ServerStartedByBridge = $shared.Count
$summary.DesktopToolFlags = @($shared | Where-Object { $_.CommandLine -match 'features\.code_mode_host=true' }).Count
$summary.PrivateDesktopEndpoint = @($shared | Where-Object { $_.CommandLine -match 'jmux-control[\\/][a-f0-9]{32}\.sock' }).Count
$summary.DesktopSandbox = @($shared | Where-Object { $_.CommandLine -match 'features\.windows_sandbox_service=true' }).Count
$summary.BrowserLaunchCwd = @($shared | Where-Object { $_.CommandLine -match '--mcp-launch-cwd\s+node_repl\b' }).Count
$summary.ComputerLaunchCwd = @($shared | Where-Object { $_.CommandLine -match '--plugin-mcp-launch-cwd\s+unified-computer-use@openai-bundled\s+cua_repl\b' }).Count
$summary.ArtifactLaunchCwd = @($shared | Where-Object { $_.CommandLine -match '--mcp-launch-cwd\s+artifact_session\b' }).Count
$summary.ProxyRunning = @($apps | Where-Object {
    $_.Name -eq 'codex.exe' -and $bridge.ProcessId -contains $_.ParentProcessId -and
    $_.CreationDate -ge $target.CreationDate -and $_.CommandLine -match 'app-server\s+proxy\s+--sock'
}).Count
$summary.DirectServer = @($local | Where-Object Name -eq 'codex.exe').Count
$summary.DesktopMatchesPackage = $target.ExecutablePath -eq "$($pkg.InstallLocation)\app\ChatGPT.exe"
$patterns = [ordered]@{
    PipeRejected = 'JMux: desktop pipe verification failed'
    HelperStartFailed = 'JMux: bundled Codex helper failed to start'
    LocalStdioStarted = 'Starting app-server connection hostId=local transport=stdio'
    LocalStdioInitialized = 'cause=post_initialize_connection_state\b.*hostId=local\b.*initialized=true\b'
    SettingsError = '(startup.?config|startup.?requirements|organization.?settings|managed.?config|config.?requirements)'
    StartupAuthError = 'startup.?oauth|forced.?login|unauthorized|forbidden|\b(401|403)\b'
    StartupNetworkError = 'ECONN|ETIMEDOUT|ENOTFOUND|CERT_|TLS|certificate|ERR_PROXY|ERR_TUNNEL|DNS|timed? ?out'
    StartupLaunchError = 'ENOENT|EPERM|EACCES|spawn failed|access is denied|os error (2|5)\b'
}
foreach ($entry in $patterns.Keys) { $summary[$entry] = $false }
$summary.CheckedLogs = 0
$cutoff = $started.ToString('yyyy-MM-ddTHH:mm:ss')
$dates = @($started, $started.AddMinutes(2), $started.ToLocalTime()) |
    ForEach-Object { $_.ToString('yyyy-MM-dd').Replace('-', '\') } | Select-Object -Unique
$roots = @("$env:LOCALAPPDATA\Codex\Logs", "$env:LOCALAPPDATA\Packages\OpenAI.Codex_2p2nqsd0c76g0\LocalCache\Local\Codex\Logs")
# 用主进程 PID 和日志创建时间锁定启动批次，再关联同一批次的辅助进程日志。
$main = @(foreach ($root in $roots) {
    foreach ($date in $dates) {
        $folder = Join-Path $root $date
        if (!(Test-Path -LiteralPath $folder)) { continue }
        Get-ChildItem -LiteralPath $folder -File -Filter "codex-desktop-*-$($target.ProcessId)-t*.log" |
            Where-Object { $_.CreationTimeUtc -ge $started.AddSeconds(-1) -and $_.CreationTimeUtc -le $started.AddMinutes(2) }
    }
})
$ids = @($main | ForEach-Object {
    if ($_.Name -match '^codex-desktop-([a-f0-9-]{36})-\d+-t') { $Matches[1] }
} | Select-Object -Unique)
if ($ids.Count -ne 1) {
    $summary.LogScope = 'NoUniqueLaunchLog'
    [PSCustomObject]$summary | ConvertTo-Json
    return
}
$summary.LogScope = 'CurrentLaunch'
$logs = Get-ChildItem -LiteralPath $main[0].DirectoryName -File -Filter "codex-desktop-$($ids[0])-*.log" |
    Sort-Object CreationTimeUtc | Select-Object -First 12
foreach ($log in $logs) {
    $summary.CheckedLogs++
    $stream = [IO.File]::Open($log.FullName, 'Open', 'Read', 'ReadWrite,Delete')
    try {
        # 组织设置在启动早期读取，保留日志开头，同时检查最近一次重试。
        $buffer = New-Object byte[] ([Math]::Min(262144L, $stream.Length))
        $offsets = @(0L, ($stream.Length - $buffer.Length)) | Select-Object -Unique
        foreach ($offset in $offsets) {
            $stream.Position = $offset
            $count = $stream.Read($buffer, 0, $buffer.Length)
            foreach ($line in ([Text.Encoding]::UTF8.GetString($buffer, 0, $count).TrimStart([char]0xfeff) -split "`n")) {
                if ($line.Length -lt 20 -or $line.Substring(0,19) -lt $cutoff -or $line -match 'hostId=remote-') { continue }
                foreach ($item in $patterns.GetEnumerator()) {
                    if ($item.Key -like '*Error') {
                        if ($line -notmatch '^\S+\s+(error|warn|fatal)\s' -or $line -notmatch 'startup|organization|managed.?config|requirements|oauth|org.?settings') { continue }
                        if ($line -match 'OpenSSH|ssh_exchange|banner exchange|remote-ssh|remote-wsl') { continue }
                    }
                    if ($line -match $item.Value) { $summary[$item.Key] = $true }
                }
            }
        }
    } finally {
        $stream.Dispose()
    }
}
[PSCustomObject]$summary | ConvertTo-Json

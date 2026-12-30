# 只读检查。仅输出版本、进程关系和最近日志中的故障类别，不输出路径、参数或原始日志。
$ErrorActionPreference = 'Stop'
$pkg = Get-AppxPackage -Name OpenAI.Codex | Select-Object -First 1
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\JMux.Windows.x64_is1'
$version = (Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).DisplayVersion
$apps = @(Get-CimInstance Win32_Process -Filter "Name='jmux.exe' OR Name='ChatGPT.exe' OR Name='codex.exe'")
$tray = @($apps | Where-Object { $_.Name -eq 'jmux.exe' -and $_.CommandLine -match '\s+tray(\s|$)' })
$desktop = @($apps | Where-Object { $_.Name -eq 'ChatGPT.exe' -and $_.CommandLine -notmatch '--type=' })
$children = @($apps | Where-Object { $tray.ProcessId -contains $_.ParentProcessId })
$proxy = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Internet Settings' -ErrorAction SilentlyContinue
$summary = [ordered]@{
    JMux = $version
    ChatGPT = [string]$pkg.Version
    Tray = $tray.Count
    Desktop = $desktop.Count
    LaunchedByJMux = @($children | Where-Object Name -eq 'ChatGPT.exe').Count
    ServerStartedByJMux = @($children | Where-Object { $_.Name -eq 'codex.exe' -and $_.CommandLine -match 'app-server\s+--listen\s+unix://' }).Count
    SystemProxy = ($proxy.ProxyEnable -eq 1)
    ProxyScript = [bool]$proxy.AutoConfigURL
    ProxyEnvironment = [bool]($env:HTTP_PROXY -or $env:HTTPS_PROXY -or $env:ALL_PROXY)
}
$patterns = [ordered]@{
    PipeRejected = 'JMux: desktop pipe verification failed'
    HelperStartFailed = 'JMux: bundled Codex helper failed to start'
    LocalStdioStarted = 'Starting app-server connection hostId=local transport=stdio'
    LocalStdioInitialized = 'cause=post_initialize_connection_state.*hostId=local'
    SettingsError = '(startup.config|startup.requirements|organization.settings|managed.config|config.requirements)'
}
foreach ($entry in $patterns.Keys) { $summary[$entry] = $false }
$summary.CheckedLogs = 0
$now = [DateTime]::UtcNow
$since = $now.AddMinutes(-15)
$cutoff = $since.ToString('yyyy-MM-ddTHH:mm:ss')
$dates = @($now.ToString('yyyy-MM-dd'), $since.ToString('yyyy-MM-dd')) | Select-Object -Unique
$roots = @("$env:LOCALAPPDATA\Codex\Logs", "$env:LOCALAPPDATA\Packages\OpenAI.Codex_2p2nqsd0c76g0\LocalCache\Local\Codex\Logs")
foreach ($root in $roots) {
    foreach ($date in $dates) {
        $folder = Join-Path $root ($date.Replace('-', '\'))
        if (!(Test-Path -LiteralPath $folder)) { continue }
        $logs = Get-ChildItem -LiteralPath $folder -File -Filter 'codex-desktop-*.log' |
            Where-Object { $_.LastWriteTimeUtc -ge $since } |
            Sort-Object LastWriteTimeUtc -Descending | Select-Object -First 6
        foreach ($log in $logs) {
            $summary.CheckedLogs++
            $stream = [IO.File]::Open($log.FullName, 'Open', 'Read', 'ReadWrite,Delete')
            try {
                $buffer = New-Object byte[] ([Math]::Min(262144L, $stream.Length))
                $stream.Position = $stream.Length - $buffer.Length
                $count = $stream.Read($buffer, 0, $buffer.Length)
            } finally {
                $stream.Dispose()
            }
            foreach ($line in ([Text.Encoding]::UTF8.GetString($buffer, 0, $count) -split "
")) {
                if ($line.Length -lt 20 -or $line.Substring(0,19) -lt $cutoff) { continue }
                foreach ($item in $patterns.GetEnumerator()) {
                    if ($item.Key -eq 'SettingsError' -and $line -notmatch 'error|warn|failed') { continue }
                    if ($line -match $item.Value) { $summary[$item.Key] = $true }
                }
            }
        }
    }
}
[PSCustomObject]$summary | ConvertTo-Json

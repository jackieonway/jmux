param(
    [Parameter(Mandatory)]
    [ValidateSet('Install', 'Configure', 'Remove')]
    [string]$Mode,
    [Parameter(Mandatory)]
    [ValidatePattern('^JMux\.Windows\.x64\.[0-9a-fA-F]{64}$')]
    [string]$Scope,
    [string]$LocalIP,
    [string]$ProxyIP,
    [uint16]$Port,
    [switch]$Silent,
    [switch]$Wizard
)

$ErrorActionPreference = 'Stop'

try {
    $program = Join-Path $PSScriptRoot 'jmux.exe'
    if ($Mode -eq 'Remove') {
        # 普通账号可读取本机策略。没有对应规则时无需提权。
        Import-Module (Join-Path $PSHOME 'Modules\NetSecurity\NetSecurity.psd1')
        $existing = Get-NetFirewallRule -PolicyStore PersistentStore -Name ($Scope + '.*') |
            Where-Object { $_.Name -eq "$Scope.Local" -or $_.Name -eq "$Scope.LAN" }
        if (-not $existing) { exit 0 }
    } elseif (-not (Test-Path -LiteralPath $program -PathType Leaf)) {
        throw '找不到已安装的 jmux.exe。'
    }
    $settings = @{
        Mode = $Mode; Scope = $Scope; Quiet = ($Silent -or $Wizard)
        LocalIP = $LocalIP; ProxyIP = $ProxyIP; Port = $Port
    }
    $data = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes(($settings | ConvertTo-Json -Compress)))
    $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    $arguments = @{
        FilePath = $program
        ArgumentList = @('--firewall', $data)
        WorkingDirectory = $PSHOME
        WindowStyle = 'Hidden'
        Wait = $true
        PassThru = $true
    }
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        if ($Silent) { exit 5 }
        $arguments.Verb = 'RunAs'
    }
    # 安装向导显示授权结果。原生错误码 1223 表示用户取消了 UAC。
    try {
        $result = Start-Process @arguments
    } catch {
        if ($Wizard -and $_.Exception.GetBaseException().NativeErrorCode -eq 1223) { exit 1223 }
        throw
    }
    exit $result.ExitCode
} catch {
    if (-not ($Silent -or $Wizard)) {
        Add-Type -AssemblyName System.Windows.Forms
        [void][System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'JMux · Windows 防火墙')
    }
    exit 2
}

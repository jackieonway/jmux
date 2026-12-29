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

function Convert-ProxyAddress([string]$Address) {
    $parts = $Address.Trim().Split('/')
    $ip = [Net.IPAddress]::Parse($parts[0].Trim('[', ']'))
    if ($parts.Length -eq 1) { return $ip.ToString() }
    $bits = $ip.GetAddressBytes().Length * 8
    if ($parts.Length -ne 2 -or $parts[1] -notmatch '^[0-9]{1,3}$' -or [int]$parts[1] -gt $bits) {
        throw '请核对 TRUSTED_PROXIES 中的网络前缀。'
    }
    return $ip.ToString() + '/' + [int]$parts[1]
}

# 管理员进程只执行固定逻辑，程序路径和地址通过 JSON 传递。
$apply = {
    $ErrorActionPreference = 'Stop'
    try {
        Import-Module (Join-Path $PSHOME 'Modules\NetSecurity\NetSecurity.psd1')
        $localName = $cfg.Scope + '.Local'
        $lanName = $cfg.Scope + '.LAN'
        $rules = @(Get-NetFirewallRule -PolicyStore PersistentStore -Name ($cfg.Scope + '.*') |
            Where-Object { $_.Name -in @($localName, $lanName) })
        foreach ($rule in $rules) {
            $filter = $rule | Get-NetFirewallApplicationFilter
            if ($filter.Program -ne $cfg.Program) { throw '防火墙规则已属于其他程序，已保留。' }
        }
        function Set-OwnedRule([string]$Id, [string]$Label, [string[]]$LocalAddress,
                              [string[]]$RemoteAddress, [string]$LocalPort) {
            $options = @{
                PolicyStore = 'PersistentStore'; Name = $Id; Program = $cfg.Program
                Direction = 'Inbound'; Action = 'Allow'; Enabled = 'True'; Profile = 'Any'
                Protocol = 'TCP'; LocalAddress = $LocalAddress; RemoteAddress = $RemoteAddress
                LocalPort = $LocalPort; EdgeTraversalPolicy = 'Block'
            }
            if ($rules.Name -contains $Id) {
                Set-NetFirewallRule @options -NewDisplayName $Label
            } else {
                New-NetFirewallRule @options -DisplayName $Label | Out-Null
            }
        }
        if ($cfg.Mode -eq 'Remove') {
            foreach ($rule in $rules) { $rule | Remove-NetFirewallRule }
        } else {
            # Windows 防火墙拒绝将 ::1 用作规则地址，会连带阻止局域网规则更新。
            Set-OwnedRule $localName 'JMux Loopback' '127.0.0.1' '127.0.0.1' 'Any'
            if ($cfg.Mode -eq 'Configure') {
                if ($cfg.Proxies.Count) {
                    Set-OwnedRule $lanName 'JMux LAN FRP' $cfg.LocalIP $cfg.Proxies $cfg.Port
                } elseif ($rules.Name -contains $lanName) {
                    Remove-NetFirewallRule -PolicyStore PersistentStore -Name $lanName
                }
            }
        }
    } catch {
        if (-not $cfg.Quiet) {
            Add-Type -AssemblyName System.Windows.Forms
            [void][System.Windows.Forms.MessageBox]::Show($_.Exception.Message, 'JMux · Windows 防火墙')
        }
        exit 2
    }
    exit 0
}

try {
    $program = Join-Path $PSScriptRoot 'jmux.exe'
    $proxies = @()
    if ($Mode -eq 'Remove') {
        # 普通账号可读取本机策略。没有对应规则时无需提权。
        Import-Module (Join-Path $PSHOME 'Modules\NetSecurity\NetSecurity.psd1')
        $existing = Get-NetFirewallRule -PolicyStore PersistentStore -Name ($Scope + '.*') |
            Where-Object { $_.Name -eq "$Scope.Local" -or $_.Name -eq "$Scope.LAN" }
        if (-not $existing) { exit 0 }
    } elseif (-not (Test-Path -LiteralPath $program -PathType Leaf)) {
        throw '找不到已安装的 jmux.exe。'
    }
    if ($Mode -eq 'Configure') {
        if (-not $Port) { throw '请指定 JMux TCP 端口。' }
        if ($LocalIP -eq 'localhost') { $LocalIP = '127.0.0.1' }
        $ip = [Net.IPAddress]::Parse($LocalIP.Trim('[', ']'))
        if (-not [Net.IPAddress]::IsLoopback($ip)) {
            if (-not $ProxyIP) { throw '请填写 TRUSTED_PROXIES。' }
            $proxies = @($ProxyIP.Split(',') | ForEach-Object { Convert-ProxyAddress $_ })
            $LocalIP = $ip.ToString()
            if ($LocalIP -in @('0.0.0.0', '::')) { $LocalIP = 'Any' }
        }
    }
    $settings = @{
        Mode = $Mode; Scope = $Scope; Program = $program; Quiet = ($Silent -or $Wizard)
        LocalIP = $LocalIP; Proxies = $proxies; Port = $Port
    }
    $data = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes(($settings | ConvertTo-Json -Compress)))
    $script = '$cfg = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String("' + $data + '")) | ConvertFrom-Json'
    $script += [Environment]::NewLine + $apply.ToString()
    $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($script))
    $principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
    $arguments = @{
        FilePath = Join-Path $PSHOME 'powershell.exe'
        ArgumentList = @('-NoProfile', '-NonInteractive', '-EncodedCommand', $encoded)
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

# 编译到 jmux.exe，提权后不从安装目录加载脚本。所有参数只作为数据解析。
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

try {
    $cfg = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($env:JMUX_FW_INPUT)) | ConvertFrom-Json
    $Mode = [string]$cfg.Mode
    if ($Mode -notin @('Install','Configure','Remove') -or
        [string]$cfg.Scope -notmatch '\AJMux\.Windows\.x64\.[0-9a-fA-F]{64}\z') { exit 2 }
    $LocalIP = [string]$cfg.LocalIP
    $ProxyIP = [string]$cfg.ProxyIP
    $Port = [uint16]$cfg.Port
    $proxies = @()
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
    $cfg = @{
        Mode = $Mode; Scope = [string]$cfg.Scope; Program = $env:JMUX_FW_PROGRAM; Quiet = $cfg.Quiet
        LocalIP = $LocalIP; Proxies = $proxies; Port = $Port
    }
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

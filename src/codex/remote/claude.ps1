$ErrorActionPreference = 'Stop'
$dirs = ($env:PATH -split ';') + @($env:NPM_CONFIG_PREFIX,$env:PNPM_HOME,$env:NVM_SYMLINK,"$HOME\.volta\bin","$HOME\.npm-global\bin","$env:ProgramFiles\nodejs","$HOME\.local\bin","$HOME\.claude\local","$HOME\.bun\bin","$HOME\scoop\shims","$env:LOCALAPPDATA\Microsoft\WinGet\Links","$env:LOCALAPPDATA\pnpm","$env:APPDATA\npm")
$cli = $null
$prefix = @()
foreach ($dir in $dirs) {
    if ($dir -notmatch '^[A-Za-z]:\\') { continue }
    if (Test-Path -LiteralPath "$dir\claude.exe" -PathType Leaf) { $cli = "$dir\claude.exe"; break }
    $pkg = "$dir\node_modules\@anthropic-ai\claude-code"
    if (Test-Path -LiteralPath "$pkg\bin\claude.exe" -PathType Leaf) { $cli = "$pkg\bin\claude.exe"; break }
    if (Test-Path -LiteralPath "$pkg\cli.js" -PathType Leaf) {
        $node = Get-Command node.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
        if ($node) { $cli = $node.Source; $prefix = @("$pkg\cli.js"); break }
    }
}
if (!$cli) {
    $patterns = @("$HOME\.local\share\claude\versions\*.exe","$env:APPDATA\Claude\claude-code\*\claude.exe")
    foreach ($editor in '.vscode','.vscode-insiders','.cursor','.windsurf') {
        $patterns += "$HOME\$editor\extensions\anthropic.claude-code-*\resources\native-binary\claude.exe"
    }
    $cli = (Get-ChildItem -Path $patterns -File -ErrorAction SilentlyContinue | Sort-Object LastWriteTime -Descending | Select-Object -First 1).FullName
}
if (!$cli) { exit 44 }
if (!$request) { exit 0 }
# 直接继承 SSH 终端。Windows PowerShell 对 GUI 子系统的扩展程序不会默认等待。
$start = New-Object System.Diagnostics.ProcessStartInfo
$start.UseShellExecute = $false
$start.FileName = $cli
$start.WorkingDirectory = if ($request.cwd) { $request.cwd } else { [IO.Path]::GetTempPath() }
$start.Arguments = (($prefix + $request.argv | ForEach-Object {
    '"' + ($_ -replace '(\\*)"', '$1$1\"' -replace '(\\+)$', '$1$1') + '"'
}) -join ' ')
$child = [System.Diagnostics.Process]::Start($start)
$child.WaitForExit()
exit $child.ExitCode

param(
  [Parameter(Mandatory=$true)]
  [ValidateSet("A","B","C","D","E","F","G","H","I","J","K","L","M","N","O","P","Q","R","S","T","U","V","W","X","Y")]
  [string]$Candidate,
  [string]$Compiler = "ISCC.exe",
  [ValidatePattern("^[a-fA-F0-9]{64}$")]
  [string]$ExpectedSha256
)
$ErrorActionPreference = "Stop"
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
  $exe = "target\release\jmux.exe"
  $before = (Get-FileHash $exe -Algorithm SHA256).Hash
  if ($ExpectedSha256 -and $before -ne $ExpectedSha256) { throw "候选 exe 摘要与验收记录不一致" }
  & python.exe -X utf8 web\tests\binary.py $exe candidate
  if ($LASTEXITCODE -ne 0) { throw "独立 exe 未通过校验" }
  $version = & ".\$exe" version
  if ($LASTEXITCODE -ne 0 -or $version -notmatch '^\d+\.\d+\.\d+$') { throw "版本读取失败" }
  $build = "$version-$Candidate"
  if ((Get-FileHash $exe -Algorithm SHA256).Hash -ne $before) { throw "校验期间 exe 发生变化" }
  $options = @("/DAppVersion=$build")
  if ($Candidate -in @("P","Q","R","S","T","U","V","W","X","Y")) {
    $launcher = "target\release\uninstall.exe"
    if (Test-Path $launcher) { Remove-Item -LiteralPath $launcher }
    & "$env:WINDIR\Microsoft.NET\Framework64\v4.0.30319\csc.exe" /nologo /codepage:65001 /target:winexe /platform:x64 /optimize+ /win32icon:windows\jmux.ico "/out:$launcher" /reference:System.Management.dll windows\uninstall.cs windows\uninstall-lock.cs
    if ($LASTEXITCODE -ne 0) { throw "卸载入口编译失败" }
    $options += "/DUninstallEntry"
  }
  if ($Candidate -eq "A") { $options += "/DPreviousConsole" }
  if ($Candidate -notin @("A","B","C")) { $options += "/DHeadlessTray" }
  & $Compiler @options "windows\jmux.iss"
  if ($LASTEXITCODE -ne 0) { throw "Inno Setup 编译失败" }
  if ((Get-FileHash $exe -Algorithm SHA256).Hash -ne $before) { throw "打包期间 exe 发生变化" }
  Get-FileHash -Algorithm SHA256 -Path $exe,"target\windows-x64\JMux-$build-x64.exe"
} finally {
  Pop-Location
}

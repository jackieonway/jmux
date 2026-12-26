param(
  [Parameter(Mandatory=$true)]
  [ValidateSet("A","B")]
  [string]$Candidate,
  [string]$Compiler = "ISCC.exe"
)
$ErrorActionPreference = "Stop"
Push-Location (Split-Path $PSScriptRoot -Parent)
try {
  $exe = "target\release\jmux.exe"
  & python.exe -X utf8 web\tests\binary.py $exe candidate
  if ($LASTEXITCODE -ne 0) { throw "独立 exe 未通过校验" }
  $version = & ".\$exe" version
  if ($LASTEXITCODE -ne 0 -or $version -notmatch '^\d+\.\d+\.\d+$') { throw "版本读取失败" }
  $build = "$version-$Candidate"
  $before = (Get-FileHash $exe -Algorithm SHA256).Hash
  & $Compiler "/DAppVersion=$build" "windows\jmux.iss"
  if ($LASTEXITCODE -ne 0) { throw "Inno Setup 编译失败" }
  if ((Get-FileHash $exe -Algorithm SHA256).Hash -ne $before) { throw "打包期间 exe 发生变化" }
  Get-FileHash -Algorithm SHA256 -Path $exe,"target\windows-x64\JMux-$build-x64.exe"
} finally {
  Pop-Location
}

# Makes dist\rapps (rapps.exe + adb + a small Java runtime + licenses) and dist\rapps-<version>-windows-x64.zip.
# Needs Rust, a JDK (JAVA_HOME, or jlink on PATH) and Android platform-tools (ANDROID_HOME, PATH, or the default SDK folder).
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }

$jlink = 'jlink.exe'
if ($env:JAVA_HOME -and (Test-Path "$env:JAVA_HOME\bin\jlink.exe")) { $jlink = "$env:JAVA_HOME\bin\jlink.exe" }

$dirs = @()
if ($env:ANDROID_HOME) { $dirs += "$env:ANDROID_HOME\platform-tools" }
$onPath = Get-Command adb.exe -ErrorAction SilentlyContinue
if ($onPath) { $dirs += Split-Path $onPath.Source }
$dirs += "$env:LOCALAPPDATA\Android\Sdk\platform-tools"
$adb = $dirs | Where-Object { (Test-Path "$_\adb.exe") -and (Test-Path "$_\NOTICE.txt") } | Select-Object -First 1
if (-not $adb) { throw 'Android platform-tools not found' }

# Made apart from dist: dist\rapps may hold the user's own data, work and signing key, which must
# neither be deleted nor end up in the zip
$out = Join-Path $PSScriptRoot 'target\package\rapps'
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
New-Item -ItemType Directory -Force $out | Out-Null

# The modules APKEditor uses (jdeps --print-module-deps)
& $jlink --add-modules java.base,java.desktop --strip-debug --no-header-files --no-man-pages --compress zip-9 --output "$out\jre"
if ($LASTEXITCODE -ne 0) { throw 'jlink failed' }

New-Item -ItemType Directory -Force "$out\platform-tools" | Out-Null
foreach ($f in 'adb.exe', 'AdbWinApi.dll', 'AdbWinUsbApi.dll', 'NOTICE.txt') { Copy-Item "$adb\$f" "$out\platform-tools" }
Copy-Item target\release\rapps.exe, README.md $out
New-Item -ItemType Directory -Force "$out\assets" | Out-Null
Copy-Item assets\APKEditor-LICENSE.txt, assets\Pretendard-LICENSE.txt "$out\assets"

$version = [regex]::Match((Get-Content Cargo.toml -Raw), '(?m)^version = "(.+?)"').Groups[1].Value
$zip = Join-Path $PSScriptRoot "dist\rapps-$version-windows-x64.zip"
New-Item -ItemType Directory -Force dist | Out-Null
Compress-Archive -Path $out -DestinationPath $zip -Force

$dist = Join-Path $PSScriptRoot 'dist\rapps'
New-Item -ItemType Directory -Force $dist | Out-Null
# rapps.exe first: when it is running this stops before anything else is replaced
foreach ($f in 'rapps.exe', 'README.md', 'assets', 'jre', 'platform-tools') {
    if (Test-Path "$dist\$f") { Remove-Item -Recurse -Force "$dist\$f" }
    Copy-Item -Recurse "$out\$f" "$dist\$f"
}
Write-Output "Done: $zip"

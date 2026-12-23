# Package the Windows release build.
#
# Output (in dist/):
#   nth-ide-<ver>-windows-x86_64.zip
#   SHA256SUMS.windows
$ErrorActionPreference = "Stop"

$Root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $Root

$VersionLine = Select-String -Path "ide/Cargo.toml" -Pattern '^version = "([^"]+)"' | Select-Object -First 1
if (-not $VersionLine) {
    throw "Could not read the version from ide/Cargo.toml"
}
$Version = $VersionLine.Matches[0].Groups[1].Value

$Binary = "ide/target/release/nth-ide.exe"
if (-not (Test-Path $Binary)) {
    throw "Release binary not found at $Binary. Run: cargo build --manifest-path ide/Cargo.toml --release --locked"
}

$Name = "nth-ide-$Version-windows-x86_64"
$Dist = Join-Path $Root "dist"
$Stage = Join-Path $Dist $Name
if (Test-Path $Stage) { Remove-Item -Recurse -Force $Stage }
New-Item -ItemType Directory -Force -Path (Join-Path $Stage "licenses") | Out-Null

Copy-Item $Binary (Join-Path $Stage "nth-ide.exe")
Copy-Item "README.md" (Join-Path $Stage "README.md")
Copy-Item "Nthsrc/LICENSE" (Join-Path $Stage "LICENSE-nth")
Copy-Item "Nthsrc/THIRD_PARTY_NOTICES.md" (Join-Path $Stage "THIRD_PARTY_NOTICES.md")
Copy-Item "Nthsrc/licenses/*" (Join-Path $Stage "licenses") -Recurse

$Zip = Join-Path $Dist "$Name.zip"
Compress-Archive -Path (Join-Path $Stage "*") -DestinationPath $Zip -Force
Remove-Item -Recurse -Force $Stage

$Hash = (Get-FileHash $Zip -Algorithm SHA256).Hash.ToLower()
"$Hash  $Name.zip" | Out-File -Encoding ascii (Join-Path $Dist "SHA256SUMS.windows")
Write-Host "Packaged dist/$Name.zip"
Get-Content (Join-Path $Dist "SHA256SUMS.windows")

# Re-download PKief.material-icon-theme from Open VSX into ide/assets/material-icons.
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
$Work = Join-Path $Root ".work\icons"
$Dest = Join-Path $Root "ide\assets\material-icons"
New-Item -ItemType Directory -Force -Path $Work | Out-Null
$MetaPath = Join-Path $Work "latest.json"
Invoke-WebRequest -UseBasicParsing "https://open-vsx.org/api/PKief/material-icon-theme/latest" -OutFile $MetaPath
$Meta = Get-Content $MetaPath -Raw | ConvertFrom-Json
$Url = $Meta.files.download
$Version = $Meta.version
Write-Host "Downloading material-icon-theme $Version from $Url"
$Vsix = Join-Path $Work "material-icon-theme.vsix"
Invoke-WebRequest -UseBasicParsing $Url -OutFile $Vsix
$Extract = Join-Path $Work "extracted"
if (Test-Path $Extract) { Remove-Item -Recurse -Force $Extract }
Expand-Archive -Path $Vsix -DestinationPath $Extract -Force
if (Test-Path $Dest) { Remove-Item -Recurse -Force $Dest }
New-Item -ItemType Directory -Force -Path $Dest | Out-Null
Copy-Item -Recurse (Join-Path $Extract "extension\icons") (Join-Path $Dest "icons")
Copy-Item (Join-Path $Extract "extension\dist\material-icons.json") (Join-Path $Dest "material-icons.json")
Copy-Item (Join-Path $Extract "extension\LICENSE.txt") (Join-Path $Dest "LICENSE")
@"
Material Icon Theme assets
==========================

The files in this directory come from PKief.material-icon-theme, downloaded from
Open VSX: https://open-vsx.org/extension/PKief/material-icon-theme
Licensed under the MIT License. See LICENSE in this directory.
"@ | Set-Content (Join-Path $Dest "NOTICE")
Write-Host "Installed material icons $Version into $Dest"

<#
.SYNOPSIS
Builds Archival Sync for Windows: the Rust libraries, the C# bindings, the app and its installers.

.DESCRIPTION
1. cargo builds archival-sync-uniffi and archival-sync-explorer for each architecture.
2. uniffi-bindgen-cs (archival-dev's fork, pinned by commit) writes ArchivalSync.Core/Generated.
3. dotnet test runs ArchivalSync.Core.Tests; dotnet publish publishes the app per architecture.
4. Inno Setup writes apps/windows/dist/ArchivalSync-<arch>-setup.exe.
5. ArchivalSync.Appcast writes each installer's update feed, appcast-windows-<arch>.xml, beside it.

Files are signed when ARCHIVAL_SIGN_THUMBPRINT names a code-signing certificate in the store.
The update feeds are written when Directory.Build.props has an UpdatePublicKey and
SPARKLE_ED_PRIVATE_KEY holds the private half of that key.

-Cloud builds the app for the hosted service: setup connects the hosted service instead of
a bucket (archival-sync-uniffi's `cloud` feature), as `ARCHIVAL_SYNC_FEATURES=cloud` does on macOS.
Its installers are named ArchivalSync-cloud-<arch>-setup.exe and its feeds appcast-cloud-windows-<arch>.xml.

.EXAMPLE
./build.ps1                      # x64 and ARM64, with installers
./build.ps1 -Arch x64 -NoInstaller
./build.ps1 -Cloud               # the hosted service's app
#>
param(
    [ValidateSet('x64', 'arm64')]
    [string[]] $Arch = @('x64', 'arm64'),
    [string] $Configuration = 'Release',
    [switch] $NoInstaller,
    [switch] $NoTests,
    [switch] $Cloud
)

$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

# archival-dev/uniffi-bindgen-cs at tag v0.11.1+v0.31.0, the UniFFI version the crates use.
$BindgenRepo = 'https://github.com/archival-dev/uniffi-bindgen-cs'
$BindgenRev = '7b1aaae16388a8d1e739114a632f357e1926296e'

$Windows = $PSScriptRoot
$Root = (Resolve-Path "$Windows\..\..").Path
$Dist = Join-Path $Windows 'dist'
$Tools = Join-Path $Root 'target\tools'
$Triples = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }
$Rids = @{ x64 = 'win-x64'; arm64 = 'win-arm64' }
$Platforms = @{ x64 = 'x64'; arm64 = 'ARM64' }

function Step([string] $what) { Write-Host "==> $what" -ForegroundColor Cyan }

function Find-Tool([string] $name, [string[]] $places) {
    $found = Get-Command $name -ErrorAction SilentlyContinue
    if ($found) { return $found.Source }
    foreach ($place in $places) {
        if ($place -and (Test-Path $place)) { return $place }
    }
    throw "$name was not found; see apps/windows/README.md for the tools a build needs"
}

function Sign([string[]] $files) {
    $thumbprint = $env:ARCHIVAL_SIGN_THUMBPRINT
    if (-not $thumbprint -or -not $files) { return }
    $kits = "${env:ProgramFiles(x86)}\Windows Kits\10\bin"
    $signtool = Get-ChildItem $kits -Recurse -Filter signtool.exe -ErrorAction SilentlyContinue |
        Where-Object FullName -match '\\x64\\' | Sort-Object FullName -Descending | Select-Object -First 1
    if (-not $signtool) { throw 'signtool.exe was not found in the Windows SDK' }
    & $signtool.FullName sign /sha1 $thumbprint /fd sha256 /tr http://timestamp.digicert.com /td sha256 @files
}

Push-Location $Root
try {
    Step 'uniffi-bindgen-cs'
    $bindgen = Join-Path $Tools 'bin\uniffi-bindgen-cs.exe'
    $stamp = Join-Path $Tools 'uniffi-bindgen-cs.rev'
    if (-not (Test-Path $bindgen) -or (Get-Content $stamp -ErrorAction SilentlyContinue) -ne $BindgenRev) {
        cargo install uniffi-bindgen-cs --git $BindgenRepo --rev $BindgenRev --root $Tools --locked --force --target-dir (Join-Path $Tools 'build')
        Set-Content $stamp $BindgenRev
    }

    # PowerShell names are case-insensitive: a loop variable named $arch would overwrite $Arch.
    foreach ($cpu in $Arch) {
        Step "cargo build ($cpu)"
        $features = if ($Cloud) { @('--features', 'archival-sync-uniffi/cloud') } else { @() }
        cargo build --release --target $Triples[$cpu] -p archival-sync-uniffi -p archival-sync-explorer @features
    }

    Step 'C# bindings'
    $native = Join-Path $Root "target\$($Triples[$Arch[0]])\release\archival_sync_uniffi.dll"
    $generated = Join-Path $Windows 'ArchivalSync.Core\Generated'
    Remove-Item $generated -Recurse -Force -ErrorAction SilentlyContinue
    & $bindgen --library $native --out-dir $generated

    if (-not $NoTests) {
        Step 'dotnet test'
        dotnet test (Join-Path $Windows 'ArchivalSync.Core.Tests') -c $Configuration
    }

    $iscc = $null
    if (-not $NoInstaller) {
        $iscc = Find-Tool 'ISCC.exe' @(
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe")
    }
    $variant = if ($Cloud) { 'cloud-' } else { '' }
    $props = ([xml](Get-Content (Join-Path $Windows 'Directory.Build.props'))).Project.PropertyGroup
    $version = $props.Version | Select-Object -First 1
    $updateKey = "$($props.UpdatePublicKey | Select-Object -First 1)".Trim()

    foreach ($cpu in $Arch) {
        Step "dotnet publish ($cpu)"
        $release = Join-Path $Root "target\$($Triples[$cpu])\release"
        $out = Join-Path $Dist "$cpu\app"
        Remove-Item $out -Recurse -Force -ErrorAction SilentlyContinue
        dotnet publish (Join-Path $Windows 'ArchivalSync.App') -c $Configuration -r $Rids[$cpu] `
            -p:Platform=$($Platforms[$cpu]) -p:NativeDir=$release -p:Cloud=$("$([bool]$Cloud)".ToLower()) -o $out
        Copy-Item (Join-Path $release 'archival_sync_explorer.dll') (Join-Path $Dist "$cpu\archival_sync_explorer.dll") -Force
        Sign @((Join-Path $out 'ArchivalSync.exe'), (Join-Path $out 'archival_sync_uniffi.dll'), (Join-Path $Dist "$cpu\archival_sync_explorer.dll"))

        if ($iscc) {
            Step "installer ($cpu)"
            & $iscc /Q "/DArch=$cpu" "/DVersion=$version" "/DAppDir=$out" `
                "/DExplorerDll=$(Join-Path $Dist "$cpu\archival_sync_explorer.dll")" "/DOutputDir=$Dist" "/FArchivalSync-$variant$cpu-setup" `
                (Join-Path $Windows 'installer\archival-sync.iss')
            Sign @((Join-Path $Dist "ArchivalSync-$variant$cpu-setup.exe"))
            Write-Host "    $(Join-Path $Dist "ArchivalSync-$variant$cpu-setup.exe")"
        }
    }

    if ($iscc -and $updateKey) {
        if ($env:SPARKLE_ED_PRIVATE_KEY) {
            Step 'update feeds'
            # @() keeps one flag an array: splatting a string passes its characters.
            $edition = @(if ($Cloud) { '--cloud' })
            dotnet run --project (Join-Path $Windows 'ArchivalSync.Appcast') -c $Configuration -- $Dist $version @edition
        }
        else {
            Write-Warning 'SPARKLE_ED_PRIVATE_KEY is not set: no update feeds were written, so installed apps cannot be offered these installers.'
        }
    }
}
finally {
    Pop-Location
}

param([Parameter(Mandatory=$true)][string]$OutputDirectory, [switch]$Resume)
$ErrorActionPreference='Stop'
$project=[IO.Path]::GetFullPath((Split-Path -Parent $PSScriptRoot))
$output=[IO.Path]::GetFullPath($OutputDirectory)
if (-not $output.StartsWith($project+'\dist\',[StringComparison]::OrdinalIgnoreCase)) { throw 'Use a release directory under workspace/dist.' }
if (-not (Test-Path -LiteralPath $output -PathType Container)) { throw 'Prepare the frontend release directory first.' }
$catalog=Get-Content -LiteralPath (Join-Path $project 'resources/console-downloads.json') -Raw | ConvertFrom-Json
foreach($package in $catalog.packages | Where-Object release_asset) {
    $source=Join-Path $project ('local/downloads/'+$package.release_asset)
    if((Get-FileHash -LiteralPath $source).Hash -ine $package.sha256) { throw ('Core checksum mismatch: '+$package.id) }
    Copy-Item -LiteralPath $source -Destination (Join-Path $output $package.release_asset)
}
$runtime=Join-Path $project 'local/game-only-runtime.zip'
if((Get-FileHash -LiteralPath $runtime).Hash -ine (Get-Content -LiteralPath (Join-Path $project 'resources/game-only-package.sha256') -Raw).Trim()) { throw 'Game runtime checksum mismatch.' }
Copy-Item -LiteralPath $runtime -Destination $output
$archiver=Join-Path $project 'local/runtime/7zip/7z.exe'
if((Get-FileHash -LiteralPath $archiver).Hash -ine 'dc0493429fe28136fcb177a0e77c9875cbb3b0bff5f2f8eeba4df302e98cef76') { throw 'Source archiver checksum mismatch.' }
$sources=@(
    @('sunshine-game-only-source','63d35f702ee9e362e43263742981836ec0710384'),
    @('retroarch-game-only-source','69a4f0ea1e8aaf442ae4858f2e7f2b31a1776576'),
    @('dolphin-nunchuk-source','e0f0bfec5003270c6252a51d1eae6e6bbec6c3ed'),
    @('friend-sources/mupen-source','15bada85906593376e8fd697f1b0b3af3a20f512'),
    @('friend-sources/mgba-source','7a12d6d4b9acb14c0ae62c9166b6a2f3d08007f6'),
    @('friend-sources/beetle-source','fb70b69a1aef1f60d9fc139ab7df34a5742ccdfd'),
    @('friend-sources/ppsspp-source','cdf563b85c42c275ec2835a0883f48d63a9c9406'),
    @('friend-sources/cemu-source','a6fb0a48eb437a8a41c13b782ac8ae0433bf8f98'),
    @('friend-sources/moonlight-source','de2467e433821664cdd2224aad8c89a625be1ad9')
)
$utf8=New-Object Text.UTF8Encoding($false)
foreach($spec in $sources) {
    $source=Join-Path $project ('local/'+$spec[0])
    $name=Split-Path -Leaf $source
    $revision=git -C $source rev-parse HEAD
    if($LASTEXITCODE -ne 0 -or $revision -ne $spec[1]) { throw "Source revision mismatch: $name" }
    $submodules=@(git -C $source submodule status --recursive)
    # Mupen has one upstream gitlink without a .gitmodules entry, checked below.
    if($LASTEXITCODE -ne 0 -and $name -ne 'mupen-source') { throw "Cannot check source dependencies: $name" }
    $missing=@($submodules | Where-Object {$_ -match '^[-+U]'})
    if($name -eq 'dolphin-nunchuk-source') {
        # Upstream prebuilt Qt/FFmpeg bundles are unused by our LIBRETRO build.
        $missing=@($missing | Where-Object {$_ -notmatch '^-[0-9a-f]{40} Externals/(FFmpeg-bin|Qt)$'})
    }
    if($missing.Count) { throw "Uninitialized or mismatched source dependency: $name" }
    $paths=@(git -c core.quotepath=false -C $source ls-files --recurse-submodules)
    if($LASTEXITCODE -ne 0 -or -not $paths.Count) { throw "Cannot list source: $name" }
    if($name -eq 'mupen-source') {
        $prefix='mupen64plus-rsp-paraLLEl/lightning/gnulib/'
        $gnulib=Join-Path $source $prefix
        if((git -C $gnulib rev-parse HEAD) -ne 'e54b645fc6b8422562327443bda575c65d931fbd') { throw 'Mupen gnulib revision mismatch.' }
        $paths+=@(git -c core.quotepath=false -C $gnulib ls-files | ForEach-Object {$prefix+$_})
        if($LASTEXITCODE -ne 0) { throw 'Cannot list gnulib source.' }
    }
    # Include only the explicit project overlays, never arbitrary untracked
    # upstream files. New headers are not present in the upstream Git index.
    $overlayName = switch($name) {
        'dolphin-nunchuk-source' { 'Dolphin' }
        'sunshine-game-only-source' { 'Sunshine' }
        'retroarch-game-only-source' { 'RetroArch' }
        default { $null }
    }
    if($overlayName) {
        $overlay = Join-Path $project ('native/game-only/'+$overlayName)
        foreach($file in Get-ChildItem -LiteralPath $overlay -File -Recurse) {
            $relative = $file.FullName.Substring($overlay.Length+1).Replace('\','/')
            if($file.Name -eq 'changes.patch') { continue }
            $builtSource = Join-Path $source $relative
            if(-not (Test-Path -LiteralPath $builtSource -PathType Leaf)) { throw "Missing applied overlay: $overlayName/$relative" }
            if((Get-FileHash -LiteralPath $builtSource).Hash -ine (Get-FileHash -LiteralPath $file.FullName).Hash) { throw "Source overlay differs from build: $overlayName/$relative" }
            $paths += $relative
        }
    }
    $paths=@($paths | Where-Object { Test-Path -LiteralPath (Join-Path $source $_) -PathType Leaf } | Sort-Object -Unique)
    foreach($path in $paths) {
        if((Get-Item -LiteralPath (Join-Path $source $path) -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw "Linked source rejected: $path" }
    }
    $list=Join-Path $project ('local/release-source-'+$name+'.txt')
    [IO.File]::WriteAllLines($list,$paths,$utf8)
    $archive=Join-Path $output ($name+'.zip')
    if(Test-Path -LiteralPath $archive) {
        if(-not $Resume) { throw "Source archive already exists: $archive" }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        $zip=[IO.Compression.ZipFile]::OpenRead($archive)
        $sha=[Security.Cryptography.SHA256]::Create()
        try {
            $entries=@($zip.Entries | Where-Object {-not $_.FullName.EndsWith('/')})
            if($entries.Count -ne $paths.Count -or @(Compare-Object @($paths | Sort-Object) @($entries.FullName | Sort-Object)).Count) { throw "Source archive inventory changed: $name" }
            foreach($entry in $entries) {
                $stream=$entry.Open()
                try {$hash=([BitConverter]::ToString($sha.ComputeHash($stream))).Replace('-','')} finally {$stream.Dispose()}
                if($hash -ine (Get-FileHash -LiteralPath (Join-Path $source $entry.FullName)).Hash) { throw "Source archive contents changed: $name/$($entry.FullName)" }
            }
        } finally { $sha.Dispose(); $zip.Dispose() }
        Write-Output "Verified existing $name at $revision"
        continue
    }
    Push-Location $source
    try {
        & $archiver a -tzip -mx=1 -scsUTF-8 $archive ('@'+$list) | Out-Null
        if($LASTEXITCODE -ne 0) { throw "Source archive failed: $name" }
    } finally { Pop-Location }
    Write-Output "Prepared $name at $revision"
}
Copy-Item -LiteralPath (Join-Path $project 'docs/RELEASE-SOURCES.md') -Destination $output
Copy-Item -LiteralPath (Join-Path $project 'resources/controller-guides/REFERENCES.md') -Destination (Join-Path $output 'CONTROLLER-CREDITS.md')
Write-Output 'Optional release assets prepared. Scan the complete directory before upload.'

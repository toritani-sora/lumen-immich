[CmdletBinding()]
param(
    [string]$SourceDirectory = (Split-Path -Parent $PSScriptRoot),
    [string]$OutputDirectory = '',
    [switch]$PreflightOnly
)
$ErrorActionPreference = 'Stop'
$source = (Resolve-Path -LiteralPath $SourceDirectory).Path
$work = Join-Path (Split-Path -Parent $PSScriptRoot) '.build\winsetup'
[void][IO.Directory]::CreateDirectory($work)
if (!$OutputDirectory) { $OutputDirectory = $work }
$output = (Resolve-Path -LiteralPath $OutputDirectory).Path
$version = (Get-Item -LiteralPath "$source\Lumen.exe").VersionInfo.FileVersion
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw 'Missing file version on Lumen.exe' }
$setup = Join-Path $output "Lumen-Setup-$version-x64.exe"
if (!$PreflightOnly -and (Test-Path -LiteralPath $setup)) { throw "Already exists: $setup" }

# NSIS publishes this digest for nsis-3.13.zip on SourceForge.
# Use the identical archive cached by the Tauri project, without installing it.
$archive = Join-Path $work 'nsis-3.13-official.zip'
if (!(Test-Path -LiteralPath $archive)) {
    Invoke-WebRequest 'https://github.com/tauri-apps/binary-releases/releases/download/nsis-3.13/nsis-3.13.zip' -OutFile $archive
}
if ((Get-FileHash -LiteralPath $archive).Hash -ne 'BA63DFFC4410EE89193E1CB5A41989991BD77C61068DA17E3156D136B7B0B3D8') {
    throw 'NSIS archive digest mismatch.'
}
$scratch = Join-Path $work ([guid]::NewGuid().ToString('N'))
[void][IO.Directory]::CreateDirectory($scratch)
Expand-Archive -LiteralPath $archive -DestinationPath $scratch
$compiler = Join-Path $scratch 'nsis-3.13\makensis.exe'

# Only distributable files, never a development profile or signing keys.
$files = @(
    Get-Item -LiteralPath "$source\Lumen.exe","$source\RUST-LICENSES.txt","$source\LICENSE","$source\NOTICE"
    Get-ChildItem -LiteralPath $source -File -Filter '*.md'
    Get-ChildItem -LiteralPath "$source\static" -File | Where-Object { $_.Extension -in '.css','.html','.js','.json','.svg','.ttf','.txt','.wasm' }
    Get-ChildItem -LiteralPath "$source\samples" -File | Where-Object { $_.Extension -in '.dng','.jpg' }
    Get-ChildItem -LiteralPath "$source\models" -File | Where-Object { $_.Name -match '(\.onnx|\.onnx_data|\.txt|-LICENSE|-NOTICE|^denoise-model\.json)$' }
    Get-ChildItem -LiteralPath "$source\native" -File | Where-Object { $_.Name -match '^(DirectML.dll|onnxruntime.dll|onnxruntime_providers_shared.dll|LICENSE-MIT|LICENSE-APACHE|NOTICE|README.md|.*\.txt)$' }
    Get-ChildItem -LiteralPath "$source\native\lensfun","$source\native\onnx-notices" -File |
        Where-Object { $_.Name -match '(\.xml|\.txt|\.md|COPYING.CC_BY-SA_3.0)$' }
)
$paths = @($files | ForEach-Object {
    $path = $_.FullName.Substring($source.Length+1)
    if ($path -notmatch '^[A-Za-z0-9._\\-]+$' -or $path.Contains('..') -or ($_.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing unexpected payload: $path"
    }
    $path
})
foreach ($path in 'Lumen.exe','static\index.html','static\reset.js','static\themes.json','static\effects.json','static\draw.json','static\meters.wasm','native\lensfun\SHA256SUMS.txt','native\onnxruntime.dll','native\DirectML.dll','models\NAFNet-SIDD-64.onnx','models\lumen-raw.onnx','models\denoise-model.json','models\model.onnx_data') {
    if ($path -notin $paths) { throw "Missing installer file: $path" }
}
$size = [math]::Ceiling(($files | Measure-Object Length -Sum).Sum / 1024)
$dirs = @($paths | ForEach-Object { Split-Path -Path $_ -Parent } | Where-Object { $_ } | Sort-Object -Unique)
$manifest = Join-Path $scratch 'payload.nsh'
$lines = @(
    '!macro CheckFiles'
    foreach ($path in ($dirs + $paths)) { '  !insertmacro RequirePlainPath "$INSTDIR\' + $path + '"' }
    '!macroend'
    '!macro InstallFiles'
    $current = $null
    foreach ($path in $paths) {
        $dir = Split-Path -Path $path -Parent
        if ($current -ne $dir) {
            $current = $dir
            if ($dir) { '  SetOutPath "$INSTDIR\' + $dir + '"' } else { '  SetOutPath "$INSTDIR"' }
        }
        '  File "' + $source + '\' + $path + '"'
    }
    '!macroend'
    '!macro RemoveFiles'
    foreach ($path in $paths) { if ($path -ne 'Lumen.exe') { '  Delete "$INSTDIR\' + $path + '"' } }
    foreach ($dir in ($dirs | Sort-Object Length -Descending)) { '  RMDir "$INSTDIR\' + $dir + '"' }
    '!macroend'
)
[IO.File]::WriteAllLines($manifest,[string[]]$lines,[Text.UTF8Encoding]::new($true))
$opts = @('/NOCONFIG','/INPUTCHARSET','UTF8','/WX','/V2',"/DVERSION=$version","/DOUTPUT=$setup","/DLIST=$manifest","/DSIZE_KB=$size","/DAPPICON=$PSScriptRoot\Lumen.ico")
if ($PreflightOnly) { $opts += '/PPO' }
& $compiler @opts "$PSScriptRoot\windows.nsi" *> "$scratch\build.log"
if ($LASTEXITCODE) { Get-Content "$scratch\build.log" -Tail 12; throw 'NSIS compile failed' }
"NSIS $version  $($paths.Count) runtime files, $size KiB.  Build log: $scratch\build.log"
if ($PreflightOnly) { return }

# Check the compiled installer without running it or changing Windows settings.
$seven = Join-Path $env:ProgramFiles '7-Zip\7z.exe'
if (Test-Path -LiteralPath $seven) {
    $unpacked = Join-Path $scratch 'verify'
    & $seven x -y "-o$unpacked" $setup *> "$scratch\extract.log"
    if ($LASTEXITCODE) { Get-Content "$scratch\extract.log" -Tail 12; throw 'Installer extraction failed' }
    foreach ($path in $paths) {
        if ((Get-FileHash -LiteralPath "$source\$path").Hash -ne (Get-FileHash -LiteralPath "$unpacked\$path").Hash) {
            throw "Installer file digest mismatch: $path"
        }
    }
    "Verified $($paths.Count) installed file digests."
} else {
    Write-Warning '7-Zip is unavailable. The installer has not been independently extracted.'
}
Get-Item -LiteralPath $setup | Select-Object FullName,Length
Get-FileHash -LiteralPath $setup | Format-List

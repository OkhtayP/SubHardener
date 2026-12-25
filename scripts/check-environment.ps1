$ErrorActionPreference = 'Continue'

function Check-CommandVersion([string]$Name, [string[]]$Arguments = @('--version')) {
    $command = Get-Command $Name -ErrorAction SilentlyContinue
    if (-not $command) {
        Write-Host ("[MISSING] {0} not found on PATH" -f $Name) -ForegroundColor Red
        return $false
    }
    $output = & $Name @Arguments 2>&1 | Select-Object -First 1
    Write-Host ("[OK] {0}: {1}" -f $Name, $output) -ForegroundColor Green
    return $true
}

Write-Host "SubHardener environment check" -ForegroundColor Cyan
Write-Host "-----------------------------"
$rust = Check-CommandVersion 'rustc'
$cargo = Check-CommandVersion 'cargo'
$node = Check-CommandVersion 'node'
$npm = Check-CommandVersion 'npm'
$ffmpeg = Check-CommandVersion 'ffmpeg'
$ffprobe = Check-CommandVersion 'ffprobe'

if ($ffmpeg) {
    $hasSubtitleFilter = (& ffmpeg -hide_banner -filters 2>&1 | Select-String -Pattern '\bsubtitles\b' -Quiet)
    if ($hasSubtitleFilter) {
        Write-Host '[OK] FFmpeg subtitles filter detected' -ForegroundColor Green
    } else {
        Write-Host '[MISSING] FFmpeg subtitles filter (install a build with libass)' -ForegroundColor Red
    }
}

if (-not ($rust -and $cargo -and $node -and $npm -and $ffmpeg -and $ffprobe)) {
    Write-Host "`nInstall the missing prerequisites before running npm run tauri dev." -ForegroundColor Yellow
    exit 1
}

Write-Host "`nBasic command checks passed. This script does not verify Visual Studio Build Tools, WebView2, libass/HarfBuzz shaping, or actual video conversion." -ForegroundColor Yellow

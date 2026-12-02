# Offline tests with a real ZIP, a running copy of the probe as the old exe,
# and the built winzsh as the candidate. Only GitHub transport is stubbed.
param([string] $Target, [string] $NewExe, [string] $Version)
$ErrorActionPreference = 'Stop'
$update = Join-Path $PSScriptRoot '../src/self-update.ps1'
$dir = [IO.Path]::GetDirectoryName($Target)
$fixture = [IO.Path]::Combine([IO.Path]::GetDirectoryName($dir), 'release.zip')
$old = '2000.1.0-dev'
$sha = (Get-FileHash -LiteralPath $Target).Hash
$script:downloads = 0

function Release($tag, $pre, $draft = $false) {
    @{ tag_name = $tag; prerelease = $pre; draft = $draft; assets = @(
        @{name = 'winzsh-windows-x64.zip'; digest = 'sha256:' + ('0' * 64)}
    ) }
}
function Invoke-RestMethod($Uri) {
    if ($Uri -ceq 'https://api.github.com/repos/zztkm/winzsh/releases?per_page=100&page=1') {
        return ,$pageOne
    }
    if ($Uri -ceq 'https://api.github.com/repos/zztkm/winzsh/releases?per_page=100&page=2') {
        return ,$pageTwo
    }
    throw ('unexpected API request: ' + $Uri)
}
function Invoke-WebRequest($Uri, $OutFile) {
    if ($Uri -cne ('https://github.com/zztkm/winzsh/releases/download/v{0}/winzsh-windows-x64.zip' -f $Version)) {
        throw ('unexpected download: ' + $Uri)
    }
    if ($OutFile -cne 'winzsh-windows-x64.zip') { throw 'Expected a literal download basename' }
    $script:downloads++
    [IO.File]::Copy($fixture, [IO.Path]::Combine($PWD.Path, $OutFile))
}
function Assert-Check($current, $expected) {
    $result = & $update $Target $current $true
    if ($result -cne $expected -or $script:downloads) { throw ('Unexpected check result: ' + $result) }
}
function Assert-UnchangedOnError($message) {
    $failure = $null
    try { & $update $Target $old $false }
    catch { $failure = $_.Exception.Message }
    if (!$failure -or !$failure.Contains($message)) { throw ('Unexpected result: ' + $failure) }
    if ((Get-FileHash -LiteralPath $Target).Hash -ne $sha -or [IO.Directory]::GetFileSystemEntries($dir).Count -ne 1) {
        throw 'Failed update changed the installation'
    }
}

$pageOne = @(Release 'v2001.1.0-dev.2' $true) * 100
$pageTwo = @(
    Release 'v2000.12.0' $false
    Release 'v2001.1.0-dev.10' $true
    Release 'v2001.2.0' $false $true
    Release 'v2002.1.0-dev.1' $false
    Release 'v2002.1.0' $true
    Release 'v2003.01.0' $false
)
Assert-Check $old ('winzsh ' + $old + ' -> 2001.1.0-dev.10')
Assert-Check '2000.12.0' 'winzsh 2000.12.0: already up to date.'
Assert-Check '2002.1.0-dev' 'winzsh 2002.1.0-dev: already up to date.'
$pageTwo += Release 'v2001.1.0' $false
Assert-Check '2001.1.0-dev.10' 'winzsh 2001.1.0-dev.10 -> 2001.1.0'

$candidate = Release ('v' + $Version) ($Version.Contains('-dev'))
$pageOne = @($candidate)
$asset = $candidate.assets[0]
$asset.digest = $null
Assert-UnchangedOnError 'Missing winzsh-windows-x64.zip or SHA-256'
if ($downloads) { throw 'Downloaded without a digest' }

Add-Type -AssemblyName System.IO.Compression.FileSystem
$archive = [IO.Compression.ZipFile]::Open($fixture, 'Create')
try { $null = $archive.CreateEntry('../other.exe') } finally { $archive.Dispose() }
$asset.digest = 'sha256:' + ('0' * 64)
Assert-UnchangedOnError 'SHA-256 mismatch'
$asset.digest = 'sha256:' + (Get-FileHash -LiteralPath $fixture).Hash.ToLowerInvariant()
Assert-UnchangedOnError 'at the root of the ZIP'

function Add-Image($path) {
    $archive = [IO.Compression.ZipFile]::Open($fixture, 'Update')
    try {
        $null = [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $path, 'winzsh.exe')
    } finally { $archive.Dispose() }
    $asset.digest = 'sha256:' + (Get-FileHash -LiteralPath $fixture).Hash.ToLowerInvariant()
}
Add-Image $Target
Assert-UnchangedOnError ('Expected winzsh ' + $Version)
[IO.File]::Delete($fixture)
Add-Image $NewExe
# Deny sharing for delete. A failed ReplaceFile must leave the old exe usable.
$busy = [IO.File]::OpenRead($Target)
try { Assert-UnchangedOnError '' } finally { $busy.Dispose() }
& $update $Target $old $false
$backup = @([IO.Directory]::GetFiles($dir, '*.bak'))
$contents = [IO.Directory]::GetFileSystemEntries($dir)
if ($backup.Count -ne 1 -or (Get-FileHash -LiteralPath $backup[0]).Hash -ne $sha -or $contents.Count -ne 2) {
    throw ('Unexpected installation contents: ' + ($contents -join ', '))
}

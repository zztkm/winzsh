# Embedded in winzsh.exe and run with the system Windows PowerShell.
param([string] $Executable, [string] $InstalledVersion, [bool] $CheckOnly)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$env:PSModulePath = [IO.Path]::Combine($PSHOME, 'Modules')
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
[Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12

function Get-Version($tag) {
    if ($tag -cnotmatch '\Av(?<year>[1-9][0-9]{3})\.(?<month>[1-9]|1[0-2])\.(?<micro>0|[1-9][0-9]{0,19})(?<dev>-dev(?:\.(?<n>[1-9][0-9]{0,19}))?)?\z') { return }
    [pscustomobject]@{
        Tag = $tag; Year = [int]$Matches.year; Month = [int]$Matches.month
        Micro = [decimal]$Matches.micro; Stable = !$Matches.dev; Dev = [decimal]$Matches.n
        Assets = $null
    }
}

function Assert-Version($path, $version) {
    $line = & $path --version
    if ($LASTEXITCODE -ne 0 -or $line -isnot [string] -or $line -cne ('winzsh ' + $version)) {
        throw ('Expected winzsh {0} at {1}.' -f $version, $path)
    }
}

$installed = Get-Version ('v' + $InstalledVersion)
if (!$installed) { throw ('Unrecognized installed version: ' + $InstalledVersion) }
$assetName = 'winzsh-windows-x64.zip'
$request = @{ UseBasicParsing = $true; UserAgent = 'winzsh-self-update'; TimeoutSec = 60 }
$candidates = @(
    $installed # Including this in the comparison prevents downgrades.
    $page = 1
    do {
        $uri = 'https://api.github.com/repos/zztkm/winzsh/releases?per_page=100&page=' + $page
        $releases = Invoke-RestMethod @request -Uri $uri
        foreach ($release in $releases) {
            if ($release.draft) { continue }
            $v = Get-Version $release.tag_name
            if (!$v -or $v.Stable -eq $release.prerelease -or ($installed.Stable -and !$v.Stable)) { continue }
            $v.Assets = $release.assets
            $v
        }
        $page++
    } while ($releases.Count -eq 100)
)
$latest = $candidates | Sort-Object Year, Month, Micro, Stable, Dev -Descending | Select-Object -First 1
if ($latest.Tag -ceq $installed.Tag) {
    'winzsh {0}: already up to date.' -f $InstalledVersion
    return
}
$asset = @($latest.Assets | Where-Object { $_.name -ceq $assetName })
if ($asset.Count -ne 1 -or $asset[0].digest -cnotmatch '\Asha256:([a-f0-9]{64})\z') {
    throw ('Missing {0} or SHA-256 digest for {1}.' -f $assetName, $latest.Tag)
}
$digest = $Matches[1]
'winzsh {0} -> {1}' -f $InstalledVersion, $latest.Tag.Substring(1)
if ($CheckOnly) { return }

$parent = [IO.Path]::GetDirectoryName($Executable)
$id = [guid]::NewGuid().ToString('N')
$stage = [IO.Path]::Combine($parent, '.winzsh-update-' + $id)
$zip = [IO.Path]::Combine($stage, $assetName)
$image = [IO.Path]::Combine($stage, 'winzsh.exe')
$backup = '{0}.{1}.{2}.bak' -f $Executable, $InstalledVersion, $id
$null = [IO.Directory]::CreateDirectory($stage)
try {
    $uri = 'https://github.com/zztkm/winzsh/releases/download/{0}/{1}' -f $latest.Tag, $assetName
    # Windows PowerShell treats wildcard characters in -OutFile's parent as
    # a pattern. Change location literally and give it only a fixed basename.
    Push-Location -LiteralPath $stage
    try { Invoke-WebRequest @request -Uri $uri -OutFile $assetName }
    finally { Pop-Location }
    if ((Get-FileHash -Algorithm SHA256 -LiteralPath $zip).Hash -ne $digest) { throw 'ZIP SHA-256 mismatch.' }

    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead($zip)
    try {
        # Never unpack paths supplied by the archive into the installation.
        $entry = @($archive.Entries | Where-Object { $_.FullName -ceq 'winzsh.exe' })
        if ($entry.Count -ne 1) { throw 'Expected exactly one winzsh.exe at the root of the ZIP.' }
        [IO.Compression.ZipFileExtensions]::ExtractToFile($entry[0], $image)
    } finally { $archive.Dispose() }
    Assert-Version $image $latest.Tag.Substring(1)

    # Serialize the version recheck and replacement if two updaters race.
    $lock = [IO.FileStream]::new(($Executable + '.update.lock'), [IO.FileMode]::CreateNew,
        [IO.FileAccess]::Write, [IO.FileShare]::None, 1, [IO.FileOptions]::DeleteOnClose)
    try {
        Assert-Version $Executable $InstalledVersion
        # ReplaceFile can rename the mapped old image to a backup. Never
        # truncate an in-use exe, nor remove a backup needed for recovery.
        try { [IO.File]::Replace($image, $Executable, $backup) }
        catch {
            if (![IO.File]::Exists($Executable) -and [IO.File]::Exists($backup)) {
                [IO.File]::Move($backup, $Executable)
            }
            throw
        }
    } finally { $lock.Dispose() }
} finally {
    [IO.File]::Delete($zip)
    [IO.File]::Delete($image)
    [IO.Directory]::Delete($stage)
}
'Updated. Start winzsh again to use {0}. Previous executable: {1}' -f $latest.Tag, $backup

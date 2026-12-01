$classify = Join-Path $PSScriptRoot '../tools/is-prerelease.ps1'
foreach ($version in '2026.12.0-dev', '2026.12.0-dev.1', '2026.12.0-dev.10') {
    if (-not (& $classify -Tag "v$version" -PackageVersion $version)) {
        throw "Expected Pre-release for $version"
    }
}
if (& $classify -Tag 'v2027.1.0' -PackageVersion '2027.1.0') {
    throw 'Expected a stable release for the matching tag without a suffix'
}

function Assert-Rejected($tag, $version) {
    try { & $classify -Tag $tag -PackageVersion $version | Out-Null }
    catch { return }
    throw "Expected rejection: tag '$tag', package '$version'"
}
foreach ($version in '2026.12.0-dev.0', '2026.12.0-dev.01', '2026.12.0-dev.x',
                      '2026.12.0-rc.1', '2026.13.0', '2027.01.0') {
    Assert-Rejected "v$version" $version
}
Assert-Rejected 'v2026.12.0' '2026.12.0-dev.1'

# Return true for a dev release, false for stable; never publish an unknown tag.
param(
    [Parameter(Mandatory)][string] $Tag,
    [Parameter(Mandatory)][string] $PackageVersion
)

if ($Tag -cne "v$PackageVersion") {
    throw "Release tag '$Tag' does not match package version '$PackageVersion'."
}

if ($PackageVersion -cmatch '\A[1-9][0-9]{3}\.(?:[1-9]|1[0-2])\.(?:0|[1-9][0-9]*)(?<dev>-dev(?:\.[1-9][0-9]*)?)?\z') {
    return $Matches.ContainsKey('dev')
}
throw "Invalid winzsh release version: '$PackageVersion'."

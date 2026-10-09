$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Set-Location $Root
$Toml = Get-Content (Join-Path $Root 'Cargo.toml') -Raw
$VersionMatch = [regex]::Match($Toml, '(?m)^version\s*=\s*"([^"]+)"')
if (-not $VersionMatch.Success) { throw 'Could not read package version.' }
$Version = $VersionMatch.Groups[1].Value

$Dist = Join-Path $Root 'dist'
$Archive = Join-Path $Dist "canvas-for-agents-$Version-plugin.zip"
$Checksum = "$Archive.sha256"
$CredentialArchive = Join-Path $Dist "canvas-for-agents-$Version-credential-setup.zip"
$CredentialChecksum = "$CredentialArchive.sha256"
New-Item $Dist -ItemType Directory -Force | Out-Null
Remove-Item $Archive, $Checksum, $CredentialArchive, $CredentialChecksum -Force -ErrorAction SilentlyContinue

$Stage = Join-Path ([IO.Path]::GetTempPath()) "canvas-plugin-$([guid]::NewGuid())"
$CredentialStage = Join-Path ([IO.Path]::GetTempPath()) "canvas-credentials-$([guid]::NewGuid())"
try {
    New-Item $Stage, $CredentialStage -ItemType Directory -Force | Out-Null
    $Items = @('.claude-plugin', '.codex-plugin', '.env.example', '.gitignore', '.mcp.json', '.vercelignore', 'AGENTS.md', 'ARCHITECTURE.md', 'BENCHMARKS.md', 'CLAUDE.md', 'Cargo.lock', 'Cargo.toml', 'DECISIONS.md', 'INSTALL.md', 'LICENSE', 'README.md', 'RESEARCH.md', 'SECURE-CREDENTIALS.md', 'SPEC.md', 'api', 'assets', 'rustfmt.toml', 'scripts', 'skills', 'src', 'vercel.json')
    foreach ($Item in $Items) { Copy-Item -LiteralPath (Join-Path $Root $Item) -Destination $Stage -Recurse -Force }
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    [IO.Compression.ZipFile]::CreateFromDirectory($Stage, $Archive, [IO.Compression.CompressionLevel]::Optimal, $false)

    foreach ($Item in @('.env.example', 'INSTALL.md', 'SECURE-CREDENTIALS.md')) { Copy-Item -LiteralPath (Join-Path $Root $Item) -Destination $CredentialStage -Force }
    [IO.Compression.ZipFile]::CreateFromDirectory($CredentialStage, $CredentialArchive, [IO.Compression.CompressionLevel]::Optimal, $false)

    $Zip = [IO.Compression.ZipFile]::OpenRead($Archive)
    try { $Entries = @($Zip.Entries.FullName) } finally { $Zip.Dispose() }
    foreach ($Required in @('.claude-plugin/plugin.json', '.claude-plugin/marketplace.json', '.codex-plugin/plugin.json', '.mcp.json', 'Cargo.toml', 'Cargo.lock', 'LICENSE', 'rustfmt.toml', 'INSTALL.md', 'SECURE-CREDENTIALS.md', 'BENCHMARKS.md', 'skills/school/SKILL.md', 'skills/canvas-setup/SKILL.md', 'assets/canvas-logo.svg', 'src/lib.rs')) {
        if ($Entries -notcontains $Required) { throw "Package is missing $Required." }
    }
    $Forbidden = @($Entries | Where-Object { $_ -match '(^|/)(dist|target|\.git|\.vercel|__MACOSX)(/|$)|(^|/)(\.DS_Store|\._)|\.zip$|(^|/)\.env($|/)|(^|/)\.env\.(?!example(?:/|$))' })
    if ($Forbidden.Count) { throw "Package contains generated, secret, or operating-system debris: $($Forbidden -join ', ')" }

    $CredentialZip = [IO.Compression.ZipFile]::OpenRead($CredentialArchive)
    try { $CredentialEntries = @($CredentialZip.Entries.FullName) } finally { $CredentialZip.Dispose() }
    foreach ($Required in @('.env.example', 'INSTALL.md', 'SECURE-CREDENTIALS.md')) {
        if ($CredentialEntries -notcontains $Required) { throw "Credential setup bundle is missing $Required." }
    }
    if (@($CredentialEntries | Where-Object { $_ -notin @('.env.example', 'INSTALL.md', 'SECURE-CREDENTIALS.md') }).Count) { throw 'Credential setup bundle contains an unexpected file.' }
    $EnvText = [IO.File]::ReadAllText((Join-Path $CredentialStage '.env.example'))
    if ($EnvText -match '(^|=)(sk-|p_|[A-Za-z0-9]{32,})([^A-Za-z0-9]|$)') { throw 'Credential setup bundle contains a non-placeholder credential.' }

    Push-Location $Stage
    try {
        foreach ($Manifest in @('.claude-plugin/plugin.json', '.claude-plugin/marketplace.json', '.codex-plugin/plugin.json', '.mcp.json')) { Get-Content $Manifest -Raw | ConvertFrom-Json | Out-Null }
        & cargo check --locked --all-targets --all-features
        if ($LASTEXITCODE -ne 0) { throw 'cargo check failed.' }
        & cargo test --locked --quiet
        if ($LASTEXITCODE -ne 0) { throw 'cargo test failed.' }
        & cargo run --locked --quiet -- maintain --root .
        if ($LASTEXITCODE -ne 0) { throw 'canvas maintain failed.' }
    } finally { Pop-Location }
    $Hash = (Get-FileHash $Archive -Algorithm SHA256).Hash.ToLowerInvariant()
    "$Hash  $(Split-Path $Archive -Leaf)" | Set-Content $Checksum
    $Hash = (Get-FileHash $CredentialArchive -Algorithm SHA256).Hash.ToLowerInvariant()
    "$Hash  $(Split-Path $CredentialArchive -Leaf)" | Set-Content $CredentialChecksum
    Write-Output $Archive
    Write-Output $Checksum
    Write-Output $CredentialArchive
    Write-Output $CredentialChecksum
} finally {
    Remove-Item $Stage, $CredentialStage -Recurse -Force -ErrorAction SilentlyContinue
}

# Release NovaShot (lot 5.3) : npx tauri build + artefacts updater signés
# (minisign) + latest.json + publication sur le repo releases PUBLIC.
#
# Le code source reste privé : seuls le MSI, sa signature updater et le
# manifeste latest.json partent sur jeromebaudy64/nova-shot-releases.
# La clé privée updater vient de l'ENVIRONNEMENT (RULES §3 — jamais committée) :
#   $env:TAURI_SIGNING_PRIVATE_KEY_PATH = "$env:USERPROFILE\.tauri\novashot-updater.key"
#
# -SkipBuild : harnais (gardes + latest.json sans compiler / sans gh). Jamais en prod.
param(
    [Parameter(Mandatory = $true)][string]$Version,
    [string]$Notes = "",
    [string]$Repo = "jeromebaudy64/nova-shot-releases",
    [switch]$SkipBuild
)

$ErrorActionPreference = "Stop"
$repoRoot = Split-Path $PSScriptRoot -Parent
Set-Location $repoRoot

# Garde secrets : sans clé updater, tauri build ne signe pas — on refuse de
# publier un artefact que l'updater rejetterait.
if (-not $env:TAURI_SIGNING_PRIVATE_KEY -and -not $env:TAURI_SIGNING_PRIVATE_KEY_PATH) {
    Write-Error ("TAURI_SIGNING_PRIVATE_KEY(_PATH) absent. Exemple : " +
        '$env:TAURI_SIGNING_PRIVATE_KEY_PATH = "$env:USERPROFILE\.tauri\novashot-updater.key"')
    exit 1
}

# Le bundler Tauri 2 ne lit QUE TAURI_SIGNING_PRIVATE_KEY (contenu de la clé) —
# jamais le _PATH. Si seul le chemin est fourni, on charge le contenu ici (sinon
# « A public key has been found, but no private key » après un build complet).
if (-not $env:TAURI_SIGNING_PRIVATE_KEY -and $env:TAURI_SIGNING_PRIVATE_KEY_PATH) {
    if (-not (Test-Path -LiteralPath $env:TAURI_SIGNING_PRIVATE_KEY_PATH)) {
        Write-Error "Cle updater introuvable : $env:TAURI_SIGNING_PRIVATE_KEY_PATH"
        exit 1
    }
    $env:TAURI_SIGNING_PRIVATE_KEY = (Get-Content $env:TAURI_SIGNING_PRIVATE_KEY_PATH -Raw).Trim()
}
# Non-interactif : clé sans mot de passe sur ce poste → défaut vide (évite le
# prompt bloquant de tauri signer). Une clé protégée : poser la variable avant.
if ($null -eq $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD) {
    $env:TAURI_SIGNING_PRIVATE_KEY_PASSWORD = ""
}

# Cohérence : la version vit dans TROIS manifestes (package.json, src-tauri/Cargo.toml,
# src-tauri/tauri.conf.json) qui doivent rester alignés. On refuse de publier si l'un diverge
# de $Version - sinon release fantôme / updater comparant la mauvaise version.
$confVersion = (Get-Content (Join-Path $repoRoot "src-tauri/tauri.conf.json") -Raw | ConvertFrom-Json).version
$pkgVersion = (Get-Content (Join-Path $repoRoot "package.json") -Raw | ConvertFrom-Json).version
$cargoRaw = Get-Content (Join-Path $repoRoot "src-tauri/Cargo.toml") -Raw
# Première clé `version = "..."` du fichier = celle du [package] (les deps épinglent après).
$cargoMatch = [regex]::Match($cargoRaw, '(?m)^\s*version\s*=\s*"([^"]+)"')
$cargoVersion = if ($cargoMatch.Success) { $cargoMatch.Groups[1].Value } else { $null }

$manifests = [ordered]@{
    "src-tauri/tauri.conf.json" = $confVersion
    "package.json"              = $pkgVersion
    "src-tauri/Cargo.toml"      = $cargoVersion
}
$mismatch = $manifests.GetEnumerator() | Where-Object { $_.Value -ne $Version }
if ($mismatch) {
    $details = ($manifests.GetEnumerator() | ForEach-Object { "  $($_.Key) = $($_.Value)" }) -join "`n"
    Write-Error ("Versions désalignées (demandé ${Version}) - bump les 3 manifestes d'abord :`n" + $details)
    exit 1
}

# Build CPU (pas de CUDA / pas de build-gpu.ps1). NODE_OPTIONS vient de l'env appelant.
if (-not $SkipBuild) {
    & npx tauri build
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
}

$msiName = "NovaShot_${Version}_x64_en-US.msi"
$candidateDirs = @()
if ($env:CARGO_TARGET_DIR) {
    $candidateDirs += (Join-Path $env:CARGO_TARGET_DIR "release/bundle/msi")
}
$candidateDirs += (Join-Path $repoRoot "src-tauri/target/release/bundle/msi")

$bundleDir = $null
foreach ($dir in $candidateDirs) {
    if (Test-Path -LiteralPath (Join-Path $dir $msiName)) {
        $bundleDir = $dir
        break
    }
}
if (-not $bundleDir) {
    $tried = ($candidateDirs | ForEach-Object { "  $_" }) -join "`n"
    Write-Error ("MSI introuvable : $msiName. Cherche :`n" + $tried)
    exit 1
}

$msi = Join-Path $bundleDir $msiName
$sig = "$msi.sig"
if (-not (Test-Path -LiteralPath $sig)) {
    Write-Error "Signature updater introuvable ($sig) - createUpdaterArtifacts + cle requis."
    exit 1
}

# Manifeste updater : le plugin lit latest.json à la racine de la release.
# 0 clé privée dans ce JSON — signature = contenu trimé du .sig voisin.
$latest = @{
    version   = $Version
    notes     = $Notes
    pub_date  = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
    platforms = @{
        "windows-x86_64" = @{
            signature = (Get-Content -LiteralPath $sig -Raw).Trim()
            url       = "https://github.com/$Repo/releases/download/v$Version/NovaShot_${Version}_x64_en-US.msi"
        }
    }
}
$latestPath = Join-Path $bundleDir "latest.json"
$json = $latest | ConvertTo-Json -Depth 4
$utf8 = New-Object System.Text.UTF8Encoding $false
[System.IO.File]::WriteAllText($latestPath, $json, $utf8)

if (-not $SkipBuild) {
    $releaseNotes = if ($Notes) { $Notes } else { "NovaShot v$Version" }
    gh release create "v$Version" --repo $Repo --title "NovaShot v$Version" `
        --notes $releaseNotes $msi $sig $latestPath
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    Write-Output "Release v$Version publiee sur $Repo (MSI + signature + latest.json)."
} else {
    Write-Output "SkipBuild: latest.json written at $latestPath (no tauri build, no gh release)."
}

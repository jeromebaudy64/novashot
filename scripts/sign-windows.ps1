# Windows code-signing hook for NovaShot artifacts (phase 5.1 — INACTIVE by default).
#
# Called by Tauri (bundle.windows.signCommand) for EACH artifact (%1).
# Without NOVASHOT_SIGN_THUMBPRINT: no-op (exit 0) -> unsigned build, never a
# failure. With the variable set: signtool sign (SHA-256 + timestamp), and any
# failure fails the build loudly. Full procedure: docs/packaging.md.
# No fallback on another app's variables — NovaShot is a new product.
param(
    [string]$Path
)

if ([string]::IsNullOrWhiteSpace($Path)) {
    Write-Error "sign-windows: missing artifact path"
    exit 1
}

$thumbprint = $env:NOVASHOT_SIGN_THUMBPRINT
if ([string]::IsNullOrWhiteSpace($thumbprint)) {
    Write-Host "sign-windows: NOVASHOT_SIGN_THUMBPRINT not set - artifact left unsigned ($Path)"
    exit 0
}

$timestampUrl = $env:NOVASHOT_SIGN_TIMESTAMP_URL
if ([string]::IsNullOrWhiteSpace($timestampUrl)) {
    $timestampUrl = "http://timestamp.digicert.com"
}

# signtool : Windows SDK requis (PATH, ou chemin explicite via NOVASHOT_SIGN_TOOL).
$signtool = $env:NOVASHOT_SIGN_TOOL
if ([string]::IsNullOrWhiteSpace($signtool)) {
    $signtool = "signtool"
}

# Signature demandée : tout échec (outil absent, certificat introuvable, refus
# signtool) doit FAIRE ÉCHOUER le build — jamais un artefact non signé qui se
# fait passer pour signé (banc à blanc 2026-07-18 : l'exception
# non-terminante de PowerShell laissait sortir exit 0).
try {
    & $signtool sign /sha1 $thumbprint /fd SHA256 /tr $timestampUrl /td SHA256 $Path
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    exit 0
} catch {
    Write-Error "sign-windows: signing failed: $_"
    exit 1
}

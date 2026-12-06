param([Parameter(Mandatory)][string]$Stage)

$ErrorActionPreference = 'Stop'
foreach ($name in 'SM_HOST', 'SM_KEYPAIR_ALIAS', 'SM_CERT_SHA256', 'SM_API_KEY', 'SM_CLIENT_CERT_FILE_B64', 'SM_CLIENT_CERT_PASSWORD') {
    if ([string]::IsNullOrWhiteSpace([Environment]::GetEnvironmentVariable($name))) {
        throw "Configure $name in the windows-signing GitHub environment."
    }
}
$fingerprint = $env:SM_CERT_SHA256 -replace '[:\s]', ''
if ($fingerprint -notmatch '^[0-9a-fA-F]{64}$') { throw 'SM_CERT_SHA256 must contain the signing certificate SHA-256 fingerprint.' }
$files = foreach ($relativePath in 'HongHUD-D4.exe', 'bin/HongHUD-Overlay.exe') {
    (Get-Item -LiteralPath (Join-Path $Stage $relativePath)).FullName
}

$clientCert = Join-Path $env:RUNNER_TEMP ("digicert-{0}.p12" -f [guid]::NewGuid())
try {
    [IO.File]::WriteAllBytes($clientCert, [Convert]::FromBase64String($env:SM_CLIENT_CERT_FILE_B64))
    $env:SM_CLIENT_CERT_FILE = $clientCert
    foreach ($file in $files) {
        & smctl sign --simple --keypair-alias $env:SM_KEYPAIR_ALIAS --input $file --digalg SHA256 --timestamp --exit-non-zero-on-fail
        if ($LASTEXITCODE -ne 0) { throw "DigiCert signing failed for $file (exit $LASTEXITCODE)." }
        $signature = Get-AuthenticodeSignature -LiteralPath $file
        if ($signature.Status -ne 'Valid' -or $signature.SignatureType -ne 'Authenticode' -or !$signature.TimeStamperCertificate) {
            throw "Expected a valid timestamped Authenticode signature on $file (status $($signature.Status))."
        }
        if ($signature.SignerCertificate.GetCertHashString('SHA256') -ne $fingerprint) {
            throw "Unexpected publisher certificate on $file."
        }
        Write-Output "Verified $file signed by $($signature.SignerCertificate.Subject)"
    }
} finally {
    if (Test-Path -LiteralPath $clientCert) { Remove-Item -LiteralPath $clientCert -Force }
    Remove-Item Env:SM_CLIENT_CERT_FILE -ErrorAction SilentlyContinue
}

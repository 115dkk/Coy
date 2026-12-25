# Makes the key that signs Coy's Android app, once, and puts it into the repository's secrets.
#
#   irm https://raw.githubusercontent.com/115dkk/Coy/main/scripts/phone/signing-key.ps1 | iex
#
# Android replaces an app only with one that the same key has signed. So this key is made once and kept: the file and its password go into
# a folder of yours, and nobody else gets them. GitHub's secrets can be written and not read, so that folder is the only copy.
# Runs in the PowerShell of Windows 10 and 11 and in PowerShell 7.
param(
    [string]$Repository = '115dkk/Coy',
    # Not among the documents, which OneDrive may carry away.
    [string]$Folder = (Join-Path ([Environment]::GetFolderPath('UserProfile')) 'Coy signing key'),
    # Only makes the file, and puts nothing into the repository.
    [switch]$Local
)
$ErrorActionPreference = 'Stop'
$store = Join-Path $Folder 'coy-android.p12'
$note = Join-Path $Folder 'password.txt'

if (Test-Path -LiteralPath $store) {
    Write-Host "The key is there already, and is used again: $store"
    $password = (Get-Content -LiteralPath $note -TotalCount 1).Trim()
}
else {
    $bytes = New-Object byte[] 24
    $random = [Security.Cryptography.RandomNumberGenerator]::Create()
    $random.GetBytes($bytes)
    $random.Dispose()
    $password = -join ($bytes | ForEach-Object { $_.ToString('x2') })

    # In the PowerShell of Windows, Create() gives a key of the older kind, which does not go into the file.
    $rsa = if ($PSVersionTable.PSEdition -eq 'Core') { [Security.Cryptography.RSA]::Create(4096) } else { New-Object Security.Cryptography.RSACng 4096 }
    $request = New-Object Security.Cryptography.X509Certificates.CertificateRequest('CN=Coy', $rsa, [Security.Cryptography.HashAlgorithmName]::SHA256, [Security.Cryptography.RSASignaturePadding]::Pkcs1)
    $now = [DateTimeOffset]::UtcNow
    # An app can be installed for as long as its certificate is good. Android asks for 25 years at least.
    $certificate = $request.CreateSelfSigned($now.AddDays(-1), $now.AddYears(50))
    $file = $certificate.Export([Security.Cryptography.X509Certificates.X509ContentType]::Pkcs12, $password)
    New-Item -ItemType Directory -Force -Path $Folder | Out-Null
    [IO.File]::WriteAllBytes($store, $file)
    [IO.File]::WriteAllText($note, "$password`r`n`r`nThis is the password of coy-android.p12, the key that signs Coy's Android app. Keep a copy of this folder where nobody else gets it.`r`nWithout it no installed app can be updated any more.`r`n")
    Write-Host "The key is made: $store"
}

$key = [Convert]::ToBase64String([IO.File]::ReadAllBytes($store))
if ($Local) { return }
if (-not (Get-Command gh -ErrorAction SilentlyContinue)) {
    Write-Host ''
    Write-Host "GitHub's program gh is not here. Get it with: winget install GitHub.cli"
    Write-Host 'Open a new window, sign in with: gh auth login'
    Write-Host 'Then run this once more. The key stays the same.'
    return
}
# By the standard input, so that neither is in the list of processes.
$key | gh secret set COY_ANDROID_KEYSTORE --repo $Repository
if ($LASTEXITCODE) { throw "gh could not write the secret. Sign in with 'gh auth login' as somebody who may, and run this once more." }
$password | gh secret set COY_ANDROID_KEYSTORE_PASSWORD --repo $Repository
if ($LASTEXITCODE) { throw 'gh could not write the second secret. Run this once more.' }
Write-Host ''
Write-Host "Done. The next release of $Repository has the Android app."
Write-Host "Keep a copy of this folder where nobody else gets it: $Folder"

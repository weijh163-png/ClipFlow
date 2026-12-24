param(
    [string]$Address,
    [string]$Destination = (Join-Path $PSScriptRoot '本机配对证书'),
    [Security.SecureString]$Password
)

$ErrorActionPreference = 'Stop'
if (!$Address) {
    $socket = [Net.Sockets.UdpClient]::new()
    try {
        $socket.Connect('192.0.2.1', 9)
        $suggestion = $socket.Client.LocalEndPoint.Address.IPAddressToString
    } catch { $suggestion = '' } finally { $socket.Dispose() }
    $Address = Read-Host "输入与手机互通的电脑 IPv4 地址（回车使用 $suggestion）"
    if (!$Address) { $Address = $suggestion }
}
$ip = $null
if (![Net.IPAddress]::TryParse($Address, [ref]$ip) -or $ip.AddressFamily -ne [Net.Sockets.AddressFamily]::InterNetwork) {
    throw '请输入有效的局域网 IPv4 地址。'
}
$bytes = $ip.GetAddressBytes()
if (!($bytes[0] -eq 10 -or ($bytes[0] -eq 172 -and $bytes[1] -ge 16 -and $bytes[1] -le 31) -or ($bytes[0] -eq 192 -and $bytes[1] -eq 168))) {
    throw '请使用局域网私有 IPv4 地址。'
}
$Address = $ip.IPAddressToString

$found = Get-Command openssl.exe -ErrorAction SilentlyContinue
$openssl = if ($found) { $found.Source } else { Join-Path $env:ProgramFiles 'Git/usr/bin/openssl.exe' }
if (!(Test-Path -LiteralPath $openssl -PathType Leaf)) { throw '未找到 OpenSSL，请通过软件选择已有的受信 PFX / P12 证书。' }
if (Test-Path -LiteralPath $Destination) { throw '输出文件夹已存在。请保留旧证书，并为新证书指定另一个空位置。' }
if (!$Password) { $Password = Read-Host '为电脑证书设置密码（至少 8 位）' -AsSecureString }
if ($Password.Length -lt 8) { throw '证书密码至少需要 8 位。' }
$work = Join-Path ([IO.Path]::GetTempPath()) ('stock-mobile-cert-' + [Guid]::NewGuid().ToString('N'))
$null = New-Item -ItemType Directory -Path $work
$pfxPasswordName = 'FINANCE_ASSISTANT_MOBILE_EXPORT_PASSWORD'
$before = [Environment]::GetEnvironmentVariable($pfxPasswordName, 'Process')
function Invoke-CertificateTool([string[]]$Parameters) {
    & $openssl @Parameters
    if ($LASTEXITCODE -ne 0) { throw '证书生成或校验失败。' }
}

try {
    $rootKey = Join-Path $work 'issuer.key'
    $root = Join-Path $work 'issuer.pem'
    $leafKey = Join-Path $work 'server.key'
    $leaf = Join-Path $work 'server.pem'
    $csr = Join-Path $work 'server.csr'
    $extensions = Join-Path $work 'server.ext'
    $pfx = Join-Path $work 'server.pfx'
    $publicCert = Join-Path $work 'phone.cer'
    @"
basicConstraints=critical,CA:FALSE
keyUsage=critical,digitalSignature,keyEncipherment
extendedKeyUsage=serverAuth
subjectAltName=IP:$Address
"@ | Set-Content -LiteralPath $extensions -Encoding Ascii
    Invoke-CertificateTool @('req','-x509','-newkey','rsa:2048','-nodes','-sha256','-days','365',
        '-subj',"/CN=Finance Assistant $Address",'-addext','basicConstraints=critical,CA:TRUE,pathlen:0',
        '-addext','keyUsage=critical,keyCertSign,cRLSign','-keyout',$rootKey,'-out',$root)
    Invoke-CertificateTool @('req','-new','-newkey','rsa:2048','-nodes','-subj',"/CN=$Address",'-keyout',$leafKey,'-out',$csr)
    Invoke-CertificateTool @('x509','-req','-in',$csr,'-CA',$root,'-CAkey',$rootKey,'-CAcreateserial',
        '-extfile',$extensions,'-sha256','-days','360','-out',$leaf)
    Invoke-CertificateTool @('verify','-CAfile',$root,'-purpose','sslserver','-verify_ip',$Address,$leaf)
    $pointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($Password)
    try { [Environment]::SetEnvironmentVariable($pfxPasswordName, [Runtime.InteropServices.Marshal]::PtrToStringBSTR($pointer), 'Process') }
    finally { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($pointer) }
    Invoke-CertificateTool @('pkcs12','-export','-in',$leaf,'-inkey',$leafKey,'-certfile',$root,'-out',$pfx,'-passout',"env:$pfxPasswordName")
    Invoke-CertificateTool @('x509','-in',$root,'-outform','DER','-out',$publicCert)
    $null = New-Item -ItemType Directory -Path $Destination
    Copy-Item -LiteralPath $pfx -Destination (Join-Path $Destination '电脑摘要证书.pfx')
    Copy-Item -LiteralPath $publicCert -Destination (Join-Path $Destination '手机信任证书.cer')
    Write-Output "配对证书已生成，地址为 $Address。"
    Write-Output '电脑选择 PFX 并输入刚设置的密码。手机只安装 CER 文件。'
} finally {
    [Environment]::SetEnvironmentVariable($pfxPasswordName, $before, 'Process')
    Get-ChildItem -LiteralPath $work -File | ForEach-Object { Remove-Item -LiteralPath $_.FullName -ErrorAction SilentlyContinue }
    Remove-Item -LiteralPath $work -ErrorAction SilentlyContinue
}

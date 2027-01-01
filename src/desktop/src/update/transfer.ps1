# Windows PowerShell 5.1. Only the official service may fall back to GitHub.
$Releases = 'https://github.com/HongHUD/HongHUD-D4/releases'

function Get-UpdateMirror([string]$base, [string]$version) {
    if (!$base -or ![StringComparer]::Ordinal.Equals($base, $env:HUD_OFFICIAL_BASE)) { return }
    if (!$version) { return "$Releases/latest/download/latest.json" }
    return "$Releases/download/$version/HongHUD-D4-$version-windows-x64.zip"
}

function Get-UpdateDigest([string]$Path, [IO.Stream]$Stream) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        if ($Path) { $Stream = [IO.File]::OpenRead($Path) }
        return [BitConverter]::ToString($sha.ComputeHash($Stream)).Replace('-','')
    } finally {
        $sha.Dispose()
        if ($Path -and $Stream) { $Stream.Dispose() }
    }
}

function StableVersion([string]$s) {
    if ($s -cnotmatch '\Av(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\.(0|[1-9][0-9]{0,4})\z') { throw 'Invalid stable version' }
    $v = [version]$s.Substring(1)
    if ($v.Major -gt 65535 -or $v.Minor -gt 65535 -or $v.Build -gt 65535) { throw 'Invalid stable version' }
    $v
}

function Request([string]$url) {
    $r = [Net.HttpWebRequest]::Create($url)
    $r.UserAgent = 'HongHUD-D4/1.0 (Windows updater)'
    $r.AllowAutoRedirect = $false
    $r.Timeout = 25000
    $r.ReadWriteTimeout = 45000
    $r
}

function Get-ReleaseResponse([string]$url, [long]$offset = 0) {
    $github = $url.StartsWith("$Releases/", [StringComparison]::Ordinal)
    for ($i=0; $i -le 3; $i++) {
        $req = Request $url
        if ($offset) { $req.AddRange($offset) }
        $res = $req.GetResponse()
        if ([int]$res.StatusCode -notin 301,302,303,307,308) { return $res }
        try {
            $target = [uri]$res.Headers['Location']
            # /latest/download first resolves to the same repository's tag.
            $tagged = $url -ceq "$Releases/latest/download/latest.json" -and
                $target.Host -eq 'github.com' -and !$target.Query -and !$target.Fragment -and
                $target.AbsolutePath -cmatch '\A/HongHUD/HongHUD-D4/releases/download/v[0-9]+\.[0-9]+\.[0-9]+/latest\.json\z'
            if (!$github -or !$target.IsAbsoluteUri -or $target.Scheme -ne 'https' -or
                !$target.IsDefaultPort -or $target.UserInfo -or
                (!$tagged -and $target.Host -notin 'release-assets.githubusercontent.com','objects.githubusercontent.com','github-releases.githubusercontent.com')) {
                throw 'Unexpected redirect'
            }
            $url = $target.AbsoluteUri
        } finally { $res.Dispose() }
    }
    throw 'Too many redirects'
}

# A retryable error describes the transport, never an invalid signature, hash,
# path or disk write. Keep the response stream and any signed URL out of logs.
function Get-TransferError($exception) {
    $script:status.http = 0
    $script:status.wait = 0
    for ($e=$exception; $e; $e=$e.InnerException) {
        if ($e -is [Net.WebException]) {
            if ($e.Response) {
                try {
                    $http = [int]$e.Response.StatusCode
                    $script:status.http = $http
                    $after = $e.Response.Headers['Retry-After']
                    if ($after -match '^\d+$') {
                        $script:status.wait = [int][Math]::Min(86400.0, [double]$after)
                    } elseif ($after) {
                        $date = [DateTimeOffset]::MinValue
                        if ([DateTimeOffset]::TryParse($after, [ref]$date)) {
                            $script:status.wait = [int][Math]::Max(0.0, [Math]::Ceiling(($date - [DateTimeOffset]::UtcNow).TotalSeconds))
                        }
                    }
                    if ($http -eq 429) { return 'limited' }
                    if ($http -eq 404) { return 'missing' }
                    if ($http -eq 408 -or $http -ge 500) { return 'network' }
                    return 'http'
                } finally { $e.Response.Dispose() }
            }
            if ($e.Status -in 'TrustFailure','SecureChannelFailure') { return 'tls' }
            if ($e.Status -eq 'Timeout') { return 'timeout' }
            return 'network'
        }
        if ($e -is [Net.Sockets.SocketException]) { return 'network' }
        if ($e -is [IO.IOException] -and $script:status.code -eq 'write' -and
            ($e.HResult -band 0xffff) -in 32,33) { return 'locked' }
    }
    if ($script:status.code -eq 'reading') { return 'network' }
    return $script:status.code
}

function Wait-Transfer([int]$seconds, $owner) {
    for ($i=0; $i -lt $seconds; $i++) {
        if ($owner -and $owner.HasExited) { throw 'Download paused' }
        Start-Sleep -Seconds 1
    }
    # Clients often check at the same time immediately after publication.
    Start-Sleep -Milliseconds (Get-Random -Minimum 0 -Maximum 500)
}

function Invoke-Transfer($primary, $alternate, $owner, [scriptblock]$operation) {
    $mirror = $false
    for ($attempt=1; $attempt -le 4; $attempt++) {
        $script:status.attempt = $attempt
        $script:status.source = if ($mirror) { 'github' } else { 'primary' }
        $script:status.http = 0
        $script:status.wait = 0
        $script:status.code = 'response'
        if ($owner -and $owner.HasExited) { throw 'Download paused' }
        try {
            $url = if ($mirror) { $alternate } else { $primary }
            return (& $operation $url)
        } catch {
            $code = Get-TransferError $_.Exception
            $script:status.code = $code
            if ($attempt -eq 4 -or $code -notin 'network','timeout','limited','missing') { throw }
            # A long maintenance window rules out an immediate retry on this
            # server. The approved alternate can still serve the same release.
            $switch = !$mirror -and $alternate -and
                ($attempt -ge 2 -or $code -in 'missing','limited' -or $script:status.wait -gt 60)
            if ($code -eq 'missing' -and !$switch) { throw }
            if ($switch) { $mirror = $true }
            $delay = [int][Math]::Pow(2, $attempt-1)
            if (!$switch) {
                $delay = [Math]::Max($delay, [int]$script:status.wait)
                if ($code -eq 'limited' -and !$script:status.wait) { $delay = 30 }
                if ($delay -gt 60) { throw }
            }
            $script:status.wait = $delay
            $script:status.switching = [bool]$switch
            Report progress 'retry'
            Wait-Transfer $delay $owner
            $script:status.switching = $false
        }
    }
}

function Manifest($base, $key) {
    $script:status.stage = 'manifest'
    $mirror = Get-UpdateMirror $base
    $bytes = Invoke-Transfer "$base/latest.json" $mirror $null {
        param($url)
        $res = Get-ReleaseResponse $url
        try {
            if ([int]$res.StatusCode -ne 200 -or $res.ContentLength -gt 32768) { throw 'Invalid manifest response' }
            $reader = [IO.BinaryReader]::new($res.GetResponseStream())
            $script:status.code = 'reading'
            $data = $reader.ReadBytes(32769)
            if ($res.ContentLength -gt 0 -and $data.Length -lt $res.ContentLength) { throw 'Incomplete manifest' }
            $script:status.code = 'response'
            if (!$data.Length -or $data.Length -gt 32768) { throw 'Invalid manifest response' }
            return ,$data
        } finally { $res.Dispose() }
    }
    $script:status.code = 'signature'
    $utf8 = [Text.UTF8Encoding]::new($false, $true)
    $envelope = $utf8.GetString($bytes) | ConvertFrom-Json
    if ($envelope.payload -isnot [string] -or $envelope.signature -isnot [string]) { throw 'Invalid update envelope' }
    $body = [Convert]::FromBase64String($envelope.payload)
    $sig = [Convert]::FromBase64String($envelope.signature)
    $rsa = [Security.Cryptography.RSA]::Create()
    try {
        $rsa.FromXmlString($key)
        if (!$rsa.VerifyData($body,$sig,[Security.Cryptography.HashAlgorithmName]::SHA256,[Security.Cryptography.RSASignaturePadding]::Pkcs1)) { throw 'Invalid update signature' }
    } finally { $rsa.Dispose() }
    $m = $utf8.GetString($body) | ConvertFrom-Json
    # Do not let PowerShell coerce strings or round fractional byte counts.
    if (($m.schema -isnot [int] -and $m.schema -isnot [long]) -or $m.schema -ne 1 -or
        $m.version -isnot [string] -or $m.sha256 -isnot [string] -or $m.sha256 -cnotmatch '\A[a-f0-9]{64}\z' -or
        ($m.size -isnot [int] -and $m.size -isnot [long]) -or $m.size -le 0 -or $m.size -gt 2GB) {
        throw 'Invalid update metadata'
    }
    $null = StableVersion $m.version
    $m
}

# A filter driver may briefly hold a newly written file without delete sharing.
# Do not retry permission or data errors, or replace an existing undo copy.
function Invoke-FileChange([scriptblock]$action, [string]$receipt, [int]$retries=3) {
    for ($attempt=0; ; $attempt++) {
        try { & $action; return }
        catch [IO.IOException] {
            $code = $_.Exception.GetBaseException().HResult -band 0xffff
            if ($code -notin 32,33 -or $attempt -ge $retries -or
                ($receipt -and [IO.File]::Exists($receipt))) { throw }
            Start-Sleep -Milliseconds (25 -shl $attempt)
        }
    }
}

# A pre-existing cache path could be a hard link. Never truncate or append
# to its underlying file. Detach the partial bytes before resuming a download.
function Open-DownloadFile($file, [long]$offset) {
    if ($offset) {
        Assert-LocalItem $file
        $fresh = $file + '.' + [guid]::NewGuid().ToString('N')
        try {
            Invoke-FileChange { [IO.File]::Copy($file,$fresh) } $fresh 6
            Invoke-FileChange { [IO.File]::Replace($fresh,$file,[NullString]::Value) } $null 6
        } finally {
            if ([IO.File]::Exists($fresh)) { [IO.File]::Delete($fresh) }
        }
        return Invoke-FileChange { [IO.File]::Open($file,'Append','Write','Read') } $null 6
    }
    if ([IO.File]::Exists($file)) {
        Assert-LocalItem $file
        Invoke-FileChange { [IO.File]::Delete($file) } $null 6
    }
    return [IO.File]::Open($file,'CreateNew','Write','Read')
}

function Download($url, $file, [long]$size, $hash, $owner=$null, $alternate=$null) {
    $script:status.stage = 'download'
    $script:status.total = $size
    Invoke-Transfer $url $alternate $owner {
        param($address)
        $script:status.code = 'write'
        $offset = if ([IO.File]::Exists($file)) { (Get-Item -LiteralPath $file).Length } else { 0L }
        if ($offset -gt $size) { [IO.File]::Delete($file); $offset=0L }
        $script:status.received = $offset
        if ($offset -eq $size) { return }
        $script:status.code = 'response'
        $res = Get-ReleaseResponse $address $offset
        try {
            if ([int]$res.StatusCode -eq 206) {
                if ($res.Headers['Content-Range'] -ne "bytes $offset-$($size-1)/$size") { throw 'Invalid resume offset' }
            } elseif ([int]$res.StatusCode -eq 200) { $offset=0L }
            else { throw 'Unexpected download response' }
            if ($res.ContentLength -ge 0 -and $res.ContentLength -ne ($size-$offset)) { throw 'Unexpected package length' }
            $script:status.code = 'write'
            $out = Open-DownloadFile $file $offset
            try {
                $stream = $res.GetResponseStream()
                $buf = New-Object byte[] 131072
                $last = -1
                while ($true) {
                    $script:status.code = 'reading'
                    $n = $stream.Read($buf,0,$buf.Length)
                    if (!$n) { break }
                    $script:status.code = 'response'
                    if ($offset + $n -gt $size) { throw 'Excess package data' }
                    if ($owner -and $owner.HasExited) { throw 'Download paused' }
                    $script:status.code = 'write'
                    $out.Write($buf,0,$n)
                    $offset += $n
                    $script:status.received = $offset
                    $pct = [int][Math]::Floor(100*$offset/$size)
                    if ($pct -ne $last) { Report progress "$pct%"; $last=$pct }
                }
                if ($offset -ne $size) { throw 'Incomplete download' }
                $script:status.code = 'write'
                $out.Flush()
            } finally { $out.Dispose() }
        } finally { $res.Dispose() }
    }
    $script:status.stage = 'verify'
    $script:status.code = 'checksum'
    if ((Get-Item -LiteralPath $file).Length -ne $size -or
        (Get-UpdateDigest -Path $file) -ne $hash) {
        [IO.File]::Delete($file)
        throw 'Package checksum mismatch'
    }
}

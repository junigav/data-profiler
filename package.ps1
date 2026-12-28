# PC 버전 배포용 zip을 만든다. 명령어는 build.cmd이며 아래 옵션을 그대로 쓸 수 있다. dist\pc의 접속 설정과 측정 결과도 담으므로 받는 사람을 확인하고 전달한다.
#   .\package.ps1            빌드한 뒤 패키지 생성
#   .\package.ps1 -NoBuild   이미 빌드한 결과로 생성
#   .\package.ps1 -Clean     접속 설정과 측정 결과를 뺀 패키지 생성(외부 전달용)
#   .\package.ps1 -Ip 주소    localhost 대신 넣을 주소 지정(기본값은 이 PC의 IP)
param([switch]$NoBuild, [switch]$Clean, [string]$Ip)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
if (-not $NoBuild) { & "$PSScriptRoot\build.ps1" -NoPackage }

$exe = "$PSScriptRoot\target\release\data-profiler.exe"
if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)) -match '(?i)vcruntime140\.dll') {
    throw 'data-profiler.exe needs vcruntime140.dll. Check .cargo\config.toml and rebuild.'
}
$ver = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\desktop\Cargo.toml"), '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
$name = "data-profiler-pc-$ver-$(Get-Date -Format yyyyMMdd)$(if ($Clean) { '-clean' })"
$out = "$PSScriptRoot\dist\package"
$stage = "$PSScriptRoot\target\package\$name"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Force $out, "$stage\drivers", "$stage\lib" | Out-Null

Copy-Item $exe $stage
Copy-Item "$PSScriptRoot\사용안내.txt" $stage
Copy-Item "$PSScriptRoot\dist\pc\lib\dq-jdbc.jar" "$stage\lib"
Copy-Item "$PSScriptRoot\drivers\*.jar" "$stage\drivers"
Copy-Item "$PSScriptRoot\dist\pc\runtime" $stage -Recurse

if (-not $Clean) {
    New-Item -ItemType Directory -Force "$stage\config", "$stage\results" | Out-Null
    Copy-Item "$PSScriptRoot\dist\pc\results\*.json" "$stage\results"
    $cfg = "$PSScriptRoot\dist\pc\config\connections.json"
    if (Test-Path $cfg) {
        if (-not $Ip) {
            $Ip = Get-NetIPConfiguration | Where-Object { $_.IPv4DefaultGateway } | ForEach-Object { $_.IPv4Address.IPAddress } | Select-Object -First 1
        }
        if (-not $Ip) { throw 'Cannot find the IP address of this PC. Use -Ip.' }
        # 접속 주소의 localhost를 이 PC의 IP로 바꾼다. 암호화된 비밀번호는 다른 PC에서 풀 수 없으므로 비운다.
        $t = [IO.File]::ReadAllText($cfg)
        $t = [regex]::Replace($t, '(?i)(?<=(//|@|HOST\s*=\s*))(localhost|127\.0\.0\.1)(?=[:/)\s])', $Ip)
        $t = [regex]::Replace($t, '"dpapi:[0-9a-f]*"', '""')
        [IO.File]::WriteAllText("$stage\config\connections.json", $t)
        Write-Output "HOST localhost -> $Ip"
    }
}

$zip = "$out\$name.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Add-Type -AssemblyName System.IO.Compression.FileSystem
[IO.Compression.ZipFile]::CreateFromDirectory($stage, $zip, 'Optimal', $true, [Text.Encoding]::UTF8)
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash
[IO.File]::WriteAllText("$zip.sha256", "$hash  $name.zip`r`n")
Write-Output "PACKAGE $zip $([math]::Round((Get-Item $zip).Length / 1MB, 1))MB"
Write-Output "SHA256 $hash"

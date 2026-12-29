# 웹 버전과 PC 버전을 함께 만들고 배포용 zip까지 만든다. 결과물은 dist 폴더에 생긴다.
#   -NoPackage  zip은 만들지 않는다
param([switch]$NoPackage)
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$env:Path = "$env:USERPROFILE\.cargo\bin;$env:Path"
cargo build --release -p dq-web --target wasm32-unknown-unknown
if ($LASTEXITCODE) { throw 'web build failed' }
# 웹용 연결 코드를 만든다. 도구 버전은 Cargo.lock의 wasm-bindgen과 같아야 한다.
$ver = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\Cargo.lock"), 'name = "wasm-bindgen"\s+version = "([^"]+)"').Groups[1].Value
$wb = "$PSScriptRoot\target\tools\bin\wasm-bindgen.exe"
if (-not (Test-Path $wb) -or (& $wb --version) -ne "wasm-bindgen $ver") {
    cargo install wasm-bindgen-cli --version $ver --locked --force --root target\tools
    if ($LASTEXITCODE) { throw 'wasm-bindgen install failed' }
}
& $wb --target no-modules --no-typescript --out-dir target\web target\wasm32-unknown-unknown\release\dq_web.wasm
if ($LASTEXITCODE) { throw 'wasm-bindgen failed' }
cargo build --release -p dq-desktop
if ($LASTEXITCODE) { throw 'desktop build failed' }
New-Item -ItemType Directory -Force dist\web, dist\pc | Out-Null
$u = [Text.UTF8Encoding]::new($false)
function Get-Part($n) { [IO.File]::ReadAllText("$PSScriptRoot\web\ui\$n", $u) }
$wasm = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$PSScriptRoot\target\web\dq_web_bg.wasm"))
$glue = [Convert]::ToBase64String([IO.File]::ReadAllBytes("$PSScriptRoot\target\web\dq_web.js"))
$release = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\변경이력.txt", $u), '(?m)^\d+\.\d+\.\d+ \(\d{4}-\d\d-\d\d\)').Value
if (-not $release) { throw 'No version in the history file' }
$html = (Get-Part 'index.html').Replace('/*VERSION*/', $release).Replace('/*STYLE*/', (Get-Part 'style.css')).Replace('/*COMMON*/', (Get-Part 'common.js')).Replace('/*APP*/', (Get-Part 'app.js')).Replace('/*WASM*/', $wasm).Replace('/*GLUE*/', $glue)
[IO.File]::WriteAllText("$PSScriptRoot\dist\web\index.html", $html, $u)
# 실행 중인 exe는 덮어쓸 수 없지만 이름은 바꿀 수 있다. 바꿔 둔 파일은 다음 빌드 때 지운다.
Get-ChildItem dist\pc\*.old -ErrorAction SilentlyContinue | Remove-Item -ErrorAction SilentlyContinue
$exe = 'dist\pc\data-profiler.exe'
try { Copy-Item target\release\data-profiler.exe $exe -Force -ErrorAction Stop }
catch {
    Rename-Item $exe "data-profiler.$(Get-Date -Format yyyyMMddHHmmss).old"
    Copy-Item target\release\data-profiler.exe $exe
    Write-Output 'NOTE: the running program was kept; restart it to use the new version'
}

# JDBC 연결 모듈과 전용 Java 실행 환경(JDK 17 이상이 JAVA_HOME에 있어야 한다)
if (-not $env:JAVA_HOME) { throw 'JAVA_HOME is not set' }
$jdk = Join-Path $env:JAVA_HOME 'bin'
New-Item -ItemType Directory -Force target\jdbc, dist\pc\lib, dist\pc\drivers, dist\pc\config | Out-Null
& "$jdk\javac.exe" '-Xlint:-options' --release 8 -encoding UTF-8 -d target\jdbc jdbc\src\dq\jdbc\Bridge.java
if ($LASTEXITCODE) { throw 'javac failed' }
& "$jdk\jar.exe" cf dist\pc\lib\dq-jdbc.jar -C target\jdbc .
if ($LASTEXITCODE) { throw 'jar failed' }
if (-not (Test-Path target\runtime)) {
    & "$jdk\jlink.exe" --add-modules 'java.base,java.sql,java.sql.rowset,java.naming,java.management,java.security.jgss,java.logging,java.xml,java.transaction.xa,jdk.net,jdk.security.jgss,jdk.charsets,jdk.unsupported,jdk.crypto.ec' --strip-debug --no-header-files --no-man-pages --compress zip-6 --output target\runtime
    if ($LASTEXITCODE) { throw 'jlink failed' }
}
if (-not (Test-Path dist\pc\runtime)) { Copy-Item target\runtime dist\pc\runtime -Recurse }
# 사용자가 넣은 드라이버와 접속 설정은 건드리지 않고 없는 드라이버만 채운다
Get-ChildItem drivers\*.jar | Where-Object { -not (Test-Path "dist\pc\drivers\$($_.Name)") } | Copy-Item -Destination dist\pc\drivers
Get-ChildItem dist\pc, dist\web | Select-Object FullName, Length | Out-Host
if (-not $NoPackage) { & "$PSScriptRoot\package.ps1" -NoBuild }

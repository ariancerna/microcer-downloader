# Compila la app y crea en dist\ la versión portable y el instalador.
# Necesita Rust y, para el instalador, Inno Setup 6.
$ErrorActionPreference = 'Stop'
$raiz = Split-Path $PSScriptRoot
$dist = Join-Path $raiz 'dist'
# Con CARGO_TARGET_DIR se puede compilar en otra carpeta mientras la app está abierta.
$salida = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $raiz 'target' }
$programa = Join-Path $salida 'release\MicrocerDownloader.exe'

if ((Get-Content "$raiz\Cargo.toml" -Raw) -notmatch '(?m)^version = "([^"]+)"') { throw 'Cargo.toml no tiene versión' }
$version = $Matches[1]

Push-Location $raiz
try { cargo build --release --locked } finally { Pop-Location }
if ($LASTEXITCODE) { throw 'La compilación falló' }

$licencias = Join-Path $salida 'licencias.txt'
& "$PSScriptRoot\licencias.ps1" $licencias

$portable = Join-Path $dist 'Microcer Downloader'
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item $programa, $licencias, "$PSScriptRoot\portable.txt" $portable
# El tar de Windows también crea .zip, y con las rutas que entiende cualquier programa.
& "$env:SystemRoot\System32\tar.exe" -a -cf "$dist\MicrocerDownloader-$version-portable.zip" -C $dist 'Microcer Downloader'
if ($LASTEXITCODE) { throw 'La versión portable no se pudo crear' }
Remove-Item $portable -Recurse

$iscc = @("$env:LOCALAPPDATA\Programs", ${env:ProgramFiles(x86)}, $env:ProgramFiles) |
    ForEach-Object { Join-Path $_ 'Inno Setup 6\ISCC.exe' } |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw 'La versión portable está lista. Para el instalador falta Inno Setup 6: winget install JRSoftware.InnoSetup' }
& $iscc /Qp "/DVersion=$version" "/DOrigen=$programa" "/DLicencias=$licencias" "$PSScriptRoot\microcer.iss"
if ($LASTEXITCODE) { throw 'El instalador no se pudo crear' }

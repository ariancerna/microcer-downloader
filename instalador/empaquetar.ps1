# Compila la app y crea en dist\ la versión portable. Necesita Rust.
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

$portable = Join-Path $dist 'Microcer Downloader'
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item $programa, "$PSScriptRoot\portable.txt" $portable
# El tar de Windows también crea .zip, y con las rutas que entiende cualquier programa.
& "$env:SystemRoot\System32\tar.exe" -a -cf "$dist\MicrocerDownloader-$version-portable.zip" -C $dist 'Microcer Downloader'
if ($LASTEXITCODE) { throw 'La versión portable no se pudo crear' }
Remove-Item $portable -Recurse

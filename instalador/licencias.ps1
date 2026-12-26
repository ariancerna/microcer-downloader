# Reúne las licencias de las bibliotecas incluidas en el ejecutable.
param([Parameter(Mandatory)][string]$Salida)
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.Encoding]::UTF8
Push-Location (Split-Path $PSScriptRoot)
try {
    # Solo lo que acaba dentro del programa: ni pruebas ni herramientas de compilación.
    $arbol = cargo tree --locked -e normal,no-proc-macro --target x86_64-pc-windows-msvc --prefix none --format '{p}'
    if ($LASTEXITCODE) { throw 'cargo tree falló' }
    $datos = cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
    if ($LASTEXITCODE) { throw 'cargo metadata falló' }
} finally { Pop-Location }

$usadas = @{}
foreach ($linea in $arbol) { $n, $v = $linea -split ' '; $usadas["$n $($v.TrimStart('v'))"] = $true }
$bibliotecas = $datos.packages | Where-Object { $_.source -and $usadas["$($_.name) $($_.version)"] } | Sort-Object name
if ($bibliotecas.Count -lt 50) { throw 'Faltan bibliotecas en la lista' }

$texto = New-Object Text.StringBuilder
[void]$texto.AppendLine(@"
Microcer Downloader
===================

$(Get-Content "$PSScriptRoot\..\LICENSE" -Raw)

Bibliotecas incluidas
=====================

Slint se usa con su licencia gratuita (Royalty-free 2.0): https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md

"@)
$grupos = [ordered]@{}
foreach ($b in $bibliotecas) {
    $origen = if ($b.repository) { $b.repository } else { "https://crates.io/crates/$($b.name)" }
    [void]$texto.AppendLine("$($b.name) $($b.version) | $($b.license) | $origen")
    # Los archivos de Slint describen también sus otras licencias, que aquí no se usan.
    if ($b.license -match 'Slint') { continue }
    Get-ChildItem (Split-Path $b.manifest_path) -File |
        Where-Object Name -Match '^(LICEN[CS]E|COPYING|COPYRIGHT|NOTICE|UNLICENSE)' | ForEach-Object {
            $contenido = [IO.File]::ReadAllText($_.FullName).Trim() -replace "`r", ''
            $clave = $contenido -replace '\s+', ' '
            if (-not $grupos.Contains($clave)) { $grupos[$clave] = @{ texto = $contenido; de = @() } }
            $grupos[$clave].de += $b.name
        }
}
foreach ($g in $grupos.Values) {
    [void]$texto.AppendLine("`n$('-' * 78)`n$(($g.de | Select-Object -Unique) -join ', ')`n`n$($g.texto)")
}
[IO.File]::WriteAllText($Salida, ($texto.ToString() -replace "`r", '' -replace "`n", "`r`n"), (New-Object Text.UTF8Encoding $true))
"$($bibliotecas.Count) bibliotecas, $($grupos.Count) textos"

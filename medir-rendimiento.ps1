# Mide el arranque (hasta ver la ventana y hasta poder escribir) y el tiempo de cada frame mientras baja por el
# archivo 40 líneas por frame, con un archivo pequeño, uno de 100 000 líneas y un texto de 20 MB. Con ajustes aparte
# (APPDATA propio), nunca los del usuario. La ventana va en el segundo monitor (cambia $ventana si el tuyo es otro).
# Límites (no empeorar, decidido en el hito 15): si una cifra se pasa, sale en rojo.
# Uso: .\medir-rendimiento.ps1 [exe…]   (por defecto target\release\forja.exe). Tarda ~50 s por exe.
param([string[]]$Exes = @("$PSScriptRoot\target\release\forja.exe"))
$tmp = Join-Path $env:TEMP 'forja-rendimiento'
$proj = Join-Path $tmp 'proj'
New-Item -ItemType Directory -Force $proj | Out-Null
Set-Content -Encoding utf8 (Join-Path $proj 'a.rs') "fn main() {`n    println!(`"hola`");`n}"
if (-not (Test-Path "$proj\grande.rs")) {
    $linea = "    let valor_{0} = calcular({0}, `"texto de prueba`"); // comentario"
    [IO.File]::WriteAllLines("$proj\grande.rs", [string[]](0..99999 | ForEach-Object { $linea -f $_ }))
    $l = 'registro: 2026-12-26 10:00:00 INFO todo va bien en el módulo de prueba, sin novedad' * 1
    [IO.File]::WriteAllLines("$proj\enorme.txt", [string[]](1..230000 | ForEach-Object { $l }))
}
$ventana = '[0,1930,10,2870,1030]'
$limites = @{
    'a.rs'       = @{ ventana = 300; escribir = 500; p95 = 5 }
    'grande.rs'  = @{ ventana = 300; escribir = 700; p95 = 50 }
    'enorme.txt' = @{ ventana = 300; escribir = 700; p95 = 5 }
}
$p = ($proj -replace '\\', '/')
foreach ($exe in $Exes) {
    foreach ($f in 'a.rs', 'grande.rs', 'enorme.txt') {
        # Tres veces y la mejor de cada cifra: el equipo en uso mete ruido (otras ventanas, disco, antivirus).
        $mejor = [ordered]@{}
        foreach ($vez in 1..3) {
            $ad = Join-Path $tmp 'ad'
            Remove-Item -Recurse -Force $ad -ErrorAction SilentlyContinue
            New-Item -ItemType Directory -Force "$ad\forja" | Out-Null
            Set-Content -Encoding utf8 "$ad\forja\ajustes.json" "{`"window`":$ventana,`"trusted`":[`"$p`"],`"open_last`":true,`"session`":{`"root`":`"$p`",`"files`":[`"$p/$f`"],`"active`":0}}"
            $env:APPDATA = $ad
            $out = Join-Path $tmp 'cifras.txt'
            Remove-Item $out -ErrorAction SilentlyContinue
            $proc = Start-Process $exe -ArgumentList '--medir', '2', "`"$out`"" -PassThru
            if (-not $proc.WaitForExit(20000)) { Stop-Process -Id $proc.Id -Force; "$f : no acabó en 20 s"; continue }
            foreach ($l in Get-Content -Encoding UTF8 $out) {
                $m = [regex]::Match($l, '^(.*?) ([\d.]+)( ms.*)?$')
                if (-not $m.Success) { continue }
                $k, $v = $m.Groups[1].Value, [double]$m.Groups[2].Value
                if (-not $mejor.Contains($k) -or $v -lt $mejor[$k]) { $mejor[$k] = $v }
            }
        }
        "== $f (la mejor de 3)"
        foreach ($k in $mejor.Keys) {
            $l = '{0} {1:N2}' -f $k, $mejor[$k]
            $max = $limites[$f][$k]
            if ($max -and $mejor[$k] -gt $max) { Write-Host "$l   (se pasa de $max ms)" -ForegroundColor Red } else { $l }
        }
    }
}

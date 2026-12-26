# Mide la RAM privada de Forja en reposo (diseño 7, un archivo pequeño, sin extensiones), en ventana pequeña y
# maximizada en un segundo monitor de 1920×1080 a la derecha (cambia $ventanas si el tuyo es otro). Con ajustes aparte (APPDATA propio), nunca los del usuario.
# Uso: .\medir-ram.ps1 [exe…]   (por defecto target\release\forja.exe). Tarda ~10 s por exe.
param([string[]]$Exes = @("$PSScriptRoot\target\release\forja.exe"))
$tmp = Join-Path $env:TEMP 'forja-medir'
$proj = Join-Path $tmp 'proj'
New-Item -ItemType Directory -Force $proj | Out-Null
Set-Content -Encoding utf8 (Join-Path $proj 'a.rs') "fn main() {`n    println!(`"hola`");`n}"
$ventanas = @{ 'pequeña' = '[0,2120,100,3020,700]'; 'maximizada' = '[1,1920,0,3840,1032]' }
foreach ($exe in $Exes) {
    foreach ($v in 'pequeña', 'maximizada') {
        $ad = Join-Path $tmp 'ad'
        Remove-Item -Recurse -Force $ad -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Force "$ad\forja" | Out-Null
        $p = ($proj -replace '\\', '/')
        Set-Content -Encoding utf8 "$ad\forja\ajustes.json" "{`"muted`":[`"instalar`"],`"window`":$($ventanas[$v]),`"trusted`":[`"$p`"],`"open_last`":true,`"session`":{`"root`":`"$p`",`"files`":[`"$p/a.rs`"],`"active`":0}}"
        $env:APPDATA = $ad
        $proc = Start-Process $exe -PassThru
        Start-Sleep 6
        $proc.Refresh()
        '{0,-60} {1,-10} {2:N1} MB' -f $exe, $v, ($proc.PrivateMemorySize64 / 1MB)
        Stop-Process -Id $proc.Id -Force
        Start-Sleep 1
    }
}

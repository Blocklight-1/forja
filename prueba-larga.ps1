# Prueba de uso largo: Forja repite durante 50 s un ciclo de uso (abrir archivos, escribir y deshacer, imagen, PDF,
# terminal, cerrarlo todo) y aquí se mide su RAM privada cada 2 s. Si al final ha crecido más de 3 MB respecto al
# principio (pasado el arranque), algo no se suelta. Con ajustes aparte (APPDATA propio), nunca los del usuario.
# Uso: .\prueba-larga.ps1 [exe]   Tarda ~1 minuto.
param([string]$Exe = "$PSScriptRoot\target\release\forja.exe")
$tmp = Join-Path $env:TEMP 'forja-prueba-larga'
Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue
$proj = Join-Path $tmp 'proj'
New-Item -ItemType Directory -Force $proj, "$tmp\ad\forja" | Out-Null
Set-Content -Encoding utf8 "$proj\a.rs" "fn main() {`n    println!(`"hola`");`n}"
Set-Content -Encoding utf8 "$proj\b.md" "# Notas`n`nTexto de prueba."
Set-Content -Encoding utf8 "$proj\c.txt" (("línea de prueba con texto " * 4 + "`n") * 20000)
Copy-Item "$PSScriptRoot\crates\app\assets\forja.png" "$proj\d.png"
$pdf = "%PDF-1.4`n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj`n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj`n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 595 842]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj`n4 0 obj<</Length 36>>stream`nBT /F1 24 Tf 72 700 Td (Hola) Tj ET`nendstream endobj`n5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj`ntrailer<</Root 1 0 R>>`n%%EOF`n"
[IO.File]::WriteAllText("$proj\e.pdf", $pdf)
$p = $proj -replace '\\', '/'
Set-Content -Encoding utf8 "$tmp\ad\forja\ajustes.json" "{`"window`":[0,2120,100,3020,700],`"trusted`":[`"$p`"],`"session`":{`"root`":`"$p`",`"files`":[],`"active`":0}}"
$env:APPDATA = "$tmp\ad"
$proc = Start-Process $Exe -ArgumentList '--prueba-larga', '50' -PassThru
$samples = @()
for ($t = 2; $t -le 54; $t += 2) {
    Start-Sleep 2
    $proc.Refresh()
    if ($proc.HasExited) { break }
    $samples += [pscustomobject]@{ s = $t; mb = [math]::Round($proc.PrivateMemorySize64 / 1MB, 1) }
}
if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force }
$samples | ForEach-Object { '{0,3} s  {1,6} MB' -f $_.s, $_.mb }
# Mínimos, pasado el arranque: lo que queda aunque se suelte todo lo que se puede soltar.
$ini = ($samples | Where-Object { $_.s -ge 14 -and $_.s -le 24 } | Measure-Object mb -Minimum).Minimum
$fin = ($samples | Where-Object { $_.s -ge 38 -and $_.s -le 50 } | Measure-Object mb -Minimum).Minimum
$crece = [math]::Round($fin - $ini, 1)
"Mínimo de 14-24 s: {0:N1} MB; de 38-50 s: {1:N1} MB; crece {2} MB" -f $ini, $fin, $crece
if ($crece -gt 3) { 'MAL: la memoria crece con el uso'; exit 1 } else { 'BIEN: la memoria no crece con el uso' }

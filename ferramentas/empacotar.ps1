<#
.SYNOPSIS
  Gera dist\EditBD.exe (release) e confere que ele abre com o título e a versão certos.

.DESCRIPTION
  1. cargo build --release -p editbd
  2. copia para dist\EditBD.exe
  3. confere a versão gravada no recurso do .exe contra o Cargo.toml
  4. abre o .exe com uma pasta de dados descartável, lê o título da janela e fecha

  Use -SemTeste para pular o passo 4 (CI sem área de trabalho).
#>
param([switch]$SemTeste)

$ErrorActionPreference = 'Stop'
$raiz = Split-Path -Parent $PSScriptRoot
Set-Location $raiz

# Toolchain GNU instalado por scoop (se existir). Em outras máquinas, o PATH normal vale.
$extras = @(
    "$HOME\scoop\apps\mingw\current\bin",
    "$HOME\scoop\apps\rustup\current\.cargo\bin"
) | Where-Object { Test-Path $_ }
if ($extras) { $env:PATH = ($extras -join ';') + ';' + $env:PATH }

$versao = (Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"').Matches[0].Groups[1].Value
Write-Host "EditBD $versao"

# O cargo escreve o progresso no stderr; no PowerShell 5.1 isso viraria erro com 'Stop'.
$padrao = $ErrorActionPreference
$ErrorActionPreference = 'Continue'
cargo build --release -p editbd 2>&1 | ForEach-Object { "$_" }
$codigo = $LASTEXITCODE
$ErrorActionPreference = $padrao
if ($codigo -ne 0) { throw "cargo build falhou (código $codigo)" }

New-Item -ItemType Directory -Force dist | Out-Null
$exe = Join-Path $raiz 'dist\EditBD.exe'
Copy-Item 'target\release\editbd.exe' $exe -Force

$info = (Get-Item $exe).VersionInfo
$gravada = $info.ProductVersion
if (-not $gravada) { $gravada = $info.FileVersion }
if ($gravada -and -not $gravada.StartsWith($versao)) {
    throw "Versão do recurso do .exe ($gravada) difere do Cargo.toml ($versao)"
}
Write-Host "Recurso do .exe: $gravada"

if (-not $SemTeste) {
    $dados = Join-Path $env:TEMP ("editbd-pacote-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory $dados | Out-Null
    $env:EDITBD_DADOS = $dados
    $p = Start-Process -FilePath $exe -PassThru
    try {
        $titulo = ''
        for ($i = 0; $i -lt 40 -and -not $p.HasExited; $i++) {
            Start-Sleep -Milliseconds 250
            $p.Refresh()
            $titulo = $p.MainWindowTitle
            if ($titulo) { break }
        }
        if ($p.HasExited) { throw "O EditBD fechou sozinho (código $($p.ExitCode))" }
        if ($titulo -ne "EditBD $versao") { throw "Título da janela inesperado: '$titulo'" }
        Write-Host "Janela aberta: $titulo"
        Start-Sleep -Seconds 2
        if (-not (Test-Path (Join-Path $dados 'conexoes.cofre'))) { throw "O cofre não foi criado" }
    }
    finally {
        if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }
        Remove-Item Env:EDITBD_DADOS -ErrorAction SilentlyContinue
        Remove-Item $dados -Recurse -Force -ErrorAction SilentlyContinue
    }
}

$tam = [math]::Round((Get-Item $exe).Length / 1MB, 2)
$hash = (Get-FileHash $exe -Algorithm SHA256).Hash
Write-Host "OK: $exe ($tam MB)"
Write-Host "SHA-256: $hash"

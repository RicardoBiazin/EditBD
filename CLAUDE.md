# EditBD — notas para quem mexe no código

Editor de scripts SQL multi-banco em Rust (egui), Windows, repositório público MIT.

## Estrutura

- `crates/nucleo` (`editbd-nucleo`): tudo que não é tela. `cofre`/`dpapi` (conexões cifradas), `autosalvar` (sessão e arquivos), `lexico` + `divisor` (script → comandos), `drivers/*` (um por banco, todos atrás do trait `banco::Driver`), `trabalhador` (uma thread por conexão), `metadados`, `gerador`, `exportar`, `autocompletar`.
- `crates/app` (`editbd`): interface. `app.rs` (estado, abas, arquivos, auto save, cofre, conexões), `eventos.rs` (executar, eventos do trabalhador, catálogo, geradores), `ui/*` (painéis e diálogos), `estado.rs`, `tema.rs`, `destaque.rs`, `prefs.rs`.

## Regras do projeto

- **Versão num lugar só:** `version` em `[workspace.package]` do `Cargo.toml` da raiz. Ao mudar: atualizar o `CHANGELOG.md` (um teste confere a seção `## [x.y.z]`), rodar `ferramentas\empacotar.ps1`, commitar, `git tag vx.y.z`, push, e criar a Release no GitHub com `dist\EditBD.exe` anexado.
- **A UI nunca fala com o banco direto.** Tudo passa por `Trabalhador` (`Pedido`/`Evento`). Driver novo = implementar `Driver` e registrar em `banco::conectar`.
- **Senhas:** só no tipo `Segredo` (zera ao descartar, `Debug` mostra `***`). A interface guarda a conexão sem senha (`ConexaoViva.cfg`); a senha existe no cofre e dentro da thread do trabalhador. Nada de senha em log, erro ou autosave.
- **Cofre:** formato `EDBD` documentado em `cofre.rs`; o cabeçalho inteiro entra como AAD. Mudou o formato? Suba `VERSAO` do formato e mantenha a leitura da anterior.
- Texto da interface e dos comentários em português.

## Ambiente de desenvolvimento (Windows)

Toolchain **GNU** (sem MSVC). Com scoop:

```powershell
$env:PATH = "$HOME\scoop\apps\mingw\current\bin;$HOME\scoop\apps\rustup\current\.cargo\bin;" + $env:PATH
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check
```

`aws-lc-rs` e `ring` aparecem no grafo de dependências (tiberius). `tls::iniciar_cripto()` instala o provedor `ring` no processo; chame antes de qualquer TLS.

## Testes

- `cargo test --workspace`: unitários e `tests/sqlite.rs` (SQLite embutido, sem servidor).
- `tests/servidores.rs`: PostgreSQL, MariaDB, SQL Server e Oracle, todos `#[ignore]`. Suba `docker-compose.testes.yml` e defina `EDITBD_TESTE_*_URL` (veja o topo do arquivo).
- Testes e execuções manuais usam `EDITBD_DADOS` apontando para uma pasta descartável: **nunca** toque no cofre real de `%APPDATA%\EditBD`.
- `cargo run -p editbd-nucleo --example semear_cofre -- <pasta> <arquivo.db>` cria um cofre de teste com uma conexão SQLite.

## Armadilhas conhecidas

- egui 0.38: `Panel::show` (não `show_inside`), `ctx.all_styles_mut`, `Id::unique`. Veja o código-fonte em `~/.cargo/registry` quando uma API não bater.
- Mensagens do Windows postadas com `PostMessage` ao `.exe` servem para teclas sem modificador e `F5`; mouse e Ctrl não chegam ao winit assim.
- O cancelamento no SQL Server derruba a conexão (o tiberius não cancela); o trabalhador reconecta sob demanda.

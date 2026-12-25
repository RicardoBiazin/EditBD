# EditBD

**Página da ferramenta:** https://biazin.com.br/ferramentas/editbd/

Editor de scripts SQL para vários bancos de dados, simples e rápido, feito em Rust. Um único `.exe` para Windows, sem instalador. Pense num SQL Developer ou DBeaver enxuto: escrever, rodar e guardar scripts, com as conexões protegidas.

**Bancos suportados:** Oracle, PostgreSQL, MySQL/MariaDB, SQL Server e SQLite.

## O que faz

- **Editor** com destaque de sintaxe por banco (uma cor para cada tipo: comandos, cláusulas, funções, tipos, números, textos, comentários), formatador de SQL (`Ctrl+Shift+F`), números de linha, busca, comentar/descomentar (`Ctrl+/`) e autocompletar (palavras-chave, tabelas, colunas, `alias.`).
- **Executar** o comando sob o cursor (`Ctrl+Enter`), a seleção ou o script inteiro (`F5`). O divisor de scripts entende `;`, blocos PL/SQL com `/`, `GO` do SQL Server, `DELIMITER` do MySQL, `$$` do PostgreSQL e triggers do SQLite. **Cancelar** (`Shift+F5`) interrompe o comando no servidor. Quando um comando falha, o editor marca a linha e a mensagem informa a linha, a coluna e o motivo.
- **Resultados** em grade com milhares de linhas sem travar, "buscar mais", copiar célula/linha/coluna, exportar CSV e gerar `INSERT`s a partir do resultado.
- **Painel lateral** com conexões, schemas, tabelas, views e colunas. Botão direito numa tabela gera `SELECT`, `INSERT`, `UPDATE`, `DELETE` e o DDL.
- **Auto save de verdade:** toda aba é gravada 1 s depois de parar de digitar, também sem arquivo. Se o programa ou o Windows cair, tudo volta ao reabrir. Abas ligadas a um arquivo `.sql` gravam nele também, sem sobrescrever se o arquivo mudou por fora.
- **Proteções:** conexão marcada como *produção* (faixa vermelha e confirmação antes de escrever), *somente leitura*, e confirmação antes de `UPDATE`/`DELETE` sem `WHERE`.
  - *Somente leitura* é imposta pelo servidor no PostgreSQL, MySQL/MariaDB e SQLite. No Oracle e no SQL Server (que não têm sessão somente leitura) o EditBD recusa comandos de escrita antes de enviá-los; para blindar de verdade, use um login só com permissão de leitura.

## Segurança das conexões

As conexões ficam num cofre cifrado (`%APPDATA%\EditBD\conexoes.cofre`):

- Cifra **XChaCha20-Poly1305**; o cabeçalho inteiro é autenticado, então qualquer byte alterado é detectado.
- Por padrão a chave do cofre é protegida pelo **DPAPI do Windows**: abre sozinho nesta conta e não serve em outra conta nem em outro computador.
- Opcionalmente, uma **senha-mestra** (Argon2id, 64 MiB): o EditBD pede a senha ao abrir e depois de ficar parado. A senha perdida não tem recuperação.
- Cada conexão pode **não guardar a senha**: ela é pedida ao conectar e nunca vai para o disco.
- **Exportar/importar** conexões num arquivo cifrado por uma senha, para levar a outro computador.
- Senhas ficam na memória em tipo próprio, zeradas ao descartar, e nunca aparecem em log ou mensagem de erro.
- TLS por conexão (desativado, preferir, exigir, verificar certificado, com CA própria opcional). O modo "verificar" usa os certificados do Windows.

## Download

Pegue o `EditBD.exe` na página de [Releases](https://github.com/RicardoBiazin/EditBD/releases). Não precisa instalar.

> **Oracle:** o EditBD usa o Oracle Instant Client (não incluído, licença da Oracle). Baixe o *Basic* ou *Basic Light* em <https://www.oracle.com/database/technologies/instant-client.html>, descompacte numa pasta e aponte para ela no campo *Instant Client* da conexão (ou ponha a pasta no `PATH`). Os outros bancos não precisam de nada além do `.exe`.
>
> **Cancelar** interrompe a consulta no servidor. No Oracle, esperas dentro de blocos PL/SQL (como `DBMS_SESSION.SLEEP`) só terminam ao fim do tempo.

## Atalhos

| Atalho | Ação |
|---|---|
| `Ctrl+Enter` | Executar o comando sob o cursor (ou a seleção) |
| `F5` | Executar o script inteiro |
| `Shift+F5` | Cancelar |
| `Ctrl+Espaço` | Autocompletar |
| `Ctrl+/` | Comentar/descomentar |
| `Ctrl+Shift+F` | Formatar SQL (seleção ou script inteiro) |
| `F6` | Ir para os resultados (setas andam pelas células, `Esc` volta ao editor) |
| `Ctrl+F`, `F3` | Buscar, próximo |
| `Ctrl+N`, `Ctrl+O`, `Ctrl+S`, `Ctrl+Shift+S` | Novo, abrir, salvar, salvar como |
| `Ctrl+W`, `Ctrl+Shift+T` | Fechar aba, reabrir a última fechada |
| `Ctrl+Tab` | Próxima aba |
| `Ctrl+B` | Mostrar/ocultar o painel lateral |
| `Ctrl+Shift+C` | Gerenciar conexões |
| `F1` | Lista de atalhos |

## Dados e configuração

Tudo fica em `%APPDATA%\EditBD` (ou na pasta da variável `EDITBD_DADOS`, usada nos testes):

| Arquivo | Conteúdo |
|---|---|
| `conexoes.cofre` (+ `.bak`) | conexões cifradas |
| `sessao\` | texto de cada aba e `sessao.json` (ordem, cursor, conexão) |
| `preferencias.json` | tema, fonte, limites |

## Compilar

Rust estável (testado com o toolchain GNU no Windows; não exige Visual Studio):

```powershell
cargo build --release -p editbd        # target\release\editbd.exe
.\ferramentas\empacotar.ps1            # gera dist\EditBD.exe e confere título e versão
```

## Testes

```powershell
cargo test --workspace                  # unitários + SQLite (não precisam de servidor)

# Integração com servidores reais (precisa de Docker):
docker compose -f docker-compose.testes.yml up -d --wait postgres mariadb mssql
$env:EDITBD_TESTE_PG_URL    = "postgres://editbd:editbd_teste@127.0.0.1:55432/editbd"
$env:EDITBD_TESTE_MYSQL_URL = "mysql://editbd:editbd_teste@127.0.0.1:53306/editbd"
$env:EDITBD_TESTE_MSSQL_URL = "mssql://sa:EditBD_teste1@127.0.0.1:51433/master"
cargo test -p editbd-nucleo --test servidores -- --ignored --test-threads=1
```

Para o Oracle: suba o serviço `oracle` do compose, baixe o Instant Client, defina `EDITBD_TESTE_ORACLE_URL` (`oracle://editbd:editbd_teste@127.0.0.1:51521/FREEPDB1`) e `EDITBD_TESTE_ORACLE_CLIENTE` (pasta do Instant Client).

## Estrutura

```
crates/nucleo   biblioteca sem interface: cofre, drivers, divisor, lexer, geradores, auto save
crates/app      interface (egui/eframe)
```

## Licença

MIT. As bibliotecas de terceiros estão listadas em [AVISOS_DE_TERCEIROS.md](AVISOS_DE_TERCEIROS.md).

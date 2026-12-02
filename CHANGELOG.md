# Changelog

Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/). O projeto segue [versionamento semântico](https://semver.org/lang/pt-BR/).

## [0.1.0] - 2026-12-02

Primeira versão.

### Adicionado
- Editor de SQL com destaque por banco, números de linha, busca, comentar/descomentar e autocompletar (palavras-chave, tabelas, colunas e `alias.`).
- Bancos: Oracle (via Instant Client), PostgreSQL, MySQL/MariaDB, SQL Server e SQLite.
- Executar comando sob o cursor, seleção ou script inteiro; divisor de scripts por dialeto (`;`, `/`, `GO`, `DELIMITER`, `$$`, triggers); parar no primeiro erro (opcional); cancelar no servidor.
- Grade de resultados com busca de mais linhas, cópia, exportação CSV e geração de `INSERT`s.
- Painel lateral com schemas, tabelas, views e colunas; botão direito gera `SELECT`, `INSERT`, `UPDATE`, `DELETE` e DDL.
- Auto save da sessão (1 s depois de parar de digitar) e restauração das abas; gravação opcional no arquivo `.sql` com detecção de alteração externa.
- Cofre de conexões cifrado (XChaCha20-Poly1305) com DPAPI do Windows e senha-mestra opcional (Argon2id); exportar/importar conexões; "não guardar senha"; TLS por conexão.
- Proteções: conexão de produção, somente leitura, confirmação de `UPDATE`/`DELETE` sem `WHERE`, auto-commit com Commit/Rollback manuais.
- Temas escuro e claro, tamanho de fonte ajustável.

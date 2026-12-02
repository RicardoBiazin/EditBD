# Changelog

Formato baseado em [Keep a Changelog](https://keepachangelog.com/pt-BR/1.1.0/). O projeto segue [versionamento semântico](https://semver.org/lang/pt-BR/).

## [0.2.0] - 2026-12-02

### Adicionado
- Setas, `Home`, `End`, `PageUp` e `PageDown` andam pelas células da grade de resultados; `F6` leva o foco do editor para a grade e `Esc` devolve. A grade rola na horizontal e na vertical para manter a célula escolhida à vista.
- Erros mostram a **linha e a coluna** do script e o motivo, com o trecho do SQL em questão. O editor marca a linha com um ponto e uma faixa vermelha, e o cursor vai para o ponto do erro. Funciona nos cinco bancos (posição do OCI no Oracle, `ErrorPosition` no PostgreSQL, linha da mensagem no MySQL, `line()` no SQL Server e `offset` no SQLite).
- **Formatar SQL** (`Ctrl+Shift+F` ou menu Editar): formata a seleção ou, sem seleção, o script inteiro. Só muda espaços, quebras de linha e a caixa das palavras-chave, e confere os tokens antes de aplicar; se não souber formatar com segurança, deixa o texto como está. O cursor acompanha o texto.
- Cores de sintaxe por tipo: comandos, cláusulas, operadores lógicos, constantes, tipos de dado, funções, números, textos, comentários, parâmetros e identificadores entre aspas têm cores próprias, nos temas escuro e claro.

### Alterado
- O autocompletar mostra de onde vem cada sugestão (`alias · tabela` para colunas). Com duas tabelas no comando, `id` aparece uma vez para cada uma.

## [0.1.1] - 2026-12-02

### Corrigido
- Colar (`Ctrl+V`) e copiar (`Ctrl+C`/`Ctrl+X`) não funcionavam: a área de transferência do sistema estava desligada no build. Vale para o editor, os campos de texto e a grade de resultados.
- A mensagem de Instant Client ausente citava um nome de campo que não existe ("Pasta do Instant Client"); agora diz "Instant Client".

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

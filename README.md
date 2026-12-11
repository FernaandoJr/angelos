# Angelos

Angelos é um workspace nativo para executar agentes Codex com perfis e conversas independentes.

## Pacotes para Windows

Use um ambiente x64 com Rust 1.100.1, Visual Studio Build Tools com C++ e Inno Setup 6. Execute no Developer PowerShell:

```powershell
rustup override set 1.100.1
./scripts/package-windows.ps1 -Iscc 'C:/caminho/para/ISCC.exe'
```

O script roda os testes e gera o instalador, o ZIP portátil e o arquivo SHA-256 em `target/dist/v<versão>`. Para usar os agentes, instale o Codex CLI e confirme que `codex.exe` está no PATH.

No GitHub, rodar **Windows release** manualmente gera os artefatos para validação. Enviar uma tag `v<versão>` que corresponda ao `Cargo.toml` também cria uma release em rascunho com os três arquivos. Atualizações do instalador usam o mesmo identificador de aplicativo. Os perfis e o histórico ficam em `%LOCALAPPDATA%/Angelos/accounts`.

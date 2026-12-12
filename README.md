# Angelos

Angelos é um workspace nativo para executar agentes Codex com perfis e conversas independentes.

## Pacotes para Windows

Use um ambiente x64 com Rust 1.100.1, Visual Studio Build Tools com C++ e Inno Setup 6. Execute no Developer PowerShell:

```powershell
rustup override set 1.100.1
./scripts/package-windows.ps1 -Iscc 'C:/caminho/para/ISCC.exe'
```

O script roda os testes e gera o instalador, o ZIP portátil e o arquivo SHA-256 em `target/dist/v<versão>`. Para usar os agentes, instale o Codex CLI e confirme que `codex.exe` está no PATH.

Atualizações do instalador usam o mesmo identificador de aplicativo. Os perfis e o histórico ficam em `%LOCALAPPDATA%/Angelos/accounts`.

## Pacote para Linux

O pacote portátil é compilado para Linux x86-64 no Ubuntu 24.04. Extraia o binário `angelos` e execute `./angelos` em uma sessão gráfica. O desktop precisa de um driver Vulkan compatível com o GPUI e das bibliotecas Fontconfig e XKB. O Codex CLI deve estar no PATH como `codex`. Os perfis e logs ficam em `$XDG_DATA_HOME/angelos`, com padrão em `~/.local/share/angelos`.

Para compilar no Ubuntu 24.04:

```bash
sudo apt-get install build-essential pkg-config libasound2-dev libfontconfig1-dev libfreetype6-dev libxkbcommon-dev libxkbcommon-x11-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev libssl-dev libwayland-dev
rustup toolchain install 1.100.1 --profile minimal
RUSTUP_TOOLCHAIN=1.100.1 bash scripts/package-linux.sh
```

## Releasing

After merging the release PR into `main`, push a tag such as `v0.0.3` on the release commit. The tag must match the version in `Cargo.toml`. Only pushes of `v*` tags trigger the **Windows and Linux release** workflow. After both builds pass, the workflow creates a draft with the Windows installer, the Windows and Linux portable packages, and their SHA-256 checksums.

Write the release notes in English in the [changelog](CHANGELOG.md) and use the same text in the GitHub Release. Start with a short summary, then use **Added**, **Improved**, **Fixed**, and **Downloads**. Explain what changed and list the available packages and checksums.

## Licença

O Angelos é distribuído sob a [licença MIT](LICENSE).

## Contributing

See the [contribution guide](CONTRIBUTING.md) for local setup, the code map, and how to open a PR against `dev`. The [Code of Conduct](CODE_OF_CONDUCT.md) covers participation and private reporting.

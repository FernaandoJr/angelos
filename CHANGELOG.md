# Changelog

## v0.0.2

### Novidades

- **Linux x64.** O Angelos encontra `codex` no PATH, abre o shell do usuário em um PTY e guarda contas, conversas e logs no diretório de dados da plataforma. A versão portátil para Linux acompanha o instalador e o ZIP para Windows.
- **Configurações.** Uma tela própria reúne Provedores, Geral, Aparência, Atalhos, Conversas, Terminal, Notificações e Diagnóstico. A busca aceita termos com ou sem acentos.
- **Uso por conta.** O rodapé compacto abre uma lista dos perfis Codex. Cada perfil apresenta as janelas de limite disponíveis e seus horários de renovação. O percentual alterna entre restante e usado, e os contadores de tokens acompanham a conversa ativa.
- **Histórico de conversas.** Pesquise conversas por título, conta ou identificador e retome a conversa escolhida no perfil que a criou.
- **Delegação assíncrona.** Um agente pode enfileirar um pedido via MCP, receber um identificador e consultar o andamento ou o resultado. O cancelamento vale até o início do envio. O envio que aguarda pela resposta continua disponível.
- **Avisos.** As preferências permitem avisar quando uma delegação concluir ou falhar e quando o Codex pedir aprovação no terminal.

### Melhorias

- O terminal avulso no Windows permite escolher entre PowerShell e CMD. Mudar o tamanho da fonte atualiza os terminais abertos.
- A inicialização permite escolher se as abas não fixadas serão restauradas. As abas fixadas continuam voltando ao abrir o Angelos.
- A tela de Provedores inclui uma checagem de versão, login e disponibilidade do comando de descoberta de agentes. A tela de Diagnóstico mostra a versão do Angelos e a localização dos logs.
- Os logs do MCP vinculam a chamada ao perfil de origem, ao destino e ao resultado da delegação para facilitar a investigação de erros.

### Correções

- **Teclado ABNT2 e Unicode no Windows.** O terminal recebe os caracteres da entrada nativa do Windows e os envia em UTF-8. O teste via PowerShell confirmou `/`, `?`, acentos, símbolo de euro, emoji e texto japonês.
- **Troca de conversa com o perfil aberto.** O Angelos reaproveita a conversa já selecionada e coordena a troca de sessão antes de retomar outra. Se houver um turno em execução, pede que ele termine antes da troca.
- **Fila de delegação.** Os pedidos aguardam a conversa de destino ficar disponível. Cancelamentos e falhas liberam o lugar na fila para o próximo pedido.
- **Uso e histórico.** As janelas de limite ficam associadas ao perfil e as contagens de tokens ficam associadas à conversa. Atualizações parciais conservam os limites anteriores e uma conversa recém-aberta conserva o ponto de restauração anterior até o Codex gravar seu histórico.

## v0.0.1

- Primeira distribuição para Windows x64, com instalador, pacote portátil e somas SHA-256.

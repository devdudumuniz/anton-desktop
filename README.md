# Anton

Um dock leve para Windows 11 e um painel local para acompanhar seus agentes de IA. A interface é nativa, escrita em Rust, sem motor de navegador e sem serviço adicional.

O produto está em desenvolvimento. Funcionalidades compiladas, testes automatizados e observações no Windows têm evidências separadas; uma compilação não equivale a uma homologação visual. [Validação observada da 0.7.0 e pendências](docs/VALIDATION-0.7.0.md).

A versão **0.8.1** está em validação no Windows. O [quadro de aceite do assistente](docs/ANTON-ASSISTANT.md) distingue o que existe no código e o que ainda precisa de integração ou prova. A [versão 0.7.1](docs/VALIDATION-0.7.1.md) tem um registro separado.

## Recursos disponíveis

- Dock com ícones de 24 px, blocos de 40 px, reordenação e editor de largura, cantos e espaçamento com prévia.
- Iniciar em um painel acima do dock, fechado ao clicar fora. O movimento dos ícones permanece sem o fundo colorido do efeito.
- CPU e RAM em um bloco único, com gráficos e listas dos maiores consumidores no painel de detalhes. [Detalhes do card](docs/RESOURCE-CARD.md).
- Atividade publicada explicitamente por um feed local e catálogo opcional de sessões de Codex, Claude Code e Antigravity. O catálogo lê metadados, não mensagens, raciocínio ou credenciais.
- Abertura de sessões do Codex pela rota suportada. Para Claude Code e Antigravity, a integração atual traz o aplicativo existente para a frente; a seleção de uma conversa específica ainda pode ser manual. [Integrações e limites](docs/LOCAL-SESSIONS.md).
- Preferências de ocultação automática da barra nativa e inicialização por usuário, com captura do estado anterior e ferramentas de rollback. [Inicialização e recuperação](docs/DESKTOP-STARTUP.md).

A descoberta de sessões é desligada por padrão. A existência de um aplicativo aberto, sozinha, não indica que o agente está trabalhando. Leituras antigas ou incompletas não são apresentadas como execução confirmada.

## Agentes, tarefas e voz opcional

As abas **Tarefas, Ideias e Conselho** separam a checklist global da avaliação de novas propostas. Tarefas pessoais podem ser criadas e marcadas sem uma sessão. Pareceres publicados e decisões humanas ficam separados, com evidências e sem consenso simulado. A esfera de partículas substitui a saudação; o botão ao lado abre o painel. [Fluxo e formato dos pareceres](docs/TEAM-WORKSPACE.md).

O painel é dedicado aos agentes: sessões, tarefas pendentes/concluídas e instruções. O menu **IA** reúne atividade, descoberta de sessões, tarefas, comandos, consumo e voz. `team.json` ou `todo.md` publicam tarefas; registros estruturados do Claude Code podem ser incorporados com opt-in. A lista é exportada para `todo.md`, preservando conteúdo humano externo ao bloco gerenciado. [Contrato e exemplos](docs/ANTON-AGENTS.md).

Na 0.8.1, **Conversar** processa perguntas e prepara instruções para revisão. **Continuar** e **Me entregue status** são atalhos explícitos. O canal do Codex depende de uma sessão já carregada. O teste anterior de conexão ao proxy falhou com erro de socket 10050. A entrega a uma sessão real continua sem comprovação. Claude Code e Antigravity permitem abrir o aplicativo e ainda precisam de integração para envio direto.

Na 0.8.1, **Configurações → IA** reúne o pareamento opcional do **Zuza** em edições com servidor configurado, a consulta aos catálogos locais da equipe e o controle dos avisos. A checklist pode incluir tarefas de um espaço autorizado em modo de consulta. **Executar e revisar** vincula a revisão ao resultado do executor e ao SHA do commit na mesma colaboração. A agenda inclui lembretes e alarmes locais. O envio e a revisão ainda precisam de validação com agentes reais. Veja o [guia de uso e a matriz de validação](docs/ANTON-ASSISTANT.md).

Em **IA → Arquivos locais**, a versão 0.8.1 também inclui consulta de exportações JSON do VESTA e resumo por trechos de um TXT ou Markdown selecionado. Essas consultas ainda não foram validadas com o seletor do Windows.

**Voz** é opcional e vem desligada. O Anton usa SAPI pt-BR ou uma instalação local de whisper.cpp escolhida pelo usuário. No segundo caso, inicia o executável a cada frase. Não instala serviço nem baixa modelos. Neste computador, a inspeção encontrou OneCore e uma voz de leitura em português. Não encontrou reconhecedor SAPI clássico nem os componentes locais nos caminhos padrão do Zuza. A ativação falada e a conversa por voz aguardam validação.

Os [widgets de CPU e memória, equipe, notícias e editais](docs/OWN-WIDGETS.md) podem ser fixados na área de trabalho. Widgets na tela de bloqueio exigem um provider Windows próprio, além do aplicativo portátil.

## Executar e configurar

Nesta etapa de migração de identidade, o arquivo executável e os diretórios de preferências mantêm identificadores de compatibilidade. O nome apresentado pelo produto é **Anton**.

```text
anton.exe --home       abrir o painel local em modo de teste
anton.exe --try        abrir preferências junto da barra nativa
anton.exe --desktop    iniciar o dock e reaplicar a ocultação automática nativa
anton.exe --quit       encerrar a cópia em execução
anton.exe --restore    devolver a barra nativa do Windows
```

A engrenagem do painel abre o menu IA. O perfil local mantém as preferências em `%LOCALAPPDATA%\Anton`, com leitura de compatibilidade de um perfil legado existente; no modo portátil, os dados ficam ao lado do executável. `SMOOTH_HOME` permite indicar um diretório isolado. Esses identificadores técnicos serão migrados somente com recuperação testada, preservando os dados existentes.

Não use um executável com outro SHA em ferramentas de recuperação vinculadas a uma compilação anterior. As ferramentas verificam o executável e o estado capturado antes de alterar a inicialização. O Defender e o SmartScreen permanecem ativos.

## Desenvolvimento

Mantenha um único checkout canônico. Builds, formatação e testes de projeto executam exclusivamente em contêiner, pelo [executor de compilação](tools/dm-build/README.md). Não instale toolchains no host Windows para compilar este projeto.

- [Criar cards e publicar atividade local](docs/DESKTOP-DM.md).
- [Arquitetura da interface](docs/DESIGN.md).
- [Contribuir](CONTRIBUTING.md).
- [Validação histórica do perfil 0.6.3](docs/VALIDATION-0.6.3.md).

Os documentos de validação históricos conservam os nomes e as revisões observados em cada execução. Não representam automaticamente o estado da revisão atual.

## Licença e créditos

O código da aplicação permanece sob [GPL-3.0-only](LICENSE). A origem do código, os créditos e as licenças dos componentes estão em [NOTICE.md](NOTICE.md).

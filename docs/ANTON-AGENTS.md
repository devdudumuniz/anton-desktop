# Anton — agentes, sessões e tarefas

O painel inicial concentra sessões, atividade publicada, tarefas da equipe e instruções ao agente selecionado. O botão de engrenagem abre **Configurações de IA**, que reúne as opções dessas fontes, o caminho do Codex instalado, os comandos e a voz opcional. Este documento descreve a implementação do código-fonte; o recibo de QA da revisão identifica o que foi compilado e observado no Windows.

## Usar o painel

1. Em **IA**, habilite **Sessões locais de programação** para descobrir metadados de Codex, Claude Code e Antigravity. A descoberta de sessões vem desligada por padrão. **Atividade de agentes** lê o feed local `activity.json` publicado explicitamente.
2. Clique numa sessão para abri-la. No Codex, o destino é o UUID da conversa existente. Para Claude e Antigravity, a integração atual mostra uma janela existente do aplicativo e confirma o foco; não seleciona a conversa exata.
3. Use o ícone de raio da linha para selecionar o destino das instruções. Essa seleção não executa trabalho.
4. Ative **Executar instruções** e informe o caminho absoluto do `codex.exe` instalado, com suporte a `app-server proxy`. O envio vem desligado por padrão e o caminho inicialmente fica vazio.
5. Clique em **Continuar**, **Me entregue status**, ou escreva uma instrução e clique em **Enviar**. A interface bloqueia outro envio enquanto aguarda a confirmação. Uma tarefa selecionada acrescenta seu título à instrução.

**Continuar** pede retomada a partir do último ponto seguro, preservando gates, bloqueios e autorizações. **Me entregue status** pede um relatório de conclusões, andamento, pendências e bloqueios, sem iniciar outra execução. Ambos são mensagens ao agente: pedir status ainda pode consumir uma resposta do modelo. A atividade mostrada pelo painel é uma observação separada dessas solicitações.

## Metadados das sessões

As fontes locais são consultadas com limites de tamanho, quantidade e frequência; os resultados guardam campos de exibição e estado. Não há consulta a credenciais, contas ou mensagens para construir a lista.

| Provedor | Fonte atual | Interpretação |
| --- | --- | --- |
| Codex | `session_index.jsonl`, cabeçalho e marcadores de eventos de rollouts recentes, writer locks em leitura | Nome publicado, UUID, projeto, horário e estado observado. Trabalho em execução exige evento explícito recente e lock ocupado. |
| Claude Code | UUID e campos de metadados de registros locais recentes | Atividade recente ou estado explicitamente reconhecido; não há conversão de UUID do Code em ID de chat do Claude Desktop. |
| Antigravity | Nomes UUID e horários de arquivos ou pastas locais | Atividade recente; bancos, artefatos e transcripts do Antigravity não são abertos pelo scanner. |

Um processo aberto ou um lock ocupado não comprova trabalho em andamento. A leitura de um byte de uma trava existente apenas observa sua ocupação; o Anton não adquire, apaga nem modifica essa trava. Estados recentes expiram e a ausência de evidência aparece como desconhecida. Uma conclusão de turno não conclui automaticamente uma tarefa da equipe.

O usuário confirmou **[Habblaud](https://github.com/marmottajr/habblaud)** como referência. Seu código MIT, na revisão `9d54caae43afc87b6f7f3c67cf92a5c82fe5beef`, combina eventos e presença; o [probe de locks no Windows](https://github.com/marmottajr/habblaud/blob/9d54caae43afc87b6f7f3c67cf92a5c82fe5beef/server/sources/codex/locks.ts) ilustra essa observação sem adquirir a trava. O Anton possui implementação própria. Nenhum pacote ou serviço do Habblaud foi instalado ou incorporado; as licenças existentes do fork continuam aplicáveis.

## Tarefas da equipe

**Tarefas da equipe** lê as publicações da pasta de dados do perfil ativo e agrega os arquivos estruturados de tarefas do Claude Code. O quadro separa tarefas concluídas das demais, mostra o agente responsável e as dependências, e pagina a lista. Qualquer nome de agente pode constar nas tarefas publicadas; isso não instala nem inicia esse agente.

Na pasta do perfil, `team.json` tem precedência. Se ele não existir, o Anton lê `todo.md`. Um JSON inválido ou indisponível é apresentado como erro; o painel não o oculta usando um Markdown antigo. Para o perfil instalado, a localização histórica de dados permanece `%LOCALAPPDATA%\DMPulse`; no modo portátil, é a pasta `data` ao lado do executável. Use **Ver todo.md** no painel para abrir a localização efetivamente usada pelo perfil.

### Publicar `team.json`

O formato aceito é a versão 1, com uma lista `tasks`. Exemplo inteiramente sintético; o UUID abaixo não identifica uma sessão real e deve ser substituído somente quando houver um vínculo conhecido:

```json
{
  "version": 1,
  "tasks": [
    {
      "id": "exemplo-menu",
      "title": "Revisar o menu da equipe",
      "agent": "Codex",
      "provider": "codex",
      "session_id": "00112233-4455-6677-8899-aabbccddeeff",
      "status": "running",
      "dependencies": [],
      "updated_at": 0
    },
    {
      "id": "exemplo-revisao",
      "title": "Revisar os resultados publicados",
      "agent": "Claude Code",
      "status": "pending",
      "dependencies": ["exemplo-menu"]
    },
    {
      "id": "exemplo-publicacao",
      "title": "Publicar depois da revisão",
      "agent": "Antigravity",
      "status": "blocked",
      "dependencies": ["exemplo-revisao"]
    },
    {
      "id": "exemplo-inventario",
      "title": "Conferir o inventário da equipe",
      "agent": "Equipe digital",
      "status": "completed"
    }
  ]
}
```

`id`, `title` e `agent` são obrigatórios. `provider`, quando presente, aceita `codex`, `claude` ou `antigravity`; um `session_id` requer provedor e UUID válidos. Os estados são `pending`, `running`, `completed` e `blocked`. `dependencies` contém IDs de tarefas; `updated_at` usa segundos Unix não negativos. Campos omitidos recebem os padrões do formato, incluindo tarefa pendente, lista de dependências vazia e horário zero. Títulos e nomes são texto simples, nunca comandos ou URLs de execução.

### Usar `todo.md`

Um documento manual pode agrupar agentes em títulos `##` e declarar quatro estados:

```markdown
## Codex
- [ ] Revisar o menu
- [>] Executar a verificação autorizada
- [x] Conferir os arquivos publicados
- [!] Aguardar uma dependência
```

As marcas significam pendente, em andamento, concluída e bloqueada. Texto comum e blocos de código não são executados. Sem metadados extras, as tarefas manuais não possuem vínculo automático com uma sessão.

**Exportar todo.md** escreve o quadro agregado somente por ação explícita. A exportação usa o bloco delimitado por `<!-- ANTON-TEAM:BEGIN -->` e `<!-- ANTON-TEAM:END -->`, com metadados de identidade para preservar os vínculos das tarefas. Conteúdo fora desse bloco é preservado. Um documento existente sem esses marcadores não é sobrescrito; a interface informa a recusa. A escrita é preparada em arquivo exclusivo e uma alteração concorrente do documento impede a substituição.

### Tarefas estruturadas do Claude Code

O agregador consulta `%USERPROFILE%\.claude\tasks\<UUID>\*.json` como fonte local de melhor esforço. Deserializa somente `subject`, `status` e `blockedBy`; a identidade vem do nome do arquivo, a sessão do diretório UUID e o horário dos metadados do arquivo. Outros campos são ignorados. Essa fonte não é um transcript de conversa.

Os estados `pending`, `in_progress` e `completed` são mapeados para o quadro. Uma dependência observada e ainda não concluída pode indicar bloqueio. Uma dependência ausente ou ignorada pela leitura limitada não prova bloqueio. Esses arquivos são um formato local do provedor, sujeito a mudança; sua leitura não garante inventário completo de todos os agentes, subagentes ou tarefas do computador.

As publicações próprias aceitam até 1 MiB e 1.024 tarefas por leitura. O scanner do Claude aplica limites adicionais de diretórios, arquivos e bytes. Arquivos incompletos, inválidos e links ou reparse points não são seguidos para obter tarefas.

## Entrega ao Codex existente

O caminho configurado identifica explicitamente o CLI instalado. O Anton executa apenas `codex.exe app-server proxy`, em processo curto sem janela, com argumentos separados e sem shell. O [proxy oficial](https://github.com/openai/codex/blob/main/codex-rs/cli/src/app_server_proxy.rs) conecta ao socket do servidor já existente; não cria outro app-server.

A sequência usa o [protocolo oficial](https://learn.chatgpt.com/docs/app-server):

1. `initialize` e `initialized` identificam o cliente.
2. `thread/read`, com `includeTurns: false`, confirma o UUID e o estado da sessão sem carregar as mensagens.
3. Para uma sessão ativa, `thread/turns/list`, com `itemsView: "notLoaded"`, consulta apenas os metadados do turno mais recente. `turn/steer` inclui esse `expectedTurnId`, acrescentando a instrução ao turno em andamento.
4. Para uma sessão carregada e ociosa, `turn/start` envia a instrução à mesma conversa.
5. A resposta precisa corresponder ao ID do pedido e confirmar o turno esperado antes de aparecer como entregue.

O envio não chama `thread/start`, `thread/fork`, `thread/resume` nem `codex exec resume`. Uma sessão `notLoaded`, uma versão incompatível, um proxy indisponível ou uma recusa do servidor retorna erro explícito. Não existe fallback por teclado, transcript ou fila apresentada como entrega. O processo curto do proxy é encerrado após a operação; o servidor e o trabalho já existente são preservados. Há limites de mensagem e tráfego, correlação de respostas e watchdog de 12 segundos. Uma perda de confirmação não provoca repetição automática, pois o pedido pode já ter sido aceito.

Claude Code e Antigravity retornam **envio não integrado** nesta revisão. O [SDK streaming do Claude](https://code.claude.com/docs/en/agent-sdk/streaming-vs-single-mode) controla suas próprias sessões, e [MCP Channels](https://code.claude.com/docs/en/channels) pode receber eventos numa sessão configurada, com as condições de preview e aprovação do provedor. Essas interfaces não foram configuradas pelo Anton. O [servidor compartilhado do Antigravity](https://antigravity.google/docs/cli/agent-view/) também não constitui, por si só, integração de envio a qualquer conversa Desktop já ativa.

## Planos do Codex

`thread/loaded/list` enumera sessões carregadas e `thread/goal/get` consulta um objetivo persistido. O evento oficial `turn/plan/updated` contém `{threadId, turnId, explanation?, plan: [{step, status}]}`, com estados `pending`, `inProgress` e `completed`. Ele representa o checklist de `update_plan`, separado do texto de plano em plan mode. [Estruturas oficiais](https://github.com/openai/codex/blob/main/codex-rs/app-server-protocol/src/protocol/v2/turn.rs).

A implementação atual não mantém uma assinatura contínua desses eventos nem reconstrói todos os checklists anteriores. As APIs consultadas não oferecem uma garantia de snapshot ou backfill completo dessas tarefas sem recorrer a outras fontes. O quadro exibe tarefas publicadas e metadados de tarefas explicitamente suportados; não declara ter recuperado todos os planos ou agentes históricos.

## Voz local opcional

**Ouvir neste computador** vem desligado. O código usa somente um reconhecedor Microsoft SAPI de desktop **pt-BR já instalado**, sem downloads, modelos adicionais, serviço de áudio na nuvem ou serviço de background separado. Não salva áudio. Uma voz de leitura ou um token OneCore não comprova a presença do reconhecedor SAPI exigido.

A palavra configurável começa como **Anton** e pode ser alterada para **Deda**. Diga-a no início da frase, por exemplo “Anton, me entregue status”, ou diga somente a palavra e a próxima frase em até 15 segundos. Esse filtro opera sobre palavras finais reconhecidas; não é um modelo especializado de wake word. Palavra vazia permite ditado direto depois de ativar a escuta.

Por padrão, a fala reconhecida preenche um rascunho. **Enviar a fala reconhecida** é uma opção separada, também desligada, e usa os mesmos requisitos de destino e execução dos comandos por clique. Desligar a escuta solicita o encerramento e o estado da interface acompanha a liberação do microfone.

O inventário deste host encontrou um token OneCore pt-BR, sem reconhecedor SAPI clássico registrado. Portanto, reconhecimento real e ativação por voz **não estão homologados nesta máquina**. A ausência do motor ou da permissão de microfone produz erro e mantém a escuta indisponível; o Anton não instala componentes nem muda permissões para suprir a falta. A alternativa WinRT também não é intercambiável com o executável portátil: a [documentação atual da Microsoft](https://learn.microsoft.com/en-ie/windows/apps/develop/input/define-custom-recognition-constraints) exige identidade de pacote para essas APIs.

Esse recurso local não implementa conversa falada bidirecional. O [Codex possui APIs realtime experimentais](https://github.com/openai/codex/blob/main/codex-rs/app-server-protocol/src/protocol/v2/realtime.rs), o [Claude oferece ditado próprio](https://code.claude.com/docs/en/voice-dictation), e o [Antigravity possui modo Live no App e CLI](https://antigravity.google/docs/voice-mode/); nenhum desses modos de áudio foi integrado pelo código de voz local do Anton.

## Limites do aceite

- Um ACK confirma que o backend aceitou a instrução; não confirma conclusão da tarefa nem altera as proteções e aprovações do agente.
- Sessões antigas, fechadas, pertencentes a outro backend ou fora da cobertura de leitura podem não estar disponíveis para comandos.
- Abrir Claude ou Antigravity atualmente mostra o aplicativo, sem garantir navegação à sessão selecionada ou entrega de mensagens.
- O quadro depende das fontes presentes e válidas. Histórico completo, todos os subagentes e todas as tarefas não são inferidos de processos abertos.
- Testes unitários, compilação Windows e observação real da GUI são evidências diferentes. Este documento não substitui seus resultados nem certifica um envio real ou reconhecimento de voz que não tenha sido observado no recibo da revisão.

## Observação real no ANTON-254 em 28/12/2026

A sondagem de conexão do proxy instalado, sem JSON nem instrução de agente, retornou exit 1 e erro de socket 10050. Não foi iniciado outro backend para contornar a falha. A entrega real de comandos permanece pendente; os botões mostram falha de confirmação, sem repetição automática.

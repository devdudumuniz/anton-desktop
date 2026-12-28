# Sessões locais no card de atividade

Implementação candidata 0.6.4, ainda sem compilação ou teste Windows. A admissão de jobs Docker do host está suspensa por manutenção DEV; o DM Pulse 0.6.3 homologado continua em uso. Os testes anteriores não validam esta mudança.

O painel inicial passa a apresentar sessões, estado observado, filtros por aplicativo e paginação. O feed explícito de tarefas `activity.json` permanece compatível. As sessões são descobertas somente quando a opção **Início → Sessões locais de programação** estiver ligada e o painel inicial estiver aberto. Perfis antigos e instalações novas mantêm a descoberta desligada. Desligar a opção limpa o catálogo, o filtro e a página; respostas atrasadas de uma leitura não o reativam.

Após a candidata ser homologada, a opção equivalente no perfil será:

```toml
[home]
sessions = true
```

| Origem | Metadados utilizados | Ação do clique |
|---|---|---|
| Codex | UUID, nome publicado no índice, projeto, horário e marcadores de eventos; writer lock somente leitura como evidência adicional de presença | Solicita a sessão existente por `codex://threads/<UUID>` |
| Claude Code | UUID de arquivos locais recentes, basename do projeto e marcadores reconhecidos | Mostra uma janela existente do Claude; a seleção da sessão permanece no aplicativo |
| Antigravity | UUID e horários dos nomes de bancos ou pastas de sessões | Mostra uma janela existente do Antigravity; a seleção da conversa permanece no aplicativo |

Uma janela ausente ou uma ativação recusada informa falha. O fallback não executa `resume`, `attach`, comandos arbitrários, criação de chat nem prompts. UUIDs de sessões Claude Code não são convertidos em IDs de chats Claude. O deep link do Codex é suportado pela documentação; a seleção efetiva pelo card ainda exige teste no executável gerado.

## O que significa o estado

- **Trabalhando:** marcador explícito recente de início de turno, sem conclusão posterior observada. Para Codex, exige também writer lock ocupado. Um lock ocupado sozinho não significa trabalho.
- **Aguardando:** marcador explícito reconhecido de espera/aprovação, também sujeito a validade; não é inferido de silêncio.
- **Atividade recente:** atualização ou evento recente, sem prova suficiente de trabalho em execução.
- **Em repouso:** conclusão explícita observada.
- **Não confirmado:** observação ausente, antiga, futura ou insuficiente.

O reconhecimento de eventos depende da versão do aplicativo. As leituras limitadas podem não conter o início de um turno; arquivos JSONL podem atrasar. Um turno longo pode perder a confirmação de trabalho e ficar apenas recente. Hooks de atividade mais precisos não são instalados nesta etapa. Antigravity usa somente horários e nomes, portanto não recebe confirmação de trabalho a partir de conteúdo de banco ou transcript.

## Custo e privacidade

Sem dependências adicionais, serviço, tarefa agendada, API de modelo ou tráfego de rede na coleta. A leitura roda fora da interface, uma por vez, a cada cinco segundos enquanto o painel estiver aberto, com cache de metadados, até 8 MiB por varredura, até 32 rollouts Codex dos últimos três dias e até 64 entradas finais. Esses limites protegem recursos locais e não representam cotas de IA. As medições de CPU/RAM da 0.6.3 não são um benchmark desta candidata.

Faixas limitadas de JSONL Codex/Claude são lidas para extrair campos permitidos; campos de mensagens, prompts, raciocínio e ferramentas são ignorados pelo parser. Não há exportação ou persistência desse conteúdo. O Antigravity usa nomes/horários: corpos de bancos, transcripts e artefatos não são abertos. Diretórios/arquivos redirecionados são recusados. Rótulos são texto simples e nunca viram comandos ou destinos. Não publicar índices, IDs, títulos reais ou screenshots privados em fixtures ou commits.

## Referência chamada “Habbit”

O nome exato ainda depende do link do usuário. [Habit da Retriever](https://github.com/rtrvr-ai/habit), revisão `501ee00972ff5b64748b88531e1e5f3a310d2d68`, descobre históricos para avaliação; isso não comprova trabalho ao vivo. [Habblaud](https://github.com/marmottajr/habblaud), revisão `9d54caae43afc87b6f7f3c67cf92a5c82fe5beef`, corresponde melhor ao comportamento descrito: combina rollouts, nomes, presença e hooks opcionais.

O [probe Windows do Habblaud](https://github.com/marmottajr/habblaud/blob/9d54caae43afc87b6f7f3c67cf92a5c82fe5beef/server/sources/codex/locks.ts) tenta ler um byte da trava existente. Violação de lock indica ocupada; nunca é necessário adquirir, apagar ou alterar a trava. Nosso código é próprio e conserva as licenças do fork; nenhum desses produtos foi instalado ou incorporado.

Fontes primárias para abertura e eventos:

- [Comandos e deep links do Codex](https://learn.chatgpt.com/docs/app/commands).
- [Links do Claude Desktop](https://support.claude.com/en/articles/14729294-open-claude-desktop-with-a-link): chat existente e novo Code são destinos distintos.
- [Hooks do Claude Code](https://code.claude.com/docs/en/hooks) e [CLI](https://code.claude.com/docs/en/cli-reference).
- [Hooks do Antigravity](https://antigravity.google/docs/hooks/) e [solicitação de link para conversa existente](https://discuss.ai.google.dev/t/support-deep-linking-to-an-existing-conversation-by-id-antigravity-conversations-conversation-id/214793).

## Validação pendente e rollback

A revisão estática identificou e corrigiu filtro persistindo após desativação, página fora de faixa após encolhimento do catálogo e sucesso falso de ativação de janela. Há onze testes core novos (nove de sessões e dois de migração dos recursos), dois testes de plataforma e extensão do contrato de popover Windows. Nenhum foi executado ou compilado nesta missão: há suspensão operacional de novos jobs durante a manutenção DEV, cuja conclusão e liberação explícita de QA dependem da coordenação do host. Não executar build no host ou um `docker run` alternativo para contornar a suspensão. Uma exceção estreita de sincronização não equivale a liberar build/QA deste aplicativo.

Após liberação: formatar/verificar no Docker canônico, executar a suíte Linux, compilar binário/harness Windows, verificar Defender e validar visualmente filtro, paginação, desativação, destinos reais e estados. Somente então ativar o novo runtime e atualizar o rollback guardado. Nesta missão, o executável, a inicialização, o perfil diário e o rollback 0.6.3 permanecem intactos.

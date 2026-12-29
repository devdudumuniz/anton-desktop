# Sessões locais no card de atividade

O catálogo do Anton **0.8.1** separa sessões em execução de sessões que aguardam uma decisão. Os registros da [0.7.0](VALIDATION-0.7.0.md) e da [0.7.1](VALIDATION-0.7.1.md) documentam versões anteriores.

O painel apresenta sessões, estado observado, filtro por aplicativo e paginação. O feed explícito de tarefas `activity.json` permanece compatível. As sessões são descobertas somente quando a opção **IA → Sessões locais de programação** estiver ligada e o painel estiver aberto ou o widget de equipe estiver visível. A descoberta é desligada por padrão nas instalações novas; preferências existentes são preservadas. Desligar a opção limpa o catálogo, o filtro e a página; respostas atrasadas de uma leitura não o reativam.

Para ativar a descoberta no perfil, use a opção abaixo.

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

- **Trabalhando:** início confirmado e recente ou progresso recente do mesmo turno, sem conclusão posterior observada. Para Codex, exige também writer lock ocupado. Um lock ocupado sozinho não significa trabalho.
- **Aguardando:** marcador explícito reconhecido de espera/aprovação, também sujeito a validade; não é inferido de silêncio.
- **Atividade recente:** atualização ou evento recente, sem prova suficiente de trabalho em execução.
- **Em repouso:** conclusão explícita observada.
- **Não confirmado:** observação ausente, antiga, futura ou insuficiente.

O reconhecimento de eventos depende da versão do aplicativo. As leituras limitadas podem não conter o início de um turno; arquivos JSONL podem atrasar. Um turno longo pode perder a confirmação de trabalho e ficar apenas recente. Hooks de atividade mais precisos não são instalados nesta etapa. Antigravity usa somente horários e nomes, portanto não recebe confirmação de trabalho a partir de conteúdo de banco ou transcript.

## Custo e privacidade

Sem dependências adicionais, serviço, tarefa agendada, API de modelo ou tráfego de rede na coleta. A leitura roda fora da interface, uma por vez, a cada cinco segundos enquanto o painel estiver aberto, com cache de metadados, até 8 MiB por varredura, até 32 rollouts Codex dos últimos três dias e até 64 entradas finais. O widget da equipe também atualiza o catálogo a cada 15 segundos quando visível. No Codex, o Anton busca a marca de início de um turno em trechos de até 2,5 MiB, respeitando os 8 MiB por varredura. A busca examina até 16 MiB por registro carregado recentemente e pode levar vários ciclos. Eventos do mesmo turno prolongam a indicação de trabalho por até dois minutos. Um registro aberto ou uma contagem de tokens isolada não bastam. O fim ou a interrupção do turno encerram a indicação. As medições de CPU/RAM da 0.6.3 não são um benchmark desta candidata.

Faixas limitadas de JSONL Codex/Claude são lidas para extrair campos permitidos; campos de mensagens, prompts, raciocínio e ferramentas são ignorados pelo parser. Não há exportação ou persistência desse conteúdo. O Antigravity usa nomes/horários: corpos de bancos, transcripts e artefatos não são abertos. Diretórios/arquivos redirecionados são recusados. Rótulos são texto simples e nunca viram comandos ou destinos. Não publicar índices, IDs, títulos reais ou screenshots privados em fixtures ou commits.

## Referência Habblaud

O usuário esclareceu que a referência é [Habblaud](https://github.com/marmottajr/habblaud), pesquisado na revisão `9d54caae43afc87b6f7f3c67cf92a5c82fe5beef`. A comparação histórica usou sua combinação de metadados de rollouts, nomes, presença e hooks opcionais; não constitui integração nem prova de execução no Anton.

O [probe Windows do Habblaud](https://github.com/marmottajr/habblaud/blob/9d54caae43afc87b6f7f3c67cf92a5c82fe5beef/server/sources/codex/locks.ts) tenta ler um byte da trava existente. Violação de lock indica ocupada; nunca é necessário adquirir, apagar ou alterar a trava. Nosso código é próprio e conserva as licenças do fork; nenhum desses produtos foi instalado ou incorporado.

Fontes primárias para abertura e eventos:

- [Comandos e deep links do Codex](https://learn.chatgpt.com/docs/app/commands).
- [Links do Claude Desktop](https://support.claude.com/en/articles/14729294-open-claude-desktop-with-a-link): chat existente e novo Code são destinos distintos.
- [Hooks do Claude Code](https://code.claude.com/docs/en/hooks) e [CLI](https://code.claude.com/docs/en/cli-reference).
- [Hooks do Antigravity](https://antigravity.google/docs/hooks/) e [solicitação de link para conversa existente](https://discuss.ai.google.dev/t/support-deep-linking-to-an-existing-conversation-by-id-antigravity-conversations-conversation-id/214793).

## Preparação histórica da QA 0.6.4 e rollback

A revisão estática identificou e corrigiu filtro persistindo após desativação, página fora de faixa após encolhimento do catálogo e sucesso falso de ativação de janela. Há onze testes core novos (nove de sessões e dois de migração dos recursos), dois testes de plataforma e extensão do contrato de popover Windows. Na preparação deste mapa, a execução ainda estava suspensa. Depois, o titular liberou explicitamente a QA do DM Pulse. As cinco primeiras execuções passaram após corrigir o catálogo de traduções; 179 testes Linux passaram, e os harnesses Windows de shell e plataforma foram compilados com execução=false. Os testes manuais reais e as limitações ficam registrados em evidência privada; ver também [Anton e os agentes](ANTON-AGENTS.md). Não executar build no host ou um `docker run` alternativo para contornar a suspensão. Uma exceção estreita de sincronização não equivale a liberar build/QA deste aplicativo.

Após liberação: formatar/verificar no Docker canônico, executar a suíte Linux, compilar binário/harness Windows, verificar Defender e validar visualmente filtro, paginação, desativação, destinos reais e estados. Somente então ativar o novo runtime e atualizar o rollback guardado. Nesta missão, o executável, a inicialização, o perfil diário e o rollback 0.6.3 permanecem intactos.

## Matriz preservada da preparação do PR #1

Este mapa prepara a candidata publicada em `48c521cb503347834a01db5f4bd137454893d4f4`, sobre main `e5907756750184b8e1d8c7603fcb134a3d6c0a28`; não é um recibo de execução. Nenhum gate abaixo passou por esta documentação. A reserva desta revisão não libera Docker, EXE, perfil diário, merge ou publicação. A liberação deve ser específica para esta QA; grants de sincronização de outros trabalhos não servem.

Antes da admissão, o executor deve estabilizar e identificar os arquivos efetivamente montados. WIP fora do PR permanece preservado e precisa ser reconciliado ou declarado no manifesto: HEAD sozinho não identifica uma árvore local modificada. Não substituir o runtime/recuperação 0.6.3 nem usar seus resultados como validação 0.6.4.

### Testes existentes e cobertura esperada

Os nomes abaixo permitem conferir a presença e o resultado de cada teste no log real; não fixam o total da suíte inteira.

| Crate e arquivo | Teste existente | Contrato |
|---|---|---|
| `smooth-core`, `src/sessions.rs` | `sessions::tests::target_is_a_uuid_in_a_fixed_codex_route` | UUID válido e rota Codex fixa; rejeição de destinos arbitrários. |
| mesmo arquivo | `sessions::tests::display_text_cannot_hide_control_or_bidi_characters` | Rótulo simples, limitado e sem caracteres de controle/bidi. |
| mesmo arquivo | `sessions::tests::rfc3339_offsets_fraction_and_integer_seconds_agree` | Conversão de horários reconhecidos. |
| mesmo arquivo | `sessions::tests::invalid_timestamps_are_not_normalized` | Recusa de horários inválidos. |
| mesmo arquivo | `sessions::tests::index_extracts_only_display_metadata` | Campos permitidos do índice; conteúdo e URLs não se tornam destino. |
| mesmo arquivo | `sessions::tests::headers_keep_only_uuid_basename_and_time` | Cabeçalhos limitados a identidade, basename e horário. |
| mesmo arquivo | `sessions::tests::only_explicit_events_establish_lifecycle_state` | Estado derivado de marcadores explícitos reconhecidos. |
| mesmo arquivo | `sessions::tests::malformed_partial_and_oversize_records_are_ignored` | Registros incompletos, inválidos e grandes são ignorados. |
| mesmo arquivo | `sessions::tests::actionability_does_not_come_from_a_title_or_provider_process` | Estado/ação não são inferidos do título ou processo aberto. |
| `smooth-core`, `src/config.rs` | `config::tests::legacy_adjacent_resources_move_once_without_touching_agent_options` | Migração única e preservação de opções/geometria. |
| mesmo arquivo | `config::tests::resource_migration_preserves_separate_custom_islands_and_explicit_new_choices` | Layouts personalizados e escolhas explícitas preservados. |
| `smooth-platform`, `src/sessions.rs` | `sessions::tests::utc_dates_cross_year_and_leap_boundaries` | Diretórios de datas UTC em fronteiras de ano e ano bissexto. |
| mesmo arquivo | `sessions::tests::stale_start_never_claims_current_work` | Eventos antigos/futuros e atualização recente não confirmam trabalho. |

O contrato Windows do popover está em `smooth-shell`, `overlay::tests::floating_panels_leave_their_islands_in_place`: detalhes de Resources não deslocam a ilha e mantêm seu proprietário durante a travessia do ponteiro.

### Comandos e artefatos, somente após admissão

A [receita canônica](../tools/dm-build/README.md) continua sendo o ponto de entrada. As operações Cargo abaixo pertencem ao contêiner admitido, nunca ao host:

| Gate | Comando/entrada existente | Evidência necessária |
|---|---|---|
| Formatação | `cargo fmt --all -- --check` | Código real e log; o `build.sh` atual não executa esse passo. |
| Onze testes core e regressões Linux | `cargo test --locked --offline -p smooth-core -p smooth-motion -p smooth-shapes --jobs 4` | Log canônico com os onze nomes/resultados, resumo da suíte e native exit. Já previsto em `build.sh`. |
| Binário Windows | `cargo build --release --locked --offline --target x86_64-pc-windows-gnu -p smooth-shell --bin dmpulse --jobs 4` | `dmpulse.exe`, `SHA256SUMS.txt`, `dmpulse-pe.txt`, `toolchain.txt`, `source-inputs.sha256` e `build-tools.sha256`, já previstos na receita. |
| Compilação dos dois harnesses Windows | `cargo test --release --locked --offline --no-run --target x86_64-pc-windows-gnu -p smooth-platform -p smooth-shell --jobs 4` | Log de compilação e identificação/hash dos harnesses; registrar `executed=false`. A receita foi corrigida para compilar ambos os harnesses; execução de testes Windows continua separada e não foi afirmada por esse build Linux. |
| Execução dos testes Windows | Ambiente Windows de testes admitido, com os harnesses identificados | Resultados separados dos dois testes de plataforma e do contrato de popover. Linux/MinGW só compila; abrir o app para teste manual não equivale a executar a suíte nem autoriza toolchain no host. |

Não repetir essas etapas fora do job aprovado. O wrapper atual usa uma tag de toolchain e cache persistente de projeto: antes da janela, faltam confirmar o ID imutável da imagem, a disponibilidade offline para este lock, os hashes dos inputs, os recursos e o escopo das montagens. A receita de imagem não prova que a imagem/cache estejam disponíveis agora. Não provisionar, atualizar dependências nem contornar HOLD por este documento.

O resultado deve apontar para o recibo canônico do job, com ID completo, native exit, Capture, Removed, Verified e ausência confirmada. O log/harness de compilação não deve ser convertido em resultado de teste Windows executado.

### Aceite Windows e reversão

| Gate | Procedimento/entrada | Evidência para fechar |
|---|---|---|
| Defender | Verificar o executável recém-gerado pelo SHA; seguir o procedimento Defender já usado em [0.6.3](VALIDATION-0.6.3.md), sem desativar proteção ou remover marca de download. | Novo Scan ID, eventos de início/fim correspondentes e detecções da janela coletada. O Scan ID antigo não cobre o arquivo novo; ainda não há SHA/Scan ID desta candidata. |
| Recursos e dock | App manual identificado por SHA, após liberação: amostras reais, lados/monitores, hover/clique/travessia, clique externo, Home persistente, ausência de fundo colorido e alternar/minimizar/restaurar. | Observações/capturas privadas por cenário; medidas da 0.6.3 não são benchmark 0.6.4. Ver [RESOURCE-CARD](RESOURCE-CARD.md). |
| Sessões | Começar com descoberta desligada; conferir opt-in, filtro, paginação, encolhimento do catálogo e desativação com leitura atrasada. Validar a sessão Codex exata e o foco/manual de Claude/Antigravity sem executar resume/attach. | Resultados sintéticos separados da observação real guiada; não publicar mensagens, IDs, títulos, paths pessoais ou screenshots privados. Confirmar ausência/falha de ativação honestamente e manter os limites de coleta. |
| Rollback/ativação | [Set-DMPulseDesktop.ps1](../tools/windows/Set-DMPulseDesktop.ps1) e [DESKTOP-STARTUP](DESKTOP-STARTUP.md): Capture, revisão do snapshot/hash, Apply e Rollback somente na janela autorizada. | Snapshot/helper/hashes e recibos privados correspondentes ao executável; reversão real de Run/StartupApproved e barra nativa. Preservar a recuperação 0.6.3; nenhum logon/reinício é PASS sem observação própria. |

Esta matriz é um registro da preparação do PR #1. A evolução Anton usa [ANTON-AGENTS](ANTON-AGENTS.md), com novos gates por SHA. Widgets de desktop, notícias, PNCP e lockscreen seguem pendentes, conforme [OWN-WIDGETS](OWN-WIDGETS.md). Voz é um adicional local opcional; depende de um reconhecedor suportado e não deve ser declarada homologada por compilação.

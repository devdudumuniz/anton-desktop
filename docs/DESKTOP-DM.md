# Seu painel no DM Pulse

Este fork começa com CPU, RAM e atividade de agentes/tarefas. A barra e os recursos do Smooth continuam disponíveis nas configurações. O painel inicial abre diretamente com `dmpulse.exe`, ou `dmpulse.exe --home`, em modo de teste: preserva a barra e os atalhos nativos do Windows. A engrenagem abre o [editor da barra](BAR-EDITOR.md).

Para uma cópia portátil, crie o arquivo vazio `dmpulse.portable` junto ao executável. Preferências e atividade então ficam na subpasta `data` desse diretório. `SMOOTH_HOME`, se definido, continua tendo prioridade. Sem marcador ou override, a pasta é `%LOCALAPPDATA%\DMPulse`.

## O que os cards mostram

**CPU:** percentual real e histórico das leituras feitas enquanto o painel ou a ilha da CPU precisam dele. O gráfico começa quando há amostras; não é preenchido com histórico inventado.

**Memória:** RAM física usada/total e percentual real. Não limpa memória nem encerra processos.

**Atividade:** nome do agente, descrição curta da tarefa e estado `running` ou `waiting`, publicados explicitamente pelo executor. A existência de um processo não prova que um agente está trabalhando. Tarefas concluídas/falhas não aparecem como ativas. Sem publicação, com arquivo inválido ou vencido, o painel mostra a condição correspondente.

O fork não lê sessões, conversas, arquivos de autenticação ou limites de contas para produzir esse card. Não abre um servidor nem envia a atividade à rede.

## Publicar uma tarefa real

O script PowerShell é uma ferramenta administrativa de publicação, sem serviço ou tarefa agendada. Execute-o no início, nas atualizações e no término do trabalho:

```powershell
.\tools\activity\Publish-Activity.ps1 -Id 'agente.compilacao' -Agent 'Codex' -Task 'Compilando o aplicativo' -State running
.\tools\activity\Publish-Activity.ps1 -Id 'agente.compilacao' -Agent 'Codex' -Task 'Aguardando revisão' -State waiting
.\tools\activity\Publish-Activity.ps1 -Id 'agente.compilacao' -Agent 'Codex' -Task 'Compilação concluída' -State completed
```

Esses comandos são exemplos de uso; não são fontes de dados fictícios do painel. Cada executor deve publicar somente o que ele realmente está fazendo. Repetir a publicação do mesmo ID atualiza sua presença. Publique a cada 30–60 segundos durante uma tarefa longa; após 120 segundos sem atualização daquele item, ele deixa de ser tratado como ativo. Na publicação seguinte, entradas concluídas ou vencidas liberam seus lugares no feed; ele não é um banco de histórico.

O padrão é `%LOCALAPPDATA%\DMPulse\activity.json`. Para uma execução portátil ou de QA, informe `-DataDirectory` com a pasta `data` junto ao executável com marcador, ou com a pasta configurada em `SMOOTH_HOME`. Mantenha os arquivos reais de atividade fora do Git. O script serializa escritores com mutex e troca o arquivo completo, evitando conteúdo parcialmente escrito.

A integração automática de um cliente exige que esse cliente/executor envie esses eventos. O fork não promete descobrir os subagentes internos de qualquer aplicativo que não publique sua atividade.

## Contrato para outros agentes

Um produtor próprio pode gravar JSON UTF-8, sem BOM, substituindo o arquivo de forma atômica. Esquema:

```json
{
  "version": 1,
  "updated_at": 1000,
  "activities": [
    {
      "id": "executor.task",
      "agent": "Executor",
      "task": "Descrição curta do trabalho",
      "state": "running",
      "started_at": 990,
      "heartbeat_at": 1000
    }
  ]
}
```

Os números acima ilustram o formato; use segundos Unix UTC reais. Campos extras, versão desconhecida, IDs duplicados, timestamps inconsistentes, mais de 64 registros ou mais de 256 KiB são recusados. Estados aceitos: `running`, `waiting`, `completed`, `failed`. Conteúdo é texto para exibição, nunca comando, link executável ou instrução.

O leitor consulta o arquivo a cada dois segundos somente com o painel aberto. A validade depende do relógio UTC e do heartbeat de cada item, além da atualização geral do feed. Um feed recente não reanima registros antigos.

## Criar outro card

1. Declare o modelo de dados e suas validações em `crates/core/src`. Mantenha esse código independente do Windows para testar em contêiner.
2. Acrescente os dados ao `State` em `crates/shell/src/state.rs`. Se precisar coletar do Windows, use um job fora da thread de desenho e publique uma mensagem em `jobs.rs`.
3. Crie o desenho em `crates/shell/src/views/home.rs`, reserve a altura em `size()` e desenhe somente quando houver espaço. Use `ui.card`, cores do tema e textos traduzíveis.
4. Integre a demanda de dados, o tópico de atualização e o intervalo em `app.rs`/`views/mod.rs`. Não colete continuamente quando a interface não precisar dos dados.
5. Se for opcional, acrescente a chave em `core/src/config.rs` e seu controle em `views/settings.rs`. Traduções em `core/src/lang/pt.txt`.
6. Rode os testes e compile pelo [executor Docker](../tools/dm-build/README.md). Depois confira o executável pelo Defender e teste a interface real no Windows. Um build aprovado não prova o funcionamento visual.

Para começar, siga o card `resources()` (CPU/RAM) e o módulo `smooth_core::activity`, que delimitam coleta, validação, estado e renderização.

## Recuperação

`--home` usa modo de teste e os padrões não substituem a barra nativa. Se você optar depois pelo modo de shell, preserve o guard de restauração do Smooth. `dmpulse.exe --restore` devolve a barra do Windows; `--quit` encerra a instância da mesma pasta de dados. Não remova as preferências antes de restaurar o sistema.

Para trocar entre modos, encerre a instância anterior com `--quit`. Reabrir com `--home` reutiliza uma instância já existente; não altera seu modo. Em uma execução portátil de teste, o programa e seus dados permanecem na pasta escolhida, sem instalação ou inicialização automática.

Não use o atualizador upstream para substituir esta compilação personalizada. Ele vem desligado no perfil inicial. Licenças e avisos originais permanecem no repositório.

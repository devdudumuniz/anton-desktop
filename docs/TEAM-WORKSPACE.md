# Tarefas, ideias e conselho

Implementado na fonte candidata **0.7.1**, compilada e ainda **não ativada**. Este contrato não declara homologação visual. Veja [validação e pendências](VALIDATION-0.7.1.md).

O botão de agentes ao lado da esfera abre três abas. **Tarefas** é a checklist geral, independente de agente, projeto ou sessão. As sessões são destinos de instruções; o seletor Codex/Claude/Antigravity é um filtro real, separado das abas.

## Checklist geral

O quadro agrega tarefas pessoais criadas no painel, publicações `team.json` (ou `todo.md` quando o JSON não existe) e tarefas estruturadas do Claude Code, com opt-in. O JSON explícito prevalece sobre o Markdown. Nenhuma conversa é minerada para inventar tarefas; planos privados de fontes sem integração precisam ser publicados pelos agentes.

Tarefas pessoais não exigem sessão. Sua checkbox registra uma marcação do usuário, sem alterar os estados publicados pelos agentes. Selecionar uma tarefa permite escolher um destino explícito no compositor. Marcar uma tarefa não envia comando nem confirma execução de um agente.

Pendentes/Concluídas são filtros. **Exportar todo.md** é opcional e explícito; atualizar o painel não sobrescreve o documento. O botão nas configurações abre a checklist no painel.

## Ideias e projetos

**Registrar ideia** e **Propor projeto** criam propostas, sem execução. Correções e tarefas definidas seguem diretamente pela checklist e pelos comandos, dentro das autorizações existentes. Não há classificador semântico local homologado que reconheça toda ideia em texto livre: a escolha explícita da interface é complementada pela política enviada aos agentes.

O Conselho registra relevância, benefício, custo, riscos e alternativas. Não simula agentes, opiniões, consenso, entrega ou conclusão. Solicitar parecer usa o destino escolhido e só muda o estado para avaliação após ACK. O backend ativo do Codex continua inacessível pelo proxy neste host; Claude Code e Antigravity não têm bridge de envio homologada.

## Pareceres publicados

O agente publica um arquivo JSON exclusivo em `data/council-reviews`, no modo portátil. Não deve editar `council.json`, que contém decisões humanas. Exemplo apenas de formato:

```json
{
  "proposal_id": "ID-da-proposta-existente",
  "review": {
    "id": "ID-unico-do-recibo",
    "author": "Nome do revisor",
    "provider": "codex",
    "verdict": "revise",
    "rationale": "Análise crítica em uma linha",
    "evidence": "Evidências realmente consultadas",
    "reference": "Referência ao recibo original",
    "at": 1798492800
  }
}
```

`provider`: `codex`, `claude` ou `antigravity`. `verdict`: `approve`, `revise` ou `reject`. Horário Unix em segundos; proposta existente, parecer entre sua criação e o presente. Referências são texto, nunca comandos ou URLs abertos automaticamente.

A importação valida o lote e preserva os recibos. Conteúdo idêntico não duplica nem regrava o quadro; IDs com conteúdo diferente são recusados. Um arquivo inválido preserva o quadro anterior. A origem é uma publicação local explícita: o nome do autor no JSON não autentica criptograficamente o agente.

## Decisão

Aprovar ou rejeitar exige parecer com evidência/referência, justificativa e clique explícito do usuário. Parecer favorável não aprova sozinho; parecer contrário permanece visível mesmo quando a decisão humana diverge. Há paginação de todos os pareceres e referências completas no hover. Adiar preserva histórico e permite retomar. Aprovar não inicia execução automaticamente. O rollback preserva os dados.

## Esfera e voz

A esfera e o botão de agentes compartilham a pílula de 40 px, inclusive durante mídia/notificações. As 80 partículas usam Windows Composition, sem repintura por frame na aplicação. A animação pausa com a barra oculta e respeita movimento reduzido.

Escuta, transcrição, espera de confirmação e erro acompanham eventos reais. Os modos de execução/resposta e a entrada de intensidade existem no componente visual, mas não são ligados a sinais simulados: o nível de áudio nesta revisão é zero. Voz segue opcional e desligada por padrão, sem modelo baixado, serviço ou microfone aberto quando desativada. Veja [motores e transportes](ANTON-AGENTS.md).

Implementação nativa própria, inspirada na referência [Particles Orb](https://voiceorbs.vercel.app/orbs/particles-orb).

# Anton Desktop 0.8.1 · quadro de aceite do assistente

**Aceite parcial.** O executável foi compilado e testado no Windows. A detecção de atividade usa metadados. Envio a agentes, resposta por voz e conclusão de uma missão exigem comprovação própria. As evidências das versões [0.7.0](VALIDATION-0.7.0.md) e [0.7.1](VALIDATION-0.7.1.md) pertencem às respectivas versões.

A matriz abaixo separa recursos disponíveis e fluxos que ainda dependem de validação.

## Distribuição

A edição pública funciona sem conta. O pareamento fica indisponível quando a compilação não indica um destino HTTPS. Distribuidores podem definir `ANTON_ZUZA_HOST` durante a compilação com apenas o nome DNS do serviço autorizado, sem esquema, porta ou caminho. A tela de IA exibe esse nome antes da aprovação. O processo ignora alterações dessa variável após a compilação.

Os nomes relativos dos catálogos podem ser configurados na compilação com `ANTON_TEAM_CATALOG` e `ANTON_SKILLS_CATALOG`. O usuário escolhe a pasta local que contém os arquivos. Caminhos absolutos, atalhos para fora da pasta e componentes de navegação para a pasta pai não são aceitos.

## Uso previsto

O botão ao lado da esfera abre o **Chat** sem ligar o microfone. Em **Mais opções** ficam a checklist de **Tarefas**, **Ideias**, **Conselho**, as publicações locais e o histórico. O sinal de mais do topo prepara uma conversa local. Se houver um rascunho, o Anton pede que você o preserve ou limpe primeiro. Os acompanhamentos continuam ativos.

Os símbolos do topo filtram o catálogo autorizado. O Anton tenta usar o ícone do aplicativo instalado e exibe iniciais se a imagem estiver indisponível. Clique no ícone de uma linha para selecionar o destino. Clique no título para abrir a sessão do Codex ou mostrar o aplicativo nos demais casos. A dica de cada linha identifica a ação disponível. Aprovação, revisão, resposta pendente, falha e interrupção dependem de sinais explícitos. Um turno concluído ainda exige conferir a entrega.

**Enter** processa a pergunta ou prepara a instrução. **Shift+Enter** insere uma quebra de linha. **Esc** fecha a camada em uso e preserva os trabalhos de fundo. Use **#** ou o botão de contexto para selecionar um arquivo ou pasta local. O rascunho recebe apenas o caminho. Confira o caminho e o destinatário antes de confirmar o envio. **Ferramentas** reúne consultas de memória, resumo local de documentos e as ações disponíveis para a sessão. O modelo é controlado pela sessão de destino.

Na voz, a prévia opcional do SAPI aparece somente durante ditado autorizado. Hipóteses não disparam tarefas. O adaptador Whisper local trabalha por frase completa. Durante a resposta a uma consulta de [CPU e RAM](RESOURCE-CARD.md), o histórico do painel usa os valores da coleta correspondente. A leitura em voz alta depende de ativação nas configurações.

**Configurações → IA** reúne as fontes, os comandos e as opções de voz. Microfone, F8, consultas locais por voz, organização por voz e leitura em voz alta são opções independentes, inicialmente desligadas. Segure F8 no painel com a escuta contínua desligada para ditar. A esfera alterna a escuta. Com ativação configurada, diga a frase seguida do pedido. O modo contínuo mantém uma janela de 30 segundos. “Pare de falar” interrompe a leitura. “Pare de ouvir” encerra a captura. “Substitua X por Y” corrige uma ocorrência única no ditado. “Leia tudo” solicita a leitura integral da resposta em partes.

O usuário pode perguntar “Quem está trabalhando agora?”, “Quais tarefas dependem de mim?”, “O que mudou desde ontem?”, “Por que isso parou?”, “Minhas missões” e “Meus avisos”. A fonte de cada resposta limita a afirmação possível. Uma atualização de metadados não prova avanço de uma tarefa. “Todo dia útil, resuma minhas pendências às 09:00 do projeto Alfa” configura um resumo local. “Consultar rotina”, “suspenda a rotina”, “retome a rotina” e “excluir rotina” controlam o agendamento. A exclusão exige texto. Há uma rotina de resumo por perfil.

### Preferências e privacidade

No painel, escreva “Prefira Codex para o projeto Aurora” e “Defina o alias Farol para o projeto Aurora”. “Liste preferências” mostra a origem e a revisão. Use “Esqueça o agente do projeto Aurora” ou “Esqueça o alias Farol” para remover um vínculo. A preferência ordena as escolhas ambíguas, e o nome alternativo ajuda a localizar o assunto. O texto encaminhado continua visível na revisão. Um agente indicado no pedido tem prioridade e uma preferência não transfere a responsabilidade de uma tarefa ativa.

**Modo privado** suspende o uso e a edição dessas preferências. Mudar de modo limpa o diálogo local. No modo privado, o bloqueio ou desligamento da tela também limpa o diálogo. Para limpar a qualquer momento, use a lixeira ou escreva “Esqueça esta conversa”. Tarefas, avisos, rotinas e identificadores de entregas permanecem. Uma frase ditada para alterar preferências fica em rascunho. A palavra de ativação não autentica o usuário.

### Especialistas e lembretes

Em **IA → Catálogos da equipe**, indique a pasta local com os arquivos `agents.yaml` e `skills.manifest.json`. A consulta é opcional. Deixe o caminho vazio para desativá-la. “Liste especialistas”, “Qual especialista para redes?” e “Habilidades para Docker” consultam [metadados](../crates/core/src/specialists.rs) em [dois arquivos fixos](../crates/platform/src/specialists.rs). Só aparecem especialistas cadastrados como ativos. A lista não dá acesso ao agente e não executa scripts de habilidades. A confirmação de um vínculo com uma sessão continua separada.

Experimente “Criar alarme para amanhã às 07:30”, “Me lembre de conferir a agenda amanhã às 18:00” e “Criar lembrete de beber água todos os dias às 10:00”. “Listar alarmes e lembretes” mostra os identificadores. Para alterar um item, use seu número, por exemplo “Adiar lembrete 1 por 10 minutos”, “Reagendar lembrete 1 para amanhã às 11:00”, “Suspender lembrete 1” ou “Retomar lembrete 1”. Com **Organizar por voz** habilitado, alterações locais reversíveis podem partir de uma frase completa. A exclusão exige texto.

O Anton grava os avisos pessoais em `reminders.json` no perfil local. Não coloque segredos nos títulos. O painel de agenda inclui os avisos previstos para o dia. O aplicativo verifica os horários uma vez por minuto enquanto estiver ativo e usa o relógio local. Os avisos vencidos aguardam o retorno do aplicativo, inclusive depois de bloquear o Windows. Um alarme usa os alertas do Anton. Ele não desperta a máquina nem toca com o aplicativo fechado. O horário de silêncio suprime a leitura e o aviso flutuante automático. Os detalhes ficam na conversa.

“Só me interrompa se precisar de mim” restringe os avisos de agentes a decisões, falhas e impedimentos. As demais respostas ficam no histórico. Os alarmes pessoais continuam independentes. Para desfazer, diga “Volte a avisar sobre os agentes” ou ajuste **IA → Só decisões e impedimentos**.

### Consultar arquivos e contexto do VESTA

Com a pesquisa de arquivos do Windows habilitada no Anton, peça “Localizar arquivo relatório”. A [consulta por nome](../crates/shell/src/documents.rs) usa o índice do perfil e considera até dez correspondências, incluindo as pastas que depois serão filtradas. A ausência de resultados não prova que um arquivo não existe. Nenhum conteúdo é lido nessa busca.

Em **IA → Arquivos locais**, use **Resumo de documento** ou peça “Resuma um arquivo”. Selecione no Windows um TXT ou Markdown local em UTF-8, até 256 KiB. O [resumo por trechos](../crates/core/src/document.rs) indica linhas do original. A leitura não executa instruções do texto. A seleção vale para um único arquivo. Não escolha documentos sensíveis. A resposta não é falada automaticamente. “Leia tudo” pode vocalizar o conteúdo após a seleção.

**Contexto VESTA** ou “Consultar VESTA” abre o seletor para uma exportação JSON do Atlas no formato [TaskPacket v1](../crates/core/src/vesta.rs). O painel apresenta somente estados e referências estruturadas do arquivo. A consulta não acessa um servidor VESTA nem valida a assinatura, a autorização vigente ou a conclusão de negócio. Confira o registro atual na origem antes de decidir. O [leitor local](../crates/platform/src/local_text.rs) aceita arquivos UTF-8 de até 256 KiB, rejeita caminhos de rede, links e arquivos que exigem recuperação da nuvem. As consultas não têm ligação com o envio aos agentes.

### Entrada por voz

O caminho padrão requer reconhecedor SAPI pt-BR. A presença de uma voz para leitura ou de um reconhecedor OneCore não comprova que o SAPI de desktop possa ditar. O pacote portátil não adiciona uma identidade MSIX para usar as APIs de [reconhecimento do Windows](https://learn.microsoft.com/en-us/windows/apps/develop/input/speech-recognition). Consulte os [requisitos de identidade dessas APIs](https://learn.microsoft.com/en-us/windows/apps/desktop/modernize/winrt-api-desktop-app-support).

Se já houver uma instalação confiável de whisper.cpp compatível com o Zuza, escolha **Whisper local** em **IA** e indique `whisper-cli.exe` e um modelo multilíngue `ggml-*.bin`. A mudança desliga a escuta e o F8 até nova ativação. O Anton pede [áudio ao Windows](https://microsoft.github.io/windows-docs-rs/doc/windows/Win32/Media/Audio/struct.IAudioCaptureClient.html) em PCM mono de 16 kHz. O processo local recebe uma frase em memória pela [entrada padrão](https://github.com/ggml-org/whisper.cpp/blob/master/examples/common-whisper.cpp) e transcreve em português com [dois threads de CPU](https://github.com/ggml-org/whisper.cpp/blob/master/examples/cli/cli.cpp). O usuário escolhe o executável. A validação do caminho não atesta sua procedência.

Uma pausa de cerca de um segundo delimita a frase. Acima de 28 segundos por trecho, o reconhecimento descarta a fala. Ao soltar F8, a captura tenta consumir os últimos pacotes em até 250 ms. Cancelar a escuta descarta o áudio pendente. A latência inclui carregar o modelo a cada frase. Esse fluxo ainda não foi medido neste computador.

### Sessões do Zuza

1. Em **Configurações → IA → Zuza**, informe o código temporário de **Dispositivos** e escolha **Parear**. Confira o dispositivo na conta antes de aprová-lo. O pareamento é opcional, usa HTTPS no domínio exibido em Configurações e depende das permissões reais da conta. O token da nova sessão permanece em memória. O Anton não lê o perfil do navegador.
2. Informe o UUID da organização e a chave exata do projeto. **Carregar** consulta o catálogo de sessões. Há um limite de 64 entradas por consulta e o Anton recusa resultados parciais. **Ver sessões** mostra título, identificador e estado de ciclo de vida. O catálogo não identifica quem está trabalhando agora nem garante acesso às tarefas do projeto inteiro.
3. Escolha a sessão de destino e use **Ver agente**. A consulta procura o vínculo oficial com Codex, Claude Code ou Antigravity, a sessão nativa, o prazo de validade e o estado do turno. Exibe tokens de entrada e saída quando ambos foram informados. Exige UUID nativo, uma sessão de origem vinculada no mesmo projeto e uma colaboração sem corte de participantes. Sem vínculo verificável, ficam impedidos os pedidos dirigidos nominalmente a um agente. Um envio genérico entre sessões é identificado como tal. A confirmação expira em 90 segundos. Com **Executar instruções** ativo, revise a organização, o projeto, a origem, o destino e o texto. O Anton volta a conferir o vínculo antes do envio nominal.
4. **Ver entrega** verifica o recibo. O acompanhamento automático percorre os recibos do projeto enquanto o desktop está ativo. A aceitação pelo servidor, a incorporação após um turno e a resposta são eventos diferentes. A consulta compara os identificadores da mensagem, origem, destino, correlação e resposta. A autoria do agente requer confirmação na colaboração. Um resumo é uma afirmação do remetente e precisa de evidência para comprovar o resultado.
5. Desconectar ou bloquear o Windows encerra a sessão local e impede novos envios. Uma mensagem já recebida pelo servidor pode continuar em execução. Para revogar o dispositivo use o Zuza. Para retomar a observação, pareie novamente e carregue o mesmo projeto. Entrega incerta ou encerrada sem resultado exige conferência manual antes de liberar o destino. Essa liberação não envia outra mensagem.

O perfil registra identificadores de organização, projeto, sessões, mensagens, entregas e tentativas, o agente e revisor indicados, o SHA de entrega quando necessário e se houve repasse. As respostas HTTPS podem incluir mensagens. O adaptador confere autoria, resumo, estado, referências de commit e parecer do resultado correspondente. O recibo não contém credenciais, histórico ou texto do pedido. As regras de retenção do Zuza se aplicam aos dados recebidos pela plataforma.

### Revisão e repasse

1. No catálogo do Zuza, escolha primeiro a sessão revisora, use **Ver agente** e **Usar na revisão**. Selecione então o executor e confira o vínculo dele. As duas sessões precisam ser independentes, ativas, vinculadas a agentes distintos, no mesmo projeto, organização e sessão pai.
2. Escreva a missão. Confira as sessões e a instrução. A consulta paralela permanece local. **Só executar** autoriza a primeira etapa. **Executar e revisar** autoriza também uma única etapa condicional. O Anton mantém essa autorização na memória por até oito horas na conexão atual. “Cancelar revisões automáticas” por texto retira autorizações futuras da conexão. Os envios em andamento continuam.
3. O [acompanhamento](../crates/shell/src/zuza_review.rs) aguarda incorporação e resultado do agente correlacionado ao pedido. Para revisão automática, o resultado deve declarar entrega estruturada e referência de commit com SHA completo. Não basta colar um hash no resumo. O Anton confere a entrega e os vínculos novamente. Envia só a referência, o SHA e uma instrução fixa de leitura, sem modificar nem publicar. O parecer precisa corresponder ao mesmo SHA. O veredito do revisor não comprova por si só que os testes passaram.
4. Se o executor reportar falha ou bloqueio estruturado, a autorização conjunta permite apenas um aviso fixo ao revisor, sem o motivo nem o histórico. Consulte o impedimento na origem. O estado de incorporação do aviso não prova leitura. Pedidos de alteração voltam à conversa para decisão. Ainda falta devolver automaticamente uma correção ao executor.
5. Recarregar o catálogo, trocar de projeto, desconectar, bloquear ou reiniciar elimina a autorização automática. As referências de entregas aguardando revisão sobrevivem no perfil. Reconecte ao mesmo projeto, consulte “Revisões pendentes”, selecione o revisor e use **Ver agente**. Peça “Revisar entrega” ou “Notificar falha” e confirme o destino. Se houver mais de uma opção, inclua o ID de entrega. Se o envio foi recusado antes de chegar ao serviço, a pendência volta à lista. Se o recebimento ficou incerto, confira o destino antes de liberar. O Anton não repete o envio sozinho.

Para revisar um resultado do Codex, selecione a sessão vinculada ao Claude, clique em **Ver agente** e peça “Peça ao Claude para revisar o resultado do Codex”. Para repassar apenas um diagnóstico, use “Envie ao Codex só o diagnóstico do Claude”. Esse segundo pedido exige resumo separado com o rótulo **Diagnóstico**. Confira o trecho e a instrução de leitura antes de enviar. O texto citado é tratado como dado. O Anton não inclui histórico, arquivos ou mensagens de outras sessões.

O diálogo conserva até 16 resumos elegíveis em memória. Não escolhe entre dois resultados compatíveis. Limpar o diálogo, mudar de projeto, bloquear o computador ou desconectar descarta esses resumos. Um repasse exige confirmação específica e consome o resumo se houve aceite ou recebimento incerto. A recusa anterior ao envio preserva o resumo. Um resultado reservado para a revisão por commit não é encaminhado pelo atalho de resumo. O resultado de um repasse não pode gerar outro repasse.

Se a conexão cair no meio do envio ao revisor, selecione o destino e use **Conferir envio**. O painel associa a tentativa ao resultado de origem. **Confirmei a recusa** libera o item para nova autorização. **Confirmei o recebimento** encerra essa pendência sem atribuir um resultado ao agente. Se houver dúvida, volte sem liberar.

### Checklist da equipe

Com **Tarefas da equipe** ativo e o Zuza pareado, informe a organização e o UUID do espaço em **IA → Espaço da equipe**. **Consultar** lê tarefas de todo o espaço, que pode incluir vários projetos. As linhas do Zuza na aba **Tarefas** mostram nome, função, estado informado e idade da consulta. Clique numa linha para ver a origem e a data da última alteração. Também é possível pedir “Tarefas do Zuza”. Esse resumo mostra até 32 itens. A checklist é paginada.

O limite local é de 32 agentes e 512 tarefas. A consulta rejeita um retorno de 200 tarefas de um único agente porque a origem não indica se há mais itens. O painel não mistura identificadores de tarefas da equipe com sessões nativas. As tarefas externas são somente para consulta, ficam fora da exportação para `todo.md` e não autorizam comandos. Remova a lista em **IA** para limpar os dados dessa consulta e o diálogo.

## Implementação e limites

| Área | Base reaproveitada | Alteração na fonte | Limite que precisa de prova ou implementação |
| --- | --- | --- | --- |
| Painel e esfera | Dock nativo, compositor, acessibilidade e movimento reduzido | [Painel](../crates/shell/src/views/home.rs), [estados](../crates/shell/src/views/bar.rs), [partículas](../crates/compose/src/parts.rs), níveis reais de entrada e saída | Conferir estados, foco, DPI, tela reduzida, hover, CPU e memória no Windows |
| Conversa | Editor, relógio, preferências e catálogo local | [Respostas, rascunho e confirmação](../crates/shell/src/assistant.rs), histórico privado de 16 respostas e até 16 missões recentes | Gramática explícita em português. Conversação livre, correção arbitrária e identidade por voz não verificadas |
| Voz local opcional | [Reconhecedor local](../crates/platform/src/voice.rs) e áudio do Windows | [Leitura SAPI](../crates/platform/src/speech.rs), [captura WASAPI](../crates/platform/src/voice_capture.rs), [frases](../crates/core/src/utterance.rs), [Whisper opcional](../crates/platform/src/whisper.rs), cancelamento e proteção contra eco | Sem reconhecedor SAPI clássico e sem componentes nos caminhos padrão do Zuza consultados. Falta prova acústica de captura, fala, eco, ruído, interrupção e sotaques. Nenhum modelo baixado |
| Equipe e decisão | [Checklist](ANTON-AGENTS.md), [Ideias e Conselho](TEAM-WORKSPACE.md) | [Conversão de proposta aprovada](../crates/platform/src/team.rs) preserva autor, decisão e vínculo. Repetir a conversão deve localizar a tarefa já criada | Testar decisão humana, duas avaliações reais, recusa, conflito e reinício. O nome local é atribuição, sem autenticação adicional |
| Localização | Tarefas estruturadas, atividade e metadados autorizados | [Consulta e roteamento](../crates/core/src/assistant.rs) por responsável, título, projeto, agente, sessão e data de atualização. [Preferências e apelidos](../crates/core/src/preferences.rs) por projeto | Testar persistência, correção, esquecimento e modo privado. Faltam busca por arquivo e decisão e avaliação de especialidade |
| Entrega | [Proxy do Codex](../crates/platform/src/agent_control.rs) em sessão carregada | Distingue iniciar, orientar e consultar. Confirmação de texto limitada a 90 s. Reserva o identificador antes de enviar. Uma entrega incerta exige conferência do usuário antes de liberar o destino | A conexão histórica com o proxy falhou. A revalidação atual e o resultado real de cada envio continuam pendentes. Conferência manual não comprova entrega |
| Coordenação | Painel, relógio e catálogo | [Plano e repasse](../crates/core/src/mission.rs), [revisão condicional](../crates/shell/src/zuza_review.rs), [observação do turno](../crates/shell/src/watch.rs), [interrupção](../crates/shell/src/interrupt.rs) | Faltam prova em sessões reais, transferência de responsabilidade, pausa e reconciliação entre provedores |
| Pessoal | Agenda, tarefas pessoais, temporizador, clima, catálogo, janelas e controle de áudio | [Ações locais](../crates/shell/src/personal.rs), [rotina diária ou útil](../crates/core/src/routines.rs), [lembretes e alarmes recorrentes](../crates/core/src/reminders.rs), controle e reversão de janela ou mídia | Testar os efeitos no destino, adiamento, silêncio, reinício e volume por leitura de retorno. Reagendamento geral, arquivos e comunicações ainda incompletos |
| Zuza | Contratos de pareamento, sessões, colaboração e equipe | [Conexão](../crates/platform/src/zuza.rs), [vínculo](../crates/platform/src/zuza_binding.rs), [tarefas](../crates/platform/src/zuza_tasks.rs), [mensagem e recibo](../crates/platform/src/zuza_delivery.rs), [painel e recuperação](../crates/shell/src/zuza.rs) | Nenhuma conexão ou mensagem de teste. Faltam prova do pareamento, sessão ativa, autorização de ambos os lados, entrega, resposta correlacionada e recuperação |
| Outras integrações | Perfis do catálogo local da equipe, habilidades do Zuza, Atlas VESTA e índice do Windows | Consulta opcional a catálogos e arquivos selecionados | Faltam testar exportações e catálogos reais, associar especialistas a sessões executoras, conectar decisões vigentes do VESTA, outros dispositivos, casa conectada, câmeras e [widgets próprios](OWN-WIDGETS.md) |

O modo SAPI usa os [eventos de reconhecimento](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/ee431845%28v%3Dvs.85%29) e a [leitura de texto simples](https://learn.microsoft.com/en-us/previous-versions/windows/desktop/ms717252%28v%3Dvs.85%29). O Anton não grava áudio nem histórico de comandos em arquivo. A rotina grava o escopo escolhido e a última data. Avisos gravam identificadores do turno e da conversa e a hora do pedido. A lista de envios incertos conserva o identificador da conversa. Limpar a conversa mantém esses controles e as tarefas. As fontes e os agentes de destino têm seus próprios controles de retenção.

O acompanhamento consulta [metadados do turno](https://learn.chatgpt.com/docs/app-server#list-thread-turns). A [interrupção](https://learn.chatgpt.com/docs/app-server#interrupt-a-turn) exige revisão da sessão manual e do turno por até 60 segundos, nova verificação do destino e leitura do estado final do mesmo identificador. Nenhum desses canais foi exercitado nesta versão. Claude Code e Antigravity continuam sem transporte de instruções verificado. Trazer o aplicativo à frente não comprova abertura de uma conversa específica.

Os controles locais “minimize o VS Code”, “restaure o VS Code”, “pause a música” e “retome a música” exigem um destino único. “Desfaça o controle de janela” ou “desfaça o controle de mídia” verifica se o estado continua igual ao observado antes de pedir a operação inversa. O controle é restrito à conversa atual. Ditado de controle externo fica em rascunho para revisão.

## Matriz de validação

**Cenários de aceitação da 0.8.1.** Registre cada observação separadamente dos testes automatizados. O aceite exige os registros indicados, sem incluir falas privadas, credenciais ou históricos completos.

| ID | Comportamento previsto no código | Prova ainda necessária |
| --- | --- | --- |
| 01 | Preservar Claude e explicar indisponibilidade | Destino real ou impedimento observado sem envio a outro agente |
| 02 | Distinguir responsáveis e pedir escolha quando houver dois candidatos | Duas sessões reais, orientação da conversa certa e ausência de reinício paralelo |
| 03 | Consultar a responsabilidade pelo login e informar a idade do dado | Comparar com a fonte publicada e verificar que nenhuma tarefa foi criada |
| 04 | Autorizar as etapas juntas e aguardar resultado do agente com SHA antes da revisão | Entrega, veredito independente sobre o mesmo commit, aviso de falha, retomada e ausência de repetição |
| 05 | Informar a limitação do Antigravity e oferecer o caminho de uma conversa nova | Testar a abertura autorizada e o repasse de um resumo escolhido. Criação via canal ainda pendente |
| 06 | “Não publique” isolado só orienta turno ativo. “Não publique. Só rode os testes” permite confirmar testes em sessão ociosa ou orientar o turno ativo | Comprovar horário, aplicação da proibição e ausência de publicação. Uma instrução textual não impõe política ao agente |
| 07 | Uma resposta genérica não concede aprovação | Duas aprovações reais em aberto, ambas preservadas. Aprovação por canal compatível pendente |
| 08 | Separar fala, escuta, turno selecionado e missão | Interromper áudio e preservar o trabalho, depois confirmar o estado interrompido do turno correto |
| 09 | Observar o mesmo turno, manter o aviso entre reinícios e deduplicar | Reconexão, resultado efetivo e um único aviso. Uma pane entre gravação e exibição ainda pode perder o aviso |
| 10 | Perguntar horário ausente e aceitar frequência e escopo explícitos | Criar, modificar, suspender e retomar por voz, com disparo real na data local |
| 11 | Exigir valor para volume, confirmar a janela e ler o volume resultante | Capturar os dois efeitos e restaurar o volume de teste. Voz exige revisão do rascunho |
| 12 | Restringir o repasse a um resumo de diagnóstico aprovado entre sessões vinculadas | Provar autoria, confirmar que o texto não contém outros dados, conferir recebimento único e bloquear repetição |
| Central | Isolar a consulta paralela, preservar a restrição e acompanhar a revisão vinculada ao SHA | Executar em projetos autorizados, trocar de assunto e receber o parecer real. Exige sessões verificadas no Zuza, autorização de ambas as etapas e resultado estruturado |
| Regressão | Manter os caminhos anteriores do dock, a checklist e a recuperação | Alternar, minimizar, restaurar, abrir e fechar Iniciar, verificar barra nativa e alinhamento, consumidores de CPU/RAM, microfone desligado, correção antes do envio, falha de gravação, perda de resposta, reinício e rollback |

## Evidência de promoção

Para o seletor de arquivos, use conteúdo de teste autorizado sem dados privados. Confira se a busca devolve apenas nomes e caminhos do perfil, se o cancelamento não abre conteúdo, se as linhas correspondem ao original e se uma exportação do Atlas distingue sustentação, oposição e conflito. Confirme a rejeição de arquivo grande, link e esquema desconhecido. Bloqueie durante a seleção e verifique se o resultado antigo é descartado. Nenhum desses testes foi executado nesta revisão.

1. Na janela liberada de QA, registrar revisão, manifesto dos arquivos, identidade do job, resultado da compilação, testes efetivamente executados e hash do executável.
2. Verificar Microsoft Defender no mesmo binário. Testar a interface em perfil isolado sem substituir o desktop ativo. Manter as proteções e o estado anterior do Windows.
3. Registrar no recibo privado os horários, agente, conversa, turno, ação autorizada, recebimento, efeito observado, referência da evidência e pendências para cada cenário. Distinguir cenário sem envio de cenário com entrega comprovada.
4. Só ativar um binário identificado e verificado com recuperação compatível e ensaio de reversão. Não reutilizar a evidência de outro executável.

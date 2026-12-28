# CPU e RAM unificados

Código candidato 0.6.4, ainda sem build, teste visual ou ativação. O executável 0.6.3 homologado permanece em uso até liberação de QA e validação da nova candidata.

A barra passa a usar uma única ilha **CPU e memória**, mantendo 40 px de altura, símbolos de 24 px e percentuais dos dois recursos. Valores sem amostra aparecem como `—`; não há dados simulados. GB usados/totais, gráfico de CPU e barra de memória ficam no painel de detalhes, reutilizando os dois cards que apareciam no topo do Home.

O hover abre um popover acima da ilha, após o atraso normal da interface. A tolerância ao sair permite mover o ponteiro da barra para o painel. O clique também abre e permite mantê-lo aberto; isso não é fixação de widget na área de trabalho. Clicar fora fecha um painel persistente pelo mecanismo existente. O painel não expande nem desloca a barra, mesmo com a antiga opção de painéis flutuantes desligada.

Quando outro painel persistente está aberto, como o Home reservado ao Anton, o hover não o substitui. Nesse caso, o clique continua disponível. A pílula de saudação e a área de atividades/tarefas são preservadas. Voz e conversa com Anton não foram implementadas nesta alteração.

Perfis legados com CPU e memória adjacentes migram uma única vez para a ilha unificada; os cards duplicados do Home são removidos desse layout. O marcador de versão do layout permite preservar escolhas posteriores do usuário. Ordens separadas, uma única métrica ou escolhas explícitas do layout novo permanecem configuráveis. A migração não modifica opções de tarefas, agentes, sessões, ícones, largura ou raio dos cantos.

No dock, o destaque colorido de hover e o bloom do clique são removidos somente de Iniciar, aplicativos e Mais aplicativos. Magnificação, animações de pressão/salto, movimento, tooltip, foco de teclado e indicadores de aplicativos abertos permanecem no código existente.

Há dois testes novos de migração e uma extensão do teste Windows do posicionamento do popover. Nenhum foi executado por causa da suspensão de QA. O aceite ainda precisa cobrir amostras reais, ambos os lados/monitores, transição entre hover e clique, travessia para o popover, clique externo, preservação do Home, ícones sem fundo e regressões de alternar/minimizar/restaurar.

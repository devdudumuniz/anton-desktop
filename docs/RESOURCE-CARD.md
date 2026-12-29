# CPU e RAM unificados

## Candidata 0.8.1

Na barra compacta, a cabeça de [carneiro monocromática](images/anton-ram.svg) substitui o símbolo de RAM ao lado da porcentagem. O desenho usa curvas nativas em 24 × 24 px lógicos e a cor neutra do tema. O espaço reservado continua com 26 px. O cartão expandido, a ilha separada de memória e as configurações conservam o símbolo de memória. A prévia vetorial não é uma captura do aplicativo.

O consumo global de RAM usa o total físico menos o disponível. A lista ordena os aplicativos pelo conjunto de trabalho privado residente observado, agrupado pelo caminho do executável. A indicação “≥” identifica medições parciais. Memória privada comprometida e páginas compartilhadas ficam fora dessa soma. Onde o Windows não fornecer a medida residente, a linha fica fora da classificação. O gráfico do chat reserva “Outros” para a diferença entre a RAM em uso e a parcela privada do aplicativo destacado. Essa diferença inclui o sistema e páginas compartilhadas.

Pergunte “O que está consumindo mais memória?” ou “Histórico de RAM”. A coleta para a resposta tem identificação própria. O histórico em memória guarda até 120 pontos, sem nomes de aplicativos. Em **Notificações**, CPU e RAM têm limites independentes, desligados inicialmente. O aviso exige três leituras consecutivas no limite ou acima dele. O monitor reaproveita as amostras da barra e dos painéis. Não encerra processos.

Pendente de compilação e validação no Windows. Conferir o indicador compacto em 100%, 125%, 150% e 200% de escala. Comparar a lista com a coluna de conjunto de trabalho privado do Windows, agrupando os mesmos executáveis no mesmo intervalo. Verificar o painel expandido, a navegação pelo teclado, a atualização da leitura e a restauração da instalação anterior.

## Histórico da candidata 0.6.4

A barra passa a usar uma única ilha **CPU e memória**, mantendo 40 px de altura, símbolos de 24 px e percentuais dos dois recursos. Valores sem amostra aparecem como `—`; não há dados simulados. GB usados/totais, gráfico de CPU e barra de memória ficam no painel de detalhes, reutilizando os dois cards que apareciam no topo do Home.

O hover abre um popover acima da ilha, após o atraso normal da interface. A tolerância ao sair permite mover o ponteiro da barra para o painel. O clique também abre e permite mantê-lo aberto; isso não é fixação de widget na área de trabalho. Clicar fora fecha um painel persistente pelo mecanismo existente. O painel não expande nem desloca a barra, mesmo com a antiga opção de painéis flutuantes desligada.

Quando outro painel persistente está aberto, como o Home reservado ao Anton, o hover não o substitui. Nesse caso, o clique continua disponível. A pílula de saudação e a área de atividades/tarefas são preservadas. Voz e conversa com Anton não foram implementadas nesta alteração.

Perfis legados com CPU e memória adjacentes migram uma única vez para a ilha unificada; os cards duplicados do Home são removidos desse layout. O marcador de versão do layout permite preservar escolhas posteriores do usuário. Ordens separadas, uma única métrica ou escolhas explícitas do layout novo permanecem configuráveis. A migração não modifica opções de tarefas, agentes, sessões, ícones, largura ou raio dos cantos.

No dock, o destaque colorido de hover e o bloom do clique são removidos somente de Iniciar, aplicativos e Mais aplicativos. Magnificação, animações de pressão/salto, movimento, tooltip, foco de teclado e indicadores de aplicativos abertos permanecem no código existente.

Há dois testes novos de migração e uma extensão do teste Windows do posicionamento do popover. Nenhum foi executado por causa da suspensão de QA. O aceite ainda precisa cobrir amostras reais, ambos os lados/monitores, transição entre hover e clique, travessia para o popover, clique externo, preservação do Home, ícones sem fundo e regressões de alternar/minimizar/restaurar.

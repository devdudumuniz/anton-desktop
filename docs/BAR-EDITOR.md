# Editar a barra no DM Pulse

O DM Pulse usa o código-fonte do Smooth e gera seu próprio executável. O editor altera a barra do aplicativo; não modifica arquivos ou a aparência da barra nativa do Windows.

Os blocos em repouso usam a mesma altura de 40 px e os mesmos alinhamentos superior/inferior. Conteúdo temporário, como uma notificação, pode expandir. Painéis flutuantes vêm ligados: o Iniciar abre acima do dock e fecha ao clicar fora, mantendo a barra em seu lugar.

Abra o painel inicial e clique na engrenagem para ir diretamente a **Configurações → Barra → Forma e tamanho**.

- **Raio dos cantos:** arraste o slider ou digite um inteiro de 0 a 24. Zero deixa os cantos retos. O raio efetivo respeita a altura e a largura de cada ilha.
- **Largura:** escolha Automática, ou arraste/digite de 320 a 4096. Digitar zero também seleciona Automática. O grupo inclui ilhas e espaçamentos; a ilha de aplicativos absorve espaço livre e centraliza seus ícones.
- **Prévia:** mostra as mesmas medidas e curvas usadas pela geometria, sem inventar dados de CPU ou atividade. A largura efetiva pode ser limitada pela tela ou aumentada para manter os controles essenciais utilizáveis.
- **Números:** Enter ou sair do campo aplica o valor. Entrada inválida mantém a configuração anterior e mostra uma mensagem.
- **Restaurar formato:** devolve raio e largura ao padrão. Preserva aplicativos fixados, ordem, tema e demais opções.

Os sliders atualizam a configuração imediatamente. Ela é gravada automaticamente após a edição. As medidas acompanham a escala da interface e do Windows, portanto não precisam corresponder a pixels físicos em uma captura de tela.

As opções de largura se referem à barra em repouso; painéis expandidos têm seus próprios tamanhos. A prévia na página permite editar o formato mesmo enquanto o painel de configurações ocupa a ilha central.

Abrir `dmpulse.exe` sem argumentos, ou com `--home`, inicia o modo portátil de teste: preserva a barra nativa e os atalhos do Windows. `--shell` é a opção explícita para usar as preferências de substituição do shell. Nenhuma dessas preferências é ligada por padrão.

O modo é escolhido ao iniciar uma instância nova. Se já houver uma instância em `--shell` na mesma pasta de dados, `--home` apenas abre seu painel. Encerre com `--quit` antes de trocar de modo.

Builds e testes de projeto são feitos em Docker. A validação visual depende de abrir o executável gerado no Windows e observar os controles reais; a prévia e os testes de geometria não substituem esse aceite.

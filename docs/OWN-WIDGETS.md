# Widgets próprios: desktop, notícias e tela de bloqueio

## Como usar o Anton 0.8.1

Em **Configurações → Barra → Área de trabalho**, ligue ou desligue CPU e memória, notícias e editais de tecnologia. Em **Configurações → IA**, ative a equipe digital e as fontes que deseja acompanhar. A instalação padrão deixa os quatro controles desligados. Cada perfil portátil guarda suas escolhas.

Arraste o título para mover um cartão e puxe as bordas para alterar seu tamanho. O botão × desativa aquele cartão. As setas e a roda do mouse percorrem o noticiário e os editais. Clique no texto para abrir a fonte oficial. Clique no resumo da equipe para abrir o painel de agentes. O cartão conta sessões com atividade confirmada e pendências publicadas separadamente.

O processo do Anton hospeda as quatro janelas nativas. O código está em `crates/shell/src/desktop.rs`. Os cartões ficam atrás dos aplicativos, sem substituir o Explorer. A posição e o tamanho são guardados por cartão em pixels de tela. O posicionamento inicial acompanha a escala do Windows. O aplicativo limita as coordenadas à área útil ao recriar uma janela.

O coletor de `crates/platform/src/bulletin.rs` consulta apenas as categorias habilitadas, ao iniciar e a cada 30 minutos. As notícias vêm do Tecnoblog, Agência Brasil e GitHub Blog. As oportunidades são uma amostra de até 150 pregões eletrônicos do PNCP com encerramento nos próximos 30 dias, filtrada por termos de tecnologia e ordenada por prazo. Confirme a vigência no portal antes de agir. O leitor indica quando exibe conteúdo em cache. Não há inscrição ou envio de propostas.

Para QA local, iniciar o processo com `ANTON_WIDGET_PROOF=1` permite salvar no perfil o quadro de cada cartão após a inicialização em `widget-proof-<pid>`. O registro usa o bitmap pintado pelo próprio aplicativo e inclui dimensões, DPI e identificador da janela. O quadro da equipe espera cerca de um minuto para incluir turnos longos. A captura fica desligada no uso normal. Ela permite verificar o conteúdo e o desenho, mas não verifica sobreposição com outros aplicativos ou ações do mouse.

## Requisitos e evolução

### Requisitos do produto

- Widgets próprios fixáveis, com posição e tamanho persistentes e edição pelo mouse.
- CPU/RAM, atividade de agentes e um widget específico de notícias.
- Notícias de tecnologia, IA, programação, segurança, negócios, Brasil e mundo.
- Oportunidades com prioridade em **editais e licitações de tecnologia**, separadas do noticiário geral.
- Integração suportada com a tela de bloqueio, sem expor sessões, projetos ou tarefas privadas antes de autenticar.
- A pílula e o Home permanecem a área de interação/atividade do Anton. Voz é uma evolução distinta.

### Melhorias de posicionamento

Reutilizar desenho e dados locais do DM Pulse em janelas nativas próprias por widget. O gerenciador atual tem um único popover e usa superfícies topmost; ele não deve ser tratado como uma implementação pronta de desktop fixável.

Falta guardar a identidade estável do monitor e converter posições salvas para pixels lógicos quando a escala mudar. Testar ícones da área de trabalho, Mostrar área de trabalho e trocas de monitor.

## Notícias e oportunidades

O leitor próprio usará fontes públicas selecionadas, com título, origem, horário, link original, cache, deduplicação e indicação de desatualização. A coleta é uma integração de rede opcional; não faz parte da coleta offline de sessões e deve poder ser desligada. Não prometer reproduzir o feed personalizado da Microsoft nem usar API de modelo para sintetizar manchetes.

Fontes iniciais documentadas:

- [RSS da Agência Brasil](https://agenciabrasil.ebc.com.br/rss/ultimasnoticias/feed.xml) para Brasil, mundo e economia, com atribuição e link.
- Fontes oficiais de fornecedores e boletins de segurança para tecnologia; validar endereços e disponibilidade antes de ativar cada feed.
- [API pública de Consulta do PNCP](https://pncp.gov.br/manual-consulta/pt-br/latest/singlehtml/index.html) para publicações de contratações e editais. Usar a consulta pública, sem credenciais ou endpoints de envio.

A seção de oportunidades precisa de filtros visíveis de palavras-chave de tecnologia, órgão, UF/município, modalidade e período. Cada registro deve mostrar objeto, órgão, local, publicação, prazo quando informado e link da origem. Separar resultados recentes de registros em cache e permitir abrir o edital oficial para confirmar condições e datas. Listar oportunidades não autoriza inscrição, proposta, contato ou envio automático.

Tratar dados recebidos como conteúdo: não executar comandos de feed, não renderizar scripts e aceitar somente destinos HTTPS válidos. No XML nativo, proibir DTD e desabilitar resolução externa. Não guardar artigos completos nem copiar material privado do usuário. Usar limites de tamanho, paginação, atualização com espera progressiva em falhas e orçamento de rede; não criar uma busca infinita ou duplicar cache por widget.

## Tela de bloqueio

A documentação Microsoft atual permite selecionar widgets terceiros compatíveis com tamanho pequeno na [personalização da tela de bloqueio](https://support.microsoft.com/en-us/windows/experience/personalization/customize-the-lock-screen-in-windows?preview=true). A disponibilidade ainda precisa ser verificada na instalação local.

Isso exige um [widget provider Windows](https://learn.microsoft.com/en-us/windows/apps/develop/widgets/widget-providers), com aplicativo empacotado, implementação de `IWidgetProvider` e [registro de manifesto](https://learn.microsoft.com/en-us/windows/apps/develop/widgets/widget-provider-manifest). O executável portátil do Anton não adquire esse suporte por criar outra janela. Avaliar empacotamento por usuário, assinatura, tamanho e dependências antes de preparar um provider, respeitando os limites de privilégios e runtime do projeto.

O host controla frequência e ciclo de vida. Em [contexto não autenticado](https://learn.microsoft.com/en-us/windows/apps/develop/widgets/widgets-create-a-template), usar somente conteúdo público e ações permitidas; não prometer um monitor contínuo nem ações internas de agentes. Não desenhar sobre o desktop de autenticação, não substituir Winlogon e não alterar proteções. [Desktops do Windows](https://learn.microsoft.com/en-us/windows/win32/winstation/desktops) explica a separação da interface segura.

## Validação no Windows

O Anton portátil foi testado com as quatro janelas visíveis. A verificação incluiu a leitura de notícias e editais, os contadores de sessões e tarefas, o atalho, a inicialização por usuário e o retorno à versão anterior. As capturas usam o desenho de cada janela. Ainda é necessário testar a movimentação pelo mouse, a persistência após mudança de DPI, os links e a interação com o dock na área de trabalho.

O componente para a tela de bloqueio continua pendente. A janela de notícias da área de trabalho não substitui um provedor registrado pelo Windows.\n
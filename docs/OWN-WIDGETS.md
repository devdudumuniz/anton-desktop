# Widgets próprios: desktop, notícias e tela de bloqueio

Requisitos aceitos e arquitetura da próxima etapa. Esta página não declara implementação ou instalação: o código atual oferece popovers, não widgets fixos na área de trabalho. A suspensão de build/QA impede homologar e ativar novos componentes no host.

## Requisitos do produto

- Widgets próprios fixáveis, com posição e tamanho persistentes e edição pelo mouse.
- CPU/RAM, atividade de agentes e um widget específico de notícias.
- Notícias de tecnologia, IA, programação, segurança, negócios, Brasil e mundo.
- Oportunidades com prioridade em **editais e licitações de tecnologia**, separadas do noticiário geral.
- Integração suportada com a tela de bloqueio, sem expor sessões, projetos ou tarefas privadas antes de autenticar.
- A pílula e o Home permanecem a área de interação/atividade do Anton. Voz é uma evolução distinta.

## Desktop

Reutilizar desenho e dados locais do DM Pulse em janelas nativas próprias por widget. O gerenciador atual tem um único popover e usa superfícies topmost; ele não deve ser tratado como uma implementação pronta de desktop fixável.

Criar um host de widgets separado, sem roubar foco nem substituir o shell. Persistir tipo, monitor por identidade estável, posição e tamanho em pixels lógicos; restaurar numa área visível quando mudar escala ou monitor. Oferecer fixar/desafixar, arrastar, redimensionar e fechar. Compartilhar o processo e os coletores existentes; não criar um monitor de recursos ou processo por widget. Usar janelas sem TOPMOST para o modo atrás dos aplicativos, sem presumir que isso já garanta integração ao papel de parede. Evitar contratos privados de Progman/WorkerW. Testar interação com ícones da área de trabalho, janelas, Mostrar área de trabalho e reinício do aplicativo. Desfixar deve remover somente o estado do widget, preservando dados únicos. A saída e o rollback devem fechar todas as janelas próprias.

## Notícias e oportunidades

O leitor próprio usará fontes públicas selecionadas, com título, origem, horário, link original, cache, deduplicação e indicação de desatualização. A coleta é uma integração de rede opcional; não faz parte da coleta offline de sessões e deve poder ser desligada. Não prometer reproduzir o feed personalizado da Microsoft nem usar API de modelo para sintetizar manchetes.

Fontes iniciais documentadas:

- [RSS da Agência Brasil](https://agenciabrasil.ebc.com.br/feed/) para Brasil, mundo e economia, com atribuição e link.
- Fontes oficiais de fornecedores e boletins de segurança para tecnologia; validar endereços e disponibilidade antes de ativar cada feed.
- [API pública de Consulta do PNCP](https://pncp.gov.br/manual-consulta/pt-br/latest/singlehtml/index.html) para publicações de contratações e editais. Usar a consulta pública, sem credenciais ou endpoints de envio.

A seção de oportunidades precisa de filtros visíveis de palavras-chave de tecnologia, órgão, UF/município, modalidade e período. Cada registro deve mostrar objeto, órgão, local, publicação, prazo quando informado e link da origem. Separar resultados recentes de registros em cache e permitir abrir o edital oficial para confirmar condições e datas. Listar oportunidades não autoriza inscrição, proposta, contato ou envio automático.

Tratar dados recebidos como conteúdo: não executar comandos de feed, não renderizar scripts e aceitar somente destinos HTTPS válidos. No XML nativo, proibir DTD e desabilitar resolução externa. Não guardar artigos completos nem copiar material privado do usuário. Usar limites de tamanho, paginação, atualização com espera progressiva em falhas e orçamento de rede; não criar uma busca infinita ou duplicar cache por widget.

## Tela de bloqueio

A documentação Microsoft atual permite selecionar widgets terceiros compatíveis com tamanho pequeno na [personalização da tela de bloqueio](https://support.microsoft.com/en-us/windows/experience/personalization/customize-the-lock-screen-in-windows?preview=true). A disponibilidade ainda precisa ser verificada na instalação local.

Isso exige um [widget provider Windows](https://learn.microsoft.com/en-us/windows/apps/develop/widgets/widget-providers), com aplicativo empacotado, implementação de `IWidgetProvider` e [registro de manifesto](https://learn.microsoft.com/en-us/windows/apps/develop/widgets/widget-provider-manifest). O executável portátil do DM Pulse não adquire esse suporte por criar outra janela. Avaliar empacotamento por usuário, assinatura, tamanho e dependências antes de preparar um provider, respeitando os limites de privilégios e runtime do projeto.

O host controla frequência e ciclo de vida. Em [contexto não autenticado](https://learn.microsoft.com/en-us/windows/apps/develop/widgets/widgets-create-a-template), usar somente conteúdo público e ações permitidas; não prometer um monitor contínuo nem ações internas de agentes. Não desenhar sobre o desktop de autenticação, não substituir Winlogon e não alterar proteções. [Desktops do Windows](https://learn.microsoft.com/en-us/windows/win32/winstation/desktops) explica a separação da interface segura.

## Ordem e aceite

1. Homologar a candidata de sessões e recursos unificados após a liberação explícita de QA.
2. Implementar e testar host de widgets fixáveis com persistência e rollback.
3. Implementar leitor de notícias e oportunidades com dados reais, filtros e estado offline.
4. Preparar o provider pequeno da tela de bloqueio, verificar disponibilidade local e concluir a integração pelos controles nativos.

Não marcar estas etapas como prontas por documentação, imagem de referência, HTTP 200 ou build isolado. Exigir executável identificado por SHA, Defender, comportamento observado, testes de dados/links e rollback de janelas, perfil, inicialização e eventual registro do pacote.

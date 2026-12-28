# Candidata Anton 0.7.1 — compilada, não ativada

Esta é uma revisão de código consolidada, com a esfera nativa e as abas Tarefas, Ideias e Conselho. A instalação em uso continua sendo a **0.7.0**. Nenhuma observação visual de versões anteriores homologa a candidata.

## Verificações já realizadas

- **PASSOU:** 194 testes Linux (177 core, 6 integração, 7 motion e 4 shapes).
- **PASSOU:** compilação Windows x64 release e compilação dos dois harnesses, shell e plataforma.
- **NÃO EXECUTADO:** os harnesses Windows não foram executados pelo job Linux.
- **PASSOU:** Microsoft Defender verificou o candidato, com início/conclusão correlacionados e zero detecções; proteções mantidas.
- **PASSOU:** antes da integração, 135 insumos de compilação foram conferidos por SHA-256 contra o checkout, sem divergência.
- **NÃO EXECUTADO:** ativação e homologação visual da 0.7.1. O usuário interrompeu Computer Use com a tecla física Esc antes dessa etapa.

O único job desta candidata terminou com código zero e seu contêiner foi finalizado/removido. Os gates aprovados não foram repetidos na consolidação. Depois do fast-forward, o checkout possui 121 insumos idênticos em bytes e 14 catálogos de tradução normalizados pela regra Git de fim de linha. Os blocos originais foram conferidos por SHA dentro do executável e reconstruídos em memória: somente as últimas 19 quebras CRLF de cada catálogo viraram LF (266 bytes CR no total), sem alteração de texto. O manifesto original e essa prova foram preservados; não se afirma que os 135 hashes brutos continuem iguais após a normalização.

SHA-256 do executável gerado: `f4f6b2c7ff16401f1f479561c16b05aea12aef9fb2f8e7491be952eb7973a0cf` (4.018.688 bytes). Este hash documenta a compilação; não identifica o executável em uso.

## Pendências reais

- Limpar um erro transitório de leitura do Conselho depois de uma atualização automática bem-sucedida.
- Limpar a justificativa anterior ao criar uma nova proposta.
- Tornar acessível a organização dos recibos já importados; a caixa de entrada atual possui limites por leitura.
- Validar visualmente a esfera, as três abas, as checkboxes, os filtros e o layout compacto no Windows.
- Homologar alternar, minimizar e restaurar pelo dock e a abertura do Iniciar, sem presumir PASS por compilação.

Correções desses pontos produzirão novos insumos e exigirão uma janela futura de QA nominal. O launcher compartilhado e os marcadores de admissão permanecem congelados; nenhum job adicional faz parte desta consolidação.

## Voz, sessões e recuperação

A voz bidirecional permanece **BLOQUEADA** neste host: o reconhecedor SAPI clássico pt-BR não está disponível e não há bridge homologada para embutir as sessões ativas dos provedores. Nenhum modelo foi baixado e nenhum motor ou serviço adicional foi instalado. A esfera não simula intensidade de áudio, resposta falada ou conclusão de tarefa.

O proxy oficial do Codex falhou na conexão com o backend atual (10050), sem entrega de instrução. Claude Code e Antigravity mantêm os limites de envio descritos em [Anton e os agentes](ANTON-AGENTS.md).

A recuperação real da instalação **0.7.0** foi preservada. Ela cobre a revisão instalada, não uma ativação da candidata que não aconteceu. Dados reais, screenshots, recibos completos, logs e configurações ficam na evidência privada ignorada pelo Git. Os resíduos de job/cache são tratados no recibo privado de consolidação; exclusões rejeitadas pela revisão automática são preservadas.

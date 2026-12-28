# Anton 0.7.0 — validação no ANTON-254

Executável identificado: `anton.exe`, versão 0.7.0, 3.889.664 bytes, SHA-256 `b7a87329ca45a3a35832963dd736cc15cac8afa13249f1530788a2628b0ec62d`. O produto apresentado pelo PE e pela interface é Anton. A revisão operacional continua no checkout canônico único; a identidade técnica do caminho é preservada para compatibilidade da recuperação.

## Compilação e testes

A receita canônica foi executada em Docker, offline, pela imagem imutável `sha256:f0718add6e1973d42617d6806bd6033cf9cfe6705a7062878caa812c56ba55f0`, sem toolchain no host. O último contêiner foi `6f1f97e1819d572f818790ab331ee5c29dcd00d7a38bafbe8b5a0598450bf19e`: saída 0, Capture/Removed/Verified verdadeiros. Os 133 arquivos do manifesto de inputs foram conferidos novamente antes da implantação.

Passaram 186 testes Linux: 169 core, 6 integração, 7 motion e 4 shapes. Os harnesses de shell e platform para Windows foram compilados, sem execução. Não foi alegada aprovação de rustfmt, clippy ou execução dos testes Windows. A compilação contém avisos de código legado sem uso, não erros.

## Defender e Windows

O Defender concluiu o scan `{8AD060FB-92B6-4DBF-995A-07FD76F9185D}` do executável com esse SHA: início/fim correspondentes, zero eventos de detecção do candidato, proteção em tempo real ativa. Não houve desativação de Defender/SmartScreen, remoção de marca de download, reinício do Windows ou instalação de serviço.

A entrada por usuário `Anton` aponta para o comando do runtime `0.7.0/anton.exe --desktop`. A API nativa confirmou ocultação automática. O rollback real encerrou o processo, retirou a entrada Anton e devolveu a API ao estado anterior sem auto-hide; os metadados originais permaneceram byte a byte. A ativação foi reaplicada. Um novo logon não foi executado; a execução direta do comando de inicialização foi observada.

## Interface observada

Foram abertos e capturados o painel dedicado aos agentes e as configurações IA unificadas. O catálogo mostrou sessões reais e o quadro de tarefas explícitas gerou `todo.md`. Os blocos mantiveram a altura do dock e os rótulos de ação foram retirados das linhas visuais. Dados, títulos, IDs e capturas reais ficam somente na evidência privada ignorada pelo Git.

A voz opcional foi acionada para testar o motor e retornou o erro concreto de ausência de reconhecedor Microsoft SAPI local pt-BR, antes de abrir entrada de áudio. Não se afirma reconhecimento de fala ou conversa de voz homologados. A preferência de voz fica desligada após o teste.

A sondagem do proxy oficial do Codex, sem enviar JSON ou instrução de agente, falhou com erro de socket 10050. A entrega real de Continuar/Status não está homologada. Claude Code e Antigravity não têm envio direto integrado nesta revisão. Os botões não simulam entrega por arquivo, abertura de app ou outro backend. Consulte [o contrato de agentes](ANTON-AGENTS.md).

A coleta automática de tarefas cobre somente os arquivos estruturados do Claude Code quando autorizada; as demais tarefas precisam de publicação explícita. Não se afirma cobertura histórica de todos os planos Codex/Antigravity. Widgets independentes de desktop, provider de lockscreen e notícias/PNCP permanecem no plano, não nesta homologação.

As evidências privadas guardam os cenários efetivamente executados e os que permaneceram pendentes. Resultados de builds anteriores não são tratados como prova visual deste executável.

## Medição e desinstalação

Uma amostragem de 9,5 segundos do processo registrou 0,024% de CPU normalizada pelos processadores lógicos, 98,12 MiB de working set e 44,03 MiB privados; nenhum socket TCP ou endpoint UDP do processo foi observado nas seis amostras. Isso não é uma captura integral de rede nem exclui uso futuro pelas integrações opcionais de clima/agentes.

A desinstalação foi executada de verdade: processo encerrado normalmente, Run/StartupApproved e barra nativa restaurados, atalho e executável/marcadores removidos. Dados do usuário e recuperação ficaram preservados. Depois, os mesmos bytes pelo SHA foram reinstalados, o atalho foi recriado e a inicialização/auto-hide foram reaplicados.

A regressão manual de alternar/minimizar/restaurar e a captura final dos maiores consumidores ficaram pendentes enquanto as janelas de teste eram fechadas durante a interação. Não foram convertidas em PASS por compilação ou por evidências da revisão anterior.

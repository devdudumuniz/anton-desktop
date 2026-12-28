# DM Pulse 0.6.1 — validação de 28/12/2026

Fork de Smooth com editor de raio/largura, painel de CPU/RAM e atividade publicada explicitamente pelo executor. Licenças e autoria upstream preservadas.

## Build e testes

Build Windows x64 realizado em Docker Linux, com fonte somente leitura, sem rede e sem toolchain no host. A primeira tentativa parou por ambiguidade de tipo em um teste novo; o literal foi tipado como `f32` e a validação completa foi repetida.

- 168 testes passaram: 151 core, 6 integração, 7 motion e 4 shapes.
- O harness dos testes do shell Windows foi compilado em release; não foi executado no Linux.
- 126 entradas de fonte/Cargo e duas ferramentas de build foram conferidas contra os hashes usados pelo job, sem divergências.
- Job final: `a46a0af740152b5018b1cb38f3c5883271e436437a426c43e42535b52da0f9a5`, ExitCode 0, Capture/Removed/Verified verdadeiros.
- PE GUI x64, 3.521.536 bytes, ProductName DM Pulse, versão 0.6.1, `asInvoker`, `uiAccess=false`, ASLR/DEP/high entropy. As 36 DLLs importadas são componentes do Windows; nenhum runtime externo é instalado.

SHA-256 do executável observado:

```text
732c8355a8d6ee7ac6bc2f1e673d4f1bdee0b3431313d524a1af57eba4337233
```

## Defender e interface real

O Microsoft Defender concluiu a verificação personalizada do executável portátil. Os eventos 1000/1001 correspondem ao Scan ID `{19B92DA6-2BC7-4D3C-BB11-8CC3225B59C5}`; não houve evento de detecção para esse arquivo no intervalo coletado. As proteções permaneceram habilitadas. O executável é local e não possui assinatura Authenticode; nenhum marcador de download foi removido.

O executável foi aberto em uma pasta portátil no Windows. Capturas e árvores de acessibilidade registram:

- Home com CPU/RAM reais e a atividade que o executor publicou durante esta validação.
- Engrenagem abrindo diretamente o editor da barra em português.
- Mouse alterando o raio para zero e a largura para 1058; prévia e barra acompanharam a alteração.
- Campo numérico aplicando raio 12 e largura 900 por Enter.
- Largura 5000 recusada, mantendo 900 e exibindo a mensagem de validação.
- Encerramento normal pelo botão Sair, ausência do processo depois e reabertura com 12/900 preservados.
- Largura automática mantendo o raio 12; Restaurar formato devolvendo 24/0. A comparação dos arquivos mostrou mudanças apenas em `corner_radius` e `width`.
- Barra nativa preservada, sem nota de recuperação, sem instalação, atalho, perfil fora da pasta portátil ou inicialização automática criados por esta execução.

As evidências completas ficam nos temporários locais do projeto e são preservadas até validação e autorização de exclusão. Capturas do desktop não são publicadas neste repositório.

## Consumo e rede observados

Com Configurações abertas e sem entrada na interface durante a medição, foram coletadas 12 amostras em 66,226 segundos. CPU média de 0,041% da capacidade total dos 56 processadores lógicos, máximo 0,184%. Working set médio de 129,47 MiB, máximo 130,04 MiB; private bytes máximos de 128,21 MiB. Esses valores descrevem essa máquina e sessão, não um teto garantido.

As 12 consultas de sockets do processo não observaram TCP nem UDP, sem erros de coleta. São instantâneos periódicos: podem deixar passar tráfego muito curto e não equivalem a captura contínua de pacotes nem a prova de ausência de tráfego delegado a componentes do Windows.

## Limites do aceite

Esta validação cobre o editor e o painel portátil observado. Não certifica todos os recursos opcionais herdados, todos os monitores/escalas, substituição completa da barra nativa ou comportamento após falhas em modo shell. Os testes Windows foram compilados, não executados como suíte nativa.

Home continua sendo um painel transitório e pode fechar quando perde foco. Atividade exige publicação explícita; não descobre automaticamente tarefas internas de clientes de agentes.

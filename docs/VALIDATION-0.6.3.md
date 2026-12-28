# DM Pulse 0.6.3 — aceite de 28/12/2026

Executável x64 nativo: 3.532.288 bytes, SHA-256 `66de2bf4c19a8947f44fec639f7b0578461a0abcddc3e0c3e8115082ef26a10e`.

## Compilação

Build em Docker, fonte somente leitura e rede desligada. Job `1ea22475add55b0b933593f9450dba38ca19bea624dc6a1ca7d5a4fe7e7e450c`: ExitCode 0, Capture/Removed/Verified verdadeiros. Passaram 168 testes Linux; o harness Windows foi compilado em release, sem execução como suíte nativa. As 126 entradas de fonte/Cargo foram conferidas sem divergências. PE `asInvoker`, `uiAccess=false`, ASLR/DEP e 36 DLLs do Windows; sem runtime adicional instalado.

Após esse build, o launcher PowerShell foi ajustado para não duplicar logs, conforme o novo ciclo de vida. Os arquivos Rust e Cargo do executável permaneceram iguais aos inputs compilados.

## Observações no Windows

- Defender: eventos 1000/1001 do Scan ID `{0FBF5D35-E363-4C52-9157-DD1A8BAFF928}`, sem detecção do candidato na janela coletada; proteções ativas.
- Entrada Run por usuário apontando à cópia diária versionada com `--desktop`. O comando registrado foi executado e o modo também foi iniciado com auto-hide inicialmente desligado; confirmou `native_api_state=1` e `auto_hide_confirmed=true`.
- Blocos em repouso de 40 px alinhados ao dock; ícones mantidos em 24 px.
- Iniciar observado acima do dock, com a barra intacta; clique numa área externa da Calculadora fechou o painel.
- Clique no dock minimizou a Calculadora: `IsIconic=true`, `show_command=2`. Novo clique restaurou a janela maximizada: `IsIconic=false`, `IsZoomed=true`, `show_command=3`.
- Alternância pelo dock para o Explorador e de volta à Calculadora: o HWND de foreground mudou para o alvo, mantendo ambas as janelas não minimizadas.
- Rollback real: processo do perfil encerrado, valores Run/StartupApproved originais restaurados, API nativa em 0 e metadado original byte a byte. Depois, configuração diária reativada.

O Windows deste host pode manter o metadado `StuckRects3` antigo mesmo após a API alterar o estado vivo. O modo diário reaplica o ajuste no login. Após a reversão/reaplicação, foi necessário um ciclo nativo desligado/ligado para desfazer uma barra que ficou visível; a ocultação foi conferida visualmente depois disso. Nenhum blob de registro foi reescrito e Explorer/Windows não foram reiniciados.

## Limites e evidências

Não foi feito logoff/reinício; executar o comando salvo não equivale a testar um login futuro. O aceite visual cobre esta sessão, monitor e escala; não certifica todos os recursos opcionais herdados. As capturas e o recibo consolidado ficam no privado `runtime/windows/recovery`, fora do Git. Artefatos regeneráveis sem consumidores seguem o ciclo de vida global; a recuperação indispensável permanece disponível.

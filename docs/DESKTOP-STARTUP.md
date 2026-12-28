# Inicialização e recuperação do DM Pulse

No DM Pulse 0.6.3, o perfil diário inicia o dock com `--desktop`, sem abrir Home nem assumir os atalhos do Windows. Esse modo reaplica a ocultação automática nativa a cada execução, inclusive quando chamado pela entrada Run no logon. A barra do Windows continua disponível na borda da tela. Isso é distinto do modo opcional `--shell`, que possui seu próprio mecanismo de substituição e recuperação. `--try` continua disponível para abrir somente o dock sem mudar a ocultação nativa.

O executável diário fica em uma pasta versionada sob `D:\dm-hub\apps\smooth\runtime\windows`, com o marcador `dmpulse.portable` e preferências em `data`. Não aponte a inicialização para uma pasta de um teste efêmero, para o cache de compilação nem para um binário diferente do que foi validado.

`tools/windows/Set-DMPulseDesktop.ps1` administra somente os valores `DM Pulse` de `HKCU\...\Run` e `HKCU\...\StartupApproved\Run`, além do estado de ocultação da barra nativa. Não exige administrador, não reinicia Explorer/Windows e não altera Defender ou SmartScreen.

## Procedimento

1. Gere o executável em Docker, confira o SHA-256 e execute a verificação do Defender.
2. Preserve o executável anterior e as preferências. Coloque o candidato revisado na pasta versionada de runtime e mantenha o marcador portátil.
3. Execute `Capture` com o caminho exato, o hash e uma pasta nova de estado em `D:\dm-hub\apps\smooth\runtime\windows\recovery\...`, privada e fora do Git. Um diretório `D:\dm-hub\temp\smooth\<execucao>` também é aceito enquanto o job estiver em execução. A captura não muda os ajustes. Ela guarda o estado nativo, os tipos/dados originais dos dois valores do registro, o blob original de `StuckRects3` como evidência, o executável indispensável à recuperação e a configuração existente.
4. Revise a captura. Execute `Apply` passando o caminho e o SHA-256 do `snapshot.json`. O comando de início será `"caminho\dmpulse.exe" --desktop`. A aprovação de início anterior é preservada no snapshot; somente o valor deste aplicativo é retirado para habilitar sua inicialização. O script confirma o estado vivo pela API; o modo nativo `--desktop` o reaplicará no logon seguinte.
5. Abra o dock e confira as ações reais de alternar/minimizar/restaurar. A entrada Run confere a configuração de início, mas não prova um logon futuro sem executar esse logon.
6. Para reverter, execute `Rollback` com o mesmo snapshot/hash, inclusive após consolidar esse estado no diretório privado de recuperação. O helper deve permanecer junto ao snapshot com seu hash intacto. O script solicita a saída normal da instância desse perfil, restaura os valores de registro com seus tipos/dados originais e o estado da barra nativa. Ele recusa substituir uma edição posterior que não corresponda ao estado anterior ou ao aplicado. Recibos de rollback podem ser gravados nesse mesmo local canônico privado.

Exemplo de argumentos, substituindo os marcadores por caminhos e hashes reais obtidos na execução:

```powershell
.\tools\windows\Set-DMPulseDesktop.ps1 -Action Capture -Executable '<exe-versionado>' -ExpectedHash '<sha256-exe>' -EvidenceDirectory 'D:\dm-hub\apps\smooth\runtime\windows\recovery\<estado>'
.\tools\windows\Set-DMPulseDesktop.ps1 -Action Apply -Executable '<exe-versionado>' -ExpectedHash '<sha256-exe>' -EvidenceDirectory 'D:\dm-hub\apps\smooth\runtime\windows\recovery\<estado>' -SnapshotPath '<snapshot.json>' -ExpectedSnapshotHash '<sha256-snapshot>'
.\tools\windows\Set-DMPulseDesktop.ps1 -Action Rollback -Executable '<exe-versionado>' -ExpectedHash '<sha256-exe>' -EvidenceDirectory 'D:\dm-hub\apps\smooth\runtime\windows\recovery\<estado>' -SnapshotPath '<snapshot.json>' -ExpectedSnapshotHash '<sha256-snapshot>'
```

O `SMOOTH_HOME` de processo/usuário/máquina deve estar ausente ou apontar para esse mesmo `data`. O script não muda essas variáveis. Um override diferente selecionaria outro perfil e impede a ativação.

## API e limites

A integração usa [ABM_GETSTATE](https://learn.microsoft.com/en-us/windows/win32/shell/abm-getstate) e [ABM_SETSTATE](https://learn.microsoft.com/en-us/windows/win32/shell/abm-setstate) por meio do próprio executável já compilado. Não compila helpers no host nem edita os bytes de `StuckRects3`. No Windows 7 e posterior o getter pode omitir `ABS_ALWAYSONTOP`; o script conserva esse bit complementar do metadado observado, mas usa o bit de ocultação automática da API viva para confirmar e recuperar o ajuste.

Foi observado neste host que a API pode retornar ocultação ativa (`state=1`) enquanto o blob `StuckRects3` permanece com os flags anteriores (`2`). A hipótese inicial de que o blob precisaria mudar foi rejeitada por esse teste real. O leitor agora registra separadamente `metadata_flags_observed`, `metadata_matches_live_auto_hide` e `metadata_is_persistence_proof=false`. Essa diferença não bloqueia uma recuperação válida nem autoriza editar o blob.

A recuperação restaura o bit original de ocultação da API viva e conserva o bit complementar capturado. O blob original é preservado para comparar os bytes, sem escrevê-lo no registro. Snapshots anteriores com o campo `persisted_flags` continuam legíveis como metadado legado; esse nome antigo não é tratado como prova de persistência. O novo modo `--desktop` evita depender da gravação desse metadado, reaplicando o ajuste ao iniciar. Um teste manual do comando e a presença da entrada Run não substituem um logon real; os recibos mantêm `LogonExecutionTested=false` e `RestartPerformed=false` até que exista essa evidência.

A recuperação não apaga a pasta de runtime nem dados de execução. Se o processo não encerrar normalmente, ou se um helper exceder o prazo, o recibo registra a pendência e o script não força a finalização.

## Ciclo de vida e consolidação

Conforme a regra global de 28/12/2026, o checkout em `D:\dm-hub\apps\smooth` permanece a fonte única de código. O estado privado indispensável ao rollback fica em `runtime\windows\recovery`, ignorado pelo Git: snapshot original, helper com hash conferido, ferramenta congelada e recibos necessários. Esse estado descreve ajustes do usuário; não é uma cópia do repositório nem um arquivo indiscriminado dos jobs.

Os diretórios de host em `D:\dm-hub\temp\smooth\<execucao>` são transitórios. Antes de encerrar o job, consolide somente as evidências indispensáveis e o material único de recuperação no local canônico privado, mantendo os hashes e as referências de auditoria. Snapshot e helper formam um conjunto: seu caminho relativo precisa continuar válido depois da consolidação. O script não faz essa transferência ou limpeza automaticamente.

Artefatos regeneráveis e duplicatas comprovadamente redundantes da missão podem ser retirados após coleta dos recibos, prova de equivalência ou recuperabilidade, verificação de ausência de consumidores e autorização aplicável. Registre fontes, SHA, resultado, limpeza e exceções em um recibo consolidado. A política não autoriza apagar o único backup de recuperação, preferências únicas, evidência sob guarda, executável ou configuração em uso, volumes ativos, conteúdo de terceiros ou arquivos sujeitos a bloqueio de autorização.

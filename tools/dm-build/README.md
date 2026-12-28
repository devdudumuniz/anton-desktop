# Build do DM Pulse no ANTON-254

Nenhuma toolchain é instalada ou executada no host Windows. O executável é gerado
em Linux/MinGW dentro do Docker Desktop Hyper-V, usando o target Rust
`x86_64-pc-windows-gnu`. O Windows serve para o teste visual do `.exe` gerado.
O pacote interno permanece `smooth-shell`; o binário desta personalização é
`dmpulse.exe`. A estrutura e a autoria de Smooth são preservadas no fork.

## Preparar a imagem

Na raiz canônica `D:\dm-hub\apps\smooth`, o provisionamento da imagem usa rede
para Debian, Rust e dependências públicas do `Cargo.lock`. Não compila o programa
e não inclui dados ou configurações de usuário.

```powershell
docker build --progress=plain --file tools/dm-build/Dockerfile `
    --tag smooth-toolchain:rust-1.100-mingw-20261228 .
```

O Dockerfile fixa o digest da imagem Rust e usa `cargo fetch --locked`. As versões
dos pacotes Debian são registradas no log de provisionamento. A preparação de
28/12/2026 está em `D:\dm-hub\temp\smooth\build-20261228`.

## Testar e compilar

Depois de revisar e estabilizar a árvore que será construída:

```powershell
& .\tools\dm-build\Invoke-SmoothBuild.ps1
```

O script chama exclusivamente o executor canônico
`D:\dm-hub\tools\execution\Invoke-DmDockerJob.ps1`, com rede `none`, fonte somente
leitura, quatro CPUs, limite de 10 GiB de RAM e saída em temporários de `smooth`.
O cache Cargo copiado da imagem e o target ficam em
`D:\dm-hub\temp\smooth\build-20261228\cache`; não há volumes anônimos ou estado
único dentro do contêiner. O script exige 22 GiB livres antes do build para
preservar a reserva de 20 GiB após a operação.

O wrapper coleta os originais em `D:\dm-hub\temp\smooth\job-*`. O script grava
somente a referência do job na pasta da tarefa, sem duplicar logs. É possível
escolher outra subpasta do mesmo projeto por `-EvidenceRoot`. Esses temporários
ficam ativos enquanto o executável é entrada para Defender e aceite desktop.
Ao encerrar a missão, consolide o recibo, hashes e evidências indispensáveis no
privado `runtime/windows/recovery`; depois confirme ausência de consumidores e
recuperabilidade antes de descartar os artefatos/cache autorizados. Não retenha
pastas de job por rotina nem remova dados únicos ou recuperação ativa.

`build.sh` executa os testes de `smooth-core`, `smooth-motion` e `smooth-shapes`
em Linux, gera o release Windows com as dependências bloqueadas e offline,
confirma que há um PE não vazio com manifesto `asInvoker` e `uiAccess=false`,
e grava `dmpulse.exe`, `dmpulse-pe.txt`, hashes de entradas e ferramentas,
versões das ferramentas e SHA-256 em `artifacts` do job. Os testes de plataforma/GUI Windows não são
executáveis em Linux e permanecem parte da homologação visual no host.

Também compila o harness de testes do shell com `cargo test --release --no-run
--target x86_64-pc-windows-gnu -p smooth-shell`. Esse passo verifica tipos e link
do código de teste Windows, **sem executar os testes**. A distinção fica em
`windows-tests-build.json` e `windows-tests-compile.log`; compilar o harness não
substitui rodar esses testes num ambiente Windows adequado.

Sucesso de Cargo não basta: confirme `ExitCode=0`, `Capture=true`, `Verified=true`,
ID completo e finalização no recibo do wrapper. Aplique o ciclo de vida global
vigente ao encerrar os consumidores dos artefatos e caches. Uma compilação nova também
exige Defender, fluxo normal do SmartScreen e confirmação visual antes de uso.

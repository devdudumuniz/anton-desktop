# Contribuir com o Anton

O checkout operacional é único. No ANTON-254, compilação, ferramentas de projeto, formatação, lint e testes rodam exclusivamente em contêiner. Não instale Rust, Node ou compiladores no host.

Use `tools/dm-build/Invoke-SmoothBuild.ps1` com a admissão nominal vigente e uma tarefa identificada. A receita usa a imagem local imutável, rede desativada, entrada somente leitura e temporários de projeto. Não crie clones, worktrees ou builds paralelos para contornar um bloqueio.

Antes de publicar, confira o diff, execute os testes adequados à alteração e registre o SHA dos inputs e do executável. Mantenha distintos os testes Linux executados, os harnesses Windows compilados e o teste manual do aplicativo no Windows. Formatação ou lint não executados não podem ser declarados aprovados.

A interface nativa deve continuar leve e utilizável com voz, execução e descoberta de fontes privadas desligadas. Permissões de leitura, comando e microfone são independentes. Não marque um comando como entregue sem confirmação do destino, nem uma tarefa como concluída por inatividade.

Toda mudança na barra nativa ou inicialização precisa de captura anterior, validação por hash e reversão testável. Preserve o perfil do usuário e a recuperação indispensável. Não desative proteções, reinicie o Windows ou instale um serviço adicional.

As ferramentas locais de build e o contrato de agentes estão em [AGENTS.md](AGENTS.md), [docs/ANTON-AGENTS.md](docs/ANTON-AGENTS.md) e [tools/dm-build/README.md](tools/dm-build/README.md). A arquitetura nativa é descrita em [docs/DESIGN.md](docs/DESIGN.md).

O repositório novo não dispara os antigos workflows de compilação e anúncio do projeto de origem. Publicação de um artefato requer uma revisão identificada e evidências reais próprias; o push de código não substitui a homologação.

## Licenças

Preserve [NOTICE.md](NOTICE.md) e as licenças existentes: aplicação GPL-3.0-only; componentes motion/shapes/compose sob suas licenças MIT/Apache-2.0.

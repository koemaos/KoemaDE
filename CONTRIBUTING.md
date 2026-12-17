# Contribuindo com o KoemaDE

Obrigado por querer ajudar. Este repositório é o ambiente gráfico do KoemaOS: o Koema Comp, o Koema Shell, o Painel de Configurações, o login, o bloqueio de tela e o `koemactl`. A distribuição fica em [koemaos/KoemaOS](https://github.com/koemaos/KoemaOS).

## Problemas e ideias

Abra uma issue em <https://github.com/koemaos/KoemaDE/issues>. Diga a versão, o que você fez, o que esperava e o que aconteceu; se for gráfico, diga o monitor e a placa de vídeo. Antes de escrever muito código, abra uma issue para combinarmos o caminho.

## Compilar e testar

Veja "Compilar" e "Testes" no [manual](docs/manual.md). Em resumo:

```sh
cargo build
cargo test --workspace --locked
```

`./scripts/check-arch.sh` faz o mesmo num contêiner do Arch Linux (precisa do Docker), que é onde o projeto confere a compilação.

## Antes de enviar uma mudança

- `cargo fmt --all` e `cargo clippy --workspace --all-targets --locked` sem avisos novos.
- A suíte inteira passa. Mudança de comportamento leva teste junto.
- Texto novo para o usuário: o texto em português do código é a chave do gettext; rode `scripts/po.sh update` e preencha `po/en.po` e `po/es.po`.
- Comentários e documentos devem se sustentar sozinhos: digam o que o código faz e por quê.
- Uma mudança por pedido de integração (pull request), com uma descrição curta do que muda e do que foi conferido.

## Licença

Ao contribuir você concorda que o seu trabalho é distribuído sob a GPL-3.0-or-later, a licença do projeto (arquivo `LICENSE`).

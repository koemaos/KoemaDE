# KoemaDE

O ambiente gráfico do [KoemaOS](https://github.com/koemaos/KoemaOS), uma distribuição baseada no Arch Linux (site: <https://koemaos.com.br>). É escrito em Rust e roda em Wayland.

**Capturas de tela:** em breve, aqui.

<!-- capturas: a barra de tarefas e a Ilha | o Menu Iniciar | o Painel de Configurações | o Tiling -->

## O que tem aqui

- **Koema Comp:** o compositor Wayland. Janelas flutuantes e Tiling, Áreas de Trabalho, vários monitores, escala fracionária e aplicativos X11.
- **Koema Shell:** a Barra de Tarefas, o Menu Iniciar, a Ilha, as notificações e os ajustes rápidos. A aparência vem de um Tema, um arquivo CSS que você pode trocar e escrever.
- **Painel de Configurações:** o aplicativo que muda a configuração de tudo isso.
- **`koemactl`:** a linha de comando que manda comandos ao Koema Comp.
- **`koema-hw`:** a ferramenta que lista o vídeo, a rede, o som, o Bluetooth e a câmera da máquina e o que cada um precisa, e que prepara o "vídeo seguro" do menu de boot.
- A tela de login e a de bloqueio.

Idiomas: português (Brasil), inglês e espanhol.

## Instalar

O jeito mais simples é instalar o [KoemaOS](https://github.com/koemaos/KoemaOS), que já traz tudo.

## Compilar e experimentar

Precisa de Rust 1.93 ou mais novo, GTK 4.22 ou mais novo e `gtk4-layer-shell` 1.3 ou mais novo; a lista completa de bibliotecas está em "Compilar", no manual.

```sh
cargo build
cargo run -p koema-comp -- -c konsole
```

Dentro de uma sessão gráfica, o Koema Comp abre como uma janela, sem mexer na sua sessão.

## Manual

[`docs/manual.md`](docs/manual.md): todas as opções, os atalhos, os Temas, os arquivos de configuração e os testes.

## Contribuir

Problemas e ideias: as issues deste repositório. Para contribuir com código ou tradução, veja [`CONTRIBUTING.md`](CONTRIBUTING.md).

## Licença

GPL-3.0-or-later; o texto está em `LICENSE`. Os créditos de código de terceiros estão em [`NOTICE.md`](NOTICE.md), que também diz como usar os nomes e o logotipo do projeto (seção "Nome e logotipo").

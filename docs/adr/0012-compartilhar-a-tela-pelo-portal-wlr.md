# 0012: A tela é compartilhada pelo xdg-desktop-portal-wlr, só a quem o usuário escolhe

Data: 2026-12-11
Status: aceita

## Contexto

Um navegador ou aplicativo de reunião pede a tela pelo portal (`org.freedesktop.portal.ScreenCast`). O Koema Comp não mostrava a nenhum cliente os protocolos de captura de tela, de propósito: qualquer programa do usuário leria a tela em silêncio. E o portal GTK, que atendia tudo, não tem ScreenCast.

## Decisão

- O ScreenCast, e só ele, vai ao `xdg-desktop-portal-wlr` (`koema-portals.conf`); o pacote `koemaos` depende dele.
- O Koema Comp mostra os protocolos de captura a um só cliente: o processo cujo executável é o `xdg-desktop-portal-wlr` do pacote, como já faz com o Painel e o Koema Shell (ADR 0001). Nenhum outro cliente os vê.
- O consentimento é a cada pedido, numa janela do Koema ("Compartilhar a tela", o `chooser_cmd` do portal, que roda `koema-painel --escolher-tela`) que lista os monitores e tem Cancelar. Sem escolha, nada é capturado.
- Um monitor inteiro ou uma janela só. O portal só oferece janelas quando o compositor tem uma fonte de captura de janela (`ext_foreign_toplevel_image_capture_source_manager_v1`) e a lista `ext_foreign_toplevel_list_v1`: o Koema Comp tem os dois, só para o portal. A janela é desenhada à parte do monitor, com a Moldura e sem a sombra, e a janela de escolha nunca está na lista.
- O Koema Comp oferece ao portal o `ext_image_copy_capture_v1` com `ext_output_image_capture_source_manager_v1`, em memória compartilhada, e mantém o `zwlr_screencopy`. Com a sessão bloqueada nenhum quadro é lido.
- Enquanto a tela é capturada, a Barra de Tarefas mostra um sinal.

## Alternativas descartadas

- **Abrir a captura a qualquer cliente.** Tira a escolha do usuário: um programa qualquer leria a tela sem ele saber.
- **Deixar o portal usar só o `zwlr_screencopy`.** Na versão 0.8.4 do Arch esse caminho do portal cai com o `linux-dmabuf` na versão 3 sem nó de renderização e pede um único quadro, de modo que a imagem para. O caminho `ext_image_copy_capture` é o que o portal tenta primeiro, não passa pelo gbm e pede um quadro depois do outro. Nada do portal foi remendado.

## Consequências

- O custo da captura é um redesenho completo do monitor mais a leitura a cada quadro pedido (30 ou 60 por segundo), mesmo com a tela parada.
- Com a sessão bloqueada o aplicativo não recebe quadros até o desbloqueio, e a luz noturna não entra na imagem.
- Compartilhar uma janela exige uma fonte de janela no Koema Comp; enquanto não houver, o aplicativo só recebe monitores.
- O comportamento depende do `xdg-desktop-portal-wlr` do sistema, que o Koema não empacota nem remenda.

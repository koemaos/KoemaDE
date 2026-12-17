# 0001: O Koema Shell é um cliente separado do Koema Comp

Data: 2026-11-23
Status: aceita

## Contexto

O projeto original dizia que o Koema Shell "roda dentro" do Koema Comp. Isso admitia duas leituras: o Shell como código dentro do binário do compositor, desenhado pelo renderizador dele, ou o Shell como processo próprio, cliente Wayland do compositor.

## Decisão

O Koema Shell é um binário próprio (`koema-shell`), no mesmo workspace Cargo do `koema-comp`. As superfícies dele são ancoradas via `wlr-layer-shell`. Os Efeitos de Fundo são negociados pelo Protocolo Koema, um protocolo Wayland próprio, no início restrito ao Koema Shell e desenhado para poder ser aberto a outros aplicativos depois. O desfoque simples também é aceito de qualquer aplicativo pelo protocolo padrão `ext-background-effect-v1`. Os efeitos em si continuam sendo desenhados pelo compositor.

Os alvos das animações de janela são informados pelo Koema Shell: o do ícone de uma janela aberta vai pelo pedido `set_rectangle` da lista de janelas padrão (`wlr-foreign-toplevel-management`), que já existe para isso; os alvos que não têm janela, como o botão que abre um Painel e o ícone clicado para lançar um aplicativo, vão pelo Protocolo Koema. (Redação de 2026-11-28; antes, todos os alvos iam pelo Protocolo Koema.)

## Por quê

- Uma falha no Shell não derruba a sessão nem as janelas abertas; o Shell pode ser reiniciado.
- O Shell pode usar um toolkit de UI Rust pronto, em vez de reescrever texto, layout, widgets e temas sobre o renderizador do compositor.

## Custo aceito

É preciso desenhar e manter o Protocolo Koema, e a sincronia quadro a quadro entre animações de janela e superfícies do Shell passa por ele e pela lista de janelas, em vez de ser direta.

## Revisão de 2026-11-25

Confirmada pelo mantenedor depois de o Shell estar em uso. O que mudou e o que ficou mais preciso:

- São visíveis só ao Koema Shell: o Protocolo Koema, a lista de janelas (`wlr-foreign-toplevel-management`) e a lista de Áreas de Trabalho (`ext-workspace`). Com as duas listas abertas, qualquer aplicativo podia pegar o foco, fechar janelas alheias e trocar de Área.
- A opção de linha de comando `--lists-for-all-apps` abre as duas listas a todos os aplicativos, para barras e docas de terceiros, por conta de quem a liga.
- O Painel de Configurações é o segundo programa de confiança: aplicativo separado do Koema Shell, reconhecido pelo Koema Comp pelo executável, com um acesso próprio: a suspensão dos atalhos enquanto grava um.
- O canal de consultas responde a qualquer programa do usuário, não só ao Painel de Configurações (aceito pelo mantenedor em 2026-11-26): só o próprio usuário abre o socket e as consultas são todas de leitura. Revisto em 2026-12-03: o canal passa a aceitar também comandos que mudam estado, de qualquer programa do usuário. As listas de janelas e de Áreas continuam fechadas no Wayland, que alcança aplicativos em sandbox; o socket fica na pasta de execução do usuário, que um sandbox não abre por padrão. Medido em 2026-12-04: de dentro de dois aplicativos Flatpak (um deles com `filesystems=host`), o socket do Koema Comp não existe e não abre; fora do sandbox, abre. Custo novo aceito: a consulta `windows` e o fluxo de eventos entregam o título e o aplicativo de cada janela a qualquer programa do usuário sem sandbox. Nenhum comando executa programas, lê o conteúdo de janelas ou muda as restrições do Protocolo Koema.
- O `ext-background-effect-v1` continua não oferecido; ligá-lo fica para uma versão posterior.

## Revisão de 2026-12-10



- Um terceiro programa é reconhecido pelo executável: o `xdg-desktop-portal-wlr` do pacote (`/usr/lib/xdg-desktop-portal-wlr`), o único cliente a quem o Koema Comp mostra a captura de tela (`ext_image_copy_capture_v1` com `ext_output_image_capture_source_manager_v1`, e o `zwlr_screencopy`). Ele só captura depois de o usuário escolher um monitor numa janela do Koema (`koema-painel --escolher-tela`), a cada pedido, e a barra mostra um sinal enquanto a tela é capturada. Um programa do mesmo usuário ainda poderia se passar por ele (como pelo Painel); isto só mantém os outros de fora.

## Revisão de 2026-12-15

- A consulta `picture` do canal de consultas, que gravava o próximo quadro da tela para qualquer programa do usuário, sem aviso e sem o sinal de captura, fica desligada em toda sessão. Só responde se o Koema Comp foi iniciado com `--screen-pictures-for-all-apps`, opção de linha de comando (nunca de arquivo de configuração nem de variável de ambiente: um programa do usuário não a liga sozinho), que os testes e as conferências ligam e a sessão instalada não leva. Sem ela, nenhum comando nem consulta do canal lê o que a tela mostra, e a frase da revisão de 2026-11-25 ("Nenhum comando executa programas, lê o conteúdo de janelas ou muda as restrições do Protocolo Koema") volta a valer no padrão. Os protocolos de captura continuam só do portal.


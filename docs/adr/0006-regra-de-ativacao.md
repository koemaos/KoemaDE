# 0006: Só o usuário leva o foco a uma janela

Data: 2026-11-25
Status: aceita

## Contexto

Com a Barra de Tarefas, aplicativos passaram a pedir para trazer a própria janela para a frente (`xdg-activation`, e no X11 `_NET_ACTIVE_WINDOW`). Atender a todo pedido deixa qualquer aplicativo roubar o teclado no meio de uma digitação e levar o usuário a outra Área de Trabalho.

## Decisão

- Um pedido de ativação só é atendido se o aplicativo o fez com a marca do último clique ou da última tecla que ele mesmo recebeu, ou se a janela foi aberta pelo Koema Shell (Barra de Tarefas ou Menu Iniciar).
- (2026-12-04) A marca do aplicativo só vale enquanto for o último clique ou tecla do usuário em qualquer lugar. O Firefox, no clique de uma notificação dele, pede a ativação com a última tecla que recebeu, por mais velha que seja; depois de o usuário clicar ou digitar em outro lugar, esse pedido não é atendido.
- Fora disso o pedido é ignorado. Uma janela minimizada que pede para voltar sem permissão volta atrás da janela ativa, sem o foco.
- Nenhum aplicativo leva o usuário a outra Área de Trabalho. Uma janela ativada pelo Koema Shell que está numa Área escondida vem para a Área visível do monitor de onde foi aberta.
- O clique no ícone de um aplicativo aberto e o atalho de restaurar são atos do usuário: focam e, quando preciso, mostram a Área da janela.

## Por quê

- Nada toma o teclado enquanto o usuário digita.
- A regra é uma só para todos os caminhos, o que a torna previsível para quem usa e para quem escreve as próximas versões.

## Custo aceito

Um aplicativo em segundo plano não consegue pular para a frente para chamar a atenção (uma chamada chegando, por exemplo). Até existir o pedido de atenção na Barra de Tarefas, ele não tem como avisar.

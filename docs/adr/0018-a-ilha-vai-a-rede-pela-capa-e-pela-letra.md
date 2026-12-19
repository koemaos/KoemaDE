# 0018: A Ilha vai à rede pela capa que o tocador anuncia e, só com a opção ligada, pela letra

Data: 2026-12-18
Status: aceita

## Contexto

O Widget de mídia da Ilha só mostrava a capa que o tocador dá como arquivo da própria máquina; uma capa anunciada por endereço da internet não era buscada, e o Koema Shell não ia à rede por nenhuma música. O dono pediu que a Ilha do KoemaOS faça o que a Ilha que ele escreveu para o KDE faz com o que está tocando: mostrar a capa anunciada por endereço, e a letra da música, a linha cantada na Ilha e a inteira no Painel de mídia.

## Decisão

- **A capa.** Um endereço `https` anunciado em `mpris:artUrl` é baixado e mostrado. Ligada de fábrica, com um interruptor nas Configurações; desligado, nada é pedido. Só `https`; recusados o endereço da rede de casa ou da própria máquina (também o alcançado por redirecionamento: cada passo é julgado), a resposta grande demais (o limite de uma capa de arquivo, 4 MB), lenta demais (10 s) e a que não é imagem. O que sai é o pedido ao endereço que o tocador deu.
- **A letra, com dois interruptores, ambos desligados de fábrica.** O primeiro, "Mostrar a letra da música", liga a letra que o próprio tocador anuncia (`xesam:asText`), a linha cantada na Ilha, a inteira no Painel de mídia e a leitura da posição da música para isso; sozinho, nunca vai à rede. Desligado, não há letra nenhuma, nem a anunciada, e nenhuma posição é lida por causa dela. O segundo, dentro do primeiro (esmaecido e sem efeito enquanto o primeiro está desligado), "Buscar na internet as que faltam (lrclib.net)", é o único que leva a Ilha ao serviço de letras, e só para a música cujo tocador não anunciou letra; o rótulo diz que acessa a internet e a quem. Cada aplicativo novo que toca entra numa lista, ligado, e pode ser desligado; um aplicativo desligado na lista não mostra letra de nenhuma das duas origens. O serviço é perguntado pelo título, o artista e a duração, e só isso, nas regras da Ilha do KDE: só o que parece música, um pedido por vez, prazo de 15 s, nova tentativa depois de 60 s de uma falha, as 12 últimas na memória e nunca em arquivo. A letra anunciada vem de qualquer programa da sessão: tem os mesmos limites da resposta do serviço (2000 linhas, 500 letras por linha, 4 MiB) e só é mostrada como texto.
- **Um só caminho para a rede.** O cliente cuidadoso que a Loja usa (https, cada redirecionamento julgado, endereços privados recusados, limites de tamanho e de tempo) é o da Ilha, no lugar de um terceiro cliente; roda fora do laço principal, e o prazo é do laço principal, que cancela o pedido.
- **O nome do cliente** diante do serviço de letras é o nome e a versão do Koema Shell e o endereço do KoemaOS, e nada da pessoa nem da máquina.

## Alternativas recusadas

- Aceitar `http` simples ou deixar a capa a cargo de quem a mostra, como na Ilha do KDE: o endereço vem de qualquer programa da sessão e faria a Ilha bater no roteador da pessoa.
- Buscar capa pelo nome da música ou do álbum num serviço de capas: nem a Ilha do KDE faz, e mandaria o que a pessoa ouve a mais um serviço.
- Letras ligadas de fábrica, ou perguntadas uma vez: o dono decidiu que vêm desligadas. Um interruptor só para a letra anunciada e a busca juntas: a pessoa que quer a anunciada sem consulta à rede ficaria sem como tê-la.
- Um cliente de HTTP novo na Ilha: os mesmos cuidados escritos duas vezes.

## Consequências

- A Ilha passa a ir à rede por duas razões, cada uma com o seu interruptor (a capa, e a busca das letras); com os dois desligados ela volta a não sair da máquina.
- Quem quer só a letra que o tocador anuncia, sem nenhuma consulta à rede, liga o primeiro interruptor e deixa o segundo desligado.
- O tocador mostrado passa a ter a posição da música lida (no começo, a cada troca de faixa ou de estado e a cada salto) e acompanhada localmente só enquanto algo na tela precisa dela.

# 0015: A Regra de movimento: os tempos e a curva da identidade, e o quique do Painel da Ilha

Data: 2026-12-13
Status: aceita

## Contexto

As animações do KoemaDE tinham tempos soltos (150, 200 e 250 ms) e a curva `(0, 0, 0.2, 1)`, escritos em lugares diferentes: no Koema Comp, nas transições do Painel de Configurações e, na Ilha e na Barra de Tarefas, nenhuma (o realce ao passar o mouse era instantâneo). A identidade visual do KoemaOS tem a sua regra: tempos de 83, 167, 250 e 333 ms e a curva `cubic-bezier(0, 0, 0, 1)`. A curva da identidade nunca passa do alvo. O dono decidiu, em 2026-12-13, que o Painel aberto a partir de um Widget da Ilha cresce do Widget com um quique leve, e que isso fica registrado aqui como exceção, sem mexer na identidade (a pasta dela fica fora deste repositório).

## Decisão

- Os tempos e a curva moram num só lugar do código, `koema_config::movement` (`FAST` 83 ms, `NORMAL` 167 ms, `SLOW` 250 ms, `ENTRY` 333 ms e `CURVE`). O Koema Comp lê as constantes; as transições de CSS do Koema Shell e do Painel de Configurações escrevem os mesmos números, e testes comparam esses números com o `movimento` do `tokens.json` (a cópia em `crates/koema-shell/identidade/`).
- Cada animação é um dos quatro tempos, pelo que faz:

  | tempo | o que |
  |---|---|
  | 83 ms | o realce ao passar o mouse e ao clicar, nos Widgets da Ilha e nos itens da Barra de Tarefas; o realce das linhas da lateral do Painel de Configurações |
  | 167 ms | uma janela fechando (era 150); janelas indo ao lugar delas num layout (era 200); um Painel da Ilha fechando, ou um Aviso voltando para dentro dela; a mudança de estado dos cartões e a troca de páginas do Painel de Configurações (eram 150); o Marcador de aplicativo aberto da Barra de Tarefas mudando de largura e de cor |
  | 250 ms | uma janela abrindo (era 200); uma janela minimizando (250, sem mudança); um Painel abrindo ou fechando a partir de um botão da Barra de Tarefas (era 200); a troca de Área de Trabalho (250, sem mudança) |
  | 333 ms | um Painel abrindo a partir de um Widget da Ilha, ou um Aviso nascendo dela; a linha e o Marcador do alvo de um aplicativo que pede atenção na Barra de Tarefas, que pulsam três vezes (seis meias voltas de 333 ms) e depois ficam parados, nunca sem fim (ver a revisão do pulso); "Menos movimento" o desliga |

- As entradas usam a curva da identidade; as saídas, a curva de saída da revisão no fim desta ADR. A minimização mantém a curva de entrada e saída suaves do caminho dela, e o Gênio as suas próprias: são caminhos que começam e terminam parados, não entradas.
- **A exceção.** A abertura de um Painel a partir de um Widget da Ilha, e só ela, usa uma curva que passa do alvo: `cubic-bezier(0, 0, 0, 1.3)`, que passa o tamanho final em cerca de 4,5% perto de três quartos do tempo e assenta no fim. O Painel cresce do Widget, a largura primeiro (até 70% do tempo) e a altura depois (de 10% a 100%). Fechar dura 167 ms, sem quique, voltando para dentro do Widget: a altura primeiro e depois a largura. Os Painéis abertos da Barra de Tarefas crescem do botão sem quique, como antes. O Koema Comp sabe quais são da Ilha porque a Ilha fica no alto do monitor e o Painel dela se ancora ao alto.
- "Menos movimento" (Acessibilidade), `[animations] enabled` e `duration_factor` continuam valendo para tudo o que o Koema Comp anima: com qualquer um que zere a duração, nada anima e portanto não há quique. As transições de CSS seguem o "Menos movimento" (o GTK as desliga), mas não o `[animations]` do Koema Comp, que o Koema Shell não lê; o nível e a velocidade de `[motion]`, que vieram depois, valem nos dois (ver a revisão do nível e da velocidade).
- A curva só passa do alvo onde esta regra manda: `Curve::at` continua prendendo o progresso entre 0 e 1; só `Curve::at_free`, usada na abertura do Painel da Ilha, deixa passar.

## Alternativas descartadas

- **Sem quique, só a curva da identidade.** Perderia o movimento de "nascer do Widget" que o dono pediu. Fica a opção de apagar a exceção: basta trocar `Curve::BOUNCE` por `Curve::MOVEMENT` na abertura.
- **Mudar a curva da identidade para a do quique em tudo.** Contradiz a identidade e dá quique em janelas e em menus, onde atrapalha.
- **Propriedades de movimento nos Temas.** O movimento do Koema Comp não é do CSS; os tempos de CSS seguem a regra, sem chave própria.
- **Um conjunto de tempos para o Koema Comp e outro para o CSS.** É o que existia, e foi o motivo de tantos números soltos.

## Consequências

- Ao mudar um tempo da identidade, mudam-se as constantes de `koema_config::movement` e os números de CSS; os testes acusam o que ficar para trás.
- Quem escreve um Tema usa os mesmos tempos e a curva `cubic-bezier(0, 0, 0, 1)` nas transições dele.
- A regra de movimento diz da identidade o que a identidade não diz (a exceção do quique); se a pasta da identidade passar a registrar a exceção, esta ADR a cita e continua valendo.

## Revisão de 2026-12-13: o Painel da Ilha revela o conteúdo, não o estica

A primeira versão desenhava a imagem do Painel esticada na forma que cresce, e o texto saía espremido nos primeiros quadros. Agora a forma (com o vidro, o brilho de borda, a sombra e os cantos arredondados) cresce como antes, largura e depois altura, com o quique, e o conteúdo do Painel é desenhado no tamanho dele, cortado pela forma: ele fica pendurado na borda de cima e no centro da forma, e no fim da abertura é o próprio lugar do Painel. Só no trecho em que a forma passa do tamanho final, o quique de uns 4,5%, o conteúdo cresce junto com ela, para nenhuma parte da forma ficar sem tinta; é a única parte que se estica. Fechar é o mesmo caminho de volta, sem quique: o recorte volta para dentro do Widget. Os Painéis abertos da Barra de Tarefas não mudam: crescem do botão mantendo a forma. Os tempos, a curva, o "Menos movimento", `[animations] enabled` e `duration_factor` são os mesmos de antes.

## Revisão de 2026-12-13: a saída tem curva própria

Fechar um Painel começava parado. A curva da identidade, `cubic-bezier(0, 0, 0, 1)`, é de entrada: arranca rápida e freia. O fechar percorria a mesma curva ao contrário, então começava quase sem andar: num fechar de 167 ms o primeiro quadro a 60 Hz andava 0,3% do caminho, os três primeiros quadros (50 ms) juntos 3,4%, e o último andava 41%, de uma vez. Nas fotos, os quadros de 0 e 17 ms do Painel da Ilha eram iguais ao Painel em repouso. A janela fechando tinha o mesmo defeito (o primeiro quadro tirava 0,35% da opacidade, e o último 41%).

- **A curva de saída** é `cubic-bezier(0.4, 0.2, 0.8, 0.5)` (`koema_config::movement::EXIT`; em CSS, `EXIT_CSS`). Ela é usada como um CSS usa uma função de tempo, desde o começo da saída: o trecho andado é a curva do trecho do tempo passado. Começa a meia velocidade média e acelera até duas vezes e meia a média: já anda no primeiro quadro (5% do caminho num fechar de 167 ms, 3,4% num de 250 ms) e acelera a cada quadro até sumir; nunca passa do fim, sem quique.
- **Fica fora da identidade.** A identidade (`movimento.curva`) só tem a curva de entrada, e a pasta dela fica fora deste repositório; a curva de saída é uma segunda coisa que o Koema Comp acrescenta, como o quique. Se o dono aprovar, ela vai para a identidade, e esta ADR a cita.
- **O critério da escolha**, medido em teste (`tests/exit_motion.rs`): o primeiro quadro a 60 Hz anda ao menos 3% do caminho, nenhum quadro anda menos que o anterior, e a forma nunca volta nem passa do fim. Ficaram de fora: a espelhada da entrada, `cubic-bezier(1, 0, 1, 1)` (a "acelerar" do Fluent), que é exatamente o fechar de antes (0,3% no primeiro quadro); a `cubic-bezier(0.4, 0, 1, 1)` do Material, que anda 1,8% e 0,8% no primeiro quadro de 167 e de 250 ms; e uma linear, que não acelera.
- **Onde vale.** Os Painéis da Ilha (a largura e a altura saem cada uma na sua fatia do tempo, a altura primeiro, como cresceram), os Painéis abertos da Barra de Tarefas e a janela fechando (os mesmos desenhos da abertura, pela curva de saída; a janela que volta de uma minimização sem ícone é uma entrada e anda pela curva de entrada, como uma janela abrindo). A minimização mantém a curva suave de entrada e saída (ela começa e termina parada de propósito, e o primeiro quadro dela já anda 0,9% do caminho e dez vezes isso no quarto), e o Gênio as suas.
- **Virar no meio do caminho.** Abrir e fechar agora têm curvas diferentes, então o mesmo ponto do progresso deixou de ser a mesma imagem. Um Painel que vira no meio do caminho (fechado enquanto abre, aberto de novo enquanto fecha) parte da imagem que tinha e vai para o caminho novo ao longo da corrida nova, como as janelas fazem. Uma segunda virada na mesma corrida esquece a imagem da primeira. O tempo do Painel da Ilha que vira passou a ser contado no relógio dele (antes era contado com o do movimento novo, e a imagem pulava).
- **CSS.** O Koema Shell e o Painel de Configurações não têm saída de elemento em CSS: as transições deles são realces de passar o mouse e de foco (83 e 167 ms), que vão e voltam. Se um dia tiverem, a curva é `EXIT_CSS`.

## Revisão de 2026-12-13: a opção que a busca acha pisca uma vez

A busca do Painel de Configurações leva até a opção, e a opção pisca uma vez para o olho a achar depois de a página rolar. O piscar é um realce, não a entrada nem a saída de um elemento, e usa só tempos da regra: o destaque sobe em 167 ms, fica 333 ms e some em 333 ms (833 ms no total, uma animação de CSS de três trechos), sem quique. A curva da identidade não vale aqui, e os trechos são lineares: o GTK aplica a curva de uma animação de CSS à corrida inteira, não a cada trecho, e `cubic-bezier(0, 0, 0, 1)` esgota os três trechos no primeiro décimo da corrida (medido: sem o trecho parado, só uma descida lenta). O realce é um preenchimento fraco no acento e um anel de 2 px: o preenchimento é o mais forte que deixa o texto secundário da linha em 4,5 para 1 ou mais.

- **"Menos movimento".** O GTK desliga as animações de CSS e, sem tratamento, o piscar não apareceria. Então a opção ganha o mesmo destaque parado, por 2 s, e depois o perde: é o que a regra pede (basta o destaque, sem movimento). Quem escolhe é `koema_painel::blink::of`, pela mesma chave do GTK (`gtk-enable-animations`) que o "Menos movimento" liga; os números do CSS e os dele são conferidos por um teste.
- **Um piscar de cada vez.** Levar a outra opção tira o destaque da anterior na hora.

## Revisão de 2026-12-13: o nível e a velocidade das animações

O Koema Comp tinha `[animations] enabled` e `duration_factor`, que só ele lia; "Menos movimento" valia nos dois; e o Koema Shell e o Painel de Configurações não tinham controle de animação nenhum além dele. Agora há um controle só, na página Animações, que vale nos três programas:

- **Onde mora.** `[motion]` do `appearance.toml`, o arquivo que o Koema Comp, o Koema Shell, o Painel e a tela de bloqueio já leem e acompanham ao salvar: `level` (`"all"`, `"reduced"` ou `"none"`, padrão `"all"`) e `speed` (1 é o normal, 2 leva metade do tempo; de 0.25 a 4). Não vai em `[accessibility]`, que é o que a tela de login lê num arquivo de tamanho fixo.
- **Os três níveis.** Todas: a Regra de movimento como está acima, com o quique. Reduzidas: a exceção do quique cai; o Painel da Ilha abre pela curva da identidade (`Curve::MOVEMENT`, que nunca passa do alvo), nos mesmos 333 ms, e o resto fica como está; no Koema Shell e no Painel não há o que tirar, porque nada que se move neles passa do alvo. Nenhuma: nada anima, a duração é zero no Koema Comp e o GTK fica com as animações desligadas no Koema Shell, no Painel e na tela de bloqueio, e o Koema Shell avisa os aplicativos pela mesma chave do GSettings que "Menos movimento" usa; a linha e o Marcador do alvo do aplicativo que pede atenção na Barra de Tarefas, uma animação de CSS, também não pulsam (ficam como em repouso), como com "Menos movimento". Em "reduzidas" eles continuam pulsando: a animação engrossa a linha e alonga o Marcador em 8 px, sem quique, e o que "reduzidas" tira é só o quique.
- **O mais restrito vence.** "Menos movimento" vale como "nenhuma" e vence o nível; "nenhuma" vence "reduzidas" e "todas". O que está guardado nunca é mexido: a página mostra os controles esmaecidos, com o motivo e o caminho até o que manda.
- **As chaves de antes.** `[animations] enabled` e `duration_factor` do `koema-comp.toml` não foram movidas nem reescritas. O Koema Comp continua lendo as duas e as compõe com as novas: a duração é a base vezes o fator dividida por `speed`, e zero com `enabled = false`. O Koema Shell continua sem ler esse arquivo, então para elas nada mudou: quem as tem vê o mesmo de antes. A página guarda uma linha para cada uma, só enquanto a chave está no arquivo, com o botão de voltar ao padrão.
- **A velocidade no CSS.** O GTK só liga e desliga as animações; os tempos estão nas folhas de estilo. O Koema Shell, a tela de bloqueio e o Painel dividem por `speed` os tempos (`ms` e `s`) das declarações `transition` e `animation` do CSS que carregam, ao ler o Tema, onde já multiplicavam o `font-size` pelo tamanho do texto: com a velocidade 1 o CSS sai idêntico, e um Tema de terceiros acompanha sem saber de nada. Os temporizadores que andam junto com o CSS (o piscar da busca, a troca de página do Painel) usam o mesmo fator. Ficam fora da velocidade as transições que o Koema Shell desenha em código (o calendário, o Painel do volume, o gráfico de uso, o Indicador do Tiling), que seguem só o nível.
- **A conta mora num lugar.** `koema_config::movement` ganhou a curva (`Curve`, que era do Koema Comp) e o crescimento do Painel da Ilha (`island_growth`: a largura primeiro, depois a altura, com o quique só quando o nível é "todas"). O Koema Comp desenha o Painel com ele, e a prévia da página, que o Painel de Configurações desenha por conta própria (um Painel que nasce de um Widget e volta para dentro), também: a prévia mostra o que o desktop faz, sem depender do compositor.

### Alternativas descartadas

- **Os tempos dos Temas como variáveis de CSS, redefinidas numa folha por cima.** Um Tema de terceiros escreve os números e não seguiria a velocidade.
- **Fazer o Koema Shell ler o `koema-comp.toml`**, para valerem nele as chaves antigas: mudaria o comportamento de quem as tem sem que escolha.
- **Mover as chaves antigas para `[motion]` ao ler.** O arquivo do usuário é dele (ADR 0008): nada é reescrito sem a mão dele.
- **Curva configurável, controle por tipo de animação, e trocar o movimento grande por um esmaecimento em "reduzidas".** Fora do pedido; ficam como decisão do dono, se quiser.

## Revisão de 2026-12-13: o pulso do pedido de atenção é da linha e do Marcador

O alvo de um aplicativo que pede atenção acendia e apagava a placa inteira (de 20% a 45% de âmbar sobre o escuro): o quadro aceso era um marrom turvo, que escurecia o ícone. Agora pulsam só a linha de 1 px, que engrossa para 2 px cheios, e o Marcador, que passa de 16 a 24 px de largura; a placa fica como em repouso. O tempo (333 ms, seis meias voltas, `alternate`), a curva e o resto são os mesmos, e o pulso para com "Menos movimento" e no nível "nenhuma". O repouso é a ponta mais fraca do pulso, e já mede 3 para 1 ou mais contra a barra (a linha é um gráfico que diz o estado), então as duas pontas valem: o pico, com a linha cheia, mede mais. Uma ponta mais fraca que o repouso tiraria a linha de 3 para 1 no Tema claro.

## Revisão de 2026-12-15: o Aviso nasce da Ilha

A notificação, o Disco conectado e os outros Avisos saíram do canto de baixo à direita quando o monitor tem a Ilha: o Aviso pende dela, 8 px abaixo da barra, e usa a mesma regra do Painel de um Widget, sem animação nova: os mesmos 333 ms ao nascer, com o quique de 4,5%, os mesmos 167 ms ao voltar para dentro, a mesma curva de saída, e os mesmos níveis (sem o quique em "reduzidas", de uma vez em "nenhuma" e com "Menos movimento").

- **Como.** Nenhum pedido novo no Protocolo Koema, que continua na versão 19: o Koema Shell dá ao Aviso o `set_panel_origin` do Painel (o Widget de notificações, ou o meio da barra quando ele não está à vista), ancora a superfície ao alto, e o Koema Comp já anima assim toda superfície de camada ancorada ao alto que tem um ponto de partida (o nome da superfície, `koema-notification`, só decide o que está abaixo). Sem a Ilha no monitor, o Aviso não é ancorado ao alto e não tem ponto de partida: fica no canto e aparece de uma vez, como sempre.
- **O que a regra do Koema Comp ganhou.** Um Painel que se abre de novo no mesmo botão pega a volta do que estava fechando nele (a mesma superfície que volta). Os Avisos nascem e voltam todos do mesmo Widget, e cada um é uma superfície: um Aviso nunca pega a volta de outra superfície, e nenhuma pega a dele; cada um tem a sua corrida.
- **O Painel de um Widget e o Aviso.** Os dois nasceriam do mesmo lugar, e o Painel com o teclado é desenhado na frente de tudo o que está no alto: o Aviso ficaria escondido por baixo dele, aparecendo pelas bordas, e o que some sozinho passaria sem ser visto. Em vez disso, um Painel da Ilha aberto no monitor recolhe os Avisos dele para dentro da Ilha (a mesma volta de 167 ms) e segura o prazo deles, como o ponteiro em cima; ao fechar, saem de novo, 167 ms depois (o tempo de o Painel voltar para dentro do Widget; sem isso os dois se cruzam). A conta do prazo é a do ponteiro e não mudou.
- **Alternativas descartadas.** O Aviso abaixo do Painel aberto (pularia pela tela inteira quando o Painel abrisse e fechasse, e seguiria a altura do Painel); deixar o Painel cobri-lo (o que havia, com o Aviso à mostra pelas bordas); ancorar o Aviso na Barra de Tarefas (a Ilha é o lugar dos Avisos, decisão do dono, e a Barra não tem o Widget de notificações).


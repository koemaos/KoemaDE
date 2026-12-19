# KoemaWM + Koema Shell

O ambiente gráfico próprio do KoemaOS: o compositor Wayland e o conjunto de superfícies de área de trabalho que rodam sobre ele.

## Language

**KoemaOS**:
A distribuição Linux de base Arch Linux para a qual este ambiente gráfico é feito, tratada no masculino ("o KoemaOS"), instalada por uma imagem (ISO) com o instalador do Koema. O nome do sistema, no `os-release` e na imagem (`koemaos-AAAA.MM.DD-x86_64.iso`), é KoemaOS (`ID=koemaos`, `ID_LIKE=arch`); "baseado no Arch Linux" diz de onde ele vem, mas o nome Arch não é dado ao sistema.

**Biá**:
A mascote do KoemaOS: um sabiá fêmea, tratada no feminino ("a Biá"). Na Barra de Tarefas, o botão do Menu Iniciar leva o símbolo do Koema e é o primeiro dos ícones ("começando pela Biá"). O símbolo vem com o Koema Shell, um para o Koema Escuro e outro para o Koema Claro; um Tema pode trocá-lo.

**Koema Comp**:
O compositor Wayland do KoemaOS: junta as janelas na tela, recebe a entrada, gerencia janelas e monitores e aplica os Efeitos de Fundo. O comando, o pacote e o arquivo de configuração se chamam `koema-comp`.
_Avoid_: gerenciador de janelas, KWin, koemaWM (o nome dele até dezembro de 2026)

**Koema Shell**:
O conjunto de superfícies de área de trabalho do KoemaOS (Ilha, Barra de Tarefas e Painéis), que roda como cliente do Koema Comp, fora do processo dele.
_Avoid_: o Koema Shell antigo feito para o Plasma, que é outro projeto e não é reaproveitado

**Modo janela**:
O Koema Comp rodando como uma janela dentro de outra sessão gráfica, como o Plasma; é o ambiente de desenvolvimento do dia a dia.
_Avoid_: modo aninhado, nested, winit

**Sessão real**:
O Koema Comp rodando direto sobre a placa de vídeo e os dispositivos de entrada, iniciado a partir de um TTY.
_Avoid_: modo TTY, modo DRM

**Moldura**:
O que o Koema Comp desenha em volta de uma janela: a barra de título com os botões, os cantos arredondados, a sombra e a borda. Janelas que desenham a própria moldura ficam sem a do Koema Comp, a não ser no layout de uma Área de Trabalho em Tiling, onde o Koema Comp pede que usem a dele. É clara ou escura como o Tema escolhido.
_Avoid_: decoração, frame

**Superfície ancorada**:
Uma superfície presa a uma borda de um monitor, como a Barra de Tarefas. Pertence ao monitor, aparece em todas as Áreas de Trabalho dele e desconta o espaço dela da área útil.
_Avoid_: layer surface

**Ilha**:
A barra de widgets de status do Koema Shell, com funções e temas inspirados nos do YASB. Uma Ilha pode ter mais de uma barra, cada uma com as suas três Zonas.
_Avoid_: ilha dinâmica, pílula, barra de status

**Widget**:
Uma peça da Ilha ou da Barra de Tarefas que mostra uma informação e, às vezes, age ao clique ou à roda do mouse, como as Áreas de Trabalho, o volume e o relógio.
_Avoid_: módulo, applet, plugin

**Capa**:
A imagem da música que o Widget de mídia mostra: a que o tocador anuncia como arquivo da máquina ou como endereço `https`. O endereço é baixado pelo Koema Shell com os cuidados da Loja (só `https`, nunca a rede de casa nem a própria máquina, limite de tamanho e de tempo, só imagem), ligado de fábrica, com um interruptor nas Configurações; desligado, nada é pedido (ADR 0018).

**Letra**:
O texto da música que toca. Dois interruptores, ambos desligados de fábrica: "Mostrar a letra da música" mostra a que o tocador anuncia, a linha cantada na Ilha e a inteira no Painel de mídia, e sozinho nunca vai à rede; "Buscar na internet as que faltam", dentro do primeiro, pergunta ao serviço de letras só o título, o artista e a duração, e só da música cujo tocador não anunciou letra (ADR 0018).

**Barra da Ilha**:
Cada uma das barras de uma Ilha: tem nome, largura (a dos Widgets ou a do monitor), os monitores em que aparece e as três Zonas. É o `[[bar]]` do `island.toml`.
_Avoid_: ilha (a Ilha é o conjunto das barras), pílula

**Galeria de Widgets**:
A lista de todos os tipos de Widget na página Ilha do Painel de Configurações, sob a prévia da Ilha (onde um Widget se arrasta para outra ordem ou Zona; a prévia rola sozinha quando o Widget chega perto da borda do quadro), cada um com ícone, nome, uma linha sobre o que faz e o interruptor que o põe na Barra da Ilha ou tira dela; os que somem quando não há o que mostrar dizem isso, e os que têm opção própria têm uma engrenagem.
_Avoid_: loja, catálogo, bandeja

**Teclado na Ilha**:
O caminho de quem não usa o mouse até os Widgets da Ilha: o atalho `focus_island` (Mod + Shift + B) leva o teclado à Ilha do monitor da janela ativa; Tab e as setas andam pelos Widgets, de uma barra à seguinte; Enter ou Espaço fazem o clique; Esc fecha o Painel aberto e volta ao Widget, e Esc de novo devolve o teclado à janela de antes. É o irmão do atalho `focus_taskbar` (Mod + B) da Barra de Tarefas.
_Avoid_: foco da Ilha, navegação por teclado da barra de status

**Anel do teclado**:
O contorno de 2 px, na cor de destaque do Tema, que mostra qual item tem o teclado (`:focus-visible`), na Barra de Tarefas, na Ilha, nos Painéis e nos programas que seguem as configurações de acessibilidade do Koema Shell; fica onde o teclado está, sem sumir com o tempo, até um clique do ponteiro. Em inglês, keyboard ring.
_Avoid_: foco visível, contorno de foco, halo

**Zona**:
Cada uma das três partes de uma barra da Ilha ou da Barra de Tarefas (esquerda, centro e direita), onde os Widgets ficam em ordem.
_Avoid_: seção, área, slot

**Painel**:
Uma superfície do Koema Shell que abre sobre a tela a partir da Barra de Tarefas ou da Ilha e fecha ao perder o foco, como o Menu Iniciar e o calendário. Um Widget da Ilha pode abrir o Painel dele (o Painel do Widget de bateria, o do volume, o da rede, o do Bluetooth, o da mídia, o das notificações, o do clima, onde também se escolhe a cidade); o Painel do calendário é um só, aberto pelo relógio da Barra de Tarefas e pelo Widget da Ilha.
_Avoid_: popup, flyout, menu

**Menu Iniciar**:
O Painel aberto pelo botão com o símbolo do Koema na Barra de Tarefas, ou pelo teclado (Super tocado sozinho; Alt + S no Modo janela), no meio do monitor (à esquerda, com os itens da Barra alinhados à esquerda), a 12 px da Barra. De cima para baixo: a busca; os Aplicativos fixados no Menu Iniciar, em grade; todos os aplicativos, por letra; e o rodapé, com o usuário (que abre a página Usuários do Painel de Configurações) e os cinco botões do Menu de energia (bloquear, suspender, reiniciar, desligar e sair). Digitar troca a grade e a lista pelos resultados.
_Avoid_: lançador, launcher

**Painel de Configurações**:
O aplicativo único de configurações do KoemaOS: ajusta o Koema Shell, as janelas, a aparência e os dispositivos do Koema Comp, e também o sistema (rede, som, usuários e afins). As páginas ficam na barra lateral em cinco Categorias (Personalização, Janelas, Dispositivos, Rede e Sistema); cada página tem o título, uma linha do que ela serve e, em Grupos, as opções, com o controle à direita de cada uma. A busca no alto da lateral acha cada linha pelo nome, sem acento nem caixa, mostra a página e o Grupo dela ("Aparência › Texto"), com o pedaço da descrição que casou numa terceira linha quando só a descrição achou a opção, agrupa os resultados por página (o nome da página sobre os resultados dela) e leva até ela: a página abre rolada, a linha pisca uma vez e o teclado vai para o controle (numa linha esmaecida, para o "Ir até lá" que a destrava ou, sem ele, para a própria linha). Enquanto os resultados aparecem, a barra lateral não marca página nenhuma.
_Avoid_: Configurações do Sistema, control panel

**Grupo**:
Um título e um cartão cujas linhas são as opções de uma página do Painel de Configurações, separadas por um fio; cada linha tem o ícone, o nome, uma frase do que a opção muda para quem usa e o controle à direita. O botão de voltar ao padrão fica ao lado do nome da linha. Em inglês, option group; em espanhol, grupo de opciones. Não é a Categoria da lateral, nem a Zona da Ilha, nem a seção `[tabela]` de um arquivo TOML (que o manual chama de seção).
_Avoid_: seção, cartão-grupo, bloco

**Categoria**:
Cada um dos cinco títulos da barra lateral do Painel de Configurações, com as páginas dele embaixo. Em inglês, category; em espanhol, categoría. O campo `group` de `Page`, no código, é o dela.
_Avoid_: grupo, seção

**Barra de Tarefas**:
A superfície do Koema Shell que lista e lança aplicativos, no estilo do Windows 11: o botão do Menu Iniciar e os Ícones de aplicativo ao centro, a Bandeja e o relógio à direita. Uma por monitor, mostrando só as janelas da Área de Trabalho visível nele.
_Avoid_: dock, painel

**Ícone de aplicativo**:
O botão da Barra de Tarefas de um aplicativo, fixado ou aberto, que junta todas as janelas dele naquele monitor. O clique ativa, minimiza ou passa à janela seguinte; num fixado sem janela, lança o aplicativo. O ícone fica no meio de um alvo de clique quadrado, que realça ao passar o mouse. Quando uma janela do aplicativo pede atenção sem receber o foco, o ícone acende na cor de aviso até a janela ganhar o foco.
_Avoid_: botão de tarefa, task button

**Marcador de aplicativo aberto**:
A marca pequena e arredondada embaixo do Ícone de aplicativo que tem janela aberta naquele monitor, junto à borda de baixo da Barra de Tarefas. Curta e na cor do texto secundário com o aplicativo atrás das outras janelas; mais larga e na cor de destaque com o aplicativo em foco; um pouco mais larga com várias janelas. Um aplicativo fixado sem janela não tem marcador.
_Avoid_: pílula, indicador, ponto

**Prévia de janela**:
A caixa que aparece acima de um Ícone de aplicativo com o ponteiro parado nele: uma imagem viva de cada janela do aplicativo naquele monitor, com o título. Um clique numa delas traz a janela, e o X dela a fecha. As imagens vêm do Koema Comp pelo Protocolo Koema e só são pedidas com a prévia aberta.
_Avoid_: thumbnail, miniatura (é a imagem dentro da prévia), peek

**Alternador de Áreas de Trabalho**:
Os botões numerados da Barra de Tarefas, depois do botão do Menu Iniciar, um para cada Área de Trabalho do monitor: o clique mostra a Área, e a roda do mouse passa à vizinha sem dar a volta. O número da Área à vista leva a linha de 1 px do aplicativo em foco, e o de uma Área que não está à vista acende na cor de aviso enquanto uma janela dela pede atenção (a Área à vista mostra o pedido no Ícone de aplicativo).
_Avoid_: pager, workspace switcher

**Dica**:
A caixa pequena com o nome ou o resumo de um item (um Ícone de aplicativo, o relógio, um Widget), que aparece depois de meio segundo com o ponteiro parado nele. É um `tooltip` do GTK, e o Tema a desenha pela regra `tooltip`; a da faixa de mostrar a área de trabalho é o popover `.taskbar-hint`, que tem o mesmo desenho.
_Avoid_: tooltip, balão

**Mostrar a área de trabalho**:
A ação do Koema Comp que minimiza todas as janelas à vista num monitor e, pedida de novo sem nada ter mudado, as devolve como estavam. Pedida pela faixa no canto da Barra de Tarefas (que só aparece com o ponteiro ou o teclado nela), por atalho ou pelo Canal de consultas. Aqui "área de trabalho" é o fundo da tela, não uma Área de Trabalho.
_Avoid_: show desktop, espiar


**Aplicativo fixado**:
Um aplicativo que fica à mão mesmo fechado, em dois lugares com listas separadas: na Barra de Tarefas, como Ícone de aplicativo, e na grade do Menu Iniciar. Cada lista é guardada, na ordem em que aparece, em `~/.config/koema/pinned.toml` (a da Barra em `apps`, a do Menu em `start_apps`); sem a chave vale o padrão, e um aplicativo do padrão que não está instalado não aparece. O padrão da Barra é o navegador, os arquivos, um terminal e a Loja; o do Menu soma o editor de texto e o Painel de Configurações. Fixar e desafixar são feitos pelo menu do botão direito do Ícone de aplicativo ou de um aplicativo do Menu Iniciar (que oferece os dois lugares: "Fixar na Barra de Tarefas" e "Fixar no Menu Iniciar").
_Avoid_: favorito, pinned, atalho

**Arquivo de aplicativo**:
O arquivo do padrão freedesktop que um aplicativo instala no sistema, com nome, ícone, palavras-chave e comando; é por ele que uma janela é ligada a um aplicativo e que um aplicativo é fixado.
_Avoid_: `.desktop`, desktop entry, lançador

**Arranjo**:
A posição, a resolução, a taxa de atualização, a escala e o estado (ligado ou desligado) de cada monitor, guardados no `koema-comp.toml` por conjunto de monitores, identificado pelo fabricante, modelo e número de série de cada um (na falta deles, pelo conector). Sem entrada para o conjunto ligado, o Koema Comp arruma os monitores sozinho.
_Avoid_: layout de monitores, disposição

**Bandeja**:
A parte da Barra de Tarefas, à esquerda do relógio, com os ícones dos aplicativos em segundo plano (StatusNotifierItem) e os menus deles, na ordem do `Id` que cada aplicativo dá ao ícone.
_Avoid_: system tray, área de notificação

**Minimizar**:
Tirar uma janela da tela sem fechá-la. A janela minimizada continua na sua Área de Trabalho e no seu monitor, e volta com o lugar, o tamanho e o estado de antes.
_Avoid_: esconder, iconificar

**Gênio**:
A animação opcional de Minimizar em que a imagem da janela afunila até o ícone dela na Barra de Tarefas: os lados se curvam em direção ao ícone, a parte de baixo desce até ele e a de cima escorrega pelo funil até sumir dentro dele; restaurar faz o mesmo caminho de volta. É escolhida em `[animations] minimize`; o padrão é a janela encolher, e no nível de qualidade baixo o Gênio também vira encolhimento.
_Avoid_: genie, lâmpada mágica

**Área de Trabalho**:
Um conjunto de janelas de um monitor, exibido um de cada vez nele, que guarda o próprio Modo de Janelas. Cada monitor tem a própria lista e troca de forma independente.
_Avoid_: workspace, desktop virtual

**Modo de Janelas**:
A forma como uma Área de Trabalho posiciona as janelas: Flutuante (o padrão) ou Tiling.

**Flutuante**:
O Modo de Janelas em que o usuário posiciona e dimensiona cada janela livremente.

**Tiling**:
O Modo de Janelas em que o Koema Comp posiciona as janelas segundo um layout, sem sobreposição, com comportamento equivalente ao do Komorebi.
_Avoid_: mosaico, ladrilhamento

**Layout**:
A regra com que uma Área de Trabalho em Tiling reparte a área livre em pedaços, um para cada janela da sua lista, na ordem dela: BSP, Colunas, Linhas, Pilha vertical, Pilha horizontal, Pilha para ultrawide, Grade ou um Layout personalizado. Cada Área guarda o seu layout e, para cada layout, os seus ajustes de tamanho. Não é o layout do teclado.
_Avoid_: arranjo (que é o dos monitores), disposição, modo

**Layout personalizado**:
Um layout descrito pelo usuário num arquivo da pasta `layouts/`, ao lado do `koema-comp.toml`, e com o nome do arquivo: colunas da esquerda para a direita, que as janelas da lista preenchem em ordem; exatamente uma coluna principal, de uma janela e da largura que o arquivo diz, colunas do meio com um número fixo de janelas uma em cima da outra, e por último a coluna que recebe todas as que sobram. Vem depois dos sete layouts embutidos na volta dos layouts, e só a Divisa da coluna principal se ajusta. A primeira janela da lista vai para a primeira coluna, que pode não ser a principal.
_Avoid_: custom layout, layout do usuário, layout em arquivo

**Janela principal**:
A primeira da lista de janelas de uma Área de Trabalho em Tiling, posta pelo layout no primeiro pedaço (a metade da esquerda no BSP, o meio na Pilha para ultrawide). Ao ligar o Tiling, é a janela da frente.
_Avoid_: master, janela mestre

**Pedaço**:
O retângulo que o layout reserva a uma janela da lista. A janela fica dentro dele, sem a metade do espaço entre janelas e sem a borda, com a barra de título do Koema Comp contando dentro; a que não aceita esse tamanho fica no meio do pedaço, se menor, ou cortada na borda dele, se maior.
_Avoid_: tile, ladrilho, célula

**Divisa**:
A linha entre dois pedaços vizinhos de um layout (ou entre dois monitores vizinhos). A de um layout anda ao arrastar o espaço entre as duas janelas, ao arrastar dentro de uma delas com o modificador e o botão direito, ou pelos atalhos de aumentar e diminuir; o ajuste fica na posição da lista, não na janela. A Grade e o monóculo não têm divisa.
_Avoid_: divisão, separador, splitter

**Monóculo**:
O estado de uma Área de Trabalho em Tiling em que só a janela em foco do layout aparece, na área inteira menos a margem, com a borda de monóculo; as outras do layout ficam escondidas, e as flutuantes continuam à vista. Os atalhos de foco passam o monóculo à vizinha, e uma janela nova que entra no layout o acaba.
_Avoid_: monocle, maximizar, tela cheia

**Pilha**:
Duas janelas ou mais no mesmo pedaço do layout de uma Área de Trabalho em Tiling, uma só à vista: as outras não são desenhadas nem recebem cliques, e têm o tamanho do pedaço. Ocupa uma posição da lista; uma pilha de uma janela só é uma janela comum. Com duas janelas ou mais no pedaço, mostra a Barra de abas. Não é a Pilha vertical, a Pilha horizontal nem a Pilha para ultrawide, que são layouts.
_Avoid_: stack, grupo, abas

**Barra de abas**:
A barra que uma Pilha com duas janelas ou mais no pedaço mostra no lugar da barra de título da janela à vista, com a mesma altura e os mesmos três botões, que valem para a janela mostrada: uma aba por janela, na ordem da Pilha, com o título dela, e a da janela mostrada destacada. Clicar numa aba mostra a janela dela; a roda do mouse sobre a barra percorre a Pilha. Uma janela de moldura própria também a tem, acima dela. Fica no alto do pedaço, com a largura dele, mesmo quando a janela mostrada é menor.
_Avoid_: stackbar, tabbar, barra da pilha

**Janela flutuante**:
Numa Área de Trabalho em Tiling, uma janela fora do layout, que o usuário move e redimensiona livremente e que fica sempre na frente das do layout: as que abrem assim sozinhas (com janela-mãe, de tamanho fixo, X11 de diálogo e afins) e as tiradas do layout pelo atalho de alternar flutuante. Numa Área Flutuante, todas as janelas são.
_Avoid_: janela solta, fora do tiling

**Regra de janela**:
Uma entrada de `[[tiling.rules]]` no `koema-comp.toml` que diz o que fazer com as janelas de um aplicativo quando abrem: flutuar fora do layout, ser ignorada pelo Tiling (flutua sempre, sem a borda) ou abrir numa Área de Trabalho de número dado. Casa pelo identificador do aplicativo ou pelo título, e vale a primeira que casa; uma regra mudada depois não mexe na janela já aberta.
_Avoid_: window rule, exceção

**Foco segue o mouse**:
A opção do Tiling em que a janela sob o ponteiro ganha o foco do teclado quando o usuário move o mouse, sem clique e sem vir para a frente. Só o movimento da mão conta: uma janela que aparece sob o ponteiro parado não ganha o foco.
_Avoid_: focus follows mouse, sloppy focus

**Mouse segue o foco**:
A opção do Tiling em que o ponteiro vai para o meio da janela em foco quando o foco muda por um atalho ou por um comando do Canal de consultas, ou quando essa janela muda de lugar, se o ponteiro não está nela. Um clique nunca leva o ponteiro, e no Modo janela a opção não faz nada.
_Avoid_: mouse follows focus, warp

**Canal de consultas**:
O socket que o Koema Comp abre na pasta de execução do usuário, com o caminho em `KOEMA_COMP_SOCKET`, pelo qual qualquer programa do usuário faz consultas (as janelas, as Áreas de Trabalho), manda comandos (os mesmos dos atalhos, e alguns com argumento) e assina o fluxo de eventos, uma linha de JSON por pedido e por resposta. Um aplicativo em sandbox não o alcança. Não é o Protocolo Koema, que é Wayland e só o Koema Shell usa.
_Avoid_: IPC, API, socket de controle

**koemactl**:
O programa de linha de comando que manda um pedido ao Canal de consultas e imprime a resposta: `koemactl toggle-tiling`, `koemactl windows`, `koemactl subscribe`. É a forma de um script ou de um atalho próprio agir sobre o Koema Comp.
_Avoid_: cliente, CLI do Koema Comp

**Faixa de erros**:
A faixa que o Koema Shell mostra logo acima da Barra de Tarefas enquanto um arquivo de configuração ou um Tema tem erro: uma linha por erro, com o arquivo, a linha, o motivo e um botão que abre o arquivo. Também diz, numa linha sem arquivo, quando outro programa responde pelas Notificações. Pode ser dispensada. Não é uma Notificação nem um Aviso.
_Avoid_: banner

**Notificação**:
O que um aplicativo manda ao Koema Shell para o usuário ver: um título, um texto, uma imagem, uma urgência e, às vezes, botões. Existe desde que chega até o usuário dispensá-la ou o aplicativo fechá-la.
_Avoid_: alerta, mensagem

**Aviso**:
O cartão de uma Notificação na tela. Com a Ilha no monitor, pende dela como uma aba (nasce do Widget de notificações, ou do meio da barra, e volta para dentro ao sair, com a Regra de movimento dos Painéis dos Widgets); sem a Ilha, fica embaixo à direita, acima da Barra de Tarefas. Um Painel de Widget da Ilha aberto recolhe os Avisos do monitor e segura o prazo deles. Não recebe o teclado e some sozinho; a Notificação dele continua no Histórico de notificações.
_Avoid_: banner, toast, popup, balão

**Lembrete**:
O aviso que um evento do calendário pode ter, com a antecedência escolhida no campo "Avisar" do evento (na hora, 5, 15 ou 30 minutos, 1 hora ou 1 dia antes). Na hora marcada o Koema Shell manda uma Notificação com o título e o horário do evento, que aparece como Aviso, fica na tela até ser dispensado e passa pelo Não perturbe; clicar nela abre o Painel do calendário no dia do evento. Cada Lembrete avisa uma vez. Os `VALARM` de um arquivo `.ics` importado são Lembretes. Não é o alarme do código (`Alarm`), o relógio que acorda o Koema Shell na hora do próximo Lembrete.
_Avoid_: alerta, notificação do calendário

**Indicador de teclas**:
O que o Koema Shell mostra embaixo no centro do monitor onde o usuário está quando ele aperta uma tecla de volume, microfone ou brilho: o ícone, o valor e uma barra. Não pega cliques nem o teclado e some sozinho; não é uma Notificação nem um Aviso, então nunca entra no Histórico de notificações.
_Avoid_: OSD, aviso de volume

**Indicador do Tiling**:
O que o Koema Shell mostra embaixo no centro do monitor da Área de Trabalho em foco quando o Tiling liga, desliga ou muda de Layout, por qualquer caminho (o atalho, o interruptor do Painel de Configurações, o Widget da Ilha): o ícone do Layout e "Tiling ligado: Colunas". Dá retorno mesmo com uma janela só, em que ligar o Tiling não muda nada à vista. Não pega cliques nem o teclado e some sozinho; não é uma Notificação nem um Aviso, então nunca entra no Histórico de notificações.
_Avoid_: aviso do Tiling, toast, OSD

**Indicador do Caps Lock**:
O que o Koema Shell mostra, saindo de baixo da Ilha (embaixo no centro do monitor, se ele não tem Ilha), quando o Caps Lock liga ou desliga: o ícone do teclado e "Caps Lock ligado" ou "Caps Lock desligado". Quem diz é o estado do modificador no mapa de teclas, não a tecla; ao abrir o Shell com a trava já ligada, nada é dito. Não aparece com uma janela em tela cheia na frente nem com a sessão bloqueada, e o que mudou ali não é dito depois. Não pega cliques nem o teclado e some sozinho; não é uma Notificação nem um Aviso, então nunca entra no Histórico de notificações.
_Avoid_: aviso do Caps Lock, toast, OSD

**Histórico de notificações**:
A lista das Notificações que existem, da mais nova para a mais velha, no Painel do calendário e no Painel do Widget de notificações: é a mesma lista, desenhada pela mesma peça. Uma Notificação entra nele assim que chega, a não ser que o aplicativo a marque como passageira. Fica só na memória.
_Avoid_: central de notificações, caixa de entrada

**Não perturbe**:
O estado em que as Notificações chegam sem Aviso e vão direto para o Histórico de notificações. A urgente e o Lembrete aparecem mesmo assim. Uma janela em tela cheia na frente faz o mesmo no monitor dela.
_Avoid_: modo silencioso, foco

**Ajustes rápidos**:
O Painel com o que se muda com frequência: Wi-Fi, Bluetooth, volume e brilho, e, no pé, o Menu de energia. É um só, aberto por um botão na Barra de Tarefas ou pelo Widget `quick_settings` da Ilha. A linha de Wi-Fi e a de Bluetooth dele são também o corpo do Painel do Widget de rede e do de Bluetooth.
_Avoid_: central de controle, painel de controle, quick settings

**Menu de energia**:
A linha de botões no pé dos Ajustes rápidos e no rodapé do Menu Iniciar (nele, só o ícone): Bloquear, Suspender, Reiniciar, Desligar e Sair. Bloquear e Suspender agem no clique; os outros perguntam antes. Bloquear e Sair são pedidos ao Koema Comp (Bloquear traz a Tela de bloqueio; Sair encerra o Koema Comp); os outros três são pedidos ao sistema.
_Avoid_: menu de sessão, power menu, logout

**Tela de bloqueio**:
O programa que pede a senha para devolver a sessão: o `koema-lock`, do Koema, que o Koema Comp inicia ao bloquear e que desenha uma superfície por monitor. Só o `koema-lock` que o Koema Comp iniciou pode bloquear a sessão.
_Avoid_: locker, lock screen, protetor de tela

**Sessão bloqueada**:
O estado do Koema Comp desde o pedido de uma Tela de bloqueio até o desbloqueio por ela: só as superfícies dela aparecem e recebem teclado e ponteiro, sobre preto. Continua bloqueada se a Tela de bloqueio morrer; só então outra pode assumir.
_Avoid_: trancada, travada, locked

**Tema**:
Um arquivo CSS do GTK4 que define a aparência da Barra de Tarefas, da Ilha, dos Painéis e da faixa de erros de configuração, e declara os Efeitos de Fundo de cada elemento pelas propriedades de prefixo `-koema-`. Também declara se é claro ou escuro (`-koema-color-scheme`), e é o único controle disso: a Moldura, o Painel de Configurações, a Plumagem e os aplicativos que seguem a preferência do sistema vão com ele. O CSS dele não estiliza a Moldura nem o Painel de Configurações, menos a prévia da Ilha na página Ilha dele, que segue o Tema em vigor.
_Avoid_: estilo, skin

**Tema embutido**:
Um Tema que vem dentro do Koema Shell: o Koema Escuro (o exemplo comentado de onde um autor parte) e o Koema Claro. Sem um Tema escolhido, vale o Koema Escuro. Cada um diz se é escuro ou claro; um Tema de fora que não diz nada é escuro.

**Efeito de Fundo**:
Um efeito que o Koema Comp aplica ao que está atrás de uma superfície, a pedido dela: Desfoque ou Vidro Líquido.

**Desfoque**:
O Efeito de Fundo que borra o que está atrás de uma superfície, com força e raio dos cantos definidos por superfície; no Koema Shell, declarados no Tema, por elemento.
_Avoid_: blur, acrílico

**Tom do Desfoque**:
A luminosidade e a saturação do fundo borrado, mudadas pelo Koema Comp antes de a tinta do Tema ser desenhada por cima: a luminosidade vai, em parte, até um alvo, guardando o matiz, e a saturação é multiplicada por um fator. Serve para a superfície escura ficar escura (e a clara, clara) sobre qualquer papel de parede. É declarado no Tema, por elemento, e sem declarar nada o Desfoque fica como é.
_Avoid_: brilho, correção de cor

**Vidro Líquido**:
O Efeito de Fundo que combina Desfoque, tonalidade, refração do fundo junto às bordas, brilho de borda e sombra, sob uma direção de luz única para a tela.
_Avoid_: liquid glass, vidro fosco

**Brilho de borda**:
A faixa clara, para dentro da borda do Vidro Líquido, que acende os lados virados para a luz e some nos outros; um lado encostado na borda do monitor fica sem ele. A sombra cai do lado oposto.
_Avoid_: rim, specular, reflexo

**Nível de qualidade**:
Quanto os Efeitos de Fundo custam à placa: alto, médio (o Desfoque com menos passos) ou baixo (o Desfoque mais leve, o Vidro Líquido sem refração, mas com o brilho de borda e a sombra de sempre, um elemento barato de mesmo formato, e o Gênio trocado pelo encolhimento). Escolhido em `[effects] quality`; no automático, o Koema Comp decide pelo nome de quem desenha, baixo no desenho por software e alto numa placa de vídeo.
_Avoid_: preset, perfil de desempenho

**Regra de movimento**:
Os poucos tempos e curvas, com nome, que toda animação do Koema Shell e do Koema Comp usa: os da identidade visual (83, 167, 250 e 333 ms, sem passar do alvo), mais um quique leve só quando um Painel ou um Aviso nasce de um Widget da Ilha.
_Avoid_: easing, motion system

**Nível das animações**:
O quanto das animações acontece, escolhido na página Animações (`[motion] level` do `appearance.toml`): todas (a Regra de movimento inteira, com o quique do Painel da Ilha), reduzidas (a mesma, sem o quique) ou nenhuma (cada mudança aparece de uma vez). Vale no Koema Comp, no Koema Shell e no Painel de Configurações; com "Menos movimento" (Acessibilidade) ligado, vale o mais restrito dos dois. A velocidade (`[motion] speed`) é a outra metade do controle.
_Avoid_: modo de animação, perfil de movimento

**Alvo da animação**:
O retângulo na tela de onde uma animação parte ou aonde ela chega: o ícone da janela na Barra de Tarefas ao Minimizar, o botão que abre um Painel, o ícone ou a linha do Menu Iniciar que lançou um aplicativo. Só vale quando está no monitor da janela ou do Painel; sem ele, a animação é no lugar.
_Avoid_: origem, âncora

**Protocolo Koema**:
O protocolo Wayland próprio do Koema Comp para pedir Efeitos de Fundo, informar os alvos das animações que não têm janela (o botão que abre um Painel, o ícone clicado para lançar um aplicativo; o do ícone de uma janela aberta vai pela lista de janelas padrão) e contar ao Koema Shell o que os protocolos padrão não contam, como a Área de Trabalho de cada janela, o pedido de abrir o Menu Iniciar pelo teclado, o pedido de levar o teclado à Barra de Tarefas ou à Ilha, a janela que pede atenção sem receber o foco, os layouts do teclado, a série de cada monitor e o estado do Tiling de cada Área e de cada janela (o Modo de Janelas, o layout, o monóculo, a Pilha), que os Widgets da Ilha e o Painel de Configurações mostram e mudam. No início só o Koema Shell pode usá-lo.

**Captura de tela**:
A imagem da tela que o Koema Comp tira sozinho. Print abre a Barra de captura, em que o usuário escolhe uma área que arrasta com o mouse, o monitor inteiro ou uma janela (sem a Barra de captura, por falta de Koema Shell, Print tira o monitor do ponteiro inteiro de uma vez); Shift+Print (uma área que ele arrasta com o mouse) e Alt+Print (a janela ativa, com a moldura) tiram direto. Vai para a pasta Imagens, na subpasta `Capturas de tela`, e para a área de transferência como `image/png`, e o Koema Shell avisa "Captura salva"; o clique no aviso abre a imagem. Não leva o ponteiro, sai em pixels reais (a escala do monitor não encolhe a imagem) e não existe com a sessão bloqueada. Nenhum aplicativo tira capturas por conta própria: só o `xdg-desktop-portal-wlr` vê os protocolos de captura (ver Tela compartilhada).
_Avoid_: screenshot, print, printscreen

**Barra de captura**:
A barra que aparece quando o usuário aperta Print, para ele escolher o que capturar (uma Área, a Tela inteira ou uma Janela) e como: Foto, que dá uma Captura de tela, ou Vídeo, que começa uma Gravação de tela, com a escolha do som (o do computador e o microfone) e de 30 ou 60 quadros por segundo. Abre sempre em Área e Foto, sem lembrar a escolha anterior, e Esc a fecha sem capturar nada. Shift+Print e Alt+Print capturam direto, sem ela.
_Avoid_: ferramenta de print, ferramenta de recorte, snipping

**Gravação de tela**:
O vídeo de uma área ou de um monitor inteiro que o Koema Comp grava sozinho, com o ponteiro, o som do computador e, se o usuário ligar, o microfone. Vai para a pasta Vídeos, na subpasta `Gravações de tela`, e o Koema Shell avisa "Gravação salva"; o clique no aviso abre o vídeo. Enquanto dura, a Barra de Tarefas mostra um sinal com o tempo, e um contorno marca a área sem entrar no vídeo. Para pelo sinal, pela tecla Print, quando a sessão é bloqueada e quando o disco está quase cheio. Não é a Tela compartilhada: nenhum aplicativo recebe a imagem.
_Avoid_: screencast, gravador de tela, captura de vídeo

**Alternador de janelas**:
A caixa que aparece no centro do monitor do usuário com o Alt+Tab: uma entrada para cada janela de todas as Áreas de Trabalho (a imagem, o ícone do aplicativo e o título), as da Área atual primeiro e, em cada grupo, a usada há menos tempo por último. O Koema Comp cuida do teclado e da escolha; o Koema Shell só desenha. Soltar o modificador traz a janela escolhida; Esc cancela.
_Avoid_: Alt+Tab (é a tecla), seletor de janelas, task switcher

**Ociosidade**:
O tempo sem tecla, botão nem movimento, que o Koema Comp conta sozinho. Passado `lock_after` de `[idle]`, a sessão bloqueia e a tela apaga; na bateria, passado `suspend_on_battery_after`, o computador suspende. Um aplicativo que pede a tela ligada segura a contagem.
_Avoid_: screensaver, protetor de tela, idle

**Luz noturna**:
O tom mais quente da tela à noite, de `[night_light]` no `koema-comp.toml` e da página Luz noturna do Painel: desligada, ligada ou agendada (entra e sai aos poucos entre duas horas); o Painel do Widget de brilho da Ilha troca esses três modos sem a página. Não aparece nas Capturas de tela nem na Tela compartilhada.
_Avoid_: night light, filtro de luz azul

**Rotação**:
O quanto a imagem de um monitor é girada, no sentido horário: 0, 90, 180 ou 270 graus (`rotation` do arranjo; "Rotação" na página Monitores).
_Avoid_: orientação, retrato

**Espelho**:
Um monitor que mostra a imagem de outro (`mirror` do arranjo; "Espelhar" na página Monitores), sem Áreas de Trabalho, barra, escala nem lugar próprios. O monitor de que ele mostra a imagem é a origem.
_Avoid_: clonar, duplicar a tela

**Tela compartilhada**:
A imagem de um monitor inteiro, ou de uma janela só, dada a um navegador ou aplicativo de reunião pelo portal (`xdg-desktop-portal-wlr`), depois de o usuário escolhê-la na janela "Compartilhar a tela", onde também escolhe 30 ou 60 quadros por segundo (30 de início). A janela vai com a Moldura, sem a sombra, mesmo coberta, minimizada ou em outra Área de Trabalho (o aplicativo vê a última imagem dela); a Barra de Tarefas, a Ilha, os Painéis e os Avisos não são janelas e nunca entram na lista. A Barra de Tarefas mostra um sinal enquanto dura; no monitor em que um Widget de privacidade está à vista, é ele que diz, e o sinal sai da Barra.
_Avoid_: screencast, transmissão

**Widget de privacidade**:
O Widget da Ilha que diz quais aplicativos usam o microfone e a câmera e se a tela está sendo capturada: um ícone para cada coisa em uso (cada uma com o desenho e a cor dela), que some da Ilha enquanto nada está em uso. O Painel dele dá o nome e o ícone de cada aplicativo, pela mesma regra do Painel do volume, e diz o que não vê: só vê o que passa pelo PipeWire, então um aplicativo que abre a câmera direto no aparelho ou o microfone direto na placa de som não aparece, e a tela aparece sem o nome de quem a recebe. Não corta nada, não é um Aviso e não entra no Histórico de notificações. Um medidor de nível ou um gravador do som de uma saída não conta como um aplicativo usando o microfone.
_Avoid_: indicador de privacidade, alerta de câmera

**Alto contraste**:
O modo de `high_contrast` em `[accessibility]`: texto com contraste alto, bordas visíveis e nada de vidro nem desfoque atrás do texto. Um Tema que é um arquivo do usuário não muda.
_Avoid_: tema de alto contraste

**Leitor de tela**:
O Orca, ligado e desligado pela chave `screen_reader` de `[accessibility]` ou pelo atalho Super+Alt+S, na sessão, na tela de login e na de bloqueio.
_Avoid_: screen reader

**Aplicativo padrão**:
O aplicativo que abre cada tipo de coisa (navegador, e-mail, arquivos, texto, imagens...), escolhido na página Aplicativos padrão do Painel e gravado no `mimeapps.list` do usuário.
_Avoid_: aplicativo preferido, default app

**Loja**:
O aplicativo do KoemaOS para procurar, instalar e remover aplicativos, de todas as Fontes; por extenso, Loja do KoemaOS. Não atualiza nada: isso é da página Atualizações do Painel de Configurações.
_Avoid_: gerenciador de pacotes, central de programas, Galeria (é a de Widgets), instalador (é o do sistema)

**Fonte**:
De onde a Loja instala: repositórios, Flatpak, AppImage e AUR. Os repositórios estão sempre ligados; as outras três vêm desligadas e são ligadas nas configurações da Loja. Quando puder se confundir com a letra do texto, "Fonte da Loja".
_Avoid_: repositório (é uma das Fontes), canal, origem

**Origem**:
O projeto no GitHub, no GitLab ou no Codeberg de onde saem as versões novas de um AppImage. Um AppImage sem Origem instala, mas não se atualiza.
_Avoid_: Fonte, link

**Fila**:
Os pedidos da Loja em andamento ou à espera (instalar, remover), cada um com o seu progresso; continua com a janela fechada.
_Avoid_: transações, downloads

**Destaques**:
Os aplicativos que o KoemaOS escolhe para o Início da Loja.
_Avoid_: recomendados, populares (os "mais baixados" são outra lista)

**Extensão da Loja**:
A extensão para o Firefox e os navegadores de base Chromium que segura o download de um AppImage e passa o link à Loja.
_Avoid_: plugin, complemento

**Controle parental**:
O que um administrador limita em cada conta, na página Usuários do Painel de Configurações: a idade dos aplicativos, poder instalar ou não, e os aplicativos bloqueados.
_Avoid_: restrições, modo infantil

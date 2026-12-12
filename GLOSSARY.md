# KoemaWM + Koema Shell

O ambiente gráfico próprio do KoemaOS: o compositor Wayland e o conjunto de superfícies de área de trabalho que rodam sobre ele.

## Language

**KoemaOS**:
A distribuição Linux de base Arch Linux para a qual este ambiente gráfico é feito, tratada no masculino ("o KoemaOS"), instalada por uma imagem (ISO) com o instalador do Koema. O nome do sistema, no `os-release` e na imagem (`koemaos-AAAA.MM.DD-x86_64.iso`), é KoemaOS (`ID=koemaos`, `ID_LIKE=arch`); "baseado no Arch Linux" diz de onde ele vem, mas o nome Arch não é dado ao sistema.

**Biá**:
A mascote do KoemaOS: um sabiá fêmea, tratada no feminino ("a Biá"). Na Barra de Tarefas, o botão do Menu Iniciar leva o símbolo do Koema e é o primeiro dos ícones ("começando pela Biá"). O símbolo vem com o Koema Shell, um para o Koema Escuro e outro para o Koema Claro; um Tema pode trocá-lo.

**koemaWM**:
O compositor Wayland do KoemaOS: junta as janelas na tela, recebe a entrada, gerencia janelas e monitores e aplica os Efeitos de Fundo.
_Avoid_: gerenciador de janelas, KWin

**Koema Shell**:
O conjunto de superfícies de área de trabalho do KoemaOS (Ilha, Barra de Tarefas e Painéis), que roda como cliente do koemaWM, fora do processo dele.
_Avoid_: o Koema Shell antigo feito para o Plasma, que é outro projeto e não é reaproveitado

**Modo janela**:
O koemaWM rodando como uma janela dentro de outra sessão gráfica, como o Plasma; é o ambiente de desenvolvimento do dia a dia.
_Avoid_: modo aninhado, nested, winit

**Sessão real**:
O koemaWM rodando direto sobre a placa de vídeo e os dispositivos de entrada, iniciado a partir de um TTY.
_Avoid_: modo TTY, modo DRM

**Moldura**:
O que o koemaWM desenha em volta de uma janela: a barra de título com os botões, os cantos arredondados, a sombra e a borda. Janelas que desenham a própria moldura ficam sem a do koemaWM, a não ser no layout de uma Área de Trabalho em Tiling, onde o koemaWM pede que usem a dele.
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

**Zona**:
Cada uma das três partes de uma barra da Ilha ou da Barra de Tarefas (esquerda, centro e direita), onde os Widgets ficam em ordem.
_Avoid_: seção, área, slot

**Painel**:
Uma superfície do Koema Shell que abre sobre a tela a partir da Barra de Tarefas ou da Ilha e fecha ao perder o foco, como o Menu Iniciar e o calendário.
_Avoid_: popup, flyout, menu

**Menu Iniciar**:
O Painel aberto pelo botão com o símbolo do Koema na Barra de Tarefas, ou pelo teclado (Super tocado sozinho; Alt + S no Modo janela), com busca e lista de aplicativos.
_Avoid_: lançador, launcher

**Painel de Configurações**:
O aplicativo único de configurações do KoemaOS: ajusta o Koema Shell, as janelas, a aparência e os dispositivos do koemaWM, e também o sistema (rede, som, usuários e afins). A organização das opções segue a do Mac Island & Dock.
_Avoid_: Configurações do Sistema, control panel

**Barra de Tarefas**:
A superfície do Koema Shell que lista e lança aplicativos, no estilo do Windows 11: o botão do Menu Iniciar e os Ícones de aplicativo ao centro, a Bandeja e o relógio à direita. Uma por monitor, mostrando só as janelas da Área de Trabalho visível nele.
_Avoid_: dock, painel

**Ícone de aplicativo**:
O botão da Barra de Tarefas de um aplicativo, fixado ou aberto, que junta todas as janelas dele naquele monitor. O clique ativa, minimiza ou passa à janela seguinte; num fixado sem janela, lança o aplicativo.
_Avoid_: botão de tarefa, task button

**Prévia de janela**:
A caixa que aparece acima de um Ícone de aplicativo com o ponteiro parado nele: uma imagem viva de cada janela do aplicativo naquele monitor, com o título. Um clique numa delas traz a janela, e o X dela a fecha. As imagens vêm do koemaWM pelo Protocolo Koema e só são pedidas com a prévia aberta.
_Avoid_: thumbnail, miniatura (é a imagem dentro da prévia), peek

**Alternador de Áreas de Trabalho**:
Os botões numerados da Barra de Tarefas, depois do botão do Menu Iniciar, um para cada Área de Trabalho do monitor: o clique mostra a Área, e a roda do mouse passa à vizinha sem dar a volta.
_Avoid_: pager, workspace switcher

**Mostrar a área de trabalho**:
A ação do koemaWM que minimiza todas as janelas à vista num monitor e, pedida de novo sem nada ter mudado, as devolve como estavam. Pedida pela faixa no canto da Barra de Tarefas, por atalho ou pelo Canal de consultas. Aqui "área de trabalho" é o fundo da tela, não uma Área de Trabalho.
_Avoid_: show desktop, espiar


**Aplicativo fixado**:
Um aplicativo que fica na Barra de Tarefas mesmo fechado, na ordem guardada em `~/.config/koema/pinned.toml`. Fixar e desafixar são feitos pelo menu do botão direito do Ícone de aplicativo ou do Menu Iniciar.
_Avoid_: favorito, pinned, atalho

**Arquivo de aplicativo**:
O arquivo do padrão freedesktop que um aplicativo instala no sistema, com nome, ícone, palavras-chave e comando; é por ele que uma janela é ligada a um aplicativo e que um aplicativo é fixado.
_Avoid_: `.desktop`, desktop entry, lançador

**Arranjo**:
A posição, a resolução, a taxa de atualização, a escala e o estado (ligado ou desligado) de cada monitor, guardados no `koemawm.toml` por conjunto de monitores, identificado pelo fabricante, modelo e número de série de cada um (na falta deles, pelo conector). Sem entrada para o conjunto ligado, o koemaWM arruma os monitores sozinho.
_Avoid_: layout de monitores, disposição

**Bandeja**:
A parte da Barra de Tarefas, à esquerda do relógio, com os ícones dos aplicativos em segundo plano (StatusNotifierItem) e os menus deles.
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
O Modo de Janelas em que o koemaWM posiciona as janelas segundo um layout, sem sobreposição, com comportamento equivalente ao do Komorebi.
_Avoid_: mosaico, ladrilhamento

**Layout**:
A regra com que uma Área de Trabalho em Tiling reparte a área livre em pedaços, um para cada janela da sua lista, na ordem dela: BSP, Colunas, Linhas, Pilha vertical, Pilha horizontal, Pilha para ultrawide, Grade ou um Layout personalizado. Cada Área guarda o seu layout e, para cada layout, os seus ajustes de tamanho. Não é o layout do teclado.
_Avoid_: arranjo (que é o dos monitores), disposição, modo

**Layout personalizado**:
Um layout descrito pelo usuário num arquivo da pasta `layouts/`, ao lado do `koemawm.toml`, e com o nome do arquivo: colunas da esquerda para a direita, que as janelas da lista preenchem em ordem; exatamente uma coluna principal, de uma janela e da largura que o arquivo diz, colunas do meio com um número fixo de janelas uma em cima da outra, e por último a coluna que recebe todas as que sobram. Vem depois dos sete layouts embutidos na volta dos layouts, e só a Divisa da coluna principal se ajusta. A primeira janela da lista vai para a primeira coluna, que pode não ser a principal.
_Avoid_: custom layout, layout do usuário, layout em arquivo

**Janela principal**:
A primeira da lista de janelas de uma Área de Trabalho em Tiling, posta pelo layout no primeiro pedaço (a metade da esquerda no BSP, o meio na Pilha para ultrawide). Ao ligar o Tiling, é a janela da frente.
_Avoid_: master, janela mestre

**Pedaço**:
O retângulo que o layout reserva a uma janela da lista. A janela fica dentro dele, sem a metade do espaço entre janelas e sem a borda, com a barra de título do koemaWM contando dentro; a que não aceita esse tamanho fica no meio do pedaço, se menor, ou cortada na borda dele, se maior.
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
Uma entrada de `[[tiling.rules]]` no `koemawm.toml` que diz o que fazer com as janelas de um aplicativo quando abrem: flutuar fora do layout, ser ignorada pelo Tiling (flutua sempre, sem a borda) ou abrir numa Área de Trabalho de número dado. Casa pelo identificador do aplicativo ou pelo título, e vale a primeira que casa; uma regra mudada depois não mexe na janela já aberta.
_Avoid_: window rule, exceção

**Foco segue o mouse**:
A opção do Tiling em que a janela sob o ponteiro ganha o foco do teclado quando o usuário move o mouse, sem clique e sem vir para a frente. Só o movimento da mão conta: uma janela que aparece sob o ponteiro parado não ganha o foco.
_Avoid_: focus follows mouse, sloppy focus

**Mouse segue o foco**:
A opção do Tiling em que o ponteiro vai para o meio da janela em foco quando o foco muda por um atalho ou por um comando do Canal de consultas, ou quando essa janela muda de lugar, se o ponteiro não está nela. Um clique nunca leva o ponteiro, e no Modo janela a opção não faz nada.
_Avoid_: mouse follows focus, warp

**Canal de consultas**:
O socket que o koemaWM abre na pasta de execução do usuário, com o caminho em `KOEMAWM_SOCKET`, pelo qual qualquer programa do usuário faz consultas (as janelas, as Áreas de Trabalho), manda comandos (os mesmos dos atalhos, e alguns com argumento) e assina o fluxo de eventos, uma linha de JSON por pedido e por resposta. Um aplicativo em sandbox não o alcança. Não é o Protocolo Koema, que é Wayland e só o Koema Shell usa.
_Avoid_: IPC, API, socket de controle

**koemactl**:
O programa de linha de comando que manda um pedido ao Canal de consultas e imprime a resposta: `koemactl toggle-tiling`, `koemactl windows`, `koemactl subscribe`. É a forma de um script ou de um atalho próprio agir sobre o koemaWM.
_Avoid_: cliente, CLI do koemaWM

**Faixa de erros**:
A faixa que o Koema Shell mostra logo acima da Barra de Tarefas enquanto um arquivo de configuração ou um Tema tem erro: uma linha por erro, com o arquivo, a linha, o motivo e um botão que abre o arquivo. Também diz, numa linha sem arquivo, quando outro programa responde pelas Notificações. Pode ser dispensada. Não é uma Notificação nem um Aviso.
_Avoid_: banner

**Notificação**:
O que um aplicativo manda ao Koema Shell para o usuário ver: um título, um texto, uma imagem, uma urgência e, às vezes, botões. Existe desde que chega até o usuário dispensá-la ou o aplicativo fechá-la.
_Avoid_: alerta, mensagem

**Aviso**:
O cartão de uma Notificação na tela, embaixo à direita, acima da Barra de Tarefas. Não recebe o teclado e some sozinho; a Notificação dele continua no Histórico de notificações.
_Avoid_: banner, toast, popup, balão

**Indicador de teclas**:
O que o Koema Shell mostra embaixo no centro do monitor onde o usuário está quando ele aperta uma tecla de volume, microfone ou brilho: o ícone, o valor e uma barra. Não pega cliques nem o teclado e some sozinho; não é uma Notificação nem um Aviso, então nunca entra no Histórico de notificações.
_Avoid_: OSD, aviso de volume

**Histórico de notificações**:
A lista das Notificações que existem, da mais nova para a mais velha, no Painel do calendário. Uma Notificação entra nele assim que chega, a não ser que o aplicativo a marque como passageira. Fica só na memória.
_Avoid_: central de notificações, caixa de entrada

**Não perturbe**:
O estado em que as Notificações chegam sem Aviso e vão direto para o Histórico de notificações. A urgente aparece mesmo assim. Uma janela em tela cheia na frente faz o mesmo no monitor dela.
_Avoid_: modo silencioso, foco

**Ajustes rápidos**:
O Painel com o que se muda com frequência: Wi-Fi, Bluetooth, volume e brilho, e, no pé, o Menu de energia. É um só, aberto por um botão na Barra de Tarefas ou por um widget da Ilha.
_Avoid_: central de controle, painel de controle, quick settings

**Menu de energia**:
A linha de botões no pé dos Ajustes rápidos: Bloquear, Suspender, Reiniciar, Desligar e Sair. Bloquear e Suspender agem no clique; os outros perguntam antes. Bloquear e Sair são pedidos ao koemaWM (Bloquear traz a Tela de bloqueio; Sair encerra o koemaWM); os outros três são pedidos ao sistema.
_Avoid_: menu de sessão, power menu, logout

**Tela de bloqueio**:
O programa que pede a senha para devolver a sessão: o `koema-lock`, do Koema, que o koemaWM inicia ao bloquear e que desenha uma superfície por monitor. Só o `koema-lock` que o koemaWM iniciou pode bloquear a sessão.
_Avoid_: locker, lock screen, protetor de tela

**Sessão bloqueada**:
O estado do koemaWM desde o pedido de uma Tela de bloqueio até o desbloqueio por ela: só as superfícies dela aparecem e recebem teclado e ponteiro, sobre preto. Continua bloqueada se a Tela de bloqueio morrer; só então outra pode assumir.
_Avoid_: trancada, travada, locked

**Tema**:
Um arquivo CSS do GTK4 que define a aparência da Barra de Tarefas, da Ilha, dos Painéis e da faixa de erros de configuração, e declara os Efeitos de Fundo de cada elemento pelas propriedades de prefixo `-koema-`. Não vale para a Moldura nem para o Painel de Configurações, menos a prévia da Ilha na página Ilha dele, que segue o Tema em vigor.
_Avoid_: estilo, skin

**Tema embutido**:
Um Tema que vem dentro do Koema Shell: o Koema Escuro (o exemplo comentado de onde um autor parte) e o Koema Claro. Sem um Tema escolhido, vale o que combina com o claro ou escuro do sistema.

**Efeito de Fundo**:
Um efeito que o koemaWM aplica ao que está atrás de uma superfície, a pedido dela: Desfoque ou Vidro Líquido.

**Desfoque**:
O Efeito de Fundo que borra o que está atrás de uma superfície, com força e raio dos cantos definidos por superfície; no Koema Shell, declarados no Tema, por elemento.
_Avoid_: blur, acrílico

**Vidro Líquido**:
O Efeito de Fundo que combina Desfoque, tonalidade, refração do fundo junto às bordas, brilho de borda e sombra, sob uma direção de luz única para a tela.
_Avoid_: liquid glass, vidro fosco

**Brilho de borda**:
A faixa clara, para dentro da borda do Vidro Líquido, que acende os lados virados para a luz e some nos outros; um lado encostado na borda do monitor fica sem ele. A sombra cai do lado oposto.
_Avoid_: rim, specular, reflexo

**Nível de qualidade**:
Quanto os Efeitos de Fundo custam à placa: alto, médio (o Desfoque com menos passos) ou baixo (o Desfoque mais leve, o Vidro Líquido sem refração nem sombra e o Gênio trocado pelo encolhimento). Escolhido em `[effects] quality`; no automático, o koemaWM decide pelo nome de quem desenha, baixo no desenho por software e alto numa placa de vídeo.
_Avoid_: preset, perfil de desempenho

**Alvo da animação**:
O retângulo na tela de onde uma animação parte ou aonde ela chega: o ícone da janela na Barra de Tarefas ao Minimizar, o botão que abre um Painel, o ícone ou a linha do Menu Iniciar que lançou um aplicativo. Só vale quando está no monitor da janela ou do Painel; sem ele, a animação é no lugar.
_Avoid_: origem, âncora

**Protocolo Koema**:
O protocolo Wayland próprio do koemaWM para pedir Efeitos de Fundo, informar os alvos das animações que não têm janela (o botão que abre um Painel, o ícone clicado para lançar um aplicativo; o do ícone de uma janela aberta vai pela lista de janelas padrão) e contar ao Koema Shell o que os protocolos padrão não contam, como a Área de Trabalho de cada janela, o pedido de abrir o Menu Iniciar pelo teclado, os layouts do teclado, a série de cada monitor e o estado do Tiling de cada Área e de cada janela (o Modo de Janelas, o layout, o monóculo, a Pilha), que os Widgets da Ilha e o Painel de Configurações mostram e mudam. No início só o Koema Shell pode usá-lo.

**Captura de tela**:
A imagem da tela que o koemaWM tira sozinho quando o usuário aperta Print (o monitor do ponteiro inteiro), Shift+Print (uma área que ele arrasta com o mouse) ou Alt+Print (a janela ativa, com a moldura). Vai para a pasta Imagens, na subpasta `Capturas de tela`, e para a área de transferência como `image/png`, e o Koema Shell avisa "Captura salva"; o clique no aviso abre a imagem. Não leva o ponteiro, sai em pixels reais (a escala do monitor não encolhe a imagem) e não existe com a sessão bloqueada. Nenhum aplicativo tira capturas por conta própria: só o `xdg-desktop-portal-wlr` vê os protocolos de captura (ver Tela compartilhada).
_Avoid_: screenshot, print, printscreen

**Alternador de janelas**:
A caixa que aparece no centro do monitor do usuário com o Alt+Tab: uma entrada para cada janela de todas as Áreas de Trabalho (a imagem, o ícone do aplicativo e o título), as da Área atual primeiro e, em cada grupo, a usada há menos tempo por último. O koemaWM cuida do teclado e da escolha; o Koema Shell só desenha. Soltar o modificador traz a janela escolhida; Esc cancela.
_Avoid_: Alt+Tab (é a tecla), seletor de janelas, task switcher

**Ociosidade**:
O tempo sem tecla, botão nem movimento, que o koemaWM conta sozinho. Passado `lock_after` de `[idle]`, a sessão bloqueia e a tela apaga; na bateria, passado `suspend_on_battery_after`, o computador suspende. Um aplicativo que pede a tela ligada segura a contagem.
_Avoid_: screensaver, protetor de tela, idle

**Luz noturna**:
O tom mais quente da tela à noite, de `[night_light]` no `koemawm.toml` e da página Luz noturna do Painel: desligada, ligada ou agendada (entra e sai aos poucos entre duas horas). Não aparece nas Capturas de tela nem na Tela compartilhada.
_Avoid_: night light, filtro de luz azul

**Rotação**:
O quanto a imagem de um monitor é girada, no sentido horário: 0, 90, 180 ou 270 graus (`rotation` do arranjo; "Rotação" na página Monitores).
_Avoid_: orientação, retrato

**Espelho**:
Um monitor que mostra a imagem de outro (`mirror` do arranjo; "Espelhar" na página Monitores), sem Áreas de Trabalho, barra, escala nem lugar próprios. O monitor de que ele mostra a imagem é a origem.
_Avoid_: clonar, duplicar a tela

**Tela compartilhada**:
A imagem de um monitor inteiro dada a um navegador ou aplicativo de reunião pelo portal (`xdg-desktop-portal-wlr`), depois de o usuário escolhê-la na janela "Compartilhar a tela". A Barra de Tarefas mostra um sinal enquanto dura.
_Avoid_: screencast, transmissão

**Alto contraste**:
O modo de `high_contrast` em `[accessibility]`: texto com contraste alto, bordas visíveis e nada de vidro nem desfoque atrás do texto. Um Tema que é um arquivo do usuário não muda.
_Avoid_: tema de alto contraste

**Leitor de tela**:
O Orca, ligado e desligado pela chave `screen_reader` de `[accessibility]` ou pelo atalho Super+Alt+S, na sessão, na tela de login e na de bloqueio.
_Avoid_: screen reader

**Aplicativo padrão**:
O aplicativo que abre cada tipo de coisa (navegador, e-mail, arquivos, texto, imagens...), escolhido na página Aplicativos padrão do Painel e gravado no `mimeapps.list` do usuário.
_Avoid_: aplicativo preferido, default app
